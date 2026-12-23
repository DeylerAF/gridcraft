//! Form controls and slicers on a printed page. Each is drawn with the page's own rectangles, lines,
//! polygons and text, in its place in the stacking order (see `objects::draw_objects`), with the
//! sheet's colours and proportions (`crates/ui-egui/src/form_controls.rs` and `chartview.rs`). Text is
//! cut to its box, and a control that crosses a page break is drawn on each page it crosses, cut by
//! that page's block like every other object.
//!
//! Sizes written in pixels on the sheet are multiplied by the block's `k` (points per pixel at the
//! print scale); text sizes are points times the print scale, as shapes print.

use std::collections::{HashMap, HashSet};

use gridcraft_model::{CheckState, ControlKind, FormControl, ListSelection, Sheet, Slicer, Workbook};
use gridcraft_pdf::{Font, Page, Point, Rgb, TextDirection};

use super::draw::Block;
use super::text::wrap_lines;
use crate::cmd::controls::{item_at, item_count};

/// A rectangle on the page: left, top, width, height in points.
type Rect4 = (f32, f32, f32, f32);

const FACE: Rgb = [0xF3, 0xF3, 0xF3];
const EDGE: Rgb = [0x8A, 0x8A, 0x8A];
const INK: Rgb = [0x1F, 0x1F, 0x1F];
const WHITE: Rgb = [0xFF, 0xFF, 0xFF];
const TRACK: Rgb = [0xD6, 0xD6, 0xD6];
const THUMB: Rgb = [0x6B, 0x6B, 0x6B];
const MIXED: Rgb = [0xA6, 0xA6, 0xA6];
const ACCENT: Rgb = [0x10, 0x7C, 0x41];
const ACCENT_SOFT: Rgb = [0xDF, 0xF1, 0xE6];
const ACCENT_DARK: Rgb = [0x0B, 0x5E, 0x31];
const WINDOW_EDGE: Rgb = [0xE0, 0xE0, 0xE0];
const TILE_LIGHT: Rgb = [0xEB, 0xEB, 0xEB];
const TILE_TEXT: Rgb = [0x61, 0x61, 0x61];
const TILE_GREY: Rgb = [0xF5, 0xF5, 0xF5];
const TILE_GREY_TEXT: Rgb = [0xB0, 0xB0, 0xB0];

/// The caption size a control prints at when its font gives none, in points.
const CAPTION_PT: f32 = 10.0;

/// The most a label's text is wrapped into lines (as a shape's text is).
const MAX_LABEL_LINES: usize = 500;

/// The line width of frames and borders at print scale.
fn line(k: f32) -> f32 {
    (0.75 * k).max(0.25)
}

/// The fraction of a slider's range its value is at.
fn fraction(c: &FormControl) -> f32 {
    let span = c.max.saturating_sub(c.min).max(1) as f32;
    (c.value.saturating_sub(c.min) as f32 / span).clamp(0.0, 1.0)
}

/// How a line of text is written: its font, its size in points on the page and its colour.
#[derive(Clone, Copy)]
struct Hand {
    font: Font,
    size: f32,
    color: Rgb,
}

impl Hand {
    /// How wide `text` is, in points.
    fn width(self, text: &str) -> f32 {
        gridcraft_pdf::text_width_with_direction(self.font, self.size, text, TextDirection::Auto)
    }
}

/// How the caption of a control is written: in the face, size and colour the file gives it, else in the
/// workbook's own font.
fn caption(c: &FormControl, b: &Block) -> Hand {
    let look = c.caption_look();
    let font = look.face.map_or_else(|| b.fonts.plain(false, false), |face| b.fonts.font(face, false, false));
    Hand { font, size: look.size.unwrap_or(CAPTION_PT) * b.scale, color: look.color.unwrap_or(INK) }
}

/// Draws what `f` draws cut to `r`: anything past its box is not seen.
fn cut(pg: &mut Page, (x, y, w, h): Rect4, f: impl FnOnce(&mut Page)) {
    pg.save();
    pg.clip_rect(x, y, w.max(0.0), h.max(0.0));
    f(pg);
    pg.restore();
}

/// One line of `text` with its middle at `mid`, starting at `x`, cut to `clip`.
fn line_at(pg: &mut Page, clip: Rect4, (x, mid): (f32, f32), hand: Hand, text: &str) {
    if text.is_empty() {
        return;
    }
    // A line break in a caption prints as a space: the page draws a single line here.
    let flat: String = text.chars().map(|c| if matches!(c, '\n' | '\r') { ' ' } else { c }).collect();
    cut(pg, clip, |pg| pg.text_with_direction(Point::new(x, mid + hand.size * 0.35), hand.size, hand.font, hand.color, &flat, TextDirection::Auto));
}

/// A line of `text` centred in `r`, cut to it.
fn centred(pg: &mut Page, r: Rect4, hand: Hand, text: &str) {
    let (x, y, w, h) = r;
    line_at(pg, r, (x + (w - hand.width(text)) / 2.0, y + h / 2.0), hand, text);
}

/// A rectangle with the control face colour and its border, the border drawn inside the box.
fn face(pg: &mut Page, (x, y, w, h): Rect4, fill: Rgb, k: f32) {
    let lw = line(k);
    pg.fill_rect(x, y, w, h, fill);
    pg.rect_stroke(x + lw / 2.0, y + lw / 2.0, (w - lw).max(0.0), (h - lw).max(0.0), lw, EDGE);
}

/// The direction an arrow head points.
#[derive(Clone, Copy)]
enum Dir {
    Up,
    Down,
    Left,
    Right,
}

/// An arrow head of size `s` centred on (`cx`, `cy`).
fn arrow(pg: &mut Page, (cx, cy): (f32, f32), s: f32, dir: Dir, color: Rgb) {
    let pts = match dir {
        Dir::Up => [[cx, cy - s * 0.6], [cx + s, cy + s * 0.5], [cx - s, cy + s * 0.5]],
        Dir::Down => [[cx, cy + s * 0.6], [cx + s, cy - s * 0.5], [cx - s, cy - s * 0.5]],
        Dir::Left => [[cx - s * 0.6, cy], [cx + s * 0.5, cy - s], [cx + s * 0.5, cy + s]],
        Dir::Right => [[cx + s * 0.6, cy], [cx - s * 0.5, cy - s], [cx - s * 0.5, cy + s]],
    };
    pg.polygon(&pts, Some(color), None);
}

/// Draws control `c` in `r` as it prints: its parts, its caption and its value. A control with
/// `print` off is left out by the caller.
pub(super) fn draw_control(pg: &mut Page, b: &Block, si: usize, c: &FormControl, r: Rect4) {
    match c.kind {
        ControlKind::Button => {
            face(pg, r, FACE, b.k);
            centred(pg, r, caption(c, b), &c.text);
        }
        ControlKind::CheckBox => check_box(pg, b, c, r),
        ControlKind::OptionButton => option_button(pg, b, c, r),
        ControlKind::Slider => slider(pg, c, b.k, r),
        ControlKind::Spin => spin(pg, b.k, r),
        ControlKind::DropDown => drop_down(pg, b, si, c, r),
        ControlKind::ListBox => list_box(pg, b, si, c, r),
        ControlKind::GroupBox => group_box(pg, b, c, r),
        ControlKind::Label => label(pg, b, c, r),
    }
}

/// A check box: a square with a tick when checked, a grey square when mixed, its caption to the right.
fn check_box(pg: &mut Page, b: &Block, c: &FormControl, (x, y, w, h): Rect4) {
    let k = b.k;
    let side = (h - 2.0 * k).max(4.0 * k).min(14.0 * k).min(w);
    let (sx, sy) = (x, y + (h - side) / 2.0);
    face(pg, (sx, sy, side, side), FACE, k);
    match c.state {
        CheckState::Checked => {
            let at = |fx: f32, fy: f32| [sx + side * fx, sy + side * fy];
            let pts = [at(0.2, 0.5), at(0.42, 0.72), at(0.8, 0.28)];
            pg.polyline(&pts, (side * 0.14).max(0.6), INK, &[]);
        }
        CheckState::Mixed => pg.fill_rect(sx + side * 0.25, sy + side * 0.25, side * 0.5, side * 0.5, MIXED),
        CheckState::Unchecked => {}
    }
    line_at(pg, (x, y, w, h), (sx + side + 4.0 * k, y + h / 2.0), caption(c, b), &c.text);
}

/// An option button: a circle, a dot when chosen, its caption to the right.
fn option_button(pg: &mut Page, b: &Block, c: &FormControl, (x, y, w, h): Rect4) {
    let k = b.k;
    let side = (h - 2.0 * k).max(4.0 * k).min(14.0 * k).min(w);
    let (cx, cy) = (x + side / 2.0, y + h / 2.0);
    pg.circle(cx, cy, side / 2.0, Some(FACE), Some((EDGE, line(k))));
    if c.state == CheckState::Checked {
        pg.circle(cx, cy, side * 0.22, Some(INK), None);
    }
    line_at(pg, (x, y, w, h), (x + side + 4.0 * k, cy), caption(c, b), &c.text);
}

/// A slider: a track between two arrows, the thumb at its value, the part below the thumb filled. A
/// horizontal one runs left to right; a vertical one has its minimum at the top, as a scroll bar does.
fn slider(pg: &mut Page, c: &FormControl, k: f32, r: Rect4) {
    let (x, y, w, h) = r;
    face(pg, r, FACE, k);
    let f = fraction(c);
    let th_thick = |len: f32| (len * 0.25).max(2.0 * k);
    if c.horizontal {
        let a = h.min(w / 4.0);
        let (tx, tlen) = (x + a, (w - 2.0 * a).max(1.0));
        let th = th_thick(h);
        let (ty, kh) = (y + (h - th) / 2.0, (h - 4.0 * k).max(4.0 * k).min(h));
        let kw = (h - 4.0 * k).max(6.0 * k).min(16.0 * k).min(tlen / 2.0).max(1.0);
        let kx = tx + f * (tlen - kw);
        pg.fill_rect(tx, ty, tlen, th, TRACK);
        pg.fill_rect(tx, ty, kx + kw / 2.0 - tx, th, ACCENT);
        face(pg, (kx, y + (h - kh) / 2.0, kw, kh), THUMB, k);
        arrow(pg, (x + a / 2.0, y + h / 2.0), a * 0.28, Dir::Left, INK);
        arrow(pg, (x + w - a / 2.0, y + h / 2.0), a * 0.28, Dir::Right, INK);
    } else {
        let a = w.min(h / 4.0);
        let (ty0, tlen) = (y + a, (h - 2.0 * a).max(1.0));
        let tw = th_thick(w);
        let (tx, kw) = (x + (w - tw) / 2.0, (w - 4.0 * k).max(4.0 * k).min(w));
        let kh = (w - 4.0 * k).max(6.0 * k).min(16.0 * k).min(tlen / 2.0).max(1.0);
        let ky = ty0 + f * (tlen - kh);
        pg.fill_rect(tx, ty0, tw, tlen, TRACK);
        pg.fill_rect(tx, ty0, tw, ky + kh / 2.0 - ty0, ACCENT);
        face(pg, (x + (w - kw) / 2.0, ky, kw, kh), THUMB, k);
        arrow(pg, (x + w / 2.0, y + a / 2.0), a * 0.28, Dir::Up, INK);
        arrow(pg, (x + w / 2.0, y + h - a / 2.0), a * 0.28, Dir::Down, INK);
    }
}

/// A spin button: two halves, each with its arrow. A tall one has the up arrow on top; a wide one has
/// the up arrow on the right, as the sheet does.
fn spin(pg: &mut Page, k: f32, (x, y, w, h): Rect4) {
    let tall = h >= w;
    let (up, down, up_dir, down_dir) = if tall {
        ((x, y, w, h / 2.0), (x, y + h / 2.0, w, h / 2.0), Dir::Up, Dir::Down)
    } else {
        ((x + w / 2.0, y, w / 2.0, h), (x, y, w / 2.0, h), Dir::Right, Dir::Left)
    };
    for (half, dir) in [(up, up_dir), (down, down_dir)] {
        face(pg, half, FACE, k);
        let (hx, hy, hw, hh) = half;
        arrow(pg, (hx + hw / 2.0, hy + hh / 2.0), (hw.min(hh) * 0.28).max(0.5), dir, INK);
    }
}

/// A drop-down: a white field showing the chosen item, and an arrow button at its right.
fn drop_down(pg: &mut Page, b: &Block, si: usize, c: &FormControl, r: Rect4) {
    let (x, y, w, h) = r;
    let k = b.k;
    face(pg, r, WHITE, k);
    let bw = h.min(w / 2.0);
    let field = (x, y, (w - bw).max(0.0), h);
    if let Some(text) = item_at(b.wb, si, c, c.value) {
        line_at(pg, field, (x + 3.0 * k, y + h / 2.0), caption(c, b), &text);
    }
    let bx = x + w - bw;
    face(pg, (bx, y, bw, h), FACE, k);
    arrow(pg, (bx + bw / 2.0, y + h / 2.0), (bw.min(h) * 0.25).max(0.5), Dir::Down, INK);
}

/// A list box: a white frame with the items that fit, the chosen ones inverted (white on accent). A
/// list with more of them starts where its first chosen one is in sight, as on the sheet.
fn list_box(pg: &mut Page, b: &Block, si: usize, c: &FormControl, r: Rect4) {
    let (x, y, w, h) = r;
    let k = b.k;
    face(pg, r, WHITE, k);
    let hand = caption(c, b);
    let pad = 2.0 * k;
    let row = hand.size * 1.25;
    let fit = ((h - 2.0 * pad) / row).floor().max(0.0) as usize;
    let inner_w = (w - 2.0 * pad).max(0.0);
    let picked: HashSet<u32> = c.selected.iter().copied().collect();
    let fits = u32::try_from(fit).unwrap_or(u32::MAX);
    let count = u32::try_from(item_count(b.wb, si, c)).unwrap_or(u32::MAX);
    let first = c.selected.first().copied().unwrap_or(c.value).saturating_sub(fits).min(count.saturating_sub(fits));
    for i in 0..fits.min(count) {
        let pos = first + i + 1;
        let Some(text) = item_at(b.wb, si, c, pos) else { break };
        let on = picked.contains(&pos) || (c.selection == ListSelection::Single && c.value == pos);
        let ry = y + pad + i as f32 * row;
        if on {
            pg.fill_rect(x + pad, ry, inner_w, row, ACCENT);
        }
        line_at(pg, r, (x + 2.0 * pad, ry + row / 2.0), if on { Hand { color: WHITE, ..hand } } else { hand }, &text);
    }
}

/// A group box: a frame whose top edge stops short of its caption, the caption on the frame's line.
fn group_box(pg: &mut Page, b: &Block, c: &FormControl, (x, y, w, h): Rect4) {
    let k = b.k;
    let lw = line(k);
    let hand = caption(c, b);
    let mid = y + hand.size * 0.5;
    let text_w = if c.text.is_empty() { 0.0 } else { hand.width(&c.text) };
    let (gap_l, gap_r) = (x + 6.0 * k - 2.0 * k, x + 6.0 * k + text_w + 2.0 * k);
    let (x0, x1, y1) = (x + lw / 2.0, x + w - lw / 2.0, y + h - lw / 2.0);
    cut(pg, (x, y, w, h), |pg| {
        if text_w > 0.0 {
            pg.stroke_line(x0, mid, gap_l.max(x0), mid, lw, EDGE);
            pg.stroke_line(gap_r.min(x1), mid, x1, mid, lw, EDGE);
        } else {
            pg.stroke_line(x0, mid, x1, mid, lw, EDGE);
        }
        pg.stroke_line(x0, mid, x0, y1, lw, EDGE);
        pg.stroke_line(x1, mid, x1, y1, lw, EDGE);
        pg.stroke_line(x0, y1, x1, y1, lw, EDGE);
    });
    line_at(pg, (x, y, w, h), (x + 6.0 * k, mid), hand, &c.text);
}

/// A label: its text wrapped to the label's width, one line under the next from its top.
fn label(pg: &mut Page, b: &Block, c: &FormControl, (x, y, w, h): Rect4) {
    if c.text.is_empty() {
        return;
    }
    let Hand { font, size, color } = caption(c, b);
    let lines = wrap_lines(&c.text, font, size, w.max(size), TextDirection::Auto);
    let fit = ((h / (size * 1.2)).ceil().max(1.0) as usize).min(MAX_LABEL_LINES);
    cut(pg, (x, y, w, h), |pg| {
        for (i, l) in lines.iter().take(fit).enumerate() {
            let baseline = y + size * 0.8 + i as f32 * size * 1.2;
            pg.text_with_direction(Point::new(x, baseline), size, font, color, &l.text, l.direction);
        }
    });
}

/// Every slicer of a sheet as it prints: its tiles with their choice, and which tiles have data.
/// Read once per render, for the sheet's slicers, because the tiles come from the whole column.
pub(super) struct SheetSlicers {
    items: HashMap<u32, Vec<(String, bool)>>,
    with_data: HashMap<u32, HashSet<String>>,
}

impl SheetSlicers {
    /// The tiles of slicer `id` as `(label, chosen)`.
    fn items(&self, id: u32) -> &[(String, bool)] {
        self.items.get(&id).map_or(&[], Vec::as_slice)
    }

    /// The labels of slicer `id`'s tiles that have data, or None for a slicer with no such list (a
    /// PivotTable slicer: all of its tiles count as having data).
    fn with_data(&self, id: u32) -> Option<&HashSet<String>> {
        self.with_data.get(&id)
    }
}

/// Reads the tiles and their data of every slicer on `sh` (sheet `si`).
pub(super) fn sheet_slicers(wb: &Workbook, si: usize, sh: &Sheet) -> SheetSlicers {
    SheetSlicers {
        items: sh.slicers.iter().map(|sl| (sl.id, crate::cmd::slicer::slicer_items(wb, si, sl))).collect(),
        with_data: crate::cmd::slicer::tiles_with_data(wb, si),
    }
}

/// Draws a slicer in `r`: its card, its header with the caption and a filter mark, and its tiles in
/// its columns. A chosen tile is filled in the accent colour, the others are light, and a tile with
/// no data (`with_data`) is greyed. Only the tiles that fit the card are drawn.
pub(super) fn draw_slicer(pg: &mut Page, b: &Block, sl: &Slicer, all: &SheetSlicers, r: Rect4) {
    let (x, y, w, h) = r;
    let k = b.k;
    let lw = line(k);
    pg.fill_rect(x, y, w, h, WHITE);
    pg.rect_stroke(x + lw / 2.0, y + lw / 2.0, (w - lw).max(0.0), (h - lw).max(0.0), lw, WINDOW_EDGE);
    // The header: the caption, and a filter mark that shows whether a filter is on.
    let head = (26.0 * k).min(h);
    pg.fill_rect(x, y, w, head, ACCENT_SOFT);
    let caption_text = if sl.caption.is_empty() { &sl.column } else { &sl.caption };
    let title = Hand { font: b.fonts.plain(true, false), size: 9.5 * b.scale, color: ACCENT_DARK };
    line_at(pg, (x, y, w, head), (x + 8.0 * k, y + head / 2.0), title, caption_text);
    let cb = (16.0 * k).min(head);
    let (cx, cy) = (x + w - 6.0 * k - cb / 2.0, y + head / 2.0);
    let mark = if sl.selected.is_some() { ACCENT } else { TILE_TEXT };
    pg.polygon(&[[cx - cb * 0.4, cy - cb * 0.35], [cx + cb * 0.4, cy - cb * 0.35], [cx, cy + cb * 0.05]], Some(mark), None);
    pg.fill_rect(cx - cb * 0.07, cy + cb * 0.05, cb * 0.14, cb * 0.3, mark);
    // The tiles, in as many columns as the slicer has, that fit the card.
    let (pad, gap, tile_h) = (6.0 * k, 3.0 * k, 22.0 * k);
    let cols = sl.columns.clamp(1, 64) as usize;
    let inner_w = (w - 2.0 * pad).max(1.0);
    let tile_w = ((inner_w - (cols as f32 - 1.0) * gap) / cols as f32).max(1.0);
    let top = y + head + pad;
    let with_data = all.with_data(sl.id);
    for (i, (label, chosen)) in all.items(sl.id).iter().enumerate() {
        let (row, col) = (i / cols, i % cols);
        let ty = top + row as f32 * (tile_h + gap);
        if ty + tile_h > y + h {
            break;
        }
        let tx = x + pad + col as f32 * (tile_w + gap);
        let has_data = with_data.is_none_or(|set| set.contains(&label.trim().to_lowercase()));
        let (fill, ink) = if *chosen {
            (ACCENT, WHITE)
        } else if has_data {
            (TILE_LIGHT, TILE_TEXT)
        } else {
            (TILE_GREY, TILE_GREY_TEXT)
        };
        pg.fill_rect(tx, ty, tile_w, tile_h, fill);
        let hand = Hand { font: b.fonts.plain(false, false), size: 9.0 * b.scale, color: ink };
        line_at(pg, (tx, ty, tile_w, tile_h), (tx + 6.0 * k, ty + tile_h / 2.0), hand, label);
    }
}
