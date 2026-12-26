//! Taking what was removed out of the file. A page that no longer draws a picture still names it
//! in its resources, a tag still points at a link that was taken off the page, a shared resource
//! dictionary still lists what one page drew: a full save writes everything that is still referred
//! to, so all of it would stay readable in the saved file.
//!
//! [`Gone::take_out`] walks the document as a full save does and takes out what was removed, unless
//! something else still draws it (another page with the same picture keeps it).

use std::collections::{HashMap, HashSet};

use kition_pdf_cos::{Dict, Document, ObjRef, Object};

use crate::page_streams;

/// Keys of pages, forms and pictures that hold a copy or a source of what they show.
pub(crate) const SOURCE_KEYS: [&[u8]; 7] = [b"PieceInfo", b"Metadata", b"PCAdded", b"OPI", b"Alternates", b"AF", b"Thumb"];

/// The page's id, which Kition keeps in the page's private data (`/PieceInfo /KitionPDF /Private
/// /Id`, as the KDM model's projection reads it): it says which page this is and nothing of what the
/// page shows, so it stays when the rest of that data goes.
pub(crate) fn page_id(doc: &Document, page: &Dict) -> Option<Object> {
    let inside = |dict: &Dict, key: &[u8]| dict.get(key).map(|o| doc.resolve(o)).and_then(|o| o.as_dict().cloned());
    let own = inside(&inside(page, b"PieceInfo")?, b"KitionPDF")?;
    let id = inside(&own, b"Private")?.get(b"Id").map(|id| (*doc.resolve(id)).clone()).filter(|id| matches!(id, Object::String(_)))?;
    let mut private = Dict::new();
    private.set(b"Id".to_vec(), id);
    let mut data = Dict::new();
    if let Some(date) = own.get(b"LastModified") {
        data.set(b"LastModified".to_vec(), (*doc.resolve(date)).clone());
    }
    data.set(b"Private".to_vec(), Object::Dict(private));
    let mut piece = Dict::new();
    piece.set(b"KitionPDF".to_vec(), Object::Dict(data));
    Some(Object::Dict(piece))
}

/// How deep forms without resources of their own are followed.
const MAX_DEPTH: usize = 12;

/// What a rewrite took away.
#[derive(Debug, Default)]
pub(crate) struct Gone {
    /// Pictures and forms that content no longer draws, and what it draws instead.
    objects: HashMap<ObjRef, Option<ObjRef>>,
    /// Property lists that marked content no longer names.
    lists: Vec<Object>,
    /// Annotations and form fields: these go whatever refers to them.
    annotations: HashSet<ObjRef>,
}

impl Gone {
    pub fn object(&mut self, r: ObjRef, instead: Option<ObjRef>) {
        let new = self.objects.entry(r).or_default();
        *new = new.or(instead);
    }

    pub fn property_list(&mut self, list: Object) {
        if let Some(r) = list.as_ref() {
            self.object(r, None);
        } else if !self.lists.contains(&list) {
            self.lists.push(list);
        }
    }

    pub fn annotation(&mut self, r: ObjRef) {
        self.annotations.insert(r);
    }

    pub fn merge(&mut self, other: Gone) {
        for (r, instead) in other.objects {
            self.object(r, instead);
        }
        for list in other.lists {
            self.property_list(list);
        }
        self.annotations.extend(other.annotations);
    }

    pub fn is_empty(&self) -> bool {
        self.objects.is_empty() && self.lists.is_empty() && self.annotations.is_empty()
    }

    /// Is this one of the removed objects?
    pub fn has(&self, r: ObjRef) -> bool {
        self.objects.contains_key(&r) || self.annotations.contains(&r)
    }

    /// Takes out what still refers to the removed objects nothing else shows, so a full save leaves
    /// them out. Answers how many they are.
    pub fn take_out(self, doc: &mut Document) -> usize {
        if self.is_empty() {
            return 0;
        }
        let found = Walk::new(doc, &self).run();
        let mut freed: HashSet<ObjRef> = self.objects.keys().copied().filter(|r| !found.seen.contains(r)).collect();
        freed.extend(&self.annotations);
        let lists: Vec<Object> = self.lists.iter().filter(|l| !found.lists.contains(l)).cloned().collect();
        let sweep = Sweep { freed: &freed, lists: &lists, instead: &self.objects };
        for r in found.seen {
            let object = doc.get(r);
            if !freed.contains(&r) && sweep.concerns(&object) {
                doc.set(r, sweep.clean(&object, b"").unwrap_or(Object::Null));
            }
        }
        // What something still refers to all the same goes itself.
        for r in referred(doc).intersection(&freed) {
            doc.free(*r);
        }
        freed.len()
    }
}

/// Every object a full save would write.
fn referred(doc: &Document) -> HashSet<ObjRef> {
    fn refs(o: &Object, out: &mut Vec<ObjRef>) {
        match o {
            Object::Ref(r) => out.push(*r),
            Object::Array(a) => a.iter().for_each(|o| refs(o, out)),
            Object::Dict(d) => d.iter().for_each(|(_, o)| refs(o, out)),
            Object::Stream(s) => s.dict.iter().for_each(|(_, o)| refs(o, out)),
            _ => {}
        }
    }
    let mut queue = Vec::new();
    doc.trailer().iter().for_each(|(_, o)| refs(o, &mut queue));
    let mut seen = HashSet::new();
    while let Some(r) = queue.pop() {
        if seen.insert(r) {
            refs(&doc.get(r), &mut queue);
        }
    }
    seen
}

/// The names of XObjects and property lists that content uses.
#[derive(Default)]
struct Names {
    drawn: HashSet<Vec<u8>>,
    lists: HashSet<Vec<u8>>,
}

fn entries(doc: &Document, resources: &Dict, key: &[u8]) -> Dict {
    resources.get(key).and_then(|o| doc.resolve(o).as_dict().cloned()).unwrap_or_default()
}

impl Names {
    /// Adds what `data` uses of `resources`, also through forms and Type 3 fonts that have no
    /// resources of their own.
    fn read(&mut self, doc: &Document, data: &[u8], resources: &Dict, depth: usize) {
        let xobjects = entries(doc, resources, b"XObject");
        let fonts = entries(doc, resources, b"Font");
        let mut set: HashSet<Vec<u8>> = HashSet::new();
        for op in kition_pdf_content::parse(data).ops {
            match op.op.as_slice() {
                b"Do" => {
                    let Some(name) = op.name(0) else { continue };
                    if !self.drawn.insert(name.to_vec()) || depth >= MAX_DEPTH {
                        continue;
                    }
                    if let Some(o) = xobjects.get(name)
                        && let Object::Stream(s) = &*doc.resolve(o)
                        && s.dict.name(b"Subtype") == Some(b"Form")
                        && !s.dict.contains(b"Resources")
                    {
                        self.read(doc, &s.decoded().unwrap_or_default(), resources, depth + 1);
                    }
                }
                b"BDC" | b"DP" => {
                    if let Some(Object::Name(n)) = op.operands.get(1) {
                        self.lists.insert(n.clone());
                    }
                }
                b"Tf" => {
                    let Some(name) = op.name(0) else { continue };
                    if !set.insert(name.to_vec()) || depth >= MAX_DEPTH {
                        continue;
                    }
                    if let Some(font) = fonts.get(name).and_then(|f| doc.resolve(f).as_dict().cloned())
                        && font.contains(b"CharProcs")
                        && !font.contains(b"Resources")
                    {
                        self.read(doc, &glyph_procedures(doc, &font), resources, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }
}

fn glyph_procedures(doc: &Document, font: &Dict) -> Vec<u8> {
    let mut data = Vec::new();
    for (_, o) in entries(doc, font, b"CharProcs").iter() {
        if let Object::Stream(s) = &*doc.resolve(o) {
            data.extend(s.decoded().unwrap_or_default());
            data.push(b'\n');
        }
    }
    data
}

/// What a walk through the document found.
struct Walk<'a> {
    doc: &'a Document,
    gone: &'a Gone,
    /// The objects a full save writes, without those that only resources or tags still name.
    seen: HashSet<ObjRef>,
    /// The removed direct property lists that something still uses.
    lists: Vec<Object>,
    queue: Vec<ObjRef>,
}

impl<'a> Walk<'a> {
    fn new(doc: &'a Document, gone: &'a Gone) -> Self {
        Walk { doc, gone, seen: HashSet::new(), lists: Vec::new(), queue: Vec::new() }
    }

    fn run(mut self) -> Self {
        let doc = self.doc;
        // Pages first, with the resources they inherit.
        for (i, page) in kition_pdf_model::pages(doc).iter().enumerate() {
            let Some(resources) = page.dict.get(b"Resources").and_then(|r| doc.resolve(r).as_dict().cloned()) else { continue };
            if self.names_gone(&resources) {
                let data = page_streams(doc, &page.dict, i).map(|(_, d)| d.join(&b'\n')).unwrap_or_default();
                self.uses(&data, &resources);
            }
        }
        for (key, value) in doc.trailer().iter() {
            self.follow(key, value);
        }
        while let Some(r) = self.queue.pop() {
            if !self.gone.annotations.contains(&r) && self.seen.insert(r) {
                match &*doc.get(r) {
                    Object::Stream(s) => self.dict(&s.dict, Some(s)),
                    Object::Dict(d) => self.dict(d, None),
                    other => self.follow(b"", other),
                }
            }
        }
        self
    }

    /// Do these resources name something that was removed?
    fn names_gone(&self, resources: &Dict) -> bool {
        [&b"XObject"[..], b"Properties"].iter().any(|key| {
            entries(self.doc, resources, key)
                .iter()
                .any(|(_, v)| v.as_ref().map_or_else(|| self.gone.lists.contains(v), |r| self.gone.objects.contains_key(&r)))
        })
    }

    /// Follows what `data` uses of the removed things its resources name.
    fn uses(&mut self, data: &[u8], resources: &Dict) {
        let mut names = Names::default();
        names.read(self.doc, data, resources, 0);
        for (key, used) in [(&b"XObject"[..], &names.drawn), (b"Properties", &names.lists)] {
            for (name, value) in entries(self.doc, resources, key).iter().filter(|(n, _)| used.contains(*n)) {
                match value.as_ref() {
                    Some(r) if self.gone.objects.contains_key(&r) => self.queue.push(r),
                    None if self.gone.lists.contains(value) => self.lists.push(value.clone()),
                    _ => {}
                }
                let _ = name;
            }
        }
    }

    fn dict(&mut self, d: &Dict, stream: Option<&kition_pdf_cos::Stream>) {
        if d.name(b"Type") != Some(b"Page")
            && let Some(resources) = d.get(b"Resources").and_then(|r| self.doc.resolve(r).as_dict().cloned())
            && self.names_gone(&resources)
        {
            let data = match stream {
                Some(s) => s.decoded().unwrap_or_default(),
                // A Type 3 font, or a page outside the page tree (a template).
                None if d.contains(b"CharProcs") => glyph_procedures(self.doc, d),
                None => page_streams(self.doc, d, 0).map(|(_, d)| d.join(&b'\n')).unwrap_or_default(),
            };
            self.uses(&data, &resources);
        }
        for (key, value) in d.iter() {
            self.follow(key, value);
        }
    }

    /// Follows a value found under `key`.
    fn follow(&mut self, key: &[u8], value: &Object) {
        match value {
            Object::Ref(r) => {
                // A tag of a removed object, or of content in it.
                let tag = matches!(key, b"Obj" | b"Stm") && self.gone.has(*r);
                if tag {
                    return;
                }
                // The lists of XObjects and properties: walked here for their key.
                if matches!(key, b"XObject" | b"Properties")
                    && let Object::Dict(d) = &*self.doc.get(*r)
                {
                    if self.seen.insert(*r) {
                        self.named(d);
                    }
                    return;
                }
                self.queue.push(*r);
            }
            Object::Dict(d) if matches!(key, b"XObject" | b"Properties") => self.named(d),
            Object::Dict(d) => self.dict(d, None),
            Object::Stream(s) => self.dict(&s.dict, Some(s)),
            Object::Array(a) => a.iter().for_each(|v| self.follow(key, v)),
            _ => {}
        }
    }

    /// The entries of an `/XObject` or `/Properties` dictionary: a name alone is no use.
    fn named(&mut self, d: &Dict) {
        for (_, value) in d.iter() {
            if !value.as_ref().is_some_and(|r| self.gone.objects.contains_key(&r)) {
                self.follow(b"", value);
            }
        }
    }
}

/// Takes references to freed objects out of the others.
struct Sweep<'a> {
    freed: &'a HashSet<ObjRef>,
    lists: &'a [Object],
    instead: &'a HashMap<ObjRef, Option<ObjRef>>,
}

impl Sweep<'_> {
    fn concerns(&self, o: &Object) -> bool {
        match o {
            Object::Ref(r) => self.freed.contains(r),
            Object::Array(a) => a.iter().any(|x| self.concerns(x)),
            Object::Dict(d) => self.lists.contains(o) || d.iter().any(|(_, v)| self.concerns(v)),
            Object::Stream(s) => s.dict.iter().any(|(_, v)| self.concerns(v)),
            _ => false,
        }
    }

    fn dict(&self, d: &Dict, key: &[u8]) -> Dict {
        d.iter()
            .filter(|(_, v)| !(key == b"Properties" && self.lists.contains(v)))
            .filter_map(|(k, v)| Some((k.clone(), self.clean(v, k)?)))
            .collect()
    }

    /// `o` without what was freed, or `None` when nothing is left of it. `key`: where it is.
    fn clean(&self, o: &Object, key: &[u8]) -> Option<Object> {
        match o {
            Object::Ref(r) if self.freed.contains(r) => {
                // The tags of a rewritten form are tags of the new one.
                let new = (matches!(key, b"Obj" | b"Stm")).then(|| self.instead.get(r).copied().flatten()).flatten()?;
                Some(Object::Ref(new))
            }
            Object::Array(a) => Some(Object::Array(a.iter().filter_map(|x| self.clean(x, key)).collect())),
            Object::Dict(d) => {
                let new = self.dict(d, key);
                // A reference to an object, or to content in a stream, is nothing without it.
                let lost = |k: &[u8]| d.contains(k) && !new.contains(k);
                let tag = matches!(d.name(b"Type"), Some(b"OBJR" | b"MCR")) && (lost(b"Obj") || lost(b"Stm"));
                (!tag).then_some(Object::Dict(new))
            }
            Object::Stream(s) => Some(Object::Stream(kition_pdf_cos::Stream { dict: self.dict(&s.dict, key), raw: s.raw.clone() })),
            other => Some(other.clone()),
        }
    }
}
