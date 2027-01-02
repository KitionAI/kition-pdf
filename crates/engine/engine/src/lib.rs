//! kition-pdf-engine — the façade every frontend talks to.
//!
//! Holds open documents, their edit history and the tool catalogue. Frontends never touch the
//! parsing, rendering or editing crates directly.
//!
//! **Editing model.** Each document keeps a `kition_pdf_cos::Document` (the object graph with a
//! copy-on-write overlay of edits). An edit runs on a clone, and on success the previous state is
//! pushed onto the undo stack (clones share all unchanged data, so this is cheap). After every
//! edit the *working file* is produced by an incremental write — original bytes plus one
//! appended revision — and the view is refreshed from it, so what you see is exactly what Save
//! will write. Saving rebases onto the written bytes, so the next save appends only new edits.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod actions;
pub mod catalog;
pub mod commands;
pub mod compare;
pub mod dates;
pub mod export;
mod field_detection;
pub mod instance;
pub mod kdm_bridge;
pub mod links;
pub mod ocr;
pub mod optimizer;
mod redaction_check;
pub mod signature_image;
pub mod stamps;
mod unread;
mod upright_image;

pub use signature_image::{ImageSignaturePreview, SignatureImage, displayed_box};

/// The KDM bridge's types, at the engine's own pin of kition-sdk ([`kdm_bridge`]).
pub use kdm_model;
pub use kdm_model::kition_kit::kdm::{Origin, UndoScope, Version};
pub use kdm_model::kition_kit::session::{Damage, MemoryBlobs};

pub use kition_pdf_organize::{BoxSpec, PageBox, SplitBy, split_ranges};

/// One file produced by a split: (1-based first page, last page, PDF bytes).
pub use kition_pdf_organize::LabelStyle;
pub use kition_pdf_organize::view::{InitialView, Layout as InitialLayout, Magnification, Navigation};

pub use kition_pdf_cos::Algorithm;
pub use kition_pdf_create::{CONVERTIBLE, ImageResolution, SourceKind, decode_text, source_kind};
pub use kition_pdf_edit::{
    Added, AddedImage, AddedText, Align as TextAlign, Background, Content as AddedContent, Family as FontFamily, HeaderFooter, MarkKind, Watermark,
    list_added,
};
pub use kition_pdf_forms::{
    BorderStyle, CheckStyle, Field as FormField, FieldAction, FieldFont, FieldKind as FormFieldKind, FieldProps, FieldValue, Look as FieldLook,
    LookPatch as FieldLookPatch, NewField, SCRIPT_REFUSED, TabOrder, Trigger as FieldTrigger, Widget as FormWidget, af as form_scripts,
    appearance::text_overflow as field_text_overflow, flags as field_flags,
};

pub use kition_pdf_a11y as a11y;
pub use kition_pdf_edit::{BlockStyle, PageImage, TextBlock, TextLine, first_undrawable};
pub use kition_pdf_measure as measure;
pub use kition_pdf_xfa::Report as XfaLayout;

pub use kition_pdf_edit::{EditableObject, MAX_MOVE_OBJECTS, ObjectKind, ObjectTarget};

/// A change to an existing page image.
#[derive(Clone, Debug, PartialEq)]
pub enum ImageEdit {
    /// Move and resize it to this box (user space).
    Move([f64; 4]),
    /// Quarter turns clockwise about its centre.
    Rotate(i32),
    Flip {
        horizontal: bool,
    },
    /// Draw this image file (PNG, JPEG, TIFF, GIF, BMP, JPEG 2000) in its place.
    Replace {
        name: String,
        bytes: Arc<Vec<u8>>,
    },
    Delete,
}
pub use kition_pdf_fonts::{MAX_SIGNATURE_CHARS, ScriptOutline, script_outline};

/// Fill & Sign: `text` in the script font as a typed signature, its left edge at `at` (user
/// space, vertically centred) and `height` points tall. `None` for text with no outlines.
///
/// Left, centred and upright are as displayed on a page turned by `rotation` (its `/Rotate`):
/// the box runs along the displayed axes, like an image signature's
/// ([`SignatureImage::rect`]), and the outlines are turned back so the name reads across.
pub fn typed_signature_shape(at: [f64; 2], text: &str, height: f64, rotation: i64) -> Option<Shape> {
    let o = script_outline(text);
    let [left, bottom, right, top] = o.bounds();
    let span = (top - bottom).max(0.1);
    let width = right - left;
    if o.contours.is_empty() || o.width <= 0.0 || !(width > 0.0 && height > 0.0) {
        return None;
    }
    let k = height / span;
    let rect = signature_image::upright_box(rotation, at, width * k, height)?;
    // Displayed right and up as user-space unit vectors: a point at (nx, ny) of the displayed box
    // is at this fraction of the user-space box. Exact for an unturned page.
    let [a, b, c, d, ..] = kition_pdf_model::view_matrix_for(rotation, [0.0; 4]);
    let to_user = |nx: f64, ny: f64| [a * nx + c * ny + (-a).max(0.0) + (-c).max(0.0), b * nx + d * ny + (-b).max(0.0) + (-d).max(0.0)];
    let contours = o.contours.iter().map(|c| c.iter().map(|p| to_user((p[0] - left) / width, (p[1] - bottom) / span)).collect()).collect();
    Some(Shape::TypedSignature { rect, contours })
}
pub use kdm_model::projection;
/// Comment geometry helpers (text-box line breaking) for frontends.
pub use kition_pdf_annot::appearance as annot_text;
pub use kition_pdf_annot::links::{Highlight as LinkHighlight, LinkAction, LinkItem, LinkStyle};
pub use kition_pdf_annot::{
    AttachIcon, CommentMention, DeviceColor, FillMark, LineEnding, Markup, NOTE_SIZE, NewAnnotation, NoteIcon, OverlayFont, OverlayLook,
    Props as CommentProps, ReviewState, Rgb, Shape, StampGroup, StampKind, Style, callout_knee, callout_knee_inside, mention_problem, moved_mentions,
    rect_quad, text_box_overflow,
};
pub use kition_pdf_edit::{appearance_placement, upright_turn};
pub use kition_pdf_forms::detect;
pub use kition_pdf_optimize as optimize;
pub use kition_pdf_preflight as pdfa;
pub use kition_pdf_print as print;
pub use kition_pdf_redact::codes::{CODE_SETS as REDACTION_CODE_SETS, CodeSet as RedactionCodeSet};
pub use kition_pdf_redact::patterns::{
    MAX_WORDS as REDACT_MAX_WORDS, PATTERNS as REDACT_PATTERNS, Pattern as RedactPattern, find as find_pattern, word_list as redact_word_list,
};
pub use kition_pdf_redact::plan_overlays as redact_plan_overlays;
pub use kition_pdf_redact::sanitize::{HIDDEN, Hidden};
pub use kition_pdf_sign as sign;
pub use kition_pdf_sign::{SignOptions, SignatureInfo, Status as SignatureStatus, TrustStore};
pub use kition_pdf_xfdf::Format as DataFormat;

/// Forms ▸ Merge data files into spreadsheet: the field values of each file (FDF, XFDF or a
/// filled-in PDF form), as CSV with one row per file.
pub fn merge_data_files(files: &[(String, Vec<u8>)]) -> Result<String, String> {
    let rows =
        files.iter().map(|(name, bytes)| kition_pdf_xfdf::data_values(bytes).map_err(|e| format!("{name}: {e}"))).collect::<Result<Vec<_>, _>>()?;
    Ok(kition_pdf_xfdf::merge_csv(&rows))
}

pub type SplitPart = (usize, usize, Arc<Vec<u8>>);

use std::sync::Arc;

use kition_pdf_cos::{SaveOptions, write_full, write_incremental};
use kition_pdf_render::{DocInfo, Layer, LayerOp, OpenError, RenderConfig, RenderPool, inspect};

/// Stable identifier of an open document within a session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocId(pub u64);

/// Undo/redo depth. Snapshots share unchanged data, so this is memory-cheap. A run of edits that
/// undoes as one step ([`Session::begin_step`]) keeps all of its own until it ends.
const MAX_UNDO: usize = 100;

/// The passwords that go with one state of a document (protection can change them).
#[derive(Clone, Default, PartialEq)]
struct Keys {
    /// What the renderer and inspector open the working file with (the user password).
    render: Option<String>,
    /// What the editor re-opens a saved file with: the strongest password known (owner if any).
    reopen: Option<String>,
    /// Protection was set or removed since the last save. The edit rewrote the working file at
    /// once (so the KDM state shares it, [`kdm_bridge`]); Document Properties still says the
    /// change is pending until it is saved.
    protection_pending: bool,
}

/// Which passwords there are, never what they are.
impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keys")
            .field("render", &self.render.is_some())
            .field("reopen", &self.reopen.is_some())
            .field("protection_pending", &self.protection_pending)
            .finish()
    }
}

/// What an edit can change, and so what the view data must be rebuilt from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    /// Anything: re-inspect the whole document.
    Full,
    /// Document-information entries; page content and appearances are unchanged.
    Metadata,
    /// Only comments: re-read the comment list from the object graph.
    Comments,
    /// Only form field values (and their widget appearances).
    Form,
}

fn scope_of(edit: &Edit) -> Scope {
    match edit {
        Edit::SetInfo { .. } => Scope::Metadata,
        // A file attachment also changes the Attachments list.
        Edit::AddAnnotation(a) if matches!(a.shape, Shape::Attachment { .. }) => Scope::Full,
        Edit::AddMeasurement(_)
        | Edit::AddAnnotation(_)
        | Edit::AddCustomStamp { .. }
        | Edit::DeleteAnnotation { .. }
        | Edit::SetAnnotationContents { .. }
        | Edit::ReplyToAnnotation { .. }
        | Edit::SetAnnotationMentions { .. }
        | Edit::SetAnnotationStatus { .. }
        | Edit::MarkAnnotation { .. }
        | Edit::LockAnnotation { .. }
        | Edit::ReplaceText { .. }
        | Edit::EraseInk { .. }
        | Edit::MoveAnnotation { .. }
        | Edit::ResizeAnnotation { .. }
        | Edit::StyleAnnotation { .. }
        | Edit::FillAnnotation { .. }
        | Edit::SetAnnotationInfo { .. } => Scope::Comments,
        Edit::SetFieldValue { .. } | Edit::ResetForm { .. } | Edit::SetFieldImage { .. } => Scope::Form,
        Edit::WithMentions { edit, .. } => scope_of(edit),
        Edit::Batch { edits, .. } => {
            let mut scopes = edits.iter().map(scope_of);
            let first = scopes.next().unwrap_or(Scope::Full);
            if scopes.all(|s| s == first) { first } else { Scope::Full }
        }
        _ => Scope::Full,
    }
}

/// One undo/redo step: its label, the document state, its passwords, what it changed, whose
/// history it is in (KitModel M12a: the person's, or the agents' working for them, as the origin
/// of the edit that made it), the state's edit time ([`Editor::edited`]) and which state it is
/// ([`Editor::state`]). The last number is the state from which the snapshot can be restored
/// whole. Only a KDM step can carry intervening changes across an undo or redo.
type Snapshot = (String, kition_pdf_cos::Document, Keys, Scope, UndoScope, Option<i64>, u64, u64);

/// What a document was when a save gave its bytes ([`Session::save_point`]).
pub struct SavePoint {
    state: u64,
    keys: Keys,
    /// Its KDM state then; `None` when it had none.
    kdm: Option<kdm_model::kition_kit::kdm::KdmState>,
}

/// Where a run of edits that undo as one step started ([`Session::begin_step`]): the document then, and
/// the redo steps the run may clear, which [`Session::abandon_step`] brings back.
pub struct StepStart {
    doc: DocId,
    state: u64,
    cos: kition_pdf_cos::Document,
    keys: Keys,
    edited: Option<i64>,
    redo: Vec<Snapshot>,
    /// The KDM state's steps of the undo and redo steps then ([`kdm_bridge::Link::undo_steps`]).
    held: (Vec<u32>, Vec<u32>),
    /// The run is an undo group of the KDM state, which it takes back whole.
    group: bool,
    /// The document and its histories before a run of edits that are in no undo history (a host's), which leave no step
    /// to take them back by.
    before: Option<Box<Editor>>,
}

/// A state no other has been: every edit, import and revert makes one ([`Editor::state`]).
fn fresh_state() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Editing state of a document (absent when the document cannot be edited yet, e.g. encrypted).
#[derive(Clone)]
struct Editor {
    cos: kition_pdf_cos::Document,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    keys: Keys,
    /// When the change that made `cos` was applied (seconds since the Unix epoch, the session
    /// clock's): the `/ModDate` a save stamps. `None` when the session has no clock (the browser)
    /// or `cos` is the file as opened, saved or reverted, which keeps the file's own `/ModDate`.
    /// Saving never reads the clock, so the saved bytes and the `~state` hashed from them are a
    /// function of the edits, never of when the document is saved or read. An undo or redo
    /// brings back the time of the state it returns to (it travels with the [`Snapshot`]).
    edited: Option<i64>,
    /// Which state `cos` is: an undo or redo brings back the state it returns to (it travels with
    /// the [`Snapshot`]), so stepping back to the state last saved is known as such.
    state: u64,
    /// The state the file holds (as opened, last saved or reverted); `None` when no state of this
    /// history is the file's (a new document, a recovered one, a collaborator's change taken in).
    saved: Option<u64>,
    /// The file as opened, last saved or read again, without edits: what the document is at
    /// `saved`, and what Revert goes back to. `None` for a document opened with edits no file holds.
    file: Option<kition_pdf_cos::Document>,
    /// The passwords `file` is protected with: it comes back with them, whatever the document has now.
    file_keys: Keys,
    /// The runs of edits that undo as one step going on ([`Session::begin_step`]), one inside the
    /// other: the state the outermost started from stays in `undo` however many edits they make.
    open_steps: usize,
}

/// The bytes of other versions of the file the undo history holds, past which its oldest steps go.
/// Edits share the file they were made on, but every save makes the whole file anew: a hundred
/// saves of a 50 MB scan would be more than a browser gives the engine.
const MAX_UNDO_BYTES: usize = 512 << 20;

/// How many of the undo steps stay, of the files they were made on (`steps`, newest first: which
/// file and its size) beside `current`: at least those of two other files, however large.
fn undo_steps_kept(current: usize, steps: impl Iterator<Item = (usize, usize)>) -> usize {
    let mut files = vec![current];
    let (mut held, mut kept) = (0usize, 0);
    for (file, size) in steps {
        if !files.contains(&file) {
            held = held.saturating_add(size);
            if held > MAX_UNDO_BYTES && files.len() > 2 {
                break;
            }
            files.push(file);
        }
        kept += 1;
    }
    kept
}

impl Editor {
    /// Whether the step back or forward to `state` comes back to what the file holds, as this history counts.
    fn is_saved(&self, state: u64) -> bool {
        self.saved == Some(state)
    }

    /// Drops the oldest undo steps past [`MAX_UNDO`] and [`MAX_UNDO_BYTES`].
    fn trim_undo(&mut self) {
        if self.open_steps > 0 {
            return;
        }
        let file = |cos: &kition_pdf_cos::Document| Arc::as_ptr(cos.bytes()).addr();
        let kept = undo_steps_kept(file(&self.cos), self.undo.iter().rev().map(|step| (file(&step.1), step.1.bytes().len())));
        self.undo.drain(..self.undo.len().saturating_sub(kept.min(MAX_UNDO)));
    }

    fn new(cos: kition_pdf_cos::Document, keys: Keys) -> Self {
        let state = fresh_state();
        let file = (!cos.is_modified()).then(|| cos.clone());
        let file_keys = keys.clone();
        Self { cos, undo: Vec::new(), redo: Vec::new(), keys, edited: None, state, saved: Some(state), file, file_keys, open_steps: 0 }
    }

    /// The file holds the document as it is now.
    fn at_file(&mut self) {
        self.saved = Some(self.state);
        self.file = Some(self.cos.clone());
        self.file_keys = self.keys.clone();
    }

    /// Whether `cos` is not the state the file holds.
    fn unsaved(&self) -> bool {
        !self.is_saved(self.state)
    }
}

mod staged_save;
use staged_save::{PreparedEdit, PreparedView};

/// Why a file is opened to be read only.
struct ViewOnly {
    reason: String,
    /// The pages shown are the ones an edit would find under the same numbers.
    numbered: bool,
}

/// What stands in the way of every edit of a file `cos` of which `shown` pages are shown, said when
/// it opens and not once for each edit tried: no save could write it, or an edit of a page could
/// change another one. Commands name a page by its number, which is the renderer's; the edit finds
/// it in the page tree, where a damaged page is not counted, nor one that is listed twice.
fn view_only(cos: &kition_pdf_cos::Document, shown: usize) -> Option<ViewOnly> {
    let listed = [kition_pdf_organize::page_count(cos).unwrap_or(0), kition_pdf_annot::page_refs(cos).map_or(0, |pages| pages.len())];
    let numbered = listed == [shown; 2];
    let unsaveable = cos.check_numbers_left().and_then(|()| kition_pdf_cos::check_rewrite_keeps_objects(cos)).map_err(|e| e.to_string());
    let reason = unsaveable.and_then(|()| kition_pdf_organize::check_page_tree(cos).map_err(|e| e.to_string())).err();
    let reason = reason.or_else(|| {
        let found = listed.into_iter().find(|n| *n != shown)?;
        Some(format!("its page tree is damaged ({shown} pages are shown, and {found} can be found by their number)"))
    })?;
    Some(ViewOnly { reason, numbered })
}

pub struct Document {
    pub id: DocId,
    pub name: String,
    pub path: Option<String>,
    /// The working file: what Save writes.
    pub bytes: Arc<Vec<u8>>,
    /// What is displayed (the page view, `page.render`, page images): `bytes`, plus appearances
    /// drawn for display only for comments and form fields that have none ([`display_bytes`]).
    /// Never saved.
    pub display: Arc<Vec<u8>>,
    pub info: DocInfo,
    pub renderer: RenderPool,
    /// The password the document was opened with (needed to read attachments, etc.).
    pub password: Option<String>,
    /// `true` when there are edits that have not been saved.
    pub dirty: bool,
    /// Bumped on every change to the working file (edit, undo, redo, save); autosave compares it.
    generation: u64,
    /// The generation last handed out by `autosave_snapshots`.
    snapshot_generation: u64,
    /// A recovery snapshot was taken since the file was opened or last saved: a change back to
    /// what the file holds (an undo to the saved state) needs one too, to replace it.
    snapshotted: bool,
    /// Why the document cannot be edited (e.g. encryption), if so. It is read all the same when
    /// only a save stands in the way: [`Session::extract`] takes the pages that can be read. Not
    /// where a page's number is another page's for an edit: such a document is only shown.
    pub read_only_reason: Option<String>,
    /// Interactive form fields of the current state (empty without a form).
    pub form: Arc<Vec<kition_pdf_forms::Field>>,
    /// Page marks present (headers and footers, watermarks, backgrounds), for Update/Remove.
    pub marks: Vec<MarkKind>,
    /// Text and images added with Edit a PDF ▸ Add content (still editable).
    pub added: Vec<kition_pdf_edit::Added>,
    /// Link annotations, for Edit a PDF ▸ Link.
    pub links: Vec<kition_pdf_annot::links::LinkItem>,
    /// Signature fields, validated against the session's trust store (Signatures panel).
    pub signatures: Arc<Vec<SignatureInfo>>,
    trust: Arc<TrustStore>,
    sig_cache: Arc<kition_pdf_sign::DigestCache>,
    editor: Option<Editor>,
    /// What the opening password allows of a document without an editor.
    permissions: Option<kition_pdf_cos::Permissions>,
    config: RenderConfig,
    /// Dynamic XFA forms: what laying the template out produced (pages and fields are
    /// Kition PDF's; XFA viewers draw the form from the XFA packets themselves).
    pub xfa: Option<XfaLayout>,
    /// XFA forms: what was approximated, rewritten or could not be written to the XFA data
    /// (also in `info.warnings`, kept there when the document is re-read).
    pub xfa_warnings: Vec<String>,
    /// The document's KDM state and what it last saw ([`kdm_bridge`]).
    link: kdm_bridge::Link,
    /// Whether the comments panel shows (View ▸ Comments): a view setting, not saved.
    comments_panel: bool,
    /// The identity the comments the next edits write are by ([`Session::set_comment_author`]).
    comment_author: Option<String>,
    /// The comments' user ids the file holds no place for ([`kition_pdf_annot::CommentIds`]): what
    /// [`Document::projection`] and the comment list show when the document's objects do not
    /// hold them (opened again from its file, or saved since).
    comment_ids: kition_pdf_annot::CommentIds,
    undrawn: Undrawn,
}

/// What the edits of this session drew as `?`: characters neither the font of the text nor any other
/// font here has. It is told when they draw and kept by the session, never in the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Undrawn {
    /// How many edits did. The count only grows (an undo draws nothing).
    pub edits: u64,
    /// The characters of the last one, or of the form laid out on open before any edits.
    pub characters: std::collections::BTreeSet<char>,
}

/// Whether the CID font `cid` has serifs, when the file does not hold its glyphs.
fn serif_of_font_not_embedded(cos: &kition_pdf_cos::Document, cid: &kition_pdf_cos::Dict) -> Option<bool> {
    let descriptor = cid.get(b"FontDescriptor").map(|descriptor| cos.resolve(descriptor));
    let Some(descriptor) = descriptor.as_ref().and_then(|descriptor| descriptor.as_dict()) else { return Some(false) };
    if [&b"FontFile"[..], b"FontFile2", b"FontFile3"].iter().any(|file| descriptor.contains(file)) {
        return None;
    }
    // Bit 2 of the descriptor's flags (ISO 32000-2, table 121).
    Some(descriptor.get(b"Flags").map(|flags| cos.resolve(flags)).and_then(|flags| flags.as_int()).is_some_and(|flags| flags & 2 != 0))
}

/// The composite font `font`, when the file does not hold its glyphs and it is of no character
/// collection: the characters its `ToUnicode` map names, or without one those its glyph numbers are.
fn other_font_not_embedded(cos: &kition_pdf_cos::Document, font: &kition_pdf_cos::Dict) -> Option<OtherFontNotEmbedded> {
    let fonts = cos.resolve(font.get(b"DescendantFonts")?);
    let cid = cos.resolve(fonts.as_array()?.first()?);
    let cid = cid.as_dict()?;
    let system = cid.get(b"CIDSystemInfo").map(|system| cos.resolve(system));
    let ordering = system.as_ref().and_then(|system| system.as_dict()?.get(b"Ordering")).map(|name| cos.resolve(name));
    let ordering = ordering.as_ref().and_then(|name| name.as_string()).map(|name| name.bytes.as_slice());
    if matches!(ordering, Some(b"GB1" | b"CNS1" | b"Japan1")) {
        return None;
    }
    let serif = serif_of_font_not_embedded(cos, cid)?;
    let read = kition_pdf_fonts::pdf::Metrics::from_dict(cos, font);
    let name = read.base_font.split_once('+').filter(|_| read.subset).map_or(read.base_font.as_str(), |(_, name)| name).to_owned();
    let mut characters = read.mapped_characters();
    if characters.is_empty() {
        characters = read.cids_with_widths().filter_map(|glyph| kition_pdf_render::numbered_character(&name, glyph)).collect();
    }
    // The renderer takes a font with such a name for one with serifs, whatever its flags say.
    let serif = serif || name.to_ascii_lowercase().contains("times");
    Some(OtherFontNotEmbedded { name, serif, characters })
}

/// The composite fonts a document names and does not embed ([`Document::fonts_not_embedded`]).
#[derive(Clone, Debug, Default)]
pub struct FontsNotEmbedded {
    /// Those of a Chinese or Japanese character collection (Adobe-GB1, Adobe-CNS1, Adobe-Japan1).
    pub cjk: Vec<CjkFontNotEmbedded>,
    pub others: Vec<OtherFontNotEmbedded>,
}

/// One of no character collection, which says itself which characters it shows.
#[derive(Clone, Debug)]
pub struct OtherFontNotEmbedded {
    /// Its `/BaseFont`.
    pub name: String,
    pub serif: bool,
    pub characters: std::collections::BTreeSet<char>,
}

/// One of a Chinese or Japanese character collection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CjkFontNotEmbedded {
    /// Its `/BaseFont`.
    pub name: String,
    /// Of the Japanese character collection; else of a Chinese one.
    pub japanese: bool,
    pub serif: bool,
}

impl Document {
    /// How the document opens (Document Properties ▸ Initial View).
    /// Accessibility ▸ Check for accessibility: the full check (`None` if the document can't be
    /// read for editing).
    pub fn accessibility_check(&self, options: &a11y::Options) -> Option<a11y::Report> {
        self.editor.as_ref().map(|e| a11y::check(&e.cos, options))
    }

    /// The document's typed objects (pages, comments, form fields) with their ids, as its
    /// KDM state holds them ([`projection`]); `None` when it can't be read for editing.
    pub fn projection(&self) -> Option<projection::Projection> {
        self.editor.as_ref().map(|e| {
            let mut projection = self.link.projection(&e.cos);
            projection::with_comment_ids(&mut projection, &self.comment_ids);
            projection
        })
    }

    /// What this session's edits drew as `?`.
    pub fn undrawn(&self) -> &Undrawn {
        &self.undrawn
    }

    /// The comments' user ids the session keeps beside the document (author, mentions), which no
    /// save writes into the file.
    pub fn comment_ids(&self) -> &kition_pdf_annot::CommentIds {
        &self.comment_ids
    }

    /// Takes what the document's objects hold of its comments' user ids into
    /// [`Document::comment_ids`], and shows the session's on the comment list: an author's id is
    /// the session's alone, never a key an object read from a file holds
    /// ([`kition_pdf_annot::CommentIds::for_file`]).
    fn keep_comment_ids(&mut self) {
        if let Some(editor) = self.editor.as_ref() {
            self.comment_ids.harvest(&editor.cos);
        }
        for annotation in &mut self.info.annotations {
            annotation.author_id = annotation.name.as_deref().and_then(|id| self.comment_ids.author(id)).map(str::to_owned);
        }
    }

    /// Gives the comments back user ids a `mirror` comments part holds (Kit UI protocol UI-R8):
    /// `author` (a comment's author's user id) and `mentions` (the people it mentions, for its text
    /// `body`), by the comment's id. The session keeps them ([`Document::comment_ids`]); the file
    /// and the undo history are as they were.
    pub fn restore_comment_ids(&mut self, id: &str, body: &str, author: Option<&str>, mentions: Option<Vec<kition_pdf_annot::CommentMention>>) {
        if let Some(editor) = self.editor.as_ref() {
            self.comment_ids.harvest(&editor.cos);
        }
        if let Some(author) = author {
            self.comment_ids.set_author(id, author);
        }
        if let Some(mentions) = mentions {
            self.comment_ids.set_mentions(id, body, mentions);
        }
        self.keep_comment_ids();
    }

    /// A copy of the document ([`Session::fork`]): the file's bytes and its parsed objects are shared,
    /// what the session keeps beside the file (the comments' user ids among it) is copied.
    fn fork(&self) -> Result<Self, EditError> {
        let editor = self.editor.as_ref().map(|editor| Editor { undo: Vec::new(), redo: Vec::new(), open_steps: 0, ..editor.clone() });
        Ok(Self {
            id: self.id,
            name: self.name.clone(),
            path: self.path.clone(),
            bytes: self.bytes.clone(),
            display: self.display.clone(),
            info: self.info.clone(),
            renderer: RenderPool::new(self.display.clone(), render_threads(), self.config.clone()),
            password: self.password.clone(),
            dirty: self.dirty,
            generation: self.generation,
            snapshot_generation: self.snapshot_generation,
            snapshotted: self.snapshotted,
            read_only_reason: self.read_only_reason.clone(),
            form: self.form.clone(),
            marks: self.marks.clone(),
            added: self.added.clone(),
            links: self.links.clone(),
            signatures: self.signatures.clone(),
            trust: self.trust.clone(),
            sig_cache: self.sig_cache.clone(),
            editor,
            permissions: self.permissions,
            config: self.config.clone(),
            xfa: self.xfa.clone(),
            xfa_warnings: self.xfa_warnings.clone(),
            link: self.link.fork()?,
            comments_panel: self.comments_panel,
            comment_author: self.comment_author.clone(),
            comment_ids: self.comment_ids.clone(),
            undrawn: self.undrawn.clone(),
        })
    }

    /// PDF Optimizer ▸ Audit space usage.
    pub fn audit_space(&self) -> Vec<optimize::SpaceUse> {
        self.editor.as_ref().map(|e| optimize::audit_space(&e.cos, self.bytes.len() as u64)).unwrap_or_default()
    }

    /// Edit a PDF: the images `page` draws (0-based).
    pub fn page_images(&self, page: usize) -> Vec<kition_pdf_edit::PageImage> {
        self.editor.as_ref().and_then(|e| kition_pdf_edit::page_images(&e.cos, page).ok()).unwrap_or_default()
    }

    /// Mixed editable objects on one page. Source inventories are zero-based and added items
    /// appear once. Rectangles are user-space points, independent of the viewer's zoom.
    pub fn editable_objects(&self, page: usize) -> Result<Vec<EditableObject>, String> {
        let editor = self.editor.as_ref().ok_or("the document can't be read")?;
        kition_pdf_edit::editable_objects(&editor.cos, page).map_err(|e| e.to_string())
    }

    /// Displayed top-left-origin motion to a user-space vector. Use the linear map only,
    /// so even a large crop-box origin cannot erase a small drag by cancellation.
    pub fn object_move_offset(&self, page: usize, delta: [f64; 2]) -> Result<[f64; 2], String> {
        let p = self.info.pages.get(page).ok_or("the page no longer exists")?;
        let [x0, y0, x1, y1] = p.crop.map(f64::from);
        let (a, b) = (delta[0] / f64::from(p.width.max(1e-3)), delta[1] / f64::from(p.height.max(1e-3)));
        let (u, v) = match p.rotation {
            90 => (b, -a),
            180 => (-a, -b),
            270 => (-b, a),
            _ => (a, b),
        };
        let offset = [u * (x1 - x0), -v * (y1 - y0)];
        if !offset.iter().all(|v| v.is_finite()) {
            return Err("the move must be finite and non-zero".into());
        }
        Ok(offset)
    }

    /// Save image as: image `index` on `page` as a file (extension, bytes).
    pub fn page_image_file(&self, page: usize, index: usize) -> Result<(&'static str, Vec<u8>), String> {
        let editor = self.editor.as_ref().ok_or("the document can't be read")?;
        let img = self.page_images(page).into_iter().nth(index).ok_or_else(|| format!("page {} has no image {}", page + 1, index + 1))?;
        if img.is_form {
            return Err("grouped Form artwork is not a bitmap; Save Image As is only available for raster images".into());
        }
        kition_pdf_create::image_file(&editor.cos, img.object.ok_or("the image has no object")?)
    }

    /// Edit a PDF ▸ Edit text: the paragraphs on `page` (0-based).
    pub fn text_blocks(&self, page: usize) -> Vec<kition_pdf_edit::TextBlock> {
        self.editor.as_ref().and_then(|e| kition_pdf_edit::text_blocks(&e.cos, page).ok()).unwrap_or_default()
    }

    /// Of each of `blocks` of `page` (0-based), whether it is bold: `None` where nothing in the file tells.
    pub fn bold_of(&self, page: usize, blocks: &[TextBlock]) -> Vec<Option<bool>> {
        self.editor.as_ref().map(|e| kition_pdf_edit::bold_of(&e.cos, page, blocks)).unwrap_or_else(|| vec![None; blocks.len()])
    }

    /// Saved measurement annotations, calculated from their geometry and PDF scales, plus
    /// the ones that couldn't be read (unsupported formats are skipped, not fatal).
    pub fn measurements(&self) -> Result<measure::Listing, String> {
        let e = self.editor.as_ref().ok_or("the document can't be read")?;
        Ok(measure::list(&e.cos))
    }
    pub fn measurement_scale(&self, page: usize, at: measure::Point) -> Result<measure::Scale, String> {
        let e = self.editor.as_ref().ok_or("the document can't be read")?;
        measure::scale_at(&e.cos, page, at).map_err(|e| e.to_string())
    }
    pub fn measurement_to_user(&self, page: usize, point: measure::Point) -> Result<measure::Point, String> {
        let e = self.editor.as_ref().ok_or("the document can't be read")?;
        measure::view_to_user(&e.cos, page, point).map_err(|e| e.to_string())
    }
    pub fn measurement_to_view(&self, page: usize, point: measure::Point) -> Result<measure::Point, String> {
        let e = self.editor.as_ref().ok_or("the document can't be read")?;
        measure::user_to_view(&e.cos, page, point).map_err(|e| e.to_string())
    }
    pub fn measurement_paths(&self, page: usize) -> Result<measure::snap::Geometry, String> {
        let e = self.editor.as_ref().ok_or("the document can't be read")?;
        measure::snap::geometry(&e.cos, page).map_err(|e| e.to_string())
    }

    /// One hash per page of everything its picture is drawn from ([`stamps`]), comparable between
    /// states of the same source: a viewer keeps the pixels of pages whose stamp did not change.
    /// `None` when the document cannot be read for editing or its object graph is too large.
    pub fn page_stamps(&self) -> Option<stamps::PageStamps> {
        self.editor.as_ref().and_then(|e| stamps::page_stamps(&e.cos))
    }

    /// The composite fonts that the document names and does not embed, for a page, a form or an
    /// annotation: other faces draw their text. Reads every object of the file.
    pub fn fonts_not_embedded(&self) -> FontsNotEmbedded {
        let Some(cos) = self.editor.as_ref().map(|e| &e.cos) else { return FontsNotEmbedded::default() };
        let mut found = Vec::new();
        let mut others = Vec::new();
        for (_, object) in cos.scan_objects() {
            let Some(font) = object.as_dict() else { continue };
            if font.name(b"Subtype") == Some(b"Type0") {
                others.extend(other_font_not_embedded(cos, font));
                continue;
            }
            let Some(cid) = Some(font).filter(|font| matches!(font.name(b"Subtype"), Some(b"CIDFontType0" | b"CIDFontType2"))) else {
                continue;
            };
            let value = |dict: &kition_pdf_cos::Dict, key: &[u8]| dict.get(key).map(|value| cos.resolve(value));
            let ordering = value(cid, b"CIDSystemInfo").and_then(|system| value(system.as_dict()?, b"Ordering"));
            let japanese = match ordering.as_ref().and_then(|name| name.as_string()).map(|name| name.bytes.as_slice()) {
                Some(b"GB1" | b"CNS1") => false,
                Some(b"Japan1") => true,
                _ => continue,
            };
            let Some(serif) = serif_of_font_not_embedded(cos, cid) else { continue };
            let font = CjkFontNotEmbedded { name: String::from_utf8_lossy(cid.name(b"BaseFont").unwrap_or_default()).into_owned(), japanese, serif };
            if !found.contains(&font) {
                found.push(font);
            }
        }
        FontsNotEmbedded { cjk: found, others }
    }

    /// Rewrites text of a page on a copy of the document, as [`Edit::EditTextLine`] and
    /// [`Edit::EditTextBlock`] do: what it draws the text with is asked for, and the document stays as
    /// it is.
    pub fn try_text_edit(&self, edit: &Edit) {
        let Some(mut copy) = self.editor.as_ref().map(|e| e.cos.clone()) else { return };
        // A refusal is the command's own to report.
        let _ = match edit {
            Edit::EditTextLine { page, line, text } => kition_pdf_edit::replace_line(&mut copy, *page, *line, text).map(|_| ()),
            Edit::EditTextBlock { page, block, text, style } => {
                kition_pdf_edit::rewrite_block(&mut copy, *page, *block, Some(text), style).map(|_| ())
            }
            _ => Ok(()),
        };
    }

    /// A counter that changes with every edit (for caches of derived data).
    pub fn edit_generation(&self) -> u64 {
        self.generation
    }

    /// Edit a PDF ▸ Edit text: the lines of existing text on `page` (0-based).
    pub fn text_lines(&self, page: usize) -> Vec<kition_pdf_edit::TextLine> {
        self.editor.as_ref().and_then(|e| kition_pdf_edit::text_lines(&e.cos, page).ok()).unwrap_or_default()
    }

    /// Add alternate text: the figures, in document order.
    pub fn figures(&self) -> Vec<a11y::Figure> {
        self.editor.as_ref().map(|e| a11y::figures(&e.cos)).unwrap_or_default()
    }

    /// The edit that fixes `rule`, for the rules with an automatic fix: the document language
    /// (`value` is the language), the title (`value` replaces it; else the current title or the
    /// file name) and the tab order.
    pub fn accessibility_fix(&self, rule: a11y::Rule, value: Option<&str>) -> Result<Edit, String> {
        let value = value.map(str::trim).filter(|v| !v.is_empty());
        match rule {
            a11y::Rule::PrimaryLanguage => {
                let mut v = self.initial_view();
                v.language = Some(value.ok_or("give the document language (for example en-US)")?.to_owned());
                Ok(Edit::SetInitialView(Box::new(v)))
            }
            a11y::Rule::Title => {
                let title = value
                    .map(str::to_owned)
                    .or_else(|| self.info_value("Title").filter(|t| !t.trim().is_empty()))
                    .unwrap_or_else(|| self.name.trim_end_matches(".pdf").trim_end_matches(".PDF").to_owned());
                let mut v = self.initial_view();
                v.display_title = true;
                Ok(Edit::Batch {
                    label: "Set document title".into(),
                    edits: vec![Edit::SetInfo { key: "Title".into(), value: title }, Edit::SetInitialView(Box::new(v))],
                })
            }
            a11y::Rule::TabOrder => Ok(Edit::SetTabOrder { pages: (0..self.info.pages.len()).collect(), order: TabOrder::Structure }),
            other => Err(format!("\"{}\" has no automatic fix", other.name())),
        }
    }

    pub fn initial_view(&self) -> InitialView {
        self.editor.as_ref().map(|e| kition_pdf_organize::initial_view(&e.cos)).unwrap_or_default()
    }

    /// Signed: at least one signature field holds a signature.
    pub fn is_signed(&self) -> bool {
        self.signatures.iter().any(|s| s.signed)
    }

    /// Whether comments are hidden (Comments ▸ Hide all comments).
    pub fn comments_hidden(&self) -> bool {
        self.config.hide_comments
    }

    /// Whether the comments panel shows (View ▸ Comments).
    pub fn comments_panel(&self) -> bool {
        self.comments_panel
    }

    /// Field Properties ▸ Actions: field `name`'s action per trigger (a script the file holds
    /// is listed, never run).
    pub fn field_actions(&self, name: &str) -> Vec<(kition_pdf_forms::Trigger, kition_pdf_forms::FieldAction)> {
        self.editor.as_ref().and_then(|e| kition_pdf_forms::field_actions(&e.cos, name).ok()).unwrap_or_default()
    }

    /// The label of the person's next undo step (engine rule E14a: the person's).
    pub fn can_undo(&self) -> Option<&str> {
        self.can_undo_in(UndoScope::Person)
    }

    pub fn can_redo(&self) -> Option<&str> {
        self.can_redo_in(UndoScope::Person)
    }

    /// The label of `scope`'s next undo step.
    pub fn can_undo_in(&self, scope: UndoScope) -> Option<&str> {
        self.editor.as_ref().and_then(|e| e.undo.iter().rev().find(|u| u.4 == scope)).map(|(l, ..)| l.as_str())
    }

    pub fn can_redo_in(&self, scope: UndoScope) -> Option<&str> {
        self.editor.as_ref().and_then(|e| e.redo.iter().rev().find(|u| u.4 == scope)).map(|(l, ..)| l.as_str())
    }

    /// Whether undoing (`undo`) or redoing the next step puts the document on other bytes than
    /// it is on now: the step crosses a full rewrite (applying redactions, changing security,
    /// sanitizing), which the KDM state records as a rebase, as it records the rewrite itself. A
    /// step past a save is counted too (the saved file is other bytes), which only errs on the
    /// side of coordinating.
    pub fn history_rewrites(&self, undo: bool, scope: UndoScope) -> bool {
        let Some(editor) = self.editor.as_ref() else { return false };
        let step = if undo { editor.undo.iter().rev().find(|u| u.4 == scope) } else { editor.redo.iter().rev().find(|u| u.4 == scope) };
        step.is_some_and(|(_, snapshot, ..)| {
            let (a, b) = (snapshot.bytes(), editor.cos.bytes());
            !(Arc::ptr_eq(a, b) || a.as_slice() == b.as_slice())
        })
    }

    pub fn editable(&self) -> bool {
        self.editor.is_some() && self.read_only_reason.is_none()
    }

    /// Refuses what looks through the document's structure where that could not be read and only its pages are shown: a
    /// check that looked at nothing would answer that there is nothing.
    pub fn check_structure_read(&self) -> Result<(), String> {
        match &self.editor {
            Some(_) => Ok(()),
            None => {
                let why = self.read_only_reason.as_deref().unwrap_or("its structure could not be read");
                Err(format!("only the pages of this document can be shown, so this could not be looked for in it: {why}"))
            }
        }
    }

    /// Refuses what was looked for on `page` (0-based) and not found where the page could not be read in full: it may be in
    /// what was not read.
    pub fn check_page_read(&self, page: usize) -> Result<(), String> {
        self.check_structure_read()?;
        let Some(editor) = &self.editor else { return Ok(()) };
        let leaf = kition_pdf_model::leaves(&editor.cos, &[page]).remove(&page);
        match leaf.and_then(|leaf| kition_pdf_edit::Unread::of(&editor.cos, &leaf.page(&editor.cos)).told()) {
            Some((what, why)) => Err(format!("page {} {what}, so this could not be looked for on it: {why}", page + 1)),
            None => Ok(()),
        }
    }

    /// The error of an edit of a document that is only read.
    fn check_editable(&self) -> Result<(), EditError> {
        if self.editable() { Ok(()) } else { Err(EditError::ReadOnly(self.read_only_reason.clone().unwrap_or_default())) }
    }

    /// Whether the file a save writes opens only with a password; `false` when its password only restricts what may be
    /// done with it.
    pub fn needs_password(&self) -> bool {
        match self.editor.as_ref() {
            Some(editor) => editor.cos.needs_password(),
            None => self.password.as_deref().is_some_and(|password| !password.is_empty()),
        }
    }

    /// What the opening password allows; `None` when the document is not encrypted.
    pub fn permissions(&self) -> Option<kition_pdf_cos::Permissions> {
        self.editor.as_ref().map_or(self.permissions, |e| e.cos.permissions())
    }

    /// Printing is allowed (Table 22, bit 3).
    pub fn allows_printing(&self) -> bool {
        self.permissions().is_none_or(|p| p.print())
    }

    /// Page changes (insert, delete, rotate, move, extract) are allowed.
    pub fn allows_assembly(&self) -> bool {
        self.editable() && self.permissions().is_none_or(|p| p.assemble())
    }

    /// Redaction marks waiting to be applied.
    pub fn redaction_marks(&self) -> usize {
        self.info.annotations.iter().filter(|a| a.subtype == "Redact").count()
    }

    /// The page of each comment a flattening leaves because nothing of it can be drawn
    /// ([`kition_pdf_edit::unflattened`]).
    pub fn unflattened_comments(&self) -> Vec<usize> {
        self.editor.as_ref().map(|editor| kition_pdf_edit::unflattened(&editor.cos)).unwrap_or_default()
    }

    /// Changes to content and document information are allowed.
    pub fn allows_modification(&self) -> bool {
        self.editable() && self.permissions().is_none_or(|p| p.modify())
    }

    /// Filling in form fields is allowed (Table 22, bits 6 and 9).
    pub fn allows_form_filling(&self) -> bool {
        self.editable() && self.permissions().is_none_or(|p| p.fill_forms())
    }

    /// Adding and changing comments is allowed (Table 22, bit 6).
    pub fn allows_annotation(&self) -> bool {
        self.editable() && self.permissions().is_none_or(|p| p.annotate())
    }

    /// The document's security may be changed (Protect, Remove security): it is editable and,
    /// if encrypted, was opened with the owner password.
    pub fn allows_security_change(&self) -> bool {
        self.editable() && self.permissions().is_none_or(|p| unrestricted(&p))
    }

    /// A summary of the document's security for Document Properties ▸ Security, including
    /// protection applied in this session (written by the next save).
    pub fn security_summary(&self) -> Option<SecuritySummary> {
        let editor = self.editor.as_ref()?;
        let h = editor.cos.output_handler()?;
        let d = h.dict();
        let stream = d.crypt_filters.iter().find(|(name, _)| *name == d.stm_f).map(|(_, m)| *m);
        let method = match (d.v, stream) {
            (1..=3, _) if d.length_bits <= 40 => "RC4, 40-bit",
            (1..=3, _) | (_, Some(kition_pdf_cos::CryptMethod::Rc4)) => "RC4, 128-bit",
            (_, Some(kition_pdf_cos::CryptMethod::Aes128)) => "AES, 128-bit",
            (_, Some(kition_pdf_cos::CryptMethod::Aes256)) => "AES, 256-bit",
            _ => "Attachments only",
        };
        let pending = editor.cos.encryption_changed() || editor.keys.protection_pending;
        let permissions = if pending { kition_pdf_cos::Permissions { bits: h.permissions().bits, owner: false } } else { h.permissions() };
        Some(SecuritySummary { method: method.into(), owner: h.auth() == kition_pdf_cos::Auth::Owner && !pending, permissions, pending })
    }

    /// The comment at `(page, index)` and every reply under it, at any depth ([`kition_pdf_annot::with_replies`]).
    pub fn with_replies(&self, page: usize, index: usize) -> Vec<(usize, usize)> {
        self.editor.as_ref().map_or_else(|| vec![(page, index)], |e| kition_pdf_annot::with_replies(&e.cos, page, index))
    }

    /// The comment at `(page, index)` and every other that its deletion concerns ([`kition_pdf_annot::deleted_with`]).
    pub fn deleted_with(&self, page: usize, index: usize) -> Vec<(usize, usize)> {
        self.editor.as_ref().map_or_else(|| vec![(page, index)], |e| kition_pdf_annot::deleted_with(&e.cos, page, index))
    }

    /// The replies that the deletion of the comment at `(page, index)` leaves without what they answer
    /// ([`kition_pdf_annot::left_by_deletion`]).
    pub fn left_by_deletion(&self, page: usize, index: usize) -> Vec<(usize, usize)> {
        self.editor.as_ref().map_or_else(Vec::new, |e| kition_pdf_annot::left_by_deletion(&e.cos, page, index))
    }

    /// Whether each of the comments at `places` is deleted by itself ([`kition_pdf_annot::stand_alone`]).
    pub fn stand_alone(&self, places: &[(usize, usize)]) -> bool {
        self.editor.as_ref().is_none_or(|e| kition_pdf_annot::stand_alone(&e.cos, places))
    }

    /// Comment properties of the comment at `(page, index)` (Comment Properties dialog).
    pub fn comment_props(&self, page: usize, index: usize) -> Option<kition_pdf_annot::Props> {
        self.editor.as_ref().and_then(|e| kition_pdf_annot::props(&e.cos, page, index))
    }

    /// A form field's Appearance-tab look (borders, colours, font).
    pub fn field_look(&self, name: &str) -> Option<kition_pdf_forms::Look> {
        let e = self.editor.as_ref()?;
        let f = self.form.iter().find(|f| f.name == name)?;
        Some(kition_pdf_forms::look(&e.cos, f))
    }

    /// A check box's or radio button's mark (Field Properties ▸ Options), `None` for other fields.
    pub fn field_check_style(&self, name: &str) -> Option<CheckStyle> {
        let e = self.editor.as_ref()?;
        let f = self.form.iter().find(|f| f.name == name)?;
        matches!(f.kind, FormFieldKind::CheckBox | FormFieldKind::Radio).then(|| kition_pdf_forms::check_style(&e.cos, f))
    }

    /// What the document's annotations write on its pages beside their comments' text
    /// ([`kition_pdf_annot::captions`]).
    pub fn captions(&self) -> Vec<String> {
        self.editor.as_ref().map(|e| kition_pdf_annot::captions(&e.cos)).unwrap_or_default()
    }

    /// Remove Hidden Information: what each category would remove.
    pub fn hidden_info(&self) -> Vec<(Hidden, usize)> {
        self.editor.as_ref().map(|e| kition_pdf_redact::sanitize::scan(&e.cos)).unwrap_or_default()
    }

    /// Every page's media, crop, bleed, trim and art boxes (user space), for Set Page Boxes.
    pub fn page_boxes(&self) -> Vec<[[f64; 4]; 5]> {
        self.editor.as_ref().and_then(|e| kition_pdf_organize::page_boxes(&e.cos).ok()).unwrap_or_default()
    }

    /// Current value of a document-information entry (Title, Author, …).
    pub fn info_value(&self, key: &str) -> Option<String> {
        self.editor.as_ref().and_then(|e| kition_pdf_organize::info(&e.cos, key))
    }

    /// The name shown on the tab and window: the document title when the document asks for it
    /// (Initial View ▸ Show: Document Title) and has a real one, else the file name.
    pub fn display_name(&self) -> String {
        self.editor
            .as_ref()
            .filter(|e| kition_pdf_organize::displays_doc_title(&e.cos))
            .and_then(|e| kition_pdf_organize::info(&e.cos, "Title"))
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty() && !is_placeholder_title(t))
            .unwrap_or_else(|| self.name.clone())
    }

    /// Where each saved revision of the file ends (oldest first; `bytes[..end]` is that
    /// revision). Unsaved edits aren't a revision yet.
    pub fn revision_ends(&self) -> Vec<usize> {
        self.editor.as_ref().map(|e| e.cos.revision_ends()).unwrap_or_default()
    }

    /// How many earlier revisions the file has in it once it is saved as it is now, each with what was changed or deleted
    /// after it: unsaved edits are written after the file as it was, unless the whole file is written anew (an edit that
    /// needs that has it done at once, and the edits after it are written after that). `None` where that is not known: the
    /// index of the file had to be rebuilt, so where a revision ends was not read, and the file stays as it is until
    /// something is changed in it, which writes it anew.
    pub fn earlier_revisions(&self) -> Option<usize> {
        let cos = &self.editor.as_ref()?.cos;
        let changed = cos.is_modified();
        if cos.full_save_required() || cos.encryption_changed() || (changed && cos.revisions().is_empty()) {
            return Some(0);
        }
        (!cos.revisions().is_empty()).then(|| cos.revision_ends().len().saturating_sub(usize::from(!changed)))
    }

    /// Why what is hidden in the document cannot be taken out of it ([`Edit::RemoveHidden`], [`Edit::Sanitize`]), which
    /// writes the whole file anew.
    pub fn removal_refused(&self) -> Option<EditError> {
        let allowed = || {
            self.check_editable()?;
            self.permissions().map_or(Ok(()), |allows| check_permission(&Edit::Sanitize, &allows))?;
            let cos = self.editor.as_ref().map(|editor| &editor.cos);
            if self.is_signed() && cos.is_some_and(|cos| !(cos.full_save_required() || cos.encryption_changed())) {
                return Err(EditError::SignedRewrite(Edit::Sanitize.label()));
            }
            cos.map_or(Ok(()), |cos| kition_pdf_cos::check_write_capability(cos, true)).map_err(|e| EditError::Write(e.to_string()))
        };
        allowed().err()
    }

    /// Notes about damage repaired while opening (Document Properties ▸ Advanced, notices).
    pub fn repair_log(&self) -> Vec<String> {
        self.editor.as_ref().map(|e| e.cos.repair_log().to_vec()).unwrap_or_default()
    }
}

/// A title that names no document: what a web browser writes when it saves a blank page or a
/// pop-up as PDF (`about:blank`), another browser-internal address, or a bare "Untitled". Such a
/// title says less than the file name, so the file name is shown instead. An address is one
/// word: "About: our company" is a real title.
fn is_placeholder_title(title: &str) -> bool {
    let t = title.trim().to_lowercase();
    let address = !t.contains(char::is_whitespace) && ["about:", "blob:", "data:"].iter().any(|p| t.starts_with(p));
    address || t == "untitled"
}

/// What is displayed: the working file, plus (in memory only, never saved) the appearances
/// Kition PDF draws for comments that have none ([`kition_pdf_annot::with_missing_appearances`]) and
/// for the form fields the file leaves to its viewer ([`kition_pdf_forms::with_missing_appearances`]).
/// The working file is unchanged, and so is everything that reads it (saving, signatures, …).
fn display_bytes(editor: Option<&Editor>, bytes: &Arc<Vec<u8>>) -> Arc<Vec<u8>> {
    let drawn = |e: &Editor| {
        let comments = kition_pdf_annot::with_missing_appearances(&e.cos);
        // What a field shows is told by the edit that writes it, not by each one after it.
        let fields = kition_pdf_fonts::undrawn::untold(|| kition_pdf_forms::with_missing_appearances(comments.as_ref().unwrap_or(&e.cos)));
        fields.or(comments)
    };
    let Some(display) = editor.and_then(drawn) else { return bytes.clone() };
    // Writing fails only as saving the document would; the page then shows as it always did.
    write_incremental(&display, &SaveOptions::default()).map(Arc::new).unwrap_or_else(|_| bytes.clone())
}

fn render_threads() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8) - 1
}

/// Render `doc` with the layer visibility in its `info.layers`.
fn use_layer_choices(doc: &mut Document) {
    let overrides: Vec<(i32, i32, bool)> = doc.info.layers.iter().map(|l| (l.id.0 as i32, l.id.1 as i32, l.visible)).collect();
    doc.config.layers = Arc::new(overrides);
    doc.renderer = RenderPool::new(doc.display.clone(), render_threads(), doc.config.clone());
}

/// Apply a set-layer-visibility action to `layers`, one change at a time, so a toggle flips the
/// state the changes before it left. Returns whether any layer ended up changed.
fn apply_layer_state(layers: &mut [Layer], groups: &[Vec<(u32, u16)>], changes: &[(LayerOp, (u32, u16))], preserve_rb: bool) -> bool {
    let before: Vec<bool> = layers.iter().map(|l| l.visible).collect();
    let index: std::collections::HashMap<(u32, u16), usize> = layers.iter().enumerate().map(|(i, l)| (l.id, i)).collect();
    for &(op, ocg) in changes {
        let Some(layer) = index.get(&ocg).and_then(|&i| layers.get_mut(i)) else { continue };
        let on = match op {
            LayerOp::On => true,
            LayerOp::Off => false,
            LayerOp::Toggle => !layer.visible,
        };
        layer.visible = on;
        // Turning a layer off leaves the rest of its groups alone.
        if on && preserve_rb {
            for other in groups.iter().filter(|g| g.contains(&ocg)).flatten().filter(|&&o| o != ocg) {
                if let Some(l) = index.get(other).and_then(|&i| layers.get_mut(i)) {
                    l.visible = false;
                }
            }
        }
    }
    layers.iter().zip(before).any(|(l, was)| l.visible != was)
}

/// A file to combine: its name (the bookmark title), bytes, and page range (`None`: all).
pub type CombineSource = (String, Arc<Vec<u8>>, Option<String>);

/// A bookmark as the bookmark list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct BookmarkRow {
    /// Child indices from the top level, 0-based, as the edit functions take them.
    pub path: Vec<usize>,
    pub title: String,
    /// Shown expanded (a positive `/Count`).
    pub open: bool,
    /// The 0-based page it goes to.
    pub page: Option<usize>,
}

/// One page of the bookmark list, in outline order.
#[derive(Clone, Debug, PartialEq)]
pub struct BookmarkPage {
    pub rows: Vec<BookmarkRow>,
    /// Where the next page starts, or `None` at the end.
    pub next: Option<usize>,
    /// Set only when the document's structure could not be read for editing: its listing then
    /// comes from the viewer's copy of the outline, which is shorter than the file's.
    pub truncated: bool,
}

/// The rows of a viewer outline, in outline order, with their paths.
fn outline_rows(items: &[kition_pdf_render::OutlineItem]) -> Vec<BookmarkRow> {
    let mut rows = Vec::new();
    // One entry per open level: its items, and how many of them have been listed.
    let mut levels: Vec<(&[kition_pdf_render::OutlineItem], usize)> = vec![(items, 0)];
    while let Some(&(list, next)) = levels.last() {
        let Some(item) = list.get(next) else {
            levels.pop();
            continue;
        };
        if let Some(top) = levels.last_mut() {
            top.1 += 1;
        }
        let path: Vec<usize> = levels.iter().map(|(_, listed)| listed.saturating_sub(1)).collect();
        rows.push(BookmarkRow { path, title: item.title.clone(), open: item.open, page: item.page });
        if !item.children.is_empty() {
            levels.push((&item.children, 0));
        }
    }
    rows
}

/// A document's working file captured for crash recovery.
#[derive(Clone, Debug)]
pub struct RecoverySnapshot {
    pub doc: DocId,
    pub name: String,
    pub path: Option<String>,
    pub bytes: Arc<Vec<u8>>,
    /// The snapshot is encrypted (recovering it asks for the password again).
    pub encrypted: bool,
}

/// Document Properties ▸ Security.
#[derive(Clone, Debug, PartialEq)]
pub struct SecuritySummary {
    /// "AES, 256-bit" etc.
    pub method: String,
    /// Opened with the owner password (no restrictions apply).
    pub owner: bool,
    /// For pending protection: the restrictions as they will apply to others.
    pub permissions: kition_pdf_cos::Permissions,
    /// Set in this session; written by the next save.
    pub pending: bool,
}

/// What printing a protected document allows (Printing allowed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Printing {
    None,
    /// "Low Resolution (150 dpi)".
    Low,
    High,
}

/// What changes a protected document allows (Changes allowed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Changes {
    None,
    /// "Inserting, deleting, and rotating pages".
    Pages,
    /// "Filling in form fields and signing existing signature fields".
    FillSign,
    /// "Commenting, filling in form fields, and signing existing signature fields".
    CommentFillSign,
    /// "Any except extracting pages".
    AnyExceptExtract,
}

/// Password protection to apply (Protect Using Password and its Advanced options).
#[derive(Clone, PartialEq)]
pub struct Protection {
    /// Required to open the document (the user password).
    pub open_password: Option<String>,
    /// Required to change security and lift the restrictions below (the owner password).
    pub permissions_password: Option<String>,
    pub printing: Printing,
    pub changes: Changes,
    /// "Enable copying of text, images, and other content".
    pub copy: bool,
    /// "Enable text access for screen reader devices".
    pub accessibility: bool,
    /// Compatibility level; AES-256 (Acrobat X and later) by default.
    pub algorithm: kition_pdf_cos::Algorithm,
    /// `false`: "Encrypt all document contents except metadata".
    pub encrypt_metadata: bool,
}

impl std::fmt::Debug for Protection {
    // Never print passwords (edits end up in logs and error messages).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Protection")
            .field("open_password", &self.open_password.as_ref().map(|_| "…"))
            .field("permissions_password", &self.permissions_password.as_ref().map(|_| "…"))
            .field("printing", &self.printing)
            .field("changes", &self.changes)
            .field("copy", &self.copy)
            .field("accessibility", &self.accessibility)
            .field("algorithm", &self.algorithm)
            .field("encrypt_metadata", &self.encrypt_metadata)
            .finish()
    }
}

impl Default for Protection {
    /// The defaults: AES-256, printing and accessibility allowed, no changes, no copying.
    fn default() -> Self {
        Self {
            open_password: None,
            permissions_password: None,
            printing: Printing::High,
            changes: Changes::None,
            copy: false,
            accessibility: true,
            algorithm: kition_pdf_cos::Algorithm::Aes256,
            encrypt_metadata: true,
        }
    }
}

impl Protection {
    /// The `/P` permission bits (ISO 32000-2 Table 22) for these choices.
    pub fn permission_bits(&self) -> i32 {
        let bit = |n: u32| 1i32 << (n - 1);
        if self.permissions_password.is_none() {
            return -1; // nothing restricted without a permissions password
        }
        let mut p = 0;
        match self.printing {
            Printing::None => {}
            Printing::Low => p |= bit(3),
            Printing::High => p |= bit(3) | bit(12),
        }
        p |= match self.changes {
            Changes::None => 0,
            Changes::Pages => bit(11),
            Changes::FillSign => bit(9),
            Changes::CommentFillSign => bit(6) | bit(9),
            Changes::AnyExceptExtract => bit(4) | bit(6) | bit(9),
        };
        if self.copy {
            p |= bit(5) | bit(10);
        }
        if self.accessibility {
            p |= bit(10);
        }
        p
    }

    fn validate(&self) -> Result<(), EditError> {
        let bad = |m: &str| Err(EditError::Protection(m.to_string()));
        match (&self.open_password, &self.permissions_password) {
            (None, None) => return bad("enter a password to open the document, a permissions password, or both"),
            (Some(a), Some(b)) if a == b => return bad("the open password and the permissions password must be different"),
            _ => {}
        }
        if [&self.open_password, &self.permissions_password].into_iter().flatten().any(|p| p.is_empty()) {
            return bad("passwords can't be empty");
        }
        if self.algorithm != kition_pdf_cos::Algorithm::Aes256
            && [&self.open_password, &self.permissions_password].into_iter().flatten().any(|p| p.chars().any(|c| !(' '..='~').contains(&c)))
        {
            return bad("this compatibility level supports only plain ASCII passwords; use AES-256 (Acrobat X and later)");
        }
        Ok(())
    }
}

/// Edits that can be applied to a document. Page indices are 0-based.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    RotatePages {
        pages: Vec<usize>,
        degrees: i64,
    },
    DeletePages {
        pages: Vec<usize>,
    },
    MovePages {
        pages: Vec<usize>,
        to: usize,
    },
    InsertBlankPage {
        at: usize,
        width: f64,
        height: f64,
    },
    /// Copies of `pages` inserted after the last of them.
    DuplicatePages {
        pages: Vec<usize>,
    },
    /// Replace Pages: the content of `pages` is replaced by `src_pages` of another PDF; the
    /// pages' links, comments and bookmarks stay.
    ReplacePages {
        pages: Vec<usize>,
        name: String,
        bytes: Arc<Vec<u8>>,
        src_pages: Vec<usize>,
    },
    /// Set Page Boxes / Crop: set (or reset) one box on `pages`.
    SetPageBox {
        pages: Vec<usize>,
        which: PageBox,
        spec: BoxSpec,
    },
    SetInfo {
        key: String,
        value: String,
    },
    /// Insert pages from another PDF (all pages when `pages` is `None`) at position `at`.
    InsertPagesFrom {
        name: String,
        bytes: Arc<Vec<u8>>,
        pages: Option<Vec<usize>>,
        at: usize,
    },
    /// Add a bookmark to `page` as child `index` of the bookmark at `parent` (`[]` = top level).
    AddBookmark {
        parent: Vec<usize>,
        index: usize,
        title: String,
        page: usize,
    },
    RenameBookmark {
        path: Vec<usize>,
        title: String,
    },
    /// Delete a bookmark and the bookmarks under it.
    DeleteBookmark {
        path: Vec<usize>,
    },
    /// Move a bookmark to child `index` of `to_parent` (indices after removing it).
    MoveBookmark {
        from: Vec<usize>,
        to_parent: Vec<usize>,
        index: usize,
    },
    /// Point a bookmark at another page.
    SetBookmarkPage {
        path: Vec<usize>,
        page: usize,
    },
    /// Bookmarks for the tagged headings (H, H1–H6), nested by level under a new first
    /// "Untitled" bookmark (New Bookmarks from Structure).
    BookmarksFromStructure,
    /// Label pages `from..=to` (0-based) (Number pages); later pages keep their labels.
    NumberPages {
        from: usize,
        to: usize,
        style: kition_pdf_organize::LabelStyle,
        prefix: String,
        first: u32,
    },
    /// Add a calibrated distance, perimeter or area annotation.
    AddMeasurement(measure::NewMeasurement),
    /// Store a drawing scale for a rectangular viewport (PDF user space).
    SetMeasurementScale {
        page: usize,
        bbox: [f64; 4],
        name: String,
        scale: measure::Scale,
    },
    /// Add a comment (sticky note, highlight, shape, drawing, text box…).
    AddAnnotation(NewAnnotation),
    /// A custom stamp from a picture file (a PDF page or an image) on `page`, upright as the page
    /// is shown. A zero-size `rect` is a point: the stamp is centred there at its natural size (at
    /// most 200 pt).
    AddCustomStamp {
        page: usize,
        rect: [f64; 4],
        name: String,
        file: MarkFile,
        author: String,
    },
    /// Delete the comment at `index` in the page's `/Annots`, with its pop-up and replies.
    DeleteAnnotation {
        page: usize,
        index: usize,
    },
    SetAnnotationContents {
        page: usize,
        index: usize,
        text: String,
    },
    ReplyToAnnotation {
        page: usize,
        index: usize,
        text: String,
        author: String,
    },
    /// Set the people the comment at `index` mentions, replacing its mentions, checked against its
    /// text (`kition_pdf_annot::set_mentions`); none removes them.
    SetAnnotationMentions {
        page: usize,
        index: usize,
        mentions: Vec<kition_pdf_annot::CommentMention>,
    },
    /// `edit` (a new comment, a reply, or a comment's new text), then the people the comment it
    /// writes mentions, replacing the comment's, checked against its text
    /// (`kition_pdf_annot::set_mentions`): one step.
    WithMentions {
        edit: Box<Edit>,
        mentions: Vec<kition_pdf_annot::CommentMention>,
    },
    /// Set status (a state reply by `author`).
    SetAnnotationStatus {
        page: usize,
        index: usize,
        state: ReviewState,
        author: String,
    },
    /// The Eraser: rub out the parts of drawing `(page, index)` near `path` (user space).
    EraseInk {
        page: usize,
        index: usize,
        path: Vec<[f64; 2]>,
        radius: f64,
    },
    /// Replace Text: strike out `quads` and add a grouped caret holding `text`.
    ReplaceText {
        page: usize,
        quads: Vec<[f64; 8]>,
        text: String,
        author: String,
        strike: Style,
        caret: Style,
    },
    /// Mark with checkmark (a hidden `/StateModel /Marked` reply by `author`).
    MarkAnnotation {
        page: usize,
        index: usize,
        marked: bool,
        author: String,
    },
    /// Properties ▸ Locked.
    LockAnnotation {
        page: usize,
        index: usize,
        locked: bool,
    },
    MoveAnnotation {
        page: usize,
        index: usize,
        dx: f64,
        dy: f64,
    },
    /// Resize a rectangle, oval or text box.
    ResizeAnnotation {
        page: usize,
        index: usize,
        rect: [f64; 4],
    },
    StyleAnnotation {
        page: usize,
        index: usize,
        color: Option<DeviceColor>,
        opacity: Option<f64>,
        width: Option<f64>,
        /// Line or polyline: two endings. Callout: one. `None` leaves `/LE` unchanged.
        endings: Option<Vec<kition_pdf_annot::LineEnding>>,
    },
    /// Fill a rectangle, oval or polygon comment, or remove its fill (`None`).
    FillAnnotation {
        page: usize,
        index: usize,
        fill: Option<DeviceColor>,
    },
    /// Comment properties ▸ General / note icon.
    SetAnnotationInfo {
        page: usize,
        index: usize,
        author: Option<String>,
        subject: Option<String>,
        icon: Option<NoteIcon>,
    },
    /// Fill in a form field.
    SetFieldValue {
        name: String,
        value: FieldValue,
    },
    /// Clear form: the named fields (all when `None`) back to their defaults.
    ResetForm {
        names: Option<Vec<String>>,
    },
    /// Prepare a form: add a field on a page (`rect` in PDF user space); `name` defaults to
    /// The next free name ("Text1", "Check Box2", …).
    AddField {
        page: usize,
        rect: [f64; 4],
        kind: NewField,
        name: Option<String>,
    },
    /// Field Properties ▸ General / Options.
    SetFieldProps {
        name: String,
        props: Box<FieldProps>,
    },
    /// An image field (or any button): show this image file (PNG, JPEG, TIFF, GIF, BMP).
    SetFieldImage {
        name: String,
        image: Arc<Vec<u8>>,
    },
    /// Duplicate a field onto other pages (same field, shared value).
    DuplicateField {
        name: String,
        pages: Vec<usize>,
    },
    DeleteField {
        name: String,
    },
    /// Page properties ▸ Tab order, for pages (0-based).
    SetTabOrder {
        pages: Vec<usize>,
        order: TabOrder,
    },
    /// Document Properties ▸ Initial View (and the language and binding).
    SetInitialView(Box<InitialView>),
    /// Add alternate text: set (or clear, with `None`) a figure's alternate text. `figure` is
    /// the figure element's object number (from `Document::figures`).
    SetAltText {
        figure: u32,
        alt: Option<String>,
    },
    /// Add alternate text ▸ Decorative figure: the figure's content becomes an artifact.
    MarkDecorative {
        figure: u32,
    },
    /// Standards ▸ Save as PDF/A: fix what can be fixed for `level` (fonts that aren't embedded,
    /// metadata, output intent, forbidden actions, annotation flags, …).
    ConvertPdfA {
        level: kition_pdf_preflight::Level,
    },
    /// Scan & OCR ▸ Recognize text: put recognised words on `page` as invisible text over the
    /// image (from [`ocr::OcrJob::run`]).
    AddOcrText {
        page: usize,
        words: Vec<kition_pdf_ocr::PlacedWord>,
    },
    /// Edit a PDF ▸ Edit text: replace the text of line `line` (from `Document::text_lines`) on
    /// `page`, in its own font when it can show it, else in Helvetica.
    EditTextLine {
        page: usize,
        line: usize,
        text: String,
    },
    /// Edit a PDF ▸ an existing image on `page` (index from `Document::page_images`).
    EditPageImage {
        page: usize,
        index: usize,
        change: ImageEdit,
    },
    /// Move mixed existing and added objects together. References resolve before any change;
    /// offset is a user-space vector. No retyping, reflow or font substitution is involved.
    MoveObjects {
        page: usize,
        objects: Vec<ObjectTarget>,
        offset: [f64; 2],
    },
    /// Edit text in a paragraph box: replace paragraph `block` (from `Document::text_blocks`),
    /// rewrapped to the box's width.
    EditTextBlock {
        page: usize,
        block: usize,
        text: String,
        /// Formatting changes (font, size, colour, alignment); default keeps the paragraph's.
        style: kition_pdf_edit::BlockStyle,
    },
    /// Order tabs manually: move a field one place earlier or later on its page.
    MoveInTabOrder {
        name: String,
        earlier: bool,
    },
    /// Add a header and footer (with `replace`, existing ones on those pages go first).
    AddHeaderFooter {
        pages: Vec<usize>,
        settings: HeaderFooter,
        replace: bool,
    },
    /// `file`: a picture from a file (an image, or a page of a PDF) instead of text.
    AddWatermark {
        pages: Vec<usize>,
        settings: Watermark,
        replace: bool,
        file: Option<MarkFile>,
    },
    /// `file`: a picture from a file instead of a colour.
    AddBackground {
        pages: Vec<usize>,
        settings: Background,
        replace: bool,
        file: Option<MarkFile>,
    },
    /// Remove every mark of a kind from the selected pages.
    RemoveMarks {
        pages: Vec<usize>,
        kind: MarkKind,
    },
    /// Edit a PDF ▸ Add content ▸ Text (`text.rect` in display space).
    AddText {
        page: usize,
        text: AddedText,
    },
    /// Edit a PDF ▸ Add content ▸ Image: an image file placed at `rect` (display space), or at
    /// its natural size centred on the page (shrunk to fit).
    AddImage {
        page: usize,
        rect: Option<[f64; 4]>,
        name: String,
        bytes: Arc<Vec<u8>>,
    },
    /// Move, resize, retype or reformat an added item (`index` among the page's added items).
    UpdateContent {
        page: usize,
        index: usize,
        content: AddedContent,
    },
    DeleteContent {
        page: usize,
        index: usize,
    },
    /// Replace an added image with another file (keeping its box and transforms).
    ReplaceImage {
        page: usize,
        index: usize,
        name: String,
        bytes: Arc<Vec<u8>>,
    },
    /// Apply redaction marks (all, or those on `pages`): remove what they cover for good.
    ApplyRedactions {
        pages: Option<Vec<usize>>,
    },
    /// Remove redaction marks without applying them.
    ClearRedactions,
    /// Edit a PDF ▸ Link: a new link over `rect` (user space).
    AddLink {
        page: usize,
        rect: [f64; 4],
        action: LinkAction,
        style: LinkStyle,
    },
    /// Link Properties (`index` in the page's `/Annots`).
    SetLink {
        page: usize,
        index: usize,
        rect: Option<[f64; 4]>,
        action: Option<LinkAction>,
        style: Option<LinkStyle>,
    },
    DeleteLink {
        page: usize,
        index: usize,
    },
    /// Remove all links (on `pages`, or everywhere).
    RemoveLinks {
        pages: Option<Vec<usize>>,
    },
    /// Create links from URLs in the text: (page, line rects in user space, URI).
    AddLinks {
        links: Vec<(usize, Vec<[f64; 4]>, String)>,
        style: LinkStyle,
    },
    /// Import comments and/or form data (XFDF, FDF, XML, CSV, tab-delimited text).
    ImportData {
        name: String,
        bytes: Arc<Vec<u8>>,
    },
    /// Remove Hidden Information: the chosen categories.
    RemoveHidden {
        which: Vec<Hidden>,
    },
    /// Sanitize Document: every category, then a full rewrite on save.
    Sanitize,
    /// Flatten comments and/or form fields on every page into page content.
    Flatten {
        comments: bool,
        fields: bool,
    },
    /// Bake Fill & Sign text, marks and signatures into the page. Other comments and fields stay.
    /// A no-op (no undo step) when the document has none.
    FlattenFillSign,
    /// Protect with passwords and permissions (written by the next save, which is a full rewrite).
    Protect(Protection),
    /// Remove password security (needs the owner password).
    RemoveProtection,
    /// Several edits applied as one undoable step (all or nothing).
    Batch {
        label: String,
        edits: Vec<Edit>,
    },
}

impl Edit {
    /// Label for the Edit menu and history ("Undo Rotate pages").
    pub fn label(&self) -> String {
        match self {
            Edit::RotatePages { pages, .. } => plural("Rotate page", pages.len()),
            Edit::DeletePages { pages } => plural("Delete page", pages.len()),
            Edit::MovePages { pages, .. } => plural("Move page", pages.len()),
            Edit::InsertBlankPage { .. } => "Insert blank page".into(),
            Edit::DuplicatePages { pages } => plural("Duplicate page", pages.len()),
            Edit::ReplacePages { pages, .. } => plural("Replace page", pages.len()),
            Edit::SetPageBox { pages, which: PageBox::Crop, .. } => plural("Crop page", pages.len()),
            Edit::SetPageBox { .. } => "Set page boxes".into(),
            Edit::SetInfo { key, .. } => format!("Change {key}"),
            Edit::InsertPagesFrom { name, .. } => format!("Insert pages from {name}"),
            Edit::AddBookmark { .. } => "Add bookmark".into(),
            Edit::RenameBookmark { .. } => "Rename bookmark".into(),
            Edit::DeleteBookmark { .. } => "Delete bookmark".into(),
            Edit::MoveBookmark { .. } => "Move bookmark".into(),
            Edit::SetBookmarkPage { .. } => "Set bookmark destination".into(),
            Edit::BookmarksFromStructure => "New bookmarks from structure".into(),
            Edit::NumberPages { .. } => "Number pages".into(),
            Edit::AddMeasurement(m) => format!("Measure {}", m.kind.name()),
            Edit::SetMeasurementScale { .. } => "Set measurement scale".into(),
            Edit::AddAnnotation(a) => format!("Add {}", annotation_noun(&a.shape)),
            Edit::AddCustomStamp { .. } => "Add stamp".into(),
            Edit::DeleteAnnotation { .. } => "Delete comment".into(),
            Edit::SetAnnotationContents { .. } => "Edit comment".into(),
            Edit::ReplyToAnnotation { .. } => "Reply".into(),
            Edit::SetAnnotationMentions { .. } => "Edit comment".into(),
            Edit::SetAnnotationStatus { state, .. } => format!("Set status {}", state.name()),
            Edit::ReplaceText { .. } => "Replace text".into(),
            Edit::EraseInk { .. } => "Erase".into(),
            Edit::MarkAnnotation { marked: true, .. } => "Mark with checkmark".into(),
            Edit::MarkAnnotation { .. } => "Remove checkmark".into(),
            Edit::LockAnnotation { locked: true, .. } => "Lock comment".into(),
            Edit::LockAnnotation { .. } => "Unlock comment".into(),
            Edit::MoveAnnotation { .. } => "Move comment".into(),
            Edit::ResizeAnnotation { .. } => "Resize comment".into(),
            Edit::StyleAnnotation { .. } | Edit::FillAnnotation { .. } | Edit::SetAnnotationInfo { .. } => "Change comment properties".into(),
            Edit::SetFieldValue { name, .. } => format!("Fill in {name}"),
            Edit::SetFieldImage { name, .. } => format!("Set the image of {name}"),
            Edit::ResetForm { .. } => "Clear form".into(),
            Edit::AddField { .. } => "Add field".into(),
            Edit::SetFieldProps { .. } => "Change field properties".into(),
            Edit::DeleteField { .. } => "Delete field".into(),
            Edit::DuplicateField { .. } => "Duplicate field".into(),
            Edit::SetTabOrder { .. } | Edit::MoveInTabOrder { .. } => "Set tab order".into(),
            Edit::SetInitialView(_) => "Change initial view".into(),
            Edit::SetAltText { .. } => "Set alternate text".into(),
            Edit::MarkDecorative { .. } => "Mark figure as decorative".into(),
            Edit::AddOcrText { .. } => "Recognize text".into(),
            Edit::ConvertPdfA { level } => format!("Save as {}", level.label()),
            Edit::EditTextLine { .. } | Edit::EditTextBlock { .. } => "Edit text".into(),
            Edit::MoveObjects { objects, .. } => plural("Move object", objects.len()),
            Edit::EditPageImage { change, .. } => match change {
                ImageEdit::Move(_) => "Move image".into(),
                ImageEdit::Rotate(_) => "Rotate image".into(),
                ImageEdit::Flip { .. } => "Flip image".into(),
                ImageEdit::Replace { .. } => "Replace image".into(),
                ImageEdit::Delete => "Delete image".into(),
            },
            Edit::AddHeaderFooter { replace: false, .. } => "Add header & footer".into(),
            Edit::AddHeaderFooter { .. } => "Update header & footer".into(),
            Edit::AddWatermark { replace: false, .. } => "Add watermark".into(),
            Edit::AddWatermark { .. } => "Update watermark".into(),
            Edit::AddBackground { replace: false, .. } => "Add background".into(),
            Edit::AddBackground { .. } => "Update background".into(),
            Edit::RemoveMarks { kind: MarkKind::HeaderFooter, .. } => "Remove header & footer".into(),
            Edit::RemoveMarks { kind: MarkKind::Watermark, .. } => "Remove watermark".into(),
            Edit::RemoveMarks { kind: MarkKind::Background, .. } => "Remove background".into(),
            Edit::AddText { .. } => "Add text".into(),
            Edit::AddImage { .. } => "Add image".into(),
            Edit::UpdateContent { .. } => "Edit content".into(),
            Edit::DeleteContent { .. } => "Delete content".into(),
            Edit::ReplaceImage { .. } => "Replace image".into(),
            Edit::ApplyRedactions { .. } => "Apply redactions".into(),
            Edit::ClearRedactions => "Remove redaction marks".into(),
            Edit::RemoveHidden { .. } => "Remove hidden information".into(),
            Edit::ImportData { name, .. } => format!("Import {name}"),
            Edit::AddLink { .. } => "Add link".into(),
            Edit::SetLink { .. } => "Change link properties".into(),
            Edit::DeleteLink { .. } => "Delete link".into(),
            Edit::RemoveLinks { .. } => "Remove all links".into(),
            Edit::AddLinks { links, .. } => plural("Create link", links.len()),
            Edit::Sanitize => "Sanitize document".into(),
            Edit::Flatten { comments: true, fields: false } => "Flatten comments".into(),
            Edit::Flatten { comments: false, fields: true } => "Flatten form fields".into(),
            Edit::Flatten { .. } => "Flatten".into(),
            Edit::FlattenFillSign => "Flatten Fill & Sign".into(),
            Edit::Protect(_) => "Protect with password".into(),
            Edit::RemoveProtection => "Remove security".into(),
            Edit::WithMentions { edit, .. } => edit.label(),
            Edit::Batch { label, .. } => label.clone(),
        }
    }
}

/// What the Edit menu calls a new comment ("Undo Add highlight").
fn annotation_noun(s: &Shape) -> &'static str {
    match s {
        Shape::Note { .. } => "sticky note",
        Shape::TextMarkup { kind: Markup::Highlight, .. } => "highlight",
        Shape::TextMarkup { kind: Markup::Underline, .. } => "underline",
        Shape::TextMarkup { kind: Markup::StrikeOut, .. } => "strikethrough",
        Shape::TextMarkup { kind: Markup::Squiggly, .. } => "squiggly underline",
        Shape::Rectangle { .. } => "rectangle",
        Shape::Oval { .. } => "oval",
        Shape::Line { start: LineEnding::None, end: LineEnding::OpenArrow, .. } => "arrow",
        Shape::Line { .. } => "line",
        Shape::Ink { .. } => "drawing",
        Shape::TextBox { .. } => "text box",
        Shape::Typewriter { .. } => "text",
        Shape::Mark { mark: FillMark::Check, .. } => "checkmark",
        Shape::Mark { mark: FillMark::Cross, .. } => "cross",
        Shape::Mark { mark: FillMark::Dot, .. } => "dot",
        Shape::Mark { mark: FillMark::Line, .. } => "line",
        Shape::Signature { .. } | Shape::TypedSignature { .. } => "signature",
        Shape::Redact { .. } => "redaction mark",
        Shape::Stamp { .. } | Shape::CustomStamp { .. } => "stamp",
        Shape::Polygon { cloud: true, .. } => "cloud",
        Shape::Polygon { .. } => "polygon",
        Shape::PolyLine { .. } => "connected lines",
        Shape::Callout { .. } => "callout",
        Shape::Caret { .. } => "inserted text",
        Shape::Attachment { .. } => "file attachment",
    }
}

/// Whether `edit` removes other applications' private data (`/PieceInfo`), where the kit keeps
/// a page's id.
fn removes_private_data(edit: &Edit) -> bool {
    match edit {
        Edit::Sanitize => true,
        Edit::RemoveHidden { which } => which.contains(&Hidden::PrivateData),
        Edit::Batch { edits, .. } => edits.iter().any(removes_private_data),
        _ => false,
    }
}

/// Opened as owner, or nothing is restricted (no permissions password was set): security may
/// be changed.
fn unrestricted(p: &kition_pdf_cos::Permissions) -> bool {
    const ALL: i32 = 0b1111_0011_1100; // bits 3–6 and 9–12
    p.owner || p.bits & ALL == ALL
}

/// Whether the opening password allows an edit (§7.6.4.2, Table 22).
fn check_permission(edit: &Edit, p: &kition_pdf_cos::Permissions) -> Result<(), EditError> {
    match edit {
        Edit::RotatePages { .. }
        | Edit::DeletePages { .. }
        | Edit::MovePages { .. }
        | Edit::InsertBlankPage { .. }
        | Edit::DuplicatePages { .. }
        | Edit::ReplacePages { .. }
        | Edit::SetPageBox { .. }
        | Edit::InsertPagesFrom { .. }
        // "Assemble the document: insert, rotate or delete pages and create bookmarks" (Table 22).
        | Edit::AddBookmark { .. }
        | Edit::RenameBookmark { .. }
        | Edit::DeleteBookmark { .. }
        | Edit::MoveBookmark { .. }
        | Edit::SetBookmarkPage { .. }
        | Edit::BookmarksFromStructure
        | Edit::NumberPages { .. } => {
            if p.assemble() {
                Ok(())
            } else {
                Err(EditError::NotPermitted("page changes"))
            }
        }
        Edit::AddMeasurement(_)
        | Edit::AddAnnotation(_)
        | Edit::AddCustomStamp { .. }
        | Edit::DeleteAnnotation { .. }
        | Edit::SetAnnotationContents { .. }
        | Edit::ReplyToAnnotation { .. }
        | Edit::SetAnnotationMentions { .. }
        | Edit::SetAnnotationStatus { .. }
        | Edit::MarkAnnotation { .. }
        | Edit::ReplaceText { .. }
        | Edit::EraseInk { .. }
        | Edit::LockAnnotation { .. }
        | Edit::MoveAnnotation { .. }
        | Edit::ResizeAnnotation { .. }
        | Edit::StyleAnnotation { .. }
        | Edit::FillAnnotation { .. }
        | Edit::SetAnnotationInfo { .. }
        | Edit::SetMeasurementScale { .. } => {
            if p.annotate() {
                Ok(())
            } else {
                Err(EditError::NotPermitted("comments"))
            }
        }
        Edit::SetFieldValue { .. } | Edit::ResetForm { .. } | Edit::SetFieldImage { .. } => {
            if p.fill_forms() {
                Ok(())
            } else {
                Err(EditError::NotPermitted("filling in form fields"))
            }
        }
        Edit::Protect(_) | Edit::RemoveProtection => {
            if unrestricted(p) {
                Ok(())
            } else {
                Err(EditError::NotPermitted("changing security"))
            }
        }
        Edit::SetInfo { .. }
        | Edit::AddHeaderFooter { .. }
        | Edit::AddWatermark { .. }
        | Edit::AddBackground { .. }
        | Edit::RemoveMarks { .. }
        | Edit::AddField { .. }
        | Edit::ApplyRedactions { .. }
        | Edit::AddText { .. }
        | Edit::AddImage { .. }
        | Edit::UpdateContent { .. }
        | Edit::MoveObjects { .. }
        | Edit::DeleteContent { .. }
        | Edit::ReplaceImage { .. }
        | Edit::ClearRedactions
        | Edit::RemoveHidden { .. }
        | Edit::ImportData { .. }
        | Edit::AddLink { .. }
        | Edit::SetLink { .. }
        | Edit::DeleteLink { .. }
        | Edit::RemoveLinks { .. }
        | Edit::AddLinks { .. }
        | Edit::Sanitize
        | Edit::SetFieldProps { .. }
        | Edit::DeleteField { .. }
        | Edit::DuplicateField { .. }
        | Edit::SetTabOrder { .. }
        | Edit::MoveInTabOrder { .. }
        | Edit::SetInitialView(_)
        | Edit::SetAltText { .. }
        | Edit::MarkDecorative { .. }
        | Edit::AddOcrText { .. }
        | Edit::ConvertPdfA { .. }
        | Edit::EditTextLine { .. }
        | Edit::EditTextBlock { .. }
        | Edit::EditPageImage { .. }
        | Edit::Flatten { .. }
        | Edit::FlattenFillSign => {
            if p.modify() {
                Ok(())
            } else {
                Err(EditError::NotPermitted("changes to the document"))
            }
        }
        Edit::WithMentions { edit, .. } => check_permission(edit, p),
        Edit::Batch { edits, .. } => edits.iter().try_for_each(|e| check_permission(e, p)),
    }
}

/// Dates and unique ids stamped onto what an edit creates.
struct EditCtx {
    /// The datasets stream this edit wrote (later writes in the edit replace it in place).
    xfa_datasets: Option<kition_pdf_cos::ObjRef>,
    /// The fields the edit gave a value, and those it cleared, by name.
    filled: std::collections::HashSet<String>,
    cleared: std::collections::HashSet<String>,
    date: Option<String>,
    /// Today in local time, for date tokens.
    today: (i64, u32, u32),
    seed: u64,
    count: u64,
    /// The identity new comments are written by ([`Document::comment_author`]).
    author_id: Option<String>,
}

impl EditCtx {
    /// `counted`: the seed new ids are counted from ([`Session::counted_ids`]), so they follow
    /// from it and the edits alone and a build repeats byte for byte; `None`: they are random, so
    /// two sessions, processes or machines never mint the same ones.
    fn new(now: Option<i64>, counted: Option<u64>, salt: u64) -> Self {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64 ^ salt;
        match counted {
            Some(counted) => seed ^= counted.rotate_left(17),
            None => seed ^= random_seed(),
        }
        let (filled, cleared) = Default::default();
        Self { xfa_datasets: None, filled, cleared, date: now.map(kition_pdf_cos::pdf_date), today: (1970, 1, 1), seed, count: 0, author_id: None }
    }

    /// 32 bytes of entropy for new encryption keys and salts. `RandomState` is seeded by the
    /// operating system, so no extra dependency is needed.
    fn entropy(&mut self) -> [u8; 32] {
        use std::hash::{BuildHasher, Hasher};
        let mut out = [0u8; 32];
        for (i, chunk) in out.chunks_mut(8).enumerate() {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u64(self.seed ^ i as u64);
            h.write_u64(self.count);
            self.count += 1;
            chunk.copy_from_slice(&h.finish().to_le_bytes());
        }
        out
    }

    /// A fresh `/NM`: a random-looking UUID (version 4 layout) from a splitmix64 stream.
    fn meta(&mut self) -> kition_pdf_annot::Meta {
        let mut next = || {
            self.count += 1;
            let mut z = self.seed.wrapping_add(self.count.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        let (a, b) = (next(), next());
        let id = format!(
            "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
            a >> 32,
            (a >> 16) & 0xffff,
            a & 0xfff,
            0x8000 | (b >> 48) & 0x3fff,
            b & 0xffff_ffff_ffff
        );
        kition_pdf_annot::Meta { date: self.date.clone(), id, author_id: self.author_id.clone() }
    }
}

/// The comments (page, index) whose text or mentions `edit` changes.
fn comment_text_targets(edit: &Edit) -> Vec<(usize, usize)> {
    match edit {
        Edit::SetAnnotationContents { page, index, .. } | Edit::SetAnnotationMentions { page, index, .. } => vec![(*page, *index)],
        Edit::WithMentions { edit, .. } => comment_text_targets(edit),
        Edit::Batch { edits, .. } => edits.iter().flat_map(comment_text_targets).collect(),
        _ => Vec::new(),
    }
}

/// Perform an edit on a working copy (the caller discards it on error).
fn run_edit(doc: &mut kition_pdf_cos::Document, edit: &Edit, cx: &mut EditCtx) -> Result<(), EditError> {
    match edit {
        Edit::RotatePages { pages, degrees } => kition_pdf_organize::rotate_pages(doc, pages, *degrees)?,
        Edit::DeletePages { pages } => kition_pdf_organize::delete_pages(doc, pages)?,
        Edit::MovePages { pages, to } => kition_pdf_organize::move_pages(doc, pages, *to)?,
        Edit::InsertBlankPage { at, width, height } => {
            kition_pdf_organize::insert_blank_page(doc, *at, *width, *height)?;
        }
        Edit::SetInfo { key, value } => kition_pdf_organize::set_info(doc, key, value)?,
        Edit::DuplicatePages { pages } => kition_pdf_organize::duplicate_pages(doc, pages)?,
        Edit::ReplacePages { pages, name, bytes, src_pages } => {
            let src = open_source(name, bytes)?;
            kition_pdf_organize::replace_pages(doc, pages, &src, src_pages)?;
        }
        Edit::SetPageBox { pages, which, spec } => kition_pdf_organize::set_page_box(doc, pages, *which, *spec)?,
        Edit::InsertPagesFrom { name, bytes, pages, at } => {
            let src = open_source(name, bytes)?;
            let pages = match pages {
                Some(p) => p.clone(),
                None => (0..kition_pdf_organize::page_count(&src)?).collect(),
            };
            kition_pdf_organize::import_pages(doc, &src, &pages, *at)?;
        }
        Edit::AddBookmark { parent, index, title, page } => {
            kition_pdf_organize::add_bookmark(doc, parent, *index, title, *page)?;
        }
        Edit::RenameBookmark { path, title } => kition_pdf_organize::rename_bookmark(doc, path, title)?,
        Edit::DeleteBookmark { path } => kition_pdf_organize::delete_bookmark(doc, path)?,
        Edit::MoveBookmark { from, to_parent, index } => {
            kition_pdf_organize::move_bookmark(doc, from, to_parent, *index)?;
        }
        Edit::SetBookmarkPage { path, page } => kition_pdf_organize::set_bookmark_page(doc, path, *page)?,
        Edit::BookmarksFromStructure => {
            let entries: Vec<_> = kition_pdf_a11y::headings(doc)
                .into_iter()
                .map(|h| kition_pdf_organize::OutlineEntry { level: h.level, title: h.title, page: h.page, element: h.obj })
                .collect();
            kition_pdf_organize::add_bookmark_tree(doc, "Untitled", &entries)?;
        }
        Edit::NumberPages { from, to, style, prefix, first } => kition_pdf_organize::number_pages(doc, *from, *to, *style, prefix, *first)?,
        Edit::AddMeasurement(m) => {
            measure::add(doc, m, &cx.meta())?;
        }
        Edit::SetMeasurementScale { page, bbox, name, scale } => measure::set_scale(doc, *page, *bbox, name, scale)?,
        Edit::AddAnnotation(a) => {
            kition_pdf_annot::add_annotation(doc, a, &cx.meta())?;
        }
        Edit::AddCustomStamp { page, rect, name, file, author } => {
            let src = mark_source(doc, file)?;
            let (sw, sh) = (src.size.0.max(1.0), src.size.1.max(1.0));
            let natural = rect[2] == rect[0] && rect[3] == rect[1];
            let rotation = kition_pdf_organize::page_rotation(doc, *page)?;
            let rect = if natural {
                let k = (200.0 / sw.max(sh)).min(1.0);
                let (w, h) = if matches!(rotation, 90 | 270) { (sh * k, sw * k) } else { (sw * k, sh * k) };
                [rect[0] - w / 2.0, rect[1] - h / 2.0, rect[0] + w / 2.0, rect[1] + h / 2.0]
            } else {
                *rect
            };
            let shape = Shape::CustomStamp { rect, name: name.clone(), picture: src.xobject, image: src.image, size: (sw, sh) };
            let style = kition_pdf_annot::Style::default_for(&shape);
            let new = NewAnnotation { page: *page, shape, style, contents: name.clone(), author: author.clone() };
            let index = kition_pdf_annot::add_annotation(doc, &new, &cx.meta())?;
            kition_pdf_annot::orient_custom_stamp(doc, *page, index, rotation)?;
        }
        Edit::DeleteAnnotation { page, index } => kition_pdf_annot::delete_annotation(doc, *page, *index)?,
        Edit::SetAnnotationContents { page, index, text } => kition_pdf_annot::set_contents(doc, *page, *index, text, &cx.meta())?,
        Edit::ReplyToAnnotation { page, index, text, author } => {
            kition_pdf_annot::add_reply(doc, *page, *index, text, author, &cx.meta())?;
        }
        Edit::SetAnnotationMentions { page, index, mentions } => kition_pdf_annot::set_mentions(doc, *page, *index, mentions, &cx.meta())?,
        Edit::SetAnnotationStatus { page, index, state, author } => {
            kition_pdf_annot::set_review_state(doc, *page, *index, *state, author, &cx.meta())?;
        }
        Edit::EraseInk { page, index, path, radius } => {
            kition_pdf_annot::erase_ink(doc, *page, *index, path, *radius, &cx.meta())?;
        }
        Edit::ReplaceText { page, quads, text, author, strike, caret } => {
            kition_pdf_annot::add_text_replacement(doc, *page, quads, text, author, strike, caret, &cx.meta())?;
        }
        Edit::MarkAnnotation { page, index, marked, author } => {
            kition_pdf_annot::set_marked(doc, *page, *index, *marked, author, &cx.meta())?;
        }
        Edit::LockAnnotation { page, index, locked } => kition_pdf_annot::set_locked(doc, *page, *index, *locked)?,
        Edit::MoveAnnotation { page, index, dx, dy } => kition_pdf_annot::move_annotation(doc, *page, *index, *dx, *dy, &cx.meta())?,
        Edit::ResizeAnnotation { page, index, rect } => kition_pdf_annot::set_rect(doc, *page, *index, *rect, &cx.meta())?,
        Edit::StyleAnnotation { page, index, color, opacity, width, endings } => {
            kition_pdf_annot::set_style(doc, *page, *index, *color, *opacity, *width, endings.as_deref(), &cx.meta())?;
        }
        Edit::FillAnnotation { page, index, fill } => kition_pdf_annot::set_fill(doc, *page, *index, *fill, &cx.meta())?,
        Edit::SetAnnotationInfo { page, index, author, subject, icon } => {
            kition_pdf_annot::set_info(doc, *page, *index, author.as_deref(), subject.as_deref(), *icon, &cx.meta())?;
        }
        Edit::SetFieldValue { name, value } => {
            kition_pdf_forms::set_value(doc, name, value)?;
            cx.filled.insert(name.clone());
        }
        Edit::SetFieldImage { name, image } => {
            let (img, _) = embed_image(doc, name, image)?;
            let px = match &*doc.get(img) {
                kition_pdf_cos::Object::Stream(s) => (s.dict.int(b"Width").unwrap_or(1) as u32, s.dict.int(b"Height").unwrap_or(1) as u32),
                _ => (1, 1),
            };
            kition_pdf_forms::set_button_icon(doc, name, img, px)?;
        }
        Edit::ResetForm { names } => {
            kition_pdf_forms::reset(doc, names.as_deref())?;
            match names {
                Some(names) => cx.cleared.extend(names.iter().cloned()),
                None => cx.cleared.extend(kition_pdf_forms::fields(doc).into_iter().map(|f| f.name)),
            }
        }
        Edit::AddField { page, rect, kind, name } => {
            kition_pdf_forms::add_field(doc, *page, *rect, kind, name.as_deref())?;
        }
        Edit::SetFieldProps { name, props } => {
            kition_pdf_forms::set_props(doc, name, props)?;
        }
        Edit::DuplicateField { name, pages } => {
            if kition_pdf_forms::duplicate_field(doc, name, pages)? == 0 {
                return Err(EditError::Form(kition_pdf_forms::FormError::Invalid(format!("{name} is already on those pages"))));
            }
        }
        Edit::DeleteField { name } => kition_pdf_forms::delete_field(doc, name)?,
        Edit::SetTabOrder { pages, order } => kition_pdf_forms::set_tab_order(doc, pages, *order)?,
        Edit::MoveInTabOrder { name, earlier } => kition_pdf_forms::move_in_tab_order(doc, name, *earlier)?,
        Edit::SetInitialView(v) => kition_pdf_organize::set_initial_view(doc, v)?,
        Edit::SetAltText { figure, alt } => {
            let r = kition_pdf_cos::ObjRef::new(*figure, doc.generation(*figure));
            a11y::set_alt(doc, r, alt.as_deref()).map_err(|e| EditError::Accessibility(e.to_string()))?;
        }
        Edit::EditTextLine { page, line, text } => {
            kition_pdf_edit::replace_line(doc, *page, *line, text)?;
        }
        Edit::ConvertPdfA { level } => {
            kition_pdf_preflight::embed_fonts(doc, kition_pdf_render::stand_in).map_err(|e| EditError::Invalid(e.to_string()))?;
            kition_pdf_preflight::convert(doc, *level).map_err(|e| EditError::Invalid(e.to_string()))?;
        }
        Edit::AddOcrText { page, words } => {
            kition_pdf_edit::stamp(doc, *page, "OCR", kition_pdf_ocr::text_layer(words), &kition_pdf_cos::Dict::new())?;
        }
        Edit::EditPageImage { page, index, change } => {
            let img = kition_pdf_edit::page_images(doc, *page)?
                .into_iter()
                .nth(*index)
                .ok_or_else(|| EditError::Edit(kition_pdf_edit::EditError::Invalid(format!("page {} has no image {}", page + 1, index + 1))))?;
            let c = match change {
                ImageEdit::Move(to) => kition_pdf_edit::ImageChange::Transform(kition_pdf_edit::rect_to_rect(img.rect, *to)),
                ImageEdit::Rotate(q) => kition_pdf_edit::ImageChange::Transform(kition_pdf_edit::turn_about_centre(img.rect, *q, false, false)),
                ImageEdit::Flip { horizontal } => {
                    kition_pdf_edit::ImageChange::Transform(kition_pdf_edit::turn_about_centre(img.rect, 0, *horizontal, !*horizontal))
                }
                ImageEdit::Replace { name, bytes } => {
                    if img.is_form {
                        return Err(EditError::Edit(kition_pdf_edit::EditError::Invalid(
                            "grouped Form artwork cannot be replaced with a bitmap".into(),
                        )));
                    }
                    kition_pdf_edit::ImageChange::Replace(embed_image(doc, name, bytes)?.0)
                }
                ImageEdit::Delete => kition_pdf_edit::ImageChange::Delete,
            };
            kition_pdf_edit::change_image(doc, *page, *index, &c)?;
        }
        Edit::MoveObjects { page, objects, offset } => kition_pdf_edit::move_objects(doc, *page, objects, *offset)?,
        Edit::EditTextBlock { page, block, text, style } => {
            kition_pdf_edit::rewrite_block(doc, *page, *block, Some(text), style)?;
        }
        Edit::MarkDecorative { figure } => {
            let r = kition_pdf_cos::ObjRef::new(*figure, doc.generation(*figure));
            a11y::mark_decorative(doc, r).map_err(|e| EditError::Accessibility(e.to_string()))?;
        }
        Edit::AddHeaderFooter { pages, settings, replace } => {
            let date = cx.today;
            kition_pdf_edit::add_header_footer(doc, pages, settings, *replace, &kition_pdf_edit::Context { date })?;
        }
        Edit::AddWatermark { pages, settings, replace, file } => {
            let mut s = settings.clone();
            if let Some(f) = file {
                s.source = Some(mark_source(doc, f)?);
            }
            kition_pdf_edit::add_watermark(doc, pages, &s, *replace)?
        }
        Edit::AddBackground { pages, settings, replace, file } => {
            let mut s = settings.clone();
            if let Some(f) = file {
                s.source = Some(mark_source(doc, f)?);
            }
            kition_pdf_edit::add_background(doc, pages, &s, *replace)?
        }
        Edit::RemoveMarks { pages, kind } => {
            if kition_pdf_edit::remove_marks(doc, pages, *kind)? == 0 {
                return Err(EditError::Edit(kition_pdf_edit::EditError::Invalid("there is nothing to remove".into())));
            }
        }
        Edit::AddText { page, text } => {
            kition_pdf_edit::add_content(doc, *page, &AddedContent::Text(text.clone()))?;
        }
        Edit::AddImage { page, rect, name, bytes } => {
            let (image, natural) = embed_image(doc, name, bytes)?;
            let rect = match rect {
                Some(r) => *r,
                None => {
                    let p = kition_pdf_model::pages(doc).swap_remove(*page);
                    let (pw, ph) = p.display_size(doc);
                    let k = ((pw * 0.8) / natural.0).min((ph * 0.8) / natural.1).min(1.0);
                    let (w, h) = (natural.0 * k, natural.1 * k);
                    [(pw - w) / 2.0, (ph - h) / 2.0, (pw + w) / 2.0, (ph + h) / 2.0]
                }
            };
            kition_pdf_edit::add_content(doc, *page, &AddedContent::Image(kition_pdf_edit::AddedImage::new(rect, image)))?;
        }
        Edit::UpdateContent { page, index, content } => kition_pdf_edit::update_content(doc, *page, *index, content)?,
        Edit::DeleteContent { page, index } => kition_pdf_edit::delete_content(doc, *page, *index)?,
        Edit::ReplaceImage { page, index, name, bytes } => {
            let item = kition_pdf_edit::list_added(doc).into_iter().filter(|a| a.page == *page).nth(*index);
            let Some(AddedContent::Image(old)) = item.map(|a| a.content) else {
                return Err(EditError::Edit(kition_pdf_edit::EditError::Invalid("that item is not an image".into())));
            };
            let (image, _) = embed_image(doc, name, bytes)?;
            kition_pdf_edit::update_content(doc, *page, *index, &AddedContent::Image(kition_pdf_edit::AddedImage { image, ..old }))?;
        }
        Edit::ApplyRedactions { pages } => {
            kition_pdf_redact::apply(doc, pages.as_deref())?;
        }
        Edit::ClearRedactions => {
            kition_pdf_redact::clear_marks(doc, None)?;
        }
        Edit::AddLink { page, rect, action, style } => {
            kition_pdf_annot::links::add(doc, *page, *rect, action, style)?;
        }
        Edit::SetLink { page, index, rect, action, style } => {
            kition_pdf_annot::links::set(doc, *page, *index, *rect, action.as_ref(), style.as_ref())?
        }
        Edit::DeleteLink { page, index } => kition_pdf_annot::links::delete(doc, *page, *index)?,
        Edit::RemoveLinks { pages } => {
            if kition_pdf_annot::links::remove_all(doc, pages.as_deref())? == 0 {
                return Err(EditError::Edit(kition_pdf_edit::EditError::Invalid("there are no links to remove".into())));
            }
        }
        Edit::AddLinks { links, style } => {
            if kition_pdf_annot::links::add_many(doc, links, style)? == 0 {
                return Err(EditError::Edit(kition_pdf_edit::EditError::Invalid("no web addresses were found".into())));
            }
        }
        Edit::ImportData { bytes, .. } => {
            cx.filled.extend(kition_pdf_xfdf::import(doc, bytes)?.filled);
        }
        Edit::RemoveHidden { which } => {
            kition_pdf_redact::sanitize::remove_hidden(doc, which)?;
        }
        Edit::Sanitize => {
            kition_pdf_redact::sanitize::sanitize(doc)?;
        }
        Edit::Flatten { comments, fields } => {
            let n = kition_pdf_model::pages(doc).len();
            kition_pdf_edit::flatten(doc, &(0..n).collect::<Vec<_>>(), *comments, *fields)?;
        }
        Edit::FlattenFillSign => {
            let n = kition_pdf_model::pages(doc).len();
            kition_pdf_edit::flatten_fill_sign(doc, &(0..n).collect::<Vec<_>>())?;
        }
        Edit::Protect(p) => {
            p.validate()?;
            let seed = cx.entropy();
            // Without a permissions password nothing is restricted, so the owner password is a
            // random one nobody needs.
            let random_owner: String = cx.entropy().iter().map(|b| format!("{b:02x}")).collect();
            let params = kition_pdf_cos::NewEncryption {
                algorithm: p.algorithm,
                user_password: p.open_password.as_deref().unwrap_or(""),
                owner_password: p.permissions_password.as_deref().unwrap_or(&random_owner),
                permissions: p.permission_bits(),
                encrypt_metadata: p.encrypt_metadata,
                seed,
            };
            doc.set_encryption(&params).map_err(|e| EditError::Protection(e.to_string()))?;
        }
        Edit::RemoveProtection => {
            if doc.output_handler().is_none() {
                return Err(EditError::Protection("the document isn't protected".into()));
            }
            doc.remove_encryption();
        }
        Edit::WithMentions { edit, mentions } => {
            let meta = cx.meta();
            let (page, index) = match &**edit {
                Edit::AddAnnotation(a) => (a.page, kition_pdf_annot::add_annotation(doc, a, &meta)?),
                Edit::ReplyToAnnotation { page, index, text, author } => {
                    (*page, kition_pdf_annot::add_reply(doc, *page, *index, text, author, &meta)?)
                }
                Edit::SetAnnotationContents { page, index, text } => {
                    kition_pdf_annot::set_contents(doc, *page, *index, text, &meta)?;
                    (*page, *index)
                }
                _ => {
                    return Err(
                        kition_pdf_annot::AnnotError::Invalid("mentions go with a new comment, a reply or a comment's new text".into()).into()
                    );
                }
            };
            kition_pdf_annot::set_mentions(doc, page, index, mentions, &meta)?;
        }
        Edit::Batch { edits, .. } => {
            for e in edits {
                run_edit(doc, e, cx)?;
            }
        }
    }
    Ok(())
}

/// The comment list, read from the object graph (as `inspect` lists comments).
fn comment_list(doc: &kition_pdf_cos::Document) -> Vec<kition_pdf_render::Annotation> {
    kition_pdf_annot::summaries(doc)
        .into_iter()
        .map(|s| kition_pdf_render::Annotation {
            page: s.page,
            subtype: s.subtype,
            kind: s.kind,
            author: s.author,
            author_id: s.author_id,
            contents: s.contents,
            modified: s.modified.map(|m| kition_pdf_render::pretty_date(&m)),
            name: s.name,
            in_reply_to: s.in_reply_to,
            rect: s.rect,
            color: s.color,
            index: s.index,
            state: s.state,
            quads: s.quads,
            hidden_in_view: s.hidden_in_view,
            locked: s.locked,
            intent: s.intent,
            fill_sign: s.fill_sign,
        })
        .collect()
}

/// The time an edit or a save takes: seconds since the Unix epoch, the seed new ids are counted
/// from if they are counted (see [`Session::counted_ids`]), and today's local date.
#[derive(Clone, Copy)]
struct Moment {
    now: Option<i64>,
    ids: Option<u64>,
    today: (i64, u32, u32),
}

/// A random seed for new ids: the operating system's randomness (Web Crypto in the browser),
/// else the standard library's per-process hash keys and the sub-second time.
fn random_seed() -> u64 {
    if let Ok(seed) = getrandom::u64() {
        return seed;
    }
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    #[cfg(not(target_arch = "wasm32"))]
    hasher.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    hasher.finish()
}

/// `KITION_REPRODUCIBLE_IDS` (a number, the seed), read only in a build with the Cargo feature
/// `reproducible-ids`, which tests and sample builds enable through `[dev-dependencies]` and a
/// shipped kit never has. No host passes the variable (kition-sdk kit process protocol, section 3).
#[cfg(all(feature = "reproducible-ids", not(target_arch = "wasm32")))]
fn reproducible_ids() -> Option<u64> {
    std::env::var("KITION_REPRODUCIBLE_IDS").ok().and_then(|s| s.trim().parse::<u64>().ok())
}

#[cfg(not(all(feature = "reproducible-ids", not(target_arch = "wasm32"))))]
fn reproducible_ids() -> Option<u64> {
    None
}

/// (year, month, day) from a PDF date `D:YYYYMMDD…`.
fn parse_ymd(d: &str) -> Option<(i64, u32, u32)> {
    let d = d.strip_prefix("D:").unwrap_or(d);
    Some((d.get(0..4)?.parse().ok()?, d.get(4..6)?.parse().ok()?, d.get(6..8)?.parse().ok()?))
}

/// The passwords after `edit`, if it changes them.
fn keys_after(edit: &Edit) -> Option<Keys> {
    match edit {
        Edit::Protect(p) => Some(Keys {
            render: p.open_password.clone(),
            reopen: p.permissions_password.clone().or_else(|| p.open_password.clone()),
            protection_pending: true,
        }),
        Edit::RemoveProtection => Some(Keys { protection_pending: true, ..Keys::default() }),
        Edit::Batch { edits, .. } => edits.iter().rev().find_map(keys_after),
        _ => None,
    }
}

/// The recovered user password of an R2–R4 file as text for the renderer, which tries a password
/// as its UTF-8 bytes and then in PDFDocEncoding: UTF-8 bytes (as some writers store passwords
/// PDFDocEncoding can't hold, such as "şifre") stay UTF-8, and other bytes are read as
/// PDFDocEncoding, so either way the renderer gets back exactly these bytes.
fn renderer_password(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|b| kition_pdf_cos::pdfdoc_char(*b)).collect(),
    }
}

/// The last-resort guard (docs/architecture.md, Never crash): run `f`, turning a panic that escapes it into an error
/// message, so one bad file or edit can't take the app and its other documents down. It is a
/// safety net for bugs, not a substitute for returning errors.
pub fn guard<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|p| {
        p.downcast_ref::<&str>().map(|s| (*s).to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "unknown error".into())
    })
}

/// The most files Create ▸ Multiple files takes in one run.
pub const MAX_CREATE_FILES: usize = 1000;

/// Parse another PDF to copy pages from.
fn open_source(name: &str, bytes: &Arc<Vec<u8>>) -> Result<kition_pdf_cos::Document, EditError> {
    open_source_with(name, bytes, None)
}

/// [`open_source`], authenticating with `password` (user or owner) for an encrypted file.
fn open_source_with(name: &str, bytes: &Arc<Vec<u8>>, password: Option<&str>) -> Result<kition_pdf_cos::Document, EditError> {
    source_document(bytes, password).map_err(|p| EditError::Source(format!("{name}: {p}")))
}

/// Why a file can't be a source for Combine Files (or Insert / Replace pages).
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SourceProblem {
    #[error("it is password-protected")]
    Password,
    #[error("the password is wrong")]
    WrongPassword,
    #[error("its security settings don't allow copying pages")]
    NotPermitted,
    #[error("{0}")]
    Unreadable(String),
}

fn source_document(bytes: &Arc<Vec<u8>>, password: Option<&str>) -> Result<kition_pdf_cos::Document, SourceProblem> {
    match std::panic::catch_unwind(|| kition_pdf_cos::Document::open_with_password(bytes.clone(), password)) {
        Ok(Ok(d)) if d.permissions().is_some_and(|p| !p.assemble()) => Err(SourceProblem::NotPermitted),
        Ok(Ok(d)) => Ok(d),
        Ok(Err(kition_pdf_cos::CosError::NeedsPassword)) => Err(SourceProblem::Password),
        Ok(Err(kition_pdf_cos::CosError::WrongPassword)) => Err(SourceProblem::WrongPassword),
        Ok(Err(e)) => Err(SourceProblem::Unreadable(e.to_string())),
        Err(_) => Err(SourceProblem::Unreadable("the file could not be read".into())),
    }
}

/// Whether `bytes` can be combined, opened with `password` (user or owner) if given, and if not
/// why: what Combine would refuse it for, so the Combine files list can say so before Combine
/// is pressed. The owner (permissions) password lifts the restriction on copying pages.
pub fn combine_source_check(bytes: &Arc<Vec<u8>>, password: Option<&str>) -> Result<(), SourceProblem> {
    source_document(bytes, password).map(|_| ())
}

/// The number of pages of `bytes`, opened with `password` (user or owner) if given, whatever
/// its permissions allow; `None` when it can't be read.
pub fn source_page_count(bytes: &Arc<Vec<u8>>, password: Option<&str>) -> Option<usize> {
    let doc = std::panic::catch_unwind(|| kition_pdf_cos::Document::open_with_password(bytes.clone(), password)).ok()?.ok()?;
    kition_pdf_organize::page_count(&doc).ok()
}

fn plural(s: &str, n: usize) -> String {
    if n == 1 { s.to_string() } else { format!("{s}s") }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum EditError {
    #[error("no such document")]
    NoDocument,
    #[error("this document can't be edited: {0}")]
    ReadOnly(String),
    #[error("the document's security settings don't allow {0}; open it with the owner password to make this change")]
    NotPermitted(&'static str),
    #[error("{0}")]
    Organize(#[from] kition_pdf_organize::OrganizeError),
    #[error("{0}")]
    Bookmark(#[from] kition_pdf_organize::OutlineError),
    #[error("{0}")]
    Comment(#[from] kition_pdf_annot::AnnotError),
    #[error(transparent)]
    Measure(#[from] measure::MeasureError),
    #[error("{0}")]
    Protection(String),
    #[error("{0}")]
    Form(#[from] kition_pdf_forms::FormError),
    #[error(transparent)]
    Redact(#[from] kition_pdf_redact::RedactError),
    #[error("{0}")]
    Print(String),
    #[error("{0}")]
    Accessibility(String),
    #[error(transparent)]
    Data(#[from] kition_pdf_xfdf::DataError),
    #[error("{0}")]
    Edit(#[from] kition_pdf_edit::EditError),
    #[error("{0}")]
    Create(#[from] kition_pdf_create::CreateError),
    #[error("the edited document could not be written: {0}")]
    Write(String),
    #[error("the edited document could not be reopened: {0}")]
    Reopen(String),
    #[error("couldn't use {0}")]
    Source(String),
    #[error("nothing to undo")]
    NothingToUndo,
    #[error("nothing to redo")]
    NothingToRedo,
    #[error("{0}")]
    Sign(String),
    #[error("{0}")]
    Optimize(String),
    #[error("cancelled")]
    Cancelled,
    #[error("{0} isn't possible in a signed document: it would rewrite the file and invalidate the signatures")]
    SignedRewrite(String),
    #[error("this document is signed: rewriting it would invalidate its signatures (save it incrementally instead)")]
    Signed,
    #[error("{edit} isn't allowed in this certified document: its certification permits {permits} only, and this would change its {changes}")]
    Certified { edit: String, permits: &'static str, changes: String },
    #[error("{0}")]
    Invalid(String),
    #[error("the document's KDM state: {0}")]
    KdmState(String),
}

impl From<kition_pdf_sign::SignError> for EditError {
    fn from(e: kition_pdf_sign::SignError) -> Self {
        EditError::Sign(e.to_string())
    }
}

#[derive(Default)]
pub struct Session {
    docs: Vec<Document>,
    next_id: u64,
    /// Seconds since the Unix epoch, injected so saves are deterministic in tests.
    clock: Option<fn() -> i64>,
    /// Certificates trusted for signing (Trusted Certificates).
    trust: Arc<TrustStore>,
    /// Preferences ▸ Date format, when not the default (see [`dates`]).
    date_format: Option<String>,
    /// Preferences ▸ Date format ▸ Language, when not following the interface language.
    date_language: Option<String>,
    /// Who the edits act for on the KDM states ([`kdm_bridge`]); `None`: the local person.
    origin: Option<Origin>,
}

/// The DocMDP permissions of the document's certification signature (1 no changes, 2 form fill
/// and signing, 3 also comments), when it has one that is signed; the strictest when several
/// claim to certify.
fn certification_level(doc: &Document) -> Option<u8> {
    doc.signatures.iter().filter(|s| s.signed).filter_map(|s| s.certify).min()
}

/// What a certification level permits, as the refusal says it.
fn certification_permits(level: u8) -> &'static str {
    match level {
        1 => "no changes",
        2 => "filling in forms and signing",
        _ => "filling in forms, signing and commenting",
    }
}

/// Lay a dynamic XFA form out (pages and fields) and give its widgets appearances.
fn xfa_layout(doc: &mut kition_pdf_cos::Document) -> Result<XfaLayout, String> {
    let report = kition_pdf_xfa::render_into(doc).map_err(|e| e.to_string())?;
    for f in kition_pdf_forms::fields(doc) {
        kition_pdf_forms::redraw_field(doc, &f.name).map_err(|e| format!("{}: {e}", f.name))?;
    }
    Ok(report)
}

/// The form's fields as the XFA data layer wants them.
fn xfa_field_data(doc: &kition_pdf_cos::Document) -> Vec<kition_pdf_xfa::FieldDatum> {
    use kition_pdf_forms::FieldKind as K;
    kition_pdf_forms::fields(doc)
        .into_iter()
        .map(|f| {
            let data = match f.kind {
                K::Text | K::Combo | K::List => kition_pdf_xfa::FieldData::Text(f.value.join("\n")),
                K::CheckBox => kition_pdf_xfa::FieldData::Check(!f.value.is_empty()),
                K::Radio => kition_pdf_xfa::FieldData::Radio(f.value.first().cloned()),
                K::PushButton | K::Signature => kition_pdf_xfa::FieldData::None,
            };
            kition_pdf_xfa::FieldDatum { obj: f.obj, name: f.name, data }
        })
        .collect()
}

/// Leaves one field of each name that has data: fields of one name have one place for it, and the first one that takes
/// input has that place, or the first one when none does. The others keep what they hold for themselves.
fn one_of_each_name(data: &mut Vec<kition_pdf_xfa::FieldDatum>, fields: &[kition_pdf_forms::Field]) {
    let read_only: std::collections::HashSet<_> = fields.iter().filter(|f| f.read_only()).map(|f| f.obj).collect();
    let mut chosen = std::collections::HashMap::new();
    for datum in data.iter().filter(|datum| datum.data != kition_pdf_xfa::FieldData::None) {
        let held = chosen.entry(datum.name.clone()).or_insert(datum.obj);
        if read_only.contains(held) && !read_only.contains(&datum.obj) {
            *held = datum.obj;
        }
    }
    data.retain(|datum| chosen.get(&datum.name) == Some(&datum.obj));
}

/// Keep the XFA datasets packet in step with the fields after an edit of `before`. Data that said
/// something else than a field before the edit stays as it is where the field is read-only before and
/// after it, so that it does not take the data when the file is opened, and the edit has nothing to do
/// with it. Clearing the form leaves that of a list, in which nobody picks. Returns what could not be
/// written.
/// `cx`: what the edit did. The stream it already wrote is replaced in place rather than added again
/// (and set to the one written).
fn xfa_sync_datasets(before: &kition_pdf_cos::Document, doc: &mut kition_pdf_cos::Document, cx: &mut EditCtx) -> Result<Vec<String>, String> {
    let had = kition_pdf_forms::fields(before);
    let unlike: std::collections::HashSet<String> = xfa_values_unlike(before, &had).into_iter().map(|(name, _)| name).collect();
    let mut data = xfa_field_data(doc);
    let fields = kition_pdf_forms::fields(doc);
    one_of_each_name(&mut data, &fields);
    if !unlike.is_empty() {
        let had: std::collections::HashMap<_, _> = had.iter().filter(|was| unlike.contains(&was.name)).map(|was| (was.obj, was)).collect();
        let stays = |f: &kition_pdf_forms::Field, was: &kition_pdf_forms::Field| {
            // Under a new name it has other data, or none.
            was.read_only()
                && f.read_only()
                && was.name == f.name
                && !cx.filled.contains(&f.name)
                && if cx.cleared.contains(&f.name) { f.kind == kition_pdf_forms::FieldKind::List } else { was.value == f.value }
        };
        let stay: std::collections::HashSet<_> = fields.iter().filter(|f| had.get(&f.obj).is_some_and(|was| stays(f, was))).map(|f| f.obj).collect();
        data.retain(|datum| !stay.contains(&datum.obj));
    }
    let r = kition_pdf_xfa::write_datasets_reusing(doc, &data, cx.xfa_datasets).map_err(|e| e.to_string())?;
    if r.stream.is_some() {
        cx.xfa_datasets = r.stream;
    }
    Ok(r.warnings)
}

/// Most XFA warnings kept per document.
const MAX_XFA_WARNINGS: usize = 50;

/// Add `new` to `list` (no repeats, at most [`MAX_XFA_WARNINGS`]).
fn note_warnings(list: &mut Vec<String>, new: &[String]) {
    for w in new {
        if !list.contains(w) && list.len() < MAX_XFA_WARNINGS {
            list.push(w.clone());
        }
    }
}

/// Give the fields the values the XFA datasets hold (a form filled in another viewer). Returns
/// the names of the fields that changed.
fn xfa_values_from_datasets(doc: &mut kition_pdf_cos::Document) -> Result<Vec<String>, String> {
    let fields = kition_pdf_forms::fields(doc);
    let mut changed = Vec::new();
    for (name, value) in xfa_values_unlike(doc, &fields) {
        if kition_pdf_forms::set_value(doc, &name, &value).is_ok() {
            changed.push(name);
        }
    }
    Ok(changed)
}

/// What the XFA datasets of `doc` hold for its `fields` where that is something else than the field does, by
/// the field's name.
fn xfa_values_unlike(doc: &kition_pdf_cos::Document, fields: &[kition_pdf_forms::Field]) -> Vec<(String, FieldValue)> {
    let mut named = std::collections::HashMap::new();
    for f in fields {
        named.entry(f.name.as_str()).or_insert(f);
    }
    let mut unlike = Vec::new();
    for (name, value) in kition_pdf_xfa::read_values(doc, &xfa_field_data(doc)) {
        let Some(f) = named.get(name.as_str()) else { continue };
        let new = match value {
            kition_pdf_xfa::FieldData::Text(t) if matches!(f.kind, kition_pdf_forms::FieldKind::Combo | kition_pdf_forms::FieldKind::List) => {
                // Saved values, one per line for a multi-select list; shown text stands for
                // its saved value (an older viewer may have written it).
                let saved = |v: &str| f.options.iter().find(|(e, s)| e == v || s == v).map_or(v.to_string(), |(e, _)| e.clone());
                let picked: Vec<String> = if f.has(kition_pdf_forms::flags::MULTI_SELECT) {
                    t.lines().map(str::trim).filter(|l| !l.is_empty()).map(saved).collect()
                } else {
                    vec![saved(t.trim())]
                };
                // The order picks are stored in says nothing, and an empty value is no pick.
                let sorted = |values: &[String]| {
                    let mut values: Vec<String> = values.iter().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()).collect();
                    values.sort_unstable();
                    values
                };
                (sorted(&f.value) != sorted(&picked)).then_some(FieldValue::Choice(picked))
            }
            kition_pdf_xfa::FieldData::Text(t) => (f.value.join("\n") != t).then_some(FieldValue::Text(t)),
            kition_pdf_xfa::FieldData::Check(on) => (f.value.is_empty() == on).then_some(FieldValue::Check(on)),
            kition_pdf_xfa::FieldData::Radio(sel) => (f.value.first() != sel.as_ref()).then_some(FieldValue::Radio(sel)),
            kition_pdf_xfa::FieldData::None => None,
        };
        unlike.extend(new.map(|value| (name, value)));
    }
    unlike
}

/// Validate the signature fields of `cos` (written as `bytes`).
fn signatures_of(cos: &kition_pdf_cos::Document, bytes: &[u8], trust: &TrustStore, cache: &kition_pdf_sign::DigestCache) -> Arc<Vec<SignatureInfo>> {
    Arc::new(kition_pdf_sign::pdf::list_cached(cos, bytes, trust, cache))
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    /// Use a fixed clock (tests) instead of the system time.
    pub fn with_clock(mut self, clock: fn() -> i64) -> Self {
        self.clock = Some(clock);
        self
    }

    /// Seconds since the Unix epoch from the session clock (0 when unknown).
    pub fn now_secs(&self) -> i64 {
        self.now().unwrap_or(0)
    }

    /// Seconds to add to the UTC time `at` for the person's local time: the browser's time zone in a
    /// page, 0 in the headless kit (the SDK's clock, platform E24) and with an injected clock (a
    /// test's).
    fn local_offset(&self, at: i64) -> i64 {
        if self.clock.is_some() { 0 } else { i64::from(kition_kit::clock::local_offset(at.saturating_mul(1000))) * 60 }
    }

    /// Now in local time, in the seconds [`Self::now`] counts.
    fn local_now(&self) -> Option<i64> {
        self.now().map(|t| t + self.local_offset(t))
    }

    /// The seed new ids (a comment's `/NM`) are counted from, so the same steps mint the same
    /// ids: the injected clock's time (a test's, [`Session::with_clock`]), else
    /// `KITION_REPRODUCIBLE_IDS` in a build with the dev-only feature `reproducible-ids`. Otherwise
    /// (every shipped kit, with or without `SOURCE_DATE_EPOCH`) ids are random.
    fn counted_ids(&self) -> Option<u64> {
        self.clock.map(|c| c() as u64).or_else(reproducible_ids)
    }

    fn moment(&self) -> Moment {
        Moment { now: self.now(), ids: self.counted_ids(), today: self.today() }
    }

    /// Now, in seconds since the Unix epoch: the injected clock's, else the SDK's clock (platform
    /// E24): the page's in a page, `SOURCE_DATE_EPOCH` where a host fixes the headless kit's. So
    /// what the editor writes (a comment's `/M` and `/CreationDate`, a save's `/ModDate`) says
    /// when, as the headless kit's does. A fixed time never changes ids: hosts pass it to every kit
    /// process, and two processes counting ids from it would mint the same ones.
    fn now(&self) -> Option<i64> {
        Some(self.clock.map_or_else(|| kition_kit::clock::now().div_euclid(1000), |clock| clock()))
    }

    /// A dynamic stamp's second line: "By Ada at 2:14 pm, Oct 02, 2026", in local time. The headless
    /// kit knows no time zone but UTC, and says so ("… 2026 UTC"): the line stays in the page, where
    /// a reader would take it for the time of the place.
    pub fn stamp_by_line(&self, author: &str) -> String {
        let d = self.local_now().map(kition_pdf_cos::pdf_date).unwrap_or_default();
        let num = |a: usize, b: usize| d.get(a..b).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
        let (y, mo, day, hh, mm) = (num(2, 6), num(6, 8), num(8, 10), num(10, 12), num(12, 14));
        const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let h12 = if hh % 12 == 0 { 12 } else { hh % 12 };
        let who = if author.trim().is_empty() { String::new() } else { format!("By {} ", author.trim()) };
        let zone = if cfg!(target_arch = "wasm32") || self.clock.is_some() { "" } else { " UTC" };
        format!("{who}at {h12}:{mm:02} {}, {} {day:02}, {y}{zone}", if hh < 12 { "am" } else { "pm" }, MONTHS[(mo.clamp(1, 12) - 1) as usize])
    }

    /// Today's date in local time: (year, month, day). With an injected clock (tests) the clock
    /// is taken as local time.
    pub fn today(&self) -> (i64, u32, u32) {
        self.local_now().map(kition_pdf_cos::pdf_date).as_deref().and_then(parse_ymd).unwrap_or((1970, 1, 1))
    }

    /// Open a document from bytes. Rendering starts lazily when pages are requested.
    ///
    /// `password` is tried as either the user or owner password when the file is encrypted.
    /// Open saved revision `n` (1 = the oldest) of a document as a new, unsaved document named
    /// "<name> (revision n)".
    pub fn open_revision(&mut self, id: DocId, n: usize) -> Result<DocId, String> {
        let doc = self.get(id).ok_or("no such document")?;
        let ends = doc.revision_ends();
        let end = *n.checked_sub(1).and_then(|i| ends.get(i)).ok_or_else(|| format!("the document has {} revision(s)", ends.len()))?;
        let name = format!("{} (revision {n}).pdf", doc.name.trim_end_matches(".pdf"));
        let (bytes, password) = (Arc::new(doc.bytes[..end.min(doc.bytes.len())].to_vec()), doc.password.clone());
        self.open(name, None, bytes, password.as_deref()).map_err(|e| e.to_string())
    }

    pub fn open(&mut self, name: impl Into<String>, path: Option<String>, bytes: Arc<Vec<u8>>, password: Option<&str>) -> Result<DocId, OpenError> {
        let name = name.into();
        guard(|| self.open_unguarded(name, path, bytes, password))
            .unwrap_or_else(|m| Err(OpenError::Invalid(format!("reading it failed unexpectedly ({m})"))))
    }

    fn open_unguarded(&mut self, name: String, path: Option<String>, bytes: Arc<Vec<u8>>, password: Option<&str>) -> Result<DocId, OpenError> {
        let cos = std::panic::catch_unwind(|| kition_pdf_cos::Document::open_with_password(bytes.clone(), password));
        // The renderer authenticates on its own. It cannot use the owner password of R2–R4
        // files, so give it the user password that owner authentication recovers.
        let (info, render_password) = match inspect(bytes.clone(), password) {
            Ok(info) => (info, password.map(str::to_owned)),
            Err(OpenError::WrongPassword) => {
                let user = match &cos {
                    Ok(Ok(d)) => d.security().and_then(|s| s.recovered_user_password()),
                    _ => None,
                };
                let user = renderer_password(&user.ok_or(OpenError::WrongPassword)?);
                (inspect(bytes.clone(), Some(&user))?, Some(user))
            }
            Err(e) => return Err(e),
        };
        // A dynamic XFA form is a shell around an XML template; lay the template out into real
        // pages and fields so the rest of the engine works on it. The original bytes stay: the
        // laid-out form is one appended revision. Laying out is no edit: the file keeps its own
        // `/ModDate`, so opening the same file gives the same document whenever it is opened.
        let opts = SaveOptions::default();
        // Write `work` as one more revision and reopen it: what the document then is.
        let rebase = |work: &kition_pdf_cos::Document| -> Result<(Arc<Vec<u8>>, DocInfo, kition_pdf_cos::Document), String> {
            let new_bytes = write_incremental(work, &opts).map(Arc::new).map_err(|e| e.to_string())?;
            let new_info = inspect(new_bytes.clone(), render_password.as_deref()).map_err(|e| e.to_string())?;
            let new_cos = kition_pdf_cos::Document::open_with_password(new_bytes.clone(), password).map_err(|e| e.to_string())?;
            Ok((new_bytes, new_info, new_cos))
        };
        let mut undrawn = Undrawn::default();
        let (bytes, info, cos, xfa) = match (info.xfa, cos) {
            (Some(kition_pdf_render::Xfa::Dynamic), Ok(Ok(cos))) if kition_pdf_xfa::existing_layout(&cos).is_none() => {
                let mut work = cos.clone();
                let (layout, characters) = kition_pdf_fonts::undrawn::during(|| guard(|| xfa_layout(&mut work)));
                let laid_out = layout
                    .unwrap_or_else(|m| Err(format!("laying it out failed unexpectedly ({m})")))
                    .and_then(|report| rebase(&work).map(|(b, i, c)| (b, i, c, report)));
                match laid_out {
                    Ok((b, i, c, report)) => {
                        undrawn.characters = characters;
                        (b, i, Ok(Ok(c)), Some(report))
                    }
                    Err(e) => {
                        let mut info = info;
                        info.warnings.push(format!("This dynamic XFA form could not be laid out: {e}"));
                        (bytes, info, Ok(Ok(cos)), None)
                    }
                }
            }
            // A static XFA form, or a dynamic one laid out earlier: its datasets may hold values
            // filled in by another viewer since; give the fields those values.
            (Some(_), Ok(Ok(cos))) => {
                let report = kition_pdf_xfa::existing_layout(&cos);
                let mut work = cos.clone();
                let synced =
                    guard(|| xfa_values_from_datasets(&mut work)).unwrap_or_else(|m| Err(format!("reading its data failed unexpectedly ({m})")));
                match synced {
                    Ok(names) if names.is_empty() => (bytes, info, Ok(Ok(cos)), report),
                    Ok(names) => match rebase(&work) {
                        Ok((b, mut i, c)) => {
                            // The fields were rewritten from the XFA data: say so, and which.
                            let shown: Vec<&str> = names.iter().take(5).map(String::as_str).collect();
                            let more = if names.len() > shown.len() { format!(" and {} more", names.len() - shown.len()) } else { String::new() };
                            i.warnings.push(format!(
                                "{} form field value{} were taken from this form's XFA data (filled in by another viewer): {}{more}",
                                names.len(),
                                if names.len() == 1 { "" } else { "s" },
                                shown.join(", ")
                            ));
                            (b, i, Ok(Ok(c)), report)
                        }
                        Err(e) => {
                            let mut info = info;
                            info.warnings.push(format!("The values in this form's XFA data could not be applied: {e}"));
                            (bytes, info, Ok(Ok(cos)), report)
                        }
                    },
                    Err(e) => {
                        let mut info = info;
                        info.warnings.push(format!("The values in this form's XFA data could not be applied: {e}"));
                        (bytes, info, Ok(Ok(cos)), report)
                    }
                }
            }
            (_, cos) => (bytes, info, cos, None),
        };
        // XFA notes survive the document being re-read after edits.
        let xfa_warnings: Vec<String> = if info.xfa.is_some() { info.warnings.clone() } else { Vec::new() };
        let id = self.push_document(name, path, bytes, info, cos, render_password, password, xfa)?;
        if let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
            note_warnings(&mut d.xfa_warnings, &xfa_warnings);
            d.undrawn = undrawn;
            d.comment_ids = kition_pdf_annot::CommentIds::for_file();
        }
        Ok(id)
    }

    /// The last step of opening: build the document record and register it.
    #[allow(clippy::too_many_arguments)]
    fn push_document(
        &mut self,
        name: String,
        path: Option<String>,
        bytes: Arc<Vec<u8>>,
        info: DocInfo,
        cos: Result<Result<kition_pdf_cos::Document, kition_pdf_cos::CosError>, Box<dyn std::any::Any + Send>>,
        render_password: Option<String>,
        password: Option<&str>,
        xfa: Option<XfaLayout>,
    ) -> Result<DocId, OpenError> {
        let config = RenderConfig { password: render_password.as_deref().map(Arc::from), ..Default::default() };
        let permissions = if let Ok(Ok(cos)) = &cos { cos.permissions() } else { None };
        let (mut editor, read_only_reason) = match cos {
            Ok(Ok(cos)) => {
                let view_only = view_only(&cos, info.pages.len());
                let keys = Keys { render: render_password.clone(), reopen: password.map(str::to_owned), protection_pending: false };
                let editor = view_only.as_ref().is_none_or(|v| v.numbered).then(|| Editor::new(cos, keys));
                (editor, view_only.map(|v| v.reason))
            }
            Ok(Err(e)) => (None, Some(e.to_string())),
            Err(_) => (None, Some("the document structure could not be read for editing".into())),
        };
        let display = display_bytes(editor.as_ref(), &bytes);
        let renderer = RenderPool::new(display.clone(), render_threads(), config.clone());
        let form = editor.as_ref().map(|e| kition_pdf_forms::fields(&e.cos)).unwrap_or_default();
        let mut adopted = 0;
        if let Some(e) = editor.as_ref() {
            adopted = kition_pdf_forms::adopted_page_fields(&e.cos);
        }
        // Fields the file lists only as page widgets are adopted leniently; the file says so.
        if adopted > 0
            && let Some(e) = &mut editor
        {
            let line = if adopted == 1 {
                "the form's /Fields list omits 1 field; it was read from the page annotations".to_string()
            } else {
                format!("the form's /Fields list omits {adopted} fields; they were read from the page annotations")
            };
            e.cos.note_repair(line);
        }
        let marks = editor.as_ref().map(|e| kition_pdf_edit::marks_present(&e.cos)).unwrap_or_default();
        let added = editor.as_ref().map(|e| kition_pdf_edit::list_added(&e.cos)).unwrap_or_default();
        let links = editor.as_ref().map(|e| kition_pdf_annot::links::list(&e.cos)).unwrap_or_default();
        let sig_cache = Arc::new(kition_pdf_sign::DigestCache::default());
        let signatures = editor.as_ref().map(|e| signatures_of(&e.cos, &bytes, &self.trust, &sig_cache)).unwrap_or_default();
        let link = kdm_bridge::Link::new(editor.as_ref().map(|e| &e.cos));
        self.next_id += 1;
        let id = DocId(self.next_id);
        self.docs.push(Document {
            id,
            name,
            path,
            bytes,
            display,
            info,
            renderer,
            password: render_password,
            dirty: false,
            generation: 0,
            snapshot_generation: 0,
            snapshotted: false,
            read_only_reason,
            form: Arc::new(form),
            marks,
            added,
            links,
            signatures,
            trust: self.trust.clone(),
            sig_cache,
            editor,
            permissions,
            config,
            xfa,
            xfa_warnings: Vec::new(),
            link,
            comments_panel: false,
            comment_author: None,
            comment_ids: kition_pdf_annot::CommentIds::default(),
            undrawn: Undrawn::default(),
        });
        Ok(id)
    }

    /// A session of its own with a copy of document `id`, for a plan of what edits would do
    /// (`KitDocument::fork_for_premises`): the same state, objects and ids, with who wrote its
    /// comments, and no step to undo. The bytes of the file are shared. Refuses a document that has
    /// made no KDM state yet.
    pub fn fork(&self, id: DocId) -> Result<Self, EditError> {
        let doc = self.get(id).ok_or(EditError::NoDocument)?.fork()?;
        Ok(Self {
            docs: vec![doc],
            next_id: self.next_id,
            clock: self.clock,
            trust: self.trust.clone(),
            date_format: self.date_format.clone(),
            date_language: self.date_language.clone(),
            origin: self.origin.clone(),
        })
    }

    /// Set the local person's ID for new comments. Hosts and agents use their own IDs.
    pub fn set_comment_author(&mut self, id: DocId, author: Option<String>) -> Result<(), EditError> {
        self.doc_mut(id)?.comment_author = author;
        Ok(())
    }

    /// Gives comment `comment` of document `id` back the user ids a `mirror` comments part holds
    /// ([`Document::restore_comment_ids`]): kept by the session, not written into the file, no undo
    /// step.
    pub fn restore_comment_ids(
        &mut self,
        id: DocId,
        comment: &str,
        body: &str,
        author: Option<&str>,
        mentions: Option<Vec<kition_pdf_annot::CommentMention>>,
    ) -> Result<(), EditError> {
        self.doc_mut(id)?.restore_comment_ids(comment, body, author, mentions);
        Ok(())
    }

    fn doc_mut(&mut self, id: DocId) -> Result<&mut Document, EditError> {
        self.docs.iter_mut().find(|d| d.id == id).ok_or(EditError::NoDocument)
    }

    /// Draws what is displayed again, with fonts that came since: the file does not change, and
    /// neither does whether it has unsaved edits.
    pub fn draw_again(&mut self, id: DocId) {
        let Ok(doc) = self.doc_mut(id) else { return };
        doc.display = display_bytes(doc.editor.as_ref(), &doc.bytes);
        doc.renderer = RenderPool::new(doc.display.clone(), render_threads(), doc.config.clone());
    }

    /// Apply an edit and refresh the view. Only edits with an undo scope add a step.
    pub fn apply(&mut self, id: DocId, edit: Edit) -> Result<(), EditError> {
        let moment = self.moment();
        let origin = self.origin();
        // `None`: a host's change is a step of nobody's (KitModel M12a).
        let history = UndoScope::of(origin.kind);
        let author = self.origin.as_ref().and_then(|origin| {
            let caller = kition_kit::comments::Caller::serving(origin, kition_kit::comments::Role::Edit, None);
            (!caller.person).then_some(caller.principal)
        });
        let doc = self.doc_mut(id)?;
        let (prepared, undrawn) = kition_pdf_fonts::undrawn::during(|| Self::prepare_edit(doc, &edit, moment, author));
        let Some(PreparedEdit { cos: next, keys, scope, xfa_notes }) = prepared? else {
            return Ok(());
        };
        let editor = doc.editor.as_mut().ok_or_else(|| EditError::ReadOnly(doc.read_only_reason.clone().unwrap_or_default()))?;
        let previous = std::mem::replace(&mut editor.cos, next);
        let previous_keys = std::mem::replace(&mut editor.keys, keys);
        // The edit's time is the state's from now on: what a save stamps as `/ModDate`.
        let previous_edited = std::mem::replace(&mut editor.edited, moment.now);
        let previous_state = std::mem::replace(&mut editor.state, fresh_state());
        Self::adopt_keys(doc);
        let refreshed = guard(|| Self::refresh_scoped(doc, scope)).unwrap_or_else(|m| Err(EditError::Reopen(m)));
        if let Err(e) = refreshed {
            // Roll back: the edit produced something we cannot display.
            if let Some(ed) = doc.editor.as_mut() {
                (ed.cos, ed.keys, ed.edited, ed.state) = (previous, previous_keys, previous_edited, previous_state);
            }
            Self::adopt_keys(doc);
            let _ = guard(|| Self::refresh(doc));
            return Err(e);
        }
        // The comments whose text or mentions the edit changed have the mentions it left them.
        if let Some(editor) = doc.editor.as_ref() {
            for (page, index) in comment_text_targets(&edit) {
                doc.comment_ids.take_mentions(&editor.cos, page, index);
            }
        }
        // The edit stands: it is one transaction of the KDM state.
        let password = doc.strongest_password();
        doc.start_kdm(password.as_deref());
        if let Some(editor) = doc.editor.as_mut() {
            let annotation_text = match &edit {
                Edit::SetAnnotationContents { .. } => true,
                Edit::Batch { edits, .. } => edits.iter().all(|edit| matches!(edit, Edit::SetAnnotationContents { .. })),
                _ => false,
            };
            let steps = doc.link.record_edit(&origin, &editor.cos, password.as_deref(), annotation_text);
            if let Some(history) = history {
                editor.undo.push((edit.label(), previous, previous_keys, scope, history, previous_edited, previous_state, editor.state));
                editor.trim_undo();
                // A new step clears only its own history's redo steps.
                let keep: Vec<bool> = editor.redo.iter().map(|u| u.4 != history).collect();
                editor.redo.retain(|u| u.4 != history);
                doc.link.keep_redo(&keep);
                doc.link.pushed(steps, editor.undo.len());
            } else {
                let rewritten = !kdm_model::same_bytes(previous.bytes(), editor.cos.bytes());
                doc.host_changed(rewritten);
            }
        }
        doc.dirty = true;
        doc.generation += 1;
        if !undrawn.is_empty() {
            doc.undrawn = Undrawn { edits: doc.undrawn.edits.saturating_add(1), characters: undrawn };
        }
        note_warnings(&mut doc.xfa_warnings, &xfa_notes);
        let notes = doc.xfa_warnings.clone();
        note_warnings(&mut doc.info.warnings, &notes);
        Ok(())
    }

    /// Prepare without changing history, view state or the live KDM state.
    fn prepare_edit(doc: &Document, edit: &Edit, moment: Moment, author: Option<String>) -> Result<Option<PreparedEdit>, EditError> {
        let is_xfa = doc.info.xfa.is_some();
        let mut cx = EditCtx::new(moment.now, moment.ids, doc.generation ^ (doc.id.0 << 48));
        cx.today = moment.today;
        cx.author_id = author.or_else(|| doc.comment_author.clone());
        let reason = doc.read_only_reason.clone().unwrap_or_default();
        let signed = doc.is_signed();
        let editor = doc.editor.as_ref().ok_or(EditError::ReadOnly(reason))?;
        if let Some(p) = editor.cos.permissions() {
            check_permission(edit, &p)?;
        }
        // Nothing to bake: leave undo history and the dirty flag alone.
        if matches!(edit, Edit::FlattenFillSign) && !kition_pdf_annot::has_visible_fill_sign(&editor.cos) {
            return Ok(None);
        }
        doc.check_editable()?;
        let mut next = editor.cos.clone();
        let redacted = if let Edit::ApplyRedactions { pages } = edit { redaction_check::areas(&next, pages.as_deref()) } else { Vec::new() };
        // A comment whose text or mentions change gets the user ids the session keeps for it back
        // into its object first (a file saved or opened again holds none), so its mentions follow
        // the text and the KDM state takes them; no save writes them.
        for (page, index) in comment_text_targets(edit) {
            guard(|| doc.comment_ids.restore_keys(&mut next, page, index))
                .unwrap_or_else(|m| Err(kition_pdf_annot::AnnotError::Invalid(m)))
                .map_err(EditError::from)?;
        }
        // `next` is a copy: if the edit fails or crashes, the document is unchanged.
        guard(|| run_edit(&mut next, edit, &mut cx))
            .unwrap_or_else(|m| Err(EditError::Invalid(format!("{} failed unexpectedly ({m}); the document was not changed", edit.label()))))?;
        // XFA forms keep their values in the datasets packet too, for XFA viewers.
        let mut xfa_notes = Vec::new();
        if is_xfa && matches!(scope_of(edit), Scope::Form | Scope::Full) {
            xfa_notes = guard(|| xfa_sync_datasets(&editor.cos, &mut next, &mut cx))
                .unwrap_or_else(|m| Err(format!("writing the XFA data failed unexpectedly ({m})")))
                .map_err(EditError::Write)?;
        }
        // Signed documents are only ever saved incrementally: an edit that needs a full rewrite
        // (applying redactions, changing security, sanitizing) would invalidate the signatures.
        let rewrites = |c: &kition_pdf_cos::Document| c.full_save_required() || c.encryption_changed();
        if signed && rewrites(&next) && !rewrites(&editor.cos) {
            return Err(EditError::SignedRewrite(edit.label()));
        }
        // A certified document (a certification signature's DocMDP permissions) takes only the
        // changes its certification allows: anything else would leave the certification invalid
        // once saved, so it is refused before it is made, saying why.
        if let Some(level) = certification_level(doc) {
            let changes = kition_pdf_sign::disallowed_changes(&next, &editor.cos, level);
            if !changes.is_empty() {
                return Err(EditError::Certified { edit: edit.label(), permits: certification_permits(level), changes: changes.join(", ") });
            }
        }
        let keys = keys_after(edit).unwrap_or_else(|| editor.keys.clone());
        // A full rewrite (redaction, security, sanitizing) is written and reopened now: a new
        // base the KDM state, the view and the next save share ([`kdm_bridge`]).
        let rewrite = rewrites(&next);
        // Ids that survive another program's rewrite (`kdm_model::projection`): a page the edit
        // made gets one; before a full rewrite of the kit's own, every page and comment does,
        // unless the edit removes private data.
        guard(|| doc.link.stamp(&mut next, &editor.cos, rewrite && !removes_private_data(edit)))
            .map_err(|m| EditError::Invalid(format!("{} failed unexpectedly ({m}); the document was not changed", edit.label())))?;
        let next = if rewrite { kdm_bridge::rewritten(&next, moment.now.map(kition_pdf_cos::pdf_date), keys.reopen.as_deref())? } else { next };
        if !redacted.is_empty() {
            guard(|| redaction_check::check(&next, &redacted, keys.reopen.as_deref())).unwrap_or_else(|m| Err(EditError::Reopen(m)))?;
        }
        let scope = if rewrite { Scope::Full } else { scope_of(edit) };
        Ok(Some(PreparedEdit { cos: next, keys, scope, xfa_notes }))
    }

    /// Undo the last edit of [`Session::undo_scope`]. With a KDM state ([`kdm_bridge`]), the KDM state
    /// steps back and its view (with every collaborator's edit since, and the other scope's)
    /// becomes the document, not the snapshot.
    pub fn undo(&mut self, id: DocId) -> Result<String, EditError> {
        self.undo_in(id, self.undo_scope())
    }

    pub fn redo(&mut self, id: DocId) -> Result<String, EditError> {
        self.redo_in(id, self.undo_scope())
    }

    /// [`Session::undo`] in `scope` (KitModel M12a, engine rule E14a): the person's and the
    /// agents' histories are separate.
    pub fn undo_in(&mut self, id: DocId, scope: UndoScope) -> Result<String, EditError> {
        self.step_history(id, true, scope)
    }

    pub fn redo_in(&mut self, id: DocId, scope: UndoScope) -> Result<String, EditError> {
        self.step_history(id, false, scope)
    }

    /// The undo scope of who runs the next edit ([`Session::origin`]): undo and redo work in it
    /// unless they name another (engine rule E14a).
    pub fn undo_scope(&self) -> UndoScope {
        UndoScope::of(self.origin().kind).unwrap_or(UndoScope::Person)
    }

    fn step_history(&mut self, id: DocId, undo: bool, history: UndoScope) -> Result<String, EditError> {
        let doc = self.doc_mut(id)?;
        let none = || if undo { EditError::NothingToUndo } else { EditError::NothingToRedo };
        let editor = doc.editor.as_mut().ok_or_else(none)?;
        let from = if undo { &editor.undo } else { &editor.redo };
        let i = from.iter().rposition(|u| u.4 == history).ok_or_else(none)?;
        let held = if undo { &doc.link.undo_steps } else { &doc.link.redo_steps };
        let steps = held.get(i).copied().unwrap_or(0);
        if let Some(why) = doc.link.stays(steps, undo, history) {
            return Err(EditError::Invalid(why.into()));
        }
        if i + 1 < from.len() {
            // The other scope has steps after this one: only the KDM state can take this one back
            // and keep theirs.
            return Self::step_under(doc, i, undo, history).ok_or_else(none);
        }
        let intervening = from.get(i).is_none_or(|step| step.7 != editor.state);
        let replay = doc.link.step(steps, undo, history, &editor.cos);
        if intervening && replay.is_none() {
            return Err(EditError::Invalid(
                "restoring this step would lose later edits. Take those edits back first or keep the document as it is".into(),
            ));
        }
        let popped = if undo { editor.undo.pop() } else { editor.redo.pop() };
        let (label, snapshot, keys, scope, _, edited, state, _) = popped.ok_or_else(none)?;
        let state = if intervening { fresh_state() } else { state };
        // The step's place in this history is the saved state's: the document is the file again
        // when it holds what the file holds.
        let saved_state = editor.is_saved(state);
        let file = if saved_state { editor.file.clone().map(|file| (file, editor.file_keys.clone())) } else { None };
        if undo {
            doc.link.undo_steps.pop();
        } else {
            doc.link.redo_steps.pop();
        }
        let (mut cos, scope, steps) = match replay {
            // The KDM state steps back only this person's entries, the ones the edit wrote, so the
            // edit's scope still bounds what changed: collaborators' edits since were refreshed
            // in full when they arrived (`import_changes`).
            Some((view, moved)) => (view, scope, moved),
            None => {
                // Nothing of this step is in the KDM state (made before a reset): the snapshot, and
                // the KDM state follows it.
                let password = keys.reopen.clone().or_else(|| keys.render.clone());
                if doc.link.kdm.is_some() {
                    doc.link.record(&Origin::system(if undo { "undo" } else { "redo" }), &snapshot, password.as_deref());
                } else {
                    doc.link.synced = Some(snapshot.clone());
                }
                (snapshot, scope, 0)
            }
        };
        // The KDM state's view is its base with the edits up to here: the same document as the file,
        // which has them in its bytes, but one with changes in memory that no save would write. So
        // the file itself is taken. A view that is not the file's (the other history has stepped
        // since) is a state of its own, last edited when the document was.
        let (mut keys, mut edited, mut state) = (keys, edited, state);
        if !saved_state && let Some(back) = doc.back_at_file() {
            (cos, keys, edited, state) = (back.cos, back.keys, None, back.state);
        }
        if let Some((file, file_keys)) = file {
            let is_file = !cos.is_modified() && kdm_model::same_bytes(cos.bytes(), file.bytes());
            match if is_file { Some(cos.clone()) } else { doc.link.back_at(&file) } {
                Some(held) => (cos, keys, edited) = (held, file_keys, None),
                None => {
                    state = fresh_state();
                    edited = doc.editor.as_ref().and_then(|editor| editor.edited);
                }
            }
        }
        let editor = doc.editor.as_mut().ok_or_else(none)?;
        let previous = std::mem::replace(&mut editor.cos, cos);
        let previous_keys = std::mem::replace(&mut editor.keys, keys);
        // The state stepped to comes back with its own edit time.
        let previous_edited = std::mem::replace(&mut editor.edited, edited);
        let previous_state = std::mem::replace(&mut editor.state, state);
        if undo {
            editor.redo.push((label.clone(), previous, previous_keys, scope, history, previous_edited, previous_state, state));
            doc.link.redo_steps.push(steps);
        } else {
            editor.undo.push((label.clone(), previous, previous_keys, scope, history, previous_edited, previous_state, state));
            doc.link.undo_steps.push(steps);
        }
        // Back at the state the file holds (an undo of every edit since a save), the document is
        // saved again.
        let unsaved = editor.unsaved();
        doc.link.trim();
        Self::adopt_keys(doc);
        Self::refresh_scoped(doc, scope)?;
        doc.dirty = unsaved;
        doc.generation += 1;
        Ok(label)
    }

    /// [`Session::step_history`] for the step at `i` under the other scope's later ones: the
    /// KDM state undoes (or redoes) its transactions and the document becomes the KDM state's view,
    /// keeping the later steps. A step the KDM state does not hold can't be taken back without the
    /// later steps, so there is nothing to do (`None`).
    fn step_under(doc: &mut Document, i: usize, undo: bool, history: UndoScope) -> Option<String> {
        let steps = *(if undo { &doc.link.undo_steps } else { &doc.link.redo_steps }).get(i)?;
        let current = doc.editor.as_ref()?.cos.clone();
        let (view, steps) = doc.link.replay(steps, undo, history, &current)?;
        let file = doc.back_at_file();
        let editor = doc.editor.as_mut()?;
        let (label, ..) = if undo { editor.undo.remove(i) } else { editor.redo.remove(i) };
        if undo {
            doc.link.undo_steps.remove(i)
        } else {
            doc.link.redo_steps.remove(i)
        };
        // The KDM state's view keeps the later steps: a state of its own, unless that is what the file holds. Its
        // passwords are the later steps', and so is its edit time: they are still the last edits.
        let (view, keys, edited, state) = match file {
            Some(back) => (back.cos, back.keys, None, back.state),
            None => (view, editor.keys.clone(), editor.edited, fresh_state()),
        };
        let previous = std::mem::replace(&mut editor.cos, view);
        let previous_keys = std::mem::replace(&mut editor.keys, keys);
        let previous_edited = std::mem::replace(&mut editor.edited, edited);
        let previous_state = std::mem::replace(&mut editor.state, state);
        let entry = (label.clone(), previous, previous_keys, Scope::Full, history, previous_edited, previous_state, state);
        let unsaved = editor.unsaved();
        if undo {
            editor.redo.push(entry);
            doc.link.redo_steps.push(steps);
        } else {
            editor.undo.push(entry);
            doc.link.undo_steps.push(steps);
        }
        doc.link.trim();
        Self::adopt_keys(doc);
        Self::refresh_scoped(doc, Scope::Full).ok()?;
        doc.dirty = unsaved;
        doc.generation += 1;
        Some(label)
    }

    /// Use the current state's password for viewing (protection edits change it).
    fn adopt_keys(doc: &mut Document) {
        if let Some(e) = doc.editor.as_ref() {
            doc.password = e.keys.render.clone();
            doc.config.password = e.keys.render.as_deref().map(Arc::from);
        }
    }

    /// Rebuild the working bytes and the view data that `scope` may have changed. Metadata edits
    /// keep the renderer; other scopes also replace it.
    /// Comment and form edits skip the full re-inspection (seconds on very large files): the
    /// comment list and field values are re-read from the object graph instead.
    fn refresh_scoped(doc: &mut Document, scope: Scope) -> Result<(), EditError> {
        if scope == Scope::Full || doc.info.encrypted != doc.editor.as_ref().is_some_and(|e| e.cos.output_handler().is_some()) {
            return Self::refresh(doc);
        }
        let Some(editor) = doc.editor.as_ref() else { return Ok(()) };
        let bytes = if editor.cos.is_modified() {
            Arc::new(write_incremental(&editor.cos, &SaveOptions::default()).map_err(|e| EditError::Write(e.to_string()))?)
        } else {
            editor.cos.bytes().clone()
        };
        if scope == Scope::Metadata {
            // Read the way the full inspection reads them (NULs and spaces trimmed, empty is
            // none), so editing one entry doesn't change how the others display.
            let info = |key| kition_pdf_organize::info(&editor.cos, key).map(|v| v.trim_matches('\0').trim().to_string()).filter(|v| !v.is_empty());
            doc.info.title = info("Title");
            doc.info.author = info("Author");
            doc.info.subject = info("Subject");
            doc.info.keywords = info("Keywords");
            doc.info.creator = info("Creator");
            doc.info.producer = info("Producer");
            doc.info.file_size = bytes.len();
            if !doc.signatures.is_empty() {
                doc.signatures = signatures_of(&editor.cos, &bytes, &doc.trust, &doc.sig_cache);
            }
            doc.bytes = bytes;
            return Ok(());
        }
        let form = Arc::new(kition_pdf_forms::fields(&editor.cos));
        match scope {
            Scope::Metadata => return Ok(()),
            Scope::Comments => doc.info.annotations = comment_list(&editor.cos),
            Scope::Form => {
                for f in &mut doc.info.fields {
                    if let Some(ff) = form.iter().find(|x| x.name == f.name) {
                        f.value = match ff.kind {
                            kition_pdf_forms::FieldKind::CheckBox | kition_pdf_forms::FieldKind::Radio => {
                                Some(ff.value.first().cloned().unwrap_or_else(|| "Off".into()))
                            }
                            _ if ff.value.is_empty() => None,
                            _ => Some(ff.value.join(", ")),
                        };
                    }
                }
            }
            // Handled above; kept as a full refresh so the match stays total.
            Scope::Full => return Self::refresh(doc),
        }
        doc.info.file_size = bytes.len();
        doc.form = form;
        if !doc.signatures.is_empty() {
            doc.signatures = signatures_of(&editor.cos, &bytes, &doc.trust, &doc.sig_cache);
        }
        doc.display = display_bytes(Some(editor), &bytes);
        doc.renderer = RenderPool::new(doc.display.clone(), render_threads(), doc.config.clone());
        doc.bytes = bytes;
        doc.keep_comment_ids();
        Ok(())
    }

    /// Rebuild working bytes, inspection and renderer from the current edit state.
    fn refresh(doc: &mut Document) -> Result<(), EditError> {
        let Some(editor) = doc.editor.as_ref() else { return Ok(()) };
        let view = PreparedView::new(doc, editor, &doc.xfa_warnings)?;
        view.install(doc);
        Ok(())
    }

    /// Check known save restrictions before a compound save flattens editable marks.
    /// Permission and no-op behavior match `apply(FlattenFillSign)`. The COS check
    /// models the prospective write, without the unchanged-file save fast path.
    /// This does not make serialization, reopening or filesystem failures atomic.
    pub fn check_save_with_flatten(&self, id: DocId, full: bool) -> Result<(), EditError> {
        let doc = self.get(id).ok_or(EditError::NoDocument)?;
        let editor = doc.editor.as_ref().ok_or_else(|| EditError::ReadOnly(doc.read_only_reason.clone().unwrap_or_default()))?;
        if let Some(permissions) = editor.cos.permissions() {
            check_permission(&Edit::FlattenFillSign, &permissions)?;
        }
        if !kition_pdf_annot::has_visible_fill_sign(&editor.cos) {
            return Ok(());
        }
        doc.check_editable()?;
        if full && doc.is_signed() {
            return Err(EditError::Signed);
        }
        kition_pdf_cos::check_write_capability(&editor.cos, full).map_err(|error| EditError::Write(error.to_string()))
    }

    /// The bytes to write for Save: an incremental update of the file as opened/last saved,
    /// with `/ModDate` stamped at the last edit's time ([`Editor::edited`], never the time of
    /// saving: saving an unchanged document again writes the same bytes). Call `mark_saved`
    /// after writing them successfully.
    pub fn save_bytes(&self, id: DocId) -> Result<Arc<Vec<u8>>, EditError> {
        let doc = self.get(id).ok_or(EditError::NoDocument)?;
        let Some(editor) = doc.editor.as_ref() else { return Ok(doc.bytes.clone()) };
        if doc.dirty
            && let Some(kdm) = doc.kdm().filter(|kdm| kdm.is_live())
        {
            return kdm.live_file().map(Arc::new).map_err(|e| EditError::Write(e.to_string()));
        }
        if !editor.cos.is_modified() {
            return Ok(editor.cos.bytes().clone());
        }
        let opts = SaveOptions { mod_date: editor.edited.map(kition_pdf_cos::pdf_date), ..SaveOptions::default() };
        guard(|| write_incremental(&editor.cos, &opts)).map_err(EditError::Write)?.map(Arc::new).map_err(|e| EditError::Write(e.to_string()))
    }

    /// A compact, garbage-collected rewrite (Save As ▸ "Optimized" / Reduce File Size groundwork).
    /// Dated as [`Session::save_bytes`] dates: at the last edit, the file's own when never edited.
    pub fn save_full_bytes(&self, id: DocId) -> Result<Arc<Vec<u8>>, EditError> {
        let doc = self.get(id).ok_or(EditError::NoDocument)?;
        if doc.is_signed() {
            return Err(EditError::Signed);
        }
        let editor = doc.editor.as_ref().ok_or_else(|| EditError::ReadOnly(doc.read_only_reason.clone().unwrap_or_default()))?;
        let opts = SaveOptions { mod_date: editor.edited.map(kition_pdf_cos::pdf_date), ..SaveOptions::default() };
        guard(|| write_full(&editor.cos, &opts)).map_err(EditError::Write)?.map(Arc::new).map_err(|e| EditError::Write(e.to_string()))
    }

    /// Record a successful save of `bytes` (to `path`, if any): rebase editing on the saved file
    /// so the next save appends only newer edits. Undo history is kept.
    pub fn mark_saved(&mut self, id: DocId, bytes: Arc<Vec<u8>>, path: Option<String>) -> Result<(), EditError> {
        let doc = self.doc_mut(id)?;
        if let Some(editor) = doc.editor.as_mut() {
            // Saved incrementally, the file is the base with the edits appended (the same objects
            // under the same numbers): the KDM state keeps its base ([`kdm_bridge`]).
            let base = editor.cos.bytes();
            let extends = bytes.len() >= base.len() && bytes.starts_with(base);
            // An encrypted file needs the password it is protected with now (the owner
            // password when known, so saving never downgrades this session's rights).
            editor.cos = kition_pdf_cos::Document::open_with_password(bytes.clone(), editor.keys.reopen.as_deref())
                .map_err(|e| EditError::Reopen(e.to_string()))?;
            editor.keys.protection_pending = false;
            // The saved file carries the edit time; the next save of it is the file again.
            editor.edited = None;
            let password = editor.keys.reopen.clone().or_else(|| editor.keys.render.clone());
            doc.link.saved(&editor.cos, extends, password.as_deref());
            doc.link.at_file();
            editor.at_file();
            editor.trim_undo();
            doc.link.trim_undo(editor.undo.len());
        }
        if let Some(p) = path {
            doc.name = std::path::Path::new(&p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone());
            doc.path = Some(p);
        }
        doc.dirty = false;
        doc.snapshotted = false;
        doc.generation += 1;
        Self::refresh(doc)
    }

    /// Starts a run of edits that undo as one step: answers the state the run starts from, which
    /// ends it ([`Session::end_step`] or [`Session::abandon_step`], one of which must follow). A run
    /// inside another ends first. Nothing changes yet.
    pub fn begin_step(&mut self, id: DocId) -> Result<StepStart, EditError> {
        let nobodys = UndoScope::of(self.origin().kind).is_none();
        let doc = self.doc_mut(id)?;
        if doc.editor.is_none() {
            return Err(EditError::ReadOnly(doc.read_only_reason.clone().unwrap_or_default()));
        }
        // The run is a group of the KDM state, so there is one now.
        let password = doc.strongest_password();
        doc.start_kdm(password.as_deref());
        let group = !nobodys && doc.link.begin_group();
        let editor = doc.editor.as_mut().ok_or(EditError::NoDocument)?;
        let before = nobodys.then(|| Box::new(editor.clone()));
        editor.open_steps += 1;
        Ok(StepStart {
            doc: id,
            state: editor.state,
            cos: editor.cos.clone(),
            keys: editor.keys.clone(),
            edited: editor.edited,
            redo: editor.redo.clone(),
            held: (doc.link.undo_steps.clone(), doc.link.redo_steps.clone()),
            group,
            before,
        })
    }

    /// Ends the run `start` began: the undo steps its edits made since become one, named `label`
    /// (else the first edit's name). An undo or redo inside the run is the caller's to refuse.
    pub fn end_step(&mut self, start: &StepStart, label: Option<&str>) -> Result<(), EditError> {
        let doc = self.doc_mut(start.doc)?;
        if start.group {
            doc.link.end_group();
        }
        Self::one_step(doc, start, label);
        Ok(())
    }

    /// The undo steps the edits of the run `start` made become one.
    fn one_step(doc: &mut Document, start: &StepStart, label: Option<&str>) {
        let Some(editor) = doc.editor.as_mut() else { return };
        editor.open_steps = editor.open_steps.saturating_sub(1);
        if start.before.is_some() {
            // A host's batch has no steps to join.
            return;
        }
        // The run's steps: from the one that holds the state it started from to the top.
        let Some(first) = editor.undo.iter().rposition(|step| step.6 == start.state) else { return };
        let made = editor.undo.len() - first;
        if made == 1 {
            if let (Some(label), Some(step)) = (label, editor.undo.last_mut()) {
                step.0 = label.to_owned();
            }
            editor.trim_undo();
            doc.link.trim_undo(editor.undo.len());
            return;
        }
        let mut steps = editor.undo.drain(first..);
        let Some(oldest) = steps.next() else { return };
        let scope = steps.fold(oldest.3, |scope, step| if step.3 == scope { scope } else { Scope::Full });
        let (name, snapshot, keys, _, history, edited, state, _) = oldest;
        editor.undo.push((label.map_or(name, str::to_owned), snapshot, keys, scope, history, edited, state, editor.state));
        editor.trim_undo();
        // The KDM state's steps of each history step, beside them: summed into the one step.
        let kept = doc.link.undo_steps.len().saturating_sub(made);
        let kdm_state: u32 = doc.link.undo_steps.drain(kept..).fold(0u32, u32::saturating_add);
        doc.link.pushed(kdm_state, editor.undo.len());
    }

    /// Ends the run `start` began by taking all of it back (a step of it failed): the document, the KDM state and
    /// both histories are what they were before it. A run inside another leaves the outer one to be taken back too.
    pub fn abandon_step(&mut self, mut start: StepStart) -> Result<(), EditError> {
        let origin = self.origin();
        let doc = self.doc_mut(start.doc)?;
        if start.group && !doc.link.cancel_group() {
            return self.undo_run(&start);
        }
        let Some(editor) = doc.editor.as_mut() else { return Ok(()) };
        editor.open_steps = editor.open_steps.saturating_sub(1);
        if let Some(before) = start.before.take() {
            return Self::put_back(doc, *before);
        }
        if editor.state == start.state {
            return Ok(());
        }
        if !start.group && !doc.link.in_group() {
            editor.open_steps += 1;
            return self.undo_run(&start);
        }
        if let Some(first) = editor.undo.iter().rposition(|step| step.6 == start.state) {
            editor.undo.truncate(first);
        }
        editor.redo = start.redo;
        (editor.cos, editor.keys, editor.edited, editor.state) = (start.cos, start.keys, start.edited, start.state);
        let unsaved = editor.unsaved();
        if !start.group {
            // The outer run's group takes the KDM state back. Until then it follows the document.
            let password = editor.keys.reopen.clone().or_else(|| editor.keys.render.clone());
            let cos = editor.cos.clone();
            doc.link.record(&origin, &cos, password.as_deref());
        }
        (doc.link.undo_steps, doc.link.redo_steps) = start.held;
        doc.link.trim();
        Self::adopt_keys(doc);
        doc.dirty = unsaved;
        doc.generation += 1;
        Self::refresh(doc)
    }

    /// [`Session::abandon_step`] where the KDM state can't take the run back as a group (it was left, or others'
    /// changes came in during the run): the run's edits become one step, which is undone and not kept for redo. Of
    /// the redo steps from before it, those the KDM state held can't be done again over what changed since.
    fn undo_run(&mut self, start: &StepStart) -> Result<(), EditError> {
        self.end_step(start, None)?;
        let doc = self.doc_mut(start.doc)?;
        let Some(history) = doc.editor.as_ref().and_then(|e| e.undo.last()).filter(|step| step.6 == start.state).map(|step| step.4) else {
            return Ok(());
        };
        self.undo_in(start.doc, history)?;
        let doc = self.doc_mut(start.doc)?;
        if let Some(editor) = doc.editor.as_mut() {
            editor.redo = start.redo.iter().zip(&start.held.1).filter(|(_, steps)| **steps == 0).map(|(step, _)| step.clone()).collect();
            doc.link.redo_steps = vec![0; editor.redo.len()];
        }
        doc.link.trim();
        Ok(())
    }

    /// The document as it was `before` a run of edits that are in no undo history, with the steps it had then.
    fn put_back(doc: &mut Document, before: Editor) -> Result<(), EditError> {
        if doc.editor.as_ref().is_none_or(|editor| editor.state == before.state) {
            return Ok(());
        }
        let password = before.keys.reopen.clone().or_else(|| before.keys.render.clone());
        doc.link.record(&Origin::system("undo"), &before.cos, password.as_deref());
        // A step the run took out of a history, which the KDM state no longer holds, steps back by its own snapshot.
        for (steps, held) in [(&mut doc.link.undo_steps, before.undo.len()), (&mut doc.link.redo_steps, before.redo.len())] {
            if steps.len() != held {
                *steps = vec![0; held];
            }
        }
        doc.link.trim();
        let unsaved = before.unsaved();
        doc.editor = Some(before);
        Self::adopt_keys(doc);
        doc.dirty = unsaved;
        doc.generation += 1;
        Self::refresh(doc)
    }

    /// What the document is now, before a host writes the bytes [`Session::save_bytes`] gives for it:
    /// what [`Session::mark_saved_at`] takes when the document changed while they were written.
    pub fn save_point(&self, id: DocId) -> Option<SavePoint> {
        let doc = self.get(id)?;
        let editor = doc.editor.as_ref()?;
        let kdm = doc.kdm().and_then(|kdm| kdm.kdm_state().fork(kdm.kdm_state().actor()).ok());
        Some(SavePoint { state: editor.state, keys: editor.keys.clone(), kdm })
    }

    /// `bytes`, saved at `point`, are in the file, and the document changed after that: the file is what
    /// the document was then, so an undo back to it leaves nothing unsaved, and the document is saved now
    /// when it holds that already. The edits since stay unsaved. An error changes nothing.
    pub fn mark_saved_at(&mut self, id: DocId, point: SavePoint, bytes: Arc<Vec<u8>>) -> Result<(), EditError> {
        let doc = self.doc_mut(id)?;
        let Some(editor) = doc.editor.as_mut() else { return Ok(()) };
        // The file's own bytes were written again.
        if editor.saved == Some(point.state) {
            return Ok(());
        }
        let file = kition_pdf_cos::Document::open_with_password(bytes, point.keys.reopen.as_deref()).map_err(|e| EditError::Reopen(e.to_string()))?;
        // What the document holds says whether it is the file, not that it came back to a state of that number: the
        // other history may have stepped, or a collaborator's change come, since.
        if editor.state == point.state {
            editor.state = fresh_state();
        }
        editor.saved = Some(point.state);
        editor.file = Some(file);
        editor.file_keys = Keys { protection_pending: false, ..point.keys };
        doc.link.file_is(point.kdm.as_ref());
        doc.dirty = true;
        match doc.back_at_file() {
            Some(back) => doc.is_file_again(back),
            None => Ok(()),
        }
    }

    /// A save whose bytes reached storage and are nothing this history knows ([`Session::mark_saved_at`] does not take
    /// them): no undo or redo makes the document saved.
    pub fn forget_saved(&mut self, id: DocId) -> Result<(), EditError> {
        let doc = self.doc_mut(id)?;
        if let Some(editor) = doc.editor.as_mut() {
            editor.saved = None;
            editor.file = None;
        }
        doc.dirty = true;
        Ok(())
    }

    /// File ▸ Revert: back to the last saved version (or the file as opened). Undo history is
    /// cleared.
    pub fn revert(&mut self, id: DocId) -> Result<(), EditError> {
        let doc = self.doc_mut(id)?;
        let editor = doc.editor.as_mut().ok_or_else(|| EditError::ReadOnly(doc.read_only_reason.clone().unwrap_or_default()))?;
        // What the document stands on after an undo past a save is an older base than the file.
        let base = editor.file.as_ref().unwrap_or(&editor.cos).bytes().clone();
        // The saved file opens with the passwords of the state that was saved: try the current
        // ones, then each earlier state's.
        let mut candidates = vec![editor.keys.clone()];
        candidates.extend(editor.undo.iter().rev().map(|s| s.2.clone()));
        candidates.push(Keys::default());
        let (cos, keys) = candidates
            .into_iter()
            .find_map(|k| kition_pdf_cos::Document::open_with_password(base.clone(), k.reopen.as_deref()).ok().map(|c| (c, k)))
            .ok_or_else(|| EditError::Reopen("the saved file can't be opened".into()))?;
        editor.cos = cos;
        editor.keys = Keys { protection_pending: false, ..keys };
        editor.edited = None;
        editor.undo.clear();
        editor.redo.clear();
        editor.state = fresh_state();
        editor.at_file();
        // The KDM state follows (a `system` change: the history is gone).
        let password = editor.keys.reopen.clone().or_else(|| editor.keys.render.clone());
        doc.link.record(&Origin::system("revert"), &editor.cos, password.as_deref());
        doc.link.cleared();
        doc.link.at_file();
        Self::adopt_keys(doc);
        doc.dirty = false;
        doc.snapshotted = false;
        doc.generation += 1;
        Self::refresh(doc)
    }

    /// The page count of another PDF (Replace Pages, Insert Pages dialogs).
    pub fn page_count_of(&self, name: &str, bytes: &Arc<Vec<u8>>) -> Result<usize, EditError> {
        Ok(kition_pdf_organize::page_count(&open_source(name, bytes)?)?)
    }

    /// A new blank document (Create ▸ Blank page).
    pub fn create_blank(&self, width: f64, height: f64, pages: usize) -> Result<Arc<Vec<u8>>, EditError> {
        self.write_new(&kition_pdf_create::blank(width, height, pages)?)
    }

    /// A new document with one page per image (PNG, JPEG).
    pub fn create_from_images(&self, images: &[(String, Vec<u8>)]) -> Result<Arc<Vec<u8>>, EditError> {
        self.write_new(&kition_pdf_create::from_images(images)?)
    }

    /// Create image pages at embedded resolution or a fixed dpi, without resampling.
    pub fn create_from_images_with_resolution(&self, images: &[(String, Vec<u8>)], resolution: ImageResolution) -> Result<Arc<Vec<u8>>, EditError> {
        self.write_new(&kition_pdf_create::from_images_with_resolution(images, resolution)?)
    }

    /// A new document from plain text (US Letter, 11 pt Helvetica).
    pub fn create_from_text(&self, title: &str, text: &str) -> Result<Arc<Vec<u8>>, EditError> {
        self.write_new(&kition_pdf_create::from_text(title, text, kition_pdf_create::LETTER, 11.0)?)
    }

    /// Convert a file Create understands (an image or plain text) to PDF bytes; a PDF is checked
    /// (it must open and allow copying pages) and returned as it is.
    pub fn convert_to_pdf(&self, name: &str, bytes: &Arc<Vec<u8>>) -> Result<(SourceKind, Arc<Vec<u8>>), EditError> {
        let Some(kind) = source_kind(name, bytes) else {
            return Err(EditError::Source(format!("{name}: this file type can't be converted; use a PDF, an image or a .txt file")));
        };
        let title = name.rsplit_once('.').map_or(name, |(s, _)| s);
        // Image decoders read untrusted bytes: a panic in one must not take the app down.
        let created = guard(|| match kind {
            SourceKind::Pdf => open_source(name, bytes).map(|_| bytes.clone()),
            SourceKind::Image => self.create_from_images(&[(name.to_string(), bytes.to_vec())]),
            SourceKind::Text => self.create_from_text(title, &decode_text(bytes)),
        })
        .map_err(|_| EditError::Source(format!("{name}: the file could not be read")))?;
        Ok((kind, created?))
    }

    /// Reduce File Size: the defaults (images above 225 ppi to 150 ppi, JPEG medium
    /// quality; thumbnails dropped), identical resources merged, unused objects dropped, objects
    /// packed into compressed object streams. Returns the bytes and how many objects were
    /// merged. The open document is not changed (the reduced copy is a new file).
    pub fn reduced_bytes(&self, id: DocId) -> Result<(Arc<Vec<u8>>, usize), EditError> {
        let (bytes, report) = self.optimized_bytes(id, &optimize::Settings::default(), &[])?;
        Ok((bytes, report.merged))
    }

    /// Optimize PDF ▸ Advanced optimization: `settings` for images and objects, plus Remove
    /// Hidden Information's `discard` categories (user data). A full rewrite: signed documents
    /// are refused. The open document is not changed. This is [`Self::optimize_job`] run in
    /// place, without progress.
    pub fn optimized_bytes(&self, id: DocId, settings: &optimize::Settings, discard: &[Hidden]) -> Result<(Arc<Vec<u8>>, OptimizeReport), EditError> {
        self.optimize_job(id, settings, discard)?.run(|_| true)
    }

    /// Export comments and/or form data: XFDF and FDF carry either or both; XML, CSV and text
    /// are form data only.
    pub fn export_data(&self, id: DocId, format: DataFormat, comments: bool, fields: bool) -> Result<Vec<u8>, EditError> {
        let doc = self.get(id).ok_or(EditError::NoDocument)?;
        let cos = self.cos(id)?;
        guard(|| match format {
            DataFormat::Xfdf => kition_pdf_xfdf::export_xfdf(cos, comments, fields, &doc.name).into_bytes(),
            DataFormat::Fdf => kition_pdf_xfdf::export_fdf(cos, comments, fields, &doc.name),
            other => kition_pdf_xfdf::export_data(cos, other).into_bytes(),
        })
        .map_err(EditError::Write)
    }

    /// The print-ready PDF for `settings` (sheets laid out for the paper; see `kition-pdf-print`).
    pub fn print_pdf(&self, id: DocId, settings: &print::Settings) -> Result<Vec<u8>, EditError> {
        let doc = self.get(id).ok_or(EditError::NoDocument)?;
        if !doc.allows_printing() {
            return Err(EditError::NotPermitted("printing"));
        }
        let cos = self.cos(id)?;
        // The sheets show the fields the page view does.
        let filled = kition_pdf_fonts::undrawn::untold(|| kition_pdf_forms::with_missing_appearances(cos));
        kition_pdf_print::impose(filled.as_ref().unwrap_or(cos), settings).map_err(|e| EditError::Print(e.to_string()))
    }

    /// Combine whole files, in order, into new PDF bytes (one bookmark per file).
    pub fn combine(&self, sources: &[(String, Arc<Vec<u8>>)]) -> Result<Arc<Vec<u8>>, EditError> {
        let docs = sources.iter().map(|(n, b)| open_source(n, b)).collect::<Result<Vec<_>, _>>()?;
        let named: Vec<(&str, &kition_pdf_cos::Document)> = sources.iter().map(|(n, _)| n.as_str()).zip(docs.iter()).collect();
        let out = kition_pdf_organize::combine(&named)?;
        self.write_new(&out)
    }

    /// Combine Files with a page range per file ("1-3, 6"; `None` or empty for all pages).
    pub fn combine_ranges(&self, sources: &[CombineSource]) -> Result<Arc<Vec<u8>>, EditError> {
        self.combine_unlocked(sources, &[])
    }

    /// [`Self::combine_ranges`] with the password each encrypted source is opened with, by
    /// position (missing or `None`: no password). The result is not encrypted.
    pub fn combine_unlocked(&self, sources: &[CombineSource], passwords: &[Option<&str>]) -> Result<Arc<Vec<u8>>, EditError> {
        let docs = sources
            .iter()
            .enumerate()
            .map(|(i, (n, b, _))| open_source_with(n, b, passwords.get(i).copied().flatten()))
            .collect::<Result<Vec<_>, _>>()?;
        let mut pages = Vec::with_capacity(docs.len());
        for ((name, _, range), d) in sources.iter().zip(&docs) {
            let range = range.as_deref().map(str::trim).filter(|r| !r.is_empty());
            pages.push(match range {
                Some(r) => {
                    let n = kition_pdf_organize::page_count(d)?;
                    let p = kition_pdf_print::select_pages(n, Some(r), &[], kition_pdf_print::Subset::All, false)
                        .map_err(|e| EditError::Print(format!("{name}: {e}")))?;
                    Some(p)
                }
                None => None,
            });
        }
        let named: Vec<(&str, &kition_pdf_cos::Document, Option<&[usize]>)> =
            sources.iter().zip(docs.iter()).zip(&pages).map(|(((n, _, _), d), p)| (n.as_str(), d, p.as_deref())).collect();
        let out = kition_pdf_organize::combine_selected(&named)?;
        self.write_new(&out)
    }

    /// [`Self::combine_unlocked`] where sources with the same `groups` key (by position) are one
    /// file split into several runs placed apart: each file is opened and copied once, so it keeps
    /// one bookmark, its links between its own pages, its fields and its attachments whole (see
    /// `kition_pdf_organize::combine_grouped`). A group's later sources use its first source's bytes
    /// and password; a source without a key is a file of its own.
    pub fn combine_grouped(&self, sources: &[CombineSource], groups: &[u64], passwords: &[Option<&str>]) -> Result<Arc<Vec<u8>>, EditError> {
        // Each file opened once: `file[i]` is source i's place in `docs`.
        let (mut keys, mut docs, mut file): (Vec<Option<u64>>, Vec<kition_pdf_cos::Document>, Vec<usize>) = (Vec::new(), Vec::new(), Vec::new());
        for (i, (name, bytes, _)) in sources.iter().enumerate() {
            let key = groups.get(i).copied();
            let known = key.and_then(|k| keys.iter().position(|g| *g == Some(k)));
            let at = match known {
                Some(at) => at,
                None => {
                    docs.push(open_source_with(name, bytes, passwords.get(i).copied().flatten())?);
                    keys.push(key);
                    docs.len() - 1
                }
            };
            file.push(at);
        }
        let mut pages = Vec::with_capacity(sources.len());
        for ((name, _, range), at) in sources.iter().zip(&file) {
            let range = range.as_deref().map(str::trim).filter(|r| !r.is_empty());
            let Some(d) = docs.get(*at) else { return Err(EditError::Write(format!("{name}: not opened"))) };
            pages.push(match range {
                Some(r) => {
                    let n = kition_pdf_organize::page_count(d)?;
                    let p = kition_pdf_print::select_pages(n, Some(r), &[], kition_pdf_print::Subset::All, false)
                        .map_err(|e| EditError::Print(format!("{name}: {e}")))?;
                    Some(p)
                }
                None => None,
            });
        }
        let mut runs: Vec<kition_pdf_organize::Run<'_>> = Vec::with_capacity(sources.len());
        for (((name, _, _), at), p) in sources.iter().zip(&file).zip(&pages) {
            let Some(d) = docs.get(*at) else { return Err(EditError::Write(format!("{name}: not opened"))) };
            runs.push((*at, name.as_str(), d, p.as_deref()));
        }
        let out = kition_pdf_organize::combine_grouped(&runs)?;
        self.write_new(&out)
    }

    /// New PDF bytes containing copies of `pages` of the document (Extract Pages).
    pub fn extract(&self, id: DocId, pages: &[usize]) -> Result<Arc<Vec<u8>>, EditError> {
        let src = self.cos(id)?;
        if src.permissions().is_some_and(|p| !p.assemble()) {
            return Err(EditError::NotPermitted("extracting pages"));
        }
        let out = kition_pdf_organize::extract_pages(src, pages)?;
        self.write_new(&out)
    }

    /// Split the document into several new PDFs.
    pub fn split(&self, id: DocId, by: &kition_pdf_organize::SplitBy) -> Result<Vec<SplitPart>, EditError> {
        let src = self.cos(id)?;
        if src.permissions().is_some_and(|p| !p.assemble()) {
            return Err(EditError::NotPermitted("splitting the document"));
        }
        let n = kition_pdf_organize::page_count(src)?;
        kition_pdf_organize::split_ranges(n, by)
            .into_iter()
            .map(|r| {
                let doc = kition_pdf_organize::extract_pages(src, &r.clone().collect::<Vec<_>>())?;
                Ok((r.start + 1, r.end, self.write_new(&doc)?))
            })
            .collect()
    }

    /// Split into parts of at most `max_bytes` each (by "File size"): pages are taken in
    /// order while their size (as single-page files, an over-estimate because shared fonts and
    /// images count once per part) fits; a page larger than the limit is a part of its own.
    pub fn split_by_size(&self, id: DocId, max_bytes: usize) -> Result<Vec<SplitPart>, EditError> {
        let src = self.cos(id)?;
        if src.permissions().is_some_and(|p| !p.assemble()) {
            return Err(EditError::NotPermitted("splitting the document"));
        }
        let n = kition_pdf_organize::page_count(src)?;
        let mut cuts = Vec::new();
        let mut used = 0usize;
        for p in 0..n {
            let size = self.write_new(&kition_pdf_organize::extract_pages(src, &[p])?)?.len();
            if used > 0 && used + size > max_bytes {
                cuts.push(p);
                used = 0;
            }
            used += size;
        }
        self.split(id, &kition_pdf_organize::SplitBy::Before(cuts))
    }

    /// Web addresses in the text of every page (Create links from URLs): (page, one rectangle
    /// per line in user space, URI). Text that already has a link over it is skipped.
    pub fn find_urls(&self, id: DocId) -> Vec<(usize, Vec<[f64; 4]>, String)> {
        let Some(doc) = self.get(id) else { return Vec::new() };
        let config = RenderConfig { password: doc.password.as_deref().map(Arc::from), ..Default::default() };
        let mut r = kition_pdf_render::PageRenderer::new(doc.bytes.clone(), config);
        let mut out = Vec::new();
        for page in 0..doc.info.pages.len() {
            let res =
                r.render(kition_pdf_render::RenderRequest { page, kind: kition_pdf_render::RequestKind::Text, scale: 1.0, ..Default::default() });
            let Some(text) = res.text else { continue };
            let found: std::cell::RefCell<Vec<(std::ops::Range<usize>, String)>> = Default::default();
            let hits = text.find_with(|chars| {
                let urls = kition_pdf_annot::links::find_urls(chars);
                let ranges = urls.iter().map(|u| u.0.clone()).collect();
                *found.borrow_mut() = urls;
                ranges
            });
            for (glyphs, (_, uri)) in hits.into_iter().zip(found.into_inner()) {
                let rects: Vec<[f64; 4]> = text
                    .line_rects(glyphs)
                    .into_iter()
                    .map(|v| {
                        let q = doc.info.pages[page].view_rect_to_quad(v);
                        let xs = [q[0], q[2], q[4], q[6]];
                        let ys = [q[1], q[3], q[5], q[7]];
                        [
                            xs.iter().copied().fold(f64::MAX, f64::min),
                            ys.iter().copied().fold(f64::MAX, f64::min),
                            xs.iter().copied().fold(f64::MIN, f64::max),
                            ys.iter().copied().fold(f64::MIN, f64::max),
                        ]
                    })
                    .filter(|r| {
                        !doc.links.iter().any(|l| l.page == page && l.rect[0] < r[2] && r[0] < l.rect[2] && l.rect[1] < r[3] && r[1] < l.rect[3])
                    })
                    .collect();
                if !rects.is_empty() {
                    out.push((page, rects, uri));
                }
            }
        }
        out
    }

    /// A page of the bookmark list in outline order: up to `limit` bookmarks from position `offset`.
    /// The document's own structure is read for it, so every bookmark can be reached by paging.
    pub fn bookmark_page(&self, id: DocId, offset: usize, limit: usize) -> Option<BookmarkPage> {
        let doc = self.get(id)?;
        if let Some(editor) = doc.editor.as_ref() {
            let page = kition_pdf_organize::bookmark_page(&editor.cos, offset, limit);
            let rows = page.bookmarks.into_iter().map(|b| BookmarkRow { path: b.path, title: b.title, open: b.open, page: b.page }).collect();
            return Some(BookmarkPage { rows, next: page.next, truncated: false });
        }
        let all = outline_rows(&doc.info.outline);
        let end = offset.saturating_add(limit);
        let rows = all.iter().skip(offset).take(limit).cloned().collect();
        Some(BookmarkPage { rows, next: (end < all.len()).then_some(end), truncated: doc.info.outline_more })
    }

    /// Top-level bookmarks as split points: (first page of each part, its bookmark's title).
    pub fn bookmark_splits(&self, id: DocId) -> Vec<(usize, String)> {
        let Some(doc) = self.get(id) else { return Vec::new() };
        let top: Vec<(Option<usize>, String)> = match doc.editor.as_ref() {
            Some(editor) => kition_pdf_organize::top_level_bookmarks(&editor.cos).into_iter().map(|b| (b.page, b.title)).collect(),
            None => doc.info.outline.iter().map(|o| (o.page, o.title.clone())).collect(),
        };
        let mut out: Vec<(usize, String)> = top.into_iter().filter_map(|(page, title)| Some((page?, title))).collect();
        out.sort_by_key(|x| x.0);
        out.dedup_by_key(|x| x.0);
        out
    }

    /// Open freshly created bytes (combine / extract) as a new, unsaved document.
    pub fn open_new(&mut self, name: impl Into<String>, bytes: Arc<Vec<u8>>) -> Result<DocId, OpenError> {
        let id = self.open(name, None, bytes, None)?;
        if let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
            d.dirty = true;
            if let Some(editor) = d.editor.as_mut() {
                editor.saved = None;
            }
            // Unsaved work with no edit yet still needs its first recovery snapshot.
            d.generation += 1;
        }
        Ok(id)
    }

    fn cos(&self, id: DocId) -> Result<&kition_pdf_cos::Document, EditError> {
        let doc = self.get(id).ok_or(EditError::NoDocument)?;
        doc.editor.as_ref().map(|e| &e.cos).ok_or_else(|| EditError::ReadOnly(doc.read_only_reason.clone().unwrap_or_default()))
    }

    /// [`Self::cos`] of a document that is about to be written with something added.
    fn editable_cos(&self, id: DocId) -> Result<&kition_pdf_cos::Document, EditError> {
        self.get(id).ok_or(EditError::NoDocument)?.check_editable()?;
        self.cos(id)
    }

    fn write_new(&self, doc: &kition_pdf_cos::Document) -> Result<Arc<Vec<u8>>, EditError> {
        // A new document carries no Kition identity (document-data A1).
        let opts = SaveOptions { mod_date: self.now().map(kition_pdf_cos::pdf_date), ..SaveOptions::default() };
        write_full(doc, &opts).map(Arc::new).map_err(|e| EditError::Write(e.to_string()))
    }

    /// Documents with unsaved changes made since the last call: their current working file,
    /// for crash recovery. Encrypted documents stay encrypted in the snapshot.
    pub fn autosave_snapshots(&mut self) -> Vec<RecoverySnapshot> {
        let mut out = Vec::new();
        for d in &mut self.docs {
            if (d.dirty || d.snapshotted) && d.generation != d.snapshot_generation {
                d.snapshot_generation = d.generation;
                d.snapshotted = true;
                out.push(RecoverySnapshot {
                    doc: d.id,
                    name: d.name.clone(),
                    path: d.path.clone(),
                    bytes: d.bytes.clone(),
                    encrypted: d.info.encrypted || d.editor.as_ref().is_some_and(|e| e.cos.security().is_some()),
                });
            }
        }
        out
    }

    /// Mark a document opened from a recovery file: it has unsaved changes and belongs at
    /// `path` (where Save writes), as when the session ended.
    pub fn mark_recovered(&mut self, id: DocId, path: Option<String>) {
        if let Some(d) = self.docs.iter_mut().find(|d| d.id == id) {
            d.path = path;
            d.dirty = true;
            if let Some(editor) = d.editor.as_mut() {
                editor.saved = None;
            }
            d.generation += 1;
            d.snapshot_generation = d.generation; // its bytes are already in the recovery store
            d.snapshotted = true;
        }
    }

    /// Show or hide a layer (optional content group) for viewing. Returns `true` if it changed;
    /// callers must drop cached rasters and text for the document.
    pub fn set_layer_visible(&mut self, id: DocId, layer: usize, visible: bool) -> bool {
        let Some(doc) = self.docs.iter_mut().find(|d| d.id == id) else { return false };
        let Some(l) = doc.info.layers.get_mut(layer) else { return false };
        if l.visible == visible {
            return false;
        }
        l.visible = visible;
        use_layer_choices(doc);
        true
    }

    /// Run a set-layer-visibility action (`SetOCGState`): apply `changes` in order, naming each
    /// layer by its optional content group; groups that aren't layers are skipped. With
    /// `preserve_rb`, a layer turned on turns off the other layers of its radio-button groups.
    /// Returns `true` if any layer changed; callers must drop cached rasters and text for the
    /// document, as for [`Self::set_layer_visible`].
    pub fn set_layer_state(&mut self, id: DocId, changes: &[(LayerOp, (u32, u16))], preserve_rb: bool) -> bool {
        let Some(doc) = self.docs.iter_mut().find(|d| d.id == id) else { return false };
        if !apply_layer_state(&mut doc.info.layers, &doc.info.layer_groups, changes, preserve_rb) {
            return false;
        }
        use_layer_choices(doc);
        true
    }

    /// Hide or show every comment on the page (Comments ▸ Hide all comments). Form
    /// fields and links still draw. Returns whether anything changed.
    pub fn set_hide_comments(&mut self, id: DocId, hide: bool) -> bool {
        let Some(doc) = self.docs.iter_mut().find(|d| d.id == id) else { return false };
        if doc.config.hide_comments == hide {
            return false;
        }
        doc.config.hide_comments = hide;
        doc.renderer = RenderPool::new(doc.display.clone(), render_threads(), doc.config.clone());
        doc.generation += 1;
        true
    }

    /// Show or hide the comments panel (View ▸ Comments): a view setting, so neither the file, the
    /// history nor what the pages draw changes. Returns whether anything changed.
    pub fn set_comments_panel(&mut self, id: DocId, show: bool) -> bool {
        let Some(doc) = self.docs.iter_mut().find(|d| d.id == id) else { return false };
        let changed = doc.comments_panel != show;
        doc.comments_panel = show;
        changed
    }

    /// Summarize Comments ("Comments only" layout): a new PDF listing every comment
    /// with its number, author, type, date, text and replies, grouped by page.
    pub fn summarize_comments(&self, id: DocId, sort: SummarySort) -> Result<Arc<Vec<u8>>, EditError> {
        let doc = self.get(id).ok_or(EditError::NoDocument)?;
        let text = comment_summary(&doc.name, &doc.info.annotations, sort);
        self.create_from_text(&format!("Summary of Comments on {}", doc.name), &text)
    }

    /// The certificates trusted for signing.
    pub fn trusted_certificates(&self) -> &[kition_pdf_sign::Certificate] {
        &self.trust.certs
    }

    /// Replace the trusted certificates and revalidate every open document's signatures.
    pub fn set_trusted_certificates(&mut self, certs: Vec<kition_pdf_sign::Certificate>) {
        self.trust = Arc::new(TrustStore { certs });
        for doc in &mut self.docs {
            doc.trust = self.trust.clone();
            if let Some(e) = doc.editor.as_ref() {
                doc.signatures = signatures_of(&e.cos, &doc.bytes, &doc.trust, &doc.sig_cache);
            }
        }
    }

    /// The signing time as a PDF date in local time with its offset (`D:…+02'00'`).
    pub fn signing_date(&self) -> String {
        let now = self.now().unwrap_or(0);
        let offset = self.local_offset(now);
        let local = kition_pdf_cos::pdf_date(now + offset);
        let stamp = local.trim_end_matches('Z');
        if offset == 0 {
            return format!("{stamp}Z");
        }
        let (sign, m) = if offset < 0 { ('-', -offset / 60) } else { ('+', offset / 60) };
        format!("{stamp}{sign}{:02}'{:02}'", m / 60, m % 60)
    }

    /// Sign the document's current state with `id` (Use a certificate ▸ Digitally sign). Returns
    /// the signed file; the caller saves it and then calls [`Session::mark_signed`]. An empty
    /// `opts.date` takes the session clock.
    pub fn sign(&self, doc: DocId, id: &kition_pdf_sign::DigitalId, mut opts: SignOptions) -> Result<Arc<Vec<u8>>, EditError> {
        // Encrypted documents are signed under their permissions (the signer checks them).
        let cos = self.editable_cos(doc)?;
        if opts.date.is_empty() {
            opts.date = self.signing_date();
        }
        Ok(Arc::new(kition_pdf_sign::sign(cos, id, &opts)?))
    }

    /// [`Session::sign`], embedding an RFC 3161 signature timestamp (PAdES B-T) produced by
    /// `tsa`. The transport lives with the caller; the engine never opens a socket.
    pub fn sign_with_timestamp(
        &self,
        doc: DocId,
        id: &kition_pdf_sign::DigitalId,
        mut opts: SignOptions,
        tsa: &dyn kition_pdf_sign::TimestampAuthority,
    ) -> Result<Arc<Vec<u8>>, EditError> {
        let cos = self.editable_cos(doc)?;
        if opts.date.is_empty() {
            opts.date = self.signing_date();
        }
        Ok(Arc::new(kition_pdf_sign::sign_with_timestamp(cos, id, &opts, tsa)?))
    }

    /// Append a standalone document timestamp (RFC 3161, `/ETSI.RFC3161`) covering the file's
    /// current state. An empty `date` takes the session clock; the transport is the caller's.
    pub fn timestamp_document(&self, doc: DocId, tsa: &dyn kition_pdf_sign::TimestampAuthority, date: String) -> Result<Arc<Vec<u8>>, EditError> {
        let cos = self.editable_cos(doc)?;
        let date = if date.is_empty() { self.signing_date() } else { date };
        Ok(Arc::new(kition_pdf_sign::timestamp_document(cos, tsa, &date)?))
    }

    /// Embed revocation evidence into the catalog's `/DSS` with `/VRI` entries per signature
    /// (PAdES B-LT): an incremental update that never rewrites signed bytes.
    pub fn embed_ltv(&self, doc: DocId, evidence: &kition_pdf_sign::dss::Evidence) -> Result<Arc<Vec<u8>>, EditError> {
        Ok(Arc::new(kition_pdf_sign::dss::embed(self.editable_cos(doc)?, evidence)?))
    }

    /// Record that the signed file `bytes` was saved (to `path`): like [`Session::mark_saved`],
    /// and the edit history before signing is dropped (signing can't be undone).
    pub fn mark_signed(&mut self, id: DocId, bytes: Arc<Vec<u8>>, path: Option<String>) -> Result<(), EditError> {
        self.mark_saved(id, bytes, path)?;
        let doc = self.doc_mut(id)?;
        if let Some(e) = doc.editor.as_mut() {
            e.undo.clear();
            e.redo.clear();
            // Every collaborator needs the signed bytes exactly: a rebase onto them.
            let password = e.keys.reopen.clone().or_else(|| e.keys.render.clone());
            doc.link.signed(&e.cos, password.as_deref());
            doc.link.cleared();
            doc.link.at_file();
        }
        Ok(())
    }

    pub fn close(&mut self, id: DocId) {
        self.docs.retain(|d| d.id != id);
    }

    pub fn get(&self, id: DocId) -> Option<&Document> {
        self.docs.iter().find(|d| d.id == id)
    }

    pub fn docs(&self) -> &[Document] {
        &self.docs
    }
}

/// A picture for a watermark or background (Source ▸ File): an image, or `page`
/// (0-based) of a PDF.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkFile {
    pub name: String,
    pub bytes: Arc<Vec<u8>>,
    pub page: usize,
}

/// Embed an image that is placed on a page, turned the way its EXIF Orientation says.
fn embed_image(
    doc: &mut kition_pdf_cos::Document,
    name: &str,
    bytes: &[u8],
) -> Result<(kition_pdf_cos::ObjRef, (f64, f64)), kition_pdf_create::CreateError> {
    kition_pdf_create::image_xobject(doc, name, &upright_image::upright(bytes))
}

/// Bring a mark's picture into `doc`: a PDF page as a form XObject, or an image.
fn mark_source(doc: &mut kition_pdf_cos::Document, f: &MarkFile) -> Result<kition_pdf_edit::MarkSource, EditError> {
    if let Some(src) = f.source() {
        let src = src.map_err(|e| EditError::Source(format!("{}: {e}", f.name)))?;
        // What is lost of it in part is told by [`MarkFile::lost`].
        f.lost_of(&src).map_err(EditError::Source)?;
        let (xobject, size) = kition_pdf_organize::page_as_form(doc, &src, f.page)?;
        Ok(kition_pdf_edit::MarkSource { xobject, size, image: false })
    } else {
        let (xobject, size) = embed_image(doc, &f.name, &f.bytes)?;
        Ok(kition_pdf_edit::MarkSource { xobject, size, image: true })
    }
}

/// What Optimize PDF did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OptimizeReport {
    pub optimize: optimize::Report,
    /// Identical objects merged.
    pub merged: usize,
    /// Remove Hidden Information categories discarded, with counts.
    pub discarded: Vec<(Hidden, usize)>,
}

/// Order of Summarize Comments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SummarySort {
    #[default]
    Page,
    Author,
    Date,
    Type,
}

impl SummarySort {
    pub const ALL: [SummarySort; 4] = [SummarySort::Page, SummarySort::Author, SummarySort::Date, SummarySort::Type];
    pub fn name(self) -> &'static str {
        match self {
            SummarySort::Page => "Page",
            SummarySort::Author => "Author",
            SummarySort::Date => "Date",
            SummarySort::Type => "Type",
        }
    }
    pub fn parse(s: &str) -> Option<SummarySort> {
        Self::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(s))
    }
}

/// The name of a comment type, as comment lists show it.
pub fn comment_type_name(subtype: &str) -> &str {
    match subtype {
        "Text" => "Sticky Note",
        "FreeText" => "Text Box",
        "Highlight" => "Highlight",
        "Underline" => "Underline",
        "StrikeOut" => "Strikethrough",
        "Squiggly" => "Squiggly",
        "Square" => "Rectangle",
        "Circle" => "Oval",
        "Line" => "Line",
        "Ink" => "Pencil",
        "Polygon" => "Polygon",
        "PolyLine" => "Polygonal Line",
        "Stamp" => "Stamp",
        "Caret" => "Inserted Text",
        "FileAttachment" => "File Attachment",
        "Sound" => "Sound",
        "Redact" => "Redaction",
        other => other,
    }
}

/// [`comment_type_name`], telling callouts, clouds and typewriter text apart by `/IT`.
pub fn comment_kind(a: &kition_pdf_render::Annotation) -> &str {
    match a.intent.as_deref() {
        Some("FreeTextCallout") => "Callout",
        Some("PolygonCloud") => "Cloud",
        Some("FreeTextTypeWriter") => "Typewriter",
        _ => comment_type_name(&a.subtype),
    }
}

/// The text of a comment summary: one block per comment (replies indented under it), with a
/// "Page N" heading when sorted by page. Checkmarks and status replies are left out, as are
/// pop-ups; the number is the comment's position on its page.
pub fn comment_summary(name: &str, all: &[kition_pdf_render::Annotation], sort: SummarySort) -> String {
    use std::fmt::Write;
    let top: Vec<&kition_pdf_render::Annotation> = all.iter().filter(|a| a.in_reply_to.is_none() && a.state.is_none()).collect();
    // Write a comment's replies, indenting each level. A reply to a reply keeps its `/IRT` on the
    // direct parent, so following one level would leave the deeper replies out of the summary.
    fn write_replies(out: &mut String, all: &[kition_pdf_render::Annotation], parent: &str, depth: usize) {
        use std::fmt::Write;
        if depth > 64 {
            return;
        }
        for r in all.iter().filter(|r| r.state.is_none() && r.in_reply_to.as_deref() == Some(parent)) {
            let indent = "    ".repeat(depth + 1);
            let _ =
                writeln!(out, "{indent}Author: {}  Subject: Reply  Date: {}", r.author.as_deref().unwrap_or(""), r.modified.as_deref().unwrap_or(""));
            for line in r.contents.as_deref().unwrap_or("").lines() {
                let _ = writeln!(out, "{indent}{line}");
            }
            if let Some(nm) = r.name.as_deref() {
                write_replies(out, all, nm, depth + 1);
            }
        }
    }
    let mut numbered: Vec<(usize, &kition_pdf_render::Annotation)> = Vec::new();
    let mut last = usize::MAX;
    let mut n = 0;
    for a in &top {
        if a.page != last {
            last = a.page;
            n = 0;
        }
        n += 1;
        numbered.push((n, a));
    }
    match sort {
        SummarySort::Page => {}
        SummarySort::Author => numbered.sort_by(|x, y| x.1.author.cmp(&y.1.author)),
        SummarySort::Date => numbered.sort_by(|x, y| x.1.modified.cmp(&y.1.modified)),
        SummarySort::Type => numbered.sort_by(|x, y| comment_kind(x.1).cmp(comment_kind(y.1))),
    }
    let mut out = format!("Summary of Comments on {name}\n\n");
    if numbered.is_empty() {
        out.push_str("This document has no comments.\n");
        return out;
    }
    let mut heading = usize::MAX;
    for (n, a) in numbered {
        if sort == SummarySort::Page && a.page != heading {
            heading = a.page;
            let _ = writeln!(out, "Page: {}", a.page + 1);
        }
        let _ = write!(out, "Number: {n}  Author: {}  Subject: {}", a.author.as_deref().unwrap_or(""), comment_kind(a));
        if sort != SummarySort::Page {
            let _ = write!(out, "  Page: {}", a.page + 1);
        }
        let _ = writeln!(out, "  Date: {}", a.modified.as_deref().unwrap_or(""));
        if let Some(c) = a.contents.as_deref().filter(|c| !c.is_empty()) {
            let _ = writeln!(out, "{c}");
        }
        if let Some(nm) = a.name.as_deref() {
            write_replies(&mut out, all, nm, 0);
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests;

/// Page filters of Rotate Pages and of page selection: even/odd page numbers and
/// orientation (as displayed).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PageParity {
    #[default]
    Both,
    Even,
    Odd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PageOrientation {
    #[default]
    Both,
    Landscape,
    Portrait,
}

/// The pages of `pages` (0-based) that pass the filters.
pub fn filter_pages(info: &kition_pdf_render::DocInfo, pages: &[usize], parity: PageParity, orientation: PageOrientation) -> Vec<usize> {
    pages
        .iter()
        .copied()
        .filter(|p| match parity {
            PageParity::Both => true,
            // Page numbers are 1-based: index 1 is page 2, an even page.
            PageParity::Even => p % 2 == 1,
            PageParity::Odd => p % 2 == 0,
        })
        .filter(|p| {
            let Some(pg) = info.pages.get(*p) else { return false };
            match orientation {
                PageOrientation::Both => true,
                PageOrientation::Landscape => pg.width > pg.height,
                PageOrientation::Portrait => pg.width <= pg.height,
            }
        })
        .collect()
}

#[cfg(test)]
mod save_preflight_tests;
