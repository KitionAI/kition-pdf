//! The typed object model of a PDF: `Page`, `Annotation`, `Link`, `Field` and `Bookmark` objects,
//! and the comment threads of KitModel M23 (`CommentThread`, `Comment`), that the kit derives from
//! the document and keeps in step with it on every change ([`sync`]).
//!
//! The overlay stays what replicates the document; commands stay the only way to write it. The
//! projection is what agents read and what the premise guard holds: every object has a tool id
//! (a page's id, an annotation's `/NM`, a field's fully qualified name), its fields are read from
//! the file as it stores them, and every type is read-only through the object model
//! (`model/schema.json`).
//!
//! **Values** (KitModel M28, M29). A member that is not set is left out, never `null`. Lengths are
//! points. Every rectangle (an annotation's, a link's and a widget's `frame`, a page's `boxes`) is
//! a frame `{x, y, width, height}` in points with its origin at the top-left corner of the page
//! (its media box), y down, before the page's `/Rotate`, after its `/UserUnit`, rounded to 1/100
//! point ([`frame`]): for a page that is neither turned nor cropped, the displayed page's space
//! every tool reports and takes. It does not move when the page is turned or cropped, so what is
//! on a page does not change when the page does. A place the tools share (a thread's anchor
//! point, [`ThreadView::rect`]) is in view space: points from the top-left corner of the displayed
//! page, y down, after `/Rotate` ([`PageGeometry`]). The file's own `[left, bottom, right, top]`
//! in PDF user space, y up, stays in the code that reads and writes the file.
//! A date is ISO 8601 in UTC ([`iso_date`]). A colour is one object
//! told apart by its one member: `{"rgb": "#RRGGBB"}`, `{"gray": g}` or `{"cmyk": [c, m, y, k]}`,
//! with fractions from 0 to 1 ([`colour`]); opacity is a separate fraction.
//!
//! **Comment threads.** A thread is a top-level annotation (one that replies to none) and the
//! annotations under it at any depth (`/IRT`); its comments are the annotation and the replies
//! that are not state replies, in document order; it is resolved when its last review state reply
//! sets a state other than `None` ([`ThreadView`]). `comment.list` answers these threads.
//!
//! **Identity.**
//!
//! - A page's id is the one stored in its dictionary's private data
//!   (`/PieceInfo /KitionPDF /Private /Id`, [`PAGE_ID_KEY`]) when it has one: the kit stores one in
//!   every page it makes and, before a full rewrite of its own, in every page ([`stamp`]). A page
//!   without one is named by its object number (`p<number>`), which every incremental save keeps
//!   (this kit's, a KDM state's, another program's) and a program that writes the file anew does
//!   not.
//! - A comment's id is its `/NM` (its tool id `comment:<id>`, a link's `link:<id>`): every comment
//!   and link this kit makes has one, and before a full rewrite
//!   of its own the kit writes one into every comment without ([`stamp`]). A comment without one is
//!   named by its object number (`a<number>`), or, held directly in `/Annots`, by its page and
//!   place there (`a<page number>.<index>`).
//! - A field's id is its fully qualified name (`field:<name>`): renaming a field ends one object
//!   and starts another.
//!
//! Ids named by object number are [`derived`]: whether they still name the same page or comment
//! after another program changed the file is what [`renumbered`](crate) answers for the guard.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

use kition_kit::kdm::{ObjectId, Tx};
use kition_pdf_cos::{CosError, Dict, Document, ObjRef, Object, PdfString};
use serde_json::{Map, Value, json};

use crate::{KdmResult, root_id};

/// Rectangles and sizes are rounded to this many points: what a file stores is rarely finer.
pub const QUANTUM: f64 = 0.001;
/// The application name of the kit's page private data (`/PieceInfo`).
pub const PIECE: &[u8] = b"KitionPDF";
/// The key under `/Private` holding a page's id.
pub const PAGE_ID_KEY: &[u8] = b"Id";
/// The prefix of a page's tool id.
pub const PAGE_PREFIX: &str = "page:";
/// The prefix of a form field's tool id.
pub const FIELD_PREFIX: &str = "field:";
/// The prefix of a bookmark's tool id.
pub const BOOKMARK_PREFIX: &str = "bookmark:";
/// The prefix of a comment thread's tool id (`thread:<the id of its annotation>`).
pub const THREAD_PREFIX: &str = "thread:";
/// The prefix of a comment annotation's tool id (`comment:<its id>`), which the `comment.*`
/// commands take; a thread's comments are named by it too.
pub const COMMENT_PREFIX: &str = "comment:";
/// The prefix of a link's tool id (`link:<its id>`).
pub const LINK_PREFIX: &str = "link:";
/// The private key of a form field's dictionary holding its id. ISO 32000-2
/// §7.3.7 lets a dictionary hold keys the standard does not define, which readers ignore; this one
/// is not a registered second-class name. The kit's own saves keep it, and so do programs that
/// keep unknown keys when they write a file anew (lopdf does: `bindings/headless/tests/outside.rs`).
pub const FIELD_ID_KEY: &[u8] = b"KitionPDF_Id";

/// One page as the projection reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct PageView {
    /// The page's id (its tool id without [`PAGE_PREFIX`]).
    pub id: String,
    /// Whether the id is stored in the file (rather than derived from the object number).
    pub stored: bool,
    pub obj: ObjRef,
    pub fields: Map<String, Value>,
    /// The page's annotations that are comments (the `Annotation` objects), in `/Annots` order.
    pub comments: Vec<CommentView>,
    /// The page's links (`/Subtype /Link` annotations), in `/Annots` order.
    pub links: Vec<LinkView>,
    /// What turns a rectangle in PDF user space into view space on this page.
    pub geometry: PageGeometry,
}

/// A page as it is displayed: its crop box in PDF user space, its rotation, and its displayed size
/// (points, after `/Rotate` and `/UserUnit`). View space, what every tool reports and takes, is
/// points from the top-left corner of the displayed page, y down. The arithmetic is in `f32`, as
/// the renderer's page geometry (`kition_pdf_render::PageInfo`), so a rectangle reads the same
/// here and in the tools.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageGeometry {
    pub crop: [f32; 4],
    /// The media box in PDF user space (`[left, bottom, right, top]`), the origin of a [`frame`].
    pub media: [f64; 4],
    /// The page's `/UserUnit`: points per unit of user space.
    pub unit: f64,
    /// Clockwise, 0, 90, 180 or 270.
    pub rotation: u16,
    pub width: f32,
    pub height: f32,
}

impl Default for PageGeometry {
    fn default() -> Self {
        Self { crop: [0.0, 0.0, 612.0, 792.0], media: [0.0, 0.0, 612.0, 792.0], rotation: 0, width: 612.0, height: 792.0, unit: 1.0 }
    }
}

impl PageGeometry {
    /// A point in PDF user space as a point in view space.
    pub fn user_to_view(&self, x: f32, y: f32) -> [f32; 2] {
        let [cx0, cy0, cx1, cy1] = self.crop;
        let (u, v) = ((x - cx0) / (cx1 - cx0).max(1e-3), (cy1 - y) / (cy1 - cy0).max(1e-3));
        let (a, b) = match self.rotation {
            90 => (1.0 - v, u),
            180 => (1.0 - u, 1.0 - v),
            270 => (v, 1.0 - u),
            _ => (u, v),
        };
        [a * self.width, b * self.height]
    }

    /// A rectangle in PDF user space (`[x0, y0, x1, y1]`) as the rectangle in view space every
    /// tool reports: `[left, top, right, bottom]`, rounded to 1/100 point.
    pub fn view_rect(&self, r: [f32; 4]) -> [f32; 4] {
        let (a, b) = (self.user_to_view(r[0], r[1]), self.user_to_view(r[2], r[3]));
        let round = |v: f32| (v * 100.0).round() / 100.0;
        [round(a[0].min(b[0])), round(a[1].min(b[1])), round(a[0].max(b[0])), round(a[1].max(b[1]))]
    }
}

/// One comment thread (KitModel M23 `CommentThread`): a comment annotation that replies to none,
/// and the annotations under it at any depth (`/IRT`, through replies to replies).
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadView {
    /// The id of its annotation ([`CommentView::id`]): what the `comment.*` commands take as `id`.
    pub id: String,
    /// Its annotation's page (from 0) and place in that page's `/Annots` (from 1).
    pub page: usize,
    pub index: usize,
    /// Its annotation's rectangle in view space ([`PageGeometry::view_rect`]); the anchor's point
    /// is its top-left corner.
    pub rect: [f32; 4],
    /// The state its last review state reply sets (`/State`, as the file writes it), if any.
    pub review_state: Option<String>,
    /// Whether its last check reply checks it (`/State /Marked`).
    pub marked: bool,
    /// The `CommentThread` object's fields: `anchor`, `resolved` and `annotation`.
    pub fields: Map<String, Value>,
    /// Its comments: its annotation first, then every reply under it that is not a state reply,
    /// in document order.
    pub comments: Vec<ThreadComment>,
}

/// One comment of a thread (KitModel M23 `Comment`): an annotation of the thread.
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadComment {
    /// The id of its annotation ([`CommentView::id`]).
    pub id: String,
    /// The `Comment` object's fields: `author`, `name` (when the file names one), `body` (the
    /// text of its `text` field), `created`, `mentions` (when the body mentions someone) and
    /// `annotation`.
    pub fields: Map<String, Value>,
}

impl ThreadView {
    /// The thread as the `comment.*` tools answer it: its `id`, `anchor`, `resolved` and
    /// `comments` (each `id`, `author`, `name`, `body`, `created`): the object's fields, with the
    /// annotation's id as the thread's `id` and each comment's tool id (`comment:<its annotation's
    /// id>`, [`comment_tool_id`]) as the comment's, so that no comment has its thread's id (the
    /// comments part holds each id once).
    pub fn tool_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("id".into(), json!(thread_tool_id(&self.id)));
        out.extend(
            self.fields.iter().filter(|(key, _)| !matches!(key.as_str(), "annotation" | "id")).map(|(key, value)| (key.clone(), value.clone())),
        );
        let comments: Vec<Value> = self
            .comments
            .iter()
            .map(|comment| {
                let mut entry = Map::new();
                entry.insert("id".into(), json!(comment_tool_id(&comment.id)));
                entry.extend(
                    comment
                        .fields
                        .iter()
                        .filter(|(key, _)| !matches!(key.as_str(), "annotation" | "id"))
                        .map(|(key, value)| (key.clone(), value.clone())),
                );
                // Every comment the tools answer has an author, empty when the file names none,
                // as the shared comment commands and the comments part read it.
                entry.entry("author").or_insert_with(|| json!(""));
                Value::Object(entry)
            })
            .collect();
        out.insert("comments".into(), Value::Array(comments));
        Value::Object(out)
    }
}

/// One link as the projection reads it: an annotation, named like a comment (its `/NM`, else
/// its object number).
#[derive(Clone, Debug, PartialEq)]
pub struct LinkView {
    pub id: String,
    pub stored: bool,
    pub obj: Option<ObjRef>,
    /// Its place in the page's `/Annots`, from 1 (what `link_*` commands' `index` names).
    pub index: usize,
    pub fields: Map<String, Value>,
}

/// One bookmark (an outline item) as the projection reads it. A bookmark has no id in the file:
/// its id is its title, under its parent's id, with its place among the siblings of the same
/// title when there are several ([`bookmark_id`]).
#[derive(Clone, Debug, PartialEq)]
pub struct BookmarkView {
    pub id: String,
    pub obj: ObjRef,
    /// Child indices from the top level (from 0), as the outline edits take them.
    pub path: Vec<usize>,
    /// Another bookmark under the same parent has the same title (or an ancestor's has): the id
    /// is told by order among them, which a reread cannot prove.
    pub ambiguous: bool,
    pub fields: Map<String, Value>,
    pub children: Vec<BookmarkView>,
}

/// One comment as the projection reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct CommentView {
    pub id: String,
    pub stored: bool,
    /// The annotation's object, when it is an indirect one.
    pub obj: Option<ObjRef>,
    /// Its place in the page's `/Annots`, from 1 (what `comment_*` commands' `index` names).
    pub index: usize,
    pub fields: Map<String, Value>,
}

/// One form field as the projection reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldView {
    /// The field's id (its tool id without [`FIELD_PREFIX`]): the one stored in its dictionary
    /// ([`FIELD_ID_KEY`]), else its fully qualified name.
    pub id: String,
    /// Whether the id is stored in the file (rather than the name).
    pub stored: bool,
    /// The fully qualified name.
    pub name: String,
    pub obj: ObjRef,
    pub fields: Map<String, Value>,
}

/// The whole projection of one document state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Projection {
    pub pages: Vec<PageView>,
    pub fields: Vec<FieldView>,
    /// The top-level bookmarks, each with its children.
    pub bookmarks: Vec<BookmarkView>,
    /// The comment threads in document order: by page, then by the top edge of their annotation
    /// (highest first), then by place in the page's `/Annots`.
    pub threads: Vec<ThreadView>,
}

impl Projection {
    /// The thread whose annotation has id `id`.
    pub fn thread(&self, id: &str) -> Option<&ThreadView> {
        self.threads.iter().find(|thread| thread.id == id)
    }

    /// The page at `number` (from 1).
    pub fn page(&self, number: u64) -> Option<&PageView> {
        usize::try_from(number).ok().and_then(|n| n.checked_sub(1)).and_then(|index| self.pages.get(index))
    }

    /// The comment at `index` (its place in `/Annots`, from 1) of page `number`, with its place
    /// among the page's comments (from 0).
    pub fn comment_at(&self, number: u64, index: u64) -> Option<(usize, &CommentView)> {
        let page = self.page(number)?;
        page.comments.iter().enumerate().find(|(_, comment)| comment.index as u64 == index)
    }

    /// The comment with id `id`: its page (from 0), its place among the page's comments, and it.
    pub fn comment(&self, id: &str) -> Option<(usize, usize, &CommentView)> {
        self.pages
            .iter()
            .enumerate()
            .find_map(|(page, view)| view.comments.iter().enumerate().find(|(_, comment)| comment.id == id).map(|(at, comment)| (page, at, comment)))
    }

    /// The field named `name` (its fully qualified name).
    pub fn field(&self, name: &str) -> Option<&FieldView> {
        self.fields.iter().find(|field| field.name == name)
    }

    /// The link at `index` (its place in `/Annots`, from 1) of page `number`, with its place
    /// among the page's links (from 0).
    pub fn link_at(&self, number: u64, index: u64) -> Option<(usize, &LinkView)> {
        let page = self.page(number)?;
        page.links.iter().enumerate().find(|(_, link)| link.index as u64 == index)
    }

    /// The bookmark at `path` (child indices from the top level, from 1, as commands take them).
    pub fn bookmark_at(&self, path: &[u64]) -> Option<&BookmarkView> {
        let mut level = &self.bookmarks;
        let mut found = None;
        for step in path {
            let at = usize::try_from(*step).ok()?.checked_sub(1)?;
            let item = level.get(at)?;
            level = &item.children;
            found = Some(item);
        }
        found
    }

    /// Every bookmark, depth first.
    pub fn all_bookmarks(&self) -> Vec<&BookmarkView> {
        let mut out = Vec::new();
        let mut stack: Vec<&BookmarkView> = self.bookmarks.iter().rev().collect();
        while let Some(item) = stack.pop() {
            out.push(item);
            stack.extend(item.children.iter().rev());
        }
        out
    }
}

/// A page's tool id.
pub fn page_tool_id(id: &str) -> String {
    format!("{PAGE_PREFIX}{id}")
}

/// A field's tool id, of its id ([`FieldView::id`]).
pub fn field_tool_id(id: &str) -> String {
    format!("{FIELD_PREFIX}{id}")
}

/// A bookmark's tool id.
pub fn bookmark_tool_id(id: &str) -> String {
    format!("{BOOKMARK_PREFIX}{id}")
}

/// A comment thread's tool id, of the id of its annotation.
pub fn thread_tool_id(id: &str) -> String {
    format!("{THREAD_PREFIX}{id}")
}

/// A comment annotation's tool id, of its id ([`CommentView::id`]).
pub fn comment_tool_id(id: &str) -> String {
    format!("{COMMENT_PREFIX}{id}")
}

/// A link's tool id, of its id ([`LinkView::id`]).
pub fn link_tool_id(id: &str) -> String {
    format!("{LINK_PREFIX}{id}")
}

/// A page's, comment's or link's tool id without its prefix (an id the file or the kit stores).
pub fn bare_id(tool: &str) -> &str {
    [PAGE_PREFIX, COMMENT_PREFIX, LINK_PREFIX].iter().find_map(|prefix| tool.strip_prefix(prefix)).unwrap_or(tool)
}

/// Comment kinds in the vocabulary's words, beside the words the engine names them by.
const KIND_WORDS: &[(&str, &str)] = &[("ellipse", "oval"), ("strikethrough", "strikeout"), ("textBox", "textbox")];

/// An annotation kind as the object model and every command read and take it (`ellipse`,
/// `strikethrough`, `textBox`), of the engine's word (`oval`, `strikeout`, `textbox`).
pub fn kind_word(engine: &str) -> &str {
    KIND_WORDS.iter().find(|(_, word)| *word == engine).map_or(engine, |(word, _)| word)
}

/// The engine's word for an annotation kind ([`kind_word`] turned back).
pub fn engine_kind(word: &str) -> &str {
    KIND_WORDS.iter().find(|(kind, _)| *kind == word).map_or(word, |(_, engine)| engine)
}

/// A bookmark title as a part of an id: `/`, `#` and `%` escaped.
fn id_part(title: &str) -> String {
    title.replace('%', "%25").replace('/', "%2F").replace('#', "%23")
}

/// A bookmark's id: its title (escaped) after its parent's id and `/`, and `#<n>` when it is the
/// `n`th (from 2) of its siblings with that title. It promises: the bookmark with this title under
/// the parent with that id; a rename of it or of an ancestor makes another bookmark, and among
/// siblings of one title, order tells them apart ([`BookmarkView::ambiguous`]).
pub fn bookmark_id(parent: Option<&str>, title: &str, occurrence: usize) -> String {
    let mut id = match parent {
        Some(parent) => format!("{parent}/{}", id_part(title)),
        None => id_part(title),
    };
    if occurrence > 1 {
        id.push_str(&format!("#{occurrence}"));
    }
    id
}

/// Whether an id (of a page or a comment, without prefix) is derived from an object number
/// rather than stored in the file.
pub fn derived(id: &str) -> bool {
    // A key: an object number, or `<actor in hex>.<n>` for an object added in a KDM state.
    let key = |s: &str| match s.split_once('.') {
        Some((actor, n)) => {
            !actor.is_empty() && actor.bytes().all(|b| b.is_ascii_hexdigit()) && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
        }
        None => !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()),
    };
    match id.split_at_checked(1) {
        Some(("p", rest)) => key(rest),
        Some(("a", rest)) => match rest.split_once('/') {
            Some((page, index)) => key(page) && !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit()),
            None => key(rest),
        },
        _ => false,
    }
}

fn text(doc: &Document, dict: &Dict, key: &[u8]) -> Option<String> {
    dict.get(key).map(|o| doc.resolve(o)).and_then(|o| o.as_string().map(PdfString::to_text))
}

fn name(doc: &Document, dict: &Dict, key: &[u8]) -> Option<String> {
    dict.get(key).map(|o| doc.resolve(o)).and_then(|o| o.as_name().map(|n| String::from_utf8_lossy(n).into_owned()))
}

fn numbers(doc: &Document, value: Option<&Object>) -> Vec<f64> {
    value
        .map(|o| doc.resolve(o))
        .and_then(|o| o.as_array().map(|a| a.iter().filter_map(|x| doc.resolve(x).as_f64()).filter(|x| x.is_finite()).collect()))
        .unwrap_or_default()
}

/// A number rounded to [`QUANTUM`].
pub fn quantised(x: f64) -> Value {
    let q = (x / QUANTUM).round() * QUANTUM;
    // Whole numbers read as integers, as files usually store them.
    if q.fract() == 0.0 && q.abs() < 9.0e15 { json!(q as i64) } else { json!((q * 1000.0).round() / 1000.0) }
}

/// A rectangle the file stores in PDF user space (four numbers, any two opposite corners) as a frame
/// of its page: `{x, y, width, height}` in points from the top-left corner of the page's media box,
/// y down, before the page's rotation, after its user unit; the corners rounded to 1/100 point and
/// the size that of the rounded corners, whole numbers as integers. None unless it is four finite
/// numbers.
pub fn frame(geometry: &PageGeometry, values: &[f64]) -> Option<Value> {
    let [a, b, c, d] = values else { return None };
    if !values.iter().all(|v| v.is_finite()) {
        return None;
    }
    let [left, _, _, top] = geometry.media;
    let unit = geometry.unit;
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let (x0, y0) = (round((a.min(*c) - left) * unit), round((top - b.max(*d)) * unit));
    let (x1, y1) = (round((a.max(*c) - left) * unit), round((top - b.min(*d)) * unit));
    let number = |v: f64| if v.fract() == 0.0 && v.abs() < 9.0e15 { json!(v as i64) } else { json!(v) };
    Some(json!({ "x": number(x0), "y": number(y0), "width": number(round(x1 - x0)), "height": number(round(y1 - y0)) }))
}

/// A number of view space as the model stores it: whole numbers as integers (as the content
/// encoding writes them), others as the `f32` the geometry computed.
fn view_number(v: f32) -> Value {
    let v = f64::from(v);
    if v.fract() == 0.0 && v.abs() < 9.0e15 { json!(v as i64) } else { json!(v) }
}

/// A colour as the model writes it (KitModel M28: one shape, told apart by its one member):
/// `{"rgb": "#RRGGBB"}` for three numbers (RGB, as the office kits' shared colour writes it),
/// `{"gray": g}` for one, `{"cmyk": [c, m, y, k]}` for four, each a fraction from 0 to 1 (rounded
/// to [`QUANTUM`]). None for no colour: no numbers (an annotation's empty `/C` is transparent) or
/// another count.
pub fn colour(values: &[f64]) -> Option<Value> {
    let fraction = |v: f64| quantised(v.clamp(0.0, 1.0));
    match values {
        [r, g, b] => {
            let c = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            Some(json!({ "rgb": format!("#{:02X}{:02X}{:02X}", c(*r), c(*g), c(*b)) }))
        }
        [g] => Some(json!({ "gray": fraction(*g) })),
        [c, m, y, k] => Some(json!({ "cmyk": [fraction(*c), fraction(*m), fraction(*y), fraction(*k)] })),
        _ => None,
    }
}

/// A PDF date (`D:YYYYMMDDHHmmSSOHH'mm'`, ISO 32000-2 §7.9.4: every part after the year may be
/// left out, and a date without a time zone is taken as UTC) as an ISO 8601 date in UTC,
/// `2026-11-20T09:00:00Z`. None for text that is not such a date.
pub fn iso_date(pdf: &str) -> Option<String> {
    let text = pdf.trim();
    let text = text.strip_prefix("D:").unwrap_or(text);
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if !(4..=14).contains(&digits) || !digits.is_multiple_of(2) {
        return None;
    }
    // Every byte before `digits` is an ASCII digit, so these slices are on character boundaries.
    let part = |from: usize, default: i64| -> i64 {
        text.get(from..from + 2).filter(|_| from + 2 <= digits).and_then(|t| t.parse().ok()).unwrap_or(default)
    };
    let year: i64 = text.get(..4)?.parse().ok()?;
    let (month, day, hour, minute, second) = (part(4, 1), part(6, 1), part(8, 0), part(10, 0), part(12, 0).min(59));
    if !(1..=12).contains(&month) || !(1..=days_in_month(year, month)).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    // The time zone: nothing or `Z` (UTC), else `+HH'mm'` or `-HH'mm'` (the minutes and the
    // apostrophes may be left out). Anything else is not a PDF date.
    let zone = text.get(digits..).unwrap_or_default().trim();
    let offset = match zone.as_bytes() {
        [] => 0,
        [b'Z' | b'z', rest @ ..] if rest.iter().all(|b| b.is_ascii_digit() || *b == b'\'') => 0,
        [sign @ (b'+' | b'-'), rest @ ..] => {
            let rest: Vec<u8> = rest.iter().copied().filter(|b| *b != b'\'').collect();
            if !rest.iter().all(u8::is_ascii_digit) || !matches!(rest.len(), 2 | 4) {
                return None;
            }
            let two = |at: usize| rest.get(at..at + 2).map_or(0, |pair| pair.iter().fold(0, |n, d| n * 10 + i64::from(d - b'0')));
            let (hours, minutes) = (two(0), two(2));
            if hours > 23 || minutes > 59 {
                return None;
            }
            let minutes = hours * 60 + minutes;
            if *sign == b'-' { -minutes } else { minutes }
        }
        _ => return None,
    };
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset * 60;
    let (y, m, d) = civil_from_days(seconds.div_euclid(86_400));
    let time = seconds.rem_euclid(86_400);
    if !(0..=9999).contains(&y) {
        return None;
    }
    Some(format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", time / 3600, time / 60 % 60, time % 60))
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 of a date of the proleptic Gregorian calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The date `days` days after 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// A page's id stored in its private data.
pub fn stored_page_id(doc: &Document, page: &Dict) -> Option<String> {
    let piece = doc.dict(page.get(b"PieceInfo")?)?;
    let data = doc.dict(piece.get(PIECE)?)?;
    let private = doc.dict(data.get(b"Private")?)?;
    text(doc, &private, PAGE_ID_KEY).filter(|id| !id.is_empty())
}

/// Use the first copy of a stored ID. Other pages get the ID of their own object.
pub(crate) fn page_id(doc: &Document, dict: &Dict, obj: ObjRef, key: &dyn Fn(u32) -> String, seen: &mut HashSet<String>) -> (String, bool) {
    if let Some(id) = stored_page_id(doc, dict)
        && seen.insert(id.clone())
    {
        return (id, true);
    }
    let id = format!("p{}", key(obj.num));
    seen.insert(id.clone());
    (id, false)
}

/// A comment's `/NM`.
fn stored_comment_id(doc: &Document, annot: &Dict) -> Option<String> {
    text(doc, annot, b"NM").filter(|id| !id.is_empty())
}

/// An annotation's `/F` flags.
fn flags(doc: &Document, annot: &Dict) -> i64 {
    annot.get(b"F").map(|o| doc.resolve(o)).and_then(|o| o.as_int()).unwrap_or(0)
}

const LOCKED: i64 = 1 << 7;

/// The projection of `doc`, objects named by their numbers in it (a document with no KDM state).
pub fn project(doc: &Document) -> Projection {
    project_keyed(doc, &|num| num.to_string())
}

/// The projection of `doc`, an object without a stored id named by `key` of its number: its
/// overlay key in a KDM state's view ([`crate::Ids::known_key`]), the same on every KDM state.
pub fn project_keyed(doc: &Document, key: &dyn Fn(u32) -> String) -> Projection {
    let page_refs = kition_pdf_organize::pages_with_rotation(doc).unwrap_or_default();
    let boxes = kition_pdf_organize::page_boxes(doc).unwrap_or_default();
    // A page's label when the document labels its pages (`/PageLabels`): without, a label is the
    // page's number, which is where it is rather than what it is.
    let labelled = doc.root().and_then(|root| doc.get(root).as_dict().map(|catalog| catalog.contains(b"PageLabels"))).unwrap_or(false);
    let labels = if labelled { kition_pdf_organize::page_labels(doc).unwrap_or_default() } else { Vec::new() };
    let mut seen_pages = HashSet::new();
    let mut seen_comments = HashSet::new();
    let mut pages = Vec::with_capacity(page_refs.len());
    // Comments by their annotation's object number, for replies (`/IRT`).
    let mut by_obj: HashMap<u32, String> = HashMap::new();
    let mut annots_of: Vec<Vec<(Option<ObjRef>, Dict, usize)>> = Vec::with_capacity(page_refs.len());
    for (index, &(obj, rotation)) in page_refs.iter().enumerate() {
        let dict = doc.get(obj).as_dict().cloned().unwrap_or_default();
        let (id, stored) = page_id(doc, &dict, obj, key, &mut seen_pages);
        let page_boxes = boxes.get(index).copied().unwrap_or([[0.0, 0.0, 612.0, 792.0]; 5]);
        let unit = dict.get(b"UserUnit").map(|o| doc.resolve(o)).and_then(|o| o.as_f64()).filter(|u| u.is_finite() && *u > 0.0).unwrap_or(1.0);
        let crop = page_boxes[1];
        let (w, h) = ((crop[2] - crop[0]).abs() * unit, (crop[3] - crop[1]).abs() * unit);
        let (width, height) = if rotation % 180 == 90 { (h, w) } else { (w, h) };
        let mut fields = Map::new();
        fields.insert("id".into(), json!(id));
        if let Some(label) = labels.get(index) {
            fields.insert("label".into(), json!(label));
        }
        fields.insert("width".into(), quantised(width));
        fields.insert("height".into(), quantised(height));
        fields.insert("rotation".into(), json!(rotation));
        // The displayed page, as the renderer lays it out (a degenerate box displays at Letter size).
        let shown = |v: f64| if v.is_finite() && v >= 1.0 { Some(v as f32) } else { None };
        let (shown_width, shown_height) = match (shown(width), shown(height)) {
            (Some(width), Some(height)) => (width, height),
            _ => (612.0, 792.0),
        };
        let media = page_boxes[0];
        let geometry = PageGeometry {
            crop: [crop[0].min(crop[2]) as f32, crop[1].min(crop[3]) as f32, crop[0].max(crop[2]) as f32, crop[1].max(crop[3]) as f32],
            media: [media[0].min(media[2]), media[1].min(media[3]), media[0].max(media[2]), media[1].max(media[3])],
            unit,
            rotation: match rotation {
                90 => 90,
                180 => 180,
                270 => 270,
                _ => 0,
            },
            width: shown_width,
            height: shown_height,
        };
        // The page boxes, as frames of the page (the media box is at its origin).
        let named = ["media", "crop", "bleed", "trim", "art"];
        let frames: Map<String, Value> =
            named.iter().zip(page_boxes).filter_map(|(name, b)| frame(&geometry, &b).map(|value| ((*name).to_owned(), value))).collect();
        fields.insert("boxes".into(), Value::Object(frames));
        let mut annots = Vec::new();
        if let Some(list) = dict.get(b"Annots").map(|o| doc.resolve(o)) {
            for (at, entry) in list.as_array().into_iter().flatten().enumerate() {
                let Some(annot) = doc.dict(entry) else { continue };
                let Some(subtype) = name(doc, &annot, b"Subtype") else { continue };
                if !kition_pdf_annot::is_comment_subtype(&subtype) {
                    continue;
                }
                annots.push((entry.as_ref(), annot, at + 1));
            }
        }
        let mut comments = Vec::with_capacity(annots.len());
        for (obj_ref, annot, at) in &annots {
            let (id, stored) = match stored_comment_id(doc, annot) {
                Some(id) if seen_comments.insert(id.clone()) => (id, true),
                _ => {
                    let id = match obj_ref {
                        Some(r) => format!("a{}", key(r.num)),
                        None => format!("a{}/{at}", key(obj.num)),
                    };
                    seen_comments.insert(id.clone());
                    (id, false)
                }
            };
            if let Some(r) = obj_ref {
                by_obj.insert(r.num, id.clone());
            }
            comments.push(CommentView { id, stored, obj: *obj_ref, index: *at, fields: Map::new() });
        }
        annots_of.push(annots);
        pages.push(PageView { id, stored, obj, fields, comments, links: Vec::new(), geometry });
    }
    // Links: annotations too, named like comments (one namespace of annotation ids).
    let page_ids: Vec<String> = pages.iter().map(|page| page_tool_id(&page.id)).collect();
    for link in kition_pdf_annot::links::list(doc) {
        let Some(page) = pages.get_mut(link.page) else { continue };
        let at = link.index.saturating_add(1);
        let dict = link.obj.and_then(|r| doc.get(r).as_dict().cloned()).or_else(|| {
            doc.get(page.obj)
                .as_dict()
                .and_then(|p| p.get(b"Annots").map(|o| doc.resolve(o)))
                .and_then(|list| list.as_array().and_then(|list| list.get(link.index)).and_then(|entry| doc.dict(entry)))
        });
        let (id, stored) = match dict.as_ref().and_then(|dict| stored_comment_id(doc, dict)) {
            Some(id) if seen_comments.insert(id.clone()) => (id, true),
            _ => {
                let id = match link.obj {
                    Some(r) => format!("a{}", key(r.num)),
                    None => format!("a{}/{at}", key(page.obj.num)),
                };
                seen_comments.insert(id.clone());
                (id, false)
            }
        };
        let mut f = Map::new();
        f.insert("id".into(), json!(id));
        if let Some(frame) = frame(&page.geometry, &link.rect) {
            f.insert("frame".into(), frame);
        }
        // Exactly one of where it goes: a web address, a page, or another action (a page
        // destination whose page the document does not have reads as the GoTo action it is).
        match &link.action {
            kition_pdf_annot::links::LinkAction::Uri(url) => f.insert("url".into(), json!(url)),
            kition_pdf_annot::links::LinkAction::Page(to) => match page_ids.get(*to) {
                Some(to) => f.insert("toPage".into(), json!(to)),
                None => f.insert("other".into(), json!("GoTo")),
            },
            kition_pdf_annot::links::LinkAction::Other(other) => f.insert("other".into(), json!(other)),
        };
        f.insert("border".into(), json!(link.style.border));
        // The border colour in the colour space the file writes it in (a link without one reads as
        // the colour its style draws with).
        if let Some(link_colour) = colour(&link.style.color.components()) {
            f.insert("color".into(), link_colour);
        }
        f.insert("strokeWidth".into(), quantised(link.style.width));
        f.insert("highlight".into(), json!(link.style.highlight.label().to_lowercase()));
        page.links.push(LinkView { id, stored, obj: link.obj, index: at, fields: f });
    }
    // The comments' fields, now that every comment has its id (a reply names its parent's), and
    // what their threads need of each.
    let mut parents: HashMap<String, Option<String>> = HashMap::new();
    let mut entries: Vec<ThreadEntry> = Vec::new();
    for (page_index, (page, annots)) in pages.iter_mut().zip(&annots_of).enumerate() {
        let geometry = page.geometry;
        for (place, (comment, (_, annot, _))) in page.comments.iter_mut().zip(annots).enumerate() {
            let reply_to = annot.get(b"IRT").and_then(|o| o.as_ref()).and_then(|r| by_obj.get(&r.num).cloned());
            let state = text(doc, annot, b"State");
            let width = annot
                .get(b"BS")
                .and_then(|o| doc.dict(o))
                .and_then(|bs| bs.get(b"W").map(|o| doc.resolve(o)).and_then(|o| o.as_f64()))
                .or_else(|| numbers(doc, annot.get(b"Border")).get(2).copied());
            let contents = text(doc, annot, b"Contents");
            let author = text(doc, annot, b"T");
            let modified = text(doc, annot, b"M").as_deref().and_then(iso_date);
            let stored_rect = numbers(doc, annot.get(b"Rect"));
            // `author` is the person's identity the kit wrote beside the name (`/KitionAuthor`),
            // else the file's author name, as the shared `Comment` reads it; `name` the name.
            let identity = text(doc, annot, kition_pdf_annot::AUTHOR_ID_KEY).filter(|id| !id.is_empty()).or_else(|| author.clone());
            let f = &mut comment.fields;
            f.insert("id".into(), json!(comment.id));
            if name(doc, annot, b"Subtype").is_some() {
                f.insert("kind".into(), json!(kind_word(&kition_pdf_annot::annotation_kind(doc, annot))));
            }
            f.insert("body".into(), json!(contents.clone().unwrap_or_default()));
            if let Some(identity) = &identity {
                f.insert("author".into(), json!(identity));
            }
            if let Some(author) = &author {
                f.insert("name".into(), json!(author));
            }
            if let Some(modified) = &modified {
                f.insert("modified".into(), json!(modified));
            }
            if let Some(frame) = frame(&geometry, &stored_rect) {
                f.insert("frame".into(), frame);
            }
            if let Some(colour) = colour(&numbers(doc, annot.get(b"C"))) {
                f.insert("color".into(), colour);
            }
            if let Some(fill) = colour(&numbers(doc, annot.get(b"IC"))) {
                f.insert("fill".into(), fill);
            }
            if let Some(opacity) = annot.get(b"CA").map(|o| doc.resolve(o)).and_then(|o| o.as_f64()).filter(|o| o.is_finite()) {
                f.insert("opacity".into(), quantised(opacity));
            }
            if let Some(width) = width.filter(|w| w.is_finite()) {
                f.insert("strokeWidth".into(), quantised(width));
            }
            f.insert("locked".into(), json!(flags(doc, annot) & LOCKED != 0));
            if let Some(reply_to) = &reply_to {
                f.insert("replyTo".into(), json!(comment_tool_id(reply_to)));
            }
            if let Some(state) = &state {
                f.insert("state".into(), json!(state_word(state)));
            }
            parents.insert(comment.id.clone(), reply_to.clone());
            // The rectangle as the renderer reads it: four numbers, else none at the origin.
            let user = match stored_rect.as_slice() {
                [a, b, c, d] => [a.min(*c) as f32, b.min(*d) as f32, a.max(*c) as f32, b.max(*d) as f32],
                _ => [0.0; 4],
            };
            // KitModel M23 `Comment`: `author` is the person's identity, else the file's author
            // name, and `created` the comment's date (`/M`); each left out when the file has none.
            let mut written = Map::new();
            if let Some(identity) = &identity {
                written.insert("author".into(), json!(identity));
            }
            if let Some(author) = &author {
                written.insert("name".into(), json!(author));
            }
            written.insert("body".into(), json!(contents.clone().unwrap_or_default()));
            if let Some(modified) = &modified {
                written.insert("created".into(), json!(modified));
            }
            // The people the body mentions (`kdm.CommentMentions`), from the annotation's private
            // key where the body still says them; left out when none.
            let mentions = kition_pdf_annot::annotation_mentions(doc, annot);
            if !mentions.is_empty() {
                written.insert("mentions".into(), json!(mentions));
            }
            written.insert("annotation".into(), json!(comment_tool_id(&comment.id)));
            entries.push(ThreadEntry {
                page: page_index,
                place,
                index: comment.index,
                id: comment.id.clone(),
                top: user[3],
                rect: geometry.view_rect(user),
                reply_to,
                state,
                comment: written,
            });
        }
    }
    let page_ids: Vec<String> = pages.iter().map(|page| page_tool_id(&page.id)).collect();
    let threads = threads(&mut pages, entries, &parents, &page_ids);
    let page_of: HashMap<usize, String> = pages.iter().enumerate().map(|(index, page)| (index, page_tool_id(&page.id))).collect();
    let mut fields = Vec::new();
    let mut seen_names = HashSet::new();
    let mut seen_fields = HashSet::new();
    for field in kition_pdf_forms::fields(doc) {
        if !seen_names.insert(field.name.clone()) {
            continue;
        }
        let dict = doc.get(field.obj).as_dict().cloned().unwrap_or_default();
        let (id, stored) = match text(doc, &dict, FIELD_ID_KEY).filter(|id| !id.is_empty()) {
            Some(id) if seen_fields.insert(id.clone()) => (id, true),
            _ if seen_fields.insert(field.name.clone()) => (field.name.clone(), false),
            // Another field's stored id is this one's name: the field cannot be named.
            _ => continue,
        };
        let mut f = Map::new();
        f.insert("id".into(), json!(id));
        f.insert("name".into(), json!(field.name));
        f.insert("kind".into(), json!(field.kind_word()));
        f.insert("value".into(), json!(field.value));
        f.insert("default".into(), json!(field.default));
        // The field flags as booleans of their own, in the words `form.listFields` reads.
        for (word, on) in flag_words(field.kind, field.flags) {
            f.insert(word.into(), json!(on));
        }
        if let Some(max_len) = field.max_len {
            f.insert("maxLength".into(), json!(max_len));
        }
        // A choice is an object (KitModel M28(e)): its export value and the text shown for it.
        f.insert("options".into(), field.options.iter().map(|(value, label)| json!({ "value": value, "label": label })).collect());
        if let Some(label) = &field.label {
            f.insert("label".into(), json!(label));
        }
        f.insert("appearance".into(), json!(field.da));
        // `/Q` 0, 1, 2 as the words a field's alignment is read in.
        f.insert(
            "align".into(),
            json!(match field.quadding {
                1 => "center",
                2 => "right",
                _ => "left",
            }),
        );
        // What its widget does on a trigger (`/A`, `/AA`: form.setActions) counts as its actions too.
        let triggers = field.widgets.first().and_then(|widget| doc.get(widget.obj).as_dict().cloned()).map(|widget| {
            let resolved = |key: &[u8]| widget.get(key).map(|action| (*doc.resolve(action)).clone());
            format!("{:?} {:?}", resolved(b"A"), resolved(b"AA"))
        });
        f.insert("actions".into(), json!(kition_kit::session::sha256_hex(format!("{:?} {:?} {triggers:?}", field.actions, field.button).as_bytes())));
        let widgets: Vec<Value> = field
            .widgets
            .iter()
            .map(|widget| {
                let mut w = Map::new();
                if let Some(page) = widget.page.and_then(|page| page_of.get(&page)) {
                    w.insert("page".into(), json!(page));
                }
                if let Some(frame) = widget.page.and_then(|page| pages.get(page)).and_then(|page| frame(&page.geometry, &widget.rect)) {
                    w.insert("frame".into(), frame);
                }
                if let Some(state) = &widget.state {
                    w.insert("state".into(), json!(state));
                }
                if let Some(on_state) = &widget.on_state {
                    w.insert("onState".into(), json!(on_state));
                }
                w.insert("locked".into(), json!(widget.locked));
                w.insert("hidden".into(), json!(widget.hidden));
                // `/MK /R` turns counterclockwise; an angle is stored clockwise (KitModel M29).
                w.insert("rotation".into(), json!((360 - widget.rotation.rem_euclid(360)) % 360));
                Value::Object(w)
            })
            .collect();
        f.insert("widgets".into(), json!(widgets));
        fields.push(FieldView { id, stored, name: field.name, obj: field.obj, fields: f });
    }
    let bookmarks = project_bookmarks(doc, &page_ids);
    Projection { pages, fields, bookmarks, threads }
}

/// What a thread needs of one comment annotation.
struct ThreadEntry {
    /// Its page (from 0), its place among the page's comments (from 0) and in `/Annots` (from 1).
    page: usize,
    place: usize,
    index: usize,
    id: String,
    /// The top edge of its rectangle in user space, which orders a page's comments.
    top: f32,
    /// Its rectangle in view space.
    rect: [f32; 4],
    reply_to: Option<String>,
    state: Option<String>,
    /// Its `Comment` object's fields.
    comment: Map<String, Value>,
}

/// Whether a state reply's state is a check mark's (`/StateModel /Marked`) rather than a review
/// state.
fn is_mark(state: &str) -> bool {
    matches!(state, "Marked" | "Unmarked")
}

/// A review or check state as the object model reads it: the file's `/State` name (`Accepted`,
/// `Cancelled`, `Marked`, ...) as a lower camel case word (`accepted`, `cancelled`, `marked`).
fn state_word(state: &str) -> String {
    let mut chars = state.chars();
    chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

/// The comment threads of `entries` (every comment annotation, in page and `/Annots` order), and
/// each thread's review state and check mark on its annotation (`reviewState`, `marked`). Document
/// order is by page, then by the top edge (highest first), then by place in `/Annots`.
fn threads(pages: &mut [PageView], mut entries: Vec<ThreadEntry>, parents: &HashMap<String, Option<String>>, page_ids: &[String]) -> Vec<ThreadView> {
    entries.sort_by(|a, b| a.page.cmp(&b.page).then(b.top.total_cmp(&a.top)));
    // The thread an annotation is in: the top-level annotation above it, at any depth, since deleting a comment takes
    // every reply under it (none for replies in a ring, which are under no comment). Each reply on the way is told once.
    let mut roots: HashMap<&str, Option<&str>> = HashMap::new();
    let mut under: HashMap<&str, Vec<usize>> = HashMap::new();
    for (at, entry) in entries.iter().enumerate().filter(|(_, entry)| entry.reply_to.is_some()) {
        let mut way: Vec<&str> = Vec::new();
        let mut up = entry.id.as_str();
        let root = loop {
            if let Some(known) = roots.get(up) {
                break *known;
            }
            // Until the way up is known it ends nowhere: so does one that comes back to itself.
            roots.insert(up, None);
            way.push(up);
            match parents.get(up).and_then(Option::as_deref) {
                Some(parent) => up = parent,
                None => break Some(up),
            }
        };
        for id in way {
            roots.insert(id, root);
        }
        if let Some(root) = root {
            under.entry(root).or_default().push(at);
        }
    }
    let mut threads = Vec::new();
    for entry in entries.iter().filter(|entry| entry.reply_to.is_none()) {
        let replies: Vec<&ThreadEntry> = under.get(entry.id.as_str()).into_iter().flatten().filter_map(|at| entries.get(*at)).collect();
        let review_state = replies.iter().rev().filter_map(|reply| reply.state.as_deref()).find(|state| !is_mark(state)).map(str::to_owned);
        let marked = replies.iter().rev().filter_map(|reply| reply.state.as_deref()).find(|state| is_mark(state)) == Some("Marked");
        let resolved = review_state
            .as_deref()
            .and_then(kition_pdf_annot::ReviewState::from_name)
            .is_some_and(|state| state != kition_pdf_annot::ReviewState::None);
        let mut comments = vec![ThreadComment { id: entry.id.clone(), fields: entry.comment.clone() }];
        comments.extend(
            replies.iter().filter(|reply| reply.state.is_none()).map(|reply| ThreadComment { id: reply.id.clone(), fields: reply.comment.clone() }),
        );
        let mut fields = Map::new();
        fields.insert("id".into(), json!(entry.id));
        let mut anchor = Map::new();
        if let Some(page) = page_ids.get(entry.page) {
            anchor.insert("page".into(), json!(page));
        }
        anchor.insert("point".into(), json!({ "x": view_number(entry.rect[0]), "y": view_number(entry.rect[1]) }));
        anchor.insert("label".into(), json!(format!("Page {}", entry.page + 1)));
        fields.insert("anchor".into(), Value::Object(anchor));
        fields.insert("resolved".into(), json!(resolved));
        fields.insert("annotation".into(), json!(comment_tool_id(&entry.id)));
        threads.push(ThreadView {
            id: entry.id.clone(),
            page: entry.page,
            index: entry.index,
            rect: entry.rect,
            review_state,
            marked,
            fields,
            comments,
        });
    }
    // The annotation of a thread holds its review state and check mark; a reply holds neither.
    let by_id: HashMap<&str, &ThreadView> = threads.iter().map(|thread| (thread.id.as_str(), thread)).collect();
    for entry in &entries {
        let Some(comment) = pages.get_mut(entry.page).and_then(|page| page.comments.get_mut(entry.place)) else { continue };
        let thread = if entry.reply_to.is_none() { by_id.get(entry.id.as_str()).copied() } else { None };
        if let Some(state) = thread.and_then(|thread| thread.review_state.as_ref()) {
            comment.fields.insert("reviewState".into(), json!(state_word(state)));
        }
        comment.fields.insert("marked".into(), json!(thread.is_some_and(|thread| thread.marked)));
    }
    threads
}

/// The document's bookmarks as a tree ([`bookmark_id`] names them), as the outline listing reads
/// them (bookmarks deeper than its depth are left out).
fn project_bookmarks(doc: &Document, page_ids: &[String]) -> Vec<BookmarkView> {
    let listed = kition_pdf_organize::bookmarks(doc);
    // Listing order is depth first: a bookmark's parent is the last one listed at its path's
    // parent. Built as a flat arena, then nested.
    let mut flat: Vec<(BookmarkView, Option<usize>)> = Vec::with_capacity(listed.len());
    let mut last_at_depth: Vec<usize> = Vec::new();
    for item in listed {
        let depth = item.path.len().saturating_sub(1);
        last_at_depth.truncate(depth);
        let parent = if depth == 0 { None } else { last_at_depth.get(depth - 1).copied() };
        if depth > 0 && parent.is_none() {
            continue;
        }
        let view = BookmarkView {
            id: String::new(),
            obj: item.obj,
            path: item.path.clone(),
            ambiguous: false,
            fields: Map::from_iter(
                [
                    Some(("title".to_owned(), json!(item.title))),
                    // A bookmark that goes to no page has no `page`.
                    item.page.and_then(|page| page_ids.get(page)).map(|page| ("page".to_owned(), json!(page))),
                    Some(("expanded".to_owned(), json!(item.open))),
                ]
                .into_iter()
                .flatten(),
            ),
            children: Vec::new(),
        };
        last_at_depth.push(flat.len());
        flat.push((view, parent));
    }
    // Ids, in listing order (a parent before its children): by title among the siblings.
    let mut seen: HashMap<(Option<usize>, String), usize> = HashMap::new();
    let mut titles: HashMap<(Option<usize>, String), usize> = HashMap::new();
    for (view, parent) in &flat {
        let title = view.fields.get("title").and_then(Value::as_str).unwrap_or_default().to_owned();
        *titles.entry((*parent, title)).or_default() += 1;
    }
    for at in 0..flat.len() {
        let parent = flat[at].1;
        let title = flat[at].0.fields.get("title").and_then(Value::as_str).unwrap_or_default().to_owned();
        let occurrence = {
            let n = seen.entry((parent, title.clone())).or_default();
            *n += 1;
            *n
        };
        let (parent_id, parent_ambiguous) = match parent.and_then(|p| flat.get(p)) {
            Some((view, _)) => (Some(view.id.clone()), view.ambiguous),
            None => (None, false),
        };
        let shared = titles.get(&(parent, title.clone())).copied().unwrap_or(1) > 1;
        let id = bookmark_id(parent_id.as_deref(), &title, occurrence);
        let view = &mut flat[at].0;
        view.ambiguous = parent_ambiguous || shared;
        view.fields.insert("id".into(), json!(id));
        view.id = id;
    }
    // Nested: children last to first, each into its parent.
    let mut slots: Vec<Option<BookmarkView>> = Vec::with_capacity(flat.len());
    let mut parents = Vec::with_capacity(flat.len());
    for (view, parent) in flat {
        slots.push(Some(view));
        parents.push(parent);
    }
    for at in (0..slots.len()).rev() {
        let Some(parent) = parents[at] else { continue };
        if let Some(view) = slots[at].take()
            && let Some(Some(holder)) = slots.get_mut(parent)
        {
            holder.children.insert(0, view);
        }
    }
    slots.into_iter().flatten().collect()
}

/// A field's flags (`/Ff`) as the booleans `form.listFields` reads: `readOnly` and `required` of
/// every field, and the flags of its kind (a text field's `multiline`, `scroll`, …; a choice
/// field's `sort`, `editable`, …; a radio group's `radiosInUnison`).
pub fn flag_words(kind: kition_pdf_forms::FieldKind, flags: u32) -> Vec<(&'static str, bool)> {
    use kition_pdf_forms::FieldKind;
    use kition_pdf_forms::flags as ff;
    let on = |bit: u32| flags & bit != 0;
    let mut words = vec![("readOnly", on(ff::READ_ONLY)), ("required", on(ff::REQUIRED))];
    match kind {
        FieldKind::Text => words.extend([
            ("multiline", on(ff::MULTILINE)),
            ("scroll", !on(ff::DO_NOT_SCROLL)),
            ("richText", on(ff::RICH_TEXT)),
            ("password", on(ff::PASSWORD)),
            ("fileSelect", on(ff::FILE_SELECT)),
            ("spellCheck", !on(ff::DO_NOT_SPELL_CHECK)),
            ("comb", on(ff::COMB)),
        ]),
        FieldKind::Combo | FieldKind::List => words.extend([
            ("sort", on(ff::SORT)),
            ("editable", on(ff::EDIT)),
            ("multiSelect", on(ff::MULTI_SELECT)),
            ("spellCheck", !on(ff::DO_NOT_SPELL_CHECK)),
            ("commitImmediately", on(ff::COMMIT_ON_SEL_CHANGE)),
        ]),
        FieldKind::Radio => words.push(("radiosInUnison", on(ff::RADIOS_IN_UNISON))),
        _ => {}
    }
    words
}

/// A fresh id for a page: random, so two KDM states never make the same one.
fn fresh_id() -> String {
    kition_kit::kdm::DocId::new().to_string()
}

/// Writes ids into `doc`'s pages, comments, links and form fields so that they survive another
/// program's rewrite: every page, link and field the edit made (not in `before`) gets a fresh id;
/// with `all` (before a full rewrite of the kit's own) every page, comment, link and field without
/// one gets the id the projection gives it now. Comments the edit made have their `/NM` already.
pub fn stamp(doc: &mut Document, before: &Document, all: bool, key: &dyn Fn(u32) -> String) {
    let had: HashSet<u32> = kition_pdf_organize::pages(before).map(|pages| pages.into_iter().map(|page| page.obj.num).collect()).unwrap_or_default();
    // An object of `before` with this number that is of the same kind: not one the edit made.
    let existed = |num: u32, kind: &[u8], key: &[u8]| {
        before.get(ObjRef { num, generation: before.generation(num) }).as_dict().is_some_and(|dict| dict.name(key) == Some(kind))
    };
    let view = project_keyed(doc, key);
    for page in &view.pages {
        let new = !had.contains(&page.obj.num);
        if !page.stored && (new || all) {
            let id = if new { fresh_id() } else { page.id.clone() };
            let _ = set_page_id(doc, page.obj, &id);
        }
        for link in page.links.iter().filter(|link| !link.stored) {
            let Some(obj) = link.obj else { continue };
            let new = !existed(obj.num, b"Link", b"Subtype");
            if new || all {
                let id = if new { fresh_id() } else { link.id.clone() };
                let _ = doc.update_dict(obj, |dict| dict.set(b"NM".to_vec(), PdfString::text(&id)));
            }
        }
        for comment in page.comments.iter().filter(|comment| !comment.stored) {
            let Some(obj) = comment.obj else { continue };
            // A copied annotation may carry an original's /NM. The projection detects the
            // duplicate; stamp the new object with its own identity before saving it.
            let subtype = doc.get(obj).as_dict().and_then(|dict| dict.name(b"Subtype")).map(<[u8]>::to_vec).unwrap_or_default();
            let new = !existed(obj.num, &subtype, b"Subtype");
            if new || all {
                let id = if new { fresh_id() } else { comment.id.clone() };
                let _ = doc.update_dict(obj, |dict| dict.set(b"NM".to_vec(), PdfString::text(&id)));
            }
        }
    }
    let fields_before: HashSet<u32> = kition_pdf_forms::fields(before).into_iter().map(|field| field.obj.num).collect();
    for field in view.fields.iter().filter(|field| !field.stored) {
        let new = !fields_before.contains(&field.obj.num);
        if new || all {
            let id = if new { fresh_id() } else { field.id.clone() };
            let _ = doc.update_dict(field.obj, |dict| dict.set(FIELD_ID_KEY.to_vec(), PdfString::text(&id)));
        }
    }
}

/// Puts `id` into a page's private data (`/PieceInfo /KitionPDF`). The data dictionary's
/// `/LastModified` (required) is a fixed date: the entry is an identity, never content that
/// changes. What other programs keep in `/PieceInfo` stays, also where the page only refers to it
/// (several pages may share one, and an id is one page's, so the page gets a dictionary of its
/// own); one that cannot be read is left as it is, and the page without an id.
fn set_page_id(doc: &mut Document, page: ObjRef, id: &str) -> Result<(), CosError> {
    let mut piece = match doc.get(page).as_dict() {
        Some(dict) => doc.read_dict(dict, b"PieceInfo")?,
        None => return Err(CosError::NotADictionary(page)),
    };
    let mut private = Dict::new();
    private.set(PAGE_ID_KEY.to_vec(), PdfString::text(id));
    let mut data = Dict::new();
    data.set(b"LastModified".to_vec(), PdfString::literal(b"D:20260101000000Z".to_vec()));
    data.set(b"Private".to_vec(), Object::Dict(private));
    piece.set(PIECE.to_vec(), Object::Dict(data));
    doc.update_dict(page, |page| {
        page.set(b"PieceInfo".to_vec(), Object::Dict(piece));
        if !page.contains(b"LastModified") {
            page.set(b"LastModified".to_vec(), PdfString::literal(b"D:20260101000000Z".to_vec()));
        }
    })
}

/// The register fields and the text fields of a type, as `model/schema.json` declares them.
#[derive(Default)]
struct Kinds {
    registers: Vec<String>,
    texts: Vec<String>,
}

/// [`Kinds`] of every type of the schema.
static KINDS: LazyLock<HashMap<String, Kinds>> = LazyLock::new(|| {
    let schema: Value = serde_json::from_str(crate::SCHEMA).unwrap_or_default();
    let mut out = HashMap::new();
    for (ty, def) in schema.get("types").and_then(Value::as_object).into_iter().flatten() {
        let mut kinds = Kinds::default();
        for (name, field) in def.get("fields").and_then(Value::as_object).into_iter().flatten() {
            match field.get("kind").and_then(Value::as_str) {
                Some("text") => kinds.texts.push(name.clone()),
                Some("list" | "map" | "tree") => {}
                _ => kinds.registers.push(name.clone()),
            }
        }
        out.insert(ty.clone(), kinds);
    }
    out
});

/// The register fields of `ty`: what the projection leaves out of an object is unset.
fn registers(ty: &str) -> &'static [String] {
    KINDS.get(ty).map(|kinds| kinds.registers.as_slice()).unwrap_or(&[])
}

/// Whether `field` of `ty` is a `text` field (the projection gives its text as a string).
fn is_text(ty: &str, field: &str) -> bool {
    KINDS.get(ty).is_some_and(|kinds| kinds.texts.iter().any(|text| text == field))
}

/// Whether the KDM state's objects differ from the projection of `doc` (an old KDM state without
/// them, or one whose merge left them behind its view).
pub fn differs(kdm_state: &kition_kit::kdm::KdmState, doc: &Document, ids: &crate::Ids) -> bool {
    let view = project_keyed(doc, &keyer(ids));
    let root = root_id();
    // Every field the projection gives holds its value, and every register it leaves out is unset.
    let fields_equal = |object: &ObjectId, ty: &str, fields: &Map<String, Value>| {
        fields.iter().all(|(field, value)| {
            if is_text(ty, field) {
                kdm_state.text(object, field).ok().as_deref() == value.as_str()
            } else {
                kdm_state.get(object, field).ok().as_ref() == Some(value)
            }
        }) && registers(ty)
            .iter()
            .filter(|field| !fields.contains_key(field.as_str()))
            .all(|field| kdm_state.get(object, field).ok().is_none_or(|value| value.is_null()))
    };
    let Ok(pages) = kdm_state.list(&root, "pages") else { return true };
    if pages.len() != view.pages.len() {
        return true;
    }
    for (object, page) in pages.iter().zip(&view.pages) {
        if !fields_equal(object, "Page", &page.fields) {
            return true;
        }
        let Ok(comments) = kdm_state.list(object, "annotations") else { return true };
        if comments.len() != page.comments.len()
            || comments.iter().zip(&page.comments).any(|(object, comment)| !fields_equal(object, "Annotation", &comment.fields))
        {
            return true;
        }
        let Ok(links) = kdm_state.list(object, "links") else { return true };
        if links.len() != page.links.len() || links.iter().zip(&page.links).any(|(object, link)| !fields_equal(object, "Link", &link.fields)) {
            return true;
        }
    }
    let Ok(fields) = kdm_state.list(&root, "fields") else { return true };
    if fields.len() != view.fields.len() || fields.iter().zip(&view.fields).any(|(object, field)| !fields_equal(object, "Field", &field.fields)) {
        return true;
    }
    // Comment threads, each with its comments.
    let Ok(threads) = kdm_state.list(&root, "comments") else { return true };
    if threads.len() != view.threads.len() {
        return true;
    }
    for (object, thread) in threads.iter().zip(&view.threads) {
        if !fields_equal(object, "CommentThread", &thread.fields) {
            return true;
        }
        let Ok(comments) = kdm_state.list(object, "comments") else { return true };
        if comments.len() != thread.comments.len()
            || comments.iter().zip(&thread.comments).any(|(object, comment)| !fields_equal(object, "Comment", &comment.fields))
        {
            return true;
        }
    }
    // Bookmarks, level by level.
    let mut levels: Vec<(ObjectId, &[BookmarkView])> = vec![(root.clone(), &view.bookmarks)];
    while let Some((holder, wanted)) = levels.pop() {
        let field = if holder == root { "bookmarks" } else { "children" };
        let Ok(held) = kdm_state.list(&holder, field) else { return true };
        if held.len() != wanted.len() {
            return true;
        }
        for (object, bookmark) in held.iter().zip(wanted) {
            if !fields_equal(object, "Bookmark", &bookmark.fields) {
                return true;
            }
            levels.push((object.clone(), &bookmark.children));
        }
    }
    false
}

// ---- Keeping the KDM state's objects in step ----

/// Objects of a list by tool id, in order.
type Named = Vec<(String, ObjectId)>;
/// Wanted objects of a list: tool id and fields, in order.
type Wanted<'a> = Vec<(String, &'a Map<String, Value>)>;

/// The objects of one type the KDM state holds now: tool id → object id, first one kept.
fn held(tx: &Tx<'_>, owner: &ObjectId, field: &str, key: &str) -> KdmResult<(Vec<ObjectId>, Named)> {
    let items = tx.list_items(owner, field)?;
    let mut named = Vec::with_capacity(items.len());
    for item in &items {
        // An object a merge left in the list after another KDM state deleted it reads as no id: it
        // is taken out.
        let id = if tx.exists(item) { tx.get(item, key)?.as_str().unwrap_or_default().to_owned() } else { String::new() };
        named.push((id, item.clone()));
    }
    Ok((items, named))
}

/// Makes object `id` of type `ty` hold `fields`: every register that differs is set, every text
/// field given is written, and every register `fields` leaves out is unset.
fn set_fields(tx: &mut Tx<'_>, id: &ObjectId, ty: &str, fields: &Map<String, Value>) -> KdmResult<()> {
    for (field, value) in fields {
        if is_text(ty, field) {
            let before = tx.text(id, field)?;
            let after = value.as_str().unwrap_or_default();
            if before != after {
                kition_kit::session::write_text(tx, id, field, &before, after).map_err(crate::kdm_err)?;
            }
            continue;
        }
        if tx.get(id, field)? != *value {
            tx.set(id, field, value.clone())?;
        }
    }
    for field in registers(ty) {
        if fields.contains_key(field.as_str()) || tx.get(id, field)?.is_null() {
            continue;
        }
        tx.set(id, field, Value::Null)?;
    }
    Ok(())
}

/// Makes `owner.field` hold, in order, one object of type `ty` per entry of `wanted` (by tool id
/// `key`), creating, moving, updating and deleting objects as needed. `reuse` gives an object of
/// the same tool id held elsewhere (a comment whose page changed), taken out of there first.
/// Answers the objects in order.
#[allow(clippy::too_many_arguments)]
fn sync_list(
    tx: &mut Tx<'_>,
    owner: &ObjectId,
    field: &str,
    ty: &str,
    key: &str,
    wanted: &[(String, &Map<String, Value>)],
    reuse: &mut HashMap<String, ObjectId>,
    gone: &mut Vec<ObjectId>,
) -> KdmResult<Vec<ObjectId>> {
    let (_, named) = held(tx, owner, field, key)?;
    let want: HashSet<&str> = wanted.iter().map(|(id, _)| id.as_str()).collect();
    // Out of the list: what is no longer wanted here, and every second object of one tool id.
    let mut seen = HashSet::new();
    let mut keep: Vec<(String, ObjectId)> = Vec::new();
    let mut remove = Vec::new();
    for (at, (id, object)) in named.iter().enumerate() {
        if want.contains(id.as_str()) && seen.insert(id.clone()) {
            keep.push((id.clone(), object.clone()));
        } else {
            remove.push((at, object.clone(), id.clone()));
        }
    }
    for (at, object, id) in remove.into_iter().rev() {
        tx.list_remove(owner, field, at)?;
        // Kept for another list (a comment on another page now) unless nothing wants it.
        if !reuse.contains_key(&id) && !id.is_empty() {
            reuse.insert(id, object);
        } else {
            gone.push(object);
        }
    }
    // In order: each wanted entry at its place, moved, taken from elsewhere or made.
    let mut order: Vec<String> = keep.iter().map(|(id, _)| id.clone()).collect();
    let mut objects: HashMap<String, ObjectId> = keep.into_iter().collect();
    let mut out = Vec::with_capacity(wanted.len());
    for (index, (id, fields)) in wanted.iter().enumerate() {
        let object = match order.iter().position(|held| held == id) {
            Some(at) => {
                if at != index {
                    tx.list_move(owner, field, at, index)?;
                    let moved = order.remove(at);
                    order.insert(index, moved);
                }
                objects.get(id).cloned().ok_or_else(|| kition_kit::kdm::KdmError::Engine(format!("{ty} {id} is not held")))?
            }
            None => {
                let object = match reuse.remove(id) {
                    Some(object) => object,
                    None => {
                        let registers: Map<String, Value> =
                            fields.iter().filter(|(field, _)| !is_text(ty, field)).map(|(field, value)| (field.clone(), value.clone())).collect();
                        let object = tx.create(ty, registers)?;
                        for (field, value) in fields.iter().filter(|(field, _)| is_text(ty, field)) {
                            if let Some(text) = value.as_str().filter(|text| !text.is_empty()) {
                                tx.text_insert(&object, field, 0, text)?;
                            }
                        }
                        object
                    }
                };
                tx.list_insert(owner, field, index, &object)?;
                order.insert(index, id.clone());
                objects.insert(id.clone(), object.clone());
                object
            }
        };
        set_fields(tx, &object, ty, fields)?;
        out.push(object);
    }
    Ok(out)
}

/// Keeps the KDM state's `Page`, `Annotation`, `Link`, `Field`, `Bookmark`, `CommentThread` and
/// `Comment` objects in step with `doc`.
pub fn sync(tx: &mut Tx<'_>, doc: &Document, ids: &crate::Ids) -> KdmResult<()> {
    sync_projection(tx, &project_keyed(doc, &keyer(ids)))
}

/// Names an object number by its overlay key in `ids` (its number when it has none).
pub fn keyer(ids: &crate::Ids) -> impl Fn(u32) -> String + '_ {
    move |num| ids.known_key(num).unwrap_or_else(|| num.to_string())
}

/// [`sync`] with the projection read already.
pub fn sync_projection(tx: &mut Tx<'_>, view: &Projection) -> KdmResult<()> {
    let root = root_id();
    let mut reuse: HashMap<String, ObjectId> = HashMap::new();
    let mut gone = Vec::new();
    // Annotations first leave the pages that no longer have them, so one that moved to another
    // page is kept (its id) rather than deleted and made again.
    let wanted_pages: Vec<(String, &Map<String, Value>)> = view.pages.iter().map(|page| (page.id.clone(), &page.fields)).collect();
    let mut comment_pages: BTreeMap<String, Wanted<'_>> = BTreeMap::new();
    for page in &view.pages {
        comment_pages.insert(page.id.clone(), page.comments.iter().map(|comment| (comment.id.clone(), &comment.fields)).collect());
    }
    let mut page_reuse = HashMap::new();
    let mut gone_pages = Vec::new();
    let pages = sync_list(tx, &root, "pages", "Page", "id", &wanted_pages, &mut page_reuse, &mut gone_pages)?;
    // A page that is gone takes its annotations out first (held elsewhere now, or gone).
    for page in gone_pages.iter().chain(page_reuse.values()) {
        if !tx.exists(page) {
            continue;
        }
        let items = tx.list_items(page, "annotations")?;
        for (at, item) in items.iter().enumerate().rev() {
            tx.list_remove(page, "annotations", at)?;
            let id = if tx.exists(item) { tx.get(item, "id")?.as_str().unwrap_or_default().to_owned() } else { String::new() };
            if reuse.contains_key(&id) || id.is_empty() {
                gone.push(item.clone());
            } else {
                reuse.insert(id, item.clone());
            }
        }
        gone.push(page.clone());
    }
    // Annotations that left their page: out of every page first.
    let mut wanted_by_page = Vec::new();
    for (object, page) in pages.iter().zip(&view.pages) {
        let list = comment_pages.remove(&page.id).unwrap_or_default();
        let keep: HashSet<&str> = list.iter().map(|(id, _)| id.as_str()).collect();
        let (_, named) = held(tx, object, "annotations", "id")?;
        for (at, (id, item)) in named.iter().enumerate().rev() {
            if !keep.contains(id.as_str()) {
                tx.list_remove(object, "annotations", at)?;
                if reuse.contains_key(id) || id.is_empty() {
                    gone.push(item.clone());
                } else {
                    reuse.insert(id.clone(), item.clone());
                }
            }
        }
        wanted_by_page.push((object.clone(), list));
    }
    for (object, list) in &wanted_by_page {
        sync_list(tx, object, "annotations", "Annotation", "id", list, &mut reuse, &mut gone)?;
    }
    // Links: out of every page that no longer has them first, so one that moved is kept.
    let mut link_reuse: HashMap<String, ObjectId> = HashMap::new();
    for (object, page) in pages.iter().zip(&view.pages) {
        let keep: HashSet<&str> = page.links.iter().map(|link| link.id.as_str()).collect();
        let (_, named) = held(tx, object, "links", "id")?;
        for (at, (id, item)) in named.iter().enumerate().rev() {
            if !keep.contains(id.as_str()) {
                tx.list_remove(object, "links", at)?;
                if link_reuse.contains_key(id) || id.is_empty() {
                    gone.push(item.clone());
                } else {
                    link_reuse.insert(id.clone(), item.clone());
                }
            }
        }
    }
    for (object, page) in pages.iter().zip(&view.pages) {
        let list: Wanted<'_> = page.links.iter().map(|link| (link.id.clone(), &link.fields)).collect();
        sync_list(tx, object, "links", "Link", "id", &list, &mut link_reuse, &mut gone)?;
    }
    gone.extend(link_reuse.into_values());
    let wanted_fields: Vec<(String, &Map<String, Value>)> = view.fields.iter().map(|field| (field.id.clone(), &field.fields)).collect();
    let mut field_reuse = HashMap::new();
    sync_list(tx, &root, "fields", "Field", "id", &wanted_fields, &mut field_reuse, &mut gone)?;
    gone.extend(field_reuse.into_values());
    // Comment threads (KitModel M23) in the root's `comments`, by the id of their annotation, each
    // with its comments. A thread taken out takes its comments with it.
    let wanted_threads: Wanted<'_> = view.threads.iter().map(|thread| (thread.id.clone(), &thread.fields)).collect();
    let mut thread_reuse: HashMap<String, ObjectId> = HashMap::new();
    let threads = sync_list(tx, &root, "comments", "CommentThread", "id", &wanted_threads, &mut thread_reuse, &mut gone)?;
    for thread in thread_reuse.into_values() {
        if tx.exists(&thread) {
            gone.extend(tx.list_items(&thread, "comments")?);
        }
        gone.push(thread);
    }
    let mut comment_reuse: HashMap<String, ObjectId> = HashMap::new();
    for (object, thread) in threads.iter().zip(&view.threads) {
        // A comment is held by its `annotation`, the annotation's tool id.
        let list: Wanted<'_> = thread.comments.iter().map(|comment| (comment_tool_id(&comment.id), &comment.fields)).collect();
        sync_list(tx, object, "comments", "Comment", "annotation", &list, &mut comment_reuse, &mut gone)?;
    }
    gone.extend(comment_reuse.into_values());
    // Bookmarks, level by level from the top: one that moved to another parent has another id.
    let mut bookmark_reuse: HashMap<String, ObjectId> = HashMap::new();
    let mut levels: Vec<(ObjectId, &str, &[BookmarkView])> = vec![(root.clone(), "bookmarks", &view.bookmarks)];
    while let Some((holder, field, wanted)) = levels.pop() {
        let list: Wanted<'_> = wanted.iter().map(|bookmark| (bookmark.id.clone(), &bookmark.fields)).collect();
        let objects = sync_list(tx, &holder, field, "Bookmark", "id", &list, &mut bookmark_reuse, &mut gone)?;
        for (object, bookmark) in objects.into_iter().zip(wanted) {
            levels.push((object, "children", &bookmark.children));
        }
    }
    // A bookmark taken out of a list takes its children with it.
    let mut out: Vec<ObjectId> = bookmark_reuse.into_values().collect();
    while let Some(object) = out.pop() {
        if tx.exists(&object) {
            out.extend(tx.list_items(&object, "children")?);
        }
        gone.push(object);
    }
    gone.extend(reuse.into_values());
    let mut deleted = HashSet::new();
    for object in gone {
        if deleted.insert(object.clone()) && tx.exists(&object) {
            tx.delete(&object)?;
        }
    }
    Ok(())
}

/// `projection` with the session's comment user ids ([`kition_pdf_annot::CommentIds`]) where its
/// objects hold none: a comment's `author` when it is only the name the file gives, and its
/// `mentions` when it has none and its text is the one they were given for.
pub fn with_comment_ids(projection: &mut Projection, ids: &kition_pdf_annot::CommentIds) {
    let author_of = |id: &str, fields: &mut Map<String, Value>| {
        let Some(author) = ids.author(id) else { return };
        let name = fields.get("name").and_then(Value::as_str).map(str::to_owned);
        let held = fields.get("author").and_then(Value::as_str).map(str::to_owned);
        if held.is_none() || held == name {
            fields.insert("author".into(), json!(author));
        }
    };
    for page in &mut projection.pages {
        for comment in &mut page.comments {
            author_of(&comment.id, &mut comment.fields);
        }
    }
    for thread in &mut projection.threads {
        for comment in &mut thread.comments {
            author_of(&comment.id, &mut comment.fields);
            if !comment.fields.contains_key("mentions") {
                let body = comment.fields.get("body").and_then(Value::as_str).unwrap_or_default().to_owned();
                if let Some(mentions) = ids.mentions(&comment.id, &body).filter(|mentions| !mentions.is_empty()) {
                    comment.fields.insert("mentions".into(), json!(mentions));
                }
            }
        }
    }
}
