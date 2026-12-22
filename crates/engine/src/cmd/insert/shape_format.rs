//! `shape.format`: the text, the fill, the outline and the text look of a shape already on the sheet.

use gridcraft_model::{ShapeTextAlign, ShapeTextAnchor};

use super::{Color, EngineError, Json, PROTECTED, Result, Session, ShapeKind, bad, bool_param, edit, f64_param, ok, str_param, u32_param};
use crate::cmd::format::color_param;

const CMD: &str = "shape.format";
/// The most characters a shape's text has, as a cell.
const MAX_CHARS: usize = 32_767;

/// A colour, "none", or absent.
enum Paint {
    Keep,
    None,
    Color(Color),
}

fn paint(p: &Json, key: &str) -> Result<Paint> {
    match p.get(key) {
        None | Some(Json::Null) => Ok(Paint::Keep),
        Some(Json::String(s)) if s.eq_ignore_ascii_case("none") => Ok(Paint::None),
        value => color_param(value).map(Paint::Color).ok_or_else(|| bad(CMD, format!("`{key}` must be a hex colour or \"none\""))),
    }
}

/// Whether a shape of this kind holds text of its own (an icon's text is its name, ink's its points).
fn holds_text(kind: ShapeKind) -> bool {
    matches!(
        kind,
        ShapeKind::Rectangle | ShapeKind::RoundedRectangle | ShapeKind::Ellipse | ShapeKind::Triangle | ShapeKind::TextBox | ShapeKind::WordArt
    )
}

pub(super) fn shape_format(s: &mut Session, p: &Json) -> Result<Json> {
    let id = u32_param(p, "id").ok_or_else(|| bad(CMD, "`id` must be a shape id"))?;
    let (fill, line, color) = (paint(p, "fill")?, paint(p, "line")?, paint(p, "color")?);
    let text = str_param(p, "text");
    if text.is_some_and(|t| t.chars().nth(MAX_CHARS).is_some()) {
        return Err(bad(CMD, "`text` is longer than 32,767 characters"));
    }
    let align = match str_param(p, "align") {
        None => None,
        Some("left") => Some(ShapeTextAlign::Left),
        Some("center") => Some(ShapeTextAlign::Center),
        Some("right") => Some(ShapeTextAlign::Right),
        Some(_) => return Err(bad(CMD, "`align` must be left, center or right")),
    };
    let anchor = match str_param(p, "anchor") {
        None => None,
        Some("top") => Some(ShapeTextAnchor::Top),
        Some("middle") => Some(ShapeTextAnchor::Middle),
        Some("bottom") => Some(ShapeTextAnchor::Bottom),
        Some(_) => return Err(bad(CMD, "`anchor` must be top, middle or bottom")),
    };
    let d = s.doc()?;
    let sheet = d.wb.active_sheet();
    let sh = d.wb.active().ok_or_else(|| bad(CMD, "no such shape"))?;
    let old = sh.shapes.iter().find(|shape| shape.id == id).ok_or_else(|| bad(CMD, "no such shape"))?;
    if text.is_some() && !holds_text(old.kind) {
        return Err(bad(CMD, "this shape holds no text"));
    }
    if text == Some("") && old.kind == ShapeKind::WordArt {
        return Err(bad(CMD, "WordArt text must not be empty"));
    }
    if sh.is_protected() {
        return Err(EngineError::Other(PROTECTED.into()));
    }
    let mut new = old.clone();
    if let Some(text) = text {
        new.text = text.into();
    }
    match fill {
        Paint::Keep => {}
        Paint::None => (new.fill, new.format.no_fill) = (Color::Auto, true),
        Paint::Color(c) => (new.fill, new.format.no_fill) = (c, false),
    }
    match line {
        Paint::Keep => {}
        Paint::None => new.format.no_line = true,
        Paint::Color(c) => (new.line, new.format.no_line) = (c, false),
    }
    match color {
        Paint::Keep => {}
        Paint::None | Paint::Color(Color::Auto) => new.format.text_color = None,
        Paint::Color(c) => new.format.text_color = Some(c),
    }
    if let Some(width) = f64_param(p, "lineWidth") {
        new.format.line_width_pt = Some(width.clamp(0.0, 1584.0));
    }
    if let Some(size) = f64_param(p, "fontSize") {
        new.format.font_size = Some(size.clamp(1.0, 400.0) as f32);
    }
    new.format.bold = bool_param(p, "bold").unwrap_or(new.format.bold);
    new.format.italic = bool_param(p, "italic").unwrap_or(new.format.italic);
    new.format.align = align.or(new.format.align);
    new.format.anchor = anchor.or(new.format.anchor);
    if new == *old {
        return ok();
    }
    edit(s, |cx| {
        let shape = cx.sheet_mut(sheet)?.shapes.iter_mut().find(|shape| shape.id == id).ok_or_else(|| bad(CMD, "no such shape"))?;
        *shape = new;
        Ok(Json::Null)
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn a_shape_takes_text_colours_and_undo() {
        let mut s = crate::Session::new();
        s.execute("file.new", json!({})).unwrap();
        let id = s.execute("insert.shape", json!({"kind": "rectangle", "at": "B2"})).unwrap()["shape"].clone();
        let look = json!({"id": id, "text": "Hi", "fill": "none", "line": "#FF0000", "lineWidth": 3, "fontSize": 20, "bold": true, "color": "#00FF00", "align": "right", "anchor": "bottom"});
        s.execute("shape.format", look).unwrap();
        let read = |s: &crate::Session| s.active().unwrap().wb.sheets[0].shapes[0].clone();
        let shape = read(&s);
        assert_eq!(
            (shape.text.to_string().as_str(), shape.format.no_fill, shape.format.line_width_pt, shape.format.font_size, shape.format.bold),
            ("Hi", true, Some(3.0), Some(20.0), true)
        );
        assert_eq!((shape.line, shape.format.text_color), (gridcraft_model::Color::rgb(255, 0, 0), Some(gridcraft_model::Color::rgb(0, 255, 0))));
        s.execute("edit.undo", json!({})).unwrap();
        assert_eq!(read(&s).text.to_string(), "");
        let line = s.execute("insert.shape", json!({"kind": "line"})).unwrap()["shape"].clone();
        assert!(s.execute("shape.format", json!({"id": line, "text": "no"})).is_err());
        assert!(s.execute("shape.format", json!({"id": 9999, "bold": true})).is_err());
        assert!(s.execute("shape.format", json!({"id": id, "fill": "greenish"})).is_err());
    }
}
