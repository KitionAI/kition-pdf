//! Document: cross-reference data, lazy object loading, and a copy-on-write overlay of edits.
//!
//! `Document` is cheap to clone (the original bytes, xref index and parse caches are shared), so
//! a clone is a snapshot: undo/redo and background jobs hold clones while the UI edits another.
//! Edits never touch the original bytes; the writer appends them (incremental save) or rewrites
//! the file (full save).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, Mutex, Weak};

use crate::CosError;
use crate::object::{Dict, ObjRef, Object, Stream};
use crate::parser::{Lexer, is_whitespace, parse_indirect, parse_indirect_shared};

thread_local! {
    /// The objects being loaded on this thread, innermost last (see `Document::try_get`).
    static LOADING: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Indirect `/Length` values resolved during the current outermost load: a damaged file
    /// retries a parse several ways, and each retry would resolve the same lengths again
    /// (exponential in the chain of streams whose lengths point at further streams).
    static LENGTHS: std::cell::RefCell<HashMap<u32, Option<i64>>> = std::cell::RefCell::new(HashMap::new());
}

/// Marks an object as being loaded on this thread. Loading can re-enter (indirect stream
/// `/Length`, object streams): an object already being loaded is a cycle, and the nesting is
/// bounded as well.
struct LoadGuard;

impl LoadGuard {
    const MAX: usize = 32;

    fn enter(num: u32) -> Option<Self> {
        LOADING.with(|l| {
            let mut l = l.borrow_mut();
            if l.len() >= Self::MAX || l.contains(&num) {
                return None;
            }
            l.push(num);
            Some(LoadGuard)
        })
    }
}

impl Drop for LoadGuard {
    fn drop(&mut self) {
        let outermost = LOADING.with(|l| {
            let mut l = l.borrow_mut();
            l.pop();
            l.is_empty()
        });
        if outermost {
            LENGTHS.with(|m| m.borrow_mut().clear());
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XrefEntry {
    Free { next_generation: u16 },
    InFile { offset: u64, generation: u16 },
    InStream { stream: u32, index: u32 },
}

/// One cross-reference section of the file (one per save; the first is the original).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revision {
    /// Offset of the xref section (`startxref` value).
    pub xref_offset: u64,
    /// `true` if the section is a cross-reference stream.
    pub is_stream: bool,
}

#[derive(Clone, Debug)]
struct ObjStm {
    /// (object number, byte offset within `data`).
    index: Vec<(u32, usize)>,
    /// The index says less than the stream's `/N` promises: the rest of it could not be read.
    index_cut: bool,
    data: Arc<Vec<u8>>,
}

/// Where an overlay slot came from.
#[derive(Clone, Debug, PartialEq)]
enum Slot {
    Set(u16, Arc<Object>),
    Freed(u16),
}

/// An immutable input/decode context shared by document clones. Holding this identity
/// retains neither the input bytes nor the parsed document. Weak ownership prevents an
/// expired identity from matching a later allocation at the same address.
#[derive(Clone, Debug)]
pub struct SourceIdentity(Weak<()>);

impl PartialEq for SourceIdentity {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

impl Eq for SourceIdentity {}

#[derive(Clone)]
pub struct Document {
    data: Arc<Vec<u8>>,
    source_identity: Arc<()>,
    entries: Arc<BTreeMap<u32, XrefEntry>>,
    trailer: Dict,
    revisions: Arc<Vec<Revision>>,
    repair_log: Arc<Vec<String>>,
    cache: Arc<Mutex<HashMap<u32, Arc<Object>>>>,
    objstms: Arc<Mutex<HashMap<u32, Arc<ObjStm>>>>,
    stream_limit: usize,
    overlay: BTreeMap<u32, Slot>,
    next_num: u32,
    /// Position of the `%PDF-` header (some files have junk before it).
    header_offset: usize,
    version: String,
    /// The authenticated security handler of an encrypted document.
    security: Option<Arc<kition_pdf_crypt::SecurityHandler>>,
    /// The input shows protection that could not be authenticated. It can only be viewed.
    unknown_protection: bool,
    /// Object number of the `/Encrypt` dictionary (never encrypted itself).
    encrypt_num: Option<u32>,
    /// Encryption was added, changed or removed since opening: only a full save can apply it.
    encryption_changed: bool,
    /// Set by edits that must not leave earlier revisions in the file (redaction).
    full_save: bool,
    /// The handler and `/Encrypt` object number that saves use, when encryption changed.
    out_security: Option<Arc<kition_pdf_crypt::SecurityHandler>>,
    out_encrypt_num: Option<u32>,
    /// What the file holds and no index says.
    unlisted: Option<Box<Unlisted>>,
}

/// Objects of the file that could not be listed: the members of an object stream in a rebuilt file, or
/// what a part of the index says that cannot be read or is not there.
#[derive(Clone)]
struct Unlisted {
    /// Why.
    why: CosError,
    /// Which numbers they may have ([`Document::load`]).
    numbers: Numbers,
    /// Objects the index gives by a section older than the lost part, which may give a newer one.
    doubtful: HashSet<u32>,
    /// Where the revision of the file with the object stream begins: an object from before it may have
    /// its newer definition in the stream.
    since: u64,
}

/// The numbers of the objects a lost part of an index may list.
#[derive(Clone, Default)]
struct Numbers {
    /// Any number at all.
    any: bool,
    /// The rows it should have and does not, as the ranges it counts them in.
    ranges: Vec<Range<i64>>,
}

impl Numbers {
    /// More ranges than this are taken as one: a damaged file may count a million.
    const RANGES: usize = 256;

    fn add(&mut self, range: Range<i64>) {
        let full = self.ranges.len() >= Self::RANGES;
        match self.ranges.last_mut().filter(|_| full) {
            Some(last) => *last = last.start.min(range.start)..last.end.max(range.end),
            None => self.ranges.push(range),
        }
    }

    fn may_have(&self, num: u32) -> bool {
        self.any || self.ranges.iter().any(|range| range.contains(&i64::from(num)))
    }
}

/// One section of the index as it is read.
struct Section {
    trailer: Dict,
    is_stream: bool,
    entries: BTreeMap<u32, XrefEntry>,
    /// The numbers it says it has rows for, and has none.
    missing: Numbers,
    /// It gives each object the number after its own.
    misnumbered: bool,
}

/// What reading the whole index came to ([`Document::read_xref_chain`]).
struct Chain {
    entries: BTreeMap<u32, XrefEntry>,
    trailer: Dict,
    revisions: Vec<Revision>,
    unlisted: Option<Box<Unlisted>>,
}

/// A trailer found in a file whose index has to be rebuilt: of a table, or the dictionary of a
/// cross-reference stream, which stands for one (ISO 32000-2 §7.5.8.2).
struct FoundTrailer {
    at: usize,
    dict: Dict,
    is_stream: bool,
}

/// Same-source reuse is only constructed by a document that already owns its authenticated
/// handler. It never accepts replacement bytes or a handler from an external caller.
#[derive(Clone, Copy)]
enum Authentication<'a> {
    Password(Option<&'a str>),
    AuthenticatedSource(&'a Arc<kition_pdf_crypt::SecurityHandler>),
}

/// A temporary reader for whole-document work. Its caches never populate the editor or
/// undo snapshots. Returned objects survive cache eviction; a stream read from the file is a
/// view into the input bytes (it keeps the whole input alive while held, not a copy).
pub(crate) struct ObjectReader {
    pub(crate) document: Document,
    decoded_count: usize,
}

impl ObjectReader {
    const OBJECTS: usize = 128;
    const STREAM_BYTES: usize = 8 * 1024 * 1024;

    pub(crate) fn get(&mut self, reference: ObjRef) -> Arc<Object> {
        self.try_get(reference).unwrap_or_else(|_| Arc::new(Object::Null))
    }

    /// [`Document::read`] with this reader's caches.
    pub(crate) fn read(&mut self, reference: ObjRef) -> Result<Arc<Object>, CosError> {
        let read = self.try_get(reference);
        self.document.lost_or_missing(reference, read)
    }

    pub(crate) fn try_get(&mut self, reference: ObjRef) -> Result<Arc<Object>, CosError> {
        let object = self.document.try_get(reference.num);
        if let Ok(mut streams) = self.document.objstms.lock() {
            // Only insertion changes this private cache between reads. Most neighboring
            // objects reuse a decoded stream: do not sum the whole store for every object.
            if streams.len() != self.decoded_count {
                let bytes = streams.values().fold(0usize, |bytes, stream| {
                    bytes
                        .saturating_add(stream.data.capacity())
                        .saturating_add(stream.index.capacity().saturating_mul(std::mem::size_of::<(u32, usize)>()))
                });
                if bytes > Self::STREAM_BYTES || streams.len() >= Self::OBJECTS {
                    // Retain one oversized active stream so its next object does not require
                    // decoding it again. That stream still obeys the document's decode cap.
                    let current = match self.document.xref_entry(reference.num) {
                        Some(XrefEntry::InStream { stream, .. }) => Some(stream),
                        _ => None,
                    };
                    streams.retain(|num, _| Some(*num) == current);
                }
                self.decoded_count = streams.len();
            }
        }
        // Parsed objects stay cached (an indirect /Length or a dictionary read again costs a
        // lookup, not a parse) until the cache passes its object count or holds more than
        // STREAM_BYTES of data of its own. Streams read from the file are views into the
        // input bytes, which the document keeps anyway, so they don't count; decrypted
        // streams and strings do. Checked after failed loads too: resolving a /Length may
        // have cached large objects.
        if let Ok(mut cache) = self.document.cache.lock() {
            let data = &self.document.data;
            if cache.len() >= Self::OBJECTS || cache.values().fold(0usize, |n, o| n.saturating_add(owned_bytes(o, data, 0))) > Self::STREAM_BYTES {
                cache.clear();
            }
        }
        object
    }
}

/// Bytes `object` holds of its own: string and stream data that is not a view into `data`
/// (the input file), nested a few levels deep (deeper data is rare and still bounded by the
/// reader's object count).
fn owned_bytes(object: &Object, data: &Arc<Vec<u8>>, depth: usize) -> usize {
    if depth > 4 {
        return 0;
    }
    match object {
        Object::String(s) => s.bytes.len(),
        Object::Stream(s) => {
            let own = if s.raw.shares(data) { 0 } else { s.raw.len() };
            s.dict.iter().fold(own, |n, (_, v)| n.saturating_add(owned_bytes(v, data, depth + 1)))
        }
        Object::Array(a) => a.iter().fold(0usize, |n, v| n.saturating_add(owned_bytes(v, data, depth + 1))),
        Object::Dict(d) => d.iter().fold(0usize, |n, (_, v)| n.saturating_add(owned_bytes(v, data, depth + 1))),
        _ => 0,
    }
}

impl std::fmt::Debug for Document {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Document").field("bytes", &self.data.len()).field("objects", &self.entries.len()).field("edits", &self.overlay.len()).finish()
    }
}

impl Document {
    /// A new document with an empty page tree (for split / extract / combine). It has no
    /// original bytes, so saving always writes a full file.
    pub fn new_empty() -> Self {
        let mut doc = Document {
            data: Arc::new(Vec::new()),
            source_identity: Arc::new(()),
            entries: Arc::new(BTreeMap::new()),
            trailer: Dict::new(),
            revisions: Arc::new(Vec::new()),
            repair_log: Arc::new(Vec::new()),
            cache: Arc::default(),
            objstms: Arc::default(),
            stream_limit: crate::object::MAX_DECODED,
            overlay: BTreeMap::new(),
            next_num: 1,
            header_offset: 0,
            version: "1.7".into(),
            security: None,
            unknown_protection: false,
            encrypt_num: None,
            encryption_changed: false,
            full_save: false,
            out_security: None,
            out_encrypt_num: None,
            unlisted: None,
        };
        let mut pages = Dict::new();
        pages.set(b"Type".to_vec(), Object::name("Pages"));
        pages.set(b"Kids".to_vec(), Object::Array(Vec::new()));
        pages.set(b"Count".to_vec(), Object::Int(0));
        let pages = doc.add(pages);
        let mut catalog = Dict::new();
        catalog.set(b"Type".to_vec(), Object::name("Catalog"));
        catalog.set(b"Pages".to_vec(), Object::Ref(pages));
        let root = doc.add(catalog);
        doc.trailer.set(b"Root".to_vec(), Object::Ref(root));
        doc
    }

    /// Parse a document. Damaged cross-reference data is reconstructed; see `repair_log`.
    /// Encrypted documents open only if their user password is empty; see `open_with_password`.
    pub fn open(data: Arc<Vec<u8>>) -> Result<Self, CosError> {
        Self::open_with_password(data, None)
    }

    /// Whether the file `data` opens only with a password; `false` for one anybody opens, whatever its password
    /// restricts, and for one that does not read.
    pub fn opens_only_with_password(data: &[u8]) -> bool {
        // An encrypted file names its `/Encrypt` dictionary in its trailer: most files are told without reading them.
        has_name(data, b"Encrypt") && matches!(Self::open(Arc::new(data.to_vec())), Err(CosError::NeedsPassword))
    }

    /// Parse a document, authenticating encrypted ones with `password` (owner or user; `None`
    /// tries the empty password). Fails with `NeedsPassword` / `WrongPassword` as appropriate.
    pub fn open_with_password(data: Arc<Vec<u8>>, password: Option<&str>) -> Result<Self, CosError> {
        Self::open_with_stream_limit(data, password, crate::object::MAX_DECODED)
    }

    /// Open with a tighter decompression bound for object and cross-reference streams.
    /// Inspection can use this without changing the editing reader's default limit. Such a
    /// document is read-only: objects in a larger object stream read as missing, so the
    /// writers refuse to save it ([`CosError::ReadOnlyLimit`]).
    pub fn open_with_stream_limit(data: Arc<Vec<u8>>, password: Option<&str>, stream_limit: usize) -> Result<Self, CosError> {
        Self::open_with_authentication(data, Authentication::Password(password), stream_limit)
    }

    /// Reparse this document's original bytes with its existing authenticated R6 identity.
    /// The limit is no higher than this reader's, and all parse caches are fresh. This is a
    /// capability to read the same source, not authentication of a new password or file.
    /// Mutable trailer values are ignored: the original trailer is parsed from the bytes.
    ///
    /// Returns `None` for a larger requested bound, or edited, repaired, unsupported input,
    /// or when bounded parsing fails. Callers can then use their normal password-open path.
    /// No output-encryption handler, pending edit or decoded cache is reused.
    pub fn try_reopen_authenticated_source_with_stream_limit(&self, stream_limit: usize) -> Option<Self> {
        let handler = self.security.as_ref()?;
        let stream_limit = stream_limit.min(crate::object::MAX_DECODED);
        if stream_limit > self.stream_limit
            || handler.dict().v != 5
            || handler.dict().r != 6
            || self.is_modified()
            || self.encryption_changed
            || self.full_save
            || self.out_security.is_some()
            || self.out_encrypt_num.is_some()
            || !self.repair_log.is_empty()
        {
            return None;
        }
        let reopened = Self::open_with_authentication(self.data.clone(), Authentication::AuthenticatedSource(handler), stream_limit).ok()?;
        if !reopened.repair_log.is_empty() || !reopened.security.as_ref().is_some_and(|security| Arc::ptr_eq(security, handler)) {
            return None;
        }
        Some(reopened)
    }

    fn open_with_authentication(data: Arc<Vec<u8>>, authentication: Authentication<'_>, stream_limit: usize) -> Result<Self, CosError> {
        // Viewers accept files whose header is missing or damaged as long as the body looks
        // like PDF; so do we (a note goes to the repair log).
        let header = find(&data, b"%PDF-", 0, 1024);
        let headerless = header.is_none();
        if headerless && find(&data, b" obj", 0, 4096).is_none() {
            return Err(CosError::NotPdf);
        }
        let header_offset = header.unwrap_or(0);
        let version = match header {
            Some(h) => String::from_utf8_lossy(&data[(h + 5).min(data.len())..(h + 8).min(data.len())]).trim().to_string(),
            None => "1.4".to_string(),
        };
        let mut doc = Document {
            data,
            source_identity: Arc::new(()),
            entries: Arc::new(BTreeMap::new()),
            trailer: Dict::new(),
            revisions: Arc::new(Vec::new()),
            repair_log: Arc::new(Vec::new()),
            cache: Arc::default(),
            objstms: Arc::default(),
            stream_limit: stream_limit.min(crate::object::MAX_DECODED),
            overlay: BTreeMap::new(),
            next_num: 1,
            header_offset,
            version,
            security: None,
            unknown_protection: false,
            encrypt_num: None,
            encryption_changed: false,
            full_save: false,
            out_security: None,
            out_encrypt_num: None,
            unlisted: None,
        };
        let mut log = Vec::new();
        if headerless {
            log.push("the %PDF- header is missing; reading the file as PDF 1.4".into());
        }
        let parsed = doc.read_xref_chain(&mut log);
        let ok = match parsed {
            Ok(chain) => {
                doc.entries = Arc::new(chain.entries);
                doc.trailer = chain.trailer;
                doc.revisions = Arc::new(chain.revisions);
                doc.unlisted = chain.unlisted;
                if doc.leaves_out_encryption() {
                    log.push("cross-reference data does not list the file's encryption dictionary; rebuilding from object headers".into());
                    false
                } else {
                    // Authenticate before checking the catalog: it may sit in an encrypted object
                    // stream, which reads as garbage until the key is known.
                    doc.authenticate(authentication, &mut log)?;
                    doc.root_is_catalog()
                }
            }
            Err(e) => {
                log.push(format!("cross-reference data unreadable ({e}); rebuilding from object headers"));
                false
            }
        };
        if !ok {
            if !doc.entries.is_empty() {
                log.push("cross-reference data does not lead to a valid catalog; rebuilding from object headers".into());
            }
            // Another trailer may be found, with other protection: it is authenticated anew.
            doc.reconstruct(authentication, &mut log)?;
        }
        doc.repair_log = Arc::new(log);
        doc.next_num = doc.highest_number().saturating_add(1).max(doc.stated_size()).max(1);
        Ok(doc)
    }

    /// The file has the encryption dictionary its trailer names, and its index does not say so.
    fn leaves_out_encryption(&self) -> bool {
        let Some(Object::Ref(r)) = self.trailer.get(b"Encrypt") else { return false };
        matches!(self.entries.get(&r.num), None | Some(XrefEntry::Free { .. })) && self.headers(r.num).next().is_some()
    }

    /// Takes the protection the trailer names (`/Encrypt`), if it names any. An encryption dictionary
    /// the file has and that cannot be read is an error: read without it, the file would be nonsense,
    /// and written that way it would have no protection.
    fn authenticate(&mut self, authentication: Authentication<'_>, log: &mut Vec<String>) -> Result<(), CosError> {
        let Some(enc) = self.trailer.get(b"Encrypt").cloned() else { return Ok(()) };
        // Authentication can change how the same input is decoded.
        self.source_identity = Arc::new(());
        let unreadable = |why: &str| CosError::Security(format!("the encryption dictionary cannot be read: {why}"));
        let (num, object) = match &enc {
            Object::Ref(r) => (Some(r.num), self.read(*r).map_err(|e| unreadable(&e.to_string()))?),
            other => (None, Arc::new(other.clone())),
        };
        let dict = match &*object {
            Object::Dict(dict) => dict.clone(),
            Object::Null if matches!(authentication, Authentication::AuthenticatedSource(_)) => {
                return Err(CosError::Security("the authenticated source encryption dictionary is unavailable".into()));
            }
            // Keep the tolerant view, but a missing dictionary cannot authorize a write.
            Object::Null => {
                log.push("the trailer names an /Encrypt dictionary that does not exist; reading the file as unencrypted".into());
                self.unknown_protection = true;
                self.trailer.remove(b"Encrypt");
                return Ok(());
            }
            _ => return Err(unreadable("it is not a dictionary")),
        };
        let params = crate::security::encrypt_dict(self, &dict);
        let id0 = self.first_file_id();
        let handler = match authentication {
            Authentication::Password(password) => {
                #[cfg(test)]
                authenticated_source_tests::note_password_authentication();
                Arc::new(kition_pdf_crypt::SecurityHandler::open(params, &id0, password).map_err(|e| match e {
                    kition_pdf_crypt::CryptError::WrongPassword if password.is_none() => CosError::NeedsPassword,
                    kition_pdf_crypt::CryptError::WrongPassword => CosError::WrongPassword,
                    other => CosError::Security(other.to_string()),
                })?)
            }
            Authentication::AuthenticatedSource(handler) => {
                if params != *handler.dict() {
                    return Err(CosError::Security("the authenticated source encryption dictionary changed".into()));
                }
                handler.clone()
            }
        };
        self.security = Some(handler);
        self.unknown_protection = false;
        self.encrypt_num = num;
        // Objects read while locating the catalog were read before decryption was possible.
        self.cache = Arc::default();
        self.objstms = Arc::default();
        Ok(())
    }

    pub(crate) fn check_protection(&self) -> Result<(), CosError> {
        if self.unknown_protection {
            return Err(CosError::Security("the file's protection cannot be read. Open an undamaged copy to make changes".into()));
        }
        Ok(())
    }

    /// The first half of the file identifier (`/ID`), which is part of an encrypted file's key.
    fn first_file_id(&self) -> Vec<u8> {
        match self.trailer.get(b"ID") {
            Some(Object::Array(a)) => a.first().and_then(|s| s.as_string()).map(|s| s.bytes.clone()).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// The security handler, when the document is encrypted.
    pub fn security(&self) -> Option<&kition_pdf_crypt::SecurityHandler> {
        self.security.as_deref()
    }

    /// What the opening password allows (`None` for unencrypted documents: everything).
    pub fn permissions(&self) -> Option<kition_pdf_crypt::Permissions> {
        self.security().map(|s| s.permissions())
    }

    /// Make the next save a full rewrite: earlier revisions (which still hold what an edit
    /// removed) must not stay in the file. Redaction requires this.
    pub fn require_full_save(&mut self) {
        self.full_save = true;
    }

    /// The next save must rewrite the whole file (see [`Document::require_full_save`]).
    pub fn full_save_required(&self) -> bool {
        self.full_save
    }

    /// Security was set or removed since the document was opened (the next save applies it).
    pub fn encryption_changed(&self) -> bool {
        self.encryption_changed
    }

    /// The handler used to write: the new one after `set_encryption` / `remove_encryption`,
    /// otherwise the one the document was opened with.
    pub(crate) fn output_security(&self) -> (Option<&kition_pdf_crypt::SecurityHandler>, Option<u32>) {
        if self.encryption_changed { (self.out_security.as_deref(), self.out_encrypt_num) } else { (self.security.as_deref(), self.encrypt_num) }
    }

    /// The security the next save writes: protection applied with `set_encryption`, none after
    /// `remove_encryption`, otherwise the security the document was opened with.
    pub fn output_handler(&self) -> Option<&kition_pdf_crypt::SecurityHandler> {
        self.output_security().0
    }

    /// Whether the file the next save writes opens only with a password: a protection that only restricts what may
    /// be done with the file has an empty password to open it.
    pub fn needs_password(&self) -> bool {
        self.output_handler()
            .is_some_and(|handler| kition_pdf_crypt::SecurityHandler::open(handler.dict().clone(), &self.first_file_id(), None).is_err())
    }

    /// Protect the document with a password (§7.6.4). Takes effect on the next save, which is
    /// always a full rewrite. Returns the handler (authenticated as owner).
    pub fn set_encryption(&mut self, params: &kition_pdf_crypt::NewEncryption) -> Result<(), CosError> {
        // The file identifier is part of the key; make sure it exists and keep it.
        let id0 = match self.trailer.get(b"ID") {
            Some(Object::Array(a)) if a.len() == 2 => a[0].as_string().map(|s| s.bytes.clone()).unwrap_or_default(),
            _ => {
                let mut id = generated_id(&params.seed);
                id.truncate(16);
                let s = Object::String(crate::PdfString { bytes: id.clone(), hex: true });
                self.trailer.set(b"ID".to_vec(), Object::Array(vec![s.clone(), s]));
                id
            }
        };
        let h = kition_pdf_crypt::create(params, &id0).map_err(|e| CosError::Security(e.to_string()))?;
        let d = h.dict();
        let s = |b: &[u8]| Object::String(crate::PdfString { bytes: b.to_vec(), hex: true });
        let mut e = Dict::new();
        e.set(b"Filter".to_vec(), Object::name("Standard"));
        e.set(b"V".to_vec(), Object::Int(d.v));
        e.set(b"R".to_vec(), Object::Int(d.r));
        e.set(b"Length".to_vec(), Object::Int(d.length_bits));
        e.set(b"O".to_vec(), s(&d.o));
        e.set(b"U".to_vec(), s(&d.u));
        e.set(b"P".to_vec(), Object::Int(i64::from(d.p)));
        if d.v >= 4 {
            let mut cf = Dict::new();
            let mut std_cf = Dict::new();
            std_cf.set(b"Type".to_vec(), Object::name("CryptFilter"));
            let (cfm, len) = if d.v >= 5 { ("AESV3", 32) } else { ("AESV2", 16) };
            std_cf.set(b"CFM".to_vec(), Object::name(cfm));
            std_cf.set(b"Length".to_vec(), Object::Int(len));
            std_cf.set(b"AuthEvent".to_vec(), Object::name("DocOpen"));
            cf.set(b"StdCF".to_vec(), Object::Dict(std_cf));
            e.set(b"CF".to_vec(), Object::Dict(cf));
            e.set(b"StmF".to_vec(), Object::name("StdCF"));
            e.set(b"StrF".to_vec(), Object::name("StdCF"));
            if !d.encrypt_metadata {
                e.set(b"EncryptMetadata".to_vec(), Object::Bool(false));
            }
        }
        if d.v >= 5 {
            e.set(b"OE".to_vec(), s(&d.oe));
            e.set(b"UE".to_vec(), s(&d.ue));
            e.set(b"Perms".to_vec(), s(&d.perms));
        }
        if let Some(Object::Ref(old)) = self.trailer.get(b"Encrypt").cloned() {
            self.free(old);
        }
        let r = self.add(e);
        self.trailer.set(b"Encrypt".to_vec(), Object::Ref(r));
        // Objects are still read with the original handler; saves use the new one.
        self.out_security = Some(Arc::new(h));
        self.out_encrypt_num = Some(r.num);
        self.encryption_changed = true;
        Ok(())
    }

    /// Remove password protection (requires the document to be open — any authenticated
    /// password; callers should require the owner password, §7.6.4). Applied by a full save.
    pub fn remove_encryption(&mut self) {
        if let Some(Object::Ref(r)) = self.trailer.get(b"Encrypt").cloned() {
            self.free(r);
        }
        self.trailer.remove(b"Encrypt");
        self.out_security = None;
        self.out_encrypt_num = None;
        self.encryption_changed = true;
    }

    /// Decrypt a freshly parsed indirect object if the document is encrypted.
    fn decrypted(&self, id: ObjRef, o: Object) -> Object {
        match &self.security {
            Some(h) if Some(id.num) != self.encrypt_num => crate::security::transform(h, &o, id.num, id.generation, true),
            _ => o,
        }
    }

    pub fn bytes(&self) -> &Arc<Vec<u8>> {
        &self.data
    }

    /// Identity of the original bytes, xref and authenticated decode context. Edits and
    /// clones preserve it; reopening (including after any save) produces a new identity.
    pub fn source_identity(&self) -> SourceIdentity {
        SourceIdentity(Arc::downgrade(&self.source_identity))
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn trailer(&self) -> &Dict {
        &self.trailer
    }

    pub fn trailer_mut(&mut self) -> &mut Dict {
        &mut self.trailer
    }

    pub fn revisions(&self) -> &[Revision] {
        &self.revisions
    }

    /// Where each revision of the file ends (oldest first): the byte after the `%%EOF` (and its
    /// end-of-line) that closes its cross-reference section. `data[..end]` is that revision as it
    /// was saved. A linearized file's first-page section belongs to the revision it precedes, so
    /// ends only ever increase. Empty for a reconstructed file.
    pub fn revision_ends(&self) -> Vec<usize> {
        let d = &self.data[..];
        let mut ends: Vec<usize> = Vec::with_capacity(self.revisions.len());
        for r in self.revisions.iter() {
            let from = (r.xref_offset as usize).saturating_add(self.header_offset).min(d.len());
            let Some(at) = d[from..].windows(5).position(|w| w == b"%%EOF") else { continue };
            let mut end = from + at + 5;
            while end < d.len() && matches!(d[end], b'\r' | b'\n') && end - (from + at + 5) < 2 {
                end += 1;
            }
            match ends.last_mut() {
                Some(last) if end <= *last => {}
                _ => ends.push(end),
            }
        }
        ends
    }

    pub fn repair_log(&self) -> &[String] {
        &self.repair_log
    }

    /// Add a line to [`Self::repair_log`]: a leniency applied while reading that the user should
    /// know about (fidelity: never silent).
    pub fn note_repair(&mut self, line: String) {
        let mut log = self.repair_log.as_ref().clone();
        log.push(line);
        self.repair_log = Arc::new(log);
    }

    /// `true` when there are unsaved edits.
    pub fn is_modified(&self) -> bool {
        !self.overlay.is_empty()
    }

    /// Object numbers changed since the document was opened (or last saved).
    pub fn modified_objects(&self) -> Vec<u32> {
        self.overlay.keys().copied().collect()
    }

    /// Where object `num` is stored in the file (ignoring unsaved edits).
    pub fn xref_entry(&self, num: u32) -> Option<XrefEntry> {
        self.entries.get(&num).cloned()
    }

    /// Object `num` has an unsaved edit.
    pub fn is_edited(&self, num: u32) -> bool {
        self.overlay.contains_key(&num)
    }

    pub fn root(&self) -> Option<ObjRef> {
        self.trailer.reference(b"Root")
    }

    // ── object access ───────────────────────────────────────────────────────────────────────

    /// Fetch an object by reference. Missing objects are `Null` (ISO 32000-2 §7.3.10).
    pub fn get(&self, r: ObjRef) -> Arc<Object> {
        self.try_get(r.num).unwrap_or_else(|_| Arc::new(Object::Null))
    }

    /// Follow a reference if `o` is one; otherwise return `o` itself.
    pub fn resolve(&self, o: &Object) -> Arc<Object> {
        match o {
            Object::Ref(r) => self.get(*r),
            other => Arc::new(other.clone()),
        }
    }

    /// Object `r` for a caller that copies it or puts something in its place, which would lose
    /// what the file holds if a failed read passed for nothing, as it does in [`Document::get`]:
    /// null when the file has no such object, and [`CosError::UnreadableObject`] when it has one
    /// that could not be read.
    pub fn read(&self, r: ObjRef) -> Result<Arc<Object>, CosError> {
        self.lost_or_missing(r, self.try_get(r.num))
    }

    /// [`Document::read`] of a value: a reference is followed, anything else is itself.
    pub fn read_value(&self, o: &Object) -> Result<Arc<Object>, CosError> {
        match o {
            Object::Ref(r) => self.read(*r),
            other => Ok(Arc::new(other.clone())),
        }
    }

    /// The dictionary under `key` of `d`, for an edit that writes it anew with something changed:
    /// empty when there is none, and the error of one that could not be read ([`Document::read`]).
    pub fn read_dict(&self, d: &Dict, key: &[u8]) -> Result<Dict, CosError> {
        let value = d.get(key).map(|v| self.read_value(v)).transpose()?;
        Ok(value.and_then(|v| v.as_dict().cloned()).unwrap_or_default())
    }

    /// [`Document::read_dict`] for an array.
    pub fn read_array(&self, d: &Dict, key: &[u8]) -> Result<Vec<Object>, CosError> {
        let value = d.get(key).map(|v| self.read_value(v)).transpose()?;
        Ok(value.and_then(|v| v.as_array().cloned()).unwrap_or_default())
    }

    /// Whether `stream` has all the data the file gives it, for a caller that writes it anew or
    /// decides by it what to leave out: [`CosError::UnreadableObject`] with the object that says how
    /// long it is when that one could not be read. The data then end at the first `endstream`, which
    /// may be a part of them.
    pub fn check_whole(&self, stream: &Stream) -> Result<(), CosError> {
        match stream.dict.get(b"Length") {
            Some(Object::Ref(length)) => self.read(*length).map(drop),
            _ => Ok(()),
        }
    }

    /// What reading `r` came to, with a missing object told from one that could not be read. A
    /// reference with a generation the file does not have is one to nothing (ISO 32000-2
    /// §7.3.10), whatever is stored under its number.
    pub(crate) fn lost_or_missing(&self, r: ObjRef, read: Result<Arc<Object>, CosError>) -> Result<Arc<Object>, CosError> {
        match read {
            Ok(o) => Ok(o),
            Err(CosError::MissingObject(_)) => Ok(Arc::new(Object::Null)),
            Err(e @ CosError::UnreadableObject { .. }) => Err(e),
            Err(_) if !self.has_generation(r) && !self.may_be_unlisted(r.num) => Ok(Arc::new(Object::Null)),
            Err(e) => Err(CosError::UnreadableObject { num: r.num, why: e.to_string() }),
        }
    }

    /// A lost part of the index may list object `num`, with a generation nothing here says.
    fn may_be_unlisted(&self, num: u32) -> bool {
        self.unlisted.as_deref().is_some_and(|unlisted| {
            let known = self.entries.contains_key(&num);
            unlisted.doubtful.contains(&num) || (!known && unlisted.numbers.ranges.iter().any(|range| range.contains(&i64::from(num))))
        })
    }

    /// The file has object `r.num` with the generation `r` asks for: in its index, or in a header
    /// anywhere in it (an index may state another generation than the object's own header).
    fn has_generation(&self, r: ObjRef) -> bool {
        self.generation(r.num) == r.generation || self.headers(r.num).any(|(_, generation)| generation == r.generation)
    }

    /// The file has the object `r`, and its index says that it has none (a free entry, or no entry).
    /// One an edit deleted is not in the file any more.
    pub(crate) fn has_unlisted(&self, r: ObjRef) -> bool {
        !matches!(self.entries.get(&r.num), Some(XrefEntry::InFile { .. } | XrefEntry::InStream { .. }))
            && !self.is_edited(r.num)
            && self.headers(r.num).any(|(_, generation)| generation == r.generation)
    }

    /// Where the file has a header of object `num` (`num G obj`), and its generation, in the order of
    /// the file.
    fn headers(&self, num: u32) -> impl Iterator<Item = (usize, u16)> + '_ {
        let (data, number) = (&self.data, num.to_string());
        let mut from = 0;
        std::iter::from_fn(move || {
            while let Some(at) = find(data, number.as_bytes(), from, data.len()) {
                from = at + 1;
                let in_a_number = at.checked_sub(1).and_then(|before| data.get(before)).is_some_and(|b| b.is_ascii_digit() || b"+-.".contains(b));
                if !in_a_number && let Some(generation) = header(data, at, num) {
                    return Some((at, generation));
                }
            }
            None
        })
    }

    /// Resolve and return a dictionary (a stream's dictionary counts).
    pub fn dict(&self, o: &Object) -> Option<Dict> {
        self.resolve(o).as_dict().cloned()
    }

    pub fn try_get(&self, num: u32) -> Result<Arc<Object>, CosError> {
        match self.overlay.get(&num) {
            Some(Slot::Set(_, o)) => return Ok(o.clone()),
            Some(Slot::Freed(_)) => return Ok(Arc::new(Object::Null)),
            None => {}
        }
        if let Some(o) = self.cache.lock().map_err(|_| CosError::Poisoned)?.get(&num) {
            return Ok(o.clone());
        }
        // Loading can re-enter (indirect stream `/Length`, object streams); damaged files make
        // cycles such as `6 0 obj << /Length 6 0 R >>`. Bound the nesting on every path.
        let _guard =
            LoadGuard::enter(num).ok_or_else(|| CosError::Syntax { offset: 0, detail: format!("reference cycle while loading object {num}") })?;
        let mut obj = self.load(num, 0)?;
        // A file holds no one's user ids: what its comments hold of them is not read.
        crate::writer::drop_private_keys(&mut obj);
        let obj = Arc::new(obj);
        self.cache.lock().map_err(|_| CosError::Poisoned)?.insert(num, obj.clone());
        Ok(obj)
    }

    /// Visit every current object without filling this document's editing cache.
    ///
    /// Full-document searches (for example, standalone timestamps) need to inspect objects
    /// that may never be used again. Keep their parse caches private and release them in
    /// batches. Returned objects own their data and remain valid after the next batch.
    pub fn scan_objects(&self) -> impl Iterator<Item = (ObjRef, Arc<Object>)> + use<> {
        let numbers = self.object_numbers();
        let mut reader = self.object_reader();
        numbers.into_iter().map(move |num| {
            let reference = ObjRef::new(num, reader.document.generation(num));
            (reference, reader.get(reference))
        })
    }

    /// Like [`Self::scan_objects`], preserving read errors for callers that must distinguish
    /// incomplete discovery from an actual null object. Caches remain private and bounded.
    pub fn scan_objects_checked(&self) -> impl Iterator<Item = (ObjRef, Result<Arc<Object>, CosError>)> + use<> {
        self.scan_objects_subset(self.object_numbers())
    }

    /// Inspect selected current objects with the same bounded cache as a whole-file scan.
    /// Missing/freed numbers yield `Null`; malformed objects return their read error.
    pub fn scan_objects_subset(&self, numbers: Vec<u32>) -> impl Iterator<Item = (ObjRef, Result<Arc<Object>, CosError>)> + use<> {
        let mut reader = self.object_reader();
        numbers.into_iter().map(move |num| {
            let reference = ObjRef::new(num, reader.document.generation(num));
            (reference, reader.try_get(reference))
        })
    }

    /// Inspect selected objects in the immutable source, ignoring all unsaved edits. This
    /// allows a consumer to check an edit's dependencies without retaining an old document.
    pub fn scan_original_objects_subset(&self, numbers: Vec<u32>) -> impl Iterator<Item = (ObjRef, Result<Arc<Object>, CosError>)> + use<> {
        let mut reader = self.object_reader();
        reader.document.overlay.clear();
        numbers.into_iter().map(move |num| {
            let reference = ObjRef::new(num, reader.document.generation(num));
            (reference, reader.try_get(reference))
        })
    }

    /// Opened with a tighter stream limit than editing uses ([`Document::open_with_stream_limit`]).
    pub(crate) fn stream_limited(&self) -> bool {
        self.stream_limit < crate::object::MAX_DECODED
    }

    pub(crate) fn object_reader(&self) -> ObjectReader {
        let mut document = self.clone();
        document.cache = Arc::default();
        document.objstms = Arc::default();
        ObjectReader { document, decoded_count: 0 }
    }

    fn load(&self, num: u32, depth: u32) -> Result<Object, CosError> {
        if depth > 16 {
            return Err(CosError::Syntax { offset: 0, detail: "reference cycle while loading".into() });
        }
        match self.entries.get(&num) {
            // A number the file seems not to have may be one of those that could not be listed.
            None => match self.unlisted.as_deref() {
                Some(unlisted) if unlisted.numbers.may_have(num) => Err(unlisted.why.clone()),
                _ => Ok(Object::Null),
            },
            Some(XrefEntry::Free { .. }) => match self.unlisted.as_deref() {
                Some(unlisted) if unlisted.doubtful.contains(&num) => Err(unlisted.why.clone()),
                _ => Ok(Object::Null),
            },
            Some(XrefEntry::InFile { offset, .. }) => {
                let resolve = |r: ObjRef| self.stream_length(r);
                let off = *offset as usize;
                let unread = std::cell::RefCell::new(None);
                let at = |off: usize| match parse_indirect_shared(&self.data, off, &resolve) {
                    Ok((id, o)) if id.num == num => Some(self.decrypted(id, o)),
                    Err(e) if header(&self.data, off, num).is_some() => {
                        unread.replace(Some(e));
                        None
                    }
                    _ => None,
                };
                // Offsets relative to a shifted header, or simply wrong: try both fixes.
                let found = at(off).or_else(|| if self.header_offset == 0 { None } else { at(off.saturating_add(self.header_offset)) });
                match (found, unread.into_inner()) {
                    (Some(o), _) => Ok(o),
                    // The object is where the file says, and nothing here can read it: that is the
                    // answer, not a missing object, nor an older revision found by the scan.
                    (None, Some(e)) => Err(e),
                    (None, None) => self.scan_for(num).map(|(id, o)| self.decrypted(id, o)),
                }
            }
            Some(XrefEntry::InStream { stream, index }) => {
                let stm = self.objstm(*stream)?;
                let at_index = stm.index.get(*index as usize).filter(|(n, _)| *n == num);
                match at_index.or_else(|| stm.index.iter().find(|(n, _)| *n == num)) {
                    Some((_, off)) => Lexer::new(&stm.data, *off).object(),
                    None if stm.index_cut => {
                        Err(CosError::Syntax { offset: 0, detail: format!("the index of object stream {stream} ends before object {num}") })
                    }
                    None => Err(CosError::MissingObject(num)),
                }
            }
        }
    }

    /// Whether object `num` as it is read is what the file's index gives: a lost part of a newer section
    /// may give another one, and what is written in its place would hide that one.
    pub(crate) fn check_listed(&self, num: u32) -> Result<(), CosError> {
        match self.unlisted.as_deref() {
            Some(unlisted) if unlisted.doubtful.contains(&num) && !self.overlay.contains_key(&num) => {
                Err(CosError::UnreadableObject { num, why: unlisted.why.to_string() })
            }
            _ => Ok(()),
        }
    }

    /// Whether object `num` as it is read is the file's newest: an object stream of a later revision that
    /// could not be listed may hold another one, and so may a lost part of the index
    /// ([`Document::read`] can still show the older one). Check before copying or replacing it.
    pub fn check_newest(&self, num: u32) -> Result<(), CosError> {
        let Some(unlisted) = self.unlisted.as_deref() else { return Ok(()) };
        if unlisted.doubtful.contains(&num) {
            return Err(CosError::UnreadableObject { num, why: unlisted.why.to_string() });
        }
        let place = match self.entries.get(&num) {
            Some(XrefEntry::InStream { stream, .. }) => self.entries.get(stream),
            entry => entry,
        };
        match place {
            Some(XrefEntry::InFile { offset, .. }) if *offset < unlisted.since => Err(unlisted.why.clone()),
            _ => Ok(()),
        }
    }

    /// The length a stream takes from the object `r`, asked for while loading the stream.
    fn stream_length(&self, r: ObjRef) -> Option<i64> {
        if let Some(known) = LENGTHS.with(|m| m.borrow().get(&r.num).copied()) {
            return known;
        }
        let length = self.try_get(r.num).ok().and_then(|o| o.as_int());
        LENGTHS.with(|m| m.borrow_mut().insert(r.num, length));
        length
    }

    fn objstm(&self, num: u32) -> Result<Arc<ObjStm>, CosError> {
        if let Some(s) = self.objstms.lock().map_err(|_| CosError::Poisoned)?.get(&num) {
            return Ok(s.clone());
        }
        let Object::Stream(s) = &*self.try_get(num)? else { return Err(CosError::MissingObject(num)) };
        // Without the two numbers nothing in the stream can be found: it is damaged, not empty.
        let damaged = |what: &str| CosError::Syntax { offset: 0, detail: format!("object stream {num} {what}") };
        let count = |key: &[u8]| s.dict.get(key).and_then(|v| self.resolve(v).as_int()).and_then(|n| usize::try_from(n).ok());
        let n = count(b"N").ok_or_else(|| damaged("does not say how many objects it holds (/N)"))?;
        let first = count(b"First").ok_or_else(|| damaged("does not say where its objects begin (/First)"))?;
        let data = s.decoded_within(self.stream_limit)?;
        let mut lx = Lexer::new(&data, 0);
        let mut index = Vec::new();
        for _ in 0..n.min(1_000_000) {
            let (Some(Object::Int(onum)), Some(Object::Int(off))) = (lx.object().ok(), lx.object().ok()) else { break };
            // The index reaches past /First: read by it, an object would be read out of the index.
            if lx.pos > first {
                return Err(damaged("has an index that runs into its objects"));
            }
            let (Ok(onum), Ok(off)) = (u32::try_from(onum), usize::try_from(off)) else { break };
            index.push((onum, first.saturating_add(off)));
        }
        // Between a complete index and the objects there is nothing, or members /N does not count.
        let mut more = false;
        if index.len() == n {
            lx.skip_ws();
            more = lx.pos < first;
            if more && (!matches!((lx.object(), lx.object()), (Ok(Object::Int(_)), Ok(Object::Int(_)))) || lx.pos > first) {
                return Err(damaged("does not begin its objects where it says (/First)"));
            }
        }
        let stm = Arc::new(ObjStm { index_cut: more || index.len() < n, index, data: Arc::new(data) });
        self.objstms.lock().map_err(|_| CosError::Poisoned)?.insert(num, stm.clone());
        Ok(stm)
    }

    /// Last-resort lookup: scan the file for `num G obj`. The newest one is the object, readable
    /// or not: an older revision does not stand in for it. [`CosError::MissingObject`] when the
    /// file has no such header.
    fn scan_for(&self, num: u32) -> Result<(ObjRef, Object), CosError> {
        let mut found = Err(CosError::MissingObject(num));
        for (at, _) in self.headers(num) {
            found = parse_indirect_shared(&self.data, at, &|r| self.stream_length(r));
        }
        found
    }

    /// Object `num`, which could not be read, says that it is an object stream.
    fn heads_object_stream(&self, num: u32) -> bool {
        let Some(XrefEntry::InFile { offset, .. }) = self.entries.get(&num) else { return false };
        let from = usize::try_from(*offset).unwrap_or(usize::MAX);
        let end = find(&self.data, b"endobj", from, from.saturating_add(1024)).unwrap_or(from.saturating_add(1024));
        find(&self.data, b"/ObjStm", from, end).is_some()
    }

    // ── editing ─────────────────────────────────────────────────────────────────────────────

    /// Stream data still pointing into another document's file would keep that whole file
    /// alive for as long as this edit exists: give it a buffer of its own (just its bytes).
    fn adopt(&self, obj: Object) -> Object {
        match obj {
            Object::Stream(mut s) if s.raw.borrows_other_than(&self.data) => {
                s.raw = s.raw.detached();
                Object::Stream(s)
            }
            other => other,
        }
    }

    /// Replace an object (keeping its generation).
    pub fn set(&mut self, r: ObjRef, obj: impl Into<Object>) {
        let obj = self.adopt(obj.into());
        self.overlay.insert(r.num, Slot::Set(r.generation, Arc::new(obj)));
        if r.num >= self.next_num {
            self.next_num = r.num.saturating_add(1);
        }
    }

    /// Add a new indirect object and return its reference.
    pub fn add(&mut self, obj: impl Into<Object>) -> ObjRef {
        // With none left above the numbers in use, one nothing uses, never one something does.
        let num = if self.next_num <= HIGHEST_NUMBER { self.next_num } else { self.unused_number() };
        let r = ObjRef::new(num, 0);
        self.next_num = self.next_num.saturating_add(1);
        let obj = self.adopt(obj.into());
        self.overlay.insert(r.num, Slot::Set(0, Arc::new(obj)));
        r
    }

    /// The highest number nothing uses, in the file or in the edits.
    pub(crate) fn unused_number(&self) -> u32 {
        (1..=HIGHEST_NUMBER).rev().find(|n| !self.entries.contains_key(n) && !self.overlay.contains_key(n)).unwrap_or(u32::MAX)
    }

    /// Delete an object (its number becomes free with the next generation).
    pub fn free(&mut self, r: ObjRef) {
        self.overlay.insert(r.num, Slot::Freed(r.generation.saturating_add(1)));
    }

    /// Edit a dictionary (or stream dictionary) object in place.
    pub fn update_dict(&mut self, r: ObjRef, f: impl FnOnce(&mut Dict)) -> Result<(), CosError> {
        self.check_listed(r.num)?;
        let mut obj = (*self.read(r)?).clone();
        let d = obj.as_dict_mut().ok_or(CosError::NotADictionary(r))?;
        f(d);
        self.set(r, obj);
        Ok(())
    }

    /// Current generation of an object number.
    pub fn generation(&self, num: u32) -> u16 {
        match self.overlay.get(&num) {
            Some(Slot::Set(g, _)) => *g,
            Some(Slot::Freed(g)) => *g,
            None => match self.entries.get(&num) {
                Some(XrefEntry::InFile { generation, .. }) => *generation,
                Some(XrefEntry::Free { next_generation }) => *next_generation,
                _ => 0,
            },
        }
    }

    /// Every unsaved edit in object-number order: `(number, generation, object)`, with `None`
    /// for an object freed. Kition's KDM bridge writes these as a KDM state's overlay entries.
    pub fn overlay_entries(&self) -> impl Iterator<Item = (u32, u16, Option<Arc<Object>>)> + '_ {
        self.overlay.iter().map(|(n, s)| match s {
            Slot::Set(g, o) => (*n, *g, Some(o.clone())),
            Slot::Freed(g) => (*n, *g, None),
        })
    }

    /// Frees what the edits added for `taken` and nothing else refers to any more: the objects
    /// `taken` names and those they reach through other added objects (numbers the file does not
    /// define), unless the trailer, an object of the file the edits changed, or an added object
    /// those reach still refers to one. For an edit that takes added objects out again (a comment
    /// made and then deleted before saving, with its replies, pop-up, appearance and mentions): a
    /// freed object is not written by a save, so the file never holds what was deleted before it
    /// was saved. Objects of the file are left alone (an incremental save keeps their bytes in
    /// the earlier revision whatever is done here). An unchanged object of the file refers only to
    /// the file's own numbers, so only the edits are walked. Answers how many were freed.
    pub fn free_unreferenced_additions(&mut self, taken: &[ObjRef]) -> usize {
        let added = |num: &u32| matches!(self.overlay.get(num), Some(Slot::Set(..))) && !self.entries.contains_key(num);
        // Through added objects only, from `start`: the added numbers reached.
        let reach = |start: Vec<Arc<Object>>, seen: &mut HashSet<u32>| {
            let mut queue = start;
            while let Some(object) = queue.pop() {
                crate::writer::collect_refs(&object, &mut |r| {
                    if added(&r.num)
                        && seen.insert(r.num)
                        && let Some(Slot::Set(_, next)) = self.overlay.get(&r.num)
                    {
                        queue.push(next.clone());
                    }
                });
            }
        };
        let mut candidates: HashSet<u32> = taken.iter().map(|r| r.num).filter(|num| added(num)).collect();
        let start: Vec<Arc<Object>> = candidates
            .iter()
            .filter_map(|num| match self.overlay.get(num) {
                Some(Slot::Set(_, object)) => Some(object.clone()),
                _ => None,
            })
            .collect();
        reach(start, &mut candidates);
        if candidates.is_empty() {
            return 0;
        }
        let mut kept: HashSet<u32> = HashSet::new();
        let mut roots = vec![Arc::new(Object::Dict(self.trailer.clone()))];
        roots.extend(self.overlay.iter().filter_map(|(num, slot)| match slot {
            Slot::Set(_, object) if self.entries.contains_key(num) => Some(object.clone()),
            _ => None,
        }));
        reach(roots, &mut kept);
        let mut freed = 0;
        for num in candidates.difference(&kept).copied().collect::<Vec<_>>() {
            self.free(ObjRef::new(num, self.generation(num)));
            freed += 1;
        }
        freed
    }

    /// The document has numbers left for the objects an edit and its save add, which go above the
    /// highest it uses. A file may number an object as high as the format's integers go; one that
    /// does has no room, and is shown, not edited.
    pub fn check_numbers_left(&self) -> Result<(), CosError> {
        let highest = self.highest_number();
        if highest > HIGHEST_WITH_ROOM { Err(CosError::NoNumbersLeft(highest)) } else { Ok(()) }
    }

    /// The highest number of the file's index that counts for numbering new objects: an object's,
    /// or that of a free entry that leaves room. A free entry above that holds nothing.
    fn highest_number(&self) -> u32 {
        let counts = |(num, entry): &(&u32, &XrefEntry)| **num <= HIGHEST_WITH_ROOM || !matches!(entry, XrefEntry::Free { .. });
        self.entries.iter().rev().find(counts).map_or(0, |(num, _)| *num)
    }

    /// The trailer's `/Size`, which keeps the numbers below it for the file: 0 when it says none,
    /// or one that leaves no numbers for new objects, which is a damaged count. The numbers a section
    /// counts and has no rows for are the file's too.
    fn stated_size(&self) -> u32 {
        let counted = self.unlisted.as_deref().into_iter().flat_map(|unlisted| unlisted.numbers.ranges.iter().map(|range| range.end));
        let sizes = self.trailer.int(b"Size").into_iter().chain(counted);
        sizes.filter_map(|size| u32::try_from(size).ok()).filter(|size| *size <= HIGHEST_WITH_ROOM + 1).max().unwrap_or(0)
    }

    /// The number the next [`Document::add`] takes. Freshly opened, it is one past the highest
    /// number the file uses (cross-reference entries or a `/Size` that leaves numbers above it).
    pub fn next_num(&self) -> u32 {
        self.next_num
    }

    /// One greater than the highest object number the document defines: in the file's
    /// cross-reference sections (at least its trailer's `/Size`) or in its edits (objects set or
    /// freed). What an incremental save writes as `/Size` (ISO 32000-1 §7.5.5), which never counts
    /// numbers [`Document::next_num`] passed without anything taking them.
    pub fn defined_size(&self) -> u32 {
        let file = self.entries.first_key_value().map_or(0, |_| self.highest_number().saturating_add(1));
        let edits = self.overlay.keys().next_back().map_or(0, |num| num.saturating_add(1));
        file.max(edits).max(self.stated_size())
    }

    /// Makes [`Document::add`] take numbers from `next` on, when that is higher than the number
    /// it takes now (numbers in use stay out of reach). Kition's KDM bridge reserves the numbers
    /// a KDM state's other objects use this way.
    pub fn raise_next_num(&mut self, next: u32) {
        self.next_num = self.next_num.max(next);
    }

    /// Records object `num` as freed with exactly `generation` (what [`Document::free`] leaves
    /// is the next generation of a reference): how a stored overlay is read back.
    pub fn set_freed(&mut self, num: u32, generation: u16) {
        self.overlay.insert(num, Slot::Freed(generation));
    }

    /// All object numbers known (file and overlay), excluding freed ones.
    pub fn object_numbers(&self) -> Vec<u32> {
        // Both maps are ordered. Overlay slots replace source slots, including frees;
        // merge them directly without a second set and a sort of every object number.
        let mut numbers = Vec::with_capacity(self.entries.len().max(self.overlay.len()));
        let mut source = self.entries.iter().peekable();
        for (&num, slot) in &self.overlay {
            while source.peek().is_some_and(|(n, _)| **n < num) {
                if let Some((&n, entry)) = source.next()
                    && !matches!(entry, XrefEntry::Free { .. })
                {
                    numbers.push(n);
                }
            }
            if source.peek().is_some_and(|(n, _)| **n == num) {
                source.next();
            }
            if matches!(slot, Slot::Set(..)) {
                numbers.push(num);
            }
        }
        numbers.extend(source.filter_map(|(&num, entry)| (!matches!(entry, XrefEntry::Free { .. })).then_some(num)));
        numbers
    }

    /// Rebase this document on bytes written by the writer (after a save): edits become part of
    /// the file and the overlay is cleared, so the next incremental save appends only new edits.
    pub fn reopen_after_save(&self, bytes: Arc<Vec<u8>>) -> Result<Self, CosError> {
        Document::open(bytes)
    }

    // ── cross-reference parsing ─────────────────────────────────────────────────────────────

    fn root_is_catalog(&self) -> bool {
        let Some(r) = self.root() else { return false };
        matches!(self.try_get(r.num).as_deref(), Ok(Object::Dict(d)) if d.name(b"Type") == Some(b"Catalog") || d.contains(b"Pages"))
    }

    /// Reads every section of the index, the newest first. A part of it that is lost (a section or the
    /// stream of a hybrid file that cannot be read, rows a section counts and does not have) leaves
    /// what it may have said in [`Chain::unlisted`].
    fn read_xref_chain(&self, log: &mut Vec<String>) -> Result<Chain, CosError> {
        let data = &self.data;
        let tail_start = data.len().saturating_sub(4096);
        let sx = rfind(data, b"startxref", tail_start).ok_or(CosError::Syntax { offset: data.len(), detail: "no startxref".into() })?;
        let mut lx = Lexer::new(data, sx + 9);
        let first = match lx.object() {
            Ok(Object::Int(n)) if n >= 0 => n as u64,
            _ => return Err(CosError::Syntax { offset: sx, detail: "bad startxref value".into() }),
        };
        let mut entries = BTreeMap::new();
        let mut trailer: Option<(Dict, bool)> = None;
        let mut revisions = Vec::new();
        let mut visited = HashSet::new();
        // What the lost parts of the sections read so far may say, and which of the entries they put in doubt.
        let mut lost: Option<CosError> = None;
        let mut numbers = Numbers::default();
        let mut doubtful = HashSet::new();
        let unread = |at: u64| Some(CosError::Syntax { offset: at as usize, detail: "a part of the file's index cannot be read".into() });
        let mut next = Some(first);
        while let Some(off) = next.take() {
            if !visited.insert(off) || visited.len() > 10_000 {
                log.push(format!("cross-reference chain loops at offset {off}; stopped"));
                break;
            }
            // This section's own entries; older sections only fill what newer ones left out.
            let mut sect = match self.read_section(off as usize) {
                Ok(v) => v,
                Err(e) if self.header_offset > 0 => {
                    log.push(format!("xref at {off} unreadable ({e}); retrying relative to the header"));
                    self.read_section(off as usize + self.header_offset)?
                }
                Err(e) => {
                    if revisions.is_empty() {
                        return Err(e);
                    }
                    log.push(format!("older cross-reference section at {off} is unreadable: {e}"));
                    lost = unread(off);
                    numbers.any = true;
                    break;
                }
            };
            // Read as it stands, the first object would be a free one, and a program that goes by the
            // table finds nothing under its number: the file is read, and written anew, without it.
            if sect.misnumbered {
                return Err(CosError::Syntax { offset: off as usize, detail: "the table gives each object the number after its own".into() });
            }
            revisions.push(Revision { xref_offset: off, is_stream: sect.is_stream });
            // Hybrid files (§7.5.8.4): the /XRefStm entries supplement the table and replace the
            // free entries it gives objects only a cross-reference stream can locate.
            let mut hidden = Numbers::default();
            if let Some(x) = sect.trailer.int(b"XRefStm").filter(|x| *x >= 0) {
                match self.read_section(x as usize) {
                    Ok(stm) => {
                        for (num, e) in stm.entries {
                            if sect.entries.get(&num).is_none_or(|old| matches!(old, XrefEntry::Free { .. })) {
                                sect.entries.insert(num, e);
                            }
                        }
                        hidden = stm.missing;
                    }
                    Err(e) => {
                        log.push(format!("hybrid /XRefStm at {x} unreadable: {e}"));
                        lost = unread(x as u64);
                        hidden.any = true;
                    }
                }
            }
            if !sect.missing.ranges.is_empty() || !hidden.ranges.is_empty() {
                log.push(format!("the cross-reference section at {off} has fewer entries than it counts"));
                lost = Some(CosError::Syntax { offset: off as usize, detail: "a part of the file's index is missing".into() });
            }
            for (num, e) in sect.entries {
                // Number 0 heads the list of free ones: it is no object's.
                let hides = num != 0 && matches!(e, XrefEntry::Free { .. }) && hidden.may_have(num);
                entries.entry(num).or_insert_with(|| {
                    if hides || numbers.may_have(num) {
                        doubtful.insert(num);
                    }
                    e
                });
            }
            numbers.any |= hidden.any;
            hidden.ranges.into_iter().chain(sect.missing.ranges).for_each(|range| numbers.add(range));
            // No section can be at 0, where the file's header is: some programs write it for "none".
            next = sect.trailer.int(b"Prev").filter(|p| *p > 0).map(|p| p as u64);
            if trailer.is_none() {
                trailer = Some((sect.trailer, sect.is_stream));
            }
        }
        revisions.reverse();
        let (trailer, is_stream) = trailer.ok_or(CosError::Syntax { offset: 0, detail: "no trailer".into() })?;
        let trailer = without_index_keys(trailer, is_stream);
        let unlisted = lost.map(|why| Box::new(Unlisted { why, numbers, doubtful, since: 0 }));
        Ok(Chain { entries, trailer, revisions, unlisted })
    }

    /// Reads the section at `off`: a table with its trailer, or a cross-reference stream.
    fn read_section(&self, off: usize) -> Result<Section, CosError> {
        let data = &self.data;
        let mut entries: BTreeMap<u32, XrefEntry> = BTreeMap::new();
        let mut lx = Lexer::new(data, off);
        if lx.eat_keyword(b"xref") {
            let mut misnumbered = false;
            loop {
                lx.skip_ws();
                if lx.eat_keyword(b"trailer") {
                    let t = lx.object()?;
                    let d = t.as_dict().cloned().ok_or(CosError::Syntax { offset: lx.pos, detail: "trailer is not a dictionary".into() })?;
                    return Ok(Section { trailer: d, is_stream: false, entries, missing: Numbers::default(), misnumbered });
                }
                let (Ok(Object::Int(start)), Ok(Object::Int(count))) = (lx.object(), lx.object()) else {
                    return Err(CosError::Syntax { offset: lx.pos, detail: "bad xref subsection header".into() });
                };
                if !valid_xref_range(start, count) || count > 10_000_000 {
                    return Err(CosError::Syntax { offset: lx.pos, detail: "invalid xref object range".into() });
                }
                // The entry of object 0, which heads the free ones, stands at number 1, as some scanners
                // write it. Object 1 may be a free one too: the first object after it tells.
                let mut heads_free = false;
                for i in 0..count {
                    lx.skip_ws();
                    let o = lx.token();
                    lx.skip_ws();
                    let g = lx.token();
                    lx.skip_ws();
                    let kind = lx.token();
                    let num = (start + i) as u32;
                    let offset = std::str::from_utf8(o).ok().and_then(|s| s.parse::<u64>().ok());
                    let generation = std::str::from_utf8(g).ok().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0).min(u16::MAX as u32) as u16;
                    let entry = match (kind, offset) {
                        (b"n", Some(offset)) => XrefEntry::InFile { offset, generation },
                        (b"f", _) => XrefEntry::Free { next_generation: generation },
                        _ => return Err(CosError::Syntax { offset: lx.pos, detail: "bad xref entry".into() }),
                    };
                    // Offset 0 "in use" entries are a known producer bug: ignore them.
                    if matches!(entry, XrefEntry::InFile { offset: 0, .. }) {
                        continue;
                    }
                    if i == 0 {
                        heads_free = num == 1 && offset == Some(0) && entry == (XrefEntry::Free { next_generation: u16::MAX });
                    } else if let (true, XrefEntry::InFile { offset, .. }) = (heads_free, entry) {
                        let at = usize::try_from(offset).unwrap_or(usize::MAX);
                        let is = |num| [at, at.saturating_add(self.header_offset)].into_iter().any(|at| header(data, at, num).is_some());
                        misnumbered |= !is(num) && is(num - 1);
                        heads_free = false;
                    }
                    entries.entry(num).or_insert(entry);
                }
            }
        }
        // Cross-reference stream.
        let (_, obj) = parse_indirect(data, off, &|_| None)?;
        let Object::Stream(s) = obj else { return Err(CosError::Syntax { offset: off, detail: "expected xref table or stream".into() }) };
        if s.dict.name(b"Type") != Some(b"XRef") {
            return Err(CosError::Syntax { offset: off, detail: "stream at startxref is not /Type /XRef".into() });
        }
        let w: Vec<usize> = s
            .dict
            .get(b"W")
            .and_then(Object::as_array)
            .map(|a| a.iter().map(|x| x.as_int().unwrap_or(0).clamp(0, 8) as usize).collect())
            .unwrap_or_default();
        if w.len() < 3 {
            return Err(CosError::Syntax { offset: off, detail: "xref stream /W invalid".into() });
        }
        let size = s.dict.int(b"Size").unwrap_or(0).max(0);
        let index: Vec<i64> = match s.dict.get(b"Index").and_then(Object::as_array) {
            Some(a) => a.iter().filter_map(Object::as_int).collect(),
            None => vec![0, size],
        };
        let row = w[0] + w[1] + w[2];
        if row == 0 {
            return Err(CosError::Syntax { offset: off, detail: "xref stream row width 0".into() });
        }
        // One row per object, and a document has at most 8,388,607 indirect objects (the classic
        // implementation limit): decoding more than that (about 200 MB at the widest rows) is a
        // decompression bomb, not cross-reference data. The section is then reconstructed.
        let raw = s.decoded_within(MAX_XREF_OBJECTS.saturating_mul(row).min(self.stream_limit))?;
        let field = |r: &[u8], from: usize, len: usize, default: u64| -> u64 {
            if len == 0 {
                return default;
            }
            r[from..from + len].iter().fold(0u64, |acc, b| acc << 8 | *b as u64)
        };
        let mut rows = raw.chunks_exact(row);
        let mut missing = Numbers::default();
        for pair in index.chunks(2) {
            let [start, count] = pair else { break };
            if !valid_xref_range(*start, *count) {
                return Err(CosError::Syntax { offset: off, detail: "invalid xref object range".into() });
            }
            for i in 0..*count {
                // Not a row that is empty: nothing says what the file has under the numbers left.
                let Some(r) = rows.next() else {
                    missing.add(*start + i..*start + *count);
                    break;
                };
                let t = field(r, 0, w[0], 1);
                let a = field(r, w[0], w[1], 0);
                let b = field(r, w[0] + w[1], w[2], 0);
                let num = (*start + i) as u32;
                let entry = match t {
                    0 => XrefEntry::Free { next_generation: b.min(u16::MAX as u64) as u16 },
                    1 => XrefEntry::InFile { offset: a, generation: b.min(u16::MAX as u64) as u16 },
                    2 => XrefEntry::InStream { stream: a.min(u32::MAX as u64) as u32, index: b.min(u32::MAX as u64) as u32 },
                    _ => continue, // reserved types are treated as null references (§7.5.8.3)
                };
                if matches!(entry, XrefEntry::InFile { offset: 0, .. }) {
                    continue;
                }
                entries.entry(num).or_insert(entry);
            }
        }
        Ok(Section { trailer: s.dict.clone(), is_stream: true, entries, missing, misnumbered: false })
    }

    /// Rebuild the cross-reference index by scanning for `N G obj` headers (§7.5.4 recovery). The
    /// protection the file's trailer names is taken again before what is inside object streams, which
    /// it encrypts, is listed.
    fn reconstruct(&mut self, authentication: Authentication<'_>, log: &mut Vec<String>) -> Result<(), CosError> {
        let data = self.data.clone();
        let mut entries: BTreeMap<u32, XrefEntry> = BTreeMap::new();
        let mut i = 0;
        let mut headers = Vec::new();
        let mut trailers: Vec<FoundTrailer> = Vec::new();
        let mut encryption = false;
        while i < data.len() {
            // Object headers start at a line start (or after whitespace).
            let at_start = i == 0 || is_whitespace(data[i - 1]) || data[i - 1] == b'>';
            if at_start && data[i].is_ascii_digit() {
                let mut lx = Lexer::new(&data, i);
                let n = lx.token();
                lx.skip_ws();
                let g = lx.token();
                if !n.is_empty() && !g.is_empty() && n.iter().all(u8::is_ascii_digit) && g.iter().all(u8::is_ascii_digit) && lx.eat_keyword(b"obj") {
                    let num = std::str::from_utf8(n).ok().and_then(|s| s.parse::<u32>().ok());
                    let generation = std::str::from_utf8(g).ok().and_then(|s| s.parse::<u16>().ok()).unwrap_or(0);
                    if let Some(num) = num {
                        entries.insert(num, XrefEntry::InFile { offset: i as u64, generation });
                        headers.push(num);
                    }
                    let body = lx.pos;
                    match lx.object() {
                        Ok(Object::Dict(dict)) if dict.name(b"Type") == Some(b"XRef") => trailers.push(FoundTrailer { at: i, dict, is_stream: true }),
                        Ok(Object::Dict(dict)) => encryption |= is_encryption(&dict),
                        _ => {}
                    }
                    i = body;
                    continue;
                }
            }
            i += 1;
        }
        if entries.is_empty() {
            return Err(CosError::Syntax { offset: 0, detail: "no objects found".into() });
        }
        let standalone = Arc::new(entries.clone());
        self.entries = standalone.clone();
        self.unlisted = None;
        (self.security, self.encrypt_num) = (None, None);
        self.cache.lock().map_err(|_| CosError::Poisoned)?.clear();
        self.objstms.lock().map_err(|_| CosError::Poisoned)?.clear();
        let mut from = 0;
        while let Some(at) = find(&data, b"trailer", from, data.len()) {
            from = at + 7;
            if let Ok(Object::Dict(dict)) = Lexer::new(&data, from).object() {
                trailers.push(FoundTrailer { at, dict, is_stream: false });
            }
        }
        trailers.sort_by_key(|trailer| trailer.at);
        // The newest trailer says how the file is protected. The key takes the file identifier beside it.
        let newest = trailers.iter().rfind(|trailer| trailer.dict.reference(b"Root").is_some());
        self.trailer = newest.map(|trailer| trailer.dict.clone()).unwrap_or_default();
        self.authenticate(authentication, log)?;
        let protection: Vec<(&[u8], Object)> = [&b"Encrypt"[..], b"ID"]
            .into_iter()
            .filter(|_| self.security.is_some())
            .filter_map(|key| self.trailer.get(key).map(|value| (key, value.clone())))
            .collect();
        // Objects inside object streams, which are as new as their stream: of several definitions the
        // last one in the file is the object. A stream that cannot be listed may hold any object the
        // file refers to and has no header for.
        let place = |num: u32| match standalone.get(&num) {
            Some(XrefEntry::InFile { offset, .. }) => *offset,
            _ => 0,
        };
        let mut unlisted: Option<(u32, String)> = None;
        let mut unlist = |num: u32, why: String| {
            if unlisted.as_ref().is_none_or(|(known, _)| place(*known) <= place(num)) {
                unlisted = Some((num, why));
            }
        };
        for num in &headers {
            let num = *num;
            let members = match self.try_get(num) {
                Ok(o) if o.as_dict().is_some_and(|d| d.name(b"Type") == Some(b"ObjStm")) => self.objstm(num),
                Err(e) if self.heads_object_stream(num) => Err(e),
                _ => continue,
            };
            match members {
                Ok(stm) => {
                    for (idx, (inner, _)) in stm.index.iter().enumerate() {
                        let known =
                            entries.get(inner).map(|e| if let XrefEntry::InStream { stream, .. } = e { place(*stream) } else { place(*inner) });
                        if known.is_none_or(|known| known < place(num)) {
                            entries.insert(*inner, XrefEntry::InStream { stream: num, index: idx as u32 });
                        }
                    }
                    if stm.index_cut {
                        unlist(num, "its index ends before its objects do".to_string());
                    }
                }
                Err(e) => unlist(num, e.to_string()),
            }
        }
        self.entries = Arc::new(entries);
        let any = Numbers { any: true, ranges: Vec::new() };
        self.unlisted = unlisted.map(|(num, why)| {
            let since = revision_start(self, &trailers, &standalone, headers.len(), place(num));
            let why = format!("{why}. Open a complete copy of the file to save changes");
            Box::new(Unlisted { why: CosError::UnreadableObject { num, why }, numbers: any, doubtful: HashSet::new(), since })
        });
        self.cache.lock().map_err(|_| CosError::Poisoned)?.clear();
        // Trailer: the last one with a usable /Root, else the catalog itself.
        let mut usable = None;
        let mut unread = None;
        for found in &trailers {
            let Some(root) = found.dict.reference(b"Root") else { continue };
            match self.read(root) {
                Ok(o) if matches!(*o, Object::Dict(_)) => usable = Some(found),
                Ok(_) => {}
                Err(e) => unread = Some(e),
            }
        }
        let mut trailer = match usable {
            Some(found) => without_index_keys(found.dict.clone(), found.is_stream),
            None => {
                let catalog = self
                    .entries
                    .keys()
                    .copied()
                    .find(|n| matches!(self.try_get(*n).as_deref(), Ok(Object::Dict(d)) if d.name(b"Type") == Some(b"Catalog")));
                let Some(c) = catalog else {
                    return Err(unread.unwrap_or_else(|| CosError::Syntax { offset: 0, detail: "no document catalog found".into() }));
                };
                let mut t = Dict::new();
                t.set(b"Root".to_vec(), Object::Ref(ObjRef::new(c, self.generation(c))));
                t
            }
        };
        if self.security.is_some() {
            protection.into_iter().for_each(|(key, value)| trailer.set(key.to_vec(), value));
        } else {
            trailer.remove(b"Encrypt");
            // A trailer that names no protection where the file holds some: what is read may be what
            // it encrypts, and written anew that would have no protection.
            if encryption || trailers.iter().any(|found| found.dict.contains(b"Encrypt")) {
                log.push("the file's protection cannot be read. Open an undamaged copy to make changes".into());
                self.unknown_protection = true;
            }
        }
        self.trailer = trailer;
        self.revisions = Arc::new(Vec::new());
        log.push(format!("rebuilt cross-reference index from {} object headers", self.entries.len()));
        Ok(())
    }
}

/// Where the revision of a rebuilt file with the object at `at` begins: after the last thing a save
/// ends with (`trailer`, `startxref`, `%%EOF`, a cross-reference stream) that comes before it.
/// When those markers are lost, only trust an index that lists the stream together with every
/// standalone object at its actual offset. Unique headers alone say nothing about compressed objects.
fn revision_start(doc: &Document, trailers: &[FoundTrailer], standalone: &BTreeMap<u32, XrefEntry>, headers: usize, at: u64) -> u64 {
    let data = doc.bytes();
    let place = usize::try_from(at).unwrap_or(usize::MAX).min(data.len());
    let ends = [&b"startxref"[..], b"%%EOF"];
    let before = ends.iter().filter_map(|end| rfind(data.get(..place).unwrap_or_default(), end, 0));
    match before.chain(trailers.iter().map(|trailer| trailer.at).filter(|end| *end < place)).max() {
        Some(end) => end as u64,
        None => {
            let [trailer] = trailers else { return at };
            if headers != standalone.len() || trailer.dict.contains(b"Prev") || trailer.dict.contains(b"XRefStm") {
                return at;
            }
            let index = if trailer.is_stream { Some(trailer.at) } else { rfind(&data[..trailer.at], b"xref", place) };
            let Some(section) = index.and_then(|offset| doc.read_section(offset).ok()) else { return at };
            if !section.missing.any
                && section.missing.ranges.is_empty()
                && standalone.iter().all(|(num, entry)| section.entries.get(num) == Some(entry))
            {
                0
            } else {
                at
            }
        }
    }
}

/// `trailer` without what it says of the index it came with.
fn without_index_keys(mut trailer: Dict, is_stream: bool) -> Dict {
    for k in [&b"Prev"[..], b"XRefStm"] {
        trailer.remove(k);
    }
    // Only an actual xref stream owns these structural fields. A classic
    // trailer may use the same names for opaque extensions; preserve them so
    // a full save can refuse instead of silently losing unknown semantics.
    if is_stream {
        for k in [&b"Type"[..], b"W", b"Index", b"Filter", b"DecodeParms", b"Length", b"DL"] {
            trailer.remove(k);
        }
    }
    trailer
}

/// `dict` is an encryption dictionary of the standard kind (ISO 32000-2 §7.6.4.2), whatever refers to it.
fn is_encryption(dict: &Dict) -> bool {
    dict.name(b"Filter").is_some()
        && [&b"O"[..], b"U"].iter().all(|key| matches!(dict.get(key), Some(Object::String(_))))
        && [&b"R"[..], b"P"].iter().all(|key| matches!(dict.get(key), Some(Object::Int(_))))
}

/// Whether `/name` is written anywhere in `data`, with any of its characters as `#xx` (ISO 32000-2 §7.3.5).
fn has_name(data: &[u8], name: &[u8]) -> bool {
    let hex = |b: u8| char::from(b).to_digit(16);
    let is_here = |mut rest: &[u8]| {
        name.iter().all(|want| {
            let (read, after) = match rest {
                [b'#', high, low, after @ ..] => (hex(*high).zip(hex(*low)).map(|(high, low)| high * 16 + low), after),
                [read, after @ ..] => (Some(u32::from(*read)), after),
                [] => return false,
            };
            rest = after;
            read == Some(u32::from(*want))
        })
    };
    data.iter().enumerate().filter(|(_, b)| **b == b'/').any(|(at, _)| data.get(at + 1..).is_some_and(is_here))
}

pub(crate) fn find(hay: &[u8], needle: &[u8], from: usize, to: usize) -> Option<usize> {
    let to = to.min(hay.len());
    if from >= to || needle.is_empty() || to - from < needle.len() {
        return None;
    }
    hay[from..to].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

fn rfind(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if hay.len() < needle.len() {
        return None;
    }
    (from..=hay.len() - needle.len()).rev().find(|&i| &hay[i..i + needle.len()] == needle)
}

/// A file identifier derived from entropy supplied by the caller.
fn generated_id(seed: &[u8; 32]) -> Vec<u8> {
    use std::hash::{Hash, Hasher};
    let mut out = Vec::new();
    for i in 0..2u8 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (seed, i, b"kition-pdf id").hash(&mut h);
        out.extend_from_slice(&h.finish().to_be_bytes());
    }
    out
}

/// Object numbers must fit the representation used by references and the xref map.
/// Validate the whole subsection before adding entries, so neither arithmetic overflow nor
/// truncation can turn a damaged range into entries for unrelated objects.
fn valid_xref_range(start: i64, count: i64) -> bool {
    u32::try_from(start).is_ok() && count >= 0 && start.checked_add(count).is_some_and(|end| end <= i64::from(u32::MAX) + 1)
}

/// The most indirect objects a document can have (the classic implementation limit, ISO
/// 32000-1 Annex C): it bounds how much data a cross-reference stream can hold.
const MAX_XREF_OBJECTS: usize = 8_388_607;

/// The highest number an object can have: the renderer, and other readers, hold one in a signed
/// 32-bit integer.
pub(crate) const HIGHEST_NUMBER: u32 = i32::MAX as u32;

/// The highest object number that leaves room above it for what an edit and its save add (new
/// objects, the document information, a cross-reference stream). Edits that need more than that
/// take numbers nothing uses below ([`Document::unused_number`]).
const HIGHEST_WITH_ROOM: u32 = HIGHEST_NUMBER - 0x1_0000;

/// The generation in the header of object `num` (`num G obj`) at `offset`, whatever follows it.
fn header(data: &[u8], offset: usize, num: u32) -> Option<u16> {
    let mut lx = Lexer::new(data, offset);
    lx.skip_ws();
    let stated = std::str::from_utf8(lx.token()).ok().and_then(|t| t.parse::<u32>().ok());
    lx.skip_ws();
    let generation = std::str::from_utf8(lx.token()).ok().filter(|t| t.bytes().all(|b| b.is_ascii_digit())).and_then(|t| t.parse::<u64>().ok());
    generation.filter(|_| stated == Some(num) && lx.eat_keyword(b"obj")).map(|g| g.min(u64::from(u16::MAX)) as u16)
}

#[path = "document/exact_source.rs"]
mod exact_source;

#[cfg(test)]
#[path = "document/exact_source_tests.rs"]
mod exact_source_tests;

#[cfg(test)]
#[path = "document/authenticated_source_tests.rs"]
mod authenticated_source_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a classic-xref file from object bodies (object i+1 = bodies[i]).
    pub(crate) fn build(bodies: &[&str], trailer: &str) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, b) in bodies.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{b}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", bodies.len() + 1).as_bytes());
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} {trailer} >>\nstartxref\n{xref}\n%%EOF\n", bodies.len() + 1).as_bytes());
        out
    }

    #[test]
    fn invalid_xref_object_ranges_are_reconstructed() {
        // Original in-memory PDF: an intact catalog followed by a damaged xref section.
        for stream in [false, true] {
            for (start, count) in [(i64::MAX, 2), (-1, 2), (4_294_967_296, 1), (4_294_967_295, 2)] {
                let mut bytes =
                    b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n".to_vec();
                let offset = bytes.len();
                if stream {
                    bytes.extend_from_slice(
                        format!("3 0 obj\n<< /Type /XRef /Root 1 0 R /Size 4 /W [1 1 1] /Index [{start} {count}] /Length 6 >>\nstream\n").as_bytes(),
                    );
                    bytes.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
                    bytes.extend_from_slice(b"\nendstream\nendobj\n");
                } else {
                    bytes.extend_from_slice(
                        format!("xref\n{start} {count}\n0000000000 65535 f \n0000000000 65535 f \ntrailer\n<< /Root 1 0 R /Size 3 >>\n").as_bytes(),
                    );
                }
                bytes.extend_from_slice(format!("startxref\n{offset}\n%%EOF\n").as_bytes());
                let doc = Document::open(Arc::new(bytes)).unwrap();
                assert!(
                    doc.repair_log().iter().any(|line| line.contains("xref") && line.contains("range")),
                    "stream={stream}, start={start}, count={count}: {:?}",
                    doc.repair_log()
                );
                assert_eq!(doc.get(ObjRef::new(1, 0)).as_dict().unwrap().name(b"Type"), Some(b"Catalog".as_slice()));
            }
        }
    }

    #[test]
    fn self_referential_length_does_not_overflow() {
        let bytes = build(
            &["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [] /Count 0 >>", "<< /Length 3 0 R >>\nstream\nabc\nendstream"],
            "/Root 1 0 R",
        );
        let doc = Document::open(Arc::new(bytes)).unwrap();
        // Either recovered via the endstream search or reported — but never a stack overflow.
        let o = doc.get(ObjRef::new(3, 0));
        if let Object::Stream(s) = o.as_ref() {
            assert_eq!(&s.raw[..], b"abc");
        }
    }

    #[test]
    fn mutually_referential_lengths_do_not_overflow() {
        let bytes = build(
            &[
                "<< /Type /Catalog /Pages 2 0 R >>",
                "<< /Type /Pages /Kids [] /Count 0 >>",
                "<< /Length 4 0 R >>\nstream\nabc\nendstream",
                "<< /Length 3 0 R >>\nstream\nxyz\nendstream",
            ],
            "/Root 1 0 R",
        );
        let doc = Document::open(Arc::new(bytes)).unwrap();
        let _ = doc.get(ObjRef::new(3, 0));
        let _ = doc.get(ObjRef::new(4, 0));
    }

    #[test]
    fn reads_classic_revision_and_edits_are_copy_on_write() {
        let bytes = build(&["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [] /Count 0 >>"], "/Root 1 0 R");
        let doc = Document::open(Arc::new(bytes)).unwrap();
        assert_eq!(doc.revisions().len(), 1);
        assert!(doc.repair_log().is_empty());
        let mut edited = doc.clone();
        edited.update_dict(ObjRef::new(1, 0), |d| d.set(b"Lang".to_vec(), Object::String(crate::PdfString::literal("en")))).unwrap();
        assert!(edited.is_modified() && !doc.is_modified(), "clone is an independent snapshot");
        assert!(doc.get(ObjRef::new(1, 0)).as_dict().unwrap().get(b"Lang").is_none());
    }

    #[test]
    fn object_numbers_merge_source_and_overlay_in_order() {
        let mut doc = Document::new_empty();
        doc.overlay.clear();
        doc.entries = Arc::new(BTreeMap::from([
            (0, XrefEntry::Free { next_generation: 65535 }),
            (2, XrefEntry::InFile { offset: 10, generation: 7 }),
            (4, XrefEntry::Free { next_generation: 9 }),
            (6, XrefEntry::InStream { stream: 80, index: 1 }),
            (8, XrefEntry::InFile { offset: 20, generation: 5 }),
            (10, XrefEntry::InFile { offset: 30, generation: 3 }),
            (u32::MAX, XrefEntry::InFile { offset: 40, generation: 1 }),
        ]));
        doc.set(ObjRef::new(1, 2), Object::Int(1)); // before the first live source slot
        doc.set(ObjRef::new(2, 8), Object::Int(2)); // override, without duplication
        doc.set(ObjRef::new(4, 9), Object::Int(4)); // reuse a source free slot
        doc.free(ObjRef::new(6, 0)); // remove a compressed source object
        doc.free(ObjRef::new(7, 2)); // free a number absent from the source
        doc.free(ObjRef::new(10, 3));
        doc.set(ObjRef::new(11, 4), Object::Int(11));
        assert_eq!(doc.object_numbers(), vec![1, 2, 4, 8, 11, u32::MAX]);
        assert_eq!(doc.generation(2), 8);
        assert_eq!(doc.generation(4), 9);
        assert_eq!(doc.generation(6), 1);
        assert_eq!(doc.generation(8), 5);
        assert_eq!(doc.generation(10), 4);
        doc.overlay.clear();
        assert_eq!(doc.object_numbers(), vec![2, 6, 8, 10, u32::MAX]);
        doc.entries = Arc::default();
        assert!(doc.object_numbers().is_empty());
        doc.set(ObjRef::new(5, 7), Object::Int(5));
        assert_eq!(doc.object_numbers(), vec![5]);
    }

    #[test]
    fn full_object_scans_preserve_edits_without_retaining_the_scan() {
        let mut bodies = vec!["<< /Type /Catalog /Pages 2 0 R >>".to_owned(), "<< /Type /Pages /Kids [] /Count 0 >>".to_owned()];
        bodies.extend((0..400).map(|i| format!("<< /Value {i} >>")));
        let refs: Vec<_> = bodies.iter().map(String::as_str).collect();
        let mut doc = Document::open(Arc::new(build(&refs, "/Root 1 0 R"))).unwrap();
        doc.set(ObjRef::new(3, 0), Object::Int(900));
        doc.free(ObjRef::new(4, 0));
        let added = doc.add(Object::Int(901));
        let cached = doc.cache.lock().unwrap().len();
        let held: Vec<_> = doc.scan_objects().collect();
        assert_eq!(held.len(), 402);
        assert_eq!(doc.cache.lock().unwrap().len(), cached, "scanning must not populate the editor cache");
        assert!(doc.objstms.lock().unwrap().is_empty());
        assert!(!held.iter().any(|(r, _)| r.num == 4));
        assert_eq!(held.iter().find(|(r, _)| r.num == 3).unwrap().1.as_int(), Some(900));
        assert_eq!(held.iter().find(|(r, _)| *r == added).unwrap().1.as_int(), Some(901));
        assert_eq!(held.iter().find(|(r, _)| r.num == 400).unwrap().1.as_dict().unwrap().int(b"Value"), Some(397));
        // Previously returned objects survive cache eviction and dropping the source.
        drop(doc);
        assert_eq!(held.iter().find(|(r, _)| r.num == 128).unwrap().1.as_dict().unwrap().int(b"Value"), Some(125));
    }

    #[test]
    fn temporary_reader_keeps_file_views_and_evicts_data_of_its_own() {
        // A stream read from the file is a view into the input: caching it costs no copy, so
        // even a large one stays cached (its /Length object too) instead of being re-parsed.
        let body = "x".repeat(ObjectReader::STREAM_BYTES + 1);
        let stream = format!("<< /Length 4 0 R >>\nstream\n{body}\nendstream");
        let length = body.len().to_string();
        let bytes = build(&["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [] /Count 0 >>", &stream, &length], "/Root 1 0 R");
        let doc = Document::open(Arc::new(bytes)).unwrap();
        let mut reader = doc.object_reader();
        let read = reader.get(ObjRef::new(3, 0));
        let Object::Stream(s) = &*read else { panic!("stream") };
        assert!(s.raw.shares(&reader.document.data), "no copy of the file's bytes");
        assert!(reader.document.cache.lock().unwrap().contains_key(&3), "a view costs nothing to keep");
        // Data of its own (decrypted streams, strings) counts: past the budget the cache is
        // cleared after the next read, including a failed one.
        let owned = Object::Stream(crate::Stream::from_raw(Dict::new(), vec![b'y'; ObjectReader::STREAM_BYTES + 1]));
        reader.document.cache.lock().unwrap().insert(3, Arc::new(owned));
        assert_eq!(*reader.get(ObjRef::new(99, 0)), Object::Null);
        assert!(reader.document.cache.lock().unwrap().is_empty(), "owned data over budget is evicted");
    }

    #[test]
    fn temporary_reader_and_full_save_do_not_fill_snapshot_caches() {
        let mut source = Document::new_empty();
        let objects: Vec<_> = (0..260)
            .map(|i| {
                let mut value = vec![b'x'; 48 * 1024];
                value[..4].copy_from_slice(&(i as u32).to_le_bytes());
                Object::Ref(source.add(Object::String(crate::PdfString::literal(value))))
            })
            .collect();
        source.update_dict(source.root().unwrap(), |d| d.set(b"Extension".to_vec(), Object::Array(objects))).unwrap();
        let bytes = Arc::new(crate::write_full(&source, &crate::SaveOptions::default()).unwrap());
        let doc = Document::open(bytes).unwrap();
        let root = doc.get(doc.root().unwrap());
        let references = root.as_dict().unwrap().get(b"Extension").unwrap().as_array().unwrap();
        let snapshot = doc.clone();
        let cached = doc.cache.lock().unwrap().len();
        let streams = doc.objstms.lock().unwrap().len();
        let mut reader = doc.object_reader();
        let mut held = None;
        for (i, reference) in references.iter().enumerate() {
            let Object::Ref(reference) = reference else { panic!("indirect object") };
            let object = reader.get(*reference);
            assert_eq!(&object.as_string().unwrap().bytes[..4], &(i as u32).to_le_bytes());
            if i == 0 {
                held = Some(object);
            }
            assert!(reader.document.cache.lock().unwrap().len() < ObjectReader::OBJECTS);
            let decoded = reader.document.objstms.lock().unwrap();
            assert!(decoded.len() < ObjectReader::OBJECTS);
            let bytes: usize = decoded.values().map(|s| s.data.capacity() + s.index.capacity() * std::mem::size_of::<(u32, usize)>()).sum();
            assert!(bytes <= ObjectReader::STREAM_BYTES || decoded.len() == 1, "only one oversized stream may remain");
        }
        drop(reader);
        assert_eq!(&held.unwrap().as_string().unwrap().bytes[..4], &0u32.to_le_bytes(), "owned results survive evictions");
        for object_streams in [false, true] {
            let saved = crate::write_full(&doc, &crate::SaveOptions { object_streams, ..Default::default() }).unwrap();
            assert!(Document::open(Arc::new(saved)).unwrap().repair_log().is_empty());
            assert_eq!(doc.cache.lock().unwrap().len(), cached, "full saves must not fill the editor cache");
            assert_eq!(doc.objstms.lock().unwrap().len(), streams);
            assert!(Arc::ptr_eq(&doc.cache, &snapshot.cache), "do not detach or clear caller snapshots");
        }
    }

    #[test]
    fn a_stream_limited_document_cannot_be_saved() {
        let bytes = Arc::new(crate::write_full(&Document::new_empty(), &crate::SaveOptions::default()).unwrap());
        let doc = Document::open_with_stream_limit(bytes.clone(), None, 1 << 20).unwrap();
        for saved in [crate::write_full(&doc, &crate::SaveOptions::default()), crate::write_incremental(&doc, &crate::SaveOptions::default())] {
            assert!(matches!(saved, Err(CosError::ReadOnlyLimit)), "{saved:?}");
        }
        let doc = Document::open(bytes).unwrap();
        assert!(crate::write_full(&doc, &crate::SaveOptions::default()).is_ok());
    }

    #[test]
    fn inspection_stream_limit_applies_before_loading_compressed_objects() {
        let mut doc = Document::new_empty();
        let large = doc.add(Object::String(crate::PdfString::literal(vec![b'x'; 4096])));
        doc.update_dict(doc.root().unwrap(), |catalog| catalog.set(b"Extension".to_vec(), Object::Ref(large))).unwrap();
        let bytes = Arc::new(crate::write_full(&doc, &crate::SaveOptions::default()).unwrap());
        assert!(Document::open(bytes.clone()).is_ok());
        assert!(Document::open_with_stream_limit(bytes, None, 512).is_err());
    }

    /// A /Prev chain that loops back on itself stops at the loop (and says so).
    #[test]
    fn looping_revision_chains_stop() {
        let mut bytes = build(&["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [] /Count 0 >>"], "/Root 1 0 R");
        // An update whose /Prev points at itself.
        let at = bytes.len();
        bytes.extend_from_slice(
            format!("xref\n0 1\n0000000000 65535 f \ntrailer << /Size 3 /Root 1 0 R /Prev {at} >>\nstartxref\n{at}\n%%EOF\n").as_bytes(),
        );
        let doc = Document::open(Arc::new(bytes)).unwrap();
        assert_eq!(doc.root(), Some(ObjRef::new(1, 0)));
        assert!(doc.repair_log().iter().any(|l| l.contains("loops")), "{:?}", doc.repair_log());
    }

    /// A hybrid-reference file: the classic table leaves object 3 out; the `/XRefStm` stream
    /// says it lives in object stream 4.
    #[test]
    fn hybrid_reference_files_read_the_xref_stream_too() {
        let mut out = b"%PDF-1.5\n".to_vec();
        let mut offs = [0usize; 6];
        let mut obj = |out: &mut Vec<u8>, n: usize, body: &[u8]| {
            offs[n] = out.len();
            out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        };
        obj(&mut out, 1, b"<< /Type /Catalog /Pages 2 0 R >>");
        obj(&mut out, 2, b"<< /Type /Pages /Kids [] /Count 0 /Extra 3 0 R >>");
        let inner = b"3 0 << /Hidden (yes) >>";
        let mut stm = format!("<< /Type /ObjStm /N 1 /First 4 /Length {} >>\nstream\n", inner.len()).into_bytes();
        stm.extend_from_slice(inner);
        stm.extend_from_slice(b"\nendstream");
        obj(&mut out, 4, &stm);
        let data = [2u8, 0, 4, 0];
        let mut xs = format!("<< /Type /XRef /Size 6 /W [1 2 1] /Index [3 1] /Length {} >>\nstream\n", data.len()).into_bytes();
        xs.extend_from_slice(&data);
        xs.extend_from_slice(b"\nendstream");
        obj(&mut out, 5, &xs);
        let table = out.len();
        out.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
        for (n, off) in offs.iter().enumerate().skip(1) {
            let line = if n == 3 { "0000000000 65535 f \n".to_string() } else { format!("{off:010} 00000 n \n") };
            out.extend_from_slice(line.as_bytes());
        }
        out.extend_from_slice(format!("trailer << /Size 6 /Root 1 0 R /XRefStm {} >>\nstartxref\n{table}\n%%EOF\n", offs[5]).as_bytes());
        let doc = Document::open(Arc::new(out)).unwrap();
        assert!(doc.repair_log().is_empty(), "{:?}", doc.repair_log());
        let hidden = doc.get(ObjRef::new(3, 0));
        assert_eq!(hidden.as_dict().and_then(|d| d.get(b"Hidden").and_then(|h| h.as_string().map(|s| s.to_text()))), Some("yes".into()));
    }

    #[test]
    fn revision_ends_split_incremental_updates() {
        let mut bytes = build(&["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [] /Count 0 >>"], "/Root 1 0 R");
        let first = bytes.len();
        let doc = Document::open(Arc::new(bytes.clone())).unwrap();
        assert_eq!(doc.revision_ends(), vec![first]);
        let mut edited = doc.clone();
        edited.update_dict(ObjRef::new(1, 0), |d| d.set(b"Lang".to_vec(), Object::String(crate::PdfString::literal("en")))).unwrap();
        bytes = crate::write_incremental(&edited, &crate::SaveOptions::default()).unwrap();
        let doc = Document::open(Arc::new(bytes.clone())).unwrap();
        let ends = doc.revision_ends();
        assert_eq!(ends.len(), 2, "{ends:?}");
        assert!(ends[0] >= first && ends[0] < bytes.len() && ends[1] == bytes.len(), "{ends:?} of {}", bytes.len());
        // The first revision opens on its own, without the update.
        let old = Document::open(Arc::new(bytes[..ends[0]].to_vec())).unwrap();
        assert!(old.get(ObjRef::new(1, 0)).as_dict().unwrap().get(b"Lang").is_none());
    }

    #[test]
    fn damaged_xref_is_reconstructed() {
        let mut bytes = build(&["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [] /Count 0 >>"], "/Root 1 0 R");
        let n = bytes.len();
        bytes[n - 12..n - 6].copy_from_slice(b"999999"); // point startxref into nowhere
        let doc = Document::open(Arc::new(bytes)).unwrap();
        assert!(doc.revisions().is_empty());
        assert!(!doc.repair_log().is_empty());
        assert_eq!(doc.root(), Some(ObjRef::new(1, 0)));
    }

    #[test]
    fn a_decompression_bomb_in_an_xref_stream_is_refused_and_the_file_reconstructed() {
        // 32 MiB of rows behind two FlateDecode filters (a few hundred bytes in the file) for
        // /W [1 1 1]: at 3 bytes a row that is more than 8,388,607 objects' worth, so it is not
        // decoded (in full: the limit applies while inflating) and the objects are found by
        // reconstruction instead.
        let bomb = kition_pdf_filters::encode_flate(&kition_pdf_filters::encode_flate(&vec![0u8; 32 << 20]));
        let mut bytes = b"%PDF-1.7\n".to_vec();
        let o1 = bytes.len();
        bytes.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let o2 = bytes.len();
        bytes.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n");
        let x = bytes.len();
        bytes.extend_from_slice(
            format!("3 0 obj\n<< /Type /XRef /Size 4 /W [1 1 1] /Root 1 0 R /Filter [/FlateDecode /FlateDecode] /Length {} >>\nstream\n", bomb.len())
                .as_bytes(),
        );
        bytes.extend_from_slice(&bomb);
        bytes.extend_from_slice(format!("\nendstream\nendobj\nstartxref\n{x}\n%%EOF\n").as_bytes());
        assert!(o1 < o2 && o2 < x);
        let doc = Document::open(Arc::new(bytes)).unwrap();
        assert_eq!(doc.root(), Some(ObjRef::new(1, 0)));
        assert!(doc.repair_log().iter().any(|l| l.contains("limit")), "{:?}", doc.repair_log());
    }

    #[test]
    fn a_stream_whose_length_is_itself_and_never_ends_loads_quickly() {
        // From the nightly fuzz job: `6 0 obj << /Length 6 0 R >> stream` with no `endstream`
        // after it. Every parse attempt failed, and each attempt resolved the length by loading
        // object 6 again, retrying the same ways down to the nesting limit: about 2^32 parses.
        // Objects being loaded are now a seen-set, lengths are memoised, and the second parse
        // only runs when the header is shifted.
        let mut bytes = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\n".to_vec();
        bytes.extend_from_slice(b"6 0 obj\n<< /Length 6 0 R >>\nstream\nno end marker follows\n");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            if let Ok(doc) = Document::open(Arc::new(bytes)) {
                let _ = doc.try_get(6);
            }
            let _ = tx.send(());
        });
        rx.recv_timeout(std::time::Duration::from_secs(20)).expect("loading must not retry exponentially");
    }
}
