//! Cell styles of an ODS document. craft-odf resolves each table-cell style (its parents, the
//! family defaults and the data style); this maps the properties it states to the model's style
//! table. A chain of parents that repeats stops at the repeat, which craft-odf does itself.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use craft_odf::style::{Properties, Style as OdfStyle, Styles};
use craft_odf::units;
use craft_xml::El;
use gridcraft_model::style::DxfStated;
use gridcraft_model::style::Protection;
use gridcraft_model::{
    Alignment, BorderLine, BorderStyle, Borders, Color, Fill, Font, HAlign, NumFmt, PatternType, Style, StyleId, StyleTable, Underline, VAlign,
    VertAlign,
};

const CELL: &str = "table-cell";
/// The name of the default cell style, which is no named cell style.
const DEFAULT: &str = "Default";
/// The font of a cell where the file states none, as LibreOffice has it.
const FONT: &str = "Liberation Sans";
const FONT_SIZE: f32 = 10.0;
/// The most named cell styles a file keeps (`Workbook.cell_styles`).
pub(super) const MAX_NAMED_STYLES: usize = 10_000;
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
    /// The common `table-cell` styles of `styles.xml` that can be named cell styles, as (key, name):
    /// the key is the display name when the style has one, the name is the style's own.
    named: Vec<(String, String)>,
    /// The names of the styles the cells chain to (their automatic style and its parents).
    used: HashSet<String>,
    /// The names of the styles conditional formats apply, as styles.xml names them.
    conditional: RefCell<HashSet<String>>,
}

impl CellStyles {
    /// The document's styles: `styles.xml` when there is one, and the font declarations and
    /// automatic styles of `content`, an `office:document-content` holding only those.
    pub(super) fn new(styles_xml: Option<&El>, content: &El) -> CellStyles {
        CellStyles {
            styles: Styles::read(styles_xml, Some(content)),
            page: Styles::read(styles_xml, styles_xml),
            cache: HashMap::new(),
            named: named_candidates(styles_xml),
            used: HashSet::new(),
            conditional: RefCell::new(HashSet::new()),
        }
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

    /// The named cell styles of the document, for `Workbook.cell_styles`: each common `table-cell`
    /// style but the default one, keyed by its display name when it has one. A style that only
    /// conditional formats apply is left out, since those formats keep it. A style whose key an
    /// earlier style has is left out too, as is each style past `MAX_NAMED_STYLES`; both are counted.
    pub(super) fn named(&self) -> NamedStyles {
        let conditional = self.conditional.borrow();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut found = NamedStyles::default();
        for (key, name) in &self.named {
            if conditional.contains(name) && !self.used.contains(name) {
                continue;
            }
            if !seen.insert(key.as_str()) {
                found.repeated += 1;
            } else if found.styles.len() < MAX_NAMED_STYLES {
                found.styles.push((key.clone(), self.map(name)));
            } else {
                found.over_limit += 1;
            }
        }
        found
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
        if let Some(line) = get("style:text-underline-style") {
            font.underline = underline(Some(line), get("style:text-underline-type"));
        }
        if let Some(strike) = get("style:text-line-through-style") {
            font.strike = strike != "none";
        }
        let automatic = |s: &OdfStyle| s.properties.get(TEXT, "style:use-window-font-color") == Some("true");
        match chain.iter().copied().find(|s| automatic(s) || s.properties.get(TEXT, "fo:color").is_some()) {
            Some(style) if automatic(style) => font.color = Color::Auto,
            Some(style) => font.color = style.properties.get(TEXT, "fo:color").and_then(units::rgb).map_or(font.color, Color::Rgb),
            None => {}
        }
        if let Some(outline) = get("style:text-outline") {
            font.outline = outline == "true";
        }
        if let Some(shadow) = get("fo:text-shadow") {
            font.shadow = shadow != "none";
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
        font.auto_color = font.color == Color::Auto;
        Some(font)
    }

    /// The font of a cell with the cell style `name` (no name is the default style), the base of its runs.
    pub(super) fn cell_font(&self, name: Option<&str>) -> Font {
        self.map(name.unwrap_or(DEFAULT)).font
    }

    /// The style of the cells that state none, which is the default one of the workbook.
    pub(super) fn default(&self) -> Style {
        self.map(DEFAULT)
    }

    /// The differential style a conditional format applies with the cell style `name`: what the style
    /// and its parents state below the family's default, read as a `dxf` is read, so a property no
    /// style states stays unset. No name, or a name the document does not declare, is no style.
    pub(super) fn differential(&self, name: Option<&str>) -> Style {
        let Some(name) = name.filter(|n| !n.is_empty()) else { return Style::default() };
        let found = self.styles.chain(CELL, name);
        if let Some(first) = found.first() {
            self.conditional.borrow_mut().insert(first.name.clone());
        }
        let chain = Chain(found);
        let mut style = Style::default();
        self.font(&chain, &mut style.font);
        dxf_font_flags(&chain, &style.font, &mut style.dxf_stated);
        fill(&chain, &mut style.fill);
        style.borders = borders(&chain);
        let aligned = chain.get(PARA, "fo:text-align").is_some()
            || chain.get(CELL_PROPS, "style:vertical-align").is_some()
            || chain.get(CELL_PROPS, "fo:wrap-option").is_some();
        if aligned {
            style.align = alignment(&chain);
        }
        style.protection = protection(&chain, style.protection);
        if let Some(code) = self.data_format(name) {
            style.num_fmt = NumFmt::new(&code);
        }
        style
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
        self.used.extend(self.styles.chain(CELL, name).iter().map(|s| s.name.clone()));
        let id = table.intern(self.map(name));
        self.cache.insert(name.to_string(), id);
        id
    }

    fn map(&self, name: &str) -> Style {
        let props = self.styles.resolve(CELL, Some(name));
        // LibreOffice leaves out what its own default cell has, and every file it writes counts on it.
        let mut style = Style { font: Font { name: FONT.into(), size: FONT_SIZE, ..Font::default() }, ..Style::default() };
        self.font(&props, &mut style.font);
        fill(&props, &mut style.fill);
        style.align = alignment(&props);
        let all = Chain(self.styles.chain(CELL, name).into_iter().chain(self.styles.default_style(CELL)).collect());
        style.borders = borders(&all);
        style.align.padding = padding(&all);
        // A style that goes back to the automatic colour, or to the alignment a value has by itself, says it in other
        // words than the parent that left them: the nearest one that says either is the one that counts.
        let chain = self.styles.chain(CELL, name);
        // LibreOffice takes the letters from the defaults of the family, and writes a wrap there that no cell has.
        style.align.wrap = chain.iter().find_map(|s| s.properties.get(CELL_PROPS, "fo:wrap-option")) == Some("wrap");
        let nearest = |group: &str, back: (&str, &str), own: &str| {
            let styles = chain.iter().copied().chain(self.styles.default_style(CELL)).map(|s| &s.properties);
            styles.into_iter().find_map(|p| if p.get(group, back.0) == Some(back.1) { Some(true) } else { p.get(group, own).map(|_| false) })
        };
        if nearest(TEXT, ("style:use-window-font-color", "true"), "fo:color") == Some(true) {
            style.font.color = Color::Auto;
        }
        // Light on a dark fill, and not in the text colour of the theme.
        style.font.auto_color = style.font.color == Color::Auto;
        let by_value = chain.iter().find_map(|s| match s.properties.get(CELL_PROPS, "style:text-align-source") {
            Some(source) => Some(source == "value-type"),
            None => s.properties.get(PARA, "fo:text-align").map(|_| false),
        });
        if by_value == Some(true) {
            style.align.h = HAlign::General;
        }
        style.protection = protection(&props, style.protection);
        if let Some(code) = self.data_format(name) {
            style.num_fmt = NumFmt::new(&code);
        }
        style
    }

    fn font(&self, props: &impl Props, font: &mut Font) {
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
        font.underline = underline(props.get(TEXT, "style:text-underline-style"), props.get(TEXT, "style:text-underline-type"));
        font.strike = props.get(TEXT, "style:text-line-through-style").is_some_and(|s| s != "none");
        if let Some(c) = props.get(TEXT, "fo:color").and_then(units::rgb) {
            font.color = Color::Rgb(c);
        }
        font.vert = match props.get(TEXT, "style:text-position") {
            Some(p) if p.starts_with("super") => VertAlign::Superscript,
            Some(p) if p.starts_with("sub") => VertAlign::Subscript,
            _ => VertAlign::Baseline,
        };
        font.outline = props.get(TEXT, "style:text-outline") == Some("true");
        font.shadow = props.get(TEXT, "fo:text-shadow").is_some_and(|s| s != "none");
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

/// The common `table-cell` styles of `styles.xml` that can be named cell styles, as (key, name). The
/// default style is not one.
fn named_candidates(styles_xml: Option<&El>) -> Vec<(String, String)> {
    let Some(common) = styles_xml.and_then(|part| part.child("office:styles")) else { return Vec::new() };
    common
        .children("style:style")
        .filter(|s| s.attr("style:family") == Some(CELL))
        .filter_map(|s| {
            let name = s.attr("style:name").filter(|n| !n.is_empty() && *n != DEFAULT)?;
            let key = s.attr("style:display-name").unwrap_or(name);
            (!key.is_empty() && key != DEFAULT).then(|| (key.to_string(), name.to_string()))
        })
        .collect()
}

/// The named cell styles of a document, and how many were left out of them, by the reason.
#[derive(Debug, Default)]
pub(super) struct NamedStyles {
    /// The styles, by key, in the order of the document.
    pub(super) styles: Vec<(String, Style)>,
    /// The styles past `MAX_NAMED_STYLES`.
    pub(super) over_limit: usize,
    /// The styles whose key an earlier style has.
    pub(super) repeated: usize,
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

/// The stated properties a style reads: one style's own, or the nearest stated value of a chain of
/// styles (a style and its parents, nearest first, below the family's default).
pub(super) trait Props {
    fn get(&self, group: &str, attr: &str) -> Option<&str>;
}

impl Props for Properties {
    fn get(&self, group: &str, attr: &str) -> Option<&str> {
        Properties::get(self, group, attr)
    }
}

/// The styles of a chain, nearest first (see `Styles::chain`).
pub(super) struct Chain<'a>(Vec<&'a OdfStyle>);

impl<'a> Props for Chain<'a> {
    fn get(&self, group: &str, attr: &str) -> Option<&str> {
        self.0.iter().find_map(|s| s.properties.get(group, attr))
    }
}

impl Chain<'_> {
    /// What the nearest style says of one side of a cell, by itself or for the `all` of them together.
    fn side(&self, side: &str, all: &str) -> Option<&str> {
        self.0.iter().find_map(|s| s.properties.get(CELL_PROPS, side).or_else(|| s.properties.get(CELL_PROPS, all)))
    }
}

/// The `dxf` flags of a differential font: a property a style states at the value the font's own
/// field cannot tell from unset (a bold turned off, a size or a face at the default), see `DxfStated`.
fn dxf_font_flags(chain: &Chain<'_>, font: &Font, flags: &mut DxfStated) {
    if chain.get(TEXT, "fo:font-weight").is_some() {
        flags.bold = !font.bold;
    }
    if chain.get(TEXT, "fo:font-style").is_some() {
        flags.italic = !font.italic;
    }
    if chain.get(TEXT, "style:text-underline-style").is_some() {
        flags.underline = font.underline == Underline::None;
    }
    if chain.get(TEXT, "style:text-line-through-style").is_some() {
        flags.strike = !font.strike;
    }
    if chain.get(TEXT, "fo:font-size").is_some() {
        flags.size = font.size == Font::default().size;
    }
    if chain.get(TEXT, "style:font-name").is_some() || chain.get(TEXT, "fo:font-family").is_some() {
        flags.name = font.name == Font::default().name;
    }
    if chain.get(TEXT, "style:text-outline").is_some() {
        flags.outline = !font.outline;
    }
    if chain.get(TEXT, "fo:text-shadow").is_some() {
        flags.shadow = !font.shadow;
    }
}

/// A name or a value without its quotes.
fn unquote(s: &str) -> &str {
    s.trim().trim_matches(|c| c == '\'' || c == '"')
}

fn fill(props: &impl Props, fill: &mut Fill) {
    if let Some(c) = props.get(CELL_PROPS, "fo:background-color").and_then(units::rgb) {
        fill.pattern = PatternType::Solid;
        fill.fg = Color::Rgb(c);
    }
}

/// The four sides and the diagonals. A side's own border wins over the `fo:border` every side of the
/// same style shares, and both over what a parent says.
fn borders(props: &Chain<'_>) -> Borders {
    let side = |name: &str| props.side(name, "fo:border").map_or_else(BorderLine::default, line);
    Borders {
        left: side("fo:border-left"),
        right: side("fo:border-right"),
        top: side("fo:border-top"),
        bottom: side("fo:border-bottom"),
        diag_down: props.get(CELL_PROPS, "style:diagonal-tl-br").map_or_else(BorderLine::default, line),
        diag_up: props.get(CELL_PROPS, "style:diagonal-bl-tr").map_or_else(BorderLine::default, line),
    }
}

/// The underline of a text: its line, and whether there are two of them. A dotted or a wavy one is a plain one here.
fn underline(line: Option<&str>, kind: Option<&str>) -> Underline {
    match (line, kind) {
        (None | Some("none"), _) => Underline::None,
        (Some("double"), _) | (_, Some("double")) => Underline::Double,
        _ => Underline::Single,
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

/// The model's line style for an ODF line style and width. A solid line is a hair, thin, medium or
/// thick by its width, and a broken one thin or medium; a line that states no width is thin.
fn line_style(style: &str, width: Option<f64>) -> BorderStyle {
    let width = width.unwrap_or(0.75);
    let broken = |thin, medium| if width < 1.25 { thin } else { medium };
    match style {
        // LibreOffice names the two lines after how thick each one is, too.
        style if style.starts_with("double") || style.starts_with("thinthick") || style.starts_with("thickthin") => BorderStyle::Double,
        "dotted" => BorderStyle::Dotted,
        "dashed" | "fine-dashed" => broken(BorderStyle::Dashed, BorderStyle::MediumDashed),
        "dash-dot" => broken(BorderStyle::DashDot, BorderStyle::MediumDashDot),
        "dash-dot-dot" => broken(BorderStyle::DashDotDot, BorderStyle::MediumDashDotDot),
        _ => match width {
            w if w < 0.25 => BorderStyle::Hair,
            w if w < 1.25 => BorderStyle::Thin,
            w if w < 2.25 => BorderStyle::Medium,
            _ => BorderStyle::Thick,
        },
    }
}

fn alignment(props: &impl Props) -> Alignment {
    let h = match props.get(PARA, "fo:text-align") {
        _ if props.get(CELL_PROPS, "style:repeat-content") == Some("true") => HAlign::Fill,
        Some("start" | "left") => HAlign::Left,
        Some("center") => HAlign::Center,
        Some("end" | "right") => HAlign::Right,
        Some("justify") if props.get(PARA, "css3t:text-justify") == Some("distribute") => HAlign::Distributed,
        Some("justify") => HAlign::Justify,
        _ => HAlign::General,
    };
    let v = match props.get(CELL_PROPS, "style:vertical-align") {
        Some("top") => VAlign::Top,
        Some("middle") => VAlign::Center,
        Some("justify") if props.get(CELL_PROPS, "loext:vertical-justify") == Some("distribute") => VAlign::Distributed,
        Some("justify") => VAlign::Justify,
        _ => VAlign::Bottom,
    };
    let turned = props
        .get(CELL_PROPS, "style:rotation-angle")
        .and_then(|r| r.parse::<f64>().ok())
        // LibreOffice counts the angles from 0 to 360.
        .map(|r| if r > 180.0 { r - 360.0 } else { r })
        .filter(|r| (-90.0..=90.0).contains(r))
        .map_or(0, |r| r.round() as i16);
    // Letters one below the other.
    let rotation = if props.get(CELL_PROPS, "style:direction") == Some("ttb") { STACKED } else { turned };
    Alignment {
        h,
        v,
        wrap: props.get(CELL_PROPS, "fo:wrap-option") == Some("wrap"),
        shrink: props.get(CELL_PROPS, "style:shrink-to-fit") == Some("true"),
        rotation,
        upright: rotation != 0 && props.get(CELL_PROPS, "style:rotation-align") == Some("none"),
        indent: indent(props.get(PARA, "fo:margin-left")),
        ..Alignment::default()
    }
}

/// The turn of a text whose letters stand one below the other.
pub(super) const STACKED: i16 = 255;

/// The room between the text of a cell and its left, right, top and bottom, where the file states one.
fn padding(props: &Chain<'_>) -> [Option<u16>; 4] {
    ["fo:padding-left", "fo:padding-right", "fo:padding-top", "fo:padding-bottom"].map(|side| {
        let room = props.side(side, "fo:padding").and_then(units::length_pt).filter(|pt| pt.is_finite() && *pt >= 0.0)?;
        Some((room * 100.0).round().min(f64::from(u16::MAX)) as u16)
    })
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
fn protection(props: &impl Props, base: Protection) -> Protection {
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
