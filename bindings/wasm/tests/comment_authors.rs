//! A comment is a PDF annotation on every host (P3): its author's display name is `/T`. The
//! person's identity the host gives (`author` beside `name`, KitCommon CM-C5) is kept beside the
//! file, never in it (CM-C13): the session keeps it across saves, and a file opened again alone
//! gets it back from the comments part stored with it (`reconcileComments`). `comment.list`
//! answers the identity as `author` and the name as `name`; a comment with a name alone (another
//! program's, or a file opened without its comments part) answers the name for both.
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
fn a_comments_authors_identity_is_kept_beside_the_file_not_in_it() {
    use kition_kit::comments::CommentMembers;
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
    let threads = doc.execute("comment.list", json!({})).unwrap()["threads"].clone();

    let saved = doc.save(None).unwrap();
    let text = String::from_utf8_lossy(&saved);
    assert!(text.contains("/T (Ada)"), "the name is in the file");
    assert!(!text.contains("/KitionAuthor") && !text.contains("user:42"), "no identity is in the file");
    let mut kept = comments(&mut doc);
    kept.sort_by_key(|c| c.0.as_str().map(str::to_owned));
    assert_eq!(kept, want, "the session keeps the identities across the save");

    // Opened again alone, the file names the authors only; the comments part gives the ids back.
    let mut reopened = PdfDocument::open("Authors.pdf", &saved).unwrap();
    let mut alone = comments(&mut reopened);
    alone.sort_by_key(|c| c.0.as_str().map(str::to_owned));
    assert_eq!(alone, want.iter().map(|(body, _, name)| (body.clone(), name.clone(), name.clone())).collect::<Vec<_>>());
    let part = json!({ "format": "kition-comments/1", "role": "mirror", "file": { "sha256": "0".repeat(64) }, "threads": threads });
    reopened.reconcile_comments(&kition_kit::kdm::comments_part::parse(part.to_string().as_bytes()).unwrap()).unwrap();
    let mut again = comments(&mut reopened);
    again.sort_by_key(|c| c.0.as_str().map(str::to_owned));
    assert_eq!(again, want, "the comments part gives the identities back");

    // An edit with no identity (the next command of the same session) writes the name alone.
    reopened.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [100, 300], "body": "Anon", "author": "Lee" })).unwrap();
    assert!(comments(&mut reopened).contains(&(json!("Anon"), json!("Lee"), json!("Lee"))));
}
