//! Comment tools: the `KitCommon` thread commands (list, add, reply, edit, resolve, move, delete, goto,
//! next, previous) and this kit's own (review state, checkmark, lock) (docs/architecture.md, Agent control).
//!
//! A thread is a native PDF annotation and its replies (`/IRT`); its id is the annotation's `/NM`, or
//! for one without, the id the object model gives it.
//!
//! Geometry follows the automation convention: points from the top-left of the displayed page,
//! y down. It is converted to PDF user space (crop box, `/Rotate`) here.

use kition_pdf_engine::kdm_model::kition_kit::comments::{Caller, Role, is_own};
use kition_pdf_engine::kdm_model::kition_kit::kdm::OriginKind;
use kition_pdf_engine::{
    CommentMention, DeviceColor, Edit, LineEnding, Markup, NOTE_SIZE, NewAnnotation, NoteIcon, ReviewState, Rgb, Shape, StampGroup, StampKind, Style,
    SummarySort, mention_problem, moved_mentions,
};
use kition_pdf_render::{Annotation, PageInfo};
use serde_json::{Value, json};

use crate::{Args, Automation, Content, DEFAULT_DPI, MAX_DPI, Result, ToolError, encode_png, failed};

/// The author's identity a comment-writing tool writes beside their name: `author`, when `name`
/// (the display name) is given too and differs from it; else none (CM-C5).
pub(crate) fn author_identity(a: &Args) -> Option<String> {
    let name = a.opt_str("name").ok().flatten()?;
    let author = a.opt_str("author").ok().flatten()?;
    (!author.is_empty() && author != name).then(|| author.to_owned())
}

/// What the person a session serves may do with comments, by the host's permission (KitCommon
/// CM-C12): `edit` writes, replies, resolves, changes only their own comments' text, and deletes or
/// moves any comment; `comment` the same but deletes and moves only their own (a thread only when
/// every comment in it is theirs); `view` changes no comment. A PDF's comment commands are its own,
/// so this kit applies the rule itself ([`Automation::comment_rights`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommentRole {
    #[default]
    Edit,
    Comment,
    View,
}

/// The comment commands that change a comment.
const COMMENT_WRITES: &[&str] = &[
    "comment.add",
    "comment.reply",
    "comment.edit",
    "comment.delete",
    "comment.move",
    "comment.resolve",
    "comment.setReviewState",
    "comment.mark",
    "comment.lock",
];

/// The other commands that write an annotation with its author.
const AUTHORED: &[&str] = &["measure.distance", "measure.perimeter", "measure.area", "redaction.mark", "fillSign.add", "stamp_custom"];

/// The commands of [`COMMENT_WRITES`] and [`AUTHORED`] whose `name` is written as the author's. The `name` of the others
/// says who asks, or what a stamp is called.
const NAMES_AUTHOR: &[&str] = &[
    "comment.add",
    "comment.reply",
    "comment.resolve",
    "comment.setReviewState",
    "comment.mark",
    "measure.distance",
    "measure.perimeter",
    "measure.area",
    "redaction.mark",
    "fillSign.add",
];

/// Compose edits to a posted draft and the text received while it was open. Both diffs
/// address the same original Unicode scalars. At a shared gap the accepted text comes first.
fn post_body(base: &str, current: &str, draft: &str) -> String {
    use kition_pdf_engine::kdm_model::kition_kit::session::diff_text;

    if current == base {
        return draft.to_owned();
    }
    let remote = diff_text(base, current);
    let local = diff_text(base, draft);
    let mut changes = remote.iter().chain(&local).collect::<Vec<_>>();
    changes.sort_by_key(|change| change.index);
    let mut changes = changes.into_iter().peekable();
    let mut result = String::new();
    let mut deleted_until = 0;
    for (index, character) in base.chars().map(Some).chain([None]).enumerate() {
        while let Some(change) = changes.next_if(|change| change.index == index) {
            result.push_str(&change.insert);
            deleted_until = deleted_until.max(index + change.delete);
        }
        if index >= deleted_until
            && let Some(character) = character
        {
            result.push(character);
        }
    }
    result
}

/// The people a comment's text mentions, as `comment.add`, `comment.reply` and `comment.edit`
/// take them: `mentions: [{person, name, start, length}]` (the shared `kdm.CommentMentions`,
/// `start` and `length` in UTF-16 units of the text). `None` when the command gives none; refused
/// unless it is such a list, and, when `body` is given, unless each mention covers "@" + its name
/// there and none covers another.
fn mentions_param(a: &Args, body: Option<&str>) -> Result<Option<Vec<CommentMention>>> {
    const MEMBERS: [&str; 4] = ["person", "name", "start", "length"];
    let value = match a.get("mentions") {
        None | Some(Value::Null) => return Ok(None),
        Some(value) => value,
    };
    let how = "a list of {person, name, start, length}: the person's id and name (strings), and where the text says \"@\" + the name (whole numbers of UTF-16 units)";
    let list = value.as_array().ok_or_else(|| ToolError::InvalidArgs(format!("`mentions` is {value}: {how}")))?;
    let mut mentions = Vec::with_capacity(list.len());
    for (i, item) in list.iter().enumerate() {
        let wrong = || ToolError::InvalidArgs(format!("`mentions[{i}]` is {item}: {how}"));
        let members = item.as_object().ok_or_else(wrong)?;
        if members.keys().any(|key| !MEMBERS.contains(&key.as_str())) {
            return Err(wrong());
        }
        mentions.push(serde_json::from_value::<CommentMention>(item.clone()).map_err(|_| wrong())?);
    }
    if let Some(problem) = body.and_then(|body| mention_problem(body, &mentions)) {
        return Err(ToolError::InvalidArgs(format!("`mentions`: {problem}")));
    }
    Ok(Some(mentions))
}

/// How a colour parameter is written, for the refusals.
const HOW_COLOUR: &str = "write a colour as {\"rgb\": \"#RRGGBB\"}, {\"gray\": g} or {\"cmyk\": [c, m, y, k]} (each from 0 to 1)";

/// A colour parameter: the shared colour type, as comment.list, link.list and the object model read
/// a colour. A PDF holds DeviceGray, DeviceRGB and DeviceCMYK colours, so `{"gray": g}`,
/// `{"rgb": "#RRGGBB"}` and `{"cmyk": [c, m, y, k]}` are written in the colour space they are given
/// and read back unchanged. The other bases of the shared type (a theme, preset, Lab or spot
/// colour, an index, `rgbFloat`, `auto`, `byLayer`, `byBlock`), an `alpha` (the opacity is its own
/// parameter) and transforms have no place in a PDF colour and are refused, as is anything that is
/// not a colour (a bare `"#RRGGBB"`, a colour name), each with how to write the colour.
pub(crate) fn colour_value(key: &str, value: &Value) -> Result<DeviceColor> {
    use kition_pdf_engine::kdm_model::kition_kit::kdm::color::{Color, ColorBase};
    let colour: Color =
        serde_json::from_value(value.clone()).map_err(|e| ToolError::InvalidArgs(format!("{key}: got {value}; {HOW_COLOUR} ({e})")))?;
    if colour.alpha.is_some() || !colour.mods.is_empty() {
        return Err(ToolError::InvalidArgs(format!(
            "{key}: got {value}; a PDF colour has no alpha or transforms (give the opacity as its own parameter where there is one); {HOW_COLOUR}"
        )));
    }
    let in_range = |v: &[f64]| v.iter().all(|x| (0.0..=1.0).contains(x));
    match colour.base {
        ColorBase::Rgb(rgb) => Ok(DeviceColor::Rgb([rgb.0, rgb.1, rgb.2].map(|v| f64::from(v) / 255.0))),
        ColorBase::Gray(g) if in_range(&[g]) => Ok(DeviceColor::Gray(g)),
        ColorBase::Cmyk(c) if in_range(&c) => Ok(DeviceColor::Cmyk(c)),
        ColorBase::Gray(_) | ColorBase::Cmyk(_) => Err(ToolError::InvalidArgs(format!("{key}: got {value}; {HOW_COLOUR}"))),
        _ => Err(ToolError::InvalidArgs(format!("{key}: got {value}; a PDF writes a colour as DeviceGray, DeviceRGB or DeviceCMYK: {HOW_COLOUR}"))),
    }
}

/// A colour as the commands read it: the shared colour type, in the colour space the file writes
/// it in (the object model's form).
pub(crate) fn colour_json(colour: DeviceColor) -> Option<Value> {
    kition_pdf_engine::kdm_model::projection::colour(&colour.components())
}

/// A colour parameter whose content this kit writes in RGB only (`content`/`text` styles, form
/// appearances, headers, footers, watermarks and backgrounds): `{"rgb": "#RRGGBB"}`; a grey or
/// CMYK colour is refused with how to write it.
pub(crate) fn rgb_value(key: &str, value: &Value) -> Result<Rgb> {
    match colour_value(key, value)? {
        DeviceColor::Rgb(rgb) => Ok(rgb),
        _ => Err(ToolError::InvalidArgs(format!("{key}: got {value}; this parameter writes an RGB colour: write it as {{\"rgb\": \"#RRGGBB\"}}"))),
    }
}

const ENDING_NAMES: &str = "none, square, circle, diamond, openArrow, closedArrow, butt, reverseOpenArrow, reverseClosedArrow, slash";

/// A line ending's word in the commands (the file's own name, `ROpenArrow`, is written only by the
/// annotation code).
pub(crate) fn ending_word(ending: LineEnding) -> &'static str {
    match ending {
        LineEnding::None => "none",
        LineEnding::Square => "square",
        LineEnding::Circle => "circle",
        LineEnding::Diamond => "diamond",
        LineEnding::OpenArrow => "openArrow",
        LineEnding::ClosedArrow => "closedArrow",
        LineEnding::Butt => "butt",
        LineEnding::ROpenArrow => "reverseOpenArrow",
        LineEnding::RClosedArrow => "reverseClosedArrow",
        LineEnding::Slash => "slash",
    }
}

/// The word a command gives for a PDF name: its first letter in lower case (`NewParagraph` ->
/// `newParagraph`, `PushPin` -> `pushPin`).
pub(crate) fn lower_first(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map(|first| first.to_ascii_lowercase().to_string() + chars.as_str()).unwrap_or_default()
}

/// A stamp's word in the commands: its label in lower camel case (`For Public Release` ->
/// `forPublicRelease`).
pub(crate) fn stamp_word(label: &str) -> String {
    let mut out = String::new();
    for (i, part) in label.split([' ', '-']).filter(|p| !p.is_empty()).enumerate() {
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            if i == 0 {
                out.push(first.to_ascii_lowercase());
                out.extend(chars.map(|c| c.to_ascii_lowercase()));
            } else {
                out.push(first.to_ascii_uppercase());
                out.extend(chars.map(|c| c.to_ascii_lowercase()));
            }
        }
    }
    out
}

fn line_endings(a: &Args) -> Result<Option<Vec<LineEnding>>> {
    let Some(v) = a.get("endings") else { return Ok(None) };
    let arr = v.as_array().ok_or_else(|| ToolError::InvalidArgs("endings must be an array of line-ending names".into()))?;
    if arr.is_empty() || arr.len() > 2 {
        return Err(ToolError::InvalidArgs("endings takes one name for a callout, or two for a line or polyline".into()));
    }
    arr.iter()
        .map(|item| {
            let name = item.as_str().ok_or_else(|| ToolError::InvalidArgs("endings must be line-ending names".into()))?;
            LineEnding::ALL
                .into_iter()
                .find(|ending| ending_word(*ending) == name)
                .ok_or_else(|| ToolError::InvalidArgs(format!("endings: unknown line ending {name:?}; use one of {ENDING_NAMES}")))
        })
        .collect::<Result<Vec<_>>>()
        .map(Some)
}

/// `[start, end]` for a line, arrow or polyline. An arrow with no `endings` stays `[None, OpenArrow]`.
fn ending_pair(kind: &str, endings: Option<&[LineEnding]>) -> Result<[LineEnding; 2]> {
    match endings {
        None if kind == "arrow" => Ok([LineEnding::None, LineEnding::OpenArrow]),
        None => Ok([LineEnding::None, LineEnding::None]),
        Some(v) if v.len() == 2 => Ok([v.first().copied().unwrap_or(LineEnding::None), v.get(1).copied().unwrap_or(LineEnding::None)]),
        Some(_) => Err(ToolError::InvalidArgs("a line or polyline needs two endings, the start and the end".into())),
    }
}

fn to_user(p: &PageInfo, x: f64, y: f64) -> [f64; 2] {
    let [ux, uy] = p.view_to_user(x as f32, y as f32);
    [ux as f64, uy as f64]
}

fn rect_to_user(p: &PageInfo, r: [f64; 4]) -> [f64; 4] {
    let (a, b) = (to_user(p, r[0], r[1]), to_user(p, r[2], r[3]));
    [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]
}

/// The engine's `at` for a note or attachment icon whose top-left corner *as displayed* is the
/// view point (x, y): the top-left (`[x0, y1]`) of the icon's square in user space. Converting
/// the point alone is only right on unrotated pages — under `/Rotate` that corner of the
/// displayed square is another corner of the user-space one, and the icon lands one icon-width
/// away from where it was asked for.
fn icon_anchor(p: &PageInfo, x: f64, y: f64) -> [f64; 2] {
    let r = rect_to_user(p, [x, y, x + NOTE_SIZE, y + NOTE_SIZE]);
    [r[0], r[3]]
}

/// A user-space rectangle as the displayed-page rectangle every tool reports and accepts:
/// origin at the top-left after `/Rotate`, rounded to 1/100 pt.
pub(crate) fn rect_to_view(p: &PageInfo, r: [f32; 4]) -> [f32; 4] {
    let (a, b) = (p.user_to_view(r[0], r[1]), p.user_to_view(r[2], r[3]));
    let round = |v: f32| (v * 100.0).round() / 100.0;
    [round(a[0].min(b[0])), round(a[1].min(b[1])), round(a[0].max(b[0])), round(a[1].max(b[1]))]
}

impl Args<'_> {
    pub(crate) fn nums<const N: usize>(&self, key: &str) -> Result<Option<[f64; N]>> {
        let Some(v) = self.get(key) else { return Ok(None) };
        let wrong = || Self::wrong(key, &format!("an array of {N} numbers"));
        let arr = v.as_array().ok_or_else(wrong)?;
        let nums: Vec<f64> = arr.iter().map(|x| x.as_f64().filter(|f| f.is_finite())).collect::<Option<_>>().ok_or_else(wrong)?;
        <[f64; N]>::try_from(nums).map(Some).map_err(|_| wrong())
    }

    /// Four sides, the named object `{left, top, right, bottom}` (each a number, all four given),
    /// as `[left, top, right, bottom]`.
    pub(crate) fn sides(&self, key: &str) -> Result<Option<[f64; 4]>> {
        let Some(v) = self.get(key) else { return Ok(None) };
        let wrong = || Self::wrong(key, "the four sides {\"left\", \"top\", \"right\", \"bottom\"}, each a number");
        let object = v.as_object().ok_or_else(wrong)?;
        if object.len() != 4 {
            return Err(wrong());
        }
        let side = |name: &str| object.get(name).and_then(Value::as_f64).filter(|f| f.is_finite()).ok_or_else(wrong);
        Ok(Some([side("left")?, side("top")?, side("right")?, side("bottom")?]))
    }

    /// A rectangle parameter `{x, y, width, height}` (points from the top-left of the displayed
    /// page) as `[x0, y0, x1, y1]`.
    pub(crate) fn frame(&self, key: &str) -> Result<Option<[f64; 4]>> {
        let Some(v) = self.get(key) else { return Ok(None) };
        let wrong = || {
            ToolError::InvalidArgs(format!(
                "{key} must be {{\"x\": …, \"y\": …, \"width\": …, \"height\": …}} in points from the top-left of the displayed page; got {v}"
            ))
        };
        let obj = v.as_object().ok_or_else(wrong)?;
        if obj.keys().any(|k| !matches!(k.as_str(), "x" | "y" | "width" | "height")) {
            return Err(wrong());
        }
        let n = |k: &str| obj.get(k).and_then(Value::as_f64).filter(|f| f.is_finite()).ok_or_else(wrong);
        let (x, y, width, height) = (n("x")?, n("y")?, n("width")?, n("height")?);
        Ok(Some([x, y, x + width, y + height]))
    }

    pub(crate) fn need_frame(&self, key: &str, why: &str) -> Result<[f64; 4]> {
        self.frame(key)?.ok_or_else(|| ToolError::InvalidArgs(format!("{why} needs `{key}`")))
    }

    fn need<const N: usize>(&self, key: &str, why: &str) -> Result<[f64; N]> {
        self.nums(key)?.ok_or_else(|| ToolError::InvalidArgs(format!("{why} needs `{key}`")))
    }

    /// A colour parameter ([`colour_value`]).
    pub(crate) fn color(&self, key: &str) -> Result<Option<DeviceColor>> {
        self.get(key).map(|value| colour_value(key, value)).transpose()
    }

    /// A colour parameter written in RGB only ([`rgb_value`]).
    pub(crate) fn rgb_color(&self, key: &str) -> Result<Option<Rgb>> {
        self.get(key).map(|value| rgb_value(key, value)).transpose()
    }
}

impl Automation {
    /// One of the read-only layers the GUI uses to drag/resize an embedded image signature.
    pub(crate) fn comment_image_preview(&self, a: &Args) -> Result<Vec<Content>> {
        let (page, index) = self.comment_target(a)?;
        let dpi = a.opt_num("dpi")?.unwrap_or(DEFAULT_DPI);
        if !(1.0..=MAX_DPI).contains(&dpi) {
            return Err(ToolError::InvalidArgs(format!("dpi must be between 1 and {MAX_DPI}")));
        }
        let doc = self.doc(a)?;
        let preview = doc.image_signature_preview(page, index).map_err(failed)?.ok_or_else(|| failed("choose an image signature or initials"))?;
        let annotation = doc.info.annotations.iter().find(|c| c.page == page && c.index == index).ok_or_else(|| failed("no such comment"))?;
        let info = doc.info.pages.get(page).ok_or_else(|| failed("no such page"))?;
        let [w, h] = preview.image.size();
        let layer = a.opt_str("layer")?.unwrap_or("background");
        let image = match layer {
            "image" => Content::Png { data: preview.image.bytes().as_ref().clone(), width: w as u32, height: h as u32 },
            "background" => {
                let out = preview.render_background((dpi / 72.0) as f32).map_err(failed)?;
                Content::Png { data: encode_png(out.width, out.height, &out.rgba)?, width: out.width, height: out.height }
            }
            _ => return Err(ToolError::InvalidArgs("layer must be background or image".into())),
        };
        Ok(vec![
            Content::Json(
                json!({ "page": page + 1, "index": index + 1, "frame": crate::xywh_f32(rect_to_view(info, annotation.rect)), "rotation": info.rotation,
                "imageRotation": (i64::from(info.rotation) - preview.turn).rem_euclid(360),
                "layer": layer, "opacity": preview.opacity, "dpi": dpi }),
            ),
            image,
        ])
    }

    /// Comments of a document (every annotation but pop-ups).
    fn comments(&self, a: &Args) -> Result<Vec<Annotation>> {
        let doc = self.doc(a)?;
        Ok(doc.info.annotations.iter().filter(|x| x.subtype != "Popup").cloned().collect())
    }

    /// The (0-based page, index) of the comment with this id: the id `comment.list` gives, its
    /// `/NM`, or for one without, the id the object model gives it (`kition_pdf_engine::projection`).
    fn comment_by_id(&self, a: &Args, id: &str) -> Result<(usize, usize)> {
        let objects = self.doc(a)?.projection().unwrap_or_default();
        if let Some((page, _, comment)) = objects.comment(id) {
            return Ok((page, comment.index.saturating_sub(1)));
        }
        let all = self.comments(a)?;
        let c = all.iter().find(|c| c.name.as_deref() == Some(id)).ok_or_else(|| failed(format!("no comment with id {id:?} (see comment.list)")))?;
        Ok((c.page, c.index))
    }

    /// The (0-based page, index) of the thread a comment tool call names by `id`: the id
    /// `comment.list` gives a thread (`thread:<its annotation's id>`). A reply names no thread.
    fn comment_target(&self, a: &Args) -> Result<(usize, usize)> {
        self.thread_by_id(a, a.str("id")?)
    }

    /// The annotation id of the thread a call's `id` names: the id `comment.list` gives a thread
    /// (`thread:<its annotation's id>`); any other form is refused.
    fn thread_param(id: &str) -> Result<&str> {
        id.strip_prefix(kition_pdf_engine::projection::THREAD_PREFIX).filter(|bare| !bare.is_empty()).ok_or_else(|| {
            ToolError::InvalidArgs(format!(
                "`id`: {id:?} is no thread's id; a thread is named `thread:…`, as comment.list gives it (a comment's `comment:…` goes in `comment`)"
            ))
        })
    }

    /// The annotation id of the thread a call's `id` names ([`Self::thread_param`]), if it gives one.
    fn thread_named<'a>(a: &'a Args) -> Option<&'a str> {
        a.opt_str("id").ok().flatten().and_then(|id| id.strip_prefix(kition_pdf_engine::projection::THREAD_PREFIX))
    }

    /// The (0-based page, index) of the thread with this id (`thread:…`, [`Self::thread_param`];
    /// its annotation as [`Self::comment_by_id`] finds it): an annotation that replies to none.
    fn thread_by_id(&self, a: &Args, id: &str) -> Result<(usize, usize)> {
        let (page, index) = self.comment_by_id(a, Self::thread_param(id)?)?;
        let reply = self.comments(a)?.iter().any(|c| c.page == page && c.index == index && c.in_reply_to.is_some());
        if reply {
            return Err(failed(format!(
                "{id:?} is a reply, not a thread: `id` names a thread as comment.list gives it, `comment` one of its comments"
            )));
        }
        Ok((page, index))
    }

    /// The annotation id of the comment a call's `comment` names: the id `comment.list` gives a
    /// comment (`comment:<its annotation's id>`); `None` without one.
    fn comment_param<'a>(a: &'a Args) -> Result<Option<&'a str>> {
        let Some(comment) = a.opt_str("comment")? else { return Ok(None) };
        comment.strip_prefix(kition_pdf_engine::projection::COMMENT_PREFIX).map(Some).ok_or_else(|| {
            ToolError::InvalidArgs(format!("`comment`: {comment:?} is no comment's id; a comment is named `comment:…`, as comment.list gives it"))
        })
    }

    /// The (0-based page, index) of the comment `comment` names in the thread `id` names: the
    /// thread's own annotation when `comment` is absent (or is the thread's first comment), else a
    /// reply under it at any depth.
    fn comment_in_thread(&self, a: &Args) -> Result<(usize, usize)> {
        let thread = self.comment_target(a)?;
        let Some(comment) = Self::comment_param(a)?.filter(|c| Some(*c) != Self::thread_named(a)) else { return Ok(thread) };
        let target = self.comment_by_id(a, comment)?;
        if self.doc(a)?.with_replies(thread.0, thread.1).contains(&target) {
            return Ok(target);
        }
        Err(failed(format!("comment {comment:?} is not a reply in thread {:?} (see comment.list)", a.opt_str("id")?.unwrap_or_default())))
    }

    /// Every thread of the document in document order, as `comment.list` answers them: the
    /// object model's `CommentThread` and `Comment` objects (`kition_pdf_engine::projection`,
    /// `ThreadView`), and this kit's own members of the thread's annotation (`page`, `index`,
    /// `kind`, `frame` and the text marks' `areas` in view space, `color`, `fill`, `reviewState`, `marked`, `locked`).
    fn threads(&mut self, a: &Args) -> Result<Vec<Value>> {
        let mut threads = self.thread_entries(a)?;
        self.quote_marked_text(a, &mut threads)?;
        Ok(threads)
    }

    /// The text a text markup thread marks (a highlight, an underline, a strikeout, a squiggly
    /// line), read from the page under its quads when the list is made, as its anchor's `quote`
    /// (the shared `kdm.CommentAnchor`): the file keeps only the quads. Whitespace runs are one
    /// space; at most [`QUOTE_CHARS`] characters, with "…" when there is more.
    fn quote_marked_text(&mut self, a: &Args, threads: &mut [Value]) -> Result<()> {
        let doc = self.doc(a)?;
        let id = doc.id;
        let marked: Vec<(usize, usize, Vec<[f32; 4]>)> = {
            let all = self.comments(a)?;
            threads
                .iter()
                .enumerate()
                .filter_map(|(at, thread)| {
                    let page = thread["page"].as_u64()?.checked_sub(1)? as usize;
                    let index = thread["index"].as_u64()?.checked_sub(1)? as usize;
                    let c = all.iter().find(|c| c.page == page && c.index == index)?;
                    if !matches!(c.subtype.as_str(), "Highlight" | "Underline" | "StrikeOut" | "Squiggly") || c.quads.is_empty() {
                        return None;
                    }
                    let info = doc.info.pages.get(page)?;
                    let rects = c
                        .quads
                        .iter()
                        .map(|&[ax, ay, bx, by, cx, cy, dx, dy]| {
                            rect_to_view(
                                info,
                                [ax.min(bx).min(cx).min(dx), ay.min(by).min(cy).min(dy), ax.max(bx).max(cx).max(dx), ay.max(by).max(cy).max(dy)],
                            )
                        })
                        .collect();
                    Some((at, page, rects))
                })
                .collect()
        };
        for (at, page, rects) in marked {
            // A page whose text cannot be read gives no quote; the thread is listed all the same.
            let Ok(mut texts) = self.page_texts(id, &[page]) else { continue };
            let Some(text) = texts.pop() else { continue };
            let quote = marked_text(&text, &rects);
            if !quote.is_empty()
                && let Some(anchor) = threads.get_mut(at).and_then(|thread| thread.get_mut("anchor")).and_then(Value::as_object_mut)
            {
                anchor.insert("quote".into(), json!(quote));
            }
        }
        Ok(())
    }

    fn thread_entries(&self, a: &Args) -> Result<Vec<Value>> {
        let doc = self.doc(a)?;
        let all = self.comments(a)?;
        let objects = doc.projection().unwrap_or_default();
        Ok(objects
            .threads
            .iter()
            .map(|thread| {
                let annotation = objects.pages.get(thread.page).and_then(|page| page.comments.iter().find(|c| c.index == thread.index));
                let field = |key: &str| annotation.and_then(|c| c.fields.get(key)).cloned();
                // The annotation as the renderer reads it: the colour it draws with (a text box's
                // text colour), its text marks, and whether the view hides it.
                let drawn = all.iter().find(|c| c.page == thread.page && c.index + 1 == thread.index);
                let mut entry = thread.tool_json();
                // The editor names a page by its number (an agent reads its id).
                entry["anchor"]["page"] = json!((thread.page + 1).to_string());
                entry["page"] = json!(thread.page + 1);
                entry["index"] = json!(thread.index);
                // The editor's word for the kind (`textbox`), which its comment.add takes; the
                // object model reads the vocabulary's (`textBox`), as an agent's calls take it.
                if let Some(kind) =
                    field("kind").and_then(|kind| kind.as_str().map(|kind| kition_pdf_engine::projection::engine_kind(kind).to_owned()))
                {
                    entry["kind"] = json!(kind);
                }
                entry["frame"] = crate::xywh_f32(thread.rect);
                // The colours comment.edit's `color` and `fill` set, in the colour space the file
                // writes them in (`{"rgb": "#RRGGBB"}`, `{"gray": g}`, `{"cmyk": [c, m, y, k]}`): a
                // text box's text colour, else the annotation's own; the interior of a rectangle,
                // oval or polygon.
                let props = doc.comment_props(thread.page, thread.index.saturating_sub(1));
                if let Some(colour) = props.as_ref().and_then(|p| p.color).and_then(colour_json) {
                    entry["color"] = colour;
                }
                if let Some(fill) = props.as_ref().filter(|p| p.fillable).and_then(|p| p.fill).and_then(colour_json) {
                    entry["fill"] = fill;
                }
                if let Some(state) = thread.review_state.as_deref().and_then(ReviewState::from_name) {
                    entry["reviewState"] = json!(state.name().to_ascii_lowercase());
                }
                entry["marked"] = json!(thread.marked);
                entry["locked"] = field("locked").unwrap_or(Value::Bool(false));
                if let Some(c) = drawn
                    && !doc.comments_hidden()
                    && !c.hidden_in_view
                    && matches!(c.subtype.as_str(), "Highlight" | "Underline" | "StrikeOut" | "Squiggly")
                {
                    let geometry = objects.pages.get(thread.page).map(|page| page.geometry).unwrap_or_default();
                    let rects: Vec<_> = c
                        .quads
                        .iter()
                        .map(|&[ax, ay, bx, by, cx, cy, dx, dy]| {
                            geometry.view_rect([
                                ax.min(bx).min(cx).min(dx),
                                ay.min(by).min(cy).min(dy),
                                ax.max(bx).max(cx).max(dx),
                                ay.max(by).max(cy).max(dy),
                            ])
                        })
                        .collect();
                    entry["areas"] = json!(rects.into_iter().map(crate::xywh_f32).collect::<Vec<_>>());
                }
                entry
            })
            .collect())
    }

    pub(crate) fn comment_list(&mut self, a: &Args) -> Result<Value> {
        let only = a.opt_int("page")?.map(|p| p.max(1) as u64);
        let resolved = a.opt_bool("resolved")?;
        let author = a.opt_str("author")?;
        let threads: Vec<Value> = self
            .threads(a)?
            .into_iter()
            .filter(|t| only.is_none_or(|p| t["page"].as_u64() == Some(p)))
            .filter(|t| resolved.is_none_or(|r| t["resolved"].as_bool() == Some(r)))
            .filter(|t| author.is_none_or(|who| t["comments"].as_array().into_iter().flatten().any(|c| c["author"].as_str() == Some(who))))
            .collect();
        Ok(json!({ "count": threads.len(), "threads": threads }))
    }

    /// `comment.goto`, `comment.next` and `comment.previous`: the thread to show (`step` 0, 1 or -1
    /// from the one `id` names, round the document's threads).
    pub(crate) fn comment_go(&mut self, a: &Args, step: i64) -> Result<Value> {
        let threads = self.threads(a)?;
        let id = a.opt_str("id")?;
        let at = match id {
            Some(id) => {
                let (page, index) = self.thread_by_id(a, id)?;
                Some(
                    threads
                        .iter()
                        .position(|t| t["page"].as_u64() == Some(page as u64 + 1) && t["index"].as_u64() == Some(index as u64 + 1))
                        .ok_or_else(|| failed(format!("{id:?} is not a thread (see comment.list)")))?,
                )
            }
            None if step == 0 => return Err(ToolError::InvalidArgs("comment.goto needs the thread's id".into())),
            None => None,
        };
        if threads.is_empty() {
            return Err(failed("the document has no comments"));
        }
        let n = threads.len() as i64;
        let to = match at {
            Some(at) => (at as i64 + step).rem_euclid(n),
            None if step > 0 => 0,
            None => n - 1,
        };
        Ok(json!({ "thread": threads[to as usize] }))
    }

    pub(crate) fn comment_add(&mut self, a: &Args) -> Result<Value> {
        let anchor = Anchor::read(a)?;
        let page = match (anchor.page, a.opt_int("page")?) {
            (Some(p), Some(q)) if p != q => return Err(ToolError::InvalidArgs(format!("page {q} and anchor.page {p} differ"))),
            (Some(p), _) | (None, Some(p)) => p,
            (None, None) => return Err(ToolError::InvalidArgs("pass anchor (its page and point), or page".into())),
        };
        let n = self.doc(a)?.info.pages.len();
        if page < 1 || page as usize > n {
            return Err(ToolError::InvalidArgs(format!("page {page} is out of range: the document has {n} pages")));
        }
        let page = page as usize - 1;
        let info = self.doc(a)?.info.pages[page].clone();
        let kind = a.opt_str("kind")?.unwrap_or("note");
        // A note, stamp, caret or attachment is placed at `at`, or at the anchor's point.
        let at = |why: &str| -> Result<[f64; 2]> {
            match (a.nums::<2>("at")?, anchor.point) {
                (Some(at), _) | (None, Some(at)) => Ok(at),
                (None, None) => Err(ToolError::InvalidArgs(format!("{why} needs `at` or anchor.point"))),
            }
        };
        let endings = line_endings(a)?;
        if endings.is_some() && !matches!(kind, "line" | "arrow" | "polyline" | "callout") {
            return Err(ToolError::InvalidArgs("endings apply to a line, arrow, polyline or callout".into()));
        }
        let markup = match kind {
            "highlight" => Some(Markup::Highlight),
            "underline" => Some(Markup::Underline),
            "strikeout" | "replace" => Some(Markup::StrikeOut),
            "squiggly" => Some(Markup::Squiggly),
            _ => None,
        };
        let shape = if let Some(markup) = markup {
            let quads = match (a.opt_str("find")?, a.get("quads")) {
                (Some(needle), _) => {
                    let id = self.doc(a)?.id;
                    let text = self.page_texts(id, &[page])?.remove(0);
                    let mut hits = text.find(needle);
                    if hits.is_empty() {
                        return Err(failed(format!("{needle:?} was not found on page {}", page + 1)));
                    }
                    if !a.opt_bool("all")?.unwrap_or(false) {
                        hits.truncate(1);
                    }
                    hits.into_iter().flat_map(|r| text.line_rects(r)).map(|r| info.view_rect_to_quad(r)).collect()
                }
                (None, Some(q)) => {
                    let wrong = || ToolError::InvalidArgs("quads must be arrays of 8 numbers".into());
                    let quads = q.as_array().ok_or_else(wrong)?;
                    quads
                        .iter()
                        .map(|q| {
                            let v: Vec<f64> = q.as_array().ok_or_else(wrong)?.iter().map(|x| x.as_f64()).collect::<Option<_>>().ok_or_else(wrong)?;
                            let v: [f64; 8] = v.try_into().map_err(|_| wrong())?;
                            let mut out = [0.0; 8];
                            for i in 0..4 {
                                let [x, y] = to_user(&info, v[2 * i], v[2 * i + 1]);
                                (out[2 * i], out[2 * i + 1]) = (x, y);
                            }
                            Ok(out)
                        })
                        .collect::<Result<Vec<_>>>()?
                }
                (None, None) => return Err(ToolError::InvalidArgs(format!("{kind} needs `find` (text to mark) or `quads`"))),
            };
            Shape::TextMarkup { kind: markup, quads }
        } else {
            match kind {
                "note" => {
                    let [x, y] = at("a note")?;
                    let icon = match a.opt_str("icon")? {
                        Some(n) => [
                            NoteIcon::Comment,
                            NoteIcon::Note,
                            NoteIcon::Help,
                            NoteIcon::Insert,
                            NoteIcon::Key,
                            NoteIcon::NewParagraph,
                            NoteIcon::Paragraph,
                        ]
                        .into_iter()
                        .find(|icon| lower_first(icon.name()) == n)
                        .ok_or_else(|| {
                            ToolError::InvalidArgs(format!(
                                "icon: unknown note icon {n:?}; use one of comment, note, help, insert, key, newParagraph, paragraph"
                            ))
                        })?,
                        None => NoteIcon::Comment,
                    };
                    Shape::Note { at: icon_anchor(&info, x, y), icon }
                }
                "stamp" => {
                    let want = a.opt_str("stamp")?.unwrap_or("approved");
                    let dynamic = a.opt_bool("dynamic")?.unwrap_or(false);
                    let stamp = StampKind::ALL
                        .into_iter()
                        .find(|k| stamp_word(k.label()) == want && ((k.group() == StampGroup::Dynamic) == dynamic))
                        .ok_or_else(|| {
                            let words: Vec<String> = StampKind::ALL
                                .into_iter()
                                .filter(|k| (k.group() == StampGroup::Dynamic) == dynamic)
                                .map(|k| stamp_word(k.label()))
                                .collect();
                            ToolError::InvalidArgs(format!("stamp: unknown stamp {want:?}; use one of {}", words.join(", ")))
                        })?;
                    let (w, h) = stamp.size();
                    let [x, y] = at("a stamp (its centre)")?;
                    let rect = rect_to_user(&info, [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0]);
                    let author = self.author_of(a)?;
                    let by = dynamic.then(|| self.session.stamp_by_line(&author));
                    Shape::Stamp { rect, stamp, by }
                }
                "rectangle" => Shape::Rectangle { rect: rect_to_user(&info, a.need_frame("frame", "a rectangle")?) },
                "oval" => Shape::Oval { rect: rect_to_user(&info, a.need_frame("frame", "an oval")?) },
                "textbox" => {
                    let font_size = a.opt_num("fontSize")?.unwrap_or(12.0);
                    Shape::TextBox { rect: rect_to_user(&info, a.need_frame("frame", "a text box")?), font_size }
                }
                "line" | "arrow" => {
                    let (f, t) = (a.need::<2>("from", "a line")?, a.need::<2>("to", "a line")?);
                    let [start, end] = ending_pair(kind, endings.as_deref())?;
                    Shape::Line { from: to_user(&info, f[0], f[1]), to: to_user(&info, t[0], t[1]), start, end, arrow: kind == "arrow" }
                }
                "ink" => {
                    let wrong = || ToolError::InvalidArgs("strokes must be an array of arrays of [x, y] points".into());
                    let strokes = a.get("strokes").ok_or_else(|| ToolError::InvalidArgs("ink needs `strokes`".into()))?;
                    let strokes = strokes
                        .as_array()
                        .ok_or_else(wrong)?
                        .iter()
                        .map(|s| {
                            s.as_array()
                                .ok_or_else(wrong)?
                                .iter()
                                .map(|p| match p.as_array().map(|p| p.iter().map(|v| v.as_f64()).collect::<Vec<_>>()).as_deref() {
                                    Some([Some(x), Some(y)]) => Ok(to_user(&info, *x, *y)),
                                    _ => Err(wrong()),
                                })
                                .collect::<Result<Vec<_>>>()
                        })
                        .collect::<Result<Vec<_>>>()?;
                    Shape::Ink { strokes }
                }
                "polygon" | "cloud" | "polyline" => {
                    let wrong = || ToolError::InvalidArgs(format!("{kind} needs `points`: an array of [x, y] points"));
                    let pts = a.get("points").and_then(|p| p.as_array()).ok_or_else(wrong)?;
                    let vertices = pts
                        .iter()
                        .map(|p| match p.as_array().map(|p| p.iter().map(|v| v.as_f64()).collect::<Vec<_>>()).as_deref() {
                            Some([Some(x), Some(y)]) => Ok(to_user(&info, *x, *y)),
                            _ => Err(wrong()),
                        })
                        .collect::<Result<Vec<_>>>()?;
                    match kind {
                        "polyline" => {
                            let [start, end] = ending_pair(kind, endings.as_deref())?;
                            Shape::PolyLine { vertices, start, end }
                        }
                        _ => Shape::Polygon { vertices, cloud: kind == "cloud" },
                    }
                }
                "callout" => {
                    let rect = rect_to_user(&info, a.need_frame("frame", "a callout (its text box)")?);
                    let t = a.need::<2>("to", "a callout (the point it points at)")?;
                    let point = to_user(&info, t[0], t[1]);
                    // Without a knee (or with one inside the box, where the leader would cross
                    // the text) the leader runs square out of the side facing the point.
                    let knee = match a.nums::<2>("knee")? {
                        Some(k) => Some(to_user(&info, k[0], k[1])).filter(|k| !kition_pdf_engine::callout_knee_inside(rect, *k)),
                        None => None,
                    }
                    .unwrap_or_else(|| kition_pdf_engine::callout_knee(rect, point));
                    Shape::Callout {
                        rect,
                        knee,
                        point,
                        font_size: a.opt_num("fontSize")?.unwrap_or(10.0),
                        ending: match endings.as_deref() {
                            None => LineEnding::OpenArrow,
                            Some([ending]) => *ending,
                            Some(_) => return Err(ToolError::InvalidArgs("a callout needs one ending".into())),
                        },
                    }
                }
                "attachment" => {
                    let [x, y] = at("an attachment (its icon's top-left)")?;
                    let path = self.resolve(a.str("path")?, false)?;
                    let data = crate::read_file(&path)?;
                    let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let icon = match a.opt_str("icon")? {
                        Some(n) => kition_pdf_engine::AttachIcon::ALL.into_iter().find(|icon| lower_first(icon.name()) == n).ok_or_else(|| {
                            ToolError::InvalidArgs(format!("icon: unknown attachment icon {n:?}; use one of pushPin, paperclip, graph, tag"))
                        })?,
                        None => kition_pdf_engine::AttachIcon::PushPin,
                    };
                    Shape::Attachment { at: icon_anchor(&info, x, y), icon, file, data }
                }
                "caret" => {
                    let [x, y] = at("a caret (the insertion point on the baseline)")?;
                    Shape::Caret { rect: rect_to_user(&info, [x - 4.0, y, x + 4.0, y + 8.0]) }
                }
                other => {
                    return Err(ToolError::InvalidArgs(format!(
                        "kind: unknown comment kind {other:?}; use one of note, highlight, underline, strikeout, squiggly, replace, rectangle, oval, line, arrow, ink, textbox, stamp, polygon, cloud, polyline, callout, caret, attachment"
                    )));
                }
            }
        };
        let mut style = Style::default_for(&shape);
        if let Some(c) = a.color("color")? {
            style.color = c;
        }
        style.fill = a.color("fill")?;
        if let Some(o) = a.opt_num("opacity")? {
            style.opacity = o.clamp(0.0, 1.0);
        }
        if let Some(w) = a.opt_num("width")? {
            style.width = w.max(0.0);
        }
        let contents = a.opt_str("body")?.unwrap_or_default().to_string();
        let mentions = mentions_param(a, Some(&contents))?.unwrap_or_default();
        let author = self.author_of(a)?;
        // Replace Text: the struck-out text and a grouped caret holding `contents`.
        if kind == "replace" {
            if !mentions.is_empty() {
                return Err(ToolError::InvalidArgs("`mentions` go with a comment's text; replace's `body` is the replacement text".into()));
            }
            let Shape::TextMarkup { quads, .. } = shape else {
                return Err(ToolError::InvalidArgs("replace marks text: give it text to replace".into()));
            };
            if contents.trim().is_empty() {
                return Err(ToolError::InvalidArgs("replace needs `body`: the replacement text".into()));
            }
            let strike = style;
            let caret = Style::default_for(&Shape::Caret { rect: [0.0; 4] });
            let before = self.comment_names(a)?;
            let mut out = self.apply(a, Edit::ReplaceText { page, quads, text: contents, author, strike, caret })?;
            // The thread is the strikeout; the caret holding the text replies to it.
            let added = self.added_since(a, &before, |c| c.page == page && c.in_reply_to.is_none())?;
            out["comment"] = json!({ "id": added.as_ref().map(|c| kition_pdf_engine::projection::thread_tool_id(&c.0)), "page": page + 1, "index": added.map(|c| c.1 + 1), "kind": "replace" });
            return Ok(out);
        }
        let marked = match &shape {
            Shape::TextMarkup { quads, .. } => Some(quads.len()),
            _ => None,
        };
        let before = self.comment_names(a)?;
        let mut out = self.apply(a, with_mentions(Edit::AddAnnotation(NewAnnotation { page, shape, style, contents, author }), mentions))?;
        let added = self.added_since(a, &before, |c| c.page == page)?;
        // The new thread by the id comment.list gives it (`thread:…`).
        out["comment"] = json!({ "id": added.as_ref().map(|c| kition_pdf_engine::projection::thread_tool_id(&c.0)), "page": page + 1, "index": added.map(|c| c.1 + 1) });
        if let Some(n) = marked {
            out["comment"]["lines"] = json!(n);
        }
        Ok(out)
    }

    /// Preferences ▸ Date format: set it with `format` and its names' `language` (`auto`
    /// follows the app's interface language, so English here), or read them.
    pub(crate) fn fill_sign_date_format(&mut self, a: &Args) -> Result<Value> {
        use kition_pdf_engine::dates;
        let format = a.opt_str("format")?;
        let language = a.opt_str("language")?.map(|l| Some(l).filter(|l| !l.trim().eq_ignore_ascii_case("auto")));
        // Check the format before changing anything, so a bad one leaves both settings alone.
        if let Some(f) = format {
            dates::check_date_format(f).map_err(ToolError::InvalidArgs)?;
        }
        if let Some(l) = language {
            self.session.set_date_language(l).map_err(ToolError::InvalidArgs)?;
        }
        if let Some(f) = format {
            self.session.set_date_format(f).map_err(ToolError::InvalidArgs)?;
        }
        let today = self.session.today_text(None, None).map_err(ToolError::Failed)?;
        let languages: Vec<Value> = dates::DATE_LANGUAGES.iter().map(|l| json!({ "code": l.code, "name": l.name })).collect();
        Ok(json!({
            "format": self.session.date_format(),
            "language": self.session.date_language().unwrap_or("auto"),
            // Characters Fill & Sign can't write into a PDF yet; dates with them are refused.
            "unwritable": dates::unwritable(&today),
            "today": today,
            "presets": dates::DATE_FORMATS,
            "languages": languages,
        }))
    }

    pub(crate) fn fill_sign_add(&mut self, a: &Args) -> Result<Value> {
        use kition_pdf_engine::FillMark;
        let page = self.page(a)?;
        let info = self.doc(a)?.info.pages[page].clone();
        let [x, y] = a.need::<2>("at", "Fill & Sign")?;
        let at = to_user(&info, x, y);
        let author = self.author_of(a)?;
        let kind = a.str("kind")?;
        if let Some(path) = a.opt_str("path")? {
            if !matches!(kind, "signature" | "initials") || a.opt_str("text")?.is_some() {
                return Err(ToolError::InvalidArgs("path is only for an image signature or initials; pass either path or text".into()));
            }
            let path = self.resolve(path, false)?;
            let file = std::io::Cursor::new(crate::read_file(&path)?);
            let image = kition_pdf_engine::SignatureImage::read(file).map_err(|e| ToolError::InvalidArgs(e.to_string()))?;
            let edit = image.edit(page, &info, at, kind == "initials", &author).ok_or_else(|| ToolError::InvalidArgs("at must be finite".into()))?;
            return self.apply(a, edit);
        }
        let size = 10.0;
        let text_at = |t: &str| {
            let w = (kition_pdf_engine::annot_text::text_box_width(t, size) + 8.0).clamp(20.0, 600.0);
            let h = size * 1.2 + 6.0;
            Shape::Typewriter { rect: [at[0], at[1] - h, at[0] + w, at[1]], font_size: size }
        };
        let (shape, contents) = match kind {
            "text" => {
                let t = a.str("text")?.to_string();
                (text_at(&t), t)
            }
            "date" => {
                let lang = a.opt_str("language")?;
                if let Some(l) = lang.filter(|l| kition_pdf_engine::dates::date_language(l).is_none()) {
                    return Err(ToolError::InvalidArgs(format!("unknown date language {l:?} (see fillSign.setDateFormat)")));
                }
                let t = self.session.today_text_for_pdf(a.opt_str("format")?, lang).map_err(ToolError::InvalidArgs)?;
                (text_at(&t), t)
            }
            // A typed signature or initials in the script font, left edge at `at`, upright as displayed.
            kind @ ("signature" | "initials") => {
                let t = a.str("text")?;
                let h = if kind == "initials" { 24.0 } else { 32.0 };
                let shape = kition_pdf_engine::typed_signature_shape(at, t, h, i64::from(info.rotation))
                    .ok_or_else(|| ToolError::InvalidArgs("text has nothing to draw".into()))?;
                (shape, String::new())
            }
            kind => {
                let mark = match kind {
                    "check" => FillMark::Check,
                    "cross" => FillMark::Cross,
                    "dot" => FillMark::Dot,
                    "line" => FillMark::Line,
                    other => {
                        return Err(ToolError::InvalidArgs(format!(
                            "kind: unknown mark {other:?}; use one of text, check, cross, dot, line, date, signature, initials"
                        )));
                    }
                };
                let (w, h) = if mark == FillMark::Line { (36.0, 4.0) } else { (12.0, 12.0) };
                (Shape::Mark { rect: [at[0] - w / 2.0, at[1] - h / 2.0, at[0] + w / 2.0, at[1] + h / 2.0], mark }, String::new())
            }
        };
        let style = Style::default_for(&shape);
        self.apply(a, Edit::AddAnnotation(NewAnnotation { page, shape, style, contents, author }))
    }

    /// `comment.reply`: a reply to the thread `id` names, under the comment `comment` names (a
    /// reply to a reply, `/IRT` to it) or else under the thread's first.
    pub(crate) fn comment_reply(&mut self, a: &Args) -> Result<Value> {
        let (page, index) = self.comment_in_thread(a)?;
        let author = self.author_of(a)?;
        let text = a.str("body")?.to_string();
        let mentions = mentions_param(a, Some(&text))?.unwrap_or_default();
        let before = self.comment_names(a)?;
        let mut out = self.apply(a, with_mentions(Edit::ReplyToAnnotation { page, index, text, author }, mentions))?;
        // The reply by the id comment.list gives a comment.
        let added = self.added_since(a, &before, |c| c.page == page && c.in_reply_to.is_some())?;
        out["comment"] = json!({ "id": added.map(|c| kition_pdf_engine::projection::comment_tool_id(&c.0)) });
        Ok(out)
    }

    /// The review state a thread's latest state reply records (checkmarks aside), if any.
    fn review_state(&self, a: &Args, page: usize, index: usize) -> Result<Option<ReviewState>> {
        let thread = self.doc(a)?.with_replies(page, index);
        Ok(self
            .comments(a)?
            .iter()
            .rev()
            .filter(|r| (r.page, r.index) != (page, index) && !r.is_mark() && thread.contains(&(r.page, r.index)))
            .find_map(|r| r.state.as_deref())
            .and_then(ReviewState::from_name))
    }

    /// `comment.resolve`: resolved is a review state that closes the thread (accepted, rejected,
    /// cancelled, completed); resolving an open thread records completed, reopening records none.
    pub(crate) fn comment_resolve(&mut self, a: &Args) -> Result<Value> {
        let (page, index) = self.comment_target(a)?;
        let resolved = a.opt_bool("resolved")?.unwrap_or(true);
        if self.review_state(a, page, index)?.is_some_and(resolves) == resolved {
            let mut out = crate::summary(self.doc(a)?);
            out["resolved"] = json!(resolved);
            return Ok(out);
        }
        let state = if resolved { ReviewState::Completed } else { ReviewState::None };
        let author = self.author_of(a)?;
        let mut out = self.apply(a, Edit::SetAnnotationStatus { page, index, state, author })?;
        out["resolved"] = json!(resolved);
        Ok(out)
    }

    pub(crate) fn comment_set_review_state(&mut self, a: &Args) -> Result<Value> {
        let (page, index) = self.comment_target(a)?;
        let name = a.str("reviewState")?;
        let state = ReviewState::from_name(name)
            .ok_or_else(|| ToolError::InvalidArgs(format!("reviewState got {name:?}; it takes none, accepted, rejected, cancelled or completed")))?;
        let author = self.author_of(a)?;
        self.apply(a, Edit::SetAnnotationStatus { page, index, state, author })
    }

    pub(crate) fn comment_mark(&mut self, a: &Args) -> Result<Value> {
        let (page, index) = self.comment_target(a)?;
        let marked = a.opt_bool("marked")?.unwrap_or(true);
        let author = self.author_of(a)?;
        self.apply(a, Edit::MarkAnnotation { page, index, marked, author })
    }

    pub(crate) fn comment_lock(&mut self, a: &Args) -> Result<Value> {
        let (page, index) = self.comment_target(a)?;
        let locked = a.opt_bool("locked")?.unwrap_or(true);
        self.apply(a, Edit::LockAnnotation { page, index, locked })
    }

    pub(crate) fn comments_hide(&mut self, a: &Args) -> Result<Value> {
        let id = self.doc(a)?.id;
        let hidden = a.opt_bool("hidden")?.unwrap_or(true);
        self.session.set_hide_comments(id, hidden);
        Ok(json!({ "hidden": hidden }))
    }

    /// `view.comments`: shows or hides the comments panel (`value`; without it, toggles). A view
    /// setting kept like Hide all comments: the file, the history and the pages do not change.
    pub(crate) fn comments_panel(&mut self, a: &Args) -> Result<Value> {
        let doc = self.doc(a)?;
        let (id, shows) = (doc.id, doc.comments_panel());
        let value = a.opt_bool("value")?.unwrap_or(!shows);
        self.session.set_comments_panel(id, value);
        Ok(json!({ "value": value }))
    }

    pub(crate) fn comments_summarize(&mut self, a: &Args) -> Result<Value> {
        let doc = self.doc(a)?;
        let (id, stem) = (doc.id, std::path::Path::new(&doc.name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default());
        let sort = match a.opt_str("sort")? {
            Some(s) => SummarySort::parse(s).ok_or_else(|| ToolError::InvalidArgs(format!("unknown sort {s:?}")))?,
            None => SummarySort::Page,
        };
        let bytes = self.session.summarize_comments(id, sort).map_err(failed)?;
        self.deliver(a, &format!("Summary of comments on {stem}.pdf"), bytes)
    }

    pub(crate) fn comment_edit(&mut self, a: &Args) -> Result<Value> {
        let (page, index) = self.comment_in_thread(a)?;
        let info = self.doc(a)?.info.pages[page].clone();
        let mut edits = Vec::new();
        let body = a.opt_str("body")?;
        // Given with a new text, the mentions are where that text says them; without one, where
        // the comment's text does (the edit checks them there).
        let mentions = mentions_param(a, body)?;
        if let Some(text) = body {
            let posted = if let Some(base) = a.opt_str("baseBody")? {
                let current = self
                    .doc(a)?
                    .info
                    .annotations
                    .iter()
                    .find(|item| item.page == page && item.index == index)
                    .and_then(|item| item.contents.as_deref())
                    .unwrap_or_default();
                post_body(base, current, text)
            } else {
                text.to_owned()
            };
            // Text received while the draft was open moves the draft's mentions with it.
            let mentions = mentions.map(|given| if posted == text { given } else { moved_mentions(text, &posted, &given) });
            // The text it has already, with no mentions given, is no change (a value read and
            // written back changes nothing, not even the comment's date).
            let current =
                self.doc(a)?.info.annotations.iter().find(|item| item.page == page && item.index == index).and_then(|item| item.contents.clone());
            if mentions.is_some() || current.as_deref().unwrap_or_default() != posted {
                let edit = Edit::SetAnnotationContents { page, index, text: posted };
                edits.push(match mentions {
                    Some(mentions) => Edit::WithMentions { edit: Box::new(edit), mentions },
                    None => edit,
                });
            }
        } else if let Some(mentions) = mentions {
            edits.push(Edit::SetAnnotationMentions { page, index, mentions });
        }
        let (mut color, opacity, width) = (a.color("color")?, a.opt_num("opacity")?, a.opt_num("width")?);
        // The colour it has already, as comment.list reads it, is no change.
        if color.is_some() && a.0.get("color") == self.doc(a)?.comment_props(page, index).and_then(|props| props.color).and_then(colour_json).as_ref()
        {
            color = None;
        }
        if color.is_some() || opacity.is_some() || width.is_some() {
            edits.push(Edit::StyleAnnotation { page, index, color, opacity, width, endings: None });
        }
        // `null` (given, not left out) removes the fill.
        if let Some(f) = a.0.get("fill") {
            let fill = if f.is_null() { None } else { Some(colour_value("fill", f)?) };
            edits.push(Edit::FillAnnotation { page, index, fill });
        }
        if let Some(r) = a.frame("frame")? {
            edits.push(Edit::ResizeAnnotation { page, index, rect: rect_to_user(&info, r) });
        }
        if edits.is_empty() {
            if ["body", "mentions", "color", "opacity", "width", "fill", "frame"].iter().any(|key| a.0.get(*key).is_some()) {
                // Everything given is as it is: nothing to write.
                return Ok(crate::summary(self.doc(a)?));
            }
            return Err(ToolError::InvalidArgs("nothing to change: pass body, mentions, color, opacity, width, fill or frame".into()));
        }
        let edit = if edits.len() == 1 { edits.remove(0) } else { Edit::Batch { label: "Edit comment".into(), edits } };
        self.apply(a, edit)
    }

    /// `comment.move`: the thread's annotation moves so the top-left of its rectangle (as
    /// `comment.list` gives it) is at `anchor.point`, on its own page.
    pub(crate) fn comment_move(&mut self, a: &Args) -> Result<Value> {
        let (page, index) = self.comment_target(a)?;
        let anchor = Anchor::read(a)?;
        if let Some(to) = anchor.page.filter(|p| *p != page as i64 + 1) {
            return Err(ToolError::InvalidArgs(format!("a comment stays on its page: it is on page {}, not {to}", page + 1)));
        }
        let [x, y] = anchor.point.ok_or_else(|| ToolError::InvalidArgs("comment.move needs anchor.point".into()))?;
        let doc = self.doc(a)?;
        let info = doc.info.pages[page].clone();
        let rect = doc
            .info
            .annotations
            .iter()
            .find(|c| c.page == page && c.index == index)
            .map(|c| rect_to_view(&info, c.rect))
            .ok_or_else(|| failed("no such comment"))?;
        let (dx, dy) = (x - f64::from(rect[0]), y - f64::from(rect[1]));
        let (o, d) = (to_user(&info, 0.0, 0.0), to_user(&info, dx, dy));
        self.apply(a, Edit::MoveAnnotation { page, index, dx: d[0] - o[0], dy: d[1] - o[1] })
    }

    pub(crate) fn comment_delete(&mut self, a: &Args) -> Result<Value> {
        let (page, index) = self.comment_in_thread(a)?;
        self.apply(a, Edit::DeleteAnnotation { page, index })
    }

    /// The `/NM` of every annotation now, to find the ones an edit adds.
    fn comment_names(&self, a: &Args) -> Result<Vec<Option<String>>> {
        Ok(self.doc(a)?.info.annotations.iter().map(|c| c.name.clone()).collect())
    }

    /// The id (as `comment.list` gives it) and 0-based index of the first comment `keep` accepts
    /// that was not there `before`.
    fn added_since(&self, a: &Args, before: &[Option<String>], keep: impl Fn(&Annotation) -> bool) -> Result<Option<(String, usize)>> {
        let doc = self.doc(a)?;
        let Some(added) = doc.info.annotations.iter().find(|c| c.subtype != "Popup" && keep(c) && !before.contains(&c.name)) else { return Ok(None) };
        let objects = doc.projection().unwrap_or_default();
        let id = objects
            .page(added.page as u64 + 1)
            .and_then(|p| p.comments.iter().find(|o| o.index == added.index + 1))
            .map(|o| o.id.clone())
            .or_else(|| added.name.clone());
        Ok(id.map(|id| (id, added.index)))
    }
}

impl Automation {
    /// A custom stamp: a picture file (PDF page or image) centred at `at`, at its natural size
    /// (at most 200 pt) or `width` points wide.
    pub(crate) fn stamp_custom(&mut self, a: &Args) -> Result<Value> {
        let page = self.page(a)?;
        let info = self.doc(a)?.info.pages[page].clone();
        let path = self.resolve(a.str("path")?, false)?;
        let bytes = crate::read_file(&path)?;
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let name = a.opt_str("name")?.map(str::to_owned).unwrap_or_else(|| file.rsplit_once('.').map_or(file.clone(), |(s, _)| s.to_owned()));
        let [x, y] = a.need::<2>("at", "a stamp (its centre)")?;
        let [ux, uy] = to_user(&info, x, y);
        let edit = Edit::AddCustomStamp {
            page,
            rect: [ux, uy, ux, uy],
            name,
            file: kition_pdf_engine::MarkFile {
                name: file,
                bytes: std::sync::Arc::new(bytes),
                page: a.opt_int("filePage")?.unwrap_or(1).max(1) as usize - 1,
            },
            // `name` labels the stamp here, so only `author` is its author.
            author: self.written_as(a.opt_str("author")?),
        };
        self.apply(a, edit)
    }
}

/// `edit`, which writes a comment's text, with the people that text mentions (none: `edit` alone).
/// The most characters of a marked text a thread's `quote` gives.
pub(crate) const QUOTE_CHARS: usize = 200;

/// The page text whose glyphs lie inside `rects` (view space), in reading order: a space between
/// words and between lines, whitespace runs as one space, cut to [`QUOTE_CHARS`] characters with
/// "…" when longer.
fn marked_text(text: &kition_pdf_render::PageText, rects: &[[f32; 4]]) -> String {
    let mut glyphs: Vec<usize> = rects.iter().flat_map(|rect| text.glyphs_in(*rect)).collect();
    glyphs.sort_unstable();
    glyphs.dedup();
    let mut out = String::new();
    let mut previous: Option<usize> = None;
    for i in glyphs {
        let Some(glyph) = text.glyphs.get(i) else { continue };
        if let Some(p) = previous {
            let apart = text.line_of.get(p) != text.line_of.get(i) || text.space_before.get(i).copied().unwrap_or(false) || p + 1 != i;
            if apart {
                out.push(' ');
            }
        }
        out.push_str(&glyph.text);
        previous = Some(i);
    }
    let words: Vec<&str> = out.split_whitespace().collect();
    let joined = words.join(" ");
    if joined.chars().count() <= QUOTE_CHARS {
        return joined;
    }
    let mut cut: String = joined.chars().take(QUOTE_CHARS).collect();
    cut.push('…');
    cut
}

fn with_mentions(edit: Edit, mentions: Vec<CommentMention>) -> Edit {
    if mentions.is_empty() { edit } else { Edit::WithMentions { edit: Box::new(edit), mentions } }
}

/// Whether a review state closes a thread (`comment.list`'s `resolved`).
fn resolves(state: ReviewState) -> bool {
    !matches!(state, ReviewState::None)
}

impl Automation {
    /// The identity an agent's comment is written with, beside the name it carries if any
    /// ([`Self::author_of`]): the principal its origin writes as (an agent of the person,
    /// `agent:<p>`). By it alone an agent's own comments are known (KitCommon CM-C12). `None` for
    /// any other caller.
    pub(crate) fn agent_author(&self) -> Option<String> {
        let origin = self.session.origin();
        if origin.kind != OriginKind::Agent {
            return None;
        }
        Some(kition_pdf_engine::kdm_model::kition_kit::comments::author_of(&origin)).filter(|author| !author.is_empty())
    }

    /// The author a comment-writing tool writes (`/T`): `name` (the author's display name) when
    /// given, else `author`. A call that names no one writes no name (the kit has none of its own,
    /// CM-C5). An agent's writes the agent's own, whatever it gives ([`Self::written_as`]).
    pub(crate) fn author_of(&self, a: &Args) -> Result<String> {
        Ok(self.written_as(a.opt_str("name")?.or(a.opt_str("author")?)))
    }

    /// The name an annotation is written under when the call gives `given`: that, but for an agent its own (its
    /// origin's label), or on a step the editor runs for the person (an `ai/run` origin, which names no agent) the
    /// person's (`setCommentName`): the rule of `kition_kit::comments::Caller::serving`.
    fn written_as(&self, given: Option<&str>) -> String {
        let origin = self.session.origin();
        if origin.kind != OriginKind::Agent {
            return given.unwrap_or_default().to_owned();
        }
        Caller::serving(&origin, Role::Edit, self.comment_name.as_deref()).name.unwrap_or_default()
    }

    /// Refuses a command that writes an annotation ([`AUTHORED`]) as somebody who is not its caller, and the
    /// comment command `command` when the session's [`CommentRole`] does not allow it
    /// (KitCommon CM-C12): every comment write for `view`; in every role, a change of another
    /// person's comment text (`comment.edit` with `body` or `mentions`); for `comment`, also any
    /// other edit, and a delete or move, of a comment that is not the caller's (a reply's delete:
    /// it and every reply under it, which go with it; a thread's delete and move: every comment in
    /// it).
    ///
    /// Who the caller is comes from the session's origin, by the rule of the shared comment
    /// commands (`kition_kit::comments::Caller::serving`, `is_own`): the principal it writes as
    /// (an agent of the person, `agent:<p>`, for an agent's call), and its display name (the
    /// person's `setCommentName` for a person's call or a step the editor runs for the person,
    /// `ai/run`; an agent's own label otherwise). `author` names the caller only on a person's call
    /// (the editor passes the host's identity, CM-C5) or when it is the caller's own principal; any
    /// other caller naming another author is refused, and so is one giving another's `name` for what
    /// it writes ([`NAMES_AUTHOR`]). A `name` the call gives never makes a comment the caller's. A comment is the caller's by the identity it holds beside its name,
    /// else by its name, but an agent's by the identity alone. A call that names no one (a host
    /// with no display name) has nothing a name-only comment is matched by, so it changes no such
    /// comment's text.
    pub(crate) fn comment_rights(&self, command: &str, a: &Args) -> Result<()> {
        let changes = COMMENT_WRITES.contains(&command);
        if !changes && !AUTHORED.contains(&command) {
            return Ok(());
        }
        let role = self.comment_role;
        if changes && role == CommentRole::View {
            return Err(ToolError::InvalidArgs(format!("read-only: {command}: the person may only view this document's comments")));
        }
        let origin = self.session.origin();
        let caller = Caller::serving(&origin, Role::Edit, self.comment_name.as_deref());
        let who = match a.opt_str("author")?.filter(|author| !author.is_empty()) {
            Some(author) if caller.person || author == caller.principal => author.to_owned(),
            Some(author) => {
                return Err(ToolError::InvalidArgs(format!(
                    "invalid-params: {command}: `author` is {author:?}, not the caller: leave it out, a comment is written as its caller"
                )));
            }
            None => caller.principal.clone(),
        };
        if NAMES_AUTHOR.contains(&command)
            && let Some(name) = a.opt_str("name")?.filter(|name| !caller.person && !name.is_empty() && Some(*name) != caller.name.as_deref())
        {
            return Err(ToolError::InvalidArgs(format!(
                "invalid-params: {command}: `name` is {name:?}, not the caller's: leave it out, a comment carries its writer's own name"
            )));
        }
        let text = command == "comment.edit" && (a.0.get("body").is_some() || a.0.get("mentions").is_some());
        let own_only = match command {
            "comment.edit" => role == CommentRole::Comment || text,
            "comment.delete" | "comment.move" => role == CommentRole::Comment,
            _ => false,
        };
        if !own_only {
            return Ok(());
        }
        let all = self.comments(a)?;
        // What an edit changes, and what a delete takes with it: every reply under the comment, by the references the
        // file threads them with, as the engine deletes them.
        let (page, index) = self.comment_in_thread(a)?;
        let places = if command == "comment.edit" { vec![(page, index)] } else { self.doc(a)?.with_replies(page, index) };
        // An identity beside the name is matched alone; a name-only comment (another program's, or
        // one written without an identity) by its name.
        let own = |c: &Annotation| {
            let name = c.author.as_deref().filter(|name| !name.is_empty());
            let author = c.author_id.as_deref().filter(|id| !id.is_empty()).or(name).unwrap_or_default();
            !author.is_empty() && is_own(author, name, &who, caller.name.as_deref())
        };
        if places.iter().all(|(page, index)| all.iter().find(|c| (c.page, c.index) == (*page, *index)).is_some_and(own)) {
            return Ok(());
        }
        let what = if text { "its text is changed only by its author" } else { "only its author changes it" };
        Err(ToolError::InvalidArgs(format!("invalid-params: {command}: {what} (KitCommon CM-C12)")))
    }
}

/// A `KitCommon` anchor as this kit reads it: a page (from 1) and a point on it.
struct Anchor {
    page: Option<i64>,
    point: Option<[f64; 2]>,
}

impl Anchor {
    fn read(a: &Args) -> Result<Self> {
        let Some(v) = a.get("anchor") else { return Ok(Self { page: None, point: None }) };
        let wrong = |what: &str| ToolError::InvalidArgs(format!("anchor.{what}"));
        let obj = v.as_object().ok_or_else(|| ToolError::InvalidArgs("anchor must be an object: { page, point: { x, y } }".into()))?;
        let page = match obj.get("page").filter(|p| !p.is_null()) {
            None => None,
            Some(Value::String(s)) => Some(s.trim().parse::<i64>().map_err(|_| wrong("page must be a page number, such as \"3\""))?),
            Some(p) => Some(p.as_i64().ok_or_else(|| wrong("page must be a page number, such as \"3\""))?),
        };
        let point = match obj.get("point").filter(|p| !p.is_null()) {
            None => None,
            Some(p) => {
                let n = |k: &str| p.get(k).and_then(Value::as_f64).filter(|f| f.is_finite());
                Some([n("x").ok_or_else(|| wrong("point needs a number x"))?, n("y").ok_or_else(|| wrong("point needs a number y"))?])
            }
        };
        Ok(Self { page, point })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_the_shared_colour_type() {
        assert_eq!(colour_value("color", &json!({ "rgb": "#FF0000" })).unwrap(), DeviceColor::Rgb([1.0, 0.0, 0.0]));
        assert_eq!(colour_value("color", &json!({ "rgb": "#000000" })).unwrap(), DeviceColor::Rgb([0.0, 0.0, 0.0]));
        // Grey and CMYK colours keep their colour space; they read back as they are written.
        assert_eq!(colour_value("color", &json!({ "gray": 0.25 })).unwrap(), DeviceColor::Gray(0.25));
        assert_eq!(colour_value("color", &json!({ "cmyk": [0, 0.5, 1, 0.1] })).unwrap(), DeviceColor::Cmyk([0.0, 0.5, 1.0, 0.1]));
        assert_eq!(colour_json(DeviceColor::Gray(0.25)), Some(json!({ "gray": 0.25 })));
        assert_eq!(colour_json(DeviceColor::Cmyk([0.0, 0.5, 1.0, 0.1])), Some(json!({ "cmyk": [0, 0.5, 1, 0.1] })));
        // The shared colour type's other bases, an alpha and a grey level out of range are refused,
        // naming the parameter and how to write the colour.
        for other in [json!({ "theme": "accent1" }), json!({ "lab": [50, 0, 0] }), json!({ "rgb": "#FF0000", "alpha": 0.5 }), json!({ "gray": 2 })] {
            let Err(ToolError::InvalidArgs(message)) = colour_value("color", &other) else { panic!("{other} accepted") };
            assert!(message.starts_with("color: got ") && message.contains("{\"gray\": g}"), "{message}");
        }
        // A parameter written in RGB only names the form it takes.
        let Err(ToolError::InvalidArgs(message)) = rgb_value("color", &json!({ "gray": 0.5 })) else { panic!("grey accepted") };
        assert!(message.contains("{\"rgb\": \"#RRGGBB\"}"), "{message}");
        assert!(colour_value("color", &json!({ "rgb": "#12" })).is_err() && colour_value("color", &json!({ "rgb": "chartreuse" })).is_err());
        // A bare hex string or a colour name is refused with how to write the colour.
        for old in [json!("#FF0000"), json!("black")] {
            let Err(ToolError::InvalidArgs(message)) = colour_value("color", &old) else { panic!("{old} accepted") };
            assert!(message.contains("{\"rgb\": \"#RRGGBB\"}"), "{message}");
        }
        assert_eq!(colour_json(DeviceColor::Rgb([1.0, 0.5, 0.0])), Some(json!({ "rgb": "#FF8000" })));
    }
}
