//! Cell styles of an ODS document. craft-odf resolves each table-cell style (its parents, the
//! family defaults and the data style); this maps the properties it states to the model's style
//! table. A chain of parents that repeats stops at the repeat, which craft-odf does itself.

use std::collections::HashMap;

use craft_odf::style::{Properties, Styles};
use craft_odf::units;
use craft_xml::El;
use gridcraft_model::style::Protection;
use gridcraft_model::{
    Alignment, BorderLine, BorderStyle, Borders, Color, Fill, Font, HAlign, NumFmt, PatternType, Style, StyleId, StyleTable, Underline, VAlign,
    VertAlign,
};

const CELL: &str = "table-cell";
/// The family of the character styles that a `text:span` names.
const SPAN: &str = "text";
const TEXT: &str = "style:text-properties";
const PARA: &str = "style:paragraph-properties";
const CELL_PROPS: &str = "style:table-cell-properties";

/// The cell styles of the document, each mapped once on first use and interned in the table.
pub(super) struct CellStyles {
    styles: Styles,
    /// The styles of `styles.xml` alone. A master page and the text styles of its header and footer
    /// belong to that part, so the page setup reads them from here (see [`CellStyles::page_styles`]).
    page: Styles,
    cache: HashMap<String, StyleId>,
}

impl CellStyles {
    /// The document's styles: `styles.xml` when there is one, and the font declarations and
    /// automatic styles of `content`, an `office:document-content` holding only those.
    pub(super) fn new(styles_xml: Option<&El>, content: &El) -> CellStyles {
        CellStyles { styles: Styles::read(styles_xml, Some(content)), page: Styles::read(styles_xml, styles_xml), cache: HashMap::new() }
    }

    /// The document's styles as craft-odf reads them with the content: the cell, table and page styles.
    pub(super) fn styles(&self) -> &Styles {
        &self.styles
    }

    /// The styles of `styles.xml` for a master page and its header and footer, which name their text
    /// styles among the automatic styles of that part (craft-odf reads them when the part is passed
    /// as both parts; the content's own automatic styles do not belong to a master page).
    pub(super) fn page_styles(&self) -> &Styles {
        &self.page
    }

    /// Whether the table row or column style `name` (of `family`, `table-row` or `table-column`)
    /// starts a new page (`fo:break-before="page"`).
    pub(super) fn breaks_before(&self, family: &str, name: Option<&str>) -> bool {
        let Some(name) = name else { return false };
        let props = self.styles.resolve(family, Some(name));
        ["style:table-row-properties", "style:table-column-properties"].iter().any(|group| props.get(group, "fo:break-before") == Some("page"))
    }

    /// The font of a run of a text cell in the text style `name` (a `text:span`'s), over `base`, the
    /// cell's font: only the properties the style states change. A style that names a parent (a
    /// character style of styles.xml, say) also takes what its parents state, the nearest first.
    /// `None` when the document declares no such style.
    pub(super) fn run_font(&self, base: &Font, name: &str) -> Option<Font> {
        let chain = self.styles.chain(SPAN, name);
        if chain.is_empty() {
            return None;
        }
        let get = |key: &str| chain.iter().find_map(|s| s.properties.get(TEXT, key));
        let mut font = base.clone();
        match get("style:font-name").and_then(|n| self.styles.font(n)) {
            Some(face) if !face.family.is_empty() => font.name = unquote(&face.family).to_string(),
            _ => {
                if let Some(family) = get("fo:font-family") {
                    font.name = unquote(family).to_string();
                }
            }
        }
        if let Some(size) = get("fo:font-size").and_then(units::length_pt) {
            font.size = size as f32;
        }
        if let Some(weight) = get("fo:font-weight") {
            font.bold = weight == "bold" || weight.parse::<u32>().is_ok_and(|n| n >= 600);
        }
        if let Some(style) = get("fo:font-style") {
            font.italic = matches!(style, "italic" | "oblique");
        }
        if let Some(underline) = get("style:text-underline-style") {
            font.underline = match underline {
                "solid" => Underline::Single,
                "double" => Underline::Double,
                _ => Underline::None,
            };
        }
        if let Some(strike) = get("style:text-line-through-style") {
            font.strike = strike != "none";
        }
        if let Some(c) = get("fo:color").and_then(units::rgb) {
            font.color = Color::Rgb(c);
        }
        if let Some(position) = get("style:text-position") {
            font.vert = if position.starts_with("super") {
                VertAlign::Superscript
            } else if position.starts_with("sub") {
                VertAlign::Subscript
            } else {
                VertAlign::Baseline
            };
        }
        Some(font)
    }

    /// The font of a cell with the cell style `name` (no name is the default style), the base of its runs.
    pub(super) fn cell_font(&self, name: Option<&str>) -> Font {
        match name {
            Some(name) => self.map(name).font,
            None => Font::default(),
        }
    }

    /// The properties of a style of `family` (`graphic` or `paragraph`) with `name`; no name is the
    /// family's default. A drawn object's fill, outline and text come from these.
    pub(super) fn drawing(&self, family: &str, name: Option<&str>) -> Properties {
        self.styles.resolve(family, name)
    }

    /// The style of a cell with the cell style `name`; no name is the default style.
    pub(super) fn id(&mut self, name: Option<&str>, table: &mut StyleTable) -> StyleId {
        let Some(name) = name else { return StyleId::DEFAULT };
        if let Some(id) = self.cache.get(name) {
            return *id;
        }
        let id = table.intern(self.map(name));
        self.cache.insert(name.to_string(), id);
        id
    }

    fn map(&self, name: &str) -> Style {
        let props = self.styles.resolve(CELL, Some(name));
        let mut style = Style::default();
        self.font(&props, &mut style.font);
        fill(&props, &mut style.fill);
        style.borders = borders(&props);
        style.align = alignment(&props);
        style.protection = protection(&props, style.protection);
        if let Some(code) = self.data_format(name) {
            style.num_fmt = NumFmt::new(&code);
        }
        style
    }

    fn font(&self, props: &Properties, font: &mut Font) {
        match props.get(TEXT, "style:font-name").and_then(|n| self.styles.font(n)) {
            Some(face) if !face.family.is_empty() => font.name = unquote(&face.family).to_string(),
            _ => {
                if let Some(family) = props.get(TEXT, "fo:font-family") {
                    font.name = unquote(family).to_string();
                }
            }
        }
        if let Some(size) = props.get(TEXT, "fo:font-size").and_then(units::length_pt) {
            font.size = size as f32;
        }
        font.bold = props.get(TEXT, "fo:font-weight").is_some_and(|w| w == "bold" || w.parse::<u32>().is_ok_and(|n| n >= 600));
        font.italic = props.get(TEXT, "fo:font-style").is_some_and(|s| matches!(s, "italic" | "oblique"));
        font.underline = match props.get(TEXT, "style:text-underline-style") {
            Some("solid") => Underline::Single,
            Some("double") => Underline::Double,
            _ => Underline::None,
        };
        font.strike = props.get(TEXT, "style:text-line-through-style").is_some_and(|s| s != "none");
        if let Some(c) = props.get(TEXT, "fo:color").and_then(units::rgb) {
            font.color = Color::Rgb(c);
        }
        font.vert = match props.get(TEXT, "style:text-position") {
            Some(p) if p.starts_with("super") => VertAlign::Superscript,
            Some(p) if p.starts_with("sub") => VertAlign::Subscript,
            _ => VertAlign::Baseline,
        };
    }

    /// The width in pixels of the column style `name` (a size of none is the default width).
    pub(super) fn column_width(&self, name: Option<&str>) -> Option<f32> {
        let props = self.styles.resolve("table-column", Some(name?));
        props.get("style:table-column-properties", "style:column-width").and_then(length_px)
    }

    /// The height in pixels of the row style `name`, and whether the user set it (a row whose
    /// height is optimal follows its content).
    pub(super) fn row_height(&self, name: Option<&str>) -> (Option<f32>, bool) {
        let Some(name) = name else { return (None, false) };
        let props = self.styles.resolve("table-row", Some(name));
        let size = props.get("style:table-row-properties", "style:row-height").and_then(length_px);
        let optimal = props.get("style:table-row-properties", "style:use-optimal-row-height") == Some("true");
        (size, size.is_some() && !optimal)
    }

    /// The tab colour, direction and visibility of a sheet, from its table style.
    pub(super) fn sheet_props(&self, name: Option<&str>) -> SheetProps {
        let Some(name) = name else { return SheetProps::default() };
        let props = self.styles.resolve("table", Some(name));
        SheetProps {
            tab_color: props.get(TABLE_PROPS, "table:tab-color").and_then(units::rgb),
            right_to_left: matches!(props.get(TABLE_PROPS, "style:writing-mode"), Some("rl-tb" | "rl")),
            hidden: props.get(TABLE_PROPS, "table:display") == Some("false"),
        }
    }

    /// The number format of the first style in the chain of `name` that states a data style.
    fn data_format(&self, name: &str) -> Option<String> {
        let data = self.styles.chain(CELL, name).into_iter().find_map(|s| s.data_style.clone())?;
        self.styles.data_styles().format_code(&data)
    }
}

/// What a sheet's table style states.
#[derive(Debug, Default)]
pub(super) struct SheetProps {
    pub(super) tab_color: Option<u32>,
    pub(super) right_to_left: bool,
    pub(super) hidden: bool,
}

const TABLE_PROPS: &str = "style:table-properties";

/// A length in pixels at 96 dpi, from a length with a unit (`0.45cm`, `12pt`). Negative and
/// unreadable lengths are none.
fn length_px(s: &str) -> Option<f32> {
    units::length_pt(s).filter(|pt| pt.is_finite() && *pt >= 0.0).map(|pt| (pt * 96.0 / 72.0) as f32)
}

/// A name or a value without its quotes.
fn unquote(s: &str) -> &str {
    s.trim().trim_matches(|c| c == '\'' || c == '"')
}

fn fill(props: &Properties, fill: &mut Fill) {
    if let Some(c) = props.get(CELL_PROPS, "fo:background-color").and_then(units::rgb) {
        fill.pattern = PatternType::Solid;
        fill.fg = Color::Rgb(c);
    }
}

/// The four sides and the diagonals. A side's own border wins over the `fo:border` every side
/// shares.
fn borders(props: &Properties) -> Borders {
    let all = props.get(CELL_PROPS, "fo:border");
    let side = |name: &str| props.get(CELL_PROPS, name).or(all).map_or_else(BorderLine::default, line);
    Borders {
        left: side("fo:border-left"),
        right: side("fo:border-right"),
        top: side("fo:border-top"),
        bottom: side("fo:border-bottom"),
        diag_down: props.get(CELL_PROPS, "style:diagonal-tl-br").map_or_else(BorderLine::default, line),
        diag_up: props.get(CELL_PROPS, "style:diagonal-bl-tr").map_or_else(BorderLine::default, line),
    }
}

/// One border value (`0.74pt solid #000000`): no line, or a style and a colour.
fn line(value: &str) -> BorderLine {
    let b = units::border(value);
    if b.is_none() {
        return BorderLine::default();
    }
    BorderLine { style: line_style(&b.style, b.width), color: b.color.map_or(Color::Auto, Color::Rgb) }
}

/// The model's line style for an ODF line style and width. A solid line is thin, medium or
/// thick by its width; a line that states no width is thin.
fn line_style(style: &str, width: Option<f64>) -> BorderStyle {
    match style {
        "double" => BorderStyle::Double,
        "dotted" => BorderStyle::Dotted,
        "dashed" => BorderStyle::Dashed,
        "dash-dot" => BorderStyle::DashDot,
        "dash-dot-dot" => BorderStyle::DashDotDot,
        _ => match width.unwrap_or(0.75) {
            w if w < 1.25 => BorderStyle::Thin,
            w if w < 2.25 => BorderStyle::Medium,
            _ => BorderStyle::Thick,
        },
    }
}

fn alignment(props: &Properties) -> Alignment {
    let h = match props.get(PARA, "fo:text-align") {
        Some("start" | "left") => HAlign::Left,
        Some("center") => HAlign::Center,
        Some("end" | "right") => HAlign::Right,
        Some("justify") => HAlign::Justify,
        _ => HAlign::General,
    };
    let v = match props.get(CELL_PROPS, "style:vertical-align") {
        Some("top") => VAlign::Top,
        Some("middle") => VAlign::Center,
        _ => VAlign::Bottom,
    };
    let rotation = props
        .get(CELL_PROPS, "style:rotation-angle")
        .and_then(|r| r.parse::<f64>().ok())
        .filter(|r| (-90.0..=90.0).contains(r))
        .map_or(0, |r| r.round() as i16);
    Alignment {
        h,
        v,
        wrap: props.get(CELL_PROPS, "fo:wrap-option") == Some("wrap"),
        shrink: props.get(CELL_PROPS, "style:shrink-to-fit") == Some("true"),
        rotation,
        indent: indent(props.get(PARA, "fo:margin-left")),
        ..Alignment::default()
    }
}

/// The indent level of a cell: its paragraph's left margin, in steps of one level (`0.1042in`, as
/// LibreOffice writes one). An unreadable or negative margin is no indent.
pub(super) fn indent(margin: Option<&str>) -> u8 {
    let Some(pt) = margin.and_then(units::length_pt).filter(|pt| pt.is_finite() && *pt > 0.0) else { return 0 };
    (pt / INDENT_PT).round().min(f64::from(MAX_INDENT)) as u8
}

/// One indent level, in points: LibreOffice's 0.1042 inch.
pub(super) const INDENT_PT: f64 = 0.10417 * 72.0;
/// The most indent levels a cell keeps (Excel's limit).
pub(super) const MAX_INDENT: u8 = 15;

/// Cell protection, as the file states it. The attribute name is not verified against a
/// LibreOffice file yet; without it the model's default (locked, not hidden) stands.
fn protection(props: &Properties, base: Protection) -> Protection {
    // `cell-protect` is `none` for an unlocked cell; a locked one states `protected`, or
    // `hidden-and-protected` for a hidden formula. LibreOffice writes it in the style namespace.
    match props.get(CELL_PROPS, "style:cell-protect").or_else(|| props.get(CELL_PROPS, "fo:cell-protect")) {
        None => base,
        // `formula-hidden` is an unlocked cell whose formula is hidden (LibreOffice's form of it).
        Some("none") => Protection { locked: false, hidden: false },
        Some("formula-hidden") => Protection { locked: false, hidden: true },
        Some("hidden-and-protected") => Protection { locked: true, hidden: true },
        Some("protected") => Protection { locked: true, hidden: false },
        Some(_) => base,
    }
}
