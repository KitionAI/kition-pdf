//! A new document from a PDF used as a template (`KitTemplates 1.0`, engine rule E23): the part
//! of instantiating that only the format's code can do. A PDF has no template format, so the new
//! document is a PDF too; what changes is what belongs to the template's own life:
//!
//! - nothing of its past (TI4): the file is written anew in full, so no earlier revision (an
//!   incremental update keeps the bytes of every earlier one) goes with it; the creation and
//!   modification times (`/Info /CreationDate`, `/ModDate`, and in the XMP metadata
//!   `xmp:CreateDate`, `xmp:ModifyDate`, `xmp:MetadataDate`) are the time of instantiation; the
//!   XMP edit history (`xmpMM:History`) is left out and its document and instance ids are new; the
//!   file identifier (`/ID`) is new;
//! - its comments (TI5) are left out unless kept: every annotation the kit lists as a comment
//!   (every markup annotation: notes, text markup, drawings, stamps, attachments, redaction
//!   marks; not links, form widgets or multimedia, `kition_pdf_annot::is_comment_subtype`), with
//!   the pop-ups that show them;
//! - the author and title given are written into `/Info /Author`, `/Title` (and into the XMP
//!   metadata's `dc:creator`, `dc:title` where it has them).
//!
//! A pure function of its arguments: no clock (the time is given), no file, no host.

use std::collections::HashSet;
use std::sync::Arc;

use kition_pdf_cos::{Dict, Document, ObjRef, Object, PdfString, SaveOptions, Stream};

/// Why no document was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstanceError {
    /// The template's bytes do not read as a PDF this engine opens (damaged beyond repair, or
    /// protected by a password).
    Unreadable(String),
    /// The PDF reads but cannot be written anew (a trailer or checksum a full rewrite would make
    /// wrong), or the time given is not an ISO 8601 UTC time.
    Unwritable(String),
}

impl std::fmt::Display for InstanceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreadable(detail) | Self::Unwritable(detail) => f.write_str(detail),
        }
    }
}

/// What to make of the template.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstanceOptions<'a> {
    /// The time of instantiation, ISO 8601 in UTC to the second (`2026-12-19T09:30:00Z`).
    pub now: &'a str,
    /// The author's name to write, when given.
    pub author: Option<&'a str>,
    /// The title to write, when given.
    pub title: Option<&'a str>,
    /// Keep the template's comments (`comments: "keep"`); left out otherwise.
    pub keep_comments: bool,
}

/// The new document, and which of the properties given it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    pub bytes: Vec<u8>,
    pub author: bool,
    pub title: bool,
}

/// The PDF `bytes` as a new document made from them ([module docs](self)).
pub fn instantiate(bytes: &[u8], options: &InstanceOptions<'_>) -> Result<Instance, InstanceError> {
    let date = pdf_date(options.now)
        .ok_or_else(|| InstanceError::Unwritable(format!("{:?} is not an ISO 8601 UTC time such as 2026-12-19T09:30:00Z", options.now)))?;
    let mut doc = Document::open(Arc::new(bytes.to_vec())).map_err(|error| InstanceError::Unreadable(format!("the PDF cannot be read: {error}")))?;
    if !options.keep_comments {
        drop_comments(&mut doc).map_err(|error| InstanceError::Unreadable(format!("the PDF's pages cannot be read: {error}")))?;
    }
    let mut info: Vec<(&[u8], String)> = vec![(b"CreationDate", date.clone()), (b"ModDate", date.clone())];
    let author = options.author.map(str::trim).filter(|author| !author.is_empty());
    let title = options.title.map(str::trim).filter(|title| !title.is_empty());
    if let Some(author) = author {
        info.push((b"Author", author.to_owned()));
    }
    if let Some(title) = title {
        info.push((b"Title", title.to_owned()));
    }
    set_info(&mut doc, &info).map_err(|error| InstanceError::Unwritable(format!("the document information cannot be written: {error}")))?;
    rewrite_xmp(&mut doc, options.now, author, title, bytes);
    // A new file identifier: the writer makes one from the new content.
    doc.trailer_mut().remove(b"ID");
    let out = kition_pdf_cos::write_full(&doc, &SaveOptions { mod_date: Some(date), ..SaveOptions::default() })
        .map_err(|error| InstanceError::Unwritable(format!("the PDF cannot be written anew: {error}")))?;
    Ok(Instance { bytes: out, author: author.is_some(), title: title.is_some() })
}

/// How many comments the PDF `bytes` hold, as the kit lists them (`comment.list`).
pub fn comment_count(bytes: &[u8]) -> Result<usize, String> {
    let doc = Document::open(Arc::new(bytes.to_vec())).map_err(|error| error.to_string())?;
    Ok(kition_pdf_annot::summaries(&doc).len())
}

/// How many revisions the PDF `bytes` keep beyond their first (each incremental update keeps the
/// one before it).
pub fn past_revisions(bytes: &[u8]) -> Result<usize, String> {
    let doc = Document::open(Arc::new(bytes.to_vec())).map_err(|error| error.to_string())?;
    Ok(doc.revisions().len().saturating_sub(1))
}

/// `2026-12-19T09:30:00Z` as the PDF date `D:20261219093000Z`; `None` for anything else.
fn pdf_date(iso: &str) -> Option<String> {
    let b = iso.as_bytes();
    let shape = b.len() == 20 && b[4] == b'-' && b[7] == b'-' && b[10] == b'T' && b[13] == b':' && b[16] == b':' && b[19] == b'Z';
    let digits = [0..4, 5..7, 8..10, 11..13, 14..16, 17..19];
    if !shape || !digits.iter().all(|r| b[r.clone()].iter().all(u8::is_ascii_digit)) {
        return None;
    }
    Some(format!("D:{}Z", digits.iter().map(|r| &iso[r.clone()]).collect::<String>()))
}

/// Leaves out every comment and the pop-ups that show them, page by page; the objects are freed,
/// so nothing else that pointed at them (a structure element, a reply) keeps their content.
fn drop_comments(doc: &mut Document) -> Result<(), String> {
    let pages = kition_pdf_annot::page_refs(doc).map_err(|error| error.to_string())?;
    let mut dropped: HashSet<ObjRef> = HashSet::new();
    let mut kept_by_page: Vec<(ObjRef, Vec<Object>, bool)> = Vec::new();
    for page in pages {
        let list = doc
            .get(page)
            .as_dict()
            .and_then(|d| d.get(b"Annots").cloned())
            .map(|a| doc.resolve(&a).as_array().cloned().unwrap_or_default())
            .unwrap_or_default();
        let mut kept = Vec::with_capacity(list.len());
        let mut changed = false;
        for entry in list {
            let annot = doc.dict(&entry);
            let comment = annot
                .as_ref()
                .and_then(|d| d.name(b"Subtype"))
                .is_some_and(|subtype| kition_pdf_annot::is_comment_subtype(&String::from_utf8_lossy(subtype)));
            if comment {
                changed = true;
                if let Some(r) = entry.as_ref() {
                    dropped.insert(r);
                }
                if let Some(popup) = annot.as_ref().and_then(|d| d.reference(b"Popup")) {
                    dropped.insert(popup);
                }
            } else {
                kept.push(entry);
            }
        }
        kept_by_page.push((page, kept, changed));
    }
    // A pop-up of a dropped comment that the page lists by itself goes too.
    for (_, kept, changed) in &mut kept_by_page {
        let before = kept.len();
        kept.retain(|entry| {
            let popup_of_dropped = doc
                .dict(entry)
                .is_some_and(|d| d.name(b"Subtype") == Some(&b"Popup"[..]) && d.reference(b"Parent").is_some_and(|parent| dropped.contains(&parent)));
            let is_dropped = entry.as_ref().is_some_and(|r| dropped.contains(&r));
            !(popup_of_dropped || is_dropped)
        });
        *changed |= kept.len() != before;
    }
    for (page, kept, changed) in kept_by_page {
        if !changed {
            continue;
        }
        let shared = doc.get(page).as_dict().and_then(|d| d.reference(b"Annots")).filter(|r| doc.get(*r).as_array().is_some());
        match shared {
            Some(r) if !kept.is_empty() => doc.set(r, Object::Array(kept)),
            _ => doc
                .update_dict(page, |d| {
                    if kept.is_empty() {
                        d.remove(b"Annots");
                    } else {
                        d.set(b"Annots".to_vec(), Object::Array(kept));
                    }
                })
                .map_err(|error| error.to_string())?,
        }
    }
    for r in dropped {
        doc.free(r);
    }
    Ok(())
}

/// Writes `entries` into the document information dictionary, making one when there is none.
fn set_info(doc: &mut Document, entries: &[(&[u8], String)]) -> Result<(), kition_pdf_cos::CosError> {
    let write = |d: &mut Dict| {
        for (key, value) in entries {
            d.set(key.to_vec(), PdfString::text(value));
        }
    };
    match doc.trailer().get(b"Info").cloned() {
        Some(Object::Ref(r)) if doc.get(r).as_dict().is_some() => doc.update_dict(r, write),
        other => {
            let mut d = match other {
                Some(Object::Dict(d)) => d,
                _ => Dict::new(),
            };
            write(&mut d);
            let r = doc.add(d);
            doc.trailer_mut().set(b"Info".to_vec(), Object::Ref(r));
            Ok(())
        }
    }
}

/// Rewrites the XMP metadata stream, when the document has one: the dates are `now`, the title
/// and author those given, the edit history left out and the document and instance ids new (made
/// from the template's bytes and the time, so the same call gives the same file). Metadata that
/// does not read as text is left as it is.
fn rewrite_xmp(doc: &mut Document, now: &str, author: Option<&str>, title: Option<&str>, template: &[u8]) {
    let Some(root) = doc.root() else { return };
    let Some(r) = doc.get(root).as_dict().and_then(|c| c.reference(b"Metadata")) else { return };
    let object = doc.get(r);
    let Object::Stream(stream) = &*object else { return };
    let Ok(data) = stream.decoded() else { return };
    let Ok(xmp) = String::from_utf8(data) else { return };
    let mut xmp = xmp;
    for key in ["xmp:CreateDate", "xmp:ModifyDate", "xmp:MetadataDate"] {
        xmp = set_property(&xmp, key, now);
    }
    if let Some(title) = title {
        xmp = set_property(&xmp, "dc:title", title);
    }
    if let Some(author) = author {
        xmp = set_property(&xmp, "dc:creator", author);
    }
    xmp = remove_element(&xmp, "xmpMM:History");
    let seed = kdm_model::kition_kit::session::sha256_hex(format!("{}{now}", kdm_model::kition_kit::session::sha256_hex(template)).as_bytes());
    let uuid = format!("uuid:{}-{}-{}-{}-{}", &seed[0..8], &seed[8..12], &seed[12..16], &seed[16..20], &seed[20..32]);
    for key in ["xmpMM:DocumentID", "xmpMM:InstanceID"] {
        xmp = set_property(&xmp, key, &uuid);
    }
    let mut dict = stream.dict.clone();
    dict.remove(b"Filter");
    dict.remove(b"DecodeParms");
    doc.set(r, Object::Stream(Stream::from_raw(dict, xmp.into_bytes())));
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// `xmp` with the simple property `key` set to `value` where it is present: as an attribute
/// (`key="…"`) or an element (`<key>…</key>`, its first `rdf:li` for a list or alternative).
/// A property that is not there is not added.
fn set_property(xmp: &str, key: &str, value: &str) -> String {
    let value = escape(value);
    for quote in ['"', '\''] {
        let attr = format!("{key}={quote}");
        if let Some(at) = xmp.find(&attr) {
            let start = at + attr.len();
            if let Some(len) = xmp[start..].find(quote) {
                return format!("{}{value}{}", &xmp[..start], &xmp[start + len..]);
            }
        }
    }
    let (open, close) = (format!("<{key}"), format!("</{key}>"));
    let Some(at) = xmp.find(&open).filter(|&at| xmp[at + open.len()..].starts_with(['>', ' ', '\n', '\r', '\t'])) else { return xmp.to_owned() };
    let Some(body) = xmp[at..].find('>').map(|end| at + end + 1) else { return xmp.to_owned() };
    let Some(end) = xmp[body..].find(&close).map(|end| body + end) else { return xmp.to_owned() };
    let inner = &xmp[body..end];
    let replaced = match inner.find("<rdf:li") {
        Some(li) => {
            let Some(start) = inner[li..].find('>').map(|e| li + e + 1) else { return xmp.to_owned() };
            let Some(stop) = inner[start..].find("</rdf:li>").map(|e| start + e) else { return xmp.to_owned() };
            format!("{}{value}{}", &inner[..start], &inner[stop..])
        }
        None => value,
    };
    format!("{}{replaced}{}", &xmp[..body], &xmp[end..])
}

/// `xmp` without the element `key` (with what it holds).
fn remove_element(xmp: &str, key: &str) -> String {
    let (open, close) = (format!("<{key}"), format!("</{key}>"));
    let Some(at) = xmp.find(&open) else { return xmp.to_owned() };
    match xmp[at..].find(&close) {
        Some(end) => format!("{}{}", &xmp[..at], &xmp[at + end + close.len()..]),
        // An empty element (`<key/>`).
        None => match xmp[at..].find("/>") {
            Some(end) => format!("{}{}", &xmp[..at], &xmp[at + end + 2..]),
            None => xmp.to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_times_become_pdf_dates() {
        assert_eq!(pdf_date("2026-12-19T09:30:00Z").as_deref(), Some("D:20261219093000Z"));
        assert_eq!(pdf_date("2026-12-19T09:30:00+01:00"), None);
        assert_eq!(pdf_date("2026-12-19"), None);
    }

    #[test]
    fn xmp_properties_are_set_where_present() {
        let xmp = "<rdf:Description xmp:CreateDate=\"2020-01-01T00:00:00Z\"><dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">Old</rdf:li></rdf:Alt></dc:title><xmp:ModifyDate>2020</xmp:ModifyDate><xmpMM:History><rdf:Seq/></xmpMM:History></rdf:Description>";
        let mut out = set_property(xmp, "xmp:CreateDate", "2026-12-19T09:30:00Z");
        out = set_property(&out, "xmp:ModifyDate", "2026-12-19T09:30:00Z");
        out = set_property(&out, "dc:title", "Lease & terms");
        out = set_property(&out, "dc:creator", "Ada");
        out = remove_element(&out, "xmpMM:History");
        assert_eq!(
            out,
            "<rdf:Description xmp:CreateDate=\"2026-12-19T09:30:00Z\"><dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">Lease &amp; terms</rdf:li></rdf:Alt></dc:title><xmp:ModifyDate>2026-12-19T09:30:00Z</xmp:ModifyDate></rdf:Description>"
        );
    }
}
