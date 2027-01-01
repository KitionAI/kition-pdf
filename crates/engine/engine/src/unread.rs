//! What a person or an agent is told of pages that could not be read in full ([`kition_pdf_edit::Unread`]) when something
//! is made of them: it holds what could be read, and the answer says what it may lack.

use kition_pdf_edit::Unread;

use crate::MarkFile;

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

impl MarkFile {
    /// The page this takes from a PDF, when it is one.
    pub(crate) fn source(&self) -> Option<Result<kition_pdf_cos::Document, kition_pdf_cos::CosError>> {
        let head = &self.bytes[..self.bytes.len().min(1024)];
        head.windows(5).any(|w| w == b"%PDF-").then(|| kition_pdf_cos::Document::open(self.bytes.clone()))
    }

    /// What of its page in `source` cannot be read and is not in the picture made of it. An `Err` when nothing of it can be:
    /// the picture would show nothing.
    pub(crate) fn lost_of(&self, source: &kition_pdf_cos::Document) -> Result<Option<String>, String> {
        let Some(leaf) = kition_pdf_model::leaves(source, &[self.page]).remove(&self.page) else { return Ok(None) };
        let unread = Unread::of(source, &leaf.page(source));
        let (page, name) = (self.page + 1, &self.name);
        match unread.why() {
            Some(why) if unread.is_all() => Err(format!("nothing of page {page} of {name} could be read: {why}")),
            why => Ok(why.map(|why| format!("page {page} of {name} could not be read in full, so its picture here may lack some of it: {why}"))),
        }
    }

    /// What to tell of the picture made of this: that the page it is of could not be read in full, and why.
    pub fn lost(&self) -> Option<String> {
        self.lost_of(&self.source()?.ok()?).ok().flatten()
    }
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
