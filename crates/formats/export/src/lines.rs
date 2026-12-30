//! The lines of a page, put together from the pieces they are drawn in.
//!
//! A line changes its font inside a word, and most often in Chinese, where the characters, the digits
//! and the signs are seldom of one font. Everything after this (paragraphs, headings, tables) is judged
//! by whole lines.

use std::collections::BTreeMap;

use crate::{Piece, Span};

/// The text of a line, or of the lines of a paragraph or a cell.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Text {
    /// What it says, a stretch for each style.
    pub(crate) spans: Vec<Span>,
    pub(crate) rect: [f64; 4],
    /// The size most of it is set in.
    pub(crate) size: f64,
}

impl Text {
    pub(crate) fn chars(&self) -> impl DoubleEndedIterator<Item = char> {
        self.spans.iter().flat_map(|span| span.text.chars())
    }

    pub(crate) fn is_blank(&self) -> bool {
        self.chars().all(char::is_whitespace)
    }

    /// Whether all of it is bold.
    pub(crate) fn bold(&self) -> bool {
        self.spans.iter().all(|span| span.bold || span.text.trim().is_empty())
    }

    /// Adds `next`, the line below: with a space, or without one after a hyphen and between two Chinese
    /// characters. The hyphen of a word that is parted there goes; one after a number or a sign is of the text.
    pub(crate) fn wrap(&mut self, next: &Text) {
        let ends = (self.chars().next_back(), next.chars().next());
        match ends {
            (Some('-'), _) => {
                let of_word = |c: Option<char>| c.is_some_and(|c| c.is_alphabetic() && !unspaced(c));
                let parted = of_word(self.chars().rev().nth(1)) && of_word(ends.1);
                if let Some(last) = self.spans.last_mut().filter(|_| parted) {
                    last.text.pop();
                }
            }
            (Some(a), Some(b)) if !(unspaced(a) && (unspaced(b) || is_dash_or_quote(b)) || is_dash_or_quote(a) && unspaced(b)) => {
                if let Some(last) = self.spans.last_mut() {
                    last.text.push(' ');
                }
            }
            _ => {}
        }
        self.append(next);
    }

    /// Adds the spans of `next` and its box.
    pub(crate) fn append(&mut self, next: &Text) {
        for span in &next.spans {
            add_span(&mut self.spans, span.clone());
        }
        self.rect = around(self.rect, next.rect);
    }
}

pub(crate) fn around(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// A line of a page.
#[derive(Clone, Debug)]
pub(crate) struct Line {
    pub(crate) text: Text,
    /// The baseline and the style of the piece with the most characters.
    pub(crate) baseline: f64,
    main: Style,
    /// The fonts of all its pieces.
    fonts: Vec<String>,
    /// The stream that shows its first piece.
    stream: usize,
    /// The line that it goes on with, after a wide space.
    after: Option<usize>,
}

#[derive(Clone, Debug)]
struct Style {
    font: String,
    size: f64,
    bold: bool,
    italic: bool,
    color: [f64; 3],
}

impl Line {
    /// Whether it goes on with another line, after a wide space.
    pub(crate) fn goes_on_after_a_space(&self) -> bool {
        self.after.is_some()
    }

    /// Whether `other` stands beside this line, on its baseline.
    pub(crate) fn level_with(&self, other: &Line) -> bool {
        (self.baseline - other.baseline).abs() <= 0.3 * self.main.size.min(other.main.size)
    }

    /// Adds `next`, which goes on with this line after a wide space.
    fn close(&mut self, next: Line) {
        let signs = |line: &Line| line.text.chars().filter(|c| !c.is_whitespace()).count();
        if signs(&next) > signs(self) {
            (self.baseline, self.text.size, self.main) = (next.baseline, next.text.size, next.main);
        }
        if let Some(last) = self.text.spans.last_mut() {
            last.text.push(' ');
        }
        self.text.append(&next.text);
        for font in next.fonts {
            if !self.fonts.contains(&font) {
                self.fonts.push(font);
            }
        }
    }

    /// Whether `below` goes on with the paragraph this line is of: set alike, on the same left edge,
    /// centre or right edge, and as far below as the lines before (`pitch`) stand from each other.
    pub(crate) fn goes_on(&self, below: &Line, pitch: Option<f64>) -> bool {
        let (a, b) = (&self.main, &below.main);
        let step = self.baseline - below.baseline;
        self.stream == below.stream
            // A line in two scripts has their two fonts, the next one maybe one of them.
            && (self.fonts.contains(&b.font) || below.fonts.contains(&a.font))
            && (a.bold, a.italic, a.color) == (b.bold, b.italic, b.color)
            && (a.size - b.size).abs() < 0.01
            && aligned(self.text.rect, below.text.rect, b.size.max(1.0))
            && step > b.size * 0.8
            && step < b.size * 2.5
            && pitch.is_none_or(|first| (step - first).abs() < first * 0.2)
    }
}

/// Whether two boxes share a left edge, a centre or a right edge.
fn aligned(a: [f64; 4], b: [f64; 4], room: f64) -> bool {
    let centre = |r: [f64; 4]| (r[0] + r[2]) / 2.0;
    (a[0] - b[0]).abs() < room || (centre(a) - centre(b)).abs() < room || (a[2] - b[2]).abs() < room
}

/// White space around a line that says nothing. An ideographic space is the indentation of a paragraph.
fn is_edge_space(c: char) -> bool {
    c.is_whitespace() && c != '\u{3000}'
}

/// Whether `c` is of a script that is written without spaces between its words.
fn unspaced(c: char) -> bool {
    matches!(u32::from(c), 0x2E80..=0x312F | 0x3190..=0x9FFF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF9F | 0xFFE0..=0xFFEF | 0x20000..=0x3FFFF)
}

/// Signs both Chinese and other scripts have.
fn is_dash_or_quote(c: char) -> bool {
    matches!(c, '\u{B7}' | '\u{2014}' | '\u{2018}' | '\u{2019}' | '\u{201C}' | '\u{201D}' | '\u{2026}')
}

/// Whether `c` is a letter of a script read from right to left.
pub(crate) fn reads_leftwards(c: char) -> bool {
    matches!(u32::from(c), 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

/// Whether `c` is an accent alone, as a page draws one over a letter.
pub(crate) fn is_accent(c: char) -> bool {
    matches!(c, '^' | '`' | '\u{A8}' | '\u{AF}' | '\u{B4}' | '\u{B8}' | '\u{2C6}'..='\u{2DD}' | '\u{300}'..='\u{36F}')
}

/// How much of the narrower of two boxes is beside the other.
pub(crate) fn shared(a: [f64; 4], b: [f64; 4]) -> f64 {
    (a[2].min(b[2]) - a[0].max(b[0])) / (a[2] - a[0]).min(b[2] - b[0])
}

/// Whether two pieces, each from its bottom to its top edge, share a row: most of the lower one's
/// height is beside the other.
pub(crate) fn beside(a: [f64; 4], b: [f64; 4]) -> bool {
    let overlap = a[3].min(b[3]) - a[1].max(b[1]);
    overlap > 0.5 * (a[3] - a[1]).min(b[3] - b[1])
}

/// Adds `span`, to the last one when it is set alike or says nothing.
fn add_span(spans: &mut Vec<Span>, span: Span) {
    match spans.last_mut() {
        Some(last)
            if span.text.trim().is_empty()
                || ((last.bold, last.italic, last.color) == (span.bold, span.italic, span.color) && (last.size - span.size).abs() < 0.01) =>
        {
            last.text.push_str(&span.text);
        }
        _ => spans.push(span),
    }
}

/// The pieces of a line being put together, from left to right.
struct Chain {
    pieces: Vec<usize>,
    /// Where the last piece ends, and the last one that is not only spaces.
    end: f64,
    solid_end: f64,
    /// Of that one.
    baseline: f64,
    size: f64,
}

/// How many of the lines, or the letters, at one height are looked at for the one a piece goes on with.
const NEAR: usize = 8;

/// The widest space between two words, of the size of their letters. The cells of a table stand further
/// from each other, also when a space follows the words of one.
const WORD_GAP: f64 = 0.7;

/// The narrowest space between two columns, and between two words, of the size of their letters: what is
/// closer is one word drawn in pieces.
const COLUMN_GAP: f64 = 0.1;
const SPACE: f64 = 0.2;
/// The rows next to a table that are looked at for one that lacks a column.
const ROWS_NEAR: usize = 64;

/// The least and the most of some values.
#[derive(Clone, Copy)]
struct Extent(f64, f64);

impl Extent {
    fn with(self, value: f64) -> Extent {
        Extent(self.0.min(value), self.1.max(value))
    }

    fn spread(self) -> f64 {
        self.1 - self.0
    }
}

/// The space before a column in the rows of a table: between the pieces before it and its own.
#[derive(Clone, Copy)]
struct Before {
    /// Where the pieces before it end, and where its own begin.
    ends: Extent,
    begins: Extent,
    /// How wide it is, of the size of the letters, and the least of these.
    width: Extent,
    size: f64,
    /// Whether the pieces on both sides may be parts of one word in every row, and are numbers in every row.
    of_word: bool,
    numbers: bool,
}

impl Before {
    fn new() -> Before {
        let none = Extent(f64::MAX, f64::MIN);
        Before { ends: none, begins: none, width: none, size: f64::MAX, of_word: true, numbers: true }
    }

    fn with(self, before: &Piece, after: &Piece) -> Before {
        let size = before.size.min(after.size);
        let number = |piece: &Piece| piece.text.contains(|c: char| c.is_ascii_digit()) && !piece.text.contains(char::is_alphabetic);
        let ends = [before.text.chars().next_back(), after.text.chars().next()];
        Before {
            ends: self.ends.with(before.rect[2]),
            begins: self.begins.with(after.rect[0]),
            width: self.width.with((after.rect[0] - before.rect[2]) / size),
            size: self.size.min(size),
            of_word: self.of_word && before.font == after.font && !ends.into_iter().flatten().any(|c| is_edge_space(c) || unspaced(c)),
            numbers: self.numbers && number(before) && number(after),
        }
    }

    /// Whether one side of it is straight.
    fn straight(&self) -> bool {
        self.ends.spread().min(self.begins.spread()) <= 0.05 * self.size
    }

    /// Whether it parts two columns, and not two words: those are as far from each other in every row, and
    /// no closer than a space is wide.
    fn parts(&self) -> bool {
        let Extent(least, most) = self.width;
        least >= COLUMN_GAP && (most - least > COLUMN_GAP || self.numbers || self.of_word && most < SPACE)
    }

    /// Whether the pieces `before` and `after` are on its two sides.
    fn is_between(&self, before: &Piece, after: &Piece) -> bool {
        before.rect[2] <= self.begins.0 && after.rect[0] >= self.ends.1
    }

    /// Whether `piece` stands across it.
    fn meets(&self, piece: &Piece) -> bool {
        piece.rect[0] < self.ends.1 && piece.rect[2] > self.begins.0
    }
}

/// Which of `pieces` begin a column of a table, although they may stand no further from the piece before
/// than a word does: three rows or more, one under the other, have as many pieces, and each space between
/// two of them is straight on one side. `of` are the pieces that are not only spaces.
fn column_starts(pieces: &[&Piece], of: impl Iterator<Item = usize>) -> Vec<bool> {
    let mut starts = vec![false; pieces.len()];
    let mut of: Vec<usize> = of.collect();
    of.sort_by(|a, b| pieces[*b].baseline.total_cmp(&pieces[*a].baseline));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for at in of {
        match rows.last_mut() {
            Some(row) if pieces[row[0]].baseline - pieces[at].baseline <= 0.1 * pieces[at].size.min(pieces[row[0]].size) => row.push(at),
            _ => rows.push(vec![at]),
        }
    }
    for row in &mut rows {
        row.sort_by(|a, b| pieces[*a].rect[0].total_cmp(&pieces[*b].rect[0]));
    }
    let step = |row: usize| pieces[rows[row][0]].baseline - pieces[rows[row + 1][0]].baseline;
    let mut from = 0;
    while let Some(columns) = rows.get(from).map(Vec::len) {
        let mut before = vec![Before::new(); columns - 1];
        let mut end = from;
        while let Some(row) = rows.get(end).filter(|row| row.len() == columns && columns > 1) {
            let with = before.iter().zip(row.windows(2)).map(|(before, pair)| before.with(pieces[pair[0]], pieces[pair[1]]));
            let with: Vec<Before> = with.collect();
            if !with.iter().all(Before::straight) {
                break;
            }
            (before, end) = (with, end + 1);
        }
        before.retain(Before::parts);
        if end < from + 3 || before.is_empty() {
            from = if end < from + 3 { from + 1 } else { end };
            continue;
        }
        // The rows next to them are of the table too, also those that lack a column.
        let pitch = (from..end - 1).map(step).fold(0.0, f64::max);
        let whole = |row: &usize| rows[*row].len() > 1 && !rows[*row].iter().any(|at| before.iter().any(|space| space.meets(pieces[*at])));
        let above = (0..from).rev().take(ROWS_NEAR).take_while(|row| step(*row) <= 2.0 * pitch && whole(row));
        let below = (end..rows.len()).take(ROWS_NEAR).take_while(|row| step(*row - 1) <= 2.0 * pitch && whole(row));
        for row in above.chain(from..end).chain(below) {
            for pair in rows[row].windows(2) {
                starts[pair[1]] |= before.iter().any(|space| space.is_between(pieces[pair[0]], pieces[pair[1]]));
            }
        }
        from = end;
    }
    starts
}

/// The height of `baseline` in whole points.
fn row(baseline: f64) -> i64 {
    baseline.floor() as i64
}

/// The pieces of each direction, from the one to the right on.
pub(crate) fn by_direction(pieces: &[Piece]) -> BTreeMap<u16, Vec<&Piece>> {
    let mut by: BTreeMap<u16, Vec<&Piece>> = BTreeMap::new();
    for piece in pieces {
        by.entry(piece.turn).or_default().push(piece);
    }
    by
}

/// The direction most of the signs of `pieces` read in.
pub(crate) fn main_direction(pieces: &[Piece]) -> u16 {
    let signs = |pieces: &[&Piece]| -> usize { pieces.iter().map(|piece| piece.text.chars().filter(|c| !c.is_whitespace()).count()).sum() };
    let mut main = (0, 0);
    for (turn, pieces) in by_direction(pieces) {
        let signs = signs(&pieces);
        if signs > main.1 {
            main = (turn, signs);
        }
    }
    main.0
}

/// `lines` with those that go on with each other after a wide space as one line, where `apart` holds of
/// neither; and whether it holds of each.
pub(crate) fn closed(lines: Vec<Line>, apart: &[bool]) -> (Vec<Line>, Vec<bool>) {
    let is_apart = |line: usize| apart.get(line).copied().unwrap_or(false);
    // The first line of those that are one.
    let mut first: Vec<usize> = (0..lines.len()).collect();
    fn of(first: &[usize], mut line: usize) -> usize {
        while let Some(before) = first.get(line).filter(|before| **before != line) {
            line = *before;
        }
        line
    }
    for (line, before) in lines.iter().enumerate().filter_map(|(line, of)| Some((line, of.after?))) {
        if !is_apart(line) && !is_apart(before) {
            let (a, b) = (of(&first, line), of(&first, before));
            if let Some(first) = first.get_mut(a.max(b)) {
                *first = a.min(b);
            }
        }
    }
    let mut together: BTreeMap<usize, Vec<Line>> = BTreeMap::new();
    for (line, text) in lines.into_iter().enumerate() {
        together.entry(of(&first, line)).or_default().push(Line { after: None, ..text });
    }
    let mut out = (Vec::with_capacity(together.len()), Vec::with_capacity(together.len()));
    for (first, mut parts) in together {
        parts.sort_by(|a, b| a.text.rect[0].total_cmp(&b.text.rect[0]));
        let line = parts.into_iter().reduce(|mut line, next| {
            line.close(next);
            line
        });
        out.0.extend(line);
        out.1.push(is_apart(first));
    }
    out
}

/// The lines of `pieces`, which read in one direction, in the order they are drawn: pieces that touch on one
/// baseline are one line. A piece read from right to left is a line of its own: where it stands does not
/// tell what it is read after.
pub(crate) fn lines(pieces: &[&Piece]) -> Vec<Line> {
    let blank = |piece: &Piece| piece.text.chars().all(is_edge_space);
    let joins = |piece: &Piece| {
        piece.size > 0.0 && piece.rect.iter().chain([&piece.baseline, &piece.size]).all(|v| v.is_finite()) && !piece.text.chars().any(reads_leftwards)
    };
    let (mut across, alone): (Vec<usize>, Vec<usize>) = (0..pieces.len()).partition(|at| joins(pieces[*at]));
    across.sort_by(|a, b| pieces[*a].rect[0].total_cmp(&pieces[*b].rect[0]).then(a.cmp(b)));

    // An accent drawn over a letter is read after it.
    let accent = |piece: &Piece| !blank(piece) && piece.text.trim().chars().all(is_accent);
    let mut letters: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for &at in across.iter().filter(|at| !blank(pieces[**at]) && !accent(pieces[**at])) {
        letters.entry(row(pieces[at].baseline)).or_default().push(at);
    }
    let mut accents: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    across.retain(|&at| {
        let piece = pieces[at];
        if !accent(piece) {
            return true;
        }
        let reach = piece.size.min(100.0);
        let mut over: Option<(f64, usize)> = None;
        for (_, letters) in letters.range(row(piece.baseline - reach)..=row(piece.baseline + reach)) {
            let first_after = letters.partition_point(|letter| pieces[*letter].rect[0] < piece.rect[2]);
            for &letter in letters[..first_after].iter().rev().take(NEAR) {
                let share = shared(piece.rect, pieces[letter].rect);
                // Of two it shares as much of, the left one.
                if share > 0.5 && beside(piece.rect, pieces[letter].rect) && over.is_none_or(|(most, _)| share >= most) {
                    over = Some((share, letter));
                }
            }
        }
        if let Some((_, letter)) = over {
            accents.entry(letter).or_default().push(at);
        }
        over.is_none()
    });

    let starts = column_starts(pieces, across.iter().copied().filter(|at| !blank(pieces[*at])));
    let mut chains: Vec<Chain> = Vec::new();
    let mut rows: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for at in across {
        let piece = pieces[at];
        let blank = blank(piece);
        // How far `piece` is from the end of `chain`, when it goes on with it.
        let gap = |chain: &Chain| -> Option<f64> {
            let size = chain.size.min(piece.size);
            let (gap, solid_gap) = (piece.rect[0] - chain.end, piece.rect[if blank { 2 } else { 0 }] - chain.solid_end);
            let spaced = piece.text.starts_with(is_edge_space) || chain.pieces.last().is_some_and(|last| pieces[*last].text.ends_with(is_edge_space));
            let near = gap <= 0.3 * size || spaced;
            ((piece.baseline - chain.baseline).abs() <= 0.3 * size && gap >= -0.3 * size && near && solid_gap <= WORD_GAP * size).then_some(gap.abs())
        };
        let reach = 0.3 * piece.size.min(100.0);
        let near = rows.range(row(piece.baseline - reach)..=row(piece.baseline + reach)).flat_map(|(_, chains)| chains.iter().rev().take(NEAR));
        let near = near.filter(|_| !starts[at]);
        let next_to = near.filter_map(|&chain| Some((gap(chains.get(chain)?)?, chain))).min_by(|a, b| a.0.total_cmp(&b.0));
        match next_to.and_then(|(_, chain)| Some((chain, chains.get_mut(chain)?))) {
            Some((number, chain)) => {
                chain.pieces.push(at);
                chain.end = chain.end.max(piece.rect[2]);
                if !blank {
                    if row(chain.baseline) != row(piece.baseline) {
                        rows.entry(row(piece.baseline)).or_default().push(number);
                    }
                    (chain.solid_end, chain.baseline, chain.size) = (chain.end, piece.baseline, piece.size);
                }
            }
            // A line does not begin with spaces.
            None if blank => {}
            None => {
                rows.entry(row(piece.baseline)).or_default().push(chains.len());
                let end = piece.rect[2];
                chains.push(Chain { pieces: vec![at], end, solid_end: end, baseline: piece.baseline, size: piece.size });
            }
        }
    }
    let with_accents = |chain: Chain| -> Vec<usize> {
        chain.pieces.into_iter().flat_map(|at| std::iter::once(at).chain(accents.get(&at).into_iter().flatten().copied())).collect()
    };
    let mut all: Vec<Vec<usize>> = chains.into_iter().map(with_accents).collect();
    all.extend(alone.into_iter().filter(|at| !blank(pieces[*at])).map(|at| vec![at]));
    all.sort_by_key(|line| line.iter().min().copied());
    let mut lines: Vec<(Vec<usize>, Line)> = all.into_iter().filter_map(|of| line_of(pieces, &of).map(|line| (of, line))).collect();
    let mut number: Vec<Option<usize>> = vec![None; pieces.len()];
    for (line, (of, _)) in lines.iter().enumerate() {
        of.iter().for_each(|piece| number[*piece] = Some(line));
    }
    for (line, (of, text)) in lines.iter_mut().enumerate() {
        let before = |piece: usize| (0..piece).rev().take_while(|at| pieces[at + 1].goes_on).find_map(|at| number[at]);
        text.after = of.iter().filter_map(|piece| before(*piece)).find(|before| *before != line);
    }
    lines.into_iter().map(|(_, line)| line).collect()
}

/// The line of the pieces `of`, which are in reading order.
fn line_of(pieces: &[&Piece], of: &[usize]) -> Option<Line> {
    let of: Vec<&Piece> = of.iter().filter_map(|at| pieces.get(*at).copied()).collect();
    let main = of.iter().rev().max_by_key(|piece| piece.text.chars().filter(|c| !c.is_whitespace()).count())?;
    let mut spans: Vec<Span> = Vec::new();
    let mut before: Option<&Piece> = None;
    let mut end = f64::INFINITY;
    for piece in &of {
        if let Some(before) = before
            && piece.rect[0] - end > 0.2 * piece.size.min(before.size)
            && let (Some(a), Some(b)) = (before.text.chars().next_back(), piece.text.chars().next())
            && !(a.is_whitespace() || b.is_whitespace() || unspaced(a) || unspaced(b))
            && let Some(last) = spans.last_mut()
        {
            last.text.push(' ');
        }
        add_span(&mut spans, Span { text: piece.text.clone(), size: piece.size, bold: piece.bold, italic: piece.italic, color: piece.color });
        before = Some(piece);
        end = if end.is_finite() { end.max(piece.rect[2]) } else { piece.rect[2] };
    }
    if let Some(first) = spans.first_mut() {
        first.text = first.text.trim_start_matches(is_edge_space).to_owned();
    }
    if let Some(last) = spans.last_mut() {
        last.text.truncate(last.text.trim_end_matches(is_edge_space).len());
    }
    let solid = of.iter().filter(|piece| !piece.text.chars().all(is_edge_space));
    let rect = solid.map(|piece| piece.rect).reduce(around)?;
    let mut fonts: Vec<String> = Vec::new();
    for piece in &of {
        if !fonts.contains(&piece.font) {
            fonts.push(piece.font.clone());
        }
    }
    Some(Line {
        text: Text { spans, rect, size: main.size },
        baseline: main.baseline,
        main: Style { font: main.font.clone(), size: main.size, bold: main.bold, italic: main.italic, color: main.color },
        fonts,
        stream: of.iter().min_by(|a, b| a.rect[0].total_cmp(&b.rect[0]))?.stream,
        after: None,
    })
}
