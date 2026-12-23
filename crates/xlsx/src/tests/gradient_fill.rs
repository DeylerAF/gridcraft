//! Gradient fills through a whole file: a cell's gradient and a conditional format's gradient are
//! kept by a save and read back as they were.

use std::sync::Arc;

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::style::{GradientFill, GradientKind, GradientStop};
use gridcraft_model::*;

use crate::{read_xlsx, write_xlsx};

fn at(a: &str) -> CellRef {
    CellRef::parse(a).unwrap()
}

fn gradient(degree: f64, stops: &[(f64, Color)]) -> GradientFill {
    GradientFill::new(GradientKind::linear(degree), stops.iter().map(|&(p, c)| GradientStop::new(p, c)).collect())
}

#[test]
fn a_gradient_cell_and_a_gradient_conditional_format_survive_a_save() {
    let cell_gradient = GradientFill::new(
        GradientKind::path([0.5; 4]),
        vec![GradientStop::new(0.0, Color::rgb(0x10, 0x20, 0x30)), GradientStop::new(1.0, Color::Theme(4, -250))],
    );
    let cf_gradient = gradient(45.0, &[(0.0, Color::Rgb(0xABCDEF)), (0.5, Color::Rgb(0x00FF00)), (1.0, Color::Auto)]);

    let mut wb = Workbook::new();
    let cell_style = wb.styles.derive(StyleId::DEFAULT, |s| s.fill = Fill::gradient(cell_gradient.clone()));
    let mut sheet = Sheet::new("Sheet1");
    sheet.cells.set(at("A1"), Cell { value: Value::Number(1.0), formula: None, style: cell_style, py: None, rich: None });
    sheet.cond_formats.push(CondFormat {
        ranges: vec![RangeRef::parse("A2:A3").unwrap()],
        rule: CfRule::Expression { formula: "TRUE".into(), style: Box::new(Style { fill: Fill::gradient(cf_gradient.clone()), ..Style::default() }) },
        priority: 1,
        stop_if_true: false,
    });
    wb.sheets = vec![Arc::new(sheet)];

    let bytes = write_xlsx(&wb).unwrap();
    let (back, _) = read_xlsx(&bytes).unwrap();
    let sheet = back.sheet(0).unwrap();
    let style = back.styles.get(sheet.style_id(at("A1")));
    assert_eq!(style.fill.gradient.as_deref(), Some(&cell_gradient));
    assert_eq!(style.fill.fg, Color::rgb(0x10, 0x20, 0x30), "the first stop stays the solid colour");
    assert_eq!(style.fill.pattern, PatternType::Solid);

    let CfRule::Expression { style, .. } = &sheet.cond_formats[0].rule else { panic!("the rule is kept") };
    assert_eq!(style.fill.gradient.as_deref(), Some(&cf_gradient));
    assert_eq!(style.fill.fg, Color::Rgb(0xABCDEF));

    // Saving what was read gives the same file again.
    assert_eq!(write_xlsx(&back).unwrap(), bytes, "a save of the file read back is the same");
}
