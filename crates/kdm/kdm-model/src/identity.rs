//! The document id of a PDF's KDM state (KitModel M7). A PDF carries no Kition identity
//! (document-data A1): no id is written into the file, and the `/Info /KitionDocId` an older build
//! wrote is not read ([`kition_pdf_cos::OLD_DOC_ID_KEY`]; a save that writes the information
//! dictionary drops it). The KDM state's id is the KDM state's own: one made for a file has the id
//! the file's bytes name ([`from_content`]), so the same file opened twice, in the editor or
//! headless, makes the same document.

use kition_kit::kdm::DocId;
use kition_pdf_cos::Document;

/// The document id of a KDM state made for the file `doc` was read from ([`from_content`]).
pub fn of(doc: &Document) -> DocId {
    from_content(doc.bytes())
}

/// The document id the bytes of a file name: a UUID (version 8) made of the SHA-256 of its bytes.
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::Arc;

    use kition_pdf_cos::{SaveOptions, write_incremental};

    use super::*;

    /// A one-page PDF; `extra` goes into the catalog, `info` is the information dictionary.
    fn pdf(catalog_extra: &str, objects: &[&str], info: Option<&str>) -> Vec<u8> {
        let mut objs = vec![
            format!("<< /Type /Catalog /Pages 2 0 R {catalog_extra} >>"),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>".to_owned(),
        ];
        objs.extend(objects.iter().map(|o| (*o).to_owned()));
        let info_ref = info.map(|info| {
            objs.push(info.to_owned());
            objs.len()
        });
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
        let info = info_ref.map(|r| format!(" /Info {r} 0 R")).unwrap_or_default();
        out.extend(format!("trailer\n<< /Size {} /Root 1 0 R{info} >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
        out
    }

    fn open(bytes: Vec<u8>) -> Document {
        Document::open(Arc::new(bytes)).unwrap()
    }

    /// A save writes no document id, and drops the one an older build wrote; the id of a file's
    /// KDM state is the one its bytes name.
    #[test]
    fn a_save_writes_the_id_once_and_keeps_the_one_the_file_carries() {
        let old = open(pdf("", &[], Some("<< /Producer (x) /KitionDocId (0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b) >>")));
        assert_eq!(of(&old), from_content(old.bytes()), "the id an older build wrote is not read");
        assert_ne!(of(&old).to_string(), "0190a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b");
        let mut edited = old.clone();
        edited.add(kition_pdf_cos::Dict::new());
        let saved = write_incremental(&edited, &SaveOptions { mod_date: Some("D:20261219000000Z".into()), ..SaveOptions::default() }).unwrap();
        let tail = String::from_utf8_lossy(&saved[old.bytes().len()..]).into_owned();
        assert!(tail.contains("/ModDate") && !tail.contains("KitionDocId"), "the revision drops it: {tail}");
        let plain = open(pdf("", &[], None));
        let mut edited = plain.clone();
        edited.add(kition_pdf_cos::Dict::new());
        let saved = write_incremental(&edited, &SaveOptions { mod_date: Some("D:20261219000000Z".into()), ..SaveOptions::default() }).unwrap();
        assert!(!String::from_utf8_lossy(&saved).contains("KitionDocId"), "a save writes none");
    }

    #[test]
    fn a_fork_replaces_the_id_and_keeps_the_rest() {
        let doc = open(pdf("", &[], None));
        assert_eq!(of(&doc), of(&open(doc.bytes().to_vec())), "the same file is the same document");
        assert_ne!(of(&doc), of(&open(pdf("/Lang (en)", &[], None))), "other bytes, another document");
    }

    #[test]
    fn a_file_certified_to_allow_no_changes_carries_no_id() {
        let certified = open(pdf(
            "/Perms << /DocMDP 4 0 R >>",
            &["<< /Type /Sig /Reference [<< /Type /SigRef /TransformMethod /DocMDP /TransformParams << /Type /TransformParams /P 1 >> >>] >>"],
            None,
        ));
        assert_eq!(of(&certified), from_content(certified.bytes()));
        assert!(!String::from_utf8_lossy(certified.bytes()).contains("KitionDocId"));
    }
}
