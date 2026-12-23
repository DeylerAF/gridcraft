//! The page setup the writer puts in an `.ods` file. Each different set of page settings is one
//! page layout and one master page (the default settings are `Default`); a sheet names the master
//! its settings stand for. A header or footer is written as the regions and fields OpenDocument
//! has: Excel's section and field codes are turned into them here, and the codes ODF has no
//! place for are counted as losses.

use std::collections::BTreeMap;
use std::iter::Peekable;
use std::str::Chars;

use gridcraft_core::RangeRef;
use gridcraft_model::{NotePrintMode, Orientation, PageOrder, PrintSettings, Workbook, paper};

use super::Losses;
use super::styles::Autos;
use super::text::inline_text;
use crate::ods::print::{Para, TEXT_PT, counted_part, part_height_in};

/// The master page of the default page settings.
pub(super) const DEFAULT_MASTER: &str = "Default";
/// The layout of the default page settings.
const DEFAULT_LAYOUT: &str = "pm1";
/// The notes of the margins the file cannot hold exactly (see [`Losses::gaps`]).
const HEADER_DISTANCE: &str = "a header distance larger than the top margin is written as the top margin";
const FOOTER_DISTANCE: &str = "a footer distance larger than the bottom margin is written as the bottom margin";
const HEADER_LINE: &str = "a header area shorter than its text makes the top margin larger than asked";
const FOOTER_LINE: &str = "a footer area shorter than its text makes the bottom margin larger than asked";
/// The scale range of a percentage scale, in percent: the range LibreOffice and Excel both use.
const SCALE_RANGE: std::ops::RangeInclusive<u16> = 10..=400;

/// One master page and its layout, as XML.
struct Master {
    name: String,
    layout_xml: String,
    master_xml: String,
}

/// The master pages of a workbook, in the order they are written, and the one each sheet names.
pub(super) struct Pages {
    masters: Vec<Master>,
    /// The master's index by the page settings it stands for (see [`key`]).
    index: BTreeMap<String, usize>,
    /// The text styles of the header and footer runs, which `styles.xml` holds.
    pub(super) autos: Autos,
}

impl Pages {
    /// The master pages of `wb`: the default one first, then one per other set of page settings.
    pub(super) fn of(wb: &Workbook, losses: &mut Losses) -> Pages {
        let mut pages = Pages { masters: Vec::new(), index: BTreeMap::new(), autos: Autos::default() };
        pages.add(&PrintSettings::default(), losses);
        for sheet in &wb.sheets {
            pages.add(&sheet.print, losses);
        }
        pages
    }

    /// The index of the master for `print`, adding one when its settings are new.
    fn add(&mut self, print: &PrintSettings, losses: &mut Losses) -> usize {
        let k = key(print);
        if let Some(index) = self.index.get(&k) {
            return *index;
        }
        let n = self.masters.len();
        let (name, layout) =
            if n == 0 { (DEFAULT_MASTER.to_string(), DEFAULT_LAYOUT.to_string()) } else { (format!("Print{n}"), format!("pm{}", n + 1)) };
        let layout_xml = layout_xml(&layout, print, losses);
        let master_xml = master_xml(&name, &layout, print, &mut self.autos, losses);
        self.masters.push(Master { name, layout_xml, master_xml });
        self.index.insert(k, n);
        n
    }

    /// The name of the master page `print` stands for.
    pub(super) fn master_name(&self, print: &PrintSettings) -> &str {
        self.index.get(&key(print)).and_then(|i| self.masters.get(*i)).map_or(DEFAULT_MASTER, |m| m.name.as_str())
    }

    /// Every page layout, for `styles.xml`.
    pub(super) fn layouts_xml(&self) -> String {
        self.masters.iter().map(|m| m.layout_xml.as_str()).collect()
    }

    /// Every master page, for `styles.xml`.
    pub(super) fn masters_xml(&self) -> String {
        self.masters.iter().map(|m| m.master_xml.as_str()).collect()
    }
}

/// The page settings a master page stands for: all of a sheet's print settings except those the
/// table itself holds (its print area, repeated rows and columns, breaks and whether it prints),
/// and those ODF has no place for, so that sheets which print alike share one master.
fn key(print: &PrintSettings) -> String {
    let mut page = print.clone();
    page.print_area = None;
    page.title_rows = None;
    page.title_cols = None;
    page.row_breaks.clear();
    page.col_breaks.clear();
    page.excluded = false;
    page.draft = false;
    page.black_and_white = None;
    page.error_print_mode = None;
    page.hf_scale_with_doc = true;
    page.hf_align_with_margins = true;
    if page.note_print_mode == Some(NotePrintMode::AtEnd) {
        page.note_print_mode = None;
    }
    format!("{page:?}")
}

/// A length in inches as XML.
fn inch(v: f32) -> String {
    format!("{v}in")
}

/// `style:page-layout`: the paper and its orientation, the margins (the page's top and bottom
/// are the header and footer distances; the body starts after the header and footer areas), the
/// scale or fit, the centring, the print options and the page order.
fn layout_xml(name: &str, p: &PrintSettings, losses: &mut Losses) -> String {
    let (pw, ph) = paper::size_pt(&p.paper).or_else(|| paper::size_pt("Letter")).unwrap_or((612.0, 792.0));
    let landscape = p.orientation == Orientation::Landscape;
    let (w, h) = if landscape { (ph, pw) } else { (pw, ph) };
    let m = p.margins;
    // A file holds one of the two: a percentage or a fit to pages. The other is named, and so is a
    // fit with no page count, which the file cannot state (no page count is no attribute).
    let scale = match p.fit_to {
        Some((wide, tall)) => {
            if p.scale != 100 {
                losses.features.insert("the percentage scale beside a fit to pages");
            }
            if wide == 0 && tall == 0 {
                losses.features.insert("a fit to pages with no number of pages");
            }
            let wide = if wide > 0 { format!(" style:scale-to-X=\"{wide}\"") } else { String::new() };
            let tall = if tall > 0 { format!(" style:scale-to-Y=\"{tall}\"") } else { String::new() };
            format!("{wide}{tall}")
        }
        None => {
            if !SCALE_RANGE.contains(&p.scale) {
                losses.features.insert("a scale outside 10 to 400 % (the nearest limit is written)");
            }
            format!(" style:scale-to=\"{}%\"", p.scale.clamp(*SCALE_RANGE.start(), *SCALE_RANGE.end()))
        }
    };
    let centring = match (p.center_h, p.center_v) {
        (true, true) => " style:table-centering=\"both\"",
        (true, false) => " style:table-centering=\"horizontal\"",
        (false, true) => " style:table-centering=\"vertical\"",
        (false, false) => "",
    };
    let mut print = String::from("charts drawings objects zero-values");
    if p.gridlines {
        print.push_str(" grid");
    }
    if p.headings {
        print.push_str(" headers");
    }
    if p.note_print_mode == Some(NotePrintMode::AsDisplayed) {
        print.push_str(" annotations");
    }
    let order = match p.page_order {
        PageOrder::DownThenOver => "ttb",
        PageOrder::OverThenDown => "ltr",
    };
    let first = p.first_page_number.map_or_else(|| "continue".to_string(), |n| n.to_string());
    let orientation = if landscape { "landscape" } else { "portrait" };
    // The header's and footer's minimum heights are their areas: the top margin less the header
    // distance, and the bottom margin less the footer distance. LibreOffice places the body after the
    // distance, the gap written with the part and the height of the part's text (see `counted_part`
    // and `part_height_in`). So the gap is the area less that height.
    let header_text = text_height_in(counted_part(&p.header, &p.first_header, &p.even_header, p.different_first, p.different_odd_even));
    let footer_text = text_height_in(counted_part(&p.footer, &p.first_footer, &p.even_footer, p.different_first, p.different_odd_even));
    // The body cannot start before the header does. Without text there is nothing to place.
    if m[4] > m[2] && header_text > 0.0 {
        losses.gaps.insert(HEADER_DISTANCE);
    }
    if m[5] > m[3] && footer_text > 0.0 {
        losses.gaps.insert(FOOTER_DISTANCE);
    }
    let (header_at, footer_at) = (m[4].min(m[2]), m[5].min(m[3]));
    let (header_min, footer_min) = (m[2] - header_at, m[3] - footer_at);
    let header_gap = gap(header_min, header_text, HEADER_LINE, losses);
    let footer_gap = gap(footer_min, footer_text, FOOTER_LINE, losses);
    format!(
        "<style:page-layout style:name=\"{name}\"><style:page-layout-properties fo:page-width=\"{w}\" fo:page-height=\"{h}\" \
         style:print-orientation=\"{orientation}\" fo:margin-top=\"{top}\" fo:margin-bottom=\"{bottom}\" fo:margin-left=\"{left}\" \
         fo:margin-right=\"{right}\" style:print-page-order=\"{order}\" style:first-page-number=\"{first}\"{scale}{centring} style:print=\"{print}\"/>\
         <style:header-style><style:header-footer-properties fo:min-height=\"{hmin}\" fo:margin-left=\"0in\" fo:margin-right=\"0in\" fo:margin-bottom=\"{hgap}\"/></style:header-style>\
         <style:footer-style><style:header-footer-properties fo:min-height=\"{fmin}\" fo:margin-left=\"0in\" fo:margin-right=\"0in\" fo:margin-top=\"{fgap}\"/></style:footer-style>\
         </style:page-layout>",
        w = inch(w / 72.0),
        h = inch(h / 72.0),
        top = inch(header_at),
        bottom = inch(footer_at),
        left = inch(m[0]),
        right = inch(m[1]),
        hmin = inch(header_min),
        fmin = inch(footer_min),
        hgap = inch(header_gap),
        fgap = inch(footer_gap),
    )
}

/// The gap written with a header or footer of `area` inches whose text is `text_in` inches tall: the
/// area less that height. An area shorter than the text keeps the text, so the margin grows; that is named.
fn gap(area: f32, text_in: f32, note: &'static str, losses: &mut Losses) -> f32 {
    if text_in <= 0.0 {
        return area;
    }
    if area + 1e-4 < text_in {
        losses.gaps.insert(note);
    }
    (area - text_in).max(0.0)
}

/// The height in inches that the Excel codes of a header or footer part take in LibreOffice: the
/// tallest region with text (see `part_height_in`), computed from the same paragraphs the file holds.
pub(in crate::ods) fn text_height_in(text: &str) -> f32 {
    let (_, layout) = parse(text, &mut Autos::default(), &mut Losses::default());
    part_height_in(&layout)
}

/// `style:master-page`: the header and the footer, each with its first-page and even-page
/// variants, which are hidden unless the settings use them. A header or footer that is empty is
/// still written, so the distance it keeps survives the file.
fn master_xml(name: &str, layout: &str, p: &PrintSettings, autos: &mut Autos, losses: &mut Losses) -> String {
    let part = |tag: &str, shown: bool, text: &str, autos: &mut Autos, losses: &mut Losses| {
        if shown { format!("<{tag}>{}</{tag}>", body(text, autos, losses)) } else { format!("<{tag} style:display=\"false\"/>") }
    };
    let mut out = format!("<style:master-page style:name=\"{name}\" style:page-layout-name=\"{layout}\">");
    out.push_str(&part("style:header", true, &p.header, autos, losses));
    out.push_str(&part("style:header-left", p.different_odd_even, &p.even_header, autos, losses));
    out.push_str(&part("style:header-first", p.different_first, &p.first_header, autos, losses));
    out.push_str(&part("style:footer", true, &p.footer, autos, losses));
    out.push_str(&part("style:footer-left", p.different_odd_even, &p.even_footer, autos, losses));
    out.push_str(&part("style:footer-first", p.different_first, &p.first_footer, autos, losses));
    out.push_str("</style:master-page>");
    out
}

/// The content of a header or footer: its left, centre and right regions, or an empty paragraph.
fn body(text: &str, autos: &mut Autos, losses: &mut Losses) -> String {
    const REGIONS: [&str; 3] = ["style:region-left", "style:region-center", "style:region-right"];
    let (sections, _) = parse(text, autos, losses);
    let mut out = String::new();
    for (tag, paras) in REGIONS.iter().zip(sections) {
        if !paras.is_empty() {
            out.push_str(&format!("<{tag}>{}</{tag}>", paras.concat()));
        }
    }
    if out.is_empty() { "<text:p/>".to_string() } else { out }
}

/// The font state an Excel code sets, which the runs that follow take.
#[derive(Clone, Default)]
struct Run {
    name: Option<String>,
    size: Option<f32>,
    bold: bool,
    italic: bool,
    underline: bool,
    /// Double underline (`&E`). Both underlines are one `Underline` in the file: double wins.
    double: bool,
    color: Option<u32>,
}

/// Reads Excel's header and footer codes into the paragraphs of each section: left, centre (where
/// text with no section code goes) and right. Each paragraph is also described by its height (see
/// [`Para`]), so the margin the part takes is computed from the same paragraphs the file holds.
/// One paragraph is written for each line feed plus one: a text ending in a line feed ends in an
/// empty paragraph, as a reader joins them.
fn parse(text: &str, autos: &mut Autos, losses: &mut Losses) -> ([Vec<String>; 3], [Vec<Para>; 3]) {
    let mut p = Parser {
        section: 1,
        sections: Default::default(),
        layout: Default::default(),
        para: String::new(),
        para_text: false,
        para_largest: 0.0,
        para_last: 0.0,
        text: String::new(),
        run: Run::default(),
        autos,
        losses,
    };
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\n' => {
                p.flush();
                p.end_paragraph(true);
            }
            '&' => p.code(&mut chars),
            _ => p.text.push(c),
        }
    }
    p.flush();
    p.end_paragraph(text.ends_with('\n'));
    (p.sections, p.layout)
}

struct Parser<'a> {
    /// The section being filled: 0 left, 1 centre, 2 right.
    section: usize,
    sections: [Vec<String>; 3],
    /// The height of each paragraph of each section, in step with `sections`.
    layout: [Vec<Para>; 3],
    /// The XML of the paragraph being filled.
    para: String,
    /// Whether the paragraph being filled has text or a field, and the sizes of its text in points.
    para_text: bool,
    para_largest: f32,
    para_last: f32,
    /// Literal text not yet written, in the current run.
    text: String,
    run: Run,
    autos: &'a mut Autos,
    losses: &'a mut Losses,
}

impl Parser<'_> {
    /// Writes the pending literal text into the paragraph, in the current run.
    fn flush(&mut self) {
        if !self.text.is_empty() {
            let xml = inline_text(&self.text);
            self.text.clear();
            let styled = self.span(&xml);
            self.para.push_str(&styled);
            self.note_text(self.run.size.unwrap_or(TEXT_PT));
        }
    }

    /// Records that the paragraph being filled has text of `pt` points.
    fn note_text(&mut self, pt: f32) {
        self.para_text = true;
        self.para_largest = self.para_largest.max(pt);
        self.para_last = pt;
    }

    /// The XML of `inner` in the current run: a text span whose style says what the codes said and
    /// nothing else, or the text itself when they said nothing. A font or a size no code named stays
    /// unsaid: one written here would come back as a code of its own.
    fn span(&mut self, inner: &str) -> String {
        let run = &self.run;
        let mut props = String::new();
        if let Some(name) = &run.name {
            self.autos.fonts.insert(name.clone());
            props.push_str(&format!(" style:font-name=\"{0}\" fo:font-family=\"'{0}'\"", craft_xml::esc_attr(name)));
        }
        if let Some(size) = run.size {
            props.push_str(&format!(" fo:font-size=\"{size}pt\""));
        }
        if run.bold {
            props.push_str(" fo:font-weight=\"bold\"");
        }
        if run.italic {
            props.push_str(" fo:font-style=\"italic\"");
        }
        if run.double || run.underline {
            props.push_str(&format!(" style:text-underline-style=\"{}\"", if run.double { "double" } else { "solid" }));
        }
        if let Some(color) = run.color {
            props.push_str(&format!(" fo:color=\"#{color:06x}\""));
        }
        if props.is_empty() {
            return inner.to_string();
        }
        let style = self.autos.style("text", "", "", &format!("<style:text-properties{props}/>"));
        format!("<text:span text:style-name=\"{style}\">{inner}</text:span>")
    }

    /// Closes the current paragraph into its section. An empty one is written only when `force`.
    fn end_paragraph(&mut self, force: bool) {
        if force || !self.para.is_empty() {
            let para = std::mem::take(&mut self.para);
            self.sections[self.section].push(format!("<text:p>{para}</text:p>"));
            let layout = Para { text: self.para_text, largest: self.para_largest, last: self.para_last };
            self.layout[self.section].push(layout);
        }
        (self.para_text, self.para_largest, self.para_last) = (false, 0.0, 0.0);
    }

    /// The code after an `&`: a section, a field, a format or a literal `&`.
    fn code(&mut self, chars: &mut Peekable<Chars<'_>>) {
        let Some(c) = chars.next() else { return };
        // Text written so far keeps the run it was typed in: a code that changes the run or the
        // section ends it first.
        if c != '&' {
            self.flush();
        }
        match c {
            '&' => self.text.push('&'),
            'L' | 'C' | 'R' => {
                self.end_paragraph(false);
                self.section = match c {
                    'L' => 0,
                    'C' => 1,
                    _ => 2,
                };
                // Each section starts in the plain font, whatever the one before it ended in.
                self.run = Run::default();
            }
            'P' | 'N' | 'D' | 'T' | 'A' | 'F' | 'Z' => {
                self.flush();
                let field = match c {
                    'P' => "<text:page-number>1</text:page-number>".to_string(),
                    'N' => "<text:page-count>1</text:page-count>".to_string(),
                    'D' => "<text:date>00/00/0000</text:date>".to_string(),
                    'T' => "<text:time>00:00:00</text:time>".to_string(),
                    'A' => "<text:sheet-name>???</text:sheet-name>".to_string(),
                    'F' => "<text:file-name text:display=\"name-and-extension\">???</text:file-name>".to_string(),
                    _ => "<text:file-name text:display=\"full\">???</text:file-name>".to_string(),
                };
                let styled = self.span(&field);
                self.para.push_str(&styled);
                self.note_text(self.run.size.unwrap_or(TEXT_PT));
            }
            'B' => self.run.bold = !self.run.bold,
            'I' => self.run.italic = !self.run.italic,
            'U' => self.run.underline = !self.run.underline,
            'E' => self.run.double = !self.run.double,
            '"' => {
                let spec: String = chars.by_ref().take_while(|&x| x != '"').collect();
                let (name, style) = spec.split_once(',').unwrap_or((spec.as_str(), ""));
                if !name.is_empty() {
                    self.run.name = Some(name.to_string());
                }
                if !style.is_empty() {
                    self.run.bold = style.contains("Bold");
                    self.run.italic = style.contains("Italic");
                }
            }
            '0'..='9' => {
                let mut digits = String::from(c);
                while digits.len() < 3 && chars.peek().is_some_and(|d| d.is_ascii_digit()) {
                    digits.extend(chars.next());
                }
                self.run.size = digits.parse::<f32>().ok().filter(|s| *s >= 1.0);
            }
            'K' => {
                let mut hex = String::new();
                while hex.len() < 6 && chars.peek().is_some_and(|d| d.is_ascii_hexdigit()) {
                    hex.extend(chars.next());
                }
                self.run.color = u32::from_str_radix(&hex, 16).ok().filter(|_| hex.len() == 6);
            }
            'G' => {
                self.losses.features.insert("pictures in headers and footers");
            }
            'S' | 'X' | 'Y' | 'O' | 'H' => {
                self.losses.features.insert("text effects in headers and footers (strikethrough, super- and subscript, outline, shadow)");
            }
            // A code this writer does not know writes nothing, as Excel ignores it.
            _ => {}
        }
    }
}

/// The `table:print-ranges` attribute of a sheet's print area (one range, as the model holds one),
/// or nothing when the sheet has none.
pub(super) fn print_ranges_attr(sheet: &str, area: Option<RangeRef>) -> String {
    let Some(area) = area else { return String::new() };
    let name =
        if sheet.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') { sheet.to_string() } else { format!("'{}'", sheet.replace('\'', "''")) };
    let text = format!("{name}.{}:{name}.{}", area.start.a1(), area.end.a1());
    format!(" table:print-ranges=\"{}\"", craft_xml::esc_attr(&text))
}
