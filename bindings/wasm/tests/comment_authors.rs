//! A comment is a PDF annotation on every host (P3): its author's display name is `/T`, and the
//! person's identity the host gives (`author` beside `name`, KitCommon CM-C5) is the private key
//! `/KitionAuthor` beside it. `comment.list` answers the identity as `author` and the name as
//! `name`; a comment with a name alone (another program's) answers the name for both. Both survive
//! saving and opening the file again.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

fn comments(doc: &mut PdfDocument) -> Vec<(Value, Value, Value)> {
    let listed = doc.execute("comment.list", json!({})).unwrap();
    listed["threads"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|thread| thread["comments"].as_array().unwrap().clone())
        .map(|c| (c["body"].clone(), c["author"].clone(), c["name"].clone()))
        .collect()
}

#[test]
fn a_comment_carries_its_authors_identity_beside_the_name() {
    let mut doc = PdfDocument::create("Authors.pdf", 612, 792).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [100, 100], "body": "Mine", "author": "user:42", "name": "Ada" })).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [300, 100], "body": "Named", "name": "Grace" })).unwrap();
    let first = doc.execute("comment.list", json!({})).unwrap()["threads"][0]["id"].clone();
    doc.execute("comment.reply", json!({ "id": first, "body": "Reply", "author": "user:7", "name": "Lin" })).unwrap();
    let mut want = vec![
        (json!("Mine"), json!("user:42"), json!("Ada")),
        (json!("Reply"), json!("user:7"), json!("Lin")),
        (json!("Named"), json!("Grace"), json!("Grace")),
    ];
    let mut listed = comments(&mut doc);
    listed.sort_by_key(|c| c.0.as_str().map(str::to_owned));
    want.sort_by_key(|c| c.0.as_str().map(str::to_owned));
    assert_eq!(listed, want);

    let saved = doc.save(None).unwrap();
    let text = String::from_utf8_lossy(&saved);
    assert!(text.contains("/KitionAuthor (user:42)") && text.contains("/T (Ada)"), "the identity is in the file beside the name");
    let mut reopened = PdfDocument::open("Authors.pdf", &saved).unwrap();
    let mut again = comments(&mut reopened);
    again.sort_by_key(|c| c.0.as_str().map(str::to_owned));
    assert_eq!(again, want, "saving and opening again keeps both");

    // An edit with no identity (the next command of the same session) writes the name alone.
    reopened.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [100, 300], "body": "Anon", "author": "Lee" })).unwrap();
    assert!(comments(&mut reopened).contains(&(json!("Anon"), json!("Lee"), json!("Lee"))));
}
