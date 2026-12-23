//! `shape.change`: which shape a shape is, how it is mirrored and the ends of a line; and the shapes
//! `insert.shape` makes by the name of their preset.

use craft_drawingml::preset;
use gridcraft_model::{Shape, ShapeGeometry, ShapeTextAlign, ShapeTextAnchor};

use super::{EngineError, Json, PROTECTED, Result, Session, ShapeKind, bad, bool_param, edit, ok, str_param, u32_param};

const CMD: &str = "shape.change";
/// The ends a line can have.
const ENDS: [&str; 6] = ["none", "triangle", "stealth", "diamond", "oval", "arrow"];

/// The kind and the geometry of a new shape that is a preset, by its name (`star5`), or `None` for a
/// name no preset has.
pub(super) fn of_preset(name: &str) -> Option<(ShapeKind, Option<ShapeGeometry>)> {
    // A text box is a kind of its own: as a preset it would keep a geometry named `textBox`, which
    // no drawing preset is, and its kind would fall back to a rectangle.
    if name == "textBox" {
        return Some((ShapeKind::TextBox, None));
    }
    let info = preset::info(name)?;
    let kind = ShapeKind::of_preset(info.name).unwrap_or(ShapeKind::Rectangle);
    // The gallery calls this one an arrow; the plain line is `line`.
    let line_ends = (info.name == "straightConnector1").then(|| ("none".to_string(), "triangle".to_string()));
    Some((kind, settled(kind, ShapeGeometry { preset: info.name.into(), line_ends, ..ShapeGeometry::default() })))
}

/// The geometry a shape has to keep: none when its kind says it all.
fn settled(kind: ShapeKind, geometry: ShapeGeometry) -> Option<ShapeGeometry> {
    let ends_said = geometry.line_ends.as_ref().is_none_or(|(head, tail)| (head.as_str(), tail.as_str()) == kind.line_ends(&geometry.preset));
    let plain = geometry.paths.is_empty()
        && geometry.adjust.is_empty()
        && !geometry.flip_h
        && !geometry.flip_v
        && ends_said
        && geometry.preset == kind.preset();
    (!plain).then_some(geometry)
}

pub(super) fn shape_change(s: &mut Session, p: &Json) -> Result<Json> {
    let id = u32_param(p, "id").ok_or_else(|| bad(CMD, "`id` must be a shape id"))?;
    let end = |key: &str| match str_param(p, key) {
        None => Ok(None),
        Some(name) => ENDS
            .iter()
            .find(|end| **end == name)
            .map(|end| Some(end.to_string()))
            .ok_or_else(|| bad(CMD, format!("`{key}` must be one of {}", ENDS.join(", ")))),
    };
    let (start, finish) = (end("start")?, end("end")?);
    let preset = match str_param(p, "preset") {
        None => None,
        Some(name) => Some(of_preset(name).ok_or_else(|| bad(CMD, format!("there is no shape called `{name}`")))?),
    };
    let d = s.doc()?;
    let sheet = d.wb.active_sheet();
    let sh = d.wb.active().ok_or_else(|| bad(CMD, "no such shape"))?;
    let old = sh.shapes.iter().find(|shape| shape.id == id).ok_or_else(|| bad(CMD, "no such shape"))?;
    if matches!(old.kind, ShapeKind::WordArt | ShapeKind::Equation | ShapeKind::Icon | ShapeKind::Ink) {
        return Err(bad(CMD, "this object has no outline to change"));
    }
    if sh.locks_objects() {
        return Err(EngineError::Other(PROTECTED.into()));
    }
    let mut new = old.clone();
    let mut geometry = whole_geometry(old);
    if let Some((kind, made)) = preset {
        if old.kind == ShapeKind::TextBox {
            // What a text box does with its words when it is not told, it goes on doing.
            new.format.align = new.format.align.or(Some(ShapeTextAlign::Left));
            new.format.anchor = new.format.anchor.or(Some(ShapeTextAnchor::Top));
        }
        new.kind = kind;
        let made = made.unwrap_or_else(|| ShapeGeometry { preset: kind.preset().into(), ..ShapeGeometry::default() });
        // A line that becomes another line keeps its ends.
        let line_ends = if preset::is_line_like(&made.preset) { geometry.line_ends.take().or(made.line_ends) } else { None };
        geometry = ShapeGeometry { flip_h: geometry.flip_h, flip_v: geometry.flip_v, line_ends, ..made };
    }
    geometry.flip_h = bool_param(p, "flipH").unwrap_or(geometry.flip_h);
    geometry.flip_v = bool_param(p, "flipV").unwrap_or(geometry.flip_v);
    if start.is_some() || finish.is_some() {
        if geometry.paths.is_empty() && !preset::is_line_like(&geometry.preset) {
            return Err(bad(CMD, "only a line has ends"));
        }
        let (head, tail) = geometry.line_ends.take().unwrap_or_else(|| {
            let (head, tail) = new.kind.line_ends(&geometry.preset);
            (head.to_string(), tail.to_string())
        });
        geometry.line_ends = Some((start.unwrap_or(head), finish.unwrap_or(tail)));
    }
    new.geometry = settled(new.kind, geometry);
    if new == *old {
        return ok();
    }
    edit(s, |cx| {
        let shape = cx.sheet_mut(sheet)?.shapes.iter_mut().find(|shape| shape.id == id).ok_or_else(|| bad(CMD, "no such shape"))?;
        *shape = new;
        Ok(Json::Null)
    })
}

/// The geometry of a shape, said in full.
fn whole_geometry(shape: &Shape) -> ShapeGeometry {
    let mut geometry =
        shape.own_geometry().cloned().unwrap_or_else(|| ShapeGeometry { preset: shape.kind.preset().into(), ..ShapeGeometry::default() });
    if geometry.line_ends.is_none() && geometry.paths.is_empty() && preset::is_line_like(&geometry.preset) {
        let (head, tail) = shape.kind.line_ends(&geometry.preset);
        geometry.line_ends = Some((head.into(), tail.into()));
    }
    geometry
}

#[cfg(test)]
mod tests {
    use gridcraft_model::{Shape, ShapeKind, ShapeTextAlign};
    use serde_json::{Value, json};

    fn session() -> crate::Session {
        let mut s = crate::Session::new();
        s.execute("file.new", json!({})).unwrap();
        s
    }

    fn shape(s: &crate::Session) -> Shape {
        s.active().unwrap().wb.sheets[0].shapes[0].clone()
    }

    #[test]
    fn a_shape_is_made_by_the_name_of_its_preset() {
        let mut s = session();
        s.execute("insert.shape", json!({"preset": "star5", "text": "Top"})).unwrap();
        let star = shape(&s);
        assert_eq!((star.kind, star.geometry.as_ref().map(|g| g.preset.as_str())), (ShapeKind::Rectangle, Some("star5")));
        // Saved and read again, it is a star.
        let bytes = crate::io::save_bytes(&s.active().unwrap().wb, "b.xlsx").unwrap();
        let (wb, warnings) = crate::io::open_bytes("b.xlsx", &bytes).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!((wb.sheets[0].shapes[0].geometry.clone(), wb.sheets[0].shapes[0].text.clone()), (star.geometry, star.text));
        for (preset, kind, kept) in
            [("rect", ShapeKind::Rectangle, false), ("ellipse", ShapeKind::Ellipse, false), ("rightArrow", ShapeKind::Arrow, true)]
        {
            let mut s = session();
            s.execute("insert.shape", json!({"preset": preset})).unwrap();
            assert_eq!((shape(&s).kind, shape(&s).geometry.is_some()), (kind, kept), "{preset}");
        }
        assert!(s.execute("insert.shape", json!({"preset": "no such shape"})).is_err());
    }

    #[test]
    fn a_shape_becomes_another_one_and_is_mirrored() {
        let mut s = session();
        let id = s.execute("insert.textBox", json!({"text": "Words"})).unwrap()["shape"].clone();
        let mut change = |params: Value| {
            let mut params = params;
            params["id"] = id.clone();
            s.execute("shape.change", params).map(|_| shape(&s))
        };
        let round = change(json!({"preset": "ellipse"})).unwrap();
        assert_eq!((round.kind, round.geometry, round.format.align, &*round.text), (ShapeKind::Ellipse, None, Some(ShapeTextAlign::Left), "Words"));
        let star = change(json!({"preset": "star8", "flipV": true})).unwrap().geometry.unwrap();
        assert_eq!((star.preset.as_str(), star.flip_h, star.flip_v), ("star8", false, true));
        let cloud = change(json!({"preset": "cloud"})).unwrap().geometry.unwrap();
        assert!(cloud.flip_v, "it stays mirrored");
        assert!(change(json!({"end": "oval"})).is_err(), "a cloud has no ends");
        assert!(change(json!({"preset": "cloudy"})).is_err());
        assert!(change(json!({"end": "sharp"})).is_err());
        assert_eq!(change(json!({"preset": "rect", "flipV": false})).unwrap().geometry, None);
    }

    /// A text box is a kind, not a preset: changing to one leaves no geometry, and a save keeps the kind.
    #[test]
    fn a_shape_changed_to_a_text_box_is_one_without_a_preset_and_stays_one_through_a_save() {
        let mut s = session();
        let id = s.execute("insert.shape", json!({"kind": "rectangle"})).unwrap()["shape"].clone();
        s.execute("shape.change", json!({"id": id, "preset": "textBox"})).unwrap();
        let changed = shape(&s);
        assert_eq!((changed.kind, changed.geometry.clone()), (ShapeKind::TextBox, None));
        let bytes = crate::io::save_bytes(&s.active().unwrap().wb, "b.xlsx").unwrap();
        let (wb, warnings) = crate::io::open_bytes("b.xlsx", &bytes).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        let back = &wb.sheets[0].shapes[0];
        assert_eq!((back.kind, back.geometry.clone()), (ShapeKind::TextBox, None));
    }

    #[test]
    fn a_line_has_ends_and_keeps_them() {
        let mut s = session();
        let id = s.execute("insert.shape", json!({"kind": "arrow"})).unwrap()["shape"].clone();
        let mut ends = |params: Value| {
            let mut params = params;
            params["id"] = id.clone();
            s.execute("shape.change", params).unwrap();
            shape(&s).geometry.and_then(|g| g.line_ends)
        };
        assert_eq!(ends(json!({"flipV": true})), Some(("none".into(), "triangle".into())));
        assert_eq!(ends(json!({"start": "oval"})), Some(("oval".into(), "triangle".into())));
        assert_eq!(ends(json!({"preset": "curvedConnector3"})), Some(("oval".into(), "triangle".into())));
        assert_eq!(ends(json!({"start": "none", "end": "none"})), Some(("none".into(), "none".into())));
        // Read again as it was left.
        let before = shape(&s);
        let bytes = crate::io::save_bytes(&s.active().unwrap().wb, "b.xlsx").unwrap();
        let again = crate::io::open_bytes("b.xlsx", &bytes).unwrap().0.sheets[0].shapes[0].clone();
        assert_eq!(again.geometry.unwrap().preset, before.geometry.unwrap().preset);
    }
}
