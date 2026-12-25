//! What an `.xls` says of itself as a document, such as its title and who wrote it: two streams beside the one of the workbook
//! ([MS-OLEPS] 2.21 and [MS-OSHARED] 2.3.3).

use craft_cfb::CompoundFile;
use encoding_rs::{Encoding, WINDOWS_1252};
use gridcraft_model::DocProps;

use super::records::{u16_at, u32_at};

const SUMMARY: &str = "\u{5}SummaryInformation";
const MORE: &str = "\u{5}DocumentSummaryInformation";
/// The largest stream that is read, the properties of it that are looked at, and the characters of each text that are kept.
const MAX_STREAM: u64 = 16 << 20;
const MAX_PROPERTIES: u32 = 4096;
const MAX_TEXT: usize = 32_767;

/// The numbers of the properties.
const CODE_PAGE: u32 = 1;
const TITLE: u32 = 2;
const SUBJECT: u32 = 3;
const AUTHOR: u32 = 4;
const KEYWORDS: u32 = 5;
const COMMENTS: u32 = 6;
const LAST_SAVED_BY: u32 = 8;
const REVISION: u32 = 9;
const PRINTED: u32 = 11;
const CREATED: u32 = 12;
const SAVED: u32 = 13;
const CATEGORY: u32 = 2;
const MANAGER: u32 = 14;
const COMPANY: u32 = 15;

/// The kinds of values that are read: a moment, a small number, and texts of one and of two bytes a character.
const MOMENT: u32 = 0x40;
const NUMBER: u32 = 0x02;
const TEXT: u32 = 0x1E;
const WIDE_TEXT: u32 = 0x1F;

/// The properties of the workbook in `bytes`. The program that made it is no part of them: a save writes a file of another
/// kind, which that program did not make.
pub(super) fn read(bytes: &[u8]) -> DocProps {
    let mut props = DocProps::default();
    let Ok(file) = CompoundFile::open(bytes) else { return props };
    let stream = |name: &str| file.read_path_capped(name, MAX_STREAM).unwrap_or_default();
    let (summary, more) = (stream(SUMMARY), stream(MORE));
    let (summary, more) = (Set::of(&summary), Set::of(&more));
    for (slot, set, number) in [
        (&mut props.title, &summary, TITLE),
        (&mut props.subject, &summary, SUBJECT),
        (&mut props.author, &summary, AUTHOR),
        (&mut props.keywords, &summary, KEYWORDS),
        (&mut props.description, &summary, COMMENTS),
        (&mut props.last_saved_by, &summary, LAST_SAVED_BY),
        (&mut props.company, &more, COMPANY),
    ] {
        *slot = set.as_ref().and_then(|set| set.text(number)).unwrap_or_default();
    }
    let moment = |number| summary.as_ref().and_then(|set| set.moment(number)).unwrap_or_default();
    (props.created, props.modified) = (moment(CREATED), moment(SAVED));
    let kept = |set: &Option<Set<'_>>, number| set.as_ref().and_then(|set| set.text(number)).unwrap_or_default();
    for (name, value) in [
        ("category", kept(&more, CATEGORY)),
        ("Manager", kept(&more, MANAGER)),
        ("revision", kept(&summary, REVISION)),
        ("lastPrinted", moment(PRINTED)),
    ] {
        if !value.is_empty() {
            props.others.insert(name.to_string(), value);
        }
    }
    props
}

/// The first set of properties of a stream.
struct Set<'a> {
    d: &'a [u8],
    encoding: &'static Encoding,
}

impl<'a> Set<'a> {
    fn of(stream: &'a [u8]) -> Option<Set<'a>> {
        // After the mark, the version, the system and a class come the number of sets, and the kind and the place of each.
        let start = if u16_at(stream, 0)? == 0xFFFE && u32_at(stream, 24)? > 0 { usize::try_from(u32_at(stream, 44)?).ok()? } else { return None };
        let mut set = Set { d: stream.get(start..)?, encoding: WINDOWS_1252 };
        if let Some((NUMBER, value)) = set.value(CODE_PAGE) {
            set.encoding = encoding(u16_at(value, 0)?);
        }
        Some(set)
    }

    /// The kind of a value and what follows it.
    fn value(&self, number: u32) -> Option<(u32, &'a [u8])> {
        let count = u32_at(self.d, 4)?.min(MAX_PROPERTIES);
        let entry = (0..count).map(|i| 8 + 8 * i as usize).find(|&at| u32_at(self.d, at) == Some(number))?;
        let value = self.d.get(usize::try_from(u32_at(self.d, entry + 4)?).ok()?..)?;
        Some((u32_at(value, 0)?, value.get(4..)?))
    }

    /// A moment, which is counted in tenths of a microsecond from 1601; none is written as 0.
    fn moment(&self, number: u32) -> Option<String> {
        let (MOMENT, value) = self.value(number)? else { return None };
        let count = u64::from(u32_at(value, 0)?) | u64::from(u32_at(value, 4)?) << 32;
        let ms = (count / 10_000) as f64 - 11_644_473_600_000.0;
        // The years a file can say: from 1601 to 9999.
        (count > 0 && ms < 253_402_300_800_000.0).then(|| gridcraft_core::date::utc_text(ms))
    }

    fn text(&self, number: u32) -> Option<String> {
        let (kind, value) = self.value(number)?;
        let (count, value) = (usize::try_from(u32_at(value, 0)?).ok()?, value.get(4..)?);
        let text = match kind {
            // Two bytes a character also where the code page is the one of those.
            WIDE_TEXT => wide(value.get(..count.checked_mul(2)?)?),
            TEXT if self.encoding == encoding_rs::UTF_16LE => wide(value.get(..count)?),
            TEXT => self.encoding.decode_without_bom_handling(value.get(..count)?).0.into_owned(),
            _ => return None,
        };
        Some(text.split('\0').next()?.chars().take(MAX_TEXT).collect())
    }
}

fn wide(d: &[u8]) -> String {
    String::from_utf16_lossy(&d.as_chunks().0.iter().map(|unit| u16::from_le_bytes(*unit)).collect::<Vec<_>>())
}

/// The encoding of a code page of Windows.
fn encoding(page: u16) -> &'static Encoding {
    let label = match page {
        932 => "shift_jis".to_string(),
        936 => "gbk".to_string(),
        949 => "euc-kr".to_string(),
        950 => "big5".to_string(),
        1200 => "utf-16le".to_string(),
        10_000 => "macintosh".to_string(),
        65_001 => "utf-8".to_string(),
        page => format!("windows-{page}"),
    };
    Encoding::for_label(label.as_bytes()).unwrap_or(WINDOWS_1252)
}
