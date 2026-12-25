//! Drawing objects GridCraft shows but cannot edit: groups, SmartArt, OLE objects, linked pictures
//! and other graphic frames. Each is read into a [`KeptObject`]: its name, and what it shows as
//! [`KeptPart`]s in drawing order. The XML and the parts it reaches are kept by `keep.rs` and the
//! passthrough reader, so a save writes the object back as it was read.
//!
//! Positions are worked out in the object's own box: each piece's centre, size and rotation are
//! carried through the transforms of the groups it sits in (offset, scale, flips and rotation),
//! then given as fractions of the object's box.

use std::collections::HashMap;
use std::sync::Arc;

use gridcraft_model::{Anchor, KeptBody, KeptKind, KeptObject, KeptPart, KeptPicture};

use super::{mime_for, read_shape};
use crate::IoError;
use crate::package::Rel;
use crate::read::Ctx;
use crate::tables::EMU_PER_PX;
use crate::xml::El;

/// The most pieces one kept object shows; the rest are not shown (the object is kept whole).
const MAX_PIECES: usize = 4096;
/// The deepest group the reader follows.
const MAX_DEPTH: usize = 16;
/// The picture bytes one kept object shows, each picture part counted once.
const MAX_PICTURE_BYTES: usize = 32 * 1024 * 1024;
/// The fractions a piece's box may take. It can reach out of the object's box: the box of a long, thin piece on its side is as
/// many times wider than what is seen of it as the piece is longer than it is wide.
const FRACTION_MIN: f64 = -50.0;
const FRACTION_MAX: f64 = 51.0;

/// A kept object as read: the object, and the relationship ids of its drawing beyond its XML (the
/// SmartArt drawing part, which the diagram's data part names), which are kept with it.
pub(super) struct Read {
    pub(super) object: KeptObject,
    pub(super) extra: Vec<String>,
}

/// The kind of a drawing object GridCraft keeps, by its element.
pub(super) fn kind_of(obj: &El) -> Option<KeptKind> {
    match obj.name.as_str() {
        "grpSp" => Some(KeptKind::Group),
        "pic" => Some(KeptKind::LinkedPicture),
        "graphicFrame" => {
            let uri = obj.path(&["graphic", "graphicData"]).and_then(|d| d.attr("uri")).unwrap_or("");
            Some(if uri.contains("drawingml/2006/diagram") {
                KeptKind::Diagram
            } else if uri.contains("/ole") {
                KeptKind::Embedded
            } else {
                KeptKind::Other
            })
        }
        _ => None,
    }
}

/// The branch of an `mc:AlternateContent` that is read: its Choice when the Choice holds an object
/// the reader shows (the branch Excel shows), else its Fallback.
pub(super) fn alternate_branch(alt: &El) -> Option<&El> {
    alt.child("Choice").filter(|c| choice_is_read(c)).or_else(|| alt.child("Fallback"))
}

/// Whether a Choice holds an object the reader shows: a shape, connector, picture, group or frame.
fn choice_is_read(choice: &El) -> bool {
    choice.children.iter().any(|c| matches!(c.name.as_str(), "sp" | "cxnSp" | "pic" | "grpSp" | "graphicFrame"))
}

/// Reads the kept object `obj` (of kind `kind`) of drawing part `rels` owner, placed at `anchor`
/// with workbook id `id`. A piece that cannot be read is left out with a warning.
pub(super) fn read(cx: &mut Ctx<'_>, part: &str, rels: &[Rel], obj: &El, kind: KeptKind, anchor: Anchor, id: u32) -> Result<Read, IoError> {
    let (drawing, extra) = match kind {
        KeptKind::Group => {
            let mut walk = Walk::new(cx, rels.to_vec());
            walk.box_emu = (f64::from(anchor.width) * EMU_PER_PX, f64::from(anchor.height) * EMU_PER_PX);
            walk.group(obj, 0)?;
            (walk.finish(part), vec![])
        }
        KeptKind::Diagram => diagram(cx, rels, obj, part)?,
        KeptKind::Embedded => (ole_picture(cx, rels, obj)?, vec![]),
        KeptKind::LinkedPicture | KeptKind::Other => (vec![], vec![]),
    };
    let cnv = cnv_pr(obj);
    let object = KeptObject {
        id,
        anchor,
        kind,
        name: cnv.and_then(|c| c.attr("name")).unwrap_or("").to_string(),
        alt: cnv.and_then(|c| c.attr("descr")).unwrap_or("").to_string(),
        drawing,
    };
    Ok(Read { object, extra })
}

/// The `cNvPr` of an object (in its `nv…` properties element).
fn cnv_pr(obj: &El) -> Option<&El> {
    obj.children.iter().filter(|c| c.name.starts_with("nv")).find_map(|nv| nv.child("cNvPr"))
}

/// A SmartArt diagram: the shapes its drawing part holds are its pieces, in the frame's own
/// coordinates. The drawing part is named by the data part (`dataModelExt relId`), and that
/// relationship is returned so it is kept with the diagram.
fn diagram(cx: &mut Ctx<'_>, rels: &[Rel], frame: &El, part: &str) -> Result<(Vec<KeptPart>, Vec<String>), IoError> {
    let Some(dm) = frame.path(&["graphic", "graphicData", "relIds"]).and_then(|r| r.attr("dm")) else { return Ok((vec![], vec![])) };
    let Some(data) = rels.iter().find(|r| r.id == dm && !r.external) else { return Ok((vec![], vec![])) };
    let data_target = data.target.clone();
    let Some(data_xml) = cx.optional_xml(&data_target)? else { return Ok((vec![], vec![])) };
    let Some(drawing_id) = find_desc(&data_xml, "dataModelExt").and_then(|e| e.attr("relId")).map(str::to_string) else {
        return Ok((vec![], vec![]));
    };
    let Some(drawing_rel) = rels.iter().find(|r| r.id == drawing_id && !r.external) else { return Ok((vec![], vec![])) };
    let drawing_target = drawing_rel.target.clone();
    let extra = vec![drawing_id];
    let Some(drawing) = cx.optional_xml(&drawing_target)? else { return Ok((vec![], extra)) };
    let Some(tree) = find_desc(&drawing, "spTree") else { return Ok((vec![], extra)) };
    // The drawing's pictures are named by its own relationships.
    let own_rels = cx.pkg.rels(&drawing_target)?;
    let frame_ext = frame.child("xfrm").and_then(|x| x.child("ext"));
    let ext = (num(frame_ext.and_then(|e| e.attr("cx"))).unwrap_or(0.0), num(frame_ext.and_then(|e| e.attr("cy"))).unwrap_or(0.0));
    let level = Level { off: (0.0, 0.0), ext, ch_off: (0.0, 0.0), ch_ext: ext, rot: 0.0, flip_h: false, flip_v: false };
    let mut walk = Walk::new(cx, own_rels);
    walk.levels.push(level);
    walk.children(tree, 0)?;
    Ok((walk.finish(part), extra))
}

/// An OLE object's fallback picture, when it is a PNG, JPEG or GIF: it fills the object's box.
fn ole_picture(cx: &mut Ctx<'_>, rels: &[Rel], frame: &El) -> Result<Vec<KeptPart>, IoError> {
    let Some(pic) = find_desc(frame, "pic") else { return Ok(vec![]) };
    let Some(rid) = pic.path(&["blipFill", "blip"]).and_then(|b| b.attr("embed")) else { return Ok(vec![]) };
    let Some(rel) = rels.iter().find(|r| r.id == rid && !r.external) else { return Ok(vec![]) };
    let target = rel.target.clone();
    let Some(bytes) = cx.pkg.read(&target)? else { return Ok(vec![]) };
    let Some(mime) = picture_mime(&bytes) else { return Ok(vec![]) };
    let body = KeptBody::Picture(KeptPicture { data: Arc::from(bytes), mime: mime.to_string(), alt: String::new() });
    Ok(vec![KeptPart { rect: [0.0, 0.0, 1.0, 1.0], rotation: 0.0, body }])
}

/// The MIME type of an image that is a PNG, JPEG or GIF, by its first bytes.
fn picture_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else {
        None
    }
}

/// A group's or frame's coordinate space: its box in the space it sits in (`off`, `ext`), the
/// space its children are laid out in (`ch_off`, `ch_ext`), and its rotation (degrees) and flips.
#[derive(Clone, Copy, Debug)]
struct Level {
    off: (f64, f64),
    ext: (f64, f64),
    ch_off: (f64, f64),
    ch_ext: (f64, f64),
    rot: f64,
    flip_h: bool,
    flip_v: bool,
}

impl Level {
    /// Maps a box (its centre, size and rotation in degrees) from this level's child space into
    /// the space the level sits in. Flips mirror about the level's centre, and the rotation turns
    /// the box about it, clockwise on the screen.
    fn map(&self, centre: (f64, f64), size: (f64, f64), rot: f64) -> ((f64, f64), (f64, f64), f64) {
        let sx = scale(self.ext.0, self.ch_ext.0);
        let sy = scale(self.ext.1, self.ch_ext.1);
        let mut p = (self.off.0 + (centre.0 - self.ch_off.0) * sx, self.off.1 + (centre.1 - self.ch_off.1) * sy);
        let gc = (self.off.0 + self.ext.0 / 2.0, self.off.1 + self.ext.1 / 2.0);
        let mut rot = rot;
        if self.flip_h {
            p.0 = 2.0 * gc.0 - p.0;
        }
        if self.flip_v {
            p.1 = 2.0 * gc.1 - p.1;
        }
        match (self.flip_h, self.flip_v) {
            (true, true) => rot += 180.0,
            (true, false) | (false, true) => rot = -rot,
            (false, false) => {}
        }
        let (sin, cos) = self.rot.to_radians().sin_cos();
        let (dx, dy) = (p.0 - gc.0, p.1 - gc.1);
        let p = (gc.0 + dx * cos - dy * sin, gc.1 + dx * sin + dy * cos);
        (p, (size.0 * sx.abs(), size.1 * sy.abs()), rot + self.rot)
    }
}

/// The scale from a child space of `ch` units to a box of `ext` units (1 when the child space has
/// no size).
fn scale(ext: f64, ch: f64) -> f64 {
    if ch == 0.0 { 1.0 } else { ext / ch }
}

/// The level of a group, from the `xfrm` of its properties element.
fn level_of(props: &El) -> Option<Level> {
    let x = props.child("xfrm")?;
    let pair = |name: &str, a: &str, b: &str| Some((num(x.child(name)?.attr(a))?, num(x.child(name)?.attr(b))?));
    let off = pair("off", "x", "y")?;
    let ext = pair("ext", "cx", "cy")?;
    Some(Level {
        off,
        ext,
        ch_off: pair("chOff", "x", "y").unwrap_or((0.0, 0.0)),
        ch_ext: pair("chExt", "cx", "cy").unwrap_or(ext),
        rot: num(x.attr("rot")).unwrap_or(0.0) / 60000.0,
        flip_h: x.flag("flipH", false),
        flip_v: x.flag("flipV", false),
    })
}

/// A piece's box in the space it sits in: centre, size and rotation in degrees.
struct Boxed {
    centre: (f64, f64),
    size: (f64, f64),
    rot: f64,
}

/// The box of a piece, from the `xfrm` of its properties element.
fn box_of(props: &El) -> Option<Boxed> {
    let x = props.child("xfrm")?;
    let off = (num(x.child("off")?.attr("x"))?, num(x.child("off")?.attr("y"))?);
    let size = (num(x.child("ext")?.attr("cx"))?, num(x.child("ext")?.attr("cy"))?);
    Some(Boxed { centre: (off.0 + size.0 / 2.0, off.1 + size.1 / 2.0), size, rot: num(x.attr("rot")).unwrap_or(0.0) / 60000.0 })
}

/// Walks a group's pieces, in drawing order, through the levels they sit in.
struct Walk<'x, 'c> {
    cx: &'x mut Ctx<'c>,
    /// The relationships of the part the pieces are in (their pictures are named by them).
    rels: Vec<Rel>,
    /// The levels from the outermost (the object's own) to the innermost group.
    levels: Vec<Level>,
    pieces: Vec<KeptPart>,
    pictures: HashMap<String, Arc<[u8]>>,
    picture_bytes: usize,
    truncated: bool,
    /// The object's anchored box in EMU: the box of the outermost group when it has no transform.
    box_emu: (f64, f64),
    /// Whether a group without a transform was read (its pieces then sit in its anchored box).
    untransformed: bool,
    /// How many children were not shown, and the name of the first one.
    skipped: usize,
    skipped_first: Option<String>,
}

impl<'x, 'c> Walk<'x, 'c> {
    fn new(cx: &'x mut Ctx<'c>, rels: Vec<Rel>) -> Walk<'x, 'c> {
        Walk {
            cx,
            rels,
            levels: vec![],
            pieces: vec![],
            pictures: HashMap::new(),
            picture_bytes: 0,
            truncated: false,
            box_emu: (0.0, 0.0),
            untransformed: false,
            skipped: 0,
            skipped_first: None,
        }
    }

    /// A group and its pieces. Its own level is the object's box when it is the outermost group.
    fn group(&mut self, grp: &El, depth: usize) -> Result<(), IoError> {
        if depth > MAX_DEPTH {
            self.truncated = true;
            return Ok(());
        }
        let level = match grp.child("grpSpPr").and_then(level_of) {
            Some(level) => level,
            None => {
                self.untransformed = true;
                self.plain_level()
            }
        };
        self.levels.push(level);
        let done = self.children(grp, depth);
        self.levels.pop();
        done
    }

    /// The pieces among the children of `el`, in drawing order.
    fn children(&mut self, el: &El, depth: usize) -> Result<(), IoError> {
        for child in &el.children {
            if self.pieces.len() >= MAX_PIECES {
                self.truncated = true;
                break;
            }
            match child.name.as_str() {
                "sp" | "cxnSp" => self.shape(child),
                "pic" => self.picture(child)?,
                "grpSp" => self.group(child, depth + 1)?,
                "AlternateContent" => {
                    if let Some(branch) = alternate_branch(child) {
                        self.children(branch, depth)?;
                    }
                }
                // The group's own properties and extension lists hold no piece.
                "nvGrpSpPr" | "grpSpPr" | "extLst" => {}
                _ => self.skip(child),
            }
        }
        Ok(())
    }

    /// Counts a child that is not shown; `finish` warns about them.
    fn skip(&mut self, child: &El) {
        self.skipped += 1;
        self.skipped_first.get_or_insert_with(|| child.name.clone());
    }

    /// The level of a group with no transform: its child space is the space it sits in, so it adds
    /// no transform of its own. The outermost group takes the object's anchored box as its box.
    fn plain_level(&self) -> Level {
        let (w, h) = if self.levels.is_empty() { self.box_emu } else { (0.0, 0.0) };
        Level { off: (0.0, 0.0), ext: (w, h), ch_off: (0.0, 0.0), ch_ext: (w, h), rot: 0.0, flip_h: false, flip_v: false }
    }

    fn shape(&mut self, el: &El) {
        let Some(bx) = el.child("spPr").and_then(box_of) else { return self.skip(el) };
        let Some(shape) = read_shape(el, Anchor::default(), self.cx.shape_outline_theme.as_ref()) else { return self.skip(el) };
        self.place(bx, KeptBody::Shape(Box::new(shape)));
    }

    fn picture(&mut self, el: &El) -> Result<(), IoError> {
        let Some(bx) = el.child("spPr").and_then(box_of) else {
            self.skip(el);
            return Ok(());
        };
        let Some(rid) = el.path(&["blipFill", "blip"]).and_then(|b| b.attr("embed")) else {
            self.skip(el);
            return Ok(());
        };
        let Some(rel) = self.rels.iter().find(|r| r.id == rid && !r.external) else {
            self.skip(el);
            return Ok(());
        };
        let target = rel.target.clone();
        let Some(data) = self.image(&target)? else { return Ok(()) };
        let alt = el.path(&["nvPicPr", "cNvPr"]).and_then(|c| c.attr("descr")).unwrap_or("").to_string();
        self.place(bx, KeptBody::Picture(KeptPicture { data, mime: mime_for(&target).to_string(), alt }));
        Ok(())
    }

    /// A picture part's bytes, read once however many pieces show it. None when the part is
    /// missing or the picture budget is spent.
    fn image(&mut self, target: &str) -> Result<Option<Arc<[u8]>>, IoError> {
        if let Some(data) = self.pictures.get(target) {
            return Ok(Some(Arc::clone(data)));
        }
        let Some(bytes) = self.cx.pkg.read(target)? else {
            self.cx.warn(format!("missing picture {target}"));
            return Ok(None);
        };
        if self.picture_bytes.saturating_add(bytes.len()) > MAX_PICTURE_BYTES {
            self.truncated = true;
            return Ok(None);
        }
        self.picture_bytes += bytes.len();
        let data: Arc<[u8]> = Arc::from(bytes);
        self.pictures.insert(target.to_string(), Arc::clone(&data));
        Ok(Some(data))
    }

    /// Adds a piece, placed through every level above it, as fractions of the outermost level's box.
    fn place(&mut self, bx: Boxed, body: KeptBody) {
        let (mut centre, mut size, mut rot) = (bx.centre, bx.size, bx.rot);
        for level in self.levels.iter().rev() {
            (centre, size, rot) = level.map(centre, size, rot);
        }
        let Some(top) = self.levels.first().copied() else { return };
        let (mut off, (mut w, mut h)) = (top.off, top.ext);
        if super::lies_on_its_side(top.rot) {
            // The object's box is where its own one is after a quarter of a turn.
            off = (off.0 + (w - h) / 2.0, off.1 + (h - w) / 2.0);
            (w, h) = (h, w);
        }
        let (w, h) = (w.max(1.0), h.max(1.0));
        let x = (centre.0 - size.0 / 2.0 - off.0) / w;
        let y = (centre.1 - size.1 / 2.0 - off.1) / h;
        let rect = [x, y, size.0 / w, size.1 / h].map(|v| if v.is_finite() { v.clamp(FRACTION_MIN, FRACTION_MAX) as f32 } else { 0.0 });
        self.pieces.push(KeptPart { rect, rotation: rot.rem_euclid(360.0) as f32, body });
    }

    /// The pieces, with a warning when some were left out.
    fn finish(self, part: &str) -> Vec<KeptPart> {
        if self.truncated {
            self.cx.warn(format!("{part}: a drawing object shows only part of its pieces ({MAX_PIECES} at most)"));
        }
        if self.untransformed {
            self.cx.warn(format!("{part}: a group has no transform (a:xfrm); its pieces are placed as if it had none"));
        }
        if let Some(first) = &self.skipped_first {
            self.cx.warn(format!("{part}: {} piece(s) of a drawing object are not shown, first {first}", self.skipped));
        }
        self.pieces
    }
}

/// A number from an attribute, when it is finite.
fn num(v: Option<&str>) -> Option<f64> {
    v?.trim().parse::<f64>().ok().filter(|n| n.is_finite())
}

/// The first element named `name` under `el` (or `el` itself), depth first.
fn find_desc<'a>(el: &'a El, name: &str) -> Option<&'a El> {
    fn go<'a>(el: &'a El, name: &str, depth: usize) -> Option<&'a El> {
        if depth > 64 {
            return None;
        }
        if el.name == name {
            return Some(el);
        }
        el.children.iter().find_map(|c| go(c, name, depth + 1))
    }
    go(el, name, 0)
}
