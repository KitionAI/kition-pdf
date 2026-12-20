//! These necessity rules precede the first execution of this matrix.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
mod common;
mod matrix;

use common::*;
use kition_kit::KitDocument;
use matrix::*;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Address {
    PageNumber,
    PageRange,
    CommentNm,
    /// Was a comment by page and index; comment threads have no address but their id since
    /// `KitCommon 1.0`, so this is the id of the comment the agent read at that place.
    CommentIndex,
    FieldName,
    LinkIndex,
    BookmarkPath,
    BookmarkIndex,
    ContentIndex,
    ImageIndex,
    ParagraphIndex,
    FigureNumber,
    Point,
    Rectangle,
    Whole,
}

fn mine(bytes: &[u8], address: Address) -> Value {
    use Address::*;
    let mut doc = kition_pdf_kit::PdfDocument::open(FILE, bytes).unwrap();
    let cos = open(bytes);
    match address {
        PageNumber => step("page.rotate", json!({"pages":[2],"degrees":180})),
        PageRange => step("page.rotate", json!({"pages":[2,3],"degrees":180})),
        CommentNm | CommentIndex => {
            let notes = doc.execute("comment.list", json!({"page":2})).unwrap();
            let note = notes["threads"].as_array().unwrap().iter().find(|n| n["comments"][0]["body"] == "note 2").unwrap();
            step("comment.edit", json!({"id":note["id"],"body":"mine"}))
        }
        FieldName => step("form.fill", json!({"values":{"F2":"mine"}})),
        LinkIndex => {
            let links = doc.execute("link.list", json!({})).unwrap();
            let l = links["links"].as_array().unwrap().iter().find(|l| l["page"] == 2).unwrap();
            step("link.edit", json!({"page":2,"index":l["index"],"url":"https://example.com/mine"}))
        }
        BookmarkPath => step("bookmark.add", json!({"page":2,"parent":[2],"title":"Mine"})),
        BookmarkIndex => step("bookmark.add", json!({"page":2,"position":2,"title":"Mine"})),
        ContentIndex => step("content.set", json!({"page":2,"index":1,"text":"Mine"})),
        ImageIndex => step("image.edit", json!({"page":2,"image":1,"rotation":90})),
        ParagraphIndex => step("text.edit", json!({"page":2,"paragraph":1,"text":"Mine"})),
        FigureNumber => step("accessibility.setAlt", json!({"figure":figure(&cos,2).num,"alt":"Mine"})),
        Point => step("comment.add", json!({"page":2,"kind":"note","at":[220,180],"body":"mine"})),
        Rectangle => step("redaction.mark", json!({"page":2,"frame": { "x": 60, "y": 40, "width": 200, "height": 50 }})),
        Whole => step("file.protect", json!({"openPassword":"matrix-password"})),
    }
}

// An agent names every page, link, field and bookmark by id ([`kition_pdf_kit`]'s agent
// interface): the object it observed, wherever it is now. A page moved, inserted or deleted
// before it does not displace it; it is refused only when it is gone (`deleted`) or a member it
// rests on changed. Page content is named by its page's id and its place in the page's list; a
// point or rectangle by its page's id. A bookmark's `position` among its siblings stays a place.
// Unheld members merge. Content without stored identity holds the complete listed item;
// paragraph editing also removes overlapping text. Figure numbers are PDF object numbers, not
// ordinal list indexes.
fn want(a: Address, c: Change) -> Expected {
    use Address::*;
    use Kind::*;
    let n = c.page;
    if c.kind == Rewrite {
        return if matches!(a, ContentIndex | ImageIndex | ParagraphIndex | FigureNumber | Rectangle | Whole) { U } else { A };
    }
    if a == Whole {
        return C;
    }
    if c.kind == Property || c.kind == Incremental {
        return A;
    }
    let page_address = !matches!(a, CommentNm | CommentIndex | FieldName | FigureNumber);
    let target = n == 2 || (a == PageRange && n == 3);
    if page_address && c.kind == DeletePage && target {
        // The page the agent named is gone. Refusing a range, the guard also lists its other
        // page, which moved up the list (by number that page was `relocated` too).
        // Under B2, which went to that page, the parent changed too (it goes to none now).
        return match a {
            PageRange if n == 2 => Expected { reason: "deleted+relocated" },
            BookmarkPath => Expected { reason: "changed+deleted" },
            _ => D,
        };
    }
    if matches!(a, CommentNm | CommentIndex) && c.kind == DeletePage && n == 2 {
        return D;
    }
    if a == FieldName && c.kind == DeletePage && n == 2 {
        // The fixture retains F2 and its widget in /Fields. redraw uses the
        // widget rectangle and /MK, not its optional page association.
        return A;
    }
    if matches!(a, Point | Rectangle | ImageIndex | ParagraphIndex) && target && matches!(c.kind, Rotate | Box) {
        return C;
    }
    if matches!(a, PageNumber | PageRange) && target && c.kind == Rotate {
        return C;
    }
    match a {
        CommentNm | CommentIndex if n == 2 => match c.kind {
            CommentText => C, // same-field rule: contents is replaced
            DeleteComment => D,
            _ => A,
        },
        // The field keeps its stored id; its name is in the facts the fill writes (calculations
        // name their inputs by name), which the rename changes.
        FieldName if n == 2 && c.kind == FieldRename => C,
        FieldName if n == 2 && c.kind == FieldType => C,
        FieldName if n == 2 && c.kind == FieldValue => C, // same-field rule
        // F2 is plain text: choice options and the Required bit (2) are neither
        // replaced nor consumed by assigning its value.
        FieldName if n == 2 && matches!(c.kind, FieldOptions | FieldFlags) => A,
        // form.fill names the field by its name (the fields protocol): a name that names nothing
        // any more cannot be tied to the deleted field, so the fact of that name refuses it.
        FieldName if n == 2 && c.kind == DeleteField => C,
        // The link is named by id: an annotation added or removed before it moves it in
        // /Annots, not out of the write.
        LinkIndex if n == 2 => match c.kind {
            LinkTarget => C, // same-field rule: action is replaced
            DeleteLink => D,
            _ => A,
        },
        // The parent is named by id: moving a bookmark does not change which one it is; a
        // bookmark's id is its titles, so renaming the parent leaves no bookmark with that id.
        BookmarkPath => match c.kind {
            BookmarkRename if n == 2 => R,
            _ => A,
        },
        // `position` is a place among the siblings.
        BookmarkIndex => match c.kind {
            BookmarkMove if n != 3 => R,
            _ => A,
        },
        ContentIndex if n == 2 && matches!(c.kind, Text | DeleteText) => C,
        ImageIndex if n == 2 && c.kind == ImagePixels => C,
        ParagraphIndex if n == 2 && matches!(c.kind, Text | DeleteText) => C,
        Rectangle if n == 2 && matches!(c.kind, Text | DeleteText) => C,
        FigureNumber if n == 2 && c.kind == FigureAlt => C, // same-field rule
        // set_alt checks /S through RoleMap; page membership and geometry are
        // neither replaced nor consumed (unlike decorative).
        FigureNumber if n == 2 && matches!(c.kind, DeletePage | Rotate | Box) => A,
        _ => A,
    }
}

async fn family(addresses: &[Address]) {
    let base = matrix::fixture();
    let columns = changes();
    let mut bad = Vec::new();
    for &a in addresses {
        let mut totals = Totals::default();
        for writer in WRITERS {
            for &change in &columns {
                let bytes = initial(&base, change);
                let theirs = mutate(&bytes, writer, change);
                cell(&bytes, &theirs, mine(&bytes, a), want(a, change), &format!("address/{a:?}/{writer:?}/{change:?}"), &mut totals).await;
            }
        }
        println!("address family {a:?}: {totals:?}");
        if !totals.clean() {
            bad.push(format!("{a:?}: {totals:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

macro_rules! address_test {
    ($name:ident,$address:ident) => {
        #[tokio::test(flavor = "multi_thread")]
        async fn $name() {
            family(&[Address::$address]).await;
        }
    };
}
address_test!(page_number, PageNumber);
address_test!(page_range, PageRange);
address_test!(comment_nm, CommentNm);
address_test!(comment_index, CommentIndex);
address_test!(field_name, FieldName);
address_test!(link_index, LinkIndex);
address_test!(bookmark_path, BookmarkPath);
address_test!(bookmark_index, BookmarkIndex);
address_test!(content_index, ContentIndex);
address_test!(image_index, ImageIndex);
address_test!(paragraph_index, ParagraphIndex);
address_test!(figure_number, FigureNumber);
address_test!(point, Point);
address_test!(rectangle, Rectangle);
address_test!(whole, Whole);

async fn regression(pairs: &[(Address, Kind)]) {
    let bytes = matrix::fixture();
    let mut totals = Totals::default();
    for writer in WRITERS {
        for &(address, kind) in pairs {
            let change = Change { kind, page: 2 };
            let theirs = mutate(&bytes, writer, change);
            cell(&bytes, &theirs, mine(&bytes, address), want(address, change), &format!("regression/{address:?}/{writer:?}/{kind:?}"), &mut totals)
                .await;
        }
    }
    assert!(totals.clean(), "{totals:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn regression_same_field() {
    regression(&[
        (Address::CommentNm, Kind::CommentText),
        (Address::CommentIndex, Kind::CommentText),
        (Address::FieldName, Kind::FieldValue),
        (Address::LinkIndex, Kind::LinkTarget),
        (Address::FigureNumber, Kind::FigureAlt),
    ])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn regression_absolute_assignments() {
    regression(&[(Address::CommentNm, Kind::CommentText), (Address::CommentIndex, Kind::CommentText), (Address::LinkIndex, Kind::LinkTarget)]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn regression_figure_assignment() {
    regression(&[
        (Address::FigureNumber, Kind::FigureAlt),
        (Address::FigureNumber, Kind::DeletePage),
        (Address::FigureNumber, Kind::Rotate),
        (Address::FigureNumber, Kind::Box),
    ])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn regression_fill_inputs() {
    regression(&[
        (Address::FieldName, Kind::FieldValue),
        (Address::FieldName, Kind::FieldOptions),
        (Address::FieldName, Kind::FieldFlags),
        (Address::FieldName, Kind::DeletePage),
        (Address::FieldName, Kind::FieldType),
    ])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn regression_displaced_content_reasons() {
    let bytes = matrix::fixture();
    let mut totals = Totals::default();
    for writer in WRITERS {
        for change in changes()
            .into_iter()
            .filter(|c| matches!((c.kind, c.page), (Kind::MovePage, 1 | 2 | 4) | (Kind::DeletePage, 1 | 2) | (Kind::InsertPage, 1 | 2)))
        {
            let theirs = mutate(&bytes, writer, change);
            for address in [Address::ContentIndex, Address::ImageIndex, Address::ParagraphIndex, Address::Rectangle] {
                cell(
                    &bytes,
                    &theirs,
                    mine(&bytes, address),
                    want(address, change),
                    &format!("displaced/{address:?}/{writer:?}/{change:?}"),
                    &mut totals,
                )
                .await;
            }
        }
    }
    assert_eq!(totals.cells, 56);
    assert!(totals.clean(), "{totals:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn drawing_stream_edits_without_private_metadata() {
    let bytes = matrix::fixture();
    let mut totals = Totals::default();
    for writer in WRITERS {
        for page in 1..=4 {
            let theirs = mutate(&bytes, writer, Change { kind: Kind::DrawingText, page });
            for command in ["content.set", "content.delete"] {
                let params = if command == "content.set" { json!({"page":2,"index":1,"text":"Mine"}) } else { json!({"page":2,"index":1}) };
                cell(
                    &bytes,
                    &theirs,
                    step(command, params),
                    if page == 2 { C } else { A },
                    &format!("drawing-stream/{command}/{writer:?}/{page}"),
                    &mut totals,
                )
                .await;
            }
        }
    }
    println!("drawing stream supplement: {totals:?}");
    assert!(totals.clean(), "{totals:?}");
}

/// The agent names the field by its name (form.fill takes names, the fields protocol): the
/// colleague deleted that field, so the name names nothing and the write is refused by the facts
/// of that name (`changed` on `pdf`), which cannot be tied to the deleted field.
#[tokio::test(flavor = "multi_thread")]
async fn waiting_for_sdk_deleted_named_field_identity() {
    let bytes = matrix::fixture();
    for writer in WRITERS {
        let f = Fixture::from_bytes(&bytes, Default::default());
        let (_, basis) = f.inspect().await;
        let theirs = mutate(&bytes, writer, Change { kind: Kind::DeleteField, page: 2 });
        std::fs::write(f.file(), &theirs).unwrap();
        let refused = f.refused("run", json!({"basis":basis,"steps":[mine(&bytes,Address::FieldName)]})).await;
        assert_eq!(reasons(&refused), "changed", "{refused}");
        assert!(refused["conflicts"].as_array().unwrap().iter().all(|c| c["id"] == "pdf"), "{refused}");
        assert_eq!(std::fs::read(f.file()).unwrap(), theirs);
        f.shutdown().await;
    }
}

/// The agent names the field by the id it observed, which the field keeps when the colleague
/// renames it: the write rests on the field, not on its name, and is refused only by the facts
/// it writes, which name the field (calculations name their inputs by name): `changed` on `pdf`
/// (by name the necessity was `relocated`, which the guard could not tell).
#[tokio::test(flavor = "multi_thread")]
async fn waiting_for_sdk_renamed_named_field_identity() {
    let bytes = matrix::fixture();
    let change = Change { kind: Kind::FieldRename, page: 2 };
    assert_eq!(want(Address::FieldName, change).reason, "changed");
    for writer in WRITERS {
        let f = Fixture::from_bytes(&bytes, Default::default());
        let (_, basis) = f.inspect().await;
        let theirs = mutate(&bytes, writer, change);
        std::fs::write(f.file(), &theirs).unwrap();
        let refused = f.refused("run", json!({"basis":basis,"steps":[mine(&bytes,Address::FieldName)]})).await;
        assert_eq!(reasons(&refused), "changed");
        assert!(refused["conflicts"].as_array().unwrap().iter().all(|c| c["id"] == "pdf"));
        assert_eq!(std::fs::read(f.file()).unwrap(), theirs);
        f.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn unavailable_stored_id_addresses_are_rejected() {
    let bytes = matrix::fixture();
    let doc = kition_pdf_kit::PdfDocument::open(FILE, &bytes).unwrap();
    let objects = doc.objects();
    let p = &objects.pages[1];
    // A link is named by its id, and `link.edit` takes it as its target (`on`): the step edits
    // that link (by page and index it took no `on`, and was refused like the others).
    let link = format!("link:{}", p.links[0].id);
    let f = Fixture::from_bytes(&bytes, Default::default());
    let (_, basis) = f.inspect().await;
    f.ok("run", json!({"basis":basis,"steps":[{"command":"link.edit","params":{"url":"https://example.org/mine"},"on":[link]}]})).await;
    let links = read_on_disk(&f.file(), "link.list", json!({}));
    let edited = links["links"].as_array().unwrap().iter().filter(|l| l["url"] == "https://example.org/mine").count();
    assert_eq!(edited, 1, "{links}");
    assert_eq!(on_disk(&f.file()).objects().pages[1].links[0].fields["url"], "https://example.org/mine", "the link named by `on`");
    f.shutdown().await;
    for (command, params, id) in [
        ("page.rotate", json!({"degrees":90}), format!("page:{}", p.id)),
        ("form.setProps", json!({"label":"mine"}), format!("field:{}", objects.fields[1].id)),
        ("bookmark.add", json!({"page":2,"title":"Mine"}), "bookmark:B2".into()),
    ] {
        let f = Fixture::from_bytes(&bytes, Default::default());
        let (_, basis) = f.inspect().await;
        let got = f.call("run", json!({"basis":basis,"steps":[{"command":command,"params":params,"on":[id]}]})).await;
        assert!(got.is_err(), "{command} unexpectedly accepts a stored-id target: {got:?}");
        assert_eq!(std::fs::read(f.file()).unwrap(), bytes);
        println!("unavailable address {command}: {got:?}");
        f.shutdown().await;
    }
}
