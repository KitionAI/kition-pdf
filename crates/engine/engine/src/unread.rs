//! What a person or an agent is told of pages that could not be read in full ([`kition_pdf_edit::Unread`]) when something
//! is made of them: it holds what could be read, and the answer says what it may lack.

use kition_pdf_edit::Unread;

/// The most pages a reason is given for; those after them are named together.
const REASONS: usize = 20;

/// What to tell of `pages` (0-based) in a file made of them, which has nothing in it when `empty`: a sentence for each page
/// that was not read in full. An `Err` when nothing of any of them could be read.
pub(crate) fn told(pages: Vec<(usize, Unread)>, empty: bool) -> Result<Vec<String>, String> {
    let nothing = empty && !pages.is_empty() && pages.iter().all(|(_, unread)| unread.is_all());
    let mut lost: Vec<(usize, String)> = pages.into_iter().filter_map(|(page, unread)| Some((page + 1, unread.why()?))).collect();
    lost.sort_unstable();
    lost.dedup();
    if let Some((page, why)) = lost.first().filter(|_| nothing) {
        let all = named(lost.iter().map(|(page, _)| *page));
        return Err(format!("nothing of {all} could be read, so the file would be empty (page {page}: {why})"));
    }
    let others = lost.split_off(lost.len().min(REASONS));
    let mut told: Vec<String> =
        lost.into_iter().map(|(page, why)| format!("page {page} could not be read in full, so the file may lack some of it: {why}")).collect();
    if !others.is_empty() {
        told.push(format!("{} could not be read in full either", named(others.iter().map(|(page, _)| *page))));
    }
    Ok(told)
}

/// Pages (1-based, in order) as a sentence names them: "page 4", "pages 1-3, 7".
fn named(pages: impl Iterator<Item = usize>) -> String {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for page in pages {
        match ranges.last_mut() {
            Some((_, to)) if page <= *to + 1 => *to = page,
            _ => ranges.push((page, page)),
        }
    }
    let one = matches!(ranges[..], [(from, to)] if from == to);
    let named: Vec<String> = ranges.iter().map(|(from, to)| if from == to { from.to_string() } else { format!("{from}-{to}") }).collect();
    format!("{} {}", if one { "page" } else { "pages" }, named.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_named_as_ranges() {
        for (pages, says) in [(&[4][..], "page 4"), (&[1, 2, 3, 7], "pages 1-3, 7"), (&[2, 5], "pages 2, 5"), (&[1, 2], "pages 1-2")] {
            assert_eq!(named(pages.iter().copied()), says);
        }
    }
}
