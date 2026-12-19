//! Durable KDM state addresses and their positions on the displayed PDF pages.
use super::*;
use kition_kit::kdm::ObjectId;

impl PdfDocument {
    pub(crate) fn collaboration_scene(&mut self) -> Result<String, String> {
        self.version()?;
        // An annotation's place in its page's `/Annots` (from 1), which the editor's commands take.
        let places: HashMap<String, Value> = self
            .objects()
            .pages
            .iter()
            .flat_map(|page| {
                let comments = page.comments.iter().map(|comment| (comment.id.clone(), json!(comment.index)));
                comments.chain(page.links.iter().map(|link| (link.id.clone(), json!(link.index)))).collect::<Vec<_>>()
            })
            .collect();
        let session = self.auto.session();
        let kdm_state = session.kdm(self.id).ok_or("missing KDM state")?.kdm_state();
        let root = kdm_model::root_id();
        let pages = kdm_state.list(&root, "pages").map_err(engine_error)?;
        let get = |id: &ObjectId, field: &str| kdm_state.get(id, field).unwrap_or_default();
        let page_by_tool: HashMap<String, usize> = pages
            .iter()
            .enumerate()
            .filter_map(|(index, id)| {
                let key = get(id, "id");
                Some((kdm_model::projection::page_tool_id(key.as_str()?), index))
            })
            .collect();
        let page_for = |tool: &Value| page_by_tool.get(tool.as_str()?).copied();
        // A frame as the projection stores it, the one the commands take: `{x, y, width, height}`
        // in points from the top-left of the displayed page.
        let frame = |value: Value| -> Option<Value> { value.is_object().then_some(value) };
        let mut rows = Vec::new();
        for (index, page) in pages.iter().enumerate() {
            for (field, kind) in [("annotations", "comment"), ("links", "link")] {
                for id in kdm_state.list(page, field).map_err(engine_error)? {
                    // The editor names an annotation by its bare id, and a reply's parent so.
                    let parent = if kind == "comment" {
                        get(&id, "replyTo").as_str().map_or(Value::Null, |parent| json!(kdm_model::projection::bare_id(parent)))
                    } else {
                        Value::Null
                    };
                    let tool = get(&id, "id");
                    let place = tool.as_str().and_then(|tool| places.get(tool)).cloned().unwrap_or(Value::Null);
                    rows.push(json!({"id":id.as_str(),"tool":tool,"kind":kind,"page":index+1,"parent":parent,
                        "index":place,"frame":frame(get(&id,"frame"))}));
                }
            }
        }
        for id in kdm_state.list(&root, "fields").map_err(engine_error)? {
            let widgets = get(&id, "widgets");
            for widget in widgets.as_array().into_iter().flatten() {
                if let Some(page) = page_for(&widget["page"]) {
                    rows.push(json!({"id":id.as_str(),"tool":get(&id,"name"),"kind":"field","page":page+1,"frame":frame(widget["frame"].clone())}));
                }
            }
            if !rows.iter().any(|row| row["id"] == id.as_str()) {
                rows.push(json!({"id":id.as_str(),"tool":get(&id,"name"),"kind":"field","page":0}));
            }
        }
        let mut levels = vec![(root.clone(), Vec::<usize>::new())];
        while let Some((parent, path)) = levels.pop() {
            for (index, id) in
                kdm_state.list(&parent, if parent == root { "bookmarks" } else { "children" }).map_err(engine_error)?.into_iter().enumerate()
            {
                let mut path = path.clone();
                path.push(index + 1);
                rows.push(json!({"id":id.as_str(),"tool":get(&id,"id"),"kind":"bookmark","parent":parent.as_str(),"path":path,
                    "page":page_for(&get(&id,"page")).map(|p|p+1)}));
                levels.push((id, path));
            }
        }
        Ok(json!({"pages":pages.iter().map(ObjectId::as_str).collect::<Vec<_>>(),"rows":rows}).to_string())
    }
}
