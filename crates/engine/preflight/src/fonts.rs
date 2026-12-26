//! Fonts the document names and does not hold. PDF/A wants the program of every font text is drawn
//! with in the file (ISO 19005-2 §6.2.11.4), so [`embed`] writes in what the text is drawn with
//! already: the glyphs of the face that stands in, at the advances the text has. The page looks as
//! before, the text stays text, and the content streams are not touched.
//!
//! Left as they are, and still reported: composite fonts, a font whose text uses a character the
//! stand-in has no glyph for, which would draw nothing, and one of which it is not known what is drawn
//! with it (a graphics state sets it).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use kition_pdf_cos::{CosError, Dict, Document, ObjRef, Object, Stream, serialize};
use kition_pdf_fonts::pdf::{Metrics, glyph_unicode};
use kition_pdf_fonts::{ProgramGlyph, Signs, StandIn, bounds, type1c};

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

/// What `dict` is (its `Subtype`), whether that is written there or referred to.
fn kind(doc: &Document, dict: &Dict) -> Option<Vec<u8>> {
    dict.get(b"Subtype").and_then(|o| doc.resolve(o).as_name().map(<[u8]>::to_vec))
}

/// Whether the descriptor of `d`, a font or a descendant font, has a font program: one that is there
/// and can be read, not a reference to nothing or a stream of nothing.
pub(crate) fn has_program(doc: &Document, d: &Dict) -> bool {
    let program = |o: &Object| matches!(&*doc.resolve(o), Object::Stream(program) if program.has_data());
    part(doc, d, b"FontDescriptor")
        .is_some_and(|fd| [&b"FontFile"[..], b"FontFile2", b"FontFile3"].into_iter().any(|key| fd.get(key).is_some_and(program)))
}

/// Whether `d` is a simple font whose glyphs are not in the file.
fn is_missing(doc: &Document, d: &Dict) -> bool {
    matches!(kind(doc, d).as_deref(), Some(b"Type1" | b"MMType1" | b"TrueType")) && d.contains(b"BaseFont") && !has_program(doc, d)
}

fn bytes(o: &Object) -> Vec<u8> {
    let mut out = Vec::new();
    serialize(o, &mut out);
    out
}

/// The codes a content stream shows.
struct Shown {
    /// With each font it names.
    named: HashMap<Vec<u8>, Codes>,
    /// Before it names one, with the font of what draws it.
    before: Option<Codes>,
}

/// The codes `content` shows.
fn shown(content: &[u8]) -> Shown {
    let mut out = Shown { named: HashMap::new(), before: None };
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
        let codes = match &font {
            Some(name) => out.named.entry(name.clone()).or_insert([false; 256]),
            None => out.before.get_or_insert([false; 256]),
        };
        for text in strings.into_iter().filter_map(Object::as_string) {
            text.bytes.iter().for_each(|code| codes[usize::from(*code)] = true);
        }
    }
    out
}

/// The font `o` is in resources or a graphics state, when it is a simple one whose glyphs are not in
/// the file.
fn missing_font(doc: &Document, o: &Object) -> Option<(Place, Dict)> {
    let place = match o {
        Object::Ref(r) => Place::Object(*r),
        Object::Dict(_) => Place::Written(bytes(o)),
        _ => return None,
    };
    let dict = doc.resolve(o).as_dict()?.clone();
    is_missing(doc, &dict).then_some((place, dict))
}

/// Every dictionary written in `o`, `o` itself first.
fn dicts<'a>(o: &'a Object, out: &mut Vec<&'a Dict>) {
    match o {
        Object::Dict(dict) => {
            out.push(dict);
            dict.iter().for_each(|(_, value)| dicts(value, out));
        }
        Object::Stream(stream) => stream.dict.iter().for_each(|(_, value)| dicts(value, out)),
        Object::Array(items) => items.iter().for_each(|item| dicts(item, out)),
        _ => {}
    }
}

/// The font a graphics state sets (`/Font [font size]`), when `dict` is one. Resources have a
/// dictionary there, by name.
fn set_by_state(doc: &Document, dict: &Dict) -> Option<(Place, Dict)> {
    let font = doc.resolve(dict.get(b"Font")?);
    missing_font(doc, font.as_array()?.first()?)
}

/// Something with content that shows text.
struct Holder<'a> {
    /// Its resources' missing fonts, by name.
    missing: HashMap<Vec<u8>, Place>,
    /// Its resources' other fonts.
    others: BTreeSet<Vec<u8>>,
    /// Whether what draws it lends it a font, and resources it lacks: a form, a glyph of a Type 3 font.
    lent: bool,
    content: Box<dyn Fn() -> Vec<Vec<u8>> + 'a>,
}

/// What `dict` is as a [`Holder`]: one whose content is worth a look. The missing fonts of its resources
/// go into `found`.
fn holder<'a>(
    doc: &Document,
    dict: &Dict,
    lent: bool,
    content: Box<dyn Fn() -> Vec<Vec<u8>> + 'a>,
    found: &mut BTreeMap<Place, Font>,
) -> Option<Holder<'a>> {
    let mut holder = Holder { missing: HashMap::new(), others: BTreeSet::new(), lent, content };
    let fonts = part(doc, dict, b"Resources").and_then(|resources| part(doc, &resources, b"Font")).unwrap_or_default();
    for (name, font) in fonts.iter() {
        let Some((place, dict)) = missing_font(doc, font) else {
            holder.others.insert(name.clone());
            continue;
        };
        found.entry(place.clone()).or_insert_with(|| Font { dict, codes: [false; 256] });
        holder.missing.insert(name.clone(), place);
    }
    (lent || !holder.missing.is_empty()).then_some(holder)
}

/// What in the document has content that may show text in a missing font: pages, forms and appearances,
/// and the glyphs of Type 3 fonts. The missing fonts of their resources go into `found`.
fn holders<'a>(
    doc: &'a Document,
    objs: &'a [(ObjRef, std::sync::Arc<Object>)],
    pages: &'a [kition_pdf_model::Page],
    found: &mut BTreeMap<Place, Font>,
) -> Vec<Holder<'a>> {
    let mut out = Vec::new();
    for page in pages {
        out.extend(holder(doc, &page.dict, false, Box::new(move || vec![page_content(doc, &page.dict)]), found));
    }
    for (_, o) in objs {
        if let Object::Stream(s) = &**o {
            let form = kind(doc, &s.dict).as_deref() == Some(b"Form");
            out.extend(holder(doc, &s.dict, form, Box::new(move || vec![s.decoded().unwrap_or_default()]), found));
        }
        let mut written = Vec::new();
        dicts(o, &mut written);
        for font in written.into_iter().filter(|dict| kind(doc, dict).as_deref() == Some(b"Type3")) {
            let glyphs = move || {
                let glyphs = part(doc, font, b"CharProcs").unwrap_or_default();
                // Many names may stand for one glyph.
                let mut read = BTreeSet::new();
                let mut contents = Vec::new();
                for (_, glyph) in glyphs.iter() {
                    if matches!(glyph, Object::Ref(r) if !read.insert(*r)) {
                        continue;
                    }
                    if let Object::Stream(s) = &*doc.resolve(glyph) {
                        contents.extend(s.decoded().ok());
                    }
                }
                contents
            };
            out.extend(holder(doc, font, true, Box::new(glyphs), found));
        }
    }
    out
}

/// The names of the fonts that forms and glyphs of Type 3 fonts draw with and that their own resources
/// lack: what draws them lends them.
pub(crate) fn borrowed(doc: &Document) -> BTreeSet<Vec<u8>> {
    let (objs, pages) = (objects(doc), kition_pdf_model::pages(doc));
    let mut out = BTreeSet::new();
    for holder in holders(doc, &objs, &pages, &mut BTreeMap::new()).iter().filter(|holder| holder.lent) {
        for content in (holder.content)() {
            let lacks = |name: &Vec<u8>| !holder.missing.contains_key(name) && !holder.others.contains(name);
            out.extend(shown(&content).named.into_keys().filter(lacks));
        }
    }
    out
}

/// Every simple font without a program, with the codes the pages, forms, appearances and glyphs that
/// draw with it show. Where that is not known it is every code.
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
    let pages = kition_pdf_model::pages(doc);
    let holders = holders(doc, &objs, &pages, &mut found);
    let mut written = Vec::new();
    objs.iter().for_each(|(_, o)| dicts(o, &mut written));
    for (place, dict) in written.into_iter().filter_map(|dict| set_by_state(doc, dict)) {
        found.entry(place).or_insert_with(|| Font { dict, codes: [false; 256] }).codes = [true; 256];
    }
    if found.is_empty() {
        return found;
    }

    // What content lacks in its own resources is looked for in those of what draws it. Which that is is
    // not followed: every font of the name counts.
    let mut by_name: HashMap<&Vec<u8>, BTreeSet<&Place>> = HashMap::new();
    for (name, place) in holders.iter().flat_map(|holder| &holder.missing) {
        by_name.entry(name).or_default().insert(place);
    }
    let mut add = |place: &Place, codes: &Codes| {
        if let Some(font) = found.get_mut(place) {
            font.codes.iter_mut().zip(codes).for_each(|(has, more)| *has |= more);
        }
    };
    let mut before = [false; 256];
    for holder in &holders {
        for shown in (holder.content)().iter().map(|content| shown(content)) {
            for (name, codes) in &shown.named {
                if let Some(place) = holder.missing.get(name) {
                    add(place, codes);
                } else if holder.lent && !holder.others.contains(name) {
                    by_name.get(name).into_iter().flatten().copied().for_each(|place| add(place, codes));
                }
            }
            if let Some(codes) = shown.before.filter(|_| holder.lent) {
                before.iter_mut().zip(codes).for_each(|(has, more)| *has |= more);
            }
        }
    }
    for font in found.values_mut() {
        font.codes.iter_mut().zip(before).for_each(|(has, more)| *has |= more);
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

/// A character code with the glyph it is given in the program.
struct Named {
    code: u8,
    glyph: ProgramGlyph,
    /// The name of its glyph in the face, when the program has it under one of its own.
    was: Option<String>,
}

/// The glyphs of `face` as the program of `font` has them. A name stands for one glyph: a code whose
/// glyph has another advance under the same name gets a name of its own, when the text shows it. (A
/// code nothing shows may have no advance at all, and is left out.)
fn named(font: &Font, face: &StandIn) -> Vec<Named> {
    let mut out: Vec<Named> = Vec::new();
    for (code, glyph) in &face.glyphs {
        let mut glyph = glyph.clone();
        let same = out.iter().find(|has| has.glyph.name == glyph.name).map(|has| has.glyph.width);
        let mut was = None;
        if same.is_some_and(|width| (width - glyph.width).abs() >= 0.5) {
            if !font.codes[usize::from(*code)] {
                continue;
            }
            let own = format!("{}.c{code:02x}", glyph.name);
            was = Some(std::mem::replace(&mut glyph.name, own));
        }
        out.push(Named { code: *code, glyph, was });
    }
    out
}

/// The character map of `font`: empty for a font without one, `None` for one that cannot be read.
fn own_map(doc: &Document, font: &Font) -> Option<Vec<u8>> {
    let Some(map) = font.dict.get(b"ToUnicode") else { return Some(Vec::new()) };
    match &*doc.read_value(map).ok()? {
        Object::Null => Some(Vec::new()),
        Object::Stream(map) => doc.check_whole(map).and_then(|()| map.decoded_strict()).ok(),
        _ => None,
    }
}

/// What says how the text of a font is read once its program is in the file.
enum Map {
    /// What the document has: a map, or the names of the glyphs.
    AsItIs,
    /// This map: the one the document has, with the characters added that it does not name.
    With(Vec<u8>),
}

/// The map `font` needs to be read as before with the glyphs `names`. `None` when that is not known (its
/// own map cannot be read, or the name of a glyph says nothing): the font stays as it is.
fn map_for(doc: &Document, font: &Font, symbolic: bool, names: &[Named]) -> Option<Map> {
    // A reader finds a character by the name of its glyph. A name made up here tells it nothing, and
    // those of a font of signs mean what they mean by the name of the font, which is another now.
    if !symbolic && names.iter().all(|named| named.was.is_none()) {
        return Some(Map::AsItIs);
    }
    let own = own_map(doc, font)?;
    let told = Metrics::from_dict(doc, &font.dict);
    let signs = font.dict.name(b"BaseFont").and_then(Signs::named);
    let mut lacking: Vec<(u8, char)> = Vec::new();
    for named in names.iter().filter(|named| told.mapped_text_of(u32::from(named.code)).is_none()) {
        let name = named.was.as_ref().unwrap_or(&named.glyph.name);
        match signs.map_or_else(|| glyph_unicode(name), |signs| signs.glyph_unicode(name)) {
            Some(c) => lacking.push((named.code, c)),
            None if named.was.is_some() => return None,
            None => {}
        }
    }
    Some(if lacking.is_empty() { Map::AsItIs } else { Map::With(with_characters(&own, &lacking)) })
}

/// The fonts of `found` the document can hold, with what stands in for each: every character the
/// text shows has a glyph, and is still read as the one it was.
fn fitting(doc: &Document, found: BTreeMap<Place, Font>, stand_in: impl Fn(&[u8]) -> Option<StandIn>) -> Vec<(Place, Font, Option<StandIn>)> {
    let whole = |font: &Font, face: &StandIn| {
        (0..=u8::MAX).filter(|code| font.codes[usize::from(*code)]).all(|code| face.glyphs.iter().any(|(has, _)| *has == code))
    };
    found
        .into_iter()
        .map(|(place, font)| {
            let face = stand_in(&bytes(&written_out(doc, &Object::Dict(font.dict.clone()), DEPTH)));
            let face = face.filter(|face| whole(&font, face)).filter(|face| map_for(doc, &font, face.symbolic, &named(&font, face)).is_some());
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
    let program_names = named(font, &face);
    let own_names = program_names.iter().any(|named| named.was.is_some());
    let map = map_for(doc, font, face.symbolic, &program_names);
    let mut glyphs: Vec<ProgramGlyph> = Vec::new();
    let mut names: Vec<(u8, String)> = Vec::new();
    let mut widths = [0.0; 256];
    for Named { code, glyph, .. } in program_names {
        widths[usize::from(code)] = glyph.width;
        names.push((code, glyph.name.clone()));
        if !glyphs.iter().any(|has| has.name == glyph.name) {
            glyphs.push(glyph);
        }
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
    if own_names || face.symbolic || !known {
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
    if let Some(Map::With(map)) = map {
        let map = Object::Stream(Stream::flate(Dict::new(), &map));
        dict.set(b"ToUnicode".to_vec(), Object::Ref(doc.add(map)));
    }
    let (first, last) = (names.first().map_or(0, |(code, _)| *code), names.last().map_or(0, |(code, _)| *code));
    dict.set(b"FirstChar".to_vec(), Object::Int(i64::from(first)));
    dict.set(b"LastChar".to_vec(), Object::Int(i64::from(last)));
    let advances = widths[usize::from(first)..=usize::from(last)].iter().map(|w| Object::Real(*w)).collect();
    dict.set(b"Widths".to_vec(), Object::Array(advances));
    dict.set(b"FontDescriptor".to_vec(), Object::Ref(doc.add(Object::Dict(descriptor))));
    dict
}

/// The character map (ISO 32000-2, 9.10.3) `own` with the characters `lacking` in it too, all else as
/// it is; one with those alone where `own` is empty.
fn with_characters(own: &[u8], lacking: &[(u8, char)]) -> Vec<u8> {
    let lines: Vec<String> = lacking
        .iter()
        .map(|(code, c)| {
            let units: String = c.encode_utf16(&mut [0; 2]).iter().map(|unit| format!("{unit:04X}")).collect();
            format!("<{code:02X}> <{units}>\n")
        })
        .collect();
    // At most 100 in a block.
    let named: String = lines.chunks(100).map(|block| format!("{} beginbfchar\n{}endbfchar\n", block.len(), block.concat())).collect();
    if own.is_empty() {
        let out = format!(
            "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
             /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
             /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n{named}\
             endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n"
        );
        return out.into_bytes();
    }
    // Before what the map names itself, wherever that ends.
    let ranges = b"endcodespacerange";
    let at = own.windows(ranges.len()).rposition(|w| w == ranges).map_or(0, |at| at + ranges.len());
    let (head, rest) = own.split_at(at);
    [head, b"\n", named.as_bytes(), rest].concat()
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
