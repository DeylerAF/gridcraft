//! Tables and PivotTables look as their styles say: one of those that every workbook has, or one
//! that came with the workbook.

use std::io::{Cursor, Read, Write};
use std::sync::Arc;

use gridcraft_core::CellRef;
use gridcraft_engine::model::preserved::{PreservedTableStyle, PreservedTableStyleElement, PreservedTableStyles, TablePartFormat};
use gridcraft_engine::model::*;
use gridcraft_engine::table_looks::{CellLook, Dress, gallery, sample, shown_style};
use gridcraft_engine::{Session, io};
use serde_json::{Value as Json, json};

const ROWS: u32 = 6; // header + 5 data rows
const COLS: u32 = 5;

fn session() -> Session {
    let mut s = Session::new();
    s.new_workbook();
    s.execute("range.setValues", json!({"range": "A1", "values": [["a", "b", "c", "d", "e"]]})).unwrap();
    s.execute("insert.table", json!({"range": "A1:E6", "header": true})).unwrap();
    s
}

type Looks = Vec<Vec<CellLook>>;

/// What `style` gives each cell of the table, row by row, after `edit`.
fn looks_with(s: &Session, style: &str, edit: impl Fn(&mut Table)) -> Looks {
    let wb = &s.doc().unwrap().wb;
    let sh = wb.sheet(0).unwrap();
    let mut t = sh.tables[0].clone();
    t.style = format!("TableStyle{style}");
    edit(&mut t);
    let dress = Dress::of_table(wb, sh, &t);
    let look = |r, c| dress.as_ref().map(|d| d.look(&wb.theme, CellRef::new(r, c))).unwrap_or_default();
    (0..ROWS).map(|r| (0..COLS).map(|c| look(r, c)).collect()).collect()
}

fn looks(style: &str) -> Looks {
    looks_with(&session(), style, |_| {})
}

/// The line between a cell and the next one below or to the right, at whichever of the two it is.
fn under(g: &Looks, r: usize, c: usize) -> BorderLine {
    let below = g.get(r + 1).map(|row| row[c].borders.top).unwrap_or_default();
    Some(g[r][c].borders.bottom).filter(|l| !l.is_none()).unwrap_or(below)
}
fn beside(g: &Looks, r: usize, c: usize) -> BorderLine {
    let next = g[r].get(c + 1).map(|l| l.borders.left).unwrap_or_default();
    Some(g[r][c].borders.right).filter(|l| !l.is_none()).unwrap_or(next)
}

fn fill(look: &CellLook) -> Option<Color> {
    look.fill.as_ref().map(|f| f.fg)
}

fn thin(color: Color) -> BorderLine {
    BorderLine { style: BorderStyle::Thin, color }
}

const NONE: BorderLine = BorderLine { style: BorderStyle::None, color: Color::Auto };
const BLACK: Color = Color::Theme(1, 0);
const WHITE: Color = Color::Theme(0, 0);

#[test]
fn each_row_of_the_gallery_has_its_own_look() {
    // The first and the second of each seven: without an accent, and in the same one.
    let names = gallery();
    for n in [0, 1] {
        let set: Vec<&String> = names.iter().skip(n).step_by(7).collect();
        assert_eq!(set.len(), 9);
        let looks: Vec<_> = set.iter().map(|name| looks(name.strip_prefix("TableStyle").unwrap())).collect();
        for (i, a) in looks.iter().enumerate() {
            for (j, b) in looks.iter().enumerate().skip(i + 1) {
                assert_ne!(a, b, "{} and {} look the same", set[i], set[j]);
            }
        }
    }
}

#[test]
fn neutral_bands_are_visibly_grey() {
    let theme = Theme::default();
    for style in ["Light1", "Light15", "Medium1", "Medium8", "Medium15", "Medium22"] {
        let g = looks(style);
        let [red, green, blue] = fill(&g[1][0]).unwrap().resolve(&theme).unwrap();
        assert!(red == green && green == blue && (0x60..0xE0).contains(&red), "{style}: {red:02X}{green:02X}{blue:02X}");
    }
}

#[test]
fn a_line_between_two_cells_is_at_one_of_them() {
    let s = session();
    for name in gallery() {
        let g = looks_with(&s, name.strip_prefix("TableStyle").unwrap(), |t| {
            (t.totals_row, t.banded_cols, t.first_col, t.last_col) = (true, true, true, true);
        });
        for (r, row) in g.iter().enumerate() {
            for (c, look) in row.iter().enumerate() {
                let below = g.get(r + 1).map(|row| row[c].borders.top).unwrap_or_default();
                let next = row.get(c + 1).map(|l| l.borders.left).unwrap_or_default();
                assert!(look.borders.bottom.is_none() || below.is_none(), "{name}, under row {r}, column {c}");
                assert!(look.borders.right.is_none() || next.is_none(), "{name}, beside row {r}, column {c}");
            }
        }
    }
}

#[test]
fn of_two_lines_the_heavier_is_drawn_and_then_the_darker() {
    // Every row of Light 15 has a thin line, and its header a heavier one below.
    let g = looks("Light15");
    assert_eq!(under(&g, 0, 2).style, BorderStyle::Medium);
    assert_eq!(under(&g, 1, 2), thin(BLACK));
    assert_eq!(beside(&g, 2, 1), thin(BLACK));
    // Medium 9 has white lines between its cells, and a heavier one under its header.
    let g = looks("Medium9");
    assert_eq!((under(&g, 0, 1).color, under(&g, 2, 1)), (WHITE, thin(WHITE)));
    assert!(under(&g, 0, 1).style.width() > under(&g, 2, 1).style.width());
    assert_eq!(g[3][0].borders.left, NONE, "no frame");
}

#[test]
fn a_frame_is_around_the_table_and_not_in_it() {
    let g = looks("Medium2");
    let line = thin(Color::Theme(4, 400));
    for c in 0..COLS as usize {
        assert_eq!((g[0][c].borders.top, under(&g, 5, c)), (line, line));
    }
    for (r, row) in g.iter().enumerate() {
        assert_eq!((row[0].borders.left, row[4].borders.right), (line, line), "row {r}, the header too");
        assert_eq!(beside(&g, r, 1), NONE, "no inner vertical");
    }
    assert_eq!(under(&g, 2, 2), line, "a line between the rows");
    assert_eq!((fill(&g[0][0]), g[0][0].font), (Some(Color::Theme(4, 0)), Some(WHITE)));
    assert_eq!((fill(&g[1][2]), fill(&g[2][2])), (Some(Color::Theme(4, 800)), None));
}

#[test]
fn dark_styles_have_light_letters_and_pairs_of_accents() {
    let g = looks("Dark2");
    assert_eq!((fill(&g[0][0]), g[0][0].font), (Some(BLACK), Some(WHITE)));
    assert_eq!((fill(&g[1][0]), fill(&g[2][0])), (Some(Color::Theme(4, -250)), Some(Color::Theme(4, 0))));
    assert_eq!(g[2][0].font, Some(WHITE));
    for (style, head, body) in [("Dark9", 5, 4), ("Dark10", 7, 6), ("Dark11", 9, 8)] {
        let g = looks(style);
        assert_eq!((fill(&g[0][0]), g[0][0].font), (Some(Color::Theme(head, 0)), Some(WHITE)));
        assert_eq!((fill(&g[1][0]), fill(&g[2][0])), (Some(Color::Theme(body, 600)), Some(Color::Theme(body, 800))));
        assert_eq!(g[2][0].font, Some(BLACK));
    }
}

#[test]
fn table_options_change_the_look() {
    let s = session();
    // Banded rows off: every data row looks like the second band.
    let g = looks_with(&s, "Medium9", |t| t.banded_rows = false);
    assert_eq!((fill(&g[1][0]), fill(&g[2][0])), (Some(Color::Theme(4, 800)), Some(Color::Theme(4, 800))));
    // Banded columns alternate by column.
    let g = looks_with(&s, "Medium9", |t| (t.banded_rows, t.banded_cols) = (false, true));
    assert_eq!((fill(&g[2][0]), fill(&g[2][1])), (Some(Color::Theme(4, 600)), Some(Color::Theme(4, 800))));
    // Header off: the top line moves to the first data row, and nothing is drawn as a header.
    let g = looks_with(&s, "Light15", |t| t.header_row = false);
    assert_eq!((g[0][2].borders.top, under(&g, 0, 2), g[0][2].bold), (thin(BLACK), thin(BLACK), None));
    // Totals row: bold, a heavier line above it, no banding.
    let g = looks_with(&s, "Medium2", |t| t.totals_row = true);
    assert_eq!((g[5][1].bold, fill(&g[5][1])), (Some(true), None));
    assert_eq!(under(&g, 4, 1).style, BorderStyle::Double);
    assert_eq!(under(&g, 5, 1), thin(Color::Theme(4, 400)));
    // First and last column bold.
    let g = looks_with(&s, "Medium2", |t| (t.first_col, t.last_col) = (true, true));
    assert_eq!([0, 2, 4].map(|c| g[2][c].bold), [Some(true), None, Some(true)]);
}

/// The style cell `at` of the first sheet is drawn in.
fn shown(s: &Session, at: &str) -> Style {
    let wb = &s.doc().unwrap().wb;
    shown_style(wb, 0, wb.sheet(0).unwrap(), CellRef::parse(at).unwrap(), &mut Default::default())
}

#[test]
fn explicit_formatting_wins() {
    let mut s = session();
    s.execute("table.style", json!({"style": "TableStyleLight9"})).unwrap();
    let green = json!({"range": "B3", "color": "#00FF00"});
    s.execute("home.fillColor", json!({"range": "B3", "color": "#FF0000"})).unwrap();
    s.execute("home.fontColor", green).unwrap();
    s.execute("home.borders", json!({"range": "B3", "preset": "bottom"})).unwrap();
    let cell = shown(&s, "B3");
    assert_eq!((cell.fill, cell.font.color), (Fill::solid(Color::Rgb(0xFF0000)), Color::Rgb(0x00FF00)));
    // Its own line, and that of the table nowhere beside it.
    assert_eq!((cell.borders.bottom.style, cell.borders.bottom.color), (BorderStyle::Thin, Color::Auto));
    assert_eq!(shown(&s, "B4").borders.top, NONE);
    assert_eq!(shown(&s, "C2").borders.bottom.color, Color::Theme(4, 0));
}

#[test]
fn every_style_name_is_safe() {
    for name in ["Light0", "Light22", "Light99", "Medium0", "Medium4000000000", "Dark0", "Dark12", "Dark99", "Bogus", "Medium", ""] {
        assert!(looks(name).iter().flatten().all(|look| *look == CellLook::default()), "{name}");
    }
}

/// The file `bytes` with one of its parts changed.
fn changed(bytes: &[u8], part: &str, change: impl Fn(&str) -> String) -> Vec<u8> {
    let mut input = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..input.len() {
        let mut entry = input.by_index(index).unwrap();
        if entry.name().unwrap() == part {
            let mut xml = String::new();
            entry.read_to_string(&mut xml).unwrap();
            let new = change(&xml);
            assert_ne!(new, xml);
            output.start_file(part, zip::write::SimpleFileOptions::default()).unwrap();
            output.write_all(new.as_bytes()).unwrap();
        } else {
            output.raw_copy_file(entry).unwrap();
        }
    }
    output.finish().unwrap().into_inner()
}

#[test]
fn unstyled_table_keeps_its_cell_formatting_and_omits_the_style_name_on_save() {
    let mut s = session();
    s.execute("insert.table", json!({"range": "G1:H3", "header": true, "style": "TableStyleMedium5"})).unwrap();
    s.execute("insert.table", json!({"range": "J1:K3", "header": true})).unwrap();
    s.execute("home.fillColor", json!({"range": "B3", "color": "#FF0000"})).unwrap();
    s.execute("home.fontColor", json!({"range": "B3", "color": "#00FF00"})).unwrap();
    s.execute("home.borders", json!({"range": "C6", "preset": "bottom"})).unwrap();
    s.execute("home.hideRows", json!({"rows": "6:6"})).unwrap();

    // Generate the input in memory. Remove the first table's name attribute independently
    // of how the writer handles an empty model style.
    let part = "xl/tables/table1.xml";
    let bytes = io::save_bytes(&s.doc().unwrap().wb, "tables.xlsx").unwrap();
    let fixture = changed(&bytes, part, |xml| xml.replacen(r#" name="TableStyleMedium2""#, "", 1));
    let (imported, _) = io::open_bytes("tables.xlsx", &fixture).unwrap();
    assert!(imported.sheet(0).unwrap().tables[0].style.is_empty());
    let saved = io::save_bytes(&imported, "tables.xlsx").unwrap();

    let mut xml = String::new();
    zip::ZipArchive::new(Cursor::new(&saved)).unwrap().by_name(part).unwrap().read_to_string(&mut xml).unwrap();
    let (style_attrs, _) = xml.split_once("<tableStyleInfo").unwrap().1.split_once("/>").unwrap();
    assert!(!style_attrs.contains("name="), "{style_attrs}");
    for flag in [r#"showFirstColumn="0""#, r#"showLastColumn="0""#, r#"showRowStripes="1""#, r#"showColumnStripes="0""#] {
        assert!(style_attrs.contains(flag), "{style_attrs}");
    }
    assert!(xml.contains(r#"<autoFilter ref="A1:E6""#));

    let (reopened, _) = io::open_bytes("tables.xlsx", &saved).unwrap();
    let sh = reopened.sheet(0).unwrap();
    let [unstyled, named, fresh] = sh.tables.as_slice() else { panic!("expected three tables") };
    assert_eq!(unstyled.range.a1(), "A1:E6");
    assert!(unstyled.style.is_empty() && unstyled.banded_rows && unstyled.filter_button);
    assert_eq!(named.style, "TableStyleMedium5");
    assert_eq!(fresh.style, "TableStyleMedium2");
    let own = |cell| reopened.styles.get(sh.style_id(cell));
    let shown = |cell| shown_style(&reopened, 0, sh, cell, &mut Default::default());
    let formatted = CellRef::new(2, 1);
    assert_eq!(own(formatted).fill, Fill::solid(Color::Rgb(0xFF0000)));
    assert_eq!(own(formatted).font.color, Color::Rgb(0x00FF00));
    assert_eq!(own(CellRef::new(5, 2)).borders.bottom.style, BorderStyle::Thin);
    assert!(sh.is_row_hidden(5));
    for cell in [CellRef::new(0, 0), CellRef::new(1, 1), formatted, CellRef::new(4, 2)] {
        assert_eq!(&shown(cell), own(cell));
    }
    for t in [named, fresh] {
        assert_ne!(&shown(t.range.start), own(t.range.start));
    }
}

#[test]
fn frame_follows_the_last_visible_row_and_column() {
    let frame = thin(Color::Theme(4, 400));
    // The last two data rows and the last column hidden: the frame moves in.
    let mut s = session();
    s.execute("home.hideRows", json!({"rows": "5:6"})).unwrap();
    s.execute("home.hideColumns", json!({"cols": "E:E"})).unwrap();
    let g = looks_with(&s, "Medium2", |_| {});
    assert!(g[3].iter().take(4).all(|look| look.borders.bottom == frame));
    assert!(g.iter().take(4).all(|row| row[3].borders.right == frame));
    assert_eq!(g[2][2].borders.right, NONE, "not inside");
    // Convert to Range leaves the table as it is with nothing hidden.
    let wb = &s.doc().unwrap().wb;
    let whole = Dress::of_whole_table(wb, &wb.sheet(0).unwrap().tables[0]).unwrap();
    assert_eq!(whole.look(&wb.theme, CellRef::new(3, 3)).borders.right, NONE);
    assert_eq!(whole.look(&wb.theme, CellRef::new(5, 4)).borders.right, frame);
    // Header off and the first data row filtered out: the top line moves down.
    let mut s = session();
    s.execute("home.hideRows", json!({"rows": "1:1"})).unwrap();
    s.execute("home.hideColumns", json!({"cols": "A:A"})).unwrap();
    let g = looks_with(&s, "Light8", |t| t.header_row = false);
    assert_eq!((g[1][2].borders.top, g[2][1].borders.left), (thin(BLACK), thin(BLACK)));
}

#[test]
fn stripes_count_the_rows_that_are_seen() {
    let mut s = session();
    let fills = |s: &Session| looks_with(s, "Medium2", |_| {}).iter().map(|row| fill(&row[0])).collect::<Vec<_>>();
    let before = fills(&s);
    assert_ne!(before[2], before[3]);
    s.execute("home.hideRows", json!({"rows": "3:3"})).unwrap();
    let after = fills(&s);
    // The row that comes after the first one is the second stripe now.
    assert_eq!((after[1], after[3], after[4]), (before[1], before[2], before[3]));
}

/// A session with a style of its own, `Mine`: a frame, lines between the rows, a filled header and stripes of two rows and one.
fn with_own_style() -> Session {
    let mut s = session();
    let part = |fill: Option<u32>, line: BorderLine, horizontal: BorderLine| {
        let borders = Borders { top: line, bottom: line, left: line, right: line, ..Default::default() };
        let fill = fill.map(|c| Fill::solid(Color::Rgb(c))).unwrap_or_default();
        TablePartFormat { style: Style { fill, borders, ..Default::default() }, horizontal, vertical: NONE }
    };
    let (outer, inner) = (thin(Color::Rgb(0x112233)), thin(Color::Rgb(0x445566)));
    let formats =
        vec![part(None, outer, inner), part(Some(0xAA0000), NONE, NONE), part(Some(0x00BB00), NONE, NONE), part(Some(0x0000CC), NONE, NONE)];
    let element = |kind: &str, size, dxf| PreservedTableStyleElement { kind: kind.into(), size, dxf: Some(dxf) };
    let elements = vec![
        element("wholeTable", None, 0),
        element("headerRow", None, 1),
        element("firstRowStripe", Some(2), 2),
        element("secondRowStripe", None, 3),
    ];
    let styles = vec![PreservedTableStyle { name: "TableStyleMine".into(), table: None, pivot: None, elements }];
    Arc::make_mut(&mut s.doc_mut().unwrap().wb).preserved_table_styles =
        Some(Arc::new(PreservedTableStyles { styles, formats, ..Default::default() }));
    s
}

#[test]
fn a_style_that_came_with_the_workbook_is_drawn() {
    let g = looks_with(&with_own_style(), "Mine", |_| {});
    let rgb = |c| Some(Color::Rgb(c));
    let fills: Vec<_> = g.iter().map(|row| fill(&row[0])).collect();
    assert_eq!(fills, [rgb(0xAA0000), rgb(0x00BB00), rgb(0x00BB00), rgb(0x0000CC), rgb(0x00BB00), rgb(0x00BB00)]);
    assert_eq!(g[0][0].borders.top.color, Color::Rgb(0x112233));
    assert_eq!(under(&g, 2, 1).color, Color::Rgb(0x445566));
    assert_eq!(beside(&g, 2, 1), NONE);
}

#[test]
fn the_sample_of_a_style_is_its_table() {
    let s = session();
    let wb = &s.doc().unwrap().wb;
    for name in gallery() {
        assert_eq!(sample(wb, &name, ROWS, COLS), looks_with(&s, name.strip_prefix("TableStyle").unwrap(), |_| {}), "{name}");
    }
    assert!(sample(wb, "TableStyleMedium2", 0, 3).is_empty());
}

/// A report by region and product, and by year, on the first sheet at G3, with a filter above it.
fn report(options: Json) -> Session {
    let mut s = Session::new();
    s.new_workbook();
    let mut rows = vec![json!(["Region", "Product", "Year", "Kind", "Sales"])];
    for (i, region) in ["North", "South"].iter().enumerate() {
        for (j, product) in ["Pears", "Plums"].iter().enumerate() {
            for year in ["y1", "y2"] {
                rows.push(json!([region, product, year, "k", i + 2 * j + 1]));
            }
        }
    }
    s.execute("range.setValues", json!({"range": "A1", "values": rows})).unwrap();
    let fields = json!({
        "source": "A1:E9", "destination": "Sheet1!G5", "rows": ["Region", "Product"], "columns": ["Year"], "filters": ["Kind"],
        "values": [{"field": "Sales", "func": "sum"}],
    });
    s.execute("insert.pivotTable", fields).unwrap();
    s.execute("pivot.layout", options).unwrap();
    s
}

/// The text of the cells of the first sheet with the styles they are drawn in, from G on.
fn drawn(s: &Session) -> Vec<(CellRef, String, Style)> {
    let wb = &s.doc().unwrap().wb;
    let sh = wb.sheet(0).unwrap();
    let mut cache = Default::default();
    let area = sh.pivots[0].last_range.unwrap();
    area.iter().map(|c| (c, sh.value(c).display(), shown_style(wb, 0, sh, c, &mut cache))).collect()
}

/// The style the cell with this text is drawn in.
fn of<'a>(cells: &'a [(CellRef, String, Style)], text: &str) -> &'a Style {
    &cells.iter().find(|(_, t, _)| t == text).unwrap_or_else(|| panic!("no cell with {text}")).2
}

#[test]
fn the_headers_and_the_totals_of_a_report_are_dressed() {
    let mut s = report(json!({"layout": "compact"}));
    for family in ["Light", "Medium", "Dark"] {
        for n in 1..=28 {
            s.execute("pivot.style", json!({"style": format!("PivotStyle{family}{n}")})).unwrap();
            let cells = drawn(&s);
            let [head, item, total] = ["Row Labels", "Pears", "Grand Total"].map(|text| of(&cells, text));
            assert_ne!(head, item, "{family} {n}");
            assert_ne!(total, item, "{family} {n}");
        }
    }
    // Light 16: the header and the grand total in the same pale fill, and nothing behind the items.
    s.execute("pivot.style", json!({"style": "PivotStyleLight16"})).unwrap();
    let cells = drawn(&s);
    let [head, item, total] = ["Row Labels", "Pears", "Grand Total"].map(|text| of(&cells, text));
    assert_eq!(head.fill, total.fill);
    assert_eq!((item.fill.pattern, item.font.bold), (PatternType::None, false));
    assert!(head.font.bold && total.font.bold && of(&cells, "North").font.bold);
}

#[test]
fn each_group_of_the_report_styles_has_its_own_look() {
    let mut s = report(json!({"layout": "tabular", "bandedRows": true, "bandedCols": true}));
    let mut seen: Vec<(String, Vec<Style>)> = Vec::new();
    for family in ["Light", "Medium", "Dark"] {
        for n in [1, 2, 8, 9, 15, 16, 22, 23] {
            let name = format!("PivotStyle{family}{n}");
            s.execute("pivot.style", json!({"style": name})).unwrap();
            let look: Vec<Style> = drawn(&s).into_iter().map(|(.., style)| style).collect();
            let same = seen.iter().find(|(_, other)| *other == look);
            assert!(same.is_none(), "{name} and {} look the same", same.unwrap().0);
            seen.push((name, look));
        }
    }
}

#[test]
fn the_look_of_a_report_is_not_in_its_cells() {
    let mut s = report(json!({"style": "PivotStyleDark9"}));
    s.execute("pivot.refresh", json!({})).unwrap();
    let wb = &s.doc().unwrap().wb;
    let sh = wb.sheet(0).unwrap();
    for c in sh.pivots[0].last_range.unwrap().iter() {
        let own = wb.styles.get(sh.style_id(c));
        assert_eq!((&own.fill, &own.borders, own.font.bold), (&Fill::default(), &Borders::default(), false), "{}", c.a1());
    }
    // A report without a style, or with one nobody knows, is plain.
    s.execute("pivot.style", json!({"style": "Nobody knows it"})).unwrap();
    assert!(drawn(&s).iter().all(|(.., style)| style.fill == Fill::default()));
}

#[test]
fn an_item_in_tabular_form_is_dressed_over_all_its_rows() {
    let s = report(json!({"layout": "tabular", "subtotals": "bottom", "style": "PivotStyleMedium2"}));
    let cells = drawn(&s);
    let filled = |c: CellRef| cells.iter().find(|(at, ..)| *at == c).map(|(.., s)| s.fill.pattern != PatternType::None).unwrap();
    let (north, ..) = cells.iter().find(|(_, text, _)| text == "North").unwrap();
    // Its label and the empty cell below it, and not the products beside them.
    assert!(filled(*north) && filled(CellRef::new(north.row + 1, north.col)));
    assert!(!filled(CellRef::new(north.row, north.col + 1)) && !filled(CellRef::new(north.row + 1, north.col + 1)));
    // The row of its subtotal is dressed from end to end.
    let total = north.row + 2;
    let last = s.doc().unwrap().wb.sheet(0).unwrap().pivots[0].last_range.unwrap().end.col;
    assert!((north.col..=last).all(|col| filled(CellRef::new(total, col))));
}

#[test]
fn the_options_of_a_report_change_its_look_and_survive_a_save() {
    let mut s = report(json!({"style": "PivotStyleMedium22"}));
    let plain = drawn(&s);
    for option in ["bandedRows", "bandedCols"] {
        s.execute("pivot.style", json!({option: true})).unwrap();
        assert_ne!(drawn(&s), plain, "{option}");
        s.execute("pivot.style", json!({option: false})).unwrap();
        assert_eq!(drawn(&s), plain, "{option}");
    }
    s.execute("pivot.style", json!({"rowHeaders": false})).unwrap();
    assert_ne!(of(&drawn(&s), "Pears"), of(&plain, "Pears"));
    s.execute("pivot.style", json!({"rowHeaders": true, "colHeaders": false, "bandedRows": true, "bandedCols": true})).unwrap();

    let bytes = io::save_bytes(&s.doc().unwrap().wb, "report.xlsx").unwrap();
    let mut again = Session::new();
    let (wb, _) = io::open_bytes("report.xlsx", &bytes).unwrap();
    again.new_workbook();
    again.doc_mut().unwrap().wb = Arc::new(wb);
    assert_eq!(again.doc().unwrap().wb.sheet(0).unwrap().pivots[0].style_options, s.doc().unwrap().wb.sheet(0).unwrap().pivots[0].style_options);
    assert_eq!(drawn(&again), drawn(&s));
}

/// Excel lists the rows and the columns of a report in its file. They are those found in the report itself.
#[test]
fn the_lines_a_file_lists_are_those_of_the_report() {
    let s = report(json!({}));
    let wb = &s.doc().unwrap().wb;
    // Two regions of two products each, and two years, each list with its grand total.
    let rows = r#"<rowItems count="7"><i><x/></i><i r="1"><x/></i><i r="1"><x v="1"/></i><i><x v="1"/></i><i r="1"><x/></i><i r="1"><x v="1"/></i><i t="grand"><x/></i></rowItems>"#;
    let cols = r#"<colItems count="3"><i><x/></i><i><x v="1"/></i><i t="grand"><x/></i></colItems>"#;
    let listed = changed(&io::save_bytes(wb, "report.xlsx").unwrap(), "xl/pivotTables/pivotTable1.xml", |xml| {
        assert!(!xml.contains("<rowItems"));
        xml.replace("</rowFields>", &format!("</rowFields>{rows}")).replace("</colFields>", &format!("</colFields>{cols}"))
    });
    let (again, _) = io::open_bytes("report.xlsx", &listed).unwrap();
    let shape = |wb: &Workbook| wb.sheet(0).unwrap().pivots[0].shape.get_or_find(|| None);
    assert!(shape(&again).is_some());
    assert_eq!(shape(&again), shape(wb));
}

#[test]
fn a_file_without_styles_of_tables_has_their_look_in_its_cells() {
    let mut s = report(json!({}));
    s.execute("home.insertSheet", json!({})).unwrap();
    s.execute("range.setValues", json!({"range": "A1", "values": [["Fruit", "Boxes"], ["Pears", 3], ["Figs", 5]]})).unwrap();
    s.execute("insert.table", json!({"range": "A1:B3", "style": "TableStyleMedium9"})).unwrap();
    let wb = &s.doc().unwrap().wb;
    let (again, _) = io::open_bytes("looks.ods", &io::save_bytes(wb, "looks.ods").unwrap()).unwrap();
    for (si, sh) in wb.sheets.iter().enumerate() {
        let mut cache = Default::default();
        let area = sh.tables.first().map(|t| t.range).or_else(|| sh.pivots.first().and_then(|p| p.last_range));
        for c in area.unwrap().iter() {
            let (was, is) = (shown_style(wb, si, sh, c, &mut cache), again.styles.get(again.sheets[si].style_id(c)));
            let seen = |s: &Style, theme: &gridcraft_model::Theme| (s.fill.fg.resolve(theme), s.font.bold, s.font.color.resolve(theme));
            assert_eq!(seen(&was, &wb.theme), seen(is, &again.theme), "{c}");
        }
    }
}
