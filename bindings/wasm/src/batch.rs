//! What the steps of an agent's `edit.batch` name.
//!
//! An agent names pages, links, bookmarks and items of page content as it read them before the
//! batch; the tools take page numbers and places, which the steps before may have moved: after the
//! first of two pages is deleted, the second is where the third was. So each step's ids are turned
//! into numbers when its turn comes ([`Steps::params`]), and always mean what they meant when the
//! batch began. A step whose thing can no longer be told apart is refused, and the batch with it.

use std::collections::HashMap;

use kition_pdf_automation::{Automation, Content};
use kition_pdf_engine::projection::{self, BookmarkView, LinkView, PageView, Projection};
use serde_json::{Value, json};

use crate::agent::{self, CONTENT, IMAGE, LINE, PARAGRAPH};

/// Commands that change things where they are, or add beside them: every page number, link place
/// and bookmark path holds after them.
const MOVE_NOTHING: &[&str] = &[
    "comment.add",
    "comment.edit",
    "comment.move",
    "comment.reply",
    "comment.resolve",
    "comment.setReviewState",
    "content.set",
    "fillSign.add",
    "form.fill",
    "form.reset",
    "form.setProps",
    "image.edit",
    "link.add",
    "link.edit",
    "object.move",
    "page.addText",
    "page.rotate",
    "redaction.mark",
    "text.edit",
];

/// The items of one kind on a page: each one's number, and what tells it from the others.
type Items = Vec<(u64, Value)>;

pub(crate) struct Steps {
    /// Each step's command and the parameters the agent gave.
    asked: Vec<(String, Value)>,
    /// The document's objects when the batch began, and now.
    start: Projection,
    now: Projection,
    /// The items of page content the steps name, by kind and page id, as they were at the start.
    items: HashMap<(String, String), Items>,
    /// A step before wrote the whole file anew: ids taken from object numbers mean nothing now.
    rewritten: bool,
}

impl Steps {
    /// The steps of `params`, an agent's `edit.batch`, on the document `doc` whose objects are
    /// `start`. Nothing has run yet.
    pub(crate) fn read(auto: &mut Automation, doc: u64, params: &Value, start: Projection) -> Self {
        let asked: Vec<(String, Value)> = params
            .get("steps")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|step| (step["command"].as_str().unwrap_or_default().to_owned(), step.get("params").cloned().unwrap_or(Value::Null)))
            .collect();
        let mut items = HashMap::new();
        if asked.len() > 1 {
            for (kind, page, _) in asked.iter().flat_map(|(_, params)| ids(params)).filter_map(|id| item(&id)) {
                if let std::collections::hash_map::Entry::Vacant(entry) = items.entry((kind.clone(), page.clone()))
                    && let Some(at) = start.pages.iter().position(|view| view.id == page)
                {
                    entry.insert(list(auto, doc, &kind, at));
                }
            }
        }
        Self { asked, now: start.clone(), start, items, rewritten: false }
    }

    /// The parameters the tool takes for the step at `index`, now that the steps before have run.
    pub(crate) fn params(&mut self, auto: &mut Automation, doc: u64, index: usize) -> Result<Value, String> {
        let (command, mut params) = self.asked.get(index).cloned().ok_or("the batch has no such step")?;
        if let Some((before, _)) = index.checked_sub(1).and_then(|before| self.asked.get(before)) {
            self.rewritten |= crate::REWRITES_IN_FULL.contains(&before.as_str());
            if !MOVE_NOTHING.contains(&before.as_str()) {
                self.now = auto.session().docs().iter().find(|d| d.id.0 == doc).and_then(|d| d.projection()).unwrap_or_default();
            }
            for id in ids(&params) {
                self.same(&id)?;
            }
            let mut moved: HashMap<String, String> = HashMap::new();
            for id in ids(&params) {
                if let Some((kind, page, n)) = item(&id) {
                    moved.insert(id.clone(), self.place(auto, doc, &kind, &page, n).ok_or_else(|| lost(&id))?);
                }
            }
            rename(&mut params, &moved);
        }
        agent::params(&command, params, &self.now)
    }

    /// Refuses `id` when it is no longer sure to name what it named at the start. An id that names
    /// nothing now is the command's own refusal.
    fn same(&self, id: &str) -> Result<(), String> {
        let sure = if let Some(bare) = id.strip_prefix(projection::PAGE_PREFIX) {
            let find = |objects: &Projection| objects.pages.iter().find(|page| page.id == bare).map(|page: &PageView| (page.stored, page.obj));
            match (find(&self.start), find(&self.now)) {
                (Some((_, before)), Some((stored, now))) => stored || (!self.rewritten && before == now),
                _ => true,
            }
        } else if let Some(bare) = id.strip_prefix(projection::LINK_PREFIX) {
            let find = |objects: &Projection| -> Option<LinkView> {
                objects.pages.iter().flat_map(|page| &page.links).find(|link| link.id == bare).cloned()
            };
            match (find(&self.start), find(&self.now)) {
                (Some(before), Some(now)) => {
                    // A link the page holds in its own list has no number: its place and looks tell it.
                    now.stored || (!self.rewritten && before.obj == now.obj && (now.obj.is_some() || before.fields == now.fields))
                }
                _ => true,
            }
        } else if let Some(bare) = id.strip_prefix(projection::BOOKMARK_PREFIX) {
            let find = |objects: &Projection| {
                objects.all_bookmarks().into_iter().find(|item| item.id == bare).map(|item: &BookmarkView| (item.ambiguous, item.obj))
            };
            match (find(&self.start), find(&self.now)) {
                (Some((before_ambiguous, before)), Some((ambiguous, now))) => !(before_ambiguous || ambiguous) || (!self.rewritten && before == now),
                _ => true,
            }
        } else {
            true
        };
        if sure { Ok(()) } else { Err(lost(id)) }
    }

    /// The id now of the item of page content that was number `n` at the start.
    fn place(&self, auto: &mut Automation, doc: u64, kind: &str, page: &str, n: u64) -> Option<String> {
        let before = self.items.get(&(kind.to_owned(), page.to_owned()))?;
        // A page or a number that is not there is the command's own refusal.
        let as_named = || Some(format!("{kind}:{page}/{n}"));
        let Some(at) = self.now.pages.iter().position(|view| view.id == page) else { return as_named() };
        if !before.iter().any(|(number, _)| *number == n) {
            return as_named();
        }
        number_now(before, &list(auto, doc, kind, at), n).map(|n| format!("{kind}:{page}/{n}"))
    }
}

fn lost(id: &str) -> String {
    format!("{id:?} can't be told apart any more after the steps before it: put the steps on it in a batch of their own, with the ids read again")
}

/// The number now of the item that was number `n` in `before`: the one that reads the same, else
/// the changed one in the same order. `None` when items went and it may be one of them.
fn number_now(before: &Items, now: &Items, n: u64) -> Option<u64> {
    let mut taken = vec![false; now.len()];
    let mut changed = Vec::new();
    for (number, looks) in before {
        match now.iter().zip(&taken).position(|((_, other), taken)| !taken && other == looks) {
            Some(at) => {
                if let Some(taken) = taken.get_mut(at) {
                    *taken = true;
                }
                if *number == n {
                    return now.get(at).map(|(number, _)| *number);
                }
            }
            None => changed.push(*number),
        }
    }
    let left: Vec<u64> = now.iter().zip(&taken).filter(|(_, taken)| !**taken).map(|((number, _), _)| *number).collect();
    if left.len() < changed.len() {
        return None;
    }
    changed.iter().position(|number| *number == n).and_then(|at| left.get(at).copied())
}

/// The items of `kind` on the page at `at` (from 0).
fn list(auto: &mut Automation, doc: u64, kind: &str, at: usize) -> Items {
    let (command, key, number, held) = match kind {
        LINE => ("text.listLines", "lines", "line", None),
        PARAGRAPH => ("object.list", "objects", "index", Some("text")),
        IMAGE => ("object.list", "objects", "index", Some("image")),
        _ => ("object.list", "objects", "index", Some("added")),
    };
    let Ok(answer) = auto.call(command, &json!({ "doc": doc, "page": at + 1 })) else { return Items::new() };
    let listed = answer.into_iter().find_map(|content| if let Content::Json(value) = content { Some(value) } else { None }).unwrap_or_default();
    listed[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| held.is_none_or(|kind| item["kind"] == kind))
        .filter_map(|item| {
            let mut looks = item.as_object()?.clone();
            let n = looks.remove(number)?.as_u64()?;
            Some((n, Value::Object(looks)))
        })
        .collect()
}

/// An item of page content's kind, page id and number, from its id.
fn item(id: &str) -> Option<(String, String, u64)> {
    let (kind, rest) = id.split_once(':').filter(|(kind, _)| [PARAGRAPH, LINE, IMAGE, CONTENT].contains(kind))?;
    let (page, n) = rest.rsplit_once('/')?;
    Some((kind.to_owned(), page.to_owned(), n.parse().ok()?))
}

/// Every id a step's parameters name: whole strings that start as an id does, wherever they stand.
fn ids(params: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut open = vec![(None, params)];
    while let Some((key, value)) = open.pop() {
        match value {
            Value::String(id) if names_things(key) => out.push(id.clone()),
            Value::Array(list) => open.extend(list.iter().map(|value| (key, value))),
            Value::Object(map) => open.extend(map.iter().map(|(key, value)| (Some(key.as_str()), value))),
            _ => {}
        }
    }
    out
}

/// The parameters whose strings are ids ([`agent::params`]); every other string is a person's text.
fn names_things(key: Option<&str>) -> bool {
    matches!(key, Some("id" | "ids" | "page" | "pages" | "toPage" | "from" | "to" | "parent"))
}

/// Puts `moved`'s ids in place of the ones the parameters name.
fn rename(params: &mut Value, moved: &HashMap<String, String>) {
    let Some(map) = params.as_object_mut() else { return };
    for key in ["id", "ids"] {
        let Some(value) = map.get_mut(key) else { continue };
        let named = match value {
            Value::Array(list) => list.iter_mut().collect::<Vec<_>>(),
            one => vec![one],
        };
        for value in named {
            if let Some(now) = value.as_str().and_then(|id| moved.get(id)) {
                *value = json!(now);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(list: &[(u64, &str)]) -> Items {
        list.iter().map(|(n, looks)| (*n, json!(looks))).collect()
    }

    #[test]
    fn an_item_keeps_its_number_through_the_changes_around_it() {
        let before = items(&[(1, "a"), (2, "b"), (3, "c")]);
        assert_eq!(number_now(&before, &items(&[(1, "b"), (2, "c")]), 2), Some(1), "the first went");
        assert_eq!(number_now(&before, &items(&[(1, "b"), (2, "c")]), 1), None, "it went itself");
        assert_eq!(number_now(&before, &items(&[(1, "A"), (2, "b"), (3, "c")]), 1), Some(1), "it was changed");
        assert_eq!(number_now(&before, &items(&[(1, "b"), (2, "A"), (3, "c")]), 1), Some(2), "it was moved below the second");
        assert_eq!(number_now(&before, &items(&[(1, "A"), (2, "and more"), (3, "b"), (4, "c")]), 3), Some(4), "the first became two");
        assert_eq!(number_now(&items(&[(1, "a"), (2, "a")]), &items(&[(1, "a"), (2, "a")]), 2), Some(2), "two alike");
    }
}
