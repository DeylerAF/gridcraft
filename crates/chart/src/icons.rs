//! The icons of the icon sets of conditional formats, drawn with the marks of a chart.

use crate::{Prim, Rgba};
use gridcraft_model::icon_count;

const RED: Rgba = [0xD1, 0x34, 0x38, 255];
const AMBER: Rgba = [0xE8, 0xA4, 0x00, 255];
const GREEN: Rgba = [0x2E, 0x9E, 0x4F, 255];
const PINK: Rgba = [0xF0, 0xA0, 0xA0, 255];
const BLUE: Rgba = [0x3B, 0x73, 0xB9, 255];
const BLACK: Rgba = [0x30, 0x30, 0x30, 255];
const GREY: Rgba = [0x80, 0x80, 0x80, 255];
const PALE: Rgba = [0xD0, 0xD4, 0xD8, 255];
const WHITE: Rgba = [255, 255, 255, 255];

/// The side of the square the icons are drawn in, before it is scaled.
const SIDE: f32 = 16.0;

/// The icon `level` (0 is that of the lowest values) of a set, by the name files give it (`3Arrows`, `5Quarters`), in a
/// square of `side` whose top left corner is at the origin. A set nobody knows has traffic lights.
pub fn render_icon(set: &str, level: usize, side: f32) -> Vec<Prim> {
    if !side.is_finite() || side <= 0.0 {
        return Vec::new();
    }
    let count = icon_count(set);
    let level = level.min(count - 1);
    let name = set.trim_start_matches(|c: char| c.is_ascii_digit());
    // red, amber and green from the lowest to the highest, whatever is in between
    let light = match level {
        0 => RED,
        _ if level + 1 == count => GREEN,
        _ => AMBER,
    };
    let mut marks = match name {
        "Arrows" => vec![arrow(turn(level, count), light)],
        "ArrowsGray" => vec![arrow(turn(level, count), GREY)],
        "Flags" => vec![polygon(&[[4.0, 1.8], [14.0, 5.4], [4.0, 9.0]], light), rect([2.6, 1.0, 1.6, 14.0], 0.6, GREY, None)],
        "TrafficLights2" => vec![rect([0.8, 0.8, 14.4, 14.4], 3.0, BLACK, None), disc(4.8, light)],
        "Signs" => vec![match level {
            0 => polygon(&[[8.0, 1.0], [15.0, 8.0], [8.0, 15.0], [1.0, 8.0]], RED),
            1 => polygon(&[[8.0, 1.6], [15.2, 14.4], [0.8, 14.4]], AMBER),
            _ => disc(6.8, GREEN),
        }],
        "Symbols" => std::iter::once(disc(7.0, light)).chain(sign(level, WHITE, 0.62)).collect(),
        "Symbols2" => sign(level, light, 1.0),
        "RedToBlack" => vec![disc(6.4, [BLACK, GREY, PINK, RED].get(level).copied().unwrap_or(RED))],
        // four bars, of which as many are full as the level says; the set of five begins with none
        "Rating" => bars(if count == 5 { level } else { level + 1 }),
        "Quarters" => quarters(level),
        "Stars" => star(level),
        "Triangles" => vec![match level {
            0 => polygon(&[[1.4, 4.0], [14.6, 4.0], [8.0, 13.6]], RED),
            1 => rect([1.6, 6.4, 12.8, 3.2], 0.0, AMBER, None),
            _ => polygon(&[[1.4, 12.8], [14.6, 12.8], [8.0, 3.2]], GREEN),
        }],
        "Boxes" => boxes(level),
        "TrafficLights" if count == 4 => vec![disc(6.4, [BLACK, RED, AMBER, GREEN].get(level).copied().unwrap_or(GREEN))],
        _ => vec![disc(6.4, light)],
    };
    marks.iter_mut().for_each(|mark| scale(mark, side / SIDE));
    marks
}

/// How far an arrow is turned from the one that points up, clockwise and in degrees: the lowest one points down, the
/// highest one up, and the ones between them lean the way they go.
fn turn(level: usize, count: usize) -> f32 {
    let turns: &[f32] = match count {
        3 => &[180.0, 90.0, 0.0],
        4 => &[180.0, 135.0, 45.0, 0.0],
        _ => &[180.0, 135.0, 90.0, 45.0, 0.0],
    };
    turns.get(level).copied().unwrap_or_default()
}

fn arrow(degrees: f32, color: Rgba) -> Prim {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let up = [[8.0, 1.2], [14.2, 7.6], [10.4, 7.6], [10.4, 14.8], [5.6, 14.8], [5.6, 7.6], [1.8, 7.6]];
    let pts = up.map(|[x, y]: [f32; 2]| {
        let (x, y) = (x - 8.0, y - 8.0);
        [8.0 + x * cos - y * sin, 8.0 + x * sin + y * cos]
    });
    polygon(&pts, color)
}

fn polygon(pts: &[[f32; 2]], fill: Rgba) -> Prim {
    Prim::Polygon { pts: pts.to_vec(), fill, stroke: None }
}

fn rect([x, y, w, h]: [f32; 4], radius: f32, fill: Rgba, stroke: Option<(Rgba, f32)>) -> Prim {
    Prim::Rect { x, y, w, h, fill: Some(fill), stroke, radius }
}

fn disc(r: f32, fill: Rgba) -> Prim {
    Prim::Circle { cx: 8.0, cy: 8.0, r, fill: Some(fill), stroke: None }
}

/// A cross, an exclamation mark or a tick, `size` of the square high.
fn sign(level: usize, color: Rgba, size: f32) -> Vec<Prim> {
    let at = |x: f32, y: f32| [8.0 + (x - 8.0) * size, 8.0 + (y - 8.0) * size];
    let line = |pts: Vec<[f32; 2]>| Prim::Line { pts, color, width: 2.8 * size.max(0.7), dash: false };
    match level {
        0 => vec![line(vec![at(3.0, 3.0), at(13.0, 13.0)]), line(vec![at(13.0, 3.0), at(3.0, 13.0)])],
        1 => {
            let [cx, cy] = at(8.0, 13.2);
            vec![line(vec![at(8.0, 1.8), at(8.0, 9.6)]), Prim::Circle { cx, cy, r: 1.7 * size.max(0.7), fill: Some(color), stroke: None }]
        }
        _ => vec![line(vec![at(2.6, 8.6), at(6.4, 12.6), at(13.4, 3.8)])],
    }
}

fn bars(full: usize) -> Vec<Prim> {
    (0..4_u8)
        .map(|at| {
            let (step, height) = (f32::from(at), 4.4 + 3.2 * f32::from(at));
            rect([0.8 + 3.7 * step, 15.0 - height, 3.0, height], 0.0, if usize::from(at) < full { BLUE } else { PALE }, None)
        })
        .collect()
}

/// A disc of which as many quarters are full as `full` says, clockwise from the top.
fn quarters(full: usize) -> Vec<Prim> {
    let around = |fill: Rgba| Prim::Circle { cx: 8.0, cy: 8.0, r: 6.6, fill: Some(fill), stroke: Some((BLACK, 1.0)) };
    match full {
        0 => vec![around(WHITE)],
        1..=3 => {
            let a1 = std::f32::consts::FRAC_PI_2 * full as f32;
            vec![around(WHITE), Prim::Wedge { cx: 8.0, cy: 8.0, r_outer: 6.6, r_inner: 0.0, a0: 0.0, a1, fill: BLACK, stroke: None }]
        }
        _ => vec![around(BLACK)],
    }
}

/// A star with nothing in it, with its left half full, or full.
fn star(level: usize) -> Vec<Prim> {
    let pts: Vec<[f32; 2]> = (0..10_u8)
        .map(|at| {
            let (sin, cos) = (std::f32::consts::PI / 5.0 * f32::from(at)).sin_cos();
            let r = if at % 2 == 0 { 7.2 } else { 3.0 };
            [8.0 + r * sin, 8.6 - r * cos]
        })
        .collect();
    let around = |fill: Rgba| Prim::Polygon { pts: pts.clone(), fill, stroke: Some((AMBER, 1.0)) };
    match level {
        0 => vec![around(WHITE)],
        // the corners from the lowest one to the highest go up the left side
        1 => vec![around(WHITE), polygon(&[&pts[5..], &pts[..1]].concat(), AMBER)],
        _ => vec![around(AMBER)],
    }
}

fn boxes(full: usize) -> Vec<Prim> {
    [[1.4, 8.6], [8.6, 8.6], [1.4, 1.4], [8.6, 1.4]]
        .iter()
        .enumerate()
        .map(|(at, [x, y])| rect([*x, *y, 6.0, 6.0], 0.0, if at < full { BLUE } else { WHITE }, Some((BLUE, 1.0))))
        .collect()
}

fn scale(mark: &mut Prim, by: f32) {
    let points = |pts: &mut Vec<[f32; 2]>| pts.iter_mut().flatten().for_each(|value| *value *= by);
    let line = |stroke: &mut Option<(Rgba, f32)>| {
        if let Some((_, width)) = stroke {
            *width *= by;
        }
    };
    match mark {
        Prim::Rect { x, y, w, h, stroke, radius, .. } => {
            [x, y, w, h, radius].into_iter().for_each(|value| *value *= by);
            line(stroke);
        }
        Prim::Line { pts, width, .. } => {
            points(pts);
            *width *= by;
        }
        Prim::Polygon { pts, stroke, .. } => {
            points(pts);
            line(stroke);
        }
        Prim::Wedge { cx, cy, r_outer, r_inner, stroke, .. } => {
            [cx, cy, r_outer, r_inner].into_iter().for_each(|value| *value *= by);
            line(stroke);
        }
        Prim::Circle { cx, cy, r, stroke, .. } => {
            [cx, cy, r].into_iter().for_each(|value| *value *= by);
            line(stroke);
        }
        Prim::Text { .. } => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sets of Excel, by the names files have for them.
    const SETS: [&str; 20] = [
        "3Arrows",
        "3ArrowsGray",
        "3Flags",
        "3TrafficLights1",
        "3TrafficLights2",
        "3Signs",
        "3Symbols",
        "3Symbols2",
        "3Stars",
        "3Triangles",
        "4Arrows",
        "4ArrowsGray",
        "4RedToBlack",
        "4Rating",
        "4TrafficLights",
        "5Arrows",
        "5ArrowsGray",
        "5Rating",
        "5Quarters",
        "5Boxes",
    ];

    fn reach(marks: &[Prim]) -> [f32; 4] {
        let mut found = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let mut add = |x: f32, y: f32| found = [found[0].min(x), found[1].min(y), found[2].max(x), found[3].max(y)];
        for mark in marks {
            match mark {
                Prim::Rect { x, y, w, h, .. } => [(*x, *y), (x + w, y + h)].into_iter().for_each(|(x, y)| add(x, y)),
                Prim::Line { pts, .. } | Prim::Polygon { pts, .. } => pts.iter().for_each(|[x, y]| add(*x, *y)),
                Prim::Wedge { cx, cy, r_outer: r, .. } | Prim::Circle { cx, cy, r, .. } => {
                    [(cx - r, cy - r), (cx + r, cy + r)].into_iter().for_each(|(x, y)| add(x, y));
                }
                Prim::Text { .. } => {}
            }
        }
        found
    }

    #[test]
    fn each_icon_of_a_set_is_its_own_and_stays_in_its_square() {
        for set in SETS {
            let icons: Vec<Vec<Prim>> = (0..icon_count(set)).map(|level| render_icon(set, level, 40.0)).collect();
            for (at, icon) in icons.iter().enumerate() {
                let [left, top, right, bottom] = reach(icon);
                assert!(left >= 0.0 && top >= 0.0 && right <= 40.0 && bottom <= 40.0, "{set} {at}: {left} {top} {right} {bottom}");
                assert!(right - left > 20.0 || bottom - top > 20.0, "{set} {at} is too small");
                assert!(!icons[..at].contains(icon), "{set}: {at} looks like one before it");
            }
            assert_eq!(render_icon(set, 99, 40.0), icons[icons.len() - 1], "{set}: past the last one is the last one");
        }
        assert!(render_icon("3Arrows", 0, 0.0).is_empty() && render_icon("3Arrows", 0, f32::NAN).is_empty());
        assert_eq!(render_icon("", 0, 16.0), render_icon("3TrafficLights1", 0, 16.0));
    }
}
