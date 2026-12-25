//! The links of the cells of an `.xls` ([MS-XLS] 2.4.140). Each one is an object that all the programs of Office write
//! ([MS-OSHARED] 2.3.7).

use gridcraft_core::RangeRef;
use gridcraft_model::Sheet;

use super::records::{ref8, u16_at, u32_at};
use crate::ReadReport;
use crate::sheet_read::{CellLink, LinkBudget, push_link};

const LINK: u16 = 0x01B8;
const TOOLTIP: u16 = 0x0800;

/// The parts of a link that are there.
const TARGET: u32 = 0x0001;
const LOCATION: u32 = 0x0008;
const SHOWN_TEXT: u32 = 0x0010;
const FRAME: u32 = 0x0080;
const TARGET_AS_TEXT: u32 = 0x0100;

/// The classes of the two kinds of target: an address, and a file.
const ADDRESS: [u8; 16] = [0xE0, 0xC9, 0xEA, 0x79, 0xF9, 0xBA, 0xCE, 0x11, 0x8C, 0x82, 0x00, 0xAA, 0x00, 0x4B, 0xA9, 0x0B];
const FILE: [u8; 16] = [0x03, 0x03, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];

#[derive(Default)]
pub(super) struct Links {
    links: Vec<Link>,
    unread: bool,
}

struct Link {
    range: RangeRef,
    target: String,
    location: String,
    tooltip: Option<String>,
}

impl Links {
    pub(super) fn take(&mut self, ty: u16, d: &[u8]) {
        match ty {
            LINK => match link(d) {
                Some(link) => self.links.push(link),
                None => self.unread = true,
            },
            // It follows the link it is about.
            TOOLTIP => {
                if let Some(link) = self.links.last_mut()
                    && ref8(d, 2) == Some(link.range)
                {
                    link.tooltip = d.get(10..).map(ended_text).filter(|text| !text.is_empty());
                }
            }
            _ => {}
        }
    }

    pub(super) fn apply(&self, sheet: &mut Sheet, report: &mut ReadReport) {
        if self.unread {
            report.warn("Some hyperlinks in .xls files could not be read and were skipped.");
        }
        let (name, mut budget) = (sheet.name.clone(), LinkBudget::default());
        for Link { range, target, location, tooltip } in &self.links {
            let link = CellLink { range: *range, target, location, tooltip: tooltip.as_deref() };
            if !push_link(report, &name, link, sheet, &mut budget) {
                return;
            }
        }
    }
}

fn link(d: &[u8]) -> Option<Link> {
    let range = ref8(d, 0)?;
    // After the class of the object and its version.
    let flags = u32_at(d, 28)?;
    let has = |part: u32| flags & part != 0;
    let mut rest = d.get(32..)?;
    for part in [SHOWN_TEXT, FRAME] {
        if has(part) {
            counted_text(&mut rest)?;
        }
    }
    let target = match (has(TARGET), has(TARGET_AS_TEXT)) {
        (false, _) => String::new(),
        (true, true) => counted_text(&mut rest)?,
        (true, false) => target(&mut rest)?,
    };
    let location = if has(LOCATION) { counted_text(&mut rest)? } else { String::new() };
    Some(Link { range, target, location, tooltip: None })
}

fn split<'a>(d: &mut &'a [u8], size: usize) -> Option<&'a [u8]> {
    let (part, rest) = d.split_at_checked(size)?;
    *d = rest;
    Some(part)
}

fn count(d: &mut &[u8]) -> Option<usize> {
    usize::try_from(u32_at(split(d, 4)?, 0)?).ok()
}

/// A text of two bytes for each character, as far as the character that ends it.
fn ended_text(d: &[u8]) -> String {
    let units = d.as_chunks().0.iter().map(|unit| u16::from_le_bytes(*unit)).take_while(|&unit| unit != 0);
    String::from_utf16_lossy(&units.collect::<Vec<_>>())
}

/// A text after the number of its characters.
fn counted_text(d: &mut &[u8]) -> Option<String> {
    let size = count(d)?.checked_mul(2)?;
    split(d, size).map(ended_text)
}

fn target(d: &mut &[u8]) -> Option<String> {
    let class = split(d, 16)?;
    if class == ADDRESS {
        let size = count(d)?;
        return split(d, size).map(ended_text);
    }
    if class != FILE {
        return None;
    }
    // A path from the folder of the workbook starts with how many folders it goes up. The short name comes first.
    let up = usize::from(u16_at(split(d, 2)?, 0)?);
    let size = count(d)?;
    let short: String = split(d, size)?.iter().take_while(|&&byte| byte != 0).map(|&byte| char::from(byte)).collect();
    split(d, 24)?;
    let long = match count(d)? {
        0 => None,
        size => {
            let mut long = split(d, size)?;
            let size = count(&mut long)?;
            split(&mut long, 2)?;
            Some(ended_text(split(&mut long, size)?))
        }
    };
    let path = long.filter(|path| !path.is_empty()).unwrap_or(short);
    // As Excel writes both in an `.xlsx`.
    let is_whole = path.starts_with('\\') || path.as_bytes().get(1) == Some(&b':');
    Some(if is_whole { format!("file:///{path}") } else { "../".repeat(up.min(64)) + &path.replace('\\', "/") })
}
