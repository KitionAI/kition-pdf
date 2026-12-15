//! Read the track descriptions of a Screen annotation's embedded rendition.
//! Never execute actions, resolve URLs or extract a file to disk.
use super::{Dictionary, Inspector, Object};

#[derive(Clone, Debug)]
pub struct EmbeddedMedia {
    pub page: usize,
    pub name: String,
    pub mime: String,
    pub duration_ms: Option<u64>,
    /// Encoded width and height in pixels.
    pub video: Option<(u16, u16)>,
    /// Channel count and sample rate in Hz.
    pub audio: Option<(u32, f64)>,
}

impl<'a> Inspector<'a> {
    pub(super) fn embedded_media(&self, page: usize, screen: &'a Dictionary, remaining: &mut usize) -> Option<EmbeddedMedia> {
        let child = |d: &'a Dictionary, key: &[u8]| self.dict(d.get(key).ok()?);
        let action = child(screen, b"A")?;
        if self.name(action, b"S")? != "Rendition" {
            return None;
        }
        let rendition = child(action, b"R")?;
        let clip = child(rendition, b"C")?;
        if self.name(rendition, b"S")? != "MR" || self.name(clip, b"S")? != "MCD" {
            return None;
        }
        let bounded_text = |d: &'a Dictionary, key: &[u8]| {
            let Object::String(raw, _) = self.resolve(d.get(key).ok()?) else { return None };
            if raw.len() > 1024 {
                return None;
            }
            self.text(d, key)
        };
        let mime = bounded_text(clip, b"CT")?.to_ascii_lowercase();
        if !matches!(mime.as_str(), "video/mp4" | "video/quicktime" | "audio/mp4" | "audio/x-m4a") {
            return None;
        }
        let spec = child(clip, b"D")?;
        let embedded = child(spec, b"EF")?;
        let id = embedded.get(b"UF").or_else(|_| embedded.get(b"F")).ok()?.as_reference().ok()?;
        let name = bounded_text(spec, b"UF").or_else(|| bounded_text(spec, b"F"))?;
        let bytes = self.doc.embedded_file(id, *remaining)?;
        *remaining = remaining.checked_sub(bytes.len())?;
        let movie = kition_media_isobmff::read_header(&*bytes).ok()?;
        let video = movie.tracks.iter().filter_map(|t| t.video()).find(|v| v.width > 0 && v.height > 0).map(|v| (v.width, v.height));
        let audio = movie
            .tracks
            .iter()
            .filter_map(|t| t.audio())
            .find(|a| a.channels > 0 && a.sample_rate.is_finite() && a.sample_rate > 0.0)
            .map(|a| (a.channels, a.sample_rate));
        if video.is_none() && audio.is_none() {
            return None;
        }
        let duration_ms = match movie.duration {
            0 | 0xffff_ffff | u64::MAX => None,
            n => n.checked_mul(1000).and_then(|ms| ms.checked_div(u64::from(movie.timescale))),
        };
        Some(EmbeddedMedia { page, name, mime, duration_ms, video, audio })
    }
}
