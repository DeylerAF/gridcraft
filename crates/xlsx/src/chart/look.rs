//! The look of a chart made here, said in its file: the greys of the text and the lines, the sizes of the letters and the shape of the
//! marks that `gridcraft_chart` draws. A chart that says nothing about them is drawn as those of 2007 were: with black grid lines, a
//! bold title and a mark of another shape for each series.

use gridcraft_model::{Chart, Color};

use super::G;

/// A grey made from the theme's text colour: how much of it is left, and how much light is added, in thousandths of a percent.
#[derive(Clone, Copy)]
pub(super) struct Grey(u32, u32);

/// Titles, the labels of the axes and the legend.
pub(super) const TEXT: Grey = Grey(65_000, 35_000);
/// The labels of the points.
const LABEL: Grey = Grey(75_000, 25_000);
/// Grid lines, and the border of the chart.
pub(super) const GRID: Grey = Grey(15_000, 85_000);
/// The lines of the grid between those.
pub(super) const MINOR_GRID: Grey = Grey(5_000, 95_000);
/// The line of an axis, and those of a data table.
pub(super) const AXIS: Grey = Grey(25_000, 75_000);
/// The lines and the bodies of a stock chart.
pub(super) const STOCK: Grey = Grey(75_000, 25_000);

/// The letters of the title, of the titles of the axes and of everything else, in hundredths of a point.
pub(super) const TITLE: u32 = 1400;
pub(super) const AXIS_TITLE: u32 = 1000;
pub(super) const LETTERS: u32 = 900;

/// Three quarters of a point, in EMU.
const THIN: u32 = 9525;

/// No fill and no line.
pub(super) const PLAIN: &str = "<c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr>";
/// The white line around a slice or a bubble.
const EDGE: &str = "<a:solidFill><a:schemeClr val=\"bg1\"/></a:solidFill>";

impl Grey {
    /// The colour as it is read back.
    pub(super) fn color(self) -> Color {
        Color::Theme(1, i16::try_from(self.1 / 100).unwrap_or(0))
    }

    pub(super) fn fill(self) -> String {
        format!("<a:solidFill><a:schemeClr val=\"tx1\"><a:lumMod val=\"{}\"/><a:lumOff val=\"{}\"/></a:schemeClr></a:solidFill>", self.0, self.1)
    }
}

/// The element `name` with how letters of `size` look: `a:defRPr` for a paragraph, `a:rPr` for a run.
pub(super) fn letters(name: &str, size: u32, grey: Grey) -> String {
    format!("<a:{name} sz=\"{size}\" b=\"0\">{}</a:{name}>", grey.fill())
}

fn text_of(size: u32, grey: Grey) -> String {
    format!("<c:txPr>{}</c:txPr>", body_of(&letters("defRPr", size, grey)))
}

fn body_of(look: &str) -> String {
    format!("<a:bodyPr/><a:lstStyle/><a:p><a:pPr>{look}</a:pPr><a:endParaRPr lang=\"en-US\"/></a:p>")
}

/// The letters of a chart of the kinds of 2016 that says nothing about its own, of `size`.
pub(crate) fn chartex_letters(size: u32) -> String {
    format!("<cx:txPr>{}</cx:txPr>", body_of(&letters("defRPr", size, TEXT)))
}

/// The letters of its title, or of the title of an axis, of `size`.
pub(crate) fn chartex_title(size: u32) -> String {
    format!("<cx:txPr>{}</cx:txPr>", body_of(&letters("defRPr", size, TEXT)))
}

/// The letters of labels of `size` in the colour `fill` paints with.
pub(crate) fn chartex_text(fill: &str, size: u32) -> String {
    format!("<cx:txPr>{}</cx:txPr>", body_of(&format!("<a:defRPr sz=\"{size}\" b=\"0\">{fill}</a:defRPr>")))
}

/// The letters of an axis, of the legend, of a data table and of whatever says nothing else, in
/// hundredths of a point of `size`.
pub(super) fn text(size: u32) -> String {
    text_of(size, TEXT)
}

/// The letters of a title that is the name of the only series, of `size`.
pub(super) fn automatic_title(size: u32) -> String {
    text_of(size, TEXT)
}

/// `pt` (a size the model gives, in points) in hundredths of a point, else `default` (the size this
/// writer always used).
pub(super) fn hundredths(pt: Option<f32>, default: u32) -> u32 {
    pt.map_or(default, |pt| (pt * 100.0).round() as u32)
}

/// A shape without a fill, with a thin line.
pub(super) fn line(grey: Grey) -> String {
    line_as_wide(grey, THIN)
}

/// The same with a line `width` EMU wide.
pub(super) fn line_as_wide(grey: Grey, width: u32) -> String {
    format!("<c:spPr><a:noFill/><a:ln w=\"{width}\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\">{}<a:round/></a:ln></c:spPr>", grey.fill())
}

/// The chart itself: white, with a light border, and the letters of what says nothing about its own, of `size`.
pub(super) fn chart_space(size: u32) -> String {
    format!("<c:spPr>{EDGE}<a:ln w=\"12700\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\">{}<a:round/></a:ln></c:spPr>{}", GRID.fill(), text(size))
}

/// How wide a line of the chart is drawn, in EMU.
pub(super) fn line_width(chart: &Chart) -> u32 {
    match chart.style {
        1 => 38_100,
        9 => 63_500,
        _ => 28_575,
    }
}

/// A round mark, in the colour `fill` or in the one of its series.
pub(super) fn mark(fill: Option<&str>) -> String {
    let look = fill.map(|c| format!("<c:spPr><a:solidFill>{c}</a:solidFill><a:ln w=\"{THIN}\"><a:solidFill>{c}</a:solidFill></a:ln></c:spPr>"));
    format!("<c:marker><c:symbol val=\"circle\"/><c:size val=\"5\"/>{}</c:marker>", look.unwrap_or_default())
}

/// The white line around the slices of a pie (`wide`) or around a bubble.
pub(super) fn edge(wide: bool) -> String {
    format!("<a:ln w=\"{}\">{EDGE}</a:ln>", if wide { 19_050 } else { THIN })
}

/// The look and the place of the labels of group `g`, before what they show. A group that has one place for them says none.
pub(super) fn labels(g: G, size: u32) -> String {
    let place = match g {
        G::Bar { grouping: "clustered", .. } => "outEnd",
        G::Bar { .. } => "ctr",
        G::Line { .. } | G::Scatter { .. } | G::Bubble => "t",
        G::Pie => "bestFit",
        _ => "",
    };
    let place = if place.is_empty() { String::new() } else { format!("<c:dLblPos val=\"{place}\"/>") };
    format!("{PLAIN}{}{place}", text_of(size, LABEL))
}

/// The dash of a day's closing price.
pub(super) fn dash() -> String {
    let line = STOCK.fill();
    format!("<c:marker><c:symbol val=\"dot\"/><c:size val=\"5\"/><c:spPr>{line}<a:ln w=\"{THIN}\">{line}</a:ln></c:spPr></c:marker>")
}

/// The fill of bubble series `idx`, in the colour of its own (`a:srgbClr`) or in the theme's, a quarter of it let through.
pub(super) fn see_through(color: Option<&str>, idx: usize) -> String {
    let theme = format!("<a:schemeClr val=\"accent{}\"/>", idx % 6 + 1);
    let name = if color.is_some() { "a:srgbClr" } else { "a:schemeClr" };
    let open = color.unwrap_or(&theme).trim_end_matches("/>");
    format!("<a:solidFill>{open}><a:alpha val=\"75000\"/></{name}></a:solidFill>")
}

/// The bodies of the days of a stock chart with an opening price: white when it rose, dark when it fell.
pub(super) fn up_down_bars() -> String {
    let body = |fill: &str| format!("<c:spPr>{fill}<a:ln w=\"12700\">{}</a:ln></c:spPr>", STOCK.fill());
    format!(
        "<c:upDownBars><c:gapWidth val=\"150\"/><c:upBars>{}</c:upBars><c:downBars>{}</c:downBars></c:upDownBars>",
        body(EDGE),
        body(&STOCK.fill())
    )
}
