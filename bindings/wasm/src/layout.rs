//! The page layout: one page or two side by side (with
//! the first page on its own, as a book's cover), continuous or a page (or a pair) at a time, and
//! the gaps between pages shown or not (`view.setLayout`). A setting of the view, like its rotation ([`crate::view`]): the
//! file stays as it was, and only where the pages lie on the canvas changes.

use kition_kit::KitCommand;
use serde_json::{Value, json};

use super::{GAP, MARGIN, PageArea, PdfDocument};

/// The command's id.
pub const SET_LAYOUT: &str = "view.setLayout";

/// How the pages pair up in rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Spread {
    /// One page a row.
    #[default]
    Single,
    /// Two pages a row: 1-2, 3-4, ...
    Two,
    /// The first page alone (a cover), then 2-3, 4-5, ...
    Cover,
}

impl Spread {
    fn name(self) -> &'static str {
        match self {
            Spread::Single => "single",
            Spread::Two => "two",
            Spread::Cover => "cover",
        }
    }

    fn named(name: &str) -> Option<Self> {
        match name {
            "single" => Some(Spread::Single),
            "two" => Some(Spread::Two),
            "cover" => Some(Spread::Cover),
            _ => None,
        }
    }
}

/// The view's page layout. The default is one page a row, continuous, with gaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub spread: Spread,
    /// Every row one under the other (scrolled through); off, a row at a time.
    pub continuous: bool,
    /// Space between the pages; off, they touch.
    pub gaps: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self { spread: Spread::Single, continuous: true, gaps: true }
    }
}

impl Layout {
    /// The rows of `count` pages: the page indices of each, left to right.
    pub fn rows(&self, count: usize) -> Vec<Vec<usize>> {
        match self.spread {
            Spread::Single => (0..count).map(|page| vec![page]).collect(),
            Spread::Two => (0..count).collect::<Vec<_>>().chunks(2).map(<[usize]>::to_vec).collect(),
            Spread::Cover => {
                let mut rows = Vec::new();
                if count > 0 {
                    rows.push(vec![0]);
                }
                rows.extend((1..count).collect::<Vec<_>>().chunks(2).map(<[usize]>::to_vec));
                rows
            }
        }
    }

    fn answer(&self) -> Value {
        json!({ "spread": self.spread.name(), "continuous": self.continuous, "gaps": self.gaps })
    }
}

/// Lays out pages of the shown sizes `sizes` (the view's turn applied) in `layout`'s rows: rows
/// centred on the widest, two-page rows meeting at one gutter (a left page's right edge and a right
/// page's left edge line up row after row, a lone cover in the right column when continuous and
/// in the middle when not), each page in the middle of its row's height. A page at a time puts
/// rows three times the tallest row apart, so the row in view is the only one a view near Fit Page
/// shows.
pub(super) fn arrange(layout: Layout, sizes: &[(f64, f64)], turns: u8) -> Vec<PageArea> {
    let gap = if layout.gaps { GAP } else { 0.0 };
    let rows = layout.rows(sizes.len());
    let size = |page: usize| sizes.get(page).copied().unwrap_or((0.0, 0.0));
    let paired = layout.spread != Spread::Single;
    // A two-page row: the left column, the right column. A lone cover goes right (continuous) or
    // in the middle; the last page alone of a Two layout goes left.
    let place = |row: &[usize], first: bool| -> Vec<(usize, Option<bool>)> {
        match row {
            [one] if paired && first && layout.spread == Spread::Cover => vec![(*one, layout.continuous.then_some(false))],
            [one] if paired => vec![(*one, Some(true))],
            [one] => vec![(*one, None)],
            [left, right, ..] => vec![(*left, Some(true)), (*right, Some(false))],
            [] => Vec::new(),
        }
    };
    let placed: Vec<Vec<(usize, Option<bool>)>> = rows.iter().enumerate().map(|(index, row)| place(row, index == 0)).collect();
    let column = |left: bool| placed.iter().flatten().filter(|(_, side)| *side == Some(left)).map(|(page, _)| size(*page).0).fold(0.0, f64::max);
    let (left_w, right_w) = (column(true), column(false));
    let lone_w = placed.iter().flatten().filter(|(_, side)| side.is_none()).map(|(page, _)| size(*page).0).fold(0.0, f64::max);
    let width = if paired { (left_w + gap + right_w).max(lone_w) } else { lone_w };
    // Where the gutter is: the left column's right edge.
    let gutter = MARGIN + (width - (left_w + gap + right_w)) / 2.0 + left_w;
    let tallest = rows.iter().map(|row| row.iter().map(|page| size(*page).1).fold(0.0, f64::max)).fold(0.0, f64::max);
    let row_gap = if layout.continuous { gap } else { tallest * 3.0 + gap };
    let mut areas = vec![PageArea { x: MARGIN, y: MARGIN, w: 0.0, h: 0.0, turns }; sizes.len()];
    let mut y = MARGIN;
    for row in &placed {
        let height = row.iter().map(|(page, _)| size(*page).1).fold(0.0, f64::max);
        for (page, side) in row {
            let (w, h) = size(*page);
            let x = match side {
                Some(true) => gutter - w,
                Some(false) => gutter + gap,
                None => MARGIN + (width - w) / 2.0,
            };
            if let Some(area) = areas.get_mut(*page) {
                *area = PageArea { x, y: y + (height - h) / 2.0, w, h, turns };
            }
        }
        y += height + row_gap;
    }
    areas
}

/// The parameter schema of `view.setLayout`.
fn schema() -> Value {
    json!({
        "spread": {
            "type": "string",
            "enum": ["single", "two", "cover"],
            "description": "single: one page a row; two: two pages a row (1-2, 3-4); cover: the first page alone, then 2-3, 4-5. Unchanged when left out.",
        },
        "continuous": {
            "type": "boolean",
            "description": "true: the rows one under the other, scrolled through; false: a row at a time. Unchanged when left out.",
        },
        "gaps": {
            "type": "boolean",
            "description": "Whether there is space between the pages. Unchanged when left out.",
        },
    })
}

/// The catalog entry of `view.setLayout`.
pub(super) fn command() -> KitCommand {
    KitCommand {
        id: SET_LAYOUT.to_owned(),
        title: "Page Layout".to_owned(),
        description: "Sets how the pages are laid out in the view: one or two a row (with the first page alone as a cover), continuous or a row at a time, with or without gaps between them. Changes no file: nothing becomes unsaved and there is no undo step. Answers the layout now.".to_owned(),
        menu: None,
        shortcut: None,
        params: Some("spread?: string, continuous?: bool, gaps?: bool".to_owned()),
        schema: Some(schema()),
        output_schema: Some(json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "spread": { "type": "string", "description": "single, two or cover." },
                "continuous": { "type": "boolean", "description": "Whether the rows scroll one under the other." },
                "gaps": { "type": "boolean", "description": "Whether there is space between the pages." }
            }
        })),
        keywords: vec!["two-page".to_owned(), "single page".to_owned(), "continuous".to_owned(), "cover".to_owned(), "spread".to_owned()],
        mutates: false,
        enabled: true,
        ..KitCommand::default()
    }
}

impl PdfDocument {
    /// Runs `view.setLayout`: what it is given changes, the rest stays.
    pub(super) fn set_layout(&mut self, params: &Value) -> Result<Value, String> {
        let args = match params {
            Value::Object(map) => map.clone(),
            Value::Null => serde_json::Map::new(),
            _ => return Err(format!("{SET_LAYOUT}: parameters must be an object")),
        };
        if args.contains_key("doc") {
            return Err(format!(
                "{SET_LAYOUT}: unknown argument \"doc\": a command runs on the document it is called on, not one a parameter names; leave `doc` out (expected: spread, continuous, gaps)"
            ));
        }
        kition_kit::schema::refuse_unknown(SET_LAYOUT, &schema(), &Value::Object(args.clone()))?;
        let mut layout = self.layout;
        match args.get("spread") {
            None | Some(Value::Null) => {}
            Some(value) => {
                layout.spread =
                    value.as_str().and_then(Spread::named).ok_or_else(|| format!("{SET_LAYOUT}: `spread` is single, two or cover (got {value})"))?;
            }
        }
        for (key, slot) in [("continuous", &mut layout.continuous), ("gaps", &mut layout.gaps)] {
            match args.get(key) {
                None | Some(Value::Null) => {}
                Some(Value::Bool(value)) => *slot = *value,
                Some(value) => return Err(format!("{SET_LAYOUT}: `{key}` is true or false (got {value})")),
            }
        }
        self.layout = layout;
        Ok(layout.answer())
    }

    /// The layout as `inspect()` reports it.
    pub(super) fn layout_answer(&self) -> Value {
        self.layout.answer()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const LETTER: (f64, f64) = (612.0, 792.0);

    fn rows_of(spread: Spread, count: usize) -> Vec<Vec<usize>> {
        Layout { spread, ..Layout::default() }.rows(count)
    }

    #[test]
    fn rows_pair_up_as_a_book_does() {
        assert_eq!(rows_of(Spread::Single, 3), vec![vec![0], vec![1], vec![2]]);
        assert_eq!(rows_of(Spread::Two, 5), vec![vec![0, 1], vec![2, 3], vec![4]]);
        assert_eq!(rows_of(Spread::Cover, 5), vec![vec![0], vec![1, 2], vec![3, 4]]);
        assert_eq!(rows_of(Spread::Cover, 0), Vec::<Vec<usize>>::new());
    }

    #[test]
    fn two_pages_meet_at_one_gutter_and_a_cover_sits_right() {
        let sizes = [LETTER, LETTER, (792.0, 612.0), LETTER];
        let areas = arrange(Layout { spread: Spread::Two, ..Layout::default() }, &sizes, 0);
        // The left column (pages 1 and 3) is as wide as its widest page, the turned page 3 (792).
        let gutter = MARGIN + 792.0;
        assert_eq!(areas[0].x + areas[0].w, gutter);
        assert_eq!(areas[1].x, gutter + GAP);
        assert_eq!(areas[2].x + areas[2].w, gutter, "a wide left page ends at the gutter");
        assert_eq!(areas[1].y, areas[0].y, "a row's pages are side by side");
        assert_eq!(areas[2].y, areas[0].y + 792.0 + GAP + (792.0 - 612.0) / 2.0, "a page shorter than its row is in its middle");
        let cover = arrange(Layout { spread: Spread::Cover, ..Layout::default() }, &[LETTER, LETTER, LETTER], 0);
        assert_eq!(cover[0].x, cover[2].x, "the cover is in the right column");
        assert_eq!(cover[1].x + cover[1].w + GAP, cover[2].x);
        let apart = arrange(Layout { spread: Spread::Cover, continuous: false, gaps: true }, &[LETTER, LETTER, LETTER], 0);
        assert_eq!(apart[0].x + apart[0].w / 2.0, (apart[1].x + apart[2].x + apart[2].w) / 2.0, "a cover a row at a time is in the middle");
    }

    #[test]
    fn a_row_at_a_time_is_far_from_the_next_and_no_gaps_touch() {
        let apart = arrange(Layout { continuous: false, ..Layout::default() }, &[LETTER, LETTER], 0);
        assert!(apart[1].y - (apart[0].y + apart[0].h) >= 3.0 * 792.0);
        let touching = arrange(Layout { gaps: false, ..Layout::default() }, &[LETTER, LETTER], 0);
        assert_eq!(touching[1].y, touching[0].y + touching[0].h);
        let pair = arrange(Layout { spread: Spread::Two, gaps: false, ..Layout::default() }, &[LETTER, LETTER], 0);
        assert_eq!(pair[1].x, pair[0].x + pair[0].w);
    }

    #[test]
    fn set_layout_lays_out_the_pages_and_changes_nothing_in_the_file() {
        use kition_kit::KitDocument;
        let mut doc = crate::PdfDocument::create("Layout.pdf", 612, 792).unwrap();
        for at in 2..=5 {
            doc.execute("page.insertBlank", json!({ "at": at })).unwrap();
        }
        let saved = doc.save(None).unwrap();
        let (revision, dirty) = (doc.revision(), doc.dirty());
        let answer = doc.execute("view.setLayout", json!({ "spread": "cover", "continuous": false })).unwrap();
        assert_eq!(answer, json!({ "spread": "cover", "continuous": false, "gaps": true }));
        let inspected = doc.inspect().unwrap();
        assert_eq!(inspected["layout"], answer);
        let rows: Vec<u64> = inspected["pages"].as_array().unwrap().iter().map(|page| page["row"].as_u64().unwrap()).collect();
        assert_eq!(rows, vec![0, 1, 1, 2, 2]);
        let y = |page: usize| inspected["pages"][page]["area"]["y"].as_f64().unwrap();
        assert_eq!(y(1), y(2));
        assert!(y(1) - y(0) > 3.0 * 792.0, "a row at a time: rows far apart");
        assert_eq!((doc.revision(), doc.dirty()), (revision, dirty));
        assert_eq!(doc.save(None).unwrap(), saved, "the file is the same");
        // Only what is given changes.
        assert_eq!(
            doc.execute("view.setLayout", json!({ "gaps": false })).unwrap(),
            json!({ "spread": "cover", "continuous": false, "gaps": false })
        );
        for params in [json!({ "spread": "three" }), json!({ "continuous": "yes" }), json!({ "doc": 1 }), json!({ "layout": "two" })] {
            assert!(doc.execute("view.setLayout", params.clone()).is_err(), "{params}");
        }
        // The canvas holds the widest row.
        doc.execute("view.setLayout", json!({ "spread": "two", "continuous": true, "gaps": true })).unwrap();
        assert_eq!(doc.width(), (2.0 * MARGIN + 612.0 * 2.0 + GAP).round() as u32);
    }
}
