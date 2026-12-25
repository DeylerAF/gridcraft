//! The pictures, charts and shapes of a sheet, as `content.xml` gives them. The reader keeps each
//! object as a [`Pending`]: its anchor cell, its offset and size in pixels, and what it refers to.
//! The package is open only after the sheets are read, so [`attach`] resolves the pictures (and,
//! later, the charts) against it and puts the objects into the sheets.
//!
//! An object inside a cell is a frame in that cell's element, and its `svg:x` and `svg:y` are from
//! the cell's top-left corner. An object on the sheet itself (`table:shapes`) has its `svg:x` and
//! `svg:y` from the sheet's top-left corner, and is placed in the cell that holds that point.

mod chart;
mod picture;
mod shape;

pub(super) use chart::{DASHES, addresses, sheet_of};

pub(super) use picture::source_kind;
use std::collections::HashMap;
use std::sync::Arc;

use craft_xml::El;
use gridcraft_core::{CellRef, MAX_COLS, MAX_ROWS};
use gridcraft_model::{Anchor, AnchorMode, Chart, Image, LineIndex, PreservedChart, Shape, Workbook};

use super::SheetMap;
use super::styles::CellStyles;
use super::xml::count;
use crate::{IoError, ReadReport};

/// Objects one read keeps, over all sheets.
const MAX_OBJECTS: usize = 100_000;
/// The largest size, in pixels, of an object or of its offset: a larger one is not a real object.
const MAX_PX: f64 = 1_000_000.0;

/// An object the sheets hold, before its package parts are read.
pub(super) struct Pending {
    /// The cell that holds the object, or `None` for an object on the sheet, whose `x` and `y` are
    /// then from the sheet's top-left corner.
    pub(super) cell: Option<CellRef>,
    /// The offset from the cell (or the sheet's corner), and the size, in pixels at 96 dpi.
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) body: Body,
    /// The object's `draw:z-index`, when the file gives one.
    pub(super) z: Option<u32>,
}

/// What an object is, and where its content is in the package.
pub(super) enum Body {
    /// A picture: the package's paths (or `./` paths) of its bytes in each format the frame offers, and its
    /// description.
    Picture { hrefs: Vec<String>, alt: String },
    /// A chart: the package folder of its object (`./Object 1`).
    Chart { href: String },
    /// A drawn shape, read in full from its element.
    Shape(Box<shape::Draft>),
}

/// The objects one read keeps, by sheet index, and the objects it could not read.
#[derive(Default)]
pub(super) struct Read {
    pub(super) sheets: Vec<(usize, Vec<Pending>)>,
    /// Objects the reader left out: a frame with no size, a kind it does not read, or a part the
    /// package does not hold.
    pub(super) unread: u64,
}

/// The objects in the cells of one row, which sits at `at`. Only the row's own cells are read;
/// the copies a repeated row stands for hold no objects of their own.
pub(super) fn row_objects(row: &El, at: u32, out: &mut Vec<Pending>, unread: &mut u64, styles: &CellStyles) -> Result<(), IoError> {
    let mut col = 0u32;
    for cell in row.elements() {
        if !matches!(cell.name.as_str(), "table:table-cell" | "table:covered-table-cell") {
            continue;
        }
        let repeat = count(cell, "table:number-columns-repeated")?;
        for child in cell.elements().filter(|c| c.name.starts_with("draw:")) {
            if let Some(pending) = read_object(child, Some(CellRef::new(at, col)), unread, styles) {
                out.push(pending);
            }
        }
        col = col.saturating_add(repeat).min(MAX_COLS);
    }
    Ok(())
}

/// The objects of a `table:shapes` element, which sits on the sheet and has no cell of its own.
pub(super) fn sheet_objects(shapes: &El, out: &mut Vec<Pending>, unread: &mut u64, styles: &CellStyles) {
    for child in shapes.elements().filter(|c| c.name.starts_with("draw:")) {
        if let Some(pending) = read_object(child, None, unread, styles) {
            out.push(pending);
        }
    }
}

/// One object element as a [`Pending`]. An object with no size, or of a kind the reader does not
/// read, is `None` and counted in `unread`.
fn read_object(el: &El, cell: Option<CellRef>, unread: &mut u64, styles: &CellStyles) -> Option<Pending> {
    let z = el.attr("draw:z-index").and_then(|z| z.parse::<u32>().ok());
    if let Some(placed) = shape::read(el, styles) {
        return Some(Pending {
            cell,
            z,
            x: placed.x,
            y: placed.y,
            width: placed.width,
            height: placed.height,
            body: Body::Shape(Box::new(placed.draft)),
        });
    }
    let size = (px(el, "svg:width"), px(el, "svg:height"));
    let (Some(width), Some(height)) = size else {
        *unread += 1;
        return None;
    };
    let x = px(el, "svg:x").unwrap_or(0.0);
    let y = px(el, "svg:y").unwrap_or(0.0);
    let body = match el.name.as_str() {
        "draw:frame" => chart::body(el).or_else(|| picture::body(el)),
        _ => None,
    };
    let Some(body) = body.filter(|_| width > 0.0 && height > 0.0) else {
        *unread += 1;
        return None;
    };
    Some(Pending { cell, z, x, y, width, height, body })
}

/// An attribute of length `name` in pixels, or `None` when it is absent, is not a length, or is
/// not within [`MAX_PX`]. A length is in ODF units (`cm`, `mm`, `in`, `pt`, `pc`, `px`).
fn px(el: &El, name: &str) -> Option<f64> {
    let pt = craft_odf::units::length_pt(el.attr(name)?)?;
    let px = pt * 96.0 / 72.0;
    (px.is_finite() && px.abs() <= MAX_PX).then_some(px)
}

/// Puts the objects of each sheet into the workbook. A picture is read from the package; a
/// picture that is missing, or not a format the workbook keeps, is counted in `unread`. The
/// report names what was left out.
pub(super) fn attach(
    package: &mut craft_odf::Package<'_>,
    wb: &mut Workbook,
    map: &SheetMap,
    read: Read,
    report: &mut ReadReport,
) -> Result<(), IoError> {
    let mut unread = read.unread;
    let mut kept = 0usize;
    let mut pictures = picture::Pictures::default();
    let mut originals: Option<chart::Originals> = None;
    let theme = wb.theme.clone();
    // The chart of a PivotTable names it alone, and the names are unique in the file.
    let pivots: HashMap<String, String> = wb
        .sheets
        .iter()
        .flat_map(|sheet| {
            sheet.pivots.iter().map(|pivot| (pivot.name.clone(), format!("{}!{}", gridcraft_core::quote_sheet(&sheet.name), pivot.name)))
        })
        .collect();
    for (index, objects) in read.sheets {
        let Some(slot) = wb.sheets.get_mut(index) else { continue };
        let sheet = Arc::make_mut(slot);
        // The places of the lines are worked out once: a sheet can have a size of its own for each of its rows.
        let rows = LineIndex::new(&sheet.rows, sheet.usual_row_height(), MAX_ROWS);
        let cols = LineIndex::new(&sheet.cols, sheet.default_col_width, MAX_COLS);
        let mut next_id = 1u32;
        // (z-index, id) of each object kept: an object with none sorts above all the others.
        let mut order: Vec<(u32, u32)> = Vec::new();
        let mut charts: Vec<PreservedChart> = Vec::new();
        for object in objects {
            if kept >= MAX_OBJECTS {
                unread += 1;
                continue;
            }
            let id = next_id;
            next_id += 1;
            let z = object.z.unwrap_or(u32::MAX);
            let (cell, dx, dy) = match object.cell {
                Some(cell) => (cell, object.x, object.y),
                None => {
                    let row = rows.at(object.y.max(0.0));
                    let col = cols.at(object.x.max(0.0));
                    (CellRef::new(row, col), object.x - cols.start(col), object.y - rows.start(row))
                }
            };
            let anchor = Anchor {
                cell,
                dx: dx as f32,
                dy: dy as f32,
                width: object.width as f32,
                height: object.height as f32,
                mode: AnchorMode::MoveAndSize,
            };
            match object.body {
                Body::Picture { hrefs, alt } => match pictures.load(package, &hrefs) {
                    Some(picture::Loaded { mime, data, source }) => {
                        kept += 1;
                        if let Some(source) = source.filter(|source| picture::source_kind(source).is_some()) {
                            wb.picture_sources.insert(Image::source_key(&data), source);
                        }
                        sheet.images.push(Image { id, anchor, data, mime: mime.to_string(), alt });
                        order.push((z, id));
                    }
                    None => unread += 1,
                },
                Body::Shape(draft) => {
                    kept += 1;
                    let draft = *draft;
                    sheet.shapes.push(Shape {
                        id,
                        kind: draft.kind,
                        anchor,
                        fill: draft.fill,
                        line: draft.line,
                        text: draft.text,
                        format: draft.format,
                        rotation: draft.rotation,
                        geometry: draft.geometry,
                        math: Default::default(),
                    });
                    order.push((z, id));
                }
                Body::Chart { href } => match chart::load(package, &href, map, &theme) {
                    Some(loaded) => {
                        kept += 1;
                        let pivot = loaded.pivot.as_ref().and_then(|name| pivots.get(name)).cloned();
                        if let Some(parts) = originals.get_or_insert_with(|| chart::Originals::of(package)).keep(package, &loaded) {
                            let chart = Chart { id: 0, anchor, pivot: pivot.clone(), ..loaded.chart.clone() };
                            charts.push(PreservedChart { id, chart, part: format!("{}/content.xml", loaded.folder), parts });
                        }
                        sheet.charts.push(Chart { id, anchor, pivot, ..loaded.chart });
                        order.push((z, id));
                    }
                    None => unread += 1,
                },
            }
        }
        if !charts.is_empty() {
            Arc::make_mut(sheet.preserved.get_or_insert_default()).charts = charts;
        }
        // The file's order, back to front by `draw:z-index`; without one, the order the objects were read in.
        if order.iter().any(|(z, _)| *z != u32::MAX) {
            order.sort_unstable();
            sheet.set_stacking(order.into_iter().map(|(_, id)| id).collect());
        }
    }
    if unread > 0 {
        report.warn(format!("{unread} pictures, charts or shapes were not read: a part is missing, or the kind is not supported."));
    }
    Ok(())
}
