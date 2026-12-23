//! Conditional formats written to ODS: the `calcext:conditional-formats` block of a sheet, the way
//! LibreOffice writes it, and the styles of the rules as named cell styles in `styles.xml`.
//!
//! A block holds the rules that stop at their first match, as LibreOffice applies them: a rule
//! that stops joins the next rule on the same ranges, and the block reads back with the same flags
//! (see `conditional` in the reader). A rule ODS cannot say is left out and named in the losses.

use std::collections::{BTreeSet, HashMap};

use craft_xml::esc_attr;
use gridcraft_core::CellRef;
use gridcraft_model::style::Theme;
use gridcraft_model::{
    Alignment, BarAxis, BarDirection, BarLook, Borders, CfOperator, CfRule, CfValueKind, Color, CondFormat, Fill, Font, IconLook, Sheet, Style,
    Underline, VertAlign,
};

use super::Ctx;
use super::Losses;
use super::styles::{align_h, alignment, borders, fill_props, indent_margin, with_rgb};
use super::validation::{body, sheet_ref};
use crate::ods::conditional::MAX_RANGES;

/// The named cell styles of the conditional formats, in the order written.
#[derive(Default)]
pub(super) struct CondStyles {
    /// The XML of each style, `styles.xml` ready.
    list: Vec<String>,
    /// The display name of each style, by its body.
    names: HashMap<String, String>,
}

impl CondStyles {
    /// The styles, one after another.
    pub(super) fn xml(&self) -> String {
        self.list.concat()
    }

    /// The display name of a style with these attributes and `body` (its properties), written once.
    fn name(&mut self, attrs: &str, body: &str) -> String {
        let key = format!("{attrs}|{body}");
        if let Some(name) = self.names.get(&key) {
            return name.clone();
        }
        let n = self.list.len() + 1;
        let display = format!("ConditionalStyle_{n}");
        self.list.push(format!(
            "<style:style style:name=\"ConditionalStyle_5f_{n}\" style:display-name=\"{display}\" style:family=\"table-cell\" style:parent-style-name=\"Default\"{attrs}>{body}</style:style>"
        ));
        self.names.insert(key, display.clone());
        display
    }
}

/// The `calcext:conditional-formats` element of a sheet, or nothing when it has no conditional
/// format that ODS can hold. `sheet_name` is the sheet's name in the document.
pub(super) fn sheet_block(ctx: &mut Ctx, sheet: &Sheet, sheet_name: &str) -> String {
    if sheet.cond_formats.is_empty() {
        return String::new();
    }
    let mut order: Vec<&CondFormat> = sheet.cond_formats.iter().collect();
    order.sort_by_key(|format| format.priority);
    let mut blocks: Vec<Vec<&CondFormat>> = Vec::new();
    for format in order {
        match blocks.last_mut() {
            Some(block) if block.last().is_some_and(|prev| joins(prev, format)) => block.push(format),
            _ => blocks.push(vec![format]),
        }
    }
    let sref = sheet_ref(sheet_name);
    let mut out = String::new();
    for block in &blocks {
        out.push_str(&block_xml(ctx, block, &sref));
    }
    if out.is_empty() { String::new() } else { format!("<calcext:conditional-formats>{out}</calcext:conditional-formats>") }
}

/// Whether `next` continues the block that `prev` ends: both are condition rules on the same ranges,
/// and `prev` stops at its first match.
fn joins(prev: &CondFormat, next: &CondFormat) -> bool {
    prev.stop_if_true && is_condition(&prev.rule) && is_condition(&next.rule) && prev.ranges == next.ranges
}

/// Whether a rule is a condition: one that applies a style to the cells it holds.
fn is_condition(rule: &CfRule) -> bool {
    matches!(
        rule,
        CfRule::CellIs { .. }
            | CfRule::Expression { .. }
            | CfRule::ContainsText { .. }
            | CfRule::NotContainsText { .. }
            | CfRule::BeginsWith { .. }
            | CfRule::EndsWith { .. }
            | CfRule::Errors { .. }
            | CfRule::NoErrors { .. }
            | CfRule::Duplicate { .. }
            | CfRule::Unique { .. }
            | CfRule::Top10 { .. }
            | CfRule::AboveAverage { .. }
            | CfRule::TimePeriod { .. }
    )
}

/// One `calcext:conditional-format` for a block of rules on the same ranges, or nothing when none of
/// the block's rules can be written.
fn block_xml(ctx: &mut Ctx, block: &[&CondFormat], sref: &str) -> String {
    let Some(first) = block.first() else { return String::new() };
    let Some(base) = first.ranges.first().map(|r| r.start) else {
        ctx.losses.features.insert("conditional formats without a range");
        return String::new();
    };
    let at = |cell: CellRef| format!("{sref}.{}", cell.a1());
    // A format keeps the ranges the reader keeps; the rest are named, and so are the formats past the
    // file's room for rules and ranges, which the reader would leave out.
    if first.ranges.len() > MAX_RANGES {
        ctx.losses.features.insert("ranges of a conditional format past the limit of a format");
    }
    let kept = first.ranges.len().min(MAX_RANGES);
    let targets: Vec<String> = first.ranges.iter().take(MAX_RANGES).map(|r| format!("{}:{}", at(r.start), at(r.end))).collect();
    if block.last().is_some_and(|last| last.stop_if_true) {
        ctx.losses.features.insert("stop-if-true rules");
    }
    let mut children = String::new();
    for format in block {
        let xml = child_xml(ctx, format, base, &at);
        if xml.is_empty() {
            continue;
        }
        if ctx.cond_room.take(kept) {
            children.push_str(&xml);
        } else {
            ctx.losses.features.insert("conditional formats past the file's limit of rules or ranges");
        }
    }
    if children.is_empty() {
        return String::new();
    }
    format!("<calcext:conditional-format calcext:target-range-address=\"{}\">{children}</calcext:conditional-format>", esc_attr(&targets.join(" ")))
}

/// The element of one rule in its block: a condition, a period, or a colour scale, data bar or
/// icon set. Empty when ODS cannot say the rule (the losses name why).
fn child_xml(ctx: &mut Ctx, format: &CondFormat, base: CellRef, at: &dyn Fn(CellRef) -> String) -> String {
    match &format.rule {
        CfRule::ColorScale { stops } => colour_scale(ctx, stops),
        CfRule::DataBar { min, max, color, gradient, show_value, look } => {
            data_bar(ctx, [min, max], color, (*gradient, *show_value), look.as_deref().unwrap_or(&BarLook::OLD))
        }
        CfRule::IconSet { set, thresholds, reverse, show_value, look } => {
            icon_set(ctx, set, thresholds, (*reverse, *show_value), look.as_deref().unwrap_or(&IconLook::default()))
        }
        CfRule::TimePeriod { period, style } => {
            let Some(date) = period_name(period) else {
                ctx.losses.features.insert("date periods ODS cannot state");
                return String::new();
            };
            let name = style_name(ctx, style);
            format!("<calcext:date-is calcext:style=\"{name}\" calcext:date=\"{date}\"/>")
        }
        rule => {
            let Some(value) = condition_value(ctx, rule) else { return String::new() };
            let name = match rule.style() {
                Some(style) => style_name(ctx, style),
                None => style_name(ctx, &Style::default()),
            };
            format!(
                "<calcext:condition calcext:apply-style-name=\"{name}\" calcext:value=\"{}\" calcext:base-cell-address=\"{}\"/>",
                esc_attr(&value),
                esc_attr(&at(base))
            )
        }
    }
}

/// The display name of the named style with `style`'s properties, written into `styles.xml`.
fn style_name(ctx: &mut Ctx, style: &Style) -> String {
    let body = dxf_body(&with_rgb(style, &ctx.wb.theme), &mut ctx.autos.fonts, &mut ctx.losses);
    let number = ctx.numbers.attr(style.num_fmt.as_str(), &mut ctx.losses);
    ctx.cond_styles.name(&number, &body)
}

/// The properties of a conditional style: only the ones the rule states, so the cell keeps the rest.
/// A font property is written when it differs from the default or the file stated it (`dxf_stated`);
/// a fill, border or alignment only when the rule sets one.
fn dxf_body(style: &Style, fonts: &mut BTreeSet<String>, losses: &mut Losses) -> String {
    let (font, stated, defaults) = (&style.font, &style.dxf_stated, Font::default());
    let mut text = String::new();
    if !font.name.is_empty() && (stated.name || font.name != defaults.name) {
        fonts.insert(font.name.clone());
        text.push_str(&format!(" style:font-name=\"{0}\" fo:font-family=\"'{0}'\"", esc_attr(&font.name)));
    }
    if stated.size || font.size != defaults.size {
        text.push_str(&format!(" fo:font-size=\"{}pt\"", font.size));
    }
    if font.bold || stated.bold {
        text.push_str(if font.bold { " fo:font-weight=\"bold\"" } else { " fo:font-weight=\"normal\"" });
    }
    if font.italic || stated.italic {
        text.push_str(if font.italic { " fo:font-style=\"italic\"" } else { " fo:font-style=\"normal\"" });
    }
    let underline = match font.underline {
        Underline::None if stated.underline => Some("none"),
        Underline::None => None,
        Underline::Double | Underline::DoubleAccounting => Some("double"),
        Underline::Single | Underline::SingleAccounting => Some("solid"),
    };
    if let Some(u) = underline {
        text.push_str(&format!(" style:text-underline-style=\"{u}\""));
    }
    if font.strike || stated.strike {
        text.push_str(if font.strike { " style:text-line-through-style=\"solid\"" } else { " style:text-line-through-style=\"none\"" });
    }
    if let Color::Rgb(c) = font.color {
        text.push_str(&format!(" fo:color=\"#{c:06x}\""));
    }
    match font.vert {
        VertAlign::Superscript => text.push_str(" style:text-position=\"super 58%\""),
        VertAlign::Subscript => text.push_str(" style:text-position=\"sub 58%\""),
        VertAlign::Baseline => {}
    }
    // An outline and a shadow are stated on, or off where the format says so, as the bold is above.
    if font.outline || stated.outline {
        text.push_str(if font.outline { " style:text-outline=\"true\"" } else { " style:text-outline=\"false\"" });
    }
    if font.shadow {
        text.push_str(" fo:text-shadow=\"1pt 1pt\"");
    } else if stated.shadow {
        text.push_str(" fo:text-shadow=\"none\"");
    }
    if font.condense || font.extend {
        losses.features.insert("condensed and extended fonts of conditional formats");
    }
    let mut cell = String::new();
    if style.fill != Fill::default() {
        cell.push_str(&fill_props(style, losses));
    }
    if style.borders != Borders::default() {
        cell.push_str(&borders(&style.borders));
    }
    let mut para = String::new();
    if style.align != Alignment::default() {
        cell.push_str(&alignment(&style.align));
        if let Some(h) = align_h(style.align.h) {
            para.push_str(&format!(" fo:text-align=\"{h}\""));
        }
        if style.align.indent > 0 {
            para.push_str(&indent_margin(style.align.indent));
        }
    }
    // An unlocked hidden cell has no spelling in ODS: it is written unlocked, and the save names it.
    let protect = match (style.protection.locked, style.protection.hidden) {
        (true, false) => None,
        (false, false) => Some("none"),
        (true, true) => Some("hidden-and-protected"),
        (false, true) => {
            losses.features.insert("unlocked hidden cells of conditional formats");
            Some("none")
        }
    };
    if let Some(p) = protect {
        cell.push_str(&format!(" style:cell-protect=\"{p}\""));
    }
    let mut body = format!("<style:table-cell-properties{cell}/><style:text-properties{text}/>");
    if !para.is_empty() {
        body.push_str(&format!("<style:paragraph-properties{para}/>"));
    }
    body
}

/// The ODS spelling of a period (`last7Days` is `last-7-days`), when ODS has one.
fn period_name(period: &str) -> Option<&'static str> {
    Some(match period {
        "today" => "today",
        "yesterday" => "yesterday",
        "tomorrow" => "tomorrow",
        "last7Days" => "last-7-days",
        "lastWeek" => "last-week",
        "thisWeek" => "this-week",
        "nextWeek" => "next-week",
        "lastMonth" => "last-month",
        "thisMonth" => "this-month",
        "nextMonth" => "next-month",
        _ => return None,
    })
}

/// The `calcext:value` of a condition rule, as LibreOffice spells it, or `None` when it cannot be
/// written (the losses name the reason).
fn condition_value(ctx: &mut Ctx, rule: &CfRule) -> Option<String> {
    let value = match rule {
        CfRule::CellIs { op, a, b: None, .. } if !matches!(op, CfOperator::Between | CfOperator::NotBetween) => {
            format!("{}{}", operator(*op), formula(ctx, a)?)
        }
        CfRule::CellIs { op: CfOperator::Between, a, b: Some(b), .. } => format!("between({},{})", formula(ctx, a)?, formula(ctx, b)?),
        CfRule::CellIs { op: CfOperator::NotBetween, a, b: Some(b), .. } => format!("not-between({},{})", formula(ctx, a)?, formula(ctx, b)?),
        // A range takes two formulas and a comparison one: any other pairing has no spelling in ODS.
        CfRule::CellIs { .. } => {
            ctx.losses.features.insert("comparisons with the wrong number of formulas");
            return None;
        }
        CfRule::Expression { formula: f, .. } => format!("formula-is({})", formula(ctx, f)?),
        CfRule::ContainsText { text, .. } => format!("contains-text({})", text_literal(text)),
        CfRule::NotContainsText { text, .. } => format!("not-contains-text({})", text_literal(text)),
        CfRule::BeginsWith { text, .. } => format!("begins-with({})", text_literal(text)),
        CfRule::EndsWith { text, .. } => format!("ends-with({})", text_literal(text)),
        CfRule::Errors { .. } => "is-error".into(),
        CfRule::NoErrors { .. } => "is-no-error".into(),
        CfRule::Duplicate { .. } => "duplicate".into(),
        CfRule::Unique { .. } => "unique".into(),
        CfRule::Top10 { bottom, percent, rank, .. } => match (bottom, percent) {
            (false, false) => format!("top-elements({rank})"),
            (true, false) => format!("bottom-elements({rank})"),
            (false, true) => format!("top-percent({rank})"),
            (true, true) => format!("bottom-percent({rank})"),
        },
        CfRule::AboveAverage { below, equal, std_dev, .. } => {
            if *std_dev != 0 {
                ctx.losses.features.insert("averages with a standard deviation");
                return None;
            }
            match (below, equal) {
                (false, false) => "above-average".into(),
                (true, false) => "below-average".into(),
                (false, true) => "above-equal-average".into(),
                (true, true) => "below-equal-average".into(),
            }
        }
        CfRule::Blanks { .. } | CfRule::NoBlanks { .. } => {
            ctx.losses.features.insert("blank-cell rules");
            return None;
        }
        CfRule::TimePeriod { .. } | CfRule::ColorScale { .. } | CfRule::DataBar { .. } | CfRule::IconSet { .. } => return None,
    };
    Some(value)
}

/// A text as an OpenFormula string literal: in quotes, each quote inside it doubled.
fn text_literal(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// The operator of a single-value comparison, in the spelling of LibreOffice's values.
fn operator(op: CfOperator) -> &'static str {
    match op {
        CfOperator::Equal => "=",
        CfOperator::NotEqual => "!=",
        CfOperator::Greater => ">",
        CfOperator::GreaterOrEqual => ">=",
        CfOperator::Less => "<",
        CfOperator::LessOrEqual => "<=",
        CfOperator::Between => "between",
        CfOperator::NotBetween => "not-between",
    }
}

/// A formula of the rule as OpenFormula text, or `None` (named in the losses) when it has none.
fn formula(ctx: &mut Ctx, a1: &str) -> Option<String> {
    let text = body(a1);
    if text.is_none() {
        ctx.losses.features.insert("conditional formulas ODS cannot state");
    }
    text
}

/// A threshold as its type and value in the file's spelling.
fn threshold(ctx: &mut Ctx, kind: &CfValueKind) -> Option<(&'static str, String)> {
    Some(match kind {
        CfValueKind::Min => ("minimum", "0".into()),
        CfValueKind::Max => ("maximum", "0".into()),
        CfValueKind::Number(v) => ("number", v.to_string()),
        CfValueKind::Percent(v) => ("percent", v.to_string()),
        CfValueKind::Percentile(v) => ("percentile", v.to_string()),
        CfValueKind::Formula(f) => ("formula", format!("={}", formula(ctx, f)?)),
    })
}

/// The hex spelling of a colour a colour scale or data bar states: its RGB in the workbook's theme.
/// An automatic colour has no RGB, so it is written as black and the losses name it.
fn hex(color: &Color, theme: &Theme, losses: &mut Losses) -> String {
    match color.hex(theme) {
        Some(hex) => hex.to_ascii_lowercase(),
        None => {
            losses.features.insert("automatic colours of colour scales and data bars, written as black");
            "#000000".into()
        }
    }
}

/// A `calcext:color-scale` of two or three colours.
fn colour_scale(ctx: &mut Ctx, stops: &[(CfValueKind, Color)]) -> String {
    if !(2..=3).contains(&stops.len()) {
        ctx.losses.features.insert("colour scales of more than three colours");
        return String::new();
    }
    let wb = ctx.wb;
    let mut entries = String::new();
    for (kind, color) in stops {
        let Some((kind_name, value)) = threshold(ctx, kind) else { return String::new() };
        entries.push_str(&format!(
            "<calcext:color-scale-entry calcext:value=\"{}\" calcext:type=\"{kind_name}\" calcext:color=\"{}\"/>",
            esc_attr(&value),
            hex(color, &wb.theme, &mut ctx.losses)
        ));
    }
    format!("<calcext:color-scale>{entries}</calcext:color-scale>")
}

/// One end of a data bar as its type and value; an automatic one is zero where no value goes past it.
fn bar_end(ctx: &mut Ctx, kind: &CfValueKind, auto: bool) -> Option<(&'static str, String)> {
    match kind {
        CfValueKind::Min if auto => Some(("auto-minimum", "0".into())),
        CfValueKind::Max if auto => Some(("auto-maximum", "0".into())),
        _ => threshold(ctx, kind),
    }
}

/// A `calcext:data-bar`: its two ends, its colours, its lengths, its axis, whether it fades and whether it shows the
/// values. ODS has no border for it and no direction of its own.
fn data_bar(ctx: &mut Ctx, [min, max]: [&CfValueKind; 2], color: &Color, (gradient, show_value): (bool, bool), look: &BarLook) -> String {
    let (Some(low), Some(high)) = (bar_end(ctx, min, look.auto_min), bar_end(ctx, max, look.auto_max)) else { return String::new() };
    let theme = &ctx.wb.theme;
    let losses = &mut ctx.losses;
    if look.border.is_some() || look.negative_border.is_some() {
        losses.features.insert("borders of data bars");
    }
    if look.direction != BarDirection::Context {
        losses.features.insert("directions of data bars");
    }
    let mut attrs = String::new();
    if !gradient {
        attrs.push_str(" calcext:gradient=\"false\"");
    }
    if !show_value {
        attrs.push_str(" calcext:show-value=\"false\"");
    }
    attrs.push_str(&format!(" calcext:min-length=\"{}\" calcext:max-length=\"{}\"", look.min_length, look.max_length));
    attrs.push_str(&format!(" calcext:negative-color=\"{}\"", hex(look.negative_fill.as_ref().unwrap_or(color), theme, losses)));
    match look.axis {
        BarAxis::Automatic => {}
        BarAxis::Middle => attrs.push_str(" calcext:axis-position=\"middle\""),
        BarAxis::None => attrs.push_str(" calcext:axis-position=\"none\""),
    }
    attrs.push_str(&format!(" calcext:positive-color=\"{}\"", hex(color, theme, losses)));
    if let Some(axis) = &look.axis_color {
        attrs.push_str(&format!(" calcext:axis-color=\"{}\"", hex(axis, theme, losses)));
    }
    let entries = [low, high].iter().map(|(kind, value)| entry(kind, value, "")).collect::<String>();
    format!("<calcext:data-bar{attrs}>{entries}</calcext:data-bar>")
}

/// One `calcext:formatting-entry` with `attrs`, what an icon set says of it.
fn entry(kind: &str, value: &str, attrs: &str) -> String {
    format!("<calcext:formatting-entry{attrs} calcext:value=\"{}\" calcext:type=\"{kind}\"/>", esc_attr(value))
}

/// A `calcext:icon-set`: its set name, one threshold per icon, and its icons where they are chosen one by one.
/// LibreOffice writes whether the values show on the first entry only. It has no reverse order, so the icons of a
/// reversed set are written one by one.
fn icon_set(ctx: &mut Ctx, set: &str, thresholds: &[CfValueKind], (reverse, show_value): (bool, bool), look: &IconLook) -> String {
    let steps = u8::try_from(thresholds.len()).unwrap_or(u8::MAX);
    let mut icons = look.icons.clone();
    if icons.is_empty() && reverse {
        icons = (0..steps).map(|level| Some((set.to_string(), level))).collect();
    }
    if reverse {
        icons.reverse();
    }
    let mut parts = String::new();
    for icon in &icons {
        let (name, level) = icon.as_ref().map_or((set, -1), |(name, level)| (name.as_str(), i16::from(*level)));
        parts.push_str(&format!(
            "<calcext:custom-iconset calcext:custom-iconset-name=\"{}\" calcext:custom-iconset-index=\"{level}\"/>",
            esc_attr(name)
        ));
    }
    for (i, kind) in thresholds.iter().enumerate() {
        let Some((kind_name, value)) = threshold(ctx, kind) else { return String::new() };
        let mut attrs = String::new();
        if i == 0 && !show_value {
            attrs.push_str(" calcext:show-value=\"false\"");
        }
        if look.above.get(i) == Some(&true) {
            attrs.push_str(" calcext:greater_equal=\"false\"");
        }
        parts.push_str(&entry(kind_name, &value, &attrs));
    }
    if thresholds.is_empty() {
        ctx.losses.features.insert("icon sets without thresholds");
        return String::new();
    }
    let custom = if icons.is_empty() { "" } else { " calcext:custom=\"true\"" };
    format!("<calcext:icon-set calcext:icon-set-type=\"{}\"{custom}>{parts}</calcext:icon-set>", esc_attr(set))
}
