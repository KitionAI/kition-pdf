//! FlateDecode (ISO 32000-2 §7.4.4): zlib (RFC 1950) wrapping deflate (RFC 1951).
//!
//! Real-world quirks handled:
//! - the Adler-32 trailer is not required (some producers omit or corrupt it), because the
//!   deflate stream is inflated raw after the 2-byte zlib header;
//! - streams without a valid zlib header are inflated as raw deflate;
//! - data after the end of the deflate stream is ignored.

use std::io::Write;

use flate2::{Compression, Decompress, FlushDecompress, Status};

use crate::{Failure, Step};

const NAME: &str = "FlateDecode";

/// Checks the RFC 1950 header: CM = 8, CINFO ≤ 7 and the FCHECK multiple-of-31 rule.
fn zlib_header(data: &[u8]) -> Option<(u8, u8)> {
    let (&cmf, &flg) = (data.first()?, data.get(1)?);
    let ok = cmf & 0x0f == 8 && cmf >> 4 <= 7 && (u16::from(cmf) << 8 | u16::from(flg)) % 31 == 0;
    ok.then_some((cmf, flg))
}

pub(crate) fn decode(data: &[u8], max: usize) -> Step {
    match zlib_header(data) {
        Some((_, flg)) if flg & 0x20 != 0 => Err(Failure::corrupt(NAME, "zlib preset dictionary is not allowed in PDF", Vec::new())),
        Some(_) => match inflate_raw(&data[2..], max) {
            // A header that only looked valid: retry the whole input as raw deflate.
            Err(f) if f.partial.is_empty() && matches!(f.error, crate::FilterError::Corrupt { .. }) => inflate_raw(data, max).map_err(|_| f),
            r => r,
        },
        None => inflate_raw(data, max),
    }
}

fn inflate_raw(input: &[u8], max: usize) -> Step {
    let mut d = Decompress::new(false);
    let mut out: Vec<u8> = Vec::new();
    // One byte beyond the limit lets us tell "exactly max" from "more than max".
    let cap = max.saturating_add(1);
    loop {
        if out.len() == out.capacity() {
            if out.len() >= cap {
                return Err(Failure::limit(max));
            }
            let grow = out.capacity().max(input.len().saturating_mul(2)).max(4096).min(cap - out.len());
            out.reserve_exact(grow);
        }
        let consumed = d.total_in() as usize;
        let produced = out.len();
        let res = d.decompress_vec(&input[consumed.min(input.len())..], &mut out, FlushDecompress::None);
        if out.len() > max {
            return Err(Failure::limit(max));
        }
        match res {
            Err(e) => return Err(Failure::corrupt(NAME, e.to_string(), out)),
            Ok(Status::StreamEnd) => return Ok(out),
            Ok(Status::Ok | Status::BufError) => {
                let progressed = d.total_in() as usize != consumed || out.len() != produced;
                let room_left = out.len() < out.capacity();
                if room_left && (d.total_in() as usize >= input.len() || !progressed) {
                    return Err(Failure::corrupt(NAME, "unexpected end of deflate data", out));
                }
            }
        }
    }
}

/// Whether the Adler-32 checksum after the deflate data is there and not that of what they decode to. [`decode`] takes such
/// data for whole. Data that are not zlib data, do not decode or have no checksum have no wrong one.
pub(crate) fn has_wrong_checksum(data: &[u8]) -> bool {
    wrong_checksum(data).is_some()
}

/// So many bytes after the checksum are more than a line end or an odd byte of a writer's: none of 60,172 whole streams of
/// 1,341 files had more than two.
const MANY: usize = 16;

/// Whether the deflate data end long before `data` do, with a checksum that is not theirs: damage made an end of what was none.
pub(crate) fn ends_early(data: &[u8]) -> bool {
    wrong_checksum(data).is_some_and(|after| after > MANY)
}

/// Whether `data` end with the checksum of `decoded`, which is what they decode to, and no more than a writer leaves after
/// it: nothing of them is lost. This is known without decoding them again.
pub(crate) fn ends_with_checksum_of(data: &[u8], decoded: &[u8]) -> bool {
    let end = data.get(data.len().saturating_sub(MANY + 4)..).unwrap_or_default();
    let mut sum = Adler::new();
    zlib_header(data).is_some() && {
        sum.add(decoded);
        end.windows(4).any(|four| *four == sum.bytes())
    }
}

/// The checksum of zlib data (RFC 1950 §9), added up part by part.
struct Adler(u32, u32);

impl Adler {
    fn new() -> Self {
        Adler(1, 0)
    }

    fn add(&mut self, data: &[u8]) {
        // So many bytes can be added up before the sums no longer fit.
        for bytes in data.chunks(5552) {
            for byte in bytes {
                self.0 += u32::from(*byte);
                self.1 += self.0;
            }
            *self = Adler(self.0 % 65_521, self.1 % 65_521);
        }
    }

    fn bytes(&self) -> [u8; 4] {
        (self.1 << 16 | self.0).to_be_bytes()
    }
}

/// How many bytes follow the checksum, when it is a wrong one.
fn wrong_checksum(data: &[u8]) -> Option<usize> {
    let deflated = zlib_header(data).and_then(|_| data.get(2..))?;
    let mut d = Decompress::new(false);
    let mut out = vec![0; 1 << 16];
    let mut sum = Adler::new();
    loop {
        let (consumed, produced) = (d.total_in() as usize, d.total_out());
        let status = d.decompress(deflated.get(consumed..).unwrap_or_default(), &mut out, FlushDecompress::None).ok()?;
        let made = (d.total_out() - produced) as usize;
        sum.add(out.get(..made).unwrap_or_default());
        if status == Status::StreamEnd {
            let (given, after) = deflated.get(d.total_in() as usize..)?.split_first_chunk::<4>()?;
            return (*given != sum.bytes()).then_some(after.len());
        }
        if made == 0 && d.total_in() as usize == consumed {
            return None;
        }
    }
}

/// zlib at level 6.
// The documented never-crash exception: writing into a `Vec` cannot fail.
#[allow(clippy::expect_used)]
pub(crate) fn encode(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::ZlibEncoder::new(Vec::with_capacity(data.len() / 2 + 64), Compression::new(6));
    e.write_all(data).expect("in-memory write");
    e.finish().expect("in-memory write")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FilterError;

    fn dec(d: &[u8]) -> Result<Vec<u8>, FilterError> {
        decode(d, 1 << 24).map_err(|f| f.error)
    }

    #[test]
    fn known_zlib_vector() {
        // zlib("a"): header 78 9C, fixed-Huffman block, Adler-32 0x00620062.
        assert_eq!(dec(&[0x78, 0x9c, 0x4b, 0x04, 0x00, 0x00, 0x62, 0x00, 0x62]).unwrap(), b"a");
    }

    #[test]
    fn hand_built_stored_block() {
        // RFC 1951 §3.2.4 stored block: BFINAL=1 BTYPE=00, LEN=5, NLEN=!5, "hello",
        // then Adler-32("hello") = 0x062C0215.
        let v = [0x78, 0x01, 0x01, 0x05, 0x00, 0xfa, 0xff, b'h', b'e', b'l', b'l', b'o', 0x06, 0x2c, 0x02, 0x15];
        assert_eq!(dec(&v).unwrap(), b"hello");
        // Missing Adler-32 is tolerated.
        assert_eq!(dec(&v[..12]).unwrap(), b"hello");
        // Wrong Adler-32 is tolerated (as in other readers).
        let mut bad = v;
        bad[15] ^= 0xff;
        assert_eq!(dec(&bad).unwrap(), b"hello");
        // Trailing garbage after the stream is ignored.
        let mut trailing = v.to_vec();
        trailing.extend_from_slice(b"\r\nendstream");
        assert_eq!(dec(&trailing).unwrap(), b"hello");
    }

    #[test]
    fn raw_deflate_fallback() {
        let data = b"raw deflate without any zlib header, repeated repeated repeated".repeat(4);
        let mut e = flate2::write::DeflateEncoder::new(Vec::new(), Compression::new(6));
        e.write_all(&data).unwrap();
        let raw = e.finish().unwrap();
        assert!(zlib_header(&raw).is_none());
        assert_eq!(dec(&raw).unwrap(), data);
    }

    #[test]
    fn round_trip_and_missing_checksum() {
        let data: Vec<u8> = (0..50_000u32).map(|i| (i * i % 251) as u8).collect();
        let z = encode(&data);
        assert_eq!(&z[..2], &[0x78, 0x9c]);
        assert_eq!(dec(&z).unwrap(), data);
        assert_eq!(dec(&z[..z.len() - 4]).unwrap(), data);
        assert_eq!(dec(&z[..z.len() - 2]).unwrap(), data);
    }

    #[test]
    fn a_wrong_checksum_is_known_from_none() {
        // More than is decoded at a time, and more than is added up at a time.
        let data: Vec<u8> = (0..200_000u32).map(|i| if i % 7 < 3 { 0xff } else { (i.wrapping_mul(i) % 251) as u8 }).collect();
        for data in [&data[..], b"", b"short"] {
            let z = encode(data);
            let wrong = [&z[..z.len() - 1], &[z[z.len() - 1] ^ 1]].concat();
            assert!(!has_wrong_checksum(&z) && has_wrong_checksum(&wrong), "{}", data.len());
            assert_eq!(dec(&wrong).unwrap(), data);
            // What follows the checksum is none of it, and a part of one says nothing.
            assert!(!has_wrong_checksum(&[&z[..], b"\r\n"].concat()) && !has_wrong_checksum(&wrong[..z.len() - 1]));
            // Data that stop early do not decode: that is another thing.
            assert!(!has_wrong_checksum(&wrong[..z.len() / 2]));
        }
        assert!(!has_wrong_checksum(b"") && !has_wrong_checksum(b"no zlib data"));
    }

    #[test]
    fn data_that_end_early_are_known_from_whole_data() {
        let z = encode(b"q 1 0 0 1 72 720 cm Q");
        let wrong = [&z[..z.len() - 1], &[z[z.len() - 1] ^ 1]].concat();
        let and = |z: &[u8], after: usize| [z, &vec![b'x'; after]].concat();
        assert!(ends_early(&and(&wrong, MANY + 1)) && !ends_early(&and(&wrong, MANY)));
        // A right checksum says that the data are whole, whatever follows them.
        assert!(!ends_early(&and(&z, 400)) && !ends_early(&and(b"no zlib data", 400)));
    }

    #[test]
    fn whole_data_are_known_by_what_they_decoded_to() {
        let data: Vec<u8> = (0..200_000u32).map(|i| (i.wrapping_mul(i) % 251) as u8).collect();
        for data in [&data[..], b"", b"short"] {
            let z = encode(data);
            let and = |z: &[u8], after: usize| [z, &vec![b'x'; after]].concat();
            assert!(ends_with_checksum_of(&z, data) && ends_with_checksum_of(&and(&z, 2), data), "{}", data.len());
            // Not when there is more after them, when the checksum is another one or a part of one, or when they are no such data.
            let wrong = [&z[..z.len() - 1], &[z[z.len() - 1] ^ 1]].concat();
            for (encoded, decoded) in [(&and(&z, MANY + 4)[..], data), (&wrong, data), (&z[..z.len() - 1], data), (&z[2..], data), (&z, b"other")] {
                assert!(!ends_with_checksum_of(encoded, decoded), "{}", data.len());
            }
        }
        assert!(!ends_with_checksum_of(b"", b"") && !ends_with_checksum_of(&[0x78], b""));
    }

    #[test]
    fn empty_input() {
        assert_eq!(dec(&encode(b"")).unwrap(), b"");
        assert!(matches!(dec(b""), Err(FilterError::Corrupt { .. })));
    }

    #[test]
    fn corrupt_and_truncated() {
        let data: Vec<u8> = (0..10_000u32).map(|i| (i % 13) as u8).collect();
        let z = encode(&data);
        match decode(&z[..z.len() / 2], 1 << 24) {
            Err(f) => {
                assert!(matches!(f.error, FilterError::Corrupt { .. }));
                assert_eq!(&data[..f.partial.len()], &f.partial[..]);
            }
            Ok(_) => panic!("truncated stream decoded"),
        }
        // BTYPE = 11 is reserved (RFC 1951 §3.2.3).
        assert!(matches!(dec(&[0x78, 0x9c, 0x07, 0, 0, 0]), Err(FilterError::Corrupt { .. })));
        // Preset dictionary.
        assert!(matches!(dec(&[0x78, 0x20, 0, 0, 0, 0]), Err(FilterError::Corrupt { .. })));
    }

    #[test]
    fn bomb_is_bounded() {
        let z = encode(&vec![0u8; 16 << 20]);
        assert!(z.len() < 32 * 1024);
        assert!(matches!(dec_limit(&z, 1 << 20), Err(FilterError::LimitExceeded(n)) if n == 1 << 20));
        assert_eq!(dec_limit(&z, 16 << 20).unwrap().len(), 16 << 20);
        assert!(matches!(dec_limit(&z, (16 << 20) - 1), Err(FilterError::LimitExceeded(_))));
        assert!(matches!(dec_limit(&z, 0), Err(FilterError::LimitExceeded(0))));
    }

    fn dec_limit(d: &[u8], max: usize) -> Result<Vec<u8>, FilterError> {
        decode(d, max).map_err(|f| f.error)
    }
}
