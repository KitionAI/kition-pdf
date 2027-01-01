//! kition-pdf-model — typed views over the PDF object graph (L2). See the README.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use kition_pdf_cos::{Dict, Document, ObjRef, Object};

/// A colour as a PDF holds it natively: the components of DeviceGray, DeviceRGB or DeviceCMYK,
/// each 0 to 1. Commands take it, and the object model reads it, as the shared colour type
/// (`{"gray": g}`, `{"rgb": "#RRGGBB"}`, `{"cmyk": [c, m, y, k]}`), and the file keeps the colour
/// space it was given: one component in `/C` or a `g` operator, three for `rg`, four for `k`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DeviceColor {
    Gray(f64),
    Rgb([f64; 3]),
    Cmyk([f64; 4]),
}

impl DeviceColor {
    /// A colour array (`/C`, `/IC`, `/MK /BC`): one, three or four numbers. None for another count
    /// (an empty array is no colour).
    pub fn from_components(c: &[f64]) -> Option<DeviceColor> {
        match *c {
            [g] => Some(DeviceColor::Gray(g)),
            [r, g, b] => Some(DeviceColor::Rgb([r, g, b])),
            [c, m, y, k] => Some(DeviceColor::Cmyk([c, m, y, k])),
            _ => None,
        }
    }

    fn raw(&self) -> &[f64] {
        match self {
            DeviceColor::Gray(g) => std::slice::from_ref(g),
            DeviceColor::Rgb(c) => c,
            DeviceColor::Cmyk(c) => c,
        }
    }

    /// The components, each clamped to 0–1.
    pub fn components(&self) -> Vec<f64> {
        self.raw().iter().map(|x| x.clamp(0.0, 1.0)).collect()
    }

    /// Every component is a finite number.
    pub fn is_finite(&self) -> bool {
        self.raw().iter().all(|x| x.is_finite())
    }

    /// The colour as RGB, for drawing it on screen.
    pub fn to_rgb(&self) -> [f64; 3] {
        match self.components().as_slice() {
            [g] => [*g; 3],
            [r, g, b] => [*r, *g, *b],
            [c, m, y, k] => [(1.0 - c) * (1.0 - k), (1.0 - m) * (1.0 - k), (1.0 - y) * (1.0 - k)],
            _ => [0.0; 3],
        }
    }

    /// The colour as an array object (`/C`, `/IC`).
    pub fn object(&self) -> Object {
        Object::Array(self.components().into_iter().map(Object::Real).collect())
    }

    /// The content stream operator that sets it as the fill (text) colour, with its operands
    /// written by `number`: `0.5 g`, `1 0 0 rg`, `0 0 0 1 k`.
    pub fn fill_operator(&self, number: impl Fn(f64) -> String) -> String {
        let op = match self {
            DeviceColor::Gray(_) => "g",
            DeviceColor::Rgb(_) => "rg",
            DeviceColor::Cmyk(_) => "k",
        };
        let mut out: Vec<String> = self.components().into_iter().map(number).collect();
        out.push(op.to_string());
        out.join(" ")
    }
}

impl From<[f64; 3]> for DeviceColor {
    fn from(rgb: [f64; 3]) -> DeviceColor {
        DeviceColor::Rgb(rgb)
    }
}

/// The kind of an annotation, as the kit's commands and object model name it: the word
/// `comment.add` takes for the kinds it makes (`note`, `highlight`, `rectangle`, `oval`, `arrow`,
/// `textbox`, `callout`, `cloud`, `replace`, ...), and a lower camel case word for the other
/// subtypes (`redaction`, `link`, `widget`, `popup`, ...). The PDF's own names (`/Subtype /Square`,
/// `/IT /PolygonCloud`) stay in the code that reads and writes the file. A line is an `arrow` by
/// its intent `/LineArrow` (which the kit writes for every arrow), whatever its endings; `callout`
/// says a free-text annotation has a callout line (`/CL`).
pub fn annotation_kind(subtype: &str, intent: Option<&str>, callout: bool) -> String {
    let word = match subtype {
        "Text" => "note",
        "Highlight" => "highlight",
        "Underline" => "underline",
        "Squiggly" => "squiggly",
        "StrikeOut" if intent == Some("StrikeOutTextEdit") => "replace",
        "StrikeOut" => "strikeout",
        "Square" => "rectangle",
        "Circle" => "oval",
        "Line" if intent == Some("LineArrow") => "arrow",
        "Line" => "line",
        "Ink" => "ink",
        "FreeText" if callout || intent == Some("FreeTextCallout") => "callout",
        "FreeText" => "textbox",
        "Stamp" => "stamp",
        "Polygon" if intent == Some("PolygonCloud") => "cloud",
        "Polygon" => "polygon",
        "PolyLine" => "polyline",
        "Caret" => "caret",
        "FileAttachment" => "attachment",
        "Redact" => "redaction",
        "3D" => "threeD",
        "PrinterMark" => "printerMark",
        "TrapNet" => "trapNet",
        "RichMedia" => "richMedia",
        other => {
            let mut chars = other.chars();
            return chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default();
        }
    };
    word.to_string()
}

/// Attributes a page inherits from its ancestors (ISO 32000-2 §7.7.3.4).
pub const INHERITABLE: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];

/// The largest `/UserUnit` honoured (a larger value counts as this one).
pub const MAX_USER_UNIT: f64 = 75_000.0;

/// A leaf page and its effective (inherited) attributes.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub obj: ObjRef,
    /// The page dictionary with inherited attributes filled in.
    pub dict: Dict,
}

fn rect(doc: &Document, o: Option<&Object>) -> Option<[f64; 4]> {
    let o = doc.resolve(o?);
    let v: Vec<f64> = o.as_array()?.iter().filter_map(|x| doc.resolve(x).as_f64()).collect();
    (v.len() == 4 && v.iter().all(|x| x.is_finite())).then(|| [v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
}

impl Page {
    /// The visible region (crop box clipped to the media box), in user space.
    pub fn crop(&self, doc: &Document) -> [f64; 4] {
        let media = rect(doc, self.dict.get(b"MediaBox")).unwrap_or([0.0, 0.0, 612.0, 792.0]);
        match rect(doc, self.dict.get(b"CropBox")) {
            Some(c) => {
                let r = [c[0].max(media[0]), c[1].max(media[1]), c[2].min(media[2]), c[3].min(media[3])];
                if r[2] > r[0] && r[3] > r[1] { r } else { media }
            }
            None => media,
        }
    }

    /// Clockwise rotation when displayed: 0, 90, 180 or 270.
    pub fn rotation(&self, doc: &Document) -> i64 {
        self.dict.get(b"Rotate").and_then(|o| doc.resolve(o).as_int()).unwrap_or(0).rem_euclid(360) / 90 * 90
    }

    /// The size of the page's user-space unit in points (`/UserUnit`; it isn't inherited): a
    /// number from 1 up, at most [`MAX_USER_UNIT`]; anything else is 1.
    pub fn user_unit(&self, doc: &Document) -> f64 {
        self.dict.get(b"UserUnit").and_then(|o| doc.resolve(o).as_f64()).filter(|u| *u >= 1.0).map_or(1.0, |u| u.min(MAX_USER_UNIT))
    }

    /// The displayed size (width, height) in points, after `/UserUnit` and `/Rotate`.
    pub fn display_size(&self, doc: &Document) -> (f64, f64) {
        let c = self.crop(doc);
        let u = self.user_unit(doc);
        let (w, h) = ((c[2] - c[0]) * u, (c[3] - c[1]) * u);
        if self.rotation(doc) % 180 == 0 { (w, h) } else { (h, w) }
    }

    /// The matrix `[a b c d e f]` from display space (points, origin at the bottom-left of the
    /// page as shown, y up, after `/UserUnit` and `/Rotate`) to user space.
    pub fn view_matrix(&self, doc: &Document) -> [f64; 6] {
        let m = view_matrix_for(self.rotation(doc), self.crop(doc));
        let u = self.user_unit(doc);
        if u == 1.0 { m } else { [m[0] / u, m[1] / u, m[2] / u, m[3] / u, m[4], m[5]] }
    }
}

/// [`Page::view_matrix`] for a region `crop` (`[x0, y0, x1, y1]`) shown turned clockwise by
/// `rotation` (0, 90, 180 or 270): the matrix from the turned region's own display space
/// (origin at its bottom-left, y up) to the region's space. For a rectangle in user space it
/// puts an upright picture into that rectangle as the page displays it.
pub fn view_matrix_for(rotation: i64, crop: [f64; 4]) -> [f64; 6] {
    let [x0, y0, x1, y1] = crop;
    match rotation {
        90 => [0.0, 1.0, -1.0, 0.0, x1, y0],
        180 => [-1.0, 0.0, 0.0, -1.0, x1, y1],
        270 => [0.0, -1.0, 1.0, 0.0, x0, y1],
        _ => [1.0, 0.0, 0.0, 1.0, x0, y0],
    }
}

/// Leaf pages in document order, with inherited attributes resolved. Cycles and absurdly deep
/// trees are cut off rather than followed.
pub fn pages(doc: &Document) -> Vec<Page> {
    let mut out = Vec::new();
    let give = |mut attrs: Dict, _, node: &Dict| {
        for k in INHERITABLE {
            if let Some(v) = node.get(k) {
                attrs.set(k.to_vec(), v.clone());
            }
        }
        attrs
    };
    each_leaf(doc, Dict::new(), give, |obj, own, attrs| out.push(Page { obj, dict: filled(own, |k| attrs.get(k).cloned()) }));
    out
}

/// Counts for tests of what reads the page tree how often, each thread on its own.
#[cfg(feature = "testing")]
pub mod testing {
    thread_local! {
        static READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    pub(crate) fn note_read() {
        READ.set(READ.get() + 1);
    }

    /// How many times this thread has read a page tree.
    pub fn trees_read() -> usize {
        READ.get()
    }
}

/// For each of [`INHERITABLE`], the nearest node above a page that has it.
type Above = Arc<[Option<ObjRef>; INHERITABLE.len()]>;

/// A leaf page by its place in the page tree, for a caller that reads one page of many after another: it holds
/// objects by their numbers and nothing of what they say.
#[derive(Clone, Debug)]
pub struct Leaf {
    obj: ObjRef,
    from: Above,
}

impl Leaf {
    /// The page as [`pages`] has it.
    pub fn page(&self, doc: &Document) -> Page {
        let own = doc.get(self.obj);
        let above = |k: &[u8]| {
            let at = INHERITABLE.iter().position(|each| *each == k)?;
            doc.get(self.from[at]?).as_dict()?.get(k).cloned()
        };
        Page { obj: self.obj, dict: own.as_dict().map(|own| filled(own, above)).unwrap_or_default() }
    }
}

/// The places of the pages `wanted` (0-based, in any order), each by its index in [`pages`]. A page the file does not
/// have is left out.
pub fn leaves(doc: &Document, wanted: &[usize]) -> BTreeMap<usize, Leaf> {
    let wanted: BTreeSet<usize> = wanted.iter().copied().collect();
    let give = |mut from: Above, obj, node: &Dict| {
        for (at, k) in INHERITABLE.iter().enumerate() {
            if node.contains(k) {
                Arc::make_mut(&mut from)[at] = Some(obj);
            }
        }
        from
    };
    let (mut out, mut index) = (BTreeMap::new(), 0);
    each_leaf(doc, Above::default(), give, |obj, _, from| {
        if wanted.contains(&index) {
            out.insert(index, Leaf { obj, from: from.clone() });
        }
        index += 1;
    });
    out
}

/// The dictionary `own` of a page with the attributes it does not have from `above`.
fn filled(own: &Dict, above: impl Fn(&[u8]) -> Option<Object>) -> Dict {
    let mut dict = own.clone();
    for k in INHERITABLE {
        if !dict.contains(k)
            && let Some(v) = above(k)
        {
            dict.set(k.to_vec(), v);
        }
    }
    dict
}

/// The array objects that more than one page has as its `/Annots`. A page whose list changes gets a list of its own
/// instead: what is written into one of these shows on the other pages too.
pub fn shared_annots(doc: &Document) -> HashSet<ObjRef> {
    let (mut seen, mut shared) = (HashSet::new(), HashSet::new());
    each_leaf(
        doc,
        (),
        |above, _, _| above,
        |_, page, _| {
            if let Some(list) = page.reference(b"Annots")
                && !seen.insert(list)
            {
                shared.insert(list);
            }
        },
    );
    shared
}

/// The array object that an edit of the `/Annots` of `page` writes the changed list to. `None` when the page's dictionary
/// takes it: the list is there already, there is none, or another page has the same one ([`shared_annots`]).
pub fn own_annots(doc: &Document, page: ObjRef) -> Option<ObjRef> {
    let list = doc.get(page).as_dict()?.reference(b"Annots")?;
    (doc.get(list).as_array().is_some() && !shared_annots(doc).contains(&list)).then_some(list)
}

/// Calls `leaf` with each page in document order, its own dictionary and what the tree above it gives: `top` for the
/// root, and of a node `give` what the node above it has, the node and its dictionary.
fn each_leaf<A: Clone>(doc: &Document, top: A, give: impl Fn(A, ObjRef, &Dict) -> A, mut leaf: impl FnMut(ObjRef, &Dict, &A)) {
    #[cfg(feature = "testing")]
    testing::note_read();
    let Some(root) = doc.root() else { return };
    let Some(first) = doc.get(root).as_dict().and_then(|d| d.reference(b"Pages")) else { return };
    let mut seen = HashSet::new();
    let mut stack: Vec<(ObjRef, A)> = vec![(first, top)];
    while let Some((node, above)) = stack.pop() {
        if !seen.insert(node) || seen.len() > 1_000_000 {
            continue;
        }
        let obj = doc.get(node);
        let Some(d) = obj.as_dict() else { continue };
        let is_pages = d.name(b"Type") == Some(b"Pages") || (d.contains(b"Kids") && d.name(b"Type") != Some(b"Page"));
        if is_pages {
            let attrs = give(above, node, d);
            let kids = d.get(b"Kids").map(|k| doc.resolve(k)).and_then(|k| k.as_array().cloned()).unwrap_or_default();
            for k in kids.iter().rev() {
                if let Some(r) = k.as_ref() {
                    stack.push((r, attrs.clone()));
                }
            }
        } else {
            leaf(node, d, &above);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(rotate: i64) -> Document {
        doc_with(rotate, "", "")
    }

    /// `pages` and `page` add entries to the page tree node and to the page.
    fn doc_with(rotate: i64, pages: &str, page: &str) -> Document {
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            format!("<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 600 800] /Rotate {rotate} /Resources << /Font << >> >> {pages} >>"),
            format!("<< /Type /Page /Parent 2 0 R /CropBox [10 20 210 320] {page} >>"),
        ];
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offs = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offs.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let x = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for o in offs {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
        Document::open(Arc::new(out)).unwrap()
    }

    fn apply(m: [f64; 6], x: f64, y: f64) -> [f64; 2] {
        [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]
    }

    /// Regression `issue-export-one-list-of-pages`: a page read by its place has each attribute from the nearest node
    /// above it that has one, as in the list of all pages; the pages of a node hold that together, and only the pages
    /// asked for are held.
    #[test]
    fn a_page_by_its_place_is_the_page_of_the_list() {
        let mut d = doc_with(180, "/CropBox [10 20 210 320]", "");
        let object = |entries: &[(&str, Object)]| Object::Dict(entries.iter().map(|(k, v)| (k.as_bytes().to_vec(), v.clone())).collect());
        let area = |x: i64| Object::Array([x, 0, x + 100, 100].map(Object::Int).to_vec());
        let mut kids = vec![Object::Ref(ObjRef::new(3, 0))];
        for i in 0..4 {
            let own = d.add(object(&[("Type", Object::name("Page")), ("MediaBox", area(i)), ("Rotate", Object::Null)]));
            let plain = d.add(object(&[("Type", Object::name("Page"))]));
            let low = d.add(object(&[("Type", Object::name("Pages")), ("CropBox", area(i)), ("Kids", Object::Array(vec![Object::Ref(plain)]))]));
            let both = Object::Array(vec![Object::Ref(own), Object::Ref(low)]);
            kids.push(Object::Ref(d.add(object(&[("Type", Object::name("Pages")), ("Rotate", Object::Int(90 * i)), ("Kids", both)]))));
        }
        let more: Vec<ObjRef> = (0..2).map(|_| d.add(object(&[("Type", Object::name("Page"))]))).collect();
        kids.extend(more.into_iter().map(Object::Ref));
        d.update_dict(ObjRef::new(2, 0), |node| node.set(b"Kids".to_vec(), Object::Array(kids))).unwrap();
        let all = pages(&d);
        assert_eq!(all.len(), 11);
        for (i, two) in (0..4).zip(all[1..9].chunks(2)) {
            let has = |page: usize, k: &[u8]| two[page].dict.get(k).cloned();
            assert_eq!((has(0, b"MediaBox"), has(0, b"CropBox")), (Some(area(i)), all[0].dict.get(b"CropBox").cloned()));
            assert_eq!((has(1, b"CropBox"), has(1, b"Rotate")), (Some(area(i)), Some(Object::Int(90 * i))));
        }
        let every = leaves(&d, &(0..11).collect::<Vec<_>>());
        assert_eq!(every.values().map(|leaf| leaf.page(&d)).collect::<Vec<_>>(), all);
        assert!(Arc::ptr_eq(&every[&9].from, &every[&10].from) && Arc::ptr_eq(&every[&9].from, &every[&0].from));
        let some = leaves(&d, &[10, 2, 11, 2]);
        assert_eq!(some.iter().map(|(at, leaf)| (*at, leaf.page(&d))).collect::<Vec<_>>(), [(2, all[2].clone()), (10, all[10].clone())]);
    }

    #[test]
    fn inherited_attributes_and_display_geometry() {
        for rotate in [0, 90, 180, 270, 450] {
            let d = doc(rotate);
            let p = &pages(&d)[0];
            assert!(p.dict.contains(b"Resources") && p.dict.contains(b"MediaBox"));
            assert_eq!(p.crop(&d), [10.0, 20.0, 210.0, 320.0]);
            let (w, h) = p.display_size(&d);
            let m = p.view_matrix(&d);
            // The displayed page's corners map onto the crop box's corners.
            let corners: Vec<[f64; 2]> = [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)].iter().map(|(x, y)| apply(m, *x, *y)).collect();
            for c in &corners {
                assert!([10.0, 210.0].contains(&c[0]) && [20.0, 320.0].contains(&c[1]), "{rotate}: {c:?}");
            }
            // The displayed top-left corner is where a reader sees it.
            let tl = apply(m, 0.0, h);
            let expect = match rotate % 360 {
                0 => [10.0, 320.0],
                90 => [10.0, 20.0],
                180 => [210.0, 20.0],
                _ => [210.0, 320.0],
            };
            assert_eq!(tl, expect, "rotation {rotate}");
        }
    }

    /// Display space is in points: `/UserUnit 2` doubles it. The value isn't
    /// inherited, values below 1 or not numbers count as 1, and values over 75,000 as 75,000.
    #[test]
    fn user_unit_scales_display_space() {
        for rotate in [0, 90, 180, 270] {
            let d = doc_with(rotate, "", "/UserUnit 2");
            let p = &pages(&d)[0];
            let (w, h) = p.display_size(&d);
            assert_eq!((w, h), if rotate % 180 == 0 { (400.0, 600.0) } else { (600.0, 400.0) }, "{rotate}");
            let plain = doc(rotate);
            let unscaled = pages(&plain)[0].view_matrix(&plain);
            for (x, y) in [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h), (37.0, 81.0)] {
                assert_eq!(apply(p.view_matrix(&d), x, y), apply(unscaled, x / 2.0, y / 2.0), "{rotate}: ({x}, {y})");
            }
        }
        for (pages_attrs, page_attrs, unit) in [
            ("/UserUnit 2", "", 1.0),
            ("", "/UserUnit 1.5", 1.5),
            ("", "/UserUnit 0.5", 1.0),
            ("", "/UserUnit 0", 1.0),
            ("", "/UserUnit -2", 1.0),
            ("", "/UserUnit /Two", 1.0),
            ("", "/UserUnit 100000", MAX_USER_UNIT),
        ] {
            let d = doc_with(0, pages_attrs, page_attrs);
            assert_eq!(pages(&d)[0].user_unit(&d), unit, "{pages_attrs} {page_attrs}");
        }
    }
}
