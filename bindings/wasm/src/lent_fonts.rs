//! Fonts the host lends (engine contract E9b): text added to a page is drawn in any font installed
//! where the host runs. A page's own text needs none here: its fonts are in the file, or drawn by
//! the renderer's stand-ins.

use kition_kit::fonts::{FontFamilyEntry, FontFile, FontUse};
use kition_pdf_engine::AddedContent;
use serde_json::Value;

use crate::{PdfDocument, tool_name};

fn font_use(font_family: &str, bold: bool, italic: bool) -> FontUse {
    FontUse { font_family: font_family.to_owned(), weight: Some(if bold { 700 } else { 400 }), italic: Some(italic) }
}

/// The added text items drawn from a font by its name: the name, bold and italic.
fn named(document: &PdfDocument) -> impl Iterator<Item = (&str, bool, bool)> {
    document.doc().into_iter().flat_map(|doc| &doc.added).filter_map(|item| match &item.content {
        AddedContent::Text(text) => text.face.as_deref().map(|face| (face, text.bold, text.italic)),
        AddedContent::Image(_) => None,
    })
}

/// The fonts of the text added to the document, which a later `content.set` draws again.
pub fn font_families(document: &PdfDocument) -> Vec<FontUse> {
    named(document).map(|(face, bold, italic)| font_use(face, bold, italic)).collect()
}

/// The fonts `command` draws text in: the text goes into the page while the command runs, so the
/// font has to be there first.
pub fn command_fonts(document: &PdfDocument, command: &str, params: &Value) -> Vec<FontUse> {
    let flag = |name: &str| params.get(name).and_then(Value::as_bool);
    let family = params.get("fontFamily").and_then(Value::as_str).filter(|family| !matches!(*family, "helvetica" | "times" | "courier"));
    match (tool_name(command), family) {
        ("page.addText", Some(family)) => vec![font_use(family, flag("bold").unwrap_or(false), flag("italic").unwrap_or(false))],
        // The styles the call leaves out are those of the item, which any of the added text may be.
        ("content.set", family) => named(document)
            .map(|(face, bold, italic)| font_use(family.unwrap_or(face), flag("bold").unwrap_or(bold), flag("italic").unwrap_or(italic)))
            .chain(family.map(|family| font_use(family, flag("bold").unwrap_or(false), flag("italic").unwrap_or(false))))
            .collect(),
        ("edit.batch", _) => {
            let steps = params.get("steps").and_then(Value::as_array).into_iter().flatten();
            steps
                .filter_map(|step| Some((step.get("command")?.as_str()?, step.get("params")?)))
                .filter(|(inner, _)| tool_name(inner) != "edit.batch")
                .flat_map(|(inner, given)| command_fonts(document, inner, given))
                .collect()
        }
        _ => Vec::new(),
    }
}

pub fn add_fonts(files: Vec<FontFile>) -> usize {
    let added = kition_pdf_fonts::lent_fonts().lend(files.into_iter().map(|file| (file.bytes, file.indices)).collect());
    if added > 0 {
        crate::fonts_changed();
    }
    added
}

pub fn set_font_families(families: &[FontFamilyEntry]) {
    let family = |entry: &FontFamilyEntry| kition_fontbook::Family { name: entry.font_family.clone(), local_names: entry.local_names.clone() };
    kition_pdf_fonts::lent_fonts().set_lendable(families.iter().map(family).collect());
}
