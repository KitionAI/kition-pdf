//! What of a page could not be read, for a file that is made of it (an export). The file holds
//! all that can be read, and whoever made it is told which page is not there in full, and why: nothing is refused for a
//! part of a page, and nothing is missing without a word.

use std::collections::HashSet;
use std::sync::Arc;

use kition_pdf_cos::{CosError, Dict, Document, ObjRef, Object};

/// The most reasons that are named for one page.
const NAMED: usize = 3;

/// What of a page could not be read.
#[derive(Clone, Debug, Default)]
pub struct Unread {
    /// Why, each reason once.
    why: Vec<String>,
    known: HashSet<String>,
    /// Something of the page was read.
    something: bool,
}

impl Unread {
    /// The page was not read in full because of `why`.
    pub fn add(&mut self, why: String) {
        if self.known.insert(why.clone()) {
            self.why.push(why);
        }
    }

    /// `what` could not be read in full.
    pub(crate) fn lost(&mut self, what: &str, why: &CosError) {
        let why = match why {
            CosError::Filter(why) => why.clone(),
            CosError::UnreadableObject { num, why } => format!("object {num} could not be read ({why})"),
            other => other.to_string(),
        };
        self.add(format!("{what}: {why}"));
    }

    fn read(&mut self, data: &[u8]) {
        self.something |= !data.trim_ascii().is_empty();
    }

    /// The page was not read in full and nothing of it was.
    pub fn is_all(&self) -> bool {
        !self.why.is_empty() && !self.something
    }

    /// Why the page was not read in full, as a sentence names it: `None` when it was.
    pub fn why(&self) -> Option<String> {
        let (named, others) = self.why.split_at(self.why.len().min(NAMED));
        let others = if others.is_empty() { String::new() } else { format!("; and {} more", others.len()) };
        (!named.is_empty()).then(|| named.join("; ") + &others)
    }
}

/// How a form is named in a reason.
pub(crate) fn form_called(form: Option<ObjRef>) -> String {
    form.map_or_else(|| "a form it draws".to_owned(), |r| format!("a form it draws (object {})", r.num))
}

/// How what is drawn by the name `name` is named in a reason, when it is not known what it is.
pub(crate) fn drawn_as(name: &[u8]) -> String {
    format!("what it draws as /{}", String::from_utf8_lossy(name))
}

/// The streams of the content of `page`, each as far as it can be read: nothing for one that cannot be.
pub(crate) fn content(doc: &Document, page: &Dict, unread: &mut Unread) -> Vec<Vec<u8>> {
    let Some(contents) = page.get(b"Contents") else { return Vec::new() };
    let mut held = None;
    let list = match doc.follow(contents, &mut held) {
        Ok(Object::Array(list)) => list.as_slice(),
        Ok(_) => std::slice::from_ref(contents),
        Err(why) => {
            unread.lost("its content", &why);
            return Vec::new();
        }
    };
    let mut pieces = Vec::with_capacity(list.len());
    for (i, entry) in list.iter().enumerate() {
        let what = || match entry.as_ref() {
            Some(r) => format!("content stream {} (object {})", i + 1, r.num),
            None => format!("content stream {}", i + 1),
        };
        let mut held = None;
        let data = match doc.follow(entry, &mut held) {
            Ok(Object::Stream(stream)) => {
                let (data, why) = doc.data_of(stream);
                if let Some(why) = why {
                    unread.lost(&what(), &why);
                }
                data
            }
            // A reference to nothing draws nothing.
            Ok(Object::Null) => Vec::new(),
            Ok(_) => {
                unread.add(format!("{}: it is not a stream", what()));
                Vec::new()
            }
            Err(why) => {
                unread.lost(&what(), &why);
                Vec::new()
            }
        };
        unread.read(&data);
        pieces.push(data);
    }
    pieces
}

/// The `/Resources` of a page or a form.
pub(crate) fn resources(doc: &Document, of: &Dict, unread: &mut Unread) -> Option<Dict> {
    let mut held = None;
    match doc.follow(of.get(b"Resources")?, &mut held) {
        Ok(resources) => resources.as_dict().cloned(),
        Err(why) => {
            unread.lost("the fonts and pictures it uses", &why);
            None
        }
    }
}

/// A form XObject: where it is in the file, and its stream.
pub(crate) type Form = (Option<ObjRef>, Arc<Object>);

/// The form XObject `name` of `resources`: `None` when that names nothing, or something else.
pub(crate) fn form(doc: &Document, resources: &Dict, name: &[u8]) -> Result<Option<Form>, CosError> {
    let Some(all) = resources.get(b"XObject") else { return Ok(None) };
    let mut held = None;
    let Some(entry) = doc.follow(all, &mut held)?.as_dict().and_then(|all| all.get(name)) else { return Ok(None) };
    let object = doc.read_value(entry)?;
    let Object::Stream(stream) = &*object else { return Ok(None) };
    let mut held = None;
    let kind = stream.dict.get(b"Subtype").map(|kind| doc.follow(kind, &mut held)).transpose()?;
    let is_form = kind.and_then(Object::as_name) == Some(b"Form");
    Ok(is_form.then(|| (entry.as_ref(), object)))
}
