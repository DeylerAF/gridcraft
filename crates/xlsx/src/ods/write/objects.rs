//! Pictures, charts and shapes as the file holds them: a frame in the cell each object is anchored
//! to, and the package parts the frames point to. The reader of the parent module reads each frame
//! back to the same object, and a kind the file does not hold is left out, with a warning.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use craft_xml::{esc, esc_attr};
use gridcraft_core::CellRef;
use gridcraft_model::{Anchor, Image, ObjKind, ShapeKind, Sheet};

use super::Ctx;
use super::chart;
use super::shape;

/// The package parts the objects need, which `write_ods_report` adds to the package.
#[derive(Default)]
pub(super) struct Parts {
    /// Pictures by their package path: the media type and the bytes.
    pub(super) pictures: BTreeMap<String, (String, Arc<Vec<u8>>)>,
    /// The `content.xml` of each chart object, in order: object `n` is the folder `Object n`.
    pub(super) charts: Vec<String>,
    /// Whether a line has an arrow head, which needs the marker the document defines.
    pub(super) markers: bool,
}

/// The marker of an arrow head, which the document's automatic styles define when a line uses it.
pub(super) fn marker_xml(parts: &Parts) -> String {
    if parts.markers {
        format!("<draw:marker draw:name=\"{}\" svg:viewBox=\"0 0 300 300\" svg:d=\"M150 0l150 300h-300z\"/>", shape::ARROW)
    } else {
        String::new()
    }
}

/// The cells that hold an object. Each needs its element in the file, even when it holds nothing.
pub(super) fn anchors(sheet: &Sheet) -> Vec<CellRef> {
    let images = sheet.images.iter().map(|i| i.anchor.cell);
    images.chain(sheet.charts.iter().map(|c| c.anchor.cell)).chain(sheet.shapes.iter().map(|s| s.anchor.cell)).collect()
}

/// The `draw:z-index` of each object of a sheet: its place in the sheet's order, back to front. It is
/// built once per sheet, since a lookup per object would walk the whole order again.
#[derive(Default)]
pub(super) struct ZOrder(HashMap<(ObjKind, u32), usize>);

impl ZOrder {
    pub(super) fn of(sheet: &Sheet) -> ZOrder {
        let mut places = HashMap::new();
        for (at, (o, _)) in sheet.stacked().iter().enumerate() {
            // The first place wins, as the first object of a kind and id is the one a lookup finds.
            places.entry((o.kind, o.id)).or_insert(at);
        }
        ZOrder(places)
    }

    /// The place of the object `kind` `id`; 0 for an object the order does not hold.
    fn get(&self, kind: ObjKind, id: u32) -> usize {
        self.0.get(&(kind, id)).copied().unwrap_or(0)
    }
}

/// The frames of the objects anchored in cell `addr`, in the order the sheet holds them.
pub(super) fn frames(ctx: &mut Ctx, sheet: &Sheet, addr: CellRef) -> String {
    let here = sheet.images.iter().any(|i| i.anchor.cell == addr)
        || sheet.charts.iter().any(|c| c.anchor.cell == addr)
        || sheet.shapes.iter().any(|s| s.anchor.cell == addr);
    if !here {
        return String::new();
    }
    // Each object keeps its place in the sheet's order, back to front, as its `draw:z-index`.
    let order = Arc::clone(&ctx.z_order);
    let z = |kind: ObjKind, id: u32| order.get(kind, id);
    let mut out = String::new();
    for image in sheet.images.iter().filter(|i| i.anchor.cell == addr) {
        out.push_str(&with_z_index(picture(ctx, image), z(ObjKind::Image, image.id)));
    }
    for chart in sheet.charts.iter().filter(|c| c.anchor.cell == addr) {
        out.push_str(&with_z_index(chart::frame(ctx, chart), z(ObjKind::Chart, chart.id)));
    }
    for drawn in sheet.shapes.iter().filter(|s| s.anchor.cell == addr) {
        let kind = if drawn.kind == ShapeKind::Equation { ObjKind::Equation } else { ObjKind::Shape };
        out.push_str(&with_z_index(shape::frame(ctx, drawn), z(kind, drawn.id)));
    }
    out
}

/// `frame`, one `draw:` element, with its `draw:z-index`: the attribute goes right after the element's name.
/// A frame that is left out (an empty string) is kept empty.
fn with_z_index(frame: String, z: usize) -> String {
    match frame.find([' ', '>', '/']) {
        Some(end) => format!("{} draw:z-index=\"{z}\"{}", &frame[..end], &frame[end..]),
        None => frame,
    }
}

/// The `draw:frame` of a picture. Its bytes are a package part named by their content, so a
/// picture that repeats is stored once.
fn picture(ctx: &mut Ctx, image: &Image) -> String {
    let ext = crate::drawing::image_ext(&image.mime, &image.data);
    if !matches!(ext, "png" | "jpeg" | "gif" | "bmp") {
        ctx.losses.features.insert("pictures in formats the file does not hold");
        return String::new();
    }
    let hash = content_hash(&image.data);
    let mut path = format!("Pictures/{hash:016x}.{ext}");
    let mut n = 1;
    while let Some((_, data)) = ctx.parts.pictures.get(&path) {
        if data.as_slice() == image.data.as_slice() {
            break;
        }
        path = format!("Pictures/{hash:016x}-{n}.{ext}");
        n += 1;
    }
    let media = crate::drawing::image_content_type(ext);
    ctx.parts.pictures.entry(path.clone()).or_insert_with(|| (media.to_string(), image.data.clone()));
    let desc = if image.alt.is_empty() { String::new() } else { format!("<svg:desc>{}</svg:desc>", esc(&image.alt)) };
    format!(
        "<draw:frame draw:name=\"Picture {id}\"{place}><draw:image xlink:href=\"{href}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>{desc}</draw:frame>",
        id = image.id,
        place = placement(&image.anchor),
        href = esc_attr(&path),
    )
}

/// The position and size of a frame, relative to its cell: `svg:x`, `svg:y`, `svg:width` and
/// `svg:height`, in inches (the anchor's offsets and size are in pixels at 96 dpi).
fn placement(anchor: &Anchor) -> String {
    let inch = |px: f32| format!("{:.4}in", f64::from(px) / 96.0);
    format!(
        " svg:x=\"{}\" svg:y=\"{}\" svg:width=\"{}\" svg:height=\"{}\"",
        inch(anchor.dx),
        inch(anchor.dy),
        inch(anchor.width),
        inch(anchor.height)
    )
}

/// A 64-bit FNV-1a hash of `data`, which names a picture's part.
fn content_hash(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}
