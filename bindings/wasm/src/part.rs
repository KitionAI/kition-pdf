//! A part as the kit names it (`agent.partIds`): a page, by its id alone, `{"id": "page:<id>"}`,
//! as `pdf_inspect` lists the pages. The kit keeps no editor state: no command reads a current
//! page, every command names its pages in its own parameters, and `editor_state` stays `Null`
//! (`tests/declarations.rs`). `context.set` checks a part it is given (its one form, and that the
//! page is there) and keeps nothing; a PDF has no selection or time to set.

use kition_kit::CallContext;
use kition_pdf_engine::projection;
use serde_json::Value;

use super::PdfDocument;

/// The one form a part takes.
const FORM: &str = "a page by its id alone, {\"id\": \"page:…\"} as pdf_inspect lists the pages";

impl PdfDocument {
    /// `context.set`: the page `part` names, checked against the document's pages; `on` and
    /// `time` refused.
    pub(super) fn check_part(&self, context: &CallContext) -> Result<(), String> {
        if !context.on.is_empty() {
            return Err("invalid_params: a PDF command names its objects by id in its own parameters (`id`, `ids`), not in `on`".into());
        }
        if context.time.is_some() {
            return Err("invalid_params: a PDF has no time".into());
        }
        let Some(part) = &context.part else { return Ok(()) };
        let id = page_id(part)?;
        let bare = id.strip_prefix(projection::PAGE_PREFIX).unwrap_or_default();
        if !self.objects().pages.iter().any(|view| view.id == bare) {
            return Err(format!("invalid_params: no page has the id {id:?}; pdf_inspect lists the pages' ids"));
        }
        Ok(())
    }
}

/// The page id a part names, in its one form ([`FORM`]).
fn page_id(part: &Value) -> Result<&str, String> {
    let fields = part.as_object().filter(|fields| fields.len() == 1).ok_or_else(|| format!("invalid_params: the part is {part}: {FORM}"))?;
    let Some(id) = fields.get("id") else {
        let key = fields.keys().next().map(String::as_str).unwrap_or_default();
        return Err(format!("invalid_params: the part has `{key}`: {FORM}, never by its place"));
    };
    id.as_str()
        .filter(|id| id.strip_prefix(projection::PAGE_PREFIX).is_some_and(|bare| !bare.is_empty()))
        .ok_or_else(|| format!("invalid_params: the part's id is {id}: {FORM}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_part_is_a_page_by_its_id_alone() {
        assert_eq!(page_id(&json!({ "id": "page:p3" })), Ok("page:p3"));
        for refused in [json!({ "page": 1 }), json!({ "pageId": "page:p3" }), json!({ "id": 1 }), json!({ "id": "p3" }), json!({ "id": "page:" })] {
            let error = page_id(&refused).err().unwrap_or_default();
            assert!(error.contains("{\"id\": \"page:…\"}"), "{refused}: {error}");
        }
        assert!(page_id(&json!({ "id": "page:p3", "page": 1 })).is_err(), "one member");
    }
}
