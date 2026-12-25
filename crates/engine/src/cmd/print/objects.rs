use super::controls::{self, SheetSlicers};
use super::draw::{Block, PdfMeasure, Xf, draw_prims, rgb_of};
use super::fonts::MONO;
use super::text::wrap_lines;
use super::{Anchor, Baseline, CellRef, Page, Point, RangeRef, Rect, ShapeKind, Sheet, TextDirection, Workbook};
use gridcraft_model::{KeptShown, ObjKind};
use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::rc::Rc;

/// What draws the pictures a print does not read, when the front end has something for it (see [`crate::PictureSource`]).
#[derive(Clone, Default)]
pub struct PrintPictures(pub Option<crate::PictureSource>);

impl std::fmt::Debug for PrintPictures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PrintPictures").field(&self.0.is_some()).finish()
    }
}

/// A decoded picture: RGBA pixels, width, height.
type Decoded = (Vec<u8>, u32, u32);

/// Most bytes of decoded pictures one render memoizes; a picture decoded past it is used once
/// and dropped (and decoded again on the next page that prints it).
const MAX_PIC_CACHE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum PicKey {
    /// A floating picture: sheet index and position in `Sheet::images`.
    Floating(usize, usize),
    /// A cell picture: sheet index, cell and the thumbnail size it is decoded at.
    Cell(usize, CellRef, u32, u32),
    /// A picture a kept object shows: sheet index, kept object and piece index.
    Kept(usize, usize, usize),
}

/// Decoded pictures reused across the pages (and repeated title rows) that print them, so a
/// picture is decoded once per render instead of once per page (#2389).
#[derive(Default)]
pub(super) struct PicCache {
    /// Asked for the pictures that are not read here.
    source: PrintPictures,
    map: std::collections::HashMap<PicKey, Option<Decoded>>,
    /// Bytes of pixels in `map`.
    bytes: u64,
    /// Laid-out charts (with their [`chart_cost`](super::chart_cost)) keyed by (sheet, chart),
    /// rendered once however many pages they touch. Only charts that can still be drawn are kept.
    pub(super) charts: std::collections::HashMap<(usize, usize), (Vec<gridcraft_chart::Prim>, usize)>,
    /// Charts too big for what was left of the budget: never drawn, so not rendered again.
    pub(super) rejected_charts: std::collections::HashSet<(usize, usize)>,
    /// Chart cost units emitted so far. Each page a chart touches gets its own copy in the PDF,
    /// so a workbook-controlled anchor over thousands of pages would multiply them without bound.
    pub(super) chart_prims: usize,
    /// The scales that groups of sparklines share.
    sparklines: gridcraft_chart::SparklineScales,
    /// Each sheet's slicers (their tiles and which have data), read the first time one of them
    /// prints: a slicer's tiles come from its whole column, so they are not read again per page.
    pub(super) slicers: std::collections::HashMap<usize, Rc<SheetSlicers>>,
}

impl PicCache {
    /// An empty one, that asks `source` for the pictures that are not read here.
    pub(super) fn new(source: PrintPictures) -> PicCache {
        PicCache { source, ..PicCache::default() }
    }

    /// The decoded picture for `key`, running `decode` the first time. A failed decode is
    /// remembered too; a decode that does not fit in the cache is returned without being kept.
    fn get(&mut self, key: PicKey, decode: impl FnOnce() -> Option<Decoded>) -> Option<Cow<'_, Decoded>> {
        let slot = match self.map.entry(key) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => {
                let decoded = decode();
                let size = decoded.as_ref().map_or(0, |d| d.0.len() as u64);
                if self.bytes.saturating_add(size) > MAX_PIC_CACHE_BYTES {
                    return decoded.map(Cow::Owned);
                }
                self.bytes = self.bytes.saturating_add(size);
                e.insert(decoded)
            }
        };
        slot.as_ref().map(Cow::Borrowed)
    }

    /// The chart's primitives for one more page, or `None` once they no longer fit
    /// [`MAX_CHART_PRIMS`](super::MAX_CHART_PRIMS). `render` runs at most once per chart; a chart
    /// that doesn't fit is dropped at once and remembered, so its vectors are never retained.
    pub(super) fn chart(&mut self, key: (usize, usize), render: impl FnOnce() -> Vec<gridcraft_chart::Prim>) -> Option<&[gridcraft_chart::Prim]> {
        if self.rejected_charts.contains(&key) {
            return None;
        }
        let (prims, cost) = match self.charts.remove(&key) {
            Some(cached) => cached,
            None => {
                let prims = render();
                let cost = super::chart_cost(&prims);
                (prims, cost)
            }
        };
        if self.chart_prims.saturating_add(cost) > super::MAX_CHART_PRIMS {
            self.rejected_charts.insert(key);
            return None;
        }
        self.chart_prims += cost;
        Some(&self.charts.entry(key).or_insert((prims, cost)).0)
    }
}

/// Whether a picture decoded into at most `max_w`×`max_h` pixels can still be kept by the PDF.
/// The document's image room only shrinks while it is built, so a picture refused here would be
/// refused on every later page too and is not decoded at all.
fn fits(room: u64, max_w: u32, max_h: u32) -> bool {
    u64::from(max_w).saturating_mul(u64::from(max_h)).saturating_mul(4) <= room
}

/// Cell pictures fit the current cell (or merged-cell) rectangle without changing aspect ratio.
/// `at` (sheet index and cell) keys the decode in `pics`.
pub(super) fn draw_cell_picture(pg: &mut Page, pics: &mut PicCache, at: (usize, CellRef), data: &[u8], rect: (f32, f32, f32, f32), k: f32) {
    let (x, y, w, h) = rect;
    let pad = 2.0 * k;
    let (w, h) = ((w - 2.0 * pad).max(0.0), (h - 2.0 * pad).max(0.0));
    if w <= 0.0 || h <= 0.0 || data.len() > 16 * 1024 * 1024 {
        return;
    }
    let Some((iw, ih)) = crate::io::image_size(data) else { return };
    if iw == 0 || ih == 0 || iw > 8192 || ih > 8192 || u64::from(iw) * u64::from(ih) > 16_000_000 {
        return;
    }
    let (tw, th) = (((w / 72.0) * 150.0).ceil().clamp(1.0, 4000.0) as u32, ((h / 72.0) * 150.0).ceil().clamp(1.0, 4000.0) as u32);
    let room = pg.image_room();
    let Some(image) = pics.get(PicKey::Cell(at.0, at.1, tw, th), || decode_cell_picture(data, tw, th, room)) else { return };
    let (px, px_w, px_h) = &*image;
    let fit = (w / iw as f32).min(h / ih as f32);
    let (pw, ph) = (iw as f32 * fit, ih as f32 * fit);
    pg.image_rgba(Rect::new(x + pad + (w - pw) / 2.0, y + pad + (h - ph) / 2.0, pw, ph), px, [*px_w, *px_h]);
}

/// Decodes a cell picture to RGBA scaled to fit `tw`×`th` pixels, unless the PDF has no `room`
/// left for it.
fn decode_cell_picture(data: &[u8], tw: u32, th: u32, room: u64) -> Option<Decoded> {
    if !fits(room, tw, th) {
        return None;
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?.thumbnail(tw, th).to_rgba8();
    let (pw, ph) = (image.width(), image.height());
    Some((image.into_raw(), pw, ph))
}

/// Sheet pixel rectangle of an anchor.
/// Most source lines printed for an equation that has no layout.
pub(super) const MAX_FALLBACK_LINES: usize = 500;

/// The lines of `text` printed in place of an equation that has no layout: those of its first
/// `MAX_SOURCE_BYTES` (a longer source never lays out, and a file can carry megabytes) that fit a
/// frame `h` points tall at `line_h` points per line (at least the first), and never more than
/// [`MAX_FALLBACK_LINES`]. A single `pg.text` call would print every newline as `?`.
pub(super) fn fallback_lines(text: &str, h: f32, line_h: f32) -> impl Iterator<Item = &str> {
    let text = crate::cmd::equation::source_excerpt(text);
    let fit = h / line_h;
    let n = if fit >= MAX_FALLBACK_LINES as f32 {
        MAX_FALLBACK_LINES
    } else if fit >= 1.0 {
        fit as usize
    } else {
        1
    };
    text.lines().take(n)
}

fn anchor_rect(sh: &Sheet, a: &Anchor) -> (f64, f64, f64, f64) {
    (sh.col_left(a.cell.col) + a.dx as f64, sh.row_top(a.cell.row) + a.dy as f64, a.width.max(0.0) as f64, a.height.max(0.0) as f64)
}

/// Decodes an embedded picture to RGBA, downscaled to at most `max_w`×`max_h` pixels, unless the
/// PDF has no `room` left for it.
fn decode_image(data: &[u8], max_w: u32, max_h: u32, room: u64) -> Option<Decoded> {
    let (w, h) = crate::io::image_size(data)?;
    if w == 0 || h == 0 || w as u64 * h as u64 > 60_000_000 || !fits(room, w.min(max_w.max(1)), h.min(max_h.max(1))) {
        return None;
    }
    let img = image::load_from_memory(data).ok()?;
    let img = if img.width() > max_w.max(1) || img.height() > max_h.max(1) { img.thumbnail(max_w.max(1), max_h.max(1)) } else { img };
    let rgba = img.to_rgba8();
    let (pw, ph) = (rgba.width(), rgba.height());
    Some((rgba.into_raw(), pw, ph))
}

/// Draws charts, pictures, shapes and sparklines overlapping the body block of a page.
/// `pics` memoizes decoded pictures for the whole render (one page at a time draws each
/// picture again, but the decode happens once).
pub(super) fn draw_objects(pg: &mut Page, wb: &Workbook, si: usize, sh: &Sheet, b: &Block, pics: &mut PicCache) {
    let block = b.range();
    let (sx0, sy0) = (sh.col_left(block.start.col), sh.row_top(block.start.row));
    let (sx1, sy1) = (sh.col_left(block.end.col.saturating_add(1)), sh.row_top(block.end.row.saturating_add(1)));
    let (bx, by) = (b.xs.first().copied().unwrap_or(0.0), b.ys.first().copied().unwrap_or(0.0));
    let (bw, bh) = (b.xs.last().copied().unwrap_or(bx) - bx, b.ys.last().copied().unwrap_or(by) - by);
    let visible = |r: (f64, f64, f64, f64)| r.2 > 0.0 && r.3 > 0.0 && r.0 < sx1 && r.0 + r.2 > sx0 && r.1 < sy1 && r.1 + r.3 > sy0;
    let place = |r: (f64, f64, f64, f64)| {
        (b.text_x(bx + ((r.0 - sx0) as f32) * b.k, r.2 as f32 * b.k), by + ((r.1 - sy0) as f32) * b.k, r.2 as f32 * b.k, r.3 as f32 * b.k)
    };
    pg.save();
    pg.clip_rect(b.text_x(bx, bw), by, bw, bh);
    draw_sparklines(pg, (wb, si, sh), b, block, &mut pics.sparklines);
    // From back to front, whatever the kind of each. Form controls lie above the others.
    for (o, i) in sh.stacked() {
        match o.kind {
            ObjKind::Image => {
                let Some(im) = sh.images.get(i) else { continue };
                let r = anchor_rect(sh, &im.anchor);
                if visible(r) {
                    draw_picture(pg, pics, PicKey::Floating(si, i), &im.data, place(r));
                }
            }
            ObjKind::Shape | ObjKind::Equation => {
                let Some(shp) = sh.shapes.get(i) else { continue };
                let r = anchor_rect(sh, &shp.anchor);
                if !visible(r) {
                    continue;
                }
                if o.kind == ObjKind::Equation {
                    draw_equation(pg, wb, shp, b, place(r));
                } else {
                    draw_shape(pg, wb, shp, b, place(r));
                }
            }
            // The pieces of a kept object (a group, SmartArt, an OLE object), placed on the sheet.
            ObjKind::Kept => {
                let Some(k) = sh.kept_objects.get(i) else { continue };
                for (pi, shown) in sh.kept_display(k).into_iter().enumerate() {
                    let anchor = match &shown {
                        KeptShown::Image(im) => im.anchor,
                        KeptShown::Shape(shp) => shp.anchor,
                    };
                    let r = anchor_rect(sh, &anchor);
                    if !visible(r) {
                        continue;
                    }
                    match &shown {
                        KeptShown::Image(im) => draw_picture(pg, pics, PicKey::Kept(si, i, pi), &im.data, place(r)),
                        KeptShown::Shape(shp) => draw_shape(pg, wb, shp, b, place(r)),
                    }
                }
            }
            ObjKind::Chart => {
                let Some(ch) = sh.charts.get(i) else { continue };
                let r = anchor_rect(sh, &ch.anchor);
                if !visible(r) {
                    continue;
                }
                let (x, y, _, _) = place(r);
                // As for pictures, each page gets its own copy of the drawing commands.
                let prims = pics.chart((si, i), || {
                    let data = gridcraft_chart::resolve(wb, si, ch);
                    let labels = gridcraft_chart::ChartLabels::of(wb.region);
                    gridcraft_chart::render_with_labels(ch, &data, r.2 as f32, r.3 as f32, &PdfMeasure { fonts: b.fonts.clone() }, &labels)
                });
                if let Some(prims) = prims {
                    draw_prims(pg, prims, Xf { ox: x, oy: y, k: b.k }, &b.fonts);
                }
            }
            ObjKind::Slicer => {
                let Some(sl) = sh.slicers.get(i) else { continue };
                let r = anchor_rect(sh, &sl.anchor);
                if !visible(r) {
                    continue;
                }
                let all = Rc::clone(pics.slicers.entry(si).or_insert_with(|| Rc::new(controls::sheet_slicers(wb, si, sh))));
                controls::draw_slicer(pg, b, sl, &all, place(r));
            }
            // A control with print off is left out, as Excel leaves it off the paper.
            ObjKind::Control => {
                let Some(c) = sh.controls.get(i) else { continue };
                let r = anchor_rect(sh, &c.anchor);
                if c.print && visible(r) {
                    controls::draw_control(pg, b, si, c, place(r));
                }
            }
        }
    }
    pg.restore();
}

/// Draws a picture of the sheet in its place on the page, decoded once for the whole render. One in a format that is
/// not read here is asked for, as a PNG.
fn draw_picture(pg: &mut Page, pics: &mut PicCache, key: PicKey, data: &[u8], (x, y, w, h): (f32, f32, f32, f32)) {
    // About 150 dpi is plenty for print.
    let (mw, mh) = (((w / 72.0) * 150.0).ceil().clamp(1.0, 4000.0) as u32, ((h / 72.0) * 150.0).ceil().clamp(1.0, 4000.0) as u32);
    let room = pg.image_room();
    let source = pics.source.0.clone();
    let drawn = || decode_image(&source?(data, mw.max(mh) as f32)?, mw, mh, room);
    if let Some(decoded) = pics.get(key, || decode_image(data, mw, mh, room).or_else(drawn)) {
        let (px, pw, ph) = &*decoded;
        pg.image_rgba(Rect::new(x, y, w, h), px, [*pw, *ph]);
    }
}

/// Draws an equation in its frame.
fn draw_equation(pg: &mut Page, wb: &Workbook, shp: &gridcraft_model::Shape, b: &Block, (x, y, w, h): (f32, f32, f32, f32)) {
    let ink = rgb_of(shp.line, wb).unwrap_or([0, 0, 0]);
    match shp.math.get(&shp.text) {
        Some(Ok(list)) => crate::cmd::equation::draw_pdf(pg, list, (x, y, w, h), crate::cmd::equation::PADDING * b.k, ink, &b.fonts),
        _ => {
            // No layout (the source does not parse, or the file was past the layout
            // budget): the source, one text run per line, as many as the frame holds.
            let line_h = 12.0 * b.scale;
            // A long line stays inside the frame; this clip nests in the block's.
            pg.save();
            pg.clip_rect(x, y, w, h);
            for (i, line) in fallback_lines(&shp.text, h, line_h).enumerate() {
                pg.text(x + 2.0 * b.k, y + line_h * (i + 1) as f32, 10.0 * b.scale, b.fonts.font(MONO, false, false), ink, line);
            }
            pg.restore();
        }
    }
}

fn draw_sparklines(
    pg: &mut Page,
    (wb, si, sh): (&Workbook, usize, &Sheet),
    b: &Block,
    block: RangeRef,
    scales: &mut gridcraft_chart::SparklineScales,
) {
    for sp in &sh.sparklines {
        if !block.contains(sp.cell) {
            continue;
        }
        let data = gridcraft_chart::resolve_sparkline(wb, si, sp, scales);
        let (x, y, w, h) = b.drawn_rect(RangeRef::cell(sp.cell));
        let (wpx, hpx) = (w / b.k, h / b.k);
        let mut prims = gridcraft_chart::draw_sparkline(sp, &data, &wb.theme, (wpx, hpx), 1.0, true);
        if sh.right_to_left {
            for prim in &mut prims {
                match prim {
                    gridcraft_chart::Prim::Rect { x, w, .. } => *x = wpx - *x - *w,
                    gridcraft_chart::Prim::Line { pts, .. } => pts.iter_mut().for_each(|p| p[0] = wpx - p[0]),
                    gridcraft_chart::Prim::Circle { cx, .. } => *cx = wpx - *cx,
                    _ => {}
                }
            }
        }
        draw_prims(pg, &prims, Xf { ox: x, oy: y, k: b.k }, &b.fonts);
    }
}

fn draw_shape(pg: &mut Page, wb: &Workbook, shp: &gridcraft_model::Shape, b: &Block, (x, y, w, h): (f32, f32, f32, f32)) {
    let fill = rgb_of(shp.fill, wb);
    let line_width = shp.format.stroke_width_pt().map(|width| width as f32 * b.scale);
    let line = rgb_of(shp.line, wb).filter(|_| !shp.format.no_line).map(|c| (c, line_width.unwrap_or(0.75 * b.k).max(0.25)));
    let angle = if shp.rotation.is_finite() { shp.rotation.to_radians() } else { 0.0 };
    let (sn, cs) = angle.sin_cos();
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let turn = |[px, py]: [f32; 2]| {
        let (dx, dy) = (px - cx, py - cy);
        [cx + dx * cs - dy * sn, cy + dx * sn + dy * cs]
    };
    let own = crate::shapes::outline(shp, w, h, line.map_or(0.0, |(_, width)| width), b.scale);
    match shp.kind {
        _ if let Some(own) = &own => {
            let line = match own.is_line() && !shp.format.no_line {
                true => Some((line.map(|l| l.0).or(fill).unwrap_or([0, 0, 0]), line_width.unwrap_or(b.k).max(0.3))),
                false => line,
            };
            for part in &own.parts {
                let steps: Vec<_> = part.steps.iter().map(|step| step.map(|[px, py]| turn([x + px, y + py]))).collect();
                pg.outline(&steps, part.paint.color(fill, line.map(|l| l.0)), line.filter(|_| part.stroke), part.even_odd);
            }
        }
        ShapeKind::Ink => {
            use crate::cmd::draw::{ink_points, ink_width};
            // The points are the sheet's own pixels, as the width is; over 8 of them it is a highlighter, which is seen through.
            let width = ink_width(shp);
            let ink = line.map_or([0, 0, 0], |(c, _)| c);
            let ink = if width > 8.0 { ink.map(|v| (255.0 - (255.0 - f32::from(v)) * 0.45) as u8) } else { ink };
            let points: Vec<_> = ink_points(shp).into_iter().map(|[px, py]| turn([x + px * b.k, y + py * b.k])).collect();
            pg.polyline(&points, width * b.k, ink, &[]);
            return;
        }
        ShapeKind::Ellipse => {
            let pts: Vec<[f32; 2]> = (0..72)
                .map(|i| {
                    let a = i as f32 / 72.0 * std::f32::consts::TAU;
                    turn([x + w / 2.0 + w / 2.0 * a.cos(), y + h / 2.0 + h / 2.0 * a.sin()])
                })
                .collect();
            pg.polygon(&pts, fill, line);
        }
        ShapeKind::Triangle => {
            let pts = [[x + w / 2.0, y], [x + w, y + h], [x, y + h]].map(turn);
            pg.polygon(&pts, fill, line);
        }
        ShapeKind::Line | ShapeKind::Arrow if shp.format.no_line => {}
        ShapeKind::Line | ShapeKind::Arrow => {
            let c = line.map(|l| l.0).or(fill).unwrap_or([0, 0, 0]);
            let [x0, y0] = turn([x, y]);
            let [x1, y1] = turn([x + w, y + h]);
            pg.stroke_line(x0, y0, x1, y1, line_width.unwrap_or(b.k).max(0.3), c);
            if shp.kind == ShapeKind::Arrow {
                let ang = h.atan2(w);
                let al = 8.0 * b.k;
                let p = |da: f32| turn([x + w - al * (ang + da).cos(), y + h - al * (ang + da).sin()]);
                pg.polygon(&[turn([x + w, y + h]), p(0.4), p(-0.4)], Some(c), None);
            }
        }
        _ => {
            let pts = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]].map(turn);
            pg.polygon(&pts, fill, line);
        }
    }
    if shp.text.is_empty() {
        return;
    }
    use gridcraft_model::{ShapeTextAlign, ShapeTextAnchor};
    // The text goes in the area its preset gives it, upside down when the shape is mirrored top to
    // bottom.
    let upside_down = own.as_ref().is_some_and(|own| own.text_turned);
    let [left, top, w, h] = own.map_or_else(|| crate::shapes::text_area(shp, w, h), |own| own.text);
    let (x, y) = (x + left, y + top);
    let (mx, my) = (x + w / 2.0, y + h / 2.0);
    let turn = |[px, py]: [f32; 2]| turn(if upside_down { [2.0 * mx - px, 2.0 * my - py] } else { [px, py] });
    let angle = if upside_down { angle + std::f32::consts::PI } else { angle };
    let fm = &shp.format;
    let size = fm.font_size.unwrap_or(11.0).clamp(1.0, 4000.0) * b.scale;
    let font = b.fonts.font(fm.font.as_deref().unwrap_or(&wb.theme.minor_font), fm.bold, fm.italic);
    let color = fm.text_color.and_then(|c| rgb_of(c, wb)).unwrap_or([0, 0, 0]);
    let (align, anchor) = (fm.align.unwrap_or(ShapeTextAlign::Left), fm.anchor.unwrap_or(ShapeTextAnchor::Top));
    let (side, end) = (crate::shapes::TEXT_MARGINS.0 * b.scale, crate::shapes::TEXT_MARGINS.1 * b.scale);
    let lines = wrap_lines(&shp.text, font, size, (w - 2.0 * side).max(size), TextDirection::Auto);
    let block_h = lines.len().min(500) as f32 * size * 1.2;
    let mut yy = match anchor {
        ShapeTextAnchor::Top => y + end,
        ShapeTextAnchor::Middle => y + (h - block_h) / 2.0,
        ShapeTextAnchor::Bottom => y + h - end - block_h,
    } + size * 0.95;
    for l in lines.iter().take(500) {
        let lw = gridcraft_pdf::text_width_with_direction(font, size, &l.text, l.direction);
        let lx = match align {
            ShapeTextAlign::Left => x + side,
            ShapeTextAlign::Center => x + (w - lw) / 2.0,
            ShapeTextAlign::Right => x + w - side - lw,
        };
        // WordArt's drop shadow: the line again, offset, in the shadow colour (under the text).
        if let Some(sc) = fm.text_shadow.and_then(|c| rgb_of(c, wb)) {
            let off = (size * 0.06).max(0.5);
            let [sx, sy] = turn([lx + off, yy + off]);
            pg.text_rotated_with_direction(Baseline { origin: Point::new(sx, sy), angle }, size, font, sc, &l.text, l.direction);
        }
        // WordArt's text outline, as on screen: the line in the outline colour, offset in eight
        // directions by half the outline width, under the filled text.
        if let Some((c, ow)) = fm.text_outline
            && let Some(oc) = rgb_of(c, wb)
        {
            let d = (ow * b.scale / 2.0).clamp(0.25, 20.0);
            for (dx, dy) in [(-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (-1.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (0.0, 1.0), (1.0, 1.0)] {
                let [ox, oy] = turn([lx + dx * d, yy + dy * d]);
                pg.text_rotated_with_direction(Baseline { origin: Point::new(ox, oy), angle }, size, font, oc, &l.text, l.direction);
            }
        }
        let [tx, ty] = turn([lx, yy]);
        pg.text_rotated_with_direction(Baseline { origin: Point::new(tx, ty), angle }, size, font, color, &l.text, l.direction);
        yy += size * 1.2;
    }
}
