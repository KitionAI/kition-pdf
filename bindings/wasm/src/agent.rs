//! What an agent sees of the kit: one way to do each thing (owner, 2026-12-09).
//!
//! An agent names every page, comment, link, form field, bookmark and item of page content by the
//! one `id` the reads answer for it, and every answer names them so:
//!
//! - a page: `page:<id>`, its id in the object model (`pdf_inspect` lists them in page order);
//! - a comment: its annotation's id (`comment.list`'s `id`, the object model's `Annotation`);
//! - a link: its annotation's id (`link.list`'s `id`, the object model's `Link`);
//! - a form field: `field:<id>` (`form.listFields`'s `id`, the object model's `Field`);
//! - a bookmark: `bookmark:<id>` (`bookmark.list`'s `id`, the object model's `Bookmark`);
//! - an item of page content, which the file gives no id: `paragraph:<page>/<n>`,
//!   `line:<page>/<n>`, `image:<page>/<n>` (an image or grouped artwork) and `content:<page>/<n>`
//!   (text or a picture added with `page.addText`), `<page>` the page's id without `page:` and
//!   `<n>` its place in the page's list from 1. These ids change when the page's content does:
//!   read them again after an edit of the page.
//!
//! A page number appears only where a place is meant: where a page goes (`page.move`'s `to`,
//! `page.insertBlank`'s `at`), counted from 1.
//!
//! The editor keeps its own numbers (the panels and the canvas work by page number and place):
//! this module converts at the tool interface (KHP A47) for calls made as an agent
//! ([`kition_pdf_engine::Origin`] of kind agent) and, in a process that serves agents only (the
//! headless `kition-pdf`, [`serve_agents_only`]), for every call. It also keeps from agents the
//! editor's own commands ([`WITHHELD`]), naming what an agent uses instead.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};

use kition_kit::KitCommand;
use kition_pdf_engine::projection::{self, BookmarkView, Projection};
use serde_json::{Map, Value, json};

static AGENTS_ONLY: AtomicBool = AtomicBool::new(false);

/// Declares that this process serves agents only (the headless `kition-pdf` that `kition mcp`
/// runs): the catalogue then lists what an agent may call, in the form it calls it, and every
/// call is read as an agent's. Call it before the first document is opened.
pub fn serve_agents_only() {
    AGENTS_ONLY.store(true, Ordering::Relaxed);
}

/// Whether this process serves agents only ([`serve_agents_only`]).
pub(crate) fn agents_only() -> bool {
    AGENTS_ONLY.load(Ordering::Relaxed)
}

/// The commands the editor keeps for the person, each with what an agent uses instead: views of
/// the editor, its find bar, its pickers and previews, and the reads the agent tools already
/// answer. One list, so it can move to a shared declaration of the SDK unchanged.
pub const WITHHELD: &[(&str, &str)] = &[
    ("file.inspect", "the pdf_inspect tool for the document, file.properties for its facts and metadata"),
    ("file.new", "the pdf_create tool"),
    ("file.print", "nothing: printing is the host's; file.render shows a page"),
    ("page.render", "file.render {page, maxSize}"),
    ("comment.previewImage", "file.render {page, maxSize}"),
    ("text.select", "text.extract {pages, area}"),
    ("edit.find", "text.find {text, matchCase, wholeWord}"),
    ("comment.goto", "comment.list"),
    ("comment.next", "comment.list"),
    ("comment.previous", "comment.list"),
    ("comment.hide", "nothing: it hides comments in the editor's view and changes no file"),
    ("view.comments", "nothing: it shows the editor's comments panel and changes no file"),
    ("view.rotate", "page.rotate {pages, degrees}, which turns the pages in the file"),
    ("view.setLayout", "nothing: it lays out the editor's view and changes no file"),
    ("measure.setSnap", "measure.distance, measure.perimeter or measure.area with the points themselves"),
    (
        "accessibility.fix",
        "file.properties {set: {title}} with file.setInitialView {displayTitle: true}; file.setInitialView {language}; form.setTabOrder {order: \"structure\"}",
    ),
];

/// The first command `instead` names (`file.render {page, maxSize}`: `file.render`), which a
/// search for the withheld command finds.
fn kept_command(instead: &str) -> Option<&str> {
    instead.split([' ', ',', ';']).find(|word| {
        word.contains('.')
            && word.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
    })
}

/// What an agent uses instead of `command`, when the editor keeps `command` for the person.
pub(crate) fn withheld(command: &str) -> Option<&'static str> {
    WITHHELD.iter().find(|(id, _)| *id == command).map(|(_, instead)| *instead)
}

/// `command` refused to an agent when the editor keeps it, naming what it uses instead.
pub(crate) fn refuse_withheld(command: &str) -> Result<(), String> {
    match withheld(command) {
        Some(instead) => Err(format!("{command} is the editor's and is not offered to agents; an agent uses {instead}")),
        None => Ok(()),
    }
}

// ---------------------------------------------------------------------------------------------
// Ids.

/// The kinds of page content an id names, and the word the tools take for each.
const PARAGRAPH: &str = "paragraph";
const LINE: &str = "line";
const IMAGE: &str = "image";
const CONTENT: &str = "content";

fn page_id_of(objects: &Projection, number: u64) -> Option<String> {
    objects.page(number).map(|view| projection::page_tool_id(&view.id))
}

/// The page (from 1) whose id `value` is.
fn page_number(objects: &Projection, value: &Value, param: &str) -> Result<u64, String> {
    let Some(id) = value.as_str() else {
        return Err(format!(
            "`{param}` is a page's id (\"page:…\", as pdf_inspect lists the pages), not {value}: name pages by id; a number is a place only where a page goes"
        ));
    };
    let bare = id
        .strip_prefix(projection::PAGE_PREFIX)
        .ok_or_else(|| format!("`{param}`: {id:?} is no page's id; a page's id starts with \"page:\" (pdf_inspect lists them)"))?;
    objects
        .pages
        .iter()
        .position(|view| view.id == bare)
        .map(|index| index as u64 + 1)
        .ok_or_else(|| format!("`{param}`: no page has the id {id:?}; pdf_inspect lists the pages' ids"))
}

fn page_numbers(objects: &Projection, value: &Value, param: &str) -> Result<Vec<u64>, String> {
    let list = value.as_array().ok_or_else(|| format!("`{param}` is a list of page ids (\"page:…\")"))?;
    list.iter().map(|id| page_number(objects, id, param)).collect()
}

/// A link's page (from 1) and place among the page's annotations (from 1), by its id.
fn link_at(objects: &Projection, id: &str) -> Result<(u64, u64), String> {
    for (page, view) in objects.pages.iter().enumerate() {
        if let Some(link) = view.links.iter().find(|link| link.id == id) {
            return Ok((page as u64 + 1, link.index as u64));
        }
    }
    Err(format!("no link has the id {id:?}; link.list gives each link's id"))
}

fn link_id_at(objects: &Projection, page: u64, index: u64) -> Option<String> {
    objects.link_at(page, index).map(|(_, link)| link.id.clone())
}

fn bookmark_by_id<'a>(objects: &'a Projection, id: &str) -> Option<&'a BookmarkView> {
    let bare = id.strip_prefix(projection::BOOKMARK_PREFIX)?;
    objects.all_bookmarks().into_iter().find(|item| item.id == bare)
}

/// A bookmark's path (child places from the top level, from 1), by its id.
fn bookmark_path(objects: &Projection, value: &Value, param: &str) -> Result<Value, String> {
    let id = value.as_str().ok_or_else(|| format!("`{param}` is a bookmark's id (\"bookmark:…\", as bookmark.list gives it)"))?;
    let item =
        bookmark_by_id(objects, id).ok_or_else(|| format!("`{param}`: no bookmark has the id {id:?}; bookmark.list gives each bookmark's id"))?;
    Ok(json!(item.path.iter().map(|step| step + 1).collect::<Vec<_>>()))
}

fn bookmark_id_at(objects: &Projection, path: &[u64]) -> Option<String> {
    objects.bookmark_at(path).map(|item| projection::bookmark_tool_id(&item.id))
}

/// A form field's name, by its id.
fn field_name(objects: &Projection, value: &Value, param: &str) -> Result<String, String> {
    let id = value.as_str().ok_or_else(|| format!("`{param}` is a form field's id (\"field:…\", as form.listFields gives it)"))?;
    let bare = id
        .strip_prefix(projection::FIELD_PREFIX)
        .ok_or_else(|| format!("`{param}`: {id:?} is no field's id; a field's id starts with \"field:\" (form.listFields gives it)"))?;
    objects
        .fields
        .iter()
        .find(|field| field.id == bare)
        .map(|field| field.name.clone())
        .ok_or_else(|| format!("`{param}`: no form field has the id {id:?}; form.listFields gives each field's id"))
}

fn field_names(objects: &Projection, value: &Value, param: &str) -> Result<Value, String> {
    let list = value.as_array().ok_or_else(|| format!("`{param}` is a list of form field ids (\"field:…\")"))?;
    list.iter().map(|id| field_name(objects, id, param).map(Value::String)).collect::<Result<Vec<_>, _>>().map(Value::Array)
}

fn field_id_of(objects: &Projection, name: &str) -> Option<String> {
    objects.field(name).map(|field| projection::field_tool_id(&field.id))
}

/// The id of item `n` (from 1) of `kind` on page `page` (from 1).
fn item_id(objects: &Projection, kind: &str, page: u64, n: u64) -> Option<String> {
    objects.page(page).map(|view| format!("{kind}:{}/{n}", view.id))
}

/// The kind, page (from 1) and place (from 1) of an item of page content, by its id.
fn item_at(objects: &Projection, value: &Value, param: &str, kinds: &[&str]) -> Result<(String, u64, u64), String> {
    let named = || kinds.iter().map(|kind| format!("\"{kind}:…\"")).collect::<Vec<_>>().join(" or ");
    let id = value.as_str().ok_or_else(|| format!("`{param}` is an id ({}), as the page's list gives it", named()))?;
    let parsed = id.split_once(':').and_then(|(kind, rest)| rest.rsplit_once('/').map(|(page, n)| (kind, page, n)));
    let Some((kind, page, n)) = parsed.filter(|(kind, _, _)| kinds.contains(kind)) else {
        return Err(format!("`{param}`: {id:?} is no id this command takes; it takes {}", named()));
    };
    let place = objects.pages.iter().position(|view| view.id == page).ok_or_else(|| format!("`{param}`: {id:?} names no page there is"))?;
    let n: u64 = n.parse().ok().filter(|n| *n >= 1).ok_or_else(|| format!("`{param}`: {id:?} has no place after its page"))?;
    Ok((kind.to_owned(), place as u64 + 1, n))
}

// ---------------------------------------------------------------------------------------------
// Parameters.

/// Moves `from` of `map` to `to`, converted by `convert`.
fn convert(map: &mut Map<String, Value>, key: &str, to: &str, mut convert: impl FnMut(&Value) -> Result<Value, String>) -> Result<(), String> {
    if let Some(value) = map.remove(key) {
        let converted = convert(&value)?;
        map.insert(to.to_owned(), converted);
    }
    Ok(())
}

/// An agent's parameters of `command` as the tool takes them: every id the agent names turned
/// into the page number, place, path or name the tool reads.
pub(crate) fn params(command: &str, params: Value, objects: &Projection) -> Result<Value, String> {
    let mut map = match params {
        Value::Object(map) => map,
        Value::Null => Map::new(),
        other => return Ok(other),
    };
    let page = |value: &Value, param: &str| page_number(objects, value, param).map(|n| json!(n));
    // Pages first: what follows puts the page numbers it reads from ids in their place.
    if command != "edit.batch" {
        for key in ["page", "toPage"] {
            convert(&mut map, key, key, |value| page(value, key))?;
        }
        convert(&mut map, "pages", "pages", |value| page_numbers(objects, value, "pages").map(|list| json!(list)))?;
    }
    match command {
        "page.number" => {
            convert(&mut map, "from", "from", |value| page(value, "from"))?;
            convert(&mut map, "to", "to", |value| page(value, "to"))?;
        }
        "link.edit" | "link.delete" => {
            if map.contains_key("index") {
                return Err(format!("{command} names the link by its `id` (link.list gives it), not by page and index"));
            }
            if let Some(id) = map.remove("id") {
                let id = id.as_str().ok_or("`id` is a link's id, as link.list gives it")?;
                let (page, index) = link_at(objects, id)?;
                map.insert("page".into(), json!(page));
                map.insert("index".into(), json!(index));
            }
        }
        "bookmark.rename" | "bookmark.delete" | "bookmark.setPage" | "bookmark.move" => {
            convert(&mut map, "id", "path", |value| bookmark_path(objects, value, "id"))?;
            convert(&mut map, "parent", "parent", |value| bookmark_path(objects, value, "parent"))?;
        }
        "bookmark.add" => convert(&mut map, "parent", "parent", |value| bookmark_path(objects, value, "parent"))?,
        "form.fill" => {
            if let Some(Value::Object(values)) = map.remove("values") {
                let mut named = Map::new();
                for (id, value) in values {
                    named.insert(field_name(objects, &json!(id), "values")?, value);
                }
                map.insert("values".into(), Value::Object(named));
            }
        }
        "form.reset" => convert(&mut map, "ids", "fields", |value| field_names(objects, value, "ids"))?,
        "form.setProps" => {
            if let Some(ids) = map.remove("ids") {
                let names = field_names(objects, &ids, "ids")?;
                match names.as_array().map(Vec::as_slice) {
                    Some([one]) => map.insert("field".into(), one.clone()),
                    _ => map.insert("fields".into(), names),
                };
            }
        }
        "form.deleteField" | "form.setScript" | "form.listActions" | "form.setTabOrder" | "script.run" => {
            convert(&mut map, "id", "field", |value| field_name(objects, value, "id").map(Value::String))?;
        }
        "form.setActions" => {
            convert(&mut map, "id", "field", |value| field_name(objects, value, "id").map(Value::String))?;
            if let Some(Value::Array(actions)) = map.get_mut("actions") {
                for action in actions.iter_mut().filter_map(Value::as_object_mut) {
                    convert(action, "page", "page", |value| page(value, "actions[].page"))?;
                    for key in ["reset", "show", "hide"] {
                        convert(action, key, key, |value| field_names(objects, value, key))?;
                    }
                }
            }
        }
        "object.move" => {
            if let Some(ids) = map.remove("ids") {
                let list = ids.as_array().ok_or("`ids` is a list of the ids object.list gives")?;
                let mut on = None;
                let mut items = Vec::new();
                for id in list {
                    let (kind, page, n) = item_at(objects, id, "ids", &[PARAGRAPH, IMAGE, CONTENT])?;
                    if on.is_some_and(|on| on != page) {
                        return Err("object.move moves items of one page: every id in `ids` names an item of the same page".into());
                    }
                    on = Some(page);
                    let kind = match kind.as_str() {
                        PARAGRAPH => "text",
                        CONTENT => "added",
                        _ => "image",
                    };
                    items.push(json!({ "kind": kind, "index": n }));
                }
                if let Some(page) = on {
                    map.insert("page".into(), json!(page));
                }
                map.insert("objects".into(), Value::Array(items));
            }
        }
        "content.set" | "content.delete" => {
            if let Some(id) = map.remove("id") {
                let (_, page, n) = item_at(objects, &id, "id", &[CONTENT])?;
                map.insert("page".into(), json!(page));
                map.insert("index".into(), json!(n));
            }
        }
        "image.edit" => {
            if let Some(id) = map.remove("id") {
                let (_, page, n) = item_at(objects, &id, "id", &[IMAGE])?;
                map.insert("page".into(), json!(page));
                map.insert("image".into(), json!(n));
            }
        }
        "text.edit" => {
            if let Some(id) = map.remove("id") {
                let (kind, page, n) = item_at(objects, &id, "id", &[PARAGRAPH, LINE])?;
                map.insert("page".into(), json!(page));
                map.insert(kind, json!(n));
            }
        }
        "comment.add" => {
            let note = map.get("kind").and_then(Value::as_str).is_none_or(|kind| kind == "note");
            if note && (map.contains_key("page") || map.contains_key("at")) {
                return Err("a note's place is `anchor: {page, point}` (the page's id and a point {x, y}), as comment.list reads it back; `page` and `at` place the other kinds".into());
            }
            anchor_page(&mut map, objects)?;
        }
        "comment.move" => anchor_page(&mut map, objects)?,
        "edit.batch" => {
            if let Some(Value::Array(steps)) = map.get_mut("steps") {
                for step in steps.iter_mut().filter_map(Value::as_object_mut) {
                    let Some(id) = step.get("command").and_then(Value::as_str).map(str::to_owned) else { continue };
                    refuse_withheld(&id)?;
                    let inner = step.remove("params").unwrap_or(Value::Null);
                    step.insert("params".into(), params_of(&id, inner, objects)?);
                }
            }
        }
        _ => {}
    }
    Ok(Value::Object(map))
}

/// [`params`] of a step of `edit.batch`.
fn params_of(command: &str, inner: Value, objects: &Projection) -> Result<Value, String> {
    params(command, inner, objects).map_err(|error| format!("{command}: {error}"))
}

/// The comment anchor's page, a page's id, as the page number the tool reads (`"3"`).
fn anchor_page(map: &mut Map<String, Value>, objects: &Projection) -> Result<(), String> {
    if let Some(anchor) = map.get_mut("anchor").and_then(Value::as_object_mut)
        && let Some(value) = anchor.get("page").cloned()
    {
        let number = page_number(objects, &value, "anchor.page")?;
        anchor.insert("page".into(), json!(number.to_string()));
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Answers.

/// The members of the document summary a writing tool used to answer: the host's receipt says
/// the document's state, so an agent's answer leaves them out.
const SUMMARY: &[&str] = &["doc", "name", "path", "dirty", "editable", "readOnlyReason", "encrypted", "undo", "redo", "document"];

/// The ids of what a command makes, kept before it runs ([`Made::of`]).
#[derive(Default)]
pub(crate) struct Made {
    pages: BTreeSet<String>,
    threads: BTreeSet<String>,
    comments: BTreeSet<String>,
    links: BTreeSet<String>,
    fields: BTreeSet<String>,
    bookmarks: BTreeSet<String>,
}

impl Made {
    pub(crate) fn of(objects: &Projection) -> Self {
        Self {
            pages: objects.pages.iter().map(|view| projection::page_tool_id(&view.id)).collect(),
            threads: objects.threads.iter().map(|thread| thread.id.clone()).collect(),
            comments: objects.pages.iter().flat_map(|view| view.comments.iter().map(|comment| comment.id.clone())).collect(),
            links: objects.pages.iter().flat_map(|view| view.links.iter().map(|link| link.id.clone())).collect(),
            fields: objects.fields.iter().map(|field| projection::field_tool_id(&field.id)).collect(),
            bookmarks: objects.all_bookmarks().iter().map(|item| projection::bookmark_tool_id(&item.id)).collect(),
        }
    }

    /// The ids in `after` that were not here before, in `after`'s order.
    fn new_ids(before: &BTreeSet<String>, after: Vec<String>) -> Vec<String> {
        after.into_iter().filter(|id| !before.contains(id)).collect()
    }

    /// What `command` made, when it makes pages, comments, links, fields or bookmarks.
    fn made(&self, command: &str, objects: &Projection) -> Option<Vec<String>> {
        let after = Self::of(objects);
        let ordered = |set: BTreeSet<String>, order: Vec<String>| order.into_iter().filter(|id| set.contains(id)).collect::<Vec<_>>();
        Some(match command {
            "page.insertBlank" | "page.duplicate" => {
                Self::new_ids(&self.pages, ordered(after.pages, objects.pages.iter().map(|view| projection::page_tool_id(&view.id)).collect()))
            }
            "comment.add" | "fillSign.add" | "measure.distance" | "measure.perimeter" | "measure.area" | "file.compareMark" => {
                Self::new_ids(&self.threads, ordered(after.threads, objects.threads.iter().map(|thread| thread.id.clone()).collect()))
            }
            "comment.reply" => {
                let order = objects.pages.iter().flat_map(|view| view.comments.iter().map(|comment| comment.id.clone())).collect();
                Self::new_ids(&self.comments, ordered(after.comments, order))
            }
            "link.add" | "link.addFromUrls" => {
                let order = objects.pages.iter().flat_map(|view| view.links.iter().map(|link| link.id.clone())).collect();
                Self::new_ids(&self.links, ordered(after.links, order))
            }
            "form.addField" | "form.detectFields" => {
                Self::new_ids(&self.fields, ordered(after.fields, objects.fields.iter().map(|field| projection::field_tool_id(&field.id)).collect()))
            }
            "bookmark.add" | "bookmark.rename" | "bookmark.move" | "bookmark.addFromStructure" => {
                let order = objects.all_bookmarks().iter().map(|item| projection::bookmark_tool_id(&item.id)).collect();
                Self::new_ids(&self.bookmarks, ordered(after.bookmarks, order))
            }
            _ => return None,
        })
    }
}

/// Whether `command` makes objects whose ids its answer gives ([`Made`]).
pub(crate) fn makes(command: &str) -> bool {
    matches!(
        command,
        "page.insertBlank"
            | "page.duplicate"
            | "comment.add"
            | "comment.reply"
            | "fillSign.add"
            | "measure.distance"
            | "measure.perimeter"
            | "measure.area"
            | "file.compareMark"
            | "link.add"
            | "link.addFromUrls"
            | "form.addField"
            | "form.detectFields"
            | "bookmark.add"
            | "bookmark.rename"
            | "bookmark.move"
            | "bookmark.addFromStructure"
    )
}

/// The tool's answer to `command` as an agent reads it: every object named by its id, the ids of
/// what it made, and no document summary. `objects` is the document after the command.
pub(crate) fn answer(command: &str, answer: Value, asked: &Value, before: Option<&Made>, objects: &Projection, mutates: bool) -> Value {
    let Value::Object(mut map) = answer else { return answer };
    if mutates {
        for key in SUMMARY {
            map.remove(*key);
        }
        if map.get("pages").is_some_and(Value::is_number) {
            map.remove("pages");
        }
    }
    let page_of = |map: &Map<String, Value>| map.get("page").and_then(Value::as_u64);
    match command {
        "comment.list" => {
            for thread in map.get_mut("threads").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
                thread.remove("page");
                thread.remove("index");
            }
        }
        "link.list" => {
            for link in map.get_mut("links").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
                let id = page_of(link).zip(link.get("index").and_then(Value::as_u64)).and_then(|(page, index)| link_id_at(objects, page, index));
                link.remove("index");
                prepend_id(link, id);
            }
        }
        "bookmark.list" | "bookmark.addFromStructure" => {
            for item in map.get_mut("bookmarks").and_then(Value::as_array_mut).into_iter().flatten() {
                bookmark_ids(item, objects);
            }
        }
        "form.listFields" | "form.detectFields" => {
            for field in map.get_mut("fields").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
                // A member that is not set is left out, never null.
                if field.get("value").is_some_and(Value::is_null) {
                    field.remove("value");
                }
                let id = field.get("name").and_then(Value::as_str).and_then(|name| field_id_of(objects, name));
                if id.is_some() || command == "form.listFields" {
                    prepend_id(field, id);
                }
            }
        }
        "form.addField" => {
            map.remove("field");
        }
        "object.list" => {
            let page = page_of(&map).unwrap_or(0);
            for object in map.get_mut("objects").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
                let kind = match object.get("kind").and_then(Value::as_str) {
                    Some("text") => PARAGRAPH,
                    Some("added") => CONTENT,
                    _ => IMAGE,
                };
                let id = object.get("index").and_then(Value::as_u64).and_then(|n| item_id(objects, kind, page, n));
                object.remove("kind");
                object.remove("index");
                prepend_id(object, id);
            }
        }
        "content.list" => {
            for item in map.get_mut("items").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
                let id = page_of(item).zip(item.get("index").and_then(Value::as_u64)).and_then(|(page, n)| item_id(objects, CONTENT, page, n));
                item.remove("page");
                item.remove("index");
                prepend_id(item, id);
            }
        }
        "page.listImages" => numbered(&mut map, "images", IMAGE, objects, |_, _| {}),
        "text.listLines" => numbered(&mut map, "lines", LINE, objects, |_, _| {}),
        "text.listParagraphs" => {
            let page = page_of(&map).unwrap_or(0);
            numbered(&mut map, "paragraphs", PARAGRAPH, objects, |paragraph, _| {
                if let Some(Value::Array(lines)) = paragraph.remove("lines") {
                    let ids: Vec<Value> =
                        lines.iter().filter_map(Value::as_u64).filter_map(|n| item_id(objects, LINE, page, n)).map(Value::String).collect();
                    paragraph.insert("lines".into(), Value::Array(ids));
                }
            });
        }
        "page.addText" => {
            let id = asked
                .get("page")
                .and_then(Value::as_u64)
                .zip(map.get("index").and_then(Value::as_u64))
                .and_then(|(page, n)| item_id(objects, CONTENT, page, n));
            map.remove("index");
            if let Some(id) = id {
                map.insert("id".into(), json!(id));
            }
        }
        "comment.add" | "comment.reply" => {
            map.remove("comment");
        }
        _ => {}
    }
    if let Some(made) = before.and_then(|before| before.made(command, objects)) {
        map.remove("id");
        map.remove("ids");
        match made.as_slice() {
            [one] if !matches!(command, "page.duplicate" | "link.addFromUrls" | "form.detectFields" | "bookmark.addFromStructure") => {
                map.insert("id".into(), json!(one));
            }
            [] if matches!(command, "bookmark.rename" | "bookmark.move") => {}
            _ => {
                map.insert("ids".into(), json!(made));
            }
        }
    }
    let mut out = Value::Object(map);
    pages_named(&mut out, objects);
    out
}

/// Puts `id` first in `object` (when there is one).
fn prepend_id(object: &mut Map<String, Value>, id: Option<String>) {
    let Some(id) = id else { return };
    let rest = std::mem::take(object);
    object.insert("id".into(), json!(id));
    object.extend(rest);
}

/// Each item of the list `key` of a per-page answer gets the id of its number (`image`, `line`,
/// `paragraph`): `<kind>:<page>/<n>`.
fn numbered(map: &mut Map<String, Value>, key: &str, kind: &str, objects: &Projection, mut more: impl FnMut(&mut Map<String, Value>, u64)) {
    let page = map.get("page").and_then(Value::as_u64).unwrap_or(0);
    for item in map.get_mut(key).and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
        let n = item.remove(kind).and_then(|n| n.as_u64());
        more(item, page);
        prepend_id(item, n.and_then(|n| item_id(objects, kind, page, n)));
    }
}

/// A bookmark of `bookmark.list` with its id in place of its path, and its children so.
fn bookmark_ids(item: &mut Value, objects: &Projection) {
    let Some(map) = item.as_object_mut() else { return };
    let path: Vec<u64> =
        map.remove("path").and_then(|path| path.as_array().map(|steps| steps.iter().filter_map(Value::as_u64).collect())).unwrap_or_default();
    prepend_id(map, bookmark_id_at(objects, &path));
    for child in map.get_mut("children").and_then(Value::as_array_mut).into_iter().flatten() {
        bookmark_ids(child, objects);
    }
}

/// Every page named by number in an answer (`page`, `toPage`, `nextPage`, a list `pages` of
/// numbers, a comment anchor's `page`) named by its id instead.
pub(crate) fn pages_named(value: &mut Value, objects: &Projection) {
    match value {
        Value::Object(map) => {
            for (key, member) in map.iter_mut() {
                match key.as_str() {
                    "page" | "toPage" | "nextPage" | "firstPage" | "lastPage" if member.is_u64() => {
                        if let Some(id) = member.as_u64().and_then(|n| page_id_of(objects, n)) {
                            *member = json!(id);
                        }
                    }
                    "pages" if member.as_array().is_some_and(|list| !list.is_empty() && list.iter().all(Value::is_u64)) => {
                        let ids: Vec<Value> = member
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_u64)
                            .filter_map(|n| page_id_of(objects, n))
                            .map(Value::String)
                            .collect();
                        *member = Value::Array(ids);
                    }
                    "anchor" => {
                        if let Some(anchor) = member.as_object_mut()
                            && let Some(id) =
                                anchor.get("page").and_then(Value::as_str).and_then(|n| n.parse().ok()).and_then(|n| page_id_of(objects, n))
                        {
                            anchor.insert("page".into(), json!(id));
                        }
                    }
                    _ => pages_named(member, objects),
                }
            }
        }
        Value::Array(list) => list.iter_mut().for_each(|item| pages_named(item, objects)),
        _ => {}
    }
}

/// `inspect()`'s answer as an agent reads it: each page by its id with its label and displayed
/// size and rotation (in page order, so a page's place is its place in the list), and the text's
/// pages by id. The canvas layout (`area`, `row`) is the editor's.
pub(crate) fn inspected(mut inspect: Value, objects: &Projection) -> Value {
    if let Some(map) = inspect.as_object_mut() {
        let pages: Vec<Value> = objects
            .pages
            .iter()
            .map(|view| {
                let mut page = Map::new();
                page.insert("id".into(), json!(projection::page_tool_id(&view.id)));
                for key in ["label", "width", "height", "rotation"] {
                    if let Some(value) = view.fields.get(key) {
                        page.insert(key.into(), value.clone());
                    }
                }
                Value::Object(page)
            })
            .collect();
        map.insert("pages".into(), Value::Array(pages));
        map.remove("layout");
        map.remove("viewRotation");
        if let Some(text) = map.get_mut("text") {
            pages_named(text, objects);
        }
    }
    inspect
}

// ---------------------------------------------------------------------------------------------
// The catalogue an agent reads.

fn page_node(what: &str, required: bool) -> Value {
    let mut node = json!({ "type": "string", "description": format!("{what}: a page's id (\"page:…\"), as pdf_inspect lists the pages.") });
    if required {
        node["required"] = json!(true);
    }
    node
}

fn pages_node(what: &str, required: bool) -> Value {
    let mut node = json!({ "type": "array", "items": { "type": "string" }, "description": format!("{what}: page ids (\"page:…\"), as pdf_inspect lists the pages.") });
    if required {
        node["required"] = json!(true);
    }
    node
}

fn id_node(what: &str) -> Value {
    json!({ "type": "string", "required": true, "description": what })
}

fn ids_node(what: &str, required: bool) -> Value {
    let mut node = json!({ "type": "array", "items": { "type": "string" }, "description": what });
    if required {
        node["required"] = json!(true);
    }
    node
}

const FIELD_ID: &str = "The form field's id (\"field:…\"), as form.listFields gives it.";
const BOOKMARK_ID: &str = "The bookmark's id (\"bookmark:…\"), as bookmark.list gives it.";

/// A command's parameters as an agent writes them ([`params`] turns them back).
fn agent_schema(command: &str, schema: &mut Map<String, Value>) {
    let required =
        |schema: &Map<String, Value>, key: &str| schema.get(key).and_then(|node| node.get("required")).and_then(Value::as_bool).unwrap_or(false);
    let set = |schema: &mut Map<String, Value>, key: &str, node: Value| {
        schema.insert(key.to_owned(), node);
    };
    match command {
        // An attachment needs a file, which an agent names none of.
        "comment.add" => {
            if let Some(kinds) = schema.get_mut("kind").and_then(|node| node.get_mut("enum")).and_then(Value::as_array_mut) {
                kinds.retain(|kind| kind != "attachment");
            }
        }
        "page.number" => {
            set(schema, "from", page_node("The first page labelled", true));
            set(schema, "to", page_node("The last page labelled", true));
        }
        "link.edit" | "link.delete" => {
            schema.remove("index");
            schema.remove("page");
            set(schema, "id", id_node("The link's id, as link.list gives it."));
        }
        "bookmark.rename" | "bookmark.delete" | "bookmark.setPage" | "bookmark.move" => {
            schema.remove("path");
            set(schema, "id", id_node(BOOKMARK_ID));
            if schema.contains_key("parent") {
                set(schema, "parent", json!({ "type": "string", "description": "The new parent's id (\"bookmark:…\"); omit for the top level." }));
            }
        }
        "bookmark.add" => {
            set(schema, "parent", json!({ "type": "string", "description": "The parent bookmark's id (\"bookmark:…\"); omit for the top level." }))
        }
        "form.fill" => set(
            schema,
            "values",
            json!({ "type": "object", "required": true, "additionalProperties": true, "description": "Field id (\"field:…\", as form.listFields gives it) → value: a string for text fields, combo boxes and radio groups (an option), true/false for check boxes, an array of strings for multi-select lists." }),
        ),
        "form.reset" => {
            schema.remove("fields");
            set(schema, "ids", ids_node("The fields to reset, by id (\"field:…\"); omit for every field.", false));
        }
        "form.setProps" => {
            schema.remove("field");
            schema.remove("fields");
            set(schema, "ids", ids_node("The fields to change, by id (\"field:…\"), 1 to 1000; name, frame and rotation change one field.", true));
        }
        "form.deleteField" | "form.setScript" | "form.listActions" | "form.setActions" => {
            schema.remove("field");
            set(schema, "id", id_node(FIELD_ID));
        }
        "form.setTabOrder" | "script.run" => {
            if schema.remove("field").is_some() {
                set(schema, "id", json!({ "type": "string", "description": FIELD_ID }));
            }
        }
        "object.move" => {
            schema.remove("page");
            schema.remove("objects");
            set(
                schema,
                "ids",
                ids_node("The items to move, by the ids object.list gives (\"paragraph:…\", \"image:…\", \"content:…\"), all on one page.", true),
            );
        }
        "content.set" | "content.delete" => {
            schema.remove("page");
            schema.remove("index");
            set(schema, "id", id_node("The added item's id (\"content:…\"), as content.list gives it."));
        }
        "image.edit" => {
            schema.remove("page");
            schema.remove("image");
            set(schema, "id", id_node("The image's id (\"image:…\"), as page.listImages gives it."));
        }
        "text.edit" => {
            schema.remove("page");
            schema.remove("paragraph");
            schema.remove("line");
            set(schema, "id", id_node("A paragraph's id (\"paragraph:…\", from text.listParagraphs) or a line's (\"line:…\", from text.listLines)."));
        }
        _ => {}
    }
    if let Some(node) = schema.get_mut("anchor").and_then(Value::as_object_mut) {
        node.insert("description".into(), json!("Where the thread is: page (the page's id, \"page:…\") and point {x, y} (points from the top-left of the displayed page), as comment.list reads it back."));
        if let Some(page) = node.get_mut("properties").and_then(|properties| properties.get_mut("page")) {
            *page = json!({ "type": "string", "description": "The page's id (\"page:…\")." });
        }
    }
    if let Some(actions) =
        schema.get_mut("actions").and_then(|node| node.get_mut("items")).and_then(|items| items.get_mut("properties")).and_then(Value::as_object_mut)
    {
        actions.insert("page".into(), json!({ "type": "string", "description": "The page to go to, by id (\"page:…\")." }));
        for key in ["reset", "show", "hide"] {
            actions.insert(key.into(), json!({ "type": "array", "items": { "type": "string" }, "description": "Form fields by id (\"field:…\")." }));
        }
    }
    let keys: Vec<String> = schema.keys().cloned().collect();
    for key in keys {
        let required = required(schema, &key);
        match key.as_str() {
            "page" if !matches!(command, "page.number") => set(schema, "page", page_node("The page", required)),
            "toPage" => set(schema, "toPage", page_node("The page the link goes to", required)),
            "pages" => {
                let what = schema
                    .get("pages")
                    .and_then(|node| node.get("description"))
                    .and_then(Value::as_str)
                    .map(|text| text.trim_end_matches('.').replace("1-based page numbers", "The pages"))
                    .unwrap_or_else(|| "The pages".into());
                set(schema, "pages", pages_node(&what, required));
            }
            _ => {}
        }
    }
}

/// What a command does, in the words of the parameters an agent writes, where the tool's own
/// text names the page numbers, places, paths and names the editor writes.
const DESCRIPTIONS: &[(&str, &str)] = &[
    (
        "comment.add",
        "Start a comment thread; answers its id. kind (default note) picks the markup. A note: anchor {page (the page's id), point {x, y}} and body, as comment.list reads it back. Every other kind: page (the page's id) and its geometry, in points from the top-left of the displayed page, y down. stamp: at [x, y] (its centre) and stamp (approved, completed, confidential, draft, final, forComment, forPublicRelease, informationOnly, notApproved, notForPublicRelease, preliminaryResults, void, accepted, initialHere, rejected, signHere, witness), dynamic for a By … at … line. highlight, underline, strikeout, squiggly, replace: find (text on the page; every match with all: true) or quads; replace also body, the new text. rectangle, oval, textbox: frame. line, arrow: from, to, optional endings [start, end]. ink: strokes [[[x, y], …], …]. polygon, cloud, polyline: points [[x, y], …]. callout: frame (its text box), to, optional knee. caret: at, the insertion point. Style: color, fill, opacity, width, fontSize, icon (a note's: comment, note, help, insert, key, newParagraph, paragraph). Undoable.",
    ),
    (
        "form.setProps",
        "Change properties of the fields whose ids `ids` lists (1–1000) in one atomic, undoable edit; an invalid or locked field leaves every field unchanged. Only the given properties change. name (rename), frame (position and size) and rotation (0, 90, 180 or 270, clockwise) change one field. tooltip, readOnly, required, multiline, maxLength (0 = no limit), options, fontSize (0 = auto), format, validate, calculate (each an object as described, or null to remove it), align, default, flags, checkStyle, locked, appearance.",
    ),
    (
        "text.edit",
        "Replace the text of one paragraph (its id from text.listParagraphs: rewrapped to the paragraph's width with its line spacing) or one line (its id from text.listLines) in place, keeping position, size and colour. A paragraph also takes formatting: fontFamily (helvetica, times, courier) with bold and italic, fontSize, color ({\"rgb\": \"#RRGGBB\"}), align, underline, lineSpacing (× fontSize), charSpacing, scale, and width to rewrap it; text may then be left out. object.move moves it. Text no available font can show is refused. Undoable.",
    ),
    (
        "image.edit",
        "Change one of a page's images (its id from page.listImages): action move (frame: its new {x, y, width, height} in top-left-origin points), rotate (quarters clockwise, default 1), flipHorizontal, flipVertical or delete. Undoable.",
    ),
    (
        "fillSign.add",
        "Fill in a form that has no fields, on page (a page's id): type text (text, 10 pt), place a check, cross, dot or line, today's date (in the date format of fillSign.setDateFormat, or format), or a signature or initials drawn from text in a script font. at [x, y] is in points from the top-left of the page: text's top-left, a mark's centre, a signature's left edge centred vertically. Answers the new annotation's id; comment.list lists it. Undoable.",
    ),
    (
        "file.setWatermark",
        "Add a text watermark to pages (page ids; every page without): text at scale of the page (default 0.5), rotated by rotation (degrees, clockwise; default -45), semi-transparent (opacity 0–1, default 0.5), fitted to the page unless fontSize is given, on top unless behind: true. replace: true swaps out existing ones. Undoable.",
    ),
    (
        "file.setBackground",
        "Fill the backgrounds of pages (page ids; every page without) with color, behind the content, at opacity. replace: true swaps out existing ones. Undoable.",
    ),
    (
        "link.list",
        "Every link: its id (link.edit and link.delete take it), page (its id), frame ({x, y, width, height}, points from the top-left of the page), border (true when the link draws its border), color (in the colour space the file writes it in, as link.edit takes it) and where it goes (url, or toPage: the page's id).",
    ),
    (
        "link.add",
        "Add a link over frame on page that opens url or goes to toPage (a page's id); answers the new link's id. Appearance: border (true draws the rectangle), color, width 1-3, highlight none/invert/outline/inset. Undoable.",
    ),
    (
        "link.edit",
        "Change a link's frame, destination (url, or toPage: a page's id) or appearance; the link is named by its id from link.list. Undoable.",
    ),
    ("link.delete", "Delete one link, named by its id from link.list. Undoable."),
    (
        "link.addFromUrls",
        "Find web addresses (http://, https://, www.) in the text of every page and make them clickable links; answers the URLs and the new links' ids. Undoable.",
    ),
    (
        "bookmark.list",
        "The bookmarks in outline order, one page of the list at a time: each with its id (the other bookmark commands take it), title, target page (its id; left out when it goes to none) and open state, and its children. next is the offset of the following page of the list, or null at the end. Bookmarks nested deeper than 33 levels are not listed.",
    ),
    (
        "bookmark.add",
        "Add a bookmark that goes to page (a page's id), under parent (a bookmark's id; the top level without it), at position among its siblings (from 1; last without it); answers the new bookmark's id. Undoable.",
    ),
    ("bookmark.rename", "Change the title of the bookmark with this id; answers its new id (a bookmark's id is made of its titles). Undoable."),
    ("bookmark.delete", "Delete the bookmark with this id and the bookmarks under it. Undoable."),
    (
        "bookmark.move",
        "Move the bookmark with this id (with its children) under parent (a bookmark's id; the top level without it) at position (from 1, counted after it is removed; last without it); answers its new id. Undoable.",
    ),
    ("bookmark.setPage", "Point the bookmark with this id at page (a page's id). Undoable."),
    (
        "form.listFields",
        "Every interactive form field: its id (the form commands take it), name, kind (text, checkbox, radio, combo, list, button, signature), value (left out when empty), options, page (its id), frame ({x, y, width, height}, top-left-origin points) and rotation of its first widget, readOnly and required, fontSize (0: auto), align (left, center or right), and widgets: every widget's page, frame, rotation, tab (its place in the tab order), appearance and, for check boxes and radio buttons, its export value and whether it is on.",
    ),
    (
        "form.fill",
        "Set several fields at once (one undo step). values maps field ids (from form.listFields) to: a string for text fields, combo boxes and radio groups (an option), true/false for check boxes, an array of strings for multi-select lists. Appearances are regenerated so every viewer shows the values.",
    ),
    ("form.reset", "Reset fields to their default values: every field, or those whose ids `ids` lists. Undoable."),
    (
        "form.addField",
        "Add a form field on page (a page's id) at frame {x, y, width, height} (points from the top-left of the displayed page); answers the new field's id. kind: text, date, checkbox, radio, combo, list, button, image (a picture placeholder), signature. name defaults to the next free name (Text1, Check Box1, …). Radio buttons join the radio group named by group (a new group otherwise) with the export value export. Undoable.",
    ),
    ("form.deleteField", "Delete the form field with this id and all its widgets. Undoable."),
    (
        "comment.list",
        "Every comment thread (an annotation other than links, form widgets, pop-ups and replies) in document order: its id (the comment commands take it), anchor {page (the page's id), point, label}, resolved, comments (the thread's first comment, then its replies, each with id, author, name, body and created, ISO 8601 UTC), kind (the word comment.add takes; redaction for a redaction mark), frame ({x, y, width, height}), areas (one rectangle per marked line), color and fill (colour objects in the colour space the file writes them in), reviewState, marked and locked. page (a page's id) lists one page's threads only.",
    ),
    (
        "content.list",
        "Text and pictures added with page.addText (or Edit a PDF ▸ Add content): each with its id (content.set and content.delete take it), kind (text or image), frame ({x, y, width, height}, points from the top-left of the page), the text's fontFamily, fontSize, bold and italic, and an image's rotation, flipH and flipV.",
    ),
    (
        "content.set",
        "Move or resize (frame), retype (text) or restyle (fontFamily, fontSize, bold, italic, color, align) the added item with this id (from content.list). Images: rotation (0, 90, 180 or 270 degrees, clockwise), flipH / flipV, crop. Undoable.",
    ),
    ("content.delete", "Delete the added item with this id (from content.list). Undoable."),
    (
        "page.addText",
        "Add text as page content (not a comment) on page (a page's id): at [x, y] (top-left, points from the top-left of the displayed page) with width (wrap width, default 200), or frame. Newlines start new lines; long lines wrap. Style: fontFamily helvetica/times/courier or a document font's family, fontSize, bold, italic, color, align left/center/right. Answers the new item's id, which content.set takes. Undoable.",
    ),
    (
        "object.list",
        "The paragraphs, images and grouped artwork, and added content of a page, each with its id (\"paragraph:…\", \"image:…\", \"content:…\"; object.move takes them), contentKind (text, image or form), area ({x, y, width, height} on the displayed page) and the document's generation. The ids are places in the page's lists: read them again after the page changes, and give generation to object.move to refuse a stale list.",
    ),
    (
        "object.move",
        "Move items of one page together by offset [dx, dy] in points (right and down are positive): 1–1000 ids from object.list. Keeps glyph codes, fonts, image data and spacing; one undo step. Clipped and vertical text are refused; an id that no longer names the item refuses the whole move.",
    ),
    (
        "page.listImages",
        "The raster images and grouped artwork a page draws: each with its id (image.edit takes it), frame ({x, y, width, height}, top-left-origin points), kind (image or form), pixelWidth and pixelHeight (0 for forms) and resource name. Ids are places in the page's list: read them again after the page changes.",
    ),
    (
        "text.listParagraphs",
        "The paragraphs on a page (lines grouped by font, size, alignment and spacing): each with its id (text.edit takes it), text, its lines' ids, area ({x, y, width, height}, top-left-origin points), baseFont (the font name inside the PDF, which text.edit does not take as fontFamily) and fontSize. Ids are places in the page's list: read them again after the page changes.",
    ),
    (
        "text.listLines",
        "The lines of existing text on a page: each with its id (text.edit takes it), text, area ({x, y, width, height}, top-left-origin points), baseFont and fontSize. Ids are places in the page's list: read them again after the page changes.",
    ),
];

/// The catalogue as an agent is offered it: without [`WITHHELD`], each command's parameters in
/// the form an agent writes them, and each kept command found by the ids it replaces (`keywords`),
/// so a search for an editor's command finds the one to use.
pub(crate) fn offer(commands: &mut Vec<KitCommand>) {
    commands.retain(|command| withheld(&command.id).is_none());
    for command in commands.iter_mut() {
        if let Some(Value::Object(schema)) = command.schema.as_mut() {
            agent_schema(&command.id, schema);
        }
        if let Some((_, text)) = DESCRIPTIONS.iter().find(|(id, _)| *id == command.id) {
            command.description = (*text).to_owned();
            command.params = Some((*text).to_owned());
        }
        command.places = match command.id.as_str() {
            "page.move" => &["to"],
            "page.insertBlank" => &["at"],
            _ => &[],
        };
        if matches!(command.id.as_str(), "link.edit" | "link.delete") {
            command.targets = Some("id");
            command.object_types = &[("id", &["Link"])];
        }
        for (old, instead) in WITHHELD {
            if kept_command(instead) == Some(command.id.as_str()) && !command.keywords.iter().any(|keyword| keyword == old) {
                command.keywords.push((*old).to_owned());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_withheld_command_names_what_an_agent_uses() {
        for (id, instead) in WITHHELD {
            assert!(!instead.is_empty(), "{id}");
            let refused = refuse_withheld(id).err().unwrap_or_default();
            assert!(refused.contains(instead), "{refused}");
        }
        assert!(refuse_withheld("comment.list").is_ok());
    }

    #[test]
    fn an_item_id_names_its_kind_page_and_place() {
        let objects = Projection { pages: vec![projection::PageView { id: "p4".into(), ..page() }], ..Projection::default() };
        assert_eq!(item_at(&objects, &json!("paragraph:p4/2"), "id", &[PARAGRAPH]), Ok(("paragraph".into(), 1, 2)));
        assert!(item_at(&objects, &json!("image:p4/2"), "id", &[PARAGRAPH]).is_err());
        assert!(item_at(&objects, &json!("paragraph:p9/2"), "id", &[PARAGRAPH]).is_err());
        assert_eq!(page_number(&objects, &json!("page:p4"), "page"), Ok(1));
        let refused = page_number(&objects, &json!(1), "page").err().unwrap_or_default();
        assert!(refused.contains("page:") && refused.contains("pdf_inspect"), "{refused}");
    }

    fn page() -> projection::PageView {
        projection::PageView {
            id: String::new(),
            stored: false,
            obj: kition_pdf_cos::ObjRef { num: 1, generation: 0 },
            fields: Map::new(),
            comments: Vec::new(),
            links: Vec::new(),
            geometry: projection::PageGeometry::default(),
        }
    }
}
