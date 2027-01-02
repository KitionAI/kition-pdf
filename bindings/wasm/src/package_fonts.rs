//! The files of the kit's own a PDF needs (engine contract E9c), in a page and in the headless
//! program: for a font the file names and does not embed, when it is a Chinese or Japanese one or shows
//! characters the standard fonts lack, and for Chinese, Japanese or Arabic text a command writes. A document names the first kind when the file opens. Text
//! is written into the file as outlines while its command runs, so a command says beforehand which
//! fonts it needs. `kition_pdf_fonts::package` holds the faces; none of this asks for anything in a
//! process that has the fonts it is given.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::Arc;

use kition_kit::fonts::FontUse;
use kition_pdf_engine::projection::engine_kind;
use kition_pdf_engine::{AddedContent, BlockStyle, Document, Edit, FontFamily, FontsNotEmbedded};
use kition_pdf_fonts::package;
use kition_pdf_render::{RenderRequest, RequestKind};
use serde_json::Value;

use crate::{PdfDocument, tool_name};

/// What a document knows of the kit's fonts.
pub(crate) struct State {
    /// The fonts the file names and does not embed, and the edit generation that was looked through.
    looked: RefCell<Option<(u64, FontsNotEmbedded)>>,
    /// How many of the kit's fonts were there when the pages were drawn.
    drawn_with: usize,
    /// How often the pages were drawn again because one came ([`PdfDocument::draw_with_them`]).
    pub(crate) redrawn: u64,
    /// The pages shown while one was still to come.
    shown: RefCell<BTreeSet<usize>>,
    /// Those whose text was looked through for it, and the edit generation they were in.
    read: RefCell<(u64, BTreeSet<usize>)>,
}

/// The pages looked through before any is shown: as many as a window shows at first.
const FIRST_PAGES: usize = 2;

impl Default for State {
    fn default() -> Self {
        Self { looked: RefCell::new(None), drawn_with: package::came(), redrawn: 0, shown: RefCell::default(), read: RefCell::default() }
    }
}

/// Commands that write no text a page shows, by the first part of their ids. A comment's text shows
/// in a text box alone, and its author on a stamp ([`shown_kind`]).
const SHOW_NO_TEXT: &[&str] = &["accessibility", "bookmark", "link", "ocr", "signature"];

/// Whether a comment of `kind`, as an agent (`textBox`) or the editor (`textbox`) says it, shows words
/// it is given on the page.
fn shown_kind(kind: &str) -> bool {
    matches!(engine_kind(kind), "textbox" | "callout" | "typewriter" | "stamp")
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
fn written_again<'a>(doc: &'a Document, captions: &'a [String], command: &str, found: &mut Vec<&'a str>) {
    let group = command.split_once('.').map_or(command, |(group, _)| group);
    // What an object model batch or a flatten touches is not told by its parameters.
    let all = matches!(command, "model.batch" | "file.flatten");
    // Taking hidden information away makes the fields page content.
    let fields = all || matches!(group, "form" | "fillSign") || command == "file.removeHidden";
    if all || group == "content" {
        found.extend(doc.added.iter().filter_map(|item| match &item.content {
            AddedContent::Text(text) => Some(text.text.as_str()),
            AddedContent::Image(_) => None,
        }));
    }
    if fields {
        for field in doc.form.iter() {
            found.extend(field.value.iter().chain(&field.default).map(String::as_str));
            found.extend(field.options.iter().map(|(_, shown)| shown.as_str()));
        }
    }
    if all || group == "comment" {
        let shown = doc.info.annotations.iter().filter(|comment| comment.subtype == "FreeText");
        found.extend(shown.filter_map(|comment| comment.contents.as_deref()));
    }
    found.extend(captions.iter().map(String::as_str));
}

/// Whether `command` may draw the document's captions again ([`Document::captions`]): a measurement's
/// label and a stamp's name are drawn with their comment, what a redaction mark says once it is
/// applied, and a button's caption with its field.
fn draws_captions(command: &str) -> bool {
    matches!(command, "model.batch" | "file.flatten" | "file.removeHidden" | "redaction.apply")
        || ["comment.", "form.", "measure."].iter().any(|group| command.starts_with(group))
}

/// Commands that draw pages while they run, which their answer or their file holds.
fn draws_pages(command: &str) -> bool {
    matches!(command, "page.render" | "file.render" | "file.export" | "file.print" | "comment.previewImage")
}

/// Asks for the faces that draw `fonts`.
fn want_stand_ins(fonts: &FontsNotEmbedded) {
    for font in &fonts.cjk {
        kition_pdf_render::want_stand_ins(&font.name, font.japanese, font.serif);
    }
    for font in &fonts.others {
        kition_pdf_render::want_characters(&font.name, font.serif, font.characters.iter().copied());
    }
}

/// Asks for what `text.edit` draws its text with: it depends on the page's own font, so the edit is
/// tried on a copy.
fn try_text_edit(document: &PdfDocument, doc: &Document, params: &Value) {
    // The editor names the text by its places, an agent by its id.
    let by_id = || crate::agent::params("text.edit", params.clone(), &document.objects()).unwrap_or_default();
    let params = &if params.get("page").is_some_and(Value::is_u64) { params.clone() } else { by_id() };
    let flag = |name: &str| params.get(name).and_then(Value::as_bool);
    let index = |name: &str| params.get(name).and_then(Value::as_u64).and_then(|at| usize::try_from(at).ok()?.checked_sub(1));
    let text = params.get("text").and_then(Value::as_str).map(str::to_owned);
    let Some(page) = index("page") else { return };
    let edit = match (index("paragraph"), index("line"), text) {
        (Some(block), _, text) => {
            let family = match params.get("fontFamily").and_then(Value::as_str) {
                Some("helvetica") => Some(FontFamily::Helvetica),
                Some("times") => Some(FontFamily::Times),
                Some("courier") => Some(FontFamily::Courier),
                _ => None,
            };
            let Some(known) = doc.text_blocks(page).get(block).cloned() else { return };
            let bold = || flag("bold").or_else(|| doc.bold_of(page, std::slice::from_ref(&known)).first().copied().flatten()).unwrap_or(known.bold);
            let style = BlockStyle {
                family: family.map(|family| (family, bold(), flag("italic").unwrap_or(known.italic))),
                bold: flag("bold"),
                italic: flag("italic"),
                ..BlockStyle::default()
            };
            let text = text.unwrap_or(known.text);
            Edit::EditTextBlock { page, block, text, style }
        }
        (None, Some(line), Some(text)) => Edit::EditTextLine { page, line, text },
        _ => return,
    };
    doc.try_text_edit(&edit);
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
        want_stand_ins(&doc.fonts_not_embedded());
        return;
    }
    if command == "text.edit" {
        try_text_edit(document, doc, params);
        return;
    }
    let name = tool_name(command);
    if document.tools().any(|tool| tool.name == name && tool.read_only) {
        return;
    }
    let shows_none = command.split_once('.').is_some_and(|(group, _)| SHOW_NO_TEXT.contains(&group))
        || matches!(command, "comment.reply" | "comment.resolve" | "comment.setReviewState")
        || (command == "comment.add" && !params.get("kind").and_then(Value::as_str).is_some_and(shown_kind));
    let captions = if !shows_none && draws_captions(command) { doc.captions() } else { Vec::new() };
    let mut found = Vec::new();
    if command == "redaction.mark" {
        // The words it looks for are on the pages already.
        found.extend(params.get("overlay").and_then(Value::as_str));
    } else if !shows_none {
        strings(params, &mut found);
        // A stamp says who set it.
        found.extend(document.auto.comment_name().filter(|_| params.get("kind").and_then(Value::as_str) == Some("stamp")));
        written_again(doc, &captions, command, &mut found);
    }
    package::want_for(&found);
}

/// The families of the kit's fonts `command` needs while it runs and that have not come.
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
    /// The files the document needs and that have not come: for a font its pages name and do not
    /// embed, and for text drawn since that nothing else could draw.
    pub(crate) fn fonts_needed(&self) -> Vec<String> {
        if package::awaits()
            && let Some(doc) = self.doc()
        {
            // The page's own fonts say whether the whole file is worth looking through.
            let composite = || doc.info.fonts.iter().any(|font| font.kind == "Type0" && !font.embedded);
            let generation = doc.edit_generation();
            let mut looked = self.package_fonts.looked.borrow_mut();
            if looked.as_ref().is_none_or(|(at, _)| *at != generation) {
                *looked = Some((generation, if composite() { doc.fonts_not_embedded() } else { FontsNotEmbedded::default() }));
            }
            if let Some((_, fonts)) = looked.as_ref() {
                want_stand_ins(fonts);
            }
        }
        package::wanted()
    }

    /// The view shows this part of the canvas, whose pages may need a font still to come.
    pub(crate) fn shows(&self, x0: f64, y0: f64, x1: f64, y1: f64) {
        if !package::awaits() {
            return;
        }
        let in_view = |area: &crate::PageArea| area.x < x1 && area.x + area.w > x0 && area.y < y1 && area.y + area.h > y0;
        self.package_fonts.shown.borrow_mut().extend(self.areas().iter().enumerate().filter(|(_, area)| in_view(area)).map(|(index, _)| index));
    }

    /// The characters of the pages shown that a font still to come draws, for a font of the system to draw until
    /// then. A page's text is read once.
    pub(crate) fn text_to_draw(&self) -> Vec<kition_kit::fonts::InterimText> {
        let Some(doc) = self.doc() else { return Vec::new() };
        if self.fonts_needed().is_empty() {
            return Vec::new();
        }
        let mut read = self.package_fonts.read.borrow_mut();
        if read.0 != doc.edit_generation() {
            *read = (doc.edit_generation(), BTreeSet::new());
        }
        let shown = self.package_fonts.shown.borrow();
        let pages: Vec<usize> = if shown.is_empty() { (0..self.areas().len().min(FIRST_PAGES)).collect() } else { shown.iter().copied().collect() };
        for page in pages {
            if read.1.insert(page) {
                let request = RenderRequest { page, kind: RequestKind::Text, scale: 1.0, ..RenderRequest::default() };
                let text = self.with_renderer(|renderer| renderer.pages.render(request)).and_then(|page| page.text);
                text.iter().flat_map(|text| &text.glyphs).for_each(|glyph| package::want_text(&glyph.text));
            }
        }
        let text = |text: kition_fontbook::interim::InterimText| kition_kit::fonts::InterimText {
            path: format!("{}/{}", kition_kit::resources::FONTS, text.file),
            family: text.family.to_owned(),
            weight: text.weight,
            italic: text.italic,
            characters: text.characters,
        };
        package::interim_text().into_iter().map(text).collect()
    }

    /// Draws every page again once a font came: a page drawn without it lacks its text or shows it in
    /// another face. A font the host lent changes no page, since text in it is written when it is there.
    pub(crate) fn draw_with_them(&mut self) {
        let came = package::came();
        if self.package_fonts.drawn_with == came {
            return;
        }
        self.package_fonts.drawn_with = came;
        self.auto.session_mut().draw_again(self.id);
        *self.renderer.get_mut() = None;
        self.paints.forget_stamps();
        self.package_fonts.redrawn += 1;
    }
}
