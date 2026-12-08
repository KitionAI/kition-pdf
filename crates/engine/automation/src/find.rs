//! `edit.find`: the editor frame's find bar. Each document keeps its search (the text, the two
//! options, the matches and the one shown), so the same call again steps to the next match.
use serde_json::{Value, json};

use crate::{Args, Automation, Result};

/// The most matches one search keeps.
const MAX_MATCHES: i64 = 10_000;

/// One document's search in the find bar.
pub(crate) struct FindState {
    text: String,
    match_case: bool,
    whole_word: bool,
    /// The document's edit generation the matches were found in: any change since searches again.
    generation: u64,
    /// Each match's `{ page, areas }`, as `text.find` gives them.
    matches: Vec<Value>,
    /// The match shown, from 0.
    current: usize,
}

impl Automation {
    pub(crate) fn edit_find(&mut self, a: &Args) -> Result<Value> {
        let doc = self.doc(a)?;
        let (id, generation) = (doc.id, doc.edit_generation());
        let text = a.str("text")?;
        let match_case = a.opt_bool("matchCase")?.unwrap_or(false);
        let whole_word = a.opt_bool("wholeWord")?.unwrap_or(false);
        let backward = a.opt_bool("backward")?.unwrap_or(false);
        let page = a.opt_int("page")?;
        if text.trim().is_empty() {
            self.finds.remove(&id);
            return Ok(json!({ "count": 0, "current": 0, "match": null, "matches": [] }));
        }
        let same_query =
            self.finds.get(&id).is_some_and(|state| state.text == text && state.match_case == match_case && state.whole_word == whole_word);
        // The same query after an edit: searched again, the match shown kept (the same place, else the
        // first after it), then stepped from there as a Next or Previous goes.
        if same_query && self.finds.get(&id).is_some_and(|state| state.generation != generation) {
            let matches = self.find_matches(id, text, match_case, whole_word)?;
            if let Some(state) = self.finds.get_mut(&id) {
                let kept = state.matches.get(state.current).map(|previous| kept_match(&matches, previous)).unwrap_or(0);
                state.matches = matches;
                state.current = kept;
                state.generation = generation;
            }
        }
        if same_query {
            if let Some(state) = self.finds.get_mut(&id).filter(|state| !state.matches.is_empty()) {
                let n = state.matches.len();
                state.current = if backward { (state.current + n - 1) % n } else { (state.current + 1) % n };
            }
        } else {
            let matches = self.find_matches(id, text, match_case, whole_word)?;
            let page_of = |found: &Value| found["page"].as_i64().unwrap_or(0);
            let current = match (backward, page) {
                (false, Some(page)) => matches.iter().position(|found| page_of(found) >= page).unwrap_or(0),
                (true, Some(page)) => matches.iter().rposition(|found| page_of(found) < page).unwrap_or(matches.len().saturating_sub(1)),
                (false, None) => 0,
                (true, None) => matches.len().saturating_sub(1),
            };
            self.finds.insert(id, FindState { text: text.to_owned(), match_case, whole_word, generation, matches, current });
        }
        let Some(state) = self.finds.get(&id) else { return Ok(json!({ "count": 0, "current": 0, "match": null, "matches": [] })) };
        let count = state.matches.len();
        let shown = state.matches.get(state.current).cloned().unwrap_or(Value::Null);
        Ok(json!({
            "count": count,
            "current": if count == 0 { 0 } else { state.current + 1 },
            "match": shown,
            "matches": state.matches,
        }))
    }

    /// Every match of `text` as `text.find` gives it: its page and rectangles.
    fn find_matches(&mut self, id: kition_pdf_engine::DocId, text: &str, match_case: bool, whole_word: bool) -> Result<Vec<Value>> {
        let found = self.text_find(&Args(&json!({
            "doc": id.0, "query": text, "caseSensitive": match_case, "wholeWords": whole_word, "limit": MAX_MATCHES,
        })))?;
        Ok(found["matches"].as_array().into_iter().flatten().map(|found| json!({ "page": found["page"], "areas": found["areas"] })).collect())
    }
}

/// The match a search again keeps: the one at the same place (page, and its first rectangle's
/// top-left within 2 pt), else the first at or after it in reading order, else the last.
fn kept_match(matches: &[Value], previous: &Value) -> usize {
    let page = |found: &Value| found["page"].as_i64().unwrap_or(0);
    let corner = |found: &Value, at: &str| found["areas"][0][at].as_f64().unwrap_or(0.0);
    let (left, top) = (corner(previous, "x"), corner(previous, "y"));
    if let Some(same) = matches
        .iter()
        .position(|found| page(found) == page(previous) && (corner(found, "x") - left).abs() < 2.0 && (corner(found, "y") - top).abs() < 2.0)
    {
        return same;
    }
    matches
        .iter()
        .position(|found| page(found) > page(previous) || (page(found) == page(previous) && corner(found, "y") >= top - 2.0))
        .unwrap_or(matches.len().saturating_sub(1))
}
