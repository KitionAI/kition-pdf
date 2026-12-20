//! Concurrency protection still holds, by the typed id the guard sees (agent-interface standard,
//! section 4): for every kept write family, through the kits' MCP server's tools on the
//! `kition-pdf` executable with `basis`,
//!
//! - (a) another writer's change of what the write reads, on the same object, refuses the agent's
//!   write as a conflict that names the object by its typed id (`page:…`, `comment:…`,
//!   `field:…`, `link:…`, `bookmark:…`, or `pdf`, the document, for a write that reads facts of
//!   a page's content or of the whole file), and the file is unchanged;
//! - (b) another writer's change of an unrelated object (the comment on page 4) lets the write
//!   apply, and the file holds both changes.
//!
//! A write over the whole document (protection, flattening, conversion, marks on every page) reads
//! all of it: any other change refuses it, which (b) asserts for those families instead.
//!
//! This guards against premises named in one form while the guard reads changes in another (a
//! bare id where the schema's tool id carries a prefix): such a write would hold nothing, and
//! another writer's change would be silently overwritten.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;
mod matrix;

use common::*;
use kition_kit::KitDocument;
use kition_pdf_engine::projection::Projection;
use serde_json::{Value, json};

/// What the families' writes and changes are built from: the fixture as the agent observed it.
struct Seen {
    objects: Projection,
    /// The annotation ids of the first thread on each page, by page (from 1); a colleague's step
    /// names the thread by it (`common::as_editor`).
    comments: Vec<String>,
    /// The editor's link places, by page.
    links: Vec<Value>,
    /// The tagged figure of page 2 (its object number).
    figure: i64,
}

impl Seen {
    fn page(&self, n: usize) -> String {
        format!("page:{}", self.objects.pages[n - 1].id)
    }

    fn comment(&self, n: usize) -> String {
        format!("comment:{}", self.comments[n - 1])
    }

    fn field(&self, name: &str) -> String {
        format!("field:{}", self.objects.field(name).unwrap().id)
    }

    fn link(&self, n: usize) -> String {
        let (_, link) = self.objects.link_at(n as u64, self.links[n - 1].as_u64().unwrap()).unwrap();
        format!("link:{}", link.id)
    }

    fn bookmark(&self, n: u64) -> String {
        format!("bookmark:{}", self.objects.bookmark_at(&[n]).unwrap().id)
    }
}

/// The document as a whole: what a write over all of it, or one that reads facts of page content,
/// rests on.
fn document(_: &Seen) -> String {
    "pdf".to_owned()
}

/// One kept write family: the agent's step (written as the editor writes it, turned into the
/// agent's ids of what it observed, as [`as_agent`] does), the other writer's change of what that
/// step reads on the same object (engine commands in the editor's form), and the typed id the
/// conflict must name.
struct Held {
    family: &'static str,
    /// What the other writer does before the agent reads (what the write needs to find).
    setup: Vec<(&'static str, Value)>,
    mine: fn(&Seen) -> Value,
    same: fn(&Seen) -> Vec<(&'static str, Value)>,
    names: fn(&Seen) -> String,
    /// The write reads the whole document: an unrelated change refuses it too.
    whole: bool,
}

const fn held(family: &'static str, mine: fn(&Seen) -> Value, same: fn(&Seen) -> Vec<(&'static str, Value)>, names: fn(&Seen) -> String) -> Held {
    Held { family, setup: Vec::new(), mine, same, names, whole: false }
}

const fn whole(family: &'static str, mine: fn(&Seen) -> Value, same: fn(&Seen) -> Vec<(&'static str, Value)>) -> Held {
    Held { family, setup: Vec::new(), mine, same, names: document, whole: true }
}

fn their_comment_text(s: &Seen) -> Vec<(&'static str, Value)> {
    vec![("comment.edit", json!({ "id": s.comments[1], "body": "theirs" }))]
}

fn their_rotation(_: &Seen) -> Vec<(&'static str, Value)> {
    vec![("page.rotate", json!({ "pages": [2], "degrees": 90 }))]
}

fn their_comment_colour(s: &Seen) -> Vec<(&'static str, Value)> {
    vec![("comment.edit", json!({ "id": s.comments[1], "color": { "rgb": "#0078D6" } }))]
}

fn their_comment_deletion(s: &Seen) -> Vec<(&'static str, Value)> {
    vec![("comment.delete", json!({ "id": s.comments[1] }))]
}

fn their_page_deletion(_: &Seen) -> Vec<(&'static str, Value)> {
    vec![("page.delete", json!({ "pages": [2] }))]
}

fn their_value(_: &Seen) -> Vec<(&'static str, Value)> {
    vec![("form.fill", json!({ "values": { "F2": "theirs" } }))]
}

fn their_link(s: &Seen) -> Vec<(&'static str, Value)> {
    vec![("link.edit", json!({ "page": 2, "index": s.links[1], "url": "https://example.com/theirs" }))]
}

fn their_bookmark(_: &Seen) -> Vec<(&'static str, Value)> {
    vec![("bookmark.rename", json!({ "path": [2], "title": "Theirs" }))]
}

fn their_content(_: &Seen) -> Vec<(&'static str, Value)> {
    vec![("content.set", json!({ "page": 2, "index": 1, "text": "Theirs 2" }))]
}

fn their_paragraph(_: &Seen) -> Vec<(&'static str, Value)> {
    vec![("text.edit", json!({ "page": 2, "paragraph": 1, "text": "Theirs" }))]
}

fn their_image(_: &Seen) -> Vec<(&'static str, Value)> {
    vec![("image.edit", json!({ "page": 2, "image": 1, "rotation": 180 }))]
}

fn their_scale(_: &Seen) -> Vec<(&'static str, Value)> {
    vec![("measure.setScale", json!({ "page": 2, "unitsPerPoint": 2.0, "unit": "mm" }))]
}

fn their_unrelated_page_4(s: &Seen) -> Vec<(&'static str, Value)> {
    vec![("comment.edit", json!({ "id": s.comments[3], "body": "Unrelated" }))]
}

fn families() -> Vec<Held> {
    vec![
        // Comments, by the comment's id.
        held("comment.edit", |s| step("comment.edit", json!({ "id": s.comment(2), "body": "mine" })), their_comment_text, |s| s.comment(2)),
        held("comment.reply", |s| step("comment.reply", json!({ "id": s.comment(2), "body": "mine" })), their_comment_colour, |s| s.comment(2)),
        held(
            "comment.resolve",
            |s| step("comment.resolve", json!({ "id": s.comment(2), "resolved": true })),
            |s| vec![("comment.setReviewState", json!({ "id": s.comments[1], "reviewState": "rejected" }))],
            |s| s.comment(2),
        ),
        held(
            "comment.setReviewState",
            |s| step("comment.setReviewState", json!({ "id": s.comment(2), "reviewState": "accepted" })),
            |s| vec![("comment.setReviewState", json!({ "id": s.comments[1], "reviewState": "rejected" }))],
            |s| s.comment(2),
        ),
        held(
            "comment.mark",
            |s| step("comment.mark", json!({ "id": s.comment(2), "marked": true })),
            |s| vec![("comment.mark", json!({ "id": s.comments[1], "marked": true }))],
            |s| s.comment(2),
        ),
        held(
            "comment.lock",
            |s| step("comment.lock", json!({ "id": s.comment(2), "locked": true })),
            |s| vec![("comment.lock", json!({ "id": s.comments[1], "locked": true }))],
            |s| s.comment(2),
        ),
        held(
            "comment.move",
            |s| step("comment.move", json!({ "id": s.comment(2), "anchor": { "page": s.page(2), "point": { "x": 300, "y": 300 } } })),
            |s| vec![("comment.move", json!({ "id": s.comments[1], "anchor": { "page": "2", "point": { "x": 50, "y": 50 } } }))],
            |s| s.comment(2),
        ),
        held("comment.delete", |s| step("comment.delete", json!({ "ids": [s.comment(2)] })), their_comment_deletion, |s| s.comment(2)),
        // A comment or annotation placed on a page rests on the page's geometry.
        held(
            "comment.add (note)",
            |_| step("comment.add", json!({ "page": 2, "kind": "note", "at": [220, 180], "body": "mine" })),
            their_rotation,
            |s| s.page(2),
        ),
        held(
            "comment.add (shape)",
            |_| step("comment.add", json!({ "page": 2, "kind": "rectangle", "frame": { "x": 200, "y": 200, "width": 80, "height": 40 } })),
            their_rotation,
            |s| s.page(2),
        ),
        held("measure.distance", |_| step("measure.distance", json!({ "page": 2, "points": [[100, 100], [200, 100]] })), their_scale, document),
        // A scale is appended to the page's viewports, not written over another's: it rests on
        // the page's geometry.
        held(
            "measure.setScale",
            |_| step("measure.setScale", json!({ "page": 2, "unitsPerPoint": 3.0, "unit": "cm" })),
            their_rotation,
            |s| s.page(2),
        ),
        held("fillSign.add", |_| step("fillSign.add", json!({ "page": 2, "kind": "check", "at": [300, 400] })), their_rotation, |s| s.page(2)),
        held(
            "redaction.mark",
            |_| step("redaction.mark", json!({ "page": 2, "frame": { "x": 60, "y": 40, "width": 200, "height": 50 } })),
            their_paragraph,
            document,
        ),
        // Form fields, by the field's id.
        held("form.fill", |_| step("form.fill", json!({ "values": { "F2": "mine" } })), their_value, |s| s.field("F2")),
        held(
            "form.setProps",
            |_| step("form.setProps", json!({ "field": "F2", "label": "mine" })),
            |_| vec![("form.setProps", json!({ "field": "F2", "label": "theirs" }))],
            |s| s.field("F2"),
        ),
        held("form.reset", |_| step("form.reset", json!({ "fields": ["F2"] })), their_value, |s| s.field("F2")),
        held(
            "form.deleteField",
            |_| step("form.deleteField", json!({ "field": "F2" })),
            |_| vec![("form.deleteField", json!({ "field": "F2" }))],
            |s| s.field("F2"),
        ),
        held(
            "form.setActions",
            |_| step("form.setActions", json!({ "field": "F2", "actions": [{ "trigger": "mouseUp", "page": 3 }] })),
            |_| vec![("form.setActions", json!({ "field": "F2", "actions": [{ "trigger": "mouseUp", "page": 4 }] }))],
            |s| s.field("F2"),
        ),
        held(
            "form.addField",
            |_| {
                step(
                    "form.addField",
                    json!({ "page": 2, "kind": "text", "frame": { "x": 300, "y": 650, "width": 120, "height": 24 }, "name": "Mine" }),
                )
            },
            their_rotation,
            |s| s.page(2),
        ),
        // Links, by the link's id.
        held(
            "link.edit",
            |s| step("link.edit", json!({ "page": 2, "index": s.links[1], "url": "https://example.com/mine" })),
            their_link,
            |s| s.link(2),
        ),
        held(
            "link.delete",
            |s| step("link.delete", json!({ "page": 2, "index": s.links[1] })),
            |s| vec![("link.delete", json!({ "page": 2, "index": s.links[1] }))],
            |s| s.link(2),
        ),
        held(
            "link.add",
            |_| step("link.add", json!({ "page": 2, "frame": { "x": 300, "y": 500, "width": 80, "height": 20 }, "url": "https://example.com/mine" })),
            their_rotation,
            |s| s.page(2),
        ),
        // Bookmarks, by the bookmark's id.
        // A bookmark's own write (its title, page, place or deletion) rests on the whole document
        // (`declarations_independent.rs`): any other change refuses it, naming the document; a
        // change of the bookmark names the bookmark.
        Held {
            names: |s| s.bookmark(2),
            ..whole("bookmark.rename", |_| step("bookmark.rename", json!({ "path": [2], "title": "Mine" })), their_bookmark)
        },
        Held {
            names: |s| s.bookmark(2),
            ..whole("bookmark.setPage", |_| step("bookmark.setPage", json!({ "path": [2], "page": 3 })), their_bookmark)
        },
        Held { names: |s| s.bookmark(2), ..whole("bookmark.delete", |_| step("bookmark.delete", json!({ "path": [2] })), their_bookmark) },
        Held { names: |s| s.bookmark(2), ..whole("bookmark.move", |_| step("bookmark.move", json!({ "path": [2], "position": 1 })), their_bookmark) },
        held("bookmark.add", |_| step("bookmark.add", json!({ "page": 2, "parent": [2], "title": "Mine" })), their_bookmark, |s| s.bookmark(2)),
        // Pages, by the page's id.
        held("page.rotate", |_| step("page.rotate", json!({ "pages": [2], "degrees": 180 })), their_rotation, |s| s.page(2)),
        held(
            "page.setBox",
            |_| step("page.setBox", json!({ "pages": [2], "margins": { "left": 10, "top": 10, "right": 10, "bottom": 10 } })),
            |_| vec![("page.setBox", json!({ "pages": [2], "margins": { "left": 20, "top": 20, "right": 20, "bottom": 20 } }))],
            |s| s.page(2),
        ),
        held("page.delete", |_| step("page.delete", json!({ "pages": [2] })), their_page_deletion, |s| s.page(2)),
        held("page.duplicate", |_| step("page.duplicate", json!({ "pages": [2] })), their_page_deletion, |s| s.page(2)),
        held("page.move", |_| step("page.move", json!({ "pages": [2], "to": 4 })), their_page_deletion, |s| s.page(2)),
        held("page.addText", |_| step("page.addText", json!({ "page": 2, "at": [72, 400], "text": "Mine" })), their_rotation, |s| s.page(2)),
        // Page content, by its place in the page's list: facts of the page's content, which the
        // document (`pdf`) carries.
        held("content.set", |_| step("content.set", json!({ "page": 2, "index": 1, "text": "Mine 2" })), their_content, document),
        held("content.delete", |_| step("content.delete", json!({ "page": 2, "index": 1 })), their_content, document),
        held("text.edit", |_| step("text.edit", json!({ "page": 2, "paragraph": 1, "text": "Mine" })), their_paragraph, document),
        held("image.edit", |_| step("image.edit", json!({ "page": 2, "image": 1, "rotation": 90 })), their_image, document),
        held("image.delete", |s| step("image.delete", json!({ "ids": [format!("image:{}/1", s.objects.pages[1].id)] })), their_image, document),
        held(
            "object.move",
            |_| step("object.move", json!({ "page": 2, "objects": [{ "kind": "added", "index": 1 }], "offset": [10, 10] })),
            their_content,
            document,
        ),
        held(
            "accessibility.setAlt",
            |s| step("accessibility.setAlt", json!({ "figure": s.figure, "alt": "Mine" })),
            |s| vec![("accessibility.setAlt", json!({ "figure": s.figure, "alt": "Theirs" }))],
            document,
        ),
        // Document settings.
        held(
            "file.setInitialView",
            |_| step("file.setInitialView", json!({ "layout": "single" })),
            |_| vec![("file.setInitialView", json!({ "layout": "twoUp" }))],
            document,
        ),
        held(
            "file.properties",
            |_| step("file.properties", json!({ "set": { "title": "Mine" } })),
            |_| vec![("file.properties", json!({ "set": { "title": "Theirs" } }))],
            document,
        ),
        // Writes over the whole document.
        whole("file.protect", |_| step("file.protect", json!({ "openPassword": "guard-password" })), their_rotation),
        // Flattening the fields reads their values and appearances; a watermark each page's geometry.
        held("file.flatten", |_| step("file.flatten", json!({ "fields": "flatten" })), their_value, document),
        held("file.setWatermark", |_| step("file.setWatermark", json!({ "text": "DRAFT" })), their_rotation, |s| s.page(2)),
        Held {
            setup: vec![("redaction.mark", json!({ "page": 2, "frame": { "x": 60, "y": 40, "width": 200, "height": 50 } }))],
            ..held("redaction.apply", |_| step("redaction.apply", json!({})), their_paragraph, document)
        },
    ]
}

/// The other writer: this kit's engine, its own instance, opening the file, running `steps` and
/// saving it back incrementally, its time an hour before (as [`Fixture::colleague`] does), or the
/// error of the step it could not run.
fn try_colleague(file: &std::path::Path, steps: &[(&str, Value)]) -> Result<(), String> {
    let at = std::fs::metadata(file).unwrap().modified().unwrap();
    let mut doc = kition_pdf_kit::PdfDocument::open(FILE, &std::fs::read(file).unwrap()).unwrap();
    for (command, params) in steps {
        doc.execute(command, as_editor(command, params.clone())).map_err(|error| format!("{command}: {error}"))?;
    }
    std::fs::write(file, doc.save(Some(FILE)).unwrap()).unwrap();
    std::fs::File::options().write(true).open(file).unwrap().set_modified(at - std::time::Duration::from_secs(3600)).unwrap();
    Ok(())
}

/// The fixture: four pages, each with text, a note, a field, a bookmark, a link, an image and a
/// tagged figure (`matrix::fixture`).
fn seen(bytes: &[u8]) -> Seen {
    let mut doc = kition_pdf_kit::PdfDocument::open(FILE, bytes).unwrap();
    let mut comments = Vec::new();
    let mut links = Vec::new();
    for page in 1..=4u64 {
        let threads = doc.execute("comment.list", json!({ "page": page })).unwrap();
        // The thread's annotation: comment.list names the thread `thread:<its id>`.
        let thread = threads["threads"][0]["id"].as_str().unwrap();
        comments.push(thread.strip_prefix("thread:").unwrap_or_else(|| panic!("a thread's id: {thread}")).to_owned());
        let all = doc.execute("link.list", json!({})).unwrap();
        links.push(all["links"].as_array().unwrap().iter().find(|link| link["page"] == page).unwrap()["index"].clone());
    }
    let figure = i64::from(matrix::figure(&matrix::open(bytes), 2).num);
    Seen { objects: doc.objects(), comments, links, figure }
}

#[tokio::test(flavor = "multi_thread")]
async fn every_kept_write_family_holds_what_it_reads_by_the_typed_id() {
    // F2 has a value (what a reset writes over).
    let mut doc = kition_pdf_kit::PdfDocument::open(FILE, &matrix::fixture()).unwrap();
    doc.execute("form.fill", json!({ "values": { "F2": "start" } })).unwrap();
    let base = doc.save(None).unwrap();
    let families = families();
    let mut wrong = Vec::new();
    for held in &families {
        for same in [true, false] {
            let f = Fixture::from_bytes(&base, Default::default());
            if !held.setup.is_empty() {
                try_colleague(&f.file(), &held.setup).unwrap_or_else(|error| panic!("{}: the setup: {error}", held.family));
            }
            let (_, basis) = f.inspect().await;
            let s = seen(&std::fs::read(f.file()).unwrap());
            let mine = as_agent(&f.observed_doc(), &(held.mine)(&s));
            let theirs = if same { (held.same)(&s) } else { their_unrelated_page_4(&s) };
            if let Err(error) = try_colleague(&f.file(), &theirs) {
                wrong.push(format!("{}: the other writer's change failed: {error}", held.family));
                f.shutdown().await;
                continue;
            }
            let before = std::fs::read(f.file()).unwrap();
            let answer = f.call("run", json!({ "basis": basis, "steps": [mine.clone()] })).await;
            let refused_wanted = same || held.whole;
            match answer {
                Err(refused) if refused["error"]["code"] == "conflict" && refused_wanted => {
                    // A write over the whole document is refused by any change, naming the document.
                    let named = if same { (held.names)(&s) } else { document(&s) };
                    let ids: Vec<&Value> = refused["conflicts"].as_array().unwrap().iter().map(|conflict| &conflict["id"]).collect();
                    if !ids.iter().any(|id| *id == named.as_str()) {
                        wrong.push(format!(
                            "{} ({}): the conflict names {ids:?}, not {named}: {refused}",
                            held.family,
                            if same { "same" } else { "unrelated" }
                        ));
                    }
                    if std::fs::read(f.file()).unwrap() != before {
                        wrong.push(format!("{}: a refused write saved the file", held.family));
                    }
                }
                Ok(_) if !refused_wanted => {
                    if std::fs::read(f.file()).unwrap() == before {
                        wrong.push(format!("{}: the write did not save", held.family));
                    }
                    let threads = read_on_disk(&f.file(), "comment.list", json!({}))["threads"].clone();
                    if !threads.as_array().unwrap().iter().any(|thread| thread["comments"][0]["body"] == "Unrelated") {
                        wrong.push(format!("{}: the other writer's change is lost", held.family));
                    }
                }
                other => wrong.push(format!(
                    "{} ({}): wanted {}, got {}",
                    held.family,
                    if same { "same" } else { "unrelated" },
                    if refused_wanted { "a conflict" } else { "applied" },
                    match other {
                        Ok(ran) => format!("applied: {ran}"),
                        Err(refused) => format!("refused: {refused}"),
                    }
                )),
            }
            f.shutdown().await;
        }
    }
    for line in &wrong {
        println!("guard: {line}");
    }
    assert!(wrong.is_empty(), "{} of {} families:\n{}", wrong.len(), families.len(), wrong.join("\n"));
}
