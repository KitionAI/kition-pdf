//! Fonts the document names and does not hold. PDF/A wants the program of every font text is drawn
//! with in the file (ISO 19005-2 §6.2.11.4), so [`embed`] writes in what the text is drawn with
//! already: the glyphs of the face that stands in, at the advances the text has. The page looks as
//! before, the text stays text, and the content streams are not touched.
//!
//! Left as they are, and still reported: composite fonts, and a font whose text uses a character the
//! stand-in has no glyph for, which would draw nothing.

use std::collections::{BTreeMap, HashMap};

use kition_pdf_cos::{CosError, Dict, Document, ObjRef, Object, Stream, serialize};
use kition_pdf_fonts::{ProgramGlyph, StandIn, bounds, type1c};

use crate::{objects, page_content};

/// The character codes drawn with a font.
type Codes = [bool; 256];

/// How deep a font dictionary is followed when its references are written out.
const DEPTH: usize = 6;

/// Where a font's dictionary is.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Place {
    /// An object of its own.
    Object(ObjRef),
    /// Written into the resources that name it (these bytes), maybe in many of them.
    Written(Vec<u8>),
}

struct Font {
    dict: Dict,
    codes: Codes,
}

/// The part `key` of `of`, whether it is written there or referred to.
fn part(doc: &Document, of: &Dict, key: &[u8]) -> Option<Dict> {
    of.get(key).map(|o| doc.resolve(o)).and_then(|o| o.as_dict().cloned())
}

/// Whether the descriptor of `d`, a font or a descendant font, has a font program.
pub(crate) fn has_program(doc: &Document, d: &Dict) -> bool {
    part(doc, d, b"FontDescriptor").is_some_and(|fd| fd.contains(b"FontFile") || fd.contains(b"FontFile2") || fd.contains(b"FontFile3"))
}

/// Whether `d` is a simple font whose glyphs are not in the file.
fn is_missing(doc: &Document, d: &Dict) -> bool {
    matches!(d.name(b"Subtype"), Some(b"Type1" | b"MMType1" | b"TrueType")) && d.contains(b"BaseFont") && !has_program(doc, d)
}

fn bytes(o: &Object) -> Vec<u8> {
    let mut out = Vec::new();
    serialize(o, &mut out);
    out
}

/// The codes `content` shows with each font name.
fn shown(content: &[u8]) -> HashMap<Vec<u8>, Codes> {
    let mut out: HashMap<Vec<u8>, Codes> = HashMap::new();
    let mut font: Option<Vec<u8>> = None;
    let mut saved = Vec::new();
    for op in kition_pdf_content::parse(content).ops {
        let strings: Vec<&Object> = match op.op.as_slice() {
            b"q" => {
                saved.push(font.clone());
                continue;
            }
            b"Q" => {
                font = saved.pop().unwrap_or(font);
                continue;
            }
            b"Tf" => {
                font = op.name(0).map(<[u8]>::to_vec);
                continue;
            }
            b"Tj" | b"'" | b"\"" => op.operands.last().into_iter().collect(),
            b"TJ" => op.operands.first().and_then(Object::as_array).into_iter().flatten().collect(),
            _ => continue,
        };
        let Some(name) = &font else { continue };
        let codes = out.entry(name.clone()).or_insert([false; 256]);
        for text in strings.into_iter().filter_map(Object::as_string) {
            text.bytes.iter().for_each(|code| codes[usize::from(*code)] = true);
        }
    }
    out
}

/// Every simple font without a program, with the codes the pages, forms and appearances that name
/// it show.
fn missing(doc: &Document) -> BTreeMap<Place, Font> {
    let objs = objects(doc);
    let mut found: BTreeMap<Place, Font> = BTreeMap::new();
    for (r, o) in &objs {
        if let Object::Dict(d) = &**o
            && is_missing(doc, d)
        {
            found.insert(Place::Object(*r), Font { dict: d.clone(), codes: [false; 256] });
        }
    }
    let mut holder = |dict: &Dict, content: &dyn Fn() -> Vec<u8>| {
        let Some(fonts) = part(doc, dict, b"Resources").and_then(|resources| part(doc, &resources, b"Font")) else { return };
        let named: Vec<(&Vec<u8>, Place, Dict)> = fonts
            .iter()
            .filter_map(|(name, font)| match font {
                Object::Ref(r) => part(doc, &fonts, name).map(|d| (name, Place::Object(*r), d)),
                Object::Dict(d) => Some((name, Place::Written(bytes(font)), d.clone())),
                _ => None,
            })
            .filter(|(_, _, d)| is_missing(doc, d))
            .collect();
        if named.is_empty() {
            return;
        }
        let shown = shown(&content());
        for (name, place, dict) in named {
            let Some(codes) = shown.get(name) else { continue };
            let font = found.entry(place).or_insert_with(|| Font { dict, codes: [false; 256] });
            font.codes.iter_mut().zip(codes).for_each(|(has, more)| *has |= more);
        }
    };
    for page in kition_pdf_model::pages(doc) {
        holder(&page.dict, &|| page_content(doc, &page.dict));
    }
    for (_, o) in &objs {
        if let Object::Stream(s) = &**o {
            holder(&s.dict, &|| s.decoded().unwrap_or_default());
        }
    }
    found
}

/// `o` with what it refers to in place of its references; streams are left out.
fn written_out(doc: &Document, o: &Object, depth: usize) -> Object {
    match o {
        _ if depth == 0 => Object::Null,
        Object::Ref(_) => match &*doc.resolve(o) {
            Object::Ref(_) => Object::Null,
            found => written_out(doc, found, depth - 1),
        },
        Object::Array(items) => Object::Array(items.iter().map(|item| written_out(doc, item, depth - 1)).collect()),
        Object::Dict(dict) => {
            let mut out = Dict::new();
            for (key, value) in dict.iter() {
                out.set(key.clone(), written_out(doc, value, depth - 1));
            }
            Object::Dict(out)
        }
        Object::Stream(_) => Object::Null,
        plain => plain.clone(),
    }
}

/// The fonts of `found` the document can hold, with what stands in for each: every character the
/// text shows has a glyph.
fn fitting(doc: &Document, found: BTreeMap<Place, Font>, stand_in: impl Fn(&[u8]) -> Option<StandIn>) -> Vec<(Place, Font, Option<StandIn>)> {
    let whole = |font: &Font, face: &StandIn| {
        (0..=u8::MAX).filter(|code| font.codes[usize::from(*code)]).all(|code| face.glyphs.iter().any(|(has, _)| *has == code))
    };
    found
        .into_iter()
        .map(|(place, font)| {
            let face = stand_in(&bytes(&written_out(doc, &Object::Dict(font.dict.clone()), DEPTH)));
            let face = face.filter(|face| whole(&font, face));
            (place, font, face)
        })
        .collect()
}

/// The names of the fonts [`embed`] would write into the document. A name some of whose fonts have
/// to stay as they are is not among them.
pub(crate) fn embeddable(doc: &Document, stand_in: impl Fn(&[u8]) -> Option<StandIn>) -> Vec<String> {
    let (can, cannot): (Vec<_>, Vec<_>) = fitting(doc, missing(doc), stand_in).into_iter().partition(|(_, _, face)| face.is_some());
    let name = |(_, font, _): &(Place, Font, Option<StandIn>)| crate::font_name(&font.dict);
    let stay: Vec<String> = cannot.iter().map(name).collect();
    can.iter().map(name).filter(|name| !stay.contains(name)).collect()
}

/// Writes a program into the document for each simple font it names and does not hold, and answers
/// how many. `stand_in` is what text is drawn with when a file lacks its font: it takes the font's
/// dictionary as a file has it, without references.
pub fn embed(doc: &mut Document, stand_in: impl Fn(&[u8]) -> Option<StandIn>) -> Result<usize, CosError> {
    let mut written: HashMap<Vec<u8>, ObjRef> = HashMap::new();
    let mut count = 0;
    for (place, font, face) in fitting(doc, missing(doc), stand_in) {
        let Some(face) = face else { continue };
        let dict = Object::Dict(with_program(doc, &font, face));
        match place {
            Place::Object(r) => doc.set(r, dict),
            Place::Written(as_written) => {
                written.insert(as_written, doc.add(dict));
            }
        }
        count += 1;
    }
    if !written.is_empty() {
        for (r, o) in objects(doc) {
            if let Some(changed) = referring(&o, &written) {
                doc.set(r, changed);
            }
        }
    }
    Ok(count)
}

/// `o` with a reference in place of each font written into it that `fonts` has; `None` without one.
fn referring(o: &Object, fonts: &HashMap<Vec<u8>, ObjRef>) -> Option<Object> {
    let within = |dict: &Dict| {
        let changed: Vec<(Vec<u8>, Object)> = dict.iter().filter_map(|(key, value)| Some((key.clone(), referring(value, fonts)?))).collect();
        (!changed.is_empty()).then(|| {
            let mut dict = dict.clone();
            for (key, value) in changed {
                dict.set(key, value);
            }
            dict
        })
    };
    match o {
        Object::Dict(dict) if dict.contains(b"BaseFont") => fonts.get(&bytes(o)).map(|r| Object::Ref(*r)),
        Object::Dict(dict) => within(dict).map(Object::Dict),
        Object::Stream(stream) => within(&stream.dict).map(|dict| {
            let mut stream = stream.clone();
            stream.dict = dict;
            Object::Stream(stream)
        }),
        Object::Array(items) => {
            let changed: Vec<Option<Object>> = items.iter().map(|item| referring(item, fonts)).collect();
            changed
                .iter()
                .any(Option::is_some)
                .then(|| Object::Array(items.iter().zip(changed).map(|(item, changed)| changed.unwrap_or_else(|| item.clone())).collect()))
        }
        _ => None,
    }
}

/// The dictionary of `font` with the program of `face` in the document.
fn with_program(doc: &mut Document, font: &Font, face: StandIn) -> Dict {
    // A glyph a name: a code whose glyph has another advance under the same name gets one of its
    // own, when the text shows it. (A code nothing shows may have no advance at all.)
    let mut glyphs: Vec<ProgramGlyph> = Vec::new();
    let mut names: Vec<(u8, String)> = Vec::new();
    let mut widths = [0.0; 256];
    let mut own_names = face.symbolic;
    for (code, mut glyph) in face.glyphs {
        match glyphs.iter().find(|has| has.name == glyph.name).map(|has| has.width) {
            Some(width) if (width - glyph.width).abs() < 0.5 => {}
            Some(_) if !font.codes[usize::from(code)] => continue,
            Some(_) => {
                glyph.name = format!("{}.c{code:02x}", glyph.name);
                own_names = true;
                glyphs.push(glyph.clone());
            }
            None => glyphs.push(glyph.clone()),
        }
        widths[usize::from(code)] = glyph.width;
        names.push((code, glyph.name));
    }
    let program = type1c(&face.name, &glyphs);
    let name = format!("{}+{}", tag(&program), face.name);
    // The name in the program is the font's, as the dictionary has it.
    let program = type1c(&name, &glyphs);
    let mut stream = Dict::new();
    stream.set(b"Subtype".to_vec(), Object::name("Type1C"));
    let program = doc.add(Object::Stream(Stream::flate(stream, &program)));

    let bbox = bounds(&glyphs);
    let height = |code: u8| {
        let glyph = names.iter().find(|(c, _)| *c == code).and_then(|(_, name)| glyphs.iter().find(|glyph| glyph.name == *name));
        glyph.map(|glyph| i64::from(bounds([glyph])[3]))
    };
    // ISO 32000-2, table 121: a font is symbolic (4) or not (32), never both.
    let flags = [(face.fixed_pitch, 1), (face.serif, 2), (face.symbolic, 4), (!face.symbolic, 32), (face.italic, 64)];
    let flags = flags.iter().filter(|(has, _)| *has).map(|(_, flag)| flag).sum();
    let mut descriptor = Dict::new();
    descriptor.set(b"Type".to_vec(), Object::name("FontDescriptor"));
    descriptor.set(b"FontName".to_vec(), Object::name(&name));
    descriptor.set(b"Flags".to_vec(), Object::Int(flags));
    descriptor.set(b"FontBBox".to_vec(), Object::Array(bbox.iter().map(|v| Object::Int(i64::from(*v))).collect()));
    descriptor.set(b"ItalicAngle".to_vec(), Object::Int(if face.italic { -12 } else { 0 }));
    descriptor.set(b"Ascent".to_vec(), Object::Int(height(b'd').unwrap_or(i64::from(bbox[3]))));
    descriptor.set(b"Descent".to_vec(), Object::Int(i64::from(bbox[1])));
    descriptor.set(b"CapHeight".to_vec(), Object::Int(height(b'H').unwrap_or(i64::from(bbox[3]))));
    descriptor.set(b"StemV".to_vec(), Object::Int(if face.bold { 140 } else { 80 }));
    descriptor.set(b"FontFile3".to_vec(), Object::Ref(program));

    let mut dict = font.dict.clone();
    dict.set(b"Type".to_vec(), Object::name("Font"));
    dict.set(b"Subtype".to_vec(), Object::name("Type1"));
    dict.set(b"BaseFont".to_vec(), Object::name(&name));
    // The encoding stays when it is one every reader knows by its name, and is written out when not.
    let known = dict.get(b"Encoding").is_some_and(|encoding| doc.resolve(encoding).as_name().is_some());
    if own_names || !known {
        let mut differences = Vec::new();
        let mut next = None;
        for (code, name) in &names {
            if next != Some(*code) {
                differences.push(Object::Int(i64::from(*code)));
            }
            differences.push(Object::Name(name.clone().into_bytes()));
            next = code.checked_add(1);
        }
        let mut encoding = Dict::new();
        encoding.set(b"Type".to_vec(), Object::name("Encoding"));
        encoding.set(b"Differences".to_vec(), Object::Array(differences));
        dict.set(b"Encoding".to_vec(), Object::Dict(encoding));
    }
    let (first, last) = (names.first().map_or(0, |(code, _)| *code), names.last().map_or(0, |(code, _)| *code));
    dict.set(b"FirstChar".to_vec(), Object::Int(i64::from(first)));
    dict.set(b"LastChar".to_vec(), Object::Int(i64::from(last)));
    let advances = widths[usize::from(first)..=usize::from(last)].iter().map(|w| Object::Real(*w)).collect();
    dict.set(b"Widths".to_vec(), Object::Array(advances));
    dict.set(b"FontDescriptor".to_vec(), Object::Ref(doc.add(Object::Dict(descriptor))));
    dict
}

/// The six letters before the name of a font that holds some of a face's glyphs, from its contents
/// (FNV-1a, the same on every machine).
fn tag(program: &[u8]) -> String {
    let mut rest = program.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3));
    (0..6)
        .map(|_| {
            let letter = (rest % 26) as u8;
            rest /= 26;
            char::from(b'A' + letter)
        })
        .collect()
}
