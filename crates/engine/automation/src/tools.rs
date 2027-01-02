//! The tool table: names, descriptions and JSON Schemas for every automation tool.
//!
//! A tool the kit offers as a command is named by its command id (`page.insertBlank`,
//! `file.properties`: Kition's command naming standard); its parameters are lower camel case. The
//! tools only the headless executable offers (they open, save or write files) keep `[a-z_]` names,
//! as do `edit_undo` and `edit_redo`, which the kit publishes as `edit.undo` and `edit.redo`.
//! `command` links a tool to the registry id it automates, so `command_list` can tell an agent
//! which tool runs a menu command.

use serde_json::{Value, json};

use crate::ToolError;

#[derive(Clone, Debug)]
pub struct ToolDef {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// JSON Schema (draft 2020-12 subset) for the arguments object.
    pub input_schema: Value,
    /// Does not change any document or file.
    pub read_only: bool,
    /// May remove content or overwrite files.
    pub destructive: bool,
    /// The registry command this tool automates, if any.
    pub command: Option<&'static str>,
}

fn undo_scope() -> Value {
    json!({ "type": "string", "enum": ["person", "agent"], "description": "The undo history: the person's or the agents' (KitModel M12a). Default: that of who runs the tool." })
}

fn doc() -> Value {
    json!({ "type": "integer", "minimum": 1, "description": "Document id from doc_open or doc_list." })
}

fn pages(what: &str) -> Value {
    json!({ "type": "array", "items": { "type": "integer", "minimum": 1 }, "minItems": 1, "description": format!("1-based page numbers {what}.") })
}

fn path(what: &str) -> Value {
    json!({ "type": "array", "items": { "type": "integer", "minimum": 1 }, "description": format!("{what}: 1-based positions from the top level, e.g. [2, 1] = the first child of the second bookmark.") })
}

fn path_arg() -> Value {
    json!({ "type": "string", "description": "A file path (relative to the root folder when one is set)." })
}

fn point() -> Value {
    json!({ "type": "array", "items": { "type": "number" }, "unit": "pt", "minItems": 2, "maxItems": 2, "description": "[x, y] in points from the top-left of the displayed page." })
}

/// A rectangle parameter: `{x, y, width, height}` in points from the top-left of the displayed
/// page, y down.
fn rect_param(what: &str) -> Value {
    let n = || json!({ "type": "number", "unit": "pt" });
    json!({
        "type": "object",
        "properties": { "x": n(), "y": n(), "width": n(), "height": n() },
        "required": ["x", "y", "width", "height"],
        "additionalProperties": false,
        "description": format!("{what} {{x, y, width, height}} in points from the top-left of the displayed page (y down)."),
    })
}

fn measure_points() -> Value {
    json!({"type":"array","items":point(),"minItems":1,"maxItems":2048})
}
fn measure_schema() -> Value {
    schema(
        json!({"doc":doc(),"page":{"type":"integer","minimum":1},"points":measure_points(),"label":{"type":"string","maxLength":512},"author":{"type":"string","maxLength":512},"name":name_arg()}),
        &["doc", "page", "points"],
    )
}

/// The author's display name a comment-writing tool takes (`KitCommon` CM-C5).
fn name_arg() -> Value {
    json!({ "type": "string", "description": "The author's display name, written as the comment's author (instead of author when both are given). Without name or author the comment has no author." })
}

/// A colour parameter: the shared colour type in the colour spaces a PDF holds,
/// `{"rgb": "#RRGGBB"}`, `{"gray": g}` or `{"cmyk": [c, m, y, k]}`, written in the one it is given
/// (`comments::colour_value`).
fn color() -> Value {
    let fraction = json!({ "type": "number", "unit": "ratio", "minimum": 0, "maximum": 1 });
    json!({
        "oneOf": [
            { "type": "object", "properties": { "rgb": { "type": "string", "pattern": "^#[0-9A-Fa-f]{6}$" } }, "required": ["rgb"], "additionalProperties": false },
            { "type": "object", "properties": { "gray": fraction }, "required": ["gray"], "additionalProperties": false },
            { "type": "object", "properties": { "cmyk": { "type": "array", "items": fraction, "minItems": 4, "maxItems": 4 } }, "required": ["cmyk"], "additionalProperties": false },
        ],
        "description": "{\"rgb\": \"#RRGGBB\"}, {\"gray\": g} or {\"cmyk\": [c, m, y, k]} (fractions from 0 to 1), as comment.list, link.list and the object model read a colour; it is written in the colour space it is given.",
    })
}

/// A colour parameter whose content the kit writes in RGB: the shared colour type's
/// `{"rgb": "#RRGGBB"}` (`comments::rgb_value`).
fn rgb_color() -> Value {
    json!({
        "type": "object",
        "properties": { "rgb": { "type": "string", "pattern": "^#[0-9A-Fa-f]{6}$" } },
        "required": ["rgb"],
        "additionalProperties": false,
        "description": "{\"rgb\": \"#RRGGBB\"}.",
    })
}

/// A colour parameter that also takes `null` (no colour; leaving it out changes nothing).
fn color_or_none(what: &str) -> Value {
    json!({
        "oneOf": [color(), { "type": "null" }],
        "description": format!("{what}: {{\"rgb\": \"#RRGGBB\"}}, {{\"gray\": g}} or {{\"cmyk\": [c, m, y, k]}}, or null for none."),
    })
}

/// Properties that pick one comment thread: its `id` (from comment.list).
/// Who runs a comment command that changes a comment, as the host names them (KitCommon CM-C12):
/// the editor passes them so the one permission rule applies.
fn caller_author() -> Value {
    json!({ "type": "string", "description": "Who changes the comment: their identity as the host names people. Only its author changes a comment's text, and a person who may only comment changes only their own comments (the person the session serves is matched by their name too)." })
}

/// The display name of who runs a comment command that changes a comment ([`caller_author`]).
fn caller_name() -> Value {
    json!({ "type": "string", "description": "Who changes the comment: their display name, which a comment without an identity is matched by." })
}

fn comment_ref(mut extra: Value) -> Value {
    if let Some(props) = extra.as_object_mut() {
        props.insert("doc".into(), doc());
        props.insert("id".into(), json!({ "type": "string", "description": "The thread's id as comment.list gives it (`thread:…`: its annotation's /NM, or for one without, the id the object model gives it). A reply names no thread." }));
    }
    extra
}

/// The people a comment's text mentions: the shared `kdm.CommentMentions`, `start` and `length` in
/// UTF-16 units of the text (`comments::mentions_param`).
fn mentions(what: &str) -> Value {
    json!({
        "type": "array",
        "description": what,
        "x-khp-type": "kdm.CommentMentions",
        "items": {
            "type": "object",
            "properties": {
                "person": { "type": "string", "minLength": 1, "description": "The person's id, as the host names people." },
                "name": { "type": "string", "minLength": 1, "description": "The person's display name, as the text says it after \"@\"." },
                "start": { "type": "integer", "minimum": 0, "description": "Where \"@\" + name starts in the text, in UTF-16 units (as a JavaScript string counts)." },
                "length": { "type": "integer", "minimum": 1, "description": "The length of \"@\" + name, in UTF-16 units." },
            },
            "required": ["person", "name", "start", "length"],
            "additionalProperties": false,
        },
    })
}

/// A place in the document a comment thread is on (`KitCommon` anchor): the page, and a point on it.
fn anchor() -> Value {
    json!({
        "type": "object",
        "description": "Where the thread is: page (the page number, from 1) and point {x, y} (points from the top-left of the displayed page).",
        "properties": {
            "page": { "type": "string", "description": "The page number, from 1 (\"3\")." },
            "point": { "type": "object", "properties": { "x": { "type": "number" }, "y": { "type": "number" } }, "required": ["x", "y"] },
        },
    })
}

/// One comment of a thread: its id (from comment.list's `comments`); the thread's first when absent.
fn comment_in_thread() -> Value {
    json!({ "type": "string", "description": "One comment of the thread: its id in comment.list's comments (`comment:…`). Default: the thread's first comment." })
}

/// Four sides, the named object `{left, top, right, bottom}` (vocabulary: the one way to write four
/// sides; an array's order would be a guess).
fn sides(what: &str, unit: &str, minimum: f64, maximum: Option<f64>) -> Value {
    let mut n = json!({ "type": "number", "unit": unit, "minimum": minimum });
    if let Some(maximum) = maximum {
        n["maximum"] = json!(maximum);
    }
    // The shared type of four sides by name: points (`office.Sides`), or shares of a picture
    // (`office.Crop`).
    let shared = if unit == "ratio" { "office.Crop" } else { "office.Sides" };
    json!({
        "type": "object",
        "properties": { "left": n.clone(), "top": n.clone(), "right": n.clone(), "bottom": n },
        "required": ["left", "top", "right", "bottom"],
        "additionalProperties": false,
        "description": what,
        "x-khp-type": shared,
    })
}

fn schema(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

struct T {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    read_only: bool,
    destructive: bool,
    command: Option<&'static str>,
}

const fn t(name: &'static str, title: &'static str, description: &'static str) -> T {
    T { name, title, description, read_only: false, destructive: false, command: None }
}

impl T {
    const fn ro(mut self) -> Self {
        self.read_only = true;
        self
    }
    const fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }
    const fn cmd(mut self, id: &'static str) -> Self {
        self.command = Some(id);
        self
    }
    fn with(self, input_schema: Value) -> ToolDef {
        ToolDef {
            name: self.name,
            title: self.title,
            description: self.description,
            input_schema,
            read_only: self.read_only,
            destructive: self.destructive,
            command: self.command,
        }
    }
}

/// Every tool, in a stable order.
pub fn tools() -> Vec<ToolDef> {
    let save_out = json!({ "type": "string", "description": "File to write. Omit to open the result as a new unsaved document instead." });
    let open = json!({ "type": "boolean", "description": "Also open the result as a new document (default: only when out is omitted)." });
    vec![
        t("doc_open", "Open a PDF", "Open a PDF file and return its document id, page count and whether it can be edited.")
            .cmd("file.open")
            .with(schema(json!({ "path": { "type": "string" }, "password": { "type": "string", "description": "User or owner password for encrypted files." } }), &["path"])),
        t("doc_list", "List open documents", "List the open documents with their ids, page counts and unsaved state.").ro().with(schema(json!({}), &[])),
        t(
            "file.properties",
            "Document properties",
            "Reads the file's facts and metadata, or sets its metadata. Without set, answers facts (a list of { label, value } for a person: file size, PDF version, pages, page size, tagged, security, producer, creator and what the document holds), metadata (title, author, subject and keywords, empty strings when absent) and the document's details: metadata, page sizes and labels, bookmarks, annotations, form fields, links, layers, attachments, fonts, security and repair notes. With set, changes the metadata it names as one undo step and answers the new properties.",
        )
        .cmd("file.properties")
        .with(schema(
            json!({
                "doc": doc(),
                "set": {
                    "type": "object",
                    "description": "The metadata to change, each a string: title, author, subject, keywords (as metadata names them). Other keys are refused.",
                    "properties": {
                        "title": { "type": "string" },
                        "author": { "type": "string" },
                        "subject": { "type": "string" },
                        "keywords": { "type": "string" },
                    },
                    "additionalProperties": false,
                },
            }),
            &["doc"],
        )),
        t("doc_close", "Close a document", "Close a document. Fails if it has unsaved changes unless discardChanges is true.")
            .cmd("file.close")
            .with(schema(json!({ "doc": doc(), "discardChanges": { "type": "boolean" } }), &["doc"])),
        t(
            "doc_save",
            "Save a document",
            "Save to its own file (an incremental update, which keeps signatures valid) or to a new path (a full rewrite). The write is atomic. flattenFillSign bakes Fill & Sign text, marks and signatures into the page first and removes those annotations; other comments and form fields stay. Omit it, or pass false, to leave them editable.",
        )
        .destructive()
        .cmd("file.save")
        .with(schema(
            json!({
                "doc": doc(),
                "path": { "type": "string", "description": "Save as this file. Omit to save in place." },
                "full": { "type": "boolean", "description": "Force a full rewrite (or, with false, an incremental update)." },
                "flattenFillSign": { "type": "boolean", "description": "Bake Fill & Sign marks into the page before writing. Default false." }
            }),
            &["doc"],
        )),
        t("doc_set_info", "Set document metadata", "Set a document information entry such as Title, Author, Subject or Keywords. Undoable.")
            .with(schema(json!({ "doc": doc(), "key": { "type": "string" }, "value": { "type": "string" } }), &["doc", "key", "value"])),
        t("page.render", "Render a page", "Render one page to a PNG image (default 96 dpi, at most 600).")
            .ro()
            .with(schema(json!({ "doc": doc(), "page": { "type": "integer", "minimum": 1 }, "dpi": { "type": "number", "minimum": 1, "maximum": 600 } }), &["doc", "page"])),
        t("object.list", "List editable objects", "List existing paragraphs, Image/Form artwork and added content once, with source kind/index references, each one's contentKind (text, image or form) and area ({x, y, width, height} on the displayed page) and document generation. Indexes change when content changes; use generation in object.move to reject stale references.")
            .ro().with(schema(json!({"doc":doc(),"page":{"type":"integer","minimum":1}}), &["doc","page"])),
        t("object.move", "Move objects together", "Atomically translate 1–1000 mixed references from object.list by [dx, dy] in displayed points (right/down). Preserves glyph codes, fonts, image data and relative spacing; success is one undo step. Clipping and vertical text are refused. A bad/stale reference refuses the entire move.")
            .with(schema(json!({"doc":doc(),"page":{"type":"integer","minimum":1},
                "objects":{"type":"array","minItems":1,"maxItems":1000,"uniqueItems":true,"items":{
                    "type":"object","properties":{"kind":{"type":"string","enum":["added","text","image"]},"index":{"type":"integer","minimum":1}},"required":["kind","index"],"additionalProperties":false}},
                "offset":{"type":"array","items":{"type":"number"}, "unit": "pt","minItems":2,"maxItems":2},
                "generation":{"type":"integer","minimum":0,"description":"Use generation returned by object.list to reject a stale selection."}}), &["doc","page","objects","offset"])),
        t("text.extract", "Extract text", "Extract the text of some or all pages, in reading order. With area, only the text inside that rectangle on each page, as Column select takes it: one row per visual line, side-by-side pieces (table cells) separated by a tab.")
            .ro()
            .cmd("edit.column_select")
            .with(schema(
                json!({
                    "doc": doc(), "pages": pages("to extract (default: all)"),
                    "area": rect_param("Column select; a glyph counts when its centre is inside.")
                }),
                &["doc"],
            )),
        t("text.find", "Find text", "Find text (whitespace-normalised; case-insensitive unless matchCase) and return each match with its page and line rectangles in points (origin top-left). With wholeWord, a match may not touch a letter or digit on either side. Signs that look the same find each other, with matchCase too: \u{B5} (micro sign) and \u{3BC} (Greek), \u{2206} (increment) and \u{394}, \u{2126} (ohm) and \u{3A9}.")
            .ro()
            .with(schema(json!({
                "doc": doc(), "text": { "type": "string", "minLength": 1, "description": "The text to find." },
                "limit": { "type": "integer", "minimum": 1, "description": "Maximum matches (default 500)." },
                "matchCase": { "type": "boolean", "default": false, "description": "Match upper and lower case as written." },
                "wholeWord": { "type": "boolean", "default": false, "description": "Only matches with no letter or digit right before or after them (in Chinese, Japanese and Thai, which have no spaces between words, any character boundary counts)." },
                "context": { "type": "integer", "minimum": 0, "maximum": 80, "description": "With each match, up to this many characters of the page's text before it (before) and after it (after), for a list of results." }
            }), &["doc", "text"])),
        t("text.select", "Select text", "Read text and highlight rectangles between inclusive nearest-glyph endpoints in displayed page-local top-left points (rotation and crop already applied). Range selection normalizes direction and page order; intermediate pages are complete. Column selection includes glyph centers inside the rectangle and requires one page. Returns {text,pages:[{page,text,areas}]} (each area {x, y, width, height}), retaining blank pages and joining page text with a newline. Refuses spans over 64 pages, text over 1 MiB UTF-8 including page separators, or over 16384 rectangles; never returns a partial selection. A range end is a point (anchor, focus) or a glyph index (anchorGlyph, focusGlyph, as a previous answer's ends gave it); unit widens both ends to whole words, lines or the page (double, triple and quadruple clicks); step moves the focus end by stepBy glyphs, words or lines on its page (Shift with the arrow keys). With ends, a range answer also gives its ends: {anchor:{page,glyph},head:{page,glyph}}, null on a page without text.")
            .ro()
            .with(schema(json!({
                "doc": doc(), "page": {"type":"integer","minimum":1},
                "endPage": {"type":"integer","minimum":1,"description":"Focus page; defaults to page."},
                "anchor": {"type":"array","items":{"type":"number"}, "unit": "pt","minItems":2,"maxItems":2,"description":"Anchor point; or give anchorGlyph."},
                "focus": {"type":"array","items":{"type":"number"}, "unit": "pt","minItems":2,"maxItems":2,"description":"Focus point; or give focusGlyph."},
                "anchorGlyph": {"type":"integer","minimum":0,"description":"The anchor's glyph index on page, in place of anchor (range only)."},
                "focusGlyph": {"type":"integer","minimum":0,"description":"The focus's glyph index on endPage, in place of focus (range only)."},
                "mode": {"type":"string","enum":["range","column"],"default":"range"},
                "unit": {"type":"string","enum":["glyph","word","line","page"],"default":"glyph","description":"Widen both ends to whole units (range only)."},
                "step": {"type":"integer","default":0,"description":"Move the focus end this many stepBy units on its page, back when negative (range only)."},
                "stepBy": {"type":"string","enum":["glyph","word","line"],"default":"glyph"},
                "ends": {"type":"boolean","default":false,"description":"Also answer where the range's ends are, as glyphs (range only)."}
            }), &["doc","page"])),
        t("page.rotate", "Rotate pages", "Rotate pages by a multiple of 90 degrees (positive is clockwise): the listed pages (default all), filtered by subset (all, even, odd page numbers) and orientation (all, landscape, portrait). Undoable.")
            .cmd("page.rotate")
            .with(schema(
                json!({
                    "doc": doc(), "pages": pages("to rotate (default: all)"), "degrees": { "type": "integer", "unit": "deg" },
                    "subset": { "type": "string", "enum": ["all", "even", "odd"] },
                    "orientation": { "type": "string", "enum": ["all", "landscape", "portrait"] },
                }),
                &["doc", "degrees"],
            )),
        t("page.delete", "Delete pages", "Delete pages. The others keep their labels (page.number renumbers). Undoable until saved.")
            .destructive()
            .cmd("page.delete")
            .with(schema(json!({ "doc": doc(), "pages": pages("to delete") }), &["doc", "pages"])),
        t("page.move", "Move pages", "Move pages so the first of them lands at position `to` (1-based, counted before the move). Every page keeps its label (page.number renumbers). Undoable.").with(schema(
            json!({ "doc": doc(), "pages": pages("to move"), "to": { "type": "integer", "minimum": 1 } }),
            &["doc", "pages", "to"],
        )),
        t("page.insertBlank", "Insert a blank page", "Insert a blank page so it becomes page `at`. Size defaults to the neighbouring page. It has no label, and the others keep theirs (page.number renumbers). Undoable.")
            .cmd("page.insert_blank")
            .with(schema(
                json!({ "doc": doc(), "at": { "type": "integer", "minimum": 1 }, "width": { "type": "number", "unit": "pt" }, "height": { "type": "number", "unit": "pt" } }),
                &["doc", "at"],
            )),
        t("page_insert_file", "Insert pages from a file", "Insert pages of another PDF so the first becomes page `at`. Pages keep their labels, those inserted the ones of their own file. Undoable.")
            .cmd("page.insert")
            .with(schema(json!({ "doc": doc(), "path": { "type": "string" }, "at": { "type": "integer", "minimum": 1 }, "pages": pages("of the source file (default: all)") }), &["doc", "path", "at"])),
        t("page_extract", "Extract pages", "Copy pages into a new PDF (links, bookmarks, fields and layers that belong to them come along). separate: true writes each page as its own file into folder; delete: true removes the pages from this document afterwards (undoable).")
            .cmd("page.extract")
            .with(schema(
                json!({ "doc": doc(), "pages": pages("to extract"), "out": save_out.clone(), "open": open.clone(), "separate": { "type": "boolean" }, "folder": { "type": "string" }, "delete": { "type": "boolean" } }),
                &["doc", "pages"],
            )),
        t("doc_combine", "Combine files", "Combine PDFs, in order, into one (bookmarks are kept under one entry per file). pages optionally chooses each file's pages, in step with paths: a range such as \"1-3, 6\" or null for all pages. passwords, also in step with paths, opens encrypted files (the open password, or the permissions password where a file's security doesn't allow copying pages; null for none). The result is not encrypted. Passwords are never echoed back. groups, also in step with paths, splits a file around others: entries with the same number (they must name the same path) are one file, copied once, so it keeps one bookmark at its first page, its links and its form fields; null for a file of its own. A group uses its first entry's password.")
            .cmd("page.combine")
            .with(schema(
                json!({
                    "paths": { "type": "array", "items": { "type": "string" }, "minItems": 2 },
                    "pages": { "type": "array", "items": { "type": ["string", "null"] } },
                    "passwords": { "type": "array", "items": { "type": ["string", "null"] } },
                    "groups": { "type": "array", "items": { "type": ["integer", "null"], "minimum": 0 } },
                    "out": save_out,
                    "open": open,
                }),
                &["paths"],
            )),
        t("doc_create_multiple", "Create PDF from multiple files", "Convert several files (PDFs, PNG/JPEG/JPEG 2000/TIFF/GIF/BMP images, .txt files) to PDF in one run. mode \"combine\" (default) joins them, in order, into one PDF with a bookmark per file; pages optionally chooses each file's pages, in step with paths (a range such as \"1-3, 6\" or null). mode \"separate\" writes one PDF per file into folder (files that are already PDFs are skipped; existing files are never overwritten) and reports each file's result.")
            .cmd("create.multiple")
            .with(schema(
                json!({
                    "paths": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": kition_pdf_engine::MAX_CREATE_FILES },
                    "mode": { "type": "string", "enum": ["combine", "separate"] },
                    "pages": { "type": "array", "items": { "type": ["string", "null"] } },
                    "out": save_out.clone(),
                    "open": open.clone(),
                    "folder": { "type": "string", "description": "Folder for mode \"separate\"." },
                }),
                &["paths"],
            )),
        t("doc_split", "Split a document", "Split into several files written to folder: every N pages, before given pages, at top-level bookmarks (bookmarks: true; files named after them, repeated titles get -2, -3), or by file size (maxSize, a whole number of bytes). Files are <name>-partK.pdf.")
            .cmd("page.split")
            .with(schema(
                json!({ "doc": doc(), "every": { "type": "integer", "minimum": 1 }, "before": pages("that start a new part"), "bookmarks": { "type": "boolean" }, "maxSize": { "type": "integer", "unit": "byte", "minimum": 1, "description": "The largest size of a part, in bytes." }, "folder": { "type": "string" } }),
                &["doc", "folder"],
            )),
        t(
            "bookmark.list",
            "List bookmarks",
            "The bookmarks in outline order, one page at a time: each with its path (1-based, as the other bookmark tools take it), title, target page (left out when it goes to none) and open state, and its children on the same page. next is the offset of the following page, or null at the end. Bookmarks nested deeper than 33 levels are not listed.",
        )
        .ro()
        .with(schema(
            json!({
                "doc": doc(),
                "offset": { "type": "integer", "minimum": 0, "description": "Where the page starts, counted from 0 (the previous page's next)" },
                "limit": { "type": "integer", "minimum": 1, "maximum": 1000, "description": "Bookmarks in the page (default 100)" }
            }),
            &["doc"],
        )),
        t("bookmark.add", "Add a bookmark", "Add a bookmark that goes to a page, under a parent bookmark (or at the top level), at a position. Undoable.").with(schema(
            json!({ "doc": doc(), "title": { "type": "string", "minLength": 1 }, "page": { "type": "integer", "minimum": 1 }, "parent": path("Parent bookmark (omit for the top level)"), "position": { "type": "integer", "minimum": 1, "description": "1-based position among the parent's children (default: last)." } }),
            &["doc", "title", "page"],
        )),
        t("bookmark.rename", "Rename a bookmark", "Change a bookmark's title. Undoable.")
            .with(schema(json!({ "doc": doc(), "path": path("The bookmark"), "title": { "type": "string", "minLength": 1 } }), &["doc", "path", "title"])),
        t("bookmark.delete", "Delete a bookmark", "Delete a bookmark and the bookmarks under it. Undoable.")
            .destructive()
            .with(schema(json!({ "doc": doc(), "path": path("The bookmark") }), &["doc", "path"])),
        t("bookmark.move", "Move a bookmark", "Move a bookmark (with its children) under another parent, or within its level. Undoable.").with(schema(
            json!({ "doc": doc(), "path": path("The bookmark to move"), "parent": path("New parent (omit for the top level)"), "position": { "type": "integer", "minimum": 1, "description": "1-based position among the new parent's children, counted after the bookmark is removed (default: last)." } }),
            &["doc", "path"],
        )),
        t("bookmark.setPage", "Set a bookmark's page", "Point a bookmark at another page. Undoable.")
            .with(schema(json!({ "doc": doc(), "path": path("The bookmark"), "page": { "type": "integer", "minimum": 1 } }), &["doc", "path", "page"])),
        t(
            "bookmark.addFromStructure",
            "New bookmarks from structure",
            "Make bookmarks from the document's tagged headings (H, H1-H6), nested by level under a new first bookmark titled \"Untitled\". Fails if the document has no tagged headings. Returns the first page of the bookmark tree (see bookmark.list). Undoable.",
        )
        .with(schema(json!({ "doc": doc() }), &["doc"])),
        t("page.number", "Number pages", "Label a range of pages (e.g. i, ii, iii for front matter, or A-1, A-2 for an appendix). Later pages keep their labels. Undoable.").with(schema(
            json!({
                "doc": doc(),
                "from": { "type": "integer", "minimum": 1 },
                "to": { "type": "integer", "minimum": 1 },
                "style": { "type": "string", "enum": ["decimal", "upperRoman", "lowerRoman", "upperAlpha", "lowerAlpha", "none"], "description": "Numbering style (default decimal; none = prefix only)." },
                "prefix": { "type": "string" },
                "start": { "type": "integer", "minimum": 1, "description": "Number of the first page in the range (default 1)." },
            }),
            &["doc", "from", "to"],
        )),
        t("form.listFields", "List form fields", "Every interactive form field: name, label (what a person knows it by), kind (the control: text, checkbox, radio, comboBox, listBox, button, signature, date, image), valueKind (what form.fill takes: text, number, date, boolean, choice, choices, image; none for a button or signature), value (in its value kind: a string, a number, an ISO 8601 date, true/false, an option's value, a list of option values; left out when none), options ({value, label} each), page, frame ({x, y, width, height}, top-left-origin points) and rotation (0, 90, 180 or 270 degrees, clockwise) of its first widget, read-only and required flags, fontSize (0: auto), align (left, center or right, as form.setProps takes it), and widgets: every widget's page, frame, rotation, tab (its place in the document's tab order), appearance (whether it has one to show) and, for check boxes and radio buttons, its export value and whether it is on.")
            .ro()
            .with(schema(json!({ "doc": doc() }), &["doc"])),
        t(
            "form.fill",
            "Fill in form fields",
            "Set several fields at once (one undo step). values maps field names (form.listFields' name, matched exactly) to a value of the field's valueKind: text a string, number a JSON number, date an ISO 8601 date (\"2026-12-18\", shown in the field's format), boolean true/false, choice one option's value, choices a list of option values, image an attachment reference {asset: \"kition-asset:<sha256>\", mime, name?, size?} whose bytes the document holds. Appearances are regenerated so every viewer shows the values. Answers the receipt: entered (the fields written), unmatched (keys that name no field), omitted (fields given no value), requiredEmpty (required fields still empty) and rejected ([{name, reason}], reason wrongKind, notAnOption, locked, noValue, tooLong or missingAsset); a refused value leaves the others to be written. warnings names the characters no font here can draw, which show as \"?\" on the page (their text is kept).",
        )
        .with(schema(json!({ "doc": doc(), "values": { "type": "object", "description": "Field name → value, of the field's valueKind." } }), &["doc", "values"])),
        t("form.reset", "Clear form", "Reset fields to their default values: all of them, or only those listed. Undoable.")
            .destructive()
            .with(schema(json!({ "doc": doc(), "fields": { "type": "array", "items": { "type": "string" } } }), &["doc"])),
        t(
            "form.addField",
            "Prepare form: add a field",
            "Add a form field on a page. kind: text, date, checkbox, radio, comboBox, listBox, button, image (a picture placeholder; fill it with form.fill), signature. frame {x, y, width, height} in points from the top-left of the displayed page. name defaults to the next free name (Text1, Check Box1, Group1, Dropdown1, List Box1, Button1, Image1, Signature1, Date1). A radio button takes the name of its group, group (Group1 and so on when left out): it joins the group of that name or begins it, with the export value export; leave name out. Returns the field's name. warnings names the characters no font here can draw, which show as \"?\" on the page (their text is kept). Undoable.",
        )
        .with(schema(
            json!({
                "doc": doc(),
                "page": { "type": "integer", "minimum": 1 },
                "kind": { "type": "string", "enum": ["text", "date", "checkbox", "radio", "comboBox", "listBox", "button", "image", "signature"] },
                "frame": rect_param("The field's widget."),
                "name": { "type": "string" },
                "multiline": { "type": "boolean" },
                "group": { "type": "string", "description": "A radio button's group: the one to join, or the name of a new one." },
                "export": { "type": "string", "description": "Radio button export value (default Choice1)." },
                "options": { "type": "array", "items": { "type": "object", "properties": { "value": { "type": "string" }, "label": { "type": "string" } }, "required": ["value", "label"], "additionalProperties": false }, "description": "Combo box / list box items: each {value, label} (its export value and the text it shows, as form.listFields reads them)." },
                "editable": { "type": "boolean", "description": "Combo box accepts typed text." },
                "multiSelect": { "type": "boolean" },
                "caption": { "type": "string", "description": "Button label." },
            }),
            &["doc", "page", "kind", "frame"],
        )),
        t("stamp_custom", "Add a custom stamp", "Stamp a picture: a PDF page (filePage, default 1) or an image file, centred at at [x, y] (points from the top-left of the displayed page) at its natural size, at most 200 pt. name labels it (default: the file name). Undoable.")
            .cmd("comment.stamp")
            .with(schema(
                json!({
                    "doc": doc(),
                    "page": { "type": "integer", "minimum": 1 },
                    "path": { "type": "string" },
                    "at": { "type": "array", "items": { "type": "number" }, "unit": "pt", "minItems": 2, "maxItems": 2 },
                    "filePage": { "type": "integer", "minimum": 1 },
                    "name": { "type": "string" },
                    "author": { "type": "string" },
                }),
                &["doc", "page", "path", "at"],
            )),
        t("form_set_image", "Set an image field's picture", "Show an image file (PNG, JPEG, TIFF, GIF or BMP) in an image field or button, scaled to fit and centred (what clicking an image field does). Undoable.")
            .with(schema(json!({ "doc": doc(), "field": { "type": "string" }, "path": { "type": "string" } }), &["doc", "field", "path"])),
        t(
            "form.setProps",
            "Field properties",
            "Change field properties: give field for one field, or fields for a list of unique field names (1–1000). A bulk change is atomic and one Undo step; an invalid or locked field leaves every field unchanged. Only the given properties change, and partial appearance changes preserve each field's other colours and font. name (rename), frame (position and size) and rotation require a single field. General and Options: label, readOnly, required, multiline, maxLength (0 = no limit), options (combo box and list box items), fontSize (0 = auto), format, validate, calculate (the standard AF rules). Options: align (left, center, right), default (Reset form's value; check boxes/radio buttons use their on state, \"\" for off), flags { scroll, richText, password, fileSelect, spellCheck, comb (needs maxLength), sort, editable, multiSelect, commitImmediately }, checkStyle (check boxes/radio buttons: check, circle, cross, diamond, square, star). rotation is 0, 90, 180 or 270 degrees, clockwise, and swaps width/height when the axis changes. warnings names the characters no font here can draw, which show as \"?\" on the page (their text is kept). Undoable.",
        )
        .with({
            let mut input = schema(
            json!({
                "doc": doc(),
                "field": { "type": "string", "description": "The field's current name." },
                "fields": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 1000, "uniqueItems": true, "description": "Apply the same changes to these fields in one atomic edit. Use either field or fields." },
                "name": { "type": "string" },
                "label": { "type": "string", "description": "What a person knows the field by (its alternate name, which viewers also show as its tooltip)." },
                "readOnly": { "type": "boolean" },
                "required": { "type": "boolean" },
                "multiline": { "type": "boolean" },
                "maxLength": { "type": "integer", "minimum": 0 },
                "options": { "type": "array", "items": { "type": "object", "properties": { "value": { "type": "string" }, "label": { "type": "string" } }, "required": ["value", "label"], "additionalProperties": false }, "description": "Combo box / list box items: each {value, label} (its export value and the text it shows, as form.listFields reads them)." },
                "align": { "type": "string", "enum": ["left", "center", "right"] },
                "locked": { "type": "boolean", "description": "Lock the field's properties (only unlocking is accepted while locked)." },
                "default": { "type": "string" },
                "checkStyle": { "type": "string", "enum": ["check", "circle", "cross", "diamond", "square", "star"], "description": "Check boxes and radio buttons: the mark shown when on." },
                "flags": { "type": "object", "additionalProperties": { "type": "boolean" } },
                "fontSize": { "type": "number", "unit": "pt", "minimum": 0 },
                "frame": rect_param("Move/resize the field's widget."),
                "rotation": { "type": "integer", "unit": "deg", "enum": [0, 90, 180, 270], "description": "Widget rotation in degrees, clockwise, as form.listFields reads it. Changing between horizontal and vertical swaps the rectangle around its center." },
                "appearance": { "type": "object", "description": "Appearance tab: border, fill, textColor ({\"rgb\": \"#RRGGBB\"}, or null for none), width (0–12 points; 1 thin, 2 medium, 3 thick), style (solid, dashed, beveled, inset, underline), font (helvetica, times, courier)." },
                "format": { "oneOf": [{
                    "type": "object",
                    "description": "{kind, …} with only the members its kind takes",
                    "properties": {
                        "kind": { "type": "string", "enum": ["number", "percent", "date", "time", "zip", "zip4", "phone", "ssn", "mask"] },
                        "decimals": { "type": "integer", "minimum": 0, "maximum": 255 },
                        "separator": { "type": "integer", "minimum": 0, "maximum": 4 },
                        "negative": { "type": "integer", "minimum": 0, "maximum": 3 },
                        "currency": { "type": "string" },
                        "currencyAfter": { "type": "boolean" },
                        "pattern": { "type": "string" },
                        "mask": { "type": "string" }
                    },
                    "required": ["kind"],
                    "additionalProperties": false
                }, { "type": "null" }], "description": "Format tab: {\"kind\": \"number\", \"decimals\": 2, \"currency\": \"$\", \"separator\": 0-4, \"negative\": 0-3}, {\"kind\": \"percent\"}, {\"kind\": \"date\"|\"time\", \"pattern\": \"mm/dd/yyyy\"|\"HH:MM\"} (the file's own letters: m is the month, M the minute), {\"kind\": \"zip\"|\"zip4\"|\"phone\"|\"ssn\"}, {\"kind\": \"mask\", \"mask\": \"AA-9999\"}, or null to remove it." },
                "validate": { "oneOf": [{
                    "type": "object",
                    "description": "{min?, max?}, at least one a number",
                    "properties": {
                        "min": { "oneOf": [{ "type": "number" }, { "type": "null" }] },
                        "max": { "oneOf": [{ "type": "number" }, { "type": "null" }] }
                    },
                    "additionalProperties": false
                }, { "type": "null" }], "description": "Validate tab: {\"min\": 0, \"max\": 100} (either may be left out or null), or null to remove it." },
                "calculate": { "oneOf": [{
                    "type": "object",
                    "description": "{operation, fields}",
                    "properties": {
                        "operation": { "type": "string", "enum": ["sum", "product", "average", "minimum", "maximum"] },
                        "fields": { "type": "array", "items": { "type": "string" }, "minItems": 1 }
                    },
                    "required": ["operation", "fields"],
                    "additionalProperties": false
                }, {
                    "type": "object",
                    "description": "{notation}",
                    "properties": { "notation": { "type": "string" } },
                    "required": ["notation"],
                    "additionalProperties": false
                }, { "type": "null" }], "description": "Calculate tab: {\"operation\": \"sum\"|\"product\"|\"average\"|\"minimum\"|\"maximum\", \"fields\": [\"a\", \"b\"]}, {\"notation\": \"Price * Qty\"} (simplified field notation), or null to remove it. fields are the names form.listFields reads." },
            }),
            &["doc"],
        );
            input["oneOf"] = json!([{ "required": ["field"] }, { "required": ["fields"] }]);
            input
        }),
        t("form.setTabOrder", "Set the tab order", "Set the tab order of pages (default all): row (top to bottom, left to right), column, structure, or annotations (unspecified). Or order tabs manually: `field` with `move` earlier|later moves that field one place on its page. Returns the resulting order of fields. Undoable.")
            .with(schema(
                json!({ "doc": doc(), "order": { "type": "string", "enum": ["row", "column", "structure", "annotations"] }, "pages": pages("to set (default: all)"), "field": { "type": "string" }, "move": { "type": "string", "enum": ["earlier", "later"] } }),
                &["doc"],
            )),
        t("doc_export_data", "Export comments or form data", "Write comments and/or form data to path; the extension picks the format: .xfdf or .fdf (comments and/or fields), .xml, .csv or .txt (form data). what: all (default), comments, fields.")
            .destructive()
            .with(schema(json!({ "doc": doc(), "path": { "type": "string" }, "what": { "type": "string", "enum": ["all", "comments", "fields"] } }), &["doc", "path"])),
        t("doc_import_data", "Import comments or form data", "Import comments and/or field values from an XFDF, FDF, XML, CSV or tab-delimited text file (detected from its content). Comments with the same name are replaced; values go through the form's formats and validation. Undoable.")
            .with(schema(json!({ "doc": doc(), "path": { "type": "string" } }), &["doc", "path"])),
        t("form.deleteField", "Delete a field", "Delete a form field and all its widgets. Undoable.")
            .destructive()
            .with(schema(json!({ "doc": doc(), "field": { "type": "string" } }), &["doc", "field"])),
        t(
            "redaction.mark",
            "Mark for redaction",
            "Mark content for redaction (nothing is removed until redaction.apply). One of: frame {x, y, width, height} (points from the top-left of the displayed page) with page; quads (selected text: one mark over its lines, each [x1, y1, x2, y2, x3, y3, x4, y4], the corners upper-left, upper-right, lower-left, lower-right in the same space, as comment.add takes quads) with page; find (text, every match); words (a list of words or phrases, every match of each; the result's matchedWords says how many marks each made); pattern (phone, email, creditCard, ssn, date: every match, the Search & Redact patterns); wholePages: true. find, words, pattern and wholePages work on pages (default all). find and words mark a sign with the one that looks the same too: \u{B5} (micro sign) with \u{3BC} (Greek), \u{2206} (increment) with \u{394}, \u{2126} (ohm) with \u{3A9}. overlay: text shown on the box once applied, or codeSet (foia: U.S. FOIA (b)(1)(A)…(b)(9); privacyAct: U.S. Privacy Act (d)(5), (j)(1)…(k)(7)) with codes, shown as \"(b)(6), (b)(7)(C)\"; fill: box colour (default black). Undoable.",
        )
        .with(schema(
            json!({
                "doc": doc(),
                "page": { "type": "integer", "minimum": 1 },
                "frame": rect_param("The area to mark."),
                "quads": { "type": "array", "items": { "type": "array", "items": { "type": "number" }, "unit": "pt", "minItems": 8, "maxItems": 8 }, "minItems": 1, "maxItems": 4096 },
                "find": { "type": "string", "minLength": 1 },
                "words": { "type": "array", "items": { "type": "string", "minLength": 1 }, "minItems": 1, "maxItems": 1000 },
                "pattern": { "type": "string", "enum": ["phone", "email", "creditCard", "ssn", "date"] },
                "wholePages": { "type": "boolean" },
                "pages": pages("to search or mark (default: all)"),
                "overlay": { "type": "string" },
                "codeSet": { "type": "string", "enum": ["foia", "privacyAct"] },
                "codes": { "type": "array", "items": { "type": "string" }, "minItems": 1, "description": "Redaction codes from codeSet, e.g. [\"(b)(6)\"]." },
                "fill": color(),
                "author": { "type": "string" },
                "name": name_arg(),
            }),
            &["doc"],
        )),
        t(
            "redaction.apply",
            "Apply redactions",
            "Apply the redaction marks (all, or those on pages): text, images, vectors, comments and form fields under them are removed for good and boxes are drawn in their place. A verification pass fails the operation if anything readable remains, and so does a mark on a line of text whose widths the file does not give. In an XFA form (`xfa` of file.inspect), a mark on the form also removes the form's XFA data from the whole file, which the answer says in `warnings`: the document becomes an ordinary PDF form. Undoable until saved; the saved file no longer contains the content.",
        )
        .destructive()
        .with(schema(json!({ "doc": doc(), "pages": pages("whose marks to apply (default: all)") }), &["doc"])),
        t("redaction.clear", "Remove redaction marks", "Remove every redaction mark without applying it. Undoable.")
            .destructive()
            .with(schema(json!({ "doc": doc() }), &["doc"])),
        t(
            "file.getHiddenInfo",
            "Find hidden information",
            "What Remove Hidden Information would remove, by category (metadata, attachments, comments, formFields, hiddenText, hiddenLayers, bookmarks, linksActionsScripts, privateData) with counts, and earlierRevisions: how many earlier versions of the document its file holds once saved as it is now, each with what was changed or deleted after it (null when that is not known, as the file's index had to be rebuilt). file.removeHidden removes those too. notRemovableReason says why it would be refused (a signed document, security settings that allow no changes), and is null when it would not.",
        )
        .ro()
        .with(schema(json!({ "doc": doc() }), &["doc"])),
        t(
            "file.removeHidden",
            "Remove hidden information / Sanitize",
            "Remove the listed categories (see file.getHiddenInfo), or every category when none are listed (Sanitize Document). Form fields are flattened so their values stay visible (refused as file.flatten is while one shows \"?\" for a character of its value). The next save rewrites the whole file, without its earlier versions. Undoable until saved.",
        )
        .destructive()
        .with(schema(
            json!({
                "doc": doc(),
                "categories": { "type": "array", "items": { "type": "string", "enum": ["metadata", "attachments", "comments", "formFields", "hiddenText", "hiddenLayers", "bookmarks", "linksActionsScripts", "privateData"] } },
            }),
            &["doc"],
        )),
        t("printers", "List printers", "The printers the system's print spooler knows (CUPS on macOS and Linux), with the default marked.").ro().with(schema(json!({}), &[])),
        t("printer_options", "List printer options", "A printer driver's own job options (CUPS: from its PPD), such as the paper tray, paper type or finishing: key, label, group, default and choices. Pass chosen values to doc_print as options. Empty on Windows, where the driver's preferences window holds them.")
            .ro()
            .with(schema(json!({ "printer": { "type": "string" } }), &["printer"])),
        t(
            "doc_print",
            "Print",
            "Print with the Print dialog's options, or save the print-ready PDF. pages: a range such as \"1-3, 6, 9-\" (page labels allowed; default all); subset odd/even; reverse. layout: fit (default), actual, shrink, custom (scale %), multiple (perSheet 2/4/6/9/16, order, border, autoRotate; cutStack order arranges single-sided sheets for cutting into piles and stacking left to right, top to bottom, keeping sheet order within each pile; duplex must be off), booklet (bookletSubset both/front/back, binding left/right), poster (scale %, overlap pt, cutMarks). orientation auto/portrait/landscape; commentsAndForms document / documentAndMarkups (default) / documentAndStamps / formFieldsOnly; paper Letter/Legal/Tabloid/A3/A4/A5. Then path (save) or printer (a name or \"default\") with copies, collate, duplex off/longEdge/shortEdge, grayscale, and options (driver options from printer_options, CUPS).",
        )
        .with(schema(
            json!({
                "doc": doc(),
                "pages": { "type": "string" },
                "subset": { "type": "string", "enum": ["all", "odd", "even"] },
                "reverse": { "type": "boolean" },
                "layout": { "type": "string", "enum": ["fit", "actual", "shrink", "custom", "multiple", "booklet", "poster"] },
                "scale": { "type": "number", "exclusiveMinimum": 0 },
                "perSheet": { "type": "integer", "minimum": 1, "maximum": 256 },
                "order": { "type": "string", "enum": ["horizontal", "horizontalReversed", "vertical", "verticalReversed", "cutStack"] },
                "border": { "type": "boolean" },
                "autoRotate": { "type": "boolean" },
                "bookletSubset": { "type": "string", "enum": ["both", "front", "back"] },
                "binding": { "type": "string", "enum": ["left", "right"] },
                "overlap": { "type": "number", "minimum": 0 },
                "cutMarks": { "type": "boolean" },
                "orientation": { "type": "string", "enum": ["auto", "portrait", "landscape"] },
                "commentsAndForms": { "type": "string", "enum": ["document", "documentAndMarkups", "documentAndStamps", "formFieldsOnly"] },
                "paper": { "type": "string" },
                "path": { "type": "string" },
                "printer": { "type": "string" },
                "copies": { "type": "integer", "minimum": 1, "maximum": 999 },
                "collate": { "type": "boolean" },
                "duplex": { "type": "string", "enum": ["off", "longEdge", "shortEdge"] },
                "grayscale": { "type": "boolean" },
                "options": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Printer driver options from printer_options: key → choice value." },
            }),
            &["doc"],
        )),
        t("content.list", "List added content", "Text and images added with page.addText/page_add_image (or Edit a PDF ▸ Add content), per page with a 1-based index, kind (text or image), frame ({x, y, width, height}, points from the top-left of the page), the text's fontFamily, fontSize, bold and italic, and an image's rotation (degrees, clockwise).")
            .ro()
            .with(schema(json!({ "doc": doc() }), &["doc"])),
        t(
            "page.addText",
            "Add text to a page",
            "Add text as page content (not a comment). Place it with at [x, y] (top-left, points from the top-left of the displayed page) and width (wrap width, default 200), or frame. Newlines start new lines; long lines wrap. Style: fontFamily helvetica/times/courier a document font's family (kition-resources, or one the host added, such as Lora) or a font installed on this computer, fontSize, bold, italic, color ({\"rgb\": \"#RRGGBB\"}), align left/center/right. Characters the standard fonts lack (Chinese, Japanese) are drawn from a document font that has them; the standard families are drawn from Arimo, Tinos and Cousine when the host added them, so the page embeds every font it uses. It stays editable with content.set. Undoable.",
        )
        .cmd("edit.text")
        .with(schema(
            json!({
                "doc": doc(), "page": { "type": "integer", "minimum": 1 }, "text": { "type": "string", "minLength": 1 },
                "at": { "type": "array", "items": { "type": "number" }, "unit": "pt", "minItems": 2, "maxItems": 2 },
                "width": { "type": "number", "unit": "pt", "exclusiveMinimum": 0 },
                "frame": rect_param("The text box."),
                "fontFamily": { "type": "string", "description": "helvetica, times, courier, a document font's family name, or a font installed on this computer by any of its names." }, "fontSize": { "type": "number", "unit": "pt", "minimum": 1, "maximum": 500 },
                "bold": { "type": "boolean" }, "italic": { "type": "boolean" }, "color": rgb_color(),
                "align": { "type": "string", "enum": ["left", "center", "right", "justify"] },
            }),
            &["doc", "page", "text"],
        )),
        t(
            "page_add_image",
            "Add an image to a page",
            "Add an image file (PNG, JPEG, TIFF, GIF, BMP) as page content: in frame (points from the top-left of the page), or centred at its natural size (shrunk to fit). Undoable; movable with content.set.",
        )
        .cmd("edit.image")
        .with(schema(
            json!({ "doc": doc(), "page": { "type": "integer", "minimum": 1 }, "path": { "type": "string" }, "frame": rect_param("Where the image goes.") }),
            &["doc", "page", "path"],
        )),
        t("content.set", "Edit added content", "Move/resize (frame), retype (text) or restyle (fontFamily, fontSize, bold, italic, color, align) an added item (page, index from content.list). Images: rotation (0, 90, 180 or 270 degrees, clockwise, as content.list reads it), flipH / flipV (whether it is mirrored, as content.list reads it), crop {left, top, right, bottom} as fractions trimmed, image (a file that replaces the picture). Undoable.")
            .with(schema(
                json!({
                    "doc": doc(), "page": { "type": "integer", "minimum": 1 }, "index": { "type": "integer", "minimum": 1 },
                    "frame": rect_param("Move/resize the item."), "text": { "type": "string" },
                    "fontFamily": { "type": "string", "description": "helvetica, times, courier, a document font's family name, or a font installed on this computer by any of its names." }, "fontSize": { "type": "number", "unit": "pt", "minimum": 1, "maximum": 500 },
                    "bold": { "type": "boolean" }, "italic": { "type": "boolean" }, "color": rgb_color(),
                    "align": { "type": "string", "enum": ["left", "center", "right", "justify"] },
                    "rotation": { "type": "integer", "unit": "deg", "enum": [0, 90, 180, 270], "description": "How far the image is turned, clockwise, as content.list reads it." }, "flipH": { "type": "boolean", "description": "Whether the image is mirrored left to right, as content.list reads it." }, "flipV": { "type": "boolean", "description": "Whether the image is mirrored top to bottom, as content.list reads it." },
                    "crop": sides("Images: the share of the picture trimmed from each side {left, top, right, bottom}, from 0 to 0.45, as the picture is upright.", "ratio", 0.0, Some(kition_pdf_engine::AddedImage::MOST_CROPPED)),
                    "image": { "type": "string", "description": "Replace the picture with this file." },
                }),
                &["doc", "page", "index"],
            )),
        t("content.delete", "Delete added content", "Delete an added item (page, index from content.list). Undoable.")
            .destructive()
            .with(schema(json!({ "doc": doc(), "page": { "type": "integer", "minimum": 1 }, "index": { "type": "integer", "minimum": 1 } }), &["doc", "page", "index"])),
        t("link.list", "List links", "Every link: page, 1-based index (for link.edit/link.delete), frame ({x, y, width, height}, points from the top-left of the page), border (true when the link draws its border), color (the border colour in the colour space the file writes it in, as link.edit takes it) and where it goes (url or toPage).")
            .ro()
            .with(schema(json!({ "doc": doc() }), &["doc"])),
        t("link.add", "Add a link", "Add a link over frame on page that opens url or goes to toPage. Appearance: border (true draws the rectangle), color, width 1-3, highlight none/invert/outline/inset. Undoable.")
            .cmd("edit.link")
            .with(schema(
                json!({
                    "doc": doc(), "page": { "type": "integer", "minimum": 1 }, "frame": rect_param("The link's clickable area."),
                    "url": { "type": "string" }, "toPage": { "type": "integer", "minimum": 1 },
                    "border": { "type": "boolean" }, "color": color(), "width": { "type": "number", "unit": "pt" }, "highlight": { "type": "string", "enum": ["none", "invert", "outline", "inset"] },
                }),
                &["doc", "page", "frame"],
            )),
        t("link.edit", "Edit a link", "Change a link's frame, destination (url or toPage) or appearance. Undoable.")
            .with(schema(
                json!({
                    "doc": doc(), "page": { "type": "integer", "minimum": 1 }, "index": { "type": "integer", "minimum": 1 },
                    "frame": rect_param("Move/resize the link."),
                    "url": { "type": "string" }, "toPage": { "type": "integer", "minimum": 1 },
                    "border": { "type": "boolean" }, "color": color(), "width": { "type": "number", "unit": "pt" }, "highlight": { "type": "string", "enum": ["none", "invert", "outline", "inset"] },
                }),
                &["doc", "page", "index"],
            )),
        t("link.delete", "Delete a link", "Delete one link (page, index from link.list). Undoable.")
            .destructive()
            .with(schema(json!({ "doc": doc(), "page": { "type": "integer", "minimum": 1 }, "index": { "type": "integer", "minimum": 1 } }), &["doc", "page", "index"])),
        t("link.addFromUrls", "Create links from URLs", "Find web addresses (http://, https://, www.) in the text of every page and make them clickable links. Returns the URLs. Undoable.")
            .cmd("edit.links_from_urls")
            .with(schema(json!({ "doc": doc() }), &["doc"])),
        t("link.removeAll", "Remove all links", "Remove every link in the document. Undoable.")
            .destructive()
            .cmd("edit.remove_links")
            .with(schema(json!({ "doc": doc() }), &["doc"])),
        t("measure.distance", "Measure distance", "Add an undoable two-point distance annotation using the scale of the first point's viewport.")
            .cmd("measure.distance").with(measure_schema()),
        t("measure.perimeter", "Measure perimeter", "Add an undoable connected-line length annotation. To include a closing edge, repeat the first point at the end.")
            .cmd("measure.perimeter").with(measure_schema()),
        t("measure.area", "Measure area", "Add an undoable area annotation from a simple polygon. The last edge closes automatically.")
            .cmd("measure.area").with(measure_schema()),
        t("measure.getInfo", "Read a measurement", "Calculate a live distance, perimeter or area, deltas, angle and scale without adding an annotation. Incomplete paths are allowed.")
            .ro().cmd("measure.info").with(schema(json!({"doc":doc(),"page":{"type":"integer","minimum":1},"points":measure_points(),"kind":{"type":"string","enum":["distance","perimeter","area"]}}), &["doc","page","points"])),
        t("measure.list", "List measurements", "Saved measurement annotations with calculated values, scale and vertices in display coordinates. Measurements with unsupported imported formats (compound or fractional units, non-rectilinear scales) or invalid geometry are listed under unsupported with a reason.")
            .ro().with(schema(json!({"doc":doc(),"page":{"type":"integer","minimum":1}}), &["doc"])),
        t("measure.setScale", "Set a measurement scale", "Set the scale of a rectangle of the page (frame) with unitsPerPoint, or with two calibration points and their real-world distance. Existing measurements retain their original scales. measure.getInfo reads the scale at a point. Undoable.")
            .cmd("measure.scale").with(schema(json!({"doc":doc(),"page":{"type":"integer","minimum":1},"at":{"type":"array","items":{"type":"number"},"unit":"pt","minItems":2,"maxItems":2,"description":"Without unitsPerPoint and points: answer the scale at this point and set none, [x, y] in points from the top-left of the displayed page."},"frame": rect_param("The viewport the scale applies to (default: the whole page)."),"name":{"type":"string"},"unit":{"type":"string"},"precision":{"type":"integer","minimum":0,"maximum":6},"unitsPerPoint":{"type":"number","exclusiveMinimum":0},"points":measure_points(),"distance":{"type":"number","exclusiveMinimum":0}}), &["doc","page"])),
        t("measure.setSnap", "Snap a measurement vertex", "Snap a point to vector paths, endpoints, midpoints or intersections. Coordinates and tolerance are in display points. Bounded extraction reports truncated geometry.")
            .ro().cmd("measure.snap").with(schema(json!({"doc":doc(),"page":{"type":"integer","minimum":1},"at":point(),"tolerance":{"type":"number","minimum":0,"maximum":10000},"endpoints":{"type":"boolean"},"midpoints":{"type":"boolean"},"intersections":{"type":"boolean"},"paths":{"type":"boolean"}}), &["doc","page","at"])),
        t("measure_export", "Export measurements as CSV", "Atomically write saved measurement values, labels, authors and scale ratios as spreadsheet-safe CSV. Returns how many unsupported measurements were left out.")
            .cmd("measure.export").with(schema(json!({"doc":doc(),"out":path_arg()}), &["doc","out"])),
        t("comment.list", "List comments", "Every comment thread (an annotation other than links, form widgets, pop-ups and replies) in document order: its id (`thread:…`, which the comment commands take as `id`), anchor { page, point, label, quote } (page as a string, point the top-left of its rectangle, quote the text a highlight, underline, strikeout or squiggly line marks, read from the page under it: at most 200 characters, left out when it marks no text), resolved (its review state is accepted, rejected, cancelled or completed), comments (the thread's first comment, then its replies, each with id, author, name, body, created: ISO 8601 UTC, empty when the file gives no date, and mentions: the people the body mentions, [{person, name, start, length}] in UTF-16 units of the body, left out when none), and this kit's own page, index, kind (the word comment.add takes: note, highlight, rectangle, oval, arrow, textbox, callout, cloud, replace…; redaction for a redaction mark), frame ({x, y, width, height}), areas (one page-local rectangle per visible text markup quad), color (a text box's text colour, else the annotation's) and fill (a rectangle's, oval's or polygon's interior), each one object told apart by its member in the colour space the file writes it in: {\"rgb\": \"#RRGGBB\"}, {\"gray\": g} or {\"cmyk\": [c, m, y, k]} with fractions from 0 to 1, as comment.edit takes them, reviewState (none, accepted, rejected, cancelled or completed; left out when no reply set one), marked and locked. A member the thread does not have is left out.")
            .ro()
            .with(schema(
                json!({
                    "doc": doc(),
                    "page": { "type": "integer", "minimum": 1, "description": "Only this page." },
                    "resolved": { "type": "boolean", "description": "Only resolved threads (true) or only open ones (false). Default: both." },
                    "author": { "type": "string", "description": "Only threads with a comment by this author." },
                }),
                &["doc"],
            )),
        t(
            "comment.add",
            "New Comment",
            "Start a comment thread: by default a note (kind note) with `body` at `anchor` { page, point }; `page` and `at` say the same. `mentions` are the people `body` mentions, each where it says \"@\" + their name. kind picks another kind of markup this kit makes. Geometry is in points with the origin at the top-left of the displayed page, y down (as in page.render images at 72 dpi and text.find areas). \
             note: `at` [x, y] (icon top-left). stamp: `at` [x, y] (its centre) and `stamp`: approved, completed, confidential, draft, final, forComment, forPublicRelease, informationOnly, notApproved, notForPublicRelease, preliminaryResults, void, accepted, initialHere, rejected, signHere, witness; dynamic: true for the dynamic approved/confidential/received/reviewed/revised stamps with a By … at … line. highlight/underline/strikeout/squiggly: `find` (text on the page to mark; every match with all: true) or `quads`. \
             rectangle/oval/textbox: `frame` {x, y, width, height}. line/arrow: `from`, `to`. Optional `endings` (two names: start, end) for a line, arrow or polyline, or one name for a callout: none, square, circle, diamond, openArrow, closedArrow, butt, reverseOpenArrow, reverseClosedArrow, slash. An arrow without endings is none then openArrow. ink: `strokes` [[[x, y], …], …]. \
             polygon/cloud/polyline (connected lines): `points` [[x, y], …]. callout: `frame` (its text box), `to` (the point the arrow touches), optional `knee` (where the leader bends before it runs into the side of the box facing it; outside the box, else placed for you). caret (inserted text): `at`, the insertion point on the baseline. replace (Replace Text): `find` or `quads` like highlight, `body` the replacement. attachment: `path` (the file), `at`, optional `icon` (pushPin, paperclip, graph, tag). warnings names the characters no font here can draw, which show as \"?\" on the page (their text is kept). Undoable.",
        )
        .with(schema(
            json!({
                "doc": doc(),
                "anchor": anchor(),
                "page": { "type": "integer", "minimum": 1, "description": "The page (from 1), instead of anchor's." },
                "kind": { "type": "string", "default": "note", "enum": ["note", "highlight", "underline", "strikeout", "squiggly", "replace", "rectangle", "oval", "line", "arrow", "ink", "textbox", "stamp", "polygon", "cloud", "polyline", "callout", "caret", "attachment"] },
                "path": { "type": "string", "description": "attachment: the file to attach." },
                "points": { "type": "array", "items": point(), "minItems": 2 },
                "knee": point(),
                "body": { "type": "string", "description": "The comment's text (what a text box shows)." },
                "mentions": mentions("The people the text mentions, each where the body says \"@\" + their name; refused otherwise. Not for replace."),
                "author": { "type": "string" },
                "name": name_arg(),
                "at": point(),
                "frame": rect_param("rectangle, oval, textbox; callout: its text box."),
                "from": point(),
                "to": point(),
                "find": { "type": "string", "description": "Text on the page to mark up (case-insensitive)." },
                "all": { "type": "boolean", "description": "Mark every match of `find` on the page, not just the first." },
                "quads": { "type": "array", "items": { "type": "array", "items": { "type": "number" }, "unit": "pt", "minItems": 8, "maxItems": 8 } },
                "stamp": { "type": "string" },
                "dynamic": { "type": "boolean" },
                "strokes": { "type": "array", "items": { "type": "array", "items": point() } },
                "icon": { "type": "string", "description": "note: comment, note, help, insert, key, newParagraph, paragraph; attachment: pushPin, paperclip, graph, tag." },
                "color": color(),
                "fill": color(),
                "opacity": { "type": "number", "unit": "ratio", "minimum": 0, "maximum": 1 },
                "width": { "type": "number", "unit": "pt", "minimum": 0, "description": "Line width." },
                "endings": { "type": "array", "items": { "type": "string", "enum": ["none", "square", "circle", "diamond", "openArrow", "closedArrow", "butt", "reverseOpenArrow", "reverseClosedArrow", "slash"] }, "minItems": 1, "maxItems": 2, "description": "Line endings. Two names (start, end) for a line, arrow or polyline; one name for a callout." },
                "fontSize": { "type": "number", "unit": "pt", "exclusiveMinimum": 0 },
            }),
            &["doc"],
        )),
        t("comment.reply", "Reply to a comment", "Add a reply to a thread (`comment`: to one of its comments, else to its first); answers the reply's id. `mentions` are the people the body mentions. Undoable.").with(schema(
            comment_ref(json!({
                "comment": comment_in_thread(),
                "body": { "type": "string", "minLength": 1 },
                "mentions": mentions("The people the reply mentions, each where the body says \"@\" + their name; refused otherwise."),
                "author": { "type": "string" },
                "name": name_arg(),
            })),
            &["doc", "id", "body"],
        )),
        t("comment.resolve", "Resolve a comment", "Resolve a thread (resolved true, the default) or reopen it (false). Resolving records the review state completed, unless the thread already has a resolving state (accepted, rejected, cancelled, completed); reopening records none. Undoable.").with(schema(
            comment_ref(json!({ "resolved": { "type": "boolean", "default": true }, "author": { "type": "string" }, "name": name_arg() })),
            &["doc", "id"],
        )),
        t("comment.setReviewState", "Set a comment's review state", "Set a thread's review state (none, accepted, rejected, cancelled, completed), recorded as a state reply. accepted, rejected, cancelled and completed resolve the thread. Undoable.").with(schema(
            comment_ref(json!({ "reviewState": { "type": "string", "enum": ["none", "accepted", "rejected", "cancelled", "completed"] }, "author": { "type": "string" }, "name": name_arg() })),
            &["doc", "id", "reviewState"],
        )),
        t("signature.list", "List and validate signatures", "Every signature field with its validation: status (valid, unknown = intact but the signer isn't trusted, invalid, unsigned), signer and certificate, date, reason, location, certification level, page and area, the revision it covers and changes made after signing (none, allowed, disallowed), each with an explanation.")
            .ro()
            .with(schema(json!({ "doc": doc() }), &["doc"])),
        t("sign_id_create", "Create a digital ID", "Create a self-signed digital ID and save it as a password-protected .p12 file (Configure a new digital ID ▸ Create a new digital ID ▸ Save to file). Default key: 2048-bit RSA, valid 5 years.").with(schema(
            json!({
                "name": { "type": "string", "minLength": 1 },
                "organization": { "type": "string" },
                "unit": { "type": "string" },
                "email": { "type": "string" },
                "country": { "type": "string", "description": "Two-letter country code." },
                "key": { "type": "string", "enum": ["rsa2048", "rsa3072", "rsa4096", "p256"] },
                "years": { "type": "integer", "minimum": 1, "maximum": 50 },
                "password": { "type": "string", "minLength": 6 },
                "path": { "type": "string", "description": "The .p12 file to write." },
            }),
            &["name", "password", "path"],
        )),
        t("sign_windows_ids", "List Windows store digital IDs", "Windows: signing identities in the Current User Personal certificate store (certificate details and the windows: reference sign_document takes). Private keys remain in CNG; Windows may ask permission to use them. `unusable` lists the store's other certificates with why they can't sign (no private key, an unsupported key type, a key CNG can't open).")
            .ro()
            .cmd("sign.digital")
            .with(schema(json!({}), &[])),
        t("sign_keychain_ids", "List Keychain digital IDs", "macOS: the signing identities in the user's keychains (certificate details and the keychain: reference sign_document takes). The private keys stay in the Keychain, which may ask the user to allow their use.")
            .ro()
            .cmd("sign.digital")
            .with(schema(json!({}), &[])),
        t("sign_document", "Sign a document", "Sign with a digital ID (a .p12/.pfx path, or on macOS a Keychain identity: \"keychain:<common name or fingerprint>\" from sign_keychain_ids, or on Windows a store identity: \"windows:<common name or fingerprint>\" from sign_windows_ids) and save the signed file to `out` (signing always saves; the document then shows the signed file). Sign an existing empty signature field (`field`), or a new one on `page` at `frame` (omit frame for an invisible signature). certify: noChanges, formFill or comments makes a certification signature. PAdES B-B, SHA-256 (SHA-384 for P-384 keys).")
            .cmd("sign.digital")
            .with(schema(
                json!({
                    "doc": doc(),
                    "id": { "type": "string", "description": "Digital ID file (.p12 / .pfx), keychain: reference on macOS, or windows: reference on Windows." },
                    "password": { "type": "string" },
                    "field": { "type": "string" },
                    "page": { "type": "integer", "minimum": 1 },
                    "frame": rect_param("The new signature field (omit for an invisible signature)."),
                    "reason": { "type": "string" },
                    "location": { "type": "string" },
                    "contact": { "type": "string" },
                    "certify": { "type": "string", "enum": ["noChanges", "formFill", "comments"] },
                    "out": { "type": "string", "description": "Where to save the signed document." },
                }),
                &["doc", "id", "out"],
            )),
        t("sign_trust", "Trust certificates", "Add certificates (.cer/.crt/.pem/.der, or the certificates in a .p12 with `password`) to the trusted certificates used to validate signatures, or clear the list (clear: true). Every open document is revalidated. Returns the trusted list.").with(schema(
            json!({ "paths": { "type": "array", "items": { "type": "string" } }, "password": { "type": "string" }, "clear": { "type": "boolean" } }),
            &[],
        )),
        t("comment.mark", "Mark a comment with a checkmark", "Mark or unmark a thread with a checkmark (Mark with checkmark), recorded as a private reply. Undoable.").with(schema(
            comment_ref(json!({ "marked": { "type": "boolean", "description": "Default true." }, "author": { "type": "string" }, "name": name_arg() })),
            &["doc", "id"],
        )),
        t("comment.lock", "Lock a comment", "Lock or unlock a thread's annotation (Properties ▸ Locked). Locked comments can't be moved, resized, restyled or deleted; their text stays editable. Undoable.").with(schema(
            comment_ref(json!({ "locked": { "type": "boolean", "description": "Default true." } })),
            &["doc", "id"],
        )),
        t("comment.hide", "Hide all comments", "Hide or show every comment on the page (fields and links still draw). A view setting: the file doesn't change.")
            .cmd("comment.hideAll")
            .with(schema(json!({ "doc": doc(), "hidden": { "type": "boolean", "description": "Default true." } }), &["doc"])),
        t("comments_summarize", "Summarize comments", "Make a PDF summarising every comment (number, author, type, date, text, replies), sorted by page, author, date or type.")
            .cmd("comment.summarize")
            .with(schema(
                json!({ "doc": doc(), "sort": { "type": "string", "enum": ["page", "author", "date", "type"] }, "out": save_out, "open": open }),
                &["doc"],
            )),
        t("comment.edit", "Edit a comment", "Change a comment's text (`body`; `comment` names a reply of the thread, else the thread's first comment) or the people it mentions (`mentions`), or the thread's colour, opacity, line width, fill (rectangle/oval/polygon; null removes it) or frame (rectangle/oval/text box/stamp). Stamps keep their original appearance when resized. comment.move moves a thread. warnings names the characters no font here can draw, which show as \"?\" on the page (their text is kept). One undo step.").with(schema(
            comment_ref(json!({
                "comment": comment_in_thread(),
                "body": { "type": "string" },
                "baseBody": { "type": "string", "description": "Original text of an open draft. Preserve edits received since it opened when posting body." },
                "mentions": mentions("The people the text mentions, replacing the comment's ([] removes them), where body (else the comment's text) says \"@\" + their name. Without it an edit of the text keeps each mention it leaves alone, moved with the text."),
                "color": color(),
                "opacity": { "type": "number", "unit": "ratio", "minimum": 0, "maximum": 1 },
                "width": { "type": "number", "unit": "pt", "minimum": 0 },
                "fill": color_or_none("Interior colour of a rectangle, oval or polygon"),
                "frame": rect_param("Move/resize the comment."),
                "author": caller_author(),
                "name": caller_name(),
            })),
            &["doc", "id"],
        )),
        t("comment.move", "Move a comment", "Move a thread's annotation so the top-left of its rectangle is at anchor.point {x, y} (points from the top-left of the displayed page). A thread stays on its page: anchor.page, when given, is its page. Undoable.").with(schema(
            comment_ref(json!({ "anchor": anchor(), "author": caller_author(), "name": caller_name() })),
            &["doc", "id", "anchor"],
        )),
        t("comment.goto", "Go to a comment", "The thread with this id, as comment.list answers it, to show its anchor and select it.").ro().with(schema(comment_ref(json!({})), &["doc", "id"])),
        t("comment.next", "Next comment", "The thread after the one with this id in document order (the first when id is absent, the first again after the last), as comment.list answers it.")
            .ro()
            .with(schema(comment_ref(json!({})), &["doc"])),
        t("comment.previous", "Previous comment", "The thread before the one with this id in document order (the last when id is absent, the last again before the first), as comment.list answers it.")
            .ro()
            .with(schema(comment_ref(json!({})), &["doc"])),
        t("comment.previewImage", "Preview image signature layers", "Return a PNG of the page without the selected image signature/initials (layer=background, default), or its embedded image with alpha (layer=image). Includes the comment's frame on the displayed page, document rotation, imageRotation (how far clockwise the image is shown turned) and annotation opacity. Cache these layers for live placement/resizing; commit once with comment.edit. Does not change the document or undo history.")
            .ro().with(schema(comment_ref(json!({ "layer": { "type": "string", "enum": ["background", "image"], "default": "background" }, "dpi": { "type": "number", "minimum": 1, "maximum": 600, "default": 96 } })), &["doc", "id"])),
        t("comment.delete", "Delete a comment", "Delete a thread with its pop-up and replies, or, with `comment`, one reply of it (with the replies to that reply). Undoable.")
            .destructive()
            .with(schema(
                comment_ref(json!({
                    "comment": { "type": "string", "description": "One reply of the thread (its id in comment.list's comments, `comment:…`). Default: the whole thread." },
                    "author": caller_author(),
                    "name": caller_name(),
                })),
                &["doc", "id"],
            )),
        t(
            "file.protect",
            "Protect with passwords",
            "Encrypt the document (written when the document is next saved, as a full rewrite). openPassword is needed to open it. permissionsPassword is needed to change security and lifts the restrictions given by printing/changes/copy/accessibility; those restrictions (and their defaults) apply only when permissionsPassword is given. With openPassword alone the document is encrypted and everything stays allowed, so passing a restriction without permissionsPassword is an error. Passwords are never echoed back. Undoable.",
        )
        .cmd("protect.password")
        .with(schema(
            json!({
                "doc": doc(),
                "openPassword": { "type": "string", "minLength": 1, "description": "Required to open the document. On its own it restricts nothing." },
                "permissionsPassword": { "type": "string", "minLength": 1, "description": "Required to change security; enables printing/changes/copy/accessibility and their defaults." },
                "printing": { "type": "string", "enum": ["none", "low", "high"], "description": "Needs permissionsPassword. Default high." },
                "changes": { "type": "string", "enum": ["none", "pages", "fillSign", "commentFillSign", "anyExceptExtract"], "description": "Needs permissionsPassword. Default none." },
                "copy": { "type": "boolean", "description": "Allow copying text and images (needs permissionsPassword; default false)." },
                "accessibility": { "type": "boolean", "description": "Allow screen readers to read the text (needs permissionsPassword; default true)." },
                "compatibility": { "type": "string", "enum": ["aes-256", "aes-128", "rc4-128", "rc4-40"], "description": "Default aes-256 (Acrobat X and later)." },
                "encryptMetadata": { "type": "boolean", "description": "Default true." },
            }),
            &["doc"],
        )),
        t("file.unprotect", "Remove security", "Remove password security (the document must have been opened with its permissions password, or have none). Written when the document is next saved. Undoable.")
            .cmd("protect.remove")
            .destructive()
            .with(schema(json!({ "doc": doc() }), &["doc"])),
        t("page_replace", "Replace pages", "Replace the content of pages with pages of another PDF (same count). Links, comments, form fields and bookmarks on the original pages stay. Undoable.")
            .cmd("page.replace")
            .with(schema(json!({ "doc": doc(), "pages": pages("to replace"), "path": path_arg(), "fromPages": pages("of the other file, in order (default: its first pages)") }), &["doc", "pages", "path"])),
        t("page.duplicate", "Duplicate pages", "Insert copies of pages after the last of them (fonts and images are shared, not copied). A copy has the label of its page (page.number renumbers). Undoable.")
            .cmd("page.duplicate")
            .with(schema(json!({ "doc": doc(), "pages": pages("to duplicate") }), &["doc", "pages"])),
        t(
            "page.setBox",
            "Set page boxes / crop",
            "Set a page box (crop by default; also trim, bleed, art, media) on pages: either margins {left, top, right, bottom} in points from the media box (in the page's own space, before its rotation), or an absolute frame {x, y, width, height} in points from the top-left of the displayed page. Omit both to reset the box to its default. Undoable.",
        )
        .cmd("page.boxes")
        .with(schema(
            json!({
                "doc": doc(),
                "pages": pages("to change (default: all)"),
                "pageBox": { "type": "string", "enum": ["crop", "trim", "bleed", "art", "media"] },
                "margins": sides("Distances from the media box {left, top, right, bottom}, in the page's own space (before its rotation).", "pt", 0.0, None),
                "frame": rect_param("The box, on a single page."),
            }),
            &["doc"],
        )),
        t(
            "file.setHeaderFooter",
            "Add header and footer",
            "Add a header and/or footer to pages. Text boxes: headerLeft/headerCenter/headerRight, footerLeft/footerCenter/footerRight. Tokens: <<1>> page number, <<n>> page count, <<1 of n>>, <<Page 1 of n>>, <<1/n>>, dates <<m/d/yyyy>> <<yyyy-mm-dd>> <<mmmm d, yyyy>> (and more), Bates <<Bates Number#6#1#PREFIX#SUFFIX>>. replace: true swaps out existing ones (Update). Undoable.",
        )
        .cmd("edit.header_footer")
        .with(schema(
            json!({
                "doc": doc(),
                "pages": pages("to mark (default: all)"),
                "headerLeft": { "type": "string" }, "headerCenter": { "type": "string" }, "headerRight": { "type": "string" },
                "footerLeft": { "type": "string" }, "footerCenter": { "type": "string" }, "footerRight": { "type": "string" },
                "fontSize": { "type": "number", "unit": "pt", "exclusiveMinimum": 0 },
                "color": rgb_color(),
                "margins": sides("The space between the page's edges and the header and footer text {left, top, right, bottom}, in points (default 72, 36, 72, 36).", "pt", 0.0, None),
                "startNumber": { "type": "integer", "minimum": 1 },
                "replace": { "type": "boolean" },
            }),
            &["doc"],
        )),
        t("file.setWatermark", "Add watermark", "Add a watermark to pages: text, or a picture from `file` (an image, or page `filePage` of a PDF) at `scale` of the page (default 0.5); rotated by `rotation` (degrees, clockwise; default -45, rising from bottom-left to top-right), semi-transparent (opacity 0–1, default 0.5), text fitted to the page unless fontSize is given, on top unless behind: true. replace: true swaps out existing ones. Undoable.")
            .cmd("edit.watermark")
            .with(schema(
                json!({
                    "doc": doc(),
                    "pages": pages("to mark (default: all)"),
                    "text": { "type": "string", "minLength": 1 },
                    "file": { "type": "string" },
                    "filePage": { "type": "integer", "minimum": 1 },
                    "scale": { "type": "number", "unit": "ratio", "exclusiveMinimum": 0, "maximum": 1 },
                    "fontSize": { "type": "number", "unit": "pt", "exclusiveMinimum": 0 },
                    "color": rgb_color(),
                    "opacity": { "type": "number", "unit": "ratio", "minimum": 0, "maximum": 1 },
                    "rotation": { "type": "number", "unit": "deg" },
                    "behind": { "type": "boolean" },
                    "replace": { "type": "boolean" },
                }),
                &["doc"],
            )),
        t("file.setBackground", "Add background", "Fill page backgrounds with a colour, or a picture from `file` (an image, or page `filePage` of a PDF) fitted at `scale` (default 1), behind the content. Undoable.")
            .cmd("edit.background")
            .with(schema(
                json!({ "doc": doc(), "pages": pages("to fill (default: all)"), "color": rgb_color(), "file": { "type": "string" }, "filePage": { "type": "integer", "minimum": 1 }, "scale": { "type": "number", "exclusiveMinimum": 0, "maximum": 1 }, "opacity": { "type": "number", "unit": "ratio", "minimum": 0, "maximum": 1 }, "replace": { "type": "boolean" } }),
                &["doc"],
            )),
        t("file.removeMarks", "Remove header & footer, watermark or background", "Remove every header and footer, watermark or background Kition PDF (or a compatible tool) added. Undoable.")
            .destructive()
            .with(schema(json!({ "doc": doc(), "pages": pages("to remove marks from (default: all)"), "kind": { "type": "string", "enum": ["headerFooter", "watermark", "background"] } }), &["doc", "kind"])),
        t("doc_export_images", "Export pages as images", "Write pages as PNG, JPEG or TIFF files (`<name>_page_<n>.png|jpg|tif`) into a folder, at a resolution (default 150 dpi). JPEG and TIFF are flattened onto white paper. A page too large for the renderer at that resolution is drawn at the most it allows, listed in `lower_dpi` ({page, dpi}). Includes unsaved edits.")
            .cmd("export.image")
            .with(schema(
                json!({
                    "doc": doc(),
                    "folder": { "type": "string" },
                    "format": { "type": "string", "enum": ["png", "jpeg", "tiff"] },
                    "quality": { "type": "integer", "minimum": 1, "maximum": 100, "description": "JPEG quality (default 85)." },
                    "dpi": { "type": "number", "minimum": 18, "maximum": 1200 },
                    "pages": pages("to export (default: all)"),
                }),
                &["doc", "folder"],
            )),
        t("accessibility.check", "Check for accessibility", "Run the Accessibility Checker's full check (32 rules in 7 categories: document, pageContent, forms, alternateText, tables, lists, headings). Each rule is passed, failed (with findings and pages), manual (needs a person) or skipped. Colour contrast is off unless all is true; rules (ids such as tagged-pdf, figures-alt-text) or categories narrow the check; pages limit the page rules.")
            .ro()
            .cmd("a11y.check")
            .with(schema(
                json!({
                    "doc": doc(),
                    "rules": { "type": "array", "items": { "type": "string" } },
                    "categories": { "type": "array", "items": { "type": "string", "enum": ["document", "pageContent", "forms", "alternateText", "tables", "lists", "headings"] } },
                    "all": { "type": "boolean", "description": "Include rules that are off by default (colour contrast)." },
                    "pages": pages("for the page rules (default: all)"),
                }),
                &["doc"],
            )),
        t("accessibility_report", "Accessibility report", "Run the full check and write the accessibility report (HTML) to path; returns the results too. Takes the same options as accessibility.check.")
            .destructive()
            .cmd("a11y.report")
            .with(schema(
                json!({
                    "doc": doc(),
                    "path": { "type": "string" },
                    "rules": { "type": "array", "items": { "type": "string" } },
                    "categories": { "type": "array", "items": { "type": "string" } },
                    "all": { "type": "boolean" },
                    "pages": pages("for the page rules (default: all)"),
                }),
                &["doc", "path"],
            )),
        t("accessibility.fix", "Fix an accessibility problem", "Apply the checker's automatic fix for a rule: primaryLanguage (value: the language, e.g. en-US), title (value: the title; default the current title or file name; also shows it in the title bar) or tabOrder (every page tabs in structure order). Returns the rule's new status. Undoable.")
            .with(schema(json!({ "doc": doc(), "rule": { "type": "string", "enum": ["primaryLanguage", "title", "tabOrder"] }, "value": { "type": "string" } }), &["doc", "rule"])),
        t("accessibility.listFigures", "List figures", "The tagged figures (Figure elements, through the role map) in document order: figure number, page, alternate text and where the figure is drawn (top-left-origin points).")
            .ro()
            .cmd("a11y.alt_text")
            .with(schema(json!({ "doc": doc() }), &["doc"])),
        t("accessibility.setAlt", "Set alternate text", "Set a figure's alternate text (alt; empty or omitted clears it), or mark it decorative (decorative: true: its content becomes an artifact and the figure leaves the tags). figure is a number from accessibility.listFigures. Returns the figures. Undoable.")
            .cmd("a11y.alt_text")
            .with(schema(json!({ "doc": doc(), "figure": { "type": "integer", "minimum": 1 }, "alt": { "type": "string" }, "decorative": { "type": "boolean" } }), &["doc", "figure"])),
        t("form_merge_data", "Merge data files into spreadsheet", "Collect the field values of form data files (FDF, XFDF) or filled-in PDF forms into one CSV file at path: a column per field name, a row per file. Returns the row and column counts.")
            .cmd("form.merge_data")
            .with(schema(json!({ "paths": { "type": "array", "items": { "type": "string" }, "minItems": 1 }, "path": { "type": "string" } }), &["paths", "path"])),
        t("doc_export_office", "Export to Word, HTML or RTF", "Export a PDF ▸ Word (.docx), HTML (.html, one file with images inline) or RTF (.rtf), chosen by path's extension: paragraphs in reading order, headings from larger text, bold and italic, images where they fall (none in RTF), a page break between pages. A page that is damaged in part is there as far as it could be read, and `warnings` says which and why.")
            .cmd("export.docx")
            .with(schema(json!({ "doc": doc(), "path": { "type": "string" } }), &["doc", "path"])),
        t("pdfa.verify", "Verify PDF/A", "Standards ▸ Verify PDF/A compliance: the PDF/A-2b or 3b rules the document breaks (ISO 19005 clause, message, page, whether Save as PDF/A can fix it), plus what it declares.")
            .ro()
            .cmd("standards.pdfa")
            .with(schema(json!({ "doc": doc(), "level": { "type": "string", "enum": ["2b", "3b"], "description": "Default 2b." } }), &["doc"])),
        t("pdfa.convert", "Save as PDF/A", "Standards ▸ Save as PDF/A: fix what can be fixed for PDF/A-2b or 3b (fonts that aren't embedded, XMP identification and metadata, an sRGB output intent, forbidden actions and JavaScript, annotation print flags, image interpolation, encryption). Returns what remains (e.g. a font whose characters the kit has no shapes for). Undoable; save the document to keep it.")
            .cmd("standards.pdfa")
            .with(schema(json!({ "doc": doc(), "level": { "type": "string", "enum": ["2b", "3b"] } }), &["doc"])),
        t("action.list", "List actions", "Action Wizard: the built-in actions (name, description, steps) and every step an action can use (id, label, whether it takes a text argument).")
            .ro()
            .cmd("actions.wizard")
            .with(schema(json!({}), &[])),
        t("action_run", "Run an action", "Action Wizard: run a built-in action (action: its name) or a list of steps ([{step, arg}], ids from action.list) on each PDF in paths, writing the results into folder under the same names. Returns each file's step log or error.")
            .cmd("actions.wizard")
            .with(schema(
                json!({
                    "action": { "type": "string" },
                    "steps": { "type": "array", "items": { "type": "object", "properties": { "step": { "type": "string" }, "arg": { "type": "string" } }, "required": ["step"] } },
                    "paths": { "type": "array", "items": { "type": "string" }, "minItems": 1 },
                    "folder": { "type": "string" },
                }),
                &["paths", "folder"],
            )),
        t("file.compare", "Compare files", "Compare the text of the document with an older version of it: other when that one is open too, or path, its PDF file. Returns counts and each change (replaced, inserted, deleted) with the old and new text, pages (1-based) and areas ({x, y, width, height}, points from the top-left of the displayed page).")
            .ro()
            .cmd("doc.compare")
            .with(schema(json!({ "doc": doc(), "other": { "type": "integer", "description": "The older document (from doc_open)." }, "path": { "type": "string", "description": "The older version's PDF file." }, "limit": { "type": "integer", "minimum": 1, "description": "List at most this many changes (default 500)." }, "visual": { "type": "boolean", "description": "Also compare how pages look (page n with page n): regions that differ visually." } }), &["doc"])),
        t("doc_compare_report", "Compare report", "Write the compare summary report (a PDF listing every change) to path.")
            .cmd("doc.compare")
            .with(schema(json!({ "doc": doc(), "other": { "type": "integer" }, "path": { "type": "string" } }), &["doc", "other", "path"])),
        t("file.compareMark", "Mark differences as comments", "Add the differences from an older version of the document (other when that one is open too, or path, its PDF file) as comments in the document: highlights over replaced (blue) and inserted (green) text, notes where text was deleted (red), authored Compare. Undoable.")
            .cmd("doc.compare")
            .with(schema(json!({ "doc": doc(), "other": { "type": "integer", "description": "The older document (from doc_open)." }, "path": { "type": "string", "description": "The older version's PDF file." } }), &["doc"])),
        t("form.detectFields", "Detect form fields", "Prepare a form ▸ automatic field detection: find the blanks a printed form asks to be filled (underscore runs, lines, empty boxes, small squares for check boxes) and name each field from its label. With add (default true) the fields are created as one undoable step; otherwise they are only proposed. Returns page (1-based), kind, name and frame (points from the top-left of the displayed page, as form.addField takes it).")
            .cmd("form.detect")
            .with(schema(json!({ "doc": doc(), "pages": pages("to look at (default: all)"), "add": { "type": "boolean" } }), &["doc"])),
        t("form.listActions", "Field actions", "Field Properties ▸ Actions: the field's action for each trigger (mouseUp, mouseDown, mouseEnter, mouseExit, onFocus, onBlur). A script the file holds is listed as {\"script\": \"not run\"}: Kition keeps it as it is and does not run it.")
            .ro()
            .cmd("form.prepare")
            .with(schema(json!({ "doc": doc(), "field": { "type": "string" } }), &["doc", "field"])),
        t("form.setActions", "Set field actions", "Field Properties ▸ Actions: replace the field's actions. Each item: trigger (mouseUp, mouseDown, mouseEnter, mouseExit, onFocus, onBlur) and one of url, reset (field names; [] for all), menu (Print, NextPage, PrevPage, FirstPage, LastPage), page (1-based), show / hide (field names), submit (URL). Triggers not listed lose their action, except a script the file holds, which stays as it is; a script is never written. Undoable.")
            .cmd("form.prepare")
            .with(schema(
                json!({ "doc": doc(), "field": { "type": "string" }, "actions": { "type": "array", "items": { "type": "object", "properties": {
                    "trigger": { "type": "string", "enum": ["mouseUp", "mouseDown", "mouseEnter", "mouseExit", "onFocus", "onBlur"] },
                    "url": { "type": "string" }, "reset": { "type": "array", "items": { "type": "string" } },
                    "menu": { "type": "string" }, "page": { "type": "integer", "minimum": 1 }, "show": { "type": "array", "items": { "type": "string" } },
                    "hide": { "type": "array", "items": { "type": "string" } }, "submit": { "type": "string" } }, "required": ["trigger"] } } }),
                &["doc", "field", "actions"],
            )),
        t("ocr.recognize", "Recognize text (OCR)", "Scan & OCR ▸ Recognize text: render pages, read the words in them and add them as invisible text over the page image, so scanned pages become searchable and selectable (a searchable image; the image is not changed). Pages that already have text are skipped unless skipTextPages is false. Returns each page's recognised text, word count or why it was skipped. Needs the OCR models (ocr.status). Undoable as one step.")
            .cmd("ocr.recognize")
            .with(schema(
                json!({
                    "doc": doc(),
                    "pages": pages("to recognise (default: all)"),
                    "dpi": { "type": "number", "minimum": 72, "maximum": 600, "description": "Resolution pages are read at (default 300; a scanned page is read at most at its own resolution)." },
                    "language": { "type": "string", "enum": ["en"], "description": "Document language (default en)." },
                    "skipTextPages": { "type": "boolean", "description": "Leave pages that already contain text alone (default true)." },
                }),
                &["doc"],
            )),
        t("ocr_recognize_files", "Recognize text in multiple files", "Scan & OCR ▸ Recognize text ▸ In multiple files: read every page of each PDF in paths and write the searchable result into folder under the same name (pages that already have text are left alone). Returns, per file, the output path, word count and skipped pages, or the error.")
            .cmd("ocr.recognize_batch")
            .with(schema(
                json!({
                    "paths": { "type": "array", "items": { "type": "string" }, "minItems": 1 },
                    "folder": { "type": "string" },
                    "dpi": { "type": "number", "minimum": 72, "maximum": 600 },
                    "language": { "type": "string", "enum": ["en"] },
                }),
                &["paths", "folder"],
            )),
        t("ocr.status", "OCR status", "Whether text recognition is available (its models are installed: the packages do not include them; a source build fetches them with `cargo xtask models`; KITION_PDF_MODELS overrides), where it looks for them, and the languages it reads.")
            .ro()
            .cmd("ocr.recognize")
            .with(schema(json!({}), &[])),
        t("doc_export_all_images", "Export all images", "Write the images that pages use into a folder (`<name>_Page_<n>_Image_<k>.jpg|png`), each once: JPEG images unchanged, others as PNG with their soft mask as alpha. minSize skips images with fewer pixels (px) on their shorter side. Images that can't be decoded yet (JPEG 2000, JBIG2, CCITT, separations) are listed under skipped. Includes unsaved edits.")
            .cmd("export.all_images")
            .with(schema(
                json!({
                    "doc": doc(),
                    "folder": { "type": "string" },
                    "pages": pages("whose images to export (default: all)"),
                    "minSize": { "type": "integer", "unit": "px", "minimum": 0, "description": "Skip images smaller than this many pixels on their shorter side (default 0)." },
                }),
                &["doc", "folder"],
            )),
        t("doc_export_text", "Export text", "Write the reading-order text of pages to a .txt file (pages separated by form feeds). A page that is damaged in part is there as far as it could be read, and `warnings` says which and why.")
            .cmd("export.text")
            .with(schema(json!({ "doc": doc(), "path": { "type": "string" }, "pages": pages("to export (default: all)") }), &["doc", "path"])),
        t(
            "fillSign.add",
            "Fill & Sign: type text or place a mark",
            "Fill in a form that has no fields: type text (`text`, 10 pt), place a check, cross, dot or line, today's date (in Preferences ▸ Date format, see fillSign.setDateFormat, or `format`), or a signature or initials (either `text` drawn in a script font, or `path` to a local PNG/JPEG image up to 4 MiB and 4 megapixels, preserving transparency). `at` [x, y] is in points from the top-left of the page: text's top-left, mark's centre, signature's left edge centred vertically. Image signatures fit within 150 pt wide and 32 pt tall (24 pt for initials). warnings names the characters no font here can draw, which show as \"?\" on the page (their text is kept). Creates movable, undoable annotations.",
        )
        .cmd("sign.fill.text")
        .with(schema(
            json!({
                "doc": doc(),
                "page": { "type": "integer", "minimum": 1 },
                "kind": { "type": "string", "enum": ["text", "check", "cross", "dot", "line", "date", "signature", "initials"] },
                "at": point(),
                "text": { "type": "string", "minLength": 1 },
                "path": { "type": "string", "description": "PNG or JPEG for signature/initials; pass either path or text." },
                "format": { "type": "string", "description": "For kind date: this pattern instead of the date-format preference, e.g. \"dd.mm.yyyy\"." },
                "language": { "type": "string", "description": "For kind date: month and weekday names in this language code (see fillSign.setDateFormat) instead of the preference." },
                "author": { "type": "string" },
                "name": name_arg(),
            }),
            &["doc", "page", "kind", "at"],
        )),
        t("fillSign.setDateFormat", "Date format for Fill & Sign", "Preferences ▸ Date format: the pattern Fill & Sign dates use (default m/d/yyyy). Set it with `format` (date codes yyyy yy mmmm mmm mm m dddd ddd dd d, other runs of y, m or d are refused; H h M s t are time letters and need \\ before them; \\ shows the next character as is), or read it. `language` sets the language of month and weekday names (a code from `languages`, or `auto` to follow the app's interface language; English headless). Returns the format, the language, today in them, `unwritable` (characters of today's date that Fill & Sign can't write into a PDF yet, Western European only; fillSign.add refuses such a date), the ready-made presets and the languages.")
            .with(schema(json!({ "format": { "type": "string", "minLength": 1, "maxLength": 64 }, "language": { "type": "string" } }), &[])),
        t(
            "file.new",
            "Create a PDF",
            "Create a new, unsaved document and return it like doc_open: `blank` (pages, width, height in points; default 1 US Letter page), `images` (paths of PNG, JPEG, TIFF (every page), GIF or BMP files, one page each at the image's resolution) or `text` (a .txt path, or `text` directly). Save it with doc_save and a path.",
        )
        .with(schema(
            json!({
                "from": { "type": "string", "enum": ["blank", "images", "text"] },
                "paths": { "type": "array", "items": { "type": "string" }, "minItems": 1 },
                "dpi": { "type": "number", "minimum": 1, "maximum": 1200, "description": "For images: override the embedded resolution without resampling. 72 gives one point per pixel; omit to use each image's resolution (72 when absent)." },
                "text": { "type": "string" },
                "path": { "type": "string" },
                "pages": { "type": "integer", "minimum": 1, "maximum": 10000 },
                "width": { "type": "number", "minimum": 3 },
                "height": { "type": "number", "minimum": 3 },
                "name": { "type": "string", "description": "Name for the new document (default derived from the source)." },
            }),
            &["from"],
        )),
        t("doc_reduce", "Reduce file size", "Write a smaller copy of the document to `path` with the Reduce File Size choices: images above 225 ppi downsampled to 150 ppi and JPEG-compressed (medium quality), thumbnails dropped, identical fonts and images merged, unused objects dropped, compressed object streams. If the copy wouldn't be smaller, nothing is written and `written` is false. Answers sizeBefore and sizeAfter, whole numbers of bytes. The open document is unchanged.")
            .cmd("optimize.reduce")
            .with(schema(json!({ "doc": doc(), "path": { "type": "string" } }), &["doc", "path"])),
        t("file.setInitialView", "Initial view", "Read or change how the document opens (Document Properties ▸ Initial View) and its reading options: navigation (page, bookmarks, pages, attachments, layers), layout (default, single, continuous, twoUp, twoUpContinuous, twoUpCover, twoUpContinuousCover), magnification (default, actual, fitPage, fitWidth, fitHeight, fitVisible, or a percentage), page, window options (fitWindow, centerWindow, fullScreen, displayTitle), interface options (hideMenubar, hideToolbar, hideWindowUi), language and binding (left, right). Only the given ones change; answers initialView with every setting in the words it takes (magnification a percentage as a number), so a value read goes back unchanged. Undoable.").with(schema(
            json!({
                "doc": doc(),
                "navigation": { "type": "string", "enum": ["page", "bookmarks", "pages", "attachments", "layers"] },
                "layout": { "type": "string", "enum": ["default", "single", "continuous", "twoUp", "twoUpContinuous", "twoUpCover", "twoUpContinuousCover"] },
                "magnification": { "oneOf": [{ "type": "number", "description": "percent from 1 to 6400" }, { "type": "string", "enum": ["default", "actual", "fitPage", "fitWidth", "fitHeight", "fitVisible"] }] },
                "page": { "type": "integer", "minimum": 1 },
                "fitWindow": { "type": "boolean" },
                "centerWindow": { "type": "boolean" },
                "fullScreen": { "type": "boolean" },
                "displayTitle": { "type": "boolean" },
                "hideMenubar": { "type": "boolean" },
                "hideToolbar": { "type": "boolean" },
                "hideWindowUi": { "type": "boolean" },
                "language": { "type": "string" },
                "binding": { "type": "string", "enum": ["left", "right"] },
            }),
            &["doc"],
        )),
        t("file.auditSpace", "Audit space usage", "How many bytes each kind of content takes and its share of the file (from 0 to 1) (PDF Optimizer ▸ Audit space usage): images, content streams, fonts, forms, comments, structure, bookmarks, … and document overhead.")
            .ro()
            .cmd("optimize.advanced")
            .with(schema(json!({ "doc": doc() }), &["doc"])),
        t("text.listLines", "List text lines", "The lines of existing text on a page (Edit a PDF ▸ Edit text): number, text, area ({x, y, width, height}, top-left-origin points), baseFont (the font name inside the PDF, which text.edit does not take as fontFamily) and fontSize. Use the number with text.edit.")
            .ro()
            .cmd("edit.edit_text")
            .with(schema(json!({ "doc": doc(), "page": { "type": "integer", "minimum": 1 } }), &["doc", "page"])),
        t("page.listImages", "List page images", "The raster images and grouped Form artwork a page draws (Edit a PDF): number, frame ({x, y, width, height}, top-left-origin points), rotation, flipH and flipV (as image.edit takes them), kind (image/form), pixelWidth and pixelHeight (the bitmap's size in px; 0 for forms) and resource name. Forms include nested graphics and are edited as a whole. Numbers count forms and images together in drawing order, so a page with forms numbers its images differently than before forms were listed: always take numbers from a fresh page.listImages call.")
            .ro()
            .cmd("edit.edit_text")
            .with(schema(json!({ "doc": doc(), "page": { "type": "integer", "minimum": 1 } }), &["doc", "page"])),
        t("image.edit", "Edit an image", "Turn, mirror, move or resize one of a page's images (number from page.listImages), as page.listImages reads them: rotation (0, 90, 180 or 270 degrees, clockwise), flipH and flipV (mirrored left to right, top to bottom), on the page as it is displayed, and frame (its {x, y, width, height} in top-left-origin points). Only the given ones change; one undo step. path replaces the picture with an image file, drawn in the same place. Form artwork turns, mirrors and moves as a group; only raster images are replaced.")
            .cmd("edit.edit_text")
            .with(schema(
                json!({
                    "doc": doc(),
                    "page": { "type": "integer", "minimum": 1 },
                    "image": { "type": "integer", "minimum": 1 },
                    "rotation": { "type": "integer", "unit": "deg", "enum": [0, 90, 180, 270], "description": "How far the image is turned, clockwise, as page.listImages reads it." },
                    "flipH": { "type": "boolean", "description": "Whether the image is mirrored left to right, as page.listImages reads it." },
                    "flipV": { "type": "boolean", "description": "Whether the image is mirrored top to bottom, as page.listImages reads it." },
                    "frame": rect_param("The image's frame."),
                    "path": { "type": "string" },
                }),
                &["doc", "page", "image"],
            )),
        t("image.delete", "Delete an image", "Delete one of a page's images (number from page.listImages) from the page content. Undoable.")
            .destructive()
            .cmd("edit.edit_text")
            .with(schema(json!({ "doc": doc(), "page": { "type": "integer", "minimum": 1 }, "image": { "type": "integer", "minimum": 1 } }), &["doc", "page", "image"])),
        t("image_save", "Save image as", "Write one of a page's raster images (number from page.listImages; forms are refused) to path: JPEG images unchanged, others as PNG (the extension is added when missing).")
            .destructive()
            .cmd("edit.edit_text")
            .with(schema(json!({ "doc": doc(), "page": { "type": "integer", "minimum": 1 }, "image": { "type": "integer", "minimum": 1 }, "path": { "type": "string" } }), &["doc", "page", "image", "path"])),
        t("text.listParagraphs", "List paragraphs", "The paragraphs on a page (lines grouped by font, size, alignment and spacing): number, text, its line numbers, area ({x, y, width, height}, top-left-origin points), baseFont (the font name inside the PDF, which text.edit does not take as fontFamily), fontSize, and whether the font is italic and bold (bold is left out when nothing in the file says it). Use the number with text.edit's paragraph.")
            .ro()
            .cmd("edit.edit_text")
            .with(schema(json!({ "doc": doc(), "page": { "type": "integer", "minimum": 1 } }), &["doc", "page"])),
        t("text.edit", "Edit text", "Replace the text of one paragraph (paragraph, from text.listParagraphs: rewrapped to the paragraph's width with its line spacing) or one line (line, from text.listLines) in place, keeping position, size and colour. For a paragraph, also change its formatting: fontFamily (helvetica, times, courier) with bold/italic, fontSize (points), color ({\"rgb\": \"#RRGGBB\"}), align (left, center, right, justify), underline, lineSpacing (× fontSize), charSpacing (points) and scale (horizontal, 1 is the glyphs' own width), or rewrap it to a new width (points); text may then be omitted. object.move moves it. Its own font is reused when it can show every character and no font/weight change is requested; otherwise it uses a standard font matching the source style or, for Japanese and other text no standard font can show (Cyrillic, Greek), real Mincho/Gothic fallback outlines matching the requested/source family and available weight, from a face that has every character (the result shows the font used). Missing Japanese weights use Regular, not synthetic bold; the small web build has only Gothic Regular. Paragraph bold and italic may be set without fontFamily to keep the source family, and stay as the paragraph has them when not given (fontFamily needs bold too when text.listParagraphs does not say it); a slant the paragraph's own font is not known to have is refused without fontFamily. Text that no available font can show is refused. Undoable.")
            .cmd("edit.edit_text")
            .with(schema(
                json!({ "doc": doc(), "page": { "type": "integer", "minimum": 1 }, "line": { "type": "integer", "minimum": 1 },
                    "paragraph": { "type": "integer", "minimum": 1 },
                    "text": { "type": "string" },
                    "fontFamily": { "type": "string", "enum": ["helvetica", "times", "courier"] },
                    "bold": { "type": "boolean" },
                    "italic": { "type": "boolean" },
                    "fontSize": { "type": "number", "unit": "pt", "exclusiveMinimum": 0 },
                    "color": rgb_color(),
                    "align": { "type": "string", "enum": ["left", "center", "right", "justify"] },
                    "underline": { "type": "boolean" },
                    "lineSpacing": { "type": "number", "description": "Multiple of the font size (1.2 is ordinary)." },
                    "width": { "type": "number", "unit": "pt", "description": "Paragraph only: rewrap to this width in points (dragging the box's edge)." },
                    "charSpacing": { "type": "number", "unit": "pt" },
                    "scale": { "type": "number", "unit": "ratio", "exclusiveMinimum": 0, "description": "Horizontal scale: 1 is the glyphs' own width." } }),
                &["doc", "page"],
            )),
        t("file.listRevisions", "List revisions", "List the document's saved revisions (oldest first): each incremental update is one. Returns revision number, where it ends in the file and its size, and which signatures sign exactly that revision.")
            .ro()
            .with(schema(json!({ "doc": doc() }), &["doc"])),
        t("doc_open_revision", "Open a revision", "Open saved revision `revision` (1 = the oldest) of a document as a new, unsaved document, to see the file as it was then.")
            .with(schema(json!({ "doc": doc(), "revision": { "type": "integer", "minimum": 1 } }), &["doc", "revision"])),
        t("doc_optimize", "Optimize PDF", "Write an optimized copy to `path` (the PDF Optimizer). color / gray: { downsample, resolution, resampleAbove (both in ppi), compression: jpeg|zip|retain, quality 1–100 } (defaults: downsample to 150 ppi above 225, JPEG 60). Images are measured where pages draw them and replaced only when smaller. discardThumbnails (default true), discardAlternateImages (true), discardTags, discardPrintSettings; compressStreams (true); removeInvalidLinks and removeUnreferencedDestinations (true); images and forms the pages list but never draw are always dropped (unusedXObjects). discard: Remove Hidden Information categories (metadata, attachments, comments, formFields, hiddenText, hiddenLayers, bookmarks, linksActionsScripts, privateData). Answers sizeBefore and sizeAfter (the file) and imageSizeBefore and imageSizeAfter (the images), each a whole number of bytes. Signed documents are refused. The open document is unchanged.")
            .cmd("optimize.advanced")
            .with(schema(
                json!({
                    "doc": doc(),
                    "path": { "type": "string" },
                    "color": { "type": "object" },
                    "gray": { "type": "object" },
                    "discardThumbnails": { "type": "boolean" },
                    "discardAlternateImages": { "type": "boolean" },
                    "discardTags": { "type": "boolean" },
                    "discardPrintSettings": { "type": "boolean" },
                    "compressStreams": { "type": "boolean" },
                    "removeInvalidLinks": { "type": "boolean" },
                    "removeUnreferencedDestinations": { "type": "boolean" },
                    "discard": { "type": "array", "items": { "type": "string" } },
                }),
                &["doc", "path"],
            )),
        t("file.flatten", "Flatten", "Merge comment and/or form field appearances into the page content, so they print and display everywhere but can no longer be edited. Refused, changing nothing, while one of them shows \"?\" for a character of its text no font here can draw. Undoable until saved.")
            .destructive()
            .with(schema(json!({ "doc": doc(), "comments": { "type": "string", "enum": ["keep", "flatten"], "description": "What becomes of the comments: flatten (merged into the page) or keep. Default: flatten, or the opposite of fields when only fields is given." }, "fields": { "type": "string", "enum": ["keep", "flatten"], "description": "What becomes of the form fields: flatten (merged into the page) or keep. Default: flatten, or the opposite of comments when only comments is given." } }), &["doc"])),
        t("edit_undo", "Undo", "Undo the last edit of a document in one undo history: the person's or the agents' (scope), else that of who runs the tool.")
            .cmd("edit.undo")
            .with(schema(json!({ "doc": doc(), "scope": undo_scope() }), &["doc"])),
        t("edit_redo", "Redo", "Redo the last undone edit of a document in one undo history: the person's or the agents' (scope), else that of who runs the tool.")
            .cmd("edit.redo")
            .with(schema(json!({ "doc": doc(), "scope": undo_scope() }), &["doc"])),
        t("edit.batch", "Edit in one step", "Run several commands on one document as one undo step, all or nothing: steps (1-1000), each a command id (as the document's command list names it, e.g. comment.add) and its params (doc is the batch's). A step that fails takes back the steps before it, and the batch changes nothing and leaves no undo step. label names the undo step (default: the first step's name). Undo, redo, batches and commands that open, close or save documents cannot be steps.")
            .destructive()
            .with(schema(json!({ "doc": doc(), "steps": { "type": "array", "minItems": 1, "maxItems": 1000, "items": schema(json!({ "command": { "type": "string", "description": "A command id, e.g. comment.add." }, "params": { "type": "object", "description": "The command's parameters, without doc." } }), &["command"]) }, "label": { "type": "string", "description": "The undo step's name." } }), &["doc", "steps"])),
        t("command_list", "List commands", "Every registered Kition PDF command with its menu, shortcut, whether it is enabled now, and the tool that automates it.")
            .ro()
            .with(schema(json!({ "doc": doc(), "filter":{"type":"string"}, "enabledOnly":{"type":"boolean"} }), &[])),
        t("command_run", "Run a command", "Run a registry command through its headless tool. Pass that tool's arguments in params (see command_list). Unknown params are ignored with warnings; path confinement still applies.")
            .destructive().with(schema(json!({"id":{"type":"string"},"params":{"type":"object"}}), &["id"])),
        t("command_batch", "Run several commands", "Run steps in order (at most 1000). Returns completed/failed counts and per-step ok/result/error; stopOnError defaults to true.")
            .destructive().with(schema(json!({"steps":{"type":"array","items":schema(json!({"id":{"type":"string"},"params":{"type":"object"}}), &["id"])},"stopOnError":{"type":"boolean"}}), &["steps"])),
        t("file.inspect", "Inspect open documents", "With doc, return the document's details as file.properties answers them; otherwise return information for every open document (empty documents array when none are open).")
            .ro().with(schema(json!({"doc":doc()}), &[])),
        t("file.render", "Render a preview", "Render a PNG bounded by maxSize (default 1024), without changing or saving the document. Page defaults to 1; doc may be omitted when exactly one document is open.")
            .ro().with(schema(json!({"doc":doc(),"page":{"type":"integer","minimum":1},"maxSize":{"type":"integer","minimum":1,"maximum":4096,"description":"The longest side of the picture in pixels (default 1024)."}}), &[])),
        t("file.print", "Print", "The PDF to print, as the host's print dialog takes it: data (the document's current bytes in base64, with every edit, as Save would write them) and extension (pdf). With pages, only those pages. Changes nothing and does not save the document.")
            .ro()
            .cmd("print.dialog")
            .with(schema(json!({"doc":doc(),"pages":pages("to print (default: every page)")}), &["doc"])),
        t("view.comments", "Comments panel", "Shows or hides the comments panel (the editor's own panel follows the editor frame); answers whether it shows.")
            .ro()
            .cmd("view.comments")
            .with(schema(json!({"doc":doc(),"value":{"type":"boolean","description":"true shows the panel, false hides it. Without it, the panel toggles."}}), &["doc"])),
        t("edit.find", "Find", "The editor frame's find bar: finds text and steps through the matches. A call with new text or options, or after the document changed, searches again and shows the first match on or after page (with backward, the last before it); the same call again shows the next match (with backward, the previous), wrapping round. Answers count, current (the match shown, from 1; 0 without matches), match ({ page, areas } as text.find gives them, or null) and matches. Empty text clears the search.")
            .ro()
            .cmd("edit.find")
            .with(schema(json!({
                "doc": doc(),
                "text": { "type": "string", "description": "The text to find (whitespace-normalised). Empty clears the search." },
                "matchCase": { "type": "boolean", "default": false, "description": "Match upper and lower case as written." },
                "wholeWord": { "type": "boolean", "default": false, "description": "Only matches with no letter or digit right before or after them." },
                "backward": { "type": "boolean", "default": false, "description": "The previous match instead of the next." },
                "page": { "type": "integer", "minimum": 1, "description": "Where a new search starts (a page number from 1). Default: the first page." }
            }), &["doc", "text"])),
    ]
}

static TOOLS: std::sync::LazyLock<Vec<ToolDef>> = std::sync::LazyLock::new(tools);

pub(crate) fn find(name: &str) -> Option<&'static ToolDef> {
    TOOLS.iter().find(|t| t.name == name)
}

pub(crate) fn tool_for_command(id: &str) -> Option<&'static str> {
    TOOLS.iter().find(|t| t.command == Some(id)).map(|t| t.name)
}

/// Reject unknown and missing arguments (types are checked when each value is read).
pub(crate) fn check_args(def: &ToolDef, args: &Value) -> Result<(), ToolError> {
    let obj = args.as_object().ok_or_else(|| ToolError::InvalidArgs("arguments must be a JSON object".into()))?;
    let props = def.input_schema["properties"].as_object().cloned().unwrap_or_default();
    if let Some(k) = obj.keys().find(|k| !props.contains_key(*k)) {
        let known: Vec<&str> = props.keys().map(String::as_str).collect();
        return Err(ToolError::InvalidArgs(format!("{}: unknown argument {k:?} (expected: {})", def.name, known.join(", "))));
    }
    for r in def.input_schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if obj.get(r).is_none_or(Value::is_null) {
            return Err(ToolError::InvalidArgs(format!("{}: missing argument {r}", def.name)));
        }
    }
    Ok(())
}
