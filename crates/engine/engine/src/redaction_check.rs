//! A second reading of a redacted document, by the renderer.
//!
//! `kition-pdf-redact` measures text itself, before and after it removes what lies under the marks:
//! a font it measures wrongly would mislead both. The renderer decodes and measures fonts with code
//! of its own, and it is what people see, so its text layer is asked too: no character may still
//! stand in a redacted area, or the redaction is refused and nothing changes.

use std::sync::Arc;

use kition_pdf_cos::{Document, Object, SaveOptions, write_full};
use kition_pdf_redact::RedactError;
use kition_pdf_render::{PageRenderer, RenderConfig, RenderRequest, RequestKind};

use crate::EditError;

/// A page (0-based) and its redacted areas in user space.
pub(crate) type Areas = Vec<(usize, Vec<[f64; 4]>)>;

/// What applying the marks on `pages` (`None`: every page) will clear.
pub(crate) fn areas(doc: &Document, pages: Option<&[usize]>) -> Areas {
    let mut out: Areas = Vec::new();
    for mark in kition_pdf_redact::marks(doc).into_iter().filter(|m| pages.is_none_or(|p| p.contains(&m.page))) {
        match out.iter_mut().find(|(page, _)| *page == mark.page) {
            Some((_, rects)) => rects.extend(mark.rects),
            None => out.push((mark.page, mark.rects)),
        }
    }
    out
}

/// Refuses when the renderer still reads a character in one of `areas` of `doc`, the redacted
/// document as it was written and opened again (`password` opens it).
pub(crate) fn check(doc: &Document, areas: &Areas, password: Option<&str>) -> Result<(), EditError> {
    let bytes = without_labels(doc, areas)?.unwrap_or_else(|| doc.bytes().clone());
    let mut renderer = PageRenderer::new(bytes, RenderConfig { password: password.map(Arc::from), ..RenderConfig::default() });
    let mut left = 0;
    for (page, rects) in areas {
        let info = renderer.page_info(*page).ok_or(RedactError::Unreadable(*page + 1))?;
        let read = renderer.render(RenderRequest { page: *page, kind: RequestKind::Text, tile: None, scale: 1.0, tag: 0 });
        let text = read.text.filter(|_| read.error.is_none()).ok_or(RedactError::Unreadable(*page + 1))?;
        left += text
            .glyphs
            .iter()
            .filter(|g| !g.text.trim().is_empty())
            .filter(|g| {
                // The middle of the character: a neighbour that only leans into the area stays.
                let [x, y] = info.view_to_user((g.rect[0] + g.rect[2]) / 2.0, (g.rect[1] + g.rect[3]) / 2.0).map(f64::from);
                rects.iter().any(|r| x > r[0] && x < r[2] && y > r[1] && y < r[3])
            })
            .count();
    }
    if left > 0 { Err(RedactError::Residue(left).into()) } else { Ok(()) }
}

/// The file without the words written over redacted areas, which stand in the areas by design.
/// `None` when no page has any: the file itself will do.
fn without_labels(doc: &Document, areas: &Areas) -> Result<Option<Arc<Vec<u8>>>, EditError> {
    let mut copy: Option<Document> = None;
    let pages = kition_pdf_model::pages(doc);
    for (page, _) in areas {
        let Some(page) = pages.get(*page) else { continue };
        let Some(contents) = page.dict.get(b"Contents") else { continue };
        let contents = doc.resolve(contents);
        let Some(streams) = contents.as_array() else { continue };
        let kept: Vec<Object> = streams.iter().filter(|s| !is_label(doc, s)).cloned().collect();
        if kept.len() < streams.len() {
            let copy = copy.get_or_insert_with(|| doc.clone());
            copy.update_dict(page.obj, |d| d.set(b"Contents".to_vec(), Object::Array(kept))).map_err(RedactError::from)?;
        }
    }
    let Some(copy) = copy else { return Ok(None) };
    let bytes = crate::guard(|| write_full(&copy, &SaveOptions::default())).map_err(EditError::Write)?;
    Ok(Some(Arc::new(bytes.map_err(|e| EditError::Write(e.to_string()))?)))
}

/// A box drawn over redacted areas that has words on it.
fn is_label(doc: &Document, stream: &Object) -> bool {
    let Object::Stream(s) = &*doc.resolve(stream) else { return false };
    s.dict.name(b"PCMark") == Some(b"Redaction") && s.decoded().is_ok_and(|c| c.windows(2).any(|w| w == b"BT"))
}
