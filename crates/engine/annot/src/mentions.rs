//! The people a comment mentions (KitCommon CM-C11, the shared `kdm.CommentMentions`).
//!
//! PDF has no mention of its own: the comment's text (`/Contents`) says "@Name" as plain text, which
//! every reader shows, and the people and where the text names them are the annotation's private
//! key [`MENTIONS_KEY`] in the open document and its KDM state (ISO 32000-2 §7.3.7: a reader
//! ignores keys it does not know); no save writes it (user ids stay beside the file, [`CommentIds`]).
//! It holds an
//! array of dictionaries, one per mention in the order the text says them:
//! `<< /Person (user:42) /Name (Ada) /Start 4 /Length 4 >>`, `/Person` the person's id as the host
//! names people, `/Name` the name shown, and `/Start` and `/Length` the "@Name" they cover in
//! `/Contents`, in UTF-16 code units (as a JavaScript string counts them). A mention is read only
//! where the text still says "@" + its name; an edit of the text keeps the mentions it leaves alone,
//! moved with the text, and drops those it touches.

use kition_pdf_cos::{Dict, Document, ObjRef, Object, PdfString};

pub use kition_kit::kdm::comment::CommentMention;

use crate::{AnnotError, Meta, annot_dict, annot_ref, touch};

/// The private key of a comment annotation that holds the people its text mentions.
pub const MENTIONS_KEY: &[u8] = b"KitionMentions";

/// The most mentions one comment holds.
pub const MAX_MENTIONS: usize = 256;

/// Why `mentions` cannot be the mentions of `text`, or `None`: at most [`MAX_MENTIONS`], each
/// names a person and covers "@" + its name in `text` (UTF-16 code units), and none covers another
/// ([`CommentMention::problem`]).
pub fn mention_problem(text: &str, mentions: &[CommentMention]) -> Option<String> {
    if mentions.len() > MAX_MENTIONS {
        return Some(format!("{} mentions: a comment holds at most {MAX_MENTIONS}", mentions.len()));
    }
    if let Some(problem) = CommentMention::problem(text, mentions) {
        return Some(problem);
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    for mention in mentions {
        let wanted = format!("@{}", mention.name);
        let said = usize::try_from(mention.start)
            .ok()
            .zip(usize::try_from(mention.length).ok())
            .and_then(|(start, length)| units.get(start..start.checked_add(length)?))
            .and_then(|covered| String::from_utf16(covered).ok())
            .unwrap_or_default();
        if mention.name.is_empty() || said != wanted {
            return Some(format!("the mention of {:?} at {} covers {said:?} of the text, not {wanted:?}", mention.person, mention.start));
        }
    }
    None
}

/// The mentions of `mentions` that fit `text` ([`mention_problem`]), each kept only beside the
/// ones before it that fit, in the order the text says them: what a file gives is kept only where
/// it is true of the text.
pub fn fitting_mentions(text: &str, mentions: &[CommentMention]) -> Vec<CommentMention> {
    let mut sorted = mentions.to_vec();
    sorted.sort_by_key(|mention| mention.start);
    let mut out: Vec<CommentMention> = Vec::new();
    for mention in sorted.into_iter().take(MAX_MENTIONS) {
        out.push(mention);
        if mention_problem(text, &out).is_some() {
            out.pop();
        }
    }
    out
}

/// The mentions of a comment whose text `old` became `new`: a mention before the changed part keeps
/// its place, one after it moves with the text, and one the change touches goes.
pub fn moved_mentions(old: &str, new: &str, mentions: &[CommentMention]) -> Vec<CommentMention> {
    let (a, b): (Vec<u16>, Vec<u16>) = (old.encode_utf16().collect(), new.encode_utf16().collect());
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suffix = a.iter().rev().zip(b.iter().rev()).take_while(|(x, y)| x == y).count().min(a.len() - prefix).min(b.len() - prefix);
    // The change replaced `[prefix, old_end)` of the old text with `[prefix, new_end)` of the new.
    let (old_end, new_end) = ((a.len() - suffix) as u64, (b.len() - suffix) as u64);
    let prefix = prefix as u64;
    let moved: Vec<CommentMention> = mentions
        .iter()
        .filter_map(|mention| {
            if mention.start.saturating_add(mention.length) <= prefix {
                Some(mention.clone())
            } else if mention.start >= old_end {
                Some(CommentMention { start: mention.start - old_end + new_end, ..mention.clone() })
            } else {
                None
            }
        })
        .collect();
    fitting_mentions(new, &moved)
}

/// The text of an annotation dictionary's `/Contents`, as the comment's body reads it.
fn contents(doc: &Document, d: &Dict) -> String {
    d.get(b"Contents").map(|o| doc.resolve(o)).and_then(|o| o.as_string().map(PdfString::to_text)).unwrap_or_default()
}

/// The mentions `d`'s [`MENTIONS_KEY`] holds, as stored (whether they fit the text or not); an
/// entry that is not a mention is skipped.
fn stored(doc: &Document, d: &Dict) -> Vec<CommentMention> {
    let Some(list) = d.get(MENTIONS_KEY).map(|o| doc.resolve(o)) else { return Vec::new() };
    let Some(list) = list.as_array() else { return Vec::new() };
    list.iter()
        .filter_map(|entry| {
            let entry = doc.resolve(entry);
            let entry = entry.as_dict()?;
            let text = |key: &[u8]| entry.get(key).map(|o| doc.resolve(o)).and_then(|o| o.as_string().map(PdfString::to_text));
            let number = |key: &[u8]| entry.get(key).map(|o| doc.resolve(o)).and_then(|o| o.as_int()).and_then(|n| u64::try_from(n).ok());
            Some(CommentMention { person: text(b"Person")?, name: text(b"Name")?, start: number(b"Start")?, length: number(b"Length")? })
        })
        .collect()
}

/// The people the comment annotation `d` mentions: those its [`MENTIONS_KEY`] holds where its text
/// still says "@" + their name, in the order the text says them.
pub fn annotation_mentions(doc: &Document, d: &Dict) -> Vec<CommentMention> {
    if d.get(MENTIONS_KEY).is_none() {
        return Vec::new();
    }
    fitting_mentions(&contents(doc, d), &stored(doc, d))
}

/// Writes `mentions` into `d` as [`MENTIONS_KEY`], in the order the text says them; none removes
/// the key.
fn write(d: &mut Dict, mentions: &[CommentMention]) {
    if mentions.is_empty() {
        d.remove(MENTIONS_KEY);
        return;
    }
    let mut sorted = mentions.to_vec();
    sorted.sort_by_key(|mention| mention.start);
    let entries = sorted
        .iter()
        .map(|mention| {
            let mut entry = Dict::new();
            entry.set(b"Person".to_vec(), PdfString::text(&mention.person));
            entry.set(b"Name".to_vec(), PdfString::text(&mention.name));
            entry.set(b"Start".to_vec(), Object::Int(i64::try_from(mention.start).unwrap_or(i64::MAX)));
            entry.set(b"Length".to_vec(), Object::Int(i64::try_from(mention.length).unwrap_or(i64::MAX)));
            Object::Dict(entry)
        })
        .collect();
    d.set(MENTIONS_KEY.to_vec(), Object::Array(entries));
}

/// Keeps the mentions of the annotation `r` in step with its text, which changed from `old` to its
/// current `/Contents` ([`moved_mentions`]).
pub(crate) fn follow_text(doc: &mut Document, r: ObjRef, old: &str) -> Result<(), AnnotError> {
    let d = annot_dict(doc, r);
    if d.get(MENTIONS_KEY).is_none() {
        return Ok(());
    }
    let held = fitting_mentions(old, &stored(doc, &d));
    let moved = moved_mentions(old, &contents(doc, &d), &held);
    if stored(doc, &d) != moved {
        doc.update_dict(r, |d| write(d, &moved))?;
    }
    Ok(())
}

/// The text of the annotation `r`'s `/Contents`.
pub(crate) fn text_of(doc: &Document, r: ObjRef) -> String {
    contents(doc, &annot_dict(doc, r))
}

/// Sets the people the comment at `(page, index)` mentions, checked against its text as it is now
/// ([`mention_problem`]); none removes them.
pub fn set_mentions(doc: &mut Document, page: usize, index: usize, mentions: &[CommentMention], meta: &Meta) -> Result<(), AnnotError> {
    let (_, r) = annot_ref(doc, page, index)?;
    let d = annot_dict(doc, r);
    if let Some(problem) = mention_problem(&contents(doc, &d), mentions) {
        return Err(AnnotError::Invalid(format!("`mentions`: {problem}")));
    }
    let mut sorted = mentions.to_vec();
    sorted.sort_by_key(|mention| mention.start);
    let unchanged = if sorted.is_empty() { d.get(MENTIONS_KEY).is_none() } else { stored(doc, &d) == sorted };
    if unchanged {
        return Ok(());
    }
    doc.update_dict(r, |d| {
        write(d, &sorted);
        touch(d, meta);
    })?;
    Ok(())
}

/// The user ids of a document's comments that its file holds no place for, kept by the session
/// beside the document (document-data A1, KitCommon CM-C13): each comment's author's user id
/// (`/KitionAuthor`) and the people its text mentions (`/KitionMentions`), by the comment's id (its
/// `/NM`, as `comment.list` names it). A save writes neither key (`kition_pdf_cos::PRIVATE_COMMENT_KEYS`),
/// and a document opened again from its file has neither: the session's ids are what the editor
/// shows then, filled from what the document held while it was open ([`CommentIds::harvest`]),
/// from a KDM state's view, and from the comments part stored with it (`reconcileComments`). The
/// keys a file holds are no one's ids: [`CommentIds::for_file`] never reads them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommentIds {
    by_id: std::collections::BTreeMap<String, HeldIds>,
    /// Every comment of the document was read once (a KDM state's view), or the document is a
    /// file's, whose comments hold no keys to read.
    seeded: bool,
}

/// What [`CommentIds`] holds of one comment.
#[derive(Clone, Debug, Default, PartialEq)]
struct HeldIds {
    author: Option<String>,
    /// The mentions, with the text they were given for: they hold while the comment says it.
    mentions: Option<(String, Vec<CommentMention>)>,
}

impl CommentIds {
    /// The ids of a document opened from a file: [`CommentIds::harvest`] takes only what changes
    /// while it is open, never the keys the file's comments hold.
    pub fn for_file() -> Self {
        Self { seeded: true, ..Self::default() }
    }

    /// The user id of comment `id`'s author, when the session knows it.
    pub fn author(&self, id: &str) -> Option<&str> {
        self.by_id.get(id).and_then(|held| held.author.as_deref())
    }

    /// The people comment `id` mentions while its text is `body`, when the session knows them
    /// (none when the text is not the one they were given for).
    pub fn mentions(&self, id: &str, body: &str) -> Option<Vec<CommentMention>> {
        let (said, mentions) = self.by_id.get(id)?.mentions.as_ref()?;
        (said == body).then(|| fitting_mentions(body, mentions))
    }

    /// Keeps `author` as comment `id`'s author's user id.
    pub fn set_author(&mut self, id: &str, author: &str) {
        if !id.is_empty() && !author.is_empty() {
            self.by_id.entry(id.to_owned()).or_default().author = Some(author.to_owned());
        }
    }

    /// Keeps `mentions` as the people comment `id` mentions while its text is `body`.
    pub fn set_mentions(&mut self, id: &str, body: &str, mentions: Vec<CommentMention>) {
        if !id.is_empty() {
            self.by_id.entry(id.to_owned()).or_default().mentions = Some((body.to_owned(), mentions));
        }
    }

    /// Takes what `doc` holds in its comments' private keys: every comment's the first time (a
    /// KDM state's view; not for a file's document, [`CommentIds::for_file`]), then those of the
    /// objects changed since it was opened or saved. What a comment's object does not hold (a save rewrote it without the keys, or the
    /// document was opened again from its file) stays: only an edit of its mentions or text says
    /// it has none ([`CommentIds::take_mentions`]).
    pub fn harvest(&mut self, doc: &Document) {
        let changed: Vec<ObjRef> = if self.seeded {
            doc.modified_objects().into_iter().map(|num| ObjRef::new(num, 0)).collect()
        } else {
            self.seeded = true;
            let pages = crate::page_refs(doc).unwrap_or_default();
            pages.into_iter().flat_map(|page| crate::annots(doc, page)).filter_map(|entry| entry.as_ref()).collect()
        };
        for r in changed {
            let object = doc.get(r);
            let Some(d) = object.as_dict() else { continue };
            if d.name(b"Type").is_some_and(|t| t != b"Annot") || d.name(b"Subtype").is_none() {
                continue;
            }
            let Some(id) = crate::text_value(doc, d, b"NM") else { continue };
            if let Some(author) = crate::text_value(doc, d, crate::AUTHOR_ID_KEY) {
                self.set_author(&id, &author);
            }
            if d.get(MENTIONS_KEY).is_some() {
                let body = contents(doc, d);
                self.set_mentions(&id, &body, fitting_mentions(&body, &stored(doc, d)));
            }
        }
    }

    /// Takes the mentions of the comment at `(page, index)` of `doc` as an edit of its text or
    /// mentions left them (its key held them first, [`CommentIds::restore_keys`]): none when its
    /// object holds none.
    pub fn take_mentions(&mut self, doc: &Document, page: usize, index: usize) {
        let Some(&page_ref) = crate::page_refs(doc).unwrap_or_default().get(page) else { return };
        let Some(entry) = crate::annots(doc, page_ref).into_iter().nth(index) else { return };
        let object = doc.resolve(&entry);
        let Some(d) = object.as_dict() else { return };
        let Some(id) = crate::text_value(doc, d, b"NM") else { return };
        let body = contents(doc, d);
        let mentions = if d.get(MENTIONS_KEY).is_some() { fitting_mentions(&body, &stored(doc, d)) } else { Vec::new() };
        self.set_mentions(&id, &body, mentions);
    }

    /// [`CommentIds::restore_keys`] for every comment of `doc`: a file saved without the user ids
    /// gets back those the session knows, in the open document only.
    pub fn restore_all_keys(&self, doc: &mut Document) {
        let pages = crate::page_refs(doc).unwrap_or_default();
        for (page, page_ref) in pages.into_iter().enumerate() {
            for index in 0..crate::annots(doc, page_ref).len() {
                // An entry that is no comment's (a null, a widget without `/NM`) holds no keys.
                let _ = self.restore_keys(doc, page, index);
            }
        }
    }

    /// Writes into the comment at `(page, index)` of `doc` the keys its object lacks and the session
    /// knows ([`CommentIds::author`], [`CommentIds::mentions`] for its text), before an edit of its
    /// text or mentions, which keeps them in step with the text. The keys stay in the document
    /// while it is open and in its KDM state; no save writes them.
    pub fn restore_keys(&self, doc: &mut Document, page: usize, index: usize) -> Result<(), AnnotError> {
        let (_, r) = annot_ref(doc, page, index)?;
        let d = annot_dict(doc, r);
        let Some(id) = crate::text_value(doc, &d, b"NM") else { return Ok(()) };
        let author = self.author(&id).filter(|_| d.get(crate::AUTHOR_ID_KEY).is_none()).map(str::to_owned);
        let mentions = self.mentions(&id, &contents(doc, &d)).filter(|m| !m.is_empty() && d.get(MENTIONS_KEY).is_none());
        if author.is_none() && mentions.is_none() {
            return Ok(());
        }
        doc.update_dict(r, |d| {
            if let Some(author) = &author {
                d.set(crate::AUTHOR_ID_KEY.to_vec(), PdfString::text(author));
            }
            if let Some(mentions) = &mentions {
                write(d, mentions);
            }
        })?;
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn at(person: &str, name: &str, start: u64) -> CommentMention {
        CommentMention { person: person.into(), name: name.into(), start, length: name.encode_utf16().count() as u64 + 1 }
    }

    #[test]
    fn a_mention_covers_at_and_its_name() {
        assert_eq!(mention_problem("Hi @Ada", &[at("u", "Ada", 3)]), None);
        assert!(mention_problem("Hi @Ada", &[at("u", "Ada", 2)]).is_some());
        assert!(mention_problem("Hi @Ada", &[at("u", "Bob", 3)]).is_some());
        assert!(mention_problem("Hi @Ada", &[at("", "Ada", 3)]).is_some());
        assert_eq!(mention_problem("😀 @李", &[at("u", "李", 3)]), None, "UTF-16 units");
    }

    #[test]
    fn an_edit_moves_the_mentions_it_leaves_and_drops_those_it_touches() {
        let held = [at("a", "Ada", 3), at("b", "Bo", 12)];
        assert_eq!(moved_mentions("Hi @Ada and @Bo", "Hello @Ada and @Bo", &held), vec![at("a", "Ada", 6), at("b", "Bo", 15)]);
        assert_eq!(moved_mentions("Hi @Ada and @Bo", "Hi @Ann and @Bo", &held), vec![at("b", "Bo", 12)]);
        assert_eq!(moved_mentions("Hi @Ada and @Bo", "Hi @Ada and @Bo!", &held), held.to_vec());
        assert_eq!(moved_mentions("Hi @Ada and @Bo", "", &held), vec![]);
    }
}
