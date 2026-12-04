//! The document id a PDF carries (KitModel M7): a private key of its information dictionary,
//! `/Info /KitionDocId` ([`kition_pdf_cos::DOC_ID_KEY`]), a PDF text string. A copy of the file
//! is the same document; a file another program wrote carries none until Kition first saves it.
//!
//! The information dictionary is document metadata, which every DocMDP level allows (a
//! signature validator counts it as such), and other programs keep it when they save. The
//! catalog's `/PieceInfo` would count as the document's structure, and the trailer's `/ID`
//! changes when other programs save, so neither holds it. A file certified with DocMDP level 1
//! (no changes) never gets one.
//!
//! The id is written only by a save that writes a revision anyway: opening a file, or saving one
//! nothing changed, leaves its bytes alone.

use std::sync::Arc;

use kition_kit::kdm::DocId;
use kition_pdf_cos::{CosError, DOC_ID_KEY, Dict, Document, Object, PdfString, SaveOptions, write_incremental};

/// The document id the file carries, when it carries a valid one.
pub fn embedded(doc: &Document) -> Option<DocId> {
    DocId::parse(&kition_pdf_cos::info_doc_id(doc)?).ok()
}

/// The document id of the file `doc` was read from: the one it carries, else the one its bytes
/// name ([`from_content`]). The same file opened twice, in the editor or headless, is the same
/// document until a save writes the id into it.
pub fn of(doc: &Document) -> DocId {
    embedded(doc).unwrap_or_else(|| from_content(doc.bytes()))
}

/// The document id a file that carries none has: a UUID (version 8) made of the SHA-256 of its
/// bytes.
pub fn from_content(bytes: &[u8]) -> DocId {
    let hash = kition_kit::session::sha256_hex(bytes);
    let mut hex: Vec<char> = hash.chars().take(32).collect();
    hex.resize(32, '0');
    // Version 8 (a UUID of one's own making), variant 10 (RFC 9562).
    hex[12] = '8';
    let variant = hex[16].to_digit(16).unwrap_or(0) & 0x3 | 0x8;
    hex[16] = char::from_digit(variant, 16).unwrap_or('8');
    let hex: String = hex.into_iter().collect();
    let text = format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32]);
    DocId::parse(&text).unwrap_or_default()
}

/// Whether a save may write a document id into the file: not into one certified with DocMDP
/// level 1, which allows no change at all.
pub fn may_carry(doc: &Document) -> bool {
    certification_level(doc) != Some(1)
}

/// What a save writes as the document's id (`SaveOptions::doc_id`): `id`, unless the file may not
/// carry one; the writer keeps one the file already carries.
pub fn to_write(doc: &Document, id: DocId) -> Option<String> {
    may_carry(doc).then(|| id.to_string())
}

/// The document id the PDF `file` carries, read without a password: `None` when it carries none
/// or is protected by a password (its information dictionary is encrypted then). An error says
/// `file` is no PDF this kit reads.
pub fn embedded_in(file: &[u8]) -> Result<Option<DocId>, CosError> {
    match Document::open(Arc::new(file.to_vec())) {
        Ok(doc) => Ok(embedded(&doc)),
        Err(CosError::NeedsPassword | CosError::WrongPassword) => Ok(None),
        Err(error) => Err(error),
    }
}

/// `file` carrying `id` as its document id in place of the one it carries, everything else as it
/// was: one incremental update that changes only the information dictionary (a fork).
pub fn with_doc_id(file: &[u8], id: DocId) -> Result<Vec<u8>, CosError> {
    let mut doc = Document::open(Arc::new(file.to_vec()))?;
    let value = Object::String(PdfString::literal(id.to_string().into_bytes()));
    match doc.trailer().get(b"Info").cloned() {
        Some(Object::Ref(r)) => doc.update_dict(r, |info| info.set(DOC_ID_KEY.to_vec(), value))?,
        direct => {
            let mut info = direct.as_ref().and_then(Object::as_dict).cloned().unwrap_or_else(Dict::new);
            info.set(DOC_ID_KEY.to_vec(), value);
            let r = doc.add(info);
            doc.trailer_mut().set(b"Info".to_vec(), Object::Ref(r));
        }
    }
    write_incremental(&doc, &SaveOptions::default())
}

/// The DocMDP permissions (1–3) of the certification signature the catalog's `/Perms /DocMDP`
/// names (ISO 32000-2 §12.8.2.2; `/P` defaults to 2), if the document is certified.
pub fn certification_level(doc: &Document) -> Option<u8> {
    let root = doc.root()?;
    let catalog = doc.get(root);
    let perms = doc.resolve(catalog.as_dict()?.get(b"Perms")?);
    let signature = doc.resolve(perms.as_dict()?.get(b"DocMDP")?);
    let references = doc.resolve(signature.as_dict()?.get(b"Reference")?);
    let level = references.as_array()?.iter().find_map(|reference| {
        let reference = doc.resolve(reference);
        let reference = reference.as_dict()?;
        if reference.name(b"TransformMethod") != Some(b"DocMDP") {
            return None;
        }
        let params = reference.get(b"TransformParams").map(|p| doc.resolve(p));
        Some(params.as_deref().and_then(Object::as_dict).and_then(|p| p.int(b"P")).unwrap_or(2))
    });
    Some(level.unwrap_or(2).clamp(1, 3) as u8)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::Arc;

    use kition_pdf_cos::{SaveOptions, write_incremental};

    use super::*;

    /// A one-page PDF; `extra` goes into the catalog.
    fn pdf(catalog_extra: &str, objects: &[&str]) -> Vec<u8> {
        let mut objs = vec![
            format!("<< /Type /Catalog /Pages 2 0 R {catalog_extra} >>"),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>".to_owned(),
        ];
        objs.extend(objects.iter().map(|o| (*o).to_owned()));
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
        for o in offsets {
            out.extend(format!("{o:010} 00000 n \n").bytes());
        }
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
        out
    }

    fn open(bytes: Vec<u8>) -> Document {
        Document::open(Arc::new(bytes)).unwrap()
    }

    /// Saves `doc` with one edit (a new object), as a save that writes a revision does.
    fn saved(doc: &Document, id: Option<String>) -> Document {
        let mut edited = doc.clone();
        edited.add(kition_pdf_cos::Dict::new());
        open(write_incremental(&edited, &SaveOptions { doc_id: id, ..SaveOptions::default() }).unwrap())
    }

    #[test]
    fn a_save_writes_the_id_once_and_keeps_the_one_the_file_carries() {
        let doc = open(pdf("", &[]));
        assert_eq!(embedded(&doc), None, "a file another program wrote carries none");
        let first = DocId::new();
        let once = saved(&doc, to_write(&doc, first));
        assert_eq!(embedded(&once), Some(first));
        assert!(once.bytes().starts_with(doc.bytes()), "written as an incremental update");
        let again = saved(&once, to_write(&once, DocId::new()));
        assert_eq!(embedded(&again), Some(first), "the id the file carries is kept");
    }

    #[test]
    fn a_fork_replaces_the_id_and_keeps_the_rest() {
        let doc = open(pdf("", &[]));
        let first = DocId::new();
        let once = saved(&doc, to_write(&doc, first));
        assert_eq!(embedded_in(once.bytes()).unwrap(), Some(first));
        let second = DocId::new();
        let fork = with_doc_id(once.bytes(), second).unwrap();
        assert!(fork.starts_with(once.bytes()), "the source's bytes are kept");
        assert_eq!(embedded_in(&fork).unwrap(), Some(second));
        assert_eq!(embedded_in(doc.bytes()).unwrap(), None);
        assert!(embedded_in(b"not a pdf").is_err());
    }

    #[test]
    fn a_file_certified_to_allow_no_changes_carries_no_id() {
        let certified = |p: &str| {
            open(pdf(
                "/Perms << /DocMDP 4 0 R >>",
                &[&format!(
                    "<< /Type /Sig /Reference [<< /Type /SigRef /TransformMethod /DocMDP /TransformParams << /Type /TransformParams {p} >> >>] >>"
                )],
            ))
        };
        let none = certified("/P 1");
        assert_eq!(certification_level(&none), Some(1));
        assert!(!may_carry(&none));
        assert_eq!(to_write(&none, DocId::new()), None);
        for (p, level) in [("/P 2", 2), ("/P 3", 3), ("", 2)] {
            let doc = certified(p);
            assert_eq!(certification_level(&doc), Some(level), "{p}");
            assert!(may_carry(&doc), "{p}");
        }
        assert_eq!(certification_level(&open(pdf("", &[]))), None);
    }
}
