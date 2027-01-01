//! `file.export` (KitCommon CM-F; `kit.json`'s `exports` and `agent.export`): the pages as
//! pictures (`png`, `jpg`), their words (`txt`), or the document as a Word file or a web page
//! (`docx`, `html`), made by the engine's own exporters from the document as it is, unsaved edits
//! included. It writes no file: one is answered in base64 (`data`), several pictures as outputs
//! the host takes ([`kition_kit::KitDocument::take_output`]).

use base64::Engine as _;
use kition_kit::KitCommand;
use kition_pdf_engine::compare::{Exported, OfficeFormat};
use kition_pdf_engine::export::{Exporter, ImageFormat};
use serde_json::{Value, json};

use super::PdfDocument;

/// The command's id.
pub const EXPORT: &str = "file.export";

/// The formats, as `kit.json`'s `exports` lists them, with their types.
pub const FORMATS: &[(&str, &str)] = &[
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("txt", "text/plain"),
    ("docx", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
    ("html", "text/html"),
];

/// The parameters of some formats only (CM-F3): refused with another.
const FORMAT_PARAMS: &[(&str, &[&str])] = &[("dpi", &["png", "jpg"]), ("quality", &["jpg"])];

/// The resolutions a picture is drawn at, and the one without `dpi`.
const DPI: std::ops::RangeInclusive<f64> = 18.0..=1200.0;
const DEFAULT_DPI: f64 = 150.0;
const DEFAULT_QUALITY: u8 = 92;

fn schema() -> Value {
    let formats: Vec<&str> = FORMATS.iter().map(|(format, _)| *format).collect();
    json!({
        "format": { "type": "string", "enum": formats, "required": true, "description": "png or jpg: the pages as pictures, one each. txt: the pages' words in reading order. docx: a Word document of the pages' paragraphs, tables and pictures, with their headers and footers. html: the same as a web page. Watermarks, backgrounds and the numbers of lines are left out of both." },
        "pages": { "type": "string", "description": "The pages, counted from 1, in one string of numbers and ranges: \"2\", \"1-3\" or \"1-3,5\" (not page ids). Without it all pages, and the first page for a picture." },
        "dpi": { "type": "number", "unit": "dpi", "minimum": DPI.start(), "maximum": DPI.end(), "default": DEFAULT_DPI, "description": "The picture's resolution. A page too large for it is drawn at the most it allows. Formats: png, jpg." },
        "quality": { "type": "integer", "minimum": 1, "maximum": 100, "default": DEFAULT_QUALITY, "description": "The JPEG quality, from 1 to 100. Formats: jpg." }
    })
}

/// The catalog entry of `file.export`.
pub(super) fn command() -> KitCommand {
    let mut output = kition_kit::outputs::output_schema();
    if let Some(properties) = output.get_mut("properties").and_then(Value::as_object_mut) {
        // Several pictures are outputs; one file is `data`.
        if let Some(outputs) = properties.get_mut("outputs").and_then(Value::as_object_mut) {
            outputs.remove("required");
        }
        properties.insert("data".into(), json!({ "type": "string", "description": "The file, in base64, when there is one." }));
        properties.insert("extension".into(), json!({ "type": "string", "description": "The file's extension." }));
        properties.insert("mime".into(), json!({ "type": "string", "description": "The file's type." }));
        properties.insert("dpi".into(), json!({ "type": "number", "description": "The resolution the picture was drawn at." }));
        let warnings = "docx, html: the pages that could not be read in full, and why; the file holds what could be read.";
        properties.insert("warnings".into(), json!({ "type": "array", "items": { "type": "string" }, "description": warnings }));
    }
    KitCommand {
        id: EXPORT.to_owned(),
        title: "Export…".to_owned(),
        description: "Makes a file of the document in another format: pictures of its pages, their text, a Word document or a web page. The document does not change.".to_owned(),
        menu: None,
        shortcut: None,
        params: Some("format: png | jpg | txt | docx | html, pages?: \"1-3,5\", dpi?: number, quality?: integer".to_owned()),
        schema: Some(schema()),
        output_schema: Some(output),
        keywords: ["convert", "image", "picture", "word", "text", "web"].map(str::to_owned).to_vec(),
        mutates: false,
        enabled: true,
        ..KitCommand::default()
    }
}

/// The pages `text` names ("1-3,5", counted from 1) of `count`, from 0, each once in the order given.
fn pages_named(text: &str, count: usize) -> Result<Vec<usize>, String> {
    let malformed = || format!("{EXPORT}: `pages` is {text:?}: page numbers and ranges counted from 1, separated by commas (\"1-3,5\")");
    let page = |part: &str| -> Result<usize, String> {
        let n: usize = part.trim().parse().map_err(|_| malformed())?;
        if n == 0 || n > count {
            return Err(format!("{EXPORT}: `pages` names page {n}: the document has {count}, counted from 1"));
        }
        Ok(n - 1)
    };
    let mut out = Vec::new();
    let mut named = vec![false; count];
    for part in text.split(',') {
        let (from, to) = match part.split_once('-') {
            Some((from, to)) => (page(from)?, page(to)?),
            None => {
                let one = page(part)?;
                (one, one)
            }
        };
        if from > to {
            return Err(format!("{EXPORT}: `pages` has the range {:?}, which runs backwards: write the lower page first", part.trim()));
        }
        for index in from..=to {
            if let Some(seen) = named.get_mut(index)
                && !std::mem::replace(seen, true)
            {
                out.push(index);
            }
        }
    }
    Ok(out)
}

impl PdfDocument {
    /// Runs `file.export`.
    pub(super) fn export_file(&mut self, params: &Value) -> Result<Value, String> {
        if !params.is_object() {
            return Err(format!("{EXPORT}: parameters must be an object with a `format`"));
        }
        kition_kit::schema::refuse_unknown(EXPORT, &schema(), params)?;
        let given = |key: &str| params.get(key).filter(|value| !value.is_null());
        let names = || FORMATS.iter().map(|(format, _)| *format).collect::<Vec<_>>().join(", ");
        let (format, mime) = match given("format") {
            None => return Err(format!("{EXPORT}: `format` is missing: one of {}", names())),
            Some(value) => value
                .as_str()
                .and_then(|asked| FORMATS.iter().find(|(format, _)| *format == asked))
                .copied()
                .ok_or_else(|| format!("{EXPORT}: `format` is {value}: one of {}", names()))?,
        };
        for (key, formats) in FORMAT_PARAMS {
            if given(key).is_some() && !formats.contains(&format) {
                return Err(format!("{EXPORT}: `{key}` does not apply to {format}: it is for {}", formats.join(", ")));
            }
        }
        let dpi = match given("dpi") {
            None => DEFAULT_DPI,
            Some(value) => value
                .as_f64()
                .filter(|dpi| DPI.contains(dpi))
                .ok_or_else(|| format!("{EXPORT}: `dpi` is a resolution from {} to {} (got {value})", DPI.start(), DPI.end()))?,
        };
        let quality = match given("quality") {
            None => DEFAULT_QUALITY,
            Some(value) => value
                .as_u64()
                .and_then(|quality| u8::try_from(quality).ok())
                .filter(|quality| (1..=100).contains(quality))
                .ok_or_else(|| format!("{EXPORT}: `quality` is a whole number from 1 to 100 (got {value})"))?,
        };
        let doc = self.doc().ok_or("the document is not open")?;
        let count = doc.info.pages.len();
        let asked = match given("pages") {
            None => None,
            Some(Value::String(text)) => Some(pages_named(text, count)?),
            Some(other) => return Err(format!("{EXPORT}: `pages` is a string of page numbers and ranges (\"1-3,5\"), not {other}")),
        };
        let one = |bytes: Vec<u8>, dpi: Option<f64>| {
            let mut answer = json!({ "data": base64::engine::general_purpose::STANDARD.encode(bytes), "extension": format, "mime": mime });
            if let Some(dpi) = dpi {
                answer["dpi"] = json!(dpi);
            }
            answer
        };
        // A page that is damaged in part is in the file as far as it could be read, which the answer says.
        let made = |file: Exported| {
            let mut answer = one(file.bytes, None);
            if !file.warnings.is_empty() {
                answer["warnings"] = json!(file.warnings);
            }
            answer
        };
        let all = || (0..count).collect::<Vec<_>>();
        let picture = match format {
            "txt" => {
                let text = Exporter::new(doc).text_of(&asked.unwrap_or_else(all))?;
                return Ok(one(text.into_bytes(), None));
            }
            "docx" => return Ok(made(doc.exported(OfficeFormat::Docx, asked.as_deref())?)),
            "html" => return Ok(made(doc.exported(OfficeFormat::Html, asked.as_deref())?)),
            "jpg" => ImageFormat::Jpeg { quality },
            _ => ImageFormat::Png,
        };
        // A picture holds one page: the first without `pages`.
        let pages = asked.unwrap_or_else(|| vec![0]);
        let mut exporter = Exporter::new(doc);
        if let [page] = pages[..] {
            return Ok(one(exporter.image(page, dpi, picture)?, Some(exporter.dpi_used(page, dpi))));
        }
        let name = doc.name.as_str();
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem).to_owned();
        let mut pictures = Vec::with_capacity(pages.len());
        for page in pages {
            pictures.push((page, exporter.image(page, dpi, picture)?));
        }
        // An earlier export's pictures nobody took go when new ones are made.
        self.outputs.clear();
        let made: Vec<_> =
            pictures.into_iter().map(|(page, bytes)| self.outputs.keep(bytes, &format!("{stem} {}.{format}", page + 1), mime)).collect();
        Ok(kition_kit::outputs::answer(&made))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_numbers_and_ranges_each_once() {
        assert_eq!(pages_named("1-3,5", 5), Ok(vec![0, 1, 2, 4]));
        assert_eq!(pages_named(" 3 , 1-3 ", 3), Ok(vec![2, 0, 1]), "in the order given, a page once");
        for refused in ["", "0", "4", "3-1", "1-", "a", "1,,2"] {
            assert!(pages_named(refused, 3).is_err(), "{refused:?}");
        }
    }
}
