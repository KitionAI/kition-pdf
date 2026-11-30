//! Commands that take or write files, run on bytes (the in-page editor has no file system; the
//! host picks the files and saves what comes back): [`PdfDocument::execute_with_files`].
//!
//! The web engine's command list leaves out every tool that names a file
//! (`FILE_PARAMS`, `LEFT_OUT`); here such a tool runs with its file parameters naming files the
//! caller lends (`kition_pdf_automation::lent`), and the files it writes come back as bytes.
//!
//! Bytes cross the boundary in one buffer each way. Files: `(u32 LE name length, name UTF-8,
//! u64 LE length, bytes) * N`. The answer: `(u32 LE length, the command's answer as JSON)`, then
//! the files the command wrote, encoded the same way.

use serde_json::{Map, Value, json};

use kition_pdf_automation::lent::Files;

use crate::PdfDocument;

/// Tools no lent file makes usable here: they open, list, close or save this session's
/// documents (the host does), reach the system's printers or keychains, or run other commands.
const REFUSED: &[&str] = &[
    "doc_open",
    "doc_list",
    "doc_close",
    "doc_save",
    "doc_open_revision",
    "doc_print",
    "printers",
    "printer_options",
    "sign_keychain_ids",
    "sign_windows_ids",
    "command_list",
    "command_run",
    "command_batch",
];

/// Decodes files lent as `(u32 LE name length, name, u64 LE length, bytes) * N`.
pub fn decode_files(bytes: &[u8]) -> Result<Files, String> {
    let mut files = Vec::new();
    let mut rest = bytes;
    let bad = || "lent files are not (u32 name length, name, u64 length, bytes) * N".to_owned();
    while !rest.is_empty() {
        let (length, after) = rest.split_first_chunk::<4>().ok_or_else(bad)?;
        let length = usize::try_from(u32::from_le_bytes(*length)).map_err(|_| bad())?;
        let name = after.get(..length).ok_or_else(bad)?;
        let name = std::str::from_utf8(name).map_err(|_| "a lent file's name is not UTF-8".to_owned())?.to_owned();
        let after = after.get(length..).ok_or_else(bad)?;
        let (size, after) = after.split_first_chunk::<8>().ok_or_else(bad)?;
        let size = usize::try_from(u64::from_le_bytes(*size)).map_err(|_| bad())?;
        let data = after.get(..size).ok_or_else(bad)?;
        files.push((name, data.to_vec()));
        rest = after.get(size..).ok_or_else(bad)?;
    }
    Ok(files)
}

/// Encodes files the way [`decode_files`] reads them.
pub fn encode_files(files: &[(String, Vec<u8>)], out: &mut Vec<u8>) {
    for (name, data) in files {
        out.extend_from_slice(&u32::try_from(name.len()).unwrap_or(u32::MAX).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(data);
    }
}

impl PdfDocument {
    /// Runs `command` (any tool of the engine but [`REFUSED`]) on this document with `files` lent
    /// for its file parameters: `params` names them (`{"path": "photo.png"}`), and the answer is
    /// the command's result and the files it wrote. Nothing reaches a disk; a result the tool would
    /// open as another document comes back as a file. One edit is one undo step, as with
    /// [`kition_kit::KitDocument::execute`].
    pub fn execute_with_files(&mut self, command: &str, params: Value, files: Files) -> Result<(Value, Files), String> {
        let name = crate::tool_name(command);
        if REFUSED.contains(&name) {
            return Err(format!("{command}: not available here: the host opens, saves and prints documents"));
        }
        let tools = kition_pdf_automation::tools();
        let tool = tools.iter().find(|tool| tool.name == name).ok_or_else(|| format!("unknown command `{command}`"))?;
        let mut args = match params {
            Value::Object(map) => map,
            Value::Null => Map::new(),
            _ => return Err(format!("{command}: parameters must be an object")),
        };
        if args.contains_key("doc") {
            return Err(format!("{command}: unknown argument \"doc\": a command runs on the document it is called on; leave `doc` out"));
        }
        if tool.input_schema.get("properties").and_then(|properties| properties.get("doc")).is_some() {
            args.insert("doc".into(), json!(self.id.0));
        }
        let before: Vec<_> = self.auto.session().docs().iter().map(|doc| doc.id).collect();
        let answer = self.auto.call_with_files(tool.name, &Value::Object(args), files);
        // A tool that opened another document leaves it out of this one's session.
        let opened: Vec<_> = self.auto.session().docs().iter().map(|doc| doc.id).filter(|id| !before.contains(id)).collect();
        for id in opened {
            self.auto.session_mut().close(id);
        }
        let (contents, written) = answer.map_err(|error| error.to_string())?;
        let mut out: Vec<Value> = contents
            .into_iter()
            .map(|content| match content {
                kition_pdf_automation::Content::Json(value) => value,
                kition_pdf_automation::Content::Png { width, height, .. } => json!({ "image": { "width": width, "height": height } }),
            })
            .collect();
        Ok((if out.len() == 1 { out.remove(0) } else { Value::Array(out) }, written))
    }

    /// [`PdfDocument::execute_with_files`] with its files and answer in single buffers (the module
    /// documentation's encoding).
    pub fn execute_with_file_bytes(&mut self, command: &str, params: &str, files: &[u8]) -> Result<Vec<u8>, String> {
        let params: Value = if params.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(params).map_err(|error| format!("{command}: parameters are not JSON: {error}"))?
        };
        let (answer, written) = self.execute_with_files(command, params, decode_files(files)?)?;
        let answer = answer.to_string();
        let mut out = Vec::with_capacity(4 + answer.len() + written.iter().map(|(name, data)| 12 + name.len() + data.len()).sum::<usize>());
        out.extend_from_slice(&u32::try_from(answer.len()).unwrap_or(u32::MAX).to_le_bytes());
        out.extend_from_slice(answer.as_bytes());
        encode_files(&written, &mut out);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use kition_kit::KitDocument;
    use serde_json::json;

    use super::*;

    #[test]
    fn files_round_trip_and_bad_buffers_are_refused() {
        let files = vec![("a.png".to_owned(), vec![1, 2, 3]), ("in/b.pdf".to_owned(), Vec::new())];
        let mut bytes = Vec::new();
        encode_files(&files, &mut bytes);
        assert_eq!(decode_files(&bytes).unwrap(), files);
        assert!(decode_files(&bytes[..bytes.len() - 1]).is_err());
        assert!(decode_files(&[255, 255, 255, 255]).is_err());
        assert!(decode_files(&[]).unwrap().is_empty());
    }

    #[test]
    fn a_file_command_runs_on_lent_bytes_and_answers_its_files() {
        let mut other = PdfDocument::create("Other.pdf", 300, 200).unwrap();
        other.execute("page.insertBlank", json!({ "at": 2 })).unwrap();
        let other = other.save(None).unwrap();
        let mut doc = PdfDocument::create("Main.pdf", 612, 792).unwrap();
        // Pages from a lent file: one undo step, the session still holds one document.
        let (_, written) =
            doc.execute_with_files("page_insert_file", json!({ "path": "other.pdf", "at": 2 }), vec![("other.pdf".into(), other)]).unwrap();
        assert!(written.is_empty());
        assert_eq!(doc.inspect().unwrap()["pages"].as_array().map(Vec::len), Some(3));
        assert_eq!(doc.auto.session().docs().len(), 1);
        // An extract comes back as a file, and opens no document.
        let mut files = Vec::new();
        encode_files(&[], &mut files);
        let answer = doc.execute_with_file_bytes("page_extract", r#"{"pages":[2,3],"out":"pages.pdf"}"#, &files).unwrap();
        let (length, rest) = answer.split_first_chunk::<4>().unwrap();
        let length = u32::from_le_bytes(*length) as usize;
        let result: Value = serde_json::from_slice(&rest[..length]).unwrap();
        assert!(result.get("document").is_none(), "{result}");
        let written = decode_files(&rest[length..]).unwrap();
        assert_eq!(written.len(), 1);
        assert_eq!(written[0].0, "pages.pdf");
        assert_eq!(PdfDocument::open("pages.pdf", &written[0].1).unwrap().inspect().unwrap()["pages"].as_array().map(Vec::len), Some(2));
        assert_eq!(doc.auto.session().docs().len(), 1);
        // The undo of the inserted pages is one step.
        doc.execute("edit.undo", json!({})).unwrap();
        assert_eq!(doc.inspect().unwrap()["pages"].as_array().map(Vec::len), Some(1));
        // Refused: the host's tools, another document, a name that climbs out.
        assert!(doc.execute_with_files("doc_save", json!({ "path": "x.pdf" }), Vec::new()).is_err());
        assert!(doc.execute_with_files("page_insert_file", json!({ "doc": 1, "path": "a.pdf", "at": 1 }), Vec::new()).is_err());
        assert!(doc.execute_with_files("page_insert_file", json!({ "path": "../a.pdf", "at": 1 }), vec![("a.pdf".into(), Vec::new())]).is_err());
        assert_eq!(doc.inspect().unwrap()["pages"].as_array().map(Vec::len), Some(1));
    }
}
