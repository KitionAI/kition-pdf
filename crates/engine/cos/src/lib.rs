//! kition-pdf-cos — the PDF object layer (L1, standalone with `kition-pdf-filters`).
//!
//! Parses the COS object graph lazily and tolerantly, keeps edits in a copy-on-write overlay
//! (cheap snapshots for undo), and writes documents back either incrementally (original bytes
//! untouched) or as a full, garbage-collected rewrite. The PDF object graph *is* Kition PDF's
//! document model.
//!
//! Done: every cross-reference form (tables, streams, hybrid `/XRefStm`), object streams, repair
//! by scanning, encryption on load and save (R2–R6, crypt filters, `/EFF`), incremental writing,
//! and full saves that pack objects into compressed object streams with a cross-reference stream.
//! Not yet: streaming very large files within a memory budget (`ByteSource`,
//! `core.lazy-loading`), and linearized output (`core.linearization`). See the README.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod bytes;
mod document;
mod drawn;
mod object;
pub mod page_labels;
mod parser;
mod reading;
mod security;
mod writer;

pub use bytes::Bytes;
pub use document::{Document, Revision, SourceIdentity, XrefEntry};
pub use drawn::check_drawn_objects;
pub use kition_pdf_crypt::{Algorithm, Auth, Method as CryptMethod, NewEncryption, Permissions, SecurityHandler, pdfdoc_byte, pdfdoc_char};
pub use object::{Dict, MAX_DECODED, Name, ObjRef, Object, PdfString, Stream};
pub use parser::{Lexer, parse_indirect};
pub use writer::{
    OLD_DOC_ID_KEY, PRIVATE_COMMENT_KEYS, SaveOptions, check_rewrite_keeps_objects, check_write_capability, generated_file_id, pdf_date, serialize,
    write_full, write_incremental,
};

#[derive(Debug, thiserror::Error, Clone, PartialEq)]
pub enum CosError {
    #[error("not a PDF file (no %PDF- header)")]
    NotPdf,
    #[error("syntax error at byte {offset}: {detail}")]
    Syntax { offset: usize, detail: String },
    #[error("object {0} is missing")]
    MissingObject(u32),
    /// The file holds the object, and what it holds could not be read: writing the whole file
    /// again, copying it or replacing it would leave it out.
    #[error("object {num} is in the file but could not be read ({why}); what it holds would be lost")]
    UnreadableObject { num: u32, why: String },
    #[error("object {0} is not a dictionary")]
    NotADictionary(ObjRef),
    #[error("it numbers an object {0}, which leaves no numbers for new objects")]
    NoNumbersLeft(u32),
    #[error("stream data could not be decoded: {0}")]
    Filter(String),
    #[error("the document is protected by a password")]
    NeedsPassword,
    #[error("the password is incorrect")]
    WrongPassword,
    #[error("unsupported security: {0}")]
    Security(String),
    #[error("internal lock poisoned")]
    Poisoned,
    #[error("this document was opened read-only with a decode limit and cannot be saved")]
    ReadOnlyLimit,
    /// The trailer names the editable document the pages were made from (`/AdditionalStreams`, a
    /// "hybrid" PDF): written anew, the file would carry a source its pages no longer match.
    #[error(
        "this PDF also holds the editable document it was made from, which cannot be kept when the whole file is written again; keep the original file and use incremental save only when the operation permits, or export the PDF again without that document"
    )]
    UnsupportedHybridRewrite,
    #[error(
        "full rewrite cannot safely preserve an unsupported trailer extension; keep the original file and use incremental save only when the operation permits, or an editor that supports the extension"
    )]
    UnsupportedTrailerRewrite,
}
