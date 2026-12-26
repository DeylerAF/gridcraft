use gridcraft_model::{BarAxis, BarDirection, BarLook, IconLook};

use super::{
    CfOperator, CfRule, CfValueKind, CondFormat, Ctx, El, ErrorStyle, MAX_COND_RANGES, RangeRef, Sheet, Style, Validation, ValidationKind, from_file,
    parse_sqref, read_color,
};

fn cf_op(s: Option<&str>) -> CfOperator {
    match s.unwrap_or("between") {
        "notBetween" => CfOperator::NotBetween,
        "equal" => CfOperator::Equal,
        "notEqual" => CfOperator::NotEqual,
        "greaterThan" => CfOperator::Greater,
        "lessThan" => CfOperator::Less,
        "greaterThanOrEqual" => CfOperator::GreaterOrEqual,
        "lessThanOrEqual" => CfOperator::LessOrEqual,
        _ => CfOperator::Between,
    }
}

fn cfvo(e: &El) -> CfValueKind {
    let val = e.attr("val").unwrap_or("");
    let n = val.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    match e.attr("type").unwrap_or("num") {
        "min" | "autoMin" => CfValueKind::Min,
        "max" | "autoMax" => CfValueKind::Max,
        "percent" => n.map(CfValueKind::Percent).unwrap_or_else(|| CfValueKind::Formula(from_file(val))),
        "percentile" => n.map(CfValueKind::Percentile).unwrap_or_else(|| CfValueKind::Formula(from_file(val))),
        "formula" => CfValueKind::Formula(from_file(val)),
        _ => n.map(CfValueKind::Number).unwrap_or_else(|| CfValueKind::Formula(from_file(val))),
    }
}

/// `cfvo` elements: plain children, or x14 ones with the value in an `xm:f` child.
fn cfvos(e: &El) -> Vec<CfValueKind> {
    e.kids("cfvo")
        .map(|c| {
            if c.attr("val").is_none()
                && let Some(f) = c.child("f")
            {
                let mut c2 = c.clone();
                c2.attrs.push(("val".into(), f.text.clone()));
                return cfvo(&c2);
            }
            cfvo(c)
        })
        .collect()
}

/// One `conditionalFormatting` block. Every rule keeps its own copy of the block's ranges, so
/// `kept` counts the ranges the sheet's retained rules hold so far, across blocks; a
/// rule that would take it past [`MAX_COND_RANGES`] is dropped. Unsupported rules cost nothing.
pub(super) fn read_cf(cx: &mut Ctx<'_>, e: &El, sheet: &mut Sheet, kept: &mut usize) {
    let ranges = parse_sqref(e.attr("sqref"));
    if ranges.is_empty() {
        return;
    }
    for r in e.kids("cfRule") {
        let style = Box::new(r.attr_u32("dxfId").and_then(|i| cx.dxfs.get(i as usize)).cloned().unwrap_or_default());
        let formulas: Vec<String> = r.kids("formula").map(|f| from_file(f.text.trim())).collect();
        // The x14 id that links this rule to its Excel 2010 extension: a data bar's solid fill lives there, and a
        // set of 2010 may replace this 2007 placeholder.
        let ext_id =
            r.child("extLst").and_then(|l| l.kids("ext").find_map(|x| x.child("id"))).map(|i| i.text.trim().to_string()).filter(|i| !i.is_empty());
        let ty = r.attr("type").unwrap_or("");
        match cf_rule(cx, r, ty, formulas, style, false) {
            Some(rule) => {
                if !push_cf(cx, sheet, &ranges, r, rule, kept) {
                    break;
                }
                if let Some(id) = ext_id {
                    cx.cf_ext_ids.push((id, sheet.cond_formats.len() - 1));
                }
            }
            None if matches!(ty, "colorScale" | "dataBar" | "iconSet") => {}
            None => cx.warn(format!("conditional format type \"{ty}\" is not supported")),
        }
    }
}

fn push_cf(cx: &mut Ctx<'_>, sheet: &mut Sheet, ranges: &[RangeRef], r: &El, rule: CfRule, kept: &mut usize) -> bool {
    let total = kept.saturating_add(ranges.len());
    if total > MAX_COND_RANGES {
        cx.warn(format!("conditional formats past {MAX_COND_RANGES} kept ranges were dropped"));
        return false;
    }
    *kept = total;
    sheet.cond_formats.push(CondFormat {
        ranges: ranges.to_vec(),
        rule,
        priority: r.attr_u32("priority").unwrap_or(0),
        stop_if_true: r.flag("stopIfTrue", false),
    });
    true
}

/// What a `dataBar` says of its look; nothing where it is that of a bar of Excel 2007, which in the main section can
/// only say the two lengths.
fn bar_look(cx: &Ctx<'_>, db: &El, x14: bool) -> Option<Box<BarLook>> {
    let length = |name: &str, own: u8| db.attr_u32(name).map_or(own, |n| n.min(100) as u8);
    let lengths = BarLook { min_length: length("minLength", 10), max_length: length("maxLength", 90), ..BarLook::OLD };
    let color = |name: &str| db.child(name).map(|c| read_color(c, &cx.palette));
    let ends: Vec<&str> = db.kids("cfvo").map(|end| end.attr("type").unwrap_or("num")).collect();
    let look = if x14 {
        BarLook {
            auto_min: ends.first() == Some(&"autoMin"),
            auto_max: ends.get(1) == Some(&"autoMax"),
            border: color("borderColor").filter(|_| db.flag("border", false)),
            negative_fill: color("negativeFillColor").filter(|_| !db.flag("negativeBarColorSameAsPositive", false)),
            negative_border: color("negativeBorderColor").filter(|_| !db.flag("negativeBarBorderColorSameAsPositive", true)),
            axis: match db.attr("axisPosition").unwrap_or("automatic") {
                "none" => BarAxis::None,
                "middle" => BarAxis::Middle,
                _ => BarAxis::Automatic,
            },
            axis_color: color("axisColor"),
            direction: match db.attr("direction").unwrap_or("context") {
                "leftToRight" => BarDirection::LeftToRight,
                "rightToLeft" => BarDirection::RightToLeft,
                _ => BarDirection::Context,
            },
            ..lengths
        }
    } else {
        lengths
    };
    Some(Box::new(look)).filter(|look| **look != BarLook::OLD)
}

/// The rule of a `cfRule` (main namespace or x14) of type `ty`, given its formulas and
/// differential style; `None` for an unknown type or a scale, bar or icon set without its body.
fn cf_rule(cx: &Ctx<'_>, r: &El, ty: &str, formulas: Vec<String>, style: Box<Style>, x14: bool) -> Option<CfRule> {
    let mut formulas = formulas.into_iter();
    let f0 = formulas.next().unwrap_or_default();
    Some(match ty {
        "cellIs" => CfRule::CellIs { op: cf_op(r.attr("operator")), a: f0, b: formulas.next(), style },
        "expression" => CfRule::Expression { formula: f0, style },
        "containsText" | "notContainsText" | "beginsWith" | "endsWith" => text_rule(ty, r.attr("text"), f0, style),
        "containsBlanks" => CfRule::Blanks { style },
        "notContainsBlanks" => CfRule::NoBlanks { style },
        "containsErrors" => CfRule::Errors { style },
        "notContainsErrors" => CfRule::NoErrors { style },
        "duplicateValues" => CfRule::Duplicate { style },
        "uniqueValues" => CfRule::Unique { style },
        "top10" => {
            CfRule::Top10 { bottom: r.flag("bottom", false), percent: r.flag("percent", false), rank: r.attr_u32("rank").unwrap_or(10), style }
        }
        "aboveAverage" => CfRule::AboveAverage {
            below: !r.flag("aboveAverage", true),
            equal: r.flag("equalAverage", false),
            std_dev: r.attr_u32("stdDev").unwrap_or(0).min(3) as u8,
            style,
        },
        "timePeriod" => CfRule::TimePeriod { period: r.attr("timePeriod").unwrap_or("today").to_string(), style },
        "colorScale" => {
            let cs = r.child("colorScale")?;
            let colors = cs.kids("color").map(|c| read_color(c, &cx.palette));
            CfRule::ColorScale { stops: cfvos(cs).into_iter().zip(colors).collect() }
        }
        "dataBar" => {
            let db = r.child("dataBar")?;
            let v = cfvos(db);
            CfRule::DataBar {
                min: v.first().cloned().unwrap_or(CfValueKind::Min),
                max: v.get(1).cloned().unwrap_or(CfValueKind::Max),
                // a bar that is in the x14 section alone has its colour in `fillColor`
                color: db.child("color").or_else(|| db.child("fillColor")).map(|c| read_color(c, &cx.palette)).unwrap_or_default(),
                gradient: db.flag("gradient", true),
                show_value: db.flag("showValue", true),
                look: bar_look(cx, db, x14),
            }
        }
        "iconSet" => {
            let is = r.child("iconSet")?;
            let above: Vec<bool> = is.kids("cfvo").map(|step| !step.flag("gte", true)).collect();
            let own = |icon: &El| (icon.attr("iconSet").unwrap_or("NoIcons").to_string(), icon.attr_u32("iconId").unwrap_or(0).min(4) as u8);
            let icons = if is.flag("custom", false) {
                is.kids("cfIcon").map(|i| Some(own(i)).filter(|(set, _)| set != "NoIcons")).collect()
            } else {
                Vec::new()
            };
            let look = IconLook { above: if above.contains(&true) { above } else { Vec::new() }, icons };
            CfRule::IconSet {
                set: is.attr("iconSet").unwrap_or("3TrafficLights1").to_string(),
                thresholds: cfvos(is),
                reverse: is.flag("reverse", false),
                show_value: is.flag("showValue", true),
                look: Some(Box::new(look)).filter(|look| **look != IconLook::default()),
            }
        }
        _ => return None,
    })
}

/// A rule of type `ty` about the text of the cells. What it looks for is what its formula says: one that looks for what another
/// cell holds stays the formula it is, whatever its `text` says.
pub(crate) fn text_rule(ty: &str, text: Option<&str>, formula: String, style: Box<Style>) -> CfRule {
    let text = match sought(ty, &formula) {
        Some(text) => text,
        // Written another way than Excel does it, or not at all.
        None if formula.is_empty() || text.is_some_and(|text| formula.contains(&quoted(text))) => text.unwrap_or_default().to_string(),
        None => return CfRule::Expression { formula, style },
    };
    match ty {
        "containsText" => CfRule::ContainsText { text, style },
        "notContainsText" => CfRule::NotContainsText { text, style },
        "beginsWith" => CfRule::BeginsWith { text, style },
        _ => CfRule::EndsWith { text, style },
    }
}

/// The text the formula of a text rule looks for, when it holds it.
fn sought(ty: &str, formula: &str) -> Option<String> {
    let text = first_literal(formula)?;
    let quoted = quoted(&text);
    let found = match ty {
        "containsText" => formula.starts_with(&format!("NOT(ISERROR(SEARCH({quoted},")),
        "notContainsText" => formula.starts_with(&format!("ISERROR(SEARCH({quoted},")),
        "beginsWith" => formula.starts_with("LEFT(") && formula.ends_with(&format!(")={quoted}")),
        _ => formula.starts_with("RIGHT(") && formula.ends_with(&format!(")={quoted}")),
    };
    found.then_some(text)
}

/// The first text in a formula.
fn first_literal(formula: &str) -> Option<String> {
    let mut rest = formula.split_once('"')?.1.chars().peekable();
    let mut text = String::new();
    loop {
        match rest.next()? {
            '"' if rest.next_if_eq(&'"').is_none() => return Some(text),
            c => text.push(c),
        }
    }
}

/// A text as formulas have it.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// `x14:conditionalFormattings` (MS-XLSX 2.4.6): rules kept out of the main section, such as
/// those whose formulas refer to other sheets in the one LibreOffice-saved file seen. They carry
/// `xm:f` formulas, an inline `x14:dxf` and priorities shared with the main-section rules.
/// Read: cellIs, expression, the rules about texts, blanks, errors, dates and duplicate or unique
/// values, top10, aboveAverage, colour scales, data bars and icon sets (the sets of Excel 2010
/// and the icons chosen one by one are only here). A rule of the main section that an x14 rule
/// names by `x14:id` is the 2007 placeholder of that x14 rule: the x14 rule takes its place, with
/// the main section's ranges, priority and stop-if-true, and its look where the x14 rule says none.
/// Two data bars only share how the bar looks, which the main section cannot say. A rule that cannot
/// be read leaves the placeholder.
pub(super) fn read_x14_cf(cx: &mut Ctx<'_>, e: &El, sheet: &mut Sheet, kept: &mut usize) {
    for cf in e.kids("conditionalFormatting") {
        let ranges = parse_sqref(cf.child("sqref").map(|s| s.text.as_str()));
        for r in cf.kids("cfRule") {
            let ty = r.attr("type").unwrap_or("");
            let linked = r.attr("id").and_then(|id| cx.cf_ext_ids.iter().find(|(i, _)| i == id.trim())).map(|(_, n)| *n);
            if let Some(n) = linked {
                match (sheet.cond_formats.get_mut(n), r.child("dataBar")) {
                    (Some(CondFormat { rule: CfRule::DataBar { min, max, gradient, look, .. }, .. }), Some(db)) => {
                        *gradient = db.flag("gradient", true);
                        *look = bar_look(cx, db, true);
                        // an end that refers to another sheet is only here
                        if let [lo, hi] = cfvos(db).as_slice() {
                            (*min, *max) = (lo.clone(), hi.clone());
                        }
                    }
                    (Some(placeholder), _) => {
                        let own = r.child("dxf").map(|x| crate::styles::read_x14_dxf(x, &cx.palette, &cx.num_fmts));
                        let style = Box::new(own.or_else(|| placeholder.rule.style().cloned()).unwrap_or_default());
                        let formulas: Vec<String> = r.kids("f").map(|f| from_file(f.text.trim())).collect();
                        match cf_rule(cx, r, ty, formulas, style, true) {
                            Some(rule) => placeholder.rule = rule,
                            None => cx.warn(format!("Excel 2010 conditional format extension \"{ty}\" was skipped")),
                        }
                    }
                    (None, _) => cx.warn(format!("Excel 2010 conditional format extension \"{ty}\" was skipped")),
                }
                continue;
            }
            if ranges.is_empty() {
                continue;
            }
            // Only rule kinds whose formulas are kept and written back here.
            let supported = matches!(
                ty,
                "cellIs"
                    | "expression"
                    | "containsText"
                    | "notContainsText"
                    | "beginsWith"
                    | "endsWith"
                    | "containsBlanks"
                    | "notContainsBlanks"
                    | "containsErrors"
                    | "notContainsErrors"
                    | "duplicateValues"
                    | "uniqueValues"
                    | "top10"
                    | "aboveAverage"
                    | "timePeriod"
                    | "colorScale"
                    | "dataBar"
                    | "iconSet"
            );
            if !supported {
                cx.warn(format!("Excel 2010 conditional format extension \"{ty}\" was skipped"));
                continue;
            }
            let style = Box::new(r.child("dxf").map(|x| crate::styles::read_x14_dxf(x, &cx.palette, &cx.num_fmts)).unwrap_or_default());
            let formulas: Vec<String> = r.kids("f").map(|f| from_file(f.text.trim())).collect();
            if let Some(rule) = cf_rule(cx, r, ty, formulas, style, true)
                && !push_cf(cx, sheet, &ranges, r, rule, kept)
            {
                break;
            }
        }
    }
}

/// A `dataValidation` (main namespace, or x14 with `xm:f` formulas and an `xm:sqref` child).
pub(super) fn read_validation(v: &El) -> Option<Validation> {
    let sq = v.attr("sqref").map(str::to_string).or_else(|| v.child("sqref").map(|s| s.text.clone()));
    let ranges = parse_sqref(sq.as_deref());
    if ranges.is_empty() {
        return None;
    }
    let formula = |n: &str| -> Option<String> {
        let f = v.child(n)?;
        let t = f.child("f").map(|x| x.text.as_str()).unwrap_or(f.text.as_str()).trim();
        if t.is_empty() { None } else { Some(t.to_string()) }
    };
    let kind = match v.attr("type").unwrap_or("none") {
        "whole" => ValidationKind::Whole,
        "decimal" => ValidationKind::Decimal,
        "list" => ValidationKind::List,
        "date" => ValidationKind::Date,
        "time" => ValidationKind::Time,
        "textLength" => ValidationKind::TextLength,
        "custom" => ValidationKind::Custom,
        _ => ValidationKind::Any,
    };
    let mut f1 = formula("formula1").unwrap_or_default();
    if kind == ValidationKind::List && !f1.is_empty() && !f1.starts_with('"') {
        f1 = format!("={}", from_file(&f1));
    } else if !f1.starts_with('"') && !f1.is_empty() {
        f1 = from_file(&f1);
    }
    Some(Validation {
        ranges,
        kind,
        op: cf_op(v.attr("operator")),
        f1,
        f2: formula("formula2").map(|f| from_file(&f)),
        allow_blank: v.flag("allowBlank", false),
        // `showDropDown="1"` *hides* the in-cell list arrow.
        in_cell_dropdown: !v.flag("showDropDown", false),
        input_title: v.attr("promptTitle").unwrap_or("").to_string(),
        input_message: v.attr("prompt").unwrap_or("").to_string(),
        show_input: v.flag("showInputMessage", false),
        error_title: v.attr("errorTitle").unwrap_or("").to_string(),
        error_message: v.attr("error").unwrap_or("").to_string(),
        error_style: match v.attr("errorStyle") {
            Some("warning") => ErrorStyle::Warning,
            Some("information") => ErrorStyle::Information,
            _ => ErrorStyle::Stop,
        },
        show_error: v.flag("showErrorMessage", false),
    })
}
