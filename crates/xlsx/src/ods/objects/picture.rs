//! Picture frames: the `draw:image` a frame holds, and the bytes it names in the package.

use std::collections::HashMap;
use std::sync::Arc;

use craft_xml::El;

use super::Body;

/// Most bytes one picture keeps.
const MAX_BYTES: usize = 64 << 20;

/// The picture a `draw:frame` holds, or `None` when it holds no `draw:image` with a reference.
/// The description is the frame's `svg:desc`.
pub(super) fn body(frame: &El) -> Option<Body> {
    let image = frame.child("draw:image")?;
    let href = image.attr("xlink:href")?.to_string();
    let alt = frame.child_text("svg:desc").map(|t| t.into_owned()).unwrap_or_default();
    Some(Body::Picture { href, alt })
}

/// The pictures one read has loaded, by their package path. A picture that several frames show is
/// inflated once, and the frames share its bytes, so a small package cannot make the read hold a copy
/// of a large picture for each frame.
#[derive(Default)]
pub(super) struct Pictures {
    loaded: HashMap<String, Option<(String, Arc<Vec<u8>>)>>,
}

impl Pictures {
    /// The picture at `href` in the package: its media type and its bytes, loaded at most once per path.
    pub(super) fn load(&mut self, package: &mut craft_odf::Package<'_>, href: &str) -> Option<(String, Arc<Vec<u8>>)> {
        let path = package_path(href)?;
        self.loaded.entry(path.clone()).or_insert_with(|| read(package, &path)).clone()
    }
}

/// The package path a picture's `href` names. An SVG picture is read as the PNG beside it, which the
/// file keeps for programs that cannot draw SVG. A path that leaves the package is `None`.
fn package_path(href: &str) -> Option<String> {
    let path = href.strip_prefix("./").unwrap_or(href);
    let path = match path.strip_suffix(".svg") {
        Some(stem) => format!("{stem}.png"),
        None => path.to_string(),
    };
    if path.starts_with('/') || path.split('/').any(|part| part == "..") {
        return None;
    }
    Some(path)
}

/// The bytes of the picture at `path`, its media type told from the bytes, not the name. A picture
/// over the size limit, or in another format, is `None`.
fn read(package: &mut craft_odf::Package<'_>, path: &str) -> Option<(String, Arc<Vec<u8>>)> {
    let data = package.read(path).ok().flatten()?;
    if data.len() > MAX_BYTES {
        return None;
    }
    let mime = sniff(&data)?;
    Some((mime.to_string(), Arc::new(data)))
}

/// The media type of a picture by its first bytes: PNG, JPEG, GIF or BMP.
fn sniff(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.starts_with(b"BM") {
        Some("image/bmp")
    } else {
        None
    }
}
