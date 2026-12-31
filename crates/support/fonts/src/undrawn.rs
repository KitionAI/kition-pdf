//! What is drawn as `?`: the characters that neither the font a text is written in nor any document
//! face has. Whoever draws a text notes them ([`note`]) and whoever runs the drawing takes them
//! ([`during`]), so that an edit answers what the page does not show. They are told when the text is
//! drawn and are written nowhere in the file.

use std::cell::RefCell;
use std::collections::BTreeSet;

thread_local! {
    /// What was noted on this thread since the innermost [`during`] began; `None` outside of one.
    static NOTED: RefCell<Option<BTreeSet<char>>> = const { RefCell::new(None) };
}

/// Notes `characters` as drawn as `?`. Outside of [`during`] nobody asks, and nothing is kept.
pub fn note(characters: impl IntoIterator<Item = char>) {
    NOTED.with_borrow_mut(|noted| {
        if let Some(noted) = noted {
            noted.extend(characters);
        }
    });
}

/// Runs `work` and answers what it drew as `?` too. An outer `during` has it as well.
pub fn during<T>(work: impl FnOnce() -> T) -> (T, BTreeSet<char>) {
    let outer = NOTED.replace(Some(BTreeSet::new()));
    let answer = work();
    let noted = NOTED.replace(outer).unwrap_or_default();
    note(noted.iter().copied());
    (answer, noted)
}

/// Runs `work`, which draws only for the screen what no edit wrote: nothing is told of it.
pub fn untold<T>(work: impl FnOnce() -> T) -> T {
    let outer = NOTED.take();
    let answer = work();
    NOTED.set(outer);
    answer
}

/// `characters` as a message names them: the first eight, and how many more there are.
pub fn name<'a>(characters: impl IntoIterator<Item = &'a char>) -> String {
    let mut characters = characters.into_iter();
    let one = |c: &char| {
        let code = u32::from(*c);
        if c.is_control() { format!("U+{code:04X}") } else { format!("\"{c}\" (U+{code:04X})") }
    };
    let mut named: Vec<String> = characters.by_ref().take(8).map(one).collect();
    let more = characters.count();
    if more > 0 {
        named.push(format!("{more} more"));
    }
    named.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_answers_what_it_noted_and_the_run_around_it_has_it_too() {
        note(['a']);
        let ((inner, _), outer) = during(|| {
            note(['b']);
            during(|| note(['c', 'c']))
        });
        assert_eq!(inner, ());
        assert_eq!(outer.into_iter().collect::<String>(), "bc", "nothing noted before it");
        assert!(during(|| ()).1.is_empty(), "nothing is left for the next one");
        let ((), told) = during(|| {
            note(['d']);
            untold(|| note(['e']));
        });
        assert_eq!(told.into_iter().collect::<String>(), "d");
    }

    #[test]
    fn a_message_names_eight_characters_at_most() {
        assert_eq!(name(&['\u{5F20}', '\r']), "\"\u{5F20}\" (U+5F20), U+000D");
        let many: Vec<char> = ('a'..='j').collect();
        assert!(name(&many).ends_with("\"h\" (U+0068), 2 more"), "{}", name(&many));
    }
}
