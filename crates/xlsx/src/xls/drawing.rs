//! What is drawn over the cells of an `.xls` ([MS-ODRAW] 2.2, and the records of [MS-XLS] that go with it): the shapes and the
//! pictures, alone or in groups, and the boxes of the notes. This is where each of them is; `shapes.rs` tells what it looks like.
//! `craft-xls` gives the pictures that are in no group, and the texts of the notes.

use std::collections::HashMap;
use std::ops::Range;

use craft_xls as x;
use gridcraft_core::{CellRef, MAX_COLS, MAX_ROWS};
use gridcraft_model::{Anchor, AnchorMode, Image, Sheet};

use super::fonts::Fonts;
use super::pictures::{Picture, Pictures};
use super::records::{cell, i32_at, u16_at, u32_at};
use super::shapes::{Look, Text};
use crate::drawing::lies_on_its_side;
use crate::sheet_read::place_note;

const NOTE: u16 = 0x001C;
const CONTINUE: u16 = 0x003C;
const OBJECT: u16 = 0x005D;
const DRAWING: u16 = 0x00EC;
const TEXT: u16 = 0x01B6;

/// The atoms of a drawing.
const GROUP: u16 = 0xF003;
const SHAPE: u16 = 0xF004;
const GROUP_BOX: u16 = 0xF009;
const HEAD: u16 = 0xF00A;
const TEXT_PLACE: u16 = 0xF00D;
const BOX_IN_GROUP: u16 = 0xF00F;
const BOX_ON_SHEET: u16 = 0xF010;
const OBJECT_PLACE: u16 = 0xF011;

/// The kinds of objects that are no shapes: a chart, the box of a note, and what forms are made of.
const CHART: u16 = 0x05;
const NOTE_BOX: u16 = 0x19;
const BUTTON: u16 = 0x07;
const CHECK_BOX: u16 = 0x0B;
const DROP_DOWN: u16 = 0x14;
/// The object is an arrow Excel itself shows, beside a filter or a list.
const OF_EXCEL: u16 = 0x0100;

/// Groups inside groups that are followed, and shapes that are read of one sheet, at most.
const MAX_DEPTH: usize = 16;
const MAX_SHAPES: usize = 10_000;

/// One piece of a drawing. A container holds others.
pub(super) struct Atom {
    pub(super) kind: u16,
    pub(super) instance: u16,
    container: bool,
    pub(super) body: Range<usize>,
}

/// The atoms in one part of a drawing, without what is in them. One that is longer than what is there ends where that does.
pub(super) fn atoms(d: &[u8], within: Range<usize>) -> impl Iterator<Item = Atom> {
    let mut at = within.start;
    std::iter::from_fn(move || {
        let head = d.get(at..within.end)?;
        let (word, kind, size) = (u16_at(head, 0)?, u16_at(head, 2)?, usize::try_from(u32_at(head, 4)?).ok()?);
        let start = at + 8;
        at = start.saturating_add(size).min(within.end);
        Some(Atom { kind, instance: word >> 4, container: word & 0x0F == 0x0F, body: start..at })
    })
}

/// What a record says of the object of a shape.
#[derive(Clone, Copy)]
struct Object {
    kind: u16,
    number: u16,
    flags: u16,
}

/// What the next `CONTINUE` goes on with.
#[derive(Clone, Copy, Default)]
enum Open {
    #[default]
    Nothing,
    Atoms,
    Text(usize),
}

/// The drawing of one sheet. Its atoms come in pieces: between them, where the place of the object or of the text of a shape
/// ends, is the record with it.
#[derive(Default)]
pub(super) struct Drawing {
    atoms: Vec<u8>,
    objects: HashMap<usize, Object>,
    texts: HashMap<usize, Text>,
    /// The cells of the notes, by the numbers of their objects.
    notes: HashMap<u16, CellRef>,
    open: Open,
}

/// What the sheets of a workbook share.
pub(super) struct Common<'a> {
    pub(super) fonts: &'a Fonts,
    pub(super) pictures: &'a Pictures<'a>,
    pub(super) next_id: u32,
    /// Something drawn was left out, a picture, and something of a form.
    pub(super) shapes_left: bool,
    pub(super) pictures_left: bool,
    pub(super) forms_left: bool,
}

/// One shape with what the drawing says of it.
#[derive(Default)]
struct Found<'a> {
    look: Look<'a>,
    /// Flags, then the column and the part of it, the row and the part of it, of the first corner and of the last one.
    on_sheet: Option<[u16; 9]>,
    /// Left, top, right and bottom.
    in_group: Option<[i32; 4]>,
    /// It stands for a group: the box its shapes are placed in.
    group: Option<[i32; 4]>,
    object: Option<Object>,
    text: Option<&'a Text>,
}

/// Where something is, in the pixels of the sheet.
#[derive(Clone, Copy)]
struct Place {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    mode: AnchorMode,
    /// The cell of its first corner and how far into it that is, when the file says so.
    first: Option<(CellRef, f64, f64)>,
}

/// A group: the box its shapes are placed in, and where that is on the sheet.
struct Group {
    own: [i32; 4],
    place: Place,
}

impl Drawing {
    pub(super) fn take(&mut self, ty: u16, d: &[u8]) {
        let here = self.atoms.len();
        self.open = match (ty, self.open) {
            (DRAWING, _) | (CONTINUE, Open::Atoms) => {
                self.atoms.extend_from_slice(d);
                Open::Atoms
            }
            (TEXT, _) => {
                self.texts.insert(here, Text::new(d));
                Open::Text(here)
            }
            (CONTINUE, Open::Text(at)) => {
                if let Some(text) = self.texts.get_mut(&at) {
                    text.go_on(d);
                }
                Open::Text(at)
            }
            (OBJECT, _) => {
                if let (Some(kind), Some(number), Some(flags)) = (u16_at(d, 4), u16_at(d, 6), u16_at(d, 8)) {
                    self.objects.insert(here, Object { kind, number, flags });
                }
                Open::Nothing
            }
            (NOTE, _) => {
                if let (Some(row), Some(col), Some(number)) = (u16_at(d, 0), u16_at(d, 2), u16_at(d, 6)) {
                    self.notes.insert(number, cell(row, col));
                }
                Open::Nothing
            }
            _ => Open::Nothing,
        };
    }

    /// Draws all of it on the sheet, whose rows and columns have their sizes and whose notes are there.
    pub(super) fn apply(&self, pictures: &[x::Picture], common: &mut Common<'_>, sheet: &mut Sheet) {
        let mut found = Vec::new();
        self.find(0..self.atoms.len(), 0, None, sheet, &mut found);
        common.shapes_left |= found.len() >= MAX_SHAPES;
        let mut pictures: Vec<&x::Picture> = pictures.iter().collect();
        for (shape, place) in found {
            let object = shape.object.unwrap_or(Object { kind: 0, number: 0, flags: 0 });
            match object.kind {
                // The library says that there are charts.
                CHART => continue,
                NOTE_BOX => {
                    self.place_note(object.number, &shape, place, sheet);
                    continue;
                }
                BUTTON | CHECK_BOX..=DROP_DOWN => {
                    common.forms_left |= object.flags & OF_EXCEL == 0;
                    continue;
                }
                _ if !shape.look.is_shown() => {
                    common.shapes_left = true;
                    continue;
                }
                _ => {}
            }
            let id = common.next_id;
            let anchor = place.anchor(sheet);
            if let Some(number) = shape.look.picture() {
                let picture = shape.on_sheet.and_then(|at| same_place(&mut pictures, at)).or_else(|| common.pictures.get(number));
                match picture {
                    Some((data, mime)) => {
                        sheet.images.push(Image { id, anchor, data, mime: mime.into(), alt: shape.look.description() });
                    }
                    None => common.pictures_left = true,
                }
            } else if let Some(shape) = shape.look.shape(id, anchor, shape.text, common.fonts) {
                sheet.shapes.push(shape);
            } else {
                common.shapes_left = true;
            }
            common.next_id = id.saturating_add(1);
        }
    }

    /// The shapes in one part of the drawing, with their places, also the ones in its groups.
    fn find<'a>(&'a self, within: Range<usize>, depth: usize, group: Option<&Group>, sheet: &Sheet, found: &mut Vec<(Found<'a>, Place)>) {
        if depth > MAX_DEPTH {
            return;
        }
        for atom in atoms(&self.atoms, within) {
            if found.len() >= MAX_SHAPES {
                return;
            }
            match atom.kind {
                SHAPE => {
                    let shape = self.shape(atom.body);
                    if shape.group.is_none()
                        && let Some(place) = shape.place(group, sheet)
                    {
                        found.push((shape, place));
                    }
                }
                GROUP => {
                    let inner = self.group(atom.body.clone(), group, sheet);
                    self.find(atom.body, depth + 1, inner.as_ref(), sheet, found);
                }
                _ if atom.container => self.find(atom.body, depth + 1, group, sheet, found),
                _ => {}
            }
        }
    }

    fn shape(&self, body: Range<usize>) -> Found<'_> {
        let mut shape = Found::default();
        for atom in atoms(&self.atoms, body) {
            let end = atom.body.end;
            let d = self.atoms.get(atom.body).unwrap_or_default();
            match atom.kind {
                HEAD => shape.look.head(atom.instance, d),
                0xF00B | 0xF121 | 0xF122 => shape.look.table(atom.instance, d),
                GROUP_BOX => shape.group = corners(d),
                BOX_IN_GROUP => shape.in_group = corners(d),
                BOX_ON_SHEET => {
                    let words = [0, 2, 4, 6, 8, 10, 12, 14, 16].map(|at| u16_at(d, at));
                    shape.on_sheet = words.iter().all(Option::is_some).then(|| words.map(Option::unwrap_or_default));
                }
                OBJECT_PLACE => shape.object = self.objects.get(&end).copied(),
                TEXT_PLACE => shape.text = self.texts.get(&end),
                _ => {}
            }
        }
        shape
    }

    /// The group in one part of the drawing. The outermost one holds the whole sheet and has no place.
    fn group(&self, body: Range<usize>, outer: Option<&Group>, sheet: &Sheet) -> Option<Group> {
        let mut boxes = atoms(&self.atoms, body).filter_map(|atom| match atom.kind {
            SHAPE => Some(self.shape(atom.body)),
            // The first shape of a group stands for it.
            GROUP => atoms(&self.atoms, atom.body).find(|atom| atom.kind == SHAPE).map(|head| self.shape(head.body)),
            _ => None,
        });
        let head = boxes.next()?;
        let place = head.place(outer, sheet)?;
        let own = head.group?;
        let around = |[l1, t1, r1, b1]: [i32; 4], [l2, t2, r2, b2]: [i32; 4]| [l1.min(l2), t1.min(t2), r1.max(r2), b1.max(b2)];
        let shapes = boxes.filter_map(|shape| shape.in_group).reduce(around);
        // Newer versions of Excel write the box of a group in other units than its shapes: those fill it then.
        let own = shapes.filter(|shapes| around(own, *shapes) != own).unwrap_or(own);
        Some(Group { own, place })
    }

    fn place_note(&self, number: u16, shape: &Found<'_>, place: Place, sheet: &mut Sheet) {
        let (Some(&at), Some(corners)) = (self.notes.get(&number), shape.on_sheet) else { return };
        let [_, col1, dx1, row1, dy1, col2, dx2, row2, dy2] = corners;
        let (first, last) = (corner(sheet, [col1, dx1, row1, dy1]), corner(sheet, [col2, dx2, row2, dy2]));
        let [from, to] = [first, last].map(|(cell, dx, dy)| [cell.col, dx.round() as u32, cell.row, dy.round() as u32]);
        let ([c1, dx1, r1, dy1], [c2, dx2, r2, dy2]) = (from, to);
        if let Some(note) = sheet.comments.get_mut(&at) {
            place_note(note, at, [c1, dx1, r1, dy1, c2, dx2, r2, dy2], Some((place.width * 0.75, place.height * 0.75)));
        }
    }
}

/// Four numbers: left, top, right and bottom.
fn corners(d: &[u8]) -> Option<[i32; 4]> {
    Some([i32_at(d, 0)?, i32_at(d, 4)?, i32_at(d, 8)?, i32_at(d, 12)?])
}

/// The picture of `craft-xls` with this place, which no other shape gets.
fn same_place(pictures: &mut Vec<&x::Picture>, at: [u16; 9]) -> Option<Picture> {
    let [_, col1, dx1, row1, dy1, col2, dx2, row2, dy2] = at;
    let anchor = x::ClientAnchor { col1, dx1, row1, dy1, col2, dx2, row2, dy2 };
    let at = pictures.iter().position(|picture| picture.anchor == anchor)?;
    let picture = pictures.remove(at);
    Some((picture.data.clone(), picture.mime))
}

/// The cell of a corner and the pixels into it: parts of 1,024 of the column and of 256 of the row.
fn corner(sheet: &Sheet, [col, dx, row, dy]: [u16; 4]) -> (CellRef, f64, f64) {
    let at = cell(row, col);
    let within = |part: u16, of: f64, size: f32| (f64::from(part) / of).min(1.0) * f64::from(size);
    (at, within(dx, 1024.0, sheet.col_width(at.col)), within(dy, 256.0, sheet.row_height(at.row)))
}

impl Found<'_> {
    fn place(&self, group: Option<&Group>, sheet: &Sheet) -> Option<Place> {
        let place = match (self.on_sheet, self.in_group, group) {
            (Some(at), ..) => Place::on_sheet(at, sheet),
            (None, Some(at), Some(group)) => group.place(at),
            _ => return None,
        };
        Some(if lies_on_its_side(self.look.rotation()) { place.turned() } else { place })
    }
}

impl Group {
    /// The place of a shape of the group.
    fn place(&self, [left, top, right, bottom]: [i32; 4]) -> Place {
        let ([own_left, own_top, own_right, own_bottom], place) = (self.own, self.place);
        let along = |at: i32, from: i32, to: i32, start: f64, size: f64| {
            let (at, from, to) = (f64::from(at), f64::from(from), f64::from(to));
            if to > from { start + (at - from) / (to - from) * size } else { start }
        };
        let [left, right] = [left, right].map(|at| along(at, own_left, own_right, place.left, place.width));
        let [top, bottom] = [top, bottom].map(|at| along(at, own_top, own_bottom, place.top, place.height));
        Place { left, top, width: (right - left).max(0.0), height: (bottom - top).max(0.0), mode: place.mode, first: None }
    }
}

impl Place {
    fn on_sheet([flags, col1, dx1, row1, dy1, col2, dx2, row2, dy2]: [u16; 9], sheet: &Sheet) -> Place {
        let first = corner(sheet, [col1, dx1, row1, dy1]);
        let [(left, top), (right, bottom)] =
            [first, corner(sheet, [col2, dx2, row2, dy2])].map(|(cell, dx, dy)| (sheet.col_left(cell.col) + dx, sheet.row_top(cell.row) + dy));
        let mode = match flags & 3 {
            0 => AnchorMode::MoveAndSize,
            2 => AnchorMode::MoveOnly,
            _ => AnchorMode::Absolute,
        };
        Place { left, top, width: (right - left).max(0.0), height: (bottom - top).max(0.0), mode, first: Some(first) }
    }

    /// The same place turned a quarter around its middle.
    fn turned(self) -> Place {
        let (width, height) = (self.height, self.width);
        let (left, top) = (self.left + (self.width - width) / 2.0, self.top + (self.height - height) / 2.0);
        Place { left, top, width, height, mode: self.mode, first: None }
    }

    fn anchor(&self, sheet: &Sheet) -> Anchor {
        let (cell, dx, dy) = self.first.unwrap_or_else(|| {
            let at = CellRef::new(sheet.row_at(self.top.max(0.0)).min(MAX_ROWS - 1), sheet.col_at(self.left.max(0.0)).min(MAX_COLS - 1));
            (at, self.left - sheet.col_left(at.col), self.top - sheet.row_top(at.row))
        });
        Anchor { cell, dx: dx as f32, dy: dy as f32, width: self.width as f32, height: self.height as f32, mode: self.mode }
    }
}
