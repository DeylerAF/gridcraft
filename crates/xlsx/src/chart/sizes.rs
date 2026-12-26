//! The sizes of a chart's letters as its file says them: `sz` (hundredths of a point) on the text
//! properties of the chart space, the title, the axes, the legend, the labels of the points and
//! the data table. Only the reader uses them here; the drawing takes them from the model.

use gridcraft_model::ChartText;

use crate::xml::El;

/// Most elements looked into for one size, so that a hostile file with a huge text block costs
/// bounded work.
const MAX_VISITS: usize = 10_000;

/// The size in points of an `sz` attribute, if it has one.
fn points(el: &El) -> Option<f32> {
    el.attr_u32("sz").map(|hundredths| hundredths as f32 / 100.0)
}

/// The first `sz` of an element named `name` inside `el`, in document order, within the visit limit.
fn first_size_of(el: &El, name: &str) -> Option<f32> {
    let mut stack = vec![el];
    let mut visits = 0usize;
    while let Some(e) = stack.pop() {
        visits += 1;
        if visits > MAX_VISITS {
            return None;
        }
        if e.name == name
            && let Some(size) = points(e)
        {
            return Some(size);
        }
        // Pushed in reverse, so that the first child is looked into first.
        stack.extend(e.children.iter().rev());
    }
    None
}

/// The size the text properties `el` (a `c:txPr`, or a `cx:txPr`) say: the first `sz` of an `a:defRPr`
/// inside it, in document order.
pub(crate) fn props_size(el: &El) -> Option<f32> {
    first_size_of(el, "defRPr")
}

/// The size a chart of 2016 says for a title (`cx:title`): the `sz` of its `a:defRPr`, else of its
/// `a:rPr` run, as a hand-made file may give it.
pub(crate) fn chartex_title_size(el: &El) -> Option<f32> {
    props_size(el).or_else(|| first_size_of(el, "rPr"))
}

/// The size a `c:title` says: its first run's `a:rPr`, else the `a:defRPr` of its first paragraph,
/// else the `a:defRPr` of its text properties.
fn title_size(title: &El) -> Option<f32> {
    let paragraphs: Vec<&El> = title.path(&["tx", "rich"]).map(|rich| rich.kids("p").collect()).unwrap_or_default();
    paragraphs
        .iter()
        .flat_map(|p| p.kids("r"))
        .find_map(|r| r.child("rPr").and_then(points))
        .or_else(|| paragraphs.iter().find_map(|p| p.path(&["pPr", "defRPr"]).and_then(points)))
        .or_else(|| title.child("txPr").and_then(props_size))
}

/// The size of the labels of an axis, from its text properties.
fn axis_size(axis: Option<&El>) -> Option<f32> {
    axis.and_then(|a| a.child("txPr")).and_then(props_size)
}

/// The sizes the chart says, from its chart space (`root`), its plot area and its primary axes.
/// The labels of the axes take the category axis's size, else the value axis's: the drawing sizes
/// both axes' labels alike. The labels of the points are those of the first group or series that
/// has them.
pub(crate) fn chart_text(root: Option<&El>, plot: Option<&El>, x_ax: Option<&El>, y_ax: Option<&El>) -> ChartText {
    let chart = root.and_then(|r| r.child("chart"));
    let groups = plot.into_iter().flat_map(|p| p.children.iter()).filter(|g| g.name.ends_with("Chart"));
    let data_labels = groups
        .clone()
        .filter_map(|g| g.child("dLbls").and_then(|d| d.child("txPr")).and_then(props_size))
        .chain(groups.flat_map(|g| g.kids("ser")).filter_map(|s| s.child("dLbls").and_then(|d| d.child("txPr")).and_then(props_size)))
        .next();
    let axis_titles = [x_ax, y_ax].into_iter().flatten().find_map(|a| a.child("title").and_then(title_size));
    ChartText {
        chart: root.and_then(|r| r.child("txPr")).and_then(props_size),
        title: chart.and_then(|c| c.child("title")).and_then(title_size),
        axis_titles,
        labels: axis_size(x_ax).or_else(|| axis_size(y_ax)),
        legend: chart.and_then(|c| c.child("legend")).and_then(|l| l.child("txPr")).and_then(props_size),
        data_labels,
        data_table: plot.and_then(|p| p.child("dTable")).and_then(|t| t.child("txPr")).and_then(props_size),
    }
}
