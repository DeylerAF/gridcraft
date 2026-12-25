//! `meta.xml`: the document properties. The title, subject, description and keywords are the ODF
//! elements of the same names, the author is `meta:initial-creator` and who saved the file last is
//! `dc:creator`. The company is the `meta:user-defined` called `Company`. The other
//! user-defined properties have no place in the workbook, so they are left out with a warning.

use craft_xml::El;
use gridcraft_model::DocProps;

use crate::ReadReport;
use crate::doc_props::moment;

/// The name LibreOffice gives the company property, as a `meta:user-defined`.
const COMPANY: &str = "Company";

/// The document properties of `meta.xml`. A file without the `office:meta` element gives none.
pub(super) fn read(root: &El, report: &mut ReadReport) -> DocProps {
    let mut props = DocProps::default();
    let Some(meta) = root.elements().find(|e| e.name == "office:meta") else { return props };
    let mut keywords = Vec::new();
    let mut initial = None;
    let mut creator = None;
    let mut left_out = false;
    for el in meta.elements() {
        let text = el.deep_text().trim().to_string();
        match el.name.as_str() {
            "dc:title" => props.title = text,
            "dc:subject" => props.subject = text,
            "dc:description" => props.description = text,
            "meta:keyword" => keywords.push(text),
            "meta:initial-creator" => initial = Some(text),
            "dc:creator" => creator = Some(text),
            "meta:creation-date" => props.created = moment(&text).unwrap_or_default(),
            "dc:date" => props.modified = moment(&text).unwrap_or_default(),
            "meta:user-defined" if el.attr("meta:name") == Some(COMPANY) => props.company = text,
            "meta:user-defined" => left_out = true,
            _ => {}
        }
    }
    props.keywords = keywords.join(", ");
    props.author = initial.or_else(|| creator.clone()).unwrap_or_default();
    props.last_saved_by = creator.unwrap_or_default();
    if left_out {
        report.warn("Custom document properties are left out: the workbook has no place for them.");
    }
    props
}
