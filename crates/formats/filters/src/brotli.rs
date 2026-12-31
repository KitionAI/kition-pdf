//! BrotliDecode: Brotli data (RFC 7932), an extension of PDF 2.0. It takes the same predictors as
//! FlateDecode. Data after the end of the Brotli stream is ignored.

use std::io::Read;

use brotli_decompressor::Decompressor;

use crate::{Failure, Step};

const NAME: &str = "BrotliDecode";

pub(crate) fn decode(data: &[u8], max: usize) -> Step {
    let mut stream = Decompressor::new(data, 4096);
    let mut out: Vec<u8> = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => return Ok(out),
            Ok(n) if n > max - out.len() => return Err(Failure::limit(max)),
            Ok(n) => out.extend_from_slice(chunk.get(..n).unwrap_or_default()),
            Err(e) => return Err(Failure::corrupt(NAME, e.to_string(), out)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Filter, FilterError, Params, decode_tolerant};

    const TEXT: &[u8] = b"Brotli in a PDF. Brotli in a PDF. Brotli in a PDF.";
    const TEXT_BROTLI: [u8; 42] = [
        0x22, 0x06, 0x00, 0xbf, 0xc5, 0x01, 0x6f, 0x1a, 0xae, 0x32, 0xaa, 0xa4, 0xd3, 0x69, 0x8e, 0xaf, 0x41, 0x84, 0xdc, 0xe8, 0x26, 0x54, 0x58,
        0x5a, 0x11, 0xc9, 0xa5, 0x8b, 0xd1, 0x5b, 0x82, 0xa4, 0xb1, 0x45, 0x55, 0x01, 0x02, 0xd4, 0x7f, 0x9e, 0x10, 0x01,
    ];
    /// Two rows of two RGB pixels: red and green, blue and white.
    const PIXELS: [u8; 12] = [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];

    /// Brotli data that holds `data` as it is (RFC 7932 §9.2, ISUNCOMPRESSED).
    fn stored(data: &[u8]) -> Vec<u8> {
        let head = (u32::try_from(data.len()).unwrap() - 1) << 4 | 1 << 20;
        [&head.to_le_bytes()[..3], data, &[3]].concat()
    }

    #[test]
    fn vectors() {
        assert_eq!(decode(&TEXT_BROTLI, 1000).ok().unwrap(), TEXT);
        assert_eq!(decode(&stored(TEXT), 1000).ok().unwrap(), TEXT);
        // What follows the end of the data is not part of it.
        assert_eq!(decode(&[&TEXT_BROTLI[..], b"\r\nmore"].concat(), 1000).ok().unwrap(), TEXT);
        // The data of nothing.
        assert_eq!(decode(&[6], 1000).ok().unwrap(), b"");
    }

    #[test]
    fn limit() {
        assert_eq!(decode(&TEXT_BROTLI, TEXT.len()).ok().unwrap(), TEXT);
        for max in [0, 1, TEXT.len() - 1] {
            assert!(matches!(decode(&TEXT_BROTLI, max).map_err(|f| f.error), Err(FilterError::LimitExceeded(m)) if m == max));
        }
        let long = stored(&[7; 60_000]);
        assert!(matches!(decode(&long, 59_999).map_err(|f| f.error), Err(FilterError::LimitExceeded(59_999))));
        assert_eq!(decode(&long, 60_000).ok().unwrap().len(), 60_000);
    }

    #[test]
    fn damaged() {
        for bad in [&b""[..], b"\xff\xff\xff\xff\xff", &TEXT_BROTLI[..20]] {
            assert!(matches!(decode(bad, 1000).map_err(|f| f.error), Err(FilterError::Corrupt { filter: "BrotliDecode", .. })), "{bad:?}");
        }
        // What was read before the end of cut data is kept.
        let long: Vec<u8> = (0..40_000u32).map(|i| (i % 251) as u8).collect();
        let (out, partial) = decode_tolerant(&[(Filter::Brotli, Params::default())], &stored(&long)[..30_000], 1 << 20).unwrap();
        assert!(partial);
        assert!(out.len() > 16_384 && out == long[..out.len()], "{}", out.len());
    }

    #[test]
    fn predictors_apply() {
        // As the same rows in FlateDecode: PNG "up" and the TIFF predictor.
        for (predictor, data) in [
            (12, &[0xa2, 0x01, 0x00, 0xff, 0x34, 0xc0, 0xbf, 0x40, 0xc0, 0xd2, 0x04, 0x97, 0x28, 0xe0, 0x87, 0x7c, 0x12][..]),
            (2, &[0x62, 0x01, 0x00, 0xff, 0x24, 0x40, 0xc0, 0x7f, 0x49, 0x62, 0x4b, 0xa8, 0xd4, 0xb4, 0xba, 0x1a]),
        ] {
            let params = Params { predictor, colors: 3, columns: 2, ..Params::default() };
            assert_eq!(crate::decode(&[(Filter::Brotli, params)], data, 1000).unwrap(), PIXELS, "predictor {predictor}");
        }
    }
}
