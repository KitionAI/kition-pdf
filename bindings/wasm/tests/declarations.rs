//! The kit's declarations for the premise guard, checked against the commands' schemas and their effects:
//!
//! - every integer parameter that says it takes ids is marked (an item's `page` and `index` are
//!   places; a comment thread is named by its string `id`), `kition_kit::testing::check_id_params`;
//! - every parameter that addresses something (a page, a comment, a field, an item of a list)
//!   changes what the write holds when it names something else (`premises::under`), or is
//!   allowed with why;
//! - the kit keeps no editor state, and no command reads one (`testing::check_context`);
//! - a seeded sample of writes, run on a fixture: every object a write changes is held, with the
//!   fields it changed, and a write that changes no object holds a fact of the content;
//! - a seeded independent check (item 2): 30 commands drawn with seed `0x9e3779b97f4a7c15`, each
//!   with the holds written down from reading its handler, compared with `premises::under`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};

use kition_kit::{KitDocument, Under};
use kition_pdf_kit::PdfDocument;
use kition_pdf_kit::premises::under;
use serde_json::{Value, json};

/// Parameters that address what a write acts on, as the scanner looks for them.
const ADDRESSES: &[&str] = &[
    "page",
    "pages",
    "index",
    "id",
    "field",
    "fields",
    "values",
    "figure",
    "image",
    "paragraph",
    "line",
    "objects",
    "parent",
    "position",
    "to",
    "toPage",
    "at",
    "from",
    "name",
];

/// Address parameters whose other value changes nothing a write holds, and why.
const ADDRESS_ALLOW: &[(&str, &str, &str)] = &[
    ("bookmark.add", "position", "the write holds every child of the parent (titles and pages), so any position among them"),
    ("page.addText", "at", "a point in page coordinates: held through the page's geometry with `page`"),
    ("measure.setScale", "at", "a point in page coordinates: held through the page's geometry with `page`"),
    ("measure.setScale", "name", "the new scale's own name: it names nothing in the document"),
    ("comment.add", "at", "a point in page coordinates: held through the page's geometry with `page`"),
    ("comment.add", "from", "a point in page coordinates (a line's start): held through the page's geometry"),
    ("comment.add", "to", "a point in page coordinates (a line's end): held through the page's geometry"),
    ("fillSign.add", "at", "a point in page coordinates: held through the page's geometry with `page`"),
    ("measure.distance", "points", "points in page coordinates: held through the page's geometry"),
    ("redaction.mark", "page", "read only with `frame`: without, `pages` (or every page) is searched or marked"),
    (
        "link.edit",
        "index",
        "an index naming no link holds the window of the page's links where one at it would be, the same for every place between two links",
    ),
    (
        "link.delete",
        "index",
        "an index naming no link holds the window of the page's links where one at it would be, the same for every place between two links",
    ),
    ("file.new", "from", "makes another document: the write holds nothing of this one"),
    ("file.new", "name", "makes another document: the write holds nothing of this one"),
    ("file.new", "pages", "makes another document: the write holds nothing of this one"),
    ("redaction.mark", "name", "the author's name shown (KitCommon CM-C5): it names nothing in the document"),
    ("measure.distance", "name", "the author's name shown (KitCommon CM-C5): it names nothing in the document"),
    ("measure.perimeter", "name", "the author's name shown (KitCommon CM-C5): it names nothing in the document"),
    ("measure.area", "name", "the author's name shown (KitCommon CM-C5): it names nothing in the document"),
    ("comment.add", "name", "the author's name shown (KitCommon CM-C5): it names nothing in the document"),
    ("comment.reply", "name", "the author's name shown (KitCommon CM-C5): it names nothing in the document"),
    ("comment.resolve", "name", "the author's name shown (KitCommon CM-C5): it names nothing in the document"),
    ("comment.setReviewState", "name", "the author's name shown (KitCommon CM-C5): it names nothing in the document"),
    ("comment.mark", "name", "the author's name shown (KitCommon CM-C5): it names nothing in the document"),
    ("comment.edit", "name", "the caller's name shown (KitCommon CM-C5): it names nothing in the document"),
    ("comment.move", "name", "the caller's name shown (KitCommon CM-C5): it names nothing in the document"),
    ("comment.delete", "name", "the caller's name shown (KitCommon CM-C5): it names nothing in the document"),
    ("fillSign.add", "name", "the author's name shown (KitCommon CM-C5): it names nothing in the document"),
];

/// Who writes the fixture's notes and changes their text (KitCommon CM-C12: only a comment's
/// author changes its text).
const AUTHOR: &str = "Ann";

pub fn fixture() -> PdfDocument {
    let mut doc = PdfDocument::create("Report.pdf", 612, 792).unwrap();
    for at in 2..=3 {
        doc.execute("page.insertBlank", json!({ "at": at })).unwrap();
    }
    for n in 1..=3 {
        doc.execute("page.addText", json!({ "page": n, "at": [72, 60], "text": format!("Page {n}") })).unwrap();
        doc.execute("comment.add", json!({ "page": n, "kind": "note", "at": [100, 100], "body": format!("note {n}"), "author": AUTHOR })).unwrap();
        doc.execute(
            "form.addField",
            json!({ "page": n, "kind": "text", "frame": { "x": 72, "y": 600, "width": 228, "height": 24 }, "name": format!("F{n}") }),
        )
        .unwrap();
        doc.execute("bookmark.add", json!({ "page": n, "title": format!("B{n}") })).unwrap();
        doc.execute(
            "link.add",
            json!({ "page": n, "frame": { "x": 100, "y": 300, "width": 100, "height": 20 }, "url": format!("https://example.com/{n}") }),
        )
        .unwrap();
    }
    let bytes = doc.save(None).unwrap();
    PdfDocument::open("Report.pdf", &bytes).unwrap()
}

#[test]
fn every_integer_id_parameter_is_marked() {
    let commands = fixture().commands();
    // Reads hold nothing, so they are not marked (a place on a read would hold the objects there);
    // none takes integer ids now that comments are named by their string id.
    kition_kit::testing::check_id_params(&commands, &[]).unwrap_or_else(|problems| panic!("{problems:#?}"));
}

/// Two values of an address parameter that name two different things on [`fixture`], with the
/// parameters it needs beside it.
fn two_values(doc: &PdfDocument, command: &str, name: &str, node: &Value) -> Option<(Value, Value)> {
    let comments = doc.objects();
    // A thread is named `thread:<its annotation's id>`, as comment.list gives it.
    let comment = |page: usize| json!(kition_pdf_engine::projection::thread_tool_id(&comments.pages[page].comments[0].id));
    let with = |key: &str, a: Value, b: Value, base: Value| {
        let (mut x, mut y) = (base.clone(), base);
        x[key] = a;
        y[key] = b;
        Some((x, y))
    };
    let page_base = json!({ "page": 1 });
    match name {
        "page" | "toPage" => with(name, json!(1), json!(2), json!({})),
        "pages" => with(name, json!([1]), json!([2]), json!({})),
        "index" | "figure" | "image" | "paragraph" | "line" => with(name, json!(1), json!(2), page_base),
        "id" => with(name, comment(0), comment(1), json!({})),
        "field" => with(name, json!("F1"), json!("F2"), json!({})),
        "fields" if node["type"] == "boolean" => with(name, json!(true), json!(false), json!({})),
        "fields" if node["enum"].is_array() => with(name, json!("flatten"), json!("keep"), json!({})),
        "fields" => with(name, json!(["F1"]), json!(["F2"]), json!({})),
        "values" => with(name, json!({ "F1": "v" }), json!({ "F2": "v" }), json!({})),
        "objects" => with(name, json!([{ "index": 1, "kind": "text" }]), json!([{ "index": 2, "kind": "text" }]), page_base),
        "parent" => with(name, json!([]), json!([1]), json!({})),
        "from" if command == "page.number" => with(name, json!(1), json!(2), json!({"to":3})),
        "to" if command == "page.number" => with(name, json!(1), json!(2), json!({"from":1})),
        "to" if command == "page.move" => with(name, json!(1), json!(3), json!({ "pages": [2] })),
        "at" if command == "page.insertBlank" => with(name, json!(1), json!(3), json!({})),
        "name" => with(name, json!("A"), json!("B"), json!({})),
        _ => match node["type"].as_str() {
            Some("integer") => with(name, json!(1), json!(2), page_base),
            Some("array") => with(name, json!([1, 1]), json!([2, 2]), page_base),
            _ => with(name, json!("a"), json!("b"), page_base),
        },
    }
}

fn spelled(under: &Under) -> String {
    serde_json::to_string(&json!({
        "objects": under.objects,
        "within": under.within.iter().map(|w| json!([w.parent, w.field, w.from, w.to])).collect::<Vec<_>>(),
        "premises": under.premises.iter().map(|p| json!([p.id, p.fields, p.positions])).collect::<Vec<_>>(),
        "content": under.content.iter().map(|c| c.region.clone()).collect::<Vec<_>>(),
    }))
    .unwrap()
}

#[test]
fn every_address_parameter_changes_what_its_write_holds() {
    let doc = fixture();
    let objects = doc.objects();
    let mut problems = Vec::new();
    for command in doc.commands().iter().filter(|command| command.mutates) {
        let Some(schema) = command.schema.as_ref().and_then(Value::as_object) else { continue };
        for (name, node) in schema.iter().filter(|(name, _)| ADDRESSES.contains(&name.as_str())) {
            if ADDRESS_ALLOW.iter().any(|(c, p, _)| *c == command.id && p == name) {
                continue;
            }
            let Some((a, b)) = two_values(&doc, &command.id, name, node) else { continue };
            let (x, y) = (spelled(&under(&command.id, &a, &objects)), spelled(&under(&command.id, &b, &objects)));
            // A write over the whole document holds every address.
            if x == y && !x.contains("[\"all\"]") {
                problems.push(format!("{}: `{name}` = {} or {} holds the same: {x}", command.id, a[name], b[name]));
            }
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn the_kit_keeps_no_editor_state_and_no_command_reads_one() {
    let mut doc = fixture();
    assert_eq!(doc.editor_state(), Value::Null);
    kition_kit::testing::check_context(&mut doc, &kition_kit::CallContext::default(), kition_pdf_kit::EDITOR_STATE).unwrap();
    let reading: Vec<String> = doc.commands().into_iter().filter(|command| !command.reads.is_empty()).map(|command| command.id).collect();
    assert!(reading.is_empty(), "{reading:?}");
}

/// A comment named in a row as `comment:<page>/<place in /Annots>` (the names [`as_expected`]
/// gives), as the id of its thread on `objects` (`thread:<its id>`): comment threads take only their id.
fn comment_named(name: &str, objects: &kition_pdf_engine::projection::Projection) -> Option<String> {
    let (page, index) = name.strip_prefix("comment:")?.split_once('/')?;
    Some(kition_pdf_engine::projection::thread_tool_id(&objects.comment_at(page.parse().ok()?, index.parse().ok()?)?.1.id))
}

/// `params` with an `id` written as `comment:<page>/<index>` replaced by that comment's id.
fn with_ids(params: &Value, objects: &kition_pdf_engine::projection::Projection) -> Value {
    let mut params = params.clone();
    if let Some(id) = params.get("id").and_then(Value::as_str).and_then(|name| comment_named(name, objects)) {
        params["id"] = json!(id);
    }
    params
}

/// Writes with parameters valid on [`fixture`] (a comment's `id` as [`with_ids`] reads it).
fn writes() -> Vec<(&'static str, Value)> {
    vec![
        ("comment.edit", json!({ "id": "comment:2/1", "body": "x", "author": AUTHOR })),
        ("comment.edit", json!({ "id": "comment:2/1", "color": { "rgb": "#0078D6" } })),
        ("comment.move", json!({ "id": "comment:2/1", "anchor": { "point": { "x": 110, "y": 110 } } })),
        ("comment.setReviewState", json!({ "id": "comment:1/1", "reviewState": "accepted" })),
        ("comment.mark", json!({ "id": "comment:1/1", "marked": true })),
        ("comment.lock", json!({ "id": "comment:3/1", "locked": true })),
        ("comment.delete", json!({ "id": "comment:3/1" })),
        ("comment.reply", json!({ "id": "comment:2/1", "body": "r" })),
        ("form.fill", json!({ "values": { "F2": "x" } })),
        ("form.setProps", json!({ "field": "F3", "label": "t" })),
        ("form.setProps", json!({ "field": "F1", "required": true })),
        ("form.deleteField", json!({ "field": "F1" })),
        ("page.rotate", json!({ "pages": [2], "degrees": 90 })),
        ("page.delete", json!({ "pages": [1] })),
        ("page.move", json!({ "pages": [3], "to": 1 })),
        ("page.setBox", json!({ "pages": [2], "pageBox": "crop", "margins": { "left": 10, "top": 10, "right": 10, "bottom": 10 } })),
        ("page.duplicate", json!({ "pages": [2] })),
        ("page.insertBlank", json!({ "at": 2 })),
        ("content.set", json!({ "page": 1, "index": 1, "text": "y" })),
        ("content.delete", json!({ "page": 2, "index": 1 })),
        ("link.edit", json!({ "page": 1, "index": 3, "url": "https://example.com/z" })),
        ("link.delete", json!({ "page": 2, "index": 3 })),
        ("bookmark.add", json!({ "page": 1, "title": "New", "position": 1 })),
        ("comment.add", json!({ "page": 2, "kind": "note", "at": [300, 300], "body": "n" })),
        ("page.addText", json!({ "page": 3, "at": [72, 200], "text": "t" })),
        ("form.addField", json!({ "page": 1, "kind": "text", "frame": { "x": 72, "y": 400, "width": 228, "height": 24 }, "name": "New" })),
        ("file.setInitialView", json!({ "layout": "single" })),
        ("page.number", json!({ "from": 1, "to": 2, "style": "upperRoman" })),
    ]
}

/// Every object of a projection by tool id: its fields, and its holder's id and place.
fn flat(objects: &kition_pdf_engine::projection::Projection) -> BTreeMap<String, (serde_json::Map<String, Value>, String, usize)> {
    use kition_pdf_engine::projection::{field_tool_id, page_tool_id};
    let mut out = BTreeMap::new();
    for (at, page) in objects.pages.iter().enumerate() {
        out.insert(page_tool_id(&page.id), (page.fields.clone(), "pdf".to_owned(), at));
        for (place, comment) in page.comments.iter().enumerate() {
            out.insert(kition_pdf_engine::projection::comment_tool_id(&comment.id), (comment.fields.clone(), page_tool_id(&page.id), place));
        }
    }
    for (at, field) in objects.fields.iter().enumerate() {
        out.insert(field_tool_id(&field.id), (field.fields.clone(), "pdf".to_owned(), at));
    }
    out
}

/// A SplitMix64 step: the seeded order of the samples.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn shuffled<T>(mut all: Vec<T>) -> Vec<T> {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    for i in (1..all.len()).rev() {
        let j = usize::try_from(next(&mut seed) % (i as u64 + 1)).unwrap();
        all.swap(i, j);
    }
    all
}

/// Fields of an object that changed between two projections (`None`: it is gone).
/// A member left out is not set (KitModel M28): one set on either side only changed too.
fn changed_fields(before: &serde_json::Map<String, Value>, after: Option<&serde_json::Map<String, Value>>) -> Option<Vec<String>> {
    let after = after?;
    let keys: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    Some(keys.into_iter().filter(|key| before.get(*key) != after.get(*key)).cloned().collect())
}

/// Fields that follow from a write's own change and say no more than it does: a comment's
/// modification date (every edit stamps it), its `/Annots` place after a sibling went, a page's
/// label (a page's number), a field's widgets' page after a page move.
const CONSEQUENCES: &[&str] = &["modified", "index"];

#[test]
fn a_seeded_sample_of_writes_holds_every_object_it_changes() {
    let mut problems = Vec::new();
    for (command, params) in shuffled(writes()).into_iter().take(20) {
        println!("sampled: {command} {params}");
        let mut doc = fixture();
        let mut params = with_ids(&params, &doc.objects());
        if command.starts_with("link.") {
            // A link's index counts every annotation of its page: read it.
            let links = doc.execute("link.list", json!({})).unwrap();
            let link = links["links"].as_array().unwrap().iter().find(|link| link["page"] == params["page"]).unwrap().clone();
            params["index"] = link["index"].clone();
        }
        let before = doc.objects();
        let held = under(command, &params, &before);
        doc.execute(command, params.clone()).unwrap_or_else(|error| panic!("{command} {params}: {error}"));
        let after = doc.objects();
        let (was, now) = (flat(&before), flat(&after));
        let mut changed_any = false;
        for (id, (fields, holder, place)) in &was {
            let premise = held.premises.iter().find(|premise| premise.id.as_str() == Some(id));
            let window = held.within.iter().any(|w| w.parent.as_str() == Some(holder.as_str()) && (w.from..w.to.max(w.from + 1)).contains(place));
            let holder_held = held.premises.iter().any(|premise| premise.id.as_str() == Some(holder.as_str()));
            if let Some((_, now_holder, now_place)) = now.get(id)
                && (now_holder != holder || now_place != place)
                && holder == "pdf"
            {
                // A page that moved in the list: its order with most other pages flipped (one that
                // only shifted while another moved past it, or after an insertion or a deletion, is
                // told by the window the write holds).
                let flips = was
                    .iter()
                    .filter(|(other, (_, h, p))| {
                        *other != id && h == "pdf" && now.get(*other).is_some_and(|(_, _, q)| (p < place) != (q < now_place))
                    })
                    .count();
                let pages = was.values().filter(|(_, h, _)| h == "pdf").count();
                if flips * 2 > pages.saturating_sub(1) && premise.is_none() && !window {
                    problems.push(format!("{command} {params}: moves {id} ({place} -> {now_place}), which it does not hold"));
                }
                changed_any = true;
            }
            match changed_fields(fields, now.get(id).map(|(fields, _, _)| fields)) {
                None => {
                    changed_any = true;
                    // A comment goes with its page.
                    if premise.is_none() && !window && !holder_held {
                        problems.push(format!("{command} {params}: deletes {id}, which it does not hold"));
                    }
                }
                Some(fields) => {
                    let fields: Vec<String> = fields.into_iter().filter(|f| !CONSEQUENCES.contains(&f.as_str())).collect();
                    if fields.is_empty() {
                        continue;
                    }
                    changed_any = true;
                    let holds = premise.and_then(|premise| premise.fields.clone());
                    // Check the supplied output as well as the hold on the value replaced.
                    if command == "comment.edit"
                        && params["id"]
                            .as_str()
                            .and_then(|id| id.strip_prefix("thread:"))
                            .map(kition_pdf_engine::projection::comment_tool_id)
                            .as_deref()
                            == Some(id.as_str())
                        && params.get("body").is_some()
                    {
                        assert_eq!(now[id].0["body"], params["body"]);
                    }
                    let unheld: Vec<&String> = match (premise, &holds) {
                        (None, _) => fields.iter().collect(),
                        (Some(_), None) => Vec::new(),
                        (Some(_), Some(holds)) => {
                            fields.iter().filter(|f| !holds.iter().any(|h| h == *f || h.starts_with(&format!("{f}.")))).collect()
                        }
                    };
                    if !unheld.is_empty() {
                        problems.push(format!("{command} {params}: changes {unheld:?} of {id}, which it does not hold ({holds:?})"));
                    }
                }
            }
        }
        let created: Vec<&String> = now.keys().filter(|id| !was.contains_key(*id)).collect();
        // A write that changes no object writes page content: it holds the page it writes on, or
        // a fact of the content.
        if !changed_any && created.is_empty() && held.content.is_empty() && held.premises.is_empty() {
            problems.push(format!("{command} {params}: changes no object and holds nothing"));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

/// What one write holds, as the independent check writes it down from the handler: for each
/// object (`page:N` for the page at N now, `comment:P/I` for the comment at page P, annotation I,
/// `field:<name>`), the fields held (`*`: the object only, no field), and the content facts by
/// kind. A comment's `id` in the parameters is written by the same name ([`with_ids`]).
type Expected = (&'static str, Value, &'static [(&'static str, &'static [&'static str])], &'static [&'static str]);

/// 41 commands with parameters valid on [`fixture`], each with what its handler (in
/// `kition-pdf-automation`, `lib.rs`, `comments.rs`, `forms.rs`, `links.rs`, `content.rs`,
/// `measure.rs`, `redact.rs`, and the engine edit each makes) resolves and reads, written down
/// from the handler, not from `premises::under`.
fn expected() -> Vec<Expected> {
    const G: &[&str] = &["width", "height", "rotation", "boxes"];
    vec![
        // comments.rs comment.edit: comment_target (the thread's id; no page is named), then each
        // set member. comment.move converts its point through the page's geometry.
        // Every comment write holds the thread it names (`thread:…`): that it is there, and its
        // `resolved` for a write that reads the review state.
        ("comment.edit", json!({ "id": "comment:2/1", "body": "x" }), &[("thread:2/1", &["*"]), ("comment:2/1", &["body", "kind"])], &[]),
        (
            "comment.move",
            json!({ "id": "comment:2/1", "anchor": { "point": { "x": 105, "y": 105 } } }),
            &[("thread:2/1", &["*"]), ("page:2", G), ("comment:2/1", &["frame"])],
            &[],
        ),
        (
            "comment.edit",
            json!({ "id": "comment:1/1", "opacity": 0.5, "width": 2 }),
            &[("thread:1/1", &["*"]), ("comment:1/1", &["opacity", "strokeWidth"])],
            &[],
        ),
        (
            "comment.setReviewState",
            json!({ "id": "comment:1/1", "reviewState": "accepted" }),
            &[("thread:1/1", &["resolved"]), ("comment:1/1", &["reviewState", "frame", "color"])],
            &[],
        ),
        ("comment.mark", json!({ "id": "comment:3/1", "marked": true }), &[("thread:3/1", &["*"]), ("comment:3/1", &["marked", "frame"])], &[]),
        ("comment.lock", json!({ "id": "comment:3/1", "locked": true }), &[("thread:3/1", &["*"]), ("comment:3/1", &["locked"])], &[]),
        ("comment.delete", json!({ "id": "comment:3/1" }), &[("thread:3/1", &["resolved", "comments"]), ("comment:3/1", &["*"])], &["replies"]),
        ("comment.reply", json!({ "id": "comment:2/1", "body": "r" }), &[("thread:2/1", &["*"]), ("comment:2/1", &["frame", "color"])], &[]),
        // comments.rs comment.add: the page, a point converted through its geometry; `find` reads its text.
        ("comment.add", json!({ "page": 2, "kind": "note", "at": [300, 300], "body": "n" }), &[("page:2", G)], &[]),
        ("comment.add", json!({ "page": 1, "kind": "highlight", "find": "Page" }), &[("page:1", G)], &["text"]),
        // forms.rs form.fill: each named field's value (and the check box states showing it).
        (
            "form.fill",
            json!({ "values": { "F2": "x" } }),
            &[("field:F2", &["value", "kind", "maxLength", "actions", "appearance", "align", "name"])],
            &["calculations", "fill-inputs"],
        ),
        ("form.reset", json!({ "fields": ["F1"] }), &[("field:F1", &["value", "default", "widgets", "name"])], &["calculations"]),
        (
            "form.reset",
            json!({}),
            &[
                ("field:F1", &["value", "default", "widgets", "name"]),
                ("field:F2", &["value", "default", "widgets", "name"]),
                ("field:F3", &["value", "default", "widgets", "name"]),
            ],
            &["calculations"],
        ),
        ("form.setProps", json!({ "field": "F3", "label": "t" }), &[("field:F3", &["label", "name"])], &[]),
        ("form.setProps", json!({ "field": "F1", "required": true }), &[("field:F1", &["required", "name"])], &[]),
        ("form.setProps", json!({ "field": "F2", "maxLength": 5 }), &[("field:F2", &["maxLength", "name"])], &[]),
        ("form.deleteField", json!({ "field": "F1" }), &[("field:F1", &["*"])], &[]),
        (
            "form.addField",
            json!({ "page": 1, "kind": "text", "frame": { "x": 72, "y": 400, "width": 228, "height": 24 }, "name": "New" }),
            &[("page:1", G)],
            &["field"],
        ),
        // lib.rs page tools: the pages named by number.
        ("page.rotate", json!({ "pages": [2], "degrees": 90 }), &[("page:2", &["rotation"])], &[]),
        ("page.delete", json!({ "pages": [1] }), &[("page:1", &["*"])], &[]),
        ("page.duplicate", json!({ "pages": [2] }), &[("page:2", &["*"])], &[]),
        ("page.move", json!({ "pages": [3], "to": 1 }), &[("page:3", &["*"]), ("page:1", &["*"])], &[]),
        // lib.rs insert_blank: without a size, the page before's size.
        ("page.insertBlank", json!({ "at": 2 }), &[("page:1", &["*", "width", "height"]), ("page:2", &["*"])], &[]),
        (
            "page.setBox",
            json!({ "pages": [2], "pageBox": "crop", "margins": { "left": 10, "top": 10, "right": 10, "bottom": 10 } }),
            &[("page:2", G)],
            &[],
        ),
        ("page.addText", json!({ "page": 3, "at": [72, 200], "text": "t" }), &[("page:3", G)], &[]),
        ("page.number", json!({ "from": 1, "to": 2, "style": "upperRoman" }), &[("page:1", &["*"]), ("page:2", &["*"]), ("page:3", &["label"])], &[]),
        ("file.setWatermark", json!({ "text": "W", "pages": [1] }), &[("page:1", G)], &[]),
        ("file.setHeaderFooter", json!({ "headerLeft": "H" }), &[("page:1", G), ("page:2", G), ("page:3", G)], &[]),
        // content.rs / links.rs: items of a page by index, no id: the page and the entry.
        ("content.set", json!({ "page": 1, "index": 1, "text": "y" }), &[("page:1", &["*"])], &["entry"]),
        ("content.delete", json!({ "page": 2, "index": 1 }), &[("page:2", &["*"])], &["entry"]),
        (
            "link.edit",
            json!({ "page": 1, "index": 4, "url": "https://example.com/z" }),
            &[("page:1", &["*"]), ("link:1/4", &["url", "toPage", "other"]), ("comment:1/1", &["*"])],
            &[],
        ),
        ("link.delete", json!({ "page": 2, "index": 4 }), &[("page:2", &["*"]), ("link:2/4", &["*"]), ("comment:2/1", &["*"])], &[]),
        (
            "link.add",
            json!({ "page": 1, "frame": { "x": 1, "y": 1, "width": 19, "height": 19 }, "toPage": 2 }),
            &[("page:1", G), ("page:2", &["*"])],
            &[],
        ),
        ("bookmark.add", json!({ "page": 1, "title": "New", "position": 1 }), &[("page:1", &["*"]), ("bookmark:1", &["*"])], &[]),
        ("measure.distance", json!({ "page": 2, "points": [[10, 10], [50, 50]] }), &[("page:2", G)], &["viewports"]),
        ("redaction.mark", json!({ "page": 1, "frame": { "x": 10, "y": 10, "width": 40, "height": 40 } }), &[("page:1", G)], &["covered"]),
        ("redaction.mark", json!({ "find": "Page" }), &[("page:1", &["*"]), ("page:2", &["*"]), ("page:3", &["*"])], &["text"]),
        ("ocr.recognize", json!({ "pages": [2] }), &[("page:2", &["*"])], &["ocr-inputs"]),
        // Writes over the whole document.
        ("file.setInitialView", json!({ "layout": "single" }), &[], &["view"]),
        ("redaction.apply", json!({}), &[], &["redaction-inputs"]),
    ]
}

/// `under` in the words of [`Expected`].
fn as_expected(held: &Under, objects: &kition_pdf_engine::projection::Projection) -> (BTreeMap<String, BTreeSet<String>>, BTreeSet<String>) {
    use kition_pdf_engine::projection::page_tool_id;
    let name_of = |id: &str| -> String {
        for (number, page) in objects.pages.iter().enumerate() {
            if page_tool_id(&page.id) == id {
                return format!("page:{}", number + 1);
            }
            if let Some(comment) = page.comments.iter().find(|comment| kition_pdf_engine::projection::comment_tool_id(&comment.id) == id) {
                return format!("comment:{}/{}", number + 1, comment.index);
            }
            if let Some(comment) = page.comments.iter().find(|comment| kition_pdf_engine::projection::thread_tool_id(&comment.id) == id) {
                return format!("thread:{}/{}", number + 1, comment.index);
            }
            if let Some(link) = page.links.iter().find(|link| kition_pdf_engine::projection::link_tool_id(&link.id) == id) {
                return format!("link:{}/{}", number + 1, link.index);
            }
        }
        if let Some(field) = objects.fields.iter().find(|field| kition_pdf_engine::projection::field_tool_id(&field.id) == id) {
            return format!("field:{}", field.name);
        }
        for bookmark in objects.all_bookmarks() {
            if kition_pdf_engine::projection::bookmark_tool_id(&bookmark.id) == id {
                return format!("bookmark:{}", bookmark.path.iter().map(|p| (p + 1).to_string()).collect::<Vec<_>>().join("/"));
            }
        }
        id.to_owned()
    };
    let mut holds: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for premise in &held.premises {
        let entry = holds.entry(name_of(premise.id.as_str().unwrap_or_default())).or_default();
        match &premise.fields {
            Some(fields) if fields.is_empty() => {
                entry.insert("*".into());
            }
            Some(fields) => entry.extend(fields.iter().map(|f| f.split('.').next().unwrap_or_default().to_owned())),
            None => {
                entry.insert("all fields".into());
            }
        }
    }
    let kinds = held
        .content
        .iter()
        .flat_map(|content| content.region["facts"].as_array().cloned().unwrap_or_default())
        .filter_map(|fact| fact[0].as_str().map(str::to_owned))
        .collect();
    (holds, kinds)
}

/// The independent check (item 2): 30 of [`expected`] drawn with the seed, each compared with
/// what `premises::under` declares. Prints the error rate; fails above 5 %.
#[test]
fn an_independent_seeded_check_of_thirty_declarations() {
    let doc = fixture();
    let objects = doc.objects();
    let mut wrong = Vec::new();
    let sample: Vec<Expected> = shuffled(expected()).into_iter().take(30).collect();
    for (command, params, holds, kinds) in &sample {
        let params = &with_ids(params, &objects);
        let (got, got_kinds) = as_expected(&under(command, params, &objects), &objects);
        let want: BTreeMap<String, BTreeSet<String>> =
            holds.iter().map(|(id, fields)| ((*id).to_owned(), fields.iter().map(|f| (*f).to_owned()).collect())).collect();
        let want_kinds: BTreeSet<String> = kinds.iter().map(|k| (*k).to_owned()).collect();
        let ok = got == want && got_kinds == want_kinds;
        println!("check {command} {params}: {}", if ok { "agrees" } else { "differs" });
        if !ok {
            wrong.push(format!("{command} {params}: expected {want:?} {want_kinds:?}, declared {got:?} {got_kinds:?}"));
        }
    }
    let rate = wrong.len() as f64 / sample.len() as f64;
    println!("independent check: {} of {} differ ({:.1} %)", wrong.len(), sample.len(), rate * 100.0);
    assert!(rate <= 0.05, "{wrong:#?}");
}

/// SDK defect (kition-sdk 1b9d5ec): with `derived.state.premiseOnly: true`, a content premise on
/// `~state` is refused `unknown` ("Another program renumbered objects") after any outside reread,
/// even an unrelated one (reproduction: set it to `true` in `kdm-model/model/schema.json` and run
/// `bindings/headless/tests/premises.rs`: `document_settings_hold_the_whole_document`,
/// `links_hold_the_link_at_the_index`, `content_items_hold_the_item_at_the_index` and
/// `bookmarks_hold_the_parents_children` fail with `unknown` where they apply or refuse
/// `changed`). Until the SDK keeps private facts across rereads, `~state` stays public: it shows in
/// receipts and `others`. This test pins that choice.
#[test]
fn waiting_for_sdk_state_stays_public_until_private_facts_hold_across_rereads() {
    use kition_kit::session::KitModel;
    let schema = kdm_model::PdfModel::schema();
    assert!(!schema.types["Pdf"].derived["state"].premise_only);
}
