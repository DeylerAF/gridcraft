//! The texts of an `.xls` whose parts have fonts of their own: the shared strings ([MS-XLS] 2.4.265) once more, for their runs.
//! `craft-xls` gives the text of a cell alone.

use std::collections::HashMap;
use std::sync::Arc;

use gridcraft_core::{CellRef, Value};
use gridcraft_model::{RichRun, RichText, Sheet};

use super::fonts::Fonts;
use super::records::{cell, u16_at, u32_at};

const SST: u16 = 0x00FC;
const CONTINUE: u16 = 0x003C;
const LABEL_SST: u16 = 0x00FD;

/// The shared strings as the file has them: one record, which goes on in the ones after it.
#[derive(Default)]
pub(super) struct Strings<'a> {
    parts: Vec<&'a [u8]>,
    open: bool,
}

impl<'a> Strings<'a> {
    pub(super) fn take(&mut self, ty: u16, d: &'a [u8]) {
        match ty {
            SST if self.parts.is_empty() => {
                self.parts.push(d);
                self.open = true;
            }
            CONTINUE if self.open => self.parts.push(d),
            _ => self.open = false,
        }
    }

    /// The strings with fonts of their own, by their place in the list.
    pub(super) fn rich(&self, fonts: &Fonts) -> HashMap<u32, Arc<RichText>> {
        let mut found = HashMap::new();
        let mut reader = Reader { parts: &self.parts, at: 0 };
        // The numbers of cells and of strings.
        if reader.skip(8).is_none() {
            return found;
        }
        let mut units = Vec::new();
        for place in 0.. {
            let Some(runs) = reader.string(&mut units) else { break };
            if let Some(rich) = rich(&units, &runs, fonts) {
                found.insert(place, rich);
            }
        }
        found
    }
}

/// The parts of a text: each run gives the character it starts at and the number of its font. What is before the first one has
/// the font of the cell.
fn rich(units: &[u16], runs: &[(u16, u16)], fonts: &Fonts) -> Option<Arc<RichText>> {
    let start = |run: usize| runs.get(run).map_or(units.len(), |(at, _)| usize::from(*at).min(units.len()));
    let part = |from: usize, to: usize| units.get(from..to).map(String::from_utf16_lossy);
    let mut parts = vec![RichRun { text: part(0, start(0))?, font: None }];
    for (run, (_, font)) in runs.iter().enumerate() {
        parts.push(RichRun { text: part(start(run), start(run + 1))?, font: fonts.get(*font).cloned() });
    }
    RichText::from_runs(parts)
}

/// Reads on from one record to the next.
struct Reader<'a> {
    parts: &'a [&'a [u8]],
    at: usize,
}

impl Reader<'_> {
    fn next_part(&mut self) -> Option<()> {
        self.parts = self.parts.get(1..)?;
        self.at = 0;
        Some(())
    }

    fn byte(&mut self) -> Option<u8> {
        loop {
            if let Some(&byte) = self.parts.first()?.get(self.at) {
                self.at += 1;
                return Some(byte);
            }
            self.next_part()?;
        }
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes([self.byte()?, self.byte()?]))
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes([self.byte()?, self.byte()?, self.byte()?, self.byte()?]))
    }

    fn skip(&mut self, count: usize) -> Option<()> {
        let mut left = count;
        loop {
            let here = self.parts.first()?.len().saturating_sub(self.at);
            if left <= here {
                self.at += left;
                return Some(());
            }
            left -= here;
            self.next_part()?;
        }
    }

    /// One string of the list: its characters go to `units`, its runs are returned.
    fn string(&mut self, units: &mut Vec<u16>) -> Option<Vec<(u16, u16)>> {
        units.clear();
        let count = self.u16()?;
        let flags = self.byte()?;
        let runs = if flags & 0x08 != 0 { self.u16()? } else { 0 };
        let phonetic = if flags & 0x04 != 0 { self.u32()? } else { 0 };
        self.characters(usize::from(count), flags & 1 != 0, units)?;
        let runs = (0..runs).map(|_| Some((self.u16()?, self.u16()?))).collect::<Option<Vec<_>>>()?;
        self.skip(usize::try_from(phonetic).ok()?)?;
        Some(runs)
    }

    /// `count` characters of one or of two bytes. Where a record ends among them, the next one starts by saying which.
    fn characters(&mut self, count: usize, mut wide: bool, units: &mut Vec<u16>) -> Option<()> {
        let mut left = count;
        while left > 0 {
            let here = self.parts.first()?.get(self.at..)?;
            if here.is_empty() {
                self.next_part()?;
                wide = self.byte()? & 1 != 0;
                continue;
            }
            let before = units.len();
            if wide {
                units.extend(here.as_chunks().0.iter().take(left).map(|unit| u16::from_le_bytes(*unit)));
            } else {
                units.extend(here.iter().take(left).map(|&unit| u16::from(unit)));
            }
            let read = units.len() - before;
            // Half a character.
            if read == 0 {
                return None;
            }
            left -= read;
            self.at += if wide { 2 * read } else { read };
        }
        Some(())
    }
}

/// The cells of a sheet that show a shared string.
#[derive(Default)]
pub(super) struct SharedCells(Vec<(CellRef, u32)>);

impl SharedCells {
    pub(super) fn take(&mut self, ty: u16, d: &[u8], rich: &HashMap<u32, Arc<RichText>>) {
        if ty == LABEL_SST
            && let (Some(row), Some(col), Some(string)) = (u16_at(d, 0), u16_at(d, 2), u32_at(d, 6))
            && rich.contains_key(&string)
        {
            self.0.push((cell(row, col), string));
        }
    }

    /// Gives the cells the fonts of their texts.
    pub(super) fn apply(&self, sheet: &mut Sheet, rich: &HashMap<u32, Arc<RichText>>) {
        for (at, string) in &self.0 {
            let Some(cell) = sheet.cells.get_mut(*at) else { continue };
            if let (Value::Text(text), Some(rich)) = (&cell.value, rich.get(string))
                && crate::rich_runs::join_to(&rich.runs, text)
            {
                cell.rich = Some(rich.clone());
            }
        }
    }
}
