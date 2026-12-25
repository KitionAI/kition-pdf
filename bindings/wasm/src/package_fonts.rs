//! The file of the kit's own `resources/fonts/` folder a PDF needs (engine contract E9c), in a page: Droid
//! Sans Fallback, for a Chinese or Japanese font the file names and does not embed, and for such text
//! a command writes. A page names the first kind when the file opens. Text is written into the file
//! as outlines while its command runs, so a command says beforehand that it needs the font.
//! `kition_pdf_fonts::package` holds the face; none of this asks for anything in a process that has
//! no package (`kition-pdf`).

use std::cell::Cell;
use std::sync::Arc;

use kition_kit::fonts::FontUse;
use kition_pdf_engine::{AddedContent, Document};
use kition_pdf_fonts::package;
use serde_json::Value;

use crate::{PdfDocument, tool_name};

/// What a document knows of the package's font.
pub(crate) struct State {
    /// Whether the file needs it as it is, and the edit generation that was looked through.
    looked: Cell<Option<(u64, bool)>>,
    /// Whether the pages are drawn with it.
    drawn_with: bool,
    /// How often the pages were drawn again because it came ([`PdfDocument::draw_with_it`]).
    pub(crate) redrawn: u64,
}

impl Default for State {
    fn default() -> Self {
        Self { looked: Cell::new(None), drawn_with: package::came(), redrawn: 0 }
    }
}

/// Commands that write no text a page shows, by the first part of their ids. A comment's text shows
/// in a text box alone ([`shown_kind`]).
const SHOW_NO_TEXT: &[&str] = &["accessibility", "bookmark", "link", "ocr", "redaction", "signature"];

/// Whether a comment of `kind` shows its text on the page.
fn shown_kind(kind: &str) -> bool {
    matches!(kind, "textbox" | "callout" | "typewriter")
}

/// Every string in `value`, at any depth.
fn strings<'a>(value: &'a Value, found: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => found.push(text),
        Value::Array(items) => items.iter().for_each(|item| strings(item, found)),
        Value::Object(fields) => fields.values().for_each(|item| strings(item, found)),
        _ => {}
    }
}

/// The text of the document that `command` may write again without being given it: a style changes
/// how an item, a field or a text box is drawn, and a script sets one field from another.
fn written_again<'a>(doc: &'a Document, command: &str, found: &mut Vec<&'a str>) {
    let group = command.split_once('.').map_or(command, |(group, _)| group);
    // What an object model batch or a flatten touches is not told by its parameters.
    let all = matches!(command, "model.batch" | "file.flatten");
    if all || group == "content" {
        found.extend(doc.added.iter().filter_map(|item| match &item.content {
            AddedContent::Text(text) => Some(text.text.as_str()),
            AddedContent::Image(_) => None,
        }));
    }
    if all || matches!(group, "form" | "fillSign") {
        for field in doc.form.iter() {
            found.extend(field.value.iter().chain(&field.default).map(String::as_str));
            found.extend(field.options.iter().map(|(_, shown)| shown.as_str()));
        }
    }
    if all || group == "comment" {
        let shown = doc.info.annotations.iter().filter(|comment| comment.subtype == "FreeText");
        found.extend(shown.filter_map(|comment| comment.contents.as_deref()));
    }
}

/// Commands that draw pages while they run, which their answer or their file holds.
fn draws_pages(command: &str) -> bool {
    matches!(command, "page.render" | "file.render" | "file.export" | "file.print" | "comment.previewImage")
}

fn look_through(document: &PdfDocument, command: &str, params: &Value) {
    if command == "edit.batch" {
        for step in params.get("steps").and_then(Value::as_array).into_iter().flatten() {
            if let Some(inner) = step.get("command").and_then(Value::as_str).filter(|inner| *inner != "edit.batch") {
                look_through(document, inner, step.get("params").unwrap_or(&Value::Null));
            }
        }
        return;
    }
    let Some(doc) = document.doc() else { return };
    if draws_pages(command) {
        if doc.names_cjk_font_not_embedded() {
            package::cjk_stand_in();
        }
        return;
    }
    let name = tool_name(command);
    if document.tools().any(|tool| tool.name == name && tool.read_only) {
        return;
    }
    let shows_none = command.split_once('.').is_some_and(|(group, _)| SHOW_NO_TEXT.contains(&group))
        || matches!(command, "comment.reply" | "comment.resolve" | "comment.setReviewState")
        || (command == "comment.add" && !params.get("kind").and_then(Value::as_str).is_some_and(shown_kind));
    let mut found = Vec::new();
    if !shows_none {
        strings(params, &mut found);
        written_again(doc, command, &mut found);
    }
    package::want_for(&found);
}

/// The family of the package's font, if `command` needs it while it runs and it has not come.
pub(crate) fn of_command(document: &PdfDocument, command: &str, params: &Value) -> Vec<FontUse> {
    if !package::awaits() {
        return Vec::new();
    }
    look_through(document, command, params);
    package::wanted_families().into_iter().map(FontUse::family).collect()
}

/// A form an XFA packet describes gets its fields' values, drawn, while it opens.
pub(crate) fn to_open(bytes: &[u8]) -> Vec<String> {
    if package::awaits() && kition_pdf_cos::Document::open(Arc::new(bytes.to_vec())).is_ok_and(|file| has_xfa(&file)) {
        package::cjk_stand_in();
    }
    package::wanted()
}

fn has_xfa(file: &kition_pdf_cos::Document) -> bool {
    let catalog = file.root().map(|root| file.get(root));
    let form = catalog.as_ref().and_then(|catalog| catalog.as_dict()).and_then(|catalog| catalog.get(b"AcroForm")).map(|form| file.resolve(form));
    form.is_some_and(|form| form.as_dict().is_some_and(|form| form.contains(b"XFA")))
}

impl PdfDocument {
    /// The file the document needs and that has not come: for a font its pages name and do not
    /// embed, and for text drawn since that nothing else could draw.
    pub(crate) fn fonts_needed(&self) -> Vec<String> {
        if package::awaits()
            && let Some(doc) = self.doc()
        {
            // The page's own fonts say whether the whole file is worth looking through.
            let composite = || doc.info.fonts.iter().any(|font| font.kind == "Type0" && !font.embedded);
            let generation = doc.edit_generation();
            let needs = match self.package_fonts.looked.get() {
                Some((looked, needs)) if looked == generation => needs,
                _ => composite() && doc.names_cjk_font_not_embedded(),
            };
            self.package_fonts.looked.set(Some((generation, needs)));
            if needs {
                package::cjk_stand_in();
            }
        }
        package::wanted()
    }

    /// Draws every page again once the font came: a page drawn without it lacks its text. A font the
    /// host lent changes no page, since text in it is written when it is there.
    pub(crate) fn draw_with_it(&mut self) {
        if self.package_fonts.drawn_with || !package::came() {
            return;
        }
        self.package_fonts.drawn_with = true;
        self.auto.session_mut().draw_again(self.id);
        *self.renderer.get_mut() = None;
        self.paints.forget_stamps();
        self.package_fonts.redrawn += 1;
    }
}
