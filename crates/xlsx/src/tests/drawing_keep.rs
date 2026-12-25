//! Pictures and shapes read from a drawing part and saved again: an object the model still holds
//! unchanged is written with the XML it was read from, an object that was moved or resized keeps
//! that XML with the new place and size, and an edited object is written from the model (see
//! `drawing/keep.rs`). The tests compare the saved part, not only the model.

use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;

use gridcraft_model::{Anchor, Color, PathFill, ShapeKind, Sheet};

use super::minimal;
use crate::xml;
use crate::{read_xlsx, write_xlsx};

const NS: &str = r#"xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

/// A two-cell anchor from (`col`, `row`) to three columns and rows further on, around `object`.
fn anchored(col: u32, row: u32, object: &str) -> String {
    format!(
        r#"<xdr:twoCellAnchor><xdr:from><xdr:col>{col}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{row}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>{}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>{object}<xdr:clientData/></xdr:twoCellAnchor>"#,
        col + 2,
        row + 3
    )
}

/// A star with adjust values, a gradient fill, an outline and one line of text.
const STAR: &str = r#"<xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="2" name="Star"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="190500" y="190500"/><a:ext cx="952500" cy="952500"/></a:xfrm><a:prstGeom prst="star5"><a:avLst><a:gd name="adj" fmla="val 25000"/><a:gd name="hf" fmla="val 105146"/></a:avLst></a:prstGeom><a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="FFC000"/></a:gs><a:gs pos="100000"><a:srgbClr val="ED7D31"/></a:gs></a:gsLst><a:lin ang="5400000" scaled="0"/></a:gradFill><a:ln w="12700"><a:solidFill><a:srgbClr val="404040"/></a:solidFill></a:ln></xdr:spPr><xdr:txBody><a:bodyPr rtlCol="0" anchor="ctr"/><a:lstStyle/><a:p><a:pPr algn="ctr"/><a:r><a:rPr lang="en-US"/><a:t>Top</a:t></a:r></a:p></xdr:txBody></xdr:sp>"#;

/// A default Excel rectangle: no fill or outline of its own, the colours come from `xdr:style`.
const DEFAULT_SHAPE: &str = r#"<xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="3" name="Rectangle 2"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="1333500" y="190500"/><a:ext cx="952500" cy="476250"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr><xdr:style><a:lnRef idx="2"><a:schemeClr val="accent1"><a:shade val="50000"/></a:schemeClr></a:lnRef><a:fillRef idx="1"><a:schemeClr val="accent1"/></a:fillRef><a:effectRef idx="0"><a:schemeClr val="accent1"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></xdr:style><xdr:txBody><a:bodyPr rtlCol="0" anchor="ctr"/><a:lstStyle/><a:p><a:pPr algn="ctr"/><a:r><a:rPr lang="en-US"/><a:t>Label</a:t></a:r></a:p></xdr:txBody></xdr:sp>"#;

/// A cropped, rotated picture whose cNvPr links to a web page.
const PICTURE: &str = r#"<xdr:pic><xdr:nvPicPr><xdr:cNvPr id="4" name="Logo" descr="Widget logo"><a:hlinkClick r:id="rId2"/></xdr:cNvPr><xdr:cNvPicPr><a:picLocks noChangeAspect="1"/></xdr:cNvPicPr></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId1"/><a:srcRect l="10000" t="5000" r="10000" b="5000"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:xfrm rot="1800000"><a:off x="2667000" y="190500"/><a:ext cx="952500" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:ln w="9525"><a:solidFill><a:srgbClr val="000000"/></a:solidFill></a:ln></xdr:spPr></xdr:pic>"#;

/// A text box whose two runs have different colours.
const TEXT_BOX: &str = r#"<xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="5" name="TextBox 4"/><xdr:cNvSpPr txBox="1"/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="4000500" y="190500"/><a:ext cx="952500" cy="476250"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></xdr:spPr><xdr:txBody><a:bodyPr wrap="square" rtlCol="0"/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:rPr><a:t>Red </a:t></a:r><a:r><a:rPr lang="en-US"><a:solidFill><a:srgbClr val="0000FF"/></a:solidFill></a:rPr><a:t>blue</a:t></a:r></a:p></xdr:txBody></xdr:sp>"#;

/// A curved connector with an arrow head at each end.
const CURVE: &str = r#"<xdr:cxnSp macro=""><xdr:nvCxnSpPr><xdr:cNvPr id="6" name="Curved Connector 5"/><xdr:cNvCxnSpPr/></xdr:nvCxnSpPr><xdr:spPr><a:xfrm flipV="1"><a:off x="5334000" y="190500"/><a:ext cx="952500" cy="952500"/></a:xfrm><a:prstGeom prst="curvedConnector3"><a:avLst><a:gd name="adj1" fmla="val 50000"/></a:avLst></a:prstGeom><a:ln w="19050"><a:solidFill><a:srgbClr val="00B050"/></a:solidFill><a:headEnd type="triangle"/><a:tailEnd type="stealth"/></a:ln></xdr:spPr></xdr:cxnSp>"#;

/// A right arrow flipped left to right, with an adjust value of its own.
const RIGHT_ARROW: &str = r#"<xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="7" name="Arrow 6"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm flipH="1"><a:off x="6667500" y="190500"/><a:ext cx="952500" cy="476250"/></a:xfrm><a:prstGeom prst="rightArrow"><a:avLst><a:gd name="adj1" fmla="val 60000"/></a:avLst></a:prstGeom><a:solidFill><a:srgbClr val="5B9BD5"/></a:solidFill></xdr:spPr></xdr:sp>"#;

/// The relationships of the drawing part: an image and a web link.
const DRAWING_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image1.png"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/widget" TargetMode="External"/></Relationships>"#;

/// The five objects in the order the file lists them, each in its own two-cell anchor.
fn five_objects() -> Vec<String> {
    vec![anchored(1, 1, STAR), anchored(4, 1, PICTURE), anchored(7, 1, DEFAULT_SHAPE), anchored(1, 6, TEXT_BOX), anchored(4, 6, CURVE)]
}

/// A one-sheet package whose drawing part holds `objects`, with the relationships `drawing_rels`.
fn package(objects: &[String], drawing_rels: &str) -> Vec<u8> {
    let sheet_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#;
    let drawing = format!(r#"<xdr:wsDr {NS}>{}</xdr:wsDr>"#, objects.concat());
    minimal(
        r#"<sheetData/><drawing r:id="rId1"/>"#,
        &[
            ("xl/worksheets/_rels/sheet1.xml.rels", sheet_rels),
            ("xl/drawings/drawing1.xml", &drawing),
            ("xl/drawings/_rels/drawing1.xml.rels", drawing_rels),
            ("xl/media/image1.png", "PNG image bytes"),
        ],
        "",
        "",
    )
}

/// The XML of a part of a saved or read file.
pub(super) fn part(bytes: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive.by_name(name).unwrap().read_to_string(&mut text).unwrap();
    text
}

/// Whether a file has a part of this name.
pub(super) fn has_part(bytes: &[u8], name: &str) -> bool {
    zip::ZipArchive::new(std::io::Cursor::new(bytes)).is_ok_and(|mut a| a.by_name(name).is_ok())
}

/// The relationships of a `.rels` part, by id, as their targets.
pub(super) fn targets(rels_xml: &str) -> HashMap<String, String> {
    let root = xml::parse(rels_xml.as_bytes()).unwrap();
    root.children
        .iter()
        .filter(|c| c.name == "Relationship")
        .filter_map(|r| Some((r.attr("Id")?.to_string(), r.attr("Target")?.to_string())))
        .collect()
}

/// Where the next picture or shape of `s` starts, and its closing tag.
fn next_object(s: &str) -> Option<(usize, &'static str)> {
    [("<xdr:sp ", "</xdr:sp>"), ("<xdr:cxnSp ", "</xdr:cxnSp>"), ("<xdr:pic>", "</xdr:pic>"), ("<xdr:pic ", "</xdr:pic>")]
        .into_iter()
        .filter_map(|(open, close)| s.find(open).map(|i| (i, close)))
        .min_by_key(|(i, _)| *i)
}

/// Each picture or shape of a drawing part as its own text, by its name.
fn objects(xml: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut rest = xml;
    while let Some((start, close)) = next_object(rest) {
        let end = rest[start..].find(close).map(|e| start + e + close.len()).unwrap_or(rest.len());
        let text = &rest[start..end];
        out.insert(attr_value(text, " name=\"").unwrap_or("").to_string(), text.to_string());
        rest = &rest[end..];
    }
    out
}

/// The value of the first attribute that starts with `key` (such as ` name="`).
pub(super) fn attr_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let start = text.find(key)? + key.len();
    let len = text[start..].find('"')?;
    Some(&text[start..start + len])
}

/// `text` with the value of every `key` attribute (such as ` x="`) replaced by `f(value)`.
pub(super) fn map_values(text: &str, key: &str, f: impl Fn(&str) -> String) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find(key) {
        let start = i + key.len();
        out.push_str(&rest[..start]);
        let Some(len) = rest[start..].find('"') else { break };
        out.push_str(&f(&rest[start..start + len]));
        rest = &rest[start + len..];
    }
    out.push_str(rest);
    out
}

/// An object's text as a comparison needs it: relationship ids replaced by their targets, the
/// object id left out, and the namespace declarations an element carries taken out, since a saved
/// element may carry the ones its scope needs.
pub(super) fn normalized(text: &str, rels: &HashMap<String, String>) -> String {
    let mut s = text.to_string();
    for key in [" r:id=\"", " r:embed=\"", " r:link=\"", " r:dm=\"", " r:lo=\"", " r:qs=\"", " r:cs=\""] {
        s = map_values(&s, key, |id| rels.get(id).cloned().unwrap_or_else(|| format!("missing {id}")));
    }
    s = map_values(&s, " id=\"", |_| "#".to_string());
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(i) = rest.find(" xmlns:") {
        out.push_str(&rest[..i]);
        let after = &rest[i..];
        let open = after.find('"').unwrap_or(after.len());
        let close = after.get(open + 1..).and_then(|t| t.find('"')).map_or(after.len(), |c| open + 1 + c + 1);
        rest = &after[close..];
    }
    out.push_str(rest);
    out
}

/// The objects of a drawing part as the source package holds them, normalized, by name.
fn source_objects(objects_xml: &str) -> HashMap<String, String> {
    objects(objects_xml).into_iter().map(|(name, text)| (name, normalized(&text, &targets(DRAWING_RELS)))).collect()
}

/// The objects of the drawing part `name` of a saved file, normalized with that file's own
/// relationships, by name.
fn saved_objects(bytes: &[u8], name: &str) -> HashMap<String, String> {
    // A drawing with no relationship of its own has no `.rels` part.
    let rels_name = name.replace("drawings/", "drawings/_rels/") + ".rels";
    let rels = if has_part(bytes, &rels_name) { targets(&part(bytes, &rels_name)) } else { HashMap::new() };
    objects(&part(bytes, name)).into_iter().map(|(n, text)| (n, normalized(&text, &rels))).collect()
}

/// The text of an object with its geometry masked, so that a moved or resized object can be
/// compared with the one it was read as.
pub(super) fn masked_geometry(text: &str) -> String {
    let mut s = text.to_string();
    for key in [" x=\"", " y=\"", " cx=\"", " cy=\""] {
        s = map_values(&s, key, |_| "_".to_string());
    }
    s
}

/// The value of attribute `key` (such as ` y="`) of the first element of `text` that has it, as a number.
pub(super) fn number_of(text: &str, key: &str) -> i64 {
    attr_value(text, key).and_then(|v| v.parse().ok()).unwrap_or_else(|| panic!("no {key} in {text}"))
}

/// The read workbook's first sheet, for edits.
pub(super) fn sheet_mut(wb: &mut gridcraft_model::Workbook) -> &mut Sheet {
    Arc::make_mut(&mut wb.sheets[0])
}

/// The position of the first shape whose text is `text`.
fn shape_with_text(sheet: &Sheet, text: &str) -> usize {
    sheet.shapes.iter().position(|s| s.text == text).unwrap_or_else(|| panic!("no shape with text {text:?}"))
}

#[test]
fn untouched_objects_are_saved_as_they_were_read() {
    let bytes = package(&five_objects(), DRAWING_RELS);
    let wb = read_xlsx(&bytes).unwrap().0;
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    let source = source_objects(&part(&bytes, "xl/drawings/drawing1.xml"));
    let written = saved_objects(&saved, "xl/drawings/drawing1.xml");
    assert_eq!(source.len(), 5, "the source holds five objects");
    assert_eq!(written.len(), 5, "the saved part holds the five objects: {written:?}");
    let raw = part(&saved, "xl/drawings/drawing1.xml");
    assert_eq!(raw.matches("xmlns:xdr=").count(), 1, "the kept objects do not repeat the root's declarations");
    for (name, text) in &source {
        assert_eq!(written.get(name), Some(text), "object {name} is saved as it was read");
    }
    assert!(written["Star"].contains("gradFill") && written["Star"].contains(r#"fmla="val 105146""#));
    assert!(written["Curved Connector 5"].contains(r#"<a:tailEnd type="stealth"/>"#));
    assert!(written["Logo"].contains(r#"rot="1800000""#) && written["Logo"].contains("<a:srcRect"));
}

#[test]
fn saved_ids_are_unique_and_the_relationships_resolve() {
    let bytes = package(&five_objects(), DRAWING_RELS);
    let saved = write_xlsx(&read_xlsx(&bytes).unwrap().0).unwrap();
    super::package_check::assert_consistent(&saved);
    let xml = part(&saved, "xl/drawings/drawing1.xml");
    let ids: Vec<&str> = xml.match_indices(" id=\"").filter_map(|(i, _)| attr_value(&xml[i..], " id=\"")).collect();
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "cNvPr ids are unique in the drawing: {ids:?}");
    let rels = targets(&part(&saved, "xl/drawings/_rels/drawing1.xml.rels"));
    for key in [" r:embed=\"", " r:id=\""] {
        for (i, _) in xml.match_indices(key) {
            let id = attr_value(&xml[i..], key).unwrap_or("");
            assert!(rels.contains_key(id), "{id} is a relationship of the saved drawing");
        }
    }
}

#[test]
fn moved_object_keeps_its_xml_at_the_new_place() {
    let bytes = package(&five_objects(), DRAWING_RELS);
    let mut wb = read_xlsx(&bytes).unwrap().0;
    let star = shape_with_text(&wb.sheets[0], "Top");
    sheet_mut(&mut wb).shapes[star].anchor.cell.row += 2;
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    let source = source_objects(&part(&bytes, "xl/drawings/drawing1.xml"));
    let written = saved_objects(&saved, "xl/drawings/drawing1.xml");
    let before = &source["Star"];
    let after = &written["Star"];
    assert_ne!(after, before, "the new place is written");
    assert_eq!(masked_geometry(after), masked_geometry(before), "everything but the place is as it was read");
    // The place is the anchor's cell and offset, in EMU, as the sheet's rows lay it out.
    let anchor = wb.sheets[0].shapes[star].anchor;
    let sheet = &wb.sheets[0];
    let top = (sheet.row_top(anchor.cell.row) + f64::from(anchor.dy)) * 9525.0;
    assert_eq!(number_of(after, " y=\""), top.round() as i64, "a:off y is the new row's top");
    assert_eq!(number_of(after, " x=\""), ((sheet.col_left(anchor.cell.col) + f64::from(anchor.dx)) * 9525.0).round() as i64);
    assert!(after.contains(r#"<a:prstGeom prst="star5">"#) && after.contains(r#"fmla="val 25000""#));
    assert_eq!(written["Logo"], source["Logo"], "the object not moved is unchanged");
}

#[test]
fn resized_object_keeps_its_xml_with_its_new_size() {
    let bytes = package(&five_objects(), DRAWING_RELS);
    let mut wb = read_xlsx(&bytes).unwrap().0;
    let plain = shape_with_text(&wb.sheets[0], "Label");
    let width = wb.sheets[0].shapes[plain].anchor.width;
    sheet_mut(&mut wb).shapes[plain].anchor.width *= 2.0;
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    let source = source_objects(&part(&bytes, "xl/drawings/drawing1.xml"));
    let written = saved_objects(&saved, "xl/drawings/drawing1.xml");
    let (before, after) = (&source["Rectangle 2"], &written["Rectangle 2"]);
    assert_ne!(after, before, "the new size is written");
    assert_eq!(masked_geometry(after), masked_geometry(before), "the style and the text are as they were read");
    assert!(after.contains(r#"<a:schemeClr val="accent1"><a:shade val="50000"/>"#), "the style reference stays");
    assert_eq!(number_of(after, " cx=\""), (2.0 * f64::from(width) * 9525.0).round() as i64, "a:ext cx is the new width in EMU");
}

#[test]
fn edited_text_is_written_from_the_model_with_its_geometry() {
    let bytes = package(&five_objects(), DRAWING_RELS);
    let mut wb = read_xlsx(&bytes).unwrap().0;
    let star = shape_with_text(&wb.sheets[0], "Top");
    sheet_mut(&mut wb).shapes[star].text = "Top!".into();
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    let written = saved_objects(&saved, "xl/drawings/drawing1.xml");
    let star_xml = written.values().find(|t| t.contains("<a:t>Top!</a:t>")).expect("the edited star is saved");
    assert!(star_xml.contains(r#"<a:prstGeom prst="star5">"#), "an edited star is still a star: {star_xml}");
    assert!(star_xml.contains(r#"<a:gd name="adj" fmla="val 25000"/>"#), "the adjust values are kept");
    assert!(star_xml.contains("<a:t>Top!</a:t>"), "the edited text is written");
    // The model holds one colour per fill: the first stop of the gradient is what is written.
    assert!(star_xml.contains(r#"<a:solidFill><a:srgbClr val="FFC000"/></a:solidFill>"#));
}

#[test]
fn edited_connector_keeps_its_preset_and_arrow_heads() {
    let bytes = package(&five_objects(), DRAWING_RELS);
    let mut wb = read_xlsx(&bytes).unwrap().0;
    let curve = wb.sheets[0].shapes.iter().position(|s| s.geometry.as_ref().is_some_and(|g| g.preset == "curvedConnector3")).unwrap();
    sheet_mut(&mut wb).shapes[curve].rotation = 15.0;
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    let written = saved_objects(&saved, "xl/drawings/drawing1.xml");
    let connector = written.values().find(|t| t.contains("curvedConnector3")).expect("the connector is saved");
    assert!(connector.contains(r#"<a:headEnd type="triangle"/><a:tailEnd type="stealth"/>"#), "both arrow heads are written: {connector}");
    assert!(connector.contains(r#"<a:gd name="adj1" fmla="val 50000"/>"#));
    assert!(connector.contains(r#"rot="900000""#), "the edit is written too");
}

#[test]
fn edited_right_arrow_stays_a_right_arrow_and_keeps_its_flip() {
    let objects = vec![anchored(1, 1, RIGHT_ARROW)];
    let bytes = package(&objects, DRAWING_RELS);
    let mut wb = read_xlsx(&bytes).unwrap().0;
    assert_eq!(wb.sheets[0].shapes[0].kind, ShapeKind::Arrow);
    sheet_mut(&mut wb).shapes[0].rotation = 10.0;
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    let written = saved_objects(&saved, "xl/drawings/drawing1.xml");
    let arrow = written.values().next().expect("the arrow is saved");
    assert!(arrow.contains(r#"<a:prstGeom prst="rightArrow">"#), "a right arrow is not written as a line: {arrow}");
    assert!(arrow.contains(r#"fmla="val 60000""#), "the adjust value is kept");
    assert!(arrow.contains(r#"flipH="1""#), "the mirror is kept");
}

#[test]
fn deleted_object_leaves_the_others_as_they_were() {
    let bytes = package(&five_objects(), DRAWING_RELS);
    let mut wb = read_xlsx(&bytes).unwrap().0;
    let plain = shape_with_text(&wb.sheets[0], "Label");
    sheet_mut(&mut wb).shapes.remove(plain);
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    let source = source_objects(&part(&bytes, "xl/drawings/drawing1.xml"));
    let written = saved_objects(&saved, "xl/drawings/drawing1.xml");
    assert_eq!(written.len(), 4, "the deleted shape is gone: {:?}", written.keys().collect::<Vec<_>>());
    assert!(!written.contains_key("Rectangle 2"));
    for name in ["Star", "Logo", "TextBox 4", "Curved Connector 5"] {
        assert_eq!(written.get(name), source.get(name), "{name} is saved as it was read");
    }
}

#[test]
fn object_whose_relationship_is_missing_is_written_from_the_model() {
    let linked = STAR.replace(r#"<xdr:cNvPr id="2" name="Star"/>"#, r#"<xdr:cNvPr id="2" name="Star"><a:hlinkClick r:id="rId9"/></xdr:cNvPr>"#);
    assert_ne!(linked, STAR, "the fixture links the star");
    let bytes = package(&[anchored(1, 1, &linked)], DRAWING_RELS);
    let read = read_xlsx(&bytes).unwrap();
    assert!(
        read.1.warnings.iter().any(|w| w.contains("rId9") && w.contains("written from the model")),
        "the reader warns about the missing relationship: {:?}",
        read.1.warnings
    );
    let shape = &read.0.sheets[0].shapes[0];
    assert_eq!(shape.geometry.as_ref().map(|g| g.preset.as_str()), Some("star5"), "the model still reads the star");
    let saved = write_xlsx(&read.0).unwrap();
    super::package_check::assert_consistent(&saved);
    let saved_xml = part(&saved, "xl/drawings/drawing1.xml");
    assert!(!saved_xml.contains("rId9"), "no dangling relationship is written");
    assert!(saved_xml.contains(r#"<a:prstGeom prst="star5">"#), "the model writes the star");
}

#[test]
fn copied_sheet_writes_its_objects_from_the_model() {
    let bytes = package(&five_objects(), DRAWING_RELS);
    let mut wb = read_xlsx(&bytes).unwrap().0;
    // What the engine does on a copy: the kept content stays with the original, and the copied
    // objects take fresh ids.
    let mut copy = (*wb.sheets[0]).clone();
    copy.name = "Copy".into();
    copy.preserved = None;
    for s in copy.shapes.iter_mut() {
        s.id += 100;
    }
    for i in copy.images.iter_mut() {
        i.id += 100;
    }
    wb.sheets.push(Arc::new(copy));
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    let original = saved_objects(&saved, "xl/drawings/drawing1.xml");
    assert_eq!(original.len(), 5, "the original keeps its five objects");
    let copied = saved_objects(&saved, "xl/drawings/drawing2.xml");
    assert_eq!(copied.len(), 5, "the copy holds its five objects: {:?}", copied.keys().collect::<Vec<_>>());
    let star = copied.values().find(|t| t.contains("star5")).expect("the copied star is a star");
    assert!(star.contains(r#"fmla="val 25000""#) && star.contains("<a:t>Top</a:t>"));
    assert!(copied.values().any(|t| t.contains("curvedConnector3") && t.contains(r#"<a:tailEnd type="stealth"/>"#)));
}

#[test]
fn default_shape_takes_its_colours_from_its_style_when_read() {
    let wb = read_xlsx(&package(&five_objects(), DRAWING_RELS)).unwrap().0;
    let sheet = &wb.sheets[0];
    let label = &sheet.shapes[shape_with_text(sheet, "Label")];
    assert!(matches!(label.fill, Color::Theme(4, _)), "fillRef accent1 is the fill: {:?}", label.fill);
    assert!(!label.format.no_fill);
    assert!(label.format.text_color.is_some(), "fontRef lt1 is the text colour");
    assert!(label.geometry.is_none(), "a plain rectangle keeps no geometry of its own");
    let star = &sheet.shapes[shape_with_text(sheet, "Top")];
    assert_eq!(star.fill, Color::Rgb(0xFFC000), "a gradient reads as its first stop");
    let geometry = star.geometry.as_ref().expect("a star keeps its preset");
    assert_eq!(geometry.preset, "star5");
    assert_eq!(geometry.adjust, [("adj".to_string(), "val 25000".to_string()), ("hf".to_string(), "val 105146".to_string())]);
    assert_eq!(star.kind, ShapeKind::Rectangle, "a preset GridCraft has no kind for reads as a rectangle");
}

#[test]
fn connector_arrow_heads_are_read_into_the_model() {
    let wb = read_xlsx(&package(&five_objects(), DRAWING_RELS)).unwrap().0;
    let curve = wb.sheets[0].shapes.iter().find(|s| s.geometry.as_ref().is_some_and(|g| g.preset == "curvedConnector3")).unwrap();
    let geometry = curve.geometry.as_ref().unwrap();
    assert_eq!(geometry.line_ends, Some(("triangle".to_string(), "stealth".to_string())));
}

/// A freeform: a folded page whose corner is darker and whose fold is a guide of its own, in a path
/// space of 21600 by 10800, and a wave without a space of its own.
const FREEFORM: &str = r#"<xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="8" name="Freeform 7"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm flipH="1"><a:off x="190500" y="190500"/><a:ext cx="1905000" cy="952500"/></a:xfrm><a:custGeom><a:avLst/><a:gdLst><a:gd name="fold" fmla="*/ w 3 4"/></a:gdLst><a:ahLst/><a:cxnLst/><a:rect l="0" t="0" r="r" b="b"/><a:pathLst><a:path w="21600" h="10800"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="fold" y="0"/></a:lnTo><a:lnTo><a:pt x="21600" y="5400"/></a:lnTo><a:lnTo><a:pt x="0" y="10800"/></a:lnTo><a:close/></a:path><a:path w="21600" h="10800" fill="darken" stroke="0"><a:moveTo><a:pt x="fold" y="0"/></a:moveTo><a:lnTo><a:pt x="21600" y="5400"/></a:lnTo><a:lnTo><a:pt x="fold" y="5400"/></a:lnTo><a:close/></a:path><a:path fill="none"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:cubicBezTo><a:pt x="952500" y="0"/><a:pt x="952500" y="952500"/><a:pt x="1905000" y="952500"/></a:cubicBezTo></a:path></a:pathLst></a:custGeom><a:solidFill><a:srgbClr val="FFC000"/></a:solidFill><a:ln w="9525"><a:solidFill><a:srgbClr val="404040"/></a:solidFill></a:ln></xdr:spPr></xdr:sp>"#;

#[test]
fn a_freeform_keeps_its_outlines_when_it_is_edited() {
    let bytes = package(&[anchored(1, 1, FREEFORM)], DRAWING_RELS);
    let mut wb = read_xlsx(&bytes).unwrap().0;
    let shape = &wb.sheets[0].shapes[0];
    assert_eq!(shape.kind, ShapeKind::Rectangle, "for programs that know no freeforms");
    let read = shape.geometry.clone().expect("the outlines are read");
    assert!(read.flip_h && read.preset.is_empty());
    let outlines: Vec<(&str, PathFill, bool)> = read.paths.iter().map(|p| (p.outline.as_str(), p.fill, p.stroke)).collect();
    // Read against the box the anchor gives the shape, whose size a two-cell anchor sets.
    let (w, h) = (f64::from(shape.anchor.width) * 9525.0, f64::from(shape.anchor.height) * 9525.0);
    let at = |x: f64, y: f64| format!("{} {}", (x / w * 100_000.0).round(), (y / h * 100_000.0).round());
    let wave = format!("M 0 0 C {} {} {}", at(952_500.0, 0.0), at(952_500.0, 952_500.0), at(1_905_000.0, 952_500.0));
    assert_eq!(
        outlines,
        [
            ("M 0 0 L 75000 0 L 100000 50000 L 0 100000 Z", PathFill::Normal, true),
            ("M 75000 0 L 100000 50000 L 75000 50000 Z", PathFill::Darken, false),
            (wave.as_str(), PathFill::None, true),
        ]
    );
    // Not edited, it is the file's own XML.
    let kept = saved_objects(&write_xlsx(&wb).unwrap(), "xl/drawings/drawing1.xml");
    assert!(kept["Freeform 7"].contains(r#"fmla="*/ w 3 4""#), "the guides are still there");
    // Edited, it is written from the model with the same outlines.
    sheet_mut(&mut wb).shapes[0].text = "Page".into();
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    let xml = part(&saved, "xl/drawings/drawing1.xml");
    assert!(xml.contains("<a:custGeom>") && !xml.contains("prstGeom") && xml.contains(r#"flipH="1""#), "{xml}");
    let again = read_xlsx(&saved).unwrap().0;
    assert_eq!(again.sheets[0].shapes[0].geometry.as_ref(), Some(&read));
    assert_eq!(again.sheets[0].shapes[0].text, "Page");
}

/// A rectangle that is higher than it is wide, turned by so many degrees. Its size in the file is not the one of its anchor.
fn turned(degrees: u32) -> String {
    let rot = degrees * 60_000;
    format!(
        r#"<xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="9" name="Turned"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm rot="{rot}"><a:off x="0" y="0"/><a:ext cx="9525" cy="19050"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:sp>"#
    )
}

/// The middle of a box on a sheet, and its width and height.
pub(super) fn middle_and_size(sheet: &Sheet, a: &Anchor) -> [f64; 4] {
    let (w, h) = (f64::from(a.width), f64::from(a.height));
    let (x, y) = (sheet.col_left(a.cell.col) + f64::from(a.dx), sheet.row_top(a.cell.row) + f64::from(a.dy));
    [x + w / 2.0, y + h / 2.0, w, h]
}

pub(super) fn close(a: [f64; 4], b: [f64; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01)
}

/// The anchors of a drawing: what each says of its place.
fn places(bytes: &[u8]) -> Vec<String> {
    let xml = part(bytes, "xl/drawings/drawing1.xml");
    let starts =
        xml.match_indices("Anchor><xdr:from>").map(|(i, _)| i).chain(xml.match_indices(r#"Anchor editAs="oneCell"><xdr:from>"#).map(|(i, _)| i));
    starts.filter_map(|i| Some(xml[i..i + xml[i..].find("<xdr:sp ")?].to_string())).collect()
}

/// The anchor of a shape on its side is the box of what is seen, not the box that is turned: half way between a shape that stands
/// and one that lies, the anchor of a file turns with it.
#[test]
fn a_shape_on_its_side_is_read_from_where_it_is_seen() {
    let read = |degrees: u32| {
        let wb = read_xlsx(&package(&[anchored(3, 10, &turned(degrees))], DRAWING_RELS)).unwrap().0;
        let shape = &wb.sheets[0].shapes[0];
        assert_eq!(shape.rotation, degrees as f32);
        middle_and_size(&wb.sheets[0], &shape.anchor)
    };
    let upright = read(0);
    assert!(upright[2] > upright[3] * 2.0, "the anchor is wider than it is high: {upright:?}");
    for degrees in [1, 44, 135, 180, 224, 315, 359] {
        assert!(close(read(degrees), upright), "{degrees}: {:?}", read(degrees));
    }
    let [x, y, w, h] = upright;
    for degrees in [45, 90, 134, 225, 270, 314] {
        assert!(close(read(degrees), [x, y, h, w]), "{degrees}: {:?}", read(degrees));
    }
}

#[test]
fn a_shape_on_its_side_is_saved_where_it_is_seen() {
    let one_cell = |object: &str| {
        format!(
            r#"<xdr:oneCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>9525</xdr:colOff><xdr:row>0</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:ext cx="1905000" cy="190500"/>{object}<xdr:clientData/></xdr:oneCellAnchor>"#
        )
    };
    // The second one is turned around the first row: the box that is turned starts above the sheet.
    let bytes = package(&[anchored(3, 10, &turned(90)), one_cell(&turned(270))], DRAWING_RELS);
    let mut wb = read_xlsx(&bytes).unwrap().0;
    let read: Vec<[f64; 4]> = wb.sheets[0].shapes.iter().map(|s| middle_and_size(&wb.sheets[0], &s.anchor)).collect();
    let above = wb.sheets[0].shapes[1].anchor;
    assert!(above.cell.row == 0 && above.dy < 0.0 && above.height > above.width, "{above:?}");
    // As it was read, then written from the model.
    for text in ["", "Now"] {
        for shape in &mut sheet_mut(&mut wb).shapes {
            shape.text = text.into();
        }
        let saved = write_xlsx(&wb).unwrap();
        super::package_check::assert_consistent(&saved);
        assert_eq!(places(&saved), places(&bytes), "{text}");
        let again = read_xlsx(&saved).unwrap().0;
        for (shape, read) in again.sheets[0].shapes.iter().zip(&read) {
            assert!(close(middle_and_size(&again.sheets[0], &shape.anchor), *read), "{text}: {:?}", shape.anchor);
        }
    }
    // The size beside the turn is the one of the box that is turned.
    let xml = part(&write_xlsx(&wb).unwrap(), "xl/drawings/drawing1.xml");
    let sizes: Vec<(f64, f64)> = xml
        .match_indices("<a:ext ")
        .filter_map(|(i, _)| Some((attr_value(&xml[i..], " cx=\"")?.parse().ok()?, attr_value(&xml[i..], " cy=\"")?.parse().ok()?)))
        .collect();
    assert_eq!(sizes, read.iter().map(|r| (r[2] * 9525.0, r[3] * 9525.0)).collect::<Vec<_>>());
    // Turned back, a shape has the anchor of its box.
    sheet_mut(&mut wb).shapes[0].rotation = 0.0;
    let again = read_xlsx(&write_xlsx(&wb).unwrap()).unwrap().0;
    assert!(close(middle_and_size(&again.sheets[0], &again.sheets[0].shapes[0].anchor), read[0]), "{:?}", again.sheets[0].shapes[0].anchor);
}

#[test]
fn a_freeform_without_outlines_is_its_box() {
    let start = FREEFORM.find("<a:pathLst>").unwrap();
    let end = FREEFORM.find("</a:pathLst>").unwrap();
    let empty = format!("{}<a:pathLst>{}", &FREEFORM[..start], &FREEFORM[end..]).replace(r#" flipH="1""#, "");
    let wb = read_xlsx(&package(&[anchored(1, 1, &empty)], DRAWING_RELS)).unwrap().0;
    assert_eq!(wb.sheets[0].shapes[0].geometry, None);
}
