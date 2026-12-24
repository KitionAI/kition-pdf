//! A page of bookmarks is one that reaches a caller of the kit's tools whole, so following `next`
//! reads each bookmark once.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_kit::kdm::Origin;
use kition_kit::paging::STEP_RESULT_LIMIT;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

/// A PDF of 60 bookmarks with 3 under each.
fn outlined() -> PdfDocument {
    let mut doc = PdfDocument::create("Outline.pdf", 612, 792).unwrap();
    for chapter in 1..=60 {
        doc.execute("bookmark.add", json!({ "title": format!("Chapter {chapter}"), "page": 1 })).unwrap();
        for part in 1..=3 {
            doc.execute("bookmark.add", json!({ "title": format!("Part {part} of chapter {chapter}"), "page": 1, "parent": [chapter] })).unwrap();
        }
    }
    doc
}

/// The titles in `list` and under them, in outline order.
fn titles(list: &Value, out: &mut Vec<String>) {
    for bookmark in list.as_array().into_iter().flatten() {
        out.push(bookmark["title"].as_str().unwrap().to_owned());
        titles(&bookmark["children"], out);
    }
}

// regressions/issue-bookmark-pages-too-long
#[test]
fn following_next_reads_every_bookmark_once() {
    let mut doc = outlined();
    let mut all = Vec::new();
    let editor = doc.execute("bookmark.list", json!({ "limit": 1000 })).unwrap();
    assert!(editor.to_string().len() > STEP_RESULT_LIMIT, "too long to give an agent of one answer");
    titles(&editor["bookmarks"], &mut all);
    assert_eq!(all.len(), 240, "the editor reads as many as it asks for");
    for limit in [None, Some(1000), Some(7)] {
        let (mut read, mut offset) = (Vec::new(), json!(0));
        while !offset.is_null() {
            let mut params = json!({ "offset": offset });
            if let Some(limit) = limit {
                params["limit"] = json!(limit);
            }
            let page = doc.execute_as("bookmark.list", params, &Origin::agent("a1")).unwrap();
            assert!(page.to_string().len() <= STEP_RESULT_LIMIT, "{} bytes", page.to_string().len());
            let before = read.len();
            titles(&page["bookmarks"], &mut read);
            assert!(read.len() > before && read.len() - before <= limit.unwrap_or(100), "{} bookmarks", read.len() - before);
            offset = page["next"].clone();
            assert!(offset.is_null() || offset == read.len(), "the next page starts after the last bookmark given: {offset}");
        }
        assert_eq!(read, all, "limit {limit:?}");
    }
}
