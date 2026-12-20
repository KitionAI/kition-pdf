//! Drive the same synchronous ports as the SDK's Wasm and headless dispatch.
use super::*;
use kition_kit::kdm::live_port::LiveRequest;

fn write(doc: &mut PdfDocument, request: LiveRequest) -> Damage {
    request.through(|key| doc.import_changes(key), str::to_owned).unwrap()
}

fn export(doc: &mut PdfDocument) -> Vec<u8> {
    LiveRequest::Export.through(|key| doc.export_changes(key), str::to_owned).unwrap()
}

fn submit(docs: &mut [PdfDocument], author: usize, seq: u64) {
    let changes = export(&mut docs[author]);
    assert!(!changes.is_empty(), "local command exported at {seq}");
    let blobs = docs[author].blobs().unwrap();
    for (i, doc) in docs.iter_mut().enumerate() {
        if i == author {
            write(doc, LiveRequest::Accept(seq, changes.clone()));
        } else {
            doc.add_blobs(&blobs).unwrap();
            write(doc, LiveRequest::Receive(seq, changes.clone(), None));
        }
    }
}

fn reopen(doc: &mut PdfDocument, seq: u64) -> PdfDocument {
    let version = doc.version().unwrap();
    let file = doc.save(None).unwrap();
    let snapshot = doc.snapshot().unwrap();
    let mut peer = PdfDocument::open_with_kdm_state("test.pdf", &file, &snapshot, &doc.blobs().unwrap()).unwrap();
    assert_eq!(peer.version().unwrap(), version, "matching checkpoint opens without an import");
    assert_eq!(peer.snapshot().unwrap(), snapshot);
    assert_eq!(peer.save(None).unwrap(), file);
    assert!(!peer.dirty());
    write(&mut peer, LiveRequest::Start(seq));
    assert!(export(&mut peer).is_empty());
    peer
}

/// Who writes the notes [`pair`] makes and changes their text ([`edit`]; KitCommon CM-C12: only a
/// comment's author changes its text).
const AUTHOR: &str = "Ann";

fn pair() -> Vec<PdfDocument> {
    let mut original = PdfDocument::create("test.pdf", 600, 800).unwrap();
    original.execute("page.insertBlank", json!({"at":2})).unwrap();
    for page in [1, 2] {
        original.execute("comment.add", json!({"page":page,"kind":"note","at":[45,60],"body":format!("n{page}"),"author":AUTHOR})).unwrap();
    }
    let mut doc = PdfDocument::open("test.pdf", &original.save(None).unwrap()).unwrap();
    let peer = reopen(&mut doc, 0);
    write(&mut doc, LiveRequest::Start(0));
    vec![doc, peer]
}

fn bodies(doc: &mut PdfDocument) -> Vec<(String, String)> {
    let result = doc.execute("comment.list", json!({})).unwrap();
    result["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["id"].as_str().unwrap().into(), t["comments"][0]["body"].as_str().unwrap().into()))
        .collect()
}
fn edit(doc: &mut PdfDocument, id: &str, text: &str) {
    doc.execute("comment.edit", json!({"id":id,"body":text,"author":AUTHOR})).unwrap();
}

#[test]
fn same_gap_typing_and_personal_undo() {
    let mut docs = pair();
    let id = bodies(&mut docs[0]).into_iter().find(|(_, body)| body == "n1").unwrap().0;
    edit(&mut docs[0], &id, "n界1");
    edit(&mut docs[1], &id, "n😀1");
    submit(&mut docs, 0, 1);
    submit(&mut docs, 1, 2);
    for doc in &mut docs {
        let actual = bodies(doc);
        assert!(actual.contains(&(id.clone(), "n界😀1".into())), "{actual:?}");
    }
    assert!(docs[0].undo().unwrap().0);
    submit(&mut docs, 0, 3);
    for doc in &mut docs {
        assert!(bodies(doc).contains(&(id.clone(), "n😀1".into())));
    }
}

#[test]
fn three_writers_checkpoint_and_mixed_commands() {
    let mut docs = pair();
    let items = bodies(&mut docs[0]);
    edit(&mut docs[0], &items[0].0, "first");
    edit(&mut docs[1], &items[1].0, "second");
    submit(&mut docs, 1, 1);
    submit(&mut docs, 0, 2);
    assert!(bodies(&mut docs[0]).contains(&(items[1].0.clone(), "second".into())));
    let late = reopen(&mut docs[1], 2);
    docs.push(late);
    let mut rng = 7321u32;
    for seq in 3..=50 {
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        let who = (rng >> 9) as usize % 3;
        let page = 1 + (rng >> 18) % 2;
        let id = &items[page as usize - 1].0;
        match rng % 3 {
            0 => edit(&mut docs[who], id, &format!("step {seq}")),
            1 => {
                docs[who].execute("comment.move", json!({"id":id,"anchor":{"page":page.to_string(),"point":{"x":seq,"y":60}}})).unwrap();
            }
            _ => {
                docs[who].execute("comment.add", json!({"page":page,"at":[40,60],"kind":"note","body":format!("new {seq}")})).unwrap();
            }
        }
        submit(&mut docs, who, seq);
    }
    let snapshot = docs[0].snapshot().unwrap();
    let file = docs[0].save(None).unwrap();
    for doc in &mut docs {
        assert!(doc.save(None).unwrap() == file, "all live PDFs are byte-identical");
        assert_eq!(doc.snapshot().unwrap(), snapshot);
        reopen(doc, 50);
    }
}

#[test]
fn undo_a_multi_page_rotation_keeps_a_peers_comment() {
    let mut docs = pair();
    docs[0].execute("page.rotate", json!({"pages":[1,2],"degrees":90})).unwrap();
    docs[1].execute("comment.add", json!({"page":2,"at":[40,40],"kind":"note","body":"keep me"})).unwrap();
    submit(&mut docs, 0, 1);
    submit(&mut docs, 1, 2);
    assert!(docs[0].undo().unwrap().0);
    submit(&mut docs, 0, 3);
    for doc in &mut docs {
        assert!(bodies(doc).iter().any(|(_, body)| body == "keep me"));
        assert!(doc.auto.session().kdm(doc.id).unwrap().projection().pages.iter().all(|p| p.fields["rotation"] == 0));
    }
}

#[test]
fn simultaneous_additions_on_one_page_keep_both_and_report_the_touched_ids() {
    let mut docs = pair();
    let mut observer = reopen(&mut docs[0], 0);
    for (index, doc) in docs.iter_mut().enumerate() {
        doc.execute("comment.add", json!({"page":1,"kind":"note","at":[60,70],"body":format!("new {index}")})).unwrap();
    }
    let a = export(&mut docs[0]);
    submit(&mut docs, 0, 1);
    let b = export(&mut docs[1]);
    submit(&mut docs, 1, 2);
    let report = LiveRequest::TouchedObjects(vec![a, b]).through(|key| observer.export_changes(key), str::to_owned).unwrap();
    let touched: Vec<Vec<String>> = serde_json::from_slice(&report).unwrap();
    for (index, ids) in touched.iter().enumerate() {
        let wanted = format!("new {index}");
        let rows = bodies(&mut docs[0]);
        // The thread's id is `thread:` and its annotation's own id, which the annotation holds.
        let thread = rows.iter().find(|(_, body)| *body == wanted).unwrap().0.clone();
        let id = thread.strip_prefix("thread:").unwrap_or(&thread).to_owned();
        let kdm_state = docs[0].auto.session().kdm(docs[0].id).unwrap().kdm_state();
        assert!(
            kdm_state
                .objects_of_type("Annotation")
                .iter()
                .any(|object| kdm_state.get(object, "id").unwrap() == id && ids.contains(&object.to_string()))
        );
    }
    assert_eq!(docs[0].snapshot().unwrap(), docs[1].snapshot().unwrap());
    let file = docs[0].save(None).unwrap();
    assert!(docs[1].save(None).unwrap() == file, "peer numbering and save bytes converge");
    assert!(docs[0].undo().unwrap().0);
    submit(&mut docs, 0, 3);
    for doc in &mut docs {
        let rows = bodies(doc);
        assert!(rows.iter().any(|(_, body)| body == "new 1"));
        assert!(!rows.iter().any(|(_, body)| body == "new 0"));
        reopen(doc, 3);
    }
}

#[test]
fn unlocked_typing_preserves_a_concurrent_frame_move_in_both_orders() {
    for mover in [0, 1] {
        let mut docs = pair();
        let id = bodies(&mut docs[0]).into_iter().find(|(_, body)| body == "n1").unwrap().0;
        docs[mover].execute("comment.move", json!({"id":id,"anchor":{"page":"1","point":{"x":100,"y":150}}})).unwrap();
        edit(&mut docs[1 - mover], &id, "n1 text");
        submit(&mut docs, 0, 1);
        submit(&mut docs, 1, 2);
        for doc in &mut docs {
            let listing = doc.execute("comment.list", json!({})).unwrap();
            let item = listing["threads"].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap();
            assert_eq!(item["frame"]["x"].as_f64(), Some(100.0), "frame survives pending typing");
            assert_eq!(item["comments"][0]["body"], "n1 text");
        }
    }
}
