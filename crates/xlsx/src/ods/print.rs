//! The print settings of a sheet as OpenDocument states them. The table names a master page, and
//! the master page names a page layout: the paper, margins, scale, centring, print options, page
//! order and first page number come from the layout, the header and footer from the master page
//! (with their Excel codes). The table itself states its print ranges and whether it is printed.

use craft_odf::style::{PageLayout, Styles};
use craft_odf::units;
use craft_xml::{El, Node};
use gridcraft_core::{CellRef, RangeRef};
use gridcraft_model::{DEFAULT_FONT_SIZE, NotePrintMode, Orientation, PageOrder, PrintSettings, paper};

use crate::ReadReport;

/// The distance of a header or footer from the page edge when the page has none: 1.3 cm, the
/// value LibreOffice's own export gives such a page, or the margin when that is smaller.
const DEFAULT_DISTANCE_IN: f32 = 1.3 / 2.54;
/// The longest a page side or margin may be, in inches; a larger length from a file is capped.
const MAX_INCHES: f32 = 200.0;
/// The most characters one header or footer part keeps. A cell's text is held to the same length
/// in every format; a longer part from a file is cut, and the cut is named.
const MAX_HF_CHARS: usize = 32_767;
/// The page layout name of the default master page.
pub(super) const DEFAULT_MASTER: &str = "Default";
/// The font size, in points, of header and footer text that states none, and the least height of
/// a line: LibreOffice lays out every line at least this tall (measured: 8 pt text takes a 10 pt line).
pub(super) const TEXT_PT: f32 = 10.0;

/// One paragraph of a header or footer region, as far as its height depends on it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Para {
    /// Whether the paragraph has text or a field. An empty paragraph has neither.
    pub(super) text: bool,
    /// The largest font size of its text, in points.
    pub(super) largest: f32,
    /// The font size of its last text, in points: an empty paragraph after it is as tall as this.
    pub(super) last: f32,
}

/// The height in points of one region: each paragraph is one line, as tall as its largest text, or,
/// when it is empty, as tall as the text before it in the region. No line is shorter than [`TEXT_PT`].
/// An empty paragraph with no text before it in the region takes the document's default font size,
/// which the files this crate writes carry as their default cell style (measured with LibreOffice:
/// a leading empty paragraph before 10 pt text makes a header 21 pt tall). Measured on this build:
/// `[10 pt, empty, 20 pt]` is 40 pt, and an empty paragraph after 20 pt text is 20 pt.
pub(super) fn region_pt(paras: &[Para]) -> f32 {
    let mut before = DEFAULT_FONT_SIZE;
    let mut total = 0.0;
    for p in paras {
        if p.text {
            before = p.last;
            total += p.largest.max(TEXT_PT);
        } else {
            total += before.max(TEXT_PT);
        }
    }
    total
}

/// The height in inches that a header or footer part adds to its margin, from its regions: the
/// tallest region that has text. A region with no text has no height, so a part with no text adds
/// nothing (both measured with LibreOffice's XLSX export).
pub(super) fn part_height_in(regions: &[Vec<Para>]) -> f32 {
    let tallest = regions.iter().filter(|r| r.iter().any(|p| p.text)).map(|r| region_pt(r)).fold(0.0_f32, f32::max);
    tallest / 72.0
}

/// The part of a header or footer that LibreOffice lays out in the margin: the first-page part when
/// the first page differs, else the even-page part when the pages differ by side, else the default
/// part. The other parts do not move the body (measured: with the pages differing by side, an empty
/// even-page part adds nothing even when the default part has text).
pub(super) fn counted_part<'a>(default: &'a str, first: &'a str, even: &'a str, different_first: bool, different_odd_even: bool) -> &'a str {
    if different_first {
        first
    } else if different_odd_even {
        even
    } else {
        default
    }
}

/// The name of the master page a table names, or the default master page when it names none.
pub(super) fn master_name(styles: &Styles, table_style: Option<&str>) -> String {
    table_style.and_then(|n| styles.style("table", n)).and_then(|s| s.master_page.clone()).unwrap_or_else(|| DEFAULT_MASTER.to_string())
}

/// A length in points from a length with a unit, or none when it is missing or unreadable.
fn points(value: Option<&str>) -> Option<f64> {
    let pt = units::length_pt(value?)?;
    (pt.is_finite() && pt >= 0.0).then_some(pt)
}

/// A length in inches, capped at [`MAX_INCHES`].
fn inches(value: Option<&str>) -> Option<f32> {
    points(value).map(|pt| ((pt / 72.0) as f32).min(MAX_INCHES))
}

/// A percentage such as `85%`.
fn percent(value: Option<&str>) -> Option<u16> {
    let v: f64 = value?.trim().strip_suffix('%')?.trim().parse().ok()?;
    v.is_finite().then(|| v.round().clamp(10.0, 400.0) as u16)
}

/// Reads the page setup of master page `master` into `print`. A master page or layout that is
/// missing leaves the settings as they are.
pub(super) fn page_setup(styles: &Styles, master: &str, print: &mut PrintSettings, report: &mut ReadReport) {
    let Some(el) = styles.master_page(master) else { return };
    let Some(layout) = el.attr("style:page-layout-name").and_then(|n| styles.page_layout(n)) else { return };
    let props = layout.page.as_ref();
    let attr = |name: &str| props.and_then(|p| p.attr(name));
    let landscape = attr("style:print-orientation") == Some("landscape");
    print.orientation = if landscape { Orientation::Landscape } else { Orientation::Portrait };
    if let (Some(w), Some(h)) = (points(attr("fo:page-width")), points(attr("fo:page-height"))) {
        // The page as it prints is the paper turned for a landscape page.
        let (w, h) = if landscape { (h as f32, w as f32) } else { (w as f32, h as f32) };
        match paper::for_size(w, h) {
            Some(name) => print.paper = name.to_string(),
            None => {
                print.paper = nearest_paper(w, h).to_string();
                report.warn(format!("A page of {:.2} x {:.2} in is no known paper; the nearest, {}, is used.", w / 72.0, h / 72.0, print.paper));
            }
        }
    }
    // The header and footer come first: whether they have text decides the margins.
    read_header_footer(el, styles, print, report);
    read_margins(layout, el, print);
    read_scale(attr("style:scale-to"), attr("style:scale-to-X"), attr("style:scale-to-Y"), print, report);
    if attr("style:scale-to-pages").is_some() {
        report.warn("A fit to a total number of pages is not read; the sheet prints at its own scale.");
    }
    match attr("style:table-centering") {
        Some("horizontal") => print.center_h = true,
        Some("vertical") => print.center_v = true,
        Some("both") => (print.center_h, print.center_v) = (true, true),
        _ => {}
    }
    for token in attr("style:print").unwrap_or_default().split_whitespace() {
        match token {
            "grid" => print.gridlines = true,
            "headers" => print.headings = true,
            "annotations" => print.note_print_mode = Some(NotePrintMode::AsDisplayed),
            _ => {}
        }
    }
    if let Some(order) = attr("style:print-page-order") {
        print.page_order = if order == "ltr" { PageOrder::OverThenDown } else { PageOrder::DownThenOver };
    }
    print.first_page_number = attr("style:first-page-number").and_then(|n| n.parse::<u32>().ok()).filter(|n| *n <= 1_048_576);
}

/// The paper of the least distance from a page `w` by `h` points, in either orientation.
fn nearest_paper(w: f32, h: f32) -> &'static str {
    let distance = |pw: f32, ph: f32| ((pw - w).abs() + (ph - h).abs()).min((pw - h).abs() + (ph - w).abs());
    paper::PAPERS.iter().min_by(|a, b| distance(a.1, a.2).total_cmp(&distance(b.1, b.2))).map_or("Letter", |p| p.0)
}

/// The margins: the left and right ones as they are; the top and bottom ones as LibreOffice places
/// the body: the header (footer) distance, then the spacing below the header (above the footer), then
/// one line of text when the part counts one (see [`line_counts`]). The minimum height of a header
/// or footer does not move the body (measured on this build: a larger minimum changes nothing).
fn read_margins(layout: &PageLayout, master: &El, print: &mut PrintSettings) {
    let page = layout.page.as_ref();
    let attr = |name: &str| page.and_then(|p| p.attr(name));
    if let Some(v) = inches(attr("fo:margin-left")) {
        print.margins[0] = v;
    }
    if let Some(v) = inches(attr("fo:margin-right")) {
        print.margins[1] = v;
    }
    let spacing = |part: &Option<El>, name: &str| part.as_ref().and_then(|p| inches(p.attr(name))).unwrap_or(0.0);
    let header_on = shown(master, "style:header").is_some();
    let footer_on = shown(master, "style:footer").is_some();
    let top = inches(attr("fo:margin-top")).unwrap_or(0.0);
    let bottom = inches(attr("fo:margin-bottom")).unwrap_or(0.0);
    if header_on {
        let height = part_height(&print.header, &print.first_header, &print.even_header, print);
        print.margins[4] = top;
        print.margins[2] = (top + spacing(&layout.header, "fo:margin-bottom") + height).min(MAX_INCHES);
    } else {
        print.margins[4] = DEFAULT_DISTANCE_IN.min(top);
        print.margins[2] = top;
    }
    if footer_on {
        let height = part_height(&print.footer, &print.first_footer, &print.even_footer, print);
        print.margins[5] = bottom;
        print.margins[3] = (bottom + spacing(&layout.footer, "fo:margin-top") + height).min(MAX_INCHES);
    } else {
        print.margins[5] = DEFAULT_DISTANCE_IN.min(bottom);
        print.margins[3] = bottom;
    }
}

/// The height in inches the counted part of a header or footer adds to its margin (see
/// [`counted_part`] and [`part_height_in`]). The writer computes the same height for the same text.
fn part_height(default: &str, first: &str, even: &str, print: &PrintSettings) -> f32 {
    let text = counted_part(default, first, even, print.different_first, print.different_odd_even);
    super::write::print::text_height_in(text)
}

/// The scale: a percentage, or the pages wide and tall a fit asks for (an absent side is automatic).
fn read_scale(percent_text: Option<&str>, wide: Option<&str>, tall: Option<&str>, print: &mut PrintSettings, report: &mut ReadReport) {
    let pages = |v: Option<&str>| v.and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0).min(32767) as u16;
    if wide.is_some() || tall.is_some() {
        print.fit_to = Some((pages(wide), pages(tall)));
        return;
    }
    print.fit_to = None;
    print.scale = percent(percent_text).unwrap_or(100);
    if percent_text.is_some() && percent(percent_text).is_none() {
        report.warn("A scale that is not a percentage is read as 100 %.");
    }
    let stated = percent_text.and_then(|t| t.trim().strip_suffix('%')).and_then(|v| v.trim().parse::<f64>().ok());
    if stated.is_some_and(|v| v.is_finite() && !(10.0..=400.0).contains(&v)) {
        report.warn("A scale outside 10 to 400 % is read at the nearest of those limits.");
    }
}

/// The header or footer element `name` of a master page, when it is shown: absent or hidden ones
/// are none.
fn shown<'a>(master: &'a El, name: &str) -> Option<&'a El> {
    master.child(name).filter(|e| e.attr("style:display") != Some("false"))
}

/// The header and footer of the master page: the odd pages' (and every page's, unless the others
/// are shown), the even pages' and the first page's.
fn read_header_footer(master: &El, styles: &Styles, print: &mut PrintSettings, report: &mut ReadReport) {
    let mut lost = Lost::default();
    let parts = [
        ("style:header", &mut print.header),
        ("style:footer", &mut print.footer),
        ("style:header-left", &mut print.even_header),
        ("style:footer-left", &mut print.even_footer),
        ("style:header-first", &mut print.first_header),
        ("style:footer-first", &mut print.first_footer),
    ];
    for (name, slot) in parts {
        *slot = shown(master, name).map(|el| part_code(el, styles, &mut lost)).unwrap_or_default();
    }
    print.different_first = shown(master, "style:header-first").is_some() || shown(master, "style:footer-first").is_some();
    print.different_odd_even = shown(master, "style:header-left").is_some() || shown(master, "style:footer-left").is_some();
    if lost.fields {
        report.warn("Header and footer fields that Excel has no code for (title, chapter, author) are left out.");
    }
    if lost.digit_sizes {
        report.warn("A header or footer font size that a digit follows has no Excel code (the code takes the digit too), so it is left out.");
    }
    if lost.long {
        report.warn(format!("A header or footer longer than {MAX_HF_CHARS} characters is cut to that length."));
    }
}

/// What the reader left out of the header and footer parts, named once in the report.
#[derive(Default)]
struct Lost {
    /// Fields Excel has no code for (title, chapter, author...), and their text.
    fields: bool,
    /// A font size that the text after it starts with a digit: Excel's size code has no end, so the
    /// digit would be read as part of the size.
    digit_sizes: bool,
    /// A part longer than [`MAX_HF_CHARS`], which is cut.
    long: bool,
}

/// The Excel code of a header or footer part: its left, centre and right regions in that order,
/// or, without regions, its paragraphs in the centre.
fn part_code(el: &El, styles: &Styles, lost: &mut Lost) -> String {
    const REGIONS: [(&str, &str); 3] = [("style:region-left", "&L"), ("style:region-center", "&C"), ("style:region-right", "&R")];
    let mut out = String::new();
    if el.elements().any(|c| REGIONS.iter().any(|(tag, _)| c.name == *tag)) {
        for (tag, section) in REGIONS {
            if let Some(region) = el.child(tag) {
                let body = paragraphs(region, styles, lost);
                if !body.is_empty() {
                    out.push_str(section);
                    out.push_str(&body);
                }
            }
        }
    } else {
        let body = paragraphs(el, styles, lost);
        if !body.is_empty() {
            out.push_str("&C");
            out.push_str(&body);
        }
    }
    if out.chars().count() > MAX_HF_CHARS {
        lost.long = true;
    }
    out.chars().take(MAX_HF_CHARS).collect()
}

/// The paragraphs of a region joined with line feeds. An empty paragraph keeps its line: the joined
/// text has one line feed between each two paragraphs, even when the first is empty.
fn paragraphs(region: &El, styles: &Styles, lost: &mut Lost) -> String {
    let mut out = String::new();
    let mut fmt = Format::default();
    for (index, p) in region.elements().filter(|e| e.name == "text:p" || e.name == "text:h").enumerate() {
        if index > 0 {
            out.push('\n');
        }
        inline(p, styles, &Format::default(), &mut fmt, &mut out, lost);
    }
    out
}

/// The font state an Excel code sets: the codes of a run change it to the run's own state.
#[derive(Clone, Debug, Default, PartialEq)]
struct Format {
    name: Option<String>,
    size: Option<u32>,
    bold: bool,
    italic: bool,
    underline: bool,
    /// Double underline (`&E`), which Excel's codes keep apart from the single one.
    double: bool,
    color: Option<String>,
}

impl Format {
    /// The codes that turn the state into `want`: a name or colour when `want` states one, the size
    /// (the default size when `want` states none, so a size that ends is reset), and the toggles
    /// where the state differs. `next` is the first character of the text the codes come before: a
    /// size code is not written in front of a digit, which it would take.
    fn change(&mut self, want: &Format, next: Option<char>, out: &mut String, lost: &mut Lost) {
        if want.name.is_some() && want.name != self.name {
            let name = want.name.as_deref().unwrap_or_default().replace('"', "'");
            out.push_str(&format!("&\"{name}\""));
            self.name = want.name.clone();
        }
        // A size the run states is written when it differs from the state. A run that states none
        // is the default size, so a size code before it is reset to the default.
        let default = TEXT_PT as u32;
        let size = match want.size {
            Some(pt) if self.size != Some(pt) => Some(pt),
            None if self.size.is_some_and(|pt| pt != default) => Some(default),
            _ => None,
        };
        if let Some(pt) = size {
            if next.is_some_and(|c| c.is_ascii_digit()) {
                lost.digit_sizes = true;
            } else {
                out.push_str(&format!("&{pt}"));
                self.size = Some(pt);
            }
        }
        if want.bold != self.bold {
            out.push_str("&B");
            self.bold = want.bold;
        }
        if want.italic != self.italic {
            out.push_str("&I");
            self.italic = want.italic;
        }
        if want.underline != self.underline {
            out.push_str("&U");
            self.underline = want.underline;
        }
        if want.double != self.double {
            out.push_str("&E");
            self.double = want.double;
        }
        if want.color.is_some() && want.color != self.color {
            out.push_str(&format!("&K{}", want.color.as_deref().unwrap_or("000000")));
            self.color = want.color.clone();
        }
    }
}

/// The runs, fields and spaces of a paragraph or span as Excel codes and text. `want` is the
/// formatting of the text directly inside `el`: a span's own, else the paragraph's default.
fn inline(el: &El, styles: &Styles, want: &Format, fmt: &mut Format, out: &mut String, lost: &mut Lost) {
    for node in &el.children {
        // A part this long is cut whatever follows, and a few elements can stand for many spaces.
        if out.len() > 4 * MAX_HF_CHARS {
            return;
        }
        match node {
            Node::Text(t) | Node::CData(t) => {
                fmt.change(want, t.chars().next(), out, lost);
                push_text(out, t);
            }
            Node::Comment(_) | Node::Pi { .. } => {}
            Node::El(c) => match c.name.as_str() {
                "text:span" | "text:a" => {
                    let run = c.attr("text:style-name").map(|s| run_format(styles, s)).unwrap_or_default();
                    inline(c, styles, &run, fmt, out, lost);
                }
                "text:s" => {
                    fmt.change(want, None, out, lost);
                    let count = c.attr("text:c").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).clamp(1, 1024);
                    out.push_str(&" ".repeat(count));
                }
                "text:tab" => out.push('\t'),
                "text:line-break" => out.push('\n'),
                "text:page-number" | "text:page-count" | "text:date" | "text:time" | "text:sheet-name" | "text:file-name" => {
                    fmt.change(want, None, out, lost);
                    out.push_str(field_code(c));
                }
                _ => {
                    // Fields Excel has no code for (title, chapter, author...) are left out, and
                    // their text with them.
                    lost.fields |= c.name.starts_with("text:");
                    inline(c, styles, want, fmt, out, lost);
                }
            },
        }
    }
}

/// The Excel code of a field element.
fn field_code(field: &El) -> &'static str {
    match field.name.as_str() {
        "text:page-number" => "&P",
        "text:page-count" => "&N",
        "text:date" => "&D",
        "text:time" => "&T",
        "text:sheet-name" => "&A",
        _ => match field.attr("text:display") {
            Some("full" | "path") => "&Z",
            _ => "&F",
        },
    }
}

/// The formatting a text style states: its font, size, bold, italic, underline and colour. A
/// property the style does not state is left out of the run.
fn run_format(styles: &Styles, style: &str) -> Format {
    let props = styles.resolve("text", Some(style));
    let get = |attr: &str| props.get("style:text-properties", attr);
    // LibreOffice writes a double line as a solid style with the type `double`; this writer's own
    // files state the style `double`. Either one is the double underline.
    let style_underline = get("style:text-underline-style");
    let double = style_underline == Some("double") || get("style:text-underline-type") == Some("double");
    Format {
        name: get("style:font-name").or_else(|| get("fo:font-family")).map(|n| n.trim().trim_matches(|c| c == '\'' || c == '"').to_string()),
        size: get("fo:font-size").and_then(units::length_pt).filter(|pt| pt.is_finite() && *pt > 0.0).map(|pt| (pt.round() as u32).clamp(1, 409)),
        bold: get("fo:font-weight") == Some("bold"),
        italic: get("fo:font-style") == Some("italic"),
        underline: !double && style_underline.is_some_and(|u| u != "none" && u != "double"),
        double,
        color: get("fo:color").map(|c| c.trim_start_matches('#').to_uppercase()).filter(|c| c.len() == 6 && c.chars().all(|x| x.is_ascii_hexdigit())),
    }
}

/// Excel text: `&` doubled, everything else as it is.
fn push_text(out: &mut String, text: &str) {
    for c in text.chars() {
        if c == '&' {
            out.push('&');
        }
        out.push(c);
    }
}

/// The print ranges of the table's `table:print-ranges` (a space-separated list such as
/// `Sheet.A1:Sheet.B2`), each as a range. An entry that is no cell range is left out. A sheet name
/// with a space is quoted (`'My Sheet'.A1:'My Sheet'.B2`), so the list is split outside quotes only.
pub(super) fn print_ranges(text: &str) -> Vec<RangeRef> {
    split_outside_quotes(text, char::is_whitespace).into_iter().filter(|t| !t.is_empty()).filter_map(range_of).collect()
}

/// One cell range in OpenDocument spelling: an optional sheet name before each corner (`$'A b'.$A$1`),
/// the second corner optionally without its sheet (`.$B$2`).
fn range_of(text: &str) -> Option<RangeRef> {
    let (a, b) = match split_outside_quotes(text, |c| c == ':').as_slice() {
        [one] => (*one, *one),
        [a, b] => (*a, *b),
        _ => return None,
    };
    Some(RangeRef::new(corner(a)?, corner(b)?))
}

/// `text` cut at each character `is_sep` accepts, outside single quotes. A quoted sheet name keeps
/// its separators, and a quote inside it is written twice (`'It''s'`), so the quotes stay balanced.
fn split_outside_quotes(text: &str, is_sep: impl Fn(char) -> bool) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut quoted = false;
    let mut start = 0;
    for (at, c) in text.char_indices() {
        if c == '\'' {
            quoted = !quoted;
        } else if !quoted && is_sep(c) {
            parts.push(&text[start..at]);
            start = at + c.len_utf8();
        }
    }
    parts.push(&text[start..]);
    parts
}

fn corner(text: &str) -> Option<CellRef> {
    let cell = match text.rfind('.') {
        Some(dot) => &text[dot + 1..],
        None => text,
    };
    CellRef::parse(&cell.replace('$', ""))
}
