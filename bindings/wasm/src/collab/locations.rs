//! Durable KDM state addresses and their positions on the displayed PDF pages.
use super::*;
use crate::{agent, premises};
use kition_kit::kdm::ObjectId;
use kition_pdf_engine::projection::Projection;
use std::collections::HashSet;

impl PdfDocument {
    pub(crate) fn collaboration_scene(&mut self, listed: Option<(&str, Value)>) -> Result<String, String> {
        self.version()?;
        let objects = self.objects();
        // An annotation's place in its page's `/Annots` (from 1), which the editor's commands take.
        let places: HashMap<String, Value> = objects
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
        let mut scene = json!({"pages":pages.iter().map(ObjectId::as_str).collect::<Vec<_>>(),"rows":rows});
        // Resolve ids against the same pages as the leases, before any step moves them.
        if let Some((command, params)) = listed.filter(|(command, _)| agent::allowed(command)) {
            let step = match agent::deletions(command, &params, &objects) {
                Some(batch) => batch.and_then(|p| agent::params("edit.batch", p, &objects)).map(|p| ("edit.batch", p)),
                None => agent::params(command, params, &objects).map(|p| (command, p)),
            };
            if let Ok((command, params)) = &step {
                let there: HashSet<&str> = rows.iter().filter(|row| row["kind"] == "comment").filter_map(|row| row["tool"].as_str()).collect();
                let gone = self.deletes(command, params, &objects).filter(|ids| ids.iter().all(|id| there.contains(id)));
                scene["deletes"] = json!(gone);
            }
            scene["step"] = step.map_or(Value::Null, |(command, params)| json!({ "command": command, "params": params }));
        }
        Ok(scene.to_string())
    }

    /// The ids of the comments that `command` concerns by deleting, by the list the deletion goes by itself
    /// ([`kition_pdf_engine::Document::deleted_with`]): none for a command that deletes no comment, `None` when they
    /// cannot be told. That is so when it names one that is not there, and of several when one has a pop-up or a reply:
    /// what a step takes is known once those before it are done.
    fn deletes<'a>(&self, command: &str, params: &Value, objects: &'a Projection) -> Option<Vec<&'a str>> {
        let doc = self.doc()?;
        let gone: HashSet<(usize, usize)> = match deleted(command, params, objects)?.as_slice() {
            [] => return Some(Vec::new()),
            [(page, index)] => doc.deleted_with(*page, *index).into_iter().collect(),
            several if doc.stand_alone(several) => several.iter().copied().collect(),
            _ => return None,
        };
        let on = objects.pages.iter().enumerate().flat_map(|(page, view)| view.comments.iter().map(move |comment| (page, comment)));
        let ids: Vec<&str> =
            on.filter(|(page, comment)| gone.contains(&(*page, comment.index.saturating_sub(1)))).map(|(_, comment)| comment.id.as_str()).collect();
        (ids.len() == gone.len()).then_some(ids)
    }
}

/// The comments that `command` names to delete, or the steps of a batch do, each by its page and its place there.
fn deleted(command: &str, params: &Value, objects: &Projection) -> Option<Vec<(usize, usize)>> {
    match command {
        "edit.batch" => {
            let steps = params["steps"].as_array().into_iter().flatten();
            let each = steps.map(|step| deleted(step["command"].as_str().unwrap_or_default(), &step["params"], objects));
            Some(each.collect::<Option<Vec<_>>>()?.concat())
        }
        "comment.delete" => {
            let (page, _, comment) = objects.comment(premises::comment_named(params).or_else(|| premises::thread_named(params))?)?;
            Some(vec![(page, comment.index.checked_sub(1)?)])
        }
        _ => Some(Vec::new()),
    }
}

/// The scene of a deletion names every comment that goes, a reply to the pop-up too, and nobody else's. Of several it
/// does only when none of them has a pop-up or a reply: the whole document is locked for the others.
#[test]
fn a_deletion_names_the_comments_that_go() {
    let annot = |more: &str| format!("<< /Type /Annot /Rect [100 600 120 620] {more} >>");
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R 5 0 R 6 0 R 7 0 R 8 0 R 9 0 R] >>".into(),
        annot("/Subtype /Text /Contents (mine) /NM (n1) /Popup 5 0 R"),
        annot("/Subtype /Popup /Parent 4 0 R"),
        annot("/Subtype /Text /Contents (hers) /NM (n2) /IRT 5 0 R"),
        annot("/Subtype /Text /Contents (theirs) /NM (n3) /IRT 4 0 R"),
        annot("/Subtype /Text /Contents (another) /NM (n4)"),
        annot("/Subtype /Text /Contents (one more) /NM (n5)"),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut rows = String::new();
    for (i, object) in objects.iter().enumerate() {
        rows.push_str(&format!("{:010} 00000 n \n", out.len()));
        out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 10\n0000000000 65535 f \n{rows}trailer\n<< /Size 10 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes());
    let mut doc = PdfDocument::open("Pop-up.pdf", &out).unwrap();
    let mut deletes = |command: &str, params: Value| {
        let scene: Value = serde_json::from_str(&doc.collaboration_scene(Some((command, params))).unwrap()).unwrap();
        scene["deletes"].clone()
    };
    assert_eq!(deletes("comment.delete", json!({ "id": "thread:n1" })), json!(["n1", "n2", "n3"]));
    assert_eq!(deletes("comment.delete", json!({ "ids": ["comment:n3", "thread:n4", "thread:n5"] })), json!(["n3", "n4", "n5"]));
    assert_eq!(deletes("comment.delete", json!({ "ids": ["thread:n1"] })), json!(["n1", "n2", "n3"]));
    for several in [["thread:n1", "thread:n4"], ["thread:n4", "thread:n1"], ["comment:n3", "thread:n1"]] {
        assert_eq!(deletes("comment.delete", json!({ "ids": several })), Value::Null, "{several:?}");
    }
    assert_eq!(deletes("comment.delete", json!({ "id": "thread:gone" })), Value::Null);
    assert_eq!(deletes("comment.resolve", json!({ "id": "thread:n1" })), json!([]));
}

#[test]
fn leases_use_the_field_before_a_rename() {
    let mut doc = PdfDocument::create("fields.pdf", 612, 792).unwrap();
    doc.execute("form.addField", json!({ "page": 1, "kind": "text", "name": "City", "frame": { "x": 20, "y": 20, "width": 140, "height": 20 } }))
        .unwrap();
    let id = kdm_model::projection::field_tool_id(&doc.objects().fields[0].id);
    let step = ("form.setProps", json!({ "ids": [id], "name": "Town" }));
    let scene: Value = serde_json::from_str(&doc.collaboration_scene(Some(step)).unwrap()).unwrap();
    assert_eq!(scene["step"]["params"]["field"], "City");
    assert_eq!(scene["rows"][0]["tool"], "City");
}
