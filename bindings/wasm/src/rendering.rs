//! Bounded page tiles and exact reduction of the integer 1:1 canvas.

use super::*;

const TILE_SIDE: u32 = 1024;
/// A zoomed page up to this side (the renderer's limit) and [`MAX_WHOLE_PIXELS`] is drawn whole
/// and cut into tiles.
const WHOLE_SIDE: u32 = 4096;
const MAX_WHOLE_PIXELS: u64 = 16 * 1024 * 1024;
const SOURCE_SIDE: u32 = 512;
const REDUCTION_ROWS: u32 = 16;
// These cap work for one entire SDK call, including all pages and reduction chunks.
const MAX_SAMPLES: u64 = 64_000_000;
const MAX_REQUESTS: u32 = 4096;
const MAX_FULL_PIXELS: u64 = 16 * 1024 * 1024;
// Beyond this, f32 renderer offsets cannot represent every integer pixel.
const MAX_EXACT_OFFSET: u64 = 1 << 24;

fn work_error() -> String {
    "PDF view exceeds rendering work budget. Retry with a smaller area or zoom in; pending edits are retained.".into()
}

#[derive(Default)]
struct Work {
    pixels: u64,
    requests: u32,
}

impl Work {
    fn charge(&mut self, width: u32, height: u32) -> Result<(), String> {
        self.pixels = self.pixels.saturating_add(u64::from(width) * u64::from(height));
        self.requests = self.requests.saturating_add(1);
        if self.pixels > MAX_SAMPLES || self.requests > MAX_REQUESTS {
            return Err(work_error());
        }
        Ok(())
    }
}

fn filled_frame(width: u32, height: u32, color: [u8; 4]) -> Result<Vec<u8>, String> {
    let count = (width as usize).checked_mul(height as usize).ok_or_else(work_error)?;
    let bytes = count.checked_mul(4).ok_or_else(work_error)?;
    let mut out = Vec::new();
    out.try_reserve_exact(bytes).map_err(|_| "Could not allocate the PDF view. Retry with a smaller area.".to_owned())?;
    for _ in 0..count {
        out.extend_from_slice(&color);
    }
    Ok(out)
}

fn render_tile(renderer: &mut Renderer, index: usize, scale: f32, tile: Tile, work: &mut Work) -> Result<RenderedPage, String> {
    work.charge(tile.w, tile.h)?;
    render_tile_uncharged(renderer, index, scale, tile)
}

/// A tile whose work the caller charged.
fn render_tile_uncharged(renderer: &mut Renderer, index: usize, scale: f32, tile: Tile) -> Result<RenderedPage, String> {
    if u64::from(tile.x) + u64::from(tile.w) > MAX_EXACT_OFFSET || u64::from(tile.y) + u64::from(tile.h) > MAX_EXACT_OFFSET {
        return Err(format!(
            "PDF page {} tile coordinates exceed exact renderer precision. Retry at a lower zoom or nearer the page origin.",
            index + 1
        ));
    }
    #[cfg(feature = "cache-diagnostics")]
    diagnostics::tile_request();
    let page = renderer.pages.render(RenderRequest { page: index, kind: RequestKind::Pixels, tile: Some(tile), scale, tag: 0 });
    check_rendered_page(&page)?;
    if (page.width, page.height) != (tile.w, tile.h) {
        return Err(format!("PDF page {} returned an incomplete tile. Retry with a smaller area.", index + 1));
    }
    Ok(page)
}

/// Copies the `w` × `h` part at (`sx`, `sy`) of a premultiplied tile over `out` (`width` wide) at
/// (`x`, `y`).
#[allow(clippy::too_many_arguments)]
fn blit_part(out: &mut [u8], width: u32, tile: &PageImage, sx: u32, sy: u32, w: u32, h: u32, x: u32, y: u32) {
    let len = w as usize * 4;
    for row in 0..h as usize {
        let from = ((sy as usize + row) * tile.width as usize + sx as usize) * 4;
        let to = ((y as usize + row) * width as usize + x as usize) * 4;
        if let (Some(source), Some(target)) = (tile.pixels.get(from..from + len), out.get_mut(to..to + len)) {
            over(target, source);
        }
    }
}

/// The part of a page's pixel grid (`grid_w` × `grid_h`) that shows the part `u0..u1` × `v0..v1`
/// of the grid turned `turns` quarters clockwise: `(c0, c1, r0, r1)`, columns and rows.
fn turned_window(turns: u8, (grid_w, grid_h): (u32, u32), (u0, u1, v0, v1): (u32, u32, u32, u32)) -> (u32, u32, u32, u32) {
    match turns % 4 {
        1 => (v0, v1, grid_h - u1, grid_h - u0),
        2 => (grid_w - u1, grid_w - u0, grid_h - v1, grid_h - v0),
        3 => (grid_w - v1, grid_w - v0, u0, u1),
        _ => (u0, u1, v0, v1),
    }
}

/// The page pixel (column, row) of a grid `grid_w` × `grid_h` that the turned grid's pixel
/// (`u`, `v`) shows.
fn turned_pixel(turns: u8, (grid_w, grid_h): (u32, u32), u: u32, v: u32) -> (u32, u32) {
    match turns % 4 {
        1 => (v, grid_h - 1 - u),
        2 => (grid_w - 1 - u, grid_h - 1 - v),
        3 => (grid_w - 1 - v, u),
        _ => (u, v),
    }
}

/// Lays the page pixels `window` (`(c0, c1, r0, r1)` of a `grid` that `source` holds from its
/// column `c0`, row `r0`, `source_w` wide) over `out` (`width` wide), turned `turns` quarters
/// clockwise: the turned grid's pixel (`u`, `v`) of `u0..u1` × `v0..v1` goes to frame pixel
/// (`u + gx`, `v + gy`).
#[allow(clippy::too_many_arguments)]
fn turn_over(
    out: &mut [u8],
    width: u32,
    source: &[u8],
    source_w: u32,
    (c0, r0): (u32, u32),
    turns: u8,
    grid: (u32, u32),
    (u0, u1, v0, v1): (u32, u32, u32, u32),
    (gx, gy): (i64, i64),
) {
    for v in v0..v1 {
        let Ok(fy) = usize::try_from(i64::from(v) + gy) else { continue };
        for u in u0..u1 {
            let Ok(fx) = usize::try_from(i64::from(u) + gx) else { continue };
            let (c, r) = turned_pixel(turns, grid, u, v);
            let (Some(sc), Some(sr)) = (c.checked_sub(c0), r.checked_sub(r0)) else { continue };
            let from = (sr as usize * source_w as usize + sc as usize) * 4;
            let to = (fy * width as usize + fx) * 4;
            if let (Some(pixel), Some(target)) = (source.get(from..from + 4), out.get_mut(to..to + 4)) {
                over(target, pixel);
            }
        }
    }
}

/// A transparent premultiplied buffer of `width` × `height` pixels for one page's window.
fn scratch(width: u32, height: u32) -> Result<Vec<u8>, String> {
    filled_frame(width, height, [0; 4])
}

/// What [`draw_window`] draws: page `index` at `scale`, its stamp (`None`: not kept in the tile
/// cache), and the extent of its pixel grid.
struct PageGrid {
    index: usize,
    scale: f64,
    stamp: Option<u64>,
    extent_w: u32,
    extent_h: u32,
}

/// Draws the `w` × `h` pixels at (`ox`, `oy`) of a page's pixel grid over `out` (`width` wide) at
/// (`at_x`, `at_y`), from the page's tiles: kept ones from the cache, a page that fits one
/// renderer call drawn whole once and cut into its tiles.
#[allow(clippy::too_many_arguments)]
fn draw_window(
    renderer: &mut Renderer,
    tiles: &mut crate::tile_cache::TileCache,
    page: &PageGrid,
    (ox, oy, w, h): (u32, u32, u32, u32),
    out: &mut [u8],
    width: u32,
    (at_x, at_y): (u32, u32),
    work: &mut Work,
) -> Result<(), String> {
    let PageGrid { index, scale, stamp, extent_w, extent_h } = *page;
    let (Some(stamp), true) = (stamp, ox + w <= extent_w && oy + h <= extent_h) else {
        for ty in (0..h).step_by(TILE_SIDE as usize) {
            for tx in (0..w).step_by(TILE_SIDE as usize) {
                let tile = Tile { x: ox + tx, y: oy + ty, w: (w - tx).min(TILE_SIDE), h: (h - ty).min(TILE_SIDE) };
                let page = render_tile(renderer, index, scale as f32, tile, work)?;
                blit(out, width, page.rgba.as_ref(), page.width, page.height, at_x + tx, at_y + ty);
            }
        }
        return Ok(());
    };
    let key = |column, row| crate::tile_cache::TileKey { stamp, scale: (scale as f32).to_bits(), column, row };
    let (rows, columns) = (oy / TILE_SIDE..=(oy + h - 1) / TILE_SIDE, ox / TILE_SIDE..=(ox + w - 1) / TILE_SIDE);
    // A page that fits one renderer call is drawn whole, once, and cut into its tiles:
    // one interpretation of its content instead of one per tile (kept for this frame
    // even when the cache cannot keep them).
    let mut cut = Vec::new();
    let missing = rows.clone().any(|row| columns.clone().any(|column| !tiles.contains(key(column, row))));
    if missing && extent_w <= WHOLE_SIDE && extent_h <= WHOLE_SIDE && u64::from(extent_w) * u64::from(extent_h) <= MAX_WHOLE_PIXELS {
        let page = render_tile(renderer, index, scale as f32, Tile { x: 0, y: 0, w: extent_w, h: extent_h }, work)?;
        let words = page.rgba.into_words();
        for row in 0..extent_h.div_ceil(TILE_SIDE) {
            for column in 0..extent_w.div_ceil(TILE_SIDE) {
                let (tx, ty) = (column * TILE_SIDE, row * TILE_SIDE);
                let (tw, th) = ((extent_w - tx).min(TILE_SIDE), (extent_h - ty).min(TILE_SIDE));
                let mut part = Vec::new();
                part.try_reserve_exact(tw as usize * th as usize)
                    .map_err(|_| "Could not allocate the PDF view. Retry with a smaller area.".to_owned())?;
                for line in ty..ty + th {
                    let from = line as usize * extent_w as usize + tx as usize;
                    part.extend_from_slice(words.get(from..from + tw as usize).ok_or("PDF renderer returned an incomplete page. Retry the view.")?);
                }
                let image = Arc::new(PageImage::new(part.into(), tw, th));
                tiles.insert(key(column, row), image.clone());
                if rows.contains(&row) && columns.contains(&column) {
                    cut.push((key(column, row), image));
                }
            }
        }
    }
    for row in rows.clone() {
        for column in columns.clone() {
            let (tx, ty) = (column * TILE_SIDE, row * TILE_SIDE);
            let tile = Tile { x: tx, y: ty, w: (extent_w - tx).min(TILE_SIDE), h: (extent_h - ty).min(TILE_SIDE) };
            // The part of the tile this window shows.
            let (x0, y0) = (tx.max(ox), ty.max(oy));
            let (x1, y1) = ((tx + tile.w).min(ox + w), (ty + tile.h).min(oy + h));
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            let key = key(column, row);
            let image = match cut.iter().find(|(made, _)| *made == key).map(|(_, image)| image.clone()).or_else(|| tiles.get(key)) {
                Some(image) => image,
                None => {
                    work.charge(x1 - x0, y1 - y0)?;
                    let page = render_tile_uncharged(renderer, index, scale as f32, tile)?;
                    let image = Arc::new(PageImage::new(page.rgba, page.width, page.height));
                    tiles.insert(key, image.clone());
                    image
                }
            };
            blit_part(out, width, &image, x0 - tx, y0 - ty, x1 - x0, y1 - y0, at_x + (x0 - ox), at_y + (y0 - oy));
        }
    }
    Ok(())
}

/// Page `index`'s 1:1 image (about `width` × `height`, charged before it is drawn), from the
/// renderer's cache or drawn now (and kept).
fn full_page(renderer: &mut Renderer, index: usize, (width, height): (u32, u32), work: &mut Work) -> Result<Arc<PageImage>, String> {
    if let Some(page) = renderer.full.get(index) {
        return Ok(page);
    }
    work.charge(width, height)?;
    #[cfg(feature = "cache-diagnostics")]
    diagnostics::full_render_request();
    let rendered = renderer.pages.render(RenderRequest { page: index, kind: RequestKind::Pixels, tile: None, scale: 1.0, tag: 0 });
    check_rendered_page(&rendered)?;
    let page = Arc::new(PageImage::new(rendered.rgba, rendered.width, rendered.height));
    renderer.full.insert(index, page.clone());
    Ok(page)
}

impl PdfDocument {
    /// Premultiplied canvas at vector scale. Each page is drawn from tiles on a fixed grid of its
    /// own pixels at this scale ([`TILE_SIDE`] square, clipped to the page), kept by the page's
    /// stamp ([`crate::tile_cache`]): scrolling back, or repainting after another page changed,
    /// takes them from the cache. A tile never exceeds the renderer's 4096-pixel limit. A view
    /// turned by [`crate::view`] draws the page's own window under the frame and turns it in, so
    /// the tiles are the same whichever way the view is turned.
    pub(super) fn compose(&self, x: f64, y: f64, scale: f64, width: u32, height: u32) -> Result<Vec<u8>, String> {
        if !scale.is_finite() || !(0.01..=400.0).contains(&scale) {
            return Err("PDF zoom exceeds renderer limits. Retry at a zoom between 0.01 and 400.".into());
        }
        let pages: Vec<(usize, crate::PageArea)> = self.areas().into_iter().enumerate().collect();
        self.compose_pages(&pages, self.pasteboard, (x, y), scale, (width, height))
    }

    /// [`Self::compose`] of the pages `placed` (each page's index and where it lies) on `backdrop`.
    pub(super) fn compose_pages(
        &self,
        placed: &[(usize, crate::PageArea)],
        backdrop: [u8; 4],
        (x, y): (f64, f64),
        scale: f64,
        (width, height): (u32, u32),
    ) -> Result<Vec<u8>, String> {
        let mut out = filled_frame(width, height, backdrop)?;
        let mut work = Work::default();
        let stamps = self.stamps();
        let mut tiles = self.paints.tiles.borrow_mut();
        tiles.follow_fonts();
        for (index, area) in placed {
            let index = *index;
            let px0 = ((area.x - x) * scale).floor().max(0.0);
            let py0 = ((area.y - y) * scale).floor().max(0.0);
            let px1 = ((area.x + area.w - x) * scale).ceil().min(f64::from(width));
            let py1 = ((area.y + area.h - y) * scale).ceil().min(f64::from(height));
            if px1 <= px0 || py1 <= py0 {
                continue;
            }
            let origin_x = (px0 + (x - area.x) * scale).max(0.0);
            let origin_y = (py0 + (y - area.y) * scale).max(0.0);
            if origin_x > MAX_EXACT_OFFSET as f64 || origin_y > MAX_EXACT_OFFSET as f64 {
                return Err(format!("PDF page {} tile coordinates exceed exact renderer precision. Retry at a lower zoom.", index + 1));
            }
            // The shown page's pixels this frame shows: `w` × `h` from (`ox`, `oy`), drawn at (`px0`, `py0`).
            let (ox, oy) = (origin_x as u32, origin_y as u32);
            let (w, h) = ((px1 - px0) as u32, (py1 - py0) as u32);
            // The grid ends where the page's pixels can reach at this scale; a window past it (which
            // only float noise makes) draws its tiles directly.
            let extent = |side: f64| (side * scale).ceil().min(MAX_EXACT_OFFSET as f64) as u32 + 2;
            let (page_w, page_h) = area.page_size();
            let page = PageGrid { index, scale, stamp: stamps.get(index).copied(), extent_w: extent(page_w), extent_h: extent(page_h) };
            let turns = area.turns % 4;
            self.with_renderer(|renderer| -> Result<(), String> {
                if turns == 0 {
                    return draw_window(renderer, &mut tiles, &page, (ox, oy, w, h), &mut out, width, (px0 as u32, py0 as u32), &mut work);
                }
                // The page's grid turned: its pixel (u, v) at frame pixel (u + gx, v + gy).
                let grid = ((page_w * scale).ceil().min(MAX_EXACT_OFFSET as f64) as u32, (page_h * scale).ceil().min(MAX_EXACT_OFFSET as f64) as u32);
                let (turned_w, turned_h) = if turns % 2 == 1 { (grid.1, grid.0) } else { grid };
                let (gx, gy) = (px0 as i64 - i64::from(ox), py0 as i64 - i64::from(oy));
                let (u0, v0) = (ox.min(turned_w), oy.min(turned_h));
                let (u1, v1) = ((ox + w).min(turned_w), (oy + h).min(turned_h));
                if u1 <= u0 || v1 <= v0 {
                    return Ok(());
                }
                let (c0, c1, r0, r1) = turned_window(turns, grid, (u0, u1, v0, v1));
                let mut window = scratch(c1 - c0, r1 - r0)?;
                draw_window(renderer, &mut tiles, &page, (c0, r0, c1 - c0, r1 - r0), &mut window, c1 - c0, (0, 0), &mut work)?;
                turn_over(&mut out, width, &window, c1 - c0, (c0, r0), turns, grid, (u0, u1, v0, v1), (gx, gy));
                Ok(())
            })
            .ok_or("PDF document is no longer open")??;
        }
        Ok(out)
    }

    pub(super) fn full(&self, x0: i64, y0: i64, w: u32, h: u32) -> Result<Vec<u8>, String> {
        self.full_with_work(x0, y0, w, h, &mut Work::default())
    }

    fn full_with_work(&self, x0: i64, y0: i64, w: u32, h: u32, work: &mut Work) -> Result<Vec<u8>, String> {
        let mut out = filled_frame(w, h, self.pasteboard)?;
        for (index, area) in self.areas().iter().enumerate() {
            let (sx, sy) = (area.x.round() as i64, area.y.round() as i64);
            let (pw, ph) = (area.w.ceil() as u32, area.h.ceil() as u32);
            let (ox0, oy0) = (sx.max(x0), sy.max(y0));
            let (ox1, oy1) = (
                sx.saturating_add(i64::from(pw)).min(x0.saturating_add(i64::from(w))),
                sy.saturating_add(i64::from(ph)).min(y0.saturating_add(i64::from(h))),
            );
            if ox0 >= ox1 || oy0 >= oy1 {
                continue;
            }
            let turns = area.turns % 4;
            if turns != 0 {
                self.full_turned(index, area, (sx, sy), (ox0, oy0, ox1, oy1), (x0, y0, w), &mut out, work)?;
                continue;
            }
            self.with_renderer(|renderer| -> Result<(), String> {
                // A large page never needs a full-frame scratch allocation, even when the
                // renderer would allow it. Ordinary pages retain the existing LRU path.
                let cacheable = pw <= 8192 && ph <= 8192 && u64::from(pw) * u64::from(ph) <= MAX_FULL_PIXELS;
                if cacheable {
                    let page = full_page(renderer, index, (pw, ph), work)?;
                    for row in oy0..oy1.min(sy.saturating_add(i64::from(page.height))) {
                        let from = (((row - sy) * i64::from(page.width) + (ox0 - sx)) * 4) as usize;
                        let to = (((row - y0) * i64::from(w) + (ox0 - x0)) * 4) as usize;
                        let len = ((ox1.min(sx.saturating_add(i64::from(page.width))) - ox0).max(0) * 4) as usize;
                        if let (Some(source), Some(target)) = (page.pixels.get(from..from + len), out.get_mut(to..to + len)) {
                            over(target, source);
                        }
                    }
                } else {
                    #[cfg(feature = "cache-diagnostics")]
                    diagnostics::large_page_bypass();
                    for row in (oy0..oy1).step_by(TILE_SIDE as usize) {
                        for col in (ox0..ox1).step_by(TILE_SIDE as usize) {
                            let tile = Tile {
                                x: (col - sx) as u32,
                                y: (row - sy) as u32,
                                w: (ox1 - col).min(i64::from(TILE_SIDE)) as u32,
                                h: (oy1 - row).min(i64::from(TILE_SIDE)) as u32,
                            };
                            let page = render_tile(renderer, index, 1.0, tile, work)?;
                            blit(&mut out, w, page.rgba.as_ref(), page.width, page.height, (col - x0) as u32, (row - y0) as u32);
                        }
                    }
                }
                Ok(())
            })
            .ok_or("PDF document is no longer open")??;
        }
        straight(&mut out);
        Ok(out)
    }

    /// [`Self::full_with_work`] for a page the view shows turned: the frame part
    /// `ox0..ox1` × `oy0..oy1` (document pixels) of the page shown from (`sx`, `sy`), from its 1:1
    /// image when it has one (the same image whichever way the view is turned), else from tiles of
    /// the part of the page under it.
    #[allow(clippy::too_many_arguments)]
    fn full_turned(
        &self,
        index: usize,
        area: &crate::PageArea,
        (sx, sy): (i64, i64),
        (ox0, oy0, ox1, oy1): (i64, i64, i64, i64),
        (x0, y0, w): (i64, i64, u32),
        out: &mut [u8],
        work: &mut Work,
    ) -> Result<(), String> {
        let turns = area.turns % 4;
        let (page_w, page_h) = area.page_size();
        let (gw, gh) = (page_w.ceil() as u32, page_h.ceil() as u32);
        let cacheable = gw <= 8192 && gh <= 8192 && u64::from(gw) * u64::from(gh) <= MAX_FULL_PIXELS;
        let gx = sx - x0;
        let gy = sy - y0;
        self.with_renderer(|renderer| -> Result<(), String> {
            let grid = if cacheable {
                let page = full_page(renderer, index, (gw, gh), work)?;
                (page.width, page.height)
            } else {
                (gw, gh)
            };
            let (turned_w, turned_h) = if turns % 2 == 1 { (grid.1, grid.0) } else { grid };
            // The turned grid's part in the frame.
            let clamp = |value: i64, most: u32| value.clamp(0, i64::from(most)) as u32;
            let (u0, u1) = (clamp(ox0 - sx, turned_w), clamp(ox1 - sx, turned_w));
            let (v0, v1) = (clamp(oy0 - sy, turned_h), clamp(oy1 - sy, turned_h));
            if u1 <= u0 || v1 <= v0 {
                return Ok(());
            }
            let window = turned_window(turns, grid, (u0, u1, v0, v1));
            let (c0, c1, r0, r1) = window;
            if cacheable {
                let page = full_page(renderer, index, (gw, gh), work)?;
                turn_over(out, w, &page.pixels, page.width, (0, 0), turns, grid, (u0, u1, v0, v1), (gx, gy));
                return Ok(());
            }
            #[cfg(feature = "cache-diagnostics")]
            diagnostics::large_page_bypass();
            let (cw, rh) = (c1 - c0, r1 - r0);
            let mut part = scratch(cw, rh)?;
            for row in (0..rh).step_by(TILE_SIDE as usize) {
                for col in (0..cw).step_by(TILE_SIDE as usize) {
                    let tile = Tile { x: c0 + col, y: r0 + row, w: (cw - col).min(TILE_SIDE), h: (rh - row).min(TILE_SIDE) };
                    let page = render_tile(renderer, index, 1.0, tile, work)?;
                    blit(&mut part, cw, page.rgba.as_ref(), page.width, page.height, col, row);
                }
            }
            turn_over(out, w, &part, cw, (c0, r0), turns, grid, (u0, u1, v0, v1), (gx, gy));
            Ok(())
        })
        .ok_or("PDF document is no longer open")?
    }

    pub(super) fn reduce_area(&self, x0: i32, y0: i32, x1: i32, y1: i32, width: u32, height: u32) -> Result<Vec<u8>, String> {
        let mut work = Work::default();
        reduce(x0, y0, x1, y1, width, height, |x, y, w, h| self.full_with_work(x, y, w, h, &mut work))
    }
}

/// Match the pinned SDK's integer bins and rounded straight-alpha channel mean exactly.
/// Keep only 16 output rows of sums (at most 4 MiB) and one 512² source tile (1 MiB).
fn reduce(
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    width: u32,
    height: u32,
    mut source: impl FnMut(i64, i64, u32, u32) -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let (width, height) = (width.clamp(1, MAX_RENDER_SIDE), height.clamp(1, MAX_RENDER_SIDE));
    let span_x = i64::from(x1.saturating_sub(x0)).max(1);
    let span_y = i64::from(y1.saturating_sub(y0)).max(1);
    // Repeated samples when upsampling count as work too; neither axis is clamped.
    if (span_x.max(i64::from(width)) as u64).saturating_mul(span_y.max(i64::from(height)) as u64) > MAX_SAMPLES {
        return Err(work_error());
    }
    let edges = |t: u32, span: i64, count: u32| {
        let a = i64::from(t) * span / i64::from(count);
        (a, (i64::from(t + 1) * span / i64::from(count)).max(a + 1))
    };
    // A very skinny source can fit the pixel cap but still require excessive tile
    // setup/interpretation work. Preflight every band, including duplicate upsample bins.
    let columns = (span_x as u64).div_ceil(u64::from(SOURCE_SIDE));
    let mut fetches = 0u64;
    for first_row in (0..height).step_by(REDUCTION_ROWS as usize) {
        let rows = (height - first_row).min(REDUCTION_ROWS);
        let covered = edges(first_row + rows - 1, span_y, height).1 - edges(first_row, span_y, height).0;
        fetches = fetches.saturating_add(columns.saturating_mul((covered as u64).div_ceil(u64::from(SOURCE_SIDE))));
    }
    if fetches > u64::from(MAX_REQUESTS) {
        return Err(work_error());
    }
    let x_bins: Vec<_> = (0..width).map(|col| edges(col, span_x, width)).collect();
    let mut out = filled_frame(width, height, [0; 4])?;
    for first_row in (0..height).step_by(REDUCTION_ROWS as usize) {
        let rows = (height - first_row).min(REDUCTION_ROWS);
        let mut sums = vec![[0u64; 4]; width as usize * rows as usize];
        let sy0 = edges(first_row, span_y, height).0;
        let sy1 = edges(first_row + rows - 1, span_y, height).1;
        for ty in (sy0..sy1).step_by(SOURCE_SIDE as usize) {
            let th = (sy1 - ty).min(i64::from(SOURCE_SIDE)) as u32;
            for tx in (0..span_x).step_by(SOURCE_SIDE as usize) {
                let tw = (span_x - tx).min(i64::from(SOURCE_SIDE)) as u32;
                let pixels = source(i64::from(x0) + tx, i64::from(y0) + ty, tw, th)?;
                for row in 0..rows {
                    let (ay, by) = edges(first_row + row, span_y, height);
                    let (ay, by) = (ay.max(ty), by.min(ty + i64::from(th)));
                    if ay >= by {
                        continue;
                    }
                    let first_col = x_bins.partition_point(|(_, end)| *end <= tx);
                    let last_col = x_bins.partition_point(|(start, _)| *start < tx + i64::from(tw));
                    for col in first_col..last_col {
                        let (ax, bx) = *x_bins.get(col).ok_or_else(work_error)?;
                        let (ax, bx) = (ax.max(tx), bx.min(tx + i64::from(tw)));
                        if ax >= bx {
                            continue;
                        }
                        let Some(sum) = sums.get_mut(row as usize * width as usize + col) else {
                            return Err(work_error());
                        };
                        for sy in ay..by {
                            let from = ((sy - ty) * i64::from(tw) + ax - tx) as usize * 4;
                            let len = (bx - ax) as usize * 4;
                            let samples = pixels.get(from..from + len).ok_or("PDF renderer returned an incomplete source tile. Retry the view.")?;
                            for pixel in samples.as_chunks::<4>().0 {
                                for (total, value) in sum.iter_mut().zip(pixel) {
                                    *total += u64::from(*value);
                                }
                            }
                        }
                    }
                }
            }
        }
        for row in 0..rows {
            let (ay, by) = edges(first_row + row, span_y, height);
            for col in 0..width {
                let (ax, bx) = edges(col, span_x, width);
                let count = ((by - ay) * (bx - ax)) as u64;
                let sum = sums.get(row as usize * width as usize + col as usize).ok_or_else(work_error)?;
                let at = ((first_row + row) as usize * width as usize + col as usize) * 4;
                let target = out.get_mut(at..at + 4).ok_or_else(work_error)?;
                for (target, total) in target.iter_mut().zip(sum) {
                    *target = ((total + count / 2) / count) as u8;
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kition_kit::raster::{self, Frame};

    #[test]
    fn streamed_bins_match_pinned_helper_for_gradients_alpha_and_mixed_ratios() {
        let (w, h) = (1031u32, 539u32);
        let pixels: Vec<u8> = (0..w * h).flat_map(|i| [(i % 256) as u8, (i / 3 % 256) as u8, (i / 7 % 256) as u8, (i / 11 % 256) as u8]).collect();
        let frame = Frame { rgba: &pixels, width: w, height: h };
        for (x0, y0, x1, y1, ow, oh) in [
            (0, 0, 1031, 539, 71, 29),
            (-3, -2, 1036, 544, 113, 57),
            (128, 33, 139, 47, 32, 5),
            (128, 33, 139, 47, 5, 32),
            (100, 20, 101, 21, 17, 19),
            (120, 120, 100, 100, 7, 3),
            (i32::MAX - 2, i32::MAX - 2, i32::MAX, i32::MAX, 3, 2),
        ] {
            let mut peak_pixels = 0;
            let actual = reduce(x0, y0, x1, y1, ow, oh, |x, y, width, height| {
                peak_pixels = peak_pixels.max(width * height);
                let mut tile = Vec::new();
                for row in 0..height {
                    for col in 0..width {
                        let (sx, sy) = (x + i64::from(col), y + i64::from(row));
                        if sx >= 0 && sx < i64::from(w) && sy >= 0 && sy < i64::from(h) {
                            let at = (sy as usize * w as usize + sx as usize) * 4;
                            tile.extend_from_slice(&pixels[at..at + 4]);
                        } else {
                            tile.extend_from_slice(&[0; 4]);
                        }
                    }
                }
                Ok(tile)
            })
            .unwrap();
            assert_eq!(actual, raster::render_area(frame, x0, y0, x1, y1, ow, oh));
            assert!(peak_pixels <= SOURCE_SIDE * SOURCE_SIDE);
        }
    }

    #[test]
    fn excessive_skinny_or_upsampled_views_reject_before_source_fetch() {
        for (x1, y1, w, h) in [(64_000_000, 1, 8192, 1), (1, 64_000_000, 1, 8192), (1, 1, 8192, 8192)] {
            let mut calls = 0;
            let error = reduce(0, 0, x1, y1, w, h, |_, _, _, _| {
                calls += 1;
                Ok(Vec::new())
            })
            .unwrap_err();
            assert!(error.contains("rendering work budget"));
            assert_eq!(calls, 0);
        }
    }
}
