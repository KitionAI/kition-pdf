//! The premise guard and receipts when the PDF itself changes:
//! a colleague's program (this kit's engine, its own instance, sharing nothing with the server
//! under test) opens the file, edits it and saves it back between the agent's observation and its
//! write; the server sees only a changed file. The agent works through the kits' MCP server's
//! tools on the `kition-pdf` executable.
//!
//! The kit's model is one `Pdf` object, so `others` names `pdf` (its `base`, `epoch` and `~state`)
//! for any change of the file, and every refusal is `changed` or `unknown`: the kit's facts tell
//! the guard whether the change touched what the write rests on (`premises.rs`), not where an
//! object went.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use std::collections::BTreeMap;

use common::*;
use kition_kit::KitDocument;
use kition_kits::tools::{CallOptions, Guard};
use serde_json::{Value, json};

const CHANGED: Want = Want::Refused("changed");

fn comment_id(f: &Fixture, page: u64) -> Value {
    read_on_disk(&f.file(), "comment.list", json!({ "page": page }))["threads"][0]["id"].clone()
}

fn contents_on_disk(f: &Fixture, page: u64) -> Value {
    read_on_disk(&f.file(), "comment.list", json!({ "page": page }))["threads"][0]["comments"][0]["body"].clone()
}

/// `comment.move` of page `page`'s first thread by (dx, dy): its anchor point is the top-left of
/// its frame now, moved by that much.
fn move_by(f: &Fixture, page: u64, dx: f64, dy: f64) -> Value {
    let thread = read_on_disk(&f.file(), "comment.list", json!({ "page": page }))["threads"][0].clone();
    let frame = &thread["frame"];
    json!({ "id": thread["id"], "anchor": { "point": { "x": frame["x"].as_f64().unwrap() + dx, "y": frame["y"].as_f64().unwrap() + dy } } })
}

// ---- Scenarios ----

/// 1. An unrelated change applies; `others` names the `Pdf` object, with `~state`.
#[tokio::test(flavor = "multi_thread")]
async fn an_unrelated_change_applies_and_others_names_the_document() {
    let f = Fixture::new(3);
    let ran = case(
        &f,
        &[("comment.edit", json!({ "id": comment_id(&f, 3), "body": "theirs" }))],
        step("comment.edit", json!({ "id": comment_id(&f, 1), "body": "mine" })),
        Want::Applies,
    )
    .await;
    let others = &ran["others"];
    assert_eq!(others["by"], json!(["outside"]), "{ran}");
    // The comment the colleague changed, by its id (`comment:<id>`), the thread it starts, whose
    // comment it is (KitModel M23, `thread:<id>`), and the document object (its base and epoch, and `~state`: see
    // `waiting_for_sdk_a_private_content_fact_holds_after_an_outside_reread`).
    // `others` lists them in the order of their ids, and a comment's id is random.
    let mut changed: Vec<&str> = others["changed"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    let theirs = read_on_disk(&f.file(), "comment.list", json!({ "page": 3 }))["threads"][0]["id"].clone();
    let thread = theirs.as_str().unwrap().to_owned();
    let annotation = thread.replacen("thread:", "comment:", 1);
    let mut want = vec![annotation.as_str(), thread.as_str(), "pdf"];
    changed.sort_unstable();
    want.sort_unstable();
    assert_eq!(changed, want, "{others}");
    // Its text (and its modification date, when the clock moved on a second).
    assert!(others["changed"][0]["fields"].as_array().unwrap().contains(&json!("body")), "{others}");
    println!("s1: others for one unrelated comment edit: {} bytes", others.to_string().len());
    assert_eq!(contents_on_disk(&f, 1), json!("mine"));
    assert_eq!(contents_on_disk(&f, 3), json!("theirs"));
    f.shutdown().await;
}

/// 2. The same member of the target: refused `changed`, nothing written; the retry applies.
#[tokio::test(flavor = "multi_thread")]
async fn the_same_member_is_refused_and_the_retry_applies() {
    let f = Fixture::new(3);
    let id = comment_id(&f, 2);
    let mine = step("comment.edit", json!({ "id": id, "body": "mine" }));
    let refused = case(&f, &[("comment.edit", json!({ "id": id, "body": "theirs" }))], mine.clone(), CHANGED).await;
    println!("s2: refused: {} bytes", refused.to_string().len());
    assert_eq!(contents_on_disk(&f, 2), json!("theirs"));
    case(&f, &[], mine, Want::Applies).await;
    assert_eq!(contents_on_disk(&f, 2), json!("mine"));
    f.shutdown().await;
}

/// 3. The target deleted: a write by id is refused (`changed`: the kit cannot say `deleted`).
#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_target_refuses_the_write_by_id() {
    let f = Fixture::new(3);
    let id = comment_id(&f, 2);
    // The thread the write names (`thread:…`) and its first comment (`comment:…`), both deleted.
    case(&f, &[("comment.delete", json!({ "id": id }))], step("comment.edit", json!({ "id": id, "body": "mine" })), Want::Refused("deleted+deleted"))
        .await;
    f.shutdown().await;
}

/// The comments' texts on the page with id `page` in the file now.
fn notes_on(f: &Fixture, page: &str) -> Vec<String> {
    let mut doc = on_disk(&f.file());
    let number = doc.objects().pages.iter().position(|view| format!("page:{}", view.id) == page).unwrap() + 1;
    let listed = doc.execute("comment.list", json!({ "page": number })).unwrap();
    listed["threads"].as_array().unwrap().iter().filter_map(|thread| thread["comments"][0]["body"].as_str().map(str::to_owned)).collect()
}

/// The id of page `n` (from 1) in the file now.
fn page_id(f: &Fixture, n: usize) -> String {
    format!("page:{}", on_disk(&f.file()).objects().pages[n - 1].id)
}

/// 4. A page inserted before the page a write names (a comment at a point of it), 5. or after it:
/// the write names the page by its id, so it applies to that page wherever it is now. (By page
/// number the first was refused `relocated`.)
#[tokio::test(flavor = "multi_thread")]
async fn a_page_inserted_before_or_after_applies_on_the_named_page() {
    let f = Fixture::new(3);
    let mine = step("comment.add", json!({ "page": 2, "kind": "note", "at": [200, 200], "body": "mine" }));
    let page2 = page_id(&f, 2);
    case(&f, &[("page.insertBlank", json!({ "at": 2 }))], mine.clone(), Want::Applies).await;
    assert!(notes_on(&f, &page2).contains(&"mine".to_owned()), "the note is on the page the agent named, now the third");
    case(
        &f,
        &[("page.insertBlank", json!({ "at": 4 }))],
        step("comment.add", json!({ "page": 3, "kind": "note", "at": [200, 200], "body": "mine" })),
        Want::Applies,
    )
    .await;
    f.shutdown().await;
}

/// 6. The target comment moved: a write by id that sets its text applies (it does not rest on
/// where the comment is); a write at a point of a page that moved applies too, on that page (by
/// page number it was refused `relocated`).
#[tokio::test(flavor = "multi_thread")]
async fn a_moved_comment_and_a_write_by_point() {
    let f = Fixture::new(3);
    case(
        &f,
        &[("comment.move", move_by(&f, 2, 400.0, 400.0))],
        step("comment.edit", json!({ "id": comment_id(&f, 2), "body": "mine" })),
        Want::Applies,
    )
    .await;
    let at = step("comment.add", json!({ "page": 2, "kind": "note", "at": [200, 200], "body": "at a point" }));
    case(&f, &[("comment.move", move_by(&f, 2, 200.0, 200.0))], at.clone(), Want::Applies).await;
    let page2 = page_id(&f, 2);
    case(&f, &[("page.move", json!({ "pages": [2], "to": 3 }))], at, Want::Applies).await;
    assert_eq!(notes_on(&f, &page2).iter().filter(|body| *body == "at a point").count(), 2, "both notes are on the page the agent named");
    f.shutdown().await;
}

/// 7. The page holding the target moved ("parent moved"): by id the write follows the comment,
/// and a comment at a point of a page follows the page it names by id (by page number it was
/// refused `relocated`).
#[tokio::test(flavor = "multi_thread")]
async fn the_page_holding_the_target_moved() {
    let f = Fixture::new(3);
    let id = comment_id(&f, 2);
    case(&f, &[("page.move", json!({ "pages": [2], "to": 3 }))], step("comment.edit", json!({ "id": id, "body": "by id" })), Want::Applies).await;
    let id3 = comment_id(&f, 3);
    assert_eq!(id3, id, "the comment is on page 3 now");
    let page2 = page_id(&f, 2);
    case(
        &f,
        &[("page.move", json!({ "pages": [3], "to": 1 }))],
        step("comment.add", json!({ "page": 2, "kind": "note", "at": [200, 200], "body": "by page" })),
        Want::Applies,
    )
    .await;
    assert!(notes_on(&f, &page2).contains(&"by page".to_owned()), "the note is on the page the agent named, now the third");
    f.shutdown().await;
}

/// 8. Two fields swap names: a fill by name is refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_name_swap_refuses_a_fill_by_name() {
    let f = Fixture::new(3);
    let swap = [
        ("form.setProps", json!({ "field": "F1", "name": "Tmp" })),
        ("form.setProps", json!({ "field": "F2", "name": "F1" })),
        ("form.setProps", json!({ "field": "Tmp", "name": "F2" })),
    ];
    // The fields keep their ids (stored in them): `F1` names the other field now, whose
    // name changed.
    case(&f, &swap, step("form.fill", json!({ "values": { "F1": "mine" } })), CHANGED).await;
    f.shutdown().await;
}

/// 9. The name renamed away: refused; another field's rename applies.
#[tokio::test(flavor = "multi_thread")]
async fn a_rename_away_refuses_a_write_by_that_name() {
    let f = Fixture::new(3);
    case(&f, &[("form.setProps", json!({ "field": "F3", "name": "G3" }))], step("form.fill", json!({ "values": { "F2": "mine" } })), Want::Applies)
        .await;
    case(&f, &[("form.setProps", json!({ "field": "F2", "name": "G2" }))], step("form.fill", json!({ "values": { "F2": "mine" } })), CHANGED).await;
    f.shutdown().await;
}

/// 10. `epoch` refuses an unrelated change, `premise` applies it, `off` applies even a related one.
#[tokio::test(flavor = "multi_thread")]
async fn epoch_premise_and_off() {
    let unrelated = |f: &Fixture| [("comment.edit", json!({ "id": comment_id(f, 3), "body": "theirs" }))];
    let related = |f: &Fixture| [("comment.edit", json!({ "id": comment_id(f, 1), "body": "theirs" }))];
    let mine = |f: &Fixture| step("comment.edit", json!({ "id": comment_id(f, 1), "body": "mine" }));
    let epoch = Fixture::from_bytes(&fixture(3), CallOptions { guard: Guard::Epoch, ..CallOptions::default() });
    let refused = case(&epoch, &unrelated(&epoch), mine(&epoch), CHANGED).await;
    println!("s10: epoch refuses: {}", refused["error"]["message"]);
    epoch.shutdown().await;
    let premise = Fixture::new(3);
    case(&premise, &unrelated(&premise), mine(&premise), Want::Applies).await;
    premise.shutdown().await;
    let off = Fixture::from_bytes(&fixture(3), CallOptions { guard: Guard::Off, ..CallOptions::default() });
    case(&off, &related(&off), mine(&off), Want::Applies).await;
    assert_eq!(contents_on_disk(&off, 1), json!("mine"), "off: the write applied over the colleague's");
    off.shutdown().await;
}

/// 11. A program that writes the file anew and numbers its objects again. Page 1 of the fixture
/// is the blank page the file was made with: no stored id, named by its object number, which
/// the rewrite changed, so a write naming it (a comment at a point of it) is refused `unknown`,
/// never a write to another page. Page 2 is a page the kit made (an id in its private data) and its
/// comment has a `/NM`: both survive the rewrite, so a write by the comment's id applies, to the
/// same comment.
#[tokio::test(flavor = "multi_thread")]
async fn a_renumbering_rewrite_refuses_unknown() {
    let f = Fixture::new(3);
    let id = comment_id(&f, 2);
    let (_, basis) = f.inspect().await;
    let page1 = format!("page:{}", on_disk(&f.file()).objects().pages[0].id);
    renumber(&f.file());
    let before = std::fs::read(f.file()).unwrap();
    let on_page_1 = step("comment.add", json!({ "page": 1, "kind": "note", "at": [200, 200], "body": "mine" }));
    let refused = f.refused("run", json!({ "basis": basis, "steps": [on_page_1.clone()] })).await;
    // The agent names page 1 by the id it observed, its object number: unprovable now.
    assert_eq!(reasons(&refused), "unknown", "{refused}");
    assert!(refused["conflicts"].as_array().unwrap().iter().all(|c| c["id"] == json!(page1)), "{refused}");
    assert_eq!(std::fs::read(f.file()).unwrap(), before);
    f.ok("run", json!({ "basis": basis, "steps": [step("comment.edit", json!({ "id": id, "body": "mine" }))] })).await;
    assert_eq!(comment_id(&f, 2), id, "the same comment");
    assert_eq!(contents_on_disk(&f, 2), json!("mine"));
    let (_, basis) = f.inspect().await;
    f.ok("run", json!({ "basis": basis, "steps": [on_page_1] })).await;
    f.shutdown().await;
}

/// Writes the file anew, as a program that saves in full does: every object numbered again in
/// the order a traversal from the catalogue reaches it; some numbers coincide with the old ones
/// (the catalogue's), others name other objects now.
fn renumber(file: &std::path::Path) {
    let at = std::fs::metadata(file).unwrap().modified().unwrap();
    let doc = kition_pdf_cos::Document::open(std::sync::Arc::new(std::fs::read(file).unwrap())).unwrap();
    let bytes = kition_pdf_cos::write_full(&doc, &kition_pdf_cos::SaveOptions::default()).unwrap();
    let written = kition_pdf_cos::Document::open(std::sync::Arc::new(bytes.clone())).unwrap();
    assert_ne!(kition_pdf_organize::pages(&written).unwrap(), kition_pdf_organize::pages(&doc).unwrap(), "the pages have other numbers");
    std::fs::write(file, bytes).unwrap();
    std::fs::File::options().write(true).open(file).unwrap().set_modified(at - std::time::Duration::from_secs(3600)).unwrap();
}

// ---- Tables ----

/// 50 rounds of an unrelated change: `premise` must refuse none, `epoch` all.
#[tokio::test(flavor = "multi_thread")]
async fn table_fifty_unrelated_rounds() {
    let mut refused = BTreeMap::new();
    for (name, guard) in [("premise", Guard::Premise), ("epoch", Guard::Epoch)] {
        let f = Fixture::from_bytes(&fixture(4), CallOptions { guard, ..CallOptions::default() });
        let (id1, id3) = (comment_id(&f, 1), comment_id(&f, 3));
        let mut count = 0;
        for round in 0..50u64 {
            let (_, basis) = f.inspect().await;
            let theirs = match round % 4 {
                0 => ("comment.edit", json!({ "id": id3, "body": format!("theirs {round}") })),
                1 => ("form.fill", json!({ "values": { "F4": format!("theirs {round}") } })),
                2 => ("page.rotate", json!({ "pages": [4], "degrees": 90 })),
                _ => ("comment.add", json!({ "page": 2, "kind": "note", "at": [300, 300], "body": format!("theirs {round}") })),
            };
            f.colleague(&[theirs]);
            let answer = f
                .call("run", json!({ "basis": basis, "steps": [step("comment.edit", json!({ "id": id1, "body": format!("mine {round}") }))] }))
                .await;
            if answer.is_err() {
                count += 1;
            }
        }
        refused.insert(name, count);
        f.shutdown().await;
    }
    println!("50 unrelated rounds, refused: premise {}/50, epoch {}/50", refused["premise"], refused["epoch"]);
    assert_eq!(refused["premise"], 0);
    assert_eq!(refused["epoch"], 50);
}

/// The colleague's change kinds of the mixed table (on a 4-page fixture; the agent's writes are
/// about page 2, its comment and field `F2`).
const KINDS: &[&str] = &[
    "C1 target comment's text",
    "C2 another page's comment text",
    "C3 F2's value",
    "C4 F3's value",
    "C5 page inserted before page 2",
    "C6 page inserted at the end",
    "C7 page 2 rotated",
    "C8 page 4 rotated",
    "C9 target comment deleted",
    "C10 page 2 moved to the end",
    "C11 F2 renamed G2",
    "C12 target comment's colour",
];

/// Kind `kind` of [`KINDS`] as the colleague's steps; `id` is page 2's comment, `other` page 3's.
fn kind_steps(kind: usize, id: &Value, other: &Value) -> Vec<(&'static str, Value)> {
    match kind {
        0 => vec![("comment.edit", json!({ "id": id, "body": "theirs" }))],
        1 => vec![("comment.edit", json!({ "id": other, "body": "theirs" }))],
        2 => vec![("form.fill", json!({ "values": { "F2": "theirs" } }))],
        3 => vec![("form.fill", json!({ "values": { "F3": "theirs" } }))],
        4 => vec![("page.insertBlank", json!({ "at": 1 }))],
        5 => vec![("page.insertBlank", json!({ "at": 5 }))],
        6 => vec![("page.rotate", json!({ "pages": [2], "degrees": 90 }))],
        7 => vec![("page.rotate", json!({ "pages": [4], "degrees": 90 }))],
        8 => vec![("comment.delete", json!({ "id": id }))],
        9 => vec![("page.move", json!({ "pages": [2], "to": 4 }))],
        10 => vec![("form.setProps", json!({ "field": "F2", "name": "G2" }))],
        _ => vec![("comment.edit", json!({ "id": id, "color": { "rgb": "#0078D6" } }))],
    }
}

/// The write forms of the mixed table, and the rule that says which change kinds make a refusal
/// necessary, written down before the table first ran:
///
/// - W1 by id, `comment.edit {id, body}`: the comment's text changed or it is gone.
///   Not its page's moves, other pages, fields, its colour.
/// - W2 by name, `form.fill {F2}`: F2's value changed or no field is named F2 now.
/// - W3 by id, `comment.edit {id, body}` with the id of the comment that was first on page 2 when
///   the agent looked (comment threads have no other address since `KitCommon 1.0`; this form was
///   `comment.edit {page: 2, index: 1}`, by index): as W1.
/// - W4 by point, `comment.add {page: 2, at}`: page 2 names another page or its geometry
///   changed. Not the comments on it.
/// - W5 structural, `page.delete {pages: [2]}`: page 2 names another page. Not what is
///   on the page.
const FORMS: &[(&str, &[usize])] =
    &[("W1 by id", &[0, 8]), ("W2 by name", &[2, 10]), ("W3 by id, as read", &[0, 8]), ("W4 by point", &[6]), ("W5 structural", &[])];

fn form_step(form: usize, id: &Value) -> Value {
    match form {
        0 => step("comment.edit", json!({ "id": id, "body": "mine" })),
        1 => step("form.fill", json!({ "values": { "F2": "mine" } })),
        2 => step("comment.edit", json!({ "id": id, "body": "mine" })),
        3 => step("comment.add", json!({ "page": 2, "kind": "note", "at": [200, 200], "body": "mine" })),
        _ => step("page.delete", json!({ "pages": [2] })),
    }
}

fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[tokio::test(flavor = "multi_thread")]
async fn table_mixed_seeded() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut cells: BTreeMap<(usize, usize), Vec<&str>> = BTreeMap::new();
    let mut totals: BTreeMap<&str, usize> = BTreeMap::new();
    let bytes = fixture(4);
    let mut lines = Vec::new();
    for round in 0..50 {
        let kind = usize::try_from(next(&mut seed) % KINDS.len() as u64).unwrap();
        let form = usize::try_from(next(&mut seed) % FORMS.len() as u64).unwrap();
        let f = Fixture::from_bytes(&bytes, CallOptions::default());
        let (id, other) = (comment_id(&f, 2), comment_id(&f, 3));
        let (_, basis) = f.inspect().await;
        f.colleague(&kind_steps(kind, &id, &other));
        let before = std::fs::read(f.file()).unwrap();
        let answer = f.call("run", json!({ "basis": basis, "steps": [form_step(form, &id)] })).await;
        let necessary = FORMS[form].1.contains(&kind);
        let class = match answer {
            Ok(_) if necessary => "applied wrongly",
            Ok(_) => "applied",
            Err(error) if error["error"]["code"] == "conflict" => {
                assert_eq!(std::fs::read(f.file()).unwrap(), before, "a refusal wrote nothing");
                if necessary { "refused necessary" } else { "refused false" }
            }
            Err(_) => "failed at kit",
        };
        lines.push(format!("round {round:2}: {} x {}: {class}", FORMS[form].0, KINDS[kind]));
        cells.entry((form, kind)).or_default().push(class);
        *totals.entry(class).or_default() += 1;
        f.shutdown().await;
    }
    for line in &lines {
        println!("{line}");
    }
    println!("mixed table totals: {totals:?}");
    for ((form, kind), classes) in &cells {
        println!("cell {} x {}: {classes:?}", FORMS[*form].0, KINDS[*kind]);
    }
    assert_eq!(totals.get("applied wrongly"), None, "{totals:?}");
    assert_eq!(totals.get("refused false"), None, "{totals:?}");
}

/// What each cell of the full table must answer, written down before its first run:
/// `A` applies, else the refusal's reasons. Rows are the forms W1-W5, columns the kinds C1-C12.
///
/// - W1 by id (`comment.edit {id, body}`): its text `changed`, gone `deleted`.
/// - W2 by name (`form.fill {F2}`): its value `changed`; renamed `changed` (the name's
///   fact: see `a_rename_by_another_program_refuses_by_tool_id`).
/// - W3 by id, as read (`comment.edit {id}`, the id of page 2's first comment; it was by index,
///   `{page: 2, index: 1}`, which comment threads no longer take): as W1.
/// - W4 by point (`comment.add` on page 2, named by its id): page 2 rotated `changed`; a page
///   put before it or page 2 moved applies on page 2 (it was `relocated` by page number).
/// - W5 structural (`page.delete` of page 2, by its id): a page put before it or page 2 moved
///   applies to page 2 (it was `relocated` by page number).
const FULL: [[&str; 12]; 5] = [
    ["changed", "A", "A", "A", "A", "A", "A", "A", "deleted", "A", "A", "A"],
    ["A", "A", "changed", "A", "A", "A", "A", "A", "A", "A", "changed", "A"],
    ["changed", "A", "A", "A", "A", "A", "A", "A", "deleted", "A", "A", "A"],
    ["A", "A", "A", "A", "A", "A", "changed", "A", "A", "A", "A", "A"],
    ["A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A"],
];

/// Every form x kind of the mixed table once (60 cells), deterministic: the seeded table never
/// drew W1 x C1, W1 x C9 or C2.
#[tokio::test(flavor = "multi_thread")]
async fn table_every_form_and_kind_once() {
    let bytes = fixture(4);
    let mut lines = Vec::new();
    let mut totals: BTreeMap<&str, usize> = BTreeMap::new();
    for (form, row) in FULL.iter().enumerate() {
        for (kind, want) in row.iter().enumerate() {
            let f = Fixture::from_bytes(&bytes, CallOptions::default());
            let (id, other) = (comment_id(&f, 2), comment_id(&f, 3));
            let (_, basis) = f.inspect().await;
            f.colleague(&kind_steps(kind, &id, &other));
            let before = std::fs::read(f.file()).unwrap();
            let answer = f.call("run", json!({ "basis": basis, "steps": [form_step(form, &id)] })).await;
            let got = match &answer {
                Ok(_) => "A".to_owned(),
                Err(error) if error["error"]["code"] == "conflict" => {
                    assert_eq!(std::fs::read(f.file()).unwrap(), before, "a refusal wrote nothing");
                    reasons(error)
                }
                Err(error) => format!("failed: {}", error["error"]["message"]),
            };
            let necessary = FORMS[form].1.contains(&kind);
            let class = match (got == "A", necessary) {
                (true, true) => "applied wrongly",
                (true, false) => "applied",
                (false, true) if got.starts_with("failed") => "failed at kit",
                (false, true) => "refused necessary",
                (false, false) => "refused false",
            };
            *totals.entry(class).or_default() += 1;
            // Reasons compare as a set: a page moved away refuses `relocated` for it and for the
            // page now at its number (`relocated+relocated`).
            let set = |reasons: &str| reasons.split('+').map(str::to_owned).collect::<std::collections::BTreeSet<String>>();
            let mark = if set(&got) == set(want) { "as written" } else { "DIFFERS" };
            lines.push(format!("{} x {}: {got} ({class}; written {want}: {mark})", FORMS[form].0, KINDS[kind]));
            f.shutdown().await;
        }
    }
    for line in &lines {
        println!("full: {line}");
    }
    println!("full table totals: {totals:?}");
    let differs: Vec<&String> = lines.iter().filter(|line| line.ends_with("DIFFERS)")).collect();
    assert!(differs.is_empty(), "{differs:#?}");
    assert_eq!(totals.get("applied wrongly"), None, "{totals:?}");
    assert_eq!(totals.get("refused false"), None, "{totals:?}");
}

/// The kinds of the extended table: the twelve above and four more.
const KINDS2: &[&str] = &[
    "C1 target comment's text",
    "C2 another page's comment text",
    "C3 F2's value",
    "C4 F3's value",
    "C5 page inserted before page 2",
    "C6 page inserted at the end",
    "C7 page 2 rotated",
    "C8 page 4 rotated",
    "C9 target comment deleted",
    "C10 page 2 moved to the end",
    "C11 F2 renamed G2",
    "C12 target comment's colour",
    "C13 page 2's link retargeted",
    "C14 bookmark B2 moved to the end",
    "C15 the text under the rectangle edited",
    "C16 a document property set",
];

/// The extended table's forms: W1-W5 above and five that address by place what has no id of its
/// own, or rest on less than the whole document now.
///
/// - W6 bookmark by index, `bookmark.add {page: 2, parent: [2]}`: page 2 names another page (C5,
///   C10) or `[2]` another bookmark.
/// - W7 link by index, `link.edit {page: 2, index}` setting its address: page 2 names another
///   page, the index another annotation (C9: the comment and its pop-up before it went), or
///   the link's action changed.
/// - W8 content item by index, `content.set {page: 2, index: 1, text}`: page 2 names another
///   page or the item changed.
/// - W9 rectangle over content, `redaction.mark {page: 2, rect}` over `Page 2`: page 2 names another
///   page, its geometry changed or the content under the rectangle did.
/// - W10 a document setting, `file.setInitialView {layout}`: the setting changed.
const FORMS2: &[(&str, &[usize])] = &[
    ("W1 by id", &[0, 8]),
    ("W2 by name", &[2, 10]),
    ("W3 by id, as read", &[0, 8]),
    ("W4 by point", &[6]),
    ("W5 structural", &[]),
    ("W6 bookmark under B2, by ids", &[]),
    ("W7 link by id", &[12]),
    ("W8 content item by its id", &[14]),
    ("W9 rectangle over content", &[6, 14]),
    ("W10 document setting", &[15]),
];

/// The 4-page fixture with a link on every page.
fn fixture_with_links() -> Vec<u8> {
    let mut doc = fixture_doc(4);
    for n in 1..=4 {
        doc.execute(
            "link.add",
            json!({ "page": n, "frame": { "x": 100, "y": 300, "width": 100, "height": 20 }, "url": format!("https://example.com/{n}") }),
        )
        .unwrap();
    }
    doc.save(None).unwrap()
}

/// Page `page`'s link's place in `/Annots`, as `link.list` numbers it.
fn link_index(f: &Fixture, page: u64) -> Value {
    read_on_disk(&f.file(), "link.list", json!({}))["links"].as_array().unwrap().iter().find(|l| l["page"] == page).unwrap()["index"].clone()
}

/// Kind `kind` of [`KINDS2`] done by the colleague.
fn colleague2(f: &Fixture, kind: usize, id: &Value, other: &Value, link: &Value) {
    match kind {
        12 => {
            f.colleague(&[("link.edit", json!({ "page": 2, "index": link, "toPage": 3 }))]);
        }
        13 => {
            // The kit has no command that moves a bookmark: another program moves it (the
            // engine's outline edit on the file, saved incrementally).
            let at = std::fs::metadata(f.file()).unwrap().modified().unwrap();
            let mut doc = kition_pdf_cos::Document::open(std::sync::Arc::new(std::fs::read(f.file()).unwrap())).unwrap();
            kition_pdf_organize::move_bookmark(&mut doc, &[1], &[], usize::MAX).unwrap();
            std::fs::write(f.file(), kition_pdf_cos::write_incremental(&doc, &kition_pdf_cos::SaveOptions::default()).unwrap()).unwrap();
            std::fs::File::options().write(true).open(f.file()).unwrap().set_modified(at - std::time::Duration::from_secs(3600)).unwrap();
        }
        14 => {
            f.colleague(&[("content.set", json!({ "page": 2, "index": 1, "text": "Theirs 2" }))]);
        }
        15 => {
            f.colleague(&[("file.setInitialView", json!({ "layout": "twoUp" }))]);
        }
        _ => {
            f.colleague(&kind_steps(kind, id, other));
        }
    }
}

fn form_step2(form: usize, id: &Value, link: &Value) -> Value {
    match form {
        5 => step("bookmark.add", json!({ "page": 2, "title": "Mine", "parent": [2] })),
        6 => step("link.edit", json!({ "page": 2, "index": link, "url": "https://example.com/mine" })),
        7 => step("content.set", json!({ "page": 2, "index": 1, "text": "Mine 2" })),
        8 => step("redaction.mark", json!({ "page": 2, "frame": { "x": 60, "y": 50, "width": 140, "height": 40 } })),
        9 => step("file.setInitialView", json!({ "layout": "single" })),
        _ => form_step(form, id),
    }
}

/// What each cell of the extended table must answer, written down before its first run:
/// `A` applies, else the refusal's reasons (as a set). Rows W1-W10, columns C1-C16.
/// Pages, links, bookmarks and the page of a content item are named by id: a page put before
/// page 2 (C5), page 2 moved (C10), the comment before the link deleted (C9) or bookmark B2 moved
/// (C14) leave the named objects what they were, so those writes apply (they were `relocated`
/// when named by number, index or path).
const FULL2: [[&str; 16]; 10] = [
    ["changed", "A", "A", "A", "A", "A", "A", "A", "deleted", "A", "A", "A", "A", "A", "A", "A"],
    ["A", "A", "changed", "A", "A", "A", "A", "A", "A", "A", "changed", "A", "A", "A", "A", "A"],
    ["changed", "A", "A", "A", "A", "A", "A", "A", "deleted", "A", "A", "A", "A", "A", "A", "A"],
    ["A", "A", "A", "A", "A", "A", "changed", "A", "A", "A", "A", "A", "A", "A", "A", "A"],
    ["A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A"],
    ["A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A"],
    ["A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "changed", "A", "A", "A"],
    ["A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "changed", "A"],
    ["A", "A", "A", "A", "A", "A", "changed", "A", "A", "A", "A", "A", "A", "A", "changed", "A"],
    ["A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "A", "changed"],
];

/// Every form x kind of the extended table once (160 cells), deterministic.
#[tokio::test(flavor = "multi_thread")]
async fn table_every_form_and_kind_extended() {
    let bytes = fixture_with_links();
    let mut lines = Vec::new();
    let mut totals: BTreeMap<&str, usize> = BTreeMap::new();
    for (form, row) in FULL2.iter().enumerate() {
        for (kind, want) in row.iter().enumerate() {
            let f = Fixture::from_bytes(&bytes, CallOptions::default());
            let (id, other) = (comment_id(&f, 2), comment_id(&f, 3));
            let link = link_index(&f, 2);
            let (_, basis) = f.inspect().await;
            colleague2(&f, kind, &id, &other, &link);
            let before = std::fs::read(f.file()).unwrap();
            let answer = f.call("run", json!({ "basis": basis, "steps": [form_step2(form, &id, &link)] })).await;
            let got = match &answer {
                Ok(_) => "A".to_owned(),
                Err(error) if error["error"]["code"] == "conflict" => {
                    assert_eq!(std::fs::read(f.file()).unwrap(), before, "a refusal wrote nothing");
                    reasons(error)
                }
                Err(error) => format!("failed: {}", error["error"]["message"]),
            };
            let necessary = FORMS2[form].1.contains(&kind);
            let class = match (got == "A", necessary) {
                (true, true) => "applied wrongly",
                (true, false) => "applied",
                (false, true) if got.starts_with("failed") => "failed at kit",
                (false, true) => "refused necessary",
                (false, false) if got.starts_with("failed") => "failed at kit",
                (false, false) => "refused false",
            };
            *totals.entry(class).or_default() += 1;
            let set = |reasons: &str| reasons.split('+').map(str::to_owned).collect::<std::collections::BTreeSet<String>>();
            let mark = if set(&got) == set(want) { "as written" } else { "DIFFERS" };
            lines.push(format!("{} x {}: {got} ({class}; written {want}: {mark})", FORMS2[form].0, KINDS2[kind]));
            f.shutdown().await;
        }
    }
    for line in &lines {
        println!("full2: {line}");
    }
    println!("extended table totals: {totals:?}");
    let differs: Vec<&String> = lines.iter().filter(|line| line.ends_with("DIFFERS)")).collect();
    assert!(differs.is_empty(), "{differs:#?}");
    assert_eq!(totals.get("applied wrongly"), None, "{totals:?}");
    assert_eq!(totals.get("refused false"), None, "{totals:?}");
}

// ---- Receipt bytes ----

#[tokio::test(flavor = "multi_thread")]
async fn receipt_bytes() {
    let size = |ran: &Value| ran["changes"].to_string().len();
    let f = Fixture::new(2);
    let ran = case(&f, &[], step("comment.edit", json!({ "id": comment_id(&f, 1), "body": "one property" })), Want::Applies).await;
    println!("receipt: one property (comment text): {} bytes", size(&ran));
    let ran = case(&f, &[], step("comment.move", move_by(&f, 1, 300.0, 300.0)), Want::Applies).await;
    println!("receipt: one move (comment): {} bytes", size(&ran));
    f.shutdown().await;
    for children in [5usize, 200] {
        let mut doc = fixture_doc(3);
        for n in 0..children {
            doc.execute(
                "comment.add",
                json!({ "page": 2, "kind": "note", "at": [50 + (n % 20) * 25, 150 + (n / 20) * 25], "body": format!("c{n}") }),
            )
            .unwrap();
        }
        let f = Fixture::from_bytes(&doc.save(None).unwrap(), CallOptions::default());
        let ran = case(&f, &[], step("page.move", json!({ "pages": [2], "to": 3 })), Want::Applies).await;
        println!("receipt: a page with {children} comments moved: {} bytes", size(&ran));
        f.shutdown().await;
    }
    let mut doc = fixture_doc(1);
    for n in 0..200 {
        doc.execute("page.addText", json!({ "page": 1, "at": [50 + (n % 10) * 50, 100 + (n / 10) * 30], "text": format!("t{n}") })).unwrap();
    }
    let f = Fixture::from_bytes(&doc.save(None).unwrap(), CallOptions::default());
    let objects: Vec<Value> = (1..=200).map(|index| json!({ "index": index, "kind": "added" })).collect();
    let ran = f.call("run", json!({ "steps": [step("object.move", json!({ "page": 1, "objects": objects, "offset": [5, 5] }))] })).await;
    match ran {
        Ok(ran) => println!("receipt: the same offset on 200 objects: {} bytes", size(&ran)),
        Err(error) => println!("receipt: the same offset on 200 objects: failed: {error}"),
    }
    f.shutdown().await;
}

// ---- Waiting for the SDK ----

/// A file whose form fields have no stored id (as another program makes them): each is named by
/// its name.
fn without_field_ids(bytes: &[u8]) -> Vec<u8> {
    let mut doc = kition_pdf_cos::Document::open(std::sync::Arc::new(bytes.to_vec())).unwrap();
    for field in kition_pdf_forms::fields(&doc) {
        doc.update_dict(field.obj, |dict| {
            dict.remove(kition_pdf_engine::projection::FIELD_ID_KEY);
        })
        .unwrap();
    }
    kition_pdf_cos::write_incremental(&doc, &kition_pdf_cos::SaveOptions::default()).unwrap()
}

/// On fields named by their names (no stored id): another program renames field `F2` to `G2`.
/// The reread pairs the field object by its place and tells the change under its new tool id
/// (`field:G2`, `name` F2 -> G2). Since kition-sdk 2ce294a1 the guard ties the premise on
/// `field:F2` (fields `value`, `name`) to that renamed object: the write is refused `relocated` on
/// `field:F2`, with `now` naming `field:G2`. The kit's content facts on the name (the field by
/// name and the fill's inputs, `premises::region`) changed too, so `pdf` is `changed` as well.
#[tokio::test(flavor = "multi_thread")]
async fn a_rename_by_another_program_refuses_by_tool_id() {
    let f = Fixture::from_bytes(&without_field_ids(&fixture(3)), CallOptions::default());
    let refused = case(
        &f,
        &[("form.setProps", json!({ "field": "F2", "name": "G2" }))],
        step("form.fill", json!({ "values": { "F2": "mine" } })),
        Want::Refused("relocated+changed"),
    )
    .await;
    let conflicts = refused["conflicts"].as_array().unwrap();
    let ids: Vec<&str> = conflicts.iter().filter_map(|c| c["id"].as_str()).collect();
    assert_eq!(ids, ["field:F2", "pdf"], "{refused}");
    assert_eq!(conflicts[0]["reason"], "relocated", "{refused}");
    assert_eq!(conflicts[0]["now"]["id"], "field:G2", "{refused}");
    let renamed = refused["others"]["changed"].as_array().unwrap().iter().find(|c| c["type"] == "Field").unwrap().clone();
    assert_eq!(renamed["id"], "field:G2", "{renamed}");
    f.shutdown().await;
}

/// a field the kit made has an id stored in its dictionary (`KitionPDF_Id`), which
/// another program that writes the file anew keeps (lopdf, renumbering every object): its rename
/// is told as the same field (`field:<id>`) whose `name` changed. The agent's write names the
/// field by its name (form.fill takes names, the fields protocol): it is refused by the facts of
/// that name, which cannot be read across the rewrite (`unknown` on `pdf`), and others' changes
/// name the renamed field by the id it keeps. After inspecting again it applies to the same field.
#[tokio::test(flavor = "multi_thread")]
async fn independent_writer_rename_keeps_the_fields_id() {
    let f = Fixture::new(3);
    let id_of =
        |name: &str| on_disk(&f.file()).objects().fields.iter().find(|field| field.name == name).map(|field| (field.id.clone(), field.stored));
    let (id, stored) = id_of("F2").unwrap();
    assert!(stored, "the kit stores an id in the fields it makes");
    let (_, basis) = f.inspect().await;
    let at = std::fs::metadata(f.file()).unwrap().modified().unwrap();
    let mut doc = lopdf::Document::load_mem(&std::fs::read(f.file()).unwrap()).unwrap();
    let field = doc
        .objects
        .iter()
        .find(|(_, object)| object.as_dict().is_ok_and(|dict| dict.get(b"T").ok().and_then(|t| t.as_str().ok()) == Some(&b"F2"[..])))
        .map(|(id, _)| *id)
        .unwrap();
    doc.get_dictionary_mut(field).unwrap().set("T", lopdf::Object::String(b"G2".to_vec(), lopdf::StringFormat::Literal));
    doc.renumber_objects_with(100);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    std::fs::write(f.file(), &bytes).unwrap();
    std::fs::File::options().write(true).open(f.file()).unwrap().set_modified(at - std::time::Duration::from_secs(3600)).unwrap();
    assert_eq!(id_of("G2"), Some((id.clone(), true)), "lopdf kept the field's id");
    let refused = f.refused("run", json!({ "basis": basis, "steps": [step("form.fill", json!({ "values": { "F2": "mine" } }))] })).await;
    assert_eq!(reasons(&refused), "unknown", "{refused}");
    assert!(refused["conflicts"].as_array().unwrap().iter().all(|c| c["id"] == "pdf"), "{refused}");
    let renamed = refused["others"]["changed"].as_array().unwrap().iter().find(|c| c["type"] == "Field").unwrap().clone();
    assert_eq!(renamed["id"], json!(format!("field:{id}")), "{renamed}");
    let (_, basis) = f.inspect().await;
    f.ok("run", json!({ "basis": basis, "steps": [step("form.fill", json!({ "values": { "G2": "mine" } }))] })).await;
    let filled = on_disk(&f.file()).objects().fields.iter().find(|field| field.id == id).unwrap().fields["value"].clone();
    assert_eq!(filled, json!(["mine"]));
    f.shutdown().await;
}

/// another program appends an incremental update that gives page 1's object
/// number to another page (the old page 1 gone, a new page in its place with the same number and
/// generation, other content). Page 1 has no stored id (it is named by that number), so a write
/// naming it is refused `unknown`, never applied to the other page; page 2 (a stored id) applies.
#[tokio::test(flavor = "multi_thread")]
async fn independent_writer_reuses_a_pages_number() {
    use lopdf::{Dictionary, Object, Stream};
    let f = Fixture::new(3);
    let (_, basis) = f.inspect().await;
    let page1 = format!("page:{}", on_disk(&f.file()).objects().pages[0].id);
    let at = std::fs::metadata(f.file()).unwrap().modified().unwrap();
    let before = std::fs::read(f.file()).unwrap();
    let prev = lopdf::Document::load_mem(&before).unwrap();
    let page = *prev.get_pages().get(&1).unwrap();
    let parent = prev.get_dictionary(page).unwrap().get(b"Parent").unwrap().clone();
    let mut update = lopdf::IncrementalDocument::create_from(before.clone(), prev);
    let content = update.new_document.add_object(Stream::new(Dictionary::new(), b"BT /F1 12 Tf 72 700 Td (another page) Tj ET".to_vec()));
    let mut other = Dictionary::new();
    other.set("Type", Object::Name(b"Page".to_vec()));
    other.set("Parent", parent);
    other.set("MediaBox", Object::Array(vec![0.into(), 0.into(), 595.into(), 842.into()]));
    other.set("Contents", Object::Reference(content));
    update.new_document.objects.insert(page, Object::Dictionary(other));
    let mut bytes = Vec::new();
    update.save_to(&mut bytes).unwrap();
    assert!(bytes.starts_with(&before), "an incremental update");
    std::fs::write(f.file(), &bytes).unwrap();
    std::fs::File::options().write(true).open(f.file()).unwrap().set_modified(at - std::time::Duration::from_secs(3600)).unwrap();
    let pages = read_on_disk(&f.file(), "file.inspect", json!({}))["pages"].clone();
    assert_eq!(pages[0]["width"], json!(595.0), "page 1 is another page now: {pages}");
    let refused = f.refused("run", json!({ "basis": basis, "steps": [step("page.rotate", json!({ "pages": [1], "degrees": 90 }))] })).await;
    // The agent names page 1 by the id it observed, its object number: unprovable now.
    assert_eq!(reasons(&refused), "unknown", "{refused}");
    assert!(refused["conflicts"].as_array().unwrap().iter().all(|c| c["id"] == json!(page1)), "{refused}");
    assert_eq!(std::fs::read(f.file()).unwrap(), bytes, "a refused write wrote nothing");
    f.ok("run", json!({ "basis": basis, "steps": [step("page.rotate", json!({ "pages": [2], "degrees": 90 }))] })).await;
    f.shutdown().await;
}

// ---- A writer that is not this kit's engine ----

/// Another program (lopdf, an independent PDF library) writes the file anew with every object
/// numbered again from 100. Page 1 (no stored id: named by its number) is unproven, so a write
/// naming it (a comment at a point of it) is refused `unknown`; page 2 (an id in its private data,
/// which lopdf keeps) and its comment (`/NM`) are proven, so a write by the comment's id applies,
/// to the same comment.
#[tokio::test(flavor = "multi_thread")]
async fn independent_writer_full_rewrite_renumbering() {
    let f = Fixture::new(3);
    let id = comment_id(&f, 2);
    let (_, basis) = f.inspect().await;
    let page1 = format!("page:{}", on_disk(&f.file()).objects().pages[0].id);
    let at = std::fs::metadata(f.file()).unwrap().modified().unwrap();
    let mut doc = lopdf::Document::load_mem(&std::fs::read(f.file()).unwrap()).unwrap();
    doc.renumber_objects_with(100);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    std::fs::write(f.file(), &bytes).unwrap();
    std::fs::File::options().write(true).open(f.file()).unwrap().set_modified(at - std::time::Duration::from_secs(3600)).unwrap();
    let on_page_1 = step("comment.add", json!({ "page": 1, "kind": "note", "at": [200, 200], "body": "mine" }));
    let refused = f.refused("run", json!({ "basis": basis, "steps": [on_page_1] })).await;
    // The agent names page 1 by the id it observed, its object number: unprovable now.
    assert_eq!(reasons(&refused), "unknown", "{refused}");
    assert!(refused["conflicts"].as_array().unwrap().iter().all(|c| c["id"] == json!(page1)), "{refused}");
    assert_eq!(std::fs::read(f.file()).unwrap(), bytes, "a refused write wrote nothing");
    let ran = f.ok("run", json!({ "basis": basis, "steps": [step("comment.edit", json!({ "id": id, "body": "mine" }))] })).await;
    println!("independent rewrite: others {}", ran["others"]);
    assert_eq!(comment_id(&f, 2), id, "the same comment");
    assert_eq!(contents_on_disk(&f, 2), json!("mine"));
    f.shutdown().await;
}

/// Another program (lopdf) appends an incremental update that adds a sticky note without `/NM`
/// to page 3. An unrelated write applies, and `others` names the new comment (by its object
/// number, `a<number>`) and the document object, nothing else.
#[tokio::test(flavor = "multi_thread")]
async fn independent_writer_incremental_comment() {
    use lopdf::{Dictionary, Object, StringFormat};
    let f = Fixture::new(3);
    let mine = comment_id(&f, 1);
    let (_, basis) = f.inspect().await;
    let at = std::fs::metadata(f.file()).unwrap().modified().unwrap();
    let before = std::fs::read(f.file()).unwrap();
    let prev = lopdf::Document::load_mem(&before).unwrap();
    let page = *prev.get_pages().get(&3).unwrap();
    let mut update = lopdf::IncrementalDocument::create_from(before.clone(), prev);
    update.opt_clone_object_to_new_document(page).unwrap();
    let mut note = Dictionary::new();
    note.set("Type", Object::Name(b"Annot".to_vec()));
    note.set("Subtype", Object::Name(b"Text".to_vec()));
    note.set("Rect", Object::Array(vec![300.into(), 300.into(), 320.into(), 320.into()]));
    note.set("Contents", Object::String(b"from lopdf".to_vec(), StringFormat::Literal));
    let note = update.new_document.add_object(Object::Dictionary(note));
    let page_dict = update.new_document.get_dictionary_mut(page).unwrap();
    match page_dict.get_mut(b"Annots") {
        Ok(Object::Array(annots)) => annots.push(Object::Reference(note)),
        _ => panic!("page 3's /Annots is not a direct array"),
    }
    let mut bytes = Vec::new();
    update.save_to(&mut bytes).unwrap();
    assert!(bytes.starts_with(&before), "an incremental update");
    std::fs::write(f.file(), &bytes).unwrap();
    std::fs::File::options().write(true).open(f.file()).unwrap().set_modified(at - std::time::Duration::from_secs(3600)).unwrap();
    let ran = f.ok("run", json!({ "basis": basis, "steps": [step("comment.edit", json!({ "id": mine, "body": "mine" }))] })).await;
    let others = &ran["others"];
    let created: Vec<&str> = others["created"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    // One id per object (KitModel M23), so two: `comment:a<n>`, the annotation, which is the
    // comment, and `thread:a<n>`, the comment thread it starts. The bare `a<n>` is no third id.
    assert_eq!(created, [format!("comment:a{}", note.0), format!("thread:a{}", note.0)], "{others}");
    let changed: Vec<&str> = others["changed"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(changed, ["pdf"], "{others}");
    assert!(others["deleted"].as_array().unwrap().is_empty(), "{others}");
    let notes = read_on_disk(&f.file(), "comment.list", json!({ "page": 3 }));
    assert!(
        notes["threads"].as_array().unwrap().iter().any(|c| c["comments"][0]["body"] == "from lopdf" && c["id"] == format!("thread:a{}", note.0)),
        "{notes}"
    );
    f.shutdown().await;
}
