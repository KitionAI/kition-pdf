//! The people a comment mentions (office-comments-1214, I1): `comment.add`, `comment.reply` and
//! `comment.edit` take `mentions: [{person, name, start, length}]` (the shared `kdm.CommentMentions`,
//! `start` and `length` in UTF-16 units of the body) where the body says "@" + the name, and refuse
//! any other; `comment.list` answers them on each comment (left out when there are none); an edit
//! with `mentions` replaces them, an edit without keeps those whose text it did not touch. The body
//! stays the plain "@Name" in `/Contents`; the people and their ranges are kept beside the file,
//! never in it (no user id goes into a file, KitCommon CM-C13): the session keeps them across saves
//! and the KDM state holds them; a file opened again alone gets them back from the comments part
//! stored with it, for a comment whose text is still the part's.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

/// A mention as the shared reader reads it: person, name, start and length.
type Mentioned = (String, String, u64, u64);

/// A mention of `name` at UTF-16 unit `start`, covering "@" + `name`.
fn mention(person: &str, name: &str, start: usize) -> Value {
    json!({ "person": person, "name": name, "start": start, "length": name.encode_utf16().count() + 1 })
}

/// Every comment of the document, in list order: `(body, mentions)`, `mentions` `null` when the
/// comment has none.
fn comments(doc: &mut PdfDocument) -> Vec<(Value, Value)> {
    let listed = doc.execute("comment.list", json!({})).unwrap();
    listed["threads"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|thread| thread["comments"].as_array().unwrap().clone())
        .map(|c| (c["body"].clone(), c.get("mentions").cloned().unwrap_or(Value::Null)))
        .collect()
}

/// The mentions `comment.list` answers for the comment whose body is `body`.
fn mentions_of(doc: &mut PdfDocument, body: &str) -> Value {
    let all = comments(doc);
    all.iter().find(|(b, _)| b == body).map(|(_, m)| m.clone()).unwrap_or_else(|| panic!("no comment {body:?} in {all:?}"))
}

/// Who writes and changes the comments these tests edit.
const ME: &str = "Ann";

/// A note with `body` and `mentions` (none when `null`) on page 1; answers the thread's id.
fn note(doc: &mut PdfDocument, body: &str, mentions: Value) -> Value {
    // Written as Ann, who changes its text (the caller's own comment, KitCommon CM-C12).
    let mut params = json!({ "page": 1, "kind": "note", "at": [100, 100], "body": body, "author": ME });
    if !mentions.is_null() {
        params["mentions"] = mentions;
    }
    let out = doc.execute("comment.add", params).unwrap();
    out["comment"]["id"].clone()
}

/// The comments part `comment.list` answers in `doc` (Kit UI protocol UI-R8), as a host stores it.
fn part_of(doc: &mut PdfDocument) -> kition_kit::kdm::comments_part::KitionComments {
    let threads = doc.execute("comment.list", json!({})).unwrap()["threads"].clone();
    let part = json!({ "format": "kition-comments/1", "role": "mirror", "file": { "sha256": "0".repeat(64) }, "threads": threads });
    kition_kit::kdm::comments_part::parse(part.to_string().as_bytes()).unwrap()
}

#[test]
fn mentions_are_taken_listed_and_kept_beside_the_file() {
    use kition_kit::comments::CommentMembers;
    let mut doc = PdfDocument::create("Mentions.pdf", 612, 792).unwrap();
    // "😀" is two UTF-16 units: the mention after it starts at 3, as a JavaScript string counts.
    let first = "😀 @Ada Lovelace, ask @李雷";
    let thread = note(&mut doc, first, json!([mention("user:ada", "Ada Lovelace", 3), mention("user:li", "李雷", 22)]));
    let reply = doc.execute("comment.reply", json!({ "id": thread, "body": "Thanks @Bo", "mentions": [mention("user:bo", "Bo", 7)] })).unwrap();
    assert!(reply["comment"]["id"].is_string(), "{reply}");
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [300, 100], "body": "Nobody here" })).unwrap();

    let want = vec![
        (json!(first), json!([mention("user:ada", "Ada Lovelace", 3), mention("user:li", "李雷", 22)])),
        (json!("Thanks @Bo"), json!([mention("user:bo", "Bo", 7)])),
        (json!("Nobody here"), Value::Null),
    ];
    assert_eq!(comments(&mut doc), want, "comment.list answers each comment's mentions, none for a comment without");

    // The KDM state (taken now) holds them, as below.
    let snapshot = doc.snapshot().unwrap();
    // The text stays plain in /Contents; no mention and no user id is in the file.
    let part = part_of(&mut doc);
    let saved = doc.save(None).unwrap();
    let text = String::from_utf8_lossy(&saved);
    assert!(text.contains("(Thanks @Bo)"), "the body is the plain text");
    assert!(!text.contains("/KitionMentions") && !text.contains("user:bo"), "no mention is in the file");
    assert_eq!(comments(&mut doc), want, "the session keeps the mentions across the save");

    // Opened again alone, the file has no mentions; the comments part gives them back.
    let mut reopened = PdfDocument::open("Mentions.pdf", &saved).unwrap();
    assert!(comments(&mut reopened).iter().all(|(_, mentions)| mentions.is_null()), "the file alone mentions no one");
    reopened.reconcile_comments(&part).unwrap();
    assert_eq!(comments(&mut reopened), want, "the comments part gives the mentions back");

    // The KDM state's shared `Comment` objects hold them as `kdm.CommentMentions`.
    let kdm_state = {
        use kition_kit::session::KitModel;
        kition_kit::kdm::KdmState::load(kdm_model::PdfModel::schema(), &snapshot, kition_kit::kdm::ActorId::random()).unwrap()
    };
    let report = kition_kit::kdm::testing::conformance(&kdm_state).unwrap();
    assert!(report.is_clean(), "the KDM state's mentions hold the shared type:\n{report}");
    let read: Vec<(String, Vec<Mentioned>)> = kition_kit::kdm::comment::threads(&kdm_state)
        .unwrap()
        .into_iter()
        .flat_map(|thread| thread.comments)
        .map(|c| (c.body, c.mentions.into_iter().map(|m| (m.person, m.name, m.start, m.length)).collect()))
        .collect();
    assert!(
        read.contains(&(first.to_owned(), vec![("user:ada".into(), "Ada Lovelace".into(), 3, 13), ("user:li".into(), "李雷".into(), 22, 3)])),
        "{read:?}"
    );
    assert!(read.contains(&("Thanks @Bo".to_owned(), vec![("user:bo".into(), "Bo".into(), 7, 3)])), "{read:?}");
    assert!(read.contains(&("Nobody here".to_owned(), vec![])), "{read:?}");
}

#[test]
fn a_mention_the_body_does_not_say_is_refused() {
    let mut doc = PdfDocument::create("Refused.pdf", 612, 792).unwrap();
    let thread = note(&mut doc, "Hi @Ada", json!([mention("user:ada", "Ada", 3)]));
    let body = "Hi @Ada and @Bo";
    let wrong: Vec<(&str, Value)> = vec![
        ("off by one", json!([mention("user:ada", "Ada", 2)])),
        ("another name", json!([{ "person": "user:bob", "name": "Bob", "start": 3, "length": 4 }])),
        ("without the @", json!([{ "person": "user:ada", "name": "Ada", "start": 4, "length": 3 }])),
        ("past the end", json!([mention("user:bo", "Bo", 14)])),
        ("overlapping", json!([mention("user:ada", "Ada", 3), { "person": "user:x", "name": "Ada", "start": 3, "length": 4 }])),
        ("no person", json!([mention("", "Ada", 3)])),
        ("covers nothing", json!([{ "person": "user:ada", "name": "", "start": 3, "length": 0 }])),
        ("not a list", json!("Ada")),
        ("a member missing", json!([{ "person": "user:ada", "name": "Ada", "start": 3 }])),
        ("a negative start", json!([{ "person": "user:ada", "name": "Ada", "start": -1, "length": 4 }])),
    ];
    for (why, mentions) in wrong {
        let before = (doc.revision(), comments(&mut doc));
        let attempts = [
            ("comment.add", json!({ "page": 1, "kind": "note", "at": [100, 300], "body": body, "mentions": mentions })),
            ("comment.reply", json!({ "id": thread, "body": body, "mentions": mentions })),
            ("comment.edit", json!({ "id": thread, "author": ME, "body": body, "mentions": mentions })),
        ];
        for (command, params) in attempts {
            let error = doc.execute(command, params).expect_err(&format!("{command} takes a mention {why}"));
            assert!(error.contains("mention"), "{command}, {why}: the refusal names the mentions: {error}");
            assert_eq!((doc.revision(), comments(&mut doc)), before, "{command}, {why}: nothing changed");
        }
    }
    // The same mentions where the body says them are taken.
    doc.execute(
        "comment.edit",
        json!({ "id": thread, "author": ME, "body": body, "mentions": [mention("user:ada", "Ada", 3), mention("user:bo", "Bo", 12)] }),
    )
    .unwrap();
    assert_eq!(mentions_of(&mut doc, body), json!([mention("user:ada", "Ada", 3), mention("user:bo", "Bo", 12)]));
}

#[test]
fn an_edit_replaces_the_mentions_it_gives_and_keeps_those_its_text_leaves_alone() {
    let mut doc = PdfDocument::create("Edits.pdf", 612, 792).unwrap();
    let thread = note(&mut doc, "Hi @Ada and @Bo", json!([mention("user:bo", "Bo", 12), mention("user:ada", "Ada", 3)]));
    assert_eq!(
        mentions_of(&mut doc, "Hi @Ada and @Bo"),
        json!([mention("user:ada", "Ada", 3), mention("user:bo", "Bo", 12)]),
        "listed in the order the body says them"
    );

    // Without `mentions`: a mention the change does not touch stays, moved with the text.
    doc.execute("comment.edit", json!({ "id": thread, "author": ME, "body": "Hello @Ada and @Bo" })).unwrap();
    assert_eq!(mentions_of(&mut doc, "Hello @Ada and @Bo"), json!([mention("user:ada", "Ada", 6), mention("user:bo", "Bo", 15)]));
    // One the change touches goes.
    doc.execute("comment.edit", json!({ "id": thread, "author": ME, "body": "Hello @Ann and @Bo" })).unwrap();
    assert_eq!(mentions_of(&mut doc, "Hello @Ann and @Bo"), json!([mention("user:bo", "Bo", 15)]));
    // A change of another member (the colour) keeps them.
    doc.execute("comment.edit", json!({ "id": thread, "author": ME, "color": { "rgb": "#FF0000" } })).unwrap();
    assert_eq!(mentions_of(&mut doc, "Hello @Ann and @Bo"), json!([mention("user:bo", "Bo", 15)]));

    // With `mentions`: they replace the comment's, with or without a new body.
    doc.execute("comment.edit", json!({ "id": thread, "author": ME, "mentions": [mention("user:ann", "Ann", 6)] })).unwrap();
    assert_eq!(mentions_of(&mut doc, "Hello @Ann and @Bo"), json!([mention("user:ann", "Ann", 6)]));
    doc.execute(
        "comment.edit",
        json!({ "id": thread, "author": ME, "body": "Hello @Ann and @Bo", "mentions": [mention("user:ann", "Ann", 6), mention("user:bo", "Bo", 15)] }),
    )
    .unwrap();
    assert_eq!(mentions_of(&mut doc, "Hello @Ann and @Bo"), json!([mention("user:ann", "Ann", 6), mention("user:bo", "Bo", 15)]));
    // `[]` removes them all: the list leaves the member out.
    doc.execute("comment.edit", json!({ "id": thread, "author": ME, "mentions": [] })).unwrap();
    assert_eq!(mentions_of(&mut doc, "Hello @Ann and @Bo"), Value::Null);
    // One undo step takes back an edit of the text and its mentions together.
    doc.execute("comment.edit", json!({ "id": thread, "author": ME, "body": "Hey @Cy", "mentions": [mention("user:cy", "Cy", 4)] })).unwrap();
    assert_eq!(mentions_of(&mut doc, "Hey @Cy"), json!([mention("user:cy", "Cy", 4)]));
    doc.execute("edit.undo", json!({})).unwrap();
    assert_eq!(mentions_of(&mut doc, "Hello @Ann and @Bo"), Value::Null);

    // A reply's mentions follow its own edits.
    let reply =
        doc.execute("comment.reply", json!({ "id": thread, "author": ME, "body": "Ask @Dee", "mentions": [mention("user:dee", "Dee", 4)] })).unwrap();
    let reply = reply["comment"]["id"].clone();
    doc.execute("comment.edit", json!({ "id": thread, "author": ME, "comment": reply, "body": "Please ask @Dee" })).unwrap();
    assert_eq!(mentions_of(&mut doc, "Please ask @Dee"), json!([mention("user:dee", "Dee", 11)]));
}

#[test]
fn a_mention_whose_text_another_program_changed_is_not_given_back() {
    use kition_kit::comments::CommentMembers;
    let mut doc = PdfDocument::create("Changed.pdf", 612, 792).unwrap();
    note(&mut doc, "Hi @Ada and @Bo", json!([mention("user:ada", "Ada", 3), mention("user:bo", "Bo", 12)]));
    let part = part_of(&mut doc);
    let saved = doc.save(None).unwrap();
    // Another program changes the text (same length, so the file's offsets stay right).
    let (from, to) = (b"(Hi @Ada and @Bo)".as_slice(), b"(Hi @Ida and @Bo)".as_slice());
    let at = saved.windows(from.len()).position(|w| w == from).expect("the body is in the file as plain text");
    let mut changed = saved.clone();
    changed[at..at + to.len()].copy_from_slice(to);
    let mut reopened = PdfDocument::open("Changed.pdf", &changed).unwrap();
    reopened.reconcile_comments(&part).unwrap();
    assert_eq!(
        comments(&mut reopened),
        vec![(json!("Hi @Ida and @Bo"), Value::Null)],
        "a body changed since the part was taken gets no mention back"
    );
    // The same file unchanged gets them back.
    let mut same = PdfDocument::open("Changed.pdf", &saved).unwrap();
    same.reconcile_comments(&part).unwrap();
    assert_eq!(comments(&mut same), vec![(json!("Hi @Ada and @Bo"), json!([mention("user:ada", "Ada", 3), mention("user:bo", "Bo", 12)]))]);
}

#[test]
fn the_comment_commands_declare_mentions_as_the_shared_type() {
    let doc = PdfDocument::create("Declared.pdf", 612, 792).unwrap();
    let commands = doc.commands();
    for id in ["comment.add", "comment.reply", "comment.edit"] {
        let command = commands.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("no {id}"));
        let schema = command.schema.as_ref().unwrap_or_else(|| panic!("{id} has no schema"));
        let mentions = &schema["mentions"];
        assert_eq!(mentions["x-khp-type"], json!("kdm.CommentMentions"), "{id}: {mentions}");
        assert_eq!(mentions["type"], json!("array"), "{id}: {mentions}");
        let items = &mentions["items"];
        assert_eq!(items["additionalProperties"], json!(false), "{id}: {items}");
        for member in ["person", "name", "start", "length"] {
            assert!(items["properties"].get(member).is_some(), "{id}: no {member} in {items}");
        }
    }
}

#[test]
fn an_agent_mentions_people_and_reads_them_back() {
    let mut doc = PdfDocument::create("Agent.pdf", 612, 792).unwrap();
    note(&mut doc, "Plain", Value::Null);
    let listed = doc.execute_for_agent("comment.list", json!({})).unwrap();
    let thread = listed["threads"][0]["id"].clone();
    doc.execute_for_agent("comment.reply", json!({ "id": thread, "body": "@Ada, see this", "mentions": [mention("user:ada", "Ada", 0)] })).unwrap();
    let listed = doc.execute_for_agent("comment.list", json!({})).unwrap();
    let replies = listed["threads"][0]["comments"].as_array().unwrap();
    assert!(replies[0].get("mentions").is_none(), "{listed}");
    assert_eq!(replies[1]["mentions"], json!([mention("user:ada", "Ada", 0)]), "{listed}");
}
