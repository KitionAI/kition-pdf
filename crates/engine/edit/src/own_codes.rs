//! The codes a line's text has in its font, so that an edit writes what it leaves alone as it was.
//!
//! A character may have several codes in a font (two pictures of one sign, a ligature that stands for
//! two letters), and a code may stand for nothing the file says. Written anew from its characters, a
//! line would take the first code of each and lose the signs without a meaning.

use std::collections::HashMap;

use kition_pdf_content::Op;
use kition_pdf_cos::Object;
use kition_pdf_fonts::pdf::Metrics;

/// One code of a line: the characters it stands for (none when the file does not say) and its bytes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Unit {
    text: String,
    bytes: Vec<u8>,
}

/// The codes the text operators `ops` show in `font`, in their order.
pub(crate) fn units<'a>(ops: impl Iterator<Item = &'a Op>, font: &Metrics) -> Vec<Unit> {
    let mut out = Vec::new();
    let mut read = |shown: &Object| {
        let Object::String(shown) = shown else { return };
        let mut at = 0;
        for (code, len) in font.codes(&shown.bytes) {
            let bytes = shown.bytes.get(at..at + len).unwrap_or_default().to_vec();
            out.push(Unit { text: font.text_of(code).map(|text| text.into_owned()).unwrap_or_default(), bytes });
            at += len;
        }
    };
    for op in ops {
        match op.operands.last() {
            Some(Object::Array(pieces)) => pieces.iter().for_each(&mut read),
            Some(shown) => read(shown),
            None => {}
        }
    }
    out
}

/// Drops the hyphen that ends a line when the line is read on without it, as a paragraph's text is.
pub(crate) fn drop_hyphen(units: &mut Vec<Unit>) {
    let last = units.iter().rposition(|unit| !unit.text.is_empty() && !unit.text.chars().all(char::is_whitespace));
    if let Some(at) = last.filter(|at| units[*at].text == "-") {
        units.truncate(at);
    }
}

/// Most pairs of a line's codes and a new text's characters that are compared where both their beginnings
/// and their ends differ; a longer part is written anew.
const COMPARED: usize = 1 << 20;

/// Where the units with these `letters` stay in `text`: for each its first character there, in their order
/// and as many characters as can be. A unit without letters is nowhere.
fn kept(letters: &[Vec<char>], text: &[char]) -> Vec<Option<usize>> {
    let mut out = vec![None; letters.len()];
    // What the line and the text begin and end with is most of them.
    let (mut first, mut start) = (0, 0);
    while let Some(want) = letters.get(first).filter(|want| text[start..].starts_with(want)) {
        out[first] = Some(start).filter(|_| !want.is_empty());
        (first, start) = (first + 1, start + want.len());
    }
    let (mut last, mut end) = (letters.len(), text.len());
    while last > first && text[start..end].ends_with(&letters[last - 1]) {
        last -= 1;
        end -= letters[last].len();
        out[last] = Some(end).filter(|_| !letters[last].is_empty());
    }
    let (units, chars) = (last - first, end - start);
    if units.saturating_mul(chars) > COMPARED {
        return out;
    }
    // The characters that can stay of the units from one on in the text from a character on.
    let mut best = vec![0; (units + 1) * (chars + 1)];
    let at = |unit: usize, c: usize| unit * (chars + 1) + c;
    let stays = |unit: usize, c: usize| {
        let want = &letters[first + unit];
        (!want.is_empty() && text[start + c..end].starts_with(want)).then_some(want.len())
    };
    for unit in (0..units).rev() {
        for c in (0..chars).rev() {
            let with = stays(unit, c).map_or(0, |len| len + best[at(unit + 1, c + len)]);
            best[at(unit, c)] = with.max(best[at(unit + 1, c)]).max(best[at(unit, c + 1)]);
        }
    }
    let (mut unit, mut c) = (0, 0);
    while unit < units && c < chars {
        match stays(unit, c) {
            Some(len) if best[at(unit, c)] == len + best[at(unit + 1, c + len)] => {
                out[first + unit] = Some(start + c);
                (unit, c) = (unit + 1, c + len);
            }
            _ if best[at(unit, c)] == best[at(unit + 1, c)] => unit += 1,
            _ => c += 1,
        }
    }
    out
}

/// The bytes of each character of `text` in `font`: those it had where it stays as in `own`, with the signs
/// without a meaning beside it; elsewhere the code the character has in `own`, or else the font's first for
/// it. The bytes of a code that stands for several characters are with the first of them. `None` when some
/// character has no code.
pub(crate) fn write(text: &str, own: &[Unit], font: &Metrics) -> Option<Vec<Vec<u8>>> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<Option<Vec<u8>>> = vec![None; chars.len()];
    // Spaces are no part of the comparison: a line has them where its pieces stand apart, without a code.
    let solid: Vec<usize> = (0..chars.len()).filter(|at| !chars[*at].is_whitespace()).collect();
    let letters: Vec<Vec<char>> = own.iter().map(|unit| unit.text.chars().filter(|c| !c.is_whitespace()).collect()).collect();
    let stays = kept(&letters, &solid.iter().map(|at| chars[*at]).collect::<Vec<char>>());

    // Signs without a meaning stay beside the character they stood at: the one before them, or the one after
    // them when a space or new text is before them. Those of a part that was replaced go with it.
    let (mut lead, mut loose): (Vec<u8>, Vec<u8>) = (Vec::new(), Vec::new());
    let (mut before, mut apart, mut begun): (Option<usize>, bool, bool) = (None, false, false);
    for ((unit, want), stays) in own.iter().zip(&letters).zip(stays) {
        if unit.text.is_empty() {
            match before.filter(|_| !apart).and_then(|at| out[at].as_mut()) {
                Some(bytes) => bytes.extend(&unit.bytes),
                None => loose.extend(&unit.bytes),
            }
        } else if want.is_empty() {
            apart = true;
        } else {
            let signs = std::mem::take(&mut loose);
            if let Some(from) = stays {
                for (n, at) in solid[from..from + want.len()].iter().enumerate() {
                    out[*at] = Some(if n == 0 { [signs.as_slice(), &unit.bytes].concat() } else { Vec::new() });
                }
            } else if let Some(bytes) = before.and_then(|at| out[at].as_mut()) {
                bytes.extend(signs);
            } else if !begun {
                lead = signs;
            }
            before = stays.map(|from| solid[from + want.len() - 1]);
            (apart, begun) = (false, true);
        }
    }

    let mut had: HashMap<char, &[u8]> = HashMap::new();
    for unit in own {
        let mut chars = unit.text.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            had.entry(c).or_insert(&unit.bytes);
        }
    }
    let mut missing: Vec<char> = chars.iter().zip(&out).filter(|(c, bytes)| bytes.is_none() && !had.contains_key(c)).map(|(c, _)| *c).collect();
    missing.sort_unstable();
    missing.dedup();
    let encoded = font.encode(&missing.iter().collect::<String>())?;
    let mut at = 0;
    let mut new: HashMap<char, &[u8]> = HashMap::new();
    for (c, (_, len)) in missing.iter().zip(font.codes(&encoded)) {
        new.insert(*c, encoded.get(at..at + len)?);
        at += len;
    }
    let mut written: Vec<Vec<u8>> = chars
        .iter()
        .zip(out)
        .map(|(c, bytes)| bytes.or_else(|| had.get(c).or_else(|| new.get(c)).map(|bytes| bytes.to_vec())))
        .collect::<Option<_>>()?;
    // Those the line begins or ends with stay there, whatever is written beside them.
    if let Some(bytes) = written.first_mut() {
        bytes.splice(0..0, lead);
    }
    if let Some(bytes) = written.last_mut() {
        bytes.extend(loose);
    }
    Some(written)
}
