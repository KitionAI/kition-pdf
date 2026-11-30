//! Files lent in memory, for a caller with no file system (Kition's in-page editor, where the web
//! engine reaches no disk): [`with_files`] runs a tool with the bytes a host gave for its file
//! parameters and takes back what the tool wrote, instead of reading and writing paths.
//!
//! While files are lent, a tool's path names a lent file: a relative name with `/` between its
//! parts (`photo.png`, `out/page-1.pdf`), never absolute and never climbing with `..`. A read
//! finds the bytes lent under that name, a write keeps the bytes under it (the latest write wins),
//! a folder is any name the lent or written files sit under, and nothing touches a disk. Tools
//! that would open their result as another document write it under a name instead.
//!
//! The store is the calling thread's, so a tool run on another thread sees no lent files.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// Files by name: what a caller lends, and what a run writes.
pub type Files = Vec<(String, Vec<u8>)>;

/// Lent bytes may not exceed this in all (a host lends what a person picked, not a disk).
pub const MAX_LENT_BYTES: usize = 1 << 30;
/// Nor may a run write more than this in all.
pub const MAX_WRITTEN_BYTES: usize = 1 << 30;
/// How many files one run may be lent.
pub const MAX_LENT_FILES: usize = 4096;

#[derive(Default)]
struct Lent {
    inputs: BTreeMap<String, Vec<u8>>,
    outputs: BTreeMap<String, Vec<u8>>,
    written: usize,
}

thread_local! {
    static LENT: RefCell<Option<Lent>> = const { RefCell::new(None) };
}

/// Why a lent run could not start or a lent name is refused.
fn refused(message: String) -> String {
    format!("{message} (a lent file is named relatively, like photo.png or out/page-1.pdf)")
}

/// `name` as a lent file's key: relative, `/` between its parts, no `.` or `..`, not empty.
pub fn key(name: &str) -> Result<String, String> {
    let mut parts = Vec::new();
    for part in Path::new(&name.replace('\\', "/")).components() {
        match part {
            Component::Normal(part) => {
                let part = part.to_str().ok_or_else(|| refused(format!("{name}: not a valid file name")))?;
                parts.push(part.to_owned());
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(refused(format!("{name}: a lent file has a relative name that does not climb out")));
            }
        }
    }
    if parts.is_empty() {
        return Err(refused(format!("{name:?}: not a file name")));
    }
    Ok(parts.join("/"))
}

/// Whether files are lent on this thread now.
pub fn active() -> bool {
    LENT.with(|lent| lent.borrow().is_some())
}

/// Runs `run` with `files` (name, bytes) lent; answers what it returned and the files it wrote,
/// in name order. Fails before running when a name is refused, two files share a name, or they
/// are too many or too large. Lending again inside a run is refused.
pub fn with_files<T>(files: Files, run: impl FnOnce() -> T) -> Result<(T, Files), String> {
    if active() {
        return Err("files are already lent to a run on this thread".into());
    }
    if files.len() > MAX_LENT_FILES {
        return Err(format!("{} files lent; at most {MAX_LENT_FILES}", files.len()));
    }
    let mut store = Lent::default();
    let mut total = 0usize;
    for (name, bytes) in files {
        let key = key(&name)?;
        total = total.saturating_add(bytes.len());
        if total > MAX_LENT_BYTES {
            return Err(format!("the lent files are larger than {MAX_LENT_BYTES} bytes in all"));
        }
        if store.inputs.insert(key.clone(), bytes).is_some() {
            return Err(format!("two lent files are named {key}"));
        }
    }
    LENT.with(|lent| *lent.borrow_mut() = Some(store));
    // Taken back however `run` ends (it returns errors rather than panicking, but a guard is cheap).
    struct Return;
    impl Drop for Return {
        fn drop(&mut self) {
            LENT.with(|lent| lent.borrow_mut().take());
        }
    }
    let guard = Return;
    let value = run();
    let outputs = LENT.with(|lent| lent.borrow_mut().take().map(|store| store.outputs.into_iter().collect()).unwrap_or_default());
    drop(guard);
    Ok((value, outputs))
}

/// The path a tool's `path` stands for while files are lent (its key as a relative path).
pub(crate) fn path(name: &str) -> Result<PathBuf, String> {
    key(name).map(PathBuf::from)
}

fn key_of(path: &Path) -> Option<String> {
    key(&path.to_string_lossy()).ok()
}

/// The bytes lent under `path`; `None` when no files are lent (read the disk).
pub(crate) fn read(path: &Path) -> Option<Result<Vec<u8>, String>> {
    LENT.with(|lent| {
        let lent = lent.borrow();
        let store = lent.as_ref()?;
        let found = key_of(path).and_then(|key| store.inputs.get(&key).or_else(|| store.outputs.get(&key)).cloned());
        Some(found.ok_or_else(|| format!("{}: no file was lent under this name", path.display())))
    })
}

/// Keeps `bytes` written to `path`; `None` when no files are lent (write the disk).
pub(crate) fn write(path: &Path, bytes: &[u8]) -> Option<Result<(), String>> {
    LENT.with(|lent| {
        let mut lent = lent.borrow_mut();
        let store = lent.as_mut()?;
        let Some(key) = key_of(path) else { return Some(Err(format!("{}: not a lent file name", path.display()))) };
        let previous = store.outputs.get(&key).map_or(0, Vec::len);
        let written = store.written.saturating_sub(previous).saturating_add(bytes.len());
        if written > MAX_WRITTEN_BYTES {
            return Some(Err(format!("{}: the run wrote more than {MAX_WRITTEN_BYTES} bytes in all", path.display())));
        }
        store.written = written;
        store.outputs.insert(key, bytes.to_vec());
        Some(Ok(()))
    })
}

/// Whether a lent or written file is named `path`; `None` when no files are lent.
pub(crate) fn exists(path: &Path) -> Option<bool> {
    LENT.with(|lent| {
        let lent = lent.borrow();
        let store = lent.as_ref()?;
        let key = key_of(path)?;
        Some(store.inputs.contains_key(&key) || store.outputs.contains_key(&key) || is_folder_in(store, &key))
    })
}

/// Whether `path` is a folder of the lent or written files; `None` when no files are lent.
pub(crate) fn is_folder(path: &Path) -> Option<bool> {
    LENT.with(|lent| {
        let lent = lent.borrow();
        let store = lent.as_ref()?;
        Some(key_of(path).is_some_and(|key| is_folder_in(store, &key)))
    })
}

fn is_folder_in(store: &Lent, key: &str) -> bool {
    let prefix = format!("{key}/");
    store.inputs.keys().chain(store.outputs.keys()).any(|name| name.starts_with(&prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_relative_and_never_climb() {
        assert_eq!(key("photo.png").unwrap(), "photo.png");
        assert_eq!(key("./out/a.pdf").unwrap(), "out/a.pdf");
        assert_eq!(key("out\\b.pdf").unwrap(), "out/b.pdf");
        // `..` is refused anywhere, even where it would stay inside.
        for bad in ["", ".", "../x", "a/../../x", "/etc/passwd", "a/../b"] {
            assert!(key(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_run_reads_what_was_lent_and_gives_back_what_it_wrote() {
        let ((), written) = with_files(vec![("in/a.png".into(), vec![1, 2, 3])], || {
            assert!(active());
            assert_eq!(read(Path::new("in/a.png")).unwrap().unwrap(), vec![1, 2, 3]);
            assert!(read(Path::new("in/b.png")).unwrap().is_err());
            assert_eq!(exists(Path::new("in")), Some(true));
            assert_eq!(is_folder(Path::new("in")), Some(true));
            write(Path::new("out/x.pdf"), b"%PDF").unwrap().unwrap();
            write(Path::new("out/x.pdf"), b"%PDF-2").unwrap().unwrap();
        })
        .unwrap();
        assert!(!active());
        assert_eq!(written, vec![("out/x.pdf".to_owned(), b"%PDF-2".to_vec())]);
        assert!(read(Path::new("in/a.png")).is_none(), "nothing is lent after the run");
    }

    #[test]
    fn duplicate_and_nested_lending_is_refused() {
        assert!(with_files(vec![("a".into(), vec![]), ("./a".into(), vec![])], || ()).is_err());
        let (inner, _) = with_files(vec![], || with_files(vec![], || ()).is_err()).unwrap();
        assert!(inner);
    }
}
