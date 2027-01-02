//! The data of a stream as far as they can be read, and why they are not all there: for what is made of a
//! document without being written back to it (an export), which holds all that can be read and says what it lacks.

use std::borrow::Cow;
use std::sync::Arc;

use kition_pdf_filters::{Filter, FilterError, Params, decode, decode_tolerant, ends_early, ends_with_checksum_of, has_wrong_checksum, is_ended};

use crate::{CosError, Dict, Document, MAX_DECODED, Object, Stream};

impl Document {
    /// `value`, or the object it refers to ([`Document::read`]), which `held` keeps. Nothing else is copied: a value may
    /// be a large one.
    pub fn follow<'a>(&self, value: &'a Object, held: &'a mut Option<Arc<Object>>) -> Result<&'a Object, CosError> {
        match value {
            Object::Ref(r) => Ok(held.insert(self.read(*r)?)),
            direct => Ok(direct),
        }
    }

    /// The data of `stream` as far as they can be read, and why they are not all there (`None` when they are). Where
    /// [`Stream::decoded`] gives something this gives no less; it also follows references in `/Filter` and
    /// `/DecodeParms`. An empty stream has all its data, whatever its dictionary says.
    pub fn data_of(&self, stream: &Stream) -> (Vec<u8>, Option<CosError>) {
        let too_much = || (Vec::new(), Some(CosError::Filter(FilterError::LimitExceeded(MAX_DECODED).to_string())));
        let mut room = usize::MAX;
        self.data_within(stream, &mut room).unwrap_or_else(too_much)
    }

    /// [`Document::data_of`] for one who has `room` for so many bytes, and is left with the rest of it. What each filter
    /// makes takes its part, also when the next one makes nothing of it: `None` when it all is more than there is room for.
    pub fn data_within(&self, stream: &Stream, room: &mut usize) -> Option<(Vec<u8>, Option<CosError>)> {
        if stream.raw.is_empty() {
            return Some((Vec::new(), None));
        }
        let cut = self.check_whole(stream).err();
        let chain = match self.filters_of(&stream.dict) {
            Ok(chain) => chain,
            Err(why) => return Some((decoded_in_steps(&stream.filters(), &stream.raw, room)?.0, cut.or(Some(why)))),
        };
        let (mut data, damaged) = decoded_in_steps(&chain, &stream.raw, room)?;
        // The filter a reference names may be a wrong one. The same filters give the same again.
        if data.is_empty() && damaged.is_some() {
            let named = stream.filters();
            if named != chain {
                data = decoded_in_steps(&named, &stream.raw, room)?.0;
            }
        }
        Some((data, cut.or(damaged.map(CosError::Filter))))
    }

    /// Whether data of `stream` that decode ([`Document::data_of`] says nothing of them) have a checksum that is not theirs.
    /// That alone does not say that they are damaged: some writers write a wrong one after data that are whole.
    pub fn has_wrong_checksum(&self, stream: &Stream) -> bool {
        self.any_filter(stream, has_wrong_checksum)
    }

    /// Whether data of `stream` that decode end long before their last byte, with a checksum that is not theirs: what was
    /// written after that is lost.
    pub fn ends_early(&self, stream: &Stream) -> bool {
        self.any_filter(stream, ends_early)
    }

    /// Whether the data of `stream` end with the checksum of `data`, what they decode to: then they are whole, and need not be
    /// decoded again to know it. Said of data one filter made.
    pub fn ends_with_checksum_of(&self, stream: &Stream, data: &[u8]) -> bool {
        let chain = self.filters_of(&stream.dict).unwrap_or_default();
        matches!(&chain[..], [(filter, params)] if ends_with_checksum_of(filter, params, &stream.raw, data))
    }

    /// Whether `says` something of what one of the filters of `stream` is given.
    fn any_filter(&self, stream: &Stream, says: fn(&Filter, &[u8]) -> bool) -> bool {
        let chain = self.filters_of(&stream.dict).unwrap_or_default();
        let mut data = Cow::Borrowed(&stream.raw[..]);
        for (i, step) in chain.iter().enumerate() {
            if says(&step.0, &data) {
                return true;
            }
            if i + 1 == chain.len() {
                break;
            }
            let Ok(decoded) = decode(std::slice::from_ref(step), &data, MAX_DECODED) else { break };
            data = Cow::Owned(decoded);
        }
        false
    }

    /// The filters of a stream with the dictionary `dict` ([`Stream::filters`]), references followed: those of the names
    /// and of the numbers a filter reads, as anything else there may be damaged, or large, and matters to nobody.
    fn filters_of(&self, dict: &Dict) -> Result<Vec<(Filter, Params)>, CosError> {
        let Some(filter) = dict.get(b"Filter") else { return Ok(Vec::new()) };
        let mut held = None;
        let named = match self.follow(filter, &mut held)? {
            Object::Array(names) => names.as_slice(),
            name => std::slice::from_ref(name),
        };
        let mut filters = Vec::new();
        for name in named {
            let mut held = None;
            if let Some(name) = self.follow(name, &mut held)?.as_name() {
                filters.push(Filter::from_name(name));
            }
        }
        let none = Object::Null;
        let mut chain = Vec::with_capacity(filters.len());
        for (i, filter) in filters.into_iter().enumerate() {
            // `/Crypt` is applied when the object is loaded.
            if filter == Filter::Crypt {
                continue;
            }
            let mut params = Params::default();
            if matches!(filter, Filter::Flate | Filter::Lzw | Filter::Brotli) {
                let (mut held, mut held_one) = (None, None);
                let of_this = match self.follow(dict.get(b"DecodeParms").unwrap_or(&none), &mut held)? {
                    Object::Array(all) => self.follow(all.get(i).unwrap_or(&none), &mut held_one)?,
                    one if i == 0 => one,
                    _ => &none,
                };
                self.read_params(&filter, of_this, &mut params)?;
            }
            chain.push((filter, params));
        }
        Ok(chain)
    }

    /// Sets those of `params` that `filter` reads to what `dict` has for them.
    fn read_params(&self, filter: &Filter, dict: &Object, params: &mut Params) -> Result<(), CosError> {
        let Some(dict) = dict.as_dict() else { return Ok(()) };
        let none = Object::Null;
        let read = |key: &[u8], into: &mut i64| -> Result<(), CosError> {
            let mut held = None;
            if let Some(value) = self.follow(dict.get(key).unwrap_or(&none), &mut held)?.as_int() {
                *into = value;
            }
            Ok(())
        };
        if *filter == Filter::Lzw {
            read(b"EarlyChange", &mut params.early_change)?;
        }
        read(b"Predictor", &mut params.predictor)?;
        if params.predictor != 1 {
            read(b"Colors", &mut params.colors)?;
            read(b"BitsPerComponent", &mut params.bits_per_component)?;
            read(b"Columns", &mut params.columns)?;
        }
        Ok(())
    }
}

/// `raw` decoded by one filter of `chain` after the other, as far as each can, and the first reason why that is not all.
/// `None` when they give more than there is `room` for, or one of them more than [`MAX_DECODED`].
fn decoded_in_steps(chain: &[(Filter, Params)], raw: &[u8], room: &mut usize) -> Option<(Vec<u8>, Option<String>)> {
    if chain.is_empty() {
        *room = room.checked_sub(raw.len()).filter(|_| raw.len() <= MAX_DECODED)?;
    }
    let mut data = Cow::Borrowed(raw);
    let mut damaged = None;
    for step in chain {
        // Nothing is left for the filters after this one.
        if data.is_empty() {
            break;
        }
        let (filter, params) = step;
        let (one, max) = (std::slice::from_ref(step), MAX_DECODED.min(*room));
        let mut made = 0;
        let (decoded, why) = match decode(one, &data, max) {
            Ok(decoded) if is_ended(filter, params, &data) => (decoded, None),
            Ok(decoded) => (decoded, Some(format!("{}: the data stop before their end mark", filter.name()))),
            Err(FilterError::LimitExceeded(_)) => return None,
            Err(why) => {
                // A predictor that fails loses data that were decoded all the same: they are decoded without it to count them.
                if params.predictor != 1 {
                    let plain = [(filter.clone(), Params { predictor: 1, ..params.clone() })];
                    made = decode_tolerant(&plain, &data, max).map_or(0, |(made, _)| made.len());
                }
                match decode_tolerant(one, &data, max) {
                    Ok((decoded, _)) => (decoded, Some(why.to_string())),
                    Err(FilterError::LimitExceeded(_)) => return None,
                    Err(why) => return Some((Vec::new(), Some(why.to_string()))),
                }
            }
        };
        *room -= made.max(decoded.len());
        damaged = damaged.or(why);
        data = Cow::Owned(decoded);
    }
    Some((data.into_owned(), damaged))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ObjRef, PdfString};

    fn dict(pairs: &[(&str, Object)]) -> Dict {
        let mut dict = Dict::new();
        for (key, value) in pairs {
            dict.set(key.as_bytes().to_vec(), value.clone());
        }
        dict
    }

    /// The same as [`Stream::decoded`] gives for a stream that says all of itself, and that it is whole.
    #[test]
    fn a_whole_stream_reads_as_it_decodes() {
        let text = b"BT (Every filter) Tj ET ".repeat(20);
        let predicted = Params { predictor: 12, columns: 4, ..Params::default() };
        let name = |filter: &Filter| Object::name(filter.name());
        let encoded = |filter: &Filter, params: &Params, data: &[u8]| kition_pdf_filters::encode(filter, params, data).unwrap();
        let doc = Document::new_empty();
        let mut streams = vec![Stream::from_raw(Dict::new(), text.clone()), Stream::from_raw(dict(&[("Filter", Object::Null)]), text.clone())];
        for filter in [Filter::Flate, Filter::Lzw, Filter::AsciiHex, Filter::Ascii85, Filter::RunLength] {
            streams.push(Stream::from_raw(dict(&[("Filter", name(&filter))]), encoded(&filter, &Params::default(), &text)));
            let hex = encoded(&Filter::AsciiHex, &Params::default(), &encoded(&filter, &Params::default(), &text));
            let both = Object::Array(vec![Object::name("Crypt"), Object::name("AHx"), name(&filter)]);
            streams.push(Stream::from_raw(dict(&[("Filter", both)]), hex));
        }
        let parms = dict(&[("Predictor", 12.into()), ("Columns", 4.into())]);
        streams.push(Stream::from_raw(
            dict(&[("Filter", name(&Filter::Flate)), ("DecodeParms", parms.clone().into())]),
            encoded(&Filter::Flate, &predicted, &text),
        ));
        streams.push(Stream::from_raw(
            dict(&[
                ("Filter", Object::Array(vec![Object::name("AHx"), name(&Filter::Lzw)])),
                ("DecodeParms", Object::Array(vec![Object::Null, parms.into()])),
            ]),
            encoded(&Filter::AsciiHex, &Params::default(), &encoded(&Filter::Lzw, &predicted, &text)),
        ));
        for stream in streams {
            assert_eq!(stream.decoded().unwrap(), text, "{:?}", stream.dict);
            assert_eq!(doc.data_of(&stream), (text.clone(), None), "{:?}", stream.dict);
            let (enough, mut room) = (text.len() * 4, text.len() * 4);
            assert_eq!(doc.data_within(&stream, &mut room), Some((text.clone(), None)), "{:?}", stream.dict);
            assert!(room <= enough - text.len(), "{room}: {:?}", stream.dict);
            assert_eq!(doc.data_within(&stream, &mut (enough - room - 1)), None, "{:?}", stream.dict);
        }
        // Nothing, whatever it is said to be.
        for filter in [Object::name("FlateDecode"), Object::name("Nonsense"), Object::Ref(ObjRef { num: 99, generation: 0 })] {
            assert_eq!(doc.data_of(&Stream::from_raw(dict(&[("Filter", filter)]), Vec::new())), (Vec::new(), None));
        }
    }

    /// What a dictionary leaves to other objects is read there, and only what a filter needs.
    #[test]
    fn references_in_the_dictionary_are_followed() {
        let text = b"BT (By reference) Tj ET ".repeat(20);
        let predicted = Params { predictor: 12, columns: 4, ..Params::default() };
        let mut doc = Document::new_empty();
        let large = doc.add(Object::String(PdfString::literal(vec![b'x'; 1 << 16])));
        let flate = doc.add(Object::name("FlateDecode"));
        let names = doc.add(Object::Array(vec![flate.into()]));
        let (twelve, four) = (doc.add(Object::Int(12)), doc.add(Object::Int(4)));
        let parms =
            dict(&[("Predictor", twelve.into()), ("Columns", four.into()), ("Other", Object::Array(vec![large.into(); 4096])), ("Colors", 1.into())]);
        let parms = doc.add(parms);
        for (filter, parms) in [(flate, Object::Ref(parms)), (names, Object::Array(vec![parms.into()])), (names, Object::Ref(parms))] {
            let raw = kition_pdf_filters::encode(&Filter::Flate, &predicted, &text).unwrap();
            let stream = Stream::from_raw(dict(&[("Filter", filter.into()), ("DecodeParms", parms)]), raw);
            assert_eq!(doc.data_of(&stream), (text.clone(), None), "{:?}", stream.dict);
        }
    }

    /// The checksum of data that another filter wraps is found too, and data that end early have none.
    #[test]
    fn a_wrong_checksum_is_found_in_every_filter() {
        let doc = Document::new_empty();
        let encoded = |filter: &Filter, data: &[u8]| kition_pdf_filters::encode(filter, &Params::default(), data).unwrap();
        let whole = encoded(&Filter::Flate, b"BT (A checksum) Tj ET");
        let wrong = [&whole[..whole.len() - 1], &[whole[whole.len() - 1] ^ 1]].concat();
        let both = Object::Array(vec![Object::name("ASCIIHexDecode"), Object::name("FlateDecode")]);
        for (data, is_wrong) in [(&whole[..], false), (&wrong, true), (&wrong[..8], false)] {
            let plain = Stream::from_raw(dict(&[("Filter", Object::name("FlateDecode"))]), data.to_vec());
            let wrapped = Stream::from_raw(dict(&[("Filter", both.clone())]), encoded(&Filter::AsciiHex, data));
            assert_eq!((doc.has_wrong_checksum(&plain), doc.has_wrong_checksum(&wrapped)), (is_wrong, is_wrong));
            assert!(!doc.ends_early(&plain) && !doc.ends_early(&wrapped));
        }
        let more = [&wrong[..], &[b' '; 40]].concat();
        for (filter, data) in [(Object::name("FlateDecode"), more.clone()), (both.clone(), encoded(&Filter::AsciiHex, &more))] {
            assert!(doc.ends_early(&Stream::from_raw(dict(&[("Filter", filter)]), data)));
        }
        assert!(!doc.has_wrong_checksum(&Stream::from_raw(Dict::new(), wrong)));
    }

    /// What a filter makes counts although the next one makes nothing of it, also where the filters are read a second way.
    #[test]
    fn what_every_filter_makes_takes_its_room() {
        let mut doc = Document::new_empty();
        // Hexadecimal data that end where they begin.
        let packed = kition_pdf_filters::encode(&Filter::RunLength, &Params::default(), &[b'>'; 1000]).unwrap();
        let wrong = Object::Ref(doc.add(Object::name("Nonsense")));
        for (second, gives, left) in [(Object::name("ASCIIHexDecode"), 0, 1500), (wrong, 1000, 500)] {
            let filters = Object::Array(vec![Object::name("RunLengthDecode"), second]);
            let stream = Stream::from_raw(dict(&[("Filter", filters)]), packed.clone());
            let mut room = 2500;
            let (data, _) = doc.data_within(&stream, &mut room).unwrap();
            assert_eq!((data.len(), room), (gives, left), "{:?}", stream.dict);
            assert_eq!(doc.data_within(&stream, &mut (2500 - left - 1)), None, "{:?}", stream.dict);
        }
    }

    /// What a predictor that is a wrong one, or fails on the way, loses of the data counts, and once: the same filters are
    /// not read a second time. What is read stays what it was.
    #[test]
    fn what_a_predictor_loses_takes_its_room() {
        let mut doc = Document::new_empty();
        // Rows of four bytes, of which the second has a tag that there is not.
        let rows = [[0, b'B', b'T', b' ', b'E'], [9; 5]].concat().repeat(100);
        let packed = kition_pdf_filters::encode(&Filter::Flate, &Params::default(), &rows).unwrap();
        let params = |predictor: i64| dict(&[("Predictor", predictor.into()), ("Columns", 4.into())]);
        let elsewhere = Object::Ref(doc.add(params(7)));
        for (params, gives, left) in [
            (params(7).into(), &b""[..], 1500),
            (params(12).into(), b"BT E", 1500),
            (Object::Array(vec![params(7).into()]), b"", 1500),
            (elsewhere, &rows, 500),
        ] {
            let stream = Stream::from_raw(dict(&[("Filter", Object::name("FlateDecode")), ("DecodeParms", params)]), packed.clone());
            let mut room = 2500;
            let (data, why) = doc.data_within(&stream, &mut room).unwrap();
            assert_eq!((&data[..], room), (gives, left), "{:?}", stream.dict);
            assert!(why.unwrap().to_string().contains("FlateDecode: corrupt data: invalid P"), "{:?}", stream.dict);
            assert_eq!(doc.data_within(&stream, &mut (2500 - left - 1)), None, "{:?}", stream.dict);
        }
        // A filter that cannot be read has nothing to count, whatever predictor it is given.
        let picture = Stream::from_raw(dict(&[("Filter", Object::name("DCTDecode")), ("DecodeParms", params(7).into())]), b"picture".to_vec());
        let (data, why) = doc.data_within(&picture, &mut 10).unwrap();
        assert!(data.is_empty() && why.unwrap().to_string().contains("DCTDecode"));
    }

    /// What can be read, and why there is no more.
    #[test]
    fn a_damaged_stream_gives_what_it_has_and_says_why() {
        let doc = Document::new_empty();
        let read = |filters: &[&str], raw: &[u8]| {
            let filters = filters.iter().map(|name| Object::name(name)).collect();
            let (data, why) = doc.data_of(&Stream::from_raw(dict(&[("Filter", Object::Array(filters))]), raw.to_vec()));
            (data, why.expect("says why").to_string())
        };
        let (data, why) = read(&["FlateDecode"], b"\x78\x9c\x01\x08\x00\xf7\xffBT E");
        assert_eq!(data, b"BT E");
        assert!(why.contains("FlateDecode"), "{why}");
        let cut = Stream::from_raw(dict(&[("Filter", Object::name("FlateDecode"))]), b"\x78\x9c\x01\x08\x00\xf7\xffBT E".to_vec());
        assert_eq!(doc.data_within(&cut, &mut 4).unwrap().0, b"BT E");
        let lzw = kition_pdf_filters::encode(&Filter::Lzw, &Params::default(), &b"BT (Cut) Tj ET ".repeat(9)).unwrap();
        let (data, why) = read(&["LZWDecode"], &lzw[..lzw.len() / 2]);
        assert!(data.starts_with(b"BT (Cut)"), "{data:?}");
        assert!(why.contains("LZWDecode: the data stop before their end mark"), "{why}");
        for (filters, raw, says) in [
            (&["LZWDecode"][..], &[0x20][..], "LZWDecode"),
            (&["RunLengthDecode"], &[0x20], "RunLengthDecode"),
            (&["ASCIIHexDecode"], b"4254zz", "ASCIIHexDecode"),
            (&["ASCIIHexDecode", "LZWDecode"], b"20>", "LZWDecode"),
            (&["DCTDecode"], b"picture", "DCTDecode"),
            (&["Nonsense"], b"data", "Nonsense"),
        ] {
            let (_, why) = read(filters, raw);
            assert!(why.contains(says), "{filters:?}: {why}");
        }
    }
}
