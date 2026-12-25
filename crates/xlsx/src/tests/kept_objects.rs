//! Drawing objects GridCraft cannot edit are kept: a group, a SmartArt diagram, an embedded object
//! and a linked picture. Each is read with its XML and the parts it reaches, shown as its pieces,
//! and saved again with the parts of the drawing. These tests build the packages here, so every
//! part they check is known, and they compare the saved XML with the source (`drawing/kept.rs`).

use std::collections::HashMap;
use std::io::Read;

use gridcraft_model::{Color, Image, KeptBody, KeptKind, ObjKind, ObjRef, Sheet};

use super::drawing_keep::{attr_value, close, masked_geometry, middle_and_size, normalized, number_of, part, sheet_mut, targets};
use super::{ROOT_RELS, make_zip};
use crate::xml;
use crate::{read_xlsx, write_xlsx};

const NS: &str = r#"xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const DGM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";
const CT_SHEET: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const EMU_PER_PX: f64 = 9525.0;
/// A PNG: its signature, then bytes that stand for the rest of the image.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nimage bytes";
/// The embedded worksheet of the OLE object.
const EMBEDDED: &[u8] = b"embedded workbook";

/// A group turned 30 degrees: a picture (rId1), and a nested group holding a caption. The child
/// space of each group is its own box, so the pieces are placed through the groups above them.
const GROUP: &str = r#"<xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="10" name="Group 9" descr="Badge"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr><xdr:grpSpPr><a:xfrm rot="1800000"><a:off x="190500" y="190500"/><a:ext cx="1905000" cy="952500"/><a:chOff x="0" y="0"/><a:chExt cx="1905000" cy="952500"/></a:xfrm></xdr:grpSpPr><xdr:pic><xdr:nvPicPr><xdr:cNvPr id="11" name="Picture 10" descr="Seal"/><xdr:cNvPicPr><a:picLocks noChangeAspect="1"/></xdr:cNvPicPr></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId1"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic><xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="12" name="Group 11"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr><xdr:grpSpPr><a:xfrm><a:off x="952500" y="0"/><a:ext cx="952500" cy="952500"/><a:chOff x="952500" y="0"/><a:chExt cx="952500" cy="952500"/></a:xfrm></xdr:grpSpPr><xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="13" name="Caption 12"/><xdr:cNvSpPr txBox="1"/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="952500" y="0"/><a:ext cx="952500" cy="476250"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></xdr:spPr><xdr:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>Seal</a:t></a:r></a:p></xdr:txBody></xdr:sp></xdr:grpSp></xdr:grpSp>"#;

/// A SmartArt diagram whose parts are the data, layout, style and colour parts (rId3 to rId6).
const SMARTART: &str = r#"<xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="20" name="Diagram 19" descr="Process"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="2857500" cy="952500"/></xdr:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/diagram"><dgm:relIds xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" r:dm="rId3" r:lo="rId4" r:qs="rId5" r:cs="rId6"/></a:graphicData></a:graphic></xdr:graphicFrame>"#;

/// An embedded worksheet (rId8) shown by its fallback picture (rId9), as Excel writes it.
const OLE: &str = r#"<xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="30" name="Object 29"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="1905000" cy="952500"/></xdr:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/presentationml/2006/ole"><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice xmlns:v="urn:schemas-microsoft-com:vml" Requires="v"><p:oleObj xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" spid="_x0000_s1025" name="Worksheet" r:id="rId8" imgW="1905000" imgH="952500" progId="Excel.Sheet.12"><p:embed/></p:oleObj></mc:Choice><mc:Fallback><p:oleObj xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" name="Worksheet" r:id="rId8" imgW="1905000" imgH="952500" progId="Excel.Sheet.12"><p:embed/><p:pic><p:nvPicPr><p:cNvPr id="0" name=""/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId9"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1905000" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic></p:oleObj></mc:Fallback></mc:AlternateContent></a:graphicData></a:graphic></xdr:graphicFrame>"#;

/// A picture linked to a file outside the package (rId10).
const LINKED: &str = r#"<xdr:pic><xdr:nvPicPr><xdr:cNvPr id="40" name="Linked 39" descr="Seal file"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:link="rId10"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic>"#;

const LINK_TARGET: &str = "file:///C:/Pictures/Seal.png";
const LAYOUT: &str = r#"<dgm:layoutDef xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" uniqueId="urn:microsoft.com/office/officeart/2005/8/layout/process1"/>"#;
const STYLE: &str = r#"<dgm:styleDef xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" uniqueId="urn:microsoft.com/office/officeart/2005/8/quickstyle/simple1"/>"#;
const COLORS: &str = r#"<dgm:colorsDef xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" uniqueId="urn:microsoft.com/office/officeart/2005/8/colors/accent1_2"/>"#;

/// The drawing part of the SmartArt: one rounded rectangle, in the frame's own coordinates.
const DIAGRAM_DRAWING: &str = r#"<dsp:drawing xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dsp:spTree><dsp:nvGrpSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvGrpSpPr/></dsp:nvGrpSpPr><dsp:grpSpPr/><dsp:sp modelId="1"><dsp:nvSpPr><dsp:cNvPr id="0" name=""/><dsp:cNvSpPr/></dsp:nvSpPr><dsp:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="952500"/></a:xfrm><a:prstGeom prst="roundRect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="4472C4"/></a:solidFill></dsp:spPr><dsp:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>Step 1</a:t></a:r></a:p></dsp:txBody></dsp:sp></dsp:spTree></dsp:drawing>"#;

/// The kinds of the kept objects, in the order of the drawing.
const KINDS: [KeptKind; 4] = [KeptKind::Group, KeptKind::Diagram, KeptKind::Embedded, KeptKind::LinkedPicture];

/// The XML of each kept object: its element name and which of the elements of that name it is (the
/// group's own picture is the first `xdr:pic`, the linked picture the second).
const ELEMENTS: [(&str, usize); 4] = [("xdr:grpSp", 0), ("xdr:graphicFrame", 0), ("xdr:graphicFrame", 1), ("xdr:pic", 1)];

/// A two-cell anchor from (`col`, `row`) to three columns and rows further on, around `object`.
fn at(col: u32, row: u32, object: &str) -> String {
    format!(
        r#"<xdr:twoCellAnchor><xdr:from><xdr:col>{col}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{row}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from><xdr:to><xdr:col>{}</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to>{object}<xdr:clientData/></xdr:twoCellAnchor>"#,
        col + 2,
        row + 3
    )
}

/// A `.rels` part of relationships (id, type, target), external ones marked.
fn rels_part(items: &[(&str, String, &str, bool)]) -> String {
    let body: String = items
        .iter()
        .map(|(id, kind, target, external)| {
            let mode = if *external { r#" TargetMode="External""# } else { "" };
            format!(r#"<Relationship Id="{id}" Type="{kind}" Target="{target}"{mode}/>"#)
        })
        .collect();
    format!(r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{body}</Relationships>"#)
}

/// The relationships of the drawing: the group's picture (rId1), the SmartArt's data, layout,
/// style and colour parts (rId3 to rId6) and its drawing part (rId7, only with `diagram_drawing`),
/// the embedded worksheet (rId8) and its fallback picture (rId9), and the linked picture (rId10).
fn drawing_rels(diagram_drawing: bool) -> String {
    let mut items = vec![
        ("rId1", format!("{REL}/image"), "../media/image1.png", false),
        ("rId3", format!("{REL}/diagramData"), "../diagrams/data1.xml", false),
        ("rId4", format!("{REL}/diagramLayout"), "../diagrams/layout1.xml", false),
        ("rId5", format!("{REL}/diagramQuickStyle"), "../diagrams/quickStyle1.xml", false),
        ("rId6", format!("{REL}/diagramColors"), "../diagrams/colors1.xml", false),
    ];
    if diagram_drawing {
        items.push(("rId7", "http://schemas.microsoft.com/office/2007/relationships/diagramDrawing".to_string(), "../diagrams/drawing1.xml", false));
    }
    items.extend([
        ("rId8", format!("{REL}/package"), "../embeddings/Microsoft_Excel_Worksheet1.xlsx", false),
        ("rId9", format!("{REL}/image"), "../media/image2.png", false),
        ("rId10", format!("{REL}/image"), LINK_TARGET, true),
    ]);
    rels_part(&items)
}

/// The data part of the SmartArt. With `drawing` (a relationship id of the drawing part), the part
/// names the drawing its shapes are in, as Excel writes it.
fn data_part(drawing: Option<&str>) -> String {
    let ext = drawing.map_or(String::new(), |id| {
        format!(
            r#"<dgm:extLst><a:ext uri="http://schemas.microsoft.com/office/drawing/2008/diagram"><dsp:dataModelExt xmlns:dsp="http://schemas.microsoft.com/office/drawing/2008/diagram" relId="{id}" minVer="{DGM}"/></a:ext></dgm:extLst>"#
        )
    });
    format!(
        r#"<dgm:dataModel xmlns:dgm="{DGM}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="{REL}"><dgm:ptLst><dgm:pt modelId="0" type="doc"/><dgm:pt modelId="1"><dgm:prSet/><dgm:spPr/><dgm:t><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>Step 1</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst><dgm:cxnLst/><dgm:bg/><dgm:whole/>{ext}</dgm:dataModel>"#
    )
}

/// The parts the kept objects reach, as the package holds them.
fn parts(diagram_drawing: bool) -> Vec<(&'static str, Vec<u8>)> {
    let mut out = vec![
        ("xl/media/image1.png", PNG.to_vec()),
        ("xl/media/image2.png", PNG.to_vec()),
        ("xl/embeddings/Microsoft_Excel_Worksheet1.xlsx", EMBEDDED.to_vec()),
        ("xl/diagrams/data1.xml", data_part(diagram_drawing.then_some("rId7")).into_bytes()),
        ("xl/diagrams/layout1.xml", LAYOUT.as_bytes().to_vec()),
        ("xl/diagrams/quickStyle1.xml", STYLE.as_bytes().to_vec()),
        ("xl/diagrams/colors1.xml", COLORS.as_bytes().to_vec()),
    ];
    if diagram_drawing {
        out.push(("xl/diagrams/drawing1.xml", DIAGRAM_DRAWING.as_bytes().to_vec()));
    }
    out
}

/// The content types of the parts that are not XML of a known kind.
fn content_types(diagram_drawing: bool) -> Vec<(&'static str, &'static str)> {
    let mut out = vec![
        ("xl/embeddings/Microsoft_Excel_Worksheet1.xlsx", CT_SHEET),
        ("xl/diagrams/data1.xml", "application/vnd.openxmlformats-officedocument.drawingml.diagramData+xml"),
        ("xl/diagrams/layout1.xml", "application/vnd.openxmlformats-officedocument.drawingml.diagramLayout+xml"),
        ("xl/diagrams/quickStyle1.xml", "application/vnd.openxmlformats-officedocument.drawingml.diagramStyle+xml"),
        ("xl/diagrams/colors1.xml", "application/vnd.openxmlformats-officedocument.drawingml.diagramColors+xml"),
    ];
    if diagram_drawing {
        out.push(("xl/diagrams/drawing1.xml", "application/vnd.ms-office.drawingml.diagramDrawing+xml"));
    }
    out
}

/// A one-sheet package whose drawing part holds `drawing` (anchored objects), with the
/// relationships `drawing_rels` and the extra `parts`, typed by `types`.
fn package(drawing: &str, drawing_rels: &str, parts: Vec<(&str, Vec<u8>)>, types: Vec<(&str, &str)>) -> Vec<u8> {
    let mut overrides = String::from(
        r#"<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/drawings/drawing1.xml" ContentType="application/vnd.openxmlformats-officedocument.drawing+xml"/>"#,
    );
    overrides.extend(types.iter().map(|(name, kind)| format!(r#"<Override PartName="/{name}" ContentType="{kind}"/>"#)));
    let ct = format!(
        r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="png" ContentType="image/png"/>{overrides}</Types>"#
    );
    let wb = format!(
        r#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="{REL}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    let wb_rels = format!(
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#
    );
    let sheet = format!(
        r#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="{REL}"><sheetData/><drawing r:id="rId1"/></worksheet>"#
    );
    let sheet_rels = format!(
        r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/drawing" Target="../drawings/drawing1.xml"/></Relationships>"#
    );
    let drawing_xml = format!(r#"<?xml version="1.0"?><xdr:wsDr {NS}>{drawing}</xdr:wsDr>"#);
    let mut files: Vec<(&str, Vec<u8>)> = vec![
        ("[Content_Types].xml", ct.into_bytes()),
        ("_rels/.rels", ROOT_RELS.as_bytes().to_vec()),
        ("xl/workbook.xml", wb.into_bytes()),
        ("xl/_rels/workbook.xml.rels", wb_rels.into_bytes()),
        ("xl/worksheets/sheet1.xml", sheet.into_bytes()),
        ("xl/worksheets/_rels/sheet1.xml.rels", sheet_rels.into_bytes()),
        ("xl/drawings/drawing1.xml", drawing_xml.into_bytes()),
        ("xl/drawings/_rels/drawing1.xml.rels", drawing_rels.as_bytes().to_vec()),
    ];
    files.extend(parts);
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(name, bytes)| (*name, bytes.as_slice())).collect();
    make_zip(&refs)
}

/// The package of every kept kind: a group, a SmartArt, an embedded object and a linked picture.
fn kept_package() -> Vec<u8> {
    let drawing = [at(1, 1, GROUP), at(4, 1, SMARTART), at(7, 1, OLE), at(1, 6, LINKED)].concat();
    package(&drawing, &drawing_rels(true), parts(true), content_types(true))
}

/// The positions of the opening tags named `name` (`<name>` or `<name attr…>`, not `<name…Pr>`).
fn open_tags(xml: &str, name: &str) -> Vec<usize> {
    let prefix = format!("<{name}");
    xml.match_indices(&prefix).filter(|(i, _)| matches!(xml[i + prefix.len()..].chars().next(), Some(' ' | '>' | '/'))).map(|(i, _)| i).collect()
}

/// The element of `xml` that is the `nth` element named `name`, through its matching end tag
/// (nested elements of the same name are counted).
fn element_at(xml: &str, name: &str, nth: usize) -> String {
    let opens = open_tags(xml, name);
    let start = *opens.get(nth).unwrap_or_else(|| panic!("no {nth}th {name} in {xml}"));
    let close = format!("</{name}>");
    let mut events: Vec<(usize, bool)> = opens.iter().filter(|&&o| o >= start).map(|&o| (o, true)).collect();
    events.extend(xml.match_indices(&close).map(|(c, _)| c).filter(|&c| c >= start).map(|c| (c, false)));
    events.sort_unstable();
    let mut depth = 0i64;
    for (pos, opens_here) in events {
        depth += if opens_here { 1 } else { -1 };
        if depth == 0 {
            return xml[start..pos + close.len()].to_string();
        }
    }
    panic!("unbalanced {name} in {xml}")
}

/// The parts of a saved or read file whose names start with `dir`, with their bytes. Part names
/// are not compared: a kept part takes a fresh name when its own is taken (see `claim`).
fn parts_in(bytes: &[u8], dir: &str) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let names: Vec<String> = archive.file_names().map(|n| n.unwrap().into_owned()).filter(|n| n.starts_with(dir)).collect();
    names
        .into_iter()
        .map(|n| {
            let mut out = vec![];
            archive.by_name(&n).unwrap().read_to_end(&mut out).unwrap();
            (n, out)
        })
        .collect()
}

/// The relationship types of a `.rels` part, by id: the last part of each type's address, so that
/// the same relationship compares equal whatever its target's name is.
fn types_of(rels_xml: &str) -> HashMap<String, String> {
    let root = xml::parse(rels_xml.as_bytes()).unwrap();
    root.children
        .iter()
        .filter(|c| c.name == "Relationship")
        .filter_map(|r| Some((r.attr("Id")?.to_string(), r.attr("Type")?.rsplit('/').next()?.to_string())))
        .collect()
}

/// The kept objects of a sheet, by kind, in order.
fn kinds_of(sheet: &Sheet) -> Vec<KeptKind> {
    sheet.kept_objects.iter().map(|k| k.kind).collect()
}

/// The XML of kept element `index` of a file's drawing, with its relationship ids replaced by the
/// types of the relationships, so the same element compares equal across a save.
fn element_of(file: &[u8], index: usize) -> String {
    let (name, nth) = ELEMENTS[index];
    element_named(file, name, nth)
}

/// The XML of the `nth` element named `name` of a file's drawing, normalized as [`element_of`].
fn element_named(file: &[u8], name: &str, nth: usize) -> String {
    let xml = part(file, "xl/drawings/drawing1.xml");
    let types = types_of(&part(file, "xl/drawings/_rels/drawing1.xml.rels"));
    normalized(&element_at(&xml, name, nth), &types)
}

#[test]
fn group_is_read_as_a_kept_object_with_its_pieces_in_its_box() {
    let wb = read_xlsx(&kept_package()).unwrap().0;
    let sheet = &wb.sheets[0];
    assert_eq!(kinds_of(sheet), KINDS.to_vec());
    let group = &sheet.kept_objects[0];
    assert_eq!((group.name.as_str(), group.alt.as_str()), ("Group 9", "Badge"));
    // The picture and the caption, in drawing order; both carry the group's 30 degree turn.
    assert_eq!(group.drawing.len(), 2, "{:?}", group.drawing);
    let picture = &group.drawing[0];
    let KeptBody::Picture(pic) = &picture.body else { panic!("the first piece is a picture") };
    assert_eq!(pic.mime, "image/png");
    assert_eq!(&pic.data[..], PNG);
    assert!((picture.rotation - 30.0).abs() < 1e-3, "the group's turn reaches its pieces: {}", picture.rotation);
    // The picture is half the group's width and all of its height, as fractions of the box.
    assert!((picture.rect[2] - 0.5).abs() < 1e-4 && (picture.rect[3] - 1.0).abs() < 1e-4, "{:?}", picture.rect);
    assert!(matches!(group.drawing[1].body, KeptBody::Shape(_)), "the caption is a shape");
    assert!(group.drawing.iter().all(|p| p.rect.iter().all(|v| v.is_finite())));
}

#[test]
fn smartart_is_read_with_its_drawing_shapes_and_the_embedded_fallback_picture() {
    let wb = read_xlsx(&kept_package()).unwrap().0;
    let sheet = &wb.sheets[0];
    // The SmartArt's shapes are in the frame's box: one rounded rectangle.
    let diagram = &sheet.kept_objects[1];
    assert_eq!(diagram.drawing.len(), 1, "{:?}", diagram.drawing);
    assert!(matches!(diagram.drawing[0].body, KeptBody::Shape(_)));
    // The OLE object is shown by its fallback picture, which fills the box.
    let ole = &sheet.kept_objects[2];
    assert_eq!(ole.drawing.len(), 1, "{:?}", ole.drawing);
    let KeptBody::Picture(pic) = &ole.drawing[0].body else { panic!("the fallback is a picture") };
    assert_eq!(pic.mime, "image/png");
    assert_eq!(ole.drawing[0].rect, [0.0, 0.0, 1.0, 1.0]);
    // The linked picture has no bytes in the file, so there is nothing to show.
    assert!(sheet.kept_objects[3].drawing.is_empty());
}

#[test]
fn untouched_kept_objects_are_saved_as_they_were_read() {
    let bytes = kept_package();
    let saved = write_xlsx(&read_xlsx(&bytes).unwrap().0).unwrap();
    super::package_check::assert_consistent(&saved);
    for (index, kind) in KINDS.iter().enumerate() {
        assert_eq!(element_of(&saved, index), element_of(&bytes, index), "{kind:?} is saved as it was read");
    }
    // The SmartArt's data part names the drawing relationship the saved drawing gives it.
    let diagrams = parts_in(&saved, "xl/diagrams/");
    let data = diagrams.iter().find(|(_, b)| String::from_utf8_lossy(b).contains("<dgm:dataModel")).expect("the data part is saved");
    let text = String::from_utf8(data.1.clone()).unwrap();
    let drawing_id = attr_value(&text, " relId=\"").expect("the data part names its drawing");
    let types = types_of(&part(&saved, "xl/drawings/_rels/drawing1.xml.rels"));
    assert_eq!(types.get(drawing_id).map(String::as_str), Some("diagramDrawing"), "the data part's relId is the drawing");
    // Every part the kept objects reach is written, with its bytes.
    assert_eq!(diagrams.len(), 5, "data, layout, style, colours and drawing: {diagrams:?}");
    assert!(diagrams.iter().any(|(_, b)| b == LAYOUT.as_bytes()), "the layout part is saved as it was read");
    let pictures = parts_in(&saved, "xl/media/");
    assert_eq!(pictures.len(), 2, "the group's and the fallback picture: {pictures:?}");
    assert!(pictures.iter().all(|(_, b)| b == PNG));
    let embedded = parts_in(&saved, "xl/embeddings/");
    assert_eq!(embedded.len(), 1);
    assert_eq!(embedded[0].1, EMBEDDED, "the embedded worksheet is saved as it was read");
    // The linked picture keeps its external target, marked external.
    let rels = part(&saved, "xl/drawings/_rels/drawing1.xml.rels");
    assert!(rels.contains(LINK_TARGET) && rels.contains(r#"TargetMode="External""#), "{rels}");
}

#[test]
fn kept_object_ids_are_unique_and_the_relationships_resolve() {
    let saved = write_xlsx(&read_xlsx(&kept_package()).unwrap().0).unwrap();
    super::package_check::assert_consistent(&saved);
    let xml = part(&saved, "xl/drawings/drawing1.xml");
    let ids: Vec<&str> = xml.match_indices(" id=\"").filter_map(|(i, _)| attr_value(&xml[i..], " id=\"")).collect();
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "cNvPr ids are unique in the drawing: {ids:?}");
    let rels = targets(&part(&saved, "xl/drawings/_rels/drawing1.xml.rels"));
    for key in [" r:embed=\"", " r:id=\"", " r:link=\"", " r:dm=\"", " r:lo=\"", " r:qs=\"", " r:cs=\""] {
        for (i, _) in xml.match_indices(key) {
            let id = attr_value(&xml[i..], key).unwrap_or("");
            assert!(rels.contains_key(id), "{key}{id} names a relationship of the saved drawing");
        }
    }
}

#[test]
fn moved_kept_objects_keep_their_xml_at_the_new_place() {
    let bytes = kept_package();
    let mut wb = read_xlsx(&bytes).unwrap().0;
    // A row inserted above every object: each anchor moves two rows down.
    for anchor in sheet_mut(&mut wb).object_anchors_mut() {
        anchor.cell.row += 2;
    }
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    let sheet = &wb.sheets[0];
    for (index, object) in sheet.kept_objects.iter().enumerate() {
        let source = element_of(&bytes, index);
        let after = element_of(&saved, index);
        assert_eq!(masked_geometry(&after), masked_geometry(&source), "{:?} keeps everything but its place", KINDS[index]);
        // Its first offset is its own place: the anchor's cell and offset, in EMU.
        let top = (sheet.row_top(object.anchor.cell.row) + f64::from(object.anchor.dy)) * EMU_PER_PX;
        assert_eq!(number_of(&after, " y=\""), top.round() as i64, "{:?} is at its new row", KINDS[index]);
    }
}

#[test]
fn resized_group_takes_its_new_size_and_keeps_its_pieces() {
    let bytes = kept_package();
    let mut wb = read_xlsx(&bytes).unwrap().0;
    sheet_mut(&mut wb).kept_objects[0].anchor.width *= 2.0;
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    let group = element_of(&saved, 0);
    let width = (f64::from(wb.sheets[0].kept_objects[0].anchor.width) * EMU_PER_PX).round() as i64;
    // The group's own size is its first extent; its child space and its pieces are as read.
    assert_eq!(number_of(&group, " cx=\""), width, "the group's new width");
    assert!(group.contains(r#"<a:chExt cx="1905000" cy="952500"/>"#), "the child space is as read: {group}");
    assert!(group.contains(r#"<a:ext cx="952500" cy="952500"/>"#), "the picture keeps its size: {group}");
}

#[test]
fn deleted_kept_objects_take_their_parts_with_them() {
    let bytes = kept_package();
    let mut wb = read_xlsx(&bytes).unwrap().0;
    sheet_mut(&mut wb).kept_objects.retain(|k| k.kind != KeptKind::Diagram);
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    assert!(parts_in(&saved, "xl/diagrams/").is_empty(), "the SmartArt's parts went with it");
    assert_eq!(parts_in(&saved, "xl/media/").len(), 2, "the group's and the OLE object's pictures stay");
    assert_eq!(parts_in(&saved, "xl/embeddings/").len(), 1, "the embedded worksheet stays");
    let xml = part(&saved, "xl/drawings/drawing1.xml");
    assert_eq!(xml.matches("<xdr:graphicFrame ").count(), 1, "only the OLE object's frame is left");
    assert_eq!(element_of(&saved, 0), element_of(&bytes, 0), "the group is saved as it was read");

    // Deleting the group takes its picture with it; the OLE object's fallback picture stays.
    sheet_mut(&mut wb).kept_objects.retain(|k| k.kind != KeptKind::Group);
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    let pictures = parts_in(&saved, "xl/media/");
    assert_eq!(pictures.len(), 1, "only the OLE object's picture is left: {pictures:?}");
    assert_eq!(pictures[0].1, PNG);
    assert!(!part(&saved, "xl/drawings/drawing1.xml").contains("<xdr:grpSp"));
}

#[test]
fn smartart_without_a_drawing_part_is_kept_with_its_parts() {
    // The data part names no drawing: the diagram has no shapes of its own, and its parts are kept.
    let rels = drawing_rels(false);
    let mut parts = parts(false);
    for (name, bytes) in parts.iter_mut() {
        if *name == "xl/diagrams/data1.xml" {
            *bytes = data_part(None).into_bytes();
        }
    }
    let drawing = [at(1, 1, GROUP), at(4, 1, SMARTART), at(7, 1, OLE), at(1, 6, LINKED)].concat();
    let bytes = package(&drawing, &rels, parts, content_types(false));
    let mut wb = read_xlsx(&bytes).unwrap().0;
    let sheet = &wb.sheets[0];
    assert_eq!(kinds_of(sheet), KINDS.to_vec());
    assert!(sheet.kept_objects[1].drawing.is_empty(), "no drawing part, no shapes");
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    assert_eq!(element_of(&saved, 1), element_of(&bytes, 1), "the frame is saved as it was read");
    assert_eq!(parts_in(&saved, "xl/diagrams/").len(), 4, "data, layout, style and colours are kept");
    // Moving it works the same as for the others.
    sheet_mut(&mut wb).kept_objects[1].anchor.cell.row += 3;
    let moved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&moved);
    assert_eq!(masked_geometry(&element_of(&moved, 1)), masked_geometry(&element_of(&bytes, 1)));
}

#[test]
fn ole_object_and_linked_picture_are_saved_with_their_relationships() {
    let bytes = kept_package();
    let mut wb = read_xlsx(&bytes).unwrap().0;
    // Deleting the SmartArt leaves the others as they were.
    sheet_mut(&mut wb).kept_objects.retain(|k| k.kind != KeptKind::Diagram);
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    // Once the SmartArt is gone, the OLE object's frame is the only graphic frame left.
    assert_eq!(element_named(&saved, "xdr:graphicFrame", 0), element_of(&bytes, 2), "the OLE object is saved as it was read");
    assert_eq!(element_of(&saved, 3), element_of(&bytes, 3), "the linked picture is saved as it was read");
}

/// A picture inside `mc:AlternateContent` in an anchor: the Choice (the branch Excel shows) holds
/// the image of `rId20`, the Fallback the image of `rId21`.
const CHOICE_PICTURE: &str = r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main" Requires="a14"><xdr:pic><xdr:nvPicPr><xdr:cNvPr id="50" name="Picture 49" descr="Logo"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId20"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic></mc:Choice><mc:Fallback><xdr:pic><xdr:nvPicPr><xdr:cNvPr id="50" name="Picture 49" descr="Logo"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId21"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic></mc:Fallback></mc:AlternateContent>"#;

/// The picture bytes of each `r:embed` of the saved drawing, in file order, through its relationships.
fn embedded_pictures(bytes: &[u8]) -> Vec<Vec<u8>> {
    let xml = part(bytes, "xl/drawings/drawing1.xml");
    let rels = targets(&part(bytes, "xl/drawings/_rels/drawing1.xml.rels"));
    let media = parts_in(bytes, "xl/media/");
    xml.split("r:embed=\"")
        .skip(1)
        .filter_map(|rest| {
            let target = rels.get(rest.split('"').next()?)?;
            // A part the writer keeps is named by an absolute target, a picture the model writes by a relative one.
            let name = match target.strip_prefix('/') {
                Some(absolute) => absolute.to_string(),
                None => format!("xl/media/{}", target.trim_start_matches("../media/")),
            };
            media.iter().find(|(n, _)| *n == name).map(|(_, b)| b.clone())
        })
        .collect()
}

#[test]
fn picture_in_alternate_content_is_read_from_the_choice_and_both_branches_are_saved() {
    let rels = rels_part(&[
        ("rId20", format!("{REL}/image"), "../media/image1.png", false),
        ("rId21", format!("{REL}/image"), "../media/image2.png", false),
    ]);
    let parts = vec![("xl/media/image1.png", b"CHOICE PNG".to_vec()), ("xl/media/image2.png", b"FALLBACK PNG".to_vec())];
    let bytes = package(&at(1, 1, CHOICE_PICTURE), &rels, parts, vec![]);
    let wb = read_xlsx(&bytes).unwrap().0;
    let images = &wb.sheets[0].images;
    assert_eq!(images.len(), 1);
    assert_eq!(&images[0].data[..], &b"CHOICE PNG"[..], "Excel shows the Choice branch's picture");
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    assert_eq!(embedded_pictures(&saved), vec![b"CHOICE PNG".to_vec(), b"FALLBACK PNG".to_vec()]);
}

/// A group with a shape of its own (red) and a shape inside `mc:AlternateContent` whose Choice is
/// blue and whose Fallback is green: Excel shows the Choice.
const GROUP_WITH_CHOICE: &str = r#"<xdr:grpSp><xdr:nvGrpSpPr><xdr:cNvPr id="60" name="Group 59"/><xdr:cNvGrpSpPr/></xdr:nvGrpSpPr><xdr:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1905000" cy="952500"/><a:chOff x="0" y="0"/><a:chExt cx="1905000" cy="952500"/></a:xfrm></xdr:grpSpPr><xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="61" name="Visible 60"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="952500" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></xdr:spPr></xdr:sp><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main" Requires="a14"><xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="62" name="Choice 61"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="952500" y="0"/><a:ext cx="952500" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="0000FF"/></a:solidFill></xdr:spPr></xdr:sp></mc:Choice><mc:Fallback><xdr:sp macro="" textlink=""><xdr:nvSpPr><xdr:cNvPr id="63" name="Fallback 62"/><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr><a:xfrm><a:off x="952500" y="0"/><a:ext cx="952500" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val="00FF00"/></a:solidFill></xdr:spPr></xdr:sp></mc:Fallback></mc:AlternateContent></xdr:grpSp>"#;

/// The shapes of a group's pieces, by fill.
fn shape_fills(pieces: &[gridcraft_model::KeptPart]) -> Vec<Color> {
    pieces.iter().filter_map(|p| if let KeptBody::Shape(s) = &p.body { Some(s.fill) } else { None }).collect()
}

#[test]
fn shape_in_alternate_content_inside_a_group_is_shown_from_the_choice() {
    let bytes = package(&at(1, 1, GROUP_WITH_CHOICE), &rels_part(&[]), vec![], vec![]);
    let (wb, report) = read_xlsx(&bytes).unwrap();
    let pieces = &wb.sheets[0].kept_objects[0].drawing;
    assert_eq!(shape_fills(pieces), vec![Color::Rgb(0xFF0000), Color::Rgb(0x0000FF)], "{:?}", report.warnings);
}

#[test]
fn frame_inside_a_group_is_left_out_with_a_warning() {
    let group = GROUP_WITH_CHOICE.replace("</xdr:grpSp>", &format!("{SMARTART}</xdr:grpSp>"));
    let bytes = package(&at(1, 1, &group), &rels_part(&[]), vec![], vec![]);
    let (wb, report) = read_xlsx(&bytes).unwrap();
    assert_eq!(shape_fills(&wb.sheets[0].kept_objects[0].drawing).len(), 2);
    assert!(report.warnings.iter().any(|w| w.contains("graphicFrame")), "the left-out frame is reported: {:?}", report.warnings);
}

#[test]
fn group_without_a_transform_is_shown_in_its_anchor_with_a_warning() {
    let transform = r#"<a:xfrm rot="1800000"><a:off x="190500" y="190500"/><a:ext cx="1905000" cy="952500"/><a:chOff x="0" y="0"/><a:chExt cx="1905000" cy="952500"/></a:xfrm>"#;
    assert!(GROUP.contains(transform));
    let group = GROUP.replace(transform, "");
    let bytes = package(&at(1, 1, &group), &drawing_rels(false), parts(false), content_types(false));
    let (wb, report) = read_xlsx(&bytes).unwrap();
    let pieces = &wb.sheets[0].kept_objects[0].drawing;
    assert_eq!(pieces.len(), 2, "the pieces still show: {pieces:?}");
    assert!(pieces.iter().all(|p| p.rect.iter().all(|v| v.is_finite())));
    assert!(report.warnings.iter().any(|w| w.contains("transform")), "{:?}", report.warnings);
}

/// A quarter of a turn puts the left half of a group on top. The object's box is the one of what is seen, and in the file the size
/// beside the turn stays the one of the group that is turned.
#[test]
fn a_group_on_its_side_is_shown_and_saved_where_it_is_seen() {
    let group = GROUP.replace(r#"rot="1800000""#, r#"rot="5400000""#);
    let bytes = package(&at(1, 1, &group), &drawing_rels(false), parts(false), content_types(false));
    let mut wb = read_xlsx(&bytes).unwrap().0;
    let read = wb.sheets[0].kept_objects[0].clone();
    let picture = &read.drawing[0];
    assert_eq!(picture.rotation, 90.0);
    // The group is twice as wide as it is high, and the picture a square of that height.
    for (part, whole) in picture.rect.iter().zip([0.0, 0.0, 1.0, 0.5]) {
        assert!((part - whole).abs() < 1e-4, "{:?}", picture.rect);
    }
    // Moved and made larger, the element says where its own box is now.
    let anchor = &mut sheet_mut(&mut wb).kept_objects[0].anchor;
    anchor.cell.col += 1;
    (anchor.width, anchor.height) = (100.0, 300.0);
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    let again = read_xlsx(&saved).unwrap().0;
    let (sheet, now) = (&again.sheets[0], &again.sheets[0].kept_objects[0]);
    assert!(close(middle_and_size(sheet, &now.anchor), middle_and_size(&wb.sheets[0], &wb.sheets[0].kept_objects[0].anchor)), "{:?}", now.anchor);
    let own = part(&saved, "xl/drawings/drawing1.xml");
    let own = &own[own.find("<a:xfrm rot=").unwrap()..];
    let number = |key: &str| attr_value(own, key).unwrap().parse::<f64>().unwrap() / EMU_PER_PX;
    let (x, y, w, h) = (number(" x=\""), number(" y=\""), number(" cx=\""), number(" cy=\""));
    assert_eq!((w, h), (300.0, 100.0));
    let seen = middle_and_size(sheet, &now.anchor);
    assert!(close([x + w / 2.0, y + h / 2.0, h, w], seen), "{x} {y} beside {seen:?}");
}

/// A picture with a crop (`srcRect`), a turn of 30 degrees and the name `Logo`.
const CROPPED_PICTURE: &str = r#"<xdr:pic><xdr:nvPicPr><xdr:cNvPr id="70" name="Logo" descr="Widget logo"/><xdr:cNvPicPr/></xdr:nvPicPr><xdr:blipFill><a:blip r:embed="rId1"/><a:srcRect l="10000" t="5000" r="10000" b="5000"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:xfrm rot="1800000"><a:off x="0" y="0"/><a:ext cx="952500" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic>"#;

#[test]
fn picture_put_in_a_deleted_pictures_place_does_not_take_its_crop_turn_or_name() {
    let rels = rels_part(&[("rId1", format!("{REL}/image"), "../media/image1.png", false)]);
    let bytes = package(&at(1, 1, CROPPED_PICTURE), &rels, vec![("xl/media/image1.png", PNG.to_vec())], vec![]);
    let mut wb = read_xlsx(&bytes).unwrap().0;
    let old = sheet_mut(&mut wb).images[0].clone();
    assert!(sheet_mut(&mut wb).remove_object(ObjRef::new(ObjKind::Image, old.id)));
    // The id the deleted picture had is the next free one, as the editor hands it out.
    let id = wb.free_object_ids(1)[0];
    assert_eq!(id, old.id);
    sheet_mut(&mut wb).images.push(Image { id, anchor: old.anchor, data: old.data.clone(), mime: old.mime.clone(), alt: old.alt.clone() });
    let saved = write_xlsx(&wb).unwrap();
    super::package_check::assert_consistent(&saved);
    let drawing = part(&saved, "xl/drawings/drawing1.xml");
    assert!(!drawing.contains("srcRect") && !drawing.contains("rot=") && !drawing.contains(r#"name="Logo""#), "{drawing}");
}
