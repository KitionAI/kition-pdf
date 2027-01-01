//! # kition-pdf-kit
//!
//! The PDF engine for Kition's in-page editor, on the Kition SDK. [`PdfDocument`] implements
//! [`KitDocument`] for a PDF opened in a Kition PDF session: its pages, rendered by Kition PDF's own
//! renderer, and its edits, through Kition PDF's automation tools (pages, text, comments, forms,
//! bookmarks, links, redaction, measuring, metadata, and more), the same table Kition PDF's MCP
//! server offers agents. Tools that open or write other files are left out; the document is
//! filled in.
//!
//! Document pixels are points, with the pages stacked top to bottom on one canvas, centred, on a
//! light neutral pasteboard.
#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod agent;
mod batch;
mod check;
mod collab;
mod describe;
#[cfg(feature = "cache-diagnostics")]
mod diagnostics;
mod export;
mod files;
pub mod hosting;
mod layout;
pub mod lent;
mod lent_fonts;
mod package_fonts;
mod page_cache;
mod part;
pub mod premises;
mod preview;
mod rendering;
mod tile_cache;
mod view;

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

use kition_kit::{KitCommand, KitDocument, MAX_RENDER_SIDE};
use kition_pdf_automation::{Automation, Content, ToolDef};
use kition_pdf_engine::{DocId, Document, SavePoint};
use kition_pdf_render::{PageRenderer, RenderConfig, RenderRequest, RenderedPage, RequestKind, Tile};
use serde_json::{Map, Value, json};

pub use agent::{EDITOR_ONLY, serve_agents_only};
pub use files::SANDBOXED;
pub use kition_pdf_fonts::fonts_from_package;
use page_cache::{PageCache, PageImage};
use tile_cache::TileCache;

/// Canvas around the pages, in points.
pub const MARGIN: f64 = 40.0;
/// Space between two pages, in points.
pub const GAP: f64 = 24.0;
const PASTEBOARD: [u8; 4] = [238, 238, 242, 255];
/// The editor state `inspect()` reports: none (`editor_state` is `null`). kition-headless takes it
/// as its volatile keys, and `kit.json` declares the same list as `engine.editorState`.
pub const EDITOR_STATE: &[&str] = &[];

/// Automation tools a document in the page cannot use: they open, list, close, save, combine, or
/// split files, which the host does; reach the system's printers, keychains, or trust store; or run any registry command,
/// which would be a way around the rest of this list.
const LEFT_OUT: &[&str] = &[
    "doc_open",
    "doc_list",
    "doc_close",
    "doc_save",
    "doc_combine",
    "doc_create_multiple",
    "doc_split",
    "page_insert_file",
    "page_extract",
    "doc_open_revision",
    "doc_print",
    "printers",
    "printer_options",
    "sign_trust",
    "sign_keychain_ids",
    "sign_windows_ids",
    "command_list",
    "command_run",
    "command_batch",
    // The kit's own `file.render` draws the document or a target ([`preview`]).
    "file.render",
];

/// The automation tools a document in the page uses, built once.
static TOOLS: LazyLock<Vec<ToolDef>> = LazyLock::new(|| kition_pdf_automation::tools().into_iter().filter(usable).collect());

/// The menu a tool goes in, by its command id's namespace (`edit_undo` and `edit_redo`: `edit`).
const MENUS: &[(&str, &str)] = &[
    ("edit", "Edit"),
    ("file", "Document"),
    ("page", "Pages"),
    ("text", "Text"),
    ("content", "Edit PDF"),
    ("image", "Edit PDF"),
    ("comment", "Comment"),
    ("form", "Forms"),
    ("bookmark", "Bookmarks"),
    ("link", "Links"),
    ("redaction", "Redact"),
    ("measure", "Measure"),
    ("signature", "Protect"),
    ("accessibility", "Accessibility"),
    ("object", "Edit PDF"),
    ("fillSign", "Forms"),
    ("pdfa", "Tools"),
    ("action", "Tools"),
    ("ocr", "Tools"),
];

/// The panel a document asks to open with, as `inspect()` names it.
fn navigation_name(navigation: kition_pdf_engine::Navigation) -> &'static str {
    match navigation {
        kition_pdf_engine::Navigation::PageOnly => "page",
        kition_pdf_engine::Navigation::Bookmarks => "bookmarks",
        kition_pdf_engine::Navigation::Pages => "pages",
        kition_pdf_engine::Navigation::Attachments => "attachments",
        kition_pdf_engine::Navigation::Layers => "layers",
    }
}

/// The menu of a tool ([`MENUS`]); `edit.batch` is in none, nor is text recognition where its
/// models are not (a web build never has them), so nobody is offered what always fails.
fn menu_of(tool: &str) -> Option<&'static str> {
    // `edit.batch` is how the editor (and an agent) makes several edits one step, not a command
    // a person runs from a menu.
    if tool == "edit.batch" {
        return None;
    }
    let namespace = tool.split(['.', '_']).next()?;
    if namespace == "ocr" && !kition_pdf_engine::ocr::available() {
        return None;
    }
    MENUS.iter().find(|(prefix, _)| *prefix == namespace).map(|(_, menu)| *menu)
}

/// `doc` is not a published parameter: refuses it like any unknown key rather than replace it, so
/// a caller that meant another document is told instead of editing this one.
fn refuse_doc(command: &str, params: Option<&Map<String, Value>>, schema: &Value) -> Result<(), String> {
    if !params.is_some_and(|params| params.contains_key("doc")) {
        return Ok(());
    }
    let known: Vec<&str> = schema.as_object().map(|names| names.keys().map(String::as_str).collect()).unwrap_or_default();
    Err(format!(
        "{command}: unknown argument \"doc\": a command runs on the document it is called on, not one a parameter names; leave `doc` out (expected: {})",
        known.join(", ")
    ))
}

/// A command id for a tool: the frame's own `edit.undo` and `edit.redo`, the tool name otherwise.
fn command_id(tool: &str) -> &str {
    match tool {
        "edit_undo" => "edit.undo",
        "edit_redo" => "edit.redo",
        other => other,
    }
}

fn tool_name(command: &str) -> &str {
    match command {
        "edit.undo" => "edit_undo",
        "edit.redo" => "edit_redo",
        other => other,
    }
}

/// Marks what a command's parameters address ([`premises`]): a comment thread's `id` is its
/// target, an `Annotation`'s tool id; a page number (`page`, `pages`, `toPage`, a move's `to`, an
/// insertion's `at`) and an item's `index` are places, which [`KitDocument::under`] answers with
/// the objects there now.
fn mark_addresses(command: &mut KitCommand) {
    const PAGE: &[&str] = &["page"];
    const PAGES: &[&str] = &["pages"];
    const PAGE_AND_PAGES: &[&str] = &["page", "pages"];
    const PAGE_INDEX: &[&str] = &["page", "index"];
    const LINK: &[&str] = &["page", "index", "toPage"];
    const LINK_ADD: &[&str] = &["page", "toPage"];
    const MOVE: &[&str] = &["pages", "to"];
    const INSERT: &[&str] = &["at"];
    let id = command.id.as_str();
    if !command.mutates {
        return;
    }
    // A comment's own writes; `comment.add` makes one and `comment.hide` is a view setting.
    if id.starts_with("comment.") && !matches!(id, "comment.add" | "comment.hide") {
        command.targets = Some("id");
        command.object_types = &[("id", &["Annotation"])];
        return;
    }
    let has = |key: &str| command.schema.as_ref().and_then(|schema| schema.get(key)).is_some();
    command.places = match id {
        "page.move" => MOVE,
        "page.insertBlank" => INSERT,
        "link.edit" | "link.delete" => LINK,
        "link.add" => LINK_ADD,
        "content.set" | "content.delete" => PAGE_INDEX,
        _ if has("page") && has("pages") => PAGE_AND_PAGES,
        _ if has("page") => PAGE,
        _ if has("pages") => PAGES,
        _ => &[],
    };
}

/// Parameters that name files on the system. A tool that needs one is left out; elsewhere they are
/// dropped from the schema and refused.
const FILE_PARAMS: &[&str] = &["path", "paths", "out", "output", "file", "files", "folder", "dir", "certificate", "key"];

/// Parameters of single tools that name files although their names do not say so (elsewhere the
/// same name is no file): dropped from the tool's schema and refused like [`FILE_PARAMS`] (KHP
/// A28). `content.set`'s `image` is the file of a replacement picture; in `image.edit` and
/// `image_export` an `image` is a number.
const FILE_ARGS: &[(&str, &str)] = &[("content.set", "image")];

/// Parameters named like files that are none: a bookmark's `path` is its place in the outline
/// (from 1 at each level), so the bookmark tools are the document's own.
const NOT_FILES: &[(&str, &str)] =
    &[("bookmark.rename", "path"), ("bookmark.delete", "path"), ("bookmark.move", "path"), ("bookmark.setPage", "path")];

/// Whether `key` of `tool`'s arguments names a file ([`FILE_PARAMS`] but [`NOT_FILES`], [`FILE_ARGS`])
/// that the host does not lend ([`files::FILES`]).
fn names_a_file(tool: &str, key: &str) -> bool {
    ((FILE_PARAMS.contains(&key) && !NOT_FILES.contains(&(tool, key))) || FILE_ARGS.contains(&(tool, key))) && !files::lends(tool, key)
}

/// A tool's parameter schema as the kit offers it: [`parameter_schema`] without the tool's
/// [`FILE_ARGS`].
fn tool_schema(tool: &ToolDef) -> Value {
    let mut schema = parameter_schema(tool.name, &tool.input_schema);
    if let Some(properties) = schema.as_object_mut() {
        properties.retain(|key, _| !FILE_ARGS.contains(&(tool.name, key.as_str())));
    }
    schema
}

/// Whether a tool works on the document alone: no other documents, and no file it must name.
fn usable(tool: &ToolDef) -> bool {
    if LEFT_OUT.contains(&tool.name) {
        return false;
    }
    // A tool with an `out` writes its result to a file or opens it as another document.
    if tool.input_schema.get("properties").and_then(|properties| properties.get("out")).is_some() {
        return false;
    }
    let required = tool.input_schema.get("required").and_then(Value::as_array);
    !required
        .is_some_and(|list| list.iter().filter_map(Value::as_str).any(|key| FILE_PARAMS.contains(&key) && !NOT_FILES.contains(&(tool.name, key))))
}

/// A tool's JSON Schema (draft 2020-12 subset) as the standard's parameter schema, without the
/// `doc` argument, which the document fills in, and the arguments that name files.
fn parameter_schema(tool: &str, input: &Value) -> Value {
    let required: Vec<&str> =
        input.get("required").and_then(Value::as_array).map(|list| list.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let mut out = Map::new();
    if let Some(properties) = input.get("properties").and_then(Value::as_object) {
        for (key, node) in properties {
            if key == "doc"
                || (FILE_PARAMS.contains(&key.as_str()) && !NOT_FILES.contains(&(tool, key.as_str())) && !files::lends(tool, key))
                || files::OTHER_DOCUMENT.contains(&(tool, key.as_str()))
            {
                continue;
            }
            let mut converted = value_node(node);
            // The file stands for the other open document the tool may take instead.
            if (required.contains(&key.as_str()) || files::lends(tool, key))
                && let Some(object) = converted.as_object_mut()
            {
                object.insert("required".into(), Value::Bool(true));
            }
            out.insert(key.clone(), converted);
        }
    }
    Value::Object(out)
}

/// One JSON Schema node in the standard's value schema form: its type (or `json` when it has
/// none the standard knows), description, enum, items, properties and the unit of a number; other
/// keywords (bounds, formats) go into the description.
fn value_node(node: &Value) -> Value {
    let Some(object) = node.as_object() else { return json!({ "type": "json" }) };
    let branches = object.get("oneOf").or_else(|| object.get("anyOf")).and_then(Value::as_array);
    if let Some(branches) = branches.filter(|list| list.len() >= 2) {
        let mut out = json!({ "oneOf": branches.iter().map(value_node).collect::<Vec<_>>() });
        if let Some(description) = object.get("description") {
            out["description"] = description.clone();
        }
        return out;
    }
    let kind = match object.get("type") {
        Some(Value::String(kind)) if matches!(kind.as_str(), "string" | "number" | "integer" | "boolean" | "null" | "array" | "object") => {
            kind.clone()
        }
        _ => "json".into(),
    };
    let mut out = Map::new();
    out.insert("type".into(), Value::String(kind.clone()));
    let mut notes: Vec<String> = Vec::new();
    for (key, value) in object {
        match key.as_str() {
            // `x-khp-type`: the shared type the value is (`kdm.CommentMentions`, `office.Sides`).
            "description" | "title" | "default" | "examples" | "const" | "x-khp-type" => {
                out.insert(key.clone(), value.clone());
            }
            "enum" if value.as_array().is_some_and(|list| !list.is_empty() && list.iter().all(|choice| enum_fits(&kind, choice))) => {
                out.insert(key.clone(), value.clone());
            }
            "items" if kind == "array" => {
                out.insert(key.clone(), value_node(value));
            }
            // The unit a number (or a list of numbers, such as a point) is in, as the tool declares it.
            "unit" if value.is_string() && (matches!(kind.as_str(), "number" | "integer") || kind == "array" && numeric_items(object)) => {
                out.insert(key.clone(), value.clone());
            }
            "properties" if kind == "object" => {
                let inner = parameter_schema("", node);
                out.insert(key.clone(), inner);
            }
            "minimum" | "maximum" | "minItems" | "maxItems" | "maxLength" | "minLength" | "pattern" | "format" => {
                notes.push(format!("{key} {value}"))
            }
            _ => {}
        }
    }
    if kind == "object" {
        let additional = object.get("additionalProperties").and_then(Value::as_bool).unwrap_or(true);
        out.insert("additionalProperties".into(), Value::Bool(additional));
    }
    if !notes.is_empty() {
        let description = out.get("description").and_then(Value::as_str).map_or_else(String::new, |text| format!("{text} "));
        out.insert("description".into(), Value::String(format!("{description}({})", notes.join(", "))));
    }
    Value::Object(out)
}

/// Whether an array node's items are numbers (a point, a list of lengths), which may carry a unit.
fn numeric_items(object: &Map<String, Value>) -> bool {
    object.get("items").and_then(|items| items.get("type")).and_then(Value::as_str).is_some_and(|kind| matches!(kind, "number" | "integer"))
}

fn enum_fits(kind: &str, choice: &Value) -> bool {
    match kind {
        "string" => choice.is_string(),
        "number" => choice.is_number(),
        "integer" => choice.is_i64() || choice.is_u64(),
        "boolean" => choice.is_boolean(),
        _ => false,
    }
}

/// Where a page lies on the canvas, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PageArea {
    x: f64,
    y: f64,
    /// The page's size as the view shows it: turned a quarter (or three), its width and height swap.
    w: f64,
    h: f64,
    /// The view's quarter turns clockwise ([`view`]), 0 to 3.
    turns: u8,
}

impl PageArea {
    /// The page's own size in points, as the file turns it (before the view's turn).
    fn page_size(&self) -> (f64, f64) {
        if self.turns % 2 == 1 { (self.h, self.w) } else { (self.w, self.h) }
    }
}

/// A renderer for one version of the displayed file.
struct Renderer {
    display: Arc<Vec<u8>>,
    pages: PageRenderer,
    /// 1:1 page images (premultiplied RGBA, width, height).
    full: PageCache,
    /// The page stamps of `display` ([`PdfDocument::stamps`]) and the fonts added when it was
    /// made ([`font_generation`]): the next display keeps the 1:1 images of the pages whose
    /// stamps it shares, while no font came since.
    stamps: Arc<[u64]>,
    fonts: usize,
}

/// One PDF open in a Kition PDF session.
pub struct PdfDocument {
    auto: Automation,
    id: DocId,
    renderer: RefCell<Option<Renderer>>,
    /// The bytes the last save produced, which [`KitDocument::mark_saved`] rebases on.
    saved: RefCell<Option<Arc<Vec<u8>>>>,
    /// The same write carried across a reread. Its revision belongs to the earlier view.
    given_before: RefCell<Option<Arc<Vec<u8>>>>,
    /// Only the prepared revision may become clean when the host acknowledges its write.
    saved_revision: Cell<Option<u64>>,
    /// What the document was when the last save gave its bytes: what the file holds once the host says that they reached
    /// it, however the document changed since.
    saved_point: RefCell<Option<SavePoint>>,
    /// The last unanswered write differs from the file as it is known now.
    unanswered: Cell<bool>,
    /// The same of a save before the last one, which another followed or whose file was read again: the file may hold it,
    /// whatever becomes of the later ones, until a save is marked (the SDK's `SavedState` has the same rule).
    superseded: Cell<bool>,
    /// An unanswered earlier write of the file itself. It matters if another file takes its place.
    repeated: Cell<bool>,
    /// The canvas around the pages (an editor's canvas color).
    pasteboard: [u8; 4],
    /// The object model's scratch KDM state (`modelDescribe`, `modelBatch`), caught up with the
    /// engine's on every call.
    exchange: kition_kit::session::model::Exchange,
    /// What lets a repaint keep the pixels of pages an edit did not touch.
    paints: Paints,
    /// The view's quarter turns clockwise (`view.rotate`): how the pages are shown, not the file.
    view_turns: u8,
    /// The view's page layout (`view.setLayout`): how the pages are laid out, not the file.
    layout: layout::Layout,
    /// The person's last undo or redo: the editor names it and shows the page it changed.
    last_step: RefCell<Option<HistoryStep>>,
    /// The page text [`KitDocument::inspect`] answers (`text`) and what it was read from
    /// ([`InspectedText`]): read again only when the file changes, and then only the pages whose
    /// stamps changed.
    inspected_text: RefCell<Option<InspectedText>>,
    /// The pictures `file.export` made of several pages ([`export`]), until the host takes them.
    outputs: kition_kit::outputs::Outputs,
    /// What the document needs of the kit's own fonts ([`package_fonts`]).
    package_fonts: package_fonts::State,
}

/// The page text `inspect` last answered ([`PdfDocument::inspect_text`]).
struct InspectedText {
    /// The working file it was read from.
    bytes: std::sync::Weak<Vec<u8>>,
    /// What `inspect` answers as `text`.
    value: Value,
    /// Each page read, by its stamp ([`PdfDocument::stamps`]): a page whose stamp is unchanged
    /// after an edit has the same words and is not read again.
    pages: std::collections::HashMap<u64, String>,
}

/// At most this many characters of page text in `inspect` (`text`): enough for a notice, a letter
/// or the first pages of a report, small enough for every inspect. `text.extract` reads the rest.
pub const INSPECT_TEXT_LIMIT: usize = 12_000;
/// At most this many pages are read for `inspect`'s `text`, so a long file of scans (pages without
/// words) is not read to its end on every change.
pub const INSPECT_TEXT_PAGES: usize = 12;

/// An undo or redo of the person's history ([`PdfDocument::inspect`]'s `lastStep`).
#[derive(Clone, Debug, PartialEq)]
struct HistoryStep {
    /// Counts the steps, so the editor tells one from the next.
    serial: u64,
    undo: bool,
    /// The step's name (the engine's undo label).
    label: Option<String>,
    /// The page (0-based) whose content it changed, when it changed one page only.
    pages: Vec<usize>,
}

/// The one page whose stamp differs between `before` and `after` (the pages after the step), or
/// none: a step that added, removed or reordered pages, or changed several (a new stamp epoch
/// changes them all), shows in the thumbnails and points at no page.
fn changed_pages(before: &[u64], after: &[u64]) -> Vec<usize> {
    if before.len() != after.len() {
        return Vec::new();
    }
    let changed: Vec<usize> = (0..after.len()).filter(|&page| before.get(page) != after.get(page)).collect();
    if changed.len() == 1 { changed } else { Vec::new() }
}

/// A display's bytes and the stamps of its pages.
type DisplayStamps = (Arc<Vec<u8>>, Arc<[u64]>);

/// Page stamps and the zoomed tiles kept by them ([`tile_cache`]).
#[derive(Default)]
struct Paints {
    tiles: RefCell<TileCache>,
    /// The stamps of the display they were computed for.
    stamps: RefCell<Option<DisplayStamps>>,
    /// The source the engine's stamps were last comparable within, and the epoch mixed into
    /// stamps of that source: a new source (a save rebases the document) starts a new epoch, so no
    /// stamp of it matches one from before.
    source: RefCell<Option<(kition_pdf_cos::SourceIdentity, u64)>>,
    epochs: Cell<u64>,
}

impl Paints {
    fn next_epoch(&self) -> u64 {
        let epoch = self.epochs.get().wrapping_add(1);
        self.epochs.set(epoch);
        epoch
    }

    /// No stamp from now on matches one from before: every page is drawn again.
    fn forget_stamps(&mut self) {
        *self.stamps.get_mut() = None;
        *self.source.get_mut() = None;
    }
}

/// Bumped each time a font is added ([`add_font`]) or lent: it can change how pages draw.
static FONT_GENERATION: AtomicUsize = AtomicUsize::new(0);

fn fonts_changed() {
    FONT_GENERATION.fetch_add(1, Ordering::Relaxed);
}

fn font_generation() -> usize {
    FONT_GENERATION.load(Ordering::Relaxed)
}

fn mix(epoch: u64, value: u64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    (epoch, value).hash(&mut hasher);
    hasher.finish()
}

impl PdfDocument {
    fn open_bytes(name: &str, bytes: Vec<u8>) -> Result<Self, String> {
        Self::open_file(name, Arc::new(bytes), None).map_err(|error| error.to_string())
    }

    /// Opens a file with the password that opens it or lifts its restrictions. A file anybody opens is opened also with
    /// a password that is neither, under its restrictions.
    fn open_file(name: &str, bytes: Arc<Vec<u8>>, password: Option<&str>) -> Result<Self, kition_pdf_render::OpenError> {
        use kition_pdf_render::OpenError::{NeedsPassword, WrongPassword};
        let mut auto = Automation::new();
        let session = auto.session_mut();
        let id = match session.open(name.to_owned(), None, bytes.clone(), password) {
            Err(WrongPassword) => session.open(name.to_owned(), None, bytes, None).map_err(|error| match error {
                NeedsPassword => WrongPassword,
                other => other,
            }),
            opened => opened,
        }?;
        Ok(Self::of(auto, id))
    }

    /// The document `id`, opened in `auto` just now.
    fn of(auto: Automation, id: DocId) -> Self {
        Self {
            auto,
            id,
            renderer: RefCell::new(None),
            saved: RefCell::new(None),
            given_before: RefCell::new(None),
            saved_revision: Cell::new(None),
            saved_point: RefCell::new(None),
            unanswered: Cell::new(false),
            superseded: Cell::new(false),
            repeated: Cell::new(false),
            pasteboard: PASTEBOARD,
            exchange: Default::default(),
            paints: Default::default(),
            last_step: RefCell::new(None),
            inspected_text: RefCell::new(None),
            outputs: Default::default(),
            package_fonts: Default::default(),
            view_turns: 0,
            layout: Default::default(),
        }
    }

    /// What the last save gave was answered for, or is of no use any more.
    fn forget_preparation(&self) {
        self.saved.borrow_mut().take();
        self.given_before.take();
        self.saved_revision.set(None);
        self.saved_point.borrow_mut().take();
        self.unanswered.set(false);
    }

    /// As in SavedState::took_in, keep the last write answerable even across several rereads.
    /// Only the complete file is safe to write again. An incremental update shares its prefix.
    fn took_in(&self, file: &[u8], another: bool) {
        if another && self.repeated.take() {
            self.superseded.set(true);
        }
        if let Some(given) = self.saved.take() {
            self.given_before.replace(Some(given));
        }
        self.saved_revision.set(None);
        self.unanswered.set(self.given_before.borrow().as_ref().is_some_and(|given| given.as_slice() != file));
    }

    /// Takes the time from `clock` (seconds since the Unix epoch) instead of the system clock:
    /// the session's fixed-clock seam ([`kition_pdf_engine::Session::with_clock`]), for tests.
    pub fn with_clock(mut self, clock: fn() -> i64) -> Self {
        self.auto = std::mem::take(&mut self.auto).with_clock(clock);
        self
    }

    fn doc(&self) -> Option<&Document> {
        self.auto.session().get(self.id)
    }

    /// Counts the changes of the file, not that its pages were drawn again.
    fn edits(&self) -> u64 {
        self.doc().map_or(0, Document::edit_generation)
    }

    /// Where each page lies on the canvas, as the view shows it: in the view's page layout
    /// ([`layout`]; one page a row, top to bottom, centred on the widest, unless set otherwise),
    /// each page turned by [`view`]'s quarter turns.
    fn areas(&self) -> Vec<PageArea> {
        let Some(doc) = self.doc() else { return Vec::new() };
        let turns = self.view_turns() % 4;
        let sizes: Vec<(f64, f64)> = doc
            .info
            .pages
            .iter()
            .map(|page| {
                let (w, h) = (f64::from(page.width), f64::from(page.height));
                if turns % 2 == 1 { (h, w) } else { (w, h) }
            })
            .collect();
        layout::arrange(self.layout, &sizes, turns)
    }

    /// The renderer for the file as it is displayed now.
    fn with_renderer<T>(&self, f: impl FnOnce(&mut Renderer) -> T) -> Option<T> {
        let doc = self.doc()?;
        let mut slot = self.renderer.borrow_mut();
        if slot.as_ref().is_none_or(|renderer| !Arc::ptr_eq(&renderer.display, &doc.display)) {
            #[cfg(feature = "cache-diagnostics")]
            let invalidated = slot.is_some();
            // The SDK places full-page pixels at exact 1:1 document coordinates. A silently
            // reduced raster would shift and truncate content; reject it and retain tiled access.
            let config = RenderConfig { password: doc.password.as_deref().map(Arc::from), reject_oversize: true, ..Default::default() };
            // An edit invalidates only the pages it changed: the 1:1 images of the pages whose
            // stamps stayed (same content, same place) go on to the new display.
            let stamps = self.stamps();
            let fonts = font_generation();
            let full = match slot.take() {
                Some(old) if old.fonts == fonts => {
                    let mut full = old.full;
                    full.retain(|index| old.stamps.get(index).is_some_and(|stamp| stamps.get(index) == Some(stamp)));
                    full
                }
                _ => PageCache::default(),
            };
            *slot = Some(Renderer { display: doc.display.clone(), pages: PageRenderer::new(doc.display.clone(), config), full, stamps, fonts });
            #[cfg(feature = "cache-diagnostics")]
            diagnostics::renderer_created(doc.edit_generation(), invalidated);
        }
        slot.as_mut().map(f)
    }

    /// One stamp per page of the file as displayed now ([`kition_pdf_engine::stamps`]): equal
    /// stamps draw the same pixels. Without the engine's stamps (a document that cannot be edited,
    /// or a graph too large to walk) every display gets stamps of its own.
    fn stamps(&self) -> Arc<[u64]> {
        let Some(doc) = self.doc() else { return Arc::from(Vec::new()) };
        if let Some((display, stamps)) = self.paints.stamps.borrow().as_ref()
            && Arc::ptr_eq(display, &doc.display)
        {
            return stamps.clone();
        }
        let stamps: Arc<[u64]> = match doc.page_stamps() {
            Some(found) => {
                let mut source = self.paints.source.borrow_mut();
                let epoch = match source.as_ref() {
                    Some((known, epoch)) if *known == found.source => *epoch,
                    _ => {
                        let epoch = self.paints.next_epoch();
                        *source = Some((found.source, epoch));
                        epoch
                    }
                };
                found.pages.iter().map(|page| mix(epoch, *page)).collect()
            }
            None => {
                let epoch = self.paints.next_epoch();
                (0..doc.info.pages.len() as u64).map(|page| mix(epoch, page.wrapping_add(1 << 63))).collect()
            }
        };
        *self.paints.stamps.borrow_mut() = Some((doc.display.clone(), stamps.clone()));
        stamps
    }

    /// The person's history (`{"undo", "redo", "last"}` JSON): the names of the steps an undo and a
    /// redo would take (null: none), and the last undo or redo (`{"serial", "undo", "label",
    /// "pages"}`, the pages 0-based; null before the first).
    pub fn history(&self) -> String {
        let doc = self.doc();
        let last = self
            .last_step
            .borrow()
            .as_ref()
            .map(|step| json!({ "serial": step.serial, "undo": step.undo, "label": step.label, "pages": step.pages }));
        json!({ "undo": doc.and_then(Document::can_undo), "redo": doc.and_then(Document::can_redo), "last": last }).to_string()
    }

    /// The page stamps for the editor, as JSON: `{"revision", "stamps"}`, each stamp 16 hex digits
    /// in page order. A thumbnail drawn while the revision stayed the same belongs to its stamp.
    pub fn page_stamps(&self) -> String {
        let stamps: Vec<String> = self.stamps().iter().map(|stamp| format!("{stamp:016x}")).collect();
        json!({ "revision": self.revision(), "stamps": stamps }).to_string()
    }

    fn tools(&self) -> impl Iterator<Item = &'static ToolDef> {
        TOOLS.iter()
    }

    fn enabled(&self, tool: &ToolDef) -> bool {
        match tool.command.and_then(kition_pdf_engine::commands::command) {
            Some(spec) => kition_pdf_engine::commands::is_enabled(spec, self.auto.session(), Some(self.id)),
            None => true,
        }
    }
}

/// A partial or failed page must not become a successful pasteboard-only frame or cache entry.
fn check_rendered_page(page: &RenderedPage) -> Result<(), String> {
    let reason = page.error.as_deref().or_else(|| (!page.warnings.is_empty()).then_some("page content exceeded the rendering budget"));
    if let Some(reason) = reason {
        return Err(format!(
            "Could not render PDF page {} at scale {} (tile {:?}): {reason}. Retry the page or reopen the document.",
            page.request.page.saturating_add(1),
            page.request.scale,
            page.request.tile
        ));
    }
    Ok(())
}

/// Copies a premultiplied `w` × `h` image over `out` (`width` wide) at (`x`, `y`).
fn blit(out: &mut [u8], width: u32, src: &[u8], w: u32, h: u32, x: u32, y: u32) {
    let row_len = w as usize * 4;
    for row in 0..h as usize {
        let to = ((y as usize + row) * width as usize + x as usize) * 4;
        if let (Some(source), Some(target)) = (src.get(row * row_len..(row + 1) * row_len), out.get_mut(to..to + row_len)) {
            over(target, source);
        }
    }
}

/// `src` over `out`, both premultiplied.
fn over(out: &mut [u8], src: &[u8]) {
    for (dst, src) in out.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
        let keep = 255 - u32::from(src[3]);
        for channel in 0..4 {
            dst[channel] = (u32::from(src[channel]) + (u32::from(dst[channel]) * keep + 127) / 255).min(255) as u8;
        }
    }
}

/// Premultiplied to straight alpha, in place.
fn straight(pixels: &mut [u8]) {
    for px in pixels.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        if a != 0 && a != 255 {
            for channel in px.iter_mut().take(3) {
                *channel = ((u32::from(*channel) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

impl KitDocument for PdfDocument {
    fn open(name: &str, bytes: &[u8]) -> Result<Self, String> {
        Self::open_bytes(name, bytes.to_vec())
    }

    /// The document keeps the password: its saves write the file protected with it, and never an open one.
    fn open_with_password(name: &str, bytes: &[u8], password: Option<&str>) -> Result<Self, kition_kit::OpenError> {
        use kition_pdf_render::OpenError;
        Self::open_file(name, Arc::new(bytes.to_vec()), password).map_err(|error| match error {
            OpenError::NeedsPassword => kition_kit::OpenError::PasswordRequired,
            OpenError::WrongPassword => kition_kit::OpenError::PasswordIncorrect,
            other => kition_kit::OpenError::Unreadable(other.to_string()),
        })
    }

    fn file_encrypted(_name: &str, bytes: &[u8]) -> bool {
        kition_pdf_cos::Document::opens_only_with_password(bytes)
    }

    fn encrypted(&self) -> bool {
        self.doc().is_some_and(Document::needs_password)
    }

    /// A PDF made from a PDF used as a template (`KitTemplates 1.0` TI4, TI5; engine rule E23):
    /// written anew with no earlier revision, created and modified now, the author and title given
    /// written, and its comments left out unless `params.comments` keeps them
    /// ([`kition_pdf_engine::instance`]). A PDF carries no Kition identity, so the fork before it
    /// (`fork_file`) is the bytes as they are; and the kit has no template format, so the result
    /// is always a PDF and nothing is lost.
    fn instantiate_format(
        bytes: &[u8],
        format: &str,
        params: &kition_kit::template::InstantiateFormatParams,
    ) -> Result<kition_kit::template::InstantiatedFormat, kition_kit::template::TemplateError> {
        use kition_kit::template::{InstantiatedFormat, TemplateError, TemplateProperties};
        use kition_pdf_engine::instance::{InstanceError, InstanceOptions};
        if format != "pdf" || params.instantiates_as.is_some() {
            return Err(TemplateError::unsupported(format!(
                "the PDF kit writes no {:?} document from a {format:?} template",
                params.instantiates_as.as_deref().unwrap_or(format)
            )));
        }
        let options = InstanceOptions {
            now: &params.now,
            author: params.properties.author.as_deref(),
            title: params.properties.title.as_deref(),
            keep_comments: !params.comments.is_drop(),
        };
        let made = kition_pdf_engine::instance::instantiate(bytes, &options).map_err(|error| match error {
            InstanceError::Unreadable(detail) => TemplateError::invalid(detail),
            InstanceError::Unwritable(detail) => TemplateError::unsupported(detail),
        })?;
        let properties = TemplateProperties {
            author: params.properties.author.clone().filter(|_| made.author),
            title: params.properties.title.clone().filter(|_| made.title),
        };
        Ok(InstantiatedFormat { bytes: made.bytes, format: format.to_owned(), lossy: Vec::new(), properties })
    }

    /// A host serving this document to an agent owns every file (KHP A29): turn on the engine's
    /// host-only mode ([`hosting`]).
    fn hosted(&mut self, hosting: &kition_kit::host::Hosting) {
        if hosting.files_only {
            hosting::set_files_only();
        }
    }

    /// The root's `~state` ([`premises`]).
    fn font_families(&self) -> Vec<kition_kit::fonts::FontUse> {
        lent_fonts::font_families(self)
    }

    fn command_fonts(&self, command: &str, params: &Value) -> Vec<kition_kit::fonts::FontUse> {
        let mut fonts = lent_fonts::command_fonts(self, command, params);
        fonts.extend(package_fonts::of_command(self, command, params));
        fonts
    }

    fn add_fonts(files: Vec<kition_kit::fonts::FontFile>) -> usize {
        lent_fonts::add_fonts(files)
    }

    fn set_font_families(families: &[kition_kit::fonts::FontFamilyEntry]) {
        lent_fonts::set_font_families(families);
    }

    fn package_resources(&self) -> Vec<String> {
        kition_kit::resources::paths(kition_kit::resources::FONTS, self.fonts_needed())
    }

    fn package_resources_to_open(_name: &str, bytes: &[u8]) -> Vec<String> {
        kition_kit::resources::paths(kition_kit::resources::FONTS, package_fonts::to_open(bytes))
    }

    fn add_package_resource(path: &str, bytes: Vec<u8>) -> bool {
        kition_kit::resources::file_of(kition_kit::resources::FONTS, path).is_some_and(|file| {
            let added = kition_pdf_fonts::package::add(file, bytes);
            if added > 0 {
                fonts_changed();
            }
            added > 0
        })
    }

    fn interim_text(&self) -> Vec<kition_kit::fonts::InterimText> {
        self.text_to_draw()
    }

    fn add_interim_glyphs(path: &str, weight: u16, glyphs: &[i32]) -> bool {
        let added = kition_kit::resources::file_of(kition_kit::resources::FONTS, path)
            .is_some_and(|file| kition_pdf_fonts::package::add_interim_glyphs(file, weight, glyphs));
        if added {
            fonts_changed();
        }
        added
    }

    fn resources_came(&mut self) {
        self.draw_with_them();
    }

    fn derived(&self, ids: &[Value], names: &[String]) -> Result<Vec<kition_kit::DerivedValues>, String> {
        self.derived_facts(ids, names)
    }

    /// What a write rests on: the objects it names and the fields of each it reads or replaces,
    /// and the facts no object carries ([`premises::under`]).
    fn under(&self, command: &str, params: &Value) -> Result<Option<kition_kit::Under>, String> {
        self.under_call(command, params)
    }

    /// The document as it is, with who wrote its comments and what the person may do with them, its
    /// bytes shared ([`kition_pdf_engine::Session::fork`]). It holds no step to undo.
    fn fork_for_premises(&self) -> Result<Self, String> {
        Ok(Self::of(self.auto.fork(self.id).map_err(|error| error.to_string())?, self.id))
    }

    /// The addressed ids named by object number that another program's rewrite left unproven
    /// ([`premises`]).
    fn unproven_identities(&self, objects: &[Value]) -> Result<Vec<Value>, String> {
        self.unproven(objects)
    }

    /// Reads the file again without dropping this clean session's undo histories: the update
    /// another program appended is written onto the KDM state as one import, outside both
    /// histories, and identities and blobs stay (`Session::reconcile_file`).
    ///
    /// A file the histories cannot be stepped against (written anew, so its objects have other
    /// numbers, or protected) ends them: the document is that file read afresh, with nothing to
    /// undo. The host tells the agent that the file changed outside its calls (KHP A56).
    ///
    /// `false`, changing nothing, for a document never edited with no pending write (the host
    /// reads the file afresh) and for one with unsaved edits.
    fn reconcile_reread(&mut self, fresh: &Self) -> Result<bool, String> {
        let read = fresh.doc().ok_or("the reread document is not open")?;
        let another = self.doc().is_none_or(|doc| doc.bytes != read.bytes);
        if !self.auto.session_mut().reconcile_file(self.id, read.bytes.clone()).map_err(|error| error.to_string())? {
            let pending = self.saved.borrow().is_some() || self.given_before.borrow().is_some() || self.repeated.get() || self.superseded.get();
            if self.doc().is_some_and(|doc| doc.dirty) || (!pending && self.edits() == 0 && !self.can_undo() && !self.can_redo()) {
                return Ok(false);
            }
            // The person stays who they are: what they may do with comments and their name do not come from the file.
            let mut auto = self.auto.for_same_person();
            let id = auto.session_mut().open_again(read).map_err(|error| error.to_string())?;
            self.took_in(&read.bytes, another);
            *self = Self {
                pasteboard: self.pasteboard,
                view_turns: self.view_turns,
                layout: self.layout,
                given_before: self.given_before.clone(),
                unanswered: self.unanswered.clone(),
                superseded: self.superseded.clone(),
                repeated: self.repeated.clone(),
                ..Self::of(auto, id)
            };
            return Ok(true);
        }
        self.took_in(&read.bytes, another);
        Ok(true)
    }

    /// Whether a fact a write rests on changed since the agent's basis ([`premises`]).
    fn content_at(&self, ask: &kition_kit::ContentAsk, _history: &dyn kition_kit::HistoricalBlobs) -> Result<Option<bool>, String> {
        self.content_changed(ask)
    }

    /// A call's part, a page by its id alone, checked and kept nowhere ([`part`]).
    fn set_context(&mut self, context: &kition_kit::CallContext) -> Result<(), String> {
        self.check_part(context)
    }

    /// What is wrong with the PDF (KHP A21): see [`check`].
    fn check(&self) -> Vec<kition_kit::diagnostics::Diagnostic> {
        self.doc().map(|doc| check::check(doc.bytes.clone(), doc.password.as_deref(), &doc.form, doc.projection().as_ref())).unwrap_or_default()
    }

    /// The words of every page in reading order, one part per page (`Page N`), for hosts that
    /// index them (`KitText 1.0`, `file.text`). The engine's text extraction of the working
    /// file, as `text.extract` reads it: no OCR, so a scanned page without a text layer has no
    /// words, and display-only comment appearances are not text. A page the engine cannot read
    /// is left out rather than failing the whole document.
    fn text(&self, limit: usize) -> Result<kition_kit::text::DocumentText, String> {
        let doc = self.doc().ok_or("the document is not open")?;
        let config = RenderConfig { password: doc.password.as_deref().map(Arc::from), ..Default::default() };
        let mut pages = PageRenderer::new(doc.bytes.clone(), config);
        let mut text = kition_kit::text::TextBuilder::new(limit);
        for page in 0..doc.info.pages.len() {
            let rendered = pages.render(RenderRequest { page, kind: RequestKind::Text, scale: 1.0, ..Default::default() });
            let Some(words) = rendered.text.filter(|_| rendered.error.is_none()) else { continue };
            if !text.part(format!("Page {}", page + 1), words.plain_text().trim()) {
                break;
            }
        }
        Ok(text.finish())
    }

    /// A new PDF with one blank page of `width` × `height` points (US Letter when not given).
    fn create(name: &str, width: u32, height: u32) -> Result<Self, String> {
        let (width, height) = if width == 0 || height == 0 { (612.0, 792.0) } else { (f64::from(width), f64::from(height)) };
        let bytes = Automation::new().session().create_blank(width, height, 1).map_err(|error| error.to_string())?;
        Self::open_bytes(name, bytes.to_vec())
    }

    fn width(&self) -> u32 {
        let right = if self.doc().is_some() { self.areas().iter().map(|area| area.x + area.w).fold(MARGIN + 1.0, f64::max) } else { MARGIN + 612.0 };
        (right + MARGIN).round() as u32
    }

    fn height(&self) -> u32 {
        let areas = self.areas();
        if areas.is_empty() {
            return (2.0 * MARGIN + 792.0).round() as u32;
        }
        (areas.iter().map(|area| area.y + area.h).fold(MARGIN, f64::max) + MARGIN).round() as u32
    }

    /// What is in the PDF: its pages.
    fn summary(&self) -> String {
        match self.doc().map_or(0, |doc| doc.info.pages.len()) {
            0 => "empty".to_owned(),
            1 => "1 page".to_owned(),
            pages => format!("{pages} pages"),
        }
    }

    fn revision(&self) -> u64 {
        self.edits() + self.package_fonts.redrawn
    }

    fn dirty(&self) -> bool {
        self.doc().is_some_and(|doc| doc.dirty) || self.unanswered.get() || self.superseded.get()
    }

    /// Kition PDF renders vectors and text at any scale: drawn at the zoom at 1:1 and above;
    /// below, the exact reduction of 1:1.
    fn render(&self, x: f64, y: f64, scale: f64, width: u32, height: u32) -> Result<Vec<u8>, String> {
        if !x.is_finite() || !y.is_finite() {
            return Err("PDF view coordinates must be finite. Retry with a smaller area.".into());
        }
        let (width, height) = (width.clamp(1, MAX_RENDER_SIDE), height.clamp(1, MAX_RENDER_SIDE));
        let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
        self.shows(x, y, x + f64::from(width) / scale, y + f64::from(height) / scale);
        if scale < 1.0 {
            let (x0, y0) = (x.floor() as i32, y.floor() as i32);
            let span_x = ((f64::from(width) / scale).ceil() as i32).max(1);
            let span_y = ((f64::from(height) / scale).ceil() as i32).max(1);
            return self.render_area(x0, y0, x0.saturating_add(span_x), y0.saturating_add(span_y), width, height);
        }
        if scale == 1.0 && x.fract() == 0.0 && y.fract() == 0.0 {
            return self.full(i64::from(x as i32), i64::from(y as i32), width, height);
        }
        let mut out = self.compose(x, y, scale, width, height)?;
        straight(&mut out);
        Ok(out)
    }

    fn render_area(&self, x0: i32, y0: i32, x1: i32, y1: i32, width: u32, height: u32) -> Result<Vec<u8>, String> {
        self.shows(f64::from(x0), f64::from(y0), f64::from(x1), f64::from(y1));
        self.reduce_area(x0, y0, x1, y1, width, height)
    }

    /// Runs an automation tool on this document (`doc` is filled in; a caller's `doc` is refused); images in the answer
    /// become their sizes.
    fn execute(&mut self, command: &str, params: Value) -> Result<Value, String> {
        self.run(command, params, None)
    }

    /// The document: its pages (with where each lies on the canvas, as the view shows it), whether
    /// it can be edited, undone, and redone, the panel it asks to open with (`/PageMode`:
    /// `bookmarks`, `pages`, `attachments`, `layers`, or `page` for none), and the view's rotation
    /// (`viewRotation`, degrees clockwise: `view.rotate`), and the first pages' text (`text`:
    /// [`PdfDocument::inspect_text`]).
    fn inspect(&self) -> Result<Value, String> {
        let inspected = self.inspect_editor()?;
        // An agent reads each page by its id ([`agent::inspected`]).
        Ok(if agent::agents_only() { agent::inspected(inspected, &self.objects()) } else { inspected })
    }

    /// The document as an agent reads it through the person's editor (`ai/inspect`, the page's
    /// `agentInspect`): each page by its id, as the headless `kition-pdf` serves it
    /// ([`agent::inspected`]), without the editor's canvas layout and view.
    fn agent_inspect(&self) -> Result<Value, String> {
        Ok(agent::inspected(self.inspect_editor()?, &self.objects()))
    }

    fn commands(&self) -> Vec<KitCommand> {
        let mut commands = self.engine_commands();
        if agent::agents_only() {
            agent::offer(&mut commands);
        }
        commands
    }

    /// The commands an agent is offered through the person's editor (`ai/commands`, the page's
    /// `agentCommands`): the allow-list ([`agent::OFFERED`]) in the agent's forms, as the headless
    /// `kition-pdf` lists them; never the editor's own (`agent.editorOnly`). Its steps arrive as
    /// `executeAs` with an agent origin and run in the agent's face there
    /// ([`PdfDocument::execute_as`]), on the document and on a draft alike.
    fn agent_commands(&self) -> Vec<KitCommand> {
        let mut commands = self.engine_commands();
        commands.retain(|command| agent::allowed(&command.id));
        agent::offer(&mut commands);
        commands
    }

    fn disabled_commands(&self) -> Vec<String> {
        let (undo, redo) = self.doc().map_or((false, false), |doc| (doc.can_undo().is_some(), doc.can_redo().is_some()));
        self.tools()
            .filter(|tool| match tool.name {
                "edit_undo" => !undo,
                "edit_redo" => !redo,
                _ => !self.enabled(tool),
            })
            .map(|tool| command_id(tool.name).to_owned())
            .collect()
    }

    /// A picture `file.export` made of one of several pages ([`export`]).
    fn take_output(&mut self, id: &str, max: Option<usize>) -> Result<Vec<u8>, String> {
        self.outputs.take(id, max)
    }

    /// The working file with its edits appended (an incremental save, as Kition PDF saves).
    /// Callers serialize save/acknowledgement pairs: the shared acknowledgement has no save ID.
    fn save(&self, _name: Option<&str>) -> Result<Vec<u8>, String> {
        let bytes = self.auto.session().save_bytes(self.id).map_err(|error| error.to_string())?;
        if self.saved.borrow().is_some() || self.given_before.take().is_some() {
            let kind = if self.unanswered.get() { &self.superseded } else { &self.repeated };
            kind.set(true);
        }
        self.unanswered.set(self.doc().is_some_and(|doc| doc.dirty));
        *self.saved.borrow_mut() = Some(bytes.clone());
        self.saved_revision.set(Some(self.edits()));
        *self.saved_point.borrow_mut() = self.auto.session().save_point(self.id);
        Ok(bytes.to_vec())
    }

    /// The bytes the last save gave are in the file. With no such save this is a no-op; when they do not
    /// open again as the document stands, they stay for a retry.
    fn mark_saved(&mut self) {
        let given = self.saved.borrow().clone().or_else(|| self.given_before.borrow().clone());
        let Some(bytes) = given else { return };
        if self.saved_revision.get() == Some(self.edits()) {
            if self.auto.session_mut().mark_saved(self.id, bytes, None).is_err() {
                return;
            }
        } else if self.given_before.borrow().is_none() || self.unanswered.get() {
            // Unless a reread already installed these very bytes, record what the file
            // now holds while keeping the newer working state.
            let point = self.saved_point.borrow_mut().take();
            let session = self.auto.session_mut();
            if !point.is_some_and(|point| session.mark_saved_at(self.id, point, bytes).is_ok()) {
                let _ = session.forget_saved(self.id);
            }
        }
        self.forget_preparation();
        self.superseded.set(false);
        self.repeated.set(false);
    }

    /// The bytes the last save gave are not in the file, which is as it was before them.
    fn save_dropped(&mut self) {
        self.forget_preparation();
    }
}

impl PdfDocument {
    /// The document as the person's editor reads it ([`KitDocument::inspect`]): its pages (with
    /// where each lies on the canvas, as the view shows it), whether it can be edited, undone, and
    /// redone, the panel it asks to open with, the view's rotation and layout, and the first pages'
    /// text.
    fn inspect_editor(&self) -> Result<Value, String> {
        let doc = self.doc().ok_or("the document is not open")?;
        let mut rows = vec![0; doc.info.pages.len()];
        for (row, pages) in self.layout.rows(doc.info.pages.len()).iter().enumerate() {
            for page in pages {
                if let Some(slot) = rows.get_mut(*page) {
                    *slot = row;
                }
            }
        }
        let mut pages: Vec<Value> = self
            .areas()
            .iter()
            .zip(&doc.info.pages)
            .enumerate()
            .map(|(index, (area, page))| {
                json!({ "index": index, "label": page.label, "row": rows.get(index).copied().unwrap_or(index), "area": { "x": area.x, "y": area.y, "width": area.w, "height": area.h } })
            })
            .collect();
        for clip in &doc.info.media {
            if let Some(page) = pages.get_mut(clip.page).and_then(Value::as_object_mut)
                && let Some(clips) = page.entry("media").or_insert_with(|| json!([])).as_array_mut()
            {
                clips.push(json!({
                    "name": clip.name, "mime": clip.mime, "durationMs": clip.duration_ms,
                    "video": clip.video.map(|(width, height)| json!({ "width": width, "height": height })),
                    "audio": clip.audio.map(|(channels, rate)| json!({ "channels": channels, "sampleRate": rate })),
                }));
            }
        }
        let inspected = json!({
            "name": doc.display_name(),
            "pages": pages,
            "editable": doc.editable(),
            "readOnlyReason": doc.read_only_reason,
            "formFields": doc.form.len(),
            "navigation": navigation_name(doc.initial_view().navigation),
            "canUndo": doc.can_undo().is_some(),
            "canRedo": doc.can_redo().is_some(),
            "viewRotation": u32::from(self.view_turns()) * 90,
            "layout": self.layout_answer(),
            "text": self.inspect_text(doc),
        });
        Ok(inspected)
    }

    /// Every command of the engine in the editor's forms: [`KitDocument::commands`] of the page,
    /// and what [`KitDocument::agent_commands`] narrows to the agent's.
    fn engine_commands(&self) -> Vec<KitCommand> {
        let mut commands: Vec<KitCommand> = self
            .tools()
            .map(|tool| {
                let menu = menu_of(tool.name).map(|menu| vec![menu.to_owned()]);
                KitCommand {
                    id: command_id(tool.name).to_owned(),
                    title: tool.title.to_owned(),
                    description: tool.description.to_owned(),
                    menu,
                    shortcut: match tool.name {
                        "edit_undo" => Some("Cmd+Z".into()),
                        "edit_redo" => Some("Cmd+Shift+Z".into()),
                        _ => None,
                    },
                    params: Some(tool.description.to_owned()),
                    schema: Some(tool_schema(tool)),
                    // The tools document their results in prose (`description`), not as a schema.
                    output_schema: None,
                    keywords: Vec::new(),
                    mutates: !tool.read_only,
                    enabled: match tool.name {
                        "edit_undo" => self.doc().is_some_and(|doc| doc.can_undo().is_some()),
                        "edit_redo" => self.doc().is_some_and(|doc| doc.can_redo().is_some()),
                        _ => self.enabled(tool),
                    },
                    ..KitCommand::default()
                }
            })
            .collect();
        commands.push(view::command());
        commands.push(layout::command());
        commands.push(preview::command());
        commands.push(export::command());
        kition_kit::files::declare(&mut commands, files::FILES);
        describe::describe(&mut commands);
        for command in &mut commands {
            mark_addresses(command);
        }
        commands
    }
}

kition_kit::export_kit_document!(PdfDocument as "PdfDocument");
// `setCommentRole`, `setCommentName` and `reconcileComments` (`crate::collab`).
kition_kit::export_comment_members!(__kition_kit_export::WebDocument as "PdfDocument");

/// The tools whose edit rewrites the whole file: applying redactions, sanitizing (removing
/// hidden information), and adding or removing security renumber every object, so the KDM state
/// records them as a rebase, which drops the overlay entries collaborators write against the old
/// base meanwhile (`kdm-model`'s `validate`). `pdfa.convert` rewrites only an encrypted file (it
/// removes the encryption) and one whose first lines are not those of PDF/A.
const REWRITES_IN_FULL: &[&str] = &["redaction.apply", "file.removeHidden", "file.protect", "file.unprotect"];

/// The lease scope of the whole document (Kition platform rule M21).
pub const WHOLE_DOCUMENT: &str = "*";

impl PdfDocument {
    /// The page text `inspect` answers (`text`), so an agent reads what the document says from its
    /// first call, a viewer's agent too (it may run no command): `pages`, each page's words in
    /// reading order (`{ page, text }`, page counted from 1; a page without words, such as a scan,
    /// has empty text), from the first page on, at most [`INSPECT_TEXT_LIMIT`] characters over at
    /// most [`INSPECT_TEXT_PAGES`] pages. A page cut at the limit says `"cut": true`. `truncated`
    /// says the file has pages after these or a page was cut, and `nextPage` is then the first page
    /// not given in full (`text.extract` reads any pages). The engine's text extraction of the
    /// working file, as `text.extract` and `file.text` read it; it changes nothing.
    fn inspect_text(&self, doc: &Document) -> Value {
        let last = self.inspected_text.borrow_mut().take();
        let mut known = match last {
            Some(last) if std::sync::Weak::ptr_eq(&last.bytes, &Arc::downgrade(&doc.bytes)) => {
                let value = last.value.clone();
                *self.inspected_text.borrow_mut() = Some(last);
                return value;
            }
            Some(last) => last.pages,
            None => std::collections::HashMap::new(),
        };
        let stamps = self.stamps();
        let mut read = std::collections::HashMap::new();
        // Made only when a page has to be read (an edit usually changes one page).
        let mut renderer: Option<PageRenderer> = None;
        let mut words_of = |page: usize| -> String {
            let stamp = stamps.get(page).copied();
            if let Some(words) = stamp.and_then(|stamp| known.remove(&stamp)) {
                if let Some(stamp) = stamp {
                    read.insert(stamp, words.clone());
                }
                return words;
            }
            let renderer = renderer.get_or_insert_with(|| {
                let config = RenderConfig { password: doc.password.as_deref().map(Arc::from), ..Default::default() };
                PageRenderer::new(doc.bytes.clone(), config)
            });
            let rendered = renderer.render(RenderRequest { page, kind: RequestKind::Text, scale: 1.0, ..Default::default() });
            let words = rendered.text.filter(|_| rendered.error.is_none()).map(|text| text.plain_text().trim().to_owned()).unwrap_or_default();
            if let Some(stamp) = stamp {
                read.insert(stamp, words.clone());
            }
            words
        };
        let count = doc.info.pages.len();
        let mut pages = Vec::new();
        let mut used = 0usize;
        let mut next = None;
        for page in 0..count {
            if page >= INSPECT_TEXT_PAGES {
                next = Some(page + 1);
                break;
            }
            let words = words_of(page);
            let room = INSPECT_TEXT_LIMIT.saturating_sub(used);
            let length = words.chars().count();
            if length > room {
                if room > 0 {
                    let taken: String = words.chars().take(room).collect();
                    pages.push(json!({ "page": page + 1, "text": taken, "cut": true }));
                }
                next = Some(page + 1);
                break;
            }
            used += length;
            pages.push(json!({ "page": page + 1, "text": words }));
        }
        let text = json!({ "pages": pages, "truncated": next.is_some(), "nextPage": next });
        *self.inspected_text.borrow_mut() = Some(InspectedText { bytes: Arc::downgrade(&doc.bytes), value: text.clone(), pages: read });
        text
    }

    /// The lease the editor takes before running `command` (Kition platform rule M21; Kit UI
    /// protocol section 7b): [`WHOLE_DOCUMENT`] for one that rewrites the file in full (see
    /// [`REWRITES_IN_FULL`]), and for an undo or redo that crosses such a rewrite (it moves the
    /// KDM state onto other bytes too); empty for every other command, whose edits merge.
    pub fn lease_scope(&self, command: &str) -> String {
        let Some(doc) = self.doc() else { return String::new() };
        let rewrites = match tool_name(command) {
            "edit_undo" => doc.history_rewrites(true, self.auto.session().undo_scope()),
            "edit_redo" => doc.history_rewrites(false, self.auto.session().undo_scope()),
            "pdfa.convert" => doc.info.encrypted || doc.pdfa_rewrites(),
            name => REWRITES_IN_FULL.contains(&name),
        };
        if rewrites { WHOLE_DOCUMENT.to_owned() } else { String::new() }
    }

    /// Runs `command`; an agent's `edit.batch` with its `steps`, whose ids are read when each
    /// step's turn comes.
    fn run(&mut self, command: &str, params: Value, steps: Option<&mut batch::Steps>) -> Result<Value, String> {
        // The view's rotation is the binding's own (it changes no file).
        if command == view::ROTATE {
            return self.rotate_view(&params);
        }
        if command == layout::SET_LAYOUT {
            return self.set_layout(&params);
        }
        if command == preview::RENDER {
            refuse_doc(command, params.as_object(), &preview::command().schema.unwrap_or_default())?;
            return self.render_preview(&params);
        }
        if command == export::EXPORT {
            refuse_doc(command, params.as_object(), &export::command().schema.unwrap_or_default())?;
            return self.export_file(&params);
        }
        let name = tool_name(command);
        let tool = self.tools().find(|tool| tool.name == name).ok_or_else(|| format!("unknown command `{command}`"))?;
        let mut args = match params {
            Value::Object(map) => map,
            Value::Null => Map::new(),
            _ => return Err(format!("{command}: parameters must be an object")),
        };
        if let Some(key) = args.keys().find(|key| names_a_file(tool.name, key.as_str())) {
            return Err(format!("{command}: `{key}` names a file, which this document cannot use"));
        }
        if let Some(key) = args.keys().find(|key| files::OTHER_DOCUMENT.contains(&(tool.name, key.as_str()))) {
            return Err(format!("{command}: no other document is open here: name the older version's file in `path`, not `{key}`"));
        }
        // A batch's steps are this document's commands, as if each were run on its own.
        if tool.name == "edit.batch" {
            for step in args.get("steps").and_then(Value::as_array).into_iter().flatten() {
                let Some(id) = step.get("command").and_then(Value::as_str) else { continue };
                let Some(inner) = self.tools().find(|inner| inner.name == tool_name(id)) else {
                    return Err(format!("{command}: unknown command `{id}` in a step"));
                };
                let params = step.get("params").and_then(Value::as_object);
                if let Some(key) =
                    params.and_then(|params| params.keys().find(|key| names_a_file(inner.name, key.as_str()) || files::lends(inner.name, key)))
                {
                    return Err(format!("{command}: `{key}` of {id} names a file, which a batch cannot use: run {id} on its own"));
                }
            }
        }
        refuse_doc(command, Some(&args), &parameter_schema(tool.name, &tool.input_schema))?;
        // Tools of the whole session (action.list, ocr.status) take no `doc` and refuse one.
        if tool.input_schema.get("properties").and_then(|properties| properties.get("doc")).is_some() {
            args.insert("doc".into(), json!(self.id.0));
        }
        // The person's undo or redo: its name and the stamps of the pages before it, to say which
        // pages it changed.
        let stepping =
            matches!(tool.name, "edit_undo" | "edit_redo") && args.get("scope").and_then(Value::as_str).is_none_or(|scope| scope == "person");
        let before = stepping.then(|| {
            let label = self.doc().and_then(|doc| if tool.name == "edit_undo" { doc.can_undo() } else { doc.can_redo() }).map(str::to_owned);
            (label, self.stamps())
        });
        let lent = files::lend(tool.name, &mut args)?;
        let (args, doc) = (Value::Object(args), self.id.0);
        let contents = match steps {
            Some(steps) => self.auto.call_batch(&args, &mut |auto, index, _| steps.params(auto, doc, index)),
            None if !lent.is_empty() => self.auto.call_with_files(tool.name, &args, lent).map(|(contents, _)| contents),
            None => self.auto.call(tool.name, &args),
        };
        let contents = contents.map_err(|error| error.to_string())?;
        if let Some((label, stamps)) = before {
            let serial = self.last_step.borrow().as_ref().map_or(1, |step| step.serial.wrapping_add(1));
            let pages = changed_pages(&stamps, &self.stamps());
            *self.last_step.borrow_mut() = Some(HistoryStep { serial, undo: tool.name == "edit_undo", label, pages });
        }
        let mut out: Vec<Value> = contents
            .into_iter()
            .map(|content| match content {
                Content::Json(value) => value,
                Content::Png { width, height, .. } => json!({ "image": { "width": width, "height": height } }),
            })
            .collect();
        Ok(if out.len() == 1 { out.remove(0) } else { Value::Array(out) })
    }

    /// What the edits of this session drew as `?`, a character no font here has: how many edits did
    /// (`edits`, which only grows) and the characters of the last (`characters`). An edit answers it in
    /// `warnings`; the editor, whose controls run commands without reading their answers, tells the
    /// person when the count grows (`web/src/undrawn.ts`).
    pub fn undrawn(&self) -> Value {
        let undrawn = self.doc().map(|doc| doc.undrawn().clone()).unwrap_or_default();
        json!({ "edits": undrawn.edits, "characters": undrawn.characters.iter().collect::<String>() })
    }

    /// Runs `command` for an agent ([`agent`]): the ids the agent names turned into what the tool
    /// reads, and the tool's answer naming every object by its id, with the ids of what the
    /// command made. Kition's tools keep the editor's own commands from agents (`kit.json`'s
    /// `agent.editorOnly`).
    pub fn execute_for_agent(&mut self, command: &str, params: Value) -> Result<Value, String> {
        // These name their pages one way for everyone: by id, and by a range of numbers.
        if matches!(command, preview::RENDER | export::EXPORT) {
            return self.execute(command, params);
        }
        let objects = self.objects();
        // Several deleted at once: one step of each, as one undo step.
        if let Some(batch) = agent::deletions(command, &params, &objects) {
            let batch = batch?;
            return self.execute_for_agent("edit.batch", batch);
        }
        let named = agent::named_ids(command, &params, &objects);
        let mut steps = (command == "edit.batch").then(|| batch::Steps::read(&mut self.auto, self.id.0, &params, objects.clone()));
        let tool_params = agent::params(command, params, &objects).map_err(|error| format!("{command}: {error}"))?;
        let before = agent::makes(command).then(|| agent::Made::of(&objects));
        let mutates = self.tools().find(|tool| tool.name == tool_name(command)).is_some_and(|tool| !tool.read_only);
        let mut answer = self.run(command, tool_params.clone(), steps.as_mut())?;
        // How the document opens is read with its other facts: file.setInitialView only sets.
        if command == "file.properties" && tool_params.get("set").is_none() {
            let view = self.execute("file.setInitialView", Value::Object(Map::new()))?;
            if let (Some(out), Some(Value::Object(mut view))) = (answer.as_object_mut(), view.get("initialView").cloned()) {
                view.retain(|_, value| !value.is_null());
                out.insert("initialView".into(), Value::Object(view));
            }
        }
        let after = self.objects();
        let mut out = agent::answer(command, answer, &tool_params, before.as_ref(), &after, mutates);
        for (step, name, ids) in steps.into_iter().flat_map(|steps| steps.placed(&after)) {
            if let Some(answer) = out.pointer_mut(&format!("/steps/{step}")).and_then(Value::as_object_mut) {
                answer.insert(name.into(), ids);
            }
        }
        // A write that answers nothing of its own answers what it changed, by the ids the agent
        // named (the document, `pdf`, for a write over all of it).
        if mutates
            && let Some(map) = out.as_object_mut()
            && map.keys().all(|key| key == "warnings")
        {
            let changed = if named.is_empty() { vec!["pdf".to_owned()] } else { named };
            map.insert("changed".into(), json!(changed));
        }
        if agent::labels_kept(command, &after)
            && let Some(map) = out.as_object_mut()
        {
            map.insert("labelsKept".into(), json!(true));
        }
        if matches!(command, "bookmark.list" | "bookmark.addFromStructure") { self.fit_bookmarks(out, tool_params.get("offset")) } else { Ok(out) }
    }

    /// `answer`, a page of bookmarks (`bookmarks`, `next`) from `offset` as an agent reads it, with
    /// no more of them than it is given of one answer ([`kition_kit::paging`]): a longer page is cut
    /// on its way, and its `next` would pass over the bookmarks cut off.
    fn fit_bookmarks(&mut self, mut answer: Value, offset: Option<&Value>) -> Result<Value, String> {
        fn rows(list: Option<&Value>) -> usize {
            list.and_then(Value::as_array).into_iter().flatten().map(|bookmark| 1 + rows(bookmark.get("children"))).sum()
        }
        loop {
            let (size, rows) = (answer.to_string().len(), rows(answer.get("bookmarks")));
            if size <= kition_kit::paging::STEP_RESULT_LIMIT || rows < 2 {
                return Ok(answer);
            }
            // As many as fit if they are all as long as these: a few reads find the page.
            let limit = (rows * kition_kit::paging::STEP_RESULT_LIMIT / size).clamp(1, rows - 1);
            let params = json!({ "offset": offset.cloned().unwrap_or(json!(0)), "limit": limit });
            let page = self.execute("bookmark.list", params.clone())?;
            let mut page = agent::answer("bookmark.list", page, &params, None, &self.objects(), false);
            let Some(out) = answer.as_object_mut() else { return Ok(answer) };
            for member in ["bookmarks", "next"] {
                match page.get_mut(member).map(Value::take) {
                    Some(value) => out.insert(member.into(), value),
                    None => out.remove(member),
                };
            }
        }
    }

    /// The canvas around the pages in `#rrggbb` (the editor's canvas color).
    pub fn set_backdrop(&mut self, color: &str) -> Result<(), String> {
        let hex = color.trim().trim_start_matches('#');
        let channel = |at: usize| hex.get(at..at + 2).and_then(|part| u8::from_str_radix(part, 16).ok());
        match (hex.len(), channel(0), channel(2), channel(4)) {
            (6, Some(r), Some(g), Some(b)) => {
                self.pasteboard = [r, g, b, 255];
                Ok(())
            }
            _ => Err(format!("{color} is not a #rrggbb color")),
        }
    }
}

/// Adds a font file to this process, for every document: a document face that added text is drawn
/// from (`page.addText`), and the face for CID fonts a PDF names but does not embed, for the CJK
/// scripts it covers (common in Chinese PDFs). Returns how many faces or CID collections it
/// serves: 0 for bytes that are no font, or a face added before. A page and the headless program draw
/// with the kit's own files instead ([`package_fonts`]).
pub fn add_font(bytes: &[u8]) -> usize {
    let collections = kition_pdf_render::add_cjk_font(bytes.to_vec());
    let faces = kition_pdf_fonts::add_document_font(bytes.to_vec());
    let served = collections.max(faces);
    if served > 0 {
        fonts_changed();
    }
    served
}

/// PDF's own additions to the exported class, for its embedded editor.
#[cfg(target_arch = "wasm32")]
pub mod web {
    use kition_kit::wasm_bindgen::prelude::*;
    use serde_json::json;

    use crate::__kition_kit_export::WebDocument;

    fn error(message: String) -> JsError {
        JsError::new(&message)
    }

    /// An origin in the KDM's commit form, the JSON array `[kind, principal, label]`.
    fn origin_of(origin: &str) -> Result<kition_pdf_engine::Origin, JsError> {
        kition_pdf_engine::Origin::decode(origin).ok_or_else(|| error(format!("origin is not [kind, principal, label]: {origin}")))
    }

    #[wasm_bindgen(js_class = "PdfDocument", wasm_bindgen = kition_kit::wasm_bindgen)]
    impl WebDocument {
        /// The canvas around the pages in `#rrggbb` (the editor's canvas color).
        #[wasm_bindgen(js_name = setBackdrop)]
        pub fn set_backdrop(&mut self, color: &str) -> Result<(), JsError> {
            self.0.set_backdrop(color).map_err(error)
        }

        /// The lease to take before running `command`: `*` when it rewrites the whole file,
        /// else empty (Kition platform rule M21).
        #[wasm_bindgen(js_name = leaseScope)]
        pub fn lease_scope(&self, command: &str) -> String {
            self.0.lease_scope(command)
        }

        #[wasm_bindgen(js_name = collaborationScene)]
        pub fn collaboration_scene(&mut self, command: Option<String>, params: Option<String>) -> Result<String, JsError> {
            let listed = match (command.as_deref(), params) {
                (Some(command), Some(params)) => Some((command, kition_kit::parse_params(&params).map_err(error)?)),
                _ => None,
            };
            self.0.collaboration_scene(listed).map_err(error)
        }

        /// The page stamps (`{"revision", "stamps"}` JSON): a page whose stamp is unchanged draws
        /// as it did, so its thumbnail stays.
        #[wasm_bindgen(js_name = pageStamps)]
        pub fn page_stamps(&self) -> String {
            self.0.page_stamps()
        }

        /// The person's history: the names of the next undo and redo steps, and the last undo or
        /// redo with the pages it changed (`{"undo", "redo", "last"}` JSON).
        pub fn history(&self) -> String {
            self.0.history()
        }

        /// Runs a command that takes or writes files on lent bytes (`crate::lent`): `files` and the
        /// answer are single buffers, `(u32 LE name length, name, u64 LE length, bytes) * N`, the
        /// answer led by `(u32 LE length, the command's JSON answer)`.
        #[wasm_bindgen(js_name = executeWithFiles)]
        pub fn execute_with_files(&mut self, command: &str, params: &str, files: &[u8]) -> Result<Vec<u8>, JsError> {
            self.0.execute_with_file_bytes(command, params, files).map_err(error)
        }

        // Kition phase 3g: the collaboration members (engine contract 2). Shapes mirror
        // `kition-sdk`'s `session::web` (`export_kit_session!` does not apply here; see
        // `crate::collab`).

        pub fn version(&mut self) -> Result<Vec<u8>, JsError> {
            self.0.version().map_err(error)
        }

        #[wasm_bindgen(js_name = exportChanges)]
        pub fn export_changes(&mut self, since: &[u8]) -> Result<Vec<u8>, JsError> {
            self.0.export_changes(since).map_err(error)
        }

        #[wasm_bindgen(js_name = importChanges)]
        pub fn import_changes(&mut self, bytes: &[u8]) -> Result<String, JsError> {
            self.0.import_changes(bytes).map(|damage| serde_json::to_string(&damage).unwrap_or_else(|_| "null".to_owned())).map_err(error)
        }

        pub fn snapshot(&mut self) -> Result<Vec<u8>, JsError> {
            self.0.snapshot().map_err(error)
        }

        pub fn undo(&mut self) -> Result<String, JsError> {
            self.0.undo().map(|(done, damage)| json!({ "done": done, "damage": damage }).to_string()).map_err(error)
        }

        pub fn redo(&mut self) -> Result<String, JsError> {
            self.0.redo().map(|(done, damage)| json!({ "done": done, "damage": damage }).to_string()).map_err(error)
        }

        #[wasm_bindgen(js_name = canUndo)]
        pub fn can_undo(&self) -> bool {
            self.0.can_undo()
        }

        #[wasm_bindgen(js_name = canRedo)]
        pub fn can_redo(&self) -> bool {
            self.0.can_redo()
        }

        /// `origin` is the KDM's commit form, the JSON array `[kind, principal, label]`; `published`
        /// says the parameters are in the form the kit's tools list (a host's step from the tools).
        #[wasm_bindgen(js_name = executeAs)]
        pub fn execute_as(&mut self, command: &str, params: &str, origin: &str, published: Option<bool>) -> Result<String, JsError> {
            let params = kition_kit::parse_params(params).map_err(error)?;
            let origin =
                kition_pdf_engine::Origin::decode(origin).ok_or_else(|| error(format!("origin is not [kind, principal, label]: {origin}")))?;
            kition_kit::dispatch::in_page(origin.kind, published.unwrap_or(false), || self.0.execute_as(command, params, &origin))
                .map(|value| value.to_string())
                .map_err(error)
        }

        /// Every blob the KDM state references or can still bring back, for a peer's `addBlobs`.
        pub fn blobs(&mut self) -> Result<Vec<u8>, JsError> {
            self.0.blobs().map_err(error)
        }

        /// Adds a peer's blobs (from their `blobs()`): kept until the next `importChanges`.
        #[wasm_bindgen(js_name = addBlobs)]
        pub fn add_blobs(&mut self, bytes: &[u8]) -> Result<(), JsError> {
            self.0.add_blobs(bytes).map_err(error)
        }

        /// The blobs newly needed since `since` (empty bytes: everything the current state
        /// references), encoded like `blobs()`: for live sync, so a change ships only the blobs
        /// it needs.
        #[wasm_bindgen(js_name = blobsSince)]
        pub fn blobs_since(&mut self, since: &[u8]) -> Result<Vec<u8>, JsError> {
            self.0.blobs_since(since).map_err(error)
        }

        #[wasm_bindgen(js_name = kdmResets)]
        pub fn kdm_resets(&self) -> u32 {
            self.0.kdm_resets()
        }

        /// Number of entries dropped because they refer to an older copy of the PDF.
        #[wasm_bindgen(js_name = kdmDropped)]
        pub fn kdm_dropped(&self) -> u32 {
            self.0.kdm_dropped()
        }

        /// What the edits drew as `?`, as JSON (`{"edits", "characters"}`: how many edits did, and the
        /// characters of the last one; the editor tells the person when `edits` grows).
        pub fn undrawn(&self) -> String {
            self.0.undrawn().to_string()
        }

        /// A draft's changes taken in as one undo step of the person, recorded with `origin`
        /// (`[kind, principal, label]`): `{"damage", "summary"}`. A refusal fails with its reason
        /// (the KDM's, or that the document was rewritten since the draft was made).
        #[wasm_bindgen(js_name = mergeChanges)]
        pub fn merge_changes(&mut self, changes: &[u8], origin: &str) -> Result<String, JsError> {
            let origin = origin_of(origin)?;
            self.0.merge_changes(changes, &origin).map(|answer| answer.to_string()).map_err(error)
        }

        /// What merging a draft's changes would change now, as `StateDiff` JSON; changes nothing.
        #[wasm_bindgen(js_name = compareChanges)]
        pub fn compare_changes(&mut self, changes: &[u8]) -> Result<String, JsError> {
            self.0.compare_changes(changes).map(|answer| answer.to_string()).map_err(error)
        }

        /// Writes the state a snapshot holds over the document as one change of `origin`; answers
        /// the damage JSON.
        #[wasm_bindgen(js_name = restoreState)]
        pub fn restore_state(&mut self, snapshot: &[u8], origin: &str) -> Result<String, JsError> {
            let origin = origin_of(origin)?;
            self.0.restore_state(snapshot, &origin).map(|damage| serde_json::to_string(&damage).unwrap_or_else(|_| "null".to_owned())).map_err(error)
        }

        /// An agent's reply (JSON text) with its object ids named as the tool interface names them.
        #[wasm_bindgen(js_name = modelReply)]
        pub fn model_reply(&self, value: &str) -> Result<String, JsError> {
            self.0.model_reply(value).map_err(error)
        }

        /// `model/describe` as JSON text.
        #[wasm_bindgen(js_name = modelDescribe)]
        pub fn model_describe(&mut self) -> Result<String, JsError> {
            self.0.model_describe().map(|answer| answer.to_string()).map_err(error)
        }

        /// `model/batch`: the request and the answer as JSON text; a failure's message is the
        /// error's JSON (`{"code", "index", "message"}`).
        #[wasm_bindgen(js_name = modelBatch)]
        pub fn model_batch(&mut self, request: &str) -> Result<String, JsError> {
            self.0.model_batch(request).map_err(error)
        }

        /// What changed since the KDM state version `since`: `{"changes": StateDiff}`, or
        /// `{"changes": null, "unavailable"}` when the KDM state's log does not hold it.
        #[wasm_bindgen(js_name = changesSince)]
        pub fn changes_since(&self, since: &[u8]) -> String {
            self.0.changes_since(since)
        }

        /// Opens a file with the KDM state a host stored for it (the Kit UI protocol's `kdm-state`
        /// capability); a KDM state that does not open is ignored and the file opens plainly.
        /// `fileUnchanged`: the file is as it was when the KDM state was stored, so the KDM state's
        /// comments (a commenter's among them) stay.
        #[wasm_bindgen(js_name = openWithKdmState)]
        pub fn open_with_kdm_state(
            name: &str,
            bytes: &[u8],
            snapshot: &[u8],
            blobs: &[u8],
            file_unchanged: Option<bool>,
        ) -> Result<WebDocument, JsError> {
            crate::PdfDocument::open_with_kdm_state_keeping(name, bytes, snapshot, blobs, file_unchanged == Some(true)).map(Self).map_err(error)
        }

        /// Whether the document has made its KDM state yet (it makes one on the first edit).
        #[wasm_bindgen(getter, js_name = hasKdmState)]
        pub fn has_kdm_state(&self) -> bool {
            self.0.has_kdm_state()
        }

        /// The KDM state's own document id, for the Kit UI protocol's `kdmState/info` message.
        /// `undefined` before the document has made a KDM state.
        #[wasm_bindgen(getter, js_name = docId)]
        pub fn doc_id(&self) -> Option<String> {
            self.0.doc_id()
        }
    }
}

pub use describe::NO_OUTPUT;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod save_tests;

#[cfg(test)]
mod cache_tests;

#[cfg(test)]
mod rendering_tests;

#[cfg(test)]
mod paint_tests;

#[cfg(test)]
mod history_tests;

#[cfg(all(test, feature = "cache-diagnostics"))]
mod diagnostics_tests;
