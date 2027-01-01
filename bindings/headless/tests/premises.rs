//! What each family of writes rests on, end to end: the agent
//! observes the file, a colleague's program changes it, the agent writes with the `basis` of its
//! observation. A change of what the write rests on refuses it (`changed`: the kit tells the guard
//! facts of the document, `premises.rs` in `kition-pdf-kit`), a change elsewhere does not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::*;
use serde_json::{Value, json};

const CHANGED: Want = Want::Refused("changed");

/// The id of page `page`'s first comment thread, as `comment.list` gives it.
fn comment_id(f: &Fixture, page: u64) -> Value {
    read_on_disk(&f.file(), "comment.list", json!({ "page": page }))["threads"][0]["id"].clone()
}

/// A comment thread (named by its id: threads have no other address) rests on which comment that
/// is and the members it sets; a write that names a page by its number (a comment at a point of
/// it) rests on which page that is.
#[tokio::test(flavor = "multi_thread")]
async fn comments_by_index_hold_the_comment_there_and_the_members_set() {
    let f = Fixture::new(3);
    let (two, three) = (comment_id(&f, 2), comment_id(&f, 3));
    let mine = |text: &str| step("comment.edit", json!({ "id": two, "body": text }));
    // Another comment's change, on another page: applies.
    case(&f, &[("comment.edit", json!({ "id": three, "body": "theirs" }))], mine("a"), Want::Applies).await;
    // The same comment's colour: a member the write does not set.
    case(&f, &[("comment.edit", json!({ "id": two, "color": { "rgb": "#0078D6" } }))], mine("b"), Want::Applies).await;
    // The same comment's text: refused.
    case(&f, &[("comment.edit", json!({ "id": two, "body": "theirs" }))], mine("c"), CHANGED).await;
    // A page put before: the page the write names by id is the third now, and the note goes on
    // it (by page number it was refused `relocated`).
    let page2 = format!("page:{}", on_disk(&f.file()).objects().pages[1].id);
    case(
        &f,
        &[("page.insertBlank", json!({ "at": 1 }))],
        step("comment.add", json!({ "page": 2, "kind": "note", "at": [200, 200], "body": "d" })),
        Want::Applies,
    )
    .await;
    assert_eq!(format!("page:{}", on_disk(&f.file()).objects().pages[2].id), page2);
    let on_third = read_on_disk(&f.file(), "comment.list", json!({ "page": 3 }));
    assert!(on_third["threads"].as_array().unwrap().iter().any(|t| t["comments"][0]["body"] == "d"), "{on_third}");
    // A page put after: applies.
    case(&f, &[("page.insertBlank", json!({ "at": 5 }))], step("comment.edit", json!({ "id": three, "body": "e" })), Want::Applies).await;
    f.shutdown().await;
}

/// A comment addressed by its id (`/NM`) follows it to wherever its page is.
#[tokio::test(flavor = "multi_thread")]
async fn comments_by_id_follow_the_comment() {
    let f = Fixture::new(3);
    let id = comment_id(&f, 2);
    let mine = |text: &str| step("comment.edit", json!({ "id": id, "body": text }));
    case(&f, &[("page.insertBlank", json!({ "at": 1 }))], mine("a"), Want::Applies).await;
    case(&f, &[("comment.edit", json!({ "id": id, "body": "theirs" }))], mine("b"), CHANGED).await;
    // The thread the write names (`thread:…`) and its first comment (`comment:…`), both deleted.
    case(&f, &[("comment.delete", json!({ "id": id }))], mine("c"), Want::Refused("deleted+deleted")).await;
    f.shutdown().await;
}

/// A deleted comment takes the replies under it along, so its deletion rests on which are there: a colleague's new reply
/// is not deleted unread.
// regressions/issue-delete-takes-new-reply
#[tokio::test(flavor = "multi_thread")]
async fn a_stale_deletion_does_not_take_a_colleagues_new_reply() {
    let f = Fixture::new(3);
    let (two, three) = (comment_id(&f, 2), comment_id(&f, 3));
    let delete = |id: &Value| step("comment.delete", json!({ "ids": [id] }));
    let their_reply = |id: &Value| [("comment.reply", json!({ "id": id, "body": "theirs" }))];
    // Both what the thread holds and the annotations a deletion takes along are others.
    case(&f, &their_reply(&two), delete(&two), Want::Refused("changed+changed")).await;
    let kept = read_on_disk(&f.file(), "comment.list", json!({ "page": 2 }));
    assert_eq!(kept["threads"][0]["comments"][1]["body"], "theirs", "{kept}");
    // Read again, the thread goes, and a reply to another is no reason to refuse that.
    case(&f, &their_reply(&three), delete(&two), Want::Applies).await;
    assert_eq!(read_on_disk(&f.file(), "comment.list", json!({ "page": 2 }))["threads"], json!([]));
    f.shutdown().await;
}

// regressions/issue-delete-takes-new-reply
#[tokio::test(flavor = "multi_thread")]
async fn a_stale_deletion_keeps_checks_and_review_states() {
    let f = Fixture::new(3);
    let (two, three) = (comment_id(&f, 2), comment_id(&f, 3));
    let delete = || step("comment.delete", json!({ "ids": [two] }));
    let mark = |marked: bool| ("comment.mark", json!({ "id": two, "marked": marked }));
    let review = |state: &str| ("comment.setReviewState", json!({ "id": two, "reviewState": state }));
    case(&f, &[mark(true)], delete(), CHANGED).await;
    // The final mark is the same, and both review states resolve the thread.
    case(&f, &[mark(false), mark(true)], delete(), CHANGED).await;
    f.colleague(&[review("accepted")]);
    case(&f, &[review("rejected")], delete(), CHANGED).await;
    case(&f, &[("comment.mark", json!({ "id": three, "marked": true }))], delete(), Want::Applies).await;
    f.shutdown().await;
}

/// A run of several steps with a `basis` is tried on a copy of the document first, which knows who wrote each comment:
/// the agent changes its own comments and their replies, several at once and one twice, and nobody else's.
// regressions/issue-own-comments-with-a-basis
#[tokio::test(flavor = "multi_thread")]
async fn a_run_with_a_basis_changes_several_of_the_agents_own_comments() {
    let f = Fixture::new(3);
    f.colleague(&[("comment.add", json!({ "page": 3, "kind": "note", "at": [300, 500], "body": "Ann's", "author": "user:ann", "name": "Ann" }))]);
    let note = |body: &str, y: u64| step("comment.add", json!({ "page": 3, "kind": "note", "at": [300, y], "body": body }));
    f.ok("run", json!({ "steps": [note("one", 300), note("two", 400)] })).await;
    let listed = || read_on_disk(&f.file(), "comment.list", json!({ "page": 3 }))["threads"].as_array().unwrap().clone();
    let named = |body: &str| listed().iter().find(|thread| thread["comments"][0]["body"] == body).unwrap()["id"].clone();
    let (one, two, ann) = (named("one"), named("two"), named("Ann's"));
    f.ok("run", json!({ "steps": [step("comment.reply", json!({ "id": one, "body": "reply" }))] })).await;
    let reply = listed().iter().find(|thread| thread["id"] == one).unwrap()["comments"][1]["id"].clone();
    let edit = |id: &Value, body: &str| step("comment.edit", json!({ "id": id, "body": body }));
    let edits = [
        [edit(&one, "one, edited"), edit(&two, "two, edited")],
        [edit(&two, "two, again"), edit(&two, "two, and again")],
        [edit(&one, "one, again"), step("comment.edit", json!({ "id": one, "comment": reply, "body": "reply, edited" }))],
    ];
    for steps in edits {
        let (_, basis) = f.inspect().await;
        f.ok("run", json!({ "basis": basis, "steps": steps })).await;
    }
    let said = || -> Vec<String> {
        let comments = listed().into_iter().flat_map(|thread| thread["comments"].as_array().unwrap().clone());
        comments.map(|comment| comment["body"].as_str().unwrap().to_owned()).collect()
    };
    // Down the page, as comment.list gives them.
    let now = ["note 3", "one, again", "reply, edited", "two, and again", "Ann's"];
    assert_eq!(said(), now);
    let (_, basis) = f.inspect().await;
    for call in [json!({ "basis": basis }), json!({})] {
        let mut call = call;
        call["steps"] = json!([edit(&two, "not written"), edit(&ann, "the agent's now")]);
        let refused = f.refused("run", call.clone()).await.to_string();
        assert!(refused.contains("only by its author"), "{call}: {refused}");
        assert_eq!(said(), now, "{call}");
    }
    f.shutdown().await;
}

/// A fill rests on the value of the fields it fills.
#[tokio::test(flavor = "multi_thread")]
async fn form_fills_hold_the_values_they_set() {
    let f = Fixture::new(3);
    let mine = |value: &str| step("form.fill", json!({ "values": { "F2": value } }));
    case(&f, &[("form.fill", json!({ "values": { "F3": "theirs" } }))], mine("a"), Want::Applies).await;
    case(&f, &[("form.setProps", json!({ "field": "F2", "label": "theirs" }))], mine("b"), Want::Applies).await;
    case(&f, &[("form.fill", json!({ "values": { "F2": "theirs" } }))], mine("c"), CHANGED).await;
    case(&f, &[("form.setProps", json!({ "field": "F2", "name": "G2" }))], step("form.fill", json!({ "values": { "F2": "d" } })), CHANGED).await;
    f.shutdown().await;
}

/// A page write by index rests on which page the index names (and its geometry for a rotation).
#[tokio::test(flavor = "multi_thread")]
async fn page_writes_hold_the_page_the_index_names() {
    let f = Fixture::new(4);
    let rotate = |page: u64| step("page.rotate", json!({ "pages": [page], "degrees": 90 }));
    case(&f, &[("page.rotate", json!({ "pages": [3], "degrees": 90 }))], rotate(2), Want::Applies).await;
    case(&f, &[("page.insertBlank", json!({ "at": 5 }))], rotate(2), Want::Applies).await;
    case(&f, &[("page.rotate", json!({ "pages": [2], "degrees": 180 }))], rotate(2), CHANGED).await;
    // Page 1 deleted: the page the write names by id (the second) is the first now, and it is the
    // one turned (by page number it was refused `relocated`).
    let second = format!("page:{}", on_disk(&f.file()).objects().pages[1].id);
    let turned = on_disk(&f.file()).objects().pages[1].fields["rotation"].as_i64().unwrap();
    case(&f, &[("page.delete", json!({ "pages": [1] }))], rotate(2), Want::Applies).await;
    let now = on_disk(&f.file()).objects();
    assert_eq!(format!("page:{}", now.pages[0].id), second);
    assert_eq!(now.pages[0].fields["rotation"].as_i64().unwrap(), (turned + 90) % 360, "the page the agent named turned");
    // Page 4 moved to the front: the page the write names by id (the third) is the fourth now,
    // and it is the one deleted (by page number it was refused `relocated`).
    let third = format!("page:{}", on_disk(&f.file()).objects().pages[2].id);
    case(&f, &[("page.move", json!({ "pages": [4], "to": 1 }))], step("page.delete", json!({ "pages": [3] })), Want::Applies).await;
    assert!(on_disk(&f.file()).objects().pages.iter().all(|view| format!("page:{}", view.id) != third), "the page the agent named is gone");
    case(
        &f,
        &[("comment.add", json!({ "page": 1, "kind": "note", "at": [300, 300], "body": "theirs" }))],
        step("page.delete", json!({ "pages": [2] })),
        Want::Applies,
    )
    .await;
    f.shutdown().await;
}

/// A write at a point of a page rests on the page and on what decides where the point lands.
#[tokio::test(flavor = "multi_thread")]
async fn writes_at_a_point_hold_the_page_and_its_geometry() {
    let f = Fixture::new(3);
    let mine = || step("comment.add", json!({ "page": 2, "kind": "note", "at": [200, 200], "body": "mine" }));
    case(&f, &[("comment.add", json!({ "page": 2, "kind": "note", "at": [300, 300], "body": "theirs" }))], mine(), Want::Applies).await;
    case(
        &f,
        &[("page.setBox", json!({ "pages": [2], "pageBox": "crop", "margins": { "left": 36, "top": 36, "right": 36, "bottom": 36 } }))],
        mine(),
        CHANGED,
    )
    .await;
    case(&f, &[("page.rotate", json!({ "pages": [2], "degrees": 90 }))], mine(), CHANGED).await;
    // Page 2 moved away and page 3 moved into its place: both are listed.
    // Page 2 moved to the end: the note goes on that page, named by id (by page number it was
    // refused `relocated`).
    let page2 = format!("page:{}", on_disk(&f.file()).objects().pages[1].id);
    case(&f, &[("page.move", json!({ "pages": [2], "to": 4 }))], mine(), Want::Applies).await;
    let last = on_disk(&f.file()).objects().pages.len();
    assert_eq!(format!("page:{}", on_disk(&f.file()).objects().pages[last - 1].id), page2);
    let on_last = read_on_disk(&f.file(), "comment.list", json!({ "page": last }));
    assert!(on_last["threads"].as_array().unwrap().iter().any(|t| t["comments"][0]["body"] == "mine"), "{on_last}");
    case(&f, &[("page.rotate", json!({ "pages": [1], "degrees": 90 }))], mine(), Want::Applies).await;
    f.shutdown().await;
}

/// Inserting a page rests on the pages either side of where it goes.
#[tokio::test(flavor = "multi_thread")]
async fn page_insertion_holds_its_neighbours() {
    let f = Fixture::new(3);
    let mine = || step("page.insertBlank", json!({ "at": 2 }));
    case(&f, &[("comment.add", json!({ "page": 3, "kind": "note", "at": [300, 300], "body": "theirs" }))], mine(), Want::Applies).await;
    case(&f, &[("page.delete", json!({ "pages": [4] }))], mine(), Want::Applies).await;
    // The two pages either side: the first deleted, the second moved to where the first was.
    case(&f, &[("page.delete", json!({ "pages": [1] }))], mine(), Want::Refused("relocated+relocated+deleted")).await;
    f.shutdown().await;
}

/// An item of a page's content by index rests on the item there (it has no id).
#[tokio::test(flavor = "multi_thread")]
async fn content_items_hold_the_item_at_the_index() {
    let f = Fixture::new(3);
    let mine = |text: &str| step("content.set", json!({ "page": 1, "index": 1, "text": text }));
    case(&f, &[("content.set", json!({ "page": 2, "index": 1, "text": "theirs" }))], mine("a"), Want::Applies).await;
    case(&f, &[("content.set", json!({ "page": 1, "index": 1, "text": "theirs" }))], mine("b"), CHANGED).await;
    f.shutdown().await;
}

/// A bookmark put among the top level rests on the bookmarks either side of where it goes
/// (objects in a window, no longer the parent's whole list as a fact): one put before them moves
/// them (`relocated`), one put after them does not. The refusal lists three bookmarks: the new one
/// and `B1`, which it moves, and the agent's earlier `Mine`, pushed out of the window.
#[tokio::test(flavor = "multi_thread")]
async fn bookmarks_hold_the_parents_children() {
    let f = Fixture::new(3);
    let mine = || step("bookmark.add", json!({ "page": 2, "title": "Mine", "position": 2 }));
    case(&f, &[("comment.add", json!({ "page": 2, "kind": "note", "at": [300, 300], "body": "theirs" }))], mine(), Want::Applies).await;
    case(&f, &[("bookmark.add", json!({ "page": 3, "title": "Theirs", "position": 1 }))], mine(), Want::Refused("relocated+relocated+relocated"))
        .await;
    case(&f, &[("bookmark.add", json!({ "page": 3, "title": "After" }))], mine(), Want::Applies).await;
    f.shutdown().await;
}

/// A link by page and index rests on the link there; one on another page applies.
#[tokio::test(flavor = "multi_thread")]
async fn links_hold_the_link_at_the_index() {
    let mut doc = fixture_doc(2);
    use kition_kit::KitDocument;
    doc.execute("link.add", json!({ "page": 1, "frame": { "x": 100, "y": 300, "width": 100, "height": 20 }, "url": "https://example.com/a" }))
        .unwrap();
    doc.execute("link.add", json!({ "page": 2, "frame": { "x": 100, "y": 300, "width": 100, "height": 20 }, "url": "https://example.com/b" }))
        .unwrap();
    let f = Fixture::from_bytes(&doc.save(None).unwrap(), Default::default());
    let index = |page: u64| {
        read_on_disk(&f.file(), "link.list", json!({}))["links"].as_array().unwrap().iter().find(|l| l["page"] == page).unwrap()["index"].clone()
    };
    let (one, two) = (index(1), index(2));
    let mine = |url: &str| step("link.edit", json!({ "page": 1, "index": one, "url": url }));
    case(
        &f,
        &[("link.edit", json!({ "page": 2, "index": two, "url": "https://example.com/theirs" }))],
        mine("https://example.com/m1"),
        Want::Applies,
    )
    .await;
    case(&f, &[("link.edit", json!({ "page": 1, "index": one, "url": "https://example.com/theirs" }))], mine("https://example.com/m2"), CHANGED)
        .await;
    f.shutdown().await;
}

/// A setting of the document rests on that setting (how the document opens, not
/// all of it); a write that rewrites the whole file still rests on all of it.
#[tokio::test(flavor = "multi_thread")]
async fn document_settings_hold_the_whole_document() {
    let f = Fixture::new(2);
    let mine = || step("file.setInitialView", json!({ "layout": "single" }));
    case(&f, &[("comment.add", json!({ "page": 2, "kind": "note", "at": [300, 300], "body": "theirs" }))], mine(), Want::Applies).await;
    case(&f, &[("file.setInitialView", json!({ "layout": "twoUp" }))], mine(), CHANGED).await;
    case(&f, &[], mine(), Want::Applies).await;
    let protect = || step("file.protect", json!({ "openPassword": "secret" }));
    case(&f, &[("comment.add", json!({ "page": 1, "kind": "note", "at": [300, 300], "body": "theirs" }))], protect(), CHANGED).await;
    f.shutdown().await;
}

// ---- what the code reads that the declarations did not hold ----

/// A parameter read otherwise than its name says: `page.move`'s `to` is a place in the list
/// without the moved pages (organize `move_pages`), so pages [1] to 2 go between pages 2 and 3. A
/// page put there is in the gap (refused, listing the new page, which moved into the window, and
/// the page it pushed out of it); one put at the end is not.
#[tokio::test(flavor = "multi_thread")]
async fn page_move_holds_the_pages_either_side_of_where_its_pages_go() {
    let f = Fixture::new(4);
    let mine = || step("page.move", json!({ "pages": [1], "to": 2 }));
    case(&f, &[("page.insertBlank", json!({ "at": 3 }))], mine(), Want::Refused("relocated+relocated")).await;
    case(&f, &[("page.insertBlank", json!({ "at": 5 }))], mine(), Want::Applies).await;
    f.shutdown().await;
}

/// A value naming another object: an action that goes to page 2 names that page by id. Moving page
/// 2 away leaves the action going to it (by page number it was refused `relocated`).
#[tokio::test(flavor = "multi_thread")]
async fn field_actions_hold_the_page_they_go_to() {
    let f = Fixture::new(3);
    let mine = || step("form.setActions", json!({ "field": "F1", "actions": [{ "trigger": "mouseUp", "page": 2 }] }));
    case(&f, &[("page.rotate", json!({ "pages": [3], "degrees": 90 }))], mine(), Want::Applies).await;
    let page2 = format!("page:{}", on_disk(&f.file()).objects().pages[1].id);
    case(&f, &[("page.move", json!({ "pages": [2], "to": 3 }))], mine(), Want::Applies).await;
    let actions = read_on_disk(&f.file(), "form.listActions", json!({ "field": "F1" }));
    let third = format!("page:{}", on_disk(&f.file()).objects().pages[2].id);
    assert_eq!(third, page2, "page 2 is the third now");
    assert!(actions.to_string().contains("\"page\":3"), "the action goes to the page the agent named, the third now: {actions}");
    f.shutdown().await;
}

/// A default taken from the neighbours: a field added without a name is named free of every name
/// there is (forms `free_name`); another field's value is no matter. (The first write makes
/// `Text1`; the colleague's `Text2` is the name the second would have taken.)
#[tokio::test(flavor = "multi_thread")]
async fn a_field_without_a_name_holds_every_name() {
    let f = Fixture::new(2);
    let mine = || step("form.addField", json!({ "page": 1, "kind": "text", "frame": { "x": 72, "y": 400, "width": 228, "height": 24 } }));
    case(&f, &[("form.fill", json!({ "values": { "F2": "theirs" } }))], mine(), Want::Applies).await;
    case(
        &f,
        &[("form.addField", json!({ "page": 2, "kind": "text", "frame": { "x": 72, "y": 400, "width": 228, "height": 24 }, "name": "Text2" }))],
        mine(),
        CHANGED,
    )
    .await;
    f.shutdown().await;
}

/// A default taken from the document: `<<n>>` in a footer is its number of pages.
#[tokio::test(flavor = "multi_thread")]
async fn a_footer_with_the_number_of_pages_holds_every_page() {
    let f = Fixture::new(3);
    let mine = || step("file.setHeaderFooter", json!({ "pages": [1], "footerCenter": "<<1>> of <<n>>" }));
    case(&f, &[("comment.edit", json!({ "id": comment_id(&f, 3), "body": "theirs" }))], mine(), Want::Applies).await;
    case(&f, &[("page.insertBlank", json!({ "at": 4 }))], mine(), CHANGED).await;
    f.shutdown().await;
}

/// Two code paths for one fact: an offset in displayed points turns into page space through the
/// page's rotation (engine `view_vector`), which the declaration did not hold.
#[tokio::test(flavor = "multi_thread")]
async fn a_move_by_an_offset_holds_the_pages_geometry() {
    let f = Fixture::new(2);
    let mine = || step("object.move", json!({ "page": 1, "objects": [{ "index": 1, "kind": "added" }], "offset": [10, 0] }));
    case(&f, &[("page.rotate", json!({ "pages": [2], "degrees": 90 }))], mine(), Want::Applies).await;
    // The page's rotation, and the item as `object.list` reads it (its place on the page turned).
    case(&f, &[("page.rotate", json!({ "pages": [1], "degrees": 90 }))], mine(), Want::Refused("changed+changed")).await;
    f.shutdown().await;
}

/// A measurement reads the scale of the page's viewport at its first point.
#[tokio::test(flavor = "multi_thread")]
async fn a_measurement_holds_the_pages_scale() {
    let f = Fixture::new(2);
    let mine = || step("measure.distance", json!({ "page": 1, "points": [[100, 100], [300, 100]] }));
    let scale = |page: u64| ("measure.setScale", json!({ "page": page, "points": [[0, 0], [72, 0]], "distance": 2.54, "unit": "cm" }));
    case(&f, &[scale(2)], mine(), Want::Applies).await;
    case(&f, &[scale(1)], mine(), CHANGED).await;
    f.shutdown().await;
}

/// A reply copies the comment's rectangle and colour (annot `reply`).
#[tokio::test(flavor = "multi_thread")]
async fn a_reply_holds_what_it_copies() {
    let f = Fixture::new(2);
    let id = comment_id(&f, 1);
    let mine = || step("comment.reply", json!({ "id": id, "body": "mine" }));
    case(&f, &[("comment.edit", json!({ "id": id, "body": "theirs" }))], mine(), Want::Applies).await;
    case(&f, &[("comment.edit", json!({ "id": id, "color": { "rgb": "#0078D6" } }))], mine(), CHANGED).await;
    f.shutdown().await;
}

// ---- writes by a rectangle over the page's content ----

/// A redaction mark by a rectangle lands on what the agent saw there: a change of the text under
/// it refuses; text added elsewhere on the page does not.
#[tokio::test(flavor = "multi_thread")]
async fn a_redaction_by_a_rectangle_holds_the_content_it_covers() {
    let f = Fixture::new(2);
    let mine = || step("redaction.mark", json!({ "page": 1, "frame": { "x": 60, "y": 50, "width": 140, "height": 40 } }));
    case(&f, &[("page.addText", json!({ "page": 1, "at": [72, 500], "text": "elsewhere" }))], mine(), Want::Applies).await;
    case(&f, &[("content.set", json!({ "page": 1, "index": 1, "text": "Other text" }))], mine(), CHANGED).await;
    f.shutdown().await;
}

/// A free comment at a point holds the page and its geometry, not the content under it.
#[tokio::test(flavor = "multi_thread")]
async fn a_note_at_a_point_holds_only_the_page() {
    let f = Fixture::new(2);
    let mine = || step("comment.add", json!({ "page": 1, "kind": "note", "at": [80, 62], "body": "mine" }));
    case(&f, &[("content.set", json!({ "page": 1, "index": 1, "text": "Other text" }))], mine(), Want::Applies).await;
    case(&f, &[("page.rotate", json!({ "pages": [1], "degrees": 90 }))], mine(), CHANGED).await;
    f.shutdown().await;
}
