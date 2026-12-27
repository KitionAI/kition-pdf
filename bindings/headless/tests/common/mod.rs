//! What the guard tests share: PDFs built with this kit's engine, the
//! `kition-pdf` executable driven through the kits' MCP server's tools (`kition_kits::tools`, the
//! library `kition-kits-mcp` serves) as an agent drives it, and a colleague's program that changes
//! the file between the agent's observation and its write: this kit's engine, an instance of its
//! own that shares nothing with the server under test, opening the file, running commands and
//! saving it back.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use kition_kit::KitDocument;
use kition_kits::tools::{self, CallOptions};
use kition_kits::{KitDefinition, KitManager};
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

pub const ME: &str = "agent-me";

/// Who the server's agent writes comments as: the agent of the person the host serves
/// (`kition_kit::comments::author_of` of origin `agent` for `person:local`). The fixture's notes
/// are its own, so its steps may change their text (KitCommon CM-C12: only a comment's author
/// changes its text).
pub const AGENT: &str = "agent:local";

/// The origin the server runs a [`Fixture`]'s agent steps with: an agent of the person the host
/// serves, with no label, who writes comments as [`AGENT`]. A test that replays an agent's step on
/// a document of its own runs it so (`PdfDocument::execute_as`), as the same caller.
pub fn server_agent() -> kition_kit::kdm::Origin {
    kition_kit::kdm::Origin::agent("person:local")
}
pub const FILE: &str = "Report.pdf";

pub fn kit() -> &'static KitDefinition {
    KitDefinition::from_manifest_text(include_str!("../../../../kit.json")).unwrap()
}

/// A PDF of `pages` Letter pages, page `n` (from 1) with the text `Page n` at the top, one note
/// comment `note n` at (100, 100 + n) written as [`AGENT`], a text field `F<n>` and a bookmark `B<n>` to it.
pub fn fixture_doc(pages: usize) -> PdfDocument {
    let mut doc = PdfDocument::create(FILE, 612, 792).unwrap();
    for at in 2..=pages {
        doc.execute("page.insertBlank", json!({ "at": at })).unwrap();
    }
    for n in 1..=pages {
        doc.execute("page.addText", json!({ "page": n, "at": [72, 60], "text": format!("Page {n}") })).unwrap();
        doc.execute("comment.add", json!({ "page": n, "kind": "note", "at": [100, 100 + n], "body": format!("note {n}"), "author": AGENT })).unwrap();
        doc.execute(
            "form.addField",
            json!({ "page": n, "kind": "text", "frame": { "x": 72, "y": 600, "width": 228, "height": 24 }, "name": format!("F{n}") }),
        )
        .unwrap();
        doc.execute("bookmark.add", json!({ "page": n, "title": format!("B{n}") })).unwrap();
    }
    doc
}

pub fn fixture(pages: usize) -> Vec<u8> {
    fixture_doc(pages).save(None).unwrap()
}

/// Sets the file's modification time an hour before its own, so that only its content tells the
/// server it changed.
fn backdate(file: &Path, before: std::time::SystemTime) {
    std::fs::File::options().write(true).open(file).unwrap().set_modified(before - Duration::from_secs(3600)).unwrap();
}

/// A colleague's program: this kit's engine, its own instance, opening the file from disk,
/// running `steps` and saving the file back (incrementally, as the kit saves).
pub fn colleague(file: &Path, steps: &[(&str, Value)]) -> Vec<Value> {
    let at = std::fs::metadata(file).unwrap().modified().unwrap();
    let mut doc = PdfDocument::open(FILE, &std::fs::read(file).unwrap()).unwrap();
    let answers = steps
        .iter()
        .map(|(command, params)| {
            doc.execute(command, as_editor(command, params.clone())).unwrap_or_else(|error| panic!("colleague's {command}: {error}"))
        })
        .collect();
    std::fs::write(file, doc.save(Some(FILE)).unwrap()).unwrap();
    backdate(file, at);
    answers
}

/// A colleague's comment step as the engine takes it: a thread named `thread:<id>` (a test that
/// names it by its annotation, bare or `comment:<id>`, means that annotation's thread), one of its
/// comments `comment:<id>`; a change of a comment's text names its author, [`AGENT`], whose the
/// fixture's notes are (KitCommon CM-C12: a call that names no one changes no comment's text).
pub fn as_editor(command: &str, mut params: Value) -> Value {
    let Some(map) = params.as_object_mut().filter(|_| command.starts_with("comment.")) else { return params };
    if let Some(id) = map.get_mut("id")
        && let Some(named) = id.as_str().filter(|id| !id.starts_with("thread:"))
    {
        *id = json!(format!("thread:{}", named.strip_prefix("comment:").unwrap_or(named)));
    }
    if let Some(comment) = map.get_mut("comment")
        && let Some(named) = comment.as_str().filter(|id| !id.starts_with("comment:"))
    {
        *comment = json!(format!("comment:{named}"));
    }
    if command == "comment.edit" && (map.contains_key("body") || map.contains_key("mentions")) && !map.contains_key("author") {
        map.insert("author".into(), json!(AGENT));
    }
    params
}

/// The file as a new engine reads it.
pub fn on_disk(file: &Path) -> PdfDocument {
    PdfDocument::open(FILE, &std::fs::read(file).unwrap()).unwrap()
}

/// `command` run on the file as a new engine reads it (a read: nothing is written).
pub fn read_on_disk(file: &Path, command: &str, params: Value) -> Value {
    on_disk(file).execute(command, params).unwrap()
}

static WORKSPACES: AtomicUsize = AtomicUsize::new(0);

/// A fresh, empty directory of this test process.
fn workspace() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kition-pdf-agent-{}-{}", std::process::id(), WORKSPACES.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

pub struct Fixture {
    pub kits: KitManager,
    pub options: CallOptions,
    pub workspace: PathBuf,
    /// The file as the agent last saw it (an inspect, or the answer of its own run): the ids its
    /// steps name are read there, not in a file another program changed since.
    pub observed: std::sync::Mutex<Option<Vec<u8>>>,
}

impl Fixture {
    pub fn new(pages: usize) -> Self {
        Self::from_bytes(&fixture(pages), CallOptions::default())
    }

    pub fn from_bytes(bytes: &[u8], options: CallOptions) -> Self {
        let workspace = workspace();
        std::fs::write(workspace.join(FILE), bytes).unwrap();
        let kits = KitManager::new(Some(workspace.clone()), vec![(kit(), Some(PathBuf::from(env!("CARGO_BIN_EXE_kition-pdf"))))]);
        Self { kits, options, workspace, observed: std::sync::Mutex::new(None) }
    }

    pub fn file(&self) -> PathBuf {
        self.workspace.join(FILE)
    }

    /// The document the agent last observed ([`Fixture::observed`]), else the file now.
    pub fn observed_doc(&self) -> PdfDocument {
        match self.observed.lock().unwrap().as_ref() {
            Some(bytes) => PdfDocument::open(FILE, bytes).unwrap(),
            None => on_disk(&self.file()),
        }
    }

    pub fn colleague(&self, steps: &[(&str, Value)]) -> Vec<Value> {
        colleague(&self.file(), steps)
    }

    pub async fn call(&self, action: &str, mut input: Value) -> Result<Value, Value> {
        input["path"] = json!(FILE);
        // The steps as an agent writes them, naming what the file holds now by id.
        if action == "run"
            && let Some(Value::Array(steps)) = input.get("steps").cloned()
        {
            let doc = self.observed_doc();
            input["steps"] = Value::Array(steps.iter().map(|step| as_agent(&doc, step)).collect());
        }
        match tools::call_as(&self.kits, &format!("pdf_{action}"), &input, self.options, ME).await {
            Some(Ok(output)) => {
                if action == "run" {
                    // The agent reads what its run made from the answer: it has seen the file now.
                    *self.observed.lock().unwrap() = Some(std::fs::read(self.file()).unwrap());
                }
                Ok(output.output)
            }
            Some(Err(error)) => Err(error.structured()),
            None => panic!("pdf_{action} is no tool"),
        }
    }

    /// A call by another agent of the same server (`other`), as a second MCP connection makes it.
    pub async fn call_by(&self, other: &str, action: &str, mut input: Value) -> Value {
        input["path"] = json!(FILE);
        if action == "run"
            && let Some(Value::Array(steps)) = input.get("steps").cloned()
        {
            let doc = on_disk(&self.file());
            input["steps"] = Value::Array(steps.iter().map(|step| as_agent(&doc, step)).collect());
        }
        match tools::call_as(&self.kits, &format!("pdf_{action}"), &input, self.options, other).await {
            Some(Ok(output)) => output.output,
            Some(Err(error)) => panic!("{other}'s pdf_{action}: {}", error.structured()),
            None => panic!("pdf_{action} is no tool"),
        }
    }

    pub async fn ok(&self, action: &str, input: Value) -> Value {
        self.call(action, input).await.unwrap_or_else(|error| panic!("pdf_{action}: {error}"))
    }

    pub async fn refused(&self, action: &str, input: Value) -> Value {
        match self.call(action, input).await {
            Err(error) => error,
            Ok(answer) => panic!("pdf_{action} was expected to be refused: {answer}"),
        }
    }

    /// The document as the agent inspects it (`details`), and the answer's `revision`.
    pub async fn inspect(&self) -> (Value, String) {
        let seen = self.ok("inspect", json!({})).await;
        *self.observed.lock().unwrap() = Some(std::fs::read(self.file()).unwrap());
        (seen["details"].clone(), revision(&seen))
    }

    pub async fn shutdown(self) {
        self.kits.shutdown().await;
        let _ = std::fs::remove_dir_all(&self.workspace);
    }
}

pub fn revision(answer: &Value) -> String {
    answer["revision"].as_str().unwrap_or_else(|| panic!("a revision: {answer}")).to_owned()
}

/// The conflicts' reasons, joined with `+`.
pub fn reasons(refused: &Value) -> String {
    refused["conflicts"].as_array().map(|list| list.iter().filter_map(|c| c["reason"].as_str()).collect::<Vec<_>>().join("+")).unwrap_or_default()
}

pub fn step(command: &str, params: Value) -> Value {
    json!({ "command": command, "params": params })
}

/// `step` as an agent writes it: the agent names every page and object by the id a read answered
/// (`kition_pdf_kit`'s agent interface), so each page number, link place, field name, bookmark
/// path and place of page content the step names in the editor's form is turned into the id of
/// what is there in `doc` (the document the agent observed).
pub fn as_agent(doc: &PdfDocument, step: &Value) -> Value {
    let objects = doc.objects();
    let page_id = |n: &Value| -> Value {
        let n = n.as_u64().unwrap_or_else(|| panic!("a page number: {n}"));
        json!(format!("page:{}", objects.pages[n as usize - 1].id))
    };
    let field_id = |name: &Value| -> Value {
        let name = name.as_str().unwrap_or_else(|| panic!("a field name: {name}"));
        let field = objects.field(name).unwrap_or_else(|| panic!("no field {name}"));
        json!(format!("field:{}", field.id))
    };
    let bookmark_id = |path: &Value| -> Value {
        let path: Vec<u64> = path.as_array().unwrap().iter().map(|step| step.as_u64().unwrap()).collect();
        json!(format!("bookmark:{}", objects.bookmark_at(&path).unwrap_or_else(|| panic!("no bookmark at {path:?}")).id))
    };
    let item = |kind: &str, page: &Value, n: &Value| -> Value {
        json!(format!("{kind}:{}/{}", objects.pages[page.as_u64().unwrap() as usize - 1].id, n.as_u64().unwrap()))
    };
    let command = step["command"].as_str().unwrap_or_default().to_owned();
    let mut out = step.clone();
    let Some(params) = out.get_mut("params").and_then(Value::as_object_mut) else { return out };
    match command.as_str() {
        "link.edit" | "link.delete" if params.contains_key("index") => {
            let (page, index) = (params.remove("page").unwrap(), params.remove("index").unwrap());
            let link = objects.link_at(page.as_u64().unwrap(), index.as_u64().unwrap()).unwrap_or_else(|| panic!("no link {page}/{index}")).1;
            params.insert("id".into(), json!(format!("link:{}", link.id)));
        }
        "comment.delete" if params.contains_key("id") => {
            let id = params.remove("id").unwrap();
            let one = params.remove("comment").unwrap_or(id);
            params.insert("ids".into(), json!([one]));
        }
        "bookmark.rename" | "bookmark.delete" | "bookmark.setPage" | "bookmark.move" | "bookmark.add" => {
            if let Some(path) = params.remove("path") {
                params.insert("id".into(), bookmark_id(&path));
            }
            if let Some(parent) = params.get("parent").filter(|parent| parent.is_array()).cloned() {
                params.insert("parent".into(), bookmark_id(&parent));
            }
        }
        // form.fill and form.reset name fields by name for an agent too (the fields protocol).
        "form.setProps" if params.contains_key("field") || params.contains_key("fields") => {
            let names: Vec<Value> = match (params.remove("field"), params.remove("fields")) {
                (Some(one), _) => vec![one],
                (None, Some(Value::Array(many))) => many,
                _ => Vec::new(),
            };
            params.insert("ids".into(), Value::Array(names.iter().map(field_id).collect()));
        }
        "form.deleteField" | "form.listActions" | "form.setTabOrder" | "form.setActions" => {
            if let Some(name) = params.remove("field") {
                params.insert("id".into(), field_id(&name));
            }
            if let Some(Value::Array(actions)) = params.get_mut("actions") {
                for action in actions.iter_mut().filter_map(Value::as_object_mut) {
                    if let Some(page) = action.get("page").filter(|page| page.is_u64()).cloned() {
                        action.insert("page".into(), page_id(&page));
                    }
                    for key in ["reset", "show", "hide"] {
                        if let Some(Value::Array(names)) = action.get(key).cloned().filter(|names| {
                            names
                                .as_array()
                                .is_some_and(|names| names.iter().all(|name| name.as_str().is_some_and(|name| !name.starts_with("field:"))))
                        }) {
                            action.insert(key.into(), Value::Array(names.iter().map(field_id).collect()));
                        }
                    }
                }
            }
        }
        "object.move" if params.contains_key("objects") => {
            let page = params.remove("page").unwrap();
            let objects_named = params.remove("objects").unwrap();
            let ids: Vec<Value> = objects_named
                .as_array()
                .unwrap()
                .iter()
                .map(|object| {
                    let kind = match object["kind"].as_str().unwrap() {
                        "text" => "paragraph",
                        "added" => "content",
                        _ => "image",
                    };
                    item(kind, &page, &object["index"])
                })
                .collect();
            params.insert("ids".into(), Value::Array(ids));
        }
        "content.set" | "content.delete" if params.contains_key("index") => {
            let (page, index) = (params.remove("page").unwrap(), params.remove("index").unwrap());
            params.insert("id".into(), item("content", &page, &index));
        }
        "image.edit" if params.contains_key("image") => {
            let (page, n) = (params.remove("page").unwrap(), params.remove("image").unwrap());
            params.insert("id".into(), item("image", &page, &n));
        }
        "text.edit" if params.contains_key("paragraph") || params.contains_key("line") => {
            let page = params.remove("page").unwrap();
            let (kind, n) = match params.remove("paragraph") {
                Some(n) => ("paragraph", n),
                None => ("line", params.remove("line").unwrap()),
            };
            params.insert("id".into(), item(kind, &page, &n));
        }
        "comment.add" if params.get("kind").and_then(Value::as_str).is_none_or(|kind| kind == "note") && params.contains_key("at") => {
            let (page, at) = (params.remove("page").unwrap(), params.remove("at").unwrap());
            params.insert("anchor".into(), json!({ "page": page_id(&page), "point": { "x": at[0], "y": at[1] } }));
        }
        "page.number" if params.get("from").is_some_and(Value::is_u64) => {
            for key in ["from", "to"] {
                let n = params[key].clone();
                params.insert(key.into(), page_id(&n));
            }
        }
        _ => {}
    }
    // A thread is `thread:<id>`, a comment and a link `comment:<id>` and `link:<id>`; a thread
    // the test names by its annotation (`comment:<id>`) is that annotation's thread.
    let prefixed = |prefix: &str, id: &mut Value| {
        if let Some(bare) = id.as_str().filter(|id| !id.starts_with(prefix)) {
            *id = json!(format!("{prefix}{bare}"));
        }
    };
    let thread = |id: &mut Value| {
        if let Some(bare) = id.as_str().and_then(|id| id.strip_prefix("comment:")).map(str::to_owned) {
            *id = json!(bare);
        }
        prefixed("thread:", id);
    };
    if command.starts_with("comment.") {
        if let Some(id) = params.get_mut("id") {
            thread(id);
        }
        if let Some(id) = params.get_mut("comment") {
            prefixed("comment:", id);
        }
        // Several deleted at once are named by their threads, or by their comments (a thread by its first).
        let ids = params.get_mut("ids").and_then(Value::as_array_mut).into_iter().flatten();
        for id in ids.filter(|id| !id.as_str().is_some_and(|id| id.starts_with("thread:"))) {
            prefixed("comment:", id);
        }
    }
    if command.starts_with("link.")
        && let Some(id) = params.get_mut("id")
    {
        prefixed("link:", id);
    }
    // Several deleted at once, by `ids`; a stroke's width is `strokeWidth`; kinds are the
    // vocabulary's words; a field's flags are its own members; options are {value, label}.
    if matches!(command.as_str(), "link.delete" | "content.delete" | "image.delete" | "bookmark.delete" | "form.deleteField")
        && let Some(id) = params.remove("id")
    {
        params.insert("ids".into(), json!([id]));
    }
    if matches!(command.as_str(), "comment.add" | "comment.edit" | "link.add" | "link.edit")
        && let Some(width) = params.remove("width")
    {
        params.insert("strokeWidth".into(), width);
    }
    if command == "comment.add" {
        params.remove("all");
        let word = match params.get("kind").and_then(Value::as_str) {
            Some("oval") => Some("ellipse"),
            Some("strikeout") => Some("strikethrough"),
            Some("textbox") => Some("textBox"),
            _ => None,
        };
        if let Some(word) = word {
            params.insert("kind".into(), json!(word));
        }
    }
    if command == "form.setProps"
        && let Some(Value::Object(flags)) = params.remove("flags")
    {
        params.extend(flags);
    }
    if matches!(command.as_str(), "form.setProps" | "form.addField")
        && let Some(Value::Array(options)) = params.get("options").cloned()
    {
        let objects: Vec<Value> = options.iter().map(|option| if option.is_string() { json!({ "value": option }) } else { option.clone() }).collect();
        params.insert("options".into(), Value::Array(objects));
    }
    if let Some(anchor) = params.get_mut("anchor").and_then(Value::as_object_mut)
        && let Some(n) = anchor.get("page").and_then(Value::as_str).and_then(|n| n.parse::<u64>().ok())
    {
        anchor.insert("page".into(), page_id(&json!(n)));
    }
    for key in ["page", "toPage"] {
        if let Some(n) = params.get(key).filter(|n| n.is_u64()).cloned() {
            params.insert(key.into(), page_id(&n));
        }
    }
    if let Some(Value::Array(pages)) = params.get("pages").cloned()
        && pages.iter().all(Value::is_u64)
    {
        params.insert("pages".into(), Value::Array(pages.iter().map(page_id).collect()));
    }
    out
}

/// What one case wants of the agent's write: applied, or refused with this reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    Applies,
    Refused(&'static str),
}

/// One case: the agent observes, the colleague runs `theirs` on the file, the agent writes `mine`
/// with the basis of its observation. Checks the outcome, that a refusal wrote nothing, and
/// returns the answer (or the refusal).
pub async fn case(f: &Fixture, theirs: &[(&str, Value)], mine: Value, want: Want) -> Value {
    let (_, basis) = f.inspect().await;
    // The agent names what it observed: its ids are read before the colleague's change.
    let mine = as_agent(&f.observed_doc(), &mine);
    if !theirs.is_empty() {
        f.colleague(theirs);
    }
    let before = std::fs::read(f.file()).unwrap();
    let answer = f.call("run", json!({ "basis": basis, "steps": [mine.clone()] })).await;
    match (want, answer) {
        (Want::Applies, Ok(ran)) => ran,
        (Want::Refused(reason), Err(refused)) => {
            assert_eq!(reasons(&refused), reason, "{mine} after {theirs:?}: {refused}");
            assert_eq!(std::fs::read(f.file()).unwrap(), before, "a refused write wrote nothing");
            refused
        }
        (want, got) => panic!("{mine} after {theirs:?}: wanted {want:?}, got {got:?}"),
    }
}
