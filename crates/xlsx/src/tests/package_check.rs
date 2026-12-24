//! Package-level checks of saved workbooks. A saved package is read back as bytes and must hold up
//! the way a spreadsheet application checks it on open: every part is well-formed XML, every prefix
//! a part uses is declared, every relationship points at a part that exists, every `r:` reference
//! names a relationship of its own part, a DrawingML blip refers to its image with the qualified
//! `r:embed`, every content type override names a part, and a drawing's object ids are unique.
//! A defect that only shows in the package then fails a test, whatever the part's own content.

use std::collections::{HashMap, HashSet};
use std::io::Read;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use super::make_zip;
use crate::{read_xlsx, write_xlsx};

const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const SHEET_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const DML: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nimage bytes";

/// A theme whose background fill style is a picture, with an `a14` option in its extension list, as
/// Excel writes it. Its picture is `rId1` of the theme's own relationships.
const PICTURE_THEME: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" name="Picture"><a:themeElements><a:clrScheme name="Picture"><a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="1F497D"/></a:dk2><a:lt2><a:srgbClr val="EEECE1"/></a:lt2><a:accent1><a:srgbClr val="4F81BD"/></a:accent1><a:accent2><a:srgbClr val="C0504D"/></a:accent2><a:accent3><a:srgbClr val="9BBB59"/></a:accent3><a:accent4><a:srgbClr val="8064A2"/></a:accent4><a:accent5><a:srgbClr val="4BACC6"/></a:accent5><a:accent6><a:srgbClr val="F79646"/></a:accent6><a:hlink><a:srgbClr val="0000FF"/></a:hlink><a:folHlink><a:srgbClr val="800080"/></a:folHlink></a:clrScheme><a:fontScheme name="Picture"><a:majorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont></a:fontScheme><a:fmtScheme name="Picture"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="6350"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="12700"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="19050"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:blipFill rotWithShape="1"><a:blip r:embed="rId1"><a:extLst><a:ext uri="{28A0092B-C50C-407E-A947-70E740481C1C}"><a14:useLocalDpi xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main" val="0"/></a:ext></a:extLst></a:blip><a:srcRect/><a:tile tx="0" ty="0" sx="100000" sy="100000" flip="none" algn="tl"/></a:blipFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>"#;

const ROOT_RELS: &str = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;

/// The content types of the packages below: XML and relationships by default, PNG pictures, and the
/// workbook, sheet, drawing and theme parts by override.
fn content_types(overrides: &[(&str, &str)]) -> String {
    let body: String = overrides.iter().map(|(name, kind)| format!(r#"<Override PartName="/{name}" ContentType="{kind}"/>"#)).collect();
    format!(
        r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="png" ContentType="image/png"/>{body}</Types>"#
    )
}

/// The workbook, its one sheet and the workbook's relationships: `extra` adds one (the theme, or
/// nothing), and the sheet names the drawing when `drawing` is set.
fn workbook_parts(drawing: bool, extra: &str) -> Vec<(&'static str, Vec<u8>)> {
    let wb = format!(
        r#"<?xml version="1.0"?><workbook xmlns="{SHEET_NS}" xmlns:r="{REL_NS}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    let wb_rels = format!(
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL_NS}/worksheet" Target="worksheets/sheet1.xml"/>{extra}</Relationships>"#
    );
    let sheet_drawing = if drawing { r#"<drawing r:id="rId1"/>"# } else { "" };
    let sheet = format!(r#"<?xml version="1.0"?><worksheet xmlns="{SHEET_NS}" xmlns:r="{REL_NS}"><sheetData/>{sheet_drawing}</worksheet>"#);
    let sheet_rels = format!(
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL_NS}/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#
    );
    let mut out = vec![
        ("_rels/.rels", ROOT_RELS.as_bytes().to_vec()),
        ("xl/workbook.xml", wb.into_bytes()),
        ("xl/_rels/workbook.xml.rels", wb_rels.into_bytes()),
        ("xl/worksheets/sheet1.xml", sheet.into_bytes()),
    ];
    if drawing {
        out.push(("xl/worksheets/_rels/sheet1.xml.rels", sheet_rels.into_bytes()));
    }
    out
}

/// A workbook whose theme is `theme`, with the theme's picture (`rId1`) as its own part.
fn theme_package(theme: &str) -> Vec<u8> {
    let rel = format!(r#"<Relationship Id="rId2" Type="{REL_NS}/theme" Target="theme/theme1.xml"/>"#);
    let theme_rels = format!(
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL_NS}/image" Target="../media/image1.png"/></Relationships>"#
    );
    let ct = content_types(&[
        ("xl/workbook.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"),
        ("xl/worksheets/sheet1.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"),
        ("xl/theme/theme1.xml", "application/vnd.openxmlformats-officedocument.theme+xml"),
    ]);
    let mut files: Vec<(&str, Vec<u8>)> = vec![("[Content_Types].xml", ct.into_bytes())];
    files.extend(workbook_parts(false, &rel));
    files.push(("xl/theme/theme1.xml", theme.as_bytes().to_vec()));
    files.push(("xl/theme/_rels/theme1.xml.rels", theme_rels.into_bytes()));
    files.push(("xl/media/image1.png", PNG.to_vec()));
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(name, bytes)| (*name, bytes.as_slice())).collect();
    make_zip(&refs)
}

/// A workbook whose one drawing is `drawing_root`, a complete `xdr:wsDr` element, with a picture
/// (`rId1`) in it.
fn drawing_package(drawing_root: &str) -> Vec<u8> {
    let drawing_rels = format!(
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL_NS}/image" Target="../media/image1.png"/></Relationships>"#
    );
    let ct = content_types(&[
        ("xl/workbook.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"),
        ("xl/worksheets/sheet1.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"),
        ("xl/drawings/drawing1.xml", "application/vnd.openxmlformats-officedocument.drawing+xml"),
    ]);
    let mut files: Vec<(&str, Vec<u8>)> = vec![("[Content_Types].xml", ct.into_bytes())];
    files.extend(workbook_parts(true, ""));
    files.push(("xl/drawings/drawing1.xml", drawing_root.as_bytes().to_vec()));
    files.push(("xl/drawings/_rels/drawing1.xml.rels", drawing_rels.into_bytes()));
    files.push(("xl/media/image1.png", PNG.to_vec()));
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(name, bytes)| (*name, bytes.as_slice())).collect();
    make_zip(&refs)
}

/// Every part of a package, by name, with its bytes.
pub(super) fn parts_of(bytes: &[u8]) -> HashMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a zip package");
    let names: Vec<String> = archive.file_names().map(|n| n.unwrap().into_owned()).collect();
    let mut parts = HashMap::new();
    for name in names {
        let mut data = vec![];
        archive.by_name(&name).expect("a named part").read_to_end(&mut data).expect("readable part");
        parts.insert(name, data);
    }
    parts
}

/// The package with `data` as its part `name`.
pub(super) fn with_part(bytes: &[u8], name: &str, data: &[u8]) -> Vec<u8> {
    let mut parts = parts_of(bytes);
    parts.insert(name.to_string(), data.to_vec());
    let parts: Vec<(&str, &[u8])> = parts.iter().map(|(name, data)| (name.as_str(), data.as_slice())).collect();
    make_zip(&parts)
}

/// The (name, value) pairs of one start tag's attributes.
fn attributes(e: &BytesStart<'_>) -> Vec<(String, String)> {
    e.attributes().flatten().map(|a| (a.key.as_ref().to_string(), a.value.to_string())).collect()
}

/// The prefix of a qualified name, if it has one.
fn prefix_of(name: &str) -> Option<&str> {
    name.split_once(':').map(|(prefix, _)| prefix)
}

/// Panics unless `text` is well-formed XML and every prefix an element or attribute uses is
/// declared on it or on an element around it.
fn assert_well_formed(name: &str, text: &str) {
    let mut reader = Reader::from_str(text);
    // The prefixes each open element declares, innermost last.
    let mut scopes: Vec<Vec<String>> = vec![];
    loop {
        let event = reader.read_event();
        let (start, empty) = match &event {
            Ok(Event::Start(e)) => (Some(e), false),
            Ok(Event::Empty(e)) => (Some(e), true),
            _ => (None, false),
        };
        if let Some(e) = start {
            let attrs = attributes(e);
            let own: Vec<String> = attrs.iter().filter_map(|(k, _)| k.strip_prefix("xmlns:").map(str::to_string)).collect();
            let declared = |p: &str| p == "xml" || p == "xmlns" || own.iter().any(|d| d == p) || scopes.iter().any(|s| s.iter().any(|d| d == p));
            let tag = e.name().as_ref().to_string();
            assert!(prefix_of(&tag).is_none_or(declared), "{name}: <{tag}> uses an undeclared prefix");
            for (key, _) in attrs.iter().filter(|(k, _)| !k.starts_with("xmlns")) {
                if let Some(p) = prefix_of(key) {
                    assert!(declared(p), "{name}: attribute {key} uses an undeclared prefix");
                }
            }
            if !empty {
                scopes.push(own);
            }
        }
        match event {
            Ok(Event::Eof) => break,
            Ok(Event::End(_)) => {
                scopes.pop();
            }
            Err(e) => panic!("{name} is not well-formed XML: {e}"),
            _ => {}
        }
    }
    assert!(scopes.is_empty(), "{name} has an element that never closes");
}

/// The part a relationship target names, from the folder `dir` of the part it belongs to (with a
/// trailing slash, or empty for the package root).
fn resolve(dir: &str, target: &str) -> String {
    if let Some(absolute) = target.strip_prefix('/') {
        return absolute.to_string();
    }
    let mut segments: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    segments.join("/")
}

/// The relationships of a `.rels` part: (id, target, external).
fn relationships(text: &str) -> Vec<(String, String, bool)> {
    start_tags(text)
        .into_iter()
        .filter(|(name, _)| name == "Relationship")
        .filter_map(|(_, attrs)| {
            let value = |key: &str| attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
            Some((value("Id")?, value("Target")?, value("TargetMode").as_deref() == Some("External")))
        })
        .collect()
}

/// Every start tag of a part (empty elements too): its qualified name and its attributes.
fn start_tags(text: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut reader = Reader::from_str(text);
    let mut out = vec![];
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) => out.push((e.name().as_ref().to_string(), attributes(&e))),
            _ => {}
        }
    }
    out
}

/// The relationship ids a part refers to: the values of its attributes in the relationships
/// namespace, through the prefixes the part binds to that namespace.
fn references(text: &str) -> Vec<String> {
    let tags = start_tags(text);
    let prefixes: Vec<&str> = tags
        .iter()
        .flat_map(|(_, attrs)| attrs.iter())
        .filter(|(k, v)| v == REL_NS && k.starts_with("xmlns:"))
        .map(|(k, _)| &k["xmlns:".len()..])
        .collect();
    tags.iter()
        .flat_map(|(_, attrs)| attrs.iter())
        .filter(|(k, _)| prefix_of(k).is_some_and(|p| prefixes.contains(&p)))
        .map(|(_, v)| v.clone())
        .collect()
}

/// Asserts that a saved package holds up: see the module's rules. Every part of the package is
/// checked, so the parts a test does not look at are checked too.
pub(super) fn assert_consistent(bytes: &[u8]) {
    let parts = parts_of(bytes);
    for (name, data) in &parts {
        if name.ends_with(".xml") || name.ends_with(".rels") {
            let text = std::str::from_utf8(data).unwrap_or_else(|_| panic!("{name} is not UTF-8"));
            assert_well_formed(name, text);
        }
    }

    // Each relationships part: the ids it declares by part, and its targets must exist.
    let mut ids_of: HashMap<String, HashSet<String>> = HashMap::new();
    for (name, data) in &parts {
        let Some((base, file)) = name.rsplit_once("_rels/") else { continue };
        if !file.ends_with(".rels") {
            continue;
        }
        let source = format!("{base}{}", file.strip_suffix(".rels").unwrap_or(file));
        let text = std::str::from_utf8(data).unwrap_or("");
        let mut ids = HashSet::new();
        for (id, target, external) in relationships(text) {
            ids.insert(id.clone());
            if external {
                continue;
            }
            let target_part = resolve(base, &target);
            assert!(parts.contains_key(&target_part), "{name}: relationship {id} names {target_part}, which the package does not have");
        }
        ids_of.insert(source, ids);
    }

    // Each part: the relationship ids it refers to must be its own, and a blip's image must be
    // qualified (`r:embed`), not an attribute of no namespace.
    for (name, data) in &parts {
        if !name.ends_with(".xml") {
            continue;
        }
        let text = std::str::from_utf8(data).unwrap_or("");
        let own = ids_of.get(name).cloned().unwrap_or_default();
        for id in references(text) {
            assert!(own.contains(&id), "{name} refers to relationship {id}, which the part does not have");
        }
        for (tag, attrs) in start_tags(text) {
            if tag.rsplit(':').next() == Some("blip") {
                for (key, _) in &attrs {
                    assert!(!(key == "embed" || key == "link"), "{name}: <{tag}> has an unqualified {key} attribute");
                }
            }
        }
    }

    // Content types: every override names a part, and every part has a content type.
    let types = std::str::from_utf8(&parts["[Content_Types].xml"]).unwrap_or("");
    let mut overrides = HashSet::new();
    let mut defaults = HashSet::new();
    for (tag, attrs) in start_tags(types) {
        let value = |key: &str| attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
        match tag.as_str() {
            "Override" => {
                overrides.insert(value("PartName").unwrap_or_default().trim_start_matches('/').to_string());
            }
            "Default" => {
                defaults.insert(value("Extension").unwrap_or_default().to_ascii_lowercase());
            }
            _ => {}
        }
    }
    for part in &overrides {
        assert!(parts.contains_key(part), "a content type override names {part}, which the package does not have");
    }
    for name in parts.keys().filter(|n| n.as_str() != "[Content_Types].xml") {
        let extension = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
        assert!(overrides.contains(name) || defaults.contains(&extension), "{name} has no content type");
    }

    // The objects of each drawing have their own ids (0 is the placeholder some objects use).
    for (name, data) in &parts {
        if !(name.starts_with("xl/drawings/") && name.ends_with(".xml")) {
            continue;
        }
        let text = std::str::from_utf8(data).unwrap_or("");
        let ids: Vec<String> = start_tags(text)
            .into_iter()
            .filter(|(tag, _)| tag.rsplit(':').next() == Some("cNvPr"))
            .filter_map(|(_, attrs)| attrs.into_iter().find(|(k, _)| k == "id").map(|(_, v)| v))
            .filter(|id| id != "0")
            .collect();
        let unique: HashSet<&String> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len(), "{name} repeats an object id: {ids:?}");
    }
}

/// A picture fill of the theme is saved as a colour fill, with a warning, and the saved package is
/// consistent: no relationship of the theme is left to dangle.
#[test]
fn picture_fill_of_the_theme_is_saved_as_a_colour_fill_with_a_warning() {
    let (wb, report) = read_xlsx(&theme_package(PICTURE_THEME)).unwrap();
    assert!(report.warnings.iter().any(|w| w.contains("picture fill")), "{:?}", report.warnings);
    let saved = write_xlsx(&wb).unwrap();
    assert_consistent(&saved);
}

/// A drawing whose namespace declaration holds a double quote inside single quotes is saved as a
/// well-formed part: the picture is kept with its own XML, which takes that declaration.
#[test]
fn raw_double_quote_in_a_single_quoted_declaration_keeps_the_drawing_well_formed() {
    let root = format!(
        r#"<?xml version="1.0"?><xdr:wsDr xmlns:xdr="{XDR}" xmlns:a="{DML}" xmlns:r="{REL_NS}" xmlns:q='urn:a"b'><xdr:twoCellAnchor><xdr:from><xdr:col>1</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>4</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:pic><xdr:nvPicPr><xdr:cNvPr id="2" name="Picture 1"/><xdr:cNvPicPr><a:picLocks noChangeAspect="1"/></xdr:cNvPicPr></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId1"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic><xdr:clientData/></xdr:twoCellAnchor></xdr:wsDr>"#
    );
    let saved = write_xlsx(&read_xlsx(&drawing_package(&root)).unwrap().0).unwrap();
    assert_consistent(&saved);
}

/// A package of the given text parts, each with its content type by extension. For the tests of
/// the checks below, which need a package that is wrong in one way.
fn text_package(parts: &[(&str, &str)]) -> Vec<u8> {
    let ct = content_types(&[]);
    let mut files: Vec<(&str, &[u8])> = vec![("[Content_Types].xml", ct.as_bytes())];
    files.extend(parts.iter().map(|(name, text)| (*name, text.as_bytes())));
    make_zip(&files)
}

/// The check itself: a part that refers to a relationship its own part does not have fails it.
#[test]
#[should_panic(expected = "rId9")]
fn check_fails_on_a_reference_without_its_relationship() {
    let sheet = format!(r#"<worksheet xmlns="{SHEET_NS}" xmlns:r="{REL_NS}"><drawing r:id="rId9"/></worksheet>"#);
    assert_consistent(&text_package(&[("xl/worksheets/sheet1.xml", &sheet)]));
}

/// The check itself: a relationship whose target is not in the package fails it.
#[test]
#[should_panic(expected = "names xl/missing.xml")]
fn check_fails_on_a_relationship_to_a_missing_part() {
    let rels = format!(
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL_NS}/officeDocument" Target="xl/missing.xml"/></Relationships>"#
    );
    assert_consistent(&text_package(&[("_rels/.rels", &rels)]));
}

/// The check itself: a prefix no declaration binds fails it.
#[test]
#[should_panic(expected = "undeclared prefix")]
fn check_fails_on_an_undeclared_prefix() {
    assert_consistent(&text_package(&[("xl/worksheets/sheet1.xml", r#"<worksheet><x:y/></worksheet>"#)]));
}

/// The check itself: a part without a content type fails it.
#[test]
#[should_panic(expected = "has no content type")]
fn check_fails_on_a_part_without_a_content_type() {
    assert_consistent(&text_package(&[("xl/data.bin", "bytes")]));
}
