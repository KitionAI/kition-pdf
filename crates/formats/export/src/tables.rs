//! Tables, found in where the texts of a page stand.

use crate::lines::{Text, around, beside};
use crate::{Cell, Span, Table};

/// How far two cell edges may drift (points) and still be the same grid column.
const COL_TOL: f64 = 4.0;
/// More grid columns than this isn't a table. It is Word's limit: a .docx whose table has 64 or
/// more columns doesn't open. It also bounds a table's size: every row is materialized to all
/// its columns, so a hostile page laid out as a staircase of blocks would otherwise make
/// (blocks / 2)² cells.
pub(crate) const MAX_COLS: usize = 63;

/// A cell is short: taller texts are body text (or a multi-column layout), not table cells.
fn is_cell_like(text: &Text) -> bool {
    (text.rect[3] - text.rect[1]) <= text.size * 5.0 && !text.is_blank()
}

/// Detect tables in a page's texts from their layout: first the rows that have the same number of texts, one
/// under the other, then columns by the left edges several short texts share. Returns the tables and, per
/// text, whether a table holds it (so it is dropped from the paragraph flow): each is in one place.
pub(crate) fn detect(texts: &[Text]) -> (Vec<Table>, Vec<bool>) {
    let mut taken = vec![false; texts.len()];
    let tables = detect_rest(texts, &mut taken);
    (tables, taken)
}

/// [`detect`], where some of the texts are `taken` by a table already.
pub(crate) fn detect_rest(texts: &[Text], taken: &mut [bool]) -> Vec<Table> {
    let mut tables = even_rows(texts, &[], taken);
    tables.extend(shared_edges(texts, taken));
    tables
}

/// Texts by the rows they stand in.
struct Rows {
    /// Each from its topmost text on.
    rows: Vec<Vec<usize>>,
    /// The texts in no row that stand between each row and the one before, and after the last row, from the
    /// top.
    between: Vec<Vec<usize>>,
    /// The texts in no row that stand beside one: the text and the row.
    beside: Vec<(usize, usize)>,
}

impl Rows {
    fn of(texts: &[Text], member: impl Fn(usize) -> bool) -> Rows {
        let (mut members, mut others): (Vec<usize>, Vec<usize>) = (0..texts.len()).filter(|i| !texts[*i].is_blank()).partition(|i| member(*i));
        for texts_of in [&mut members, &mut others] {
            texts_of.sort_by(|a, b| {
                let (a, b) = (texts[*a].rect, texts[*b].rect);
                b[3].total_cmp(&a[3]).then(a[0].total_cmp(&b[0]))
            });
        }
        let mut rows: Vec<Vec<usize>> = Vec::new();
        for i in members {
            match rows.last_mut() {
                Some(row) if beside(texts[row[0]].rect, texts[i].rect) => row.push(i),
                _ => rows.push(vec![i]),
            }
        }
        let bands: Vec<[f64; 4]> = rows.iter().map(|row| row.iter().map(|i| texts[*i].rect).fold(texts[row[0]].rect, around)).collect();
        let mut between = vec![Vec::new(); rows.len() + 1];
        let mut next_to = Vec::new();
        for i in others {
            let rect = texts[i].rect;
            let at = bands.partition_point(|band| band[3] >= rect[3]);
            match [at.checked_sub(1), Some(at)].into_iter().flatten().find(|row| bands.get(*row).is_some_and(|band| beside(*band, rect))) {
                Some(row) => next_to.push((i, row)),
                None => between[at].push(i),
            }
        }
        Rows { rows, between, beside: next_to }
    }

    /// Whether a text that is in no row stands between `row` and the one before.
    fn parted(&self, row: usize) -> bool {
        self.between.get(row).is_none_or(|texts| !texts.is_empty())
    }

    /// Whether the next text after `row`, or before it, is one of a table: one of those `taken`.
    fn at_table(&self, row: usize, down: bool, taken: &[bool]) -> bool {
        let near =
            if down { self.between.get(row + 1).and_then(|texts| texts.first()) } else { self.between.get(row).and_then(|texts| texts.last()) };
        near.is_some_and(|text| taken[*text])
    }

    /// The row after `row`, or the one before it, when nothing is between them.
    fn next(&self, row: usize, down: bool) -> Option<usize> {
        let (next, below) = if down { (row + 1, row + 1) } else { (row.checked_sub(1)?, row) };
        (next < self.rows.len() && !self.parted(below)).then_some(next)
    }
}

/// A text of a row: the column it begins in, how many it covers, and which it is.
type Placed = (usize, usize, usize);

/// The table of `rows` with the left edges `cols`. A text covers a column only when none of its row is there.
fn build(texts: &[Text], cols: Vec<f64>, rows: &[Vec<Placed>], taken: &mut [bool]) -> Table {
    let mut rect = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let mut slots: Vec<Option<(Text, usize)>> = vec![None; cols.len()];
        for &(column, span, i) in row {
            let text = &texts[i];
            rect = around(rect, text.rect);
            match &mut slots[column] {
                Some((cell, wide)) => {
                    if let Some(last) = cell.spans.last_mut() {
                        last.text.push(' ');
                    }
                    cell.append(text);
                    *wide = span.max(*wide);
                }
                slot => *slot = Some((text.clone(), span)),
            }
            taken[i] = true;
        }
        let mut cells = Vec::with_capacity(cols.len());
        let mut column = 0;
        while column < cols.len() {
            let free = slots[column + 1..].iter().take_while(|slot| slot.is_none()).count();
            match slots[column].take() {
                Some((text, span)) => {
                    let span = span.min(free + 1).max(1);
                    column += span;
                    cells.push(Cell { spans: trimmed(text.spans), span });
                }
                None => {
                    column += 1;
                    let nothing = Span { text: String::new(), size: 11.0, bold: false, italic: false, color: [0.0; 3] };
                    cells.push(Cell { spans: vec![nothing], span: 1 });
                }
            }
        }
        while cells.last().is_some_and(Cell::is_empty) && cells.iter().any(|cell| cell.span > 1) {
            cells.pop();
        }
        out.push(cells);
    }
    Table { rect: [cols.first().copied().unwrap_or(rect[0]), rect[1], rect[2] + COL_TOL, rect[3]], cols, rows: out }
}

/// `spans` without the white space around them.
fn trimmed(mut spans: Vec<Span>) -> Vec<Span> {
    if let Some(first) = spans.first_mut() {
        first.text = first.text.trim_start().to_owned();
    }
    if let Some(last) = spans.last_mut() {
        last.text.truncate(last.text.trim_end().len());
    }
    spans
}

/// A column of a table found by its rows: how far its texts reach, and the part all of them stand over.
#[derive(Clone, Copy)]
struct Column {
    from: f64,
    to: f64,
    common: (f64, f64),
}

impl Column {
    fn of(rect: [f64; 4]) -> Column {
        Column { from: rect[0], to: rect[2], common: (rect[0], rect[2]) }
    }

    fn with(self, rect: [f64; 4]) -> Column {
        Column { from: self.from.min(rect[0]), to: self.to.max(rect[2]), common: (self.common.0.max(rect[0]), self.common.1.min(rect[2])) }
    }

    fn meets(&self, rect: [f64; 4]) -> bool {
        self.from < rect[2] && self.to > rect[0]
    }
}

/// The columns `rect` stands over: the first one, and how many.
fn over(columns: &[Column], rect: [f64; 4]) -> Option<(usize, usize)> {
    let first = columns.iter().position(|column| column.meets(rect))?;
    Some((first, columns[first..].iter().take_while(|column| column.meets(rect)).count()))
}

/// `columns` with the texts of a row of as many, when each stands over all the others of its column and
/// the columns stay apart.
fn with_row(columns: &[Column], row: &[[f64; 4]]) -> Option<Vec<Column>> {
    let columns: Vec<Column> = columns.iter().zip(row).map(|(column, rect)| column.with(*rect)).collect();
    let met = columns.iter().all(|column| column.common.0 <= column.common.1);
    (met && columns.windows(2).all(|pair| pair[0].to < pair[1].from)).then_some(columns)
}

/// `columns` with the texts of a row that has fewer or more of them. Each is in a column of its own, or
/// begins and ends with the columns it covers; a text beside all the columns, all with a text in this row,
/// is one more column.
fn with_other_row(columns: &[Column], row: &[[f64; 4]]) -> Option<Vec<Column>> {
    let mut out = columns.to_vec();
    let mut new = Vec::new();
    let mut free = 0;
    for &rect in row {
        match over(columns, rect) {
            None => new.push(Column::of(rect)),
            Some((first, _)) if first < free => return None,
            Some((first, 1)) => {
                out[first] = out[first].with(rect);
                free = first + 1;
            }
            Some((first, wide)) => {
                let last = first + wide - 1;
                if (rect[0] - columns[first].from).abs() > COL_TOL || (rect[2] - columns[last].to).abs() > COL_TOL {
                    return None;
                }
                free = last + 1;
            }
        }
    }
    let whole = row.len() - new.len() == columns.len();
    if !new.is_empty() && (!whole || columns.len() + new.len() > MAX_COLS) {
        return None;
    }
    out.extend(new);
    out.sort_by(|a, b| a.from.total_cmp(&b.from));
    out.windows(2).all(|pair| pair[0].to < pair[1].from).then_some(out)
}

/// The tables of three rows or more that have the same number of texts, each under the other, whichever
/// side they are aligned to; with the rows next to them that fit into their columns. Of the texts not `taken`
/// before. Those that `go_on` are drawn as one text with the one to the left of them.
pub(crate) fn even_rows(texts: &[Text], go_on: &[bool], taken: &mut [bool]) -> Vec<Table> {
    let mut all = Rows::of(texts, |i| !taken[i] && is_cell_like(&texts[i]));
    for row in &mut all.rows {
        row.sort_by(|a, b| texts[*a].rect[0].total_cmp(&texts[*b].rect[0]));
    }
    let rects: Vec<Vec<[f64; 4]>> = all.rows.iter().map(|row| row.iter().map(|i| texts[*i].rect).collect()).collect();
    let top = |row: usize| rects[row].iter().map(|rect| rect[3]).fold(f64::MIN, f64::max);
    // A line that is drawn as one text, between rows of texts that are not, is no row: a wide space parts it.
    let one_text = |row: usize| all.rows[row].len() > 1 && all.rows[row][1..].iter().all(|text| go_on.get(*text) == Some(&true));
    let is_line = |row: usize| {
        let of_cells = |row: Option<usize>| row.is_some_and(|row| all.rows[row].len() > 1 && !one_text(row));
        one_text(row) && of_cells(all.next(row, true)) && of_cells(all.next(row, false))
    };
    let mut out = Vec::new();
    let mut from = 0;
    // The first row no table before has.
    let mut free = 0;
    while from < rects.len() {
        if is_line(from) {
            from += 1;
            continue;
        }
        let mut columns: Vec<Column> = rects[from].iter().map(|rect| Column::of(*rect)).collect();
        let mut last = from;
        if (3..=MAX_COLS).contains(&columns.len()) && columns.windows(2).all(|pair| pair[0].to < pair[1].from) {
            while let Some(next) = all.next(last, true)
                && rects[next].len() == columns.len()
                && !is_line(next)
                && let Some(more) = with_row(&columns, &rects[next])
            {
                (columns, last) = (more, next);
            }
        }
        if last < from + 2 {
            from += 1;
            continue;
        }
        let pitch = (from..last).map(|row| top(row) - top(row + 1)).fold(0.0, f64::max);
        let mut ends = (from, last);
        for down in [true, false] {
            let mut end = if down { last } else { from };
            while let Some(next) = all.next(end, down).filter(|next| *next >= free && !is_line(*next))
                && (top(next) - top(end)).abs() <= 2.0 * pitch
                && let Some(more) = with_other_row(&columns, &rects[next])
            {
                if let [rect] = rects[next][..] {
                    // One text joins when it covers columns, and is no line between two tables.
                    let covers = over(&columns, rect).is_some_and(|(_, wide)| wide > 1);
                    let between = all.next(next, down).is_some_and(|beyond| rects[beyond].len() > 1) || all.at_table(next, down, taken);
                    if covers && !between {
                        end = next;
                    }
                    break;
                }
                (columns, end) = (more, next);
            }
            if down {
                ends.1 = end;
            } else {
                ends.0 = end;
            }
        }
        let rows: Vec<Vec<Placed>> = (ends.0..=ends.1)
            .map(|row| all.rows[row].iter().filter_map(|&i| over(&columns, texts[i].rect).map(|(first, wide)| (first, wide, i))).collect())
            .collect();
        out.push(build(texts, columns.iter().map(|column| column.from).collect(), &rows, taken));
        (from, free) = (ends.1 + 1, ends.1 + 1);
    }
    out
}

/// The tables whose columns are left edges shared by several short texts, of those not `taken` before.
fn shared_edges(texts: &[Text], taken: &mut [bool]) -> Vec<Table> {
    // Candidate columns: cluster the left edges of cell-like texts.
    let mut xs: Vec<f64> =
        texts.iter().zip(taken.iter()).filter(|(text, taken)| !**taken && is_cell_like(text)).map(|(text, _)| text.rect[0]).collect();
    xs.sort_by(f64::total_cmp);
    let mut cols: Vec<(f64, usize)> = Vec::new(); // (left edge, how many share it)
    for x in xs {
        match cols.last_mut() {
            Some((edge, n)) if (x - *edge).abs() <= COL_TOL => {
                *edge = (*edge * *n as f64 + x) / (*n + 1) as f64;
                *n += 1;
            }
            _ => cols.push((x, 1)),
        }
    }
    let cols: Vec<f64> = cols.into_iter().filter(|(_, n)| *n >= 2).map(|(edge, _)| edge).collect();
    if cols.len() < 2 {
        return Vec::new();
    }
    // The column whose edge is within tolerance of `x` (edges are in ascending order).
    let column_at = |x: f64| -> Option<usize> {
        let k = cols.partition_point(|edge| *edge < x - COL_TOL);
        cols.get(k).filter(|edge| (**edge - x).abs() <= COL_TOL).map(|_| k)
    };
    let all = Rows::of(texts, |i| !taken[i] && is_cell_like(&texts[i]) && column_at(texts[i].rect[0]).is_some());
    let rows = &all.rows;
    let columns_of = |rows: &[Vec<usize>]| -> Vec<usize> {
        let mut of: Vec<usize> = rows.iter().flatten().filter_map(|i| column_at(texts[*i].rect[0])).collect();
        of.sort_unstable();
        of.dedup();
        of
    };
    let several: Vec<bool> = rows.iter().map(|row| columns_of(std::slice::from_ref(row)).len() >= 2).collect();
    let several = |row: Option<usize>| row.and_then(|row| several.get(row).copied()).unwrap_or(false);
    let parted = |row: usize| all.parted(row);
    // Runs of consecutive rows with two or more distinct columns are tables. A row on either side of a run
    // that holds a single text over two columns or more, and ends with the last one of them, joins the table
    // (a header band, a totals row); other single texts (captions, following text) stay paragraphs, and so
    // does the line between two tables.
    let covers = |edges: &[f64], run: &[Vec<usize>], i: usize| -> bool {
        let rect = texts[i].rect;
        let under = |edge: &&f64| **edge > rect[0] + COL_TOL && **edge < rect[2] - COL_TOL;
        let Some(&last) = edges.iter().rev().find(under) else { return false };
        let next = edges.iter().find(|edge| **edge > last).copied().unwrap_or(f64::MAX);
        let ends = run.iter().flatten().map(|i| texts[*i].rect).filter(|cell| (cell[0] - last).abs() <= COL_TOL && cell[2] < next);
        edges.iter().any(|edge| (edge - rect[0]).abs() <= COL_TOL) && (ends.map(|cell| cell[2]).fold(f64::MIN, f64::max) - rect[2]).abs() <= COL_TOL
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        if !several(Some(i)) {
            i += 1;
            continue;
        }
        let (mut start, mut end) = (i, i + 1);
        while several(Some(end)) && !parted(end) {
            end += 1;
        }
        i = end;
        let edges: Vec<f64> = columns_of(&rows[start..end]).into_iter().map(|column| cols[column]).collect();
        let run = &rows[start..end];
        if let Some(above) = start.checked_sub(1)
            && let [text] = rows[above][..]
            && !parted(start)
            && !(several(above.checked_sub(1)) && !parted(above))
            && !all.at_table(above, false, taken)
            && covers(&edges, run, text)
        {
            start = above;
        }
        if let Some(&[text]) = rows.get(end).map(Vec::as_slice)
            && !parted(end)
            && !(several(Some(end + 1)) && !parted(end + 1))
            && !all.at_table(end, true, taken)
            && covers(&edges, run, text)
        {
            end += 1;
        }
        if !((edges.len() >= 3 && end - start >= 2) || (edges.len() == 2 && end - start >= 3)) || edges.len() > MAX_COLS {
            continue;
        }
        let place = |i: usize| -> Option<Placed> {
            let rect = texts[i].rect;
            let column = edges.iter().position(|edge| (edge - rect[0]).abs() <= COL_TOL)?;
            Some((column, edges[column + 1..].iter().filter(|edge| **edge > rect[0] + COL_TOL && **edge < rect[2] - COL_TOL).count() + 1, i))
        };
        let mut placed: Vec<Vec<Placed>> = rows[start..end].iter().map(|row| row.iter().filter_map(|i| place(*i)).collect()).collect();
        // A text between the edges of a column nothing of its row is in is in that column.
        for &(text, row) in &all.beside {
            let rect = texts[text].rect;
            let column = edges.partition_point(|edge| *edge <= rect[0]).checked_sub(1);
            if let Some(row) = row.checked_sub(start).and_then(|row| placed.get_mut(row))
                && let Some(column) = column
                && edges.get(column + 1).is_some_and(|next| rect[2] < *next)
                && !taken[text]
                && is_cell_like(&texts[text])
                && !row.iter().any(|(of, ..)| *of == column)
            {
                row.push((column, 1, text));
            }
        }
        out.push(build(texts, edges, &placed, taken));
    }
    out
}
