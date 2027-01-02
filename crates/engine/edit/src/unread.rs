//! What of a page could not be read, for a file that is made of it (an export, a page used as a watermark). The file holds
//! all that can be read, and whoever made it is told which page is not there in full, and why: nothing is refused for a
//! part of a page, and nothing is missing without a word.

use std::collections::{BTreeSet, HashSet};
use std::hash::{BuildHasher, RandomState};
use std::rc::Rc;
use std::sync::Arc;

use kition_pdf_content::{Draws, is_content};
use kition_pdf_cos::{CosError, Dict, Document, ObjRef, Object, Stream};
use kition_pdf_model::Page;

use crate::flatten::hidden;

/// The most reasons that are named for one page.
const NAMED: usize = 3;

/// The most bytes of one reason: it may have a name from the file in it, which may be as long as the file likes.
const MAX_REASON: usize = 300;

/// The most forms of one page that are looked into, and the most names one form draws: a page that draws more is hostile.
const MAX_FORMS: usize = 1 << 16;

/// The most that is decoded of one page to look into it, as much as is held of it at once to draw it, and the most of one
/// stream, as much as is drawn of it. What every filter makes counts: a page that has more is hostile.
const MAX_CONTENT: usize = 512 << 20;
const MAX_STREAM: usize = 256 << 20;

/// What of a page could not be read.
#[derive(Clone, Debug, Default)]
pub struct Unread {
    /// Why: the first [`NAMED`] reasons, and how many more there are.
    why: Vec<String>,
    others: usize,
    /// The reasons there were, each by its hash: there may be many.
    known: HashSet<u64>,
    hashes: RandomState,
    /// Something of the page was read.
    something: bool,
    /// Why not all of the page was looked into.
    unchecked: Option<String>,
    /// How much content was decoded to look into it.
    looked_at: usize,
}

impl Unread {
    /// The page was not read in full because of `why`.
    pub fn add(&mut self, mut why: String) {
        if !self.known.insert(self.hashes.hash_one(&why)) {
            return;
        }
        if self.why.len() == NAMED {
            self.others += 1;
            return;
        }
        if why.len() > MAX_REASON {
            why.truncate(why.floor_char_boundary(MAX_REASON));
            why.push_str("...");
        }
        self.why.push(why);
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

    /// The content `data` of `stream`, which a reason names `what`, were read as far as they can be, and `why` they are not
    /// all there, when something says so. A wrong checksum says it of data that end early, or that decode to what is no
    /// content: with one the data may be whole all the same, and what a writer wrote is no better for a right one.
    pub(crate) fn read(&mut self, doc: &Document, what: impl FnOnce() -> String, stream: &Stream, data: &[u8], why: Option<&CosError>) {
        if let Some(why) = why {
            self.lost(&what(), why);
        } else if doc.ends_with_checksum_of(stream, data) {
            // Whole: no need to decode them again to look for a wrong checksum.
        } else if doc.ends_early(stream) {
            self.add(format!("{}: {ENDS_EARLY}", what()));
        } else if !is_content(data) && doc.has_wrong_checksum(stream) {
            self.add(format!("{}: {WRONG_CHECKSUM}", what()));
        }
        self.something |= !data.trim_ascii().is_empty();
    }

    /// The page was not read in full and nothing of it was.
    pub fn is_all(&self) -> bool {
        !self.why.is_empty() && !self.something && self.unchecked.is_none()
    }

    /// What is to be told of the page, as a sentence has it after the page's name, and why: that it could not be read in
    /// full, or not be checked. `None` when it was read in full.
    pub fn told(&self) -> Option<(&'static str, String)> {
        let others = if self.others == 0 { String::new() } else { format!("; and {} more", self.others) };
        let why = self.why.join("; ") + &others;
        match &self.unchecked {
            None => (!self.why.is_empty()).then_some((COULD_NOT_BE_READ, why)),
            Some(unchecked) if self.why.is_empty() => Some((COULD_NOT_BE_CHECKED, unchecked.clone())),
            Some(unchecked) => Some((COULD_NOT_BE_READ, format!("{why}; and not all of it was checked: {unchecked}"))),
        }
    }

    /// What of the content of `page` cannot be read: of its streams, and of the forms it draws.
    pub fn of(doc: &Document, page: &Page) -> Self {
        let mut unread = Self::default();
        let uses = Uses::of(doc, &page.dict, None, &mut unread).unwrap_or_default();
        let streams = streams(doc, &page.dict, &mut unread);
        let mut look = Look::new(doc, &mut unread);
        let mut drawn = Drawn::by(&uses);
        for (i, (at, object)) in streams.iter().enumerate() {
            let Object::Stream(stream) = &**object else { continue };
            let Some(data) = look.decoded(&stream_called(i, *at), stream) else { break };
            drawn.read(&data);
        }
        look.add_drawn(drawn, &Rc::new(uses));
        look.through();
        unread
    }

    /// Adds what cannot be read of the appearances `page` shows: of its fields, and of its `comments` when it shows them.
    pub fn with_appearances(mut self, doc: &Document, page: &Page, comments: bool) -> Self {
        let mut held = None;
        let list = match page.dict.get(b"Annots").map(|list| doc.follow(list, &mut held)) {
            Some(Ok(Object::Array(list))) => list.as_slice(),
            Some(Err(why)) => {
                self.lost("its comments and fields", &why);
                &[]
            }
            _ => &[],
        };
        let mut look = Look::new(doc, &mut self);
        for entry in list {
            let mut held = None;
            let dict = match doc.follow(entry, &mut held) {
                Ok(Object::Dict(dict)) => dict,
                Ok(_) => continue,
                Err(why) => {
                    look.unread.lost("a comment or a field", &why);
                    continue;
                }
            };
            if hidden(doc, dict) || !(comments || matches!(dict.name(b"Subtype"), Some(b"Widget" | b"Link"))) {
                continue;
            }
            let what = || entry.as_ref().map_or_else(|| "a comment or a field".to_owned(), |r| format!("a comment or a field (object {})", r.num));
            match appearance(doc, dict) {
                Ok(Some((at, form))) => look.find(what, at, form, None),
                Ok(None) => {}
                Err(why) => look.unread.lost(&what(), &why),
            }
        }
        look.ahead.reverse();
        look.through();
        self
    }
}

const WRONG_CHECKSUM: &str = "FlateDecode: the checksum is not that of the data, and some of them are no content";
const ENDS_EARLY: &str = "FlateDecode: the data end early, with a checksum that is not theirs";
const COULD_NOT_BE_READ: &str = "could not be read in full";
const COULD_NOT_BE_CHECKED: &str = "could not be checked in full";

/// The resources content uses, and the form they are of: the page's are of none. They are the object of the file and no copy
/// of it, as many forms that wait may each use a large one.
struct Uses {
    /// The resources, or the form they are written in.
    held: Arc<Object>,
    in_form: bool,
    of: Option<ObjRef>,
}

impl Default for Uses {
    fn default() -> Self {
        Self { held: Arc::new(Object::Null), in_form: false, of: None }
    }
}

impl Uses {
    /// The `/Resources` of `dict`, which is a page's, or that of the `form` at a place in the file.
    fn of(doc: &Document, dict: &Dict, form: Option<(ObjRef, &Arc<Object>)>, unread: &mut Unread) -> Option<Self> {
        let (held, in_form) = match (dict.get(b"Resources")?, form) {
            (Object::Ref(r), _) => (doc.read(*r).map_err(|why| unread.lost(RESOURCES, &why)).ok()?, false),
            (_, Some((_, form))) => (form.clone(), true),
            (resources, None) => (Arc::new(resources.clone()), false),
        };
        let uses = Self { held, in_form, of: form.map(|(at, _)| at) };
        uses.resources().is_some().then_some(uses)
    }

    fn resources(&self) -> Option<&Dict> {
        let held = self.held.as_dict()?;
        if self.in_form { held.get(b"Resources")?.as_dict() } else { Some(held) }
    }
}

/// A form that is still to be looked into. It is not decoded before its turn: a page may draw a thousand.
struct Ahead {
    /// How it is named in a reason.
    what: String,
    at: ObjRef,
    form: Arc<Object>,
    /// What the content that draws it uses, and it too when it has no resources of its own.
    drawn_in: Option<Rc<Uses>>,
}

/// Looks for what cannot be read of a page, with one stream of it decoded at a time and [`MAX_CONTENT`] in all.
struct Look<'a> {
    doc: &'a Document,
    unread: &'a mut Unread,
    /// The forms that were found, each once with the same resources.
    found: HashSet<(ObjRef, Option<ObjRef>)>,
    /// Those to look into, the next one last.
    ahead: Vec<Ahead>,
}

impl<'a> Look<'a> {
    fn new(doc: &'a Document, unread: &'a mut Unread) -> Self {
        Self { doc, unread, found: HashSet::new(), ahead: Vec::new() }
    }

    /// The data of `stream`, which a reason names `what`. `None` when it is too much to look into all of the page.
    fn decoded(&mut self, what: &str, stream: &Stream) -> Option<Decoded> {
        let left = MAX_CONTENT.saturating_sub(self.unread.looked_at);
        let most = left.min(MAX_STREAM);
        let mut room = most;
        let Some((data, why)) = self.doc.data_within(stream, &mut room) else {
            let (what, most) = if left < MAX_STREAM { ("its content", MAX_CONTENT) } else { (what, MAX_STREAM) };
            self.unread.unchecked = Some(format!("{what} takes more than {} MiB to read", most >> 20));
            return None;
        };
        self.unread.looked_at += most - room;
        self.unread.read(self.doc, || what.to_owned(), stream, &data, why.as_ref());
        Some(Decoded::new(data))
    }

    /// The `form` at `at` is to be looked into, unless it was found before.
    fn find(&mut self, what: impl FnOnce() -> String, at: ObjRef, form: Arc<Object>, drawn_in: Option<&Rc<Uses>>) {
        let Object::Stream(stream) = &*form else { return };
        let of = if stream.dict.contains(b"Resources") { Some(at) } else { drawn_in.and_then(|uses| uses.of) };
        if self.found.len() >= MAX_FORMS && !self.found.contains(&(at, of)) {
            self.draws_too_much();
        } else if self.found.insert((at, of)) {
            self.ahead.push(Ahead { what: what(), at, form, drawn_in: drawn_in.cloned() });
            #[cfg(test)]
            tests::HELD.with(|held| held.borrow_mut().wait(self.ahead.iter().filter_map(|ahead| ahead.drawn_in.as_ref()?.resources())));
        }
    }

    fn draws_too_much(&mut self) {
        self.unread.unchecked = Some(format!("it draws more than {MAX_FORMS} forms or pictures"));
    }

    /// What content that uses `uses` draws is to be looked into next, in the order of its names.
    fn add_drawn(&mut self, drawn: Drawn, uses: &Rc<Uses>) {
        if drawn.names.len() > MAX_FORMS {
            self.draws_too_much();
        }
        let Some(resources) = uses.resources() else { return };
        let before = self.ahead.len();
        for name in drawn.names {
            match form(self.doc, resources, &name) {
                Ok(Some((Some(at), form))) => self.find(|| form_called(Some(at)), at, form, Some(uses)),
                Ok(_) => {}
                Err(why) => self.unread.lost(&drawn_as(&name), &why),
            }
        }
        self.ahead.get_mut(before..).unwrap_or_default().reverse();
    }

    /// Looks into the forms that were found, and into those they draw.
    fn through(mut self) {
        while let Some(Ahead { what, at, form, drawn_in }) = self.ahead.pop() {
            let Object::Stream(stream) = &*form else { continue };
            let Some(data) = self.decoded(&what, stream) else { return };
            let own = Uses::of(self.doc, &stream.dict, Some((at, &form)), self.unread).map(Rc::new);
            let uses = own.or(drawn_in).unwrap_or_default();
            let mut drawn = Drawn::by(&uses);
            drawn.read(&data);
            drop(data);
            self.add_drawn(drawn, &uses);
        }
    }
}

/// The names that content draws, each once: [`MAX_FORMS`] of them, and one more when there are more.
struct Drawn {
    draws: Draws,
    names: BTreeSet<Vec<u8>>,
    /// What the content uses has XObjects; most pages have none.
    any: bool,
}

impl Drawn {
    fn by(uses: &Uses) -> Self {
        Self { draws: Draws::default(), names: BTreeSet::new(), any: uses.resources().is_some_and(|resources| resources.contains(b"XObject")) }
    }

    fn read(&mut self, data: &Decoded) {
        if self.any {
            self.draws.read(&data.0, |name| {
                if self.names.len() <= MAX_FORMS && !self.names.contains(name) {
                    self.names.insert(name.to_vec());
                }
            });
        }
    }
}

/// Data that are held decoded; the tests count how much that is at once.
struct Decoded(Vec<u8>);

impl Decoded {
    fn new(data: Vec<u8>) -> Self {
        #[cfg(test)]
        tests::HELD.with(|held| held.borrow_mut().more(data.len()));
        Self(data)
    }
}

#[cfg(test)]
impl Drop for Decoded {
    fn drop(&mut self) {
        tests::HELD.with(|held| held.borrow_mut().less(self.0.len()));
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

/// How a stream of a page's content, the one at `i`, is named in a reason.
fn stream_called(i: usize, at: Option<ObjRef>) -> String {
    at.map_or_else(|| format!("content stream {}", i + 1), |r| format!("content stream {} (object {})", i + 1, r.num))
}

/// The streams of the content of `page`, and where each is in the file. Another object is in the place of one that cannot
/// be read, and of a reference to nothing, which draws nothing.
fn streams(doc: &Document, page: &Dict, unread: &mut Unread) -> Vec<(Option<ObjRef>, Arc<Object>)> {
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
    let stream = |(i, entry): (usize, &Object)| {
        let object = doc.read_value(entry).unwrap_or_else(|why| {
            unread.lost(&stream_called(i, entry.as_ref()), &why);
            Arc::new(Object::Null)
        });
        if !matches!(*object, Object::Stream(_) | Object::Null) {
            unread.add(format!("{}: it is not a stream", stream_called(i, entry.as_ref())));
        }
        (entry.as_ref(), object)
    };
    list.iter().enumerate().map(stream).collect()
}

/// The data of the streams of the content of `page`, each as far as it can be read: nothing for one that cannot be.
pub(crate) fn content(doc: &Document, page: &Dict, unread: &mut Unread) -> Vec<Vec<u8>> {
    let streams = streams(doc, page, unread);
    let read = |(i, (at, object)): (usize, (Option<ObjRef>, Arc<Object>))| {
        let Object::Stream(stream) = &*object else { return Vec::new() };
        let (data, why) = doc.data_of(stream);
        unread.read(doc, || stream_called(i, at), stream, &data, why.as_ref());
        data
    };
    streams.into_iter().enumerate().map(read).collect()
}

/// How the resources of a page or a form are named in a reason.
const RESOURCES: &str = "the fonts and pictures it uses";

/// The `/Resources` of a page or a form.
pub(crate) fn resources(doc: &Document, of: &Dict, unread: &mut Unread) -> Option<Dict> {
    let mut held = None;
    match doc.follow(of.get(b"Resources")?, &mut held) {
        Ok(resources) => resources.as_dict().cloned(),
        Err(why) => {
            unread.lost(RESOURCES, &why);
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

/// The appearance the annotation `dict` shows, when it has one.
fn appearance(doc: &Document, dict: &Dict) -> Result<Option<(ObjRef, Arc<Object>)>, CosError> {
    let (mut held, mut held_states) = (None, None);
    let Some(all) = dict.get(b"AP") else { return Ok(None) };
    let Some(normal) = doc.follow(all, &mut held)?.as_dict().and_then(|all| all.get(b"N")) else { return Ok(None) };
    let entry = match doc.follow(normal, &mut held_states)? {
        Object::Stream(_) => normal,
        Object::Dict(states) => match dict.name(b"AS").and_then(|state| states.get(state)) {
            Some(entry) => entry,
            None => return Ok(None),
        },
        _ => return Ok(None),
    };
    let Some(r) = entry.as_ref() else { return Ok(None) };
    Ok(Some((r, doc.read(r)?)))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// How many decoded bytes are held, and the most that were at once; and the most tables of resources that the forms
    /// that waited held at once, one that several hold counted once.
    #[derive(Default)]
    pub(super) struct Held {
        now: usize,
        most: usize,
        tables: usize,
    }

    impl Held {
        pub(super) fn more(&mut self, bytes: usize) {
            self.now += bytes;
            self.most = self.most.max(self.now);
        }

        pub(super) fn less(&mut self, bytes: usize) {
            self.now -= bytes;
        }

        pub(super) fn wait<'a>(&mut self, tables: impl Iterator<Item = &'a Dict>) {
            self.tables = self.tables.max(tables.map(std::ptr::from_ref).collect::<HashSet<_>>().len());
        }
    }

    thread_local! {
        pub(super) static HELD: RefCell<Held> = RefCell::default();
    }

    /// The bytes of what is decoded of each form and stream here.
    const EACH: usize = 1 << 20;

    /// A page that draws `forms` forms, shows `comments` comments and has its content in `streams` streams, each of
    /// [`EACH`] bytes.
    fn page(forms: usize, comments: usize, streams: usize) -> (Document, Page) {
        let mut doc = Document::new_empty();
        let spaces = |dict: Dict| Object::Stream(Stream::flate(dict, &vec![b' '; EACH]));
        let form = || {
            let mut dict = Dict::new();
            dict.set(b"Subtype".to_vec(), Object::name("Form"));
            dict.set(b"Resources".to_vec(), Dict::new());
            spaces(dict)
        };
        let (mut xobjects, mut content) = (Dict::new(), b"BT (Shown) Tj ET".to_vec());
        for i in 0..forms {
            xobjects.set(format!("F{i}").into_bytes(), doc.add(form()));
            content.extend(format!(" /F{i} Do").bytes());
        }
        let annots = (0..comments).map(|_| {
            let (mut look, mut dict) = (Dict::new(), Dict::new());
            look.set(b"N".to_vec(), doc.add(form()));
            dict.set(b"AP".to_vec(), look);
            Object::Dict(dict)
        });
        let annots = annots.collect();
        let mut contents = vec![doc.add(Object::Stream(Stream::from_raw(Dict::new(), content))).into()];
        contents.extend((0..streams).map(|_| Object::from(doc.add(spaces(Dict::new())))));
        let (mut resources, mut page) = (Dict::new(), Dict::new());
        resources.set(b"XObject".to_vec(), xobjects);
        page.set(b"Resources".to_vec(), resources);
        page.set(b"Contents".to_vec(), Object::Array(contents));
        page.set(b"Annots".to_vec(), Object::Array(annots));
        let page = Page { obj: doc.add(page.clone()), dict: page };
        (doc, page)
    }

    /// `regressions/issue-export-memory-of-a-page`: what is looked into is held one stream at a time, whatever the
    /// page draws.
    #[test]
    fn one_stream_of_a_page_is_held_at_a_time() {
        for (forms, comments, streams) in [(40, 0, 0), (0, 40, 0), (0, 0, 40), (3, 3, 3)] {
            let (doc, page) = page(forms, comments, streams);
            HELD.take();
            let unread = Unread::of(&doc, &page).with_appearances(&doc, &page, true);
            let held = HELD.take();
            assert_eq!(unread.told(), None, "{forms} {comments} {streams}");
            assert!(unread.looked_at > (forms + comments + streams) * EACH, "all of it was looked into: {}", unread.looked_at);
            assert_eq!((held.most, held.now), (EACH, 0), "{forms} {comments} {streams}");
        }
    }

    /// A page that draws the first of `count` forms, each of which draws the next one and a small one that waits
    /// meanwhile. They all use one table of resources.
    fn chained(count: usize) -> (Document, Page) {
        let mut doc = Document::new_empty();
        let table = doc.add(Object::Dict(Dict::new()));
        let form = |content: String| {
            let mut dict = Dict::new();
            dict.set(b"Subtype".to_vec(), Object::name("Form"));
            dict.set(b"Resources".to_vec(), table);
            Object::Stream(Stream::from_raw(dict, content.into_bytes()))
        };
        let (mut xobjects, mut resources, mut page) = (Dict::new(), Dict::new(), Dict::new());
        for i in 0..count {
            xobjects.set(format!("F{i}").into_bytes(), doc.add(form(format!("/S{i} Do /F{} Do", i + 1))));
            xobjects.set(format!("S{i}").into_bytes(), doc.add(form("0 0 1 1 re f".into())));
        }
        resources.set(b"XObject".to_vec(), xobjects);
        doc.set(table, Object::Dict(resources));
        page.set(b"Resources".to_vec(), table);
        page.set(b"Contents".to_vec(), doc.add(Object::Stream(Stream::from_raw(Dict::new(), b"/F0 Do".to_vec()))));
        let page = Page { obj: doc.add(page.clone()), dict: page };
        (doc, page)
    }

    /// `regressions/issue-export-memory-of-a-page`: the forms that wait hold the resources they use, which may be a table
    /// of any size, and no copy of them for each.
    #[test]
    fn forms_that_wait_share_one_table_of_resources() {
        let (doc, page) = chained(40);
        HELD.take();
        let unread = Unread::of(&doc, &page);
        assert_eq!(unread.told(), None);
        assert!(unread.looked_at > 40 * b"0 0 1 1 re f".len(), "all of it was looked into: {}", unread.looked_at);
        assert_eq!(HELD.take().tables, 1);
    }

    /// `regressions/issue-export-memory-of-a-page`: a stream is looked into as far as it would be drawn.
    #[test]
    fn a_stream_too_large_to_be_drawn_is_told_of() {
        let (mut doc, mut page) = page(0, 0, 1);
        // Runs of 128 spaces.
        let mut dict = Dict::new();
        dict.set(b"Filter".to_vec(), Object::name("RunLengthDecode"));
        let large = doc.add(Object::Stream(Stream::from_raw(dict, [129, b' '].repeat((MAX_STREAM >> 7) + 1))));
        page.dict.set(b"Contents".to_vec(), large);
        let why = format!("content stream 1 (object {}) takes more than 256 MiB to read", large.num);
        assert_eq!(Unread::of(&doc, &page).told(), Some((COULD_NOT_BE_CHECKED, why)));
    }

    /// The first reasons are named, as far as they are not too long, and the others are counted, each once.
    #[test]
    fn many_reasons_are_counted() {
        let mut unread = Unread::default();
        for i in [0, 1, 2, 3, 4, 1, 4] {
            unread.add(format!("{i}{}", "\u{e9}".repeat(1000)));
        }
        let (what, why) = unread.told().unwrap();
        assert_eq!(what, COULD_NOT_BE_READ);
        assert!(why.starts_with('0') && why.ends_with("...; and 2 more"), "{why}");
        assert!(why.len() < NAMED * (MAX_REASON + 10) && unread.why.len() == NAMED, "{}", why.len());
    }
}
