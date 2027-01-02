//! What an agent sees of the kit: one way to do each thing (owner, 2026-12-09).
//!
//! An agent names every page, comment, link, form field, bookmark and item of page content by the
//! one `id` the reads answer for it, and every answer names them so:
//!
//! - a page: `page:<id>`, its id in the object model (`pdf_inspect` lists them in page order);
//! - a comment: `comment:<id>` (`comment.list`'s `id`, the object model's `Annotation`);
//! - a link: `link:<id>` (`link.list`'s `id`, the object model's `Link`);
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
use std::sync::LazyLock;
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
/// answer. Declared once, in `kit.json`'s `agent.editorOnly`: Kition's tools neither list them to
/// an agent nor run them for one. The kit refuses them only where that declaration does not reach:
/// a step of `edit.batch`, whose steps the tools do not see ([`params`]).
pub static EDITOR_ONLY: LazyLock<Vec<(String, String)>> = LazyLock::new(|| declared(false));

/// The parameters the editor keeps for the person (`agent.editorOnly` keys
/// `<command>#<parameter>`: the editor's page numbers and places, where an agent names the object
/// by its id), each as `(command, parameter, what an agent gives instead)`. Kition's tools leave
/// them out of the catalogue and refuse a step that gives one; the kit refuses them in a step of
/// `edit.batch` ([`params`]).
pub static EDITOR_ONLY_PARAMS: LazyLock<Vec<(String, String, String)>> = LazyLock::new(|| {
    declared(true)
        .into_iter()
        .filter_map(|(key, instead)| key.split_once('#').map(|(command, param)| (command.to_owned(), param.to_owned(), instead.clone())))
        .collect()
});

/// `kit.json`'s `agent.editorOnly`: its commands, or (`params`) its `<command>#<parameter>` keys.
fn declared(params: bool) -> Vec<(String, String)> {
    let manifest: Value = serde_json::from_str(include_str!("../../../kit.json")).unwrap_or_default();
    manifest["agent"]["editorOnly"]
        .as_object()
        .map(|declared| {
            declared
                .iter()
                .filter(|(key, _)| key.contains('#') == params)
                // `false` opens a command Kition closes to agents by default: not the editor's.
                .filter_map(|(key, instead)| instead.as_str().map(|instead| (key.clone(), instead.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

/// The first command `instead` names (`text.extract {pages, area}`: `text.extract`), which a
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
    EDITOR_ONLY.iter().find(|(id, _)| id == command).map(|(_, instead)| instead.as_str())
}

/// `command` refused to an agent when the editor keeps it, naming what it uses instead.
pub(crate) fn refuse_withheld(command: &str) -> Result<(), String> {
    match withheld(command) {
        Some(instead) => Err(format!("{command} is the editor's and is not offered to agents; an agent uses {instead}")),
        None => Ok(()),
    }
}

/// A parameter of `command` in `params` that the editor keeps for the person, refused naming what
/// an agent gives instead ([`EDITOR_ONLY_PARAMS`]).
fn refuse_withheld_params(command: &str, params: &Value) -> Result<(), String> {
    match EDITOR_ONLY_PARAMS.iter().find(|(owner, param, _)| owner == command && params.get(param).is_some()) {
        Some((_, param, instead)) => Err(format!("`{param}` of {command} is the editor's, not an agent's parameter: use {instead}")),
        None => Ok(()),
    }
}

/// Commands an agent does not call itself but through Kition's tools, which kition-sdk closes to
/// its steps in every kit (`kition_kit::schema::AGENT_CLOSED`): `pdf_inspect` draws its previews
/// with `file.render` (`agent.render`), and `pdf_export` writes what `file.export` makes
/// (`agent.export`).
pub(crate) const SHARED: &[&str] = &["file.render", "file.export"];

/// The commands an agent runs (agent-interface standard, section 4: the kit's own check is an
/// allow-list). Every engine command is here, in [`SHARED`], or in `agent.editorOnly`, exactly
/// once; a command new to the engine is a person's until it is listed here.
pub(crate) const OFFERED: &[&str] = &[
    "accessibility.check",
    "accessibility.listFigures",
    "accessibility.setAlt",
    "action.list",
    "bookmark.add",
    "bookmark.addFromStructure",
    "bookmark.delete",
    "bookmark.list",
    "bookmark.move",
    "bookmark.rename",
    "bookmark.setPage",
    "comment.add",
    "comment.delete",
    "comment.edit",
    "comment.list",
    "comment.lock",
    "comment.mark",
    "comment.move",
    "comment.reply",
    "comment.resolve",
    "comment.setReviewState",
    "content.delete",
    "content.list",
    "content.set",
    "edit.batch",
    "edit.redo",
    "edit.undo",
    "file.auditSpace",
    "file.compare",
    "file.compareMark",
    "file.flatten",
    "file.getHiddenInfo",
    "file.listRevisions",
    "file.properties",
    "file.protect",
    "file.removeHidden",
    "file.removeMarks",
    "file.setBackground",
    "file.setHeaderFooter",
    "file.setInitialView",
    "file.setWatermark",
    "file.unprotect",
    "fillSign.add",
    "fillSign.setDateFormat",
    "form.addField",
    "form.deleteField",
    "form.detectFields",
    "form.fill",
    "form.listActions",
    "form.listFields",
    "form.reset",
    "form.setActions",
    "form.setProps",
    "form.setTabOrder",
    "image.delete",
    "image.edit",
    "link.add",
    "link.addFromUrls",
    "link.delete",
    "link.edit",
    "link.list",
    "measure.area",
    "measure.distance",
    "measure.getInfo",
    "measure.list",
    "measure.perimeter",
    "measure.setScale",
    "object.list",
    "object.move",
    "ocr.recognize",
    "ocr.status",
    "page.addText",
    "page.delete",
    "page.duplicate",
    "page.insertBlank",
    "page.listImages",
    "page.move",
    "page.number",
    "page.rotate",
    "page.setBox",
    "pdfa.convert",
    "pdfa.verify",
    "redaction.apply",
    "redaction.mark",
    "signature.list",
    "text.edit",
    "text.extract",
    "text.find",
    "text.listLines",
    "text.listParagraphs",
];

/// Whether an agent's call of `command` reaches the engine: an offered command or a shared one.
pub(crate) fn allowed(command: &str) -> bool {
    OFFERED.contains(&command) || SHARED.contains(&command)
}

/// Refuses an agent's call of a command that is neither offered to agents nor shared, naming what
/// an agent uses instead when `agent.editorOnly` says it. Runs before the command.
pub(crate) fn refuse_unoffered(command: &str) -> Result<(), String> {
    if allowed(command) {
        return Ok(());
    }
    refuse_withheld(command)?;
    Err(format!("{command} is not offered to agents: pdf_commands lists the commands an agent runs"))
}

// ---------------------------------------------------------------------------------------------
// Ids.

/// The kinds of page content an id names, and the word the tools take for each.
pub(crate) const PARAGRAPH: &str = "paragraph";
pub(crate) const LINE: &str = "line";
pub(crate) const IMAGE: &str = "image";
pub(crate) const CONTENT: &str = "content";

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
    let bare = id
        .strip_prefix(projection::LINK_PREFIX)
        .ok_or_else(|| format!("{id:?} is no link's id; a link's id starts with \"link:\" (link.list gives it)"))?;
    for (page, view) in objects.pages.iter().enumerate() {
        if let Some(link) = view.links.iter().find(|link| link.id == bare) {
            return Ok((page as u64 + 1, link.index as u64));
        }
    }
    Err(format!("no link has the id {id:?}; link.list gives each link's id"))
}

fn link_id_at(objects: &Projection, page: u64, index: u64) -> Option<String> {
    objects.link_at(page, index).map(|(_, link)| projection::link_tool_id(&link.id))
}

/// A thread's id (`thread:…`), which the tool takes as it is.
fn thread_named(value: &Value) -> Result<Value, String> {
    let id = value.as_str().ok_or("`id` is a thread's id (\"thread:…\", as comment.list gives it)")?;
    id.strip_prefix(projection::THREAD_PREFIX)
        .map(|_| value.clone())
        .ok_or_else(|| format!("`id`: {id:?} is no thread's id; a thread's id starts with \"thread:\" (comment.list gives it), a comment's (\"comment:…\") goes in `comment`"))
}

/// A comment's id (`comment:…`), which the tool takes as it is.
fn comment_named(value: &Value) -> Result<Value, String> {
    match value.as_str() {
        Some(id) if id.starts_with(projection::COMMENT_PREFIX) => Ok(value.clone()),
        _ => Err(format!("`comment`: {value} is no comment's id; a comment's id starts with \"comment:\" (comment.list gives it)")),
    }
}

/// A comment's id as an agent reads it, of the annotation's own id.
fn comment_id(bare: &str) -> String {
    projection::comment_tool_id(bare)
}

/// A thread's id as an agent reads it, of its annotation's own id.
fn thread_id(bare: &str) -> String {
    projection::thread_tool_id(bare)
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

/// The command that makes bookmarks of the document's headings, and answers all their ids.
pub(crate) const BOOKMARKS_OF_STRUCTURE: &str = "bookmark.addFromStructure";

/// The bookmarks `command` added, renamed or moved, in `after`, the document since.
pub(crate) fn bookmarks_placed<'a>(command: &str, asked: &Value, after: &'a Projection) -> Vec<&'a BookmarkView> {
    if command == BOOKMARKS_OF_STRUCTURE {
        // The first bookmark, and those under it.
        return after.all_bookmarks().into_iter().take_while(|item| item.path.first() == Some(&0)).collect();
    }
    bookmark_placed(command, asked, after).into_iter().collect()
}

/// The bookmark `command` added, renamed or moved, in `after`: the one at the place `asked` (the
/// tool's own params) put it. Its id alone cannot tell it: ids are made of titles, and one of a
/// title there already changes which of them is told by order.
fn bookmark_placed<'a>(command: &str, asked: &Value, after: &'a Projection) -> Option<&'a BookmarkView> {
    if !matches!(command, "bookmark.add" | "bookmark.rename" | "bookmark.move") {
        return None;
    }
    let steps = |key: &str| -> Vec<u64> { asked.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_u64).collect() };
    let mut path = steps("path");
    if command != "bookmark.rename" {
        let mut parent = steps("parent");
        // The bookmark left its old place first: a parent after it there moved up by one.
        if let Some((from, level)) = path.split_last()
            && let Some((step, _)) = parent.get_mut(level.len()..).and_then(<[u64]>::split_first_mut)
            && *step > *from
            && parent.starts_with(level)
        {
            parent[level.len()] -= 1;
        }
        let siblings = if parent.is_empty() { after.bookmarks.len() } else { after.bookmark_at(&parent)?.children.len() };
        // Itself among them.
        let last = siblings.checked_sub(1)?;
        let index = kition_pdf_automation::child_index(asked.get("position").and_then(Value::as_i64)).min(last);
        parent.push(u64::try_from(index).ok()? + 1);
        path = parent;
    }
    after.bookmark_at(&path)
}

/// A form field's name, by its id.
fn field_name(objects: &Projection, value: &Value, param: &str) -> Result<String, String> {
    let id = value.as_str().ok_or_else(|| format!("`{param}` is a form field's id (\"field:…\", as form.listFields gives it)"))?;
    let bare = id
        .strip_prefix(projection::FIELD_PREFIX)
        .ok_or_else(|| format!("`{param}`: {id:?} is no field's id; a field's id starts with \"field:\" (form.listFields gives it)"))?;
    // A field the file stores no id for is named by its fully qualified name (`field:<name>`): its
    // name is its identity, so the tool resolves it, and a field renamed since is no longer there.
    Ok(objects.fields.iter().find(|field| field.id == bare).map_or_else(|| bare.to_owned(), |field| field.name.clone()))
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
    // A thread is named by `thread:<id>`, one of its comments by `comment:<id>`.
    if command.starts_with("comment.") {
        convert(&mut map, "id", "id", thread_named)?;
        convert(&mut map, "comment", "comment", comment_named)?;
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
            convert(&mut map, "strokeWidth", "width", |value| Ok(value.clone()))?;
        }
        "bookmark.rename" | "bookmark.delete" | "bookmark.setPage" | "bookmark.move" => {
            convert(&mut map, "id", "path", |value| bookmark_path(objects, value, "id"))?;
            convert(&mut map, "parent", "parent", |value| bookmark_path(objects, value, "parent"))?;
        }
        "bookmark.add" => convert(&mut map, "parent", "parent", |value| bookmark_path(objects, value, "parent"))?,
        // The fields protocol's form.fill and form.reset name fields by their names, the keys of
        // `values` (the same in every kit that has fields): the tool takes them as they are.
        "form.setProps" => {
            let mut flags = Map::new();
            for key in FLAGS {
                if let Some(value) = map.remove(*key) {
                    flags.insert((*key).to_owned(), value);
                }
            }
            if !flags.is_empty() {
                map.insert("flags".into(), Value::Object(flags));
            }
            // A check box's default is whether it is on, as form.listFields reads its value.
            if let Some(on) = map.get("default").and_then(Value::as_bool) {
                let ids = map.get("ids").and_then(Value::as_array).cloned().unwrap_or_default();
                let state =
                    ids.first().and_then(|id| on_state(objects, id)).ok_or("a default of true or false is a check box's: name check boxes")?;
                map.insert("default".into(), json!(if on { state } else { String::new() }));
            }
            if let Some(ids) = map.remove("ids") {
                let names = field_names(objects, &ids, "ids")?;
                match names.as_array().map(Vec::as_slice) {
                    Some([one]) => map.insert("field".into(), one.clone()),
                    _ => map.insert("fields".into(), names),
                };
            }
        }
        "form.deleteField" | "form.listActions" | "form.setTabOrder" => {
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
        "image.edit" | "image.delete" => {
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
            if let Some(kind) = map.get("kind").and_then(Value::as_str).map(projection::engine_kind) {
                map.insert("kind".into(), json!(kind));
            }
            // Text found is marked wherever it is, as redaction.mark marks it.
            if map.contains_key("find") {
                map.insert("all".into(), json!(true));
            }
            convert(&mut map, "strokeWidth", "width", |value| Ok(value.clone()))?;
        }
        "comment.move" => anchor_page(&mut map, objects)?,
        "comment.edit" => {
            convert(&mut map, "strokeWidth", "width", |value| Ok(value.clone()))?;
            // comment.move moves a comment; its frame here resizes it where it is.
            if let (Some(frame), Some(thread)) = (map.get("frame"), map.get("id").and_then(Value::as_str).and_then(|id| objects.thread(id))) {
                let at = |key: &str| frame.get(key).and_then(Value::as_f64).unwrap_or(f64::NAN);
                let [left, top, _, _] = thread.rect;
                if (at("x") - f64::from(left)).abs() > 0.01 || (at("y") - f64::from(top)).abs() > 0.01 {
                    return Err(format!(
                        "frame resizes a comment where it is: its x and y stay {left} and {top}, as comment.list reads them; comment.move moves it"
                    ));
                }
            }
        }
        "link.add" => convert(&mut map, "strokeWidth", "width", |value| Ok(value.clone()))?,
        "comment.setReviewState" => {
            if let Some(state) = map.get("reviewState").and_then(Value::as_str).filter(|state| matches!(*state, "completed" | "none")) {
                let resolved = state == "completed";
                return Err(format!(
                    "comment.resolve {{\"resolved\": {resolved}}} {} a thread; comment.setReviewState sets accepted, rejected or cancelled",
                    if resolved { "resolves" } else { "reopens" }
                ));
            }
        }
        // A set command sets; the document's settings are read where its other facts are.
        "file.setInitialView" => {
            if !INITIAL_VIEW.iter().any(|key| map.contains_key(*key)) {
                return Err("file.setInitialView sets how the document opens (one of its settings); file.properties reads it as initialView".into());
            }
        }
        "measure.setScale" => {
            if ["unitsPerPoint", "points"].iter().all(|key| map.get(*key).is_none_or(Value::is_null)) {
                return Err("measure.setScale sets a scale: give unitsPerPoint, or points (two) with distance; measure.getInfo {page, points: [[x, y]]} reads the scale at a point".into());
            }
        }
        "fillSign.setDateFormat" | "fillSign.add" => {
            convert(&mut map, "format", "format", |value| {
                value
                    .as_str()
                    .ok_or_else(|| "`format` is a date pattern such as \"M/d/yyyy\"".to_owned())
                    .and_then(kit_date_pattern)
                    .map(Value::String)
            })?;
        }
        "edit.batch" => {
            if let Some(Value::Array(steps)) = map.get_mut("steps") {
                for step in steps.iter_mut().filter_map(Value::as_object_mut) {
                    let Some(id) = step.get("command").and_then(Value::as_str).map(str::to_owned) else { continue };
                    refuse_unoffered(&id)?;
                    let inner = step.remove("params").unwrap_or(Value::Null);
                    refuse_withheld_params(&id, &inner)?;
                    step.insert("params".into(), params_of(&id, inner, objects)?);
                }
            }
        }
        _ => {}
    }
    Ok(Value::Object(map))
}

/// The settings file.setInitialView takes (file.properties reads them as `initialView`).
pub(crate) const INITIAL_VIEW: &[&str] = &[
    "navigation",
    "layout",
    "magnification",
    "page",
    "fitWindow",
    "centerWindow",
    "fullScreen",
    "displayTitle",
    "hideMenubar",
    "hideToolbar",
    "hideWindowUi",
    "language",
    "binding",
];

/// The field flags form.setProps takes as members of their own (form.listFields reads them in
/// `flags`).
const FLAGS: &[&str] =
    &["scroll", "richText", "password", "fileSelect", "spellCheck", "comb", "sort", "editable", "multiSelect", "commitImmediately", "radiosInUnison"];

/// The state a check box shows when on, by its id.
fn on_state(objects: &Projection, id: &Value) -> Option<String> {
    let name = field_name(objects, id, "ids").ok()?;
    let field = objects.field(&name)?;
    field.fields.get("widgets")?.as_array()?.iter().find_map(|widget| widget.get("onState")?.as_str().map(str::to_owned))
}

fn agent_kind(kind: &str) -> &str {
    projection::kind_word(kind)
}

/// The date codes an agent writes, as the descriptions of Fill & Sign's dates name them.
const DATE_CODES: &str = "yyyy and yy (the year), MMMM, MMM, MM and M (the month), dd and d (the day), EEEE and EEE (the weekday)";

/// A date pattern in Unicode's letters (`M/d/yyyy`, `EEEE, MMMM d`) as Fill & Sign writes it
/// (`m/d/yyyy`, `dddd, mmmm d`). Text in `\` stays as it is, and so do the capitals of a word that are
/// no date code (the `D` of `Due M/d/yyyy`). Another letter that is no date code is refused, with the
/// pattern in the codes taken when the month, or another part, is only in another program's letters
/// (`yyyy-mm-dd`, `DD.MM.YYYY`), or a word needs `\` before its letters.
fn kit_date_pattern(pattern: &str) -> Result<String, String> {
    let wrong = match kit_date_codes(&words_as_they_are(pattern, "DY")) {
        Ok((_, false)) => return Err(format!("`format`: {pattern:?} shows no date; its codes are {DATE_CODES}")),
        Ok((out, true)) => return Ok(out),
        Err(wrong) => wrong,
    };
    // `m` beside `M` is a minute, which no date shows: nothing to write in its place.
    let (mut minute, mut month) = (false, false);
    let right = date_runs(&words_as_they_are(pattern, CODE_LETTERS), |c, run| {
        minute |= c == 'm';
        month |= c == 'M';
        match c {
            'm' => 'M',
            'Y' => 'y',
            'D' => 'd',
            'd' if run >= 3 => 'E',
            other => other,
        }
    });
    Err(match kit_date_codes(&right) {
        Ok((_, true)) if !(minute && month) => format!("`format`: `{wrong}` is no date code; write {right:?}"),
        _ => format!("`format`: `{wrong}` is no date code; the codes are {DATE_CODES}, and \\ before a letter shows it as it is"),
    })
}

/// The letters some program's date patterns give a meaning.
const CODE_LETTERS: &str = "yMdEmYDhHsta";

/// `pattern` with a `\` before each of `letters` in its words. A word is a run of letters with one that no
/// date pattern gives a meaning (`Due`, `le`); `yyyyMMdd` is none.
fn words_as_they_are(pattern: &str, letters: &str) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(first) = rest.chars().next() {
        let len = match first {
            '\\' => 1 + rest.chars().nth(1).map_or(0, char::len_utf8),
            c if c.is_ascii_alphabetic() => rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len()),
            c => c.len_utf8(),
        };
        let (word, after) = rest.split_at(len);
        let is_word = first.is_ascii_alphabetic() && !word.chars().all(|c| CODE_LETTERS.contains(c));
        for c in word.chars() {
            if is_word && letters.contains(c) {
                out.push('\\');
            }
            out.push(c);
        }
        rest = after;
    }
    out
}

/// `pattern` in Fill & Sign's letters, and whether it shows a date at all; or the first run of letters in it
/// that is no date code.
fn kit_date_codes(pattern: &str) -> Result<(String, bool), String> {
    let (mut wrong, mut dated) = (None, false);
    let out = date_runs(pattern, |c, run| {
        let letter = match (c, run) {
            ('y', 2 | 4) => 'y',
            ('M', 1..=4) => 'm',
            ('d', 1 | 2) | ('E', 3 | 4) => 'd',
            ('y' | 'M' | 'd' | 'E' | 'm' | 'Y' | 'D' | 'h' | 'H' | 's' | 't' | 'a', _) => {
                wrong.get_or_insert_with(|| c.to_string().repeat(run));
                c
            }
            (other, _) => return other,
        };
        dated = true;
        letter
    });
    wrong.map_or(Ok((out, dated)), Err)
}

/// `pattern` with each run of one character written in the character `letter` gives for it and its length.
/// Text in `\` stays as it is.
fn date_runs(pattern: &str, mut letter: impl FnMut(char, usize) -> char) -> String {
    let mut out = String::new();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            out.push(c);
            if let Some(next) = chars.next() {
                out.push(next);
            }
            continue;
        }
        let mut run = 1;
        while chars.peek() == Some(&c) {
            chars.next();
            run += 1;
        }
        out.extend(std::iter::repeat_n(letter(c, run), run));
    }
    out
}

/// A Fill & Sign date pattern (`m/d/yyyy`) in Unicode's letters (`M/d/yyyy`).
fn unicode_date_pattern(pattern: &str) -> String {
    date_runs(pattern, |c, run| match c {
        'm' => 'M',
        'd' if run >= 3 => 'E',
        other => other,
    })
}

/// The commands that delete objects named by id, and take several: what the tool deletes one at a
/// time, run as one step ([`deletions`]).
pub(crate) const DELETES: &[&str] = &["link.delete", "comment.delete", "content.delete", "image.delete", "bookmark.delete", "form.deleteField"];

/// An agent's `command {ids}` deleting several objects as the steps of one `edit.batch`, each
/// naming one by `id` (a reply of a thread by its thread and `comment`). `None` for another call.
/// They go from the last in the document to the first: an id that counts places (a page's items,
/// bookmarks of one title) holds while only what comes after it goes, and a bookmark goes before
/// the one it is under.
pub(crate) fn deletions(command: &str, params: &Value, objects: &Projection) -> Option<Result<Value, String>> {
    if !DELETES.contains(&command) {
        return None;
    }
    let ids = params.get("ids")?.as_array()?.clone();
    if ids.is_empty() {
        return Some(Err(format!("{command}: `ids` names at least one")));
    }
    let mut ids = ids;
    ids.sort_by_cached_key(|id| std::cmp::Reverse(id.as_str().and_then(|id| place_of(objects, id))));
    let steps: Vec<Value> = ids
        .iter()
        .map(|id| {
            let mut one = json!({ "id": id });
            // A comment (`comment:…`) of a thread: the thread when it is its first, else that reply.
            if command == "comment.delete"
                && let Some(comment) = id.as_str().and_then(|id| id.strip_prefix(projection::COMMENT_PREFIX))
                && let Some(thread) = objects.threads.iter().find(|thread| thread.comments.iter().any(|each| each.id == comment))
            {
                one =
                    if thread.id == comment { json!({ "id": thread_id(&thread.id) }) } else { json!({ "id": thread_id(&thread.id), "comment": id }) };
            }
            json!({ "command": command, "params": one })
        })
        .collect();
    Some(Ok(json!({ "steps": steps })))
}

/// Where in the document the thing an id names is, for the things told by their places.
fn place_of(objects: &Projection, id: &str) -> Option<Vec<u64>> {
    if let Some(item) = bookmark_by_id(objects, id) {
        return Some(item.path.iter().map(|step| *step as u64).collect());
    }
    if let Ok((page, index)) = link_at(objects, id) {
        return Some(vec![page, index]);
    }
    item_at(objects, &json!(id), "ids", &[CONTENT, IMAGE]).ok().map(|(_, page, n)| vec![page, n])
}

/// The ids of model objects (pages, comments, links, fields, bookmarks) an agent's parameters of
/// `command` name, whether or not they name anything now: what a write rests on when an id no
/// longer resolves, so that the guard says the object was `deleted` since the agent's basis.
pub(crate) fn named_ids(command: &str, params: &Value, objects: &Projection) -> Vec<String> {
    let mut ids = Vec::new();
    // A thread (`thread:…`) rests on its annotation, its first comment (`comment:…`).
    let mut push = |value: &Value| {
        if let Some(id) = value.as_str() {
            ids.push(id.strip_prefix(projection::THREAD_PREFIX).map_or_else(|| id.to_owned(), comment_id));
        }
    };
    for key in ["page", "toPage", "parent", "from", "to"] {
        if let Some(value) = params.get(key) {
            push(value);
        }
    }
    for key in ["pages", "ids"] {
        params.get(key).and_then(Value::as_array).into_iter().flatten().for_each(&mut push);
    }
    if let Some(value) = params.get("id") {
        push(value);
    }
    if let Some(value) = params.get("anchor").and_then(|anchor| anchor.get("page")) {
        push(value);
    }
    // form.fill and form.reset name fields by name: what they rest on is each named field's id.
    let names: Vec<&str> = match command {
        "form.fill" => params.get("values").and_then(Value::as_object).map(|values| values.keys().map(String::as_str).collect()).unwrap_or_default(),
        "form.reset" => params.get("fields").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    ids.extend(names.into_iter().filter_map(|name| field_id_of(objects, name)));
    // Page content is no object of the model: its id names its page, which the write rests on.
    let pages: Vec<String> = ids
        .iter()
        .filter_map(|id| id.split_once(':').filter(|(kind, _)| [PARAGRAPH, LINE, IMAGE, CONTENT].contains(kind)))
        .filter_map(|(_, rest)| rest.rsplit_once('/').map(|(page, _)| format!("{}{page}", projection::PAGE_PREFIX)))
        .collect();
    ids.retain(|id| ![PARAGRAPH, LINE, IMAGE, CONTENT].iter().any(|kind| id.starts_with(&format!("{kind}:"))));
    ids.extend(pages);
    ids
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
}

impl Made {
    pub(crate) fn of(objects: &Projection) -> Self {
        Self {
            pages: objects.pages.iter().map(|view| projection::page_tool_id(&view.id)).collect(),
            threads: objects.threads.iter().map(|thread| thread_id(&thread.id)).collect(),
            comments: objects.pages.iter().flat_map(|view| view.comments.iter().map(|comment| comment_id(&comment.id))).collect(),
            links: objects.pages.iter().flat_map(|view| view.links.iter().map(|link| projection::link_tool_id(&link.id))).collect(),
            fields: objects.fields.iter().map(|field| projection::field_tool_id(&field.id)).collect(),
        }
    }

    /// The ids in `after` that were not here before, in `after`'s order.
    fn new_ids(before: &BTreeSet<String>, after: Vec<String>) -> Vec<String> {
        after.into_iter().filter(|id| !before.contains(id)).collect()
    }

    /// What `command`, run with `asked`, made, when it makes pages, comments, links, fields or
    /// bookmarks; a bookmark renamed or moved, whose id is new too.
    fn made(&self, command: &str, asked: &Value, objects: &Projection) -> Option<Vec<String>> {
        let after = Self::of(objects);
        let ordered = |set: BTreeSet<String>, order: Vec<String>| order.into_iter().filter(|id| set.contains(id)).collect::<Vec<_>>();
        Some(match command {
            "page.insertBlank" | "page.duplicate" => {
                Self::new_ids(&self.pages, ordered(after.pages, objects.pages.iter().map(|view| projection::page_tool_id(&view.id)).collect()))
            }
            "comment.add" | "fillSign.add" | "measure.distance" | "measure.perimeter" | "measure.area" | "file.compareMark" => {
                Self::new_ids(&self.threads, ordered(after.threads, objects.threads.iter().map(|thread| thread_id(&thread.id)).collect()))
            }
            "comment.reply" => {
                let order = objects.pages.iter().flat_map(|view| view.comments.iter().map(|comment| comment_id(&comment.id))).collect();
                Self::new_ids(&self.comments, ordered(after.comments, order))
            }
            "link.add" | "link.addFromUrls" => {
                let order = objects.pages.iter().flat_map(|view| view.links.iter().map(|link| projection::link_tool_id(&link.id))).collect();
                Self::new_ids(&self.links, ordered(after.links, order))
            }
            "form.addField" | "form.detectFields" => {
                Self::new_ids(&self.fields, ordered(after.fields, objects.fields.iter().map(|field| projection::field_tool_id(&field.id)).collect()))
            }
            // By their places: others of their titles have new ids too.
            "bookmark.add" | "bookmark.rename" | "bookmark.move" | BOOKMARKS_OF_STRUCTURE => {
                bookmarks_placed(command, asked, objects).into_iter().map(|item| projection::bookmark_tool_id(&item.id)).collect()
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
    // A batch's steps answer as their commands do.
    if command == "edit.batch" {
        for step in map.get_mut("steps").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
            for key in SUMMARY {
                step.remove(*key);
            }
            if step.get("pages").is_some_and(Value::is_number) {
                step.remove("pages");
            }
        }
    }
    match command {
        "comment.list" => {
            for thread in map.get_mut("threads").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
                thread.remove("page");
                thread.remove("index");
                // The thread `thread:…` and its comments `comment:…`, as the tool lists them.
                if let Some(kind) = thread.get("kind").and_then(Value::as_str).map(agent_kind) {
                    thread.insert("kind".into(), json!(kind));
                }
                if let Some(width) = thread.remove("width") {
                    thread.insert("strokeWidth".into(), width);
                }
            }
        }
        "fillSign.setDateFormat" => {
            if let Some(format) = map.get("format").and_then(Value::as_str).map(unicode_date_pattern) {
                map.insert("format".into(), json!(format));
            }
            if let Some(presets) = map.get_mut("presets").and_then(Value::as_array_mut) {
                for preset in presets.iter_mut() {
                    match preset {
                        Value::String(pattern) => *pattern = unicode_date_pattern(pattern),
                        Value::Object(entry) => {
                            if let Some(pattern) = entry.get("format").and_then(Value::as_str).map(unicode_date_pattern) {
                                entry.insert("format".into(), json!(pattern));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        "link.list" => {
            for link in map.get_mut("links").and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut) {
                let id = page_of(link).zip(link.get("index").and_then(Value::as_u64)).and_then(|(page, index)| link_id_at(objects, page, index));
                link.remove("index");
                if let Some(width) = link.remove("width") {
                    link.insert("strokeWidth".into(), width);
                }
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
                // The flags are booleans of their own, as form.setProps takes them.
                if let Some(Value::Object(flags)) = field.remove("flags") {
                    field.extend(flags);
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
        // The older version's pages are another file's: a place there, not a page's id here.
        "file.compare" => {
            for change in map.get_mut("changes").and_then(Value::as_array_mut).into_iter().flatten() {
                if let Some(old) = change.get_mut("old").and_then(Value::as_object_mut)
                    && let Some(page) = old.remove("page")
                {
                    old.insert("pageNumber".into(), page);
                }
            }
        }
        _ => {}
    }
    if let Some(made) = before.and_then(|before| before.made(command, asked, objects)) {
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

/// Whether `command` rearranged pages that have labels of their own (i, ii, A-1 …), which went with
/// the pages: the answer says so, as the numbers may no longer follow each other. `objects` is the
/// document after the command.
pub(crate) fn labels_kept(command: &str, objects: &Projection) -> bool {
    matches!(command, "page.delete" | "page.move" | "page.insertBlank" | "page.duplicate")
        && objects
            .pages
            .iter()
            .enumerate()
            .any(|(at, page)| page.fields.get("label").and_then(Value::as_str).is_some_and(|label| label.parse().ok() != at.checked_add(1)))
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
    prepend_id(map, objects.bookmark_at(&path).map(|item| projection::bookmark_tool_id(&item.id)));
    if let Some(open) = map.remove("open") {
        map.insert("expanded".into(), open);
    }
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
            .enumerate()
            .map(|(index, view)| {
                let mut page = Map::new();
                page.insert("id".into(), json!(projection::page_tool_id(&view.id)));
                if let Some(media) = map.get("pages").and_then(|pages| pages.get(index)).and_then(|p| p.get("media")) {
                    page.insert("media".into(), media.clone());
                }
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

/// Choice options as form.listFields reads them.
fn options_node() -> Value {
    json!({
        "type": "array",
        "items": { "type": "object", "additionalProperties": false, "properties": { "value": { "type": "string", "required": true }, "label": { "type": "string", "required": true } } },
        "description": "Combo box / list box items: each {value, label}, its export value and the text it shows, as form.listFields reads them.",
    })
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
        // An attachment needs a file, which an agent names none of; kinds are the vocabulary's
        // words; text found is marked wherever it is (no `all`).
        "comment.add" => {
            if let Some(kinds) = schema.get_mut("kind").and_then(|node| node.get_mut("enum")).and_then(Value::as_array_mut) {
                kinds.retain(|kind| kind != "attachment");
                for kind in kinds.iter_mut() {
                    if let Some(word) = kind.as_str().map(agent_kind) {
                        *kind = json!(word);
                    }
                }
            }
            schema.remove("all");
            if let Some(find) = schema.get_mut("find") {
                find["description"] = json!("Text on the page to mark up (case-insensitive): every match is marked.");
            }
        }
        "comment.setReviewState" => {
            if let Some(states) = schema.get_mut("reviewState").and_then(|node| node.get_mut("enum")).and_then(Value::as_array_mut) {
                states.retain(|state| state != "completed" && state != "none");
            }
        }
        "measure.setScale" => {
            schema.remove("at");
        }
        "fillSign.add" | "fillSign.setDateFormat" => {
            if let Some(format) = schema.get_mut("format") {
                format["description"] = json!(if command == "fillSign.add" {
                    "For kind date: this pattern (1 to 64 characters) instead of the one fillSign.setDateFormat set, in the same codes, e.g. \"dd.MM.yyyy\"."
                } else {
                    "The pattern, 1 to 64 characters, e.g. \"yyyy-MM-dd\"."
                });
            }
        }
        "form.addField" => {
            // A date field is a text field with a date format (form.setProps); an image field
            // shows a picture an agent names no file for.
            if let Some(kinds) = schema.get_mut("kind").and_then(|node| node.get_mut("enum")).and_then(Value::as_array_mut) {
                kinds.retain(|kind| kind != "date" && kind != "image");
            }
            set(schema, "options", options_node());
        }
        "page.number" => {
            set(schema, "from", page_node("The first page labelled", true));
            set(schema, "to", page_node("The last page labelled", true));
        }
        "link.edit" => {
            schema.remove("index");
            schema.remove("page");
            set(schema, "id", id_node("The link's id (\"link:…\"), as link.list gives it."));
        }
        "link.delete" => {
            schema.remove("index");
            schema.remove("page");
            set(schema, "ids", ids_node("The links to delete, by the ids link.list gives (\"link:…\").", true));
        }
        "bookmark.delete" => {
            schema.remove("path");
            set(schema, "ids", ids_node("The bookmarks to delete (with the ones under them), by the ids bookmark.list gives.", true));
        }
        "bookmark.rename" | "bookmark.setPage" | "bookmark.move" => {
            schema.remove("path");
            set(schema, "id", id_node(BOOKMARK_ID));
            if schema.contains_key("parent") {
                set(schema, "parent", json!({ "type": "string", "description": "The new parent's id (\"bookmark:…\"); omit for the top level." }));
            }
        }
        "bookmark.add" => {
            set(schema, "parent", json!({ "type": "string", "description": "The parent bookmark's id (\"bookmark:…\"); omit for the top level." }))
        }
        "form.setProps" => {
            schema.remove("field");
            schema.remove("fields");
            schema.remove("flags");
            for key in FLAGS {
                set(schema, key, json!({ "type": "boolean", "description": "A field flag, as form.listFields reads it in `flags`." }));
            }
            set(schema, "options", options_node());
            set(
                schema,
                "default",
                json!({ "oneOf": [{ "type": "string" }, { "type": "boolean" }], "description": "Clear form's value: a check box's whether it is on (as form.listFields reads its value), another field's text or option." }),
            );
            set(schema, "ids", ids_node("The fields to change, by id (\"field:…\"), 1 to 1000; name, frame and rotation change one field.", true));
        }
        "form.deleteField" => {
            schema.remove("field");
            set(schema, "ids", ids_node("The fields to delete, by the ids form.listFields gives.", true));
        }
        "form.listActions" | "form.setActions" => {
            schema.remove("field");
            set(schema, "id", id_node(FIELD_ID));
        }
        "form.setTabOrder" => {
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
        "content.set" => {
            schema.remove("page");
            schema.remove("index");
            set(schema, "id", id_node("The added item's id (\"content:…\"), as content.list gives it."));
        }
        "content.delete" => {
            schema.remove("page");
            schema.remove("index");
            set(schema, "ids", ids_node("The added items to delete, by the ids content.list gives (\"content:…\").", true));
        }
        "image.delete" => {
            schema.remove("page");
            schema.remove("image");
            set(schema, "ids", ids_node("The images to delete, by the ids page.listImages gives (\"image:…\").", true));
        }
        "comment.delete" => {
            schema.remove("comment");
            set(
                schema,
                "ids",
                ids_node(
                    "The threads (\"thread:…\"), or comments (\"comment:…\"; a thread's first deletes the thread), to delete, by the ids comment.list gives.",
                    true,
                ),
            );
            schema.remove("id");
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
    if command.starts_with("comment.") && command != "comment.delete" {
        if schema.contains_key("id") {
            set(schema, "id", id_node("The thread's id (\"thread:…\"), as comment.list gives it."));
        }
        if schema.contains_key("comment") {
            set(
                schema,
                "comment",
                json!({ "type": "string", "description": "One comment of the thread, by its id in comment.list's comments (\"comment:…\")." }),
            );
        }
    }
    if matches!(command, "comment.add" | "comment.edit" | "link.add" | "link.edit")
        && let Some(width) = schema.remove("width")
    {
        schema.insert("strokeWidth".into(), width);
    }
    if let Some(node) = schema.get_mut("anchor").and_then(Value::as_object_mut) {
        node.insert("x-khp-type".into(), json!("kdm.CommentAnchor"));
        node.insert("description".into(), json!("Where the thread is: page (the page's id, \"page:…\") and point {x, y} (points from the top-left of the displayed page), as comment.list reads it back."));
        if let Some(page) = node.get_mut("properties").and_then(|properties| properties.get_mut("page")) {
            *page = json!({ "type": "string", "description": "The page's id (\"page:…\")." });
        }
        // An anchor is its page and point, a point its x and y: another member is refused, not
        // ignored.
        node.insert("additionalProperties".into(), json!(false));
        if let Some(point) = node.get_mut("properties").and_then(|properties| properties.get_mut("point")).and_then(Value::as_object_mut) {
            point.insert("additionalProperties".into(), json!(false));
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
            // An export's pages are a string of numbers and ranges for every caller (`export`).
            "pages" if command != crate::export::EXPORT => {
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
        "file.properties",
        "The file's facts and metadata; a new PDF file is made with the pdf_create tool, not a command. Without set, answers facts (file size, PDF version, pages, page size, tagged, security, producer, creator and what the document holds), metadata (title, author, subject and keywords), how the document opens (initialView, in the words file.setInitialView takes) and the document's details; with set, changes the metadata it names as one undo step and answers the new properties.",
    ),
    (
        "file.compare",
        "Compare the text of the document with an older version of it, the PDF file path (in the workspace). Answers identical, how many passages were replaced, inserted and deleted, and each change: kind, and the old and the new text with its place, the old one's pageNumber (from 1, in the older file) and the new one's page (its id), with areas ({x, y, width, height}, points from the top-left of the displayed page). visual: true also answers the areas of pages that look different.",
    ),
    (
        "file.compareMark",
        "Add the differences from an older version of the document, the PDF file path (in the workspace), as comments: highlights over replaced (blue) and inserted (green) text, notes where text was deleted (red), authored Compare; answers the new threads' ids. Undoable.",
    ),
    (
        "comment.add",
        "Start a comment thread; answers its id. kind (default note) picks the markup. A note: anchor {page (the page's id), point {x, y}} and body, as comment.list reads it back. Every other kind: page (the page's id) and its geometry, in points from the top-left of the displayed page, y down. stamp: at [x, y] (its centre) and stamp (approved, completed, confidential, draft, final, forComment, forPublicRelease, informationOnly, notApproved, notForPublicRelease, preliminaryResults, void, accepted, initialHere, rejected, signHere, witness), dynamic for a By … at … line. highlight, underline, strikethrough, squiggly, replace: find (text on the page; every match) or quads; replace also body, the new text. rectangle, ellipse, textBox: frame. line, arrow: from, to, optional endings [start, end]. ink: strokes [[[x, y], …], …]. polygon, cloud, polyline: points [[x, y], …]. callout: frame (its text box), to, optional knee. caret: at, the insertion point. Style: color, fill, opacity, strokeWidth, fontSize, icon (a note's: comment, note, help, insert, key, newParagraph, paragraph). mentions: the people body mentions, [{person, name, start, length}], each where body says \"@\" + their name (UTF-16 units). warnings names the characters no font here can draw, which show as \"?\" on the page (their text is kept). Undoable.",
    ),
    (
        "form.setProps",
        "Change properties of the fields whose ids `ids` lists (1–1000) in one atomic, undoable edit; an invalid or locked field leaves every field unchanged. Only the given properties change. name (rename), frame (position and size) and rotation (0, 90, 180 or 270, clockwise) change one field. label, readOnly, required, multiline, maxLength (0 = no limit), options, fontSize (0 = auto), format, validate, calculate (each an object as described, or null to remove it), align, default, flags, checkStyle, locked, appearance. warnings names the characters no font here can draw, which show as \"?\" on the page (their text is kept).",
    ),
    (
        "text.edit",
        "Replace the text of one paragraph (its id from text.listParagraphs: rewrapped to the paragraph's width with its line spacing) or one line (its id from text.listLines) in place, keeping position, size and colour. A paragraph also takes formatting: fontFamily (helvetica, times, courier), bold and italic (as the paragraph has them when not given; fontFamily needs bold too when text.listParagraphs does not say it, and italic alone is refused where its font is not known to have it), fontSize, color ({\"rgb\": \"#RRGGBB\"}), align, underline, lineSpacing (× fontSize), charSpacing, scale, and width to rewrap it; text may then be left out. object.move moves it. Text no available font can show is refused. Undoable.",
    ),
    (
        "image.edit",
        "Turn, mirror, move or resize one of a page's images (its id from page.listImages), as page.listImages reads them: rotation (0, 90, 180 or 270 degrees, clockwise), flipH and flipV, on the page as it is displayed, and frame ({x, y, width, height} in top-left-origin points). Only the given ones change; one undo step.",
    ),
    ("image.delete", "Delete images of pages, named by the ids page.listImages gives, as one undo step."),
    (
        "fillSign.add",
        "Fill in a form that has no fields, on page (a page's id): type text (text, 10 pt), place a check, cross, dot or line, today's date (in the date format of fillSign.setDateFormat, or format), or a signature or initials drawn from text in a script font. at [x, y] is in points from the top-left of the page: text's top-left, a mark's centre, a signature's left edge centred vertically. Answers the new annotation's id; comment.list lists it. warnings names the characters no font here can draw, which show as \"?\" on the page (their text is kept). Undoable.",
    ),
    (
        "fillSign.setDateFormat",
        "Set how fillSign.add writes dates (a preference: nothing of the document changes), or read it when neither format nor language is given. format is a pattern of these codes: yyyy and yy (the year), MMMM, MMM, MM and M (the month), dd and d (the day), EEEE and EEE (the weekday), such as M/d/yyyy (the default), yyyy-MM-dd or EEEE, MMMM d, yyyy; \\ before a letter shows it as it is. language sets the language of month and weekday names: a code from languages, or auto (English). Returns the format, the language, today in them, unwritable (characters of today's date that Fill & Sign can't write into a PDF yet, Western European only; fillSign.add refuses such a date), the ready-made presets and the languages.",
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
        "Every link: its id (\"link:…\"; link.edit and link.delete take it), page (its id), frame ({x, y, width, height}, points from the top-left of the page), border (true when the link draws its border), color (in the colour space the file writes it in, as link.edit takes it) and where it goes (url, or toPage: the page's id).",
    ),
    (
        "link.add",
        "Add a link over frame on page that opens url or goes to toPage (a page's id); answers the new link's id (\"link:…\"). Appearance: border (true draws the rectangle), color, strokeWidth 1-3, highlight none/invert/outline/inset. Undoable.",
    ),
    (
        "link.edit",
        "Change a link's frame, destination (url, or toPage: a page's id) or appearance; the link is named by its id from link.list. Undoable.",
    ),
    ("link.delete", "Delete links, named by the ids link.list gives (every link: every id), as one undo step."),
    ("content.delete", "Delete added items, named by the ids content.list gives, as one undo step."),
    (
        "comment.delete",
        "Delete comment threads with their pop-ups and replies, or single replies, named by the ids comment.list gives (a redaction mark is a thread of kind redaction), as one undo step.",
    ),
    ("bookmark.delete", "Delete bookmarks and the bookmarks under them, named by the ids bookmark.list gives, as one undo step."),
    ("form.deleteField", "Delete form fields and all their widgets, named by the ids form.listFields gives, as one undo step."),
    (
        "link.addFromUrls",
        "Find web addresses (http://, https://, www.) in the text of every page and make them clickable links; answers the URLs and the new links' ids. Undoable.",
    ),
    (
        "bookmark.list",
        "The bookmarks in outline order, one page of the list at a time: each with its id (the other bookmark commands take it), title, target page (its id; left out when it goes to none) and expanded (shown open), and its children. next is the offset of the following page of the list, or null at the end. Bookmarks nested deeper than 33 levels are not listed.",
    ),
    (
        "bookmark.add",
        "Add a bookmark that goes to page (a page's id), under parent (a bookmark's id; the top level without it), at position among its siblings (from 1; last without it); answers the new bookmark's id. Undoable.",
    ),
    (
        "bookmark.rename",
        "Change the title of the bookmark with this id; answers its new id (a bookmark's id is made of its titles, so the ids of the bookmarks under it change too: bookmark.list gives them). Undoable.",
    ),
    ("bookmark.delete", "Delete the bookmark with this id and the bookmarks under it. Undoable."),
    (
        "bookmark.move",
        "Move the bookmark with this id (with its children) under parent (a bookmark's id; the top level without it) at position (from 1, counted after it is removed; last without it); answers its new id (the ids of the bookmarks under it change too: bookmark.list gives them). Undoable.",
    ),
    ("bookmark.setPage", "Point the bookmark with this id at page (a page's id). Undoable."),
    (
        "form.listFields",
        "Every interactive form field: its id (the commands that change a field take it), name (form.fill and form.reset take it), label (what a person knows it by), kind (the control: text, checkbox, radio, comboBox, listBox, button, signature, date, image), valueKind (what form.fill takes: text, number, date, boolean, choice, choices, image; none for a button or signature), value (in its value kind; left out when empty), required, options ({value, label} each), page (its id), frame ({x, y, width, height}, top-left-origin points) and rotation of its first widget, readOnly, the flags of its kind as booleans (a text field's multiline, scroll, richText, password, fileSelect, spellCheck, comb; a choice field's sort, editable, multiSelect, spellCheck, commitImmediately; a radio group's radiosInUnison), fontSize (0: auto), align (left, center or right), and widgets: every widget's page, frame, rotation, tab (its place in the tab order), appearance and, for check boxes and radio buttons, its export value and whether it is on.",
    ),
    (
        "form.fill",
        "Fill in fields, one undo step. values maps field names (form.listFields' name, matched exactly) to a value of the field's valueKind: text a string, number a JSON number, date an ISO 8601 date (\"2026-12-18\", shown in the field's format), boolean true/false, choice one option's value, choices a list of option values, image an attachment reference {asset: \"kition-asset:<sha256>\", mime, name?, size?} whose bytes the document holds. Answers the receipt: entered (the fields written), unmatched (keys that name no field), omitted (fields given no value), requiredEmpty (required fields still empty) and rejected ([{name, reason}], reason wrongKind, notAnOption, locked, noValue, tooLong or missingAsset); a refused value leaves the others to be written. warnings names the characters no font here can draw, which show as \"?\" on the page (their text is kept).",
    ),
    ("form.reset", "Reset fields to their default values: every field, or those whose names `fields` lists. Undoable."),
    (
        "form.addField",
        "Add a form field on page (a page's id) at frame {x, y, width, height} (points from the top-left of the displayed page); answers the new field's id. kind: text, checkbox, radio, comboBox, listBox, button, signature; a date is a text field with a date format (form.setProps' `format`). name defaults to the next free name (Text1, Check Box1, …). A radio button takes the name of its group, group (Group1 and so on when left out): it joins the group of that name or begins it, with the export value export; leave name out. warnings names the characters no font here can draw, which show as \"?\" on the page (their text is kept). Undoable.",
    ),
    ("form.deleteField", "Delete the form field with this id and all its widgets. Undoable."),
    (
        "comment.list",
        "Every comment thread (an annotation other than links, form widgets, pop-ups and replies) in document order: its id (\"thread:…\"; the comment commands take it as `id`), anchor {page (the page's id), point, label, and quote: the text a highlight, underline, strikeout or squiggly line marks, read from the page, at most 200 characters}, resolved, comments (the thread's first comment, then its replies, each with id, author, name, body, created, ISO 8601 UTC, and mentions, the people the body mentions [{person, name, start, length}] in UTF-16 units of the body; author, created and mentions left out when the comment has none), kind (the word comment.add takes; redaction for a redaction mark), frame ({x, y, width, height}), areas (one rectangle per marked line), color and fill (colour objects in the colour space the file writes them in), reviewState, marked and locked. page (a page's id) lists one page's threads only.",
    ),
    (
        "content.list",
        "Text and pictures added with page.addText (or Edit a PDF ▸ Add content): each with its id (content.set and content.delete take it), kind (text or image), frame ({x, y, width, height}, points from the top-left of the displayed page), the text's fontFamily, fontSize, bold and italic, and an image's rotation, flipH and flipV. An item without a frame is on a page whose content can't all be read, so where it is can't be told: content.set refuses it, content.delete takes it.",
    ),
    (
        "content.set",
        "Move or resize (frame), retype (text) or restyle (fontFamily, fontSize, bold, italic, color, align) the added item with this id (from content.list). Text keeps the direction it has on the displayed page, also when the page was turned after it was added. Images take frame, rotation (0, 90, 180 or 270 degrees, clockwise), flipH / flipV and crop, from 0 to 0.45 a side. Undoable.",
    ),
    ("content.delete", "Delete the added item with this id (from content.list). Undoable."),
    (
        "page.addText",
        "Add text as page content (not a comment) on page (a page's id): at [x, y] (top-left, points from the top-left of the displayed page) with width (wrap width, default 200), or frame. Newlines start new lines; long lines wrap. Style: fontFamily helvetica/times/courier, a document font's family or a font installed on this computer, fontSize, bold, italic, color, align left/center/right. Chinese, Japanese and Arabic text is written with helvetica, times and courier too (text with Arabic in it takes no Chinese or Japanese: add that on its own); for another script they lack, name a font that has it. Answers the new item's id, which content.set takes. Undoable.",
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
        "The paragraphs on a page (lines grouped by font, size, alignment and spacing): each with its id (text.edit takes it), text, its lines' ids, area ({x, y, width, height}, top-left-origin points), baseFont (the font name inside the PDF, which text.edit does not take as fontFamily), fontSize, and whether the font is italic and bold (bold is left out when nothing in the file says it). Ids are places in the page's list: read them again after the page changes.",
    ),
    (
        "text.listLines",
        "The lines of existing text on a page: each with its id (text.edit takes it), text, area ({x, y, width, height}, top-left-origin points), baseFont and fontSize. Ids are places in the page's list: read them again after the page changes.",
    ),
];

/// Writes whose tool answers nothing of its own: an agent reads what they changed (`changed`).
const WRITES_ANSWERING_CHANGED: &[&str] = &[
    "file.setWatermark",
    "file.setHeaderFooter",
    "file.setBackground",
    "file.removeMarks",
    "comment.edit",
    "comment.lock",
    "comment.move",
    "comment.mark",
    "comment.setReviewState",
    "link.edit",
    "bookmark.setPage",
    "page.move",
    "page.delete",
    "file.flatten",
    "form.reset",
    "form.setProps",
    "form.setTabOrder",
    "content.set",
    "image.edit",
    "text.edit",
    "object.move",
];

/// What a writing command answers an agent ([`answer`]): the id or ids of what it makes, and for
/// a deletion of several the steps it ran. Other writes answer what their tool says of them.
fn output_of(command: &str) -> Option<Value> {
    let id = json!({ "type": "string", "description": "The id of what the command made." });
    let ids = json!({ "type": "array", "items": { "type": "string" }, "description": "The ids of what the command made." });
    match command {
        "page.duplicate" | "link.addFromUrls" | "form.detectFields" | "bookmark.addFromStructure" => {
            Some(json!({ "type": "object", "additionalProperties": true, "properties": { "ids": ids } }))
        }
        "comment.add" | "file.compareMark" => Some(json!({ "type": "object", "additionalProperties": true, "properties": { "id": id, "ids": ids } })),
        _ if makes(command) || command == "page.addText" => {
            Some(json!({ "type": "object", "additionalProperties": true, "properties": { "id": id } }))
        }
        _ if WRITES_ANSWERING_CHANGED.contains(&command) => Some(json!({
            "type": "object",
            "additionalProperties": true,
            "properties": { "changed": { "type": "array", "items": { "type": "string" }, "description": "The ids of what the command changed, as the call named them (`pdf` for the whole document), when it answers nothing else." } },
        })),
        _ if DELETES.contains(&command) => Some(json!({
            "type": "object",
            "additionalProperties": true,
            "properties": { "steps": { "type": "array", "items": { "type": "object", "additionalProperties": true }, "description": "What each deletion answered, in the order of ids." } },
        })),
        _ => None,
    }
}

/// The catalogue as an agent is offered it: each command's parameters in the form an agent writes
/// them, and each kept command found by the ids of the editor's commands it replaces (`keywords`),
/// so a search for an editor's command finds the one to use. The editor's own commands stay in the
/// catalogue for Kition's tools, which keep them from agents ([`EDITOR_ONLY`]).
pub(crate) fn offer(commands: &mut [KitCommand]) {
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
        if command.id == "link.edit" {
            command.targets = Some("id");
            command.object_types = &[("id", &["Link"])];
        }
        if command.id == "link.delete" {
            command.targets = Some("ids");
            command.object_types = &[("ids", &["Link"])];
        }
        if let Some(output) = output_of(&command.id) {
            command.output_schema = Some(output);
        }
        for (old, instead) in EDITOR_ONLY.iter() {
            if kept_command(instead) == Some(command.id.as_str()) && !command.keywords.iter().any(|keyword| keyword == old) {
                command.keywords.push(old.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_withheld_command_names_what_an_agent_uses() {
        assert_eq!(EDITOR_ONLY.len(), 18, "kit.json declares the editor's own commands");
        for (id, instead) in EDITOR_ONLY.iter() {
            assert!(!instead.is_empty(), "{id}");
            let refused = refuse_withheld(id).err().unwrap_or_default();
            assert!(refused.contains(instead.as_str()), "{refused}");
        }
        assert!(refuse_withheld("comment.list").is_ok());
    }

    #[test]
    fn a_withheld_parameter_names_what_an_agent_gives() {
        assert!(!EDITOR_ONLY_PARAMS.is_empty(), "kit.json declares the editor's own parameters");
        assert!(EDITOR_ONLY.iter().all(|(id, _)| !id.contains('#')), "a parameter is no command");
        for (command, param, instead) in EDITOR_ONLY_PARAMS.iter() {
            let given = Value::Object(Map::from_iter([(param.clone(), json!(1))]));
            let refused = refuse_withheld_params(command, &given).err().unwrap_or_default();
            assert!(refused.contains(instead.as_str()) && refused.contains(param.as_str()), "{refused}");
        }
        assert!(refuse_withheld_params("link.edit", &json!({ "id": "link:a1", "url": "https://example.com" })).is_ok());
        let objects = Projection::default();
        let batch = json!({ "steps": [{ "command": "link.edit", "params": { "page": "page:p1", "index": 1, "url": "https://example.com" } }] });
        let refused = params("edit.batch", batch, &objects).err().unwrap_or_default();
        assert!(refused.contains("`page` of link.edit") || refused.contains("`index` of link.edit"), "{refused}");
    }

    /// The kit's own check is an allow-list (agent-interface standard, section 4): every engine
    /// command is in exactly one of the agent's set ([`OFFERED`]), the shared list ([`SHARED`]) or
    /// `agent.editorOnly`; every listed command is the engine's; a closed one is not allowed, and a
    /// command in no list is refused.
    #[test]
    fn every_engine_command_is_in_exactly_one_list() {
        use kition_kit::KitDocument;
        let closed: BTreeSet<&str> = EDITOR_ONLY.iter().map(|(key, _)| key.as_str()).collect();
        let doc = crate::PdfDocument::create("Untitled.pdf", 612, 792).unwrap_or_else(|error| panic!("{error}"));
        let engine: BTreeSet<String> = doc.commands().into_iter().map(|command| command.id).collect();
        let mut wrong = Vec::new();
        for id in &engine {
            let id = id.as_str();
            let lists = [OFFERED.contains(&id), SHARED.contains(&id), closed.contains(id)];
            if lists.iter().filter(|listed| **listed).count() != 1 {
                wrong.push(format!("{id}: {lists:?} (offered, shared, editorOnly)"));
            }
        }
        for id in OFFERED.iter().chain(SHARED).chain(closed.iter()) {
            if !engine.contains(*id) {
                wrong.push(format!("{id}: listed, but no engine command"));
            }
        }
        wrong.extend(closed.iter().filter(|id| allowed(id)).map(|id| format!("{id}: closed and allowed")));
        assert!(wrong.is_empty(), "{} commands:\n{}", wrong.len(), wrong.join("\n"));
        assert!(refuse_unoffered("page.notInTheEngine").is_err_and(|error| error.contains("not offered to agents")));
        assert!(refuse_unoffered("edit.find").is_err_and(|error| error.contains("text.find")));
        assert!(refuse_unoffered("comment.list").is_ok());
    }

    #[test]
    fn date_patterns_are_unicodes_letters() {
        assert_eq!(kit_date_pattern("M/d/yyyy").as_deref(), Ok("m/d/yyyy"));
        assert_eq!(kit_date_pattern("EEEE, MMMM d, yyyy").as_deref(), Ok("dddd, mmmm d, yyyy"));
        assert_eq!(kit_date_pattern("dd.MM.yy \\M").as_deref(), Ok("dd.mm.yy \\M"), "a letter after \\ stays");
        assert!(kit_date_pattern("d/m/yyyy").is_err(), "m is a minute");
        for pattern in ["M/d/yyyy", "EEEE, MMMM d, yyyy", "dd.MM.yy", "EEE d MMM"] {
            assert_eq!(unicode_date_pattern(&kit_date_pattern(pattern).unwrap_or_default()), pattern);
        }
    }

    #[test]
    fn a_pattern_in_other_letters_is_answered_with_the_right_one() {
        for (given, right) in [
            ("yyyy-mm-dd", "yyyy-MM-dd"),
            ("m/d/yyyy", "M/d/yyyy"),
            ("dddd, mmmm d, yyyy", "EEEE, MMMM d, yyyy"),
            ("DD.MM.YYYY", "dd.MM.yyyy"),
            ("d \\de mmmm", "d \\de MMMM"),
            ("yyyy年mm月dd日", "yyyy年MM月dd日"),
            ("Paid M/d/yyyy", "P\\ai\\d M/d/yyyy"),
        ] {
            let refused = kit_date_pattern(given).err().unwrap_or_default();
            assert!(refused.ends_with(&format!("write {right:?}")), "{given}: {refused}");
            assert!(kit_date_pattern(right).is_ok(), "{right}");
        }
        // A word's capital is no code, and was never taken for one.
        assert_eq!(kit_date_pattern("Due M/d/yyyy").as_deref(), Ok("\\Due m/d/yyyy"));
        // Nothing to write instead: a time, a year of three digits, a month beside a minute, no date at all.
        for given in ["yyyy-MM-dd HH:mm", "yyy", "MMMMM", "MM/dd mm", "on \\d", ""] {
            let refused = kit_date_pattern(given).err().unwrap_or_default();
            assert!(refused.contains(DATE_CODES) && !refused.contains("write "), "{given}: {refused}");
        }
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
