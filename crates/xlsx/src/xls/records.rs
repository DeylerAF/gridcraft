//! The records of an `.xls` that `craft-xls` does not read ([MS-XLS] 2.1.4): the `Workbook` stream walked once more, for the
//! modules beside this one. Nothing here panics on a broken file: a record that ends too soon gives nothing.

use craft_cfb::CompoundFile;
use gridcraft_core::{CellRef, MAX_COLS, MAX_ROWS, RangeRef};

/// The stream is read whole, as `craft-xls` does; a larger one is not read again.
const STREAM_CAP: u64 = 1 << 30;

const BOF: u16 = 0x0809;
const EOF: u16 = 0x000A;
const FILE_PASS: u16 = 0x002F;
/// The settings of a sheet in one of the custom views of its workbook lie between these two.
const VIEW_BEGIN: u16 = 0x01AA;
const VIEW_END: u16 = 0x01AB;

/// The `Workbook` stream of a file, unless it is encrypted: then its records say nothing.
pub(super) fn workbook_stream(bytes: &[u8]) -> Option<Vec<u8>> {
    let stream = CompoundFile::open(bytes).ok()?.read_path_capped("Workbook", STREAM_CAP).ok()?;
    let locked = Records::of(&stream, 0).any(|(ty, _)| ty == FILE_PASS);
    (!locked).then_some(stream)
}

/// The records of one substream, without its `BOF` and `EOF` and without what is nested in it: the charts of a sheet and what
/// its custom views hold.
pub(super) struct Records<'a> {
    stream: &'a [u8],
    pos: usize,
    depth: u32,
    in_view: bool,
}

impl<'a> Records<'a> {
    /// The substream that starts at `offset`; the one at 0 is the workbook's own.
    pub(super) fn of(stream: &'a [u8], offset: usize) -> Records<'a> {
        Records { stream, pos: offset, depth: 0, in_view: false }
    }
}

impl<'a> Iterator for Records<'a> {
    type Item = (u16, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let ty = u16_at(self.stream, self.pos)?;
            let start = self.pos.checked_add(4)?;
            let end = start.checked_add(usize::from(u16_at(self.stream, self.pos.checked_add(2)?)?))?;
            let data = self.stream.get(start..end)?;
            self.pos = end;
            match ty {
                BOF => self.depth += 1,
                EOF if self.depth <= 1 => {
                    self.pos = self.stream.len();
                    return None;
                }
                EOF => self.depth -= 1,
                VIEW_BEGIN | VIEW_END if self.depth == 1 => self.in_view = ty == VIEW_BEGIN,
                _ if self.depth == 1 && !self.in_view => return Some((ty, data)),
                // A substream starts with its `BOF`.
                _ if self.depth == 0 => return None,
                _ => {}
            }
        }
    }
}

fn bytes_at<const N: usize>(d: &[u8], at: usize) -> Option<[u8; N]> {
    d.get(at..at.checked_add(N)?)?.try_into().ok()
}

pub(super) fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    bytes_at(d, at).map(u16::from_le_bytes)
}

pub(super) fn i16_at(d: &[u8], at: usize) -> Option<i16> {
    bytes_at(d, at).map(i16::from_le_bytes)
}

pub(super) fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    bytes_at(d, at).map(u32::from_le_bytes)
}

pub(super) fn i32_at(d: &[u8], at: usize) -> Option<i32> {
    bytes_at(d, at).map(i32::from_le_bytes)
}

/// A number that is one: neither infinite nor "not a number".
pub(super) fn f64_at(d: &[u8], at: usize) -> Option<f64> {
    bytes_at(d, at).map(f64::from_le_bytes).filter(|v| v.is_finite())
}

/// `count` characters after their flags: two bytes each where bit 0 is set, else one.
pub(super) fn characters(count: usize, flags: u8, d: &[u8]) -> Option<String> {
    if flags & 1 == 0 {
        return Some(d.get(..count)?.iter().map(|&b| char::from(b)).collect());
    }
    let units: Vec<u16> = d.get(..count.checked_mul(2)?)?.as_chunks().0.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
    Some(String::from_utf16_lossy(&units))
}

/// An `XLUnicodeString`: a count of two bytes, the flags and the characters.
pub(super) fn long_string(d: &[u8]) -> Option<String> {
    characters(usize::from(u16_at(d, 0)?), *d.get(2)?, d.get(3..)?)
}

/// A `ShortXLUnicodeString`: the same with a count of one byte.
pub(super) fn short_string(d: &[u8]) -> Option<String> {
    characters(usize::from(*d.first()?), *d.get(1)?, d.get(2..)?)
}

/// A cell of the grid. Its row has two bytes in every record; a column past the last one is the last one.
pub(super) fn cell(row: u16, col: u16) -> CellRef {
    CellRef::new(u32::from(row), u32::from(col).min(MAX_COLS - 1))
}

/// The cells of whole rows and columns of a sheet with 65,536 rows and 256 columns are whole rows and columns here too, as
/// Excel makes them when it saves such a file as an `.xlsx`.
pub(super) fn range(rows: (u16, u16), cols: (u16, u16)) -> RangeRef {
    let (first, mut last) = (cell(rows.0, cols.0), cell(rows.1, cols.1));
    if rows == (0, u16::MAX) {
        last.row = MAX_ROWS - 1;
    }
    if cols == (0, 0x00FF) {
        last.col = MAX_COLS - 1;
    }
    RangeRef::new(first, last)
}

/// A `Ref8`: the first and the last row, then the first and the last column.
pub(super) fn ref8(d: &[u8], at: usize) -> Option<RangeRef> {
    Some(range((u16_at(d, at)?, u16_at(d, at + 2)?), (u16_at(d, at + 4)?, u16_at(d, at + 6)?)))
}

/// A `RefU`: the same with columns of one byte.
pub(super) fn ref_u(d: &[u8], at: usize) -> Option<RangeRef> {
    let col = |at: usize| d.get(at).copied().map(u16::from);
    Some(range((u16_at(d, at)?, u16_at(d, at + 2)?), (col(at + 4)?, col(at + 5)?)))
}
