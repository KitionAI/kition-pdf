//! The data of a stream as far as they can be read, and why they are not all there: for what is made of a
//! document without being written back to it (an export), which holds all that can be read and says what it lacks.

use std::borrow::Cow;
use std::sync::Arc;

use kition_pdf_filters::{Filter, Params, decode, decode_tolerant, is_ended};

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
        if stream.raw.is_empty() {
            return (Vec::new(), None);
        }
        let cut = self.check_whole(stream).err();
        let chain = match self.filters_of(&stream.dict) {
            Ok(chain) => chain,
            Err(why) => return (stream.decoded().unwrap_or_default(), cut.or(Some(why))),
        };
        if chain.is_empty() {
            return match stream.decoded() {
                Ok(data) => (data, cut),
                Err(why) => (Vec::new(), cut.or(Some(why))),
            };
        }
        let (mut data, damaged) = decoded_in_steps(&chain, &stream.raw);
        // The filter a reference names may be a wrong one.
        if data.is_empty() && damaged.is_some() {
            data = stream.decoded().unwrap_or_default();
        }
        (data, cut.or(damaged.map(CosError::Filter)))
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
fn decoded_in_steps(chain: &[(Filter, Params)], raw: &[u8]) -> (Vec<u8>, Option<String>) {
    let mut data = Cow::Borrowed(raw);
    let mut damaged = None;
    for step in chain {
        // Nothing is left for the filters after this one.
        if data.is_empty() {
            break;
        }
        let (filter, params) = step;
        let one = std::slice::from_ref(step);
        let (decoded, partial) = match decode_tolerant(one, &data, MAX_DECODED) {
            Ok(decoded) => decoded,
            Err(why) => return (Vec::new(), Some(why.to_string())),
        };
        let why = if partial {
            decode(one, &data, MAX_DECODED).err().map(|why| why.to_string())
        } else {
            (!is_ended(filter, params, &data)).then(|| format!("{}: the data stop before their end mark", filter.name()))
        };
        damaged = damaged.or(why);
        data = Cow::Owned(decoded);
    }
    (data.into_owned(), damaged)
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
