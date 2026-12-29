//! The parameters of this kit's commands that name files or folders on disk (KHP A28), declared
//! as typed files in the commands' schemas (`kition_kit::files`): the host resolves the path inside
//! the workspace and lends the file's bytes ([`lend`]); the kit opens nothing itself. A tool's other
//! file parameters are left out of its schema and refused (`crate::names_a_file`).

use kition_kit::files::FileParam;
use kition_pdf_automation::lent::Files;
use serde_json::{Map, Value};

/// Every file or folder parameter of the kit's commands.
pub const FILES: &[FileParam] = &[FileParam::read("file.compare", "path", &["pdf"]), FileParam::read("file.compareMark", "path", &["pdf"])];

/// The commands of [`FILES`] an agent may use all the same: they read their file through the host.
pub const SANDBOXED: &[&str] = &["file.compare", "file.compareMark"];

/// Parameters that name another open document. This session holds one document, so they are left
/// out of the schemas and refused: the other document is named by its file.
pub const OTHER_DOCUMENT: &[(&str, &str)] = &[("file.compare", "other"), ("file.compareMark", "other")];

/// Whether `key` of `command` is a file the host lends ([`FILES`]).
pub fn lends(command: &str, key: &str) -> bool {
    FILES.iter().any(|file| file.command == command && file.param == key)
}

/// The files `args` of `command` name, read through the host, each under its own name, which
/// stands in `args` for its path (the tool reads lent files by name).
pub fn lend(command: &str, args: &mut Map<String, Value>) -> Result<Files, String> {
    let mut files = Files::new();
    for file in FILES.iter().filter(|file| file.command == command) {
        let Some(value) = args.get_mut(file.param) else { continue };
        let path =
            value.as_str().filter(|path| !path.is_empty()).ok_or_else(|| format!("{command}: `{}` is a file's path in the workspace", file.param))?;
        let bytes = kition_kit::host::read(path).map_err(|error| format!("{command}: {error}"))?;
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned();
        *value = Value::String(name.clone());
        files.push((name, bytes));
    }
    Ok(files)
}

#[cfg(test)]
mod file_param_tests {
    use kition_kit::KitDocument;

    use super::*;

    /// Parameters whose names read like files but are not: the bookmark tools' `path` (the
    /// binding's own list, which lets those tools into the web engine).
    const NOT_FILES: &[(&str, &str)] = crate::NOT_FILES;

    #[test]
    fn every_file_parameter_is_declared() {
        let doc = crate::PdfDocument::create("Untitled.pdf", 64, 64).unwrap_or_else(|error| panic!("{error}"));
        let problems = kition_kit::files::check(&doc.commands(), FILES, NOT_FILES);
        assert!(problems.is_empty(), "{problems:#?}");
    }

    #[test]
    fn an_older_version_is_named_by_its_file_alone() {
        let commands = crate::PdfDocument::create("Untitled.pdf", 64, 64).unwrap_or_else(|error| panic!("{error}")).commands();
        for id in SANDBOXED {
            assert!(FILES.iter().any(|file| file.command == *id), "{id} names no declared file");
            let schema = commands.iter().find(|command| command.id == *id).and_then(|command| command.schema.clone()).unwrap_or_default();
            assert_eq!(kition_kit::schema::file_params(&schema), ["path"], "{id}: {schema}");
            assert_eq!((&schema["path"]["required"], schema.get("other")), (&Value::Bool(true), None), "{id}: {schema}");
        }
    }
}
