//! The currency of an amount whose number style leaves it to the language of the document: an empty
//! `number:currency-symbol` (ODF 1.3 part 3, 16.29.11), as LibreOffice writes the accounting formats of an Excel file.

use craft_xml::El;
use gridcraft_core::region;

/// Puts the symbols in the styles of `part` that have an empty one: of the country the symbol or its style names, or else of
/// `own`, the one of the document. The one of an unknown country stays empty.
pub(super) fn name_symbols(part: &mut El, own: Option<&str>) {
    let lists = part.elements_mut().filter(|list| matches!(list.name.as_str(), "office:styles" | "office:automatic-styles"));
    for style in lists.flat_map(El::elements_mut).filter(|style| style.name == "number:currency-style") {
        let of_style = style.attr("number:country").or(own).map(str::to_string);
        for symbol in style.elements_mut().filter(|e| e.name == "number:currency-symbol" && e.text().is_empty()) {
            let sign = symbol.attr("number:country").or(of_style.as_deref()).and_then(of_country);
            if let Some(sign) = sign {
                symbol.push(sign.to_string());
            }
        }
    }
}

/// The country a document is written for, which its cells state among the defaults of their family.
pub(super) fn country(styles_xml: &El) -> Option<&str> {
    let defaults = styles_xml.child("office:styles")?.children("style:default-style");
    let cells = defaults.into_iter().find(|style| style.attr("style:family") == Some("table-cell"))?;
    cells.child("style:text-properties")?.attr("fo:country")
}

fn of_country(country: &str) -> Option<&'static str> {
    region::all().iter().find(|region| region.tag.rsplit('-').next() == Some(country)).map(|region| region.currency)
}
