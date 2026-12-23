use super::layout::SheetLayout;
use super::{Page, Value, Workbook};
use gridcraft_model::{Color, Underline, VertAlign};

/// Side margin of headers and footers, in points, when Align with Page Margins is off.
pub(super) const HF_FIXED_SIDE_MARGIN: f32 = 0.7 * 72.0;

// ---------------------------------------------------------------- header / footer

/// Values for header/footer codes.
#[derive(Clone, Debug, Default)]
pub struct HfContext {
    pub page: usize,
    pub pages: usize,
    pub sheet: String,
    pub file: String,
    pub path: String,
    pub date: String,
    pub time: String,
}

/// Today's date and the current time as headers and footers show them (`&D`, `&T`), the way the workbook's region writes both.
pub fn hf_date_time(wb: &Workbook) -> (String, String) {
    let now = gridcraft_core::date::serial_in_system(wb.date_system, gridcraft_calc::now_serial());
    let date = crate::display::format(&Value::Number(now.floor()), "m/d/yyyy", wb).text;
    let time = crate::display::format(&Value::Number(now), wb.region.short_time, wb).text;
    (date, time)
}

/// Header/footer codes and the field names the Page Layout view shows for them while editing.
pub const HF_FIELDS: [(char, &str); 8] = [
    ('P', "&[Page]"),
    ('N', "&[Pages]"),
    ('D', "&[Date]"),
    ('T', "&[Time]"),
    ('Z', "&[Path]"),
    ('F', "&[File]"),
    ('A', "&[Tab]"),
    ('G', "&[Picture]"),
];

/// Splits a header/footer string into its raw left, centre and right sections (codes kept).
/// Text before the first `&L`/`&C`/`&R` belongs to the centre, as when printing.
pub fn split_header_footer(spec: &str) -> [String; 3] {
    let mut out: [String; 3] = Default::default();
    let mut cur = 1usize;
    let chars: Vec<char> = spec.chars().take(10_000).collect();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        let next = chars.get(i + 1).copied();
        let sec = cur.min(2);
        match (c, next) {
            ('&', Some('L' | 'l')) => cur = 0,
            ('&', Some('C' | 'c')) => cur = 1,
            ('&', Some('R' | 'r')) => cur = 2,
            ('&', Some('"')) => {
                // &"Font,Style" is kept whole.
                let end = chars[i + 2..].iter().position(|ch| *ch == '"').map_or(chars.len(), |p| i + 3 + p);
                out[sec].extend(&chars[i..end.min(chars.len())]);
                i = end;
                continue;
            }
            ('&', Some(n)) => {
                out[sec].push('&');
                out[sec].push(n);
            }
            ('&', None) => {}
            (ch, _) => {
                out[sec].push(ch);
                i += 1;
                continue;
            }
        }
        i += 2;
    }
    out
}

/// Joins raw left, centre and right sections into one header/footer string.
pub fn join_header_footer(sections: &[String; 3]) -> String {
    let mut s = String::new();
    for (code, text) in ["&L", "&C", "&R"].iter().zip(sections) {
        if !text.is_empty() {
            s.push_str(code);
            s.push_str(text);
        }
    }
    s
}

/// A raw section as the user edits it: `&P` shows as `&[Page]`, `&N` as `&[Pages]`, and so on.
pub fn codes_to_fields(raw: &str) -> String {
    let mut out = String::new();
    let mut it = raw.chars().peekable();
    while let Some(c) = it.next() {
        if c != '&' {
            out.push(c);
            continue;
        }
        // A dangling `&` at the end is dropped (printing ignores it too).
        if let Some(n) = it.next() {
            match HF_FIELDS.iter().find(|(code, _)| *code == n.to_ascii_uppercase()) {
                Some((_, field)) => out.push_str(field),
                None => {
                    out.push('&');
                    out.push(n);
                }
            }
        }
    }
    out
}

/// The inverse of [`codes_to_fields`]: field names become codes again; a dangling `&` at the end
/// becomes a literal ampersand so it can't swallow the next section's code.
pub fn fields_to_codes(text: &str) -> String {
    let chars: Vec<char> = text.chars().take(10_000).collect();
    let mut out = String::new();
    let mut i = 0;
    while let Some(&c) = chars.get(i) {
        if c != '&' {
            out.push(c);
            i += 1;
            continue;
        }
        if chars.get(i + 1) == Some(&'&') {
            out.push_str("&&");
            i += 2;
            continue;
        }
        let rest: String = chars[i..].iter().take(12).collect();
        if let Some((code, field)) = HF_FIELDS.iter().find(|(_, f)| rest.starts_with(f)) {
            out.push('&');
            out.push(*code);
            i += field.chars().count();
            continue;
        }
        if i + 1 == chars.len() {
            out.push_str("&&");
        } else {
            out.push('&');
        }
        i += 1;
    }
    out
}

/// A stretch of a header or a footer that has one look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HfRun {
    pub text: String,
    /// The family and the size its codes ask for; without them it has the workbook's own.
    pub font: Option<String>,
    pub size: Option<f32>,
    pub bold: bool,
    pub italic: bool,
    pub underline: Underline,
    pub strike: bool,
    pub vert: VertAlign,
    pub color: Color,
}

impl HfRun {
    fn looks_like(&self, other: &HfRun) -> bool {
        let look = |run: &HfRun| (run.size, run.bold, run.italic, run.underline, run.strike, run.vert, run.color);
        self.font == other.font && look(self) == look(other)
    }

    /// The code `&"Family,Style"`: a hyphen is the workbook's own family. Excel writes the name of the style in the
    /// language it runs in.
    fn take_font(&mut self, code: &str) {
        let (family, style) = code.rsplit_once(',').unwrap_or((code, ""));
        self.font = Some(family.trim()).filter(|name| !name.is_empty() && *name != "-").map(str::to_string);
        let style = style.to_lowercase();
        self.bold = ["bold", "negrit", "gras", "fett", "vet"].iter().any(|word| style.contains(word));
        self.italic = ["italic", "oblique", "cursiv", "kursiv", "italique", "corsivo", "itálic", "cursief"].iter().any(|word| style.contains(word));
    }

    /// The code `&K` with the colour `code` begins with (`RRGGBB`, or a colour of the theme and its tint in hundredths,
    /// `TT+NNN`), and how many characters it takes.
    fn take_color(&mut self, code: &str) -> usize {
        let Some(code) = code.get(..6) else { return code.chars().count() };
        let signed = matches!(code.as_bytes()[2], b'+' | b'-');
        let theme = || signed.then_some((code.get(..2)?.parse::<u8>().ok()?, code.get(2..)?.parse::<i16>().ok()?));
        if let Some((slot, tint)) = theme() {
            self.color = Color::Theme(slot, tint.clamp(-100, 100) * 10);
        } else if let Some(color) = Color::from_hex(code) {
            self.color = color;
        }
        6
    }
}

/// One header/footer section: its text and whether `&B` made it bold, and the same text in its stretches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HfSection {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub size: Option<f32>,
    pub runs: Vec<HfRun>,
}

/// Most bytes one section's expanded text may hold. A code like `&A` adds the whole sheet name
/// (or file path) each time it appears, and a JSON workbook's names have no length limit.
const MAX_SECTION_BYTES: usize = 64 * 1024;

/// Appends `s` in the look of `now` unless the section would pass [`MAX_SECTION_BYTES`]; what doesn't fit is left out.
fn say(section: &mut HfSection, now: &HfRun, s: &str) {
    if section.text.len().saturating_add(s.len()) > MAX_SECTION_BYTES || s.is_empty() {
        return;
    }
    section.text.push_str(s);
    match section.runs.last_mut().filter(|run| run.looks_like(now)) {
        Some(run) => run.text.push_str(s),
        None => section.runs.push(HfRun { text: s.to_string(), ..now.clone() }),
    }
}

/// Expands a header/footer string into its left, centre and right sections.
pub fn expand_header_footer(spec: &str, cx: &HfContext) -> [HfSection; 3] {
    let mut out: [HfSection; 3] = Default::default();
    // the look of what comes next in each section
    let mut looks: [HfRun; 3] = Default::default();
    let mut cur = 1usize;
    let chars: Vec<char> = spec.chars().take(10_000).collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let (sec, now) = (&mut out[cur.min(2)], &mut looks[cur.min(2)]);
        if c != '&' {
            say(sec, now, c.encode_utf8(&mut [0; 4]));
            i += 1;
            continue;
        }
        let Some(&code) = chars.get(i + 1) else { break };
        i += 2;
        let toggled = |on: bool, line: Underline| if on { Underline::None } else { line };
        match code {
            'L' | 'l' => cur = 0,
            'C' | 'c' => cur = 1,
            'R' | 'r' => cur = 2,
            'P' | 'p' => {
                // &P, &P+n, &P-n
                let mut n = cx.page as i64;
                if let Some(&sign) = chars.get(i)
                    && (sign == '+' || sign == '-')
                {
                    let digits: String = chars[i + 1..].iter().take_while(|d| d.is_ascii_digit()).take(6).collect();
                    if let Ok(d) = digits.parse::<i64>() {
                        n = if sign == '+' { n + d } else { n - d };
                        i += 1 + digits.len();
                    }
                }
                say(sec, now, &n.to_string());
            }
            'N' | 'n' => say(sec, now, &cx.pages.to_string()),
            'D' | 'd' => say(sec, now, &cx.date),
            'T' | 't' => say(sec, now, &cx.time),
            'A' | 'a' => say(sec, now, &cx.sheet),
            'F' | 'f' => say(sec, now, &cx.file),
            'Z' | 'z' => say(sec, now, &cx.path),
            '&' => say(sec, now, "&"),
            'B' | 'b' => now.bold = !now.bold,
            'I' | 'i' => now.italic = !now.italic,
            'U' | 'u' => now.underline = toggled(now.underline == Underline::Single, Underline::Single),
            'E' | 'e' => now.underline = toggled(now.underline == Underline::Double, Underline::Double),
            'S' | 's' => now.strike = !now.strike,
            'X' | 'x' => now.vert = if now.vert == VertAlign::Superscript { VertAlign::Baseline } else { VertAlign::Superscript },
            'Y' | 'y' => now.vert = if now.vert == VertAlign::Subscript { VertAlign::Baseline } else { VertAlign::Subscript },
            '"' => {
                let rest: String = chars[i..].iter().take_while(|c| **c != '"').collect();
                now.take_font(&rest);
                i += rest.chars().count() + 1;
            }
            d if d.is_ascii_digit() => {
                let digits: String = std::iter::once(d).chain(chars[i..].iter().copied().take_while(char::is_ascii_digit)).take(3).collect();
                i += digits.len() - 1;
                if let Ok(v) = digits.parse::<f32>() {
                    now.size = Some(v.clamp(1.0, 409.0));
                }
            }
            'K' | 'k' => i += now.take_color(&chars[i.min(chars.len())..].iter().take(6).collect::<String>()),
            // The outline, the shadow and the picture: not rendered.
            _ => {}
        }
        (sec.bold, sec.italic, sec.size) = (now.bold, now.italic, now.size);
    }
    out
}

/// The lines of a section, each one in its stretches.
fn lines_of(section: &HfSection) -> Vec<Vec<HfRun>> {
    let mut lines = vec![Vec::new()];
    for run in &section.runs {
        for (at, text) in run.text.split('\n').enumerate() {
            if at > 0 {
                lines.push(Vec::new());
            }
            if let Some(line) = lines.last_mut().filter(|_| !text.is_empty()) {
                line.push(HfRun { text: text.to_string(), ..run.clone() });
            }
        }
    }
    lines.truncate(20);
    lines
}

pub(super) fn draw_header_footer(pg: &mut Page, lay: &SheetLayout, which: gridcraft_model::HfPage, cx: &HfContext, wb: &Workbook) {
    let [_, _, _, _, hm, fm] = lay.margins;
    let (l, r) = lay.hf_sides();
    let text_scale = lay.hf_text_scale();
    let own = wb.styles.get(gridcraft_model::StyleId::DEFAULT).font.size;
    let size_of = |run: &HfRun| run.size.unwrap_or(own).clamp(1.0, 72.0) * text_scale;
    for (spec, header) in [(lay.settings.hf(which, false), true), (lay.settings.hf(which, true), false)] {
        if spec.is_empty() {
            continue;
        }
        for (i, sec) in expand_header_footer(spec, cx).iter().enumerate() {
            if sec.text.trim().is_empty() {
                continue;
            }
            let lines = lines_of(sec);
            // a line without words is as high as the ones around it
            let highest = |line: &[HfRun]| line.iter().map(size_of).fold(0.0, f32::max);
            let usual = lines.iter().map(|line| highest(line)).fold(0.0, f32::max);
            let sizes: Vec<f32> = lines.iter().map(|line| highest(line)).map(|size| if size > 0.0 { size } else { usual }).collect();
            let mut top = if header { hm } else { lay.page_h - fm - sizes.iter().sum::<f32>() * 1.2 };
            for (line, size) in lines.iter().zip(sizes) {
                let y = top + size * if header { 0.8 } else { 0.98 };
                top += size * 1.2;
                let pieces: Vec<HfPiece> = line.iter().map(|run| HfPiece::of(run, lay, wb, size_of(run))).collect();
                let width: f32 = pieces.iter().map(|piece| piece.width).sum();
                let mut x = match i {
                    0 => l,
                    1 => (lay.page_w - width) / 2.0,
                    _ => lay.page_w - r - width,
                };
                for (piece, run) in pieces.iter().zip(line) {
                    piece.draw(pg, run, x, y);
                    x += piece.width;
                }
            }
        }
    }
}

/// A stretch of a header or footer as it is printed.
struct HfPiece {
    font: gridcraft_pdf::Font,
    size: f32,
    /// How far above the line it stands.
    rise: f32,
    color: [u8; 3],
    width: f32,
}

impl HfPiece {
    fn of(run: &HfRun, lay: &SheetLayout, wb: &Workbook, nominal: f32) -> HfPiece {
        let font = match &run.font {
            Some(name) => lay.fonts.font(name, run.bold, run.italic),
            None => lay.fonts.plain(run.bold, run.italic),
        };
        let (size, rise) = match run.vert {
            VertAlign::Superscript => (nominal * 0.65, nominal * 0.35),
            VertAlign::Subscript => (nominal * 0.65, -nominal * 0.1),
            VertAlign::Baseline => (nominal, 0.0),
        };
        HfPiece {
            font,
            size,
            rise,
            color: run.color.resolve(&wb.theme).unwrap_or([0, 0, 0]),
            width: gridcraft_pdf::text_width(font, size, &run.text),
        }
    }

    fn draw(&self, pg: &mut Page, run: &HfRun, x: f32, line: f32) {
        let (y, thick) = (line - self.rise, (self.size * 0.06).max(0.2));
        pg.text(x, y, self.size, self.font, self.color, &run.text);
        let mut under = |down: f32| pg.stroke_line(x, y + self.size * down, x + self.width, y + self.size * down, thick, self.color);
        if run.underline != Underline::None {
            under(0.12);
        }
        if run.underline == Underline::Double {
            under(0.24);
        }
        if run.strike {
            under(-0.3);
        }
    }
}
