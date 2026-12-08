//! Durable replica addresses and their positions on the displayed PDF pages.
use super::*;
use kition_kit::kdm::ObjectId;

impl PdfDocument {
    pub(crate) fn collaboration_scene(&mut self) -> Result<String, String> {
        self.version()?;
        let session = self.auto.session();
        let replica = session.kdm(self.id).ok_or("missing replica")?.replica();
        let info = &session.get(self.id).ok_or("missing PDF")?.info;
        let root = kdm_model::root_id();
        let pages = replica.list(&root, "pages").map_err(engine_error)?;
        let get = |id: &ObjectId, field: &str| replica.get(id, field).unwrap_or_default();
        let page_by_tool: HashMap<String, usize> = pages
            .iter()
            .enumerate()
            .filter_map(|(index, id)| {
                let key = get(id, "id");
                Some((kdm_model::projection::page_tool_id(key.as_str()?), index))
            })
            .collect();
        let page_for = |tool: &Value| page_by_tool.get(tool.as_str()?).copied();
        // A stored user-space rectangle as the frame the commands take: `{x, y, width, height}`
        // in points from the top-left of the displayed page.
        let geometry = |index: usize, rect: &Value| -> Option<Value> {
            let page = info.pages.get(index)?;
            let corner = |p: usize| Some(page.user_to_view(rect.get(p)?.as_f64()? as f32, rect.get(p + 1)?.as_f64()? as f32));
            let (a, b) = (corner(0)?, corner(2)?);
            let [x0, y0, x1, y1] = [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])].map(f64::from);
            Some(json!({ "x": x0, "y": y0, "width": x1 - x0, "height": y1 - y0 }))
        };
        let mut rows = Vec::new();
        for (index, page) in pages.iter().enumerate() {
            for (field, kind) in [("annotations", "comment"), ("links", "link")] {
                for id in replica.list(page, field).map_err(engine_error)? {
                    let parent = if kind == "comment" { get(&id, "replyTo") } else { Value::Null };
                    rows.push(json!({"id":id.as_str(),"tool":get(&id,"id"),"kind":kind,"page":index+1,"parent":parent,
                        "index":get(&id,"index"),"frame":geometry(index, &get(&id,"pdfRect"))}));
                }
            }
        }
        for id in replica.list(&root, "fields").map_err(engine_error)? {
            let widgets = get(&id, "widgets");
            for widget in widgets.as_array().into_iter().flatten() {
                if let Some(page) = page_for(&widget["page"]) {
                    rows.push(
                        json!({"id":id.as_str(),"tool":get(&id,"name"),"kind":"field","page":page+1,"frame":geometry(page,&widget["pdfRect"])}),
                    );
                }
            }
            if !rows.iter().any(|row| row["id"] == id.as_str()) {
                rows.push(json!({"id":id.as_str(),"tool":get(&id,"name"),"kind":"field","page":0}));
            }
        }
        let mut levels = vec![(root.clone(), Vec::<usize>::new())];
        while let Some((parent, path)) = levels.pop() {
            for (index, id) in
                replica.list(&parent, if parent == root { "bookmarks" } else { "children" }).map_err(engine_error)?.into_iter().enumerate()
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
