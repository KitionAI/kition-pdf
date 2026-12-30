//! What a page holds, in reading order: paragraphs, tables and images; and what is in its margins.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::lines::{Line, Text, around, beside, by_direction, closed, is_accent, lines, main_direction, reads_leftwards, shared};
use crate::tables::{MAX_COLS, detect, detect_rest, even_rows};
use crate::{Block, Edge, Image, Page, ReadPage, Span, Table};

/// A page the writers take: as it was read ([`ReadPage`]), or with its paragraphs put together
/// already ([`Page`]).
pub trait Source {
    fn laid(&self) -> Laid<'_>;
}

pub struct Laid<'a> {
    /// Which page of its file it is, from 0.
    pub(crate) number: usize,
    /// What that page is called.
    pub(crate) label: &'a str,
    pub(crate) width: f64,
    pub(crate) height: f64,
    /// In reading order.
    pub(crate) parts: Vec<Part<'a>>,
    /// How many characters of the page are set in each size, in half points.
    pub(crate) sizes: Vec<(i64, usize)>,
    pub(crate) header: Margin<'a>,
    pub(crate) footer: Margin<'a>,
}

pub(crate) enum Part<'a> {
    Text(Text),
    /// A table and where it is on the page.
    Table(Table, [f64; 4]),
    /// A picture and where it is.
    Image(&'a Image, [f64; 4]),
}

impl Part<'_> {
    fn rect(&self) -> [f64; 4] {
        match self {
            Part::Text(text) => text.rect,
            Part::Table(_, rect) | Part::Image(_, rect) => *rect,
        }
    }
}

/// The header or the footer of a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Margin<'a> {
    /// Its lines, each with what stands on the left, in the middle and on the right.
    pub(crate) lines: Vec<[Vec<Span>; 3]>,
    pub(crate) images: Vec<&'a Image>,
}

impl Margin<'_> {
    pub(crate) fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.images.is_empty()
    }
}

/// The page turned so that text of one direction runs to the right, as [`Piece::rect`](crate::Piece::rect)
/// is told.
struct Frame {
    turn: u16,
    sin: f64,
    cos: f64,
    /// The lower left corner of what the page covers, turned, and how wide and high that is.
    corner: [f64; 2],
    size: [f64; 2],
}

impl Frame {
    fn of(turn: u16, width: f64, height: f64) -> Frame {
        let (sin, cos) = match turn {
            0 => (0.0, 1.0),
            9_000 => (1.0, 0.0),
            18_000 => (0.0, -1.0),
            27_000 => (-1.0, 0.0),
            _ => (f64::from(turn) / 100.0).to_radians().sin_cos(),
        };
        let page = Frame { turn, sin, cos, corner: [0.0; 2], size: [0.0; 2] };
        let [left, bottom, right, top] = page.bbox([0.0, 0.0, width, height]);
        Frame { corner: [left, bottom], size: [right - left, top - bottom], ..page }
    }

    /// A point of the page as it is shown, in this frame.
    fn at(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [x * self.cos + y * self.sin - self.corner[0], y * self.cos - x * self.sin - self.corner[1]]
    }

    /// A point of this frame, on the page as it is shown.
    fn on_page(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let (x, y) = (x + self.corner[0], y + self.corner[1]);
        [x * self.cos - y * self.sin, x * self.sin + y * self.cos]
    }

    /// The box in this frame of `rect` on the page as it is shown.
    fn bbox(&self, rect: [f64; 4]) -> [f64; 4] {
        bounds(rect, |point| self.at(point))
    }

    /// The box in this frame of `rect` in the frame `from`.
    fn take(&self, rect: [f64; 4], from: &Frame) -> [f64; 4] {
        if self.turn == from.turn { rect } else { bounds(rect, |point| self.at(from.on_page(point))) }
    }

    /// The box in this frame of a picture that is shown in `rect`: as wide and high as it is.
    fn picture(&self, rect: [f64; 4]) -> [f64; 4] {
        if self.turn == 0 {
            return rect;
        }
        let [x, y] = self.at([(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0]);
        let (width, height) = ((rect[2] - rect[0]) / 2.0, (rect[3] - rect[1]) / 2.0);
        [x - width, y - height, x + width, y + height]
    }
}

/// The box of where `to` brings the corners of `rect`.
fn bounds(rect: [f64; 4], to: impl Fn([f64; 2]) -> [f64; 2]) -> [f64; 4] {
    let corners = [[rect[0], rect[1]], [rect[2], rect[1]], [rect[0], rect[3]], [rect[2], rect[3]]].map(to);
    corners.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
}

impl Source for ReadPage {
    /// The page as most of its text reads: a page that is turned says the same as one that is not.
    fn laid(&self) -> Laid<'_> {
        let (width, height) = (self.width, self.height);
        let turn = main_direction(&self.blocks);
        let frame = Frame::of(turn, width, height);
        let (mut all, mut paragraphs, mut tables) = (Vec::new(), Vec::new(), Vec::new());
        for (turn, pieces) in by_direction(&self.blocks) {
            let own = Frame::of(turn, width, height);
            let lines = lines(&pieces);
            sizes(&mut all, lines.iter().map(|line| &line.text));
            let (of_lines, texts) = tables_and_paragraphs(lines);
            tables.extend(of_lines.into_iter().map(|table| {
                let rect = frame.take(table.rect, &own);
                Part::Table(table, rect)
            }));
            paragraphs.extend(texts.into_iter().map(|text| Text { rect: frame.take(text.rect, &own), ..text }));
        }
        let images = self.images.iter().map(|image| Part::Image(image, frame.picture(image.rect)));
        // Turned by a quarter, it is as wide as it was high.
        let sideways = (turn + 4_500) / 9_000 % 2 == 1;
        Laid {
            number: self.number,
            label: &self.label,
            width: if sideways { height } else { width },
            height: if sideways { width } else { height },
            sizes: all,
            parts: in_order(paragraphs, tables, images),
            header: margin(&self.header, width, height),
            footer: margin(&self.footer, width, height),
        }
    }
}

/// The tables of `lines`, and the paragraphs of the others.
fn tables_and_paragraphs(lines: Vec<Line>) -> (Vec<Table>, Vec<Text>) {
    fn texts(lines: &[Line], cells: &[Range<usize>]) -> Vec<Text> {
        cells.iter().map(|cell| joined(&lines[cell.clone()])).collect()
    }
    fn taken(in_table: &mut [bool], cells: &[Range<usize>], taken: &[bool]) {
        for (cell, _) in cells.iter().zip(taken).filter(|(_, taken)| **taken) {
            in_table[cell.clone()].fill(true);
        }
    }
    // The cells of a row may be parts of one line, which wide spaces part.
    let mut in_table = vec![false; lines.len()];
    let of_parts = cells(&lines, |_| false);
    let mut held = vec![false; of_parts.len()];
    let go_on: Vec<bool> = of_parts.iter().map(|cell| lines[cell.start].goes_on_after_a_space()).collect();
    let mut tables = even_rows(&texts(&lines, &of_parts), &go_on, &mut held);
    taken(&mut in_table, &of_parts, &held);
    let (lines, mut in_table) = closed(lines, &in_table);
    let of_lines = cells(&lines, |line| in_table[line]);
    let mut held: Vec<bool> = of_lines.iter().map(|cell| in_table[cell.start]).collect();
    tables.extend(detect_rest(&texts(&lines, &of_lines), &mut held));
    taken(&mut in_table, &of_lines, &held);
    let paragraphs = stacks(&lines, |line| in_table[line]).into_iter().filter(|lines| !in_table[lines.start]);
    let paragraphs = paragraphs.map(|stack| joined(&lines[stack])).collect();
    (tables, paragraphs)
}

impl Source for Page {
    fn laid(&self) -> Laid<'_> {
        let texts: Vec<Text> = self.blocks.iter().map(Text::from).collect();
        let (tables, taken) = detect(&texts);
        let mut all = Vec::new();
        sizes(&mut all, &texts);
        let paragraphs = texts.into_iter().zip(taken).filter_map(|(text, taken)| (!taken).then_some(text)).collect();
        Laid {
            number: 0,
            label: "",
            width: self.width,
            height: self.height,
            sizes: all,
            parts: in_order(
                paragraphs,
                tables.into_iter().map(|table| Part::Table(table.clone(), table.rect)).collect(),
                self.images.iter().map(|image| Part::Image(image, image.rect)),
            ),
            header: Margin::default(),
            footer: Margin::default(),
        }
    }
}

impl From<&Block> for Text {
    fn from(block: &Block) -> Text {
        let span = Span { text: block.text.clone(), size: block.size, bold: block.bold, italic: block.italic, color: block.color };
        Text { spans: vec![span], rect: block.rect, size: block.size }
    }
}

/// Counts the characters of `texts` in each size, in half points.
fn sizes<'a>(by: &mut Vec<(i64, usize)>, texts: impl IntoIterator<Item = &'a Text>) {
    for span in texts.into_iter().flat_map(|text| &text.spans) {
        let (size, chars) = ((span.size * 2.0).round() as i64, span.text.chars().count());
        match by.iter_mut().find(|e| e.0 == size) {
            Some(e) => e.1 += chars,
            None => by.push((size, chars)),
        }
    }
}

/// The text of `lines`, one under the other.
fn joined(lines: &[Line]) -> Text {
    let mut texts = lines.iter().map(|line| &line.text);
    let mut text = texts.next().cloned().unwrap_or(Text { spans: Vec::new(), rect: [0.0; 4], size: 0.0 });
    texts.for_each(|line| text.wrap(line));
    text
}

/// The lines that follow each other as those of a paragraph do. A line that is `apart` is one of its own.
fn stacks(lines: &[Line], apart: impl Fn(usize) -> bool) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    let mut pitch = None;
    for (i, line) in lines.iter().enumerate() {
        match (out.last_mut(), i.checked_sub(1)) {
            (Some(stack), Some(before)) if !apart(before) && !apart(i) && lines[before].goes_on(line, pitch) => {
                pitch.get_or_insert(lines[before].baseline - line.baseline);
                stack.end = i + 1;
            }
            _ => {
                pitch = None;
                out.push(i..i + 1);
            }
        }
    }
    out
}

/// The lines that may be the cells of a table, wrapped ones with all their lines. The lines of a paragraph
/// ([`stacks`]) are parted where one of them has a neighbour in its row: the text over a table and the first
/// cell under it often share a left edge. A line that is `apart` is one of its own.
fn cells(lines: &[Line], apart: impl Fn(usize) -> bool) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for stack in stacks(lines, apart) {
        if stack.len() == 1 {
            out.push(stack);
            continue;
        }
        let rect = |of: Range<usize>| lines[of].iter().map(|line| line.text.rect).reduce(around).unwrap_or_default();
        let left_of = |a: &Line, b: &Line| a.text.rect[2] <= b.text.rect[0];
        let before = stack.start.checked_sub(1).map(|i| &lines[i]);
        let after = lines.get(stack.end);
        // The first line of the cell: the one the text drawn next stands beside, or the first of those it
        // stands in the middle of.
        let start = after.and_then(|next| {
            let level = stack.clone().find(|&i| lines[i].level_with(next) && left_of(&lines[i], next));
            // Unless the text drawn before is in the row too: the lines above are of the cell.
            let whole = level.is_some_and(|i| before.is_some_and(|before| before.level_with(&lines[i]) && left_of(before, &lines[i])));
            let middle = |r: [f64; 4]| (r[1] + r[3]) / 2.0;
            let amid = |i: usize| {
                let cell = rect(i..stack.end);
                cell[2] <= next.text.rect[0] && (middle(cell) - middle(next.text.rect)).abs() <= 0.3 * next.text.size
            };
            if whole { None } else { level.or_else(|| stack.clone().find(|i| amid(*i))) }
        });
        let start = start.unwrap_or(stack.start);
        // It ends where a line goes under its neighbours.
        let near: Vec<&Line> =
            [before, after].into_iter().flatten().filter(|near| lines[start..stack.end].iter().any(|line| line.level_with(near))).collect();
        let under = |line: &Line, near: &Line| line.text.rect[0] < near.text.rect[2] && line.text.rect[2] > near.text.rect[0];
        let end = (start + 1..stack.end).find(|&i| near.iter().any(|near| under(&lines[i], near))).unwrap_or(stack.end);
        out.extend([stack.start..start, start..end, end..stack.end].into_iter().filter(|cell| !cell.is_empty()));
    }
    // Columns drawn one after the other: as many lines in each, on the same baselines.
    let mut parted = Vec::with_capacity(out.len());
    let mut at = 0;
    while let Some(first) = out.get(at) {
        let beside = |a: &Range<usize>, b: &Range<usize>| {
            a.len() == b.len()
                && a.clone().zip(b.clone()).all(|(a, b)| lines[a].level_with(&lines[b]) && lines[a].text.rect[2] < lines[b].text.rect[0])
        };
        let mut end = at + 1;
        while out.get(end).is_some_and(|next| beside(&out[end - 1], next)) {
            end += 1;
        }
        let of_rows = first.len() > 1 && (3..=MAX_COLS).contains(&(end - at)) && are_rows(&lines[first.start..out[end - 1].end], first.len());
        for cell in &out[at..end] {
            if of_rows {
                parted.extend(cell.clone().map(|line| line..line + 1));
            } else {
                parted.push(cell.clone());
            }
        }
        at = end;
    }
    parted
}

/// Whether columns of `rows` lines each are the columns of a table: their lines stand far apart, or are
/// short. Running text set in columns has long ones, and a row of wrapped cells few.
fn are_rows(lines: &[Line], rows: usize) -> bool {
    let wide = |c: char| if u32::from(c) >= 0x2E80 { 2 } else { 1 };
    let width: usize = lines.iter().flat_map(|line| line.text.chars()).map(wide).sum();
    lines[0].baseline - lines[1].baseline > 1.6 * lines[0].text.size || (rows >= 3 && width <= 16 * lines.len())
}

/// By their top edges, top to bottom, and the pieces of a line left to right.
fn in_order<'a>(texts: Vec<Text>, tables: Vec<Part<'a>>, images: impl Iterator<Item = Part<'a>>) -> Vec<Part<'a>> {
    let mut parts: Vec<Part> = texts.into_iter().map(Part::Text).collect();
    parts.extend(tables);
    parts.extend(images);
    parts.sort_by(|a, b| {
        let (a, b) = (a.rect(), b.rect());
        b[3].total_cmp(&a[3]).then(a[0].total_cmp(&b[0]))
    });
    read_across(&mut parts);
    parts
}

/// Puts the paragraphs that are pieces of one line in reading order, left to right. By their top
/// edges alone, which `parts` are sorted by, a piece in a font that reaches higher came first.
/// All the pieces of a line share one band: two lines beside one large letter are two lines. A line
/// with letters read from right to left keeps its order: where its pieces stand does not tell it.
fn read_across(parts: &mut [Part]) {
    /// A paragraph of one line: two are at least 1.8 times the size of their letters high.
    fn line<'a>(part: &'a Part) -> Option<&'a Text> {
        match part {
            Part::Text(text) if text.rect[3] - text.rect[1] < text.size * 1.8 => Some(text),
            _ => None,
        }
    }
    let mut from = 0;
    while let Some(first) = parts.get(from) {
        let mut row = 1;
        if let Some(first) = line(first) {
            let mut band = first.rect;
            for piece in parts.iter().skip(from + 1).map_while(line) {
                if !beside(band, piece.rect) {
                    break;
                }
                (band[1], band[3]) = (band[1].max(piece.rect[1]), band[3].min(piece.rect[3]));
                row += 1;
            }
        }
        if let Some(row) = parts.get_mut(from..from + row)
            && !row.iter().filter_map(line).any(|piece| piece.chars().any(reads_leftwards))
        {
            row.sort_by(|a, b| a.rect()[0].total_cmp(&b.rect()[0]));
            // An accent over a letter may begin before it, and is read after it: the letter the most of
            // which, or of itself, they share.
            let accent = |piece: &Text| piece.chars().all(|c| c.is_whitespace() || is_accent(c));
            for at in 1..row.len() {
                let before = row.get(..at - 1).unwrap_or_default().iter().rev().filter_map(line).find(|piece| !accent(piece));
                if let Some([a, b]) = row.get(at - 1..=at)
                    && let (Some(a), Some(b)) = (line(a), line(b))
                    && accent(a)
                    && !accent(b)
                    && shared(a.rect, b.rect) > 0.5
                    && before.is_none_or(|before| shared(a.rect, b.rect) > shared(a.rect, before.rect))
                {
                    row.swap(at - 1, at);
                }
            }
        }
        from += row;
    }
}

/// What stands in a margin of a page as wide and high as it says, as most of that reads.
fn margin(edge: &Edge, width: f64, height: f64) -> Margin<'_> {
    let frame = Frame::of(main_direction(&edge.blocks), width, height);
    let mut texts: Vec<Text> = Vec::new();
    for (turn, pieces) in by_direction(&edge.blocks) {
        let own = Frame::of(turn, width, height);
        texts.extend(closed(lines(&pieces), &[]).0.into_iter().map(|Line { text, .. }| Text { rect: frame.take(text.rect, &own), ..text }));
    }
    texts.sort_by(|a, b| b.rect[3].total_cmp(&a.rect[3]));
    let mut rows: Vec<Vec<Text>> = Vec::new();
    for text in texts {
        match rows.last_mut() {
            Some(row) if row.first().is_some_and(|first| beside(first.rect, text.rect)) => row.push(text),
            _ => rows.push(vec![text]),
        }
    }
    let line = |mut row: Vec<Text>| {
        row.sort_by(|a, b| a.rect[0].total_cmp(&b.rect[0]));
        let mut line: [Vec<Span>; 3] = Default::default();
        for text in row {
            let middle = (text.rect[0] + text.rect[2]) / 2.0 / frame.size[0];
            let [left, centre, right] = &mut line;
            let place = if (0.4..=0.6).contains(&middle) {
                centre
            } else if middle < 0.5 {
                left
            } else {
                right
            };
            if let Some(last) = place.last_mut() {
                last.text.push(' ');
            }
            place.extend(text.spans);
        }
        line
    };
    let mut images: Vec<&Image> = edge.images.iter().collect();
    images.sort_by(|a, b| b.rect[3].total_cmp(&a.rect[3]).then(a.rect[0].total_cmp(&b.rect[0])));
    Margin { lines: rows.into_iter().map(line).collect(), images }
}

/// A word, a number or a sign of a text.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Token {
    Word(String),
    /// What the page it is on is called: its number in the file, or its label.
    OfPage(String),
}

/// `text` in words, numbers and signs, with those that are `number` or `label`.
fn tokens(text: &str, number: usize, label: &str) -> Vec<Token> {
    fn kind(c: char) -> u8 {
        if c.is_ascii_digit() {
            0
        } else if c.is_alphabetic() {
            1
        } else {
            2
        }
    }
    let mut parts: Vec<String> = Vec::new();
    for c in text.chars() {
        match parts.last_mut() {
            Some(part) if kind(c) < 2 && part.chars().next_back().is_some_and(|last| kind(last) == kind(c)) => part.push(c),
            _ => parts.push(c.into()),
        }
    }
    let number = (number + 1).to_string();
    // Of a label with a prefix, as A-3, the number.
    let of_label = label.get(label.trim_end_matches(|c: char| c.is_ascii_digit()).len()..).filter(|number| !number.is_empty()).unwrap_or(label);
    let of_page = |part: &str| part == number || part == of_label || !of_label.is_empty() && part.trim_start_matches('0') == of_label;
    parts.into_iter().map(|part| if of_page(&part) { Token::OfPage(part) } else { Token::Word(part) }).collect()
}

/// The texts of `margins`, each with the page it is on, as they are said once for the whole document: of
/// those that are the same, or differ in the number of their page alone, the first one.
pub(crate) fn once_for_all<'a>(margins: impl Iterator<Item = (&'a Laid<'a>, &'a Margin<'a>)>) -> Vec<&'a Vec<Span>> {
    let mut seen: HashSet<String> = HashSet::new();
    // Those that say the number of their page, by their words.
    let mut of_pages: HashMap<Vec<Token>, Vec<Vec<Token>>> = HashMap::new();
    let mut out = Vec::new();
    for (page, margin) in margins {
        for spans in margin.lines.iter().flatten().filter(|spans| !spans.is_empty()) {
            let text: String = spans.iter().map(|span| span.text.as_str()).collect();
            let tokens = tokens(&text, page.number, page.label);
            if !seen.insert(text) {
                continue;
            }
            if tokens.iter().any(|token| matches!(token, Token::OfPage(_))) {
                // Any number may be that of a page.
                let any = |token: &Token| match token {
                    Token::Word(word) if !word.starts_with(|c: char| c.is_ascii_digit()) => token.clone(),
                    _ => Token::OfPage(String::new()),
                };
                let alike = of_pages.entry(tokens.iter().map(any).collect()).or_default();
                let same = |a: &Token, b: &Token| match (a, b) {
                    (Token::OfPage(_), Token::OfPage(_)) => true,
                    (Token::OfPage(a) | Token::Word(a), Token::OfPage(b) | Token::Word(b)) => a == b,
                };
                if alike.iter().any(|before| before.iter().zip(&tokens).all(|(a, b)| same(a, b))) {
                    continue;
                }
                alike.push(tokens);
            }
            out.push(spans);
        }
    }
    out
}
