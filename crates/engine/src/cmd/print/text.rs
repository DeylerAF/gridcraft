use super::draw::{Block, Look, rgb_of};
use super::{
    Baseline, CellRef, Color, Font, HAlign, MAX_COLS, Page, Point, RangeRef, ReadingOrder, Sheet, StyleTable, TextDirection, Underline, VAlign,
    Value, Workbook,
};
use gridcraft_model::ErrorPrintMode;
use unicode_segmentation::UnicodeSegmentation;

pub(super) const PAD_PX: f32 = 2.0;

/// How much smaller a number is drawn, at most, before it is told as not fitting. The digits of a sheet on the screen are a
/// whole number of pixels wide (7 for the usual letters, whose digits are 7.4), and its columns are as wide as those ask for.
const SQUEEZE: f32 = 0.93;

/// Most lines [`wrap_lines`] returns (it may return one more, the rest of a paragraph).
const MAX_WRAP_LINES: usize = 2000;

/// Most characters of a cell that are printed on one line: what a cell of Excel holds. Other files can hold longer texts,
/// and a PDF takes no line of right-to-left text of any length.
const MAX_LINE_CHARS: usize = 32_767;

pub(super) struct TextLine {
    pub(super) text: String,
    pub(super) direction: TextDirection,
}

/// Word-wraps `text` to `width` points, keeping each paragraph's base direction on every
/// continuation line.
///
/// Widths are kept as running sums of glyph widths (the sum `text_width` makes), so each
/// character is measured once: re-measuring the line for every word, or the rest of an
/// over-long word for every piece cut from it, made a long paragraph or word quadratic.
/// A paragraph whose width is not that sum is measured as drawn by [`wrap_measured_paragraph`].
pub(super) fn wrap_lines(text: &str, font: Font, size: f32, width: f32, direction: TextDirection) -> Vec<TextLine> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let direction = direction.resolve(para);
        if gridcraft_pdf::width_is_char_sum(font, para, direction) {
            wrap_summed_paragraph(para, font, size, width, direction, &mut out);
        } else {
            // A piece too long to be measured has no width, and fits no line.
            let fits = |s: &str| {
                let long = s.chars().nth(MAX_LINE_CHARS).is_some();
                !long && gridcraft_pdf::text_width_with_direction(font, size, s, direction) <= width
            };
            wrap_measured_paragraph(para, &fits, direction, &mut out);
        }
        if out.len() > MAX_WRAP_LINES {
            return out;
        }
    }
    out
}

fn wrap_summed_paragraph(para: &str, font: Font, size: f32, width: f32, direction: TextDirection, out: &mut Vec<TextLine>) {
    let units_of = |s: &str| -> u64 { s.chars().map(|c| u64::from(font.char_width(c))).sum() };
    let fits = |units: u64| units as f32 * size / 1000.0 <= width;
    let space = units_of(" ");
    let mut line = String::new();
    let mut line_units: u64 = 0;
    for word in para.split(' ') {
        let word_units = units_of(word);
        if line.is_empty() {
            line.push_str(word);
            line_units = word_units;
        } else if fits(line_units + space + word_units) {
            line.push(' ');
            line.push_str(word);
            line_units += space + word_units;
        } else {
            out.push(TextLine { text: std::mem::take(&mut line), direction });
            line.push_str(word);
            line_units = word_units;
        }
        if !fits(line_units) && line.graphemes(true).nth(1).is_some() {
            let mut piece = String::new();
            let mut units: u64 = 0;
            for g in line.graphemes(true) {
                let w = units_of(g);
                if !piece.is_empty() && !fits(units + w) {
                    out.push(TextLine { text: std::mem::take(&mut piece), direction });
                    units = 0;
                    if out.len() > MAX_WRAP_LINES {
                        return;
                    }
                }
                piece.push_str(g);
                units += w;
            }
            line = piece;
            line_units = units;
        }
        if out.len() > MAX_WRAP_LINES {
            return;
        }
    }
    out.push(TextLine { text: line, direction });
}

/// One paragraph of [`wrap_lines`] whose width is not a sum of character widths (shaped Arabic,
/// right-to-left reordering or bidi controls), measuring each candidate line as drawn.
fn wrap_measured_paragraph(para: &str, fits: &impl Fn(&str) -> bool, direction: TextDirection, out: &mut Vec<TextLine>) {
    let mut line = String::new();
    for word in para.split(' ') {
        if !line.is_empty() {
            let candidate = format!("{line} {word}");
            if fits(&candidate) {
                line = candidate;
                continue;
            }
            out.push(TextLine { text: std::mem::take(&mut line), direction });
        }
        line = if fits(word) { word.to_string() } else { break_measured_word(word, fits, direction, out) };
        if out.len() > MAX_WRAP_LINES {
            return;
        }
    }
    out.push(TextLine { text: line, direction });
}

/// Cuts `word` into the longest grapheme prefixes that fit (at least one grapheme each), pushes
/// all but the last to `out` and returns the last. Each cut gallops from one grapheme, so it
/// measures prefixes about as long as the piece rather than the rest of the word.
fn break_measured_word(word: &str, fits: &impl Fn(&str) -> bool, direction: TextDirection, out: &mut Vec<TextLine>) -> String {
    let ends: Vec<usize> = word.grapheme_indices(true).map(|(i, g)| i + g.len()).collect();
    let (mut start, mut first) = (0, 0);
    loop {
        let len = ends.len().saturating_sub(first);
        let end = |count: usize| ends.get(first + count.saturating_sub(1)).copied().unwrap_or(word.len());
        let fits_prefix = |count: usize| fits(word.get(start..end(count)).unwrap_or_default());
        let (mut fit, mut over, mut probe) = (1, len + 1, 2);
        while fit < len {
            let count = probe.min(len);
            if fits_prefix(count) {
                fit = count;
                probe = count.saturating_mul(2);
            } else {
                over = count;
                break;
            }
        }
        if fit >= len {
            return word.get(start..).unwrap_or_default().to_string();
        }
        while over - fit > 1 {
            let mid = fit + (over - fit) / 2;
            if fits_prefix(mid) {
                fit = mid;
            } else {
                over = mid;
            }
        }
        let cut = end(fit);
        out.push(TextLine { text: word.get(start..cut).unwrap_or_default().to_string(), direction });
        start = cut;
        first += fit;
        if out.len() > MAX_WRAP_LINES {
            return word.get(start..).unwrap_or_default().to_string();
        }
    }
}

/// One piece of a rich text line, laid out for print: its text in its own font, size, colour and
/// height above the baseline, with its width.
struct Segment {
    text: String,
    font: Font,
    size: f32,
    color: [u8; 3],
    rise: f32,
    underline: Underline,
    strike: bool,
    width: f32,
}

/// How large text of size `nominal` is printed as a superscript or a subscript, and how far above its line.
fn raised(vert: gridcraft_model::VertAlign, nominal: f32) -> (f32, f32) {
    match vert {
        gridcraft_model::VertAlign::Superscript => (nominal * 0.65, nominal * 0.35),
        gridcraft_model::VertAlign::Subscript => (nominal * 0.65, -nominal * 0.1),
        gridcraft_model::VertAlign::Baseline => (nominal, 0.0),
    }
}

/// Most times a character of a format, or the text of a cell with the Fill alignment, is repeated.
const MAX_REPEATS: usize = 1000;

/// A text whose format repeats a character (`$* #,##0.00`) as the pieces of a line `width` wide: what stands before the
/// character at its left, the character as often as it fits, and what comes after it at its right. `None` where there is
/// no room between the two.
fn filled_segments(like: Segment, (filler, at): (char, usize), width: f32) -> Option<Vec<Segment>> {
    let wide = |text: &str| gridcraft_pdf::text_width(like.font, like.size, text);
    let (before, after) = (like.text.get(..at)?.to_string(), like.text.get(at..)?.to_string());
    let (left, right) = (wide(&before), wide(&after));
    let gap = width - left - right;
    if gap <= 0.0 {
        return None;
    }
    let filler = if filler.is_whitespace() { String::new() } else { filler.to_string() };
    let count = if filler.is_empty() { 0 } else { ((gap / wide(&filler).max(0.1)) as usize).min(MAX_REPEATS) };
    let part = |text: String, width: f32| Segment { text, width, ..like };
    Some(vec![part(before, left), part(filler.repeat(count), gap), part(after, right)])
}

/// The runs of cell `c` as the pieces of one printed line, when they join to the printed `text`
/// (see `display::rich_runs`). `size_k` is the cell's size as printed over its own (shrink to fit),
/// `color` the colour a run without one of its own takes.
fn rich_segments(b: &Block, c: CellRef, cf: Option<&crate::cf::CfLook>, text: &str, size_k: f32, color: [u8; 3]) -> Option<Vec<Segment>> {
    let runs = crate::display::rich_runs(b.wb, b.sh, c, cf)?;
    let shown: String = runs.iter().map(|r| r.text.replace(['\n', '\r'], " ")).collect();
    if shown != text {
        return None;
    }
    let unit = b.scale * size_k;
    let mut out = Vec::with_capacity(runs.len());
    for run in &runs {
        let f = run.font.as_ref()?;
        let (size, rise) = raised(f.vert, f.size.clamp(1.0, 409.0) * unit);
        let font = b.fonts.font(&f.name, f.bold, f.italic);
        let text = run.text.replace(['\n', '\r'], " ");
        let width = gridcraft_pdf::text_width(font, size, &text);
        out.push(Segment { text, font, size, color: rgb_of(f.color, b.wb).unwrap_or(color), rise, underline: f.underline, strike: f.strike, width });
    }
    Some(out)
}

fn text_direction(order: ReadingOrder) -> TextDirection {
    match order {
        ReadingOrder::Context => TextDirection::Context,
        ReadingOrder::LeftToRight => TextDirection::LeftToRight,
        ReadingOrder::RightToLeft => TextDirection::RightToLeft,
    }
}

/// The alignment a cell is laid out with before a right-to-left sheet is mirrored. Explicit Left
/// and Right are swapped there, as in the grid, so they print on the side the user chose.
fn text_align(align: HAlign, value: &Value, direction: TextDirection, right_to_left_sheet: bool) -> HAlign {
    match align {
        HAlign::General => match value {
            Value::Number(_) => HAlign::Right,
            Value::Bool(_) | Value::Error(_) => HAlign::Center,
            _ if direction == TextDirection::RightToLeft && !right_to_left_sheet => HAlign::Right,
            _ => HAlign::Left,
        },
        HAlign::Left if right_to_left_sheet => HAlign::Right,
        HAlign::Right if right_to_left_sheet => HAlign::Left,
        HAlign::CenterAcross | HAlign::Distributed => HAlign::Center,
        HAlign::Justify | HAlign::Fill => HAlign::Left,
        other => other,
    }
}

/// Is a cell free for text to overflow into?
pub(super) fn empty_for_overflow(sh: &Sheet, c: CellRef, merges: &[RangeRef]) -> bool {
    sh.value_ref(c).is_none_or(|v| v.is_empty()) && !merges.iter().any(|m| m.contains(c))
}

fn extend_text_bounds(sh: &Sheet, c: CellRef, merges: &[RangeRef], k: f32, need: f32, align: HAlign, bounds: (f32, f32)) -> (f32, f32) {
    let (mut clip_l, mut clip_r) = bounds;
    let grow = |dir: i64, mut remaining: f32| -> f32 {
        let mut ext = 0.0;
        let mut col = c.col as i64 + dir;
        while remaining > 0.0 && col >= 0 && col < MAX_COLS as i64 {
            let nc = CellRef::new(c.row, col as u32);
            if !empty_for_overflow(sh, nc, merges) {
                break;
            }
            let width = sh.col_width(nc.col) * k;
            ext += width;
            remaining -= width;
            col += dir;
            if ext > 20_000.0 {
                break;
            }
        }
        ext
    };
    match align {
        HAlign::Right => clip_l -= grow(-1, need),
        HAlign::Center => {
            clip_l -= grow(-1, need / 2.0);
            clip_r += grow(1, need / 2.0);
        }
        _ => clip_r += grow(1, need),
    }
    (clip_l, clip_r)
}

/// Unscaled width of the empty Center Across Selection cells right of `c`, which its text is centred over too.
pub(super) fn center_across_width(styles: &StyleTable, sh: &Sheet, c: CellRef, merges: &[RangeRef]) -> f32 {
    let mut ext = 0.0;
    let mut col = c.col + 1;
    while col < MAX_COLS && ext < 20_000.0 {
        let nc = CellRef::new(c.row, col);
        if !empty_for_overflow(sh, nc, merges) || styles.get(sh.style_id(nc)).align.h != HAlign::CenterAcross {
            break;
        }
        ext += sh.col_width(col);
        col += 1;
    }
    ext
}

#[cfg(test)]
thread_local! {
    /// How often this thread formatted a cell value for print (tests check each cell is formatted once).
    pub(super) static FORMAT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A printed cell's value through the look's number format `code`.
fn format_for_print(v: &Value, code: &str, wb: &gridcraft_model::Workbook) -> gridcraft_numfmt::Formatted {
    #[cfg(test)]
    FORMAT_CALLS.with(|n| n.set(n.get() + 1));
    crate::display::format(v, code, wb)
}

/// `text` with a single space where a `*x` repeat fill would expand (at byte `fill.1`), as
/// [`crate::display::value_text_as`] gives it.
fn with_fill_space(mut text: String, fill: Option<(char, usize)>) -> String {
    if let Some((_, pos)) = fill
        && pos <= text.len()
        && text.is_char_boundary(pos)
    {
        text.insert(pos, ' ');
    }
    text
}

/// Use the row span when a wrapped number is laid out on one upright line.
fn upright_number_extent(alignment: &crate::model::Alignment, numeric: bool, show_formulas: bool, row_extent: f32) -> Option<f32> {
    (alignment.wrap && alignment.rotation.abs() == 90 && numeric && !show_formulas).then_some(row_extent)
}

pub(super) struct TextPlacement<'a> {
    pub cell: CellRef,
    pub look: &'a Look,
    pub rect: (f32, f32, f32, f32),
    pub merged: bool,
    pub merges: &'a [RangeRef],
    pub limits: (f32, f32),
}

/// Text that replaces the formatted value when printing or previewing a cell.
pub fn cell_print_text_override(wb: &Workbook, sh: &Sheet, c: CellRef, value: &Value) -> Option<String> {
    let error_text = match (value, sh.print.error_print_mode) {
        (Value::Error(_), Some(ErrorPrintMode::Blank)) => Some(""),
        (Value::Error(_), Some(ErrorPrintMode::Dash)) => Some("--"),
        (Value::Error(_), Some(ErrorPrintMode::Na)) => Some("#N/A"),
        _ => None,
    };
    if sh.show_formulas
        && (error_text.is_none() || sh.cell(c).is_some_and(|cell| cell.formula.is_some()) && !crate::display::formula_hidden(wb, sh, c))
    {
        return Some(crate::display::cell_text(wb, sh, c));
    }
    error_text.map(str::to_owned)
}

/// The text of a General number in `avail` points: as many characters as fit, counted as on the screen, where each letter is a
/// whole number of pixels wide and a cell keeps five pixels for itself, one more than a printed text has at its sides.
fn general_text(b: &Block, n: f64, font: Font, size: f32, avail: f32) -> String {
    let width = |letter: char| gridcraft_pdf::text_width(font, size, letter.encode_utf8(&mut [0; 4])).max(0.1);
    let pixels = |letter: char| (width(letter) / b.k).round().max(1.0);
    (1..=gridcraft_numfmt::general_width(n))
        .rev()
        .filter_map(|most| gridcraft_numfmt::format_general_fit_in(n, most, b.wb.region))
        .find(|text| text.chars().map(pixels).sum::<f32>() * b.k <= avail - 0.9 * b.k)
        .unwrap_or_else(|| "#".repeat(((avail / width('#')) as usize).clamp(1, 255)))
}

/// The text of a cell, and the character its format repeats with its place in it.
fn text_for_print(
    b: &Block,
    placement: &TextPlacement<'_>,
    value: &Value,
    formatted: gridcraft_numfmt::Formatted,
    font: Font,
    size: f32,
    avail: f32,
) -> (String, Option<(char, usize)>) {
    if let Some(text) = cell_print_text_override(b.wb, b.sh, placement.cell, value) {
        return (text, None);
    }
    if placement.look.style.num_fmt.as_str() == "General"
        && let Value::Number(n) = value
    {
        return (general_text(b, *n, font, size, avail), None);
    }
    // The look's code, which a conditional format can override (#1163), formatted once by the caller.
    (formatted.text, formatted.fill)
}

/// The lines of a turned text, with the sizes they are placed by.
struct Turned<'a> {
    lines: &'a [TextLine],
    font: Font,
    size: f32,
    color: [u8; 3],
    rise: f32,
    ascent: f32,
    descent: f32,
    line_h: f32,
    /// How far they are turned, in degrees: up for the positive ones.
    deg: f32,
    h_align: HAlign,
    v_align: VAlign,
    /// The space at the sides of the cell, and the indent.
    pads: (f32, f32),
}

/// Draws a turned text: the box it takes stands in the cell as the alignments say. The lines of an upright one all begin,
/// or end, at the side of the cell that the vertical alignment names.
fn draw_turned(pg: &mut Page, b: &Block, t: &Turned<'_>, (x, y, w, h): (f32, f32, f32, f32)) {
    let widths: Vec<f32> = t.lines.iter().map(|line| gridcraft_pdf::text_width_with_direction(t.font, t.size, &line.text, line.direction)).collect();
    let wide = widths.iter().copied().fold(0.0, f32::max);
    let tall = t.ascent + t.descent + t.lines.len().saturating_sub(1) as f32 * t.line_h;
    let angle = -t.deg.to_radians();
    let (sin, cos) = angle.sin_cos();
    let turn = |(along, down): (f32, f32)| (along * cos - down * sin, along * sin + down * cos);
    let corners = [(0.0, 0.0), (wide, 0.0), (0.0, tall), (wide, tall)].map(turn);
    let least = corners.iter().fold((0.0_f32, 0.0_f32), |least, corner| (least.0.min(corner.0), least.1.min(corner.1)));
    let most = corners.iter().fold((0.0_f32, 0.0_f32), |most, corner| (most.0.max(corner.0), most.1.max(corner.1)));
    let (box_w, box_h) = (most.0 - least.0, most.1 - least.1);
    let (pad, indent) = t.pads;
    let left = match t.h_align {
        HAlign::Center => x + (w - box_w) / 2.0,
        HAlign::Right => x + w - pad - indent - box_w,
        _ => x + pad + indent,
    };
    let top = match t.v_align {
        VAlign::Top => y + pad,
        VAlign::Bottom => y + h - pad - box_h,
        VAlign::Center | VAlign::Justify | VAlign::Distributed => y + (h - box_h) / 2.0,
    };
    let from = (b.text_x(left, box_w) - least.0, top - least.1);
    for (i, (line, width)) in t.lines.iter().zip(widths).enumerate() {
        let part = match (t.deg.abs() == 90.0, t.v_align, t.h_align) {
            (true, VAlign::Top, _) => f32::from(u8::from(t.deg > 0.0)),
            (true, VAlign::Bottom, _) => f32::from(u8::from(t.deg < 0.0)),
            (true, ..) | (false, _, HAlign::Center) => 0.5,
            (false, _, HAlign::Right) => 1.0,
            (false, ..) => 0.0,
        };
        let (dx, dy) = turn(((wide - width) * part, t.ascent + i as f32 * t.line_h - t.rise));
        let origin = Point::new(from.0 + dx, from.1 + dy);
        pg.text_rotated_with_direction(Baseline { origin, angle }, t.size, t.font, t.color, &line.text, line.direction);
    }
}

/// Where a line `width` wide begins in a cell at `x`, `w` wide, whose text may be centred over `across` more; `pads` are the
/// space at the sides of the cell and the indent.
fn line_start(h_align: HAlign, (x, w, across): (f32, f32, f32), (pad, indent): (f32, f32), width: f32) -> f32 {
    match h_align {
        HAlign::Right => x + w - pad - width - indent,
        HAlign::Center => x + (w + across - width) / 2.0,
        _ => x + pad + indent,
    }
}

/// The colour a cell's text is written in: its number format's, unless a conditional format says one, else its font's.
fn text_color(look: &Look, format: Option<gridcraft_numfmt::FormatColor>, wb: &Workbook) -> [u8; 3] {
    let own = rgb_of(look.style.font.color, wb);
    let by_rule = look.cf.as_ref().and_then(|x| x.style.as_ref()).is_some_and(|s| s.font.color != Color::Auto);
    let by_format = format.and_then(gridcraft_numfmt::FormatColor::rgb);
    if by_rule { own.or(by_format) } else { by_format.or(own) }.unwrap_or([0, 0, 0])
}

/// How far the letters of `lines` go above and below their baselines; `None` where the font doesn't say.
fn tallest_letters(pg: &mut Page, lines: &[TextLine], font: Font, size: f32) -> Option<(f32, f32)> {
    lines
        .iter()
        .filter_map(|line| pg.text_vertical_extents_with_direction(font, size, &line.text, line.direction))
        .reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)))
        .map(|(ascent, descent)| (ascent.max(size * 0.8), descent.max(size * 0.22)))
}

/// Draws the lines under a text and through it: it begins at `x` on the baseline `y` and is `width` wide.
fn draw_lines(pg: &mut Page, (underline, strike): (Underline, bool), (x, y, width): (f32, f32, f32), size: f32, color: [u8; 3]) {
    let thick = (size * 0.06).max(0.2);
    let mut line = |dy: f32| pg.stroke_line(x, y + dy, x + width, y + dy, thick, color);
    if underline != Underline::None {
        line(size * 0.12);
    }
    if matches!(underline, Underline::Double | Underline::DoubleAccounting) {
        line(size * 0.24);
    }
    if strike {
        line(size * -0.3);
    }
}

/// Draws the pieces of a rich text one after another, from `(x, baseline)` on.
fn draw_segments(pg: &mut Page, segs: &[Segment], (mut x, baseline): (f32, f32), direction: TextDirection) {
    for s in segs {
        let y = baseline - s.rise;
        if !s.text.is_empty() {
            pg.text_with_direction(Point::new(x, y), s.size, s.font, s.color, &s.text, direction);
        }
        draw_lines(pg, (s.underline, s.strike), (x, y, s.width), s.size, s.color);
        x += s.width;
    }
}

/// A text whose characters stand one under another, with the sizes they are placed by.
struct Stacked<'a> {
    lines: &'a [TextLine],
    font: Font,
    size: f32,
    color: [u8; 3],
    ascent: f32,
    line_h: f32,
    /// `None` when the cell says nothing: the characters stand in its middle, as in Excel.
    h_align: Option<HAlign>,
    v_align: VAlign,
    /// The space at the sides of the cell, and the indent.
    pads: (f32, f32),
    direction: TextDirection,
}

/// Draws the characters of a text one under another.
fn draw_stacked(pg: &mut Page, b: &Block, t: &Stacked<'_>, (x, y, w, h): (f32, f32, f32, f32)) {
    let (pad, indent) = t.pads;
    let stacked: String = t.lines.iter().map(|line| line.text.as_str()).collect();
    let chars: Vec<&str> = stacked.graphemes(true).take(500).collect();
    let spare = (h - 2.0 * pad - chars.len() as f32 * t.line_h).max(0.0);
    let above = match t.v_align {
        VAlign::Top => 0.0,
        VAlign::Bottom => spare,
        VAlign::Center | VAlign::Justify | VAlign::Distributed => spare / 2.0,
    };
    let widest = chars.iter().map(|ch| gridcraft_pdf::text_width(t.font, t.size, ch)).fold(0.0, f32::max);
    let left = match t.h_align {
        None | Some(HAlign::Center) => x + (w - widest) / 2.0,
        Some(HAlign::Right) => x + w - pad - indent - widest,
        Some(_) => x + pad + indent,
    };
    let mut baseline = y + pad + above + t.ascent;
    for ch in chars {
        let cw = gridcraft_pdf::text_width(t.font, t.size, ch);
        pg.text_with_direction(Point::new(b.text_x(left + (widest - cw) / 2.0, cw), baseline), t.size, t.font, t.color, ch, t.direction);
        baseline += t.line_h;
        if baseline > y + h + t.line_h {
            break;
        }
    }
}

pub(super) fn draw_text(pg: &mut Page, b: &Block, placement: TextPlacement<'_>) {
    let TextPlacement { cell: c, look: l, rect, merged, merges, limits } = placement;
    let (x, y, w, h) = rect;
    let sh = b.sh;
    let wb = b.wb;
    let v = sh.value(c);
    let hidden = l.cf.as_ref().is_some_and(|cf| cf.hide_value) || (!sh.show_zeros && v.as_f64() == Some(0.0));
    if v.is_empty() || hidden {
        return;
    }
    let st = &l.style;
    let (full_size, rise) = raised(st.font.vert, st.font.size.clamp(1.0, 409.0) * b.scale);
    let mut size = full_size;
    let font = b.fonts.font(&st.font.name, st.font.bold, st.font.italic);
    let pad = PAD_PX * b.k;
    let reading = text_direction(st.align.reading_order.unwrap_or_default());
    let reading = if let Value::Text(text) = &v { reading.resolve(text) } else { TextDirection::LeftToRight };
    // The side of the page, where a sheet from right to left is turned round.
    let at_right = (text_align(st.align.h, &v, reading, sh.right_to_left) == HAlign::Right) != sh.right_to_left;
    let indent = (st.align.indent as f32 * 9.0 + st.align.more_room(at_right, PAD_PX)) * b.k;
    let avail = (w - 2.0 * pad - indent).max(0.0);
    let upright_avail = (h - 2.0 * pad).max(0.0);
    let code = st.num_fmt.as_str();
    let formatted = format_for_print(&v, code, wb);
    let color = text_color(l, formatted.color, wb);
    let is_num = matches!(v, Value::Number(_));
    let wrap = st.align.wraps() && crate::display::cell_can_wrap(wb, sh, c, &v);
    let rot = st.align.rotation;
    let upright_number = upright_number_extent(&st.align, is_num, sh.show_formulas, upright_avail);
    let fit_width = upright_number.unwrap_or(avail);
    let (mut text, mut filler) = text_for_print(b, &placement, &v, formatted, font, size, fit_width);
    if !wrap {
        text = text.chars().take(MAX_LINE_CHARS).map(|c| if matches!(c, '\n' | '\r') { ' ' } else { c }).collect();
    }
    if text.is_empty() {
        return;
    }
    let direction = text_direction(st.align.reading_order.unwrap_or_default()).resolve(&text);
    let repeats = st.align.h == HAlign::Fill && !wrap && rot == 0;
    // A character of the format is repeated over the cell where the text is one plain line; elsewhere it is a space.
    if repeats || wrap || rot != 0 || sh.right_to_left || direction != TextDirection::LeftToRight {
        text = with_fill_space(text, filler.take());
    }
    let mut tw = gridcraft_pdf::text_width_with_direction(font, size, &text, direction);
    if repeats {
        text = text.repeat(((avail / tw.max(0.1)) as usize).clamp(1, MAX_REPEATS));
        tw = gridcraft_pdf::text_width_with_direction(font, size, &text, direction);
    }
    if st.align.shrink && !st.align.wraps() && !repeats && tw > fit_width && tw > 0.0 {
        size = (size * fit_width / tw).max(1.0);
        tw = gridcraft_pdf::text_width_with_direction(font, size, &text, direction);
    }
    let too_wide = is_num && !wrap && !repeats && tw > fit_width + 0.01 && !sh.show_formulas;
    if too_wide && tw * SQUEEZE <= fit_width + b.k {
        size *= fit_width / tw;
        tw = gridcraft_pdf::text_width_with_direction(font, size, &text, direction);
    } else if too_wide {
        filler = None;
        let hash = gridcraft_pdf::text_width(font, size, "#").max(0.1);
        text = "#".repeat(((fit_width / hash).floor().max(1.0) as usize).min(255));
        tw = gridcraft_pdf::text_width_with_direction(font, size, &text, direction);
    }
    // Rich text prints as runs only on one line, left to right, unrotated and on a sheet that is not
    // mirrored; any other layout prints the cell's text in its one font.
    let rich = if let Some(filler) = filler {
        let (underline, strike) = (st.font.underline, st.font.strike);
        filled_segments(Segment { text: text.clone(), font, size, color, rise, underline, strike, width: tw }, filler, avail)
    } else if !wrap && rot == 0 && direction == TextDirection::LeftToRight && !sh.right_to_left && !is_num && !repeats {
        rich_segments(b, c, l.cf.as_ref(), &text, size / full_size.max(f32::MIN_POSITIVE), color)
    } else {
        None
    };
    if let Some(segs) = &rich {
        tw = segs.iter().map(|s| s.width).sum();
    }
    let rotated = rot != 0 && rot != 255;
    let h_align = match st.align.h {
        HAlign::General if rotated && matches!(v, Value::Text(_)) && direction == TextDirection::LeftToRight => st.align.turned_side(),
        h => text_align(h, &v, direction, sh.right_to_left),
    };
    // Rotated text wraps along its own direction: upright (±90°) text to the row height.
    let lines: Vec<TextLine> = match (wrap, rotated) {
        (true, false) => wrap_lines(&text, font, size, avail.max(size), direction),
        (true, true) if rot.abs() == 90 => wrap_lines(&text, font, size, upright_avail.max(size), direction),
        (true, true) => vec![TextLine { text: text.lines().next().unwrap_or_default().to_string(), direction }],
        (false, _) => vec![TextLine { text, direction }],
    };
    let extents = tallest_letters(pg, &lines, font, size);
    let line_h = extents.map_or(size * 1.2, |(ascent, descent)| (ascent + descent + size * 0.2).max(size * 1.2));
    let n = lines.len().max(1) as f32;
    let (ascent, descent) = extents.unwrap_or((size * 0.8, size * 0.22));
    let (above, between) = st.align.spread(lines.len(), h - 2.0 * pad - ascent - descent - (n - 1.0) * line_h);
    let first_baseline = y + pad + above + ascent;
    // Overflow into empty neighbours (single-line text, not merged).
    // Center Across Selection spans the empty Center Across cells to its right; the text stays within that run.
    let spans = st.align.h == HAlign::CenterAcross && !wrap && !merged && rot == 0;
    let across = if spans { center_across_width(&wb.styles, sh, c, merges) * b.k } else { 0.0 };
    let (mut clip_l, mut clip_r) = (x, x + w + across);
    if rotated && rot.abs() != 90 {
        // A slanted text is not cut at the sides of its cell, as the headings of narrow columns are written.
        if !merged {
            (clip_l, clip_r) = limits;
        }
    } else if !wrap && !merged && !is_num && !repeats && rot.abs() != 90 && across <= 0.0 && tw + 2.0 * pad + indent > w {
        let need = tw + 2.0 * pad + indent - w;
        (clip_l, clip_r) = extend_text_bounds(sh, c, merges, b.k, need, h_align, (clip_l, clip_r));
    }
    let clip_l = clip_l.max(limits.0);
    let clip_r = clip_r.min(limits.1);
    pg.save();
    pg.clip_rect(b.text_x(clip_l, clip_r - clip_l), y, (clip_r - clip_l).max(0.0), h);
    if rotated {
        let (deg, v_align) = ((rot as f32).clamp(-90.0, 90.0), st.align.v);
        let turned = Turned { lines: &lines, font, size, color, rise, ascent, descent, line_h, deg, h_align, v_align, pads: (pad, indent) };
        draw_turned(pg, b, &turned, rect);
        pg.restore();
        return;
    }
    if rot == 255 {
        let ascent = extents.map_or(size * 0.8, |e| e.0);
        let h_align = if matches!(st.align.h, HAlign::General) { None } else { Some(h_align) };
        let stacked = Stacked { lines: &lines, font, size, color, ascent, line_h, h_align, v_align: st.align.v, pads: (pad, indent), direction };
        draw_stacked(pg, b, &stacked, rect);
        pg.restore();
        return;
    }
    if let Some(segs) = &rich {
        let total: f32 = segs.iter().map(|s| s.width).sum();
        let lx = line_start(h_align, (x, w, across), (pad, indent), total);
        if first_baseline - size <= y + h && first_baseline >= y - line_h {
            draw_segments(pg, segs, (b.text_x(lx, total), first_baseline), direction);
        }
        pg.restore();
        return;
    }
    for (i, line) in lines.iter().enumerate() {
        let lw = gridcraft_pdf::text_width_with_direction(font, size, &line.text, line.direction);
        let lx = line_start(h_align, (x, w, across), (pad, indent), lw);
        let ly = first_baseline + i as f32 * (line_h + between) - rise;
        if ly - size > y + h || ly < y - line_h {
            continue;
        }
        let lx = b.text_x(lx, lw);
        pg.text_with_direction(Point::new(lx, ly), size, font, color, &line.text, line.direction);
        draw_lines(pg, (st.font.underline, st.font.strike), (lx, ly, lw), size, color);
    }
    pg.restore();
}
