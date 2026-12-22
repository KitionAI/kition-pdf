//! The picture an agent looks at: `file.render` (KHP A24, A39; `kit.json`'s `agent.render`), drawn
//! by the engine's own renderer. Without a `target` it is the whole document, every page on its
//! canvas as `pdf_inspect` lays them out; with one, that page alone or the part of a page an
//! object lies on, by the id the reads give it. It is drawn as the file is, whatever the editor's
//! view is turned or laid out to ([`crate::view`], [`crate::layout`]), and changes nothing.

use base64::Engine as _;
use kition_kit::KitCommand;
use kition_pdf_engine::projection::{self, Projection};
use serde_json::{Map, Value, json};

use super::{MARGIN, PASTEBOARD, PageArea, PdfDocument, layout};

/// The command's id.
pub const RENDER: &str = "file.render";

/// The most pixels on the longer side, and what is drawn without `maxSize` (KHP A39).
const MAX_SIDE: u32 = 4096;
/// The most pixels per point.
const MAX_SCALE: f64 = 2.0;
/// The page shown around an object, in points.
const AROUND: f64 = 8.0;

fn schema() -> Value {
    json!({
        "target": {
            "type": "object",
            "additionalProperties": false,
            "description": "What to draw, by its id: a page, or an object, drawn where it lies on its page. Without it the whole document is drawn, its pages one under another.",
            "properties": {
                "id": { "type": "string", "description": "The id a read gives: a page (\"page:…\"), a comment thread or comment (\"thread:…\", \"comment:…\"), a link (\"link:…\"), a form field (\"field:…\"), or an item of page content (\"paragraph:…\", \"line:…\", \"image:…\", \"content:…\")." },
                "objectId": { "type": "string", "description": "The same id, as a diagnostic's target names its object." },
                "part": { "type": "string", "description": "The page a diagnostic's target names (\"page:…\"); drawn when the target names no object." }
            }
        },
        "scale": { "type": "number", "minimum": 0.01, "maximum": MAX_SCALE, "default": 1, "description": "Pixels per point, up to 2; less when `maxSize` is reached." },
        "maxSize": { "type": "integer", "unit": "px", "minimum": 1, "maximum": MAX_SIDE, "default": MAX_SIDE, "description": "The most pixels on the longer side." }
    })
}

/// The catalog entry of `file.render`.
pub(super) fn command() -> KitCommand {
    KitCommand {
        id: RENDER.to_owned(),
        title: "Render a Preview".to_owned(),
        description: "Draws the document, one page, or the part of a page an object lies on, as a PNG, without changing or saving anything."
            .to_owned(),
        menu: None,
        shortcut: None,
        params: Some("target?: {id | objectId, part?}, scale?: number, maxSize?: integer".to_owned()),
        schema: Some(schema()),
        output_schema: Some(json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "png": { "type": "string", "description": "The picture, a PNG in base64." },
                "pixelWidth": { "type": "integer", "description": "The picture's width in pixels." },
                "pixelHeight": { "type": "integer", "description": "The picture's height in pixels." },
                "scale": { "type": "number", "description": "The pixels per point it was drawn at." },
                "page": { "type": "string", "description": "With a target: the page drawn, by its id." },
                "area": {
                    "type": "object",
                    "additionalProperties": false,
                    "description": "With a target: the part of the page drawn, in points from the page's top-left corner.",
                    "properties": { "x": { "type": "number" }, "y": { "type": "number" }, "width": { "type": "number" }, "height": { "type": "number" } }
                },
                "offPage": { "type": "boolean", "description": "True when the object lies outside its page, where nothing is drawn: the picture shows the page and the place beside it." }
            }
        })),
        keywords: ["preview", "picture", "image", "screenshot", "page"].map(str::to_owned).to_vec(),
        mutates: false,
        enabled: true,
        ..KitCommand::default()
    }
}

/// What a target names: its page (from 0), and the object's box on the page shown (points from its
/// top-left corner), none for the page itself.
struct Shown {
    page: usize,
    frame: Option<[f64; 4]>,
}

/// `{ x, y, width, height }` as left, top, right, bottom.
fn edges(frame: &Value) -> Option<[f64; 4]> {
    let at = |key: &str| frame.get(key).and_then(Value::as_f64).filter(|v| v.is_finite());
    let (x, y, width, height) = (at("x")?, at("y")?, at("width")?, at("height")?);
    Some([x.min(x + width), y.min(y + height), x.max(x + width), y.max(y + height)])
}

fn around(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// The kinds of an object of the model an id names.
fn model_object(objects: &Projection, id: &str) -> Result<Option<Shown>, String> {
    let gone = |what: &str, list: &str| format!("{RENDER}: no {what} has the id {id:?}; {list}");
    if let Some(bare) = id.strip_prefix(projection::PAGE_PREFIX) {
        let page = objects.pages.iter().position(|view| view.id == bare).ok_or_else(|| gone("page", "pdf_inspect lists the pages' ids"))?;
        return Ok(Some(Shown { page, frame: None }));
    }
    if let Some(bare) = id.strip_prefix(projection::THREAD_PREFIX) {
        let thread = objects.threads.iter().find(|thread| thread.id == bare).ok_or_else(|| gone("thread", "comment.list gives them"))?;
        return Ok(Some(Shown { page: thread.page, frame: Some(thread.rect.map(f64::from)) }));
    }
    if let Some(bare) = id.strip_prefix(projection::COMMENT_PREFIX) {
        for (page, view) in objects.pages.iter().enumerate() {
            if let Some(comment) = view.comments.iter().find(|comment| comment.id == bare) {
                return Ok(Some(Shown { page, frame: comment.fields.get("frame").and_then(edges) }));
            }
        }
        return Err(gone("comment", "comment.list gives them"));
    }
    if let Some(bare) = id.strip_prefix(projection::LINK_PREFIX) {
        for (page, view) in objects.pages.iter().enumerate() {
            if let Some(link) = view.links.iter().find(|link| link.id == bare) {
                return Ok(Some(Shown { page, frame: link.fields.get("frame").and_then(edges) }));
            }
        }
        return Err(gone("link", "link.list gives them"));
    }
    if let Some(bare) = id.strip_prefix(projection::FIELD_PREFIX) {
        let field = objects
            .fields
            .iter()
            .find(|field| field.id == bare)
            .or_else(|| objects.field(bare))
            .ok_or_else(|| gone("form field", "form.listFields gives them"))?;
        // A field shown in several places (radio buttons): those on the first one's page.
        let mut shown: Option<Shown> = None;
        for widget in field.fields.get("widgets").and_then(Value::as_array).into_iter().flatten() {
            let page =
                widget.get("page").and_then(Value::as_str).and_then(|id| objects.pages.iter().position(|view| view.id == projection::bare_id(id)));
            let (Some(page), Some(frame)) = (page, widget.get("frame").and_then(edges)) else { continue };
            match &mut shown {
                None => shown = Some(Shown { page, frame: Some(frame) }),
                Some(shown) if shown.page == page => shown.frame = shown.frame.map(|held| around(held, frame)),
                Some(_) => {}
            }
        }
        return shown.map(Some).ok_or_else(|| format!("{RENDER}: the form field {id:?} is on no page: there is nothing to draw"));
    }
    if id.starts_with(projection::BOOKMARK_PREFIX) {
        return Err(format!("{RENDER}: a bookmark ({id:?}) is not drawn on a page: name the page it goes to, as bookmark.list gives it"));
    }
    Ok(None)
}

impl PdfDocument {
    /// The place an id names: an object of the model, or an item of page content.
    fn place_of(&mut self, id: &str) -> Result<Shown, String> {
        let objects = self.objects();
        if let Some(shown) = model_object(&objects, id)? {
            return Ok(shown);
        }
        let named = id.split_once(':').and_then(|(kind, rest)| rest.rsplit_once('/').map(|(page, n)| (kind, page, n)));
        let unknown = || {
            format!(
                "{RENDER}: {id:?} is no id it draws: a page's, a comment's, a link's, a form field's, or an item of page content's, as the reads give them"
            )
        };
        let (kind, page, n) = named.ok_or_else(unknown)?;
        // The page's list that holds the item, and what tells it there.
        let (command, list, key, held) = match kind {
            "paragraph" => ("object.list", "objects", "index", Some("text")),
            "image" => ("object.list", "objects", "index", Some("image")),
            "content" => ("object.list", "objects", "index", Some("added")),
            "line" => ("text.listLines", "lines", "line", None),
            _ => return Err(unknown()),
        };
        let page = objects.pages.iter().position(|view| view.id == page).ok_or_else(|| format!("{RENDER}: {id:?} names no page there is"))?;
        let n: u64 = n.parse().map_err(|_| unknown())?;
        let listed = kition_kit::KitDocument::execute(self, command, json!({ "page": page + 1 }))?;
        let item = listed[list]
            .as_array()
            .into_iter()
            .flatten()
            .find(|item| item[key].as_u64() == Some(n) && held.is_none_or(|kind| item["kind"] == kind))
            .ok_or_else(|| {
                format!("{RENDER}: page {} has no item {id:?} now: its items' ids change when the page's content does; list them again", page + 1)
            })?;
        Ok(Shown { page, frame: edges(&item["area"]) })
    }

    /// Runs `file.render`.
    pub(super) fn render_preview(&mut self, params: &Value) -> Result<Value, String> {
        let params = match params {
            Value::Null => json!({}),
            Value::Object(_) => params.clone(),
            _ => return Err(format!("{RENDER}: parameters must be an object")),
        };
        kition_kit::schema::refuse_unknown(RENDER, &schema(), &params)?;
        let given = |key: &str| params.get(key).filter(|value| !value.is_null());
        let scale = match given("scale") {
            None => 1.0,
            Some(value) => value
                .as_f64()
                .filter(|scale| scale.is_finite() && *scale > 0.0 && *scale <= MAX_SCALE)
                .ok_or_else(|| format!("{RENDER}: `scale` is pixels per point, more than 0 and at most {MAX_SCALE} (got {value})"))?,
        };
        let max = match given("maxSize") {
            None => MAX_SIDE,
            Some(value) => value
                .as_u64()
                .and_then(|size| u32::try_from(size).ok())
                .filter(|size| (1..=MAX_SIDE).contains(size))
                .ok_or_else(|| format!("{RENDER}: `maxSize` is a whole number of pixels from 1 to {MAX_SIDE} (got {value})"))?,
        };
        let target = match given("target") {
            None => None,
            Some(Value::Object(target)) => Some(target_id(target)?),
            Some(other) => return Err(format!("{RENDER}: `target` is an object ({{\"id\": \"page:…\"}}), not {other}")),
        };
        let Some(id) = target else {
            let areas = self.plain_areas();
            let edge = |far: fn(&PageArea) -> f64| areas.iter().map(far).fold(MARGIN, f64::max) + MARGIN;
            let size = (edge(|area| area.x + area.w).round(), edge(|area| area.y + area.h).round());
            let placed: Vec<(usize, PageArea)> = areas.into_iter().enumerate().collect();
            return self.picture(&placed, [0.0, 0.0, size.0, size.1], scale, max);
        };
        let shown = self.place_of(&id)?;
        let page_size = self.doc().and_then(|doc| doc.info.pages.get(shown.page)).map(|page| (f64::from(page.width), f64::from(page.height)));
        let (w, h) = page_size.ok_or_else(|| format!("{RENDER}: {id:?} names no page there is"))?;
        let whole = [0.0, 0.0, w, h];
        let mut off_page = false;
        let window = match shown.frame {
            None => whole,
            Some([left, top, right, bottom]) => {
                off_page = right <= 0.0 || bottom <= 0.0 || left >= w || top >= h;
                if off_page {
                    around(whole, [left, top, right, bottom])
                } else {
                    [(left - AROUND).max(0.0), (top - AROUND).max(0.0), (right + AROUND).min(w), (bottom + AROUND).min(h)]
                }
            }
        };
        let placed = [(shown.page, PageArea { x: 0.0, y: 0.0, w, h, turns: 0 })];
        let mut answer = self.picture(&placed, window, scale, max)?;
        if let Some(out) = answer.as_object_mut() {
            if let Some(view) = self.objects().pages.get(shown.page) {
                out.insert("page".into(), json!(projection::page_tool_id(&view.id)));
            }
            let [left, top, right, bottom] = window.map(|v| (v * 100.0).round() / 100.0);
            out.insert("area".into(), json!({ "x": left, "y": top, "width": right - left, "height": bottom - top }));
            if off_page {
                out.insert("offPage".into(), json!(true));
            }
        }
        Ok(answer)
    }

    /// Where the pages lie, one a row and unturned, whatever the editor's view shows.
    fn plain_areas(&self) -> Vec<PageArea> {
        let sizes: Vec<(f64, f64)> =
            self.doc().map(|doc| doc.info.pages.iter().map(|page| (f64::from(page.width), f64::from(page.height))).collect()).unwrap_or_default();
        layout::arrange(layout::Layout::default(), &sizes, 0)
    }

    /// The part `window` (left, top, right, bottom) of the canvas `placed` lays pages on, at
    /// `scale` or as much as `max` pixels on the longer side allow.
    fn picture(&self, placed: &[(usize, PageArea)], window: [f64; 4], scale: f64, max: u32) -> Result<Value, String> {
        let [left, top, right, bottom] = window;
        let (w, h) = ((right - left).max(1.0), (bottom - top).max(1.0));
        let scale = scale.min(f64::from(max) / w.max(h));
        let pixels = |side: f64| ((side * scale).round() as u32).clamp(1, max);
        let (width, height) = (pixels(w), pixels(h));
        let drawn = self.compose_pages(placed, PASTEBOARD, (left, top), scale, (width, height))?;
        let png = kition_pdf_engine::export::encode_png(width, height, &drawn)?;
        let mut out = Map::new();
        out.insert("png".into(), json!(base64::engine::general_purpose::STANDARD.encode(png)));
        out.insert("pixelWidth".into(), json!(width));
        out.insert("pixelHeight".into(), json!(height));
        out.insert("scale".into(), json!(scale));
        Ok(Value::Object(out))
    }
}

/// The one id a target names: its object, else its page.
fn target_id(target: &Map<String, Value>) -> Result<String, String> {
    let text = |key: &str| match target.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(id)) => Ok(Some(id.clone())),
        Some(other) => Err(format!("{RENDER}: `target.{key}` is an id (\"page:…\"), not {other}")),
    };
    let (id, object, part) = (text("id")?, text("objectId")?, text("part")?);
    if let (Some(id), Some(object)) = (&id, &object)
        && id != object
    {
        return Err(format!("{RENDER}: `target` names two objects, {id:?} and {object:?}: give one"));
    }
    id.or(object).or(part).ok_or_else(|| format!("{RENDER}: `target` names nothing: give `id`, a page's or an object's, as the reads give it"))
}
