//! The fonts a print or export draws text in. A front end may set a font source (see
//! [`crate::FontSource`]): every print choice asks it first, and where it has no answer the
//! standard PDF font of the family and style is used, which is what a print without a source
//! always drew. Layout and drawing ask the same [`PrintFonts`], so their widths agree.

use gridcraft_pdf::Font;

use crate::FontSource;

/// The family names the print choices ask for; without a source they map to these standard fonts.
pub(crate) const SANS: &str = "Arial";
pub(crate) const SERIF: &str = "Times New Roman";
pub(crate) const MONO: &str = "Courier New";

/// The font source of one print, or none (the standard fonts).
#[derive(Clone, Default)]
pub struct PrintFonts {
    source: Option<FontSource>,
}

impl PrintFonts {
    /// The fonts of a print that asks `source` first.
    pub fn new(source: Option<FontSource>) -> PrintFonts {
        PrintFonts { source }
    }

    /// The font of a text in the family `name`, bold and italic as asked.
    pub fn font(&self, name: &str, bold: bool, italic: bool) -> Font {
        if let Some(answer) = self.source.as_ref().and_then(|source| (source)(name, bold, italic)) {
            return gridcraft_pdf::emphasized(answer.font, answer.synthetic_bold, answer.synthetic_italic);
        }
        Font::styled(Font::family_for(name), bold, italic)
    }
}

impl std::fmt::Debug for PrintFonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.source.is_some() { "PrintFonts(source)" } else { "PrintFonts(standard)" })
    }
}
