use gridcraft_model::{BarAxis, BarDirection, BarLook, IconLook};

use super::*;

fn cf_op_name(op: CfOperator) -> &'static str {
    match op {
        CfOperator::Between => "between",
        CfOperator::NotBetween => "notBetween",
        CfOperator::Equal => "equal",
        CfOperator::NotEqual => "notEqual",
        CfOperator::Greater => "greaterThan",
        CfOperator::Less => "lessThan",
        CfOperator::GreaterOrEqual => "greaterThanOrEqual",
        CfOperator::LessOrEqual => "lessThanOrEqual",
    }
}

/// A `cfvo` a value has to be above, not only reach.
fn above(cfvo: String, strictly: bool) -> String {
    if strictly { cfvo.replacen("cfvo ", "cfvo gte=\"0\" ", 1) } else { cfvo }
}

fn cfvo_xml(v: &CfValueKind) -> String {
    match v {
        CfValueKind::Min => "<cfvo type=\"min\"/>".into(),
        CfValueKind::Max => "<cfvo type=\"max\"/>".into(),
        CfValueKind::Number(n) => format!("<cfvo type=\"num\" val=\"{}\"/>", num(*n)),
        CfValueKind::Percent(n) => format!("<cfvo type=\"percent\" val=\"{}\"/>", num(*n)),
        CfValueKind::Percentile(n) => format!("<cfvo type=\"percentile\" val=\"{}\"/>", num(*n)),
        CfValueKind::Formula(f) => format!("<cfvo type=\"formula\" val=\"{}\"/>", esc_attr(&text_to_file(f))),
    }
}

fn quote(t: &str) -> String {
    format!("\"{}\"", t.replace('"', "\"\""))
}

/// The id linking a data bar's `cfRule` to its x14 extension; unique per sheet because priorities are.
pub(super) fn bar_id(priority: u32) -> String {
    format!("{{00000000-0000-0000-0000-{priority:012}}}")
}

/// The `cfRule` extension that points a data bar at its x14 rule.
fn bar_ext(priority: u32) -> String {
    let id = bar_id(priority);
    format!("<extLst><ext uri=\"{{B025F937-C7B1-47D3-B67F-A62EFF666E3E}}\" xmlns:x14=\"{X14_NS}\"><x14:id>{id}</x14:id></ext></extLst>")
}

/// An x14 `cfvo`: unlike the 2006 one it has no `val` attribute, the value is an `xm:f` child.
pub(super) fn x14_cfvo(v: &CfValueKind) -> String {
    let (ty, val) = match v {
        CfValueKind::Min => return "<x14:cfvo type=\"min\"/>".into(),
        CfValueKind::Max => return "<x14:cfvo type=\"max\"/>".into(),
        CfValueKind::Number(n) => ("num", num(*n)),
        CfValueKind::Percent(n) => ("percent", num(*n)),
        CfValueKind::Percentile(n) => ("percentile", num(*n)),
        CfValueKind::Formula(f) => ("formula", text_to_file(f)),
    };
    format!("<x14:cfvo type=\"{ty}\"><xm:f>{}</xm:f></x14:cfvo>", esc(&val))
}

/// One `cfRule` element. The formulas generated for text, blank, error and date rules refer to the
/// top-left cell of all the rule's areas, the cell Excel reads relative references from.
pub(super) fn cf_rule_xml(cf: &CondFormat, priority: u32, out: &mut Out) -> String {
    let tl = RangeRef::top_left(&cf.ranges).map(|c| c.a1()).unwrap_or_else(|| "A1".into());
    let stop = if cf.stop_if_true { " stopIfTrue=\"1\"" } else { "" };
    let mut dxf = |st: &Style| dxf_id(&mut out.dxfs, st);
    let f = |x: &str| format!("<formula>{}</formula>", esc(&text_to_file(x)));
    let simple = |ty: &str, st: &Style, extra: &str, body: String, dxf: &mut dyn FnMut(&Style) -> u32| {
        format!("<cfRule type=\"{ty}\" dxfId=\"{}\" priority=\"{priority}\"{stop}{extra}>{body}</cfRule>", dxf(st))
    };
    match &cf.rule {
        CfRule::CellIs { op, a, b, style } => {
            let mut body = f(a);
            if let Some(b) = b {
                body.push_str(&f(b));
            }
            simple("cellIs", style, &format!(" operator=\"{}\"", cf_op_name(*op)), body, &mut dxf)
        }
        CfRule::Expression { formula, style } => simple("expression", style, "", f(formula), &mut dxf),
        CfRule::ContainsText { text, style } => simple(
            "containsText",
            style,
            &format!(" operator=\"containsText\" text=\"{}\"", esc_attr(text)),
            f(&format!("NOT(ISERROR(SEARCH({},{tl})))", quote(text))),
            &mut dxf,
        ),
        CfRule::NotContainsText { text, style } => simple(
            "notContainsText",
            style,
            &format!(" operator=\"notContains\" text=\"{}\"", esc_attr(text)),
            f(&format!("ISERROR(SEARCH({},{tl}))", quote(text))),
            &mut dxf,
        ),
        CfRule::BeginsWith { text, style } => simple(
            "beginsWith",
            style,
            &format!(" operator=\"beginsWith\" text=\"{}\"", esc_attr(text)),
            f(&format!("LEFT({tl},LEN({0}))={0}", quote(text))),
            &mut dxf,
        ),
        CfRule::EndsWith { text, style } => simple(
            "endsWith",
            style,
            &format!(" operator=\"endsWith\" text=\"{}\"", esc_attr(text)),
            f(&format!("RIGHT({tl},LEN({0}))={0}", quote(text))),
            &mut dxf,
        ),
        CfRule::Blanks { style } => simple("containsBlanks", style, "", f(&format!("LEN(TRIM({tl}))=0")), &mut dxf),
        CfRule::NoBlanks { style } => simple("notContainsBlanks", style, "", f(&format!("LEN(TRIM({tl}))>0")), &mut dxf),
        CfRule::Errors { style } => simple("containsErrors", style, "", f(&format!("ISERROR({tl})")), &mut dxf),
        CfRule::NoErrors { style } => simple("notContainsErrors", style, "", f(&format!("NOT(ISERROR({tl}))")), &mut dxf),
        CfRule::Duplicate { style } => simple("duplicateValues", style, "", String::new(), &mut dxf),
        CfRule::Unique { style } => simple("uniqueValues", style, "", String::new(), &mut dxf),
        CfRule::Top10 { bottom, percent, rank, style } => {
            let extra = format!("{}{} rank=\"{}\"", if *percent { " percent=\"1\"" } else { "" }, if *bottom { " bottom=\"1\"" } else { "" }, rank);
            simple("top10", style, &extra, String::new(), &mut dxf)
        }
        CfRule::AboveAverage { below, equal, std_dev, style } => {
            let mut extra = String::new();
            if *below {
                extra.push_str(" aboveAverage=\"0\"");
            }
            if *equal {
                extra.push_str(" equalAverage=\"1\"");
            }
            if *std_dev > 0 {
                let _ = write!(extra, " stdDev=\"{std_dev}\"");
            }
            simple("aboveAverage", style, &extra, String::new(), &mut dxf)
        }
        CfRule::TimePeriod { period, style } => {
            let d = format!("FLOOR({tl},1)");
            let body = match period.as_str() {
                "yesterday" => format!("{d}=TODAY()-1"),
                "tomorrow" => format!("{d}=TODAY()+1"),
                "last7Days" => format!("AND(TODAY()-{d}<=6,{d}<=TODAY())"),
                "thisMonth" => format!("AND(MONTH({tl})=MONTH(TODAY()),YEAR({tl})=YEAR(TODAY()))"),
                "lastMonth" => format!("AND(MONTH({tl})=MONTH(EDATE(TODAY(),0-1)),YEAR({tl})=YEAR(EDATE(TODAY(),0-1)))"),
                "nextMonth" => format!("AND(MONTH({tl})=MONTH(EDATE(TODAY(),0+1)),YEAR({tl})=YEAR(EDATE(TODAY(),0+1)))"),
                "thisWeek" => format!("AND(TODAY()-ROUNDDOWN({tl},0)<=WEEKDAY(TODAY())-1,ROUNDDOWN({tl},0)-TODAY()<=7-WEEKDAY(TODAY()))"),
                "lastWeek" => format!("AND(TODAY()-ROUNDDOWN({tl},0)>=(WEEKDAY(TODAY())),TODAY()-ROUNDDOWN({tl},0)<(WEEKDAY(TODAY())+7))"),
                "nextWeek" => format!("AND(ROUNDDOWN({tl},0)-TODAY()>(7-WEEKDAY(TODAY())),ROUNDDOWN({tl},0)-TODAY()<(15-WEEKDAY(TODAY())))"),
                _ => format!("{d}=TODAY()"),
            };
            simple("timePeriod", style, &format!(" timePeriod=\"{}\"", esc_attr(period)), f(&body), &mut dxf)
        }
        CfRule::ColorScale { stops } => {
            let mut b = String::from("<colorScale>");
            for (v, _) in stops {
                b.push_str(&cfvo_xml(v));
            }
            for (_, c) in stops {
                let _ = write!(b, "<color {}/>", color_attrs(c));
            }
            b.push_str("</colorScale>");
            format!("<cfRule type=\"colorScale\" priority=\"{priority}\"{stop}>{b}</cfRule>")
        }
        CfRule::DataBar { min, max, color, show_value, gradient, look } => {
            let own = look.as_deref().unwrap_or(&BarLook::OLD);
            // the lengths of a bar that has an extension are said there; here Excel leaves its first ones
            let lengths = if own.is_old() && *own != BarLook::OLD {
                format!(" minLength=\"{}\" maxLength=\"{}\"", own.min_length.min(100), own.max_length.min(100))
            } else {
                String::new()
            };
            format!(
                "<cfRule type=\"dataBar\" priority=\"{priority}\"{stop}><dataBar{lengths}{}>{}{}<color {}/></dataBar>{}</cfRule>",
                if *show_value { "" } else { " showValue=\"0\"" },
                cfvo_xml(min),
                cfvo_xml(max),
                bar_color(color),
                if *gradient && own.is_old() { String::new() } else { bar_ext(priority) }
            )
        }
        CfRule::IconSet { set, thresholds, reverse, show_value, look } => {
            let mut b = format!("<iconSet iconSet=\"{}\"", esc_attr(set));
            if *reverse {
                b.push_str(" reverse=\"1\"");
            }
            if !*show_value {
                b.push_str(" showValue=\"0\"");
            }
            b.push('>');
            for (step, strictly) in icon_steps(set, thresholds, look.as_deref()) {
                b.push_str(&above(cfvo_xml(&step), strictly));
            }
            b.push_str("</iconSet>");
            format!("<cfRule type=\"iconSet\" priority=\"{priority}\"{stop}>{b}</cfRule>")
        }
    }
}

fn bar_color(color: &Color) -> String {
    if *color == Color::Auto { "rgb=\"FF638EC6\"".to_string() } else { color_attrs(color) }
}

/// The steps of an icon set, one for each icon (CT_IconSet asks for as many `cfvo`), the first being the lower bound, and
/// whether a value has to be above each.
fn icon_steps(set: &str, thresholds: &[CfValueKind], look: Option<&IconLook>) -> Vec<(CfValueKind, bool)> {
    let (count, defaults) = (icon_count(set), default_icon_thresholds(set));
    let steps: Vec<CfValueKind> = match thresholds.len() {
        n if n == count => thresholds.to_vec(),
        n if n + 1 == count => defaults.into_iter().take(1).chain(thresholds.iter().cloned()).collect(),
        _ => defaults,
    };
    // what is said of the thresholds is listed as they are: the last ones are the same
    let above = look.map(|look| look.above.as_slice()).unwrap_or_default();
    let skip = steps.len().saturating_sub(above.len());
    steps.into_iter().enumerate().map(|(i, step)| (step, i.checked_sub(skip).and_then(|i| above.get(i)).copied().unwrap_or(false))).collect()
}

/// The x14 `dataBar` of a bar and all that Excel 2010 lets it say, left out where it is what the schema takes for granted.
/// `alone` is for a bar with no rule in the main section, where its colour would be.
fn bar_x14(cf: &CondFormat, alone: bool) -> Option<String> {
    let CfRule::DataBar { min, max, color, gradient, show_value, look } = &cf.rule else { return None };
    let look = look.as_deref().unwrap_or(&BarLook::OLD);
    let mut s = String::from("<x14:dataBar");
    let mut say = |name: &str, value: &str| {
        let _ = write!(s, " {name}=\"{value}\"");
    };
    if look.min_length != 10 {
        say("minLength", &look.min_length.min(100).to_string());
    }
    if look.max_length != 90 {
        say("maxLength", &look.max_length.min(100).to_string());
    }
    if !*show_value {
        say("showValue", "0");
    }
    if look.border.is_some() {
        say("border", "1");
    }
    if !*gradient {
        say("gradient", "0");
    }
    match look.direction {
        BarDirection::Context => {}
        BarDirection::LeftToRight => say("direction", "leftToRight"),
        BarDirection::RightToLeft => say("direction", "rightToLeft"),
    }
    if look.negative_fill.is_none() {
        say("negativeBarColorSameAsPositive", "1");
    }
    if look.negative_border.is_some() {
        say("negativeBarBorderColorSameAsPositive", "0");
    }
    match look.axis {
        BarAxis::Automatic => {}
        BarAxis::Middle => say("axisPosition", "middle"),
        BarAxis::None => say("axisPosition", "none"),
    }
    s.push('>');
    s.push_str(&if look.auto_min { "<x14:cfvo type=\"autoMin\"/>".to_string() } else { x14_cfvo(min) });
    s.push_str(&if look.auto_max { "<x14:cfvo type=\"autoMax\"/>".to_string() } else { x14_cfvo(max) });
    if alone {
        let _ = write!(s, "<x14:fillColor {}/>", bar_color(color));
    }
    let colors = [
        ("borderColor", look.border),
        ("negativeFillColor", look.negative_fill),
        ("negativeBorderColor", look.negative_border),
        ("axisColor", look.axis_color),
    ];
    for (name, color) in colors {
        if let Some(color) = color {
            let _ = write!(s, "<x14:{name} {}/>", bar_color(&color));
        }
    }
    s.push_str("</x14:dataBar>");
    Some(s)
}

/// The x14 rule the `cfRule` of a data bar links to, with how it looks; `None` for a bar the main section says all of, and
/// for other rules.
pub(super) fn linked_bar_x14(cf: &CondFormat, priority: u32) -> Option<String> {
    let CfRule::DataBar { gradient, look, .. } = &cf.rule else { return None };
    if *gradient && look.as_deref().is_none_or(BarLook::is_old) {
        return None;
    }
    Some(format!("<x14:cfRule type=\"dataBar\" id=\"{}\">{}</x14:cfRule>", bar_id(priority), bar_x14(cf, false)?))
}

/// The body of a rule of icons, bars or colours that only the x14 section can hold: a set of Excel 2010, icons chosen one by
/// one, or a threshold that refers to another sheet.
fn graded_x14(cf: &CondFormat, elsewhere: bool) -> Option<(&'static str, String)> {
    match &cf.rule {
        CfRule::IconSet { set, thresholds, reverse, show_value, look } => {
            let icons = look.as_deref().map(|look| look.icons.as_slice()).unwrap_or_default();
            if !elsewhere && icons.is_empty() && !matches!(set.as_str(), "3Stars" | "3Triangles" | "5Boxes") {
                return None;
            }
            let mut b = format!("<x14:iconSet iconSet=\"{}\"", esc_attr(set));
            for (name, on) in [(" showValue=\"0\"", !*show_value), (" reverse=\"1\"", *reverse), (" custom=\"1\"", !icons.is_empty())] {
                b.push_str(if on { name } else { "" });
            }
            b.push('>');
            for (step, strictly) in icon_steps(set, thresholds, look.as_deref()) {
                b.push_str(&above(x14_cfvo(&step), strictly));
            }
            for icon in icons {
                let (set, at) = icon.as_ref().map_or(("NoIcons", 0), |(set, at)| (set.as_str(), *at));
                let _ = write!(b, "<x14:cfIcon iconSet=\"{}\" iconId=\"{at}\"/>", esc_attr(set));
            }
            b.push_str("</x14:iconSet>");
            Some(("iconSet", b))
        }
        CfRule::DataBar { .. } if elsewhere => Some(("dataBar", bar_x14(cf, true)?)),
        CfRule::ColorScale { stops } if elsewhere => {
            let mut b = String::from("<x14:colorScale>");
            for (step, _) in stops {
                b.push_str(&x14_cfvo(step));
            }
            for (_, color) in stops {
                let _ = write!(b, "<x14:color {}/>", color_attrs(color));
            }
            b.push_str("</x14:colorScale>");
            Some(("colorScale", b))
        }
        _ => None,
    }
}

/// Whether formula `f` refers to a sheet other than `own`, and whether it refers to a 3-D span of
/// sheets.
fn sheet_refs(f: &str, own: &str) -> (bool, bool) {
    let Ok(e) = gridcraft_formula::parse(f.trim_start_matches('=')) else { return (false, false) };
    let refs = e.references();
    let other = refs.iter().any(|r| match &r.sheet {
        gridcraft_formula::SheetSel::Named(n) => !n.chars().flat_map(char::to_lowercase).eq(own.chars().flat_map(char::to_lowercase)),
        _ => false,
    });
    let span = refs.iter().any(|r| matches!(r.sheet, gridcraft_formula::SheetSel::Span(..)));
    (other, span)
}

/// The Excel 2010 form (`x14:cfRule`, `xm:f` formulas, inline `x14:dxf`) of a rule that refers to
/// another sheet, or that the main section has no words for; `None` for rules that belong there.
/// MS-XLSX 2.6.27 (CT_CfRule) forbids 3-D spans (`sheet-range-reference`) in `xm:f`, so a rule
/// with one stays in the main section.
pub(super) fn x14_cf_rule_xml(cf: &CondFormat, own: &str, priority: u32, out: &mut Out) -> Option<String> {
    let (ty, extra, formulas, style): (&str, String, Vec<&str>, &Style) = match &cf.rule {
        CfRule::CellIs { op, a, b, style } => {
            ("cellIs", format!(" operator=\"{}\"", cf_op_name(*op)), std::iter::once(a.as_str()).chain(b.as_deref()).collect(), style)
        }
        CfRule::Expression { formula, style } => ("expression", String::new(), vec![formula.as_str()], style),
        graded => {
            let refs: Vec<(bool, bool)> = graded.formulas().into_iter().map(|f| sheet_refs(f, own)).collect();
            let elsewhere = refs.iter().any(|&(other, _)| other) && !refs.iter().any(|&(_, span)| span);
            let (ty, body) = graded_x14(cf, elsewhere)?;
            out.x14_cf_rules += 1;
            let (stop, id) = (if cf.stop_if_true { " stopIfTrue=\"1\"" } else { "" }, x14_cf_rule_guid(out.x14_cf_rules));
            return Some(format!("<x14:cfRule type=\"{ty}\" priority=\"{priority}\"{stop} id=\"{id}\">{body}</x14:cfRule>"));
        }
    };
    let refs: Vec<(bool, bool)> = formulas.iter().map(|f| sheet_refs(f, own)).collect();
    if !refs.iter().any(|&(other, _)| other) || refs.iter().any(|&(_, span)| span) {
        return None;
    }
    out.x14_cf_rules += 1;
    let mut s = format!(
        "<x14:cfRule type=\"{ty}\" priority=\"{priority}\"{}{extra} id=\"{}\">",
        if cf.stop_if_true { " stopIfTrue=\"1\"" } else { "" },
        x14_cf_rule_guid(out.x14_cf_rules)
    );
    for f in formulas {
        let _ = write!(s, "<xm:f>{}</xm:f>", esc(&text_to_file(f)));
    }
    s.push_str(&dxf_xml("x14:dxf", style, &mut out.num_fmts));
    s.push_str("</x14:cfRule>");
    Some(s)
}

fn validation_formula(f: &str) -> String {
    let f = f.trim();
    if f.starts_with('"') {
        return esc(f);
    }
    esc(&text_to_file(f.strip_prefix('=').unwrap_or(f)))
}

pub(super) fn validation_xml(v: &Validation) -> String {
    let ty = match v.kind {
        ValidationKind::Any => "none",
        ValidationKind::Whole => "whole",
        ValidationKind::Decimal => "decimal",
        ValidationKind::List => "list",
        ValidationKind::Date => "date",
        ValidationKind::Time => "time",
        ValidationKind::TextLength => "textLength",
        ValidationKind::Custom => "custom",
    };
    let mut s = format!("<dataValidation type=\"{ty}\"");
    match v.error_style {
        ErrorStyle::Stop => {}
        ErrorStyle::Warning => s.push_str(" errorStyle=\"warning\""),
        ErrorStyle::Information => s.push_str(" errorStyle=\"information\""),
    }
    if v.op != CfOperator::Between && !matches!(v.kind, ValidationKind::List | ValidationKind::Custom | ValidationKind::Any) {
        let _ = write!(s, " operator=\"{}\"", cf_op_name(v.op));
    }
    if v.allow_blank {
        s.push_str(" allowBlank=\"1\"");
    }
    if !v.in_cell_dropdown {
        s.push_str(" showDropDown=\"1\"");
    }
    if v.show_input {
        s.push_str(" showInputMessage=\"1\"");
    }
    if v.show_error {
        s.push_str(" showErrorMessage=\"1\"");
    }
    for (a, t) in [("errorTitle", &v.error_title), ("error", &v.error_message), ("promptTitle", &v.input_title), ("prompt", &v.input_message)] {
        if !t.is_empty() {
            let _ = write!(s, " {a}=\"{}\"", esc_attr(t));
        }
    }
    let _ = write!(s, " sqref=\"{}\">", sqref(&v.ranges));
    if !v.f1.is_empty() {
        let _ = write!(s, "<formula1>{}</formula1>", validation_formula(&v.f1));
    }
    if let Some(f2) = v.f2.as_ref().filter(|f| !f.is_empty()) {
        let _ = write!(s, "<formula2>{}</formula2>", validation_formula(f2));
    }
    s.push_str("</dataValidation>");
    s
}
