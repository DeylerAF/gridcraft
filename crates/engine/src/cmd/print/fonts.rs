//! The fonts a print or export draws text in. A front end may set a font source (see
//! [`crate::FontSource`]): every print choice asks it first, and where it has no answer the
//! standard PDF font of the family and style is used, which is what a print without a source
//! always drew. Layout and drawing ask the same [`PrintFonts`], so their widths agree.

use gridcraft_pdf::Font;

use crate::FontSource;
use gridcraft_model::Workbook;

/// The family names the print choices ask for; without a source they map to these standard fonts.
pub(crate) const SANS: &str = "Arial";
pub(crate) const SERIF: &str = "Times New Roman";
pub(crate) const MONO: &str = "Courier New";

/// The font source of one print, or none (the standard fonts).
#[derive(Clone, Default)]
pub struct PrintFonts {
    source: Option<FontSource>,
    /// The family of the workbook's Normal style, and the one of the body text of its theme.
    normal: String,
    body: String,
}

impl PrintFonts {
    /// The fonts of a print of `wb` that asks `source` first.
    pub fn new(source: Option<FontSource>, wb: &Workbook) -> PrintFonts {
        PrintFonts { source, normal: wb.styles.get(gridcraft_model::StyleId::DEFAULT).font.name.clone(), body: wb.theme.minor_font.clone() }
    }

    /// The font of what has none of its own: the headings of a sheet, and its headers and footers.
    pub fn plain(&self, bold: bool, italic: bool) -> Font {
        self.of_book(&self.normal, bold, italic)
    }

    /// The font of the words of a chart.
    pub fn chart(&self, bold: bool) -> Font {
        self.of_book(&self.body, bold, false)
    }

    /// Without a source the words that have no font of their own are in the sans family, whatever the workbook's.
    fn of_book(&self, name: &str, bold: bool, italic: bool) -> Font {
        self.font(if self.source.is_none() || name.is_empty() { SANS } else { name }, bold, italic)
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
