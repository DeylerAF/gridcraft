//! Picture frames: the `draw:image` elements a frame holds, and the bytes they name in the package.
//!
//! A frame may offer one picture in several formats, in order of preference (ODF 1.3 §10.4.2), such as an
//! SVG drawing and a bitmap of it for the programs that do not know the first. The first one that the
//! window draws is the picture, and one before it is its source, which the workbook keeps apart for a
//! save to the same type of file ([`gridcraft_model::Workbook::picture_sources`]).

use std::collections::HashMap;
use std::sync::Arc;

use craft_xml::El;

use super::Body;

/// Most bytes one picture keeps.
const MAX_BYTES: usize = 64 << 20;

/// The picture a `draw:frame` holds, or `None` when it holds no `draw:image` with a reference.
/// The description is the frame's `svg:desc`.
pub(super) fn body(frame: &El) -> Option<Body> {
    let hrefs: Vec<String> = frame.children("draw:image").filter_map(|image| image.attr("xlink:href")).map(str::to_string).collect();
    let alt = frame.child_text("svg:desc").map(|t| t.into_owned()).unwrap_or_default();
    (!hrefs.is_empty()).then_some(Body::Picture { hrefs, alt })
}

/// A picture of the package, as its frame shows it.
pub(super) struct Loaded {
    pub(super) mime: &'static str,
    pub(super) data: Arc<Vec<u8>>,
    /// What it is a bitmap of.
    pub(super) source: Option<Arc<Vec<u8>>>,
}

/// The pictures one read has loaded, by their package path. A picture that several frames show is
/// inflated once, and the frames share its bytes, so a small package cannot make the read hold a copy
/// of a large picture for each frame.
#[derive(Default)]
pub(super) struct Pictures {
    loaded: HashMap<String, Option<Arc<Vec<u8>>>>,
}

impl Pictures {
    /// The picture of a frame whose images name `hrefs`. A picture over the size limit is as one that is
    /// not there, and `None` when the window draws none of them.
    pub(super) fn load(&mut self, package: &mut craft_odf::Package<'_>, hrefs: &[String]) -> Option<Loaded> {
        let mut source = None;
        for path in hrefs.iter().flat_map(|href| package_paths(href)) {
            let read = || package.read(&path).ok().flatten().filter(|data| data.len() <= MAX_BYTES).map(Arc::new);
            let Some(data) = self.loaded.entry(path.clone()).or_insert_with(read).clone() else { continue };
            match sniff(&data) {
                Some(mime) => return Some(Loaded { mime, data, source }),
                None => _ = source.get_or_insert(data).len(),
            }
        }
        None
    }
}

/// The package paths a picture's `href` names. With an SVG, the PNG beside it, which some programs keep
/// for those that cannot draw SVG without naming it. A path that leaves the package is none.
fn package_paths(href: &str) -> Vec<String> {
    let path = href.strip_prefix("./").unwrap_or(href);
    if path.starts_with('/') || path.split('/').any(|part| part == "..") {
        return Vec::new();
    }
    let beside = path.strip_suffix(".svg").map(|stem| format!("{stem}.png"));
    std::iter::once(path.to_string()).chain(beside).collect()
}

/// The media type of a picture the window draws, by its first bytes: PNG, JPEG, GIF, BMP, TIFF, WebP, or
/// a metafile of Windows.
fn sniff(data: &[u8]) -> Option<&'static str> {
    match data {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n', ..] => Some("image/png"),
        [0xFF, 0xD8, 0xFF, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("image/gif"),
        [b'B', b'M', ..] => Some("image/bmp"),
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => Some("image/tiff"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        // the header record of an enhanced metafile, with its signature
        [1, 0, 0, 0, ..] if data.get(40..44) == Some(b" EMF") => Some("image/x-emf"),
        // a placeable metafile, and the plain header of one in memory or in a file
        [0xD7, 0xCD, 0xC6, 0x9A, ..] | [1 | 2, 0, 9, 0, 0, 1 | 3, ..] => Some("image/x-wmf"),
        _ => None,
    }
}

/// How the name of a file with the source of a picture ends, and its media type.
pub(in crate::ods) fn source_kind(data: &[u8]) -> Option<(&'static str, &'static str)> {
    /// How far into a drawing its first element is looked for.
    const HEAD: usize = 4096;
    if data.starts_with(b"VCLMTF") {
        return Some(("svm", ""));
    }
    if data.starts_with(b"%PDF") {
        return Some(("pdf", "application/pdf"));
    }
    let head = String::from_utf8_lossy(&data[..data.len().min(HEAD)]);
    let markup = head.trim_start_matches('\u{feff}').trim_start().starts_with('<');
    (markup && (head.contains("<svg") || head.contains(":svg"))).then_some(("svg", "image/svg+xml"))
}
