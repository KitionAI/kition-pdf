//! The view's rotation: `view.rotate` turns how the pages
//! are shown a quarter at a time, clockwise or back, and nothing else. It is a setting of the view,
//! not of the file: the document stays as it was (no edit, no undo step, not unsaved), and only
//! where the pages lie on the canvas ([`PdfDocument::inspect`]'s areas, `viewRotation`) and how
//! they are drawn change. A page's own points (what every command takes and answers) stay the
//! page's as the file turns it; the editor maps them to the view and back.

use kition_kit::KitCommand;
use serde_json::{Value, json};

use super::PdfDocument;

/// The command's id.
pub const ROTATE: &str = "view.rotate";

/// The parameter schema of `view.rotate`.
fn schema() -> Value {
    json!({
        "angle": {
            "type": "integer",
            "unit": "deg",
            "description": "How far to turn the view: a multiple of 90, clockwise; negative turns it counterclockwise (-90 is a quarter turn back). Defaults to 90.",
            "default": 90,
        }
    })
}

/// The catalog entry of `view.rotate`.
pub(super) fn command() -> KitCommand {
    KitCommand {
        id: ROTATE.to_owned(),
        title: "Rotate View".to_owned(),
        description: "Turns how the pages are shown by a multiple of 90 degrees, clockwise or back, without changing the file: no page is rotated, nothing becomes unsaved and there is no undo step. Answers the view's rotation now.".to_owned(),
        menu: None,
        shortcut: None,
        params: Some("angle?: integer".to_owned()),
        schema: Some(schema()),
        output_schema: Some(json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "rotation": { "type": "integer", "description": "The view's rotation now: 0, 90, 180 or 270 degrees clockwise." }
            }
        })),
        keywords: vec!["turn".to_owned(), "view".to_owned(), "orientation".to_owned()],
        mutates: false,
        enabled: true,
        ..KitCommand::default()
    }
}

impl PdfDocument {
    /// The view's quarter turns clockwise, 0 to 3.
    pub(super) fn view_turns(&self) -> u8 {
        self.view_turns
    }

    /// Runs `view.rotate`: refuses a key it does not take (`doc` too, as every command does) and a
    /// turn that is not a whole number of quarters.
    pub(super) fn rotate_view(&mut self, params: &Value) -> Result<Value, String> {
        let args = match params {
            Value::Object(map) => map.clone(),
            Value::Null => serde_json::Map::new(),
            _ => return Err(format!("{ROTATE}: parameters must be an object")),
        };
        if args.contains_key("doc") {
            return Err(format!(
                "{ROTATE}: unknown argument \"doc\": a command runs on the document it is called on, not one a parameter names; leave `doc` out (expected: angle)"
            ));
        }
        kition_kit::schema::refuse_unknown(ROTATE, &schema(), &Value::Object(args.clone()))?;
        let degrees = match args.get("angle") {
            None | Some(Value::Null) => 90,
            Some(value) => {
                value.as_i64().ok_or_else(|| format!("{ROTATE}: `angle` must be a whole number of degrees, a multiple of 90 (got {value})"))?
            }
        };
        if degrees % 90 != 0 {
            return Err(format!("{ROTATE}: `angle` must be a multiple of 90 (90, 180, 270, -90, ...); got {degrees}"));
        }
        let quarters = (degrees / 90).rem_euclid(4) as u8;
        self.view_turns = (self.view_turns + quarters) % 4;
        Ok(json!({ "rotation": u32::from(self.view_turns) * 90 }))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use kition_kit::KitDocument;
    use serde_json::json;

    use crate::PdfDocument;

    /// A two-page PDF: a 200 × 100 page with a red block at its top-left, then a 100 × 300 page.
    fn document() -> PdfDocument {
        let mut doc = PdfDocument::create("Turns.pdf", 200, 100).unwrap();
        doc.execute("page.insertBlank", json!({ "at": 2, "width": 100, "height": 300 })).unwrap();
        doc.execute(
            "comment.add",
            json!({ "page": 1, "kind": "rectangle", "frame": { "x": 0, "y": 0, "width": 40, "height": 20 }, "color": { "rgb": "#ff0000" }, "fill": { "rgb": "#ff0000" } }),
        )
        .unwrap();
        doc
    }

    fn areas(doc: &PdfDocument) -> Vec<(f64, f64, f64, f64)> {
        doc.inspect().unwrap()["pages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|page| {
                let area = &page["area"];
                (area["x"].as_f64().unwrap(), area["y"].as_f64().unwrap(), area["width"].as_f64().unwrap(), area["height"].as_f64().unwrap())
            })
            .collect()
    }

    #[test]
    fn a_quarter_turn_turns_every_page_area_and_changes_nothing_in_the_file() {
        let mut doc = document();
        let (revision, dirty, undo) = (doc.revision(), doc.dirty(), doc.inspect().unwrap()["canUndo"].clone());
        let saved = doc.save(None).unwrap();
        assert_eq!(doc.execute("view.rotate", json!({})).unwrap(), json!({ "rotation": 90 }));
        assert_eq!(doc.inspect().unwrap()["viewRotation"], json!(90));
        let turned = areas(&doc);
        assert_eq!((turned[0].2, turned[0].3), (100.0, 200.0), "the first page shows 100 wide, 200 tall");
        assert_eq!((turned[1].2, turned[1].3), (300.0, 100.0));
        assert_eq!(doc.width(), (300.0 + 2.0 * crate::MARGIN) as u32, "the canvas is as wide as the widest turned page");
        assert_eq!((doc.revision(), doc.dirty(), doc.inspect().unwrap()["canUndo"].clone()), (revision, dirty, undo));
        assert_eq!(doc.save(None).unwrap(), saved, "the file is the same");
        // Back again, and round.
        doc.execute("view.rotate", json!({ "angle": -90 })).unwrap();
        assert_eq!(doc.inspect().unwrap()["viewRotation"], json!(0));
        assert_eq!(doc.execute("view.rotate", json!({ "angle": -90 })).unwrap(), json!({ "rotation": 270 }));
        assert_eq!(doc.execute("view.rotate", json!({ "angle": 450 })).unwrap(), json!({ "rotation": 0 }));
    }

    #[test]
    fn refuses_what_is_not_a_quarter_turn() {
        let mut doc = document();
        for params in [
            json!({ "angle": 45 }),
            json!({ "angle": "90" }),
            json!({ "angle": 1.5 }),
            json!({ "turns": 1 }),
            json!({ "degrees": 90 }),
            json!({ "doc": 1 }),
            json!(3),
        ] {
            assert!(doc.execute("view.rotate", params.clone()).is_err(), "{params}");
        }
        assert_eq!(doc.inspect().unwrap()["viewRotation"], json!(0));
    }

    /// The red block at the first page's top-left shows at the view's top-right after a clockwise
    /// quarter turn, at the top-left of the page at 180 degrees turned back... at every way the
    /// editor draws: 1:1, zoomed and reduced.
    #[test]
    fn the_pages_draw_turned_at_every_scale() {
        let mut doc = document();
        let red = |pixel: &[u8]| pixel[0] > 200 && pixel[1] < 80 && pixel[2] < 80;
        // The colour at a page point (`px`, `py` from the shown page's top-left) at `scale`.
        let at = |doc: &PdfDocument, px: f64, py: f64, scale: f64| {
            let area = areas(doc)[0];
            doc.render(area.0 + px, area.1 + py, scale, 1, 1).unwrap()
        };
        for scale in [1.0, 2.0, 1.5, 0.5] {
            assert!(red(&at(&doc, 5.0, 5.0, scale)), "unturned, top-left at {scale}");
        }
        doc.execute("view.rotate", json!({})).unwrap();
        for scale in [1.0, 2.0, 1.5, 0.5] {
            // 100 wide now: the block (40 × 20 on the page) is the view's top-right 20 × 40.
            assert!(red(&at(&doc, 95.0, 5.0, scale)), "turned once, top-right at {scale}");
            assert!(red(&at(&doc, 85.0, 35.0, scale)), "turned once, the block runs down at {scale}");
            assert!(!red(&at(&doc, 5.0, 5.0, scale)), "turned once, not top-left at {scale}");
        }
        doc.execute("view.rotate", json!({})).unwrap();
        for scale in [1.0, 2.0, 0.5] {
            assert!(red(&at(&doc, 195.0, 95.0, scale)), "turned twice, bottom-right at {scale}");
        }
        doc.execute("view.rotate", json!({})).unwrap();
        for scale in [1.0, 2.0, 0.5] {
            assert!(red(&at(&doc, 5.0, 195.0, scale)), "turned three times, bottom-left at {scale}");
            assert!(!red(&at(&doc, 95.0, 5.0, scale)), "turned three times, not top-right at {scale}");
        }
    }

    /// Turning the view keeps the drawn pages: a page's 1:1 image and its zoomed tiles are of the
    /// page as the file turns it, so turning back draws from them again.
    #[test]
    fn turning_back_draws_from_the_kept_images() {
        let mut doc = document();
        let width = doc.width();
        let before = doc.render(0.0, 0.0, 1.0, width, 300).unwrap();
        doc.execute("view.rotate", json!({ "angle": 180 })).unwrap();
        let _ = doc.render(0.0, 0.0, 1.0, doc.width(), 300).unwrap();
        doc.execute("view.rotate", json!({ "angle": 180 })).unwrap();
        assert_eq!(doc.render(0.0, 0.0, 1.0, width, 300).unwrap(), before);
    }
}
