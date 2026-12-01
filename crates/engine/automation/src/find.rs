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
    /// Each match's `{ page, rects }`, as `text.find` gives them.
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
        let same = self.finds.get(&id).is_some_and(|state| {
            state.text == text && state.match_case == match_case && state.whole_word == whole_word && state.generation == generation
        });
        if same {
            if let Some(state) = self.finds.get_mut(&id).filter(|state| !state.matches.is_empty()) {
                let n = state.matches.len();
                state.current = if backward { (state.current + n - 1) % n } else { (state.current + 1) % n };
            }
        } else {
            let found = self.text_find(&Args(&json!({
                "doc": id.0, "query": text, "caseSensitive": match_case, "wholeWords": whole_word, "limit": MAX_MATCHES,
            })))?;
            let matches: Vec<Value> =
                found["matches"].as_array().into_iter().flatten().map(|found| json!({ "page": found["page"], "rects": found["rects"] })).collect();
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
}
