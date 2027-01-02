//! Edit a PDF ▸ Add content tools: add text and images as page content, list what was added,
//! move/resize/retype/restyle it, delete it. Geometry is in points from the top-left of the
//! displayed page (y down), like every other tool.

use kition_pdf_engine::{Added, AddedContent, AddedImage, AddedText, Edit, FontFamily, TextAlign};
use serde_json::{Value, json};

use crate::{Args, Automation, Result, ToolError, failed};

fn bad(m: impl Into<String>) -> ToolError {
    ToolError::InvalidArgs(m.into())
}

/// Top-left view rect [x0 y0 x1 y1] ↔ display space [x0 y0 x1 y1] (y up).
fn to_display(r: [f64; 4], ph: f64) -> [f64; 4] {
    [r[0].min(r[2]), ph - r[1].max(r[3]), r[0].max(r[2]), ph - r[1].min(r[3])]
}

fn to_view(r: [f64; 4], ph: f64) -> [f64; 4] {
    [r[0], ph - r[3], r[2], ph - r[1]]
}

/// Whether the host lent a font of the family `name`.
fn lent(name: &str) -> bool {
    kition_pdf_fonts::lent_fonts().find(name, 400, false).is_some()
}

/// Apply the style arguments to `t`.
fn style(a: &Args, t: &mut AddedText) -> Result<()> {
    if let Some(s) = a.opt_num("fontSize")? {
        t.size = s;
    }
    if let Some(f) = a.opt_str("fontFamily")? {
        let standard = match f {
            "helvetica" => Some(FontFamily::Helvetica),
            "times" => Some(FontFamily::Times),
            "courier" => Some(FontFamily::Courier),
            _ => None,
        };
        match standard {
            Some(family) => {
                t.family = family;
                t.face = None;
            }
            // A document face (kition-resources, or one the host added) by its family name, or one the
            // host lent by any of its names: the name given is kept, which the host knows it by.
            None if lent(f) => t.face = Some(f.trim().to_owned()),
            None => match kition_pdf_fonts::document_font(f, false, false) {
                Some(face) => t.face = Some(face.family.to_owned()),
                None => {
                    let mut known: Vec<&str> = kition_pdf_fonts::document_fonts().iter().map(|face| face.family).collect();
                    known.dedup();
                    let known: String = known.iter().map(|k| format!(", {k}")).collect();
                    let fonts = kition_pdf_fonts::lent_fonts();
                    return Err(bad(if fonts.can_lend(f) {
                        format!(
                            "fontFamily: the font {f:?} is installed but could not be read; call again, or use one of helvetica, times, courier{known}"
                        )
                    } else if fonts.lendable().is_empty() {
                        format!("fontFamily: unknown font family {f:?}; use one of helvetica, times, courier{known}")
                    } else {
                        format!(
                            "fontFamily: unknown font family {f:?}; use one of helvetica, times, courier{known}, or a font installed on this computer"
                        )
                    }));
                }
            },
        }
    }
    if let Some(b) = a.opt_bool("bold")? {
        t.bold = b;
    }
    if let Some(i) = a.opt_bool("italic")? {
        t.italic = i;
    }
    if let Some(c) = a.rgb_color("color")? {
        t.color = c;
    }
    if let Some(al) = a.opt_str("align")? {
        t.align = match al {
            "left" => TextAlign::Left,
            "center" => TextAlign::Center,
            "right" => TextAlign::Right,
            "justify" => TextAlign::Justify,
            other => return Err(bad(format!("align: got {other:?}; use one of left, center, right, justify"))),
        };
    }
    Ok(())
}

impl Automation {
    pub(crate) fn content_list(&self, a: &Args) -> Result<Value> {
        let doc = self.read_doc(a)?;
        let mut per_page: std::collections::HashMap<usize, usize> = Default::default();
        let items: Vec<Value> = doc
            .added
            .iter()
            .map(|it| {
                let index = per_page.entry(it.page).or_default();
                let ph = doc.info.pages[it.page].height as f64;
                let mut v = json!({ "page": it.page + 1, "index": *index + 1 });
                if let Some(rect) = it.rect() {
                    v["frame"] = json!(crate::xywh_rounded(to_view(rect, ph)));
                }
                *index += 1;
                match &it.content {
                    AddedContent::Text(t) => {
                        v["kind"] = json!("text");
                        v["text"] = json!(t.text);
                        v["fontFamily"] = json!(t.face.as_deref().unwrap_or(t.family.label()));
                        v["fontSize"] = json!(t.size);
                        v["bold"] = json!(t.bold);
                        v["italic"] = json!(t.italic);
                    }
                    AddedContent::Image(i) => {
                        v["kind"] = json!("image");
                        // How it is turned is told on the page as shown, like its frame.
                        if it.turn.is_some() {
                            v["rotation"] = json!((360 - u32::from(i.rotation) * 90) % 360);
                            v["flipH"] = json!(i.flip_h);
                            v["flipV"] = json!(i.flip_v);
                        }
                    }
                }
                v
            })
            .collect();
        Ok(json!({ "count": items.len(), "items": items }))
    }

    pub(crate) fn page_add_text(&mut self, a: &Args) -> Result<Value> {
        let page = self.page(a)?;
        let ph = self.doc(a)?.info.pages[page].height as f64;
        let rect = match (a.frame("frame")?, a.get("at")) {
            (Some(r), _) => to_display(r, ph),
            (None, Some(v)) => {
                let p: Vec<f64> = v.as_array().map(|x| x.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
                let [x, y]: [f64; 2] = p.try_into().map_err(|_| bad("at must be [x, y]"))?;
                let w = a.opt_num("width")?.unwrap_or(200.0);
                [x, ph - y - 20.0, x + w, ph - y]
            }
            (None, None) => return Err(bad("pass at [x, y] (the text's top-left) or frame")),
        };
        let mut t = AddedText { rect, text: a.str("text")?.to_string(), ..AddedText::default() };
        style(a, &mut t)?;
        let mut out = self.apply(a, Edit::AddText { page, text: t })?;
        out["index"] = json!(self.doc(a)?.added.iter().filter(|x| x.page == page).count());
        Ok(out)
    }

    pub(crate) fn page_add_image(&mut self, a: &Args) -> Result<Value> {
        let page = self.page(a)?;
        let ph = self.doc(a)?.info.pages[page].height as f64;
        let path = self.resolve(a.str("path")?, false)?;
        let bytes = crate::read_file(&path)?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let rect = a.frame("frame")?.map(|r| to_display(r, ph));
        let mut out = self.apply(a, Edit::AddImage { page, rect, name, bytes: std::sync::Arc::new(bytes) })?;
        let doc = self.doc(a)?;
        let mine: Vec<_> = doc.added.iter().filter(|x| x.page == page).collect();
        out["index"] = json!(mine.len());
        out["frame"] = json!(mine.last().and_then(|x| x.rect()).map(|rect| crate::xywh_rounded(to_view(rect, ph))));
        Ok(out)
    }

    fn item(&self, a: &Args) -> Result<(usize, usize, Added, f64)> {
        let page = self.page(a)?;
        let doc = self.doc(a)?;
        let index = a.int("index")?;
        let ph = doc.info.pages[page].height as f64;
        let it = doc
            .added
            .iter()
            .filter(|x| x.page == page)
            .nth((index - 1).max(0) as usize)
            .filter(|_| index >= 1)
            .ok_or_else(|| failed(format!("page {} has no added item {index} (see content.list)", page + 1)))?;
        Ok((page, index as usize - 1, it.clone(), ph))
    }

    pub(crate) fn content_update(&mut self, a: &Args) -> Result<Value> {
        let (page, index, item, ph) = self.item(a)?;
        let listed = item.rect().map(|rect| crate::xywh_rounded(to_view(rect, ph)));
        let mut content = match a.frame("frame")? {
            // A frame as content.list tells it is where the item is.
            Some(frame) if listed != Some(crate::xywh_rounded(frame)) => item.with_rect(to_display(frame, ph)).map_err(failed)?,
            _ => item.content,
        };
        match &mut content {
            AddedContent::Text(t) => {
                if let Some(s) = a.opt_str("text")? {
                    t.text = s.to_string();
                }
                style(a, t)?;
                if ["rotation", "flipH", "flipV", "crop", "image"].iter().any(|k| a.get(k).is_some()) {
                    return Err(bad("rotation, flipH, flipV, crop and image apply to images"));
                }
            }
            AddedContent::Image(i) => {
                if ["text", "fontFamily", "fontSize", "bold", "italic", "color", "align"].iter().any(|k| a.get(k).is_some()) {
                    return Err(bad("text, fontFamily, fontSize, bold, italic, color and align apply to text; this item is an image"));
                }
                // `rotation` is how far the image is turned, clockwise (as content.list reads it); the
                // item keeps quarter turns counter-clockwise.
                if let Some(deg) = a.opt_int("rotation")? {
                    if !matches!(deg, 0 | 90 | 180 | 270) {
                        return Err(bad(format!("rotation: got {deg}; use 0, 90, 180 or 270 (degrees, clockwise)")));
                    }
                    i.rotation = ((360 - deg) % 360 / 90) as u8;
                }
                // Whether the image is mirrored, as content.list reads it (a state, not a toggle).
                if let Some(flip) = a.opt_bool("flipH")? {
                    i.flip_h = flip;
                }
                if let Some(flip) = a.opt_bool("flipV")? {
                    i.flip_v = flip;
                }
                if let Some([left, top, right, bottom]) = a.sides("crop")? {
                    let c = [left, bottom, right, top];
                    if !c.iter().all(|v| (0.0..=AddedImage::MOST_CROPPED).contains(v)) {
                        return Err(bad(format!(
                            "crop: got left {left}, top {top}, right {right}, bottom {bottom}; each is a share of the picture from 0 to {}",
                            AddedImage::MOST_CROPPED
                        )));
                    }
                    i.crop = c;
                }
                if let Some(p) = a.opt_str("image")? {
                    let path = self.resolve(p, false)?;
                    let bytes = crate::read_file(&path)?;
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    // Box and transforms first, then the new picture.
                    self.apply(a, Edit::UpdateContent { page, index, content: content.clone() })?;
                    return self.apply(a, Edit::ReplaceImage { page, index, name, bytes: std::sync::Arc::new(bytes) });
                }
            }
        }
        self.apply(a, Edit::UpdateContent { page, index, content })
    }

    pub(crate) fn content_delete(&mut self, a: &Args) -> Result<Value> {
        let (page, index, _, _) = self.item(a)?;
        self.apply(a, Edit::DeleteContent { page, index })
    }
}

impl Automation {
    /// One mixed inventory, with exact source references and the current document generation.
    pub(crate) fn object_list(&self, a: &Args) -> Result<Value> {
        let page = self.page(a)?;
        let doc = self.doc(a)?;
        let info = doc.info.pages.get(page).ok_or_else(|| bad("the page no longer exists"))?;
        let objects = doc.editable_objects(page).map_err(failed)?;
        let items = objects
            .iter()
            .map(|o| {
                let rect = crate::comments::rect_to_view(info, o.rect.map(|v| v as f32));
                json!({"kind":o.target.kind.as_str(),"index":o.target.index.saturating_add(1),"contentKind":o.content_kind,
                "area":crate::xywh_f32(rect),"text":o.text})
            })
            .collect::<Vec<_>>();
        Ok(json!({"page":page+1,"generation":doc.edit_generation(),"count":items.len(),"objects":items}))
    }

    pub(crate) fn object_move(&mut self, a: &Args) -> Result<Value> {
        use kition_pdf_engine::{MAX_MOVE_OBJECTS, ObjectKind, ObjectTarget};
        let page = self.page(a)?;
        let rows = a
            .get("objects")
            .and_then(Value::as_array)
            .filter(|r| !r.is_empty() && r.len() <= MAX_MOVE_OBJECTS)
            .ok_or_else(|| bad("objects must contain 1–1000 references from object.list"))?;
        let mut targets = Vec::with_capacity(rows.len());
        for row in rows {
            let row = row.as_object().ok_or_else(|| bad("each object must contain kind and index"))?;
            if row.keys().any(|k| k != "kind" && k != "index") {
                return Err(bad("an object reference accepts only kind and index"));
            }
            let kind = match row.get("kind").and_then(Value::as_str) {
                Some("added") => ObjectKind::Added,
                Some("text") => ObjectKind::Text,
                Some("image") => ObjectKind::Image,
                _ => return Err(bad("object kind must be added, text or image (see object.list)")),
            };
            let index = row
                .get("index")
                .and_then(Value::as_u64)
                .and_then(|i| i.checked_sub(1))
                .and_then(|i| usize::try_from(i).ok())
                .ok_or_else(|| bad("object index must be a positive integer from object.list"))?;
            targets.push(ObjectTarget { kind, index });
        }
        let delta = a
            .get("offset")
            .and_then(Value::as_array)
            .filter(|v| v.len() == 2)
            .and_then(|v| Some([v.first()?.as_f64()?, v.get(1)?.as_f64()?]))
            .filter(|v| v.iter().all(|n| n.is_finite() && n.abs() <= 1e9))
            .ok_or_else(|| bad("offset must contain two finite numbers [dx, dy] in displayed points"))?;
        let doc = self.doc(a)?;
        if let Some(g) = a.get("generation") {
            let g = g.as_u64().ok_or_else(|| bad("generation must be a non-negative integer from object.list"))?;
            if g != doc.edit_generation() {
                return Err(failed("the document changed; call object.list again before moving"));
            }
        }
        let offset = doc.object_move_offset(page, delta).map_err(failed)?;
        let count = targets.len();
        let mut result = self.apply(a, Edit::MoveObjects { page, objects: targets, offset })?;
        result["moved"] = json!(count);
        Ok(result)
    }
}
