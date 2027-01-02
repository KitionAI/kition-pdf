//! Edit a PDF ▸ Edit text: the text lines already on a page, and replacing a line's text in place.
//!
//! A *line* is a run of text-showing operators inside one `BT … ET` on the same baseline, read
//! from one content stream. Replacing it rewrites only that stream (as a new object, since content
//! streams may be shared): the first operator of the line shows the new text, the others are
//! dropped, and every positioning operator stays, so the lines after it keep their places
//! (`Td`, `T*` and friends move from the line matrix, which showing text doesn't change). Text that
//! follows the line without a positioning operator of its own keeps its distance from it ([`settled`]).
//!
//! The new text uses the line's own font when every character has a code and a glyph in it, and what
//! stays of the old text its own codes and places ([`crate::own_codes`]);
//! otherwise it is set in Helvetica (WinAnsi), and the result says the font was substituted. Signs the
//! file gives no meaning can only be shown by the line's own font, and text written from right to left is
//! in the file in the order it is seen: an edit that would lose either is refused.
//! Reflowing a paragraph to a new width is not done here (see `edit.text-reflow`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use kition_pdf_content::{Matrix, Op, Pieces, parse, serialize_ops};
use kition_pdf_cos::{Dict, Document, Object, PdfString, Stream};
use kition_pdf_fonts::pdf::Metrics;
use kition_pdf_fonts::{GlyphError, KitionFont, japanese_face_has, japanese_glyph_from};

use crate::EditError;
use crate::own_codes::{self, Look, Unfit, Unit};
use crate::unread::{self, Unread};

/// One line of existing text.
#[derive(Clone, Debug, PartialEq)]
pub struct TextLine {
    /// The line's text as shown.
    pub text: String,
    /// Its box in user space.
    pub rect: [f64; 4],
    /// The font's resource name and `/BaseFont` (or Type 3 descriptor's `/FontName`), and its size in text space.
    pub font: String,
    pub base_font: String,
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    /// The current fill colour as RGB.
    pub color: [f64; 3],
    /// Whether new text in this font can only be shown by substituting another font (no
    /// Unicode mapping for the line, so nothing could be reused).
    pub decodable: bool,
    /// The content stream piece the line starts in, and its operators (indices into the page's
    /// streams parsed joined).
    stream: usize,
    ops: Vec<usize>,
    /// Its runs, as they are drawn, when it is read to be shown elsewhere.
    runs: Vec<Run>,
    /// The direction it reads in then ([`Frame`]).
    turn: u16,
    /// What the page marks it as, when it is read to be shown elsewhere.
    mark: Option<Mark>,
    /// Where the line starts: text matrix (text space), the state there, and its `BT`.
    origin: Origin,
}

/// Text and graphics state captured for rewriting.
#[derive(Clone, Debug, PartialEq)]
struct TextState {
    font: Option<(String, f64)>,
    char_spacing: f64,
    word_spacing: f64,
    scale: f64,
    leading: f64,
    rise: f64,
    fill: Vec<Op>,
}

impl TextState {
    fn of(ts: &Ts) -> Self {
        TextState {
            font: ts.font.as_ref().map(|(n, _)| (String::from_utf8_lossy(n).into_owned(), ts.size)),
            char_spacing: ts.char_spacing,
            word_spacing: ts.word_spacing,
            scale: ts.scale,
            leading: ts.leading,
            rise: ts.rise,
            fill: ts.fill.clone(),
        }
    }

    /// Operators that set this state (inside a text object).
    fn ops(&self) -> Vec<Op> {
        let n = kition_pdf_content::num;
        let mut v = Vec::new();
        if let Some((f, size)) = &self.font {
            v.push(Op::new("Tf", vec![Object::name(f), n(*size)]));
        }
        v.push(Op::new("Tc", vec![n(self.char_spacing)]));
        v.push(Op::new("Tw", vec![n(self.word_spacing)]));
        v.push(Op::new("Tz", vec![n(self.scale * 100.0)]));
        v.push(Op::new("TL", vec![n(self.leading)]));
        v.push(Op::new("Ts", vec![n(self.rise)]));
        v.extend(self.fill.iter().cloned());
        v
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Origin {
    tm: [f64; 6],
    /// The text line matrix there (where the next line's Td/T* starts from).
    tlm: [f64; 6],
    /// Text-space units → user space (the scale of the text rendering matrix's y axis).
    k: f64,
    /// The CTM there (current space → page space), for moving the paragraph in page space.
    ctm: [f64; 6],
    baseline: f64,
    x: f64,
    state: TextState,
    bt_op: usize,
    bt_state: TextState,
}

/// A paragraph: consecutive lines in one stream with the same font and size, aligned on the left
/// and regularly spaced.
#[derive(Clone, Debug, PartialEq)]
pub struct TextBlock {
    /// The lines' text joined with spaces (lines that ended in a hyphen are joined directly).
    pub text: String,
    pub rect: [f64; 4],
    /// The font's resource name and `/BaseFont`, as a line has them.
    pub font: String,
    pub base_font: String,
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    /// The text fill colour as RGB, used by the visual editor and preserved when no colour
    /// override is requested.
    pub color: [f64; 3],
    /// Indexes into [`text_lines`].
    pub lines: Vec<usize>,
}

impl TextLine {
    /// The baseline's height in user space.
    pub fn origin_baseline(&self) -> f64 {
        self.origin.baseline
    }
}

/// What replacing a line did.
#[derive(Clone, Debug, PartialEq)]
pub struct LineEdit {
    /// `Some(font)` when the line's font couldn't show the new text and Helvetica was used.
    pub substituted: Option<String>,
}

#[derive(Clone)]
struct Ts {
    ctm: Matrix,
    /// The operators that set the current fill colour (`g`, `rg`, `k`, or `cs` + `sc`/`scn`).
    fill: Vec<Op>,
    font: Option<(Vec<u8>, Rc<Metrics>)>,
    size: f64,
    char_spacing: f64,
    word_spacing: f64,
    scale: f64,
    leading: f64,
    rise: f64,
    render_mode: i64,
}

fn content_streams(doc: &Document, page: &Dict) -> Vec<(Object, Vec<u8>)> {
    let list: Vec<Object> = match page.get(b"Contents") {
        None => Vec::new(),
        Some(c) => match &*doc.resolve(c) {
            Object::Array(a) => a.clone(),
            _ => vec![c.clone()],
        },
    };
    list.into_iter()
        .map(|o| {
            let data = match &*doc.resolve(&o) {
                Object::Stream(s) => s.decoded().unwrap_or_default(),
                _ => Vec::new(),
            };
            (o, data)
        })
        .collect()
}

/// A replacement gets a new number, so the writer cannot check its sources. Check the
/// contents array itself as well as the streams whose operators we read together.
pub(crate) fn check_sources(doc: &Document, page: &Dict, streams: &[(Object, Vec<u8>)]) -> Result<(), EditError> {
    let sources = page.get(b"Contents").into_iter().chain(streams.iter().map(|(source, _)| source));
    let check = |num| doc.check_newest(num).map_err(|e| EditError::Invalid(format!("{e}. Open a complete copy of the file to edit this page")));
    for r in sources.filter_map(Object::as_ref) {
        check(r.num)?;
        if let Object::Stream(stream) = &*doc.get(r)
            && let Some(length) = stream.dict.reference(b"Length")
        {
            check(length.num)?;
        }
    }
    Ok(())
}

pub(crate) fn streams_for_edit(doc: &Document, page: &Dict) -> Result<Vec<(Object, Vec<u8>)>, EditError> {
    let streams = content_streams(doc, page);
    check_sources(doc, page, &streams)?;
    Ok(streams)
}

/// Rewrite a page's content (its streams joined, see [`Pieces`]): `edit(i)` gives the operators
/// to insert before operator `i` of `ops` (parsed from the joined pieces) and whether to keep it.
/// Everything else is copied byte for byte. A page's streams are one stream in pieces, split
/// between any two tokens (ISO 32000-2 §7.8.2), so an operator's operands can end one piece and
/// its keyword start the next; removing or replacing it rewrites every piece it spans. Returns
/// each piece's new bytes.
pub(crate) fn splice(pieces: &Pieces, ops: &[Op], mut edit: impl FnMut(usize) -> (Vec<Op>, bool)) -> Vec<Vec<u8>> {
    let data = pieces.data();
    let mut edits = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let (insert, keep) = edit(i);
        if insert.is_empty() && keep {
            continue;
        }
        let mut bytes = Vec::new();
        if !insert.is_empty() {
            if op.span.start.checked_sub(1).and_then(|p| data.get(p)).is_some_and(|b| !b.is_ascii_whitespace()) {
                bytes.push(b'\n');
            }
            bytes.extend_from_slice(&serialize_ops(&insert));
        }
        let end = if keep { op.span.start } else { op.span.end };
        edits.push((op.span.start..end, bytes));
    }
    pieces.splice(edits)
}

/// The page's `/Contents` after a [`splice`]: pieces whose bytes changed become new streams
/// (keeping their dictionaries), the others stay as they were. One that was not read whole is not
/// written anew.
pub(crate) fn rewritten_contents(doc: &mut Document, streams: &[(Object, Vec<u8>)], new: Vec<Vec<u8>>) -> Result<Object, EditError> {
    let mut contents: Vec<Object> = Vec::with_capacity(streams.len());
    for ((obj, old), data) in streams.iter().zip(new) {
        if *old == data {
            contents.push(obj.clone());
            continue;
        }
        let mut dict = match &*doc.resolve(obj) {
            Object::Stream(s) => {
                doc.check_whole(s)?;
                s.dict.clone()
            }
            _ => Dict::new(),
        };
        dict.remove(b"Length");
        contents.push(Object::Ref(doc.add(Object::Stream(Stream::flate(dict, &data)))));
    }
    Ok(match <[Object; 1]>::try_from(contents) {
        Ok([one]) => one,
        Err(many) => Object::Array(many),
    })
}

fn page_dict(doc: &Document, page: usize) -> Result<kition_pdf_model::Page, EditError> {
    kition_pdf_model::pages(doc).into_iter().nth(page).ok_or(EditError::NoSuchPage(page))
}

fn fill_color(fill: &[Op]) -> [f64; 3] {
    let Some(op) = fill.iter().rev().find(|op| matches!(op.op.as_slice(), b"g" | b"rg" | b"k")) else {
        return [0.0, 0.0, 0.0];
    };
    match op.op.as_slice() {
        b"g" => {
            let v = op.operands.first().and_then(Object::as_f64).unwrap_or(0.0).clamp(0.0, 1.0);
            [v, v, v]
        }
        b"rg" => [
            op.operands.first().and_then(Object::as_f64).unwrap_or(0.0).clamp(0.0, 1.0),
            op.operands.get(1).and_then(Object::as_f64).unwrap_or(0.0).clamp(0.0, 1.0),
            op.operands.get(2).and_then(Object::as_f64).unwrap_or(0.0).clamp(0.0, 1.0),
        ],
        b"k" => {
            let c = op.operands.first().and_then(Object::as_f64).unwrap_or(0.0);
            let m = op.operands.get(1).and_then(Object::as_f64).unwrap_or(0.0);
            let y = op.operands.get(2).and_then(Object::as_f64).unwrap_or(0.0);
            let k = op.operands.get(3).and_then(Object::as_f64).unwrap_or(0.0);
            [(1.0 - c) * (1.0 - k), (1.0 - m) * (1.0 - k), (1.0 - y) * (1.0 - k)]
        }
        _ => [0.0, 0.0, 0.0],
    }
}

/// The text-showing operators of one stream with their text, font, box and baseline.
struct Shown {
    op: usize,
    /// The text matrix where it starts (text space), and the state there and at its `BT`.
    tm: Matrix,
    tlm: Matrix,
    state: Ts,
    bt_op: usize,
    bt_state: Ts,
    /// How far it moves on, in text space.
    advance: f64,
    text: String,
    /// Its runs, as they are drawn.
    runs: Vec<Run>,
    turn: u16,
    mark: Option<Mark>,
    rect: [f64; 4],
    baseline: f64,
    start_x: f64,
    end_x: f64,
    bt: usize,
    font: Vec<u8>,
    base_font: String,
    size: f64,
    bold: bool,
    italic: bool,
    decodable: bool,
}

/// What a text-showing operator shows: strings, and for `TJ` the numbers between them.
fn shown_pieces(op: &Op) -> Vec<Object> {
    match op.op.as_slice() {
        b"TJ" => op.operands.first().and_then(Object::as_array).cloned().unwrap_or_default(),
        _ => op.operands.last().cloned().into_iter().collect(),
    }
}

/// One step of a text-showing operator.
enum Step<'a> {
    /// A code, its bytes and how far it moves on.
    Code { code: u32, bytes: &'a [u8], advance: f64 },
    /// A move by a `TJ` number.
    Move(f64),
}

/// The steps of the pieces a text-showing operator shows with the state `ts` in the font `m`.
fn steps<'a>(ts: &Ts, m: &Metrics, pieces: &'a [Object], mut each: impl FnMut(Step<'a>)) {
    for piece in pieces {
        match piece {
            Object::String(s) => {
                let mut at = 0;
                for (code, len) in m.codes(&s.bytes) {
                    let bytes = s.bytes.get(at..at + len).unwrap_or_default();
                    at += len;
                    let advance = m.width(code) * ts.size + ts.char_spacing + if m.is_space(code, len) { ts.word_spacing } else { 0.0 };
                    each(Step::Code { code, bytes, advance: advance * ts.scale });
                }
            }
            other => {
                if let Some(n) = other.as_f64() {
                    each(Step::Move(-n / 1000.0 * ts.size * ts.scale));
                }
            }
        }
    }
}

/// A move inside a `TJ` that reads as a space.
fn reads_as_space(moved: f64, size: f64) -> bool {
    moved > size * 0.2
}

/// The graphics state carried from one of a page's content streams to the next: the streams
/// are one stream in pieces (§7.8.2), so a `cm` (AutoCAD scales the whole page in the first
/// stream), an unbalanced `q`, the font and the colour still apply in the streams after it.
struct Carry {
    ts: Ts,
    stack: Vec<Ts>,
    marks: Marks,
    /// The width and height of the page, when each text is placed in the frame of its own direction
    /// ([`Frame`]).
    frames: Option<(f64, f64)>,
}

impl Carry {
    fn new() -> Self {
        let ts = Ts {
            ctm: Matrix::IDENTITY,
            fill: Vec::new(),
            font: None,
            size: 0.0,
            char_spacing: 0.0,
            word_spacing: 0.0,
            scale: 1.0,
            leading: 0.0,
            rise: 0.0,
            render_mode: 0,
        };
        Carry { ts, stack: Vec::new(), marks: Marks::default(), frames: None }
    }
}

/// What a page says a part of its content is: a mark of the page, not of its text (§14.8.2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    Header,
    Footer,
    /// A header that is not told to be at the upper edge. Files say of a footer that it is a header, too.
    Edge,
    /// A mark that is not told to be any of these.
    Unnamed,
    /// A watermark, a background or the numbers of the lines.
    Backdrop,
}

/// The marked content being read (§14.6): what each part that is open is marked as, by the outermost
/// mark around it that says what it is. A page that is a watermark of another one may have a footer of its
/// own.
#[derive(Default)]
pub(crate) struct Marks {
    open: Vec<Option<Mark>>,
    /// The `/Properties` of the resources, for the parts that name their properties there.
    properties: Dict,
}

impl Marks {
    /// Those of content with `resources`, drawn where `mark` holds.
    pub(crate) fn within(doc: &Document, resources: &Dict, mark: Option<Mark>) -> Self {
        let properties = resources.get(b"Properties").map(|p| doc.resolve(p)).and_then(|p| p.as_dict().cloned()).unwrap_or_default();
        Marks { open: mark.map(Some).into_iter().collect(), properties }
    }

    pub(crate) fn current(&self) -> Option<Mark> {
        self.open.last().copied().flatten()
    }

    /// Reads `op`, when it begins or ends marked content.
    pub(crate) fn read(&mut self, doc: &Document, op: &Op) {
        match op.op.as_slice() {
            b"BMC" => self.open.push(self.current()),
            b"BDC" => {
                let around = self.current();
                let told = around.is_some_and(|mark| mark != Mark::Unnamed);
                self.open.push(if told { around } else { self.own(doc, op).or(around) });
            }
            b"EMC" => {
                self.open.pop();
            }
            _ => {}
        }
    }

    /// What `op` itself marks its content as. What is written over a redaction stands for words of the text.
    fn own(&self, doc: &Document, op: &Op) -> Option<Mark> {
        if op.name(0) != Some(b"Artifact") {
            return None;
        }
        let properties = match op.operands.get(1)? {
            Object::Name(name) => doc.resolve(self.properties.get(name)?),
            other => doc.resolve(other),
        };
        let properties = properties.as_dict()?;
        if properties.name(b"Type") != Some(b"Pagination") {
            return None;
        }
        let edges = properties.get(b"Attached").map(|edges| doc.resolve(edges)).and_then(|edges| edges.as_array().cloned()).unwrap_or_default();
        let at = |edge: &[u8]| edges.iter().any(|name| name.as_name() == Some(edge));
        match properties.name(b"Subtype") {
            Some(b"Footer") => Some(Mark::Footer),
            Some(b"Watermark" | b"Background" | b"LineNum") => Some(Mark::Backdrop),
            Some(b"Redaction") => None,
            _ if at(b"Top") && !at(b"Bottom") => Some(Mark::Header),
            _ if at(b"Bottom") && !at(b"Top") => Some(Mark::Footer),
            Some(b"Header") => Some(Mark::Edge),
            _ => Some(Mark::Unnamed),
        }
    }
}

/// The page as it is shown, turned so that text of one direction runs to the right: points from the lower
/// left corner of what the page covers then. Where text stands in its line, and the lines under each other,
/// is told in the frame of its own direction.
pub(crate) struct Frame {
    /// From the page as it is shown.
    from_page: Matrix,
    pub(crate) height: f64,
}

impl Frame {
    /// The frame for text turned counter-clockwise by `turn` hundredths of a degree, on a page as wide and
    /// high as `page`.
    pub(crate) fn of(turn: u16, page: (f64, f64)) -> Frame {
        let (sin, cos) = match turn {
            0 => (0.0, 1.0),
            9_000 => (1.0, 0.0),
            18_000 => (0.0, -1.0),
            27_000 => (-1.0, 0.0),
            _ => (f64::from(turn) / 100.0).to_radians().sin_cos(),
        };
        let turned = Matrix([cos, -sin, sin, cos, 0.0, 0.0]);
        let [left, bottom, _, top] = turned.bbox([0.0, 0.0, page.0, page.1]);
        Frame { from_page: turned.then(&Matrix([1.0, 0.0, 0.0, 1.0, -left, -bottom])), height: top - bottom }
    }

    /// The box in this frame of `rect` on the page as it is shown.
    pub(crate) fn bbox(&self, rect: [f64; 4]) -> [f64; 4] {
        self.from_page.bbox(rect)
    }
}

/// How far the direction (`x`, `y`) is turned counter-clockwise from the one to the right, in hundredths of a
/// degree. Text within a degree of a side of the page stands straight on it.
pub(crate) fn turn_of(x: f64, y: f64) -> u16 {
    let turn = (y.atan2(x).to_degrees() * 100.0).round();
    if !turn.is_finite() {
        return 0;
    }
    let turn = (turn as i32).rem_euclid(36_000);
    let side = (turn + 4_500) / 9_000 * 9_000;
    (if (turn - side).abs() <= 100 { side % 36_000 } else { turn }) as u16
}

/// A `Do` met while interpreting: its operator index, XObject name, the state there and what it is
/// marked as.
type Invocation = (usize, Vec<u8>, Ts, Option<Mark>);

fn interpret(
    doc: &Document,
    ops: &[Op],
    fonts_res: &Dict,
    cache: &mut HashMap<Vec<u8>, Rc<Metrics>>,
    carry: &mut Carry,
    mut invoked: Option<&mut Vec<Invocation>>,
) -> Vec<Shown> {
    let mut out = Vec::new();
    let mut ts = carry.ts.clone();
    let mut at_bt = (0usize, ts.clone());
    let mut stack: Vec<Ts> = std::mem::take(&mut carry.stack);
    let (mut tm, mut tlm) = (Matrix::IDENTITY, Matrix::IDENTITY);
    let mut bt = 0usize;
    for (i, op) in ops.iter().enumerate() {
        carry.marks.read(doc, op);
        match op.op.as_slice() {
            b"q" => stack.push(ts.clone()),
            b"Q" => {
                if let Some(s) = stack.pop() {
                    ts = s;
                }
            }
            b"cm" => {
                if let Some(m) = op.nums::<6>() {
                    ts.ctm = Matrix(m).then(&ts.ctm);
                }
            }
            b"BT" => {
                tm = Matrix::IDENTITY;
                tlm = Matrix::IDENTITY;
                bt += 1;
                at_bt = (i, ts.clone());
            }
            b"g" | b"rg" | b"k" | b"cs" => ts.fill = vec![op.clone()],
            b"sc" | b"scn" => {
                ts.fill.retain(|o| o.is("cs"));
                ts.fill.push(op.clone());
            }
            b"Tf" => {
                ts.size = op.num(1).unwrap_or(ts.size);
                if let Some(name) = op.name(0) {
                    let m = cache.entry(name.to_vec()).or_insert_with(|| {
                        Rc::new(
                            fonts_res
                                .get(name)
                                .and_then(|f| doc.resolve(f).as_dict().cloned())
                                .map(|d| Metrics::from_dict(doc, &d))
                                .unwrap_or_else(Metrics::fallback),
                        )
                    });
                    ts.font = Some((name.to_vec(), m.clone()));
                }
            }
            b"Tc" => ts.char_spacing = op.num(0).unwrap_or(0.0),
            b"Tw" => ts.word_spacing = op.num(0).unwrap_or(0.0),
            b"Tz" => ts.scale = op.num(0).unwrap_or(100.0) / 100.0,
            b"TL" => ts.leading = op.num(0).unwrap_or(0.0),
            b"Ts" => ts.rise = op.num(0).unwrap_or(0.0),
            b"Tr" => ts.render_mode = op.operands.first().and_then(Object::as_int).unwrap_or(-1),
            b"Do" => {
                if let (Some(list), Some(name)) = (invoked.as_deref_mut(), op.name(0)) {
                    list.push((i, name.to_vec(), ts.clone(), carry.marks.current()));
                }
            }
            b"Td" | b"TD" => {
                if let Some([x, y]) = op.nums::<2>() {
                    if op.is("TD") {
                        ts.leading = -y;
                    }
                    tlm = Matrix([1.0, 0.0, 0.0, 1.0, x, y]).then(&tlm);
                    tm = tlm;
                }
            }
            b"Tm" => {
                if let Some(m) = op.nums::<6>() {
                    tlm = Matrix(m);
                    tm = tlm;
                }
            }
            b"T*" => {
                tlm = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, -ts.leading]).then(&tlm);
                tm = tlm;
            }
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                if matches!(op.op.as_slice(), b"'" | b"\"") {
                    if op.is("\"") {
                        ts.word_spacing = op.num(0).unwrap_or(ts.word_spacing);
                        ts.char_spacing = op.num(1).unwrap_or(ts.char_spacing);
                    }
                    tlm = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, -ts.leading]).then(&tlm);
                    tm = tlm;
                }
                let Some((name, m)) = ts.font.clone() else { continue };
                // Pieces: strings, and TJ number adjustments.
                let pieces = shown_pieces(op);
                let (turn, ctm) = match carry.frames {
                    Some(page) => {
                        let [x, y, ..] = tm.then(&ts.ctm).0;
                        // A size or a scale below zero turns the text back.
                        let back = if (ts.size < 0.0) != (ts.scale < 0.0) { -1.0 } else { 1.0 };
                        let turn = turn_of(x * back, y * back);
                        (turn, ts.ctm.then(&Frame::of(turn, page).from_page))
                    }
                    None => (0, ts.ctm),
                };
                let trm0 = tm.then(&ctm);
                let start = trm0.apply(0.0, ts.rise);
                let mut text = String::new();
                let mut decodable = true;
                let mut x_text = 0.0;
                // Its runs, parted where the next sign stands before the last one, or so far on that
                // another may be drawn between: where each starts and ends along the line, and in
                // the text; and where its signs do that are not spaces.
                let room = 0.1 * ts.size * ts.scale.min(1.0);
                let mut parts: Vec<(Run, std::ops::Range<usize>)> = Vec::new();
                let mut sign = 0.0;
                steps(&ts, &m, &pieces, |step| match step {
                    Step::Code { code, advance, .. } => {
                        if !parts.last().is_some_and(|(run, _)| x_text >= sign && x_text - run.end <= room) {
                            parts.push((Run { start: x_text, end: x_text, text: String::new(), solid: None }, text.len()..text.len()));
                        }
                        let before = text.len();
                        match m.text_of(code) {
                            Some(t) => text.push_str(&t),
                            None => decodable = false,
                        }
                        let blank = text.get(before..).is_some_and(|sign| !sign.is_empty() && sign.trim().is_empty());
                        sign = x_text.min(x_text + advance);
                        x_text += advance;
                        if let Some((run, of)) = parts.last_mut() {
                            (run.end, of.end) = (x_text, text.len());
                            if !blank {
                                let (from, to) = run.solid.unwrap_or((sign, x_text));
                                run.solid = Some((from.min(sign), to.max(x_text)));
                            }
                        }
                    }
                    Step::Move(dx) => {
                        if reads_as_space(dx, ts.size) && !text.ends_with(' ') {
                            text.push(' ');
                        }
                        x_text += dx;
                    }
                });
                let at = |x: f64| trm0.apply(x, ts.rise).0;
                let run = |(run, of): (Run, std::ops::Range<usize>)| Run {
                    start: at(run.start),
                    end: at(run.end),
                    text: text.get(of).unwrap_or_default().to_owned(),
                    solid: run.solid.map(|(from, to)| (at(from), at(to))),
                };
                let runs = parts.into_iter().map(run).collect();
                tm = Matrix([1.0, 0.0, 0.0, 1.0, x_text, 0.0]).then(&tm);
                let end = tm.then(&ctm).apply(0.0, ts.rise);
                // The box: from descent to ascent along the run.
                let corners = [
                    trm0.apply(0.0, ts.rise + m.descent * ts.size),
                    trm0.apply(x_text, ts.rise + m.descent * ts.size),
                    trm0.apply(0.0, ts.rise + m.ascent * ts.size),
                    trm0.apply(x_text, ts.rise + m.ascent * ts.size),
                ];
                let rect = corners
                    .iter()
                    .fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]);
                let size_user = (trm0.0[2].powi(2) + trm0.0[3].powi(2)).sqrt() * ts.size;
                // A numeric-only TJ adjusts the current text matrix but paints no glyphs.
                // It must not create a phantom editable line or enlarge its neighbours' boxes.
                if !pieces.iter().any(|p| matches!(p, Object::String(s) if !s.bytes.is_empty())) {
                    continue;
                }
                out.push(Shown {
                    op: i,
                    tm: Matrix([tm.0[0], tm.0[1], tm.0[2], tm.0[3], tm.0[4] - x_text * tm.0[0], tm.0[5] - x_text * tm.0[1]]),
                    state: Ts { ctm, ..ts.clone() },
                    tlm,
                    bt_op: at_bt.0,
                    bt_state: at_bt.1.clone(),
                    advance: x_text,
                    text,
                    runs,
                    turn,
                    mark: carry.marks.current(),
                    rect,
                    baseline: start.1,
                    start_x: start.0,
                    end_x: end.0,
                    bt,
                    font: name,
                    base_font: m.base_font.clone(),
                    size: if size_user > 0.0 { size_user } else { ts.size },
                    bold: m.bold,
                    italic: m.italic,
                    decodable,
                });
            }
            _ => {}
        }
    }
    carry.ts = ts;
    carry.stack = stack;
    out
}

/// The lines of text on a page (0-based), in content order.
pub fn text_lines(doc: &Document, page: usize) -> Result<Vec<TextLine>, EditError> {
    let p = page_dict(doc, page)?;
    let res = p.dict.get(b"Resources").map(|r| doc.resolve(r)).and_then(|r| r.as_dict().cloned()).unwrap_or_default();
    let fonts_res = res.get(b"Font").map(|f| doc.resolve(f)).and_then(|f| f.as_dict().cloned()).unwrap_or_default();
    let mut cache = HashMap::new();
    let mut lines: Vec<TextLine> = Vec::new();
    let mut carry = Carry::new();
    // The streams are one stream in pieces (§7.8.2), split between any two tokens: parse them
    // joined, so an operator whose operands end one piece still has them.
    let pieces = Pieces::join(&content_streams(doc, &p.dict).into_iter().map(|(_, d)| d).collect::<Vec<_>>());
    let ops = pieces.parse().ops;
    let shown = interpret(doc, &ops, &fonts_res, &mut cache, &mut carry, None);
    let mut last: Option<(usize, usize, f64, f64, f64)> = None; // (piece, bt, baseline, end_x, size)
    for s in shown {
        // A line belongs to the piece its first operator starts in (lines in different pieces
        // aren't joined or grouped, as before; editing rewrites every piece an edit touches).
        let si = ops.get(s.op).map_or(0, |op| pieces.pieces_of(op).0);
        let joins = last.is_some_and(|(piece, bt, base, end, size)| {
            piece == si
                && bt == s.bt
                && lines.last().is_some_and(|l| l.font.as_bytes() == s.font.as_slice())
                && lines.last().is_some_and(|l| {
                    (s.size - l.size).abs() < 0.01 && s.bold == l.bold && s.italic == l.italic && fill_color(&s.state.fill) == l.color
                })
                && (s.baseline - base).abs() < size * 0.3
                && s.start_x > end - size
                && s.start_x - end < size * 3.0
        });
        if joins && let Some(l) = lines.last_mut() {
            let gap = s.start_x - last.map_or(s.start_x, |x| x.3);
            if reads_as_space(gap, l.size) && !l.text.ends_with(' ') && !s.text.starts_with(' ') {
                l.text.push(' ');
            }
            l.text.push_str(&s.text);
            l.rect = [l.rect[0].min(s.rect[0]), l.rect[1].min(s.rect[1]), l.rect[2].max(s.rect[2]), l.rect[3].max(s.rect[3])];
            l.ops.push(s.op);
            l.decodable &= s.decodable;
            l.color = fill_color(&s.state.fill);
        } else {
            lines.push(TextLine {
                text: s.text.clone(),
                rect: s.rect,
                font: String::from_utf8_lossy(&s.font).into_owned(),
                base_font: s.base_font.clone(),
                size: s.size,
                bold: s.bold,
                italic: s.italic,
                color: fill_color(&s.state.fill),
                decodable: s.decodable,
                stream: si,
                ops: vec![s.op],
                runs: Vec::new(),
                turn: s.turn,
                mark: s.mark,
                origin: Origin {
                    tm: s.tm.0,
                    tlm: s.tlm.0,
                    k: (s.tm.then(&s.state.ctm).0[2].powi(2) + s.tm.then(&s.state.ctm).0[3].powi(2)).sqrt(),
                    ctm: s.state.ctm.0,
                    baseline: s.baseline,
                    x: s.start_x,
                    state: TextState::of(&s.state),
                    bt_op: s.bt_op,
                    bt_state: TextState::of(&s.bt_state),
                },
            });
        }
        last = Some((si, s.bt, s.baseline, s.end_x, s.size.max(1.0)));
    }
    // Lines of only spaces aren't editable text.
    lines.retain(|l| !l.text.trim().is_empty());
    Ok(lines)
}

/// The line being read: its previous run of the same stream, and all its runs as they are drawn.
struct Reading {
    bt: usize,
    baseline: f64,
    end: f64,
    size: f64,
    runs: Vec<Run>,
}

/// A run of a line: where it starts and ends along the line, and its text.
#[derive(Clone, Debug, PartialEq)]
struct Run {
    start: f64,
    end: f64,
    text: String,
    /// Where its signs that are not spaces start and end.
    solid: Option<(f64, f64)>,
}

/// The text of the runs of a line from left to right, when they are drawn in another order. A run
/// drawn over another, as an accent over its letter, is read with it, in the order they are drawn.
/// Runs not read from left to right are read as drawn.
fn left_to_right(runs: &[Run], size: f64) -> Option<String> {
    if runs.iter().any(|run| run.end <= run.start || right_to_left(&run.text)) {
        return None;
    }
    let mut across: Vec<(usize, &Run)> = runs.iter().enumerate().collect();
    across.sort_by(|a, b| a.1.start.total_cmp(&b.1.start));
    // The run each is drawn over, of those it stands next to: the one the most of which, or of
    // itself, they share.
    let mut over: Vec<Option<usize>> = vec![None; runs.len()];
    for (at, &(drawn, run)) in across.iter().enumerate() {
        let near = across.iter().take(at + 3).skip(at.saturating_sub(2)).filter(|(before, _)| *before < drawn);
        let shared = near.map(|&(before, under)| {
            let wide = under.end.min(run.end) - under.start.max(run.start);
            (before, wide / (under.end - under.start).min(run.end - run.start))
        });
        let most = shared.filter(|(_, share)| *share > 0.5).max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some(over) = over.get_mut(drawn) {
            *over = most.map(|(before, _)| before);
        }
    }
    // Where the first run of its place starts: a run is drawn after the one it is over.
    let mut places: Vec<(f64, usize)> = Vec::with_capacity(runs.len());
    for (drawn, (run, over)) in runs.iter().zip(over).enumerate() {
        places.push(over.and_then(|over| places.get(over).copied()).unwrap_or((run.start, drawn)));
    }
    let mut order: Vec<((f64, usize), &Run)> = places.into_iter().zip(runs).collect();
    if order.is_sorted_by(|a, b| a.0.0 <= b.0.0) {
        return None;
    }
    order.sort_by(|a, b| a.0.0.total_cmp(&b.0.0).then(a.0.1.cmp(&b.0.1)));
    let mut text = String::new();
    let (mut place, mut end) = (usize::MAX, f64::INFINITY);
    for ((start, first), run) in order {
        if first != place {
            if reads_as_space(start - end, size) && !text.ends_with(' ') && !run.text.starts_with(' ') {
                text.push(' ');
            }
            (place, end) = (first, run.end);
        }
        text.push_str(&run.text);
        end = end.max(run.end);
    }
    Some(text)
}

/// Ends the line being read, the last of `lines`.
fn end_line(lines: &mut [TextLine], reading: &mut Option<Reading>) {
    if let Some(reading) = reading.take()
        && let Some(line) = lines.last_mut()
    {
        if let Some(text) = left_to_right(&reading.runs, line.size) {
            line.text = text;
        }
        line.runs = reading.runs;
    }
}

/// Where the runs of a line that is read from left to right start and end.
fn across(line: &TextLine) -> Option<(f64, f64)> {
    let read = |run: &Run| run.end > run.start && !right_to_left(&run.text);
    (!line.runs.is_empty() && line.runs.iter().all(read)).then(|| {
        let ends = line.runs.iter().map(|run| (run.start, run.end));
        ends.fold((f64::MAX, f64::MIN), |(start, end), run| (start.min(run.0), end.max(run.1)))
    })
}

/// The part of `line` that has the runs `runs`.
fn part_of_line(line: &TextLine, runs: Vec<Run>) -> TextLine {
    let mut text = String::new();
    let mut end = f64::INFINITY;
    for run in &runs {
        if reads_as_space(run.start - end, line.size) && !text.ends_with(' ') && !run.text.starts_with(' ') {
            text.push(' ');
        }
        text.push_str(&run.text);
        end = run.end;
    }
    let text = left_to_right(&runs, line.size).unwrap_or(text);
    let mut part = TextLine { text, runs, ..line.clone() };
    if let Some((start, end)) = across(&part) {
        (part.rect[0], part.rect[2], part.origin.x) = (start, end, start);
    }
    part
}

/// The parts of a line that is read from left to right, where the space between two of its words is a wide
/// one: the cells of a table may be drawn as one text. Chinese characters that stand apart, one by one, are
/// a line whose letters are spaced out.
fn part_at_wide_gaps(mut line: TextLine) -> Vec<TextLine> {
    if across(&line).is_none() {
        return vec![line];
    }
    let mut runs = std::mem::take(&mut line.runs);
    // An accent is read with the letter it is over: only what begins after all before it is another part.
    let mut order: Vec<usize> = (0..runs.len()).collect();
    order.sort_by(|a, b| runs[*a].start.total_cmp(&runs[*b].start));
    let mut part_of = vec![0; runs.len()];
    // The signs of each part, and the space before it.
    let mut signs: Vec<(Vec<char>, f64)> = vec![(Vec::new(), 0.0)];
    let mut end = f64::INFINITY;
    for at in order {
        if let Some((from, to)) = runs[at].solid {
            if from - end > WIDE_GAP * line.size {
                signs.push((Vec::new(), from - end));
            }
            end = if end.is_finite() { end.max(to) } else { to };
        }
        if let Some((signs, _)) = signs.last_mut() {
            signs.extend(runs[at].text.chars().filter(|c| !c.is_whitespace()));
        }
        part_of[at] = signs.len() - 1;
    }
    let mut part = 0;
    let mut number = vec![0; signs.len()];
    for (at, pair) in signs.windows(2).enumerate() {
        let [(before, _), (after, space)] = pair else { continue };
        let chinese = |sign: Option<&char>| sign.is_some_and(|c| kition_pdf_fonts::is_wide(*c));
        let one_by_one = before.len().min(after.len()) == 1 && *space < 3.0 * line.size;
        if !(one_by_one && chinese(before.last()) && chinese(after.first())) {
            part += 1;
        }
        number[at + 1] = part;
    }
    part_of.iter_mut().for_each(|of| *of = number[*of]);
    if part == 0 {
        line.runs = runs;
        return vec![line];
    }
    let mut parts: Vec<Vec<Run>> = vec![Vec::new(); part + 1];
    for (run, of) in runs.drain(..).zip(part_of) {
        parts[of].push(run);
    }
    parts.into_iter().map(|runs| part_of_line(&line, runs)).collect()
}

/// Parts each line where a piece of another one, in another font for one, stands in a gap of it: the
/// piece was drawn when the line was, and read after all of it.
fn part_around_pieces(lines: Vec<TextLine>) -> Vec<TextLine> {
    // The pieces of each line, which spaces part, by its direction and the height it stands at (a point a
    // row), and where they start.
    let row = |baseline: f64| baseline.floor() as i64;
    struct Piece {
        line: usize,
        start: f64,
        end: f64,
        baseline: f64,
    }
    let mut rows: BTreeMap<(u16, i64), Vec<Piece>> = BTreeMap::new();
    for (number, line) in lines.iter().enumerate().filter(|(_, line)| across(line).is_some()) {
        let baseline = line.origin.baseline;
        let pieces = rows.entry((line.turn, row(baseline))).or_default();
        let mut runs: Vec<&Run> = line.runs.iter().filter(|run| !run.text.trim().is_empty()).collect();
        runs.sort_by(|a, b| a.start.total_cmp(&b.start));
        let first = pieces.len();
        for run in runs {
            let of_this_line = first < pieces.len();
            match pieces.last_mut() {
                Some(piece) if of_this_line && !reads_as_space(run.start - piece.end, line.size) => piece.end = piece.end.max(run.end),
                _ => pieces.push(Piece { line: number, start: run.start, end: run.end, baseline }),
            }
        }
    }
    for pieces in rows.values_mut() {
        pieces.sort_by(|a, b| a.start.total_cmp(&b.start));
    }
    // Whether a piece of another line than `line`, the one of the number `number`, stands between `from`
    // and `to` on it, give or take a little.
    let stands = |number: usize, line: &TextLine, from: f64, to: f64| {
        let (size, baseline) = (line.size, line.origin.baseline);
        let (reach, room) = (size.min(100.0) * 0.3, size * 0.1);
        rows.range((line.turn, row(baseline - reach))..=(line.turn, row(baseline + reach))).any(|(_, pieces)| {
            let first = pieces.partition_point(|piece| piece.start < from - room);
            let near = pieces.iter().skip(first).take_while(|piece| piece.start < to);
            near.filter(|piece| piece.line != number).any(|piece| piece.end <= to + room && (piece.baseline - baseline).abs() < reach)
        })
    };
    let mut out = Vec::with_capacity(lines.len());
    for (number, mut line) in lines.into_iter().enumerate() {
        if across(&line).is_none() {
            out.push(line);
            continue;
        }
        let mut order: Vec<usize> = (0..line.runs.len()).collect();
        order.sort_by(|a, b| line.runs[*a].start.total_cmp(&line.runs[*b].start));
        let (mut part, mut end) = (0, f64::INFINITY);
        // The part of the line each run is of.
        let mut part_of = vec![0; line.runs.len()];
        for at in order {
            let run = &line.runs[at];
            if reads_as_space(run.start - end, line.size) && stands(number, &line, end, run.start) {
                (part, end) = (part + 1, run.end);
            }
            end = if end.is_finite() { end.max(run.end) } else { run.end };
            part_of[at] = part;
        }
        if part == 0 {
            out.push(line);
            continue;
        }
        // Each part has its runs as they are drawn.
        let mut parts: Vec<Vec<Run>> = vec![Vec::new(); part + 1];
        for (run, of) in std::mem::take(&mut line.runs).into_iter().zip(part_of) {
            parts[of].push(run);
        }
        // Lines that are read are not edited: which operators show a part is not told.
        (line.ops, line.text) = (Vec::new(), String::new());
        out.extend(parts.into_iter().map(|runs| part_of_line(&line, runs)));
    }
    out
}

/// Adds `s` to the line it continues, or to a new one.
fn add_shown(lines: &mut Vec<TextLine>, last: &mut Option<Reading>, mut s: Shown, stream: usize) {
    let mut added = std::mem::take(&mut s.runs);
    let joins = last.as_ref().is_some_and(|&Reading { bt, baseline: base, end, size, .. }| {
        bt == s.bt
            && lines.last().is_some_and(|l| l.font.as_bytes() == s.font.as_slice() && l.mark == s.mark && l.turn == s.turn)
            && lines
                .last()
                .is_some_and(|l| (s.size - l.size).abs() < 0.01 && s.bold == l.bold && s.italic == l.italic && fill_color(&s.state.fill) == l.color)
            && (s.baseline - base).abs() < size * 0.3
            && s.start_x > end - size
            && s.start_x - end < size * 3.0
    });
    if joins && let (Some(l), Some(line)) = (lines.last_mut(), last.as_mut()) {
        if reads_as_space(s.start_x - line.end, l.size) && !l.text.ends_with(' ') && !s.text.starts_with(' ') {
            l.text.push(' ');
        }
        l.text.push_str(&s.text);
        l.rect = [l.rect[0].min(s.rect[0]), l.rect[1].min(s.rect[1]), l.rect[2].max(s.rect[2]), l.rect[3].max(s.rect[3])];
        l.ops.push(s.op);
        l.decodable &= s.decodable;
        l.color = fill_color(&s.state.fill);
        line.baseline = s.baseline;
        line.end = s.end_x;
        line.size = s.size.max(1.0);
        line.runs.append(&mut added);
        return;
    }
    end_line(lines, last);
    lines.push(TextLine {
        text: s.text.clone(),
        rect: s.rect,
        font: String::from_utf8_lossy(&s.font).into_owned(),
        base_font: s.base_font.clone(),
        size: s.size,
        bold: s.bold,
        italic: s.italic,
        color: fill_color(&s.state.fill),
        decodable: s.decodable,
        stream,
        ops: vec![s.op],
        runs: Vec::new(),
        turn: s.turn,
        mark: s.mark,
        origin: Origin {
            tm: s.tm.0,
            tlm: s.tlm.0,
            k: (s.tm.then(&s.state.ctm).0[2].powi(2) + s.tm.then(&s.state.ctm).0[3].powi(2)).sqrt(),
            ctm: s.state.ctm.0,
            baseline: s.baseline,
            x: s.start_x,
            state: TextState::of(&s.state),
            bt_op: s.bt_op,
            bt_state: TextState::of(&s.bt_state),
        },
    });
    *last = Some(Reading { bt: s.bt, baseline: s.baseline, end: s.end_x, size: s.size.max(1.0), runs: added });
}

/// How deep form XObjects nest before reading stops (they may also refer to themselves).
pub(crate) const MAX_FORM_DEPTH: usize = 12;

/// The most form XObjects one page's walk enters, at any depth. The depth cap alone still lets
/// a form that draws another form many times fan out exponentially (100 `Do`s on each of 12
/// levels), which would hang export on a hostile PDF.
pub(crate) const MAX_FORM_VISITS: usize = 4096;

/// A form XObject a page draws: its object, content, resources and its matrix composed with the
/// CTM at the `Do`.
pub(crate) struct FormCall {
    pub(crate) obj: Option<kition_pdf_cos::ObjRef>,
    pub(crate) data: Vec<u8>,
    pub(crate) resources: Dict,
    pub(crate) ctm: Matrix,
}

/// The forms one page's walk entered, against its budget ([`MAX_FORM_VISITS`]), and what of the page it could not read.
#[derive(Default)]
pub(crate) struct Forms {
    entered: usize,
    /// Those whose `/Subtype` is a reference, and those they draw, count by themselves: they take the place of none that
    /// says what it is.
    entered_by_reference: usize,
    /// Whether a form holds nothing, for those it was asked of: one that does is not entered and counts for nothing.
    empty: HashMap<kition_pdf_cos::ObjRef, bool>,
    pub(crate) unread: Unread,
}

/// The form XObject `name` in `resources`, drawn with `ctm`, as far as it can be read. `None` for images, missing names,
/// forms with nothing in them, forms already being read (`path`), nested too deep, or past the page's budget.
pub(crate) fn form_call(
    doc: &Document,
    resources: &Dict,
    name: &[u8],
    ctm: Matrix,
    path: &[kition_pdf_cos::ObjRef],
    forms: &mut Forms,
) -> Option<FormCall> {
    let (obj, object) = match unread::form(doc, resources, name) {
        Ok(form) => form?,
        Err(why) => {
            forms.unread.lost(&unread::drawn_as(name), &why);
            return None;
        }
    };
    let Object::Stream(s) = &*object else { return None };
    if obj.is_some_and(|r| path.contains(&r) || forms.empty.get(&r) == Some(&true)) || s.raw.is_empty() {
        return None;
    }
    let by_reference = |s: &Stream| matches!(s.dict.get(b"Subtype"), Some(Object::Ref(_)));
    let within = || path.iter().any(|r| matches!(&*doc.get(*r), Object::Stream(s) if by_reference(s)));
    let entered = if by_reference(s) || within() { &mut forms.entered_by_reference } else { &mut forms.entered };
    let left_out = if path.len() >= MAX_FORM_DEPTH {
        Some(format!("forms drawn by forms, more than {MAX_FORM_DEPTH} deep"))
    } else {
        (*entered >= MAX_FORM_VISITS).then(|| format!("it draws forms more than {MAX_FORM_VISITS} times, and what follows is left out"))
    };
    if let Some(left_out) = left_out {
        let empty = obj.is_some_and(|r| *forms.empty.entry(r).or_insert_with(|| doc.data_of(s).0.is_empty()));
        if !empty {
            forms.unread.add(left_out);
        }
        return None;
    }
    let (data, why) = doc.data_of(s);
    forms.unread.read(doc, || unread::form_called(obj), s, &data, why.as_ref());
    if data.is_empty() {
        if let Some(r) = obj {
            forms.empty.insert(r, true);
        }
        return None;
    }
    *entered += 1;
    let m = s.dict.get(b"Matrix").map(|m| doc.resolve(m)).and_then(|m| {
        let a = m.as_array()?;
        let v: Vec<f64> = a.iter().filter_map(|x| doc.resolve(x).as_f64()).collect();
        <[f64; 6]>::try_from(v).ok().filter(|v| v.iter().all(|x| x.is_finite()))
    });
    // A form without its own resources uses the ones it was drawn with (PDF 1.1 files).
    let own = unread::resources(doc, &s.dict, &mut forms.unread);
    Some(FormCall { obj, data, resources: own.unwrap_or_else(|| resources.clone()), ctm: m.map_or(ctm, |m| Matrix(m).then(&ctm)) })
}

/// The widest space between two words of a line, of the size of its letters.
const WIDE_GAP: f64 = 0.7;

/// The lines a page shows as it reads, including text drawn by form XObjects (which
/// [`text_lines`] leaves out because it can only rewrite the page's own streams), and lines of only
/// spaces. Lines from a form carry a stream number past the page's streams, one per form drawn.
/// Their places are those of the page as it is shown, in the frame of the direction each reads in
/// ([`Frame`]). The marks of the page come last. Also what of the page could not be read.
fn reading_lines(doc: &Document, p: &kition_pdf_model::Page) -> Result<(Vec<TextLine>, Unread), EditError> {
    struct Walk<'a> {
        doc: &'a Document,
        lines: Vec<TextLine>,
        next_stream: usize,
        path: Vec<kition_pdf_cos::ObjRef>,
        forms: Forms,
        frames: Option<(f64, f64)>,
    }
    /// `stream_of` is the number of the stream an operator starts in.
    fn walk(w: &mut Walk, ops: &[Op], resources: &Dict, carry: &mut Carry, stream_of: &dyn Fn(&Op) -> usize) {
        let fonts_res = resources.get(b"Font").map(|f| w.doc.resolve(f)).and_then(|f| f.as_dict().cloned()).unwrap_or_default();
        let mut cache = HashMap::new();
        let mut invoked = Vec::new();
        let shown = interpret(w.doc, ops, &fonts_res, &mut cache, carry, Some(&mut invoked));
        let mut last = None;
        let mut last_stream = None;
        let mut forms = invoked.into_iter().peekable();
        for s in shown {
            let stream = ops.get(s.op).map_or(0, stream_of);
            // Text in the page's next stream starts a new line.
            if last_stream.replace(stream) != Some(stream) {
                end_line(&mut w.lines, &mut last);
            }
            while let Some((_, name, ts, mark)) = forms.next_if(|f| f.0 < s.op) {
                // So does text after a form.
                end_line(&mut w.lines, &mut last);
                enter(w, resources, &name, ts, mark);
            }
            add_shown(&mut w.lines, &mut last, s, stream);
        }
        end_line(&mut w.lines, &mut last);
        for (_, name, ts, mark) in forms {
            enter(w, resources, &name, ts, mark);
        }
    }
    fn enter(w: &mut Walk, resources: &Dict, name: &[u8], ts: Ts, mark: Option<Mark>) {
        let Some(form) = form_call(w.doc, resources, name, ts.ctm, &w.path, &mut w.forms) else { return };
        let ops = parse(&form.data).ops;
        // The form starts with the graphics state at its `Do`, its own matrix applied.
        let marks = Marks::within(w.doc, &form.resources, mark);
        let mut carry = Carry { ts: Ts { ctm: form.ctm, ..ts }, stack: Vec::new(), marks, frames: w.frames };
        let stream = w.next_stream;
        w.next_stream = w.next_stream.saturating_add(1);
        if let Some(r) = form.obj {
            w.path.push(r);
        }
        walk(w, &ops, &form.resources, &mut carry, &|_| stream);
        if form.obj.is_some() {
            w.path.pop();
        }
    }
    let mut forms = Forms::default();
    let res = unread::resources(doc, &p.dict, &mut forms.unread).unwrap_or_default();
    let streams = unread::content(doc, &p.dict, &mut forms.unread);
    let frames = Some(p.display_size(doc));
    let mut w = Walk { doc, lines: Vec::new(), next_stream: streams.len(), path: Vec::new(), forms, frames };
    // The streams are one stream in pieces, as [`text_lines`] reads them: a string one piece ends
    // with may be shown by the operator the next one starts with.
    let pieces = Pieces::join(&streams);
    let mut carry = Carry { marks: Marks::within(doc, &res, None), frames, ..Carry::new() };
    carry.ts.ctm = as_shown(doc, p);
    walk(&mut w, &pieces.parse().ops, &res, &mut carry, &|op| pieces.pieces_of(op).0);
    // A font may be set in a size below zero, and mirrored back: it reads as one above.
    for line in &mut w.lines {
        line.size = line.size.abs();
    }
    let (marks, body): (Vec<TextLine>, Vec<TextLine>) = w.lines.into_iter().partition(|line| line.mark.is_some());
    let mut lines = part_around_pieces(body);
    lines.extend(part_around_pieces(marks));
    Ok((lines, w.forms.unread))
}

/// The matrix from the user space of `page` to the page as it is shown: points from its lower left corner.
pub(crate) fn as_shown(doc: &Document, page: &kition_pdf_model::Page) -> Matrix {
    Matrix(page.view_matrix(doc)).invert().unwrap_or(Matrix::IDENTITY)
}

/// Where a mark of a page stands, which a file for another program has places of its own for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkPlace {
    Header,
    Footer,
    /// Behind, over or beside the text: a watermark, a background or the numbers of its lines.
    Backdrop,
}

impl Mark {
    /// Where the mark in `rect` stands on a page `height` points high, both in the frame it reads in.
    pub(crate) fn place(self, rect: [f64; 4], height: f64) -> MarkPlace {
        match self {
            Mark::Backdrop => MarkPlace::Backdrop,
            Mark::Footer => MarkPlace::Footer,
            Mark::Header => MarkPlace::Header,
            Mark::Edge | Mark::Unnamed if rect[1] + rect[3] > height => MarkPlace::Header,
            Mark::Edge | Mark::Unnamed => MarkPlace::Footer,
        }
    }
}

/// A piece of a line as a page shows it, in one style.
#[derive(Clone, Debug, PartialEq)]
pub struct TextPiece {
    pub text: String,
    /// How far it is turned counter-clockwise on the page as it is shown, in hundredths of a degree.
    pub turn: u16,
    /// Its box, from its first sign that is not a space to the last one, on the page turned so that the text
    /// runs to the right: in points from the lower left corner of what the page covers then.
    pub rect: [f64; 4],
    /// The height of its baseline, on that page.
    pub baseline: f64,
    /// Whether it goes on with the piece before it in the same text, after a wide space.
    pub goes_on: bool,
    /// The font's `/BaseFont`.
    pub font: String,
    pub size: f64,
    /// Its fill colour as RGB.
    pub color: [f64; 3],
    /// The page's content stream, or the form, that shows it.
    pub stream: usize,
    /// The place of the page mark it is of.
    pub mark: Option<MarkPlace>,
}

/// The pieces of the lines a page shows, in the order they are drawn, including text drawn by form
/// XObjects and pieces of only spaces (Export to DOCX, HTML and RTF), and what of the page could not be read.
pub fn pieces_of(doc: &Document, page: &kition_pdf_model::Page) -> Result<(Vec<TextPiece>, Unread), EditError> {
    let size = page.display_size(doc);
    let (lines, unread) = reading_lines(doc, page)?;
    let piece = |line: TextLine, goes_on: bool| {
        let mut rect = line.rect;
        let solid = line.runs.iter().filter_map(|run| run.solid).reduce(|all, run| (all.0.min(run.0), all.1.max(run.1)));
        if let Some(solid) = solid {
            (rect[0], rect[2]) = solid;
        }
        TextPiece {
            mark: line.mark.map(|mark| mark.place(rect, Frame::of(line.turn, size).height)),
            text: line.text,
            turn: line.turn,
            rect,
            baseline: line.origin.baseline,
            goes_on,
            font: line.base_font,
            size: line.size,
            color: line.color,
            stream: line.stream,
        }
    };
    let parts = |line: TextLine| part_at_wide_gaps(line).into_iter().enumerate().map(|(part, line)| piece(line, part > 0));
    Ok((lines.into_iter().flat_map(parts).collect(), unread))
}

fn is_win_ansi_char(c: char) -> bool {
    c == '\t' || kition_pdf_fonts::win_ansi_byte(c).is_some()
}

fn needs_type3(text: &str) -> bool {
    text.chars().any(|c| !is_win_ansi_char(c))
}

fn source_family(base_font: &str) -> crate::added::Family {
    let name = base_font.to_ascii_lowercase();
    if ["courier", "mono", "consolas", "menlo", "monaco", "lucida console"].iter().any(|s| name.contains(s)) {
        crate::added::Family::Courier
    } else if !name.contains("sans")
        && ["times", "serif", "roman", "mincho", "cambria", "georgia", "palatino", "garamond"].iter().any(|s| name.contains(s))
    {
        crate::added::Family::Times
    } else {
        crate::added::Family::Helvetica
    }
}

const ONE_SLANT: &str = "the paragraph's font is known in this slant only; give fontFamily as well to use one that has the other";
const NOT_SLANTED: &str = "no italic font has the characters of this text, so the paragraph stays as it is";

const SUBSTITUTE_NAME: &str = "PCEdHelv";
const SUBSTITUTE: &[u8] = SUBSTITUTE_NAME.as_bytes();
const MAX_TYPE3_GLYPHS: usize = 240;

#[derive(Clone)]
struct Type3Fallback {
    name: String,
    /// The family its glyphs, or the East Asian ones among them, come from ("Shippori Mincho").
    family: &'static str,
    codes: Vec<(char, u8, f64)>,
}

fn pdf_num(v: f64) -> String {
    if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v:.4}").trim_end_matches('0').trim_end_matches('.').to_string() }
}

fn type3_path(face: &KitionFont, ch: char) -> Result<(Vec<u8>, f64), EditError> {
    let glyph = japanese_glyph_from(face, ch).map_err(|e| match e {
        GlyphError::NoFont => no_fallback_font(),
        GlyphError::Missing => {
            EditError::Invalid(format!("no font here can draw \"{ch}\" (U+{:04X}), so the text stays as it is; use other characters", u32::from(ch)))
        }
        GlyphError::TooComplex => EditError::Invalid(format!("Japanese fallback glyph U+{:04X} is too complex", ch as u32)),
    })?;
    let (dx, width) = proportional(ch, &glyph);
    let scale = 1000.0;
    // d1 is `wx wy llx lly urx ury` (ISO 32000-2 §9.6.4) with a box enclosing the glyph;
    // a viewer may draw a bullet in place of a glyph whose d1 is malformed.
    let b = if glyph.contours.is_empty() { [0.0; 4] } else { glyph.bbox };
    let mut out = format!(
        "{} 0 {} {} {} {} d1\n",
        pdf_num(width * scale),
        pdf_num(((b[0] + dx) * scale).floor()),
        pdf_num((b[1] * scale).floor()),
        pdf_num(((b[2] + dx) * scale).ceil()),
        pdf_num((b[3] * scale).ceil())
    )
    .into_bytes();
    for contour in glyph.contours {
        let Some(first) = contour.first() else { continue };
        out.extend_from_slice(format!("{} {} m\n", pdf_num((first[0] + dx) * scale), pdf_num(first[1] * scale)).as_bytes());
        for p in contour.iter().skip(1) {
            out.extend_from_slice(format!("{} {} l\n", pdf_num((p[0] + dx) * scale), pdf_num(p[1] * scale)).as_bytes());
        }
        out.extend_from_slice(b"h\n");
    }
    out.extend_from_slice(b"f\n");
    Ok((out, width))
}

/// Side bearing (em) given to a respaced glyph on each side.
const SIDE_BEARING: f64 = 0.05;

/// Shift and advance for a fallback glyph. Japanese faces draw Cyrillic and Greek full-width
/// (one em each, as in JIS X 0208) and have no proportional (`palt`) metrics for them, so a
/// word set that way reads as letter-spaced. Those letters get their ink width plus a side
/// bearing instead; everything else keeps the face's own advance.
fn proportional(ch: char, glyph: &kition_pdf_fonts::GlyphOutline) -> (f64, f64) {
    let respace = matches!(ch, '\u{0370}'..='\u{03FF}' | '\u{0400}'..='\u{052F}' | '\u{1F00}'..='\u{1FFF}');
    let ink = glyph.bbox[2] - glyph.bbox[0];
    if !respace || glyph.contours.is_empty() || !(ink > 0.0 && ink < glyph.width) {
        return (0.0, glyph.width);
    }
    (SIDE_BEARING - glyph.bbox[0], ink + 2.0 * SIDE_BEARING)
}

fn unicode_hex(ch: char) -> String {
    let mut units = [0u16; 2];
    let encoded = ch.encode_utf16(&mut units);
    encoded.iter().map(|u| format!("{u:04X}")).collect()
}

/// There is no face to draw replacement text with.
fn no_fallback_font() -> EditError {
    EditError::Invalid(if kition_pdf_fonts::package::in_use() {
        "this text needs a fallback font of Kition PDF, whose file could not be read".into()
    } else {
        "this text needs Kition PDF's Japanese fallback font, which is not here \
         (a test takes it from the kition-resources checkout KITION_RESOURCES_DIR names)"
            .into()
    })
}

/// The first of `faces` (best match first) that has a glyph for every one of `chars`, else the first.
fn fallback_face<'a>(faces: &[&'a KitionFont], chars: &[char], has_glyph: impl Fn(&KitionFont, char) -> bool) -> Option<&'a KitionFont> {
    faces.iter().copied().find(|face| chars.iter().all(|ch| has_glyph(face, *ch))).or_else(|| faces.first().copied())
}

/// The faces a text is drawn from.
struct Drawn<'a> {
    /// The one the font is named after.
    lead: &'a KitionFont,
    /// The one each character is drawn from.
    each: Vec<&'a KitionFont>,
}

/// The faces `chars` are drawn from: the East Asian ones from the best face that has them all, and what stands beside
/// them (digits, letters, signs) from that face too, or from the best that has those. The Chinese face has no digits
/// and the Japanese ones lack Chinese characters, so one face for the whole text would refuse a year before a Chinese
/// word, or draw the word in Japanese forms. A character its face lacks comes from any that has it.
fn fallback_faces<'a>(faces: &[&'a KitionFont], chars: &[char], has_glyph: impl Fn(&KitionFont, char) -> bool) -> Option<Drawn<'a>> {
    let (wide, beside): (Vec<char>, Vec<char>) = chars.iter().copied().partition(|ch| kition_pdf_fonts::is_wide(*ch));
    let of_beside = fallback_face(faces, &beside, &has_glyph)?;
    let lead = if wide.is_empty() { of_beside } else { fallback_face(faces, &wide, &has_glyph)? };
    let of_beside = if beside.iter().all(|ch| has_glyph(lead, *ch)) { lead } else { of_beside };
    let face_of = |ch: char| {
        let face = if kition_pdf_fonts::is_wide(ch) { lead } else { of_beside };
        if has_glyph(face, ch) { face } else { faces.iter().copied().find(|other| has_glyph(other, ch)).unwrap_or(face) }
    };
    Some(Drawn { lead, each: chars.iter().map(|ch| face_of(*ch)).collect() })
}

fn type3_font(doc: &mut Document, fonts_res: &mut Dict, text: &str, family: crate::added::Family, bold: bool) -> Result<Type3Fallback, EditError> {
    let faces = kition_pdf_fonts::document_cjk_fonts(text, family == crate::added::Family::Times, bold);
    let mut chars = Vec::new();
    for ch in text.chars() {
        if !chars.contains(&ch) {
            if chars.len() >= MAX_TYPE3_GLYPHS {
                return Err(EditError::Invalid("Japanese replacement has too many unique characters".into()));
            }
            chars.push(ch);
        }
    }
    if chars.is_empty() {
        return Err(EditError::Invalid("replacement text is empty".into()));
    }
    let Drawn { lead: face, each } = fallback_faces(&faces, &chars, japanese_face_has).ok_or_else(no_fallback_font)?;
    // Each file still to come is asked for, not the first alone: the host brings them together, once.
    if each.iter().filter(|face| kition_pdf_fonts::package::ready(face).is_none()).count() > 0 {
        return Err(no_fallback_font());
    }
    let family = face.family;
    let mut codes = Vec::with_capacity(chars.len());
    let mut charprocs = Dict::new();
    let mut widths = Vec::with_capacity(chars.len());
    let mut differences = vec![Object::Int(1)];
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CMapType 2 def\n1 begincodespacerange\n<01> <FF>\nendcodespacerange\n",
    );
    cmap.push_str(&format!("{} beginbfchar\n", chars.len()));
    for (i, (ch, drawn)) in chars.into_iter().zip(each).enumerate() {
        let code = u8::try_from(i + 1).map_err(|_| EditError::Invalid("Japanese replacement has too many unique characters".into()))?;
        let glyph_name = format!("g{code:02X}");
        let (path, width) = type3_path(drawn, ch)?;
        let mut pd = Dict::new();
        pd.set(b"Length".to_vec(), path.len() as i64);
        let proc_ref = doc.add(Object::Stream(Stream::from_raw(pd, path)));
        charprocs.set(glyph_name.as_bytes().to_vec(), Object::Ref(proc_ref));
        differences.push(Object::name(&glyph_name));
        widths.push(Object::Real((width * 1000.0).round()));
        cmap.push_str(&format!("<{code:02X}> <{}>\n", unicode_hex(ch)));
        codes.push((ch, code, width));
    }
    cmap.push_str("endbfchar\nendcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    let mut cmap_dict = Dict::new();
    cmap_dict.set(b"Length".to_vec(), cmap.len() as i64);
    let cmap_ref = doc.add(Object::Stream(Stream::from_raw(cmap_dict, cmap.into_bytes())));
    let mut encoding = Dict::new();
    encoding.set(b"Type".to_vec(), Object::name("Encoding"));
    encoding.set(b"Differences".to_vec(), Object::Array(differences));
    let mut font = Dict::new();
    font.set(b"Type".to_vec(), Object::name("Font"));
    font.set(b"Subtype".to_vec(), Object::name("Type3"));
    font.set(b"Name".to_vec(), Object::name("PCJapanese"));
    let mut descriptor = Dict::new();
    descriptor.set(b"Type".to_vec(), Object::name("FontDescriptor"));
    descriptor.set(b"FontName".to_vec(), Object::name(&format!("{}-{}", face.family, face.style).replace(' ', "")));
    descriptor.set(b"FontFamily".to_vec(), Object::String(PdfString::literal(face.family.as_bytes().to_vec())));
    descriptor.set(b"Flags".to_vec(), Object::Int(if face.family.contains("Mincho") { 6 } else { 4 }));
    descriptor.set(b"ItalicAngle".to_vec(), Object::Int(0));
    // PDF 1.7 tables 5.9 and 5.19: a Type 3 descriptor is indirect; Ascent/Descent may be omitted.
    font.set(b"FontDescriptor".to_vec(), Object::Ref(doc.add(Object::Dict(descriptor))));
    font.set(b"FontBBox".to_vec(), Object::Array(vec![Object::Int(0), Object::Int(-300), Object::Int(1000), Object::Int(1000)]));
    font.set(
        b"FontMatrix".to_vec(),
        Object::Array(vec![Object::Real(0.001), Object::Int(0), Object::Int(0), Object::Real(0.001), Object::Int(0), Object::Int(0)]),
    );
    font.set(b"FirstChar".to_vec(), Object::Int(1));
    font.set(b"LastChar".to_vec(), Object::Int(codes.len() as i64));
    font.set(b"Widths".to_vec(), Object::Array(widths));
    font.set(b"Encoding".to_vec(), Object::Dict(encoding));
    font.set(b"CharProcs".to_vec(), Object::Dict(charprocs));
    font.set(b"ToUnicode".to_vec(), Object::Ref(cmap_ref));
    let mut name = String::from("PCJp");
    let mut suffix = 0usize;
    while fonts_res.contains(name.as_bytes()) {
        suffix = suffix.saturating_add(1);
        name = format!("PCJp{suffix}");
    }
    fonts_res.set(name.as_bytes().to_vec(), Object::Dict(font));
    Ok(Type3Fallback { name, family, codes })
}

fn type3_encode(fallback: &Type3Fallback, text: &str) -> Option<Vec<u8>> {
    text.chars().map(|ch| fallback.codes.iter().find(|(c, _, _)| *c == ch).map(|(_, code, _)| *code)).collect()
}

const RIGHT_TO_LEFT: &str = "text written from right to left can't be changed in place; delete it and add the new text to the page";

const SIGNS_LOST: &str = "this text has signs the file gives no meaning, which only its own font can show, and that font can't show the \
                          change; use characters the text already has, or delete it and add the new text to the page";

/// Whether `text` has a letter written from right to left. Such text is in the content in the order it is
/// seen, and a reader (the page's text layer, a copy, a search) turns it round.
fn right_to_left(text: &str) -> bool {
    text.chars().any(|c| matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF))
}

/// `d` in the text space whose matrix is `tm`.
fn in_text_space(tm: [f64; 6], d: [f64; 2]) -> (f64, f64) {
    Matrix([tm[0], tm[1], tm[2], tm[3], 0.0, 0.0]).invert().map_or((0.0, 0.0), |inverse| inverse.apply(d[0], d[1]))
}

/// The codes of `line`, with the moves between them and the gaps that read as spaces, as [`text_lines`]
/// reads them. `shown` are the page's operators in their order.
fn units_of(line: &TextLine, shown: &[Shown], ops: &[Op]) -> Vec<Unit> {
    let mut out: Vec<Unit> = Vec::new();
    let of = |op: usize| shown.binary_search_by_key(&op, |s| s.op).ok().and_then(|at| shown.get(at));
    let Some(first) = line.ops.first().and_then(|op| of(*op)) else { return out };
    // Since the last code: how far the next one stands from it, per unit of font size.
    let mut moved = 0.0;
    let mut end: Option<(f64, f64)> = None;
    for s in line.ops.iter().filter_map(|op| of(*op)) {
        let Some((_, m)) = &s.state.font else { continue };
        let em = s.state.size * s.state.scale;
        let per_em = |d: f64| if em.abs() > 1e-9 { d / em } else { 0.0 };
        let (x, y) = in_text_space(first.tm.0, [s.tm.0[4] - first.tm.0[4], s.tm.0[5] - first.tm.0[5]]);
        let rise = if y.abs() > s.state.size.abs() * 1e-3 { s.state.rise + y } else { s.state.rise };
        let look = Look {
            char_spacing: s.state.char_spacing,
            word_spacing: s.state.word_spacing,
            scale: s.state.scale,
            rise,
            render_mode: s.state.render_mode,
        };
        let gap = |wide: f64| Unit { text: " ".into(), bytes: Vec::new(), moved: 0.0, gap: wide, look };
        let ends_blank = |out: &[Unit]| out.iter().rev().find(|unit| !unit.is_sign()).is_some_and(|unit| unit.text.ends_with(' '));
        if let Some((end, end_x)) = end {
            moved += per_em(x - end);
            if reads_as_space(s.start_x - end_x, line.size) && !ends_blank(&out) && !s.text.starts_with(' ') {
                out.push(gap(std::mem::take(&mut moved)));
            }
        }
        let mut blank = false;
        let pieces = ops.get(s.op).map(shown_pieces).unwrap_or_default();
        steps(&s.state, m, &pieces, |step| match step {
            Step::Code { code, bytes, .. } => {
                let text = m.text_of(code).map(|text| text.into_owned()).unwrap_or_default();
                blank = if text.is_empty() { blank } else { text.ends_with(' ') };
                out.push(Unit { text, bytes: bytes.to_vec(), moved: std::mem::take(&mut moved), gap: 0.0, look });
            }
            Step::Move(dx) => {
                moved += per_em(dx);
                if reads_as_space(dx, s.state.size) && !blank {
                    blank = true;
                    out.push(gap(std::mem::take(&mut moved)));
                }
            }
        });
        end = Some((x + s.advance, s.end_x));
    }
    out
}

/// A line written anew in its own font.
struct Written {
    ops: Vec<Op>,
    /// How far it moves on in text space, and how far it would without the moves that are no spaces.
    advance: f64,
    text_advance: f64,
}

/// How far the code `bytes` moves on with `look` in the font `m`, in text space.
fn code_advance(m: &Metrics, bytes: &[u8], size: f64, look: &Look) -> f64 {
    let spaced = |(code, len): (u32, usize)| m.width(code) * size + look.char_spacing + if m.is_space(code, len) { look.word_spacing } else { 0.0 };
    m.codes(bytes).into_iter().map(spaced).sum::<f64>() * look.scale
}

/// How far the units of a line move on in text space, without the moves that are no spaces.
fn text_advance(own: &[Unit], m: &Metrics, size: f64) -> f64 {
    own.iter().map(|unit| if unit.is_gap() { unit.gap * size * unit.look.scale } else { code_advance(m, &unit.bytes, size, &unit.look) }).sum()
}

/// The number that moves by `moved` (per unit of font size) in a `TJ`.
fn tj_number(moved: f64) -> Object {
    kition_pdf_content::num(-moved * 1000.0)
}

/// The operators that show a line's `pieces`, starting `lead` from where the first of them is and with the
/// state `first`, which they leave as it was.
fn show_line(pieces: &[own_codes::Piece], own: &[Unit], m: &Metrics, size: f64, first: Look, lead: f64) -> Written {
    let n = kition_pdf_content::num;
    let mut out = Written { ops: Vec::new(), advance: 0.0, text_advance: 0.0 };
    let mut parts: Vec<Object> = Vec::new();
    let flush = |parts: &mut Vec<Object>, ops: &mut Vec<Op>| match std::mem::take(parts) {
        parts if parts.is_empty() => {}
        parts if parts.iter().all(|part| matches!(part, Object::String(_))) => ops.extend(parts.into_iter().map(|part| Op::new("Tj", vec![part]))),
        parts => ops.push(Op::new("TJ", vec![Object::Array(parts)])),
    };
    let mut look = first;
    let mut change = |to: Look, parts: &mut Vec<Object>, ops: &mut Vec<Op>| {
        let differ = |a: f64, b: f64| (a - b).abs() > 1e-6;
        let mut set = Vec::new();
        for (operator, from, to) in [
            ("Tc", look.char_spacing, to.char_spacing),
            ("Tw", look.word_spacing, to.word_spacing),
            ("Tz", look.scale * 100.0, to.scale * 100.0),
            ("Ts", look.rise, to.rise),
        ] {
            if differ(from, to) {
                set.push(Op::new(operator, vec![n(to)]));
            }
        }
        if look.render_mode != to.render_mode {
            set.push(Op::new("Tr", vec![Object::Int(to.render_mode)]));
        }
        if !set.is_empty() {
            flush(parts, ops);
            ops.append(&mut set);
        }
        look = to;
    };
    let mut before: Option<&own_codes::Piece> = None;
    let mut now = first;
    for piece in pieces {
        if let Some(unit) = piece.like.and_then(|at| own.get(at)) {
            now = unit.look;
        }
        change(now, &mut parts, &mut out.ops);
        let moved = piece.gap + if before.is_none() { lead } else { own_codes::moved(own, before, piece) };
        if moved.abs() > 1e-6 {
            parts.push(tj_number(moved));
            out.advance += moved * size * now.scale;
            out.text_advance += piece.gap * size * now.scale;
        }
        if !piece.bytes.is_empty() {
            match parts.last_mut() {
                Some(Object::String(shown)) => shown.bytes.extend_from_slice(&piece.bytes),
                _ => parts.push(Object::String(PdfString::literal(piece.bytes.clone()))),
            }
            let advance = code_advance(m, &piece.bytes, size, &now);
            out.advance += advance;
            out.text_advance += advance;
        }
        before = Some(piece);
    }
    flush(&mut parts, &mut out.ops);
    change(first, &mut parts, &mut out.ops);
    out
}

/// Start a new run when the rendering mode changes. A move still counts across that boundary.
fn show_part<'a>(ops: &mut Vec<Op>, codes: impl Iterator<Item = (f64, &'a [u8], i64)>, mut mode: Option<i64>) {
    let initial = mode;
    let flush = |parts: Vec<Object>| match <[Object; 1]>::try_from(parts) {
        Ok([one]) => Op::new("Tj", vec![one]),
        Err(none) if none.is_empty() => Op::new("Tj", vec![Object::String(PdfString::literal(Vec::new()))]),
        Err(parts) => Op::new("TJ", vec![Object::Array(parts)]),
    };
    let mut parts: Vec<Object> = Vec::new();
    for (n, (moved, bytes, next)) in codes.enumerate() {
        if mode != Some(next) {
            if !parts.is_empty() {
                ops.push(flush(std::mem::take(&mut parts)));
            }
            ops.push(Op::new("Tr", vec![Object::Int(next)]));
            mode = Some(next);
        }
        if n > 0 && moved.abs() > 1e-6 {
            parts.push(tj_number(moved));
        }
        match parts.last_mut() {
            Some(Object::String(shown)) => shown.bytes.extend_from_slice(bytes),
            _ => parts.push(Object::String(PdfString::literal(bytes.to_vec()))),
        }
    }
    ops.push(flush(parts));
    if let Some(restore) = initial.filter(|_| mode != initial) {
        ops.push(Op::new("Tr", vec![Object::Int(restore)]));
    }
}

/// Both substitute fonts use one byte per character.
fn show_substitute(ops: &mut Vec<Op>, bytes: &[u8], modes: &[i64], initial: Option<i64>) {
    show_part(ops, bytes.iter().zip(modes).map(|(byte, mode)| (0.0, std::slice::from_ref(byte), *mode)), initial);
}

/// What a rewritten text object starts from.
struct Rewritten {
    /// The first operator that goes, and how far the text matrix is moved on where it was.
    at: usize,
    advance: f64,
    /// The operators before it already do what it did beside showing text (`T*`, `Tw`, `Tc`).
    placed: bool,
    /// How much longer the text is that what follows it goes along with.
    longer: f64,
}

/// The operators to insert so that what stays of the content shows where it did, when the operators `drops`
/// go: `'` and `"` still move to the next line, and text that follows one of them without a position of its
/// own goes on from where that one ended.
fn settled(ops: &[Op], shown: &[Shown], drops: &HashSet<usize>, rewritten: &Rewritten) -> HashMap<usize, Vec<Op>> {
    let mut out: HashMap<usize, Vec<Op>> = HashMap::new();
    let mut shown = shown.iter().peekable();
    // How far the text matrix is ahead of where it was, and whether that goes along with the new text.
    let (mut ahead, mut along) = (0.0, false);
    for (i, op) in ops.iter().enumerate() {
        let quote = matches!(op.op.as_slice(), b"'" | b"\"");
        if quote || matches!(op.op.as_slice(), b"BT" | b"ET" | b"Td" | b"TD" | b"Tm" | b"T*") {
            (ahead, along) = (0.0, false);
        }
        let Some(s) = shown.next_if(|s| s.op == i) else { continue };
        if i == rewritten.at {
            ahead += rewritten.advance - s.advance;
            along = true;
        } else if drops.contains(&i) {
            ahead -= s.advance;
            along = true;
        } else if !quote {
            let back = ahead - if along { rewritten.longer } else { 0.0 };
            let em = s.state.size * s.state.scale;
            if back.abs() > s.state.size.abs() * 1e-4 && em.abs() > 1e-9 {
                out.entry(i).or_default().push(Op::new("TJ", vec![Object::Array(vec![tj_number(-back / em)])]));
                ahead -= back;
            }
        }
        if quote && drops.contains(&i) && !(i == rewritten.at && rewritten.placed) {
            out.entry(i).or_default().extend(line_move(op));
        }
    }
    out
}

/// What `'` and `"` do beside showing text.
fn line_move(op: &Op) -> Vec<Op> {
    let mut out = Vec::new();
    if op.is("\"") {
        for (operator, at) in [("Tw", 0), ("Tc", 1)] {
            out.push(Op::new(operator, vec![op.operands.get(at).cloned().unwrap_or(Object::Int(0))]));
        }
    }
    if op.is("'") || op.is("\"") {
        out.push(Op::new("T*", vec![]));
    }
    out
}

/// Replace the text of line `line` (an index into [`text_lines`]) on `page` with `text`.
pub fn replace_line(doc: &mut Document, page: usize, line: usize, text: &str) -> Result<LineEdit, EditError> {
    let text = text.replace(['\n', '\r'], " ");
    let lines = text_lines(doc, page)?;
    let target = lines.get(line).cloned().ok_or_else(|| EditError::Invalid(format!("page {} has no line {}", page + 1, line + 1)))?;
    if text != target.text && !text.trim().is_empty() && (right_to_left(&text) || right_to_left(&target.text)) {
        return Err(EditError::Invalid(RIGHT_TO_LEFT.into()));
    }
    let p = page_dict(doc, page)?;
    let mut res = doc.read_dict(&p.dict, b"Resources")?;
    let mut fonts_res = doc.read_dict(&res, b"Font")?;
    let streams = streams_for_edit(doc, &p.dict)?;
    let pieces = Pieces::join(&streams.iter().map(|(_, d)| d.as_slice()).collect::<Vec<_>>());
    let ops = pieces.parse().ops;
    let first = target.ops.first().copied().filter(|i| *i < ops.len()).ok_or_else(|| EditError::Invalid("the page's content changed".into()))?;
    let shown = interpret(doc, &ops, &fonts_res, &mut HashMap::new(), &mut Carry::new(), None);
    // The size in text space: the current Tf's size.
    let size = font_size_before(&ops, first).unwrap_or(target.size);
    let state = &target.origin.state;
    let spaced = |width: f64, space: bool| (width * size + state.char_spacing + if space { state.word_spacing } else { 0.0 }) * state.scale;
    // The line's own font, when it can show every character.
    let font = fonts_res.get(target.font.as_bytes()).and_then(|f| doc.resolve(f).as_dict().cloned()).map(|d| Metrics::from_dict(doc, &d));
    let mut own = units_of(&target, &shown, &ops);
    // A line may begin with a gap, which reads as a space: it says where the line begins, not what it says.
    let mut wanted = text.as_str();
    if own.first().is_some_and(Unit::is_gap) {
        let gap = own.remove(0).gap;
        if let Some(unit) = own.first_mut() {
            unit.moved += gap;
        }
        wanted = wanted.strip_prefix(' ').unwrap_or(wanted);
    }
    let lead = own.first().map_or(0.0, |unit| unit.moved);
    let was =
        font.as_ref().map_or_else(|| shown.iter().filter(|s| target.ops.contains(&s.op)).map(|s| s.advance).sum(), |m| text_advance(&own, m, size));
    let initial = shown.iter().find(|s| s.op == first).map(|s| s.state.render_mode);
    let written = match font.as_ref().map(|m| own_codes::write(wanted, &own, m, true).map(|pieces| (m, pieces))) {
        Some(Ok((m, pieces))) => {
            let look = own.first().map(|_| Look {
                char_spacing: state.char_spacing,
                word_spacing: state.word_spacing,
                scale: state.scale,
                rise: state.rise,
                render_mode: initial.unwrap_or(0),
            });
            look.map(|look| show_line(&pieces, &own, m, size, look, lead))
        }
        Some(Err(Unfit::Unsure(why))) => return Err(EditError::Invalid(why.into())),
        Some(Err(Unfit::Font)) if own.iter().any(Unit::is_sign) => return Err(EditError::Invalid(SIGNS_LOST.into())),
        _ => None,
    };
    let mut substituted = None;
    // ' and " also move to the next line; keep that.
    let mut replacement: Vec<Op> = line_move(&ops[first]);
    let (advance, longer) = match written {
        Some(written) => {
            replacement.extend(written.ops);
            // The line's place in the content stays its own, whatever is left of its text.
            if wanted.trim().is_empty() {
                replacement.push(Op::new("Tj", vec![Object::String(PdfString::literal(Vec::new()))]));
            }
            (written.advance, written.text_advance - was)
        }
        None => {
            if lead.abs() > 1e-6 {
                replacement.push(Op::new("TJ", vec![Object::Array(vec![tj_number(lead)])]));
            }
            let modes = own_codes::render_modes(&wanted.chars().collect::<Vec<_>>(), &own).map_err(|why| EditError::Invalid(why.into()))?;
            let bold = is_bold(doc, &fonts_res, &target.font).unwrap_or(target.bold);
            let width = if needs_type3(wanted) {
                let fallback = type3_font(doc, &mut fonts_res, wanted, source_family(&target.base_font), bold)?;
                let bytes = type3_encode(&fallback, wanted)
                    .ok_or_else(|| EditError::Invalid(format!("\"{text}\" can't be shown by the Japanese fallback")))?;
                let widths = |code: u8| fallback.codes.iter().find(|(_, known, _)| *known == code).map_or(0.0, |(_, _, width)| *width);
                let width = bytes.iter().map(|code| spaced(widths(*code), *code == b' ')).sum::<f64>();
                replacement.push(Op::new("Tf", vec![Object::name(&fallback.name), kition_pdf_content::num(size)]));
                show_substitute(&mut replacement, &bytes, &modes, initial);
                replacement.push(Op::new("Tf", vec![Object::name(&target.font), kition_pdf_content::num(size)]));
                substituted = Some(format!("{} Type3", fallback.family));
                width
            } else {
                let win = kition_pdf_fonts::win_ansi(wanted);
                // WinAnsi turns what it can't show into '?'; refuse rather than print the wrong thing.
                let back: String = win.iter().map(|b| char::from_u32(u32::from(*b)).unwrap_or('?')).collect();
                if wanted.chars().zip(back.chars()).any(|(a, b)| b == '?' && a != '?') {
                    return Err(EditError::Invalid(format!("\"{text}\" has characters neither {} nor Helvetica can show", target.base_font)));
                }
                let family = source_family(&target.base_font);
                let base = family.base_font(bold, target.italic);
                let substitute_name = format!("PCEd{}", base.replace('-', ""));
                replacement.push(Op::new("Tf", vec![Object::name(&substitute_name), kition_pdf_content::num(size)]));
                show_substitute(&mut replacement, &win, &modes, initial);
                replacement.push(Op::new("Tf", vec![Object::name(&target.font), kition_pdf_content::num(size)]));
                substituted = Some(base.to_string());
                let mut f = Dict::new();
                f.set(b"Type".to_vec(), Object::name("Font"));
                f.set(b"Subtype".to_vec(), Object::name("Type1"));
                f.set(b"BaseFont".to_vec(), Object::name(base));
                f.set(b"Encoding".to_vec(), Object::name("WinAnsiEncoding"));
                fonts_res.set(substitute_name.into_bytes(), Object::Dict(f));
                wanted.chars().map(|c| spaced(kition_pdf_fonts::standard_width(base, c.encode_utf8(&mut [0; 4]), 1.0), c == ' ')).sum::<f64>()
            };
            (width + lead * size * state.scale, width - was)
        }
    };
    // Rebuild: the line's first operator becomes the replacement, its others go. Copies of the
    // line drawn in the same area go too, so the replacement is all that shows.
    let drops = coincident_ops(&lines, &[line]);
    let mut settled = settled(&ops, &shown, &drops, &Rewritten { at: first, advance, placed: true, longer });
    let new_data = splice(&pieces, &ops, |i| {
        if i == first { (std::mem::take(&mut replacement), false) } else { (settled.remove(&i).unwrap_or_default(), !drops.contains(&i)) }
    });
    let contents = rewritten_contents(doc, &streams, new_data)?;
    let page_ref = p.obj;
    if substituted.is_some() {
        res.set(b"Font".to_vec(), Object::Dict(fonts_res));
    }
    doc.update_dict(page_ref, |d| {
        d.set(b"Contents".to_vec(), contents);
        if substituted.is_some() {
            d.set(b"Resources".to_vec(), Object::Dict(res));
        }
    })?;
    Ok(LineEdit { substituted })
}

/// The size of the last `Tf` before operator `at`.
fn font_size_before(ops: &[Op], at: usize) -> Option<f64> {
    ops[..at].iter().rev().find(|o| o.is("Tf")).and_then(|o| o.num(1))
}

/// The operators of the lines `of` (indexes into `lines`) and of every copy of one drawn in the same
/// area. Documents sometimes draw a line more than once (fake bold, an invisible text layer), and a
/// surviving copy would show the old text under the replaced line. A copy says the same, alone or in
/// pieces that follow each other, and overlaps the line by more than half of the smaller box: a sign of
/// another font drawn inside the line is none.
fn coincident_ops(lines: &[TextLine], of: &[usize]) -> HashSet<usize> {
    let area = |r: [f64; 4]| ((r[2] - r[0]) * (r[3] - r[1])).max(0.0);
    let solid = |text: &str| text.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let mut copies: HashSet<usize> = of.iter().copied().collect();
    // Matching the readable part says nothing about the signs left out of either line.
    for m in of.iter().filter_map(|at| lines.get(*at)).filter(|line| line.decodable) {
        let covers = |l: &TextLine| {
            let ix = (m.rect[2].min(l.rect[2]) - m.rect[0].max(l.rect[0])).max(0.0);
            let iy = (m.rect[3].min(l.rect[3]) - m.rect[1].max(l.rect[1])).max(0.0);
            let small = area(m.rect).min(area(l.rect));
            small > 0.0 && ix * iy / small > 0.5
        };
        let text = solid(&m.text);
        let inside: Vec<usize> = lines.iter().enumerate().filter(|(at, l)| !of.contains(at) && covers(l)).map(|(at, _)| at).collect();
        for (n, _) in inside.iter().enumerate() {
            let mut rest = text.as_str();
            for (taken, at) in inside.iter().skip(n).enumerate() {
                let Some(left) = lines.get(*at).filter(|l| l.decodable).and_then(|l| rest.strip_prefix(solid(&l.text).as_str())) else { break };
                rest = left;
                if rest.is_empty() {
                    copies.extend(inside.iter().skip(n).take(taken + 1));
                    break;
                }
            }
        }
    }
    copies.iter().filter_map(|at| lines.get(*at)).flat_map(|l| l.ops.iter().copied()).collect()
}

/// The paragraphs on a page (0-based).
pub fn text_blocks(doc: &Document, page: usize) -> Result<Vec<TextBlock>, EditError> {
    let lines = text_lines(doc, page)?;
    Ok(group_blocks(&lines))
}

/// Whether the font `name` of the resources `fonts` is a bold one, `None` where nothing in the file tells.
fn is_bold(doc: &Document, fonts: &Dict, name: &str) -> Option<bool> {
    fonts.get(name.as_bytes()).and_then(|font| doc.resolve(font).as_dict().cloned()).and_then(|font| kition_pdf_fonts::bold_face(doc, &font))
}

/// Of each of `blocks`, which are of page `page` (0-based), whether it is bold: `None` where nothing in the file tells, which
/// [`TextBlock::bold`] does not say.
pub fn bold_of(doc: &Document, page: usize, blocks: &[TextBlock]) -> Vec<Option<bool>> {
    let fonts = page_dict(doc, page).ok().and_then(|p| doc.read_dict(&doc.read_dict(&p.dict, b"Resources").ok()?, b"Font").ok()).unwrap_or_default();
    let mut known: HashMap<&str, Option<bool>> = HashMap::new();
    blocks.iter().map(|b| *known.entry(&b.font).or_insert_with(|| is_bold(doc, &fonts, &b.font))).collect()
}

/// [`pieces_of`] the page `page` (0-based).
#[cfg(test)]
pub(crate) fn reading_pieces(doc: &Document, page: usize) -> Result<Vec<TextPiece>, EditError> {
    Ok(pieces_of(doc, &page_dict(doc, page)?)?.0)
}

/// The paragraphs of the lines [`pieces_of`] a page are of.
#[cfg(test)]
pub(crate) fn reading_blocks(doc: &Document, page: usize) -> Result<Vec<TextBlock>, EditError> {
    let (mut lines, _) = reading_lines(doc, &page_dict(doc, page)?)?;
    lines.retain(|line| !line.text.trim().is_empty());
    Ok(group_blocks(&lines))
}

/// Lines that share a left edge, a centre or a right edge (left, centred or right-aligned text).
fn aligned(a: &TextLine, b: &TextLine) -> bool {
    let tol = b.size.max(1.0);
    let centre = |r: [f64; 4]| (r[0] + r[2]) / 2.0;
    (a.origin.x - b.origin.x).abs() < tol || (centre(a.rect) - centre(b.rect)).abs() < tol || (a.rect[2] - b.rect[2]).abs() < tol
}

fn group_blocks(lines: &[TextLine]) -> Vec<TextBlock> {
    let mut blocks: Vec<TextBlock> = Vec::new();
    let mut gap: Option<f64> = None;
    for (i, l) in lines.iter().enumerate() {
        let joins = i > 0
            && blocks.last().is_some_and(|b| {
                let Some(&p) = b.lines.last() else { return false };
                let prev = &lines[p];
                let g = prev.origin.baseline - l.origin.baseline;
                prev.stream == l.stream
                    && prev.font == l.font
                    && prev.base_font == l.base_font
                    && prev.bold == l.bold
                    && prev.italic == l.italic
                    && prev.color == l.color
                    && (prev.size - l.size).abs() < 0.01
                    && aligned(prev, l)
                    && g > l.size * 0.8
                    && g < l.size * 2.5
                    && gap.is_none_or(|first| (g - first).abs() < first * 0.2)
            });
        if joins
            && let Some(b) = blocks.last_mut()
            && let Some(&p) = b.lines.last()
        {
            let prev = &lines[p];
            gap.get_or_insert(prev.origin.baseline - l.origin.baseline);
            if b.text.ends_with('-') {
                b.text.pop();
            } else {
                b.text.push(' ');
            }
            b.text.push_str(l.text.trim_matches(paragraph_separator));
            b.rect = [b.rect[0].min(l.rect[0]), b.rect[1].min(l.rect[1]), b.rect[2].max(l.rect[2]), b.rect[3].max(l.rect[3])];
            b.lines.push(i);
        } else {
            gap = None;
            blocks.push(TextBlock {
                text: l.text.trim_matches(paragraph_separator).to_string(),
                rect: l.rect,
                font: l.font.clone(),
                base_font: l.base_font.clone(),
                size: l.size,
                bold: l.bold,
                italic: l.italic,
                color: l.color,
                lines: vec![i],
            });
        }
    }
    blocks
}

// An ideographic space carries intentional Japanese spacing, including paragraph indentation.
// Keep other whitespace normalization unchanged.
fn paragraph_separator(c: char) -> bool {
    c.is_whitespace() && c != '\u{3000}'
}

/// Greedy wrapping to `width` of `text`, words parted by single spaces, with `advance` giving the width of
/// a part of it: the part each line is.
fn wrap_at(text: &[char], width: f64, advance: impl Fn(Range<usize>) -> f64) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut line: Option<Range<usize>> = None;
    let mut at = 0;
    for word in text.split(|c| *c == ' ') {
        let end = at + word.len();
        line = match line {
            Some(line) if advance(line.start..end) > width => {
                out.push(line);
                Some(at..end)
            }
            Some(line) => Some(line.start..end),
            None => Some(at..end),
        };
        at = end + 1;
    }
    out.extend(line);
    out
}

/// `text` as a paragraph's: its words parted by single spaces.
fn words_of(text: &str) -> String {
    text.split(paragraph_separator).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Replace paragraph `block` (an index into [`text_blocks`]) with `text`, rewrapped to the
/// paragraph's width with its line spacing. The paragraph keeps its first line's position, font
/// (or Helvetica when the font can't show the text), size and colour.
pub fn replace_block(doc: &mut Document, page: usize, block: usize, text: &str) -> Result<LineEdit, EditError> {
    rewrite_block(doc, page, block, Some(text), &BlockStyle::default())
}

/// Formatting for a rewritten paragraph (`None` keeps the paragraph's own).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockStyle {
    /// A standard font family, bold, italic.
    pub family: Option<(crate::added::Family, bool, bool)>,
    /// Override weight without choosing a different family (`None` keeps the source weight).
    pub bold: Option<bool>,
    /// Override the slant without choosing a different family (`None` keeps the source slant).
    pub italic: Option<bool>,
    /// Font size in points (user space).
    pub size: Option<f64>,
    /// Fill colour (RGB 0–1).
    pub color: Option<[f64; 3]>,
    pub align: Option<crate::added::Align>,
    /// Draw a line under each line of text.
    pub underline: Option<bool>,
    /// Line spacing as a multiple of the font size (1.2 is ordinary).
    pub line_spacing: Option<f64>,
    /// Character spacing (points) and horizontal scaling (percent).
    pub char_spacing: Option<f64>,
    pub scale: Option<f64>,
    /// Move the paragraph by `[dx, dy]` in user space (dragging its box).
    pub offset: Option<[f64; 2]>,
    /// Rewrap to this width in user space (dragging the box's edge).
    pub width: Option<f64>,
}

/// Rewrite paragraph `block` with new text (or its own) and formatting, rewrapped to its width.
pub fn rewrite_block(doc: &mut Document, page: usize, block: usize, text: Option<&str>, style: &BlockStyle) -> Result<LineEdit, EditError> {
    let lines = text_lines(doc, page)?;
    let blocks = group_blocks(&lines);
    let b = blocks.get(block).cloned().ok_or_else(|| EditError::Invalid(format!("page {} has no paragraph {}", page + 1, block + 1)))?;
    let members: Vec<&TextLine> = b.lines.iter().map(|i| &lines[*i]).collect();
    let first = members[0];
    let p = page_dict(doc, page)?;
    let mut res = doc.read_dict(&p.dict, b"Resources")?;
    let mut fonts_res = doc.read_dict(&res, b"Font")?;
    let streams = streams_for_edit(doc, &p.dict)?;
    let pieces = Pieces::join(&streams.iter().map(|(_, d)| d.as_slice()).collect::<Vec<_>>());
    let ops = pieces.parse().ops;
    let shown = interpret(doc, &ops, &fonts_res, &mut HashMap::new(), &mut Carry::new(), None);
    let was = words_of(&b.text);
    let text = text.map_or_else(|| was.clone(), words_of);
    let turned = !text.is_empty() && (right_to_left(&text) || right_to_left(&was));
    if turned && text != was {
        return Err(EditError::Invalid(RIGHT_TO_LEFT.into()));
    }
    let chars: Vec<char> = text.chars().collect();
    let o = &first.origin;
    let (font_name, old_size) = o.state.font.clone().ok_or_else(|| EditError::Invalid("the paragraph has no font".into()))?;
    let k = o.k.max(1e-6);
    // The size in text space: points ÷ the text-to-user scale.
    let size = style.size.map_or(old_size, |pt| (pt / k).max(0.1));
    // Spacing and scaling (text state), with the chosen values.
    let mut ts_state = o.state.clone();
    if let Some(c) = style.char_spacing {
        ts_state.char_spacing = c / k;
    }
    if let Some(sc) = style.scale {
        ts_state.scale = (sc / 100.0).clamp(0.1, 10.0);
    }
    let o_state = ts_state.clone();
    let metrics = fonts_res.get(font_name.as_bytes()).and_then(|f| doc.resolve(f).as_dict().cloned()).map(|d| Metrics::from_dict(doc, &d));
    let mut units: Vec<Unit> = Vec::new();
    for line in &members {
        let line = units_of(line, &shown, &ops);
        if let Some(look) = units.last().map(|unit| unit.look).filter(|_| !own_codes::drop_hyphen(&mut units)) {
            units.push(Unit::line_end(look));
        }
        units.extend(line);
    }
    // A paragraph's words are parted by one space, whatever the line had there.
    for unit in units.iter_mut().filter(|unit| unit.is_blank() && unit.text.chars().all(paragraph_separator)) {
        unit.text = " ".into();
    }
    // A slant the paragraph has already is none to give it. One it does not have is a face of its own, which only the
    // standard families are known to have: another font is taken when it is asked for, never in place of the paragraph's.
    let slant = style.italic.filter(|italic| *italic != b.italic);
    if slant.is_some() && style.family.is_none() && !kition_pdf_fonts::is_standard_family(&b.base_font) {
        return Err(EditError::Invalid(format!("{}: {ONE_SLANT}", b.base_font)));
    }
    // The paragraph in its own font: the codes of each character of `text`, and how far each stands from
    // the one before it.
    let own = match metrics.as_ref().filter(|_| style.family.is_none() && style.bold.is_none() && slant.is_none()) {
        Some(m) => match own_codes::write(&text, &units, m, false) {
            Ok(written) => Some(own_codes::by_character(&chars, &units, &written)),
            Err(Unfit::Unsure(why)) => return Err(EditError::Invalid(why.into())),
            Err(Unfit::Font) => None,
        },
        None => None,
    };
    if own.is_none() && !text.is_empty() && units.iter().any(Unit::is_sign) {
        return Err(EditError::Invalid(SIGNS_LOST.into()));
    }
    let reuse = own.is_some();
    let modes = if reuse { Vec::new() } else { own_codes::render_modes(&chars, &units).map_err(|why| EditError::Invalid(why.into()))? };
    // The chosen style also determines the real Japanese fallback outlines and advances.
    let (family, bold, italic) = style.family.unwrap_or_else(|| {
        let bold = if reuse { b.bold } else { is_bold(doc, &fonts_res, &font_name).unwrap_or(b.bold) };
        (source_family(&b.base_font), bold, b.italic)
    });
    let (bold, italic) = (style.bold.unwrap_or(bold), style.italic.unwrap_or(italic));
    if !reuse && style.italic == Some(true) && needs_type3(&text) {
        return Err(EditError::Invalid(NOT_SLANTED.into()));
    }
    let type3 = if !reuse && needs_type3(&text) { Some(type3_font(doc, &mut fonts_res, &text, family, bold)?) } else { None };
    let [dx, dy] = style.offset.unwrap_or([0.0, 0.0]);
    if !(dx.is_finite() && dy.is_finite()) {
        return Err(EditError::Invalid("the paragraph can't be moved that far".into()));
    }
    // A paragraph keeps its width (or takes the one asked for); a single line grows to the right,
    // up to the page's margin.
    let width = match style.width {
        // Capped at the largest page PDF allows (14 400 pt).
        Some(w) if w.is_finite() => w.clamp(size * k, 14_400.0),
        Some(_) => return Err(EditError::Invalid("the paragraph's width must be a number".into())),
        None if members.len() == 1 => (b.rect[2] - b.rect[0]).max(size * k).max(p.crop(doc)[2] - 36.0 - (b.rect[0] + dx)),
        None => (b.rect[2] - b.rect[0]).max(size * k),
    };
    // How far each character moves on in text space, by its own codes, and how far the first of them stands
    // from the character before it. No word spacing: the lines are written with none, or with their own.
    let base = family.base_font(bold, italic);
    let look = Look { char_spacing: o_state.char_spacing, word_spacing: 0.0, scale: 1.0, rise: 0.0, render_mode: 0 };
    let mut ends: Vec<(f64, f64)> = vec![(0.0, 0.0)];
    for (at, c) in chars.iter().enumerate() {
        let before = ends.last().map_or(0.0, |end| end.1);
        let (moved, advance) = match (own.as_ref().and_then(|codes| codes.get(at)).zip(metrics.as_ref()), &type3) {
            (Some((codes, m)), _) => {
                let moved = codes.first().map_or(0.0, |code| code.moved * size);
                (moved, codes.iter().map(|code| code.moved * size + code_advance(m, &code.bytes, size, &look)).sum::<f64>() - moved)
            }
            (None, Some(fallback)) => {
                (0.0, fallback.codes.iter().find(|(known, ..)| known == c).map_or(0.0, |(_, _, width)| width * size) + o_state.char_spacing)
            }
            (None, None) => (0.0, kition_pdf_fonts::standard_width(base, c.encode_utf8(&mut [0; 4]), size) + o_state.char_spacing),
        };
        ends.push((before + moved, before + moved + advance));
    }
    let advance = |line: Range<usize>| -> f64 {
        // A line begins where its first character does.
        let (from, to) = (ends.get(line.start + 1).map_or(0.0, |end| end.0), ends.get(line.end).map_or(0.0, |end| end.1));
        if line.is_empty() { 0.0 } else { (to - from) * o_state.scale * k }
    };
    let wrapped = wrap_at(&chars, width + 0.5, advance);
    let line_text = |line: &Range<usize>| chars.get(line.clone()).unwrap_or_default().iter().collect::<String>();
    if turned && !wrapped.iter().map(line_text).eq(members.iter().map(|line| words_of(&line.text))) {
        return Err(EditError::Invalid(RIGHT_TO_LEFT.into()));
    }
    let mut substituted = None;
    let new_font = !reuse;
    let (show_font, bytes) = if reuse {
        (font_name, Vec::new())
    } else if let Some(fallback) = type3 {
        substituted = Some(format!("{} Type3", fallback.family));
        let bytes = type3_encode(&fallback, &text).ok_or_else(|| EditError::Invalid(format!("\"{text}\" can't be shown")))?;
        (fallback.name, bytes)
    } else {
        let win = kition_pdf_fonts::win_ansi(&text);
        let back: String = win.iter().map(|c| char::from_u32(u32::from(*c)).unwrap_or('?')).collect();
        if text.chars().zip(back.chars()).any(|(a, c)| c == '?' && a != '?') {
            return Err(EditError::Invalid(format!("\"{text}\" has characters neither {} nor {base} can show", b.base_font)));
        }
        let mut f = Dict::new();
        f.set(b"Type".to_vec(), Object::name("Font"));
        f.set(b"Subtype".to_vec(), Object::name("Type1"));
        f.set(b"BaseFont".to_vec(), Object::name(base));
        f.set(b"Encoding".to_vec(), Object::name("WinAnsiEncoding"));
        let name = if style.family.is_none() { String::from_utf8_lossy(SUBSTITUTE).into_owned() } else { format!("PCEd{}", base.replace('-', "")) };
        fonts_res.set(name.clone().into_bytes(), Object::Dict(f));
        if style.family.is_none() {
            substituted = Some(base.to_string());
        }
        (name, win)
    };
    // Line spacing in text space: the paragraph's own (scaled with the size), or 1.2 × the size.
    let lead = match style.line_spacing {
        Some(m) => size * m.clamp(0.5, 5.0),
        None if members.len() > 1 => (members[0].origin.baseline - members[1].origin.baseline) / k * size / old_size,
        None if o_state.leading > 0.0 => o_state.leading,
        None => size * 1.2,
    };
    let n = kition_pdf_content::num;
    // In its own graphics state, so a new colour (or anything else) stops at the paragraph.
    let mut block_ops = vec![Op::new("q", vec![])];
    // Moved: a translation inside that state. The move is in page space, so it is taken back
    // through the CTM's linear part into the space the paragraph is drawn in.
    if dx != 0.0 || dy != 0.0 {
        let c = o.ctm;
        let back = Matrix([c[0], c[1], c[2], c[3], 0.0, 0.0])
            .invert()
            .ok_or_else(|| EditError::Invalid("the paragraph is drawn in a space it can't be moved in".into()))?;
        let (ax, ay) = back.apply(dx, dy);
        block_ops.push(Op::new("cm", vec![n(1.0), n(0.0), n(0.0), n(1.0), n(ax), n(ay)]));
    }
    block_ops.push(Op::new("BT", vec![]));
    let mut state = o_state.clone();
    state.word_spacing = 0.0;
    state.font = Some((show_font, size));
    if let Some([r, g, bl]) = style.color {
        state.fill = vec![Op::new("rg", vec![n(r), n(g), n(bl)])];
    }
    block_ops.extend(state.ops());
    block_ops.push(Op::new("Tm", o.tm.iter().map(|v| n(*v)).collect()));
    // Alignment: each line's offset from the left edge, in text space.
    let offset = |line: &Range<usize>| -> f64 {
        let free = (width - advance(line.clone())).max(0.0) / k;
        match style.align {
            Some(crate::added::Align::Center) => free / 2.0,
            Some(crate::added::Align::Right) => free,
            _ => 0.0,
        }
    };
    // Justify: word spacing (single-byte code 32 only) so each line but the last fills the width.
    let single_byte = !reuse || metrics.as_ref().is_some_and(|m| !m.composite);
    let justify = style.align == Some(crate::added::Align::Justify) && single_byte;
    let mut x = 0.0;
    let mut tw_set = 0.0;
    let mut underlines: Vec<(f64, f64, f64)> = Vec::new(); // (x0, x1, y) in text space
    for (i, line) in wrapped.iter().enumerate() {
        let dx = offset(line);
        if i > 0 || dx != 0.0 {
            block_ops.push(Op::new("Td", vec![n(dx - x), n(if i > 0 { -lead } else { 0.0 })]));
        }
        x = dx;
        let wide = advance(line.clone());
        let spaces = chars.get(line.clone()).unwrap_or_default().iter().filter(|c| **c == ' ').count();
        let tw = if justify && i + 1 < wrapped.len() && spaces > 0 { (width - wide).max(0.0) / k / o_state.scale / spaces as f64 } else { 0.0 };
        if tw != tw_set {
            block_ops.push(Op::new("Tw", vec![n(tw)]));
            tw_set = tw;
        }
        let unfit = || EditError::Invalid(format!("\"{}\" can't be shown", line_text(line)));
        if let Some(codes) = &own {
            let run = codes.get(line.clone()).ok_or_else(unfit)?.iter().flatten().map(|code| (code.moved, code.bytes.as_slice(), code.mode));
            show_part(&mut block_ops, run, None);
        } else {
            let (bytes, modes) = bytes.get(line.clone()).zip(modes.get(line.clone())).ok_or_else(unfit)?;
            show_substitute(&mut block_ops, bytes, modes, None);
        }
        let w = (wide + tw * spaces as f64 * o_state.scale * k) / k;
        underlines.push((dx, dx + w, -(i as f64) * lead - size * 0.12));
    }
    block_ops.push(Op::new("ET", vec![]));
    if style.underline == Some(true) {
        // In text space (the paragraph's text matrix), in its fill colour.
        let colour: Vec<Op> = state
            .fill
            .iter()
            .map(|f| match f.op.as_slice() {
                b"g" => Op::new("G", f.operands.clone()),
                b"rg" => Op::new("RG", f.operands.clone()),
                b"k" => Op::new("K", f.operands.clone()),
                b"cs" => Op::new("CS", f.operands.clone()),
                b"sc" => Op::new("SC", f.operands.clone()),
                _ => Op::new("SCN", f.operands.clone()),
            })
            .collect();
        block_ops.push(Op::new("q", vec![]));
        block_ops.push(Op::new("cm", o.tm.iter().map(|v| n(*v)).collect()));
        block_ops.extend(colour);
        block_ops.push(Op::new("w", vec![n(size * 0.06)]));
        for (x0, x1, y) in underlines {
            block_ops.push(Op::new("m", vec![n(x0), n(y)]));
            block_ops.push(Op::new("l", vec![n(x1), n(y)]));
        }
        block_ops.push(Op::new("S", vec![]));
        block_ops.push(Op::new("Q", vec![]));
    }
    block_ops.push(Op::new("Q", vec![]));
    // The paragraph's operators go, and so does anything drawn in the same area (a fake-bold
    // second copy, an invisible text layer): the new text is all that may show.
    let drop = coincident_ops(&lines, &b.lines);
    // Text shown earlier in the same text object stays first: the paragraph then goes where it
    // was, between two halves of the text object, so it keeps its place in reading order.
    let start = first.ops.first().copied().unwrap_or(o.bt_op);
    let split = ops
        .get(o.bt_op..start)
        .unwrap_or_default()
        .iter()
        .enumerate()
        .any(|(i, op)| matches!(op.op.as_slice(), b"Tj" | b"TJ" | b"'" | b"\"") && !drop.contains(&(o.bt_op + i)));
    // What the text after the paragraph expects: the state at its BT (or where it was split).
    let after = if split { &o.state } else { &o.bt_state };
    block_ops.extend(after.ops().into_iter().filter(|op| !op.is("Tf") || after.font.is_some()));
    if split {
        block_ops.insert(0, Op::new("ET", vec![]));
        block_ops.push(Op::new("BT", vec![]));
        block_ops.push(Op::new("Tm", o.tlm.iter().map(|v| n(*v)).collect()));
    }
    let at = if split { start } else { o.bt_op };
    // The text object goes on from where the line of the paragraph's first operator begins, not from where
    // that operator did. What follows the paragraph stays where it was.
    let back = in_text_space(o.tm, [o.tlm[4] - o.tm[4], o.tlm[5] - o.tm[5]]).0;
    let rewritten = if split {
        Rewritten { at: start, advance: back, placed: true, longer: 0.0 }
    } else {
        Rewritten { at: usize::MAX, advance: 0.0, placed: false, longer: 0.0 }
    };
    let mut settled = settled(&ops, &shown, &drop, &rewritten);
    let new_data = splice(&pieces, &ops, |i| {
        let mut insert = if i == at { std::mem::take(&mut block_ops) } else { Vec::new() };
        insert.extend(settled.remove(&i).unwrap_or_default());
        (insert, !drop.contains(&i))
    });
    let contents = rewritten_contents(doc, &streams, new_data)?;
    if new_font {
        res.set(b"Font".to_vec(), Object::Dict(fonts_res));
    }
    let page_ref = p.obj;
    doc.update_dict(page_ref, |d| {
        d.set(b"Contents".to_vec(), contents);
        if new_font {
            d.set(b"Resources".to_vec(), Object::Dict(res));
        }
    })?;
    Ok(LineEdit { substituted })
}

/// Existing paragraph indexes, excluding streams owned by an added-content item.
pub(crate) fn selectable_blocks(
    doc: &Document,
    page: usize,
    excluded: &std::collections::BTreeSet<kition_pdf_cos::ObjRef>,
) -> Result<Vec<(usize, TextBlock)>, EditError> {
    let p = page_dict(doc, page)?;
    let streams = content_streams(doc, &p.dict);
    let lines = text_lines(doc, page)?;
    Ok(group_blocks(&lines)
        .into_iter()
        .enumerate()
        .filter(|(_, b)| {
            !b.lines
                .iter()
                .filter_map(|i| lines.get(*i))
                .any(|l| streams.get(l.stream).and_then(|(o, _)| o.as_ref()).is_some_and(|r| excluded.contains(&r)))
        })
        .collect())
}

/// Detect vertical CMaps before moving horizontal text. A broken/cyclic embedded CMap is
/// refused rather than guessing which direction TJ advances its text matrix.
fn vertical_encoding(doc: &Document, font: &Dict) -> Result<bool, EditError> {
    if font.name(b"Subtype") != Some(b"Type0") {
        return Ok(false);
    }
    let mut next = font.get(b"Encoding").cloned();
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..8 {
        let Some(o) = next.take() else { return Ok(false) };
        if let Some(r) = o.as_ref()
            && !seen.insert(r)
        {
            return Err(EditError::Invalid("the text encoding is cyclic".into()));
        }
        match &*doc.resolve(&o) {
            Object::Name(n) => return Ok(n.ends_with(b"-V")),
            Object::Stream(stream) => {
                if let Some(mode) = stream.dict.get(b"WMode") {
                    match mode.as_int() {
                        Some(1) => return Ok(true),
                        Some(0) => {}
                        _ => return Err(EditError::Invalid("the text writing mode is invalid".into())),
                    }
                }
                let bytes = stream
                    .decoded_within(8 * 1024 * 1024)
                    .map_err(|_| EditError::Invalid("the text encoding cannot be decoded within its size limit".into()))?;
                let ops = parse(&bytes).ops;
                if let Some(mode) = ops.iter().rev().find(|op| op.is("def") && op.name(0) == Some(b"WMode")) {
                    return match mode.num(1) {
                        Some(0.0) => Ok(false),
                        Some(1.0) => Ok(true),
                        _ => Err(EditError::Invalid("the text writing mode is invalid".into())),
                    };
                }
                next = stream
                    .dict
                    .get(b"UseCMap")
                    .cloned()
                    .or_else(|| ops.iter().rev().find(|op| op.is("usecmap")).and_then(|op| op.operands.first().cloned()));
            }
            _ => return Err(EditError::Invalid("the text encoding is invalid".into())),
        }
    }
    Err(EditError::Invalid("the text encoding is nested too deeply".into()))
}

/// Translate paragraphs together without re-encoding glyphs, changing fonts or reflowing.
/// Numeric TJ offsets and text rise temporarily move each selected show operation, then
/// restore both advances and rise. The PDF reader advances the original glyph bytes itself:
/// no approximate font metrics are used to position following, unselected text (§9.4.4).
pub(crate) fn translate_blocks(doc: &mut Document, page: usize, indexes: &[usize], offset: [f64; 2]) -> Result<(), EditError> {
    if indexes.is_empty() {
        return Ok(());
    }
    let p = page_dict(doc, page)?;
    let streams = streams_for_edit(doc, &p.dict)?;
    let lines = text_lines(doc, page)?;
    let blocks = group_blocks(&lines);
    let mut selected = std::collections::BTreeSet::new();
    for index in indexes {
        let b = blocks.get(*index).ok_or_else(|| EditError::Invalid("a selected paragraph no longer exists".into()))?;
        for line in &b.lines {
            let l = lines.get(*line).ok_or_else(|| EditError::Invalid("a selected text line no longer exists".into()))?;
            selected.extend(l.ops.iter().copied());
        }
    }
    let res = p.dict.get(b"Resources").map(|r| doc.resolve(r)).and_then(|r| r.as_dict().cloned()).unwrap_or_default();
    let fonts = res.get(b"Font").map(|r| doc.resolve(r)).and_then(|r| r.as_dict().cloned()).unwrap_or_default();
    let pieces = Pieces::join(&streams.iter().map(|(_, d)| d.as_slice()).collect::<Vec<_>>());
    let ops = pieces.parse().ops;
    let shown = interpret(doc, &ops, &fonts, &mut HashMap::new(), &mut Carry::new(), None);
    let mut patches = HashMap::new();
    // Keep full precision: a tiny rounded text-space change can be magnified by a CTM,
    // and restoring rise/spacing must not alter following unselected text.
    let n = Object::Real;
    for s in shown.into_iter().filter(|s| selected.contains(&s.op)) {
        if !(0..=3).contains(&s.state.render_mode) {
            return Err(EditError::Invalid("text used as a clipping path cannot be moved in a group".into()));
        }
        let font = fonts
            .get(&s.font)
            .map(|f| doc.resolve(f))
            .and_then(|f| f.as_dict().cloned())
            .ok_or_else(|| EditError::Invalid("a selected paragraph has no font".into()))?;
        if vertical_encoding(doc, &font)? {
            return Err(EditError::Invalid("vertical text cannot be moved in a group".into()));
        }
        let inverse = s.tm.then(&s.state.ctm).invert().ok_or_else(|| EditError::Invalid("a selected paragraph has no area".into()))?;
        let [a, b, c, d, _, _] = inverse.0;
        let (dx, dy) = (a * offset[0] + c * offset[1], b * offset[0] + d * offset[1]);
        let denominator = s.state.size * s.state.scale;
        let shift = if dx == 0.0 {
            0.0
        } else if denominator.abs() > 1e-12 {
            -1000.0 * dx / denominator
        } else {
            return Err(EditError::Invalid("a selected paragraph has no horizontal advance".into()));
        };
        let rise = s.state.rise + dy;
        if ![shift, rise, dx, dy].iter().all(|v| v.is_finite() && v.abs() <= 1e12) {
            return Err(EditError::Invalid("the paragraph move is too large".into()));
        }
        let original = ops.get(s.op).ok_or_else(|| EditError::Invalid("a selected text operation is missing".into()))?;
        let mut replacement = Vec::new();
        let show = if original.is("'") || original.is("\"") {
            if original.is("\"") {
                let spacing = original
                    .operands
                    .get(..2)
                    .filter(|a| a.iter().all(|o| o.as_f64().is_some()))
                    .ok_or_else(|| EditError::Invalid("a text operation has invalid spacing".into()))?;
                for (operator, operand) in ["Tw", "Tc"].into_iter().zip(spacing) {
                    replacement.push(Op::new(operator, vec![operand.clone()]));
                }
            }
            replacement.push(Op::new("T*", vec![]));
            Op::new("Tj", vec![original.operands.last().cloned().ok_or_else(|| EditError::Invalid("a text operation has no string".into()))?])
        } else {
            original.clone()
        };
        if dy != 0.0 {
            replacement.push(Op::new("Ts", vec![n(rise)]));
        }
        if shift != 0.0 {
            replacement.push(Op::new("TJ", vec![Object::Array(vec![n(shift)])]));
        }
        replacement.push(show);
        if shift != 0.0 {
            replacement.push(Op::new("TJ", vec![Object::Array(vec![n(-shift)])]));
        }
        if dy != 0.0 {
            replacement.push(Op::new("Ts", vec![n(s.state.rise)]));
        }
        patches.insert(s.op, replacement);
    }
    if patches.len() != selected.len() {
        return Err(EditError::Invalid("a selected text operation cannot be moved".into()));
    }
    let data = splice(&pieces, &ops, |i| patches.remove(&i).map_or((Vec::new(), true), |v| (v, false)));
    let contents = rewritten_contents(doc, &streams, data)?;
    doc.update_dict(p.obj, |d| d.set(b"Contents".to_vec(), contents))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraph_wrapping_keeps_ideographic_spaces() {
        let wrap = |text: &str, width: f64, advance: fn(&str) -> f64| -> Vec<String> {
            let text: Vec<char> = words_of(text).chars().collect();
            let part = |range: Range<usize>| text[range].iter().collect::<String>();
            wrap_at(&text, width, |range| advance(&part(range))).into_iter().map(part).collect()
        };
        let width = |s: &str| s.chars().count() as f64;
        assert_eq!(wrap("A　　B C", 4.0, width), ["A　　B", "C"]);
        assert_eq!(wrap("A\u{a0}B C", 3.0, width), ["A B", "C"]);
        assert_eq!(wrap("A\u{2028}B C", 3.0, width), ["A B", "C"]);
        assert_eq!(wrap(" \tA  B\r\nC ", 3.0, width), ["A B", "C"]);
    }

    #[test]
    fn fallback_face_moves_on_when_the_best_face_lacks_a_character() {
        static JPAN: &[&str] = &["Jpan"];
        let mincho = KitionFont { family: "Mincho", style: "Regular", scripts: JPAN, bytes: b"" };
        let gothic = KitionFont { family: "Gothic", style: "Regular", scripts: JPAN, bytes: b"" };
        let faces = [&mincho, &gothic];
        // Only the Gothic face has the Cyrillic letter.
        let has = |face: &KitionFont, ch: char| ch.is_ascii() || face.family == "Gothic";
        assert_eq!(fallback_face(&faces, &['a', 'ф'], has).map(|f| f.family), Some("Gothic"));
        // Characters the best face has keep it.
        assert_eq!(fallback_face(&faces, &['a', 'b'], has).map(|f| f.family), Some("Mincho"));
        // No face has them all: the best face stays, and names the missing glyph.
        assert_eq!(fallback_face(&faces, &['a', 'ф'], |_, ch| ch.is_ascii()).map(|f| f.family), Some("Mincho"));
        assert!(fallback_face(&[], &['a'], has).is_none());
    }

    #[test]
    fn what_stands_beside_chinese_comes_from_a_face_that_has_it() {
        static HANS: &[&str] = &["Hans"];
        static JPAN: &[&str] = &["Jpan"];
        let chinese = KitionFont { family: "Chinese", style: "Regular", scripts: HANS, bytes: b"" };
        let mincho = KitionFont { family: "Mincho", style: "Regular", scripts: JPAN, bytes: b"" };
        let gothic = KitionFont { family: "Gothic", style: "Regular", scripts: JPAN, bytes: b"" };
        // The Chinese face has Chinese characters alone; the others have \u{5e74} too, in its Japanese form, and not
        // \u{62a5}; only the Gothic one has the Cyrillic letter.
        let has = |face: &KitionFont, ch: char| match ch {
            '\u{62a5}' => face.family == "Chinese",
            '\u{5e74}' => true,
            '\u{444}' => face.family == "Gothic",
            _ => ch.is_ascii() && face.family != "Chinese",
        };
        let drawn = |faces: &[&KitionFont], text: &str| {
            let drawn = fallback_faces(faces, &text.chars().collect::<Vec<_>>(), has).unwrap();
            (drawn.lead.family, drawn.each.iter().map(|face| face.family).collect::<Vec<_>>())
        };
        let faces = [&chinese, &mincho, &gothic];
        assert_eq!(drawn(&faces, "2\u{62a5}"), ("Chinese", vec!["Mincho", "Chinese"]));
        // A face with the whole text does not take the Chinese characters from the better one.
        assert_eq!(drawn(&faces, "\u{5e74}2"), ("Chinese", vec!["Chinese", "Mincho"]));
        // What stands beside them is drawn by one face where one has it all.
        assert_eq!(drawn(&faces, "\u{62a5}2\u{444}"), ("Chinese", vec!["Chinese", "Gothic", "Gothic"]));
        // Text without any is as before: the best face that has it all.
        assert_eq!(drawn(&faces, "ab"), ("Mincho", vec!["Mincho", "Mincho"]));
        assert_eq!(drawn(&faces, "a\u{444}"), ("Gothic", vec!["Gothic", "Gothic"]));
        // No face has them all: each comes from one that has it, and what none has stays with the best.
        assert_eq!(drawn(&[&mincho, &chinese], "\u{62a5}\u{5e74}\u{444}"), ("Chinese", vec!["Chinese", "Chinese", "Mincho"]));
        assert!(fallback_faces(&[], &['a'], has).is_none());
    }
}
