//! What the steps of an agent's `edit.batch` name.
//!
//! An agent names pages, links, bookmarks and items of page content as it read them before the
//! batch; the tools take page numbers and places, which the steps before may have moved: after the
//! first of two pages is deleted, the second is where the third was. So each step's ids are turned
//! into numbers when its turn comes ([`Steps::params`]), and always mean what they meant when the
//! batch began. A step whose thing can no longer be told apart is refused, and the batch with it.

use std::collections::{BTreeMap, HashMap};

use kition_pdf_automation::{Automation, Content};
use kition_pdf_cos::ObjRef;
use kition_pdf_engine::projection::{self, BookmarkView, LinkView, PageView, Projection};
use serde_json::{Value, json};

use crate::agent::{self, CONTENT, IMAGE, LINE, PARAGRAPH};

/// Commands that change things where they are, or add beside them, and leave what the pages draw:
/// every page number, link place, bookmark path and item number holds after them.
const MOVE_NOTHING: &[&str] = &[
    "comment.add",
    "comment.edit",
    "comment.move",
    "comment.reply",
    "comment.resolve",
    "comment.setReviewState",
    "fillSign.add",
    "form.fill",
    "form.reset",
    "form.setProps",
    "link.add",
    "link.edit",
    "redaction.mark",
];

/// Commands that change what the one page they name draws: every page number, link place and
/// bookmark path holds after them, an item's number may not.
const DRAW: &[&str] = &["content.delete", "content.set", "image.delete", "image.edit", "object.move", "page.addText", "text.edit"];

/// The items of one kind on a page in the order the page draws them: each one's number, and what a
/// list says of it.
type Items = Vec<(u64, Value)>;

/// The items of one kind on a page, followed through the steps.
struct Tracked {
    /// The number each has now, by its number at the start: `None` when it went, or can't be told
    /// from another any more.
    numbers: HashMap<u64, Option<u64>>,
    now: Items,
    /// The last step that names one of them.
    last: usize,
}

/// What a step does to the items of one kind on a page.
#[derive(Debug, PartialEq)]
enum Change {
    /// The item of this number went.
    Gone(u64),
    /// Items were written anew where they stand in the order of drawing.
    InPlace(Rewritten),
    /// One was drawn after all of them.
    Added,
    /// Anything else.
    Other,
}

/// The items that may look otherwise after a step.
#[derive(Debug, PartialEq)]
enum Rewritten {
    These(Vec<u64>),
    /// One, whichever.
    One,
    Any,
}

pub(crate) struct Steps {
    /// Each step's command and the parameters the agent gave.
    asked: Vec<(String, Value)>,
    /// The document's objects when the batch began, and now.
    start: Projection,
    now: Projection,
    /// The items of page content the steps name, by kind and page id.
    items: HashMap<(String, String), Tracked>,
    /// The step that ran last: its command and the parameters its tool took.
    ran: Option<(String, Value)>,
    /// The bookmarks the steps before added, renamed or moved: their objects, by the step.
    placed: BTreeMap<usize, Vec<ObjRef>>,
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
        let mut items: HashMap<(String, String), Tracked> = HashMap::new();
        if asked.len() > 1 {
            for (step, (_, params)) in asked.iter().enumerate() {
                for (kind, page, _) in ids(params).iter().filter_map(|id| item(id)) {
                    if let Some(at) = start.pages.iter().position(|view| view.id == page) {
                        let tracked = items.entry((kind, page)).or_insert_with_key(|(kind, _)| {
                            let now = list(auto, doc, kind, at);
                            Tracked { numbers: now.iter().map(|(n, _)| (*n, Some(*n))).collect(), now, last: step }
                        });
                        tracked.last = step;
                    }
                }
            }
        }
        Self { asked, now: start.clone(), start, items, ran: None, placed: BTreeMap::new(), rewritten: false }
    }

    /// The parameters the tool takes for the step at `index`, now that the steps before have run.
    pub(crate) fn params(&mut self, auto: &mut Automation, doc: u64, index: usize) -> Result<Value, String> {
        let (command, mut params) = self.asked.get(index).cloned().ok_or("the batch has no such step")?;
        if let Some((before, _)) = index.checked_sub(1).and_then(|before| self.asked.get(before)) {
            self.rewritten |= crate::REWRITES_IN_FULL.contains(&before.as_str());
            self.follow(auto, doc, index);
            for id in ids(&params) {
                self.same(&id)?;
            }
            let mut moved: HashMap<String, String> = HashMap::new();
            for id in ids(&params) {
                if let Some((kind, page, n)) = item(&id) {
                    moved.insert(id.clone(), self.place(&kind, &page, n).ok_or_else(|| lost(&id))?);
                }
            }
            rename(&mut params, &moved);
        }
        let params = agent::params(&command, params, &self.now)?;
        self.ran = Some((command, params.clone()));
        Ok(params)
    }

    /// The ids of the bookmarks the steps added, renamed or moved, by the step, in `after`, the
    /// document since the last one, under the name the step answers them by: a step's own ids are
    /// others' when a later step brought in a bookmark of their title.
    pub(crate) fn placed(mut self, after: &Projection) -> Vec<(usize, &'static str, Value)> {
        if let Some((command, params)) = self.ran.take() {
            self.place_bookmarks(self.asked.len().saturating_sub(1), &command, &params, after);
        }
        let ids: HashMap<ObjRef, String> = after.all_bookmarks().into_iter().map(|item| (item.obj, projection::bookmark_tool_id(&item.id))).collect();
        let several = |step: usize| self.asked.get(step).is_some_and(|(command, _)| command == agent::BOOKMARKS_OF_STRUCTURE);
        self.placed
            .iter()
            .filter_map(|(step, objs)| {
                let mut named = objs.iter().filter_map(|obj| ids.get(obj));
                Some(if several(*step) { (*step, "ids", json!(named.collect::<Vec<_>>())) } else { (*step, "id", json!(named.next()?)) })
            })
            .collect()
    }

    /// Notes the bookmarks the step at `step` added, renamed or moved, `after` it.
    fn place_bookmarks(&mut self, step: usize, command: &str, params: &Value, after: &Projection) {
        if crate::REWRITES_IN_FULL.contains(&command) || command == "pdfa.convert" {
            // The file's objects may have new numbers. Its bookmarks stand where they stood.
            let places =
                |of: &Projection| -> Vec<(ObjRef, Vec<usize>)> { of.all_bookmarks().into_iter().map(|item| (item.obj, item.path.clone())).collect() };
            let before: HashMap<ObjRef, Vec<usize>> = places(&self.now).into_iter().collect();
            let now: HashMap<Vec<usize>, ObjRef> = places(after).into_iter().map(|(obj, path)| (path, obj)).collect();
            for objs in self.placed.values_mut() {
                *objs = objs.iter().filter_map(|obj| now.get(before.get(obj)?).copied()).collect();
            }
        }
        let placed: Vec<ObjRef> = agent::bookmarks_placed(command, params, after).into_iter().map(|bookmark| bookmark.obj).collect();
        if !placed.is_empty() {
            self.placed.insert(step, placed);
        }
    }

    /// Follows the objects, and the items the step at `index` and later ones name, through the step
    /// that has just run.
    fn follow(&mut self, auto: &mut Automation, doc: u64, index: usize) {
        let Some((command, params)) = self.ran.take() else { return };
        if MOVE_NOTHING.contains(&command.as_str()) {
            return;
        }
        let draws = DRAW.contains(&command.as_str());
        if !draws {
            let now = auto.session().docs().iter().find(|d| d.id.0 == doc).and_then(|d| d.projection()).unwrap_or_default();
            self.place_bookmarks(index - 1, &command, &params, &now);
            self.now = now;
        }
        for ((kind, page), tracked) in self.items.iter_mut().filter(|(_, tracked)| tracked.last >= index) {
            let Some(at) = self.now.pages.iter().position(|view| view.id == *page) else { continue };
            if !draws || params["page"].as_u64() == Some(at as u64 + 1) {
                tracked.follow(list(auto, doc, kind, at), &change(&command, &params, kind));
            }
        }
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
    fn place(&self, kind: &str, page: &str, n: u64) -> Option<String> {
        // A page or a number that is not there is the command's own refusal.
        let number = self.items.get(&(kind.to_owned(), page.to_owned())).and_then(|tracked| tracked.numbers.get(&n)).copied().unwrap_or(Some(n));
        number.map(|n| format!("{kind}:{page}/{n}"))
    }
}

impl Tracked {
    /// The items are `after` now, once a step did `change`.
    fn follow(&mut self, after: Items, change: &Change) {
        let moved = numbers_after(&self.now, &after, change);
        for number in self.numbers.values_mut() {
            *number = number.and_then(|n| moved.get(&n).copied());
        }
        self.now = after;
    }
}

/// What the step `command`, run with `params`, did to the items of `kind` on its page. Images and
/// added items keep their places in the order of drawing whatever else is written anew.
fn change(command: &str, params: &Value, kind: &str) -> Change {
    let number = |key: &str| params[key].as_u64();
    match command {
        "image.delete" if kind == IMAGE => number("image").map_or(Change::Other, Change::Gone),
        "content.delete" if kind == CONTENT => number("index").map_or(Change::Other, Change::Gone),
        "page.rotate" | "page.setBox" | "image.edit" | "image.delete" => Change::InPlace(Rewritten::Any),
        "page.addText" => Change::Added,
        "content.set" | "object.move" | "text.edit" if matches!(kind, IMAGE | CONTENT) => Change::InPlace(Rewritten::Any),
        "object.move" if kind == PARAGRAPH => {
            let moved = params["objects"].as_array().into_iter().flatten().filter(|item| item["kind"] == "text");
            Change::InPlace(Rewritten::These(moved.filter_map(|item| item["index"].as_u64()).collect()))
        }
        "object.move" => Change::InPlace(Rewritten::Any),
        "text.edit" => Change::InPlace(number(kind).map_or(Rewritten::One, |n| Rewritten::These(vec![n]))),
        _ => Change::Other,
    }
}

fn lost(id: &str) -> String {
    format!("{id:?} can't be told apart any more after the steps before it: put the steps on it in a batch of their own, with the ids read again")
}

/// The numbers in `after` of the items of `before`, by their numbers there, once a step did
/// `change`: by their places where the step keeps them, else each by what the list says of it, when
/// there are as many that read so as before. An item left out went, or may be one of several.
fn numbers_after(before: &Items, after: &Items, change: &Change) -> HashMap<u64, u64> {
    let in_order = |gone: Option<u64>| -> HashMap<u64, u64> {
        before.iter().filter(|(n, _)| Some(*n) != gone).zip(after).map(|((was, _), (now, _))| (*was, *now)).collect()
    };
    match change {
        Change::Gone(n) if after.len() + 1 == before.len() => return in_order(Some(*n)),
        Change::Added if after.len() >= before.len() && before.iter().zip(after).all(|((_, was), (_, now))| was == now) => return in_order(None),
        Change::InPlace(rewritten) if after.len() == before.len() => {
            let mut otherwise = before.iter().zip(after).filter(|((_, was), (_, now))| was != now).map(|((n, _), _)| n);
            let kept = match rewritten {
                Rewritten::These(these) => otherwise.all(|n| these.contains(n)),
                Rewritten::One => otherwise.count() <= 1,
                Rewritten::Any => true,
            };
            if kept {
                return in_order(None);
            }
        }
        _ => {}
    }
    let rewritten: &[u64] = if let Change::InPlace(Rewritten::These(these)) = change { these } else { &[] };
    let mut alike: HashMap<String, (Vec<u64>, Vec<u64>)> = HashMap::new();
    for (n, looks) in before.iter().filter(|(n, _)| !rewritten.contains(n)) {
        alike.entry(looks.to_string()).or_default().0.push(*n);
    }
    for (n, looks) in after {
        alike.entry(looks.to_string()).or_default().1.push(*n);
    }
    let mut numbers: HashMap<u64, u64> =
        alike.into_values().filter(|(was, now)| was.len() == now.len()).flat_map(|(was, now)| was.into_iter().zip(now)).collect();
    // The one item rewritten, which may be several now, is the first that is none of the others.
    if let [one] = rewritten
        && numbers.len() + 1 == before.len()
        && let Some((first, _)) = after.iter().find(|(n, _)| !numbers.values().any(|taken| taken == n))
    {
        numbers.insert(*one, *first);
    }
    numbers
}

/// The items of `kind` on the page at `at` (from 0).
fn list(auto: &mut Automation, doc: u64, kind: &str, at: usize) -> Items {
    let page = at as u64 + 1;
    let (command, params, key, number) = match kind {
        LINE => ("text.listLines", json!({ "doc": doc, "page": page }), "lines", "line"),
        PARAGRAPH => ("text.listParagraphs", json!({ "doc": doc, "page": page }), "paragraphs", "paragraph"),
        IMAGE => ("page.listImages", json!({ "doc": doc, "page": page }), "images", "image"),
        _ => ("content.list", json!({ "doc": doc }), "items", "index"),
    };
    let Ok(answer) = auto.call(command, &params) else { return Items::new() };
    let listed = answer.into_iter().find_map(|content| if let Content::Json(value) = content { Some(value) } else { None }).unwrap_or_default();
    listed[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item.get("page").is_none_or(|on| on.as_u64() == Some(page)))
        .filter_map(|item| {
            let mut looks = item.as_object()?.clone();
            let n = looks.remove(number)?.as_u64()?;
            // The numbers of a paragraph's lines, and of an added item's page, say where it is.
            looks.remove("lines");
            looks.remove("page");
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
        let after = |now: &[(u64, &str)], change: Change| {
            let numbers = numbers_after(&before, &items(now), &change);
            [1, 2, 3].map(|n| numbers.get(&n).copied())
        };
        let edited = |n: u64| Change::InPlace(Rewritten::These(vec![n]));
        assert_eq!(after(&[(1, "b"), (2, "c")], Change::Gone(1)), [None, Some(1), Some(2)], "the first went");
        assert_eq!(after(&[(1, "b"), (2, "b"), (3, "c")], edited(1)), [Some(1), Some(2), Some(3)], "the first looks as the second does");
        assert_eq!(after(&[(1, "x"), (2, "y"), (3, "z")], Change::InPlace(Rewritten::Any)), [Some(1), Some(2), Some(3)], "all are drawn anew");
        assert_eq!(after(&[(1, "A"), (2, "and more"), (3, "b"), (4, "c")], edited(1)), [Some(1), Some(3), Some(4)], "the first became two");
        assert_eq!(after(&[(1, "A"), (2, "b"), (3, "b"), (4, "c")], edited(1)), [None, None, Some(4)], "one of two may be the second");
        assert_eq!(after(&[(1, "a"), (2, "b"), (3, "c"), (4, "a")], Change::Added), [Some(1), Some(2), Some(3)], "one more like the first");
        assert_eq!(after(&[(1, "new"), (2, "a"), (3, "c")], Change::Other), [Some(2), None, Some(3)], "nobody knows where the second went");
    }

    #[test]
    fn a_step_says_what_it_does_to_the_items_of_its_page() {
        let moved = json!({ "page": 1, "objects": [{ "kind": "image", "index": 1 }, { "kind": "text", "index": 2 }] });
        assert_eq!(change("object.move", &moved, IMAGE), Change::InPlace(Rewritten::Any));
        assert_eq!(change("object.move", &moved, PARAGRAPH), Change::InPlace(Rewritten::These(vec![2])));
        assert_eq!(change("image.delete", &json!({ "page": 1, "image": 2 }), IMAGE), Change::Gone(2));
        assert_eq!(change("text.edit", &json!({ "page": 1, "line": 3 }), PARAGRAPH), Change::InPlace(Rewritten::One));
        assert_eq!(change("file.flatten", &json!({}), IMAGE), Change::Other);
    }
}
