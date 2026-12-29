//! A stamp's own drawing (its normal appearance, ISO 32000-2 §12.5.5) in comment data: XFDF and FDF
//! name a stamp, and only a stamp of ours can be drawn again from its name.
//!
//! - XFDF (ISO 19444-1, `<appearance>`): the `/AP` dictionary as XML in base64. Each object is an element
//!   named by its type (`DICT`, `STREAM`, `ARRAY`, `NAME`, `INT`, `FIXED`, `BOOL`, `STRING`), with its
//!   `KEY` in a dictionary; the bytes of a stream are a `DATA` element's. An object used twice is there
//!   twice: a drawing that uses its parts too often for the limits is left out.
//! - FDF: objects of the file, as in a PDF.

use std::collections::HashMap;
use std::fmt::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use kition_pdf_cos::{Dict, Document, ObjRef, Object, PdfString, Stream};
use roxmltree::Node;

/// How deep the objects of a drawing nest, how many there are and how many bytes they hold, before it
/// is left out, written or read.
const MAX_DEPTH: usize = 32;
const MAX_OBJECTS: usize = 50_000;
const MAX_BYTES: usize = 32 << 20;
/// The nodes of the XML of those objects: each with the text around it, and what is passed over.
const MAX_NODES: u32 = 200_000;

/// Entries of a stream that name what is not of the drawing (the page or the structure it stood in, a
/// layer or another file), or that the stream itself tells. In other dictionaries, as those of the
/// resources, these may be names given to parts of the drawing.
const LEFT_OUT: [&[u8]; 11] =
    [b"Parent", b"P", b"StructParent", b"StructParents", b"OC", b"Metadata", b"PieceInfo", b"AF", b"Ref", b"Length", b"LastModified"];

/// A drawing and everything it draws with.
pub(crate) struct Look {
    /// The form first. A reference in them is a place in this list, until they are in a file.
    objects: Vec<Object>,
}

impl Look {
    /// The normal appearance of the annotation `annotation` of `doc`, of several the one of its state
    /// (`/AS`). `None` when it has none that shows, or one past the limits.
    pub(crate) fn of(doc: &Document, annotation: &Dict) -> Option<Look> {
        let ap = doc.resolve(annotation.get(b"AP")?);
        let mut normal = ap.as_dict()?.reference(b"N");
        if let Object::Dict(states) = doc.resolve(ap.as_dict()?.get(b"N")?).as_ref() {
            normal = states.reference(doc.resolve(annotation.get(b"AS")?).as_name()?);
        }
        let normal = normal?;
        let mut taker = Taker { doc, objects: Vec::new(), places: HashMap::new(), spent: Spent::default() };
        taker.reference(normal, 0)?;
        Look { objects: taker.objects }.of_a_form()
    }

    /// The drawing the text of an `<appearance>` tells of. `None` when it can not be read, or is past the
    /// limits.
    pub(crate) fn from_xfdf(text: &str) -> Option<Look> {
        // Two digits for a byte, four letters for three of those, and room for the rest.
        if text.len() > MAX_BYTES * 4 {
            return None;
        }
        let packed: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let xml = STANDARD.decode(packed).ok()?;
        let xml = String::from_utf8_lossy(&xml);
        let xml = crate::parse_xml(xml.trim_start_matches('\u{FEFF}'), MAX_NODES).ok()?;
        let root = xml.root_element();
        if !is(root, "DICT") || root.attribute("KEY") != Some("AP") {
            return None;
        }
        let normal = root.children().find(|child| is(*child, "STREAM") && child.attribute("KEY") == Some("N"))?;
        // The form is read last and stands first.
        let mut reader = Reader { objects: vec![Object::Null], spent: Spent::default() };
        let form = reader.stream(normal, 0)??;
        *reader.objects.first_mut()? = Object::Stream(form);
        Look { objects: reader.objects }.of_a_form()
    }

    /// Itself when it is a form with a box that is wide and high, and a matrix, if any, that does not
    /// fold it: another shows nothing.
    fn of_a_form(mut self) -> Option<Look> {
        let Object::Stream(form) = self.objects.first()? else { return None };
        let numbers =
            |key: &[u8]| -> Option<Vec<f64>> { self.at(form.dict.get(key)?).as_array()?.iter().map(|side| self.at(side).as_f64()).collect() };
        let [x0, y0, x1, y1] = numbers(b"BBox")?[..] else { return None };
        let area = match form.dict.get(b"Matrix") {
            None => 1.0,
            Some(_) => {
                let [a, b, c, d, _, _] = numbers(b"Matrix")?[..] else { return None };
                a * d - b * c
            }
        };
        if ![x1 - x0, y1 - y0, area].iter().all(|side| side.is_finite() && *side != 0.0) {
            return None;
        }
        if let Some(Object::Stream(form)) = self.objects.first_mut() {
            form.dict.set(b"Type".to_vec(), Object::name("XObject"));
            form.dict.set(b"Subtype".to_vec(), Object::name("Form"));
        }
        Some(self)
    }

    /// The object of the list `object` refers to, or itself.
    fn at<'a>(&'a self, object: &'a Object) -> &'a Object {
        let place = object.as_ref().and_then(|to| usize::try_from(to.num).ok());
        place.map_or(object, |place| self.objects.get(place).unwrap_or(&Object::Null))
    }

    /// The text of an `<appearance>`.
    pub(crate) fn to_xfdf(&self) -> Option<String> {
        let out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<DICT KEY=\"AP\">");
        let mut writer = Writer { look: self, out, spent: Spent::default(), open: Vec::new() };
        writer.object(Some(b"N"), &Object::Ref(ObjRef::new(0, 0)))?;
        writer.out.push_str("</DICT>");
        Some(STANDARD.encode(writer.out))
    }

    /// Puts its objects in `doc` and returns the `/AP` that shows it.
    pub(crate) fn add_to(self, doc: &mut Document) -> Option<Dict> {
        let places: Vec<ObjRef> = self.objects.iter().map(|_| doc.add(Object::Null)).collect();
        for (object, at) in self.objects.into_iter().zip(&places) {
            doc.set(*at, linked(object, &places));
        }
        Some(shown(*places.first()?))
    }

    /// Its objects for a file that numbers them from `first`, and the `/AP` that shows it there.
    pub(crate) fn numbered(self, first: u32) -> Option<(Vec<Object>, Dict)> {
        let count = u32::try_from(self.objects.len()).ok()?;
        let places: Vec<ObjRef> = (first..first.checked_add(count)?).map(|num| ObjRef::new(num, 0)).collect();
        let ap = shown(*places.first()?);
        Some((self.objects.into_iter().map(|object| linked(object, &places)).collect(), ap))
    }
}

/// The `/AP` whose normal appearance is `form`.
fn shown(form: ObjRef) -> Dict {
    let mut ap = Dict::new();
    ap.set(b"N".to_vec(), Object::Ref(form));
    ap
}

/// `object` with what it refers to at `places`.
fn linked(object: Object, places: &[ObjRef]) -> Object {
    let entries = |mut dict: Dict| {
        for value in dict.values_mut() {
            *value = linked(std::mem::replace(value, Object::Null), places);
        }
        dict
    };
    match object {
        Object::Ref(to) => usize::try_from(to.num).ok().and_then(|place| places.get(place)).map_or(Object::Null, |at| Object::Ref(*at)),
        Object::Array(list) => Object::Array(list.into_iter().map(|item| linked(item, places)).collect()),
        Object::Dict(dict) => Object::Dict(entries(dict)),
        Object::Stream(stream) => Object::Stream(Stream { dict: entries(stream.dict), raw: stream.raw }),
        other => other,
    }
}

/// What of the limits is used.
#[derive(Default)]
struct Spent {
    objects: usize,
    bytes: usize,
}

impl Spent {
    /// Counts an object `depth` deep; `None` past the limits.
    fn object(&mut self, depth: usize) -> Option<()> {
        self.objects += 1;
        (self.objects <= MAX_OBJECTS && depth <= MAX_DEPTH).then_some(())
    }

    fn bytes(&mut self, count: usize) -> Option<()> {
        self.bytes = self.bytes.checked_add(count)?;
        (self.bytes <= MAX_BYTES).then_some(())
    }
}

/// Takes a drawing out of a document. Its functions return `None` past the limits.
struct Taker<'a> {
    doc: &'a Document,
    objects: Vec<Object>,
    places: HashMap<ObjRef, u32>,
    spent: Spent,
}

impl Taker<'_> {
    /// The place of the object `of` in the list, where it is put the first time.
    fn reference(&mut self, of: ObjRef, depth: usize) -> Option<u32> {
        if let Some(place) = self.places.get(&of) {
            return Some(*place);
        }
        let place = u32::try_from(self.objects.len()).ok()?;
        self.objects.push(Object::Null);
        self.places.insert(of, place);
        let taken = self.object(&self.doc.get(of), depth)?;
        *self.objects.get_mut(usize::try_from(place).ok()?)? = taken;
        Some(place)
    }

    fn object(&mut self, object: &Object, depth: usize) -> Option<Object> {
        self.spent.object(depth)?;
        Some(match object {
            Object::Ref(to) => Object::Ref(ObjRef::new(self.reference(*to, depth + 1)?, 0)),
            Object::Array(list) => Object::Array(list.iter().map(|item| self.object(item, depth + 1)).collect::<Option<_>>()?),
            Object::Dict(dict) => Object::Dict(self.entries(dict, &[], depth)?),
            Object::Stream(stream) => {
                self.spent.bytes(stream.raw.len())?;
                Object::Stream(Stream { dict: self.entries(&stream.dict, &LEFT_OUT, depth)?, raw: stream.raw.clone() })
            }
            Object::String(text) => {
                self.spent.bytes(text.bytes.len())?;
                object.clone()
            }
            other => other.clone(),
        })
    }

    fn entries(&mut self, dict: &Dict, without: &[&[u8]], depth: usize) -> Option<Dict> {
        let kept = dict.iter().filter(|(key, _)| !without.contains(&key.as_slice()));
        kept.map(|(key, value)| Some((key.clone(), self.object(value, depth + 1)?))).collect()
    }
}

/// Writes a drawing as XML. Its functions return `None` past the limits.
struct Writer<'a> {
    look: &'a Look,
    out: String,
    spent: Spent,
    /// The objects being written, each in the one before: the place in the list of one referred to.
    open: Vec<Option<ObjRef>>,
}

impl Writer<'_> {
    /// Writes `object`, under `key` in a dictionary.
    fn object(&mut self, key: Option<&[u8]>, object: &Object) -> Option<()> {
        self.spent.object(self.open.len())?;
        let of = object.as_ref();
        // What is a part of itself has no end written out.
        if of.is_some() && self.open.contains(&of) {
            return None;
        }
        self.open.push(of);
        let look = self.look;
        let written = self.held(key, look.at(object));
        self.open.pop();
        written
    }

    fn held(&mut self, key: Option<&[u8]>, object: &Object) -> Option<()> {
        let at = key.map(|key| format!(" KEY=\"{}\"", crate::esc(&name_text(key)))).unwrap_or_default();
        let _ = match object {
            // Nothing in a dictionary is no entry; in a list it has its place.
            Object::Null | Object::Ref(_) if key.is_some() => Ok(()),
            Object::Null | Object::Ref(_) => write!(self.out, "<NULL/>"),
            Object::Bool(value) => write!(self.out, "<BOOL{at} VAL=\"{value}\"/>"),
            Object::Int(value) => write!(self.out, "<INT{at} VAL=\"{value}\"/>"),
            Object::Real(value) => write!(self.out, "<FIXED{at} VAL=\"{}\"/>", if value.is_finite() { *value } else { 0.0 }),
            Object::Name(name) => write!(self.out, "<NAME{at} VAL=\"{}\"/>", crate::esc(&name_text(name))),
            Object::String(text) => {
                self.spent.bytes(text.bytes.len())?;
                write!(self.out, "<STRING{at} ENCODING=\"HEX\" VAL=\"{}\"/>", hex(&text.bytes))
            }
            Object::Array(list) => {
                let _ = write!(self.out, "<ARRAY{at}>");
                for item in list {
                    self.object(None, item)?;
                }
                write!(self.out, "</ARRAY>")
            }
            Object::Dict(dict) => {
                let _ = write!(self.out, "<DICT{at}>");
                self.entries(dict)?;
                write!(self.out, "</DICT>")
            }
            Object::Stream(stream) => {
                self.spent.bytes(stream.raw.len())?;
                let _ = write!(self.out, "<STREAM{at}>");
                self.entries(&stream.dict)?;
                write!(self.out, "<DATA MODE=\"RAW\" ENCODING=\"HEX\">{}</DATA></STREAM>", hex(&stream.raw))
            }
        };
        Some(())
    }

    fn entries(&mut self, dict: &Dict) -> Option<()> {
        dict.iter().try_for_each(|(key, value)| self.object(Some(key), value))
    }
}

/// Reads a drawing from XML. The outer `Option` of its functions is `None` past the limits; the inner
/// one for what can not be read, which is passed over as if it was not there.
struct Reader {
    /// The place of the form, and the streams read for it.
    objects: Vec<Object>,
    spent: Spent,
}

impl Reader {
    fn object(&mut self, node: Node, depth: usize) -> Option<Option<Object>> {
        self.spent.object(depth)?;
        let value = node.attribute("VAL").unwrap_or_default();
        let number = || value.trim().parse::<f64>().ok().filter(|number| number.is_finite()).map(Object::Real);
        Some(match node.tag_name().name().to_ascii_uppercase().as_str() {
            "INT" => value.trim().parse().ok().map(Object::Int).or_else(number),
            "FIXED" => number(),
            "BOOL" => Some(Object::Bool(value.trim().eq_ignore_ascii_case("true"))),
            "NAME" => Some(Object::Name(name_bytes(value))),
            "STRING" => {
                let text = if says(node, "ENCODING", "HEX") { unhex(value).map(PdfString::literal) } else { Some(PdfString::text(value)) };
                self.spent.bytes(text.as_ref().map_or(0, |text| text.bytes.len()))?;
                text.map(Object::String)
            }
            "ARRAY" => {
                let mut list = Vec::new();
                for item in node.children().filter(Node::is_element) {
                    // A place in a list counts: what can not be read there is nothing.
                    list.push(self.object(item, depth + 1)?.unwrap_or(Object::Null));
                }
                Some(Object::Array(list))
            }
            "DICT" => Some(Object::Dict(self.entries(node, &[], depth)?)),
            "STREAM" => match self.stream(node, depth)? {
                Some(stream) => {
                    let place = u32::try_from(self.objects.len()).ok()?;
                    self.objects.push(Object::Stream(stream));
                    Some(Object::Ref(ObjRef::new(place, 0)))
                }
                None => None,
            },
            _ => None,
        })
    }

    fn entries(&mut self, node: Node, without: &[&[u8]], depth: usize) -> Option<Dict> {
        let mut dict = Dict::new();
        for child in node.children().filter(|child| child.is_element() && !is(*child, "DATA")) {
            let key = child.attribute("KEY").map(name_bytes).filter(|key| !without.contains(&key.as_slice()));
            if let Some(key) = key
                && let Some(value) = self.object(child, depth + 1)?
            {
                dict.set(key, value);
            }
        }
        Some(dict)
    }

    fn stream(&mut self, node: Node, depth: usize) -> Option<Option<Stream>> {
        let mut dict = self.entries(node, &LEFT_OUT, depth)?;
        let Some(data) = node.children().find(|child| is(*child, "DATA")) else { return Some(None) };
        let text = data.text().unwrap_or_default();
        let plain = says(data, "ENCODING", "ASCII");
        let bytes = if plain { Some(text.as_bytes().to_vec()) } else { unhex(text) };
        let Some(bytes) = bytes else { return Some(None) };
        self.spent.bytes(bytes.len())?;
        // Text, and what is said to be so, is what the filters of the stream give; the rest is the bytes
        // as they are in a file.
        if plain || says(data, "MODE", "FILTERED") {
            dict.remove(b"Filter");
            return Some(Some(Stream::flate(dict, &bytes)));
        }
        Some(Some(Stream::from_raw(dict, bytes)))
    }
}

/// Whether the attribute `name` of `node` is `value`.
fn says(node: Node, name: &str, value: &str) -> bool {
    node.attribute(name).is_some_and(|said| said.eq_ignore_ascii_case(value))
}

fn is(node: Node, tag: &str) -> bool {
    node.is_element() && node.tag_name().name().eq_ignore_ascii_case(tag)
}

/// A name as text: a byte that is no plain character is `#` and two digits, as a PDF file has it (names
/// in East Asian files are often not UTF-8).
fn name_text(name: &[u8]) -> String {
    let mut out = String::with_capacity(name.len());
    for &byte in name {
        if byte == b'#' || !(0x20..0x7F).contains(&byte) {
            let _ = write!(out, "#{byte:02X}");
        } else {
            out.push(char::from(byte));
        }
    }
    out
}

fn name_bytes(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let escaped = (byte == b'#').then(|| bytes.get(at + 1..at + 3).and_then(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok()));
        match escaped.flatten() {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(byte);
                at += 1;
            }
        }
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        for digit in [byte >> 4, byte & 15] {
            out.push(char::from(if digit < 10 { b'0' + digit } else { b'A' + digit - 10 }));
        }
    }
    out
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let mut digits = text.bytes().filter(|byte| !byte.is_ascii_whitespace()).map(|byte| char::from(byte).to_digit(16));
    let mut out = Vec::with_capacity(text.len() / 2);
    while let Some(high) = digits.next() {
        out.push(u8::try_from(high? * 16 + digits.next()??).ok()?);
    }
    Some(out)
}
