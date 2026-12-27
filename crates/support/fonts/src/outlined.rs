//! Text a WinAnsi font can't draw (Chinese in a Helvetica field or text box, say), drawn from the
//! document faces (the built-in kition-resources faces and the ones the host added) as Type 3 glyphs of
//! their outlines, so a generated appearance carries only the glyphs it shows. Form-field and
//! comment (text box, measurement, stamp) appearances share it, and so do header, footer,
//! watermark and redaction text on pages; a character no face has stays with the host font (WinAnsi
//! writes it as `?`, [`Outlined::missing`]), unless the caller refuses it ([`Outlined::undrawn`]).

use std::collections::{HashMap, HashSet};

use kition_pdf_cos::{Dict, Document, Object};

use crate::type3::n;
use crate::{DocumentFace, GlyphOutline, TYPE3_GLYPHS, face_for, is_japanese, literal, type3_font, win_ansi_encodable};

/// The characters of some texts that come from document faces, and the Type 3 fonts they go in.
#[derive(Default)]
pub struct Outlined {
    fonts: Vec<OutlinedFont>,
    /// Each outlined character: its font (an index into `fonts`) and its code there.
    codes: HashMap<char, (usize, u8)>,
    glyphs: HashMap<char, GlyphOutline>,
}

struct OutlinedFont {
    face: DocumentFace,
    chars: Vec<char>,
    name: String,
}

/// The font beside the outlined ones (Helvetica, or a form field's own WinAnsi font): its resource
/// name, how it writes text and how wide text is in it.
pub struct HostFont<'a> {
    pub name: &'a str,
    pub encode: &'a dyn Fn(&str) -> Vec<u8>,
    pub measure: &'a dyn Fn(&str, f64) -> f64,
}

/// The most different characters one appearance draws from document faces.
const MAX_OUTLINED: usize = 2048;

/// Text of a script whose letters join, stack or run right to left (Hebrew, Arabic and the scripts of
/// South and South-East Asia): one glyph after another from the left does not write it.
pub fn needs_shaping(c: char) -> bool {
    matches!(u32::from(c), 0x0590..=0x109F | 0x1780..=0x17FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFC)
}

impl Outlined {
    /// What `texts` need from the document faces, beside a WinAnsi-encoded host font whose
    /// resource name is `taken` (the Type 3 fonts are named `KPT0`, `KPT1`, … and never `taken`).
    pub fn plan(texts: &[&str], taken: &str) -> Self {
        let mut out = Self::default();
        let japanese = texts.iter().any(|t| is_japanese(t));
        for c in texts.iter().flat_map(|t| t.chars()) {
            if win_ansi_encodable(c) || c.is_control() || out.codes.contains_key(&c) || out.glyphs.len() >= MAX_OUTLINED {
                continue;
            }
            let Some(face) = face_for(c, japanese) else { continue };
            let Ok(glyph) = face.glyph(c) else { continue };
            let index = match out.fonts.iter().position(|f| f.face == face && f.chars.len() < TYPE3_GLYPHS) {
                Some(i) => i,
                None => {
                    let mut name = format!("KPT{}", out.fonts.len());
                    while name == taken {
                        name.push('x');
                    }
                    out.fonts.push(OutlinedFont { face, chars: Vec::new(), name });
                    out.fonts.len() - 1
                }
            };
            let Some(font) = out.fonts.get_mut(index) else { continue };
            font.chars.push(c);
            let code = u8::try_from(font.chars.len()).unwrap_or(u8::MAX);
            out.codes.insert(c, (index, code));
            out.glyphs.insert(c, glyph);
        }
        out
    }

    /// The characters of `text` that show as `?`: neither a WinAnsi host font nor a document face has
    /// them.
    pub fn missing<'t>(&'t self, text: &'t str) -> impl Iterator<Item = char> + 't {
        text.chars().filter(|c| !win_ansi_encodable(*c) && !self.codes.contains_key(c))
    }

    /// The first character of `texts` that can't be written right: neither a WinAnsi host font nor a
    /// document face has it (it would show as `?`), or its script needs shaping. For text that goes
    /// on pages, which is refused rather than written wrong.
    pub fn undrawn(&self, texts: &[&str]) -> Option<char> {
        texts.iter().flat_map(|t| t.chars()).find(|c| !win_ansi_encodable(*c) && (needs_shaping(*c) || !self.codes.contains_key(c)))
    }

    /// Nothing is outlined: the host font draws everything.
    pub fn is_empty(&self) -> bool {
        self.codes.is_empty()
    }

    /// The width of `text` at `size`: outlined characters by their glyphs, the rest by `host`.
    pub fn width(&self, text: &str, size: f64, host: impl Fn(&str, f64) -> f64) -> f64 {
        if self.is_empty() {
            return host(text, size);
        }
        let mut buf = [0u8; 4];
        text.chars().map(|c| self.glyphs.get(&c).map_or_else(|| host(c.encode_utf8(&mut buf), size), |g| g.width * size)).sum()
    }

    /// `text` in runs of one font each: `None` for the host font, else the outlined font's index.
    fn runs<'t>(&self, text: &'t str) -> Vec<(Option<usize>, &'t str)> {
        let mut out: Vec<(Option<usize>, &'t str)> = Vec::new();
        let mut start = 0;
        let mut current: Option<Option<usize>> = None;
        for (at, c) in text.char_indices() {
            let font = self.codes.get(&c).map(|(i, _)| *i);
            if current.is_some_and(|f| f != font) {
                out.push((current.flatten(), text.get(start..at).unwrap_or_default()));
                start = at;
            }
            current = Some(font);
        }
        if let Some(font) = current {
            out.push((font, text.get(start..).unwrap_or_default()));
        }
        out
    }

    /// Show `text` at (`x`, `y`) at `size` inside `BT … ET`: each run in its own font (the host
    /// font's runs as `host` writes them), the pen moved on by each run's width.
    pub fn show(&self, out: &mut Vec<u8>, (x, y): (f64, f64), text: &str, size: f64, host: &HostFont<'_>) {
        let mut pen = x;
        for (font, run) in self.runs(text) {
            let name = font.and_then(|i| self.fonts.get(i)).map_or(host.name, |f| f.name.as_str());
            out.extend(format!("/{name} {} Tf 1 0 0 1 {} {} Tm ", n(size), n(pen), n(y)).bytes());
            let bytes: Vec<u8> = match font {
                None => (host.encode)(run),
                Some(_) => run.chars().filter_map(|c| self.codes.get(&c).map(|(_, code)| *code)).collect(),
            };
            out.extend(literal(&bytes));
            out.extend_from_slice(b" Tj\n");
            pen += self.width(run, size, host.measure);
        }
    }

    /// The fonts as Type 3 fonts in `doc`, set in `fonts` under their names.
    pub fn write(&self, doc: &mut Document, fonts: &mut Dict) {
        for font in &self.fonts {
            let r = type3_font(doc, &font.face, &font.chars, |c| self.glyphs.get(&c));
            fonts.set(font.name.clone().into_bytes(), Object::Ref(r));
        }
    }

    /// The fonts as Type 3 fonts in `doc`, once for all the pages that show them: their names are
    /// from then on `PCTf` and the font's object number, and none of `taken`, the names of the fonts
    /// those pages have.
    pub fn write_for_pages(&mut self, doc: &mut Document, taken: &HashSet<Vec<u8>>) -> Dict {
        let mut fonts = Dict::new();
        for font in &mut self.fonts {
            let r = type3_font(doc, &font.face, &font.chars, |c| self.glyphs.get(&c));
            // Object numbers alone don't do: a full save renumbers objects but keeps resource names.
            font.name = format!("PCTf{}", r.num);
            let mut suffix = 0usize;
            while taken.contains(font.name.as_bytes()) || fonts.contains(font.name.as_bytes()) {
                suffix = suffix.saturating_add(1);
                font.name = format!("PCTf{}_{suffix}", r.num);
            }
            fonts.set(font.name.clone().into_bytes(), Object::Ref(r));
        }
        fonts
    }
}
