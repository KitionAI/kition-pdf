//! The codes a line's text has in its font, so that an edit writes what it leaves alone as it was.
//!
//! A character may have several codes in a font (two pictures of one sign, a ligature that stands for
//! two letters), and a code may stand for nothing the file says. Written anew from its characters, a
//! line would take the first code of each and lose the signs without a meaning. An edit is compared with
//! the line here, and what stays keeps its codes, the moves between them and their look. One that does
//! not say which of two like signs it means is refused.

use std::collections::HashMap;

use kition_pdf_fonts::pdf::Metrics;

/// The text state a code is shown with, beside its font and colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    pub(crate) char_spacing: f64,
    pub(crate) word_spacing: f64,
    pub(crate) scale: f64,
    pub(crate) rise: f64,
    pub(crate) render_mode: i64,
}

/// One code of a line, or a gap that reads as a space and has none.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Unit {
    /// The characters it stands for: none when the file does not say.
    pub(crate) text: String,
    /// Its bytes: none for a gap.
    pub(crate) bytes: Vec<u8>,
    /// How far it stands from the end of what is before it, per unit of font size.
    pub(crate) moved: f64,
    /// How wide a gap is, per unit of font size.
    pub(crate) gap: f64,
    pub(crate) look: Look,
}

impl Unit {
    /// The space between two lines of a paragraph.
    pub(crate) fn line_end(look: Look) -> Self {
        Self { text: " ".into(), bytes: Vec::new(), moved: 0.0, gap: 0.0, look }
    }

    /// The file does not say what it stands for.
    pub(crate) fn is_sign(&self) -> bool {
        self.text.is_empty()
    }

    pub(crate) fn is_gap(&self) -> bool {
        self.bytes.is_empty()
    }

    pub(crate) fn is_blank(&self) -> bool {
        !self.text.is_empty() && self.text.chars().all(char::is_whitespace)
    }
}

/// Takes away the hyphen that ends a line when the line is read on without it, as a paragraph's text is.
/// What stands after it stays. `false` when the line ends with something else.
pub(crate) fn drop_hyphen(units: &mut Vec<Unit>) -> bool {
    let last = units.iter().rposition(|unit| !unit.is_sign() && !unit.is_blank());
    let hyphen = last.filter(|at| units.get(*at).is_some_and(|unit| unit.text == "-"));
    hyphen.is_some_and(|at| {
        units.remove(at);
        true
    })
}

/// Why a text cannot be written in a line's own font.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Unfit {
    /// The font has no code for some character of it.
    Font,
    /// What stays of the line cannot be told: why, and what to do instead.
    Unsure(&'static str),
}

const ALIKE: &str = "this text has signs that read alike and look different, and which of them the change means can't be told; \
                     make the change in smaller steps, or delete the text and add it anew";
const TOO_LONG: &str = "this text is too long to be compared with what it was; change its beginning and its end in two steps";

/// One code of a new text.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Piece {
    /// The character of the text it is, or for a sign the one it stands before (the text's length after the
    /// last).
    pub(crate) at: usize,
    /// Its bytes: none for a gap.
    pub(crate) bytes: Vec<u8>,
    /// How wide a gap is ([`Unit::gap`]).
    pub(crate) gap: f64,
    pub(crate) blank: bool,
    pub(crate) sign: bool,
    /// The unit of the line it is.
    pub(crate) own: Option<usize>,
    /// The unit whose look it has: its own, or the one it replaces.
    pub(crate) like: Option<usize>,
}

/// Where a unit's place is in a new text: its own, or that of the character put in its place.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    at: usize,
    len: usize,
    kept: bool,
}

/// Most pairs of a line's codes and a new text's characters that are compared where both their beginnings
/// and their ends differ.
const COMPARED: usize = 1 << 24;

const KEEP: u8 = 1;
const REPLACE: u8 = 2;
const REMOVE: u8 = 4;
const INSERT: u8 = 8;

/// What becomes of the units with these `letters` in `text`: as many of its characters stay as can be, with
/// the fewest changes; a unit of several letters stays only where they are side by side. Of several ways to
/// do that the one that keeps what comes first, or `from_end` what comes last. `None` when there is too
/// much to compare.
fn places(letters: &[Vec<char>], text: &[char], from_end: bool) -> Option<Vec<Option<Place>>> {
    let mut out = vec![None; letters.len()];
    let kept = |at: usize, len: usize| Some(Place { at, len, kept: true });
    // What the line and the text begin and end with is most of them.
    let (mut first, mut start, mut last, mut end) = (0, 0, letters.len(), text.len());
    for beginning in [!from_end, from_end] {
        while first < last {
            let (at, want) = if beginning { (first, &letters[first]) } else { (last - 1, &letters[last - 1]) };
            let rest = &text[start..end];
            if !(if beginning { rest.starts_with(want) } else { rest.ends_with(want) }) {
                break;
            }
            if beginning {
                out[at] = kept(start, want.len());
                (first, start) = (first + 1, start + want.len());
            } else {
                (last, end) = (last - 1, end - want.len());
                out[at] = kept(end, want.len());
            }
        }
    }
    let (letters, text) = (&letters[first..last], &text[start..end]);
    let (units, chars) = (letters.len(), text.len());
    let row = chars + 1;
    if (units + 1).saturating_mul(row) > COMPARED {
        return None;
    }
    // For each unit and character, the best that can be made of what comes after: `worth` for a character
    // that stays, less one for each change; and the first steps that lead to it.
    let worth = (units + chars + 1) as i64;
    let mut steps = vec![0u8; (units + 1) * row];
    let (mut after, mut best) = (vec![0i64; row], vec![0i64; row]);
    for unit in (0..=units).rev() {
        for c in (0..=chars).rev() {
            if unit == units && c == chars {
                best[c] = 0;
                continue;
            }
            let (mut most, mut step) = (i64::MIN, 0);
            let mut consider = |value: i64, of: u8| {
                if value > most {
                    (most, step) = (value, of);
                } else if value == most {
                    step |= of;
                }
            };
            if let Some(want) = letters.get(unit) {
                if text[c..].starts_with(want) {
                    consider(after[c + want.len()] + want.len() as i64 * worth, KEEP);
                }
                if c < chars {
                    consider(after[c + 1] - 1, REPLACE);
                }
                consider(after[c] - 1, REMOVE);
            }
            if c < chars {
                consider(best[c + 1] - 1, INSERT);
            }
            best[c] = most;
            steps[unit * row + c] = step;
        }
        std::mem::swap(&mut after, &mut best);
    }
    let order = if from_end { [INSERT, REMOVE, REPLACE, KEEP] } else { [KEEP, REPLACE, REMOVE, INSERT] };
    let (mut unit, mut c) = (0, 0);
    while unit < units || c < chars {
        let possible = steps[unit * row + c];
        match order.iter().find(|step| possible & **step != 0) {
            Some(&KEEP) => {
                let len = letters[unit].len();
                out[first + unit] = kept(start + c, len);
                (unit, c) = (unit + 1, c + len);
            }
            Some(&REPLACE) => {
                out[first + unit] = Some(Place { at: start + c, len: 1, kept: false });
                (unit, c) = (unit + 1, c + 1);
            }
            Some(&REMOVE) => unit += 1,
            _ => c += 1,
        }
    }
    Some(out)
}

/// The codes of `text` in `font`, in their order. What stays of the line `own` keeps its codes; a new
/// character takes the first code it has in the line, or else in the font. The signs without a meaning stay:
/// at the ends of the line, or else beside the character (or what is put in its place) they stand after,
/// or before when that one is gone. With `gaps`, a gap that stays is one still, and a new space is the
/// line's own gap where the font has no space; without, both take the font's space.
///
/// An empty text takes the signs away with the rest of the line.
pub(crate) fn write(text: &str, own: &[Unit], font: &Metrics, gaps: bool) -> Result<Vec<Piece>, Unfit> {
    let chars: Vec<char> = text.chars().collect();
    if chars.iter().all(|c| c.is_whitespace()) {
        return Ok(Vec::new());
    }
    // The units that stand for something, by their places in `own`.
    let read: Vec<usize> = (0..own.len()).filter(|at| own.get(*at).is_some_and(|unit| !unit.is_sign())).collect();
    let letters: Vec<Vec<char>> = read.iter().filter_map(|at| own.get(*at)).map(|unit| unit.text.chars().collect()).collect();
    let mut had: HashMap<char, &[u8]> = HashMap::new();
    // Without a comparison every code inherits the first run's look and ordinary advance.
    let mut plain = own
        .iter()
        .all(|unit| !unit.is_sign() && !unit.is_gap() && unit.moved.abs() <= 1e-6 && own.first().is_some_and(|first| unit.look == first.look));
    for unit in own.iter().filter(|unit| !unit.is_sign() && !unit.is_gap()) {
        let mut chars = unit.text.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => plain &= *had.entry(c).or_insert(&unit.bytes) == unit.bytes.as_slice(),
            _ => plain = false,
        }
    }
    let with = |places: &[Option<Place>]| arranged(&chars, own, &read, places, &had, font, gaps);
    match (places(&letters, &chars, false), places(&letters, &chars, true)) {
        (Some(forward), Some(back)) => {
            let pieces = with(&forward)?;
            // Two ways to read the change, and they show different signs: spaces show none.
            let seen = |pieces: &[Piece]| pieces.iter().filter(|piece| !piece.blank).map(|piece| piece.bytes.clone()).collect::<Vec<_>>();
            if forward != back && seen(&with(&back)?) != seen(&pieces) {
                return Err(Unfit::Unsure(ALIKE));
            }
            Ok(pieces)
        }
        // Every character has one code and all use the same state and spacing.
        _ if plain => with(&vec![None; letters.len()]),
        _ => Err(Unfit::Unsure(TOO_LONG)),
    }
}

/// The codes of `chars` where the units `read` of `own` have these `places` ([`write`]).
fn arranged(
    chars: &[char],
    own: &[Unit],
    read: &[usize],
    places: &[Option<Place>],
    had: &HashMap<char, &[u8]>,
    font: &Metrics,
    gaps: bool,
) -> Result<Vec<Piece>, Unfit> {
    let place = |n: usize| places.get(n).copied().flatten();
    // The signs before each character, and after the last.
    let mut signs: Vec<Vec<usize>> = vec![Vec::new(); chars.len() + 1];
    let mut before = 0;
    for (at, _) in own.iter().enumerate() {
        if read.get(before) == Some(&at) {
            before += 1;
            continue;
        }
        let beside = || {
            let end = |place: Place| place.at + place.len;
            let left = before.checked_sub(1).and_then(place).map(end);
            let right = || place(before).map(|place| place.at);
            let far_left = || (0..before).rev().find_map(place).map(end);
            let far_right = || (before..read.len()).find_map(place).map(|place| place.at);
            left.or_else(right).or_else(far_left).or_else(far_right).unwrap_or(0)
        };
        let to = match before {
            0 => 0,
            n if n == read.len() => chars.len(),
            _ => beside(),
        };
        if let Some(list) = signs.get_mut(to) {
            list.push(at);
        }
    }
    // The unit each character is or replaces.
    let mut units: Vec<Option<(usize, Place)>> = vec![None; chars.len()];
    for (unit, place) in read.iter().zip(places).filter_map(|(unit, place)| Some((*unit, (*place)?))) {
        for slot in units.iter_mut().skip(place.at).take(place.len) {
            *slot = Some((unit, place));
        }
    }
    let kept =
        |at: usize| units.get(at).copied().flatten().filter(|(unit, place)| place.kept && (gaps || own.get(*unit).is_some_and(|u| !u.is_gap())));

    let mut missing: Vec<char> = (0..chars.len()).filter(|at| kept(*at).is_none()).filter_map(|at| chars.get(at).copied()).collect();
    missing.retain(|c| !had.contains_key(c));
    missing.sort_unstable();
    missing.dedup();
    // A line whose spaces are gaps may be in a font without one.
    let own_gap = own.iter().find(|unit| gaps && unit.is_gap()).map(|unit| unit.gap).filter(|_| font.encode(" ").is_none());
    if own_gap.is_some() {
        missing.retain(|c| *c != ' ');
    }
    let encoded = font.encode(&missing.iter().collect::<String>()).ok_or(Unfit::Font)?;
    let mut new: HashMap<char, &[u8]> = HashMap::new();
    let mut at = 0;
    for (c, (_, len)) in missing.iter().zip(font.codes(&encoded)) {
        new.insert(*c, encoded.get(at..at + len).ok_or(Unfit::Font)?);
        at += len;
    }

    let mut out = Vec::new();
    for (at, signs) in signs.iter().enumerate() {
        for (sign, unit) in signs.iter().filter_map(|sign| Some((*sign, own.get(*sign)?))) {
            out.push(Piece { at, bytes: unit.bytes.clone(), gap: 0.0, blank: false, sign: true, own: Some(sign), like: Some(sign) });
        }
        let Some(c) = chars.get(at) else { continue };
        let blank = c.is_whitespace();
        if let Some((n, place)) = kept(at) {
            // A code that stands for several characters is with the first of them.
            if let Some(unit) = own.get(n).filter(|_| place.at == at) {
                out.push(Piece { at, bytes: unit.bytes.clone(), gap: unit.gap, blank, sign: false, own: Some(n), like: Some(n) });
            }
            continue;
        }
        let like = units.get(at).copied().flatten().map(|(unit, _)| unit);
        let (bytes, gap) = match (had.get(c).or_else(|| new.get(c)), own_gap) {
            (Some(bytes), _) => (bytes.to_vec(), 0.0),
            (None, Some(gap)) if *c == ' ' => (Vec::new(), gap),
            _ => return Err(Unfit::Font),
        };
        out.push(Piece { at, bytes, gap, blank, sign: false, own: None, like });
    }
    Ok(out)
}

/// How far `piece` stands from the end of the one before it: as in the line when both are of it and were
/// side by side there.
pub(crate) fn moved(own: &[Unit], before: Option<&Piece>, piece: &Piece) -> f64 {
    let was = piece.own.filter(|at| before.and_then(|before| before.own).is_some_and(|before| before + 1 == *at));
    was.and_then(|at| own.get(at)).map_or(0.0, |unit| unit.moved)
}

/// A substitute font gives each character a new code. Keep the mode of the unit it replaces.
pub(crate) fn render_modes(chars: &[char], own: &[Unit]) -> Result<Vec<i64>, &'static str> {
    let first = own.first().map_or(0, |unit| unit.look.render_mode);
    if own.iter().all(|unit| unit.look.render_mode == first) {
        return Ok(vec![first; chars.len()]);
    }
    let letters: Vec<Vec<char>> = own.iter().map(|unit| unit.text.chars().collect()).collect();
    let paired = places(&letters, chars, false).ok_or(TOO_LONG)?;
    let mut modes = Vec::with_capacity(chars.len());
    let mut mode = first;
    for (unit, place) in own.iter().zip(paired) {
        let Some(place) = place else { continue };
        modes.resize(place.at, mode);
        mode = unit.look.render_mode;
        modes.resize(place.at + place.len, mode);
    }
    modes.resize(chars.len(), mode);
    Ok(modes)
}

pub(crate) struct Code {
    pub(crate) moved: f64,
    pub(crate) bytes: Vec<u8>,
    pub(crate) mode: i64,
}

/// The codes `pieces` as the bytes of each of the text's `chars`, with how far each stands from the one before
/// it: a sign is with the character it stands after, or before when a space or nothing is there. The moves
/// beside a space are the line's layout, which a paragraph makes anew.
pub(crate) fn by_character(chars: &[char], own: &[Unit], pieces: &[Piece]) -> Vec<Vec<Code>> {
    let mut out: Vec<Vec<Code>> = (0..chars.len()).map(|_| Vec::new()).collect();
    let solid = |at: usize| chars.get(at).is_some_and(|c| !c.is_whitespace());
    let mut before: Option<&Piece> = None;
    let mut mode = own.first().map_or(0, |unit| unit.look.render_mode);
    for piece in pieces {
        if let Some(unit) = piece.like.and_then(|at| own.get(at)) {
            mode = unit.look.render_mode;
        }
        let to = match piece.at.checked_sub(1) {
            Some(last) if piece.sign && (solid(last) || piece.at >= chars.len()) => last,
            _ => piece.at,
        };
        let by_space = piece.blank || before.is_some_and(|before| before.blank);
        if let Some(codes) = out.get_mut(to) {
            let moved = if by_space { 0.0 } else { moved(own, before, piece) };
            codes.push(Code { moved, bytes: piece.bytes.clone(), mode });
        }
        before = Some(piece);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(letters: &[&str], text: &str, from_end: bool) -> Vec<Option<(usize, bool)>> {
        let letters: Vec<Vec<char>> = letters.iter().map(|l| l.chars().collect()).collect();
        let text: Vec<char> = text.chars().collect();
        places(&letters, &text, from_end).unwrap().into_iter().map(|place| place.map(|place| (place.at, place.kept))).collect()
    }

    #[test]
    fn a_unit_of_two_letters_stays_only_where_they_are_side_by_side() {
        assert_eq!(of(&["a", "fi", "b"], "afib", false), [Some((0, true)), Some((1, true)), Some((3, true))]);
        // Its letters are apart now: the space or one of the letters is in its place.
        assert!(of(&["fi"], "f i", false).iter().flatten().all(|(_, kept)| !kept));
    }

    #[test]
    fn what_is_replaced_one_for_one_is_paired_and_what_is_removed_is_not() {
        assert_eq!(of(&["x", "a", "x"], "yaz", false), [Some((0, false)), Some((1, true)), Some((2, false))]);
        // The interior stays in its place though a shifted one would keep as many.
        assert_eq!(of(&["a", "a", "a", "a"], "baac", true), [Some((0, false)), Some((1, true)), Some((2, true)), Some((3, false))]);
        // Which of two that are alike went is read from the beginning or from the end.
        assert_eq!(of(&["a", "a"], "a", false), [Some((0, true)), None]);
        assert_eq!(of(&["a", "a"], "a", true), [None, Some((0, true))]);
    }

    #[test]
    fn too_much_to_compare_is_said() {
        let line: Vec<Vec<char>> = (0..5000).map(|n| vec![if n % 2 == 0 { 'a' } else { 'b' }]).collect();
        let text: Vec<char> = std::iter::repeat_n('c', 5000).collect();
        assert_eq!(places(&line, &text, false), None);
        // Only one end of it differs: that is found whatever its length.
        let mut one: Vec<char> = line.iter().flatten().copied().collect();
        one[0] = 'c';
        assert_eq!(places(&line, &one, false).unwrap()[1], Some(Place { at: 1, len: 1, kept: true }));
    }
}
