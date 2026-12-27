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

/// The thread whose first comment says `body`, by the id `comment.list` gives it.
fn thread_saying(doc: &mut PdfDocument, body: &str) -> Value {
    let listed = doc.execute("comment.list", json!({})).unwrap();
    listed["threads"].as_array().unwrap().iter().find(|thread| thread["comments"][0]["body"] == body).unwrap()["id"].clone()
}

/// The thread whose first comment says `body`, by the id `comment.list` gives an agent
/// (`thread:<id>`), which an agent's call names it by.
fn thread_saying_as(doc: &mut PdfDocument, body: &str, origin: &kition_kit::kdm::Origin) -> Value {
    let listed = doc.execute_as("comment.list", json!({}), origin).unwrap();
    listed["threads"].as_array().unwrap().iter().find(|thread| thread["comments"][0]["body"] == body).unwrap()["id"].clone()
}

/// A comment's text is changed only by its author, in every role (KitCommon CM-C12): a person's
/// call that names no one is the person the session serves (`setCommentName`), and a name the call
/// gives does not make another's comment theirs. Another's comment is still an editor's to
/// restyle and delete.
#[test]
fn a_comments_text_is_changed_only_by_its_author_whoever_the_call_names() {
    use kition_kit::comments::{CommentMembers, Role};
    let mut doc = PdfDocument::create("Rights.pdf", 612, 792).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [100, 100], "body": "Ann's", "author": "user:ann", "name": "Ann" })).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [300, 100], "body": "Cy's", "name": "Cy" })).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [100, 300], "body": "Bo's", "name": "Bo" })).unwrap();
    doc.set_comment_role(Role::Edit);
    doc.set_comment_name("Bo");
    for body in ["Ann's", "Cy's"] {
        let thread = thread_saying(&mut doc, body);
        let refused = doc.execute("comment.edit", json!({ "id": thread, "body": "Bo was here" })).unwrap_err();
        assert!(refused.contains("only by its author"), "{body}: {refused}");
        let refused = doc.execute("comment.edit", json!({ "id": thread, "mentions": [] })).unwrap_err();
        assert!(refused.contains("only by its author"), "{body}: {refused}");
    }
    let cy = thread_saying(&mut doc, "Cy's");
    let refused = doc.execute("comment.edit", json!({ "id": cy, "body": "Cy, says Bo", "name": "Cy" })).unwrap_err();
    assert!(refused.contains("only by its author"), "naming Cy does not make Cy's comment Bo's: {refused}");
    let bo = thread_saying(&mut doc, "Bo's");
    doc.execute("comment.edit", json!({ "id": bo, "body": "Bo's, edited" })).unwrap();
    doc.execute("comment.edit", json!({ "id": cy, "color": { "rgb": "#FF0000" } })).unwrap();
    doc.execute("comment.delete", json!({ "id": cy })).unwrap();
    let bodies: Vec<Value> = comments(&mut doc).into_iter().map(|(body, _, _)| body).collect();
    assert_eq!(bodies.len(), 2, "{bodies:?}");
    assert!(bodies.contains(&json!("Ann's")) && bodies.contains(&json!("Bo's, edited")), "{bodies:?}");
}

/// A step the editor runs for the person (an `ai/run` origin, `kition_kit::comments::RUN_LABEL`)
/// names no agent: what it writes carries the person's name (`setCommentName`); any other agent
/// keeps its own. Either writes as itself, the person's agent.
#[test]
fn a_step_the_editor_runs_for_the_person_carries_their_name() {
    use kition_kit::comments::{CommentMembers, RUN_LABEL};
    use kition_kit::kdm::Origin;
    let mut doc = PdfDocument::create("Steps.pdf", 612, 792).unwrap();
    doc.set_comment_name("Robin");
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [100, 100], "body": "First", "name": "Robin" })).unwrap();
    let run_step = Origin::agent("person:robin").with_label(RUN_LABEL);
    let thread = doc.execute_as("comment.list", json!({}), &run_step).unwrap()["threads"][0]["id"].clone();
    doc.execute_as("comment.reply", json!({ "id": thread, "body": "From the page" }), &run_step).unwrap();
    let other = Origin::agent("person:robin").with_label("claude-code-x3k9");
    doc.execute_as("comment.reply", json!({ "id": thread, "body": "From an agent" }), &other).unwrap();
    let replies: Vec<_> = comments(&mut doc).into_iter().filter(|c| c.0 != "First").collect();
    assert_eq!(
        replies,
        [(json!("From the page"), json!("agent:robin"), json!("Robin")), (json!("From an agent"), json!("agent:robin"), json!("claude-code-x3k9"))]
    );
}

/// A step the editor runs for the person (`ai/run`) is an agent's under CM-C12: it changes the text of
/// what it wrote only, not of the person's comments, whose name it carries.
#[test]
fn a_step_the_editor_runs_for_the_person_changes_only_its_own_text() {
    use kition_kit::comments::{CommentMembers, RUN_LABEL, Role};
    use kition_kit::kdm::Origin;
    let mut doc = PdfDocument::create("StepRights.pdf", 612, 792).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [100, 100], "body": "Ann's", "name": "Ann" })).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [300, 100], "body": "Robin's", "name": "Robin" })).unwrap();
    doc.set_comment_role(Role::Edit);
    doc.set_comment_name("Robin");
    let run_step = Origin::agent("person:robin").with_label(RUN_LABEL);
    let ann = thread_saying_as(&mut doc, "Ann's", &run_step);
    let refused = doc.execute_as("comment.edit", json!({ "id": ann, "body": "Robin's step was here" }), &run_step).unwrap_err();
    assert!(refused.contains("only by its author"), "{refused}");
    let refused = doc.execute_as("comment.edit", json!({ "id": ann, "body": "Named Ann", "name": "Ann" }), &run_step).unwrap_err();
    assert!(refused.contains("only by its author"), "naming Ann does not make Ann's comment the step's: {refused}");
    let robin = thread_saying_as(&mut doc, "Robin's", &run_step);
    let refused = doc.execute_as("comment.edit", json!({ "id": robin, "body": "Robin's, edited" }), &run_step).unwrap_err();
    assert!(refused.contains("only by its author"), "the person's name does not make the person's comment the step's: {refused}");
    let page = doc.agent_inspect().unwrap()["pages"][0]["id"].clone();
    let place = json!({ "page": page, "point": { "x": 100, "y": 300 } });
    doc.execute_as("comment.add", json!({ "anchor": place, "body": "The step's" }), &run_step).unwrap();
    let own = thread_saying_as(&mut doc, "The step's", &run_step);
    doc.execute_as("comment.edit", json!({ "id": own, "body": "The step's, edited" }), &run_step).unwrap();
    let bodies: Vec<Value> = comments(&mut doc).into_iter().map(|(body, _, _)| body).collect();
    assert_eq!(bodies.len(), 3, "{bodies:?}");
    for kept in ["Ann's", "Robin's", "The step's, edited"] {
        assert!(bodies.contains(&json!(kept)), "{kept}: {bodies:?}");
    }
}

/// Who changes a comment's text comes from the session's origin, as the shared comment commands
/// take it (`kition_kit::comments::Caller::serving`), not from what the call says (KitCommon
/// CM-C12): an agent is its principal and its own label, so it changes the text of its own
/// comments only, whatever `name` it gives; an `author` that is not the caller's own principal is
/// refused unless a person gives it (the editor naming its person, CM-C5).
#[test]
fn an_agents_identity_is_its_origins_not_the_calls() {
    use kition_kit::comments::{CommentMembers, Role};
    use kition_kit::kdm::Origin;
    let mut doc = PdfDocument::create("AgentRights.pdf", 612, 792).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [100, 100], "body": "Ann's", "author": "user:ann", "name": "Ann" })).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [300, 100], "body": "Cy's", "name": "Cy" })).unwrap();
    doc.set_comment_role(Role::Edit);
    let agent = Origin::agent("person:local").with_label("claude-code-x3k9");
    let thread = thread_saying_as(&mut doc, "Cy's", &agent);
    doc.execute_as("comment.reply", json!({ "id": thread, "body": "The agent's" }), &agent).unwrap();
    for body in ["Ann's", "Cy's"] {
        let id = thread_saying_as(&mut doc, body, &agent);
        let refused = doc.execute_as("comment.edit", json!({ "id": id, "body": "The agent was here" }), &agent).unwrap_err();
        assert!(refused.contains("only by its author"), "{body}: {refused}");
    }
    let cy = thread_saying_as(&mut doc, "Cy's", &agent);
    let refused = doc.execute_as("comment.edit", json!({ "id": cy, "body": "Cy, says the agent", "name": "Cy" }), &agent).unwrap_err();
    assert!(refused.contains("only by its author"), "a name the agent gives does not make Cy's comment its own: {refused}");
    let ann = thread_saying_as(&mut doc, "Ann's", &agent);
    let refused = doc.execute_as("comment.edit", json!({ "id": ann, "body": "Ann, says the agent", "author": "user:ann" }), &agent).unwrap_err();
    assert!(refused.contains("not the caller"), "an agent names no other author: {refused}");
    // Its own reply (written with its label, as `agent:local`) is its to change.
    let listed = doc.execute_as("comment.list", json!({}), &agent).unwrap();
    let reply = listed["threads"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|thread| thread["comments"].as_array().unwrap().clone())
        .find(|comment| comment["body"] == "The agent's")
        .unwrap()["id"]
        .clone();
    doc.execute_as("comment.edit", json!({ "id": cy, "comment": reply, "body": "The agent's, edited" }), &agent).unwrap();
    let bodies: Vec<Value> = comments(&mut doc).into_iter().map(|(body, _, _)| body).collect();
    assert!(bodies.contains(&json!("The agent's, edited")) && bodies.contains(&json!("Cy's")) && bodies.contains(&json!("Ann's")), "{bodies:?}");
}

/// A call that names no one (no `setCommentName`, no `author`) has no identity a comment could be
/// matched by: it changes the text of no comment, not even one written without a name, and still
/// restyles and deletes as its role allows. Naming the author the comment holds (as the editor
/// passes its person's identity) makes it theirs.
#[test]
fn a_call_that_names_no_one_changes_no_comments_text() {
    use kition_kit::comments::{CommentMembers, Role};
    let mut doc = PdfDocument::create("Nameless.pdf", 612, 792).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [100, 100], "body": "Cy's", "name": "Cy" })).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [300, 100], "body": "Nobody's" })).unwrap();
    doc.set_comment_role(Role::Edit);
    for body in ["Cy's", "Nobody's"] {
        let id = thread_saying(&mut doc, body);
        let refused = doc.execute("comment.edit", json!({ "id": id, "body": "edited" })).unwrap_err();
        assert!(refused.contains("only by its author"), "{body}: {refused}");
        let refused = doc.execute("comment.edit", json!({ "id": id, "body": "edited", "name": "Cy" })).unwrap_err();
        assert!(refused.contains("only by its author"), "{body}: a name the call gives is no identity: {refused}");
    }
    let cy = thread_saying(&mut doc, "Cy's");
    doc.execute("comment.edit", json!({ "id": cy, "color": { "rgb": "#FF0000" } })).unwrap();
    doc.execute("comment.edit", json!({ "id": cy, "body": "Cy's, edited", "author": "Cy" })).unwrap();
    let nobody = thread_saying(&mut doc, "Nobody's");
    doc.execute("comment.delete", json!({ "id": nobody })).unwrap();
    let bodies: Vec<Value> = comments(&mut doc).into_iter().map(|(body, _, _)| body).collect();
    assert_eq!(bodies, [json!("Cy's, edited")]);
}

/// The comment commands name a thread `thread:<id>` and a comment `comment:<id>`, the tool ids the
/// object model declares for them (KitModel M23): `comment.list`, the answers and the comments part
/// carry them, for the editor and agents alike; a bare id, or a comment's id where a thread's is
/// asked, is refused, and an edit by the ids changes the comment (KitCommon CM-C1, document-data
/// review 2 #11).
#[test]
fn threads_and_comments_are_named_by_their_prefixed_ids_only() {
    use kition_kit::comments::OwnComments;
    let mut doc = PdfDocument::create("Ids.pdf", 612, 792).unwrap();
    let made = doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [100, 100], "body": "Here", "author": "Ann" })).unwrap();
    let thread = made["comment"]["id"].as_str().unwrap().to_owned();
    assert!(thread.starts_with("thread:"), "comment.add answers the thread's id: {made}");
    let listed = doc.execute("comment.list", json!({})).unwrap();
    let first = listed["threads"][0]["comments"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(listed["threads"][0]["id"], json!(thread), "{listed}");
    let annotation = thread.strip_prefix("thread:").unwrap();
    assert_eq!(first, format!("comment:{annotation}"), "the thread's first comment is its annotation: {listed}");
    let reply = doc.execute("comment.reply", json!({ "id": thread, "body": "There", "author": "Bo" })).unwrap()["comment"]["id"].clone();
    assert!(reply.as_str().is_some_and(|id| id.starts_with("comment:")), "{reply}");
    // The comments part holds the same ids.
    let part = doc.comment_list().unwrap();
    assert_eq!(part["threads"][0]["id"], json!(thread), "{part}");
    let ids: Vec<&Value> = part["threads"][0]["comments"].as_array().unwrap().iter().map(|c| &c["id"]).collect();
    assert_eq!(ids, [&json!(first), &reply], "{part}");
    // A bare id, or a comment's id, names no thread; a bare id names no comment.
    for id in [json!(annotation), json!(first)] {
        assert!(doc.execute("comment.reply", json!({ "id": id, "body": "x", "author": "Ann" })).is_err(), "{id} is no thread's id");
    }
    let bare_reply = reply.as_str().unwrap().trim_start_matches("comment:");
    assert!(doc.execute("comment.edit", json!({ "id": thread, "comment": bare_reply, "body": "x", "author": "Bo" })).is_err());
    // An edit by the prefixed ids changes the comment.
    doc.execute("comment.edit", json!({ "id": thread, "comment": reply, "body": "Elsewhere", "author": "Bo" })).unwrap();
    doc.execute("comment.edit", json!({ "id": thread, "body": "Right here", "author": "Ann" })).unwrap();
    let bodies: Vec<Value> = comments(&mut doc).into_iter().map(|(body, _, _)| body).collect();
    assert_eq!(bodies, [json!("Right here"), json!("Elsewhere")]);
    let gone = doc.execute("comment.goto", json!({ "id": thread })).unwrap();
    assert_eq!(gone["thread"]["id"], json!(thread), "{gone}");
}

/// An agent writes every annotation as itself, a measurement, a redaction mark and a Fill & Sign mark as a comment is
/// written: an `author` or a `name` that is not its own is refused, in a batch too, and nothing is written.
#[test]
fn an_agent_writes_every_annotation_as_itself() {
    use kition_kit::kdm::Origin;
    let mut doc = PdfDocument::create("Writers.pdf", 612, 792).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [100, 100], "body": "Ann's", "author": "user:ann", "name": "Ann" })).unwrap();
    let agent = Origin::agent("person:local").with_label("agent-x3k9");
    let page = doc.agent_inspect().unwrap()["pages"][0]["id"].clone();
    let thread = thread_saying_as(&mut doc, "Ann's", &agent);
    let writes = [
        ("comment.add", json!({ "anchor": { "page": page, "point": { "x": 100, "y": 300 } }, "body": "x" })),
        ("comment.reply", json!({ "id": thread, "body": "x" })),
        ("comment.mark", json!({ "id": thread, "marked": true })),
        ("comment.resolve", json!({ "id": thread })),
        ("comment.setReviewState", json!({ "id": thread, "reviewState": "accepted" })),
        ("measure.distance", json!({ "page": page, "points": [[100, 100], [200, 100]] })),
        ("measure.perimeter", json!({ "page": page, "points": [[100, 100], [200, 100], [200, 200]] })),
        ("measure.area", json!({ "page": page, "points": [[100, 100], [200, 100], [200, 200]] })),
        ("redaction.mark", json!({ "page": page, "frame": { "x": 60, "y": 40, "width": 200, "height": 50 } })),
        ("fillSign.add", json!({ "page": page, "kind": "check", "at": [300, 400] })),
    ];
    let annotations = |doc: &mut PdfDocument| doc.execute("file.properties", json!({})).unwrap()["annotations"].clone();
    let before = annotations(&mut doc);
    for (command, params) in &writes {
        for given in [json!({ "author": "user:ann" }), json!({ "name": "Ann" }), json!({ "author": "user:ann", "name": "Ann" })] {
            let mut claimed = params.clone();
            claimed.as_object_mut().unwrap().extend(given.as_object().unwrap().clone());
            let refused = doc.execute_as(command, claimed.clone(), &agent).unwrap_err();
            assert!(refused.contains("not the caller") && refused.contains("leave it out"), "{command} {given}: {refused}");
            let batch = json!({ "steps": [{ "command": command, "params": claimed }] });
            assert!(doc.execute_as("edit.batch", batch, &agent).is_err(), "{command} {given} in a batch");
        }
    }
    assert_eq!(annotations(&mut doc), before, "nothing was written");
    for (command, params) in writes {
        doc.execute_as(command, params, &agent).unwrap_or_else(|error| panic!("{command}: {error}"));
    }
    let after = annotations(&mut doc);
    let by = |name: &str| after.as_array().unwrap().iter().filter(|a| a["author"] == name).count();
    assert_eq!(by("Ann"), 1, "{after}");
    assert!(by("agent-x3k9") >= 8, "{after}");
    let listed = comments(&mut doc);
    assert!(listed.iter().all(|c| c.0 == "Ann's" || c.1 != "user:ann" && c.2 != "Ann"), "{listed:?}");
    // The editor's person still names themselves.
    doc.execute("measure.distance", json!({ "page": 1, "points": [[100, 500], [200, 500]], "author": "user:ann", "name": "Ann" })).unwrap();
    assert_eq!(comments(&mut doc).iter().filter(|c| c.1 == "user:ann" && c.2 == "Ann").count(), 2);
}
