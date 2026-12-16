//! A comment on marked text carries the text it marks (comments-by-hand-1216): `comment.list` and
//! `comment.goto` give a text markup thread's anchor its `quote` (the shared `kdm.CommentAnchor`),
//! read from the page text under its quads when the list is made, on turned and cropped pages
//! alike; a comment not on text has none, and nothing is added to the file.

#[path = "support/search_geometry_fixture.rs"]
mod fixture;

use kition_pdf_automation::{Automation, Content};
use serde_json::{Value, json};
use std::sync::Arc;

fn call(automation: &mut Automation, name: &str, args: Value) -> Value {
    let Content::Json(value) = automation.call(name, &args).unwrap().remove(0) else { panic!("expected JSON") };
    value
}

/// The quad of a view rectangle, as `comment.add` takes it (view space).
fn quad([x0, y0, x1, y1]: [f32; 4]) -> Value {
    json!([x0, y0, x1, y0, x0, y1, x1, y1])
}

#[test]
fn a_text_markup_thread_quotes_the_text_under_it() {
    fixture::export();
    let mut automation = Automation::new();
    let id = automation.session_mut().open("Quote.pdf", None, Arc::new(fixture::pdf()), None).unwrap().0;
    let page_count = fixture::pages().len();
    for (index, page) in fixture::pages().into_iter().enumerate() {
        let number = index + 1;
        // Both lines ("AB" over "CD"), and the second glyph alone.
        let both = page.rects(false).into_iter().map(quad).collect::<Vec<_>>();
        let one = vec![quad(page.view_rect([62.0, 136.0, 74.0, 156.0]))];
        for (quads, body, want) in [(both, format!("both {number}"), "AB CD"), (one, format!("one {number}"), "B")] {
            call(&mut automation, "comment.add", json!({ "doc": id, "page": number, "kind": "highlight", "quads": quads, "body": body }));
            let listed = call(&mut automation, "comment.list", json!({ "doc": id }));
            let thread = listed["threads"].as_array().unwrap().iter().find(|t| t["comments"][0]["body"] == json!(body)).cloned().unwrap();
            assert_eq!(thread["anchor"]["quote"], json!(want), "page {number} (turned {}, crop {:?}): {thread}", page.rotation, page.crop);
            let gone_to = call(&mut automation, "comment.goto", json!({ "doc": id, "id": thread["id"] }));
            assert_eq!(gone_to["thread"]["anchor"]["quote"], json!(want), "comment.goto gives the same anchor");
        }
    }
    // A note is not on text: no quote.
    call(&mut automation, "comment.add", json!({ "doc": id, "page": 1, "kind": "note", "at": [10, 10], "body": "a note" }));
    let listed = call(&mut automation, "comment.list", json!({ "doc": id }));
    let note = listed["threads"].as_array().unwrap().iter().find(|t| t["comments"][0]["body"] == json!("a note")).cloned().unwrap();
    assert!(note["anchor"].get("quote").is_none(), "{note}");
    assert_eq!(listed["count"], json!(2 * page_count + 1));
}
