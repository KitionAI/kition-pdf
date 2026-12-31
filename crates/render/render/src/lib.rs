//! kition-pdf-render — page rasterization and document inspection.
//!
//! **Bootstrap status:** rasterization goes straight through the `hayro` crate (hayro-interpret +
//! vello_cpu). Inspection uses the lazy `cos` reader with a read-only lopdf object adapter and
//! retains `lopdf` loading for compatibility repairs. The renderer and that adapter are to be
//! replaced by `model` and a DisplayList design. The public API is what the engine and UI rely
//! on, so the swap stays internal to this crate.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod inspect;
mod pixels;
mod raster;
mod stand_in;
mod structure;
pub mod text;

pub use inspect::{
    Annotation, Attachment, AttachmentSource, DestView, DocInfo, EmbeddedMedia, Field, FieldKind, FontInfo, Layer, LayerOp, Link, LinkTarget,
    OutlineItem, PageInfo, Xfa, attachment_data, inspect, inspect_with_authenticated_source, pretty_date,
};
pub use pixels::Pixels;
pub use raster::{
    MAX_PIXELS, MAX_SIDE, PageRenderer, RenderConfig, RenderPool, RenderRequest, RenderStats, RenderWarning, RenderedPage, RequestKind, Retiring,
    Tile, add_cjk_font, device_pixels, effective_scale, first_page_has_ink, numbered_character, want_characters, want_stand_ins,
};
pub use stand_in::stand_in;
pub use text::{PageText, TextGlyph};

/// Errors surfaced to the user when a document cannot be opened.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("the file is not a readable PDF: {0}")]
    Invalid(String),
    #[error("the document is protected by a password")]
    NeedsPassword,
    #[error("the password is incorrect")]
    WrongPassword,
    #[error("{0}")]
    Unsupported(String),
}
