//! The pictures of an `.xls` by their numbers ([MS-ODRAW] 2.2.22), for the shapes in groups: `craft-xls` gives only the pictures that
//! are in none.

use std::cell::OnceCell;
use std::sync::Arc;

use super::drawing::atoms;

const DRAWING_GROUP: u16 = 0x00EB;
const CONTINUE: u16 = 0x003C;

/// The atom that holds all the pictures, and the one that describes each.
const STORE: u16 = 0xF001;
const ENTRY: u16 = 0xF007;
/// The bytes of a description before the name, with the length of that at the 34th.
const ENTRY_HEAD: usize = 36;

pub(super) type Picture = (Arc<Vec<u8>>, &'static str);

/// The records with the pictures: they are read when the first one is asked for.
#[derive(Default)]
pub(super) struct Pictures<'a> {
    parts: Vec<&'a [u8]>,
    open: bool,
    read: OnceCell<Vec<Option<Picture>>>,
}

impl<'a> Pictures<'a> {
    pub(super) fn take(&mut self, ty: u16, d: &'a [u8]) {
        self.open = ty == DRAWING_GROUP || (self.open && ty == CONTINUE);
        if self.open {
            self.parts.push(d);
        }
    }

    /// The picture with this number, which starts at one. Only the kinds that need no work are read: PNG and JPEG.
    pub(super) fn get(&self, number: u32) -> Option<Picture> {
        let pictures = self.read.get_or_init(|| read(&self.parts.concat()));
        pictures.get(usize::try_from(number).ok()?.checked_sub(1)?)?.clone()
    }
}

fn read(d: &[u8]) -> Vec<Option<Picture>> {
    let inside = atoms(d, 0..d.len()).flat_map(|group| atoms(d, group.body));
    let entries = inside.filter(|atom| atom.kind == STORE).flat_map(|store| atoms(d, store.body)).filter(|atom| atom.kind == ENTRY);
    entries.map(|entry| picture(d.get(entry.body)?)).collect()
}

/// The picture after its description and its name.
fn picture(entry: &[u8]) -> Option<Picture> {
    let start = ENTRY_HEAD + usize::from(*entry.get(33)?);
    let atom = atoms(entry, start..entry.len()).next()?;
    // Before the bytes there are one or two sums of them and a mark.
    let (sums, kind) = match (atom.kind, atom.instance) {
        (0xF01E, 0x6E0) => (1, "image/png"),
        (0xF01E, 0x6E1) => (2, "image/png"),
        (0xF01D | 0xF02A, 0x46A | 0x6E2) => (1, "image/jpeg"),
        (0xF01D | 0xF02A, 0x46B | 0x6E3) => (2, "image/jpeg"),
        _ => return None,
    };
    let bytes = entry.get(atom.body)?.get(16 * sums + 1..)?;
    Some((Arc::new(bytes.to_vec()), kind))
}
