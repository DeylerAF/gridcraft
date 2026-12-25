use super::filter_dates::{self, Period, date_serial};
use super::sort::sort_key;
use super::{
    AutoFilter, CellRef, EngineError, FilterCriterion, Json, Ordering, RangeRef, Result, Session, Sheet, Value, Workbook, bad, bool_param, col_param,
    data_target, edit, json, str_param,
};
use gridcraft_core::date::{DateSystem, datetime_from_serial};
use gridcraft_model::{Color, DateGroup, DynamicKind};
use std::collections::HashMap;

// ---------------------------------------------------------------- filter

/// Toggles an AutoFilter on the active table or worksheet selection.
pub(super) fn toggle_filter(s: &mut Session, p: &Json) -> Result<Json> {
    let (sheet, r) = data_target(s, p, "data.filter")?;
    crate::cmd::refuse_unless_allowed(s, sheet, "Filtering", |p| p.autofilter)?;
    // The active cell belongs to the active sheet: on another sheet the table is the one at `range`.
    let at = if sheet == s.doc()?.wb.active_sheet() { s.doc()?.selection.active } else { r.start };
    let has = s.doc()?.wb.sheet(sheet).is_some_and(|sh| sh.autofilter.is_some());
    let in_table = s.doc()?.wb.sheet(sheet).and_then(|sh| sh.table_at(at).map(|t| t.name.clone()));
    if let Some(name) = in_table {
        // An explicit range over part of the table is refused, as when installing a filter on it.
        if p.get("range").is_some()
            && let Some(sh) = s.doc()?.wb.sheet(sheet)
            && let Some(t) = sh.tables.iter().find(|t| t.name == name)
            && t.range.intersects(&r)
            && !(t.header_row
                && t.range.start.row == r.start.row
                && t.range.contains(r.start)
                && t.range.contains(r.end)
                && r.start.col == t.range.start.col
                && r.end.col == t.range.end.col
                && t.data_range().is_none_or(|data| r.end.row >= data.end.row))
        {
            return Err(bad("data.filter", "a filter range can't overlap a table; filter inside the table instead"));
        }
        return edit(s, |cx| {
            let sh = cx.sheet_mut(sheet)?;
            let filtered: Vec<u32> = sh.rows.keys().copied().filter(|r| sh.is_row_filtered(*r)).collect();
            let mut cleared = false;
            if let Some(t) = sh.tables.iter_mut().find(|t| t.name == name) {
                if t.filter_button {
                    t.filter_button = false;
                    t.filter.clear();
                    // The sheet AutoFilter hosted on this table's header row is the table's filter too.
                    cleared = sh.autofilter.as_ref().is_some_and(|af| af.range.start.row == t.range.start.row && af.range.intersects(&t.range));
                } else {
                    show_buttons(t);
                }
            }
            if cleared {
                sh.autofilter = None;
                for r in filtered {
                    if let Some(info) = sh.rows.get_mut(&r) {
                        info.hidden = false;
                    }
                }
                // Rows another table's criteria hide stay hidden: evaluate each such table's saved
                // criteria through the live filter, then hide the union once (a later table would
                // unhide what an earlier one excluded) and take the filter off again.
                let others: Vec<(RangeRef, Vec<(u32, FilterCriterion)>)> =
                    sh.tables.iter().filter(|t| !t.filter.is_empty()).map(|t| (t.range, t.filter.clone())).collect();
                let mut excluded: std::collections::HashSet<u32> = std::collections::HashSet::new();
                for (range, criteria) in others {
                    if let Some(sh) = cx.wb.sheet_mut(sheet) {
                        sh.autofilter = Some(AutoFilter { range, criteria, no_button: vec![] });
                    }
                    apply_filter(&mut cx.wb, sheet);
                    if let Some(sh) = cx.wb.sheet(sheet) {
                        excluded.extend((range.start.row.saturating_add(1)..=range.end.row).filter(|r| sh.is_row_hidden(*r)));
                    }
                }
                if let Some(sh) = cx.wb.sheet_mut(sheet) {
                    sh.autofilter = None;
                    for r in excluded {
                        sh.rows.entry(r).or_default().hidden = true;
                    }
                }
                cx.structural = true;
            }
            Ok(Json::Null)
        });
    }
    if has {
        return edit(s, |cx| {
            let sh = cx.sheet_mut(sheet)?;
            // Reveal only rows the filter hid; rows hidden by hand or by a collapsed group stay hidden.
            let filtered: Vec<u32> = sh.rows.keys().copied().filter(|r| sh.is_row_filtered(*r)).collect();
            sh.autofilter = None;
            for r in filtered {
                if let Some(info) = sh.rows.get_mut(&r) {
                    info.hidden = false;
                }
            }
            cx.structural = true;
            Ok(json!({"filter": false}))
        });
    }
    install_filter(s, p)
}

/// Turns the filter buttons of a table on, in every column of it.
pub(crate) fn show_buttons(t: &mut gridcraft_model::Table) {
    t.filter_button = true;
    for column in &mut t.columns {
        column.no_button = None;
    }
}

/// Turn a sheet AutoFilter on over `p.range`, or over the data range of the selection.
///
/// A sheet AutoFilter never overlaps a table, because a file can't hold one (Excel refuses
/// `Range("A1:C8").AutoFilter` over part of a table, and from a cell outside a table it leaves the
/// table's cells out of the region). Inside a table the filter covers the table from its header
/// row, which is saved as the table's own filter, and takes over the criteria the table already
/// had so there is one filter to save.
fn install_filter(s: &mut Session, p: &Json) -> Result<Json> {
    let (sheet, mut r) = data_target(s, p, "data.filter")?;
    {
        let d = s.doc()?;
        let sh = d.wb.active().ok_or(EngineError::NoDocument)?;
        if p.get("range").is_none() && sh.table_at(d.selection.active).is_none() && d.selection.current().is_single() {
            r = crate::selection::current_region_outside_tables(sh, d.selection.active);
        }
        // A selected header row filters the data below it (#201).
        if p.get("range").is_none() && r.height() == 1 {
            let region = match sh.table_at(r.start) {
                Some(t) => t.data_range().map(|dr| RangeRef::new(t.range.start, dr.end)).unwrap_or(t.range),
                None => crate::selection::current_region_outside_tables(sh, r.start),
            };
            if region.end.row > r.end.row {
                r = RangeRef::new(r.start, CellRef::new(region.end.row, r.end.col));
            }
        }
    }
    let Some(sh) = s.doc()?.wb.sheet(sheet) else { return Err(EngineError::NoDocument) };
    // The table whose header row the filter starts on, when it lies inside that table.
    let host =
        sh.tables.iter().position(|t| t.header_row && t.range.start.row == r.start.row && t.range.contains(r.start) && t.range.contains(r.end));
    if host.is_none() && sh.tables.iter().any(|t| t.range.intersects(&r)) {
        return Err(bad("data.filter", "a filter range can't overlap a table; filter inside the table instead"));
    }
    // A narrower range would leave out the table's criteria on the columns it doesn't cover, and saving would drop them.
    if let Some(t) = host.and_then(|i| sh.tables.get(i)) {
        if t.data_range().is_some_and(|data| r.end.row < data.end.row) {
            return Err(bad("data.filter", "filter the table's full data range"));
        }
        let shift = r.start.col.saturating_sub(t.range.start.col);
        if t.filter.iter().any(|(o, _)| o.checked_sub(shift).is_none_or(|c| c >= r.width())) {
            return Err(bad("data.filter", "the table is filtered on a column this range leaves out; filter the table's full width"));
        }
    }
    edit(s, |cx| {
        let sh = cx.sheet_mut(sheet)?;
        let mut criteria = vec![];
        if let Some(t) = host.and_then(|i| sh.tables.get_mut(i)) {
            // The criteria are saved with the table only while its filter buttons are on.
            show_buttons(t);
            let shift = r.start.col.saturating_sub(t.range.start.col);
            criteria = std::mem::take(&mut t.filter).into_iter().filter_map(|(o, c)| Some((o.checked_sub(shift)?, c))).collect();
        }
        sh.autofilter = Some(AutoFilter { range: r, criteria, no_button: vec![] });
        Ok(json!({"filter": true, "range": r.a1()}))
    })
}

/// Applies, updates, or clears an AutoFilter criterion on a column.
///
/// With `table`, the filter of that table: a sheet can have several tables with their own filters, and
/// only one of them can be the sheet's AutoFilter.
pub(super) fn filter_by(s: &mut Session, p: &Json) -> Result<Json> {
    let sheet = s.doc()?.wb.active_sheet();
    let date_sys = s.doc()?.wb.date_system;
    crate::cmd::refuse_unless_allowed(s, sheet, "Filtering", |p| p.autofilter)?;
    if let Some(table) = str_param(p, "table") {
        return filter_table_by(s, p, sheet, table);
    }
    let Some(sh) = s.doc()?.wb.sheet(sheet) else { return Err(EngineError::NoDocument) };
    let af = match &sh.autofilter {
        Some(a) => a.clone(),
        None => {
            install_filter(s, &json!({}))?;
            s.doc()?.wb.sheet(sheet).and_then(|sh| sh.autofilter.clone()).ok_or_else(|| EngineError::Other("no filter".into()))?
        }
    };
    let col = match col_param(p.get("column"), af.range.start.col) {
        Some(c) => c,
        // A number too large to be a column is outside the filter range, not a missing parameter.
        None if p.get("column").is_some_and(|v| v.as_u64().is_some()) => return Err(bad("data.filterBy", "column outside the filter range")),
        None => return Err(bad("data.filterBy", "missing `column`")),
    };
    if col < af.range.start.col || col > af.range.end.col {
        return Err(bad("data.filterBy", "column outside the filter range"));
    }
    let off = col - af.range.start.col;
    let crit = criterion_param(p, date_sys, crate::cmd::edit::typing_region(s, p))?;
    edit(s, |cx| {
        let sh = cx.sheet_mut(sheet)?;
        if let Some(a) = sh.autofilter.as_mut() {
            a.criteria.retain(|(o, _)| *o != off);
            if let Some(c) = crit.clone() {
                a.criteria.push((off, c));
            }
        }
        apply_filter(&mut cx.wb, sheet);
        cx.structural = true;
        Ok(Json::Null)
    })?;
    hidden_rows(s, sheet)
}

/// `data.filterBy` on the filter of the table `name`, wherever that filter is kept.
fn filter_table_by(s: &mut Session, p: &Json, sheet: usize, name: &str) -> Result<Json> {
    let date_sys = s.doc()?.wb.date_system;
    let (table, column) = {
        let sh = s.doc()?.wb.sheet(sheet).ok_or(EngineError::NoDocument)?;
        let t = sh.tables.iter().find(|t| t.name.eq_ignore_ascii_case(name));
        let t = t.ok_or_else(|| EngineError::Other(format!("There's no table named {name} on this sheet.")))?;
        if !t.header_row {
            return Err(bad("data.filterBy", "a table without its header row has no filter"));
        }
        let col = match col_param(p.get("column"), t.range.start.col) {
            Some(c) => c,
            None if p.get("column").is_some_and(|v| v.as_u64().is_some()) => return Err(bad("data.filterBy", "column outside the filter range")),
            None => return Err(bad("data.filterBy", "missing `column`")),
        };
        let column = col.checked_sub(t.range.start.col).and_then(|i| t.columns.get(i as usize));
        let column = column.ok_or_else(|| bad("data.filterBy", "column outside the filter range"))?;
        (t.name.clone(), column.name.clone())
    };
    let crit = criterion_param(p, date_sys, crate::cmd::edit::typing_region(s, p))?;
    edit(s, |cx| {
        set_table_criterion(&mut cx.wb, sheet, &table, &column, crit.clone());
        cx.structural = true;
        Ok(Json::Null)
    })?;
    hidden_rows(s, sheet)
}

fn hidden_rows(s: &Session, sheet: usize) -> Result<Json> {
    let hidden = s.doc()?.wb.sheet(sheet).map(|sh| sh.rows.values().filter(|r| r.hidden).count()).unwrap_or(0);
    Ok(json!({"hiddenRows": hidden}))
}

/// The criterion that the parameters of `data.filterBy` ask for; `None` takes the column's away.
/// `sys` is the workbook's date system, which a `dynamic` period is counted in.
fn criterion_param(p: &Json, sys: DateSystem, region: Option<&gridcraft_core::Region>) -> Result<Option<FilterCriterion>> {
    if bool_param(p, "clear").unwrap_or(false) {
        return Ok(None);
    }
    let dates = date_params(p)?;
    if let Some(vals) = p.get("values").and_then(Json::as_array) {
        let mut values: Vec<String> = vals.iter().map(crate::cmd::edit::json_to_input).collect();
        let identities: Vec<String> = p
            .get("identities")
            .and_then(Json::as_array)
            .map(|arr| arr.iter().filter_map(Json::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        // Callers such as programmatic `data.filterBy` pass `values` without `blanks`;
        // since whitespace-only text belongs to the dropdown's `(Blanks)` group, include blanks
        // automatically unless the caller explicitly passed `blanks`.
        let blanks = bool_param(p, "blanks").unwrap_or_else(|| values.iter().any(|v| v.trim().is_empty()));
        values.retain(|v| !v.trim().is_empty());
        Ok(Some(FilterCriterion::Values { values, blanks, identities, dates, calendar_type: None }))
    } else if !dates.is_empty() {
        let blanks = bool_param(p, "blanks").unwrap_or(false);
        Ok(Some(FilterCriterion::Values { values: vec![], blanks, identities: vec![], dates, calendar_type: None }))
    } else if let Some(c) = p.get("custom") {
        // A value typed in the session's region (`regional: true`) is compared as its en-US number or text;
        // a JSON number is already en-US (see `regional_read`).
        let value = |key: &str| {
            let v = c.get(key);
            let text = v.map(crate::cmd::edit::json_to_input).unwrap_or_default();
            match v.and_then(|v| crate::cmd::edit::regional_read(v, region)) {
                Some(r) => crate::cmd::edit::canonical_input(&text, sys, r),
                None => text,
            }
        };
        let a = (c.get("op").and_then(Json::as_str).unwrap_or("=").to_string(), value("value"));
        let b = c.get("op2").and_then(Json::as_str).map(|o| (o.to_string(), value("value2")));
        Ok(Some(FilterCriterion::Custom { a, b, and: c.get("and").and_then(Json::as_bool).unwrap_or(true) }))
    } else if let Some(t) = p.get("top") {
        Ok(Some(FilterCriterion::Top10 {
            bottom: t.get("bottom").and_then(Json::as_bool).unwrap_or(false),
            percent: t.get("percent").and_then(Json::as_bool).unwrap_or(false),
            count: t.get("count").and_then(Json::as_u64).unwrap_or(10) as u32,
        }))
    } else if let Some(name) = str_param(p, "dynamic") {
        let kind = DynamicKind::from_schema(name)
            .ok_or_else(|| bad("data.filterBy", "dynamic takes a period such as today, thisMonth, lastQuarter, yearToDate, Q1 or M12"))?;
        // The bounds are those of the period as it is today, which is what the file keeps for it.
        let bounds = Period::of(sys, filter_dates::today(sys), kind).and_then(Period::bounds);
        Ok(Some(FilterCriterion::Dynamic {
            kind,
            val: bounds.map(|(first, _)| first),
            max_val: bounds.map(|(_, last)| last),
            val_iso: None,
            max_val_iso: None,
        }))
    } else if let Some(c) = p.get("color") {
        color_param(c).map(Some)
    } else {
        Ok(bool_param(p, "aboveAverage").map(FilterCriterion::AboveAverage))
    }
}

/// The date-tree items of `data.filterBy`'s `dates`: `2024`, `2024-03` or `2024-03-15`.
fn date_params(p: &Json) -> Result<Vec<DateGroup>> {
    let Some(items) = p.get("dates") else { return Ok(vec![]) };
    let items = items.as_array().ok_or_else(|| bad("data.filterBy", "dates takes a list of YYYY, YYYY-MM or YYYY-MM-DD"))?;
    items
        .iter()
        .map(|v| v.as_str().and_then(filter_dates::group_from_text).ok_or_else(|| bad("data.filterBy", "dates takes YYYY, YYYY-MM or YYYY-MM-DD")))
        .collect()
}

/// The colour criterion of `data.filterBy`'s `color`: `{fill: "#RRGGBB" | "none"}` or
/// `{font: "#RRGGBB" | "auto"}`. `none` and `auto` are `Color::Auto`.
fn color_param(c: &Json) -> Result<FilterCriterion> {
    if let Some(fill) = c.get("fill").and_then(Json::as_str) {
        Ok(FilterCriterion::FillColor(color_text(fill, "none")?))
    } else if let Some(font) = c.get("font").and_then(Json::as_str) {
        Ok(FilterCriterion::FontColor(color_text(font, "auto")?))
    } else {
        Err(bad("data.filterBy", "color takes fill (#RRGGBB or none) or font (#RRGGBB or auto)"))
    }
}

fn color_text(text: &str, automatic: &str) -> Result<Color> {
    if text.trim().eq_ignore_ascii_case(automatic) {
        return Ok(Color::Auto);
    }
    Color::from_hex(text).ok_or_else(|| bad("data.filterBy", "a colour is #RRGGBB, or none or auto where it says so"))
}

/// Character-wise Unicode lowercase key matching `gridcraft_core::compare_text`'s final tie-breaker
/// (avoiding `str::to_lowercase`'s context-sensitive Greek final sigma).
fn filter_case_key(s: &str) -> String {
    s.chars().flat_map(char::to_lowercase).collect()
}

/// Does a value pass a custom comparison (`>`, `=*abc*`, `<>x`…)?
fn custom_ok(v: &Value, text: &str, op: &str, crit: &str) -> bool {
    let num = gridcraft_core::parse::parse_number_text(crit);
    let cmp = match (v.as_f64(), num) {
        (Some(a), Some(b)) => a.partial_cmp(&b),
        // A numeric ordering comparison only matches numbers; blanks and text never do.
        (None, Some(_)) if matches!(op, "<" | "<=" | ">" | ">=") => None,
        _ => {
            let (lhs, rhs) = if matches!(op, "=" | "<>") { (text.trim(), crit.trim()) } else { (text, crit) };
            Some(gridcraft_core::compare_text(lhs, rhs))
        }
    };
    let wild = || crate::cmd::edit::wildcard(&text.trim().to_lowercase(), &crit.trim().to_lowercase());
    match op {
        "=" => {
            if crit.contains(['*', '?']) {
                wild()
            } else {
                cmp == Some(Ordering::Equal)
            }
        }
        "<>" => {
            if crit.contains(['*', '?']) {
                !wild()
            } else {
                cmp != Some(Ordering::Equal)
            }
        }
        ">" => cmp == Some(Ordering::Greater),
        "<" => cmp == Some(Ordering::Less),
        ">=" => matches!(cmp, Some(Ordering::Greater | Ordering::Equal)),
        "<=" => matches!(cmp, Some(Ordering::Less | Ordering::Equal)),
        "beginsWith" => text.to_lowercase().starts_with(&crit.to_lowercase()),
        "endsWith" => text.to_lowercase().ends_with(&crit.to_lowercase()),
        "contains" => text.to_lowercase().contains(&crit.to_lowercase()),
        "notContains" => !text.to_lowercase().contains(&crit.to_lowercase()),
        _ => true,
    }
}

/// Whether a `Values` criterion includes blank and whitespace-only cells, including legacy saved criteria.
fn values_include_blanks(values: &[String], blanks: bool) -> bool {
    blanks || values.iter().any(|x| x.trim().is_empty())
}

/// Percent-encodes arbitrary text into ASCII `[A-Za-z0-9_.-%]` so composite checklist identity
/// tokens never collide on `:` delimiters and serialize cleanly inside XML attributes.
fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            out.push(b as char);
        } else {
            let _ = std::fmt::Write::write_fmt(&mut out, format_args!("%{b:02X}"));
        }
    }
    out
}

/// Decodes `pct_encode` output; `None` when it is not valid UTF-8.
fn pct_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Splits a stored identity remainder `<kind>:<val>:<eff>[:<tail>]` into its base key and tail, re-folding the
/// value parts with the Unicode case key. Identities saved with ASCII-only folding (#2912) then compare equal to
/// the current base of every row the dropdown groups under that entry; already-folded identities are unchanged.
fn normalized_identity_base(rest: &str) -> Option<(String, Option<&str>)> {
    let fold = |enc: &str| pct_decode(enc).map_or_else(|| enc.to_string(), |t| pct_encode(&filter_case_key(&t)));
    let mut parts = rest.splitn(4, ':');
    let (kind, val, eff) = (parts.next()?, parts.next()?, parts.next()?);
    Some((format!("{kind}:{}:{}", fold(val), fold(eff)), parts.next()))
}

/// Format-independent, mode-independent `<kind>:<encoded_value>` key of a non-blank cell.
fn typed_value_token(v: &Value) -> String {
    let fold = filter_case_key;
    let (kind, norm) = match v {
        Value::Number(n) => {
            let s = if *n == 0.0 { "0".to_string() } else { fold(v.display().trim()) };
            ("n", s)
        }
        Value::Text(t) => ("t", fold(t.trim())),
        Value::Bool(b) => ("b", if *b { "true".to_string() } else { "false".to_string() }),
        _ => ("e", fold(v.display().trim())),
    };
    format!("{kind}:{}", pct_encode(&norm))
}

/// Non-hidden formula text of `c` (independent of whether `sh.show_formulas` is currently enabled).
fn visible_formula_text<'a>(wb: &Workbook, sh: &'a Sheet, c: CellRef) -> Option<&'a str> {
    let f = sh.cell(c).and_then(|x| x.formula.as_ref())?;
    (!crate::display::formula_hidden(wb, sh, c)).then_some(f.text.as_str())
}

#[cfg(test)]
thread_local! {
    /// How often this thread formatted a cell value for the filter (tests check each cell is formatted once).
    static FORMAT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `v` (the value of `c`) through `c`'s number format, as the grid shows it. Callers format a cell
/// once and pass the text on: number formatting is the costly part of a filter row.
fn formatted_value(wb: &Workbook, sh: &Sheet, c: CellRef, v: &Value) -> String {
    #[cfg(test)]
    FORMAT_CALLS.with(|n| n.set(n.get() + 1));
    crate::display::value_text_as(wb, v, wb.styles.get(sh.style_id(c)).num_fmt.as_str())
}

/// What `c` shows given its formatted value `shown` (see [`crate::display::cell_text`]): its formula
/// when Show Formulas is on and the formula is not hidden, otherwise `shown`.
fn display_text<'a>(wb: &Workbook, sh: &Sheet, c: CellRef, shown: &'a str) -> std::borrow::Cow<'a, str> {
    match sh.show_formulas.then(|| visible_formula_text(wb, sh, c)).flatten() {
        Some(f) => std::borrow::Cow::Owned(format!("={f}")),
        None => std::borrow::Cow::Borrowed(shown),
    }
}

/// Mode-independent `<kind>:<val>:<eff_disp>` base key of a non-blank cell whose formatted value is `shown`.
///
/// Cells with distinct non-empty formatted displays (`42` vs `42.00`) stay distinct, whereas a cell
/// whose custom format displays only whitespace falls back to its underlying value (`42`), keeping
/// General `42` stable if later formatted as spaces.
fn cell_base_token(v: &Value, shown: &str) -> String {
    let typed = typed_value_token(v);
    let eff = if shown.trim().is_empty() { filter_case_key(v.display().trim()) } else { filter_case_key(shown.trim()) };
    format!("{typed}:{}", pct_encode(&eff))
}

/// Slicer tile text for `c`: formatted value display (mode-independent of Show Formulas),
/// falling back to the underlying value display only when a non-blank cell's formatted display is empty/whitespace.
pub(crate) fn slicer_tile_text(wb: &Workbook, sh: &Sheet, c: CellRef) -> Option<String> {
    let v = sh.value(c);
    if filter_dropdown_blank(&v) {
        return None;
    }
    slicer_tile_of(&v, &formatted_value(wb, sh, c, &v))
}

/// [`slicer_tile_text`] of a non-blank value `v` whose formatted value is `shown`.
fn slicer_tile_of(v: &Value, shown: &str) -> Option<String> {
    let tile = if shown.trim().is_empty() { v.display().trim().to_string() } else { shown.trim().to_string() };
    (!tile.is_empty()).then_some(tile)
}

/// Encodes a slicer tile's display key as an identity token (`s:<encoded_tile>`).
pub(crate) fn slicer_identity_token(tile: &str) -> String {
    format!("s:{}", pct_encode(&tile.trim().to_lowercase()))
}

/// Canonical checklist identity for `c`: `"d:<base>"` when formulas and constants share a value
/// group, `"f:<base>:<formula>"` / `"c:<base>"` when formulas are distinguished, or `"w:<base>:<ws>"`
/// when disambiguating whitespace-formatted cells. `base` is the cell's [`cell_base_token`].
fn cell_identity_token(wb: &Workbook, sh: &Sheet, c: CellRef, base: &str, shown: &str, split_formulas: bool, split_fmtws: bool) -> String {
    if split_fmtws && shown.trim().is_empty() {
        return format!("w:{base}:{}", pct_encode(&shown.to_ascii_lowercase()));
    }
    if !split_formulas {
        return format!("d:{base}");
    }
    match visible_formula_text(wb, sh, c) {
        Some(ft) => format!("f:{base}:{}", pct_encode(&ft.trim().to_ascii_lowercase())),
        None => format!("c:{base}"),
    }
}

/// Whether stored checklist identity `id` distinguishes formula vs constant rows for `base`.
fn id_splits_base(id: &str, base: &str) -> bool {
    let stored = |rest| normalized_identity_base(rest).filter(|(b, _)| b == base);
    id.strip_prefix("c:").and_then(stored).is_some_and(|(_, tail)| tail.is_none())
        || id.strip_prefix("f:").and_then(stored).is_some_and(|(_, tail)| tail.is_some())
}

/// Checks whether a non-blank cell with formatted value `shown` matches any primary stored identity (`d:`, `c:`, `f:`, `w:`, `s:`).
fn row_matches_primary_identities(wb: &Workbook, sh: &Sheet, c: CellRef, v: &Value, shown: &str, identities: &[String]) -> bool {
    let base = cell_base_token(v, shown);
    // Stored bases are re-folded, so identities saved with ASCII-only folding match every row of their merged entry.
    let stored = |rest| normalized_identity_base(rest).filter(|(b, _)| *b == base).map(|(_, tail)| tail);
    let mut formula_enc: Option<Option<String>> = None;
    let mut slicer_enc: Option<Option<String>> = None;
    identities.iter().any(|id| {
        if let Some(rest) = id.strip_prefix("d:") {
            stored(rest) == Some(None)
        } else if let Some(rest) = id.strip_prefix("c:") {
            if stored(rest) != Some(None) {
                return false;
            }
            formula_enc.get_or_insert_with(|| visible_formula_text(wb, sh, c).map(|ft| pct_encode(&ft.trim().to_ascii_lowercase()))).is_none()
        } else if let Some(rest) = id.strip_prefix("f:") {
            let Some(Some(tail)) = stored(rest) else {
                return false;
            };
            formula_enc.get_or_insert_with(|| visible_formula_text(wb, sh, c).map(|ft| pct_encode(&ft.trim().to_ascii_lowercase()))).as_deref()
                == Some(tail)
        } else if let Some(rest) = id.strip_prefix("w:") {
            let Some(Some(tail)) = stored(rest) else {
                return false;
            };
            shown.trim().is_empty() && pct_encode(&shown.to_ascii_lowercase()) == tail
        } else if let Some(rest) = id.strip_prefix("s:") {
            slicer_enc.get_or_insert_with(|| slicer_tile_of(v, shown).map(|t| pct_encode(&t.to_lowercase()))).as_deref() == Some(rest)
        } else {
            false
        }
    })
}

/// Header-and-data range covered by a table's own AutoFilter (excluding any totals row).
fn table_filter_range(t: &gridcraft_model::Table) -> Option<RangeRef> {
    if !t.header_row {
        return None;
    }
    let end_row = t.range.end.row.checked_sub(u32::from(t.totals_row))?;
    (end_row >= t.range.start.row).then(|| RangeRef::new(t.range.start, CellRef::new(end_row, t.range.end.col)))
}

struct ValueKeys {
    labels: HashMap<String, bool>,
    formatted: HashMap<u32, String>,
}

impl ValueKeys {
    /// Marks which criterion spellings are displayed labels, including past the checklist's cap.
    /// Retains the formatted values so applying the filter or building the checklist can reuse them.
    fn new(wb: &Workbook, sh: &Sheet, range: RangeRef, col: u32, values: &[String]) -> Self {
        let mut labels: HashMap<_, _> = values.iter().map(|value| (filter_case_key(value.trim()), false)).collect();
        let mut remaining = labels.len();
        let mut formatted = HashMap::new();
        for row in range.start.row.saturating_add(1)..=range.end.row {
            if remaining == 0 {
                break;
            }
            let cell = CellRef::new(row, col);
            let Some(v) = sh.value_ref(cell).filter(|v| !filter_dropdown_blank(v)) else { continue };
            let shown = formatted_value(wb, sh, cell, v);
            let text = display_text(wb, sh, cell, &shown);
            if let Some(is_label) = labels.get_mut(&filter_case_key(text.trim()))
                && !*is_label
            {
                *is_label = true;
                remaining -= 1;
            }
            formatted.insert(row, shown);
        }
        Self { labels, formatted }
    }
}

/// The values of a date from its year down to its second, in that order: `None` for a level an item does
/// not name (every level of a moment is named).
type DateLevels = [Option<i64>; 6];

/// The date-tree items of one criterion, indexed for the rows. An item holds a row's date when the row's
/// year, and each level beneath it that the item names, are the item's, as [`filter_dates::group_contains`] reads them.
/// The items are kept in one set per combination of named levels, keyed by their values at those levels,
/// so a row is looked up once per combination: the cost depends on the number of combinations (at most
/// 32, one per mask of the five levels beneath the year), not on the number of items.
#[derive(Default)]
struct DateItems {
    by_levels: HashMap<u8, std::collections::HashSet<[i64; 6]>>,
}

impl DateItems {
    fn new(groups: &[DateGroup]) -> Self {
        let mut by_levels: HashMap<u8, std::collections::HashSet<[i64; 6]>> = HashMap::new();
        for g in groups {
            let levels = group_levels(g);
            let named = named_levels(&levels);
            by_levels.entry(named).or_default().insert(level_key(&levels, named));
        }
        Self { by_levels }
    }

    /// Whether the moment `t` falls in one of the items.
    fn contains(&self, t: &gridcraft_core::date::DateTime) -> bool {
        let levels = moment_levels(t);
        self.by_levels.iter().any(|(&named, keys)| keys.contains(&level_key(&levels, named)))
    }
}

/// The levels of an item, as an item names them.
fn group_levels(g: &DateGroup) -> DateLevels {
    [Some(i64::from(g.year)), g.month.map(i64::from), g.day.map(i64::from), g.hour.map(i64::from), g.minute.map(i64::from), g.second.map(i64::from)]
}

/// The levels of a moment: every one of them is named.
fn moment_levels(t: &gridcraft_core::date::DateTime) -> DateLevels {
    [
        Some(i64::from(t.year)),
        Some(i64::from(t.month)),
        Some(i64::from(t.day)),
        Some(i64::from(t.hour)),
        Some(i64::from(t.minute)),
        Some(i64::from(t.second)),
    ]
}

/// The levels an item names, as the bits of a mask: bit 0 is the year, bit 5 the second.
fn named_levels(levels: &DateLevels) -> u8 {
    levels.iter().enumerate().filter(|(_, level)| level.is_some()).fold(0, |mask, (i, _)| mask | (1 << i))
}

/// The values of the levels that `mask` names, and 0 beneath the others, so that an item and a moment
/// agree on the key of the item's levels exactly when the item holds the moment.
fn level_key(levels: &DateLevels, mask: u8) -> [i64; 6] {
    std::array::from_fn(|i| {
        let named = mask & (1 << i) != 0;
        levels.get(i).copied().flatten().filter(|_| named).unwrap_or(0)
    })
}

/// Precomputed per-criterion statistics, blank flags, and value keys for evaluating rows.
struct PreparedFilter<'a> {
    range: RangeRef,
    criteria: &'a [(u32, FilterCriterion)],
    /// The sheet the criteria filter: its colours are the ones its cells show.
    sheet: usize,
    date_sys: DateSystem,
    criterion_blanks: Vec<bool>,
    criterion_values: HashMap<usize, ValueKeys>,
    /// The date-tree items of each value criterion that has any, by its index.
    date_items: HashMap<usize, DateItems>,
    col_stats: HashMap<usize, (Option<f64>, f64)>,
    /// The period of each dynamic date criterion, by its index, counted from today.
    periods: HashMap<usize, Period>,
    /// Conditional formats are worked out once per filter, as the grid paints them.
    cf: std::cell::RefCell<crate::cf::CfCache>,
}

impl<'a> PreparedFilter<'a> {
    /// Precomputes blank flags, value lookup sets, Top10 thresholds, and column averages once before evaluating rows.
    fn new(wb: &Workbook, sheet: usize, sh: &Sheet, af_range: RangeRef, criteria: &'a [(u32, FilterCriterion)]) -> Self {
        let date_sys = wb.date_system;
        let today = filter_dates::today(date_sys);
        let periods = criteria
            .iter()
            .enumerate()
            .filter_map(|(i, (_, c))| match c {
                FilterCriterion::Dynamic { kind, .. } => Period::of(date_sys, today, *kind).map(|p| (i, p)),
                _ => None,
            })
            .collect();
        let range = RangeRef::new(af_range.start, CellRef::new(af_range.end.row.min(gridcraft_core::MAX_ROWS - 1), af_range.end.col));
        let criterion_blanks = criteria
            .iter()
            .map(|(_, c)| match c {
                FilterCriterion::Values { values, blanks, .. } => values_include_blanks(values, *blanks),
                _ => false,
            })
            .collect();
        let criterion_values = criteria
            .iter()
            .enumerate()
            .filter_map(|(i, (off, c))| {
                let FilterCriterion::Values { values, identities, .. } = c else { return None };
                if identities.iter().any(|id| !id.starts_with("fmtws:")) {
                    return None;
                }
                let col = range.start.col.checked_add(*off)?;
                Some((i, ValueKeys::new(wb, sh, range, col, values)))
            })
            .collect();
        let date_items = criteria
            .iter()
            .enumerate()
            .filter_map(|(i, (_, c))| match c {
                FilterCriterion::Values { dates, .. } if !dates.is_empty() => Some((i, DateItems::new(dates))),
                _ => None,
            })
            .collect();
        let mut col_stats = HashMap::new();
        for (i, (off, c)) in criteria.iter().enumerate() {
            if matches!(c, FilterCriterion::Top10 { .. } | FilterCriterion::AboveAverage(_)) {
                let Some(col) = range.start.col.checked_add(*off) else {
                    continue;
                };
                let mut nums: Vec<f64> =
                    (range.start.row.saturating_add(1)..=range.end.row).filter_map(|row| sh.value(CellRef::new(row, col)).as_f64()).collect();
                let avg = if nums.is_empty() { 0.0 } else { nums.iter().sum::<f64>() / nums.len() as f64 };
                let thr = match c {
                    FilterCriterion::Top10 { bottom, percent, count } => {
                        nums.sort_by(|a, b| if *bottom { a.partial_cmp(b) } else { b.partial_cmp(a) }.unwrap_or(Ordering::Equal));
                        let k = if *percent { ((nums.len() as f64) * (*count as f64) / 100.0).ceil() as usize } else { *count as usize };
                        let k = k.clamp(1, nums.len().max(1));
                        nums.get(k - 1).copied()
                    }
                    _ => None,
                };
                col_stats.insert(i, (thr, avg));
            }
        }
        Self {
            range,
            criteria,
            sheet,
            date_sys,
            criterion_blanks,
            criterion_values,
            date_items,
            col_stats,
            periods,
            cf: std::cell::RefCell::new(crate::cf::CfCache::new()),
        }
    }

    fn preformatted(&self, i: usize, row: u32) -> Option<&str> {
        self.criterion_values.get(&i)?.formatted.get(&row).map(String::as_str)
    }

    /// Evaluates a single criterion `(i, off, crit)` on `row`. `known_shown` is the cell's formatted
    /// value when the caller already has it; otherwise the cell is formatted at most once, and only
    /// for criteria that read its text.
    #[allow(clippy::too_many_arguments)]
    fn criterion_matches(
        &self,
        wb: &Workbook,
        sh: &Sheet,
        row: u32,
        i: usize,
        off: u32,
        crit: &FilterCriterion,
        pre_migration: bool,
        icon_uses_hidden: bool,
        known_shown: Option<&str>,
    ) -> bool {
        let Some(col) = self.range.start.col.checked_add(off) else {
            return true;
        };
        let c = CellRef::new(row, col);
        let v = sh.value(c);
        let formatted = std::cell::OnceCell::new();
        let shown = || known_shown.or_else(|| self.preformatted(i, row)).unwrap_or_else(|| formatted.get_or_init(|| formatted_value(wb, sh, c, &v)));
        let text = || display_text(wb, sh, c, shown());
        match crit {
            FilterCriterion::Values { values, blanks, identities, .. } => {
                let matches_non_blank = || {
                    let shown = shown();
                    if identities
                        .iter()
                        .filter_map(|id| id.strip_prefix("fmtws:"))
                        .any(|ws_enc| shown.trim().is_empty() && pct_encode(&shown.to_ascii_lowercase()) == ws_enc)
                    {
                        return true;
                    }
                    let has_primary = identities.iter().any(|id| !id.starts_with("fmtws:"));
                    if has_primary {
                        row_matches_primary_identities(wb, sh, c, &v, shown, identities)
                    } else {
                        self.criterion_values.get(&i).is_some_and(|keys| {
                            keys.labels.contains_key(&filter_case_key(text().trim()))
                                || keys.labels.get(&filter_case_key(v.display().trim())).is_some_and(|is_label| {
                                    // Show Formulas changes the label, not the ability to filter by the result.
                                    !*is_label || (sh.show_formulas && visible_formula_text(wb, sh, c).is_some())
                                })
                        })
                    }
                };
                let by_text = if pre_migration {
                    if filter_blank(&v) {
                        *blanks
                    } else if filter_dropdown_blank(&v) {
                        *blanks || {
                            let text = text();
                            values.iter().any(|x| x.eq_ignore_ascii_case(&text))
                        }
                    } else {
                        matches_non_blank()
                    }
                } else if filter_dropdown_blank(&v) {
                    self.criterion_blanks[i]
                } else {
                    matches_non_blank()
                };
                // A list that checks dates as well as values passes a row on either.
                by_text || self.date_item_matches(wb, sh, c, &v, i)
            }
            FilterCriterion::Custom { a, b, and } => {
                let text = text();
                let x = custom_ok(&v, &text, &a.0, &a.1);
                match b {
                    Some(b) => {
                        let y = custom_ok(&v, &text, &b.0, &b.1);
                        if *and { x && y } else { x || y }
                    }
                    None => x,
                }
            }
            FilterCriterion::Top10 { bottom, .. } => match (v.as_f64(), self.col_stats.get(&i)) {
                (Some(n), Some((thr, _))) => {
                    let thr = thr.unwrap_or(n);
                    if *bottom { n <= thr } else { n >= thr }
                }
                _ => false,
            },
            FilterCriterion::AboveAverage(above) => match (v.as_f64(), self.col_stats.get(&i)) {
                (Some(n), Some((_, avg))) => {
                    if *above {
                        n > *avg
                    } else {
                        n < *avg
                    }
                }
                _ => false,
            },
            // Colours compare as resolved RGB, and `Auto` resolves to none: no fill, or the automatic font colour.
            FilterCriterion::FillColor(col) => self.shown_colors(wb, sh, c).0 == col.resolve(&wb.theme),
            FilterCriterion::FontColor(col) => self.shown_colors(wb, sh, c).1 == col.resolve(&wb.theme),
            FilterCriterion::Dynamic { .. } => match self.periods.get(&i) {
                Some(period) => date_serial(self.shown_look(wb, sh, c).style.num_fmt.as_str(), &v).is_some_and(|s| period.contains(self.date_sys, s)),
                None => false,
            },
            // Icon criteria are retained from files but cannot be evaluated yet.
            FilterCriterion::Icon { .. } => !icon_uses_hidden || !sh.is_row_hidden(row),
        }
    }

    /// The look `c` shows: its own style, its table's, and its conditional formats.
    fn shown_look(&self, wb: &Workbook, sh: &Sheet, c: CellRef) -> crate::cmd::print::draw::Look {
        let mut cf = self.cf.borrow_mut();
        crate::cmd::print::draw::cell_look(wb, self.sheet, sh, c, &mut cf)
    }

    /// The fill and the font colour `c` shows, resolved to RGB; `None` for no fill or the automatic font colour.
    fn shown_colors(&self, wb: &Workbook, sh: &Sheet, c: CellRef) -> (Option<[u8; 3]>, Option<[u8; 3]>) {
        let look = self.shown_look(wb, sh, c);
        (look.fill, look.style.font.color.resolve(&wb.theme))
    }

    /// The year, month and day of `c`, whose value is `v`, when the cell is shown as a date.
    fn day_of(&self, wb: &Workbook, sh: &Sheet, c: CellRef, v: &Value) -> Option<(i32, u8, u8)> {
        let look = self.shown_look(wb, sh, c);
        let t = datetime_from_serial(self.date_sys, date_serial(look.style.num_fmt.as_str(), v)?)?;
        Some((t.year, t.month as u8, t.day as u8))
    }

    /// Whether the date `v` of `c` falls in one of the date-tree items of criterion `i`.
    fn date_item_matches(&self, wb: &Workbook, sh: &Sheet, c: CellRef, v: &Value, i: usize) -> bool {
        let Some(items) = self.date_items.get(&i) else { return false };
        let look = self.shown_look(wb, sh, c);
        let Some(serial) = date_serial(look.style.num_fmt.as_str(), v) else { return false };
        datetime_from_serial(self.date_sys, serial).is_some_and(|t| items.contains(&t))
    }

    /// Whether `row` passes all criteria of this filter (rows outside `range` are unaffected).
    fn row_passes(&self, wb: &Workbook, sh: &Sheet, row: u32, pre_migration: bool) -> bool {
        if self.criteria.is_empty() || row <= self.range.start.row || row > self.range.end.row {
            return true;
        }
        self.criteria.iter().enumerate().all(|(i, (off, crit))| self.criterion_matches(wb, sh, row, i, *off, crit, pre_migration, true, None))
    }

    /// Whether `row` passes every active criterion except `excluded_offset`.
    fn row_matches_other_columns(&self, wb: &Workbook, sh: &Sheet, row: u32, excluded_offset: u32) -> bool {
        self.criteria
            .iter()
            .enumerate()
            .all(|(i, (off, crit))| *off == excluded_offset || self.criterion_matches(wb, sh, row, i, *off, crit, false, false, None))
    }
}

/// Collects all active filter ranges and criteria on `sh` (sheet AutoFilter plus table AutoFilters).
fn collect_sheet_filters(sh: &Sheet) -> Vec<(RangeRef, Vec<(u32, FilterCriterion)>)> {
    let mut out = Vec::new();
    if let Some(af) = &sh.autofilter
        && !af.criteria.is_empty()
    {
        out.push((af.range, af.criteria.clone()));
    }
    for t in &sh.tables {
        if !t.filter.is_empty()
            && let Some(range) = table_filter_range(t)
        {
            out.push((range, t.filter.clone()));
        }
    }
    out
}

/// Migrates legacy saved value criteria that listed whitespace-only strings into `blanks: true`
/// on load, revealing only rows that were excluded by the legacy blank rule and are not excluded
/// by any other filter on the sheet (preserving manually hidden rows).
pub(crate) fn migrate_loaded_autofilters(wb: &mut Workbook) {
    let migrate_list = |criteria: &mut [(u32, FilterCriterion)]| -> bool {
        let mut changed = false;
        for (_, crit) in criteria {
            if let FilterCriterion::Values { values, blanks, identities, .. } = crit
                && values.iter().any(|v| v.trim().is_empty())
            {
                for v in values.iter().filter(|v| v.trim().is_empty()) {
                    let tok = format!("fmtws:{}", pct_encode(&v.to_ascii_lowercase()));
                    if !identities.contains(&tok) {
                        identities.push(tok);
                    }
                }
                *blanks = true;
                values.retain(|v| !v.trim().is_empty());
                changed = true;
            }
        }
        changed
    };
    for si in 0..wb.sheets.len() {
        let Some(before_filters) = wb.sheet(si).map(collect_sheet_filters) else { continue };
        let mut any_changed = false;
        if let Some(sh) = wb.sheet_mut(si) {
            if let Some(af) = sh.autofilter.as_mut() {
                any_changed |= migrate_list(&mut af.criteria);
            }
            for t in &mut sh.tables {
                any_changed |= migrate_list(&mut t.filter);
            }
        }
        if !any_changed {
            continue;
        }
        let unhide: Vec<u32> = if let Some(sh) = wb.sheet(si) {
            let after_specs = collect_sheet_filters(sh);
            let old_prepared: Vec<_> = before_filters.iter().map(|(r, c)| PreparedFilter::new(wb, si, sh, *r, c)).collect();
            let new_prepared: Vec<_> = after_specs.iter().map(|(r, c)| PreparedFilter::new(wb, si, sh, *r, c)).collect();
            sh.rows
                .iter()
                .filter(|(_, info)| info.hidden)
                .map(|(&row, _)| row)
                .filter(|&row| {
                    let old_pass = old_prepared.iter().all(|f| f.row_passes(wb, sh, row, true));
                    let new_pass = new_prepared.iter().all(|f| f.row_passes(wb, sh, row, false));
                    !old_pass && new_pass
                })
                .collect()
        } else {
            Vec::new()
        };
        if !unhide.is_empty()
            && let Some(shm) = wb.sheet_mut(si)
        {
            for row in unhide {
                if let Some(info) = shm.rows.get_mut(&row) {
                    info.hidden = false;
                }
            }
        }
    }
}

/// The filter's "(Blanks)" group: truly empty cells and zero-length text such as a `=""` result.
fn filter_blank(v: &Value) -> bool {
    v.is_empty() || matches!(v, Value::Text(t) if t.is_empty())
}

/// Excel AutoFilter's (Blanks) selection also matches whitespace-only text.
/// Do not use this for detecting genuinely empty cells elsewhere.
pub(crate) fn filter_dropdown_blank(v: &Value) -> bool {
    filter_blank(v) || matches!(v, Value::Text(t) if t.trim().is_empty())
}

/// Excel grows an AutoFilter range when a value is entered in the row right below it, in one of its columns (#2342).
/// A table's own filter is left to the table, and a row typed after a blank row does not count.
/// A formula counts before it is calculated: this runs inside the edit, ahead of the recalc.
pub(crate) fn grow_autofilter(sh: &mut Sheet, at: CellRef) {
    // The AutoFilter checks come first: they are cheap, and most sheets have none.
    let Some(af) = sh.autofilter.as_ref() else { return };
    let r = af.range;
    if r.end.row.checked_add(1) != Some(at.row) || at.col < r.start.col || at.col > r.end.col || sh.tables.iter().any(|t| t.range == r) {
        return;
    }
    if !sh.cells.get(at).is_some_and(|c| !filter_blank(&c.value) || c.formula.is_some()) {
        return;
    }
    let grown = RangeRef::new(r.start, CellRef::new(at.row, r.end.col));
    if let Some(af) = sh.autofilter.as_mut() {
        af.range = grown;
    }
}

/// Hides rows of the autofilter range that fail any criterion.
pub(crate) fn apply_filter(wb: &mut Workbook, sheet: usize) {
    let Some(af) = wb.sheet(sheet).and_then(|sh| sh.autofilter.clone()) else { return };
    apply_criteria_range(wb, sheet, af.range, &af.criteria);
}

/// Sets (or with `None` clears) the criterion of column `column` of table `table`, and hides the rows its filter leaves
/// out. The criterion goes into the sheet AutoFilter when that one covers the same rows (the table's own, one of cells
/// to its left, or the one made here when the sheet has none, with the criteria the table was saved with), so both hide
/// rows as one. While the sheet's AutoFilter is about other rows, it goes into the filter the table keeps itself.
pub(crate) fn set_table_criterion(wb: &mut Workbook, sheet: usize, table: &str, column: &str, criterion: Option<FilterCriterion>) {
    let Some(sh) = wb.sheet_mut(sheet) else { return };
    let Some(t) = sh.tables.iter_mut().find(|t| t.name.eq_ignore_ascii_case(table)) else { return };
    let (Some(at), Some(range)) = (t.column_index(column).map(|i| i as u32), table_filter_range(t)) else { return };
    let set = |criteria: &mut Vec<(u32, FilterCriterion)>, at: u32| {
        criteria.retain(|(o, _)| *o != at);
        criteria.extend(criterion.clone().map(|c| (at, c)));
    };
    // What the slicer filters is saved with the table only while its filter buttons are on.
    t.filter_button = true;
    let af = sh.autofilter.get_or_insert_with(|| AutoFilter { range, criteria: std::mem::take(&mut t.filter), no_button: t.no_buttons() });
    let col = t.range.start.col.saturating_add(at);
    if (af.range.start.row, af.range.end.row) == (range.start.row, range.end.row) && col >= af.range.start.col {
        set(&mut af.criteria, col - af.range.start.col);
        if col > af.range.end.col {
            // Beside the AutoFilter's columns: a file keeps it with the table.
            set(&mut t.filter, at);
        } else {
            t.filter.retain(|(o, _)| *o != at);
        }
        apply_filter(wb, sheet);
        return;
    }
    set(&mut t.filter, at);
    apply_own_filter(wb, sheet, table);
}

/// Hides the rows of `table` that the filter the table keeps itself leaves out, and shows the others that no other
/// filter of the sheet leaves out.
fn apply_own_filter(wb: &mut Workbook, sheet: usize, table: &str) {
    let Some(sh) = wb.sheet(sheet) else { return };
    let Some(t) = sh.tables.iter().find(|t| t.name.eq_ignore_ascii_case(table)) else { return };
    let Some(range) = table_filter_range(t) else { return };
    let criteria = t.filter.clone();
    if criteria.is_empty() && sh.autofilter.as_ref().is_some_and(|af| af.range.start.row == range.start.row && af.range.intersects(&range)) {
        return;
    }
    apply_criteria_range(wb, sheet, range, &criteria);
}

/// Evaluates `criteria` over `af_range` on `sheet` and updates row visibility. A sheet can have a filter in each of its
/// tables and one of its own, about rows they share: a row this one lets through stays hidden while another leaves it out.
fn apply_criteria_range(wb: &mut Workbook, sheet: usize, af_range: RangeRef, criteria: &[(u32, FilterCriterion)]) {
    let hide: Vec<(u32, bool)> = if let Some(sh) = wb.sheet(sheet) {
        let prepared = PreparedFilter::new(wb, sheet, sh, af_range, criteria);
        let (first, last) = (prepared.range.start.row.saturating_add(1), prepared.range.end.row);
        let has = |filter: &PreparedFilter<'_>, row: u32| row > filter.range.start.row && row <= filter.range.end.row;
        let others = collect_sheet_filters(sh);
        let others: Vec<PreparedFilter<'_>> = others
            .iter()
            .filter(|(range, other)| (*range, other.as_slice()) != (af_range, criteria) && range.start.row < last && range.end.row >= first)
            .map(|(range, other)| PreparedFilter::new(wb, sheet, sh, *range, other))
            .collect();
        let out = |filter: &PreparedFilter<'_>, row: u32| !filter.row_passes(wb, sh, row, false);
        (first..=last).map(|row| (row, out(&prepared, row) || others.iter().any(|other| has(other, row) && out(other, row)))).collect()
    } else {
        return;
    };
    let Some(shm) = wb.sheet_mut(sheet) else { return };
    for (row, h) in hide {
        if h {
            shm.rows.entry(row).or_default().hidden = true;
        } else if let Some(e) = shm.rows.get_mut(&row) {
            e.hidden = false;
        }
    }
}

/// The filters a sort of `body` can change: the sheet's AutoFilter and every filtered table with a
/// header row. A sheet can hold both (a reopened file keeps its criteria on the tables), so a sort
/// must consider each. Every table is kept whatever rows the sort covers: a criteria formula can
/// read the sorted cells from outside its table.
fn filter_targets(sh: &Sheet) -> Vec<(RangeRef, Vec<(u32, FilterCriterion)>)> {
    let sheet_filter = sh.autofilter.iter().map(|af| (af.range, af.criteria.clone()));
    let tables = sh.tables.iter().filter_map(|t| {
        let data = t.data_range()?;
        if !t.header_row || t.filter.is_empty() {
            return None;
        }
        Some((RangeRef::new(t.range.start, CellRef::new(data.end.row, t.range.end.col)), t.filter.clone()))
    });
    sheet_filter.chain(tables).collect()
}

/// Whether a criterion reads cell values, so a formula it reads can change its result. Colour
/// criteria read styles, which a sort moves only by moving the cells themselves.
fn criterion_reads_values(crit: &FilterCriterion) -> bool {
    matches!(
        crit,
        FilterCriterion::Values { .. }
            | FilterCriterion::Custom { .. }
            | FilterCriterion::Top10 { .. }
            | FilterCriterion::AboveAverage(_)
            | FilterCriterion::Dynamic { .. }
    )
}

/// Whether the formulas in `start` read `body`, directly or through a chain of same-sheet
/// formulas: a criteria formula can read a sorted cell through an intermediate formula.
fn formulas_read_body(wb: &Workbook, sheet: usize, start: Vec<CellRef>, body: RangeRef) -> bool {
    let Some(sh) = wb.sheet(sheet) else { return false };
    let mut seen = std::collections::HashSet::new();
    let mut pending = start;
    while let Some(cell) = pending.pop() {
        if !seen.insert(cell) {
            continue;
        }
        let Some(e) = sh.cell(cell).and_then(|c| c.formula.as_ref()).and_then(|f| f.expr()) else { continue };
        for a in gridcraft_calc::eval::precedents(wb, sheet, &e).0 {
            if a.sheet != sheet {
                continue;
            }
            if a.range.intersects(&body) {
                return true;
            }
            // The formulas inside the area are followed in turn; `seen` ends any cycle.
            pending.extend(sh.cells.iter_range(a.range).filter(|(_, c)| c.formula.is_some()).map(|(c, _)| c));
        }
    }
    false
}

/// Whether sorting `body` can change which rows `criteria` over `range` show. It can when the body
/// moves a criteria cell within the filter's data rows, or when a value criterion's formula reads a
/// cell the body moves. Otherwise reapplying would reveal rows hidden by hand.
fn sort_changes_criteria(wb: &Workbook, sheet: usize, range: RangeRef, criteria: &[(u32, FilterCriterion)], body: RangeRef) -> bool {
    let Some(sh) = wb.sheet(sheet) else { return false };
    if range.start.row >= range.end.row {
        return false;
    }
    let first_data_row = range.start.row + 1;
    // Only a body over the data rows can move a criteria cell.
    let over_data_rows = body.start.row <= range.end.row && body.end.row >= first_data_row;
    let mut formulas = Vec::new();
    for (off, crit) in criteria {
        let col = range.start.col + off;
        if over_data_rows && body.start.col <= col && col <= body.end.col {
            return true;
        }
        if criterion_reads_values(crit) {
            let cells = (first_data_row..=range.end.row).map(|row| CellRef::new(row, col));
            formulas.extend(cells.filter(|c| sh.cell(*c).is_some_and(|c| c.formula.is_some())));
        }
    }
    formulas_read_body(wb, sheet, formulas, body)
}

/// Whether sorting `body` can change which rows the filter shows, for any filter target on `sheet`.
pub(crate) fn sort_changes_filter(wb: &Workbook, sheet: usize, body: RangeRef) -> bool {
    let Some(sh) = wb.sheet(sheet) else { return false };
    filter_targets(sh).iter().any(|(range, criteria)| sort_changes_criteria(wb, sheet, *range, criteria, body))
}

/// The rows the sheet's active filters hide as `wb` stands. A sort takes this before it moves cells,
/// so the refresh can tell a row a filter hid from one the user hid by hand: hidden flags stay with
/// their row positions across a sort.
pub(crate) fn rows_hidden_by_filters(wb: &Workbook, sheet: usize) -> std::collections::HashSet<u32> {
    let mut hidden = std::collections::HashSet::new();
    let Some(sh) = wb.sheet(sheet) else { return hidden };
    for (range, criteria) in collect_sheet_filters(sh) {
        let prepared = PreparedFilter::new(wb, sheet, sh, range, &criteria);
        hidden.extend((prepared.range.start.row.saturating_add(1)..=prepared.range.end.row).filter(|row| !prepared.row_passes(wb, sh, *row, false)));
    }
    hidden
}

/// Shows the rows of `left_out`, which [`rows_hidden_by_filters`] gave before an edit, that no filter of the sheet leaves out
/// now: the column a filter was about may be gone, and nothing else would say why its rows are hidden.
pub(crate) fn show_rows_let_in(wb: &mut Workbook, sheet: usize, left_out: &std::collections::HashSet<u32>) {
    let still = rows_hidden_by_filters(wb, sheet);
    let Some(sh) = wb.sheet_mut(sheet) else { return };
    for row in left_out.difference(&still) {
        if let Some(info) = sh.rows.get_mut(row) {
            info.hidden = false;
        }
    }
}

/// Reapply the filters a sort of `body` changed, once the sort's formulas have recalculated, so the
/// criteria read are the post-sort results. A row stays hidden while any active filter on the sheet
/// excludes it, so reapplying one table never reveals a row another table hides. `filter_hidden_before`
/// is `rows_hidden_by_filters` taken before the sort: a row hidden by hand, that no filter hid, stays
/// hidden. A sheet that does not allow Use AutoFilter keeps its rows as they were.
pub(crate) fn reapply_after_sort(wb: &mut Workbook, sheet: usize, body: RangeRef, filter_hidden_before: &std::collections::HashSet<u32>) {
    let Some(sh) = wb.sheet(sheet) else { return };
    if sh.protection.as_ref().is_some_and(|p| !p.autofilter) {
        return;
    }
    let affected: Vec<RangeRef> = filter_targets(sh)
        .into_iter()
        .filter(|(range, criteria)| sort_changes_criteria(wb, sheet, *range, criteria, body))
        .map(|(range, _)| range)
        .collect();
    if affected.is_empty() {
        return;
    }
    let active = collect_sheet_filters(sh);
    let prepared: Vec<PreparedFilter<'_>> = active.iter().map(|(range, criteria)| PreparedFilter::new(wb, sheet, sh, *range, criteria)).collect();
    let mut hide: Vec<(u32, bool)> = Vec::new();
    for range in &affected {
        for row in range.start.row.saturating_add(1)..=range.end.row {
            // Hidden flags are per row and a sort never moves them, so a flag that no filter set
            // before the sort is the user's, and the refresh keeps it.
            let by_hand = sh.is_row_hidden(row) && !filter_hidden_before.contains(&row);
            hide.push((row, by_hand || prepared.iter().any(|p| !p.row_passes(wb, sh, row, false))));
        }
    }
    let Some(shm) = wb.sheet_mut(sheet) else { return };
    for (row, h) in hide {
        if h {
            shm.rows.entry(row).or_default().hidden = true;
        } else if let Some(e) = shm.rows.get_mut(&row) {
            e.hidden = false;
        }
    }
}

/// The table a command about filters is about: the one named, or the one the active cell is in when it
/// keeps a filter of its own.
fn own_filter_table(s: &Session, p: &Json, sheet: usize) -> Result<Option<String>> {
    let d = s.doc()?;
    let sh = d.wb.sheet(sheet).ok_or(EngineError::NoDocument)?;
    if let Some(name) = str_param(p, "table") {
        let found = sh.tables.iter().find(|t| t.name.eq_ignore_ascii_case(name));
        return found.map(|t| Some(t.name.clone())).ok_or_else(|| EngineError::Other(format!("There's no table named {name} on this sheet.")));
    }
    Ok(sh.table_at(d.selection.active).filter(|t| !t.filter.is_empty()).map(|t| t.name.clone()))
}

/// Clears the criteria of the filter in use: the one of the table named or of the table the active cell is in,
/// or else the sheet's AutoFilter.
pub(super) fn clear_filter(s: &mut Session, p: &Json) -> Result<Json> {
    let sheet = s.doc()?.wb.active_sheet();
    crate::cmd::refuse_unless_allowed(s, sheet, "Filtering", |p| p.autofilter)?;
    if let Some(table) = own_filter_table(s, p, sheet)? {
        return edit(s, |cx| {
            let Some(t) = cx.wb.sheet(sheet).and_then(|sh| sh.tables.iter().find(|t| t.name == table)) else { return Ok(Json::Null) };
            let filtered: Vec<String> = match filter_at(cx.wb.sheet(sheet), t.range.start) {
                Some(f) => {
                    let of = |criteria: &[(u32, FilterCriterion)], from: u32| -> Vec<u32> {
                        criteria.iter().map(|(o, _)| from.saturating_add(*o)).collect()
                    };
                    let mut cols = of(&f.criteria, f.range.start.col);
                    cols.extend(of(&t.filter, t.range.start.col));
                    cols.sort_unstable();
                    cols.dedup();
                    cols.iter().filter_map(|c| t.columns.get(c.checked_sub(t.range.start.col)? as usize)).map(|c| c.name.clone()).collect()
                }
                None => vec![],
            };
            for column in filtered {
                set_table_criterion(&mut cx.wb, sheet, &table, &column, None);
            }
            cx.structural = true;
            Ok(Json::Null)
        });
    }
    edit(s, |cx| {
        let sh = cx.sheet_mut(sheet)?;
        if let Some(a) = sh.autofilter.as_mut() {
            a.criteria.clear();
        }
        apply_filter(&mut cx.wb, sheet);
        cx.structural = true;
        Ok(Json::Null)
    })
}

/// Re-evaluates existing AutoFilter criteria against current cell values: the sheet's, and those of the
/// table named or of the table the active cell is in when it keeps its own.
pub(super) fn reapply(s: &mut Session, p: &Json) -> Result<Json> {
    let sheet = s.doc()?.wb.active_sheet();
    crate::cmd::refuse_unless_allowed(s, sheet, "Filtering", |p| p.autofilter)?;
    let own = own_filter_table(s, p, sheet)?;
    edit(s, |cx| {
        apply_filter(&mut cx.wb, sheet);
        if let Some(table) = &own {
            apply_own_filter(&mut cx.wb, sheet, table);
        }
        cx.structural = true;
        Ok(Json::Null)
    })
}

/// One entry in a column's AutoFilter value checklist: its distinct display `label`, the raw
/// criterion `value` (`None` for the `(Blanks)` toggle), its canonical checklist `identity`, and
/// whether it is `checked`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterChoice {
    pub label: String,
    pub value: Option<String>,
    pub identity: Option<String>,
    pub checked: bool,
    /// The year, month and day of a cell shown as a date: what `data.filterBy` takes as one of its
    /// `dates`, and what groups the choices as the date tree of [`filter_date_tree_at`] does.
    pub day: Option<(i32, u8, u8)>,
}

/// Builds the `data.filterBy` parameters from the AutoFilter dropdown's `(choice, checked)` state.
pub fn filter_choices_params(col: &str, active_checks: &[(&FilterChoice, bool)]) -> Json {
    if active_checks.iter().all(|(_, on)| *on) {
        return json!({"column": col, "clear": true});
    }
    let blanks = active_checks.iter().any(|(c, on)| *on && c.value.is_none());
    let vals: Vec<String> = active_checks.iter().filter(|(_, on)| *on).filter_map(|(c, _)| c.value.clone()).collect();
    let ids: Vec<String> = active_checks.iter().filter(|(_, on)| *on).filter_map(|(c, _)| c.identity.clone()).collect();
    json!({"column": col, "values": vals, "identities": ids, "blanks": blanks})
}

/// Builds the `data.filterBy` parameters for filtering `col` by the selected cell `c` ("Filter by Selected Cell's Value").
pub fn filter_by_cell_params(wb: &Workbook, sh: &Sheet, c: CellRef, col: &str) -> Json {
    let v = sh.value(c);
    if filter_dropdown_blank(&v) {
        return json!({"column": col, "values": [], "blanks": true});
    }
    let shown = formatted_value(wb, sh, c, &v);
    let t = display_text(wb, sh, c, &shown);
    let has_visible_formula = sh.show_formulas && visible_formula_text(wb, sh, c).is_some();
    let raw = if has_visible_formula || t.trim().is_empty() { v.display().trim().to_string() } else { t.trim().to_string() };
    let id = cell_identity_token(wb, sh, c, &cell_base_token(&v, &shown), &shown, sh.show_formulas, false);
    json!({"column": col, "values": [raw], "identities": [id], "blanks": false})
}

/// Escapes literal text whose trimmed form is `(Blanks)` or `'...(Blanks)...'` by wrapping one
/// outer pair of single quotes, keeping `(Blanks)`, `'(Blanks)'`, and `''(Blanks)''` distinct.
fn escape_reserved_blanks_label(trimmed: &str) -> String {
    let mut inner = trimmed;
    while inner.len() >= 2 && inner.starts_with('\'') && inner.ends_with('\'') {
        inner = &inner[1..inner.len() - 1];
    }
    if inner.eq_ignore_ascii_case("(Blanks)") { format!("'{trimmed}'") } else { trimmed.to_string() }
}

/// The filter whose button a heading cell carries.
#[derive(Clone, Debug, PartialEq)]
pub struct HeadFilter {
    /// The heading row and the rows under it.
    pub range: RangeRef,
    /// The table it belongs to; `None` for a filter of the sheet's own cells. What `data.filterBy` takes as `table`.
    pub table: Option<String>,
    /// The criteria in force, by column offset in `range`.
    pub criteria: Vec<(u32, FilterCriterion)>,
}

impl HeadFilter {
    /// What the column `col` of the sheet is filtered by.
    pub fn criterion(&self, col: u32) -> Option<&FilterCriterion> {
        let off = col.checked_sub(self.range.start.col)?;
        self.criteria.iter().find(|(o, _)| *o == off).map(|(_, c)| c)
    }
}

/// The filter whose button is on the heading cell `head`: the sheet's AutoFilter, or the one a table keeps itself while
/// the AutoFilter is about other rows.
pub fn filter_at(sh: Option<&Sheet>, head: CellRef) -> Option<HeadFilter> {
    let sh = sh?;
    let table = sh.tables.iter().find(|t| t.header_row && t.range.start.row == head.row && t.range.contains(head));
    if let Some(af) = sh.autofilter.as_ref().filter(|af| af.range.start.row == head.row && af.range.contains(head)) {
        return Some(HeadFilter { range: af.range, table: table.map(|t| t.name.clone()), criteria: af.criteria.clone() });
    }
    let t = table?;
    Some(HeadFilter { range: table_filter_range(t)?, table: Some(t.name.clone()), criteria: t.filter.clone() })
}

/// The checklist of the filter button on the heading cell `head`, as [`filter_choices`] gives that of the sheet's AutoFilter.
pub fn filter_choices_at(wb: &Workbook, sheet: usize, head: CellRef) -> Vec<FilterChoice> {
    match filter_at(wb.sheet(sheet), head) {
        Some(f) => range_filter_choices(wb, sheet, f.range, &f.criteria, head.col, true),
        None => vec![],
    }
}

/// [`filter_choices_selection`] for the filter button on the heading cell `head`.
pub fn filter_choices_selection_at(wb: &Workbook, sheet: usize, head: CellRef, choices: &[FilterChoice]) -> Vec<FilterChoice> {
    match filter_at(wb.sheet(sheet), head) {
        Some(f) => edited_selection(range_filter_choices(wb, sheet, f.range, &f.criteria, head.col, false), choices),
        None => vec![],
    }
}

/// Most colours of one kind (fill or font) a colour list gives.
const MAX_COLOR_CHOICES: usize = 64;

/// The colours of a filter column's cells, for the "Filter by Color" list: the fill colours and the
/// font colours apart, each once, as resolved RGB. A list holds the most frequent colours of its kind
/// (at most 64), kept in order of appearance.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilterColors {
    pub fills: Vec<[u8; 3]>,
    /// Whether a cell has no fill, the `none` colour.
    pub no_fill: bool,
    pub fonts: Vec<[u8; 3]>,
    /// Whether a cell has the automatic font colour, the `auto` colour.
    pub auto_font: bool,
    /// Whether a list holds more colours than it shows, so some were left out.
    pub more_colours: bool,
}

/// A year of a filter column's date tree. `checked` when every row of the year passes the column's
/// filter, `partly` when some do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateYear {
    pub year: i32,
    pub checked: bool,
    pub partly: bool,
    pub months: Vec<DateMonth>,
}

/// A month of a date tree, with the same states as its year.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateMonth {
    pub month: u8,
    pub checked: bool,
    pub partly: bool,
    pub days: Vec<DateDay>,
}

/// A day of a date tree: checked when every row of the day passes the column's filter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateDay {
    pub day: u8,
    pub checked: bool,
}

/// The rows a checklist reads: the rows under the heading, bounded as the checklist of values is.
fn checklist_rows(range: RangeRef) -> std::ops::RangeInclusive<u32> {
    range.start.row.saturating_add(1)..=range.end.row.min(range.start.row.saturating_add(1_000_000)).min(gridcraft_core::MAX_ROWS - 1)
}

/// Counts the colours of one kind (fill or font) as the rows are read.
#[derive(Default)]
struct ColorTally {
    /// Each colour with how many cells show it, and its order of first appearance.
    seen: HashMap<[u8; 3], (u64, usize)>,
}

impl ColorTally {
    fn add(&mut self, rgb: [u8; 3]) {
        // A new colour takes the next place in order of appearance.
        let next = self.seen.len();
        let entry = self.seen.entry(rgb).or_insert((0, next));
        entry.0 = entry.0.saturating_add(1);
    }

    /// The colours the list shows and whether it left some out. Past the limit, the most frequent
    /// colours are kept (ties go to the one that appeared first); the list is in order of appearance.
    fn finish(self) -> (Vec<[u8; 3]>, bool) {
        let more = self.seen.len() > MAX_COLOR_CHOICES;
        let mut kept: Vec<([u8; 3], u64, usize)> = self.seen.into_iter().map(|(rgb, (count, first))| (rgb, count, first)).collect();
        if more {
            kept.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
            kept.truncate(MAX_COLOR_CHOICES);
        }
        kept.sort_by_key(|k| k.2);
        (kept.into_iter().map(|(rgb, _, _)| rgb).collect(), more)
    }
}

/// The colours of the filter button on the heading cell `head`, of the rows the other columns' filters leave.
pub fn filter_colors_at(wb: &Workbook, sheet: usize, head: CellRef) -> FilterColors {
    match filter_at(wb.sheet(sheet), head) {
        Some(f) => range_filter_colors(wb, sheet, f.range, &f.criteria, head.col),
        None => FilterColors::default(),
    }
}

fn range_filter_colors(wb: &Workbook, sheet: usize, range: RangeRef, criteria: &[(u32, FilterCriterion)], col: u32) -> FilterColors {
    let Some(sh) = wb.sheet(sheet) else { return FilterColors::default() };
    if col < range.start.col || col > range.end.col {
        return FilterColors::default();
    }
    let off = col - range.start.col;
    let prepared = PreparedFilter::new(wb, sheet, sh, range, criteria);
    let mut out = FilterColors::default();
    let (mut fills, mut fonts) = (ColorTally::default(), ColorTally::default());
    for row in checklist_rows(range) {
        if !prepared.row_matches_other_columns(wb, sh, row, off) {
            continue;
        }
        let (fill, font) = prepared.shown_colors(wb, sh, CellRef::new(row, col));
        match fill {
            Some(rgb) => fills.add(rgb),
            None => out.no_fill = true,
        }
        match font {
            Some(rgb) => fonts.add(rgb),
            None => out.auto_font = true,
        }
    }
    let (fill_list, more_fills) = fills.finish();
    let (font_list, more_fonts) = fonts.finish();
    out.fills = fill_list;
    out.fonts = font_list;
    out.more_colours = more_fills || more_fonts;
    out
}

/// The date tree of the filter button on the heading cell `head`: the dates of the column's cells that
/// are shown as dates, by year, month and day, with which of them the column's filter checks.
pub fn filter_date_tree_at(wb: &Workbook, sheet: usize, head: CellRef) -> Vec<DateYear> {
    match filter_at(wb.sheet(sheet), head) {
        Some(f) => range_filter_date_tree(wb, sheet, f.range, &f.criteria, head.col),
        None => vec![],
    }
}

/// Passing and total rows of one node of a date tree.
#[derive(Clone, Copy, Default)]
struct Tally {
    rows: u32,
    passing: u32,
}

impl Tally {
    fn add(&mut self, other: Tally) {
        self.rows = self.rows.saturating_add(other.rows);
        self.passing = self.passing.saturating_add(other.passing);
    }
    fn checked(self) -> bool {
        self.rows > 0 && self.passing == self.rows
    }
    fn partly(self) -> bool {
        self.passing > 0 && self.passing < self.rows
    }
}

fn range_filter_date_tree(wb: &Workbook, sheet: usize, range: RangeRef, criteria: &[(u32, FilterCriterion)], col: u32) -> Vec<DateYear> {
    let Some(sh) = wb.sheet(sheet) else { return vec![] };
    if col < range.start.col || col > range.end.col {
        return vec![];
    }
    let off = col - range.start.col;
    let selected = criteria.iter().enumerate().find(|(_, (o, _))| *o == off);
    let prepared = PreparedFilter::new(wb, sheet, sh, range, criteria);
    // year -> month -> day -> rows, and of those the rows that pass the column's own filter.
    let mut tree: std::collections::BTreeMap<i32, std::collections::BTreeMap<u8, std::collections::BTreeMap<u8, Tally>>> =
        std::collections::BTreeMap::new();
    for row in checklist_rows(range) {
        if !prepared.row_matches_other_columns(wb, sh, row, off) {
            continue;
        }
        let c = CellRef::new(row, col);
        let v = sh.value(c);
        let look = prepared.shown_look(wb, sh, c);
        let Some(serial) = date_serial(look.style.num_fmt.as_str(), &v) else { continue };
        let Some(t) = datetime_from_serial(wb.date_system, serial) else { continue };
        let on = selected.is_none_or(|(i, (crit_off, crit))| prepared.criterion_matches(wb, sh, row, i, *crit_off, crit, false, false, None));
        let day = tree.entry(t.year).or_default().entry(t.month as u8).or_default().entry(t.day as u8).or_default();
        day.add(Tally { rows: 1, passing: u32::from(on) });
    }
    tree.into_iter()
        .map(|(year, months)| {
            let mut year_total = Tally::default();
            let months: Vec<DateMonth> = months
                .into_iter()
                .map(|(month, days)| {
                    let mut month_total = Tally::default();
                    let days: Vec<DateDay> = days
                        .into_iter()
                        .map(|(day, tally)| {
                            month_total.add(tally);
                            DateDay { day, checked: tally.checked() }
                        })
                        .collect();
                    year_total.add(month_total);
                    DateMonth { month, checked: month_total.checked(), partly: month_total.partly(), days }
                })
                .collect();
            DateYear { year, checked: year_total.checked(), partly: year_total.partly(), months }
        })
        .collect()
}

/// Distinct checklist entries from rows matching the other columns' criteria.
/// The current criterion only determines checkboxes, so its unchecked alternatives stay available.
pub fn filter_choices(wb: &Workbook, sheet: usize, col: u32) -> Vec<FilterChoice> {
    column_filter_choices(wb, sheet, col, true)
}

/// Applies edited eligible checklist choices to the whole column's checkbox state, retaining choices hidden by other filters.
pub fn filter_choices_selection(wb: &Workbook, sheet: usize, col: u32, choices: &[FilterChoice]) -> Vec<FilterChoice> {
    edited_selection(column_filter_choices(wb, sheet, col, false), choices)
}

/// `selection`, the whole column's checkbox state, with the state of the `choices` that were shown.
fn edited_selection(mut selection: Vec<FilterChoice>, choices: &[FilterChoice]) -> Vec<FilterChoice> {
    let mut edited: std::collections::BTreeMap<Option<String>, bool> = std::collections::BTreeMap::new();
    for c in choices {
        *edited.entry(c.identity.clone()).or_insert(false) |= c.checked;
    }
    for c in &mut selection {
        if let Some(&checked) = edited.get(&c.identity) {
            c.checked = checked;
        }
    }
    selection
}

/// Applies edited eligible label choices to the whole column's checkbox state, retaining choices hidden by other filters.
pub fn filter_selection(wb: &Workbook, sheet: usize, col: u32, choices: &[(String, bool)]) -> Vec<(String, bool)> {
    let mut edited = std::collections::BTreeMap::new();
    for (value, on) in choices {
        *edited.entry(filter_case_key(value)).or_insert(false) |= *on;
    }
    let mut selection: Vec<(String, bool)> = column_filter_choices(wb, sheet, col, false).into_iter().map(|c| (c.label, c.checked)).collect();
    for (value, on) in &mut selection {
        if let Some(checked) = edited.get(&filter_case_key(value)) {
            *on = *checked;
        }
    }
    selection
}

fn column_filter_choices(wb: &Workbook, sheet: usize, col: u32, eligible_only: bool) -> Vec<FilterChoice> {
    let Some(af) = wb.sheet(sheet).and_then(|sh| sh.autofilter.as_ref()) else { return vec![] };
    range_filter_choices(wb, sheet, af.range, &af.criteria, col, eligible_only)
}

/// The checklist of the column `col` of a filter over `range` with `criteria`.
fn range_filter_choices(
    wb: &Workbook,
    sheet: usize,
    range: RangeRef,
    criteria: &[(u32, FilterCriterion)],
    col: u32,
    eligible_only: bool,
) -> Vec<FilterChoice> {
    let Some(sh) = wb.sheet(sheet) else { return vec![] };
    if col < range.start.col || col > range.end.col {
        return vec![];
    }
    let off = col - range.start.col;
    let selected = criteria.iter().enumerate().find(|(_, (o, _))| *o == off);
    let selected_identities = match selected {
        Some((_, (_, FilterCriterion::Values { identities, .. }))) if !identities.is_empty() => Some(identities.as_slice()),
        _ => None,
    };
    let prepared = PreparedFilter::new(wb, sheet, sh, range, criteria);
    type ChoiceBucket = ((u8, i64, String), FilterChoice, (String, &'static str));
    let mut seen: std::collections::BTreeMap<Option<String>, ChoiceBucket> = std::collections::BTreeMap::new();
    // Imported end rows cannot add choices beyond the grid either.
    for row in range.start.row.saturating_add(1)..=range.end.row.min(range.start.row.saturating_add(1_000_000)).min(gridcraft_core::MAX_ROWS - 1) {
        if eligible_only && !prepared.row_matches_other_columns(wb, sh, row, off) {
            continue;
        }
        let c = CellRef::new(row, col);
        let v = sh.value(c);
        if filter_dropdown_blank(&v) {
            let on = selected.is_none_or(|(i, (crit_off, crit))| prepared.criterion_matches(wb, sh, row, i, *crit_off, crit, false, false, None));
            seen.entry(None).and_modify(|(_, entry, _)| entry.checked |= on).or_insert((
                sort_key(&Value::Empty),
                FilterChoice { label: "(Blanks)".to_string(), value: None, identity: None, checked: on, day: None },
                (String::new(), ""),
            ));
            continue;
        }
        // Each row is formatted once; its label, identity and checkbox all reuse the text.
        let formatted;
        let shown = if let Some(shown) = selected.and_then(|(i, _)| prepared.preformatted(i, row)) {
            shown
        } else {
            formatted = formatted_value(wb, sh, c, &v);
            &formatted
        };
        let t = display_text(wb, sh, c, shown);
        let on = selected.is_none_or(|(i, (crit_off, crit))| prepared.criterion_matches(wb, sh, row, i, *crit_off, crit, false, false, Some(shown)));
        let base = cell_base_token(&v, shown);
        let split_formulas = sh.show_formulas || selected_identities.is_some_and(|ids| ids.iter().any(|id| id_splits_base(id, &base)));
        let split_fmtws = true;
        let id = cell_identity_token(wb, sh, c, &base, shown, split_formulas, split_fmtws);
        let val_trimmed = v.display().trim().to_string();
        let formula_src = visible_formula_text(wb, sh, c);
        let has_visible_formula = sh.show_formulas && formula_src.is_some();
        let trimmed = t.trim();
        let disp_empty = trimmed.is_empty();
        let base_label = if disp_empty { escape_reserved_blanks_label(&val_trimmed) } else { escape_reserved_blanks_label(trimmed) };
        let raw_value = Some(if has_visible_formula || disp_empty { val_trimmed.clone() } else { trimmed.to_string() });
        let sort = if matches!(v, Value::Text(_)) { (1, 0, base_label.to_ascii_lowercase()) } else { sort_key(&v) };
        let kind_label = match v {
            Value::Number(_) => "number",
            Value::Text(_) => "text",
            Value::Bool(_) => "boolean",
            _ => "error",
        };
        let qualifier = if has_visible_formula {
            format!("result: {val_trimmed}")
        } else if split_formulas && let Some(ft) = formula_src {
            format!("formula: ={ft}")
        } else if disp_empty {
            "formatted blank".to_string()
        } else if !val_trimmed.eq_ignore_ascii_case(base_label.trim()) {
            format!("value: {val_trimmed}")
        } else {
            kind_label.to_string()
        };
        seen.entry(Some(id.clone())).and_modify(|(_, entry, _)| entry.checked |= on).or_insert_with(|| {
            let day = if v.as_f64().is_some() { prepared.day_of(wb, sh, c, &v) } else { None };
            (sort, FilterChoice { label: base_label, value: raw_value, identity: Some(id), checked: on, day }, (qualifier, kind_label))
        });
    }
    let mut values: Vec<_> = seen.into_iter().collect();
    values.sort_by(|(id_a, (sort_a, choice_a, _)), (id_b, (sort_b, choice_b, _))| {
        sort_a
            .0
            .cmp(&sort_b.0)
            .then(sort_a.1.cmp(&sort_b.1))
            .then_with(|| gridcraft_core::compare_text(&sort_a.2, &sort_b.2))
            .then_with(|| gridcraft_core::compare_text(&choice_a.label, &choice_b.label))
            .then_with(|| id_a.cmp(id_b))
    });
    let mut label_counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (_, (_, choice, _)) in &values {
        *label_counts.entry(choice.label.clone()).or_insert(0) += 1;
    }
    let mut qualified: Vec<(FilterChoice, &'static str)> = values
        .into_iter()
        .map(|(_, (_, mut choice, (qualifier, kind_label)))| {
            if label_counts.get(&choice.label).copied().unwrap_or(0) > 1 && !qualifier.is_empty() {
                choice.label = format!("{} ({qualifier})", choice.label);
            }
            (choice, kind_label)
        })
        .collect();
    let mut qualified_counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (choice, _) in &qualified {
        *qualified_counts.entry(choice.label.clone()).or_insert(0) += 1;
    }
    for (choice, kind_label) in &mut qualified {
        if qualified_counts.get(&choice.label).copied().unwrap_or(0) > 1 && !kind_label.is_empty() {
            if let Some(stem) = choice.label.strip_suffix(')') {
                choice.label = format!("{stem}, {kind_label})");
            } else {
                choice.label = format!("{} ({kind_label})", choice.label);
            }
        }
    }
    qualified.into_iter().map(|(choice, _)| choice).collect()
}

/// Distinct display values of a filter column (for the dropdown list).
pub fn filter_values(wb: &Workbook, sheet: usize, col: u32) -> Vec<(String, bool)> {
    filter_choices(wb, sheet, col).into_iter().map(|c| (c.label, c.checked)).collect()
}

#[cfg(test)]
mod unicode_filter_tests {
    use super::super::filter_dates::group_contains;
    use super::*;

    fn is_hidden(s: &Session, row: u32) -> bool {
        s.doc().unwrap().wb.active().unwrap().rows.get(&row).is_some_and(|info| info.hidden)
    }

    /// Unicode-equivalent labels stay visible and checked in value-list filters.
    #[test]
    fn unicode_value_filter_keeps_rows_and_dropdown_in_sync() {
        let mut s = Session::new();
        s.new_workbook();

        s.execute(
            "range.setValues",
            json!({
                "range": "A1",
                "values": [
                    ["Name"],
                    ["ÁRBOL"],
                    ["árbol"],
                    ["ÉCOLE"],
                    ["école"],
                    ["Pino"]
                ]
            }),
        )
        .unwrap();

        s.execute("data.filter", json!({"range": "A1:A6"})).unwrap();

        s.execute("data.filterBy", json!({"column": "A", "values": ["árbol"]})).unwrap();

        // Both uppercase and lowercase forms must match.
        for row in [1, 2] {
            assert!(!is_hidden(&s, row), "row {row} must remain visible");
        }
        for row in [3, 4, 5] {
            assert!(is_hidden(&s, row), "row {row} must be hidden");
        }

        // Case variants share one dropdown entry (as in Excel), and it shows as selected.
        let options = filter_values(&s.doc().unwrap().wb, 0, 0);
        assert_eq!(options.len(), 3, "{options:?}");
        for (label, expected) in [("ÁRBOL", true), ("ÉCOLE", false), ("Pino", false)] {
            let selected = options.iter().find(|(text, _)| text == label).map(|(_, on)| *on);

            assert_eq!(selected, Some(expected), "{label}: {options:?}");
        }

        // Another accented word uses the same comparison.
        s.execute("data.filterBy", json!({"column": "A", "values": ["école"]})).unwrap();

        for row in [1, 2, 5] {
            assert!(is_hidden(&s, row), "row {row} must be hidden");
        }
        for row in [3, 4] {
            assert!(!is_hidden(&s, row), "row {row} must remain visible");
        }

        // Custom filters and value-list filters must agree.
        s.execute(
            "data.filterBy",
            json!({
                "column": "A",
                "custom": {"op": "=", "value": "árbol"}
            }),
        )
        .unwrap();

        for row in [1, 2] {
            assert!(!is_hidden(&s, row));
        }
        for row in [3, 4, 5] {
            assert!(is_hidden(&s, row));
        }
    }

    /// Numeric values and the special Blanks group keep their existing behavior.
    #[test]
    fn unicode_value_filter_preserves_numbers_and_blanks() {
        let mut s = Session::new();
        s.new_workbook();

        s.execute(
            "range.setValues",
            json!({
                "range": "A1",
                "values": [
                    ["Value"],
                    [42],
                    [""],
                    ["Other"]
                ]
            }),
        )
        .unwrap();

        s.execute("data.filter", json!({"range": "A1:A4"})).unwrap();

        s.execute(
            "data.filterBy",
            json!({
                "column": "A",
                "values": ["42"],
                "blanks": true
            }),
        )
        .unwrap();

        assert!(!is_hidden(&s, 1), "numeric value must match");
        assert!(!is_hidden(&s, 2), "blank must remain visible");
        assert!(is_hidden(&s, 3), "unselected text must be hidden");

        let options = filter_values(&s.doc().unwrap().wb, 0, 0);

        for (label, expected) in [("42", true), ("(Blanks)", true), ("Other", false)] {
            let selected = options.iter().find(|(text, _)| text == label).map(|(_, on)| *on);

            assert_eq!(selected, Some(expected), "{label}");
        }
    }

    /// Value keys use character-wise lowercase just like `compare_text`: `"ΟΣ"` matches `"οσ"`
    /// while remaining distinct from final-sigma `"ος"`.
    #[test]
    fn unicode_value_filter_matches_greek_sigma_consistently_with_compare_text() {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "A1", "values": [["Name"], ["ΟΣ"], ["οσ"], ["ος"]]})).unwrap();
        s.execute("data.filter", json!({"range": "A1:A4"})).unwrap();

        s.execute("data.filterBy", json!({"column": "A", "values": ["ΟΣ"]})).unwrap();
        assert!(!is_hidden(&s, 1), "ΟΣ must remain visible");
        assert!(!is_hidden(&s, 2), "οσ must match ΟΣ under compare_text");
        assert!(is_hidden(&s, 3), "final-sigma ος is distinct under compare_text");

        // `ΟΣ`/`οσ` share one entry; final-sigma `ος` stays separate.
        let options = filter_values(&s.doc().unwrap().wb, 0, 0);
        assert_eq!(options.len(), 2, "{options:?}");
        for (label, expected) in [("ΟΣ", true), ("ος", false)] {
            let selected = options.iter().find(|(text, _)| text == label).map(|(_, on)| *on);
            assert_eq!(selected, Some(expected), "{label}: {options:?}");
        }
    }

    /// `filter_selection` keeps comparator-distinct labels (`"ΟΣ"` vs `"ος"`) separate when
    /// round-tripping an unchanged selection.
    #[test]
    fn filter_selection_keeps_greek_final_sigma_distinct() {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "A1", "values": [["Name"], ["ΟΣ"], ["ος"]]})).unwrap();
        s.execute("data.filter", json!({"range": "A1:A3"})).unwrap();
        s.execute("data.filterBy", json!({"column": "A", "values": ["ΟΣ"]})).unwrap();

        let choices = filter_values(&s.doc().unwrap().wb, 0, 0);
        let merged = filter_selection(&s.doc().unwrap().wb, 0, 0, &choices);
        assert_eq!(merged.iter().find(|(t, _)| t == "ΟΣ").map(|(_, on)| *on), Some(true), "{merged:?}");
        assert_eq!(merged.iter().find(|(t, _)| t == "ος").map(|(_, on)| *on), Some(false), "{merged:?}");

        let values: Vec<String> = merged.into_iter().filter_map(|(v, on)| on.then_some(v)).collect();
        s.execute("data.filterBy", json!({"column": "A", "values": values})).unwrap();
        assert!(!is_hidden(&s, 1), "ΟΣ stays visible after unchanged apply");
        assert!(is_hidden(&s, 2), "ος stays excluded after unchanged apply");
    }

    /// A checklist identity saved with ASCII-only folding (`Ä` as `d:t:%C3%84:%C3%84`) still matches its row,
    /// and the dropdown still shows that entry as checked.
    #[test]
    fn legacy_ascii_folded_identity_keeps_matching_its_row() {
        use gridcraft_core::{CellRef, RangeRef};
        use gridcraft_model::AutoFilter;
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "A1", "values": [["Name"], ["Ä"], ["Other"]]})).unwrap();
        let sh = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap();
        sh.autofilter = Some(AutoFilter {
            range: RangeRef::new(CellRef::new(0, 0), CellRef::new(2, 0)),
            criteria: vec![(
                0,
                FilterCriterion::Values {
                    values: vec!["Ä".into()],
                    blanks: false,
                    identities: vec!["d:t:%C3%84:%C3%84".into()],
                    dates: vec![],
                    calendar_type: None,
                },
            )],
            no_button: vec![],
        });
        s.execute("data.reapply", json!({})).unwrap();
        assert!(!is_hidden(&s, 1), "legacy identity must keep its row visible");
        assert!(is_hidden(&s, 2));
        let options = filter_values(&s.doc().unwrap().wb, 0, 0);
        assert_eq!(options.iter().find(|(t, _)| t == "Ä").map(|(_, on)| *on), Some(true), "{options:?}");
        assert_eq!(options.iter().find(|(t, _)| t == "Other").map(|(_, on)| *on), Some(false), "{options:?}");
    }

    /// A legacy identity for one case variant selects every row of the merged entry, as reapplying the unchanged checklist does.
    #[test]
    fn legacy_ascii_folded_identity_matches_all_case_variants_of_its_entry() {
        use gridcraft_core::{CellRef, RangeRef};
        use gridcraft_model::AutoFilter;
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "A1", "values": [["Name"], ["Ä"], ["ä"], ["Other"]]})).unwrap();
        let sh = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap();
        sh.autofilter = Some(AutoFilter {
            range: RangeRef::new(CellRef::new(0, 0), CellRef::new(3, 0)),
            criteria: vec![(
                0,
                FilterCriterion::Values {
                    values: vec!["Ä".into()],
                    blanks: false,
                    identities: vec!["d:t:%C3%84:%C3%84".into()],
                    dates: vec![],
                    calendar_type: None,
                },
            )],
            no_button: vec![],
        });
        s.execute("data.reapply", json!({})).unwrap();
        assert!(!is_hidden(&s, 1) && !is_hidden(&s, 2), "both case variants share the checked entry");
        assert!(is_hidden(&s, 3));
        let choices = filter_choices(&s.doc().unwrap().wb, 0, 0);
        assert_eq!(choices.len(), 2, "{choices:?}");
        let again: Vec<String> = choices.iter().filter(|c| c.checked).filter_map(|c| c.identity.clone()).collect();
        let sh = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().wb).sheet_mut(0).unwrap();
        sh.autofilter.as_mut().unwrap().criteria =
            vec![(0, FilterCriterion::Values { values: vec!["Ä".into()], blanks: false, identities: again, dates: vec![], calendar_type: None })];
        s.execute("data.reapply", json!({})).unwrap();
        assert!(!is_hidden(&s, 1) && !is_hidden(&s, 2) && is_hidden(&s, 3), "reapplying the unchanged checklist keeps the same rows");
    }

    /// Building the dropdown and applying a value criterion format each non-blank cell once (the
    /// dropdown formatted it 4 to 7 times), and the entries stay as they were.
    #[test]
    fn dropdown_and_apply_format_each_cell_once() {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("range.setValues", json!({"range": "A1", "values": [["H"], [1.5], [45000], ["text"], [42], [7], [null], [3]]})).unwrap();
        s.execute("cell.set", json!({"cell": "A9", "input": "=A2*2"})).unwrap();
        for (range, code) in [("A2", "0.00"), ("A3", "m/d/yyyy"), ("A4", "@"), ("A5", ";;;"), ("A6", "0.0 \"kg\""), ("A9", "0.0")] {
            s.execute("home.numberFormat", json!({"range": range, "code": code})).unwrap();
        }
        s.execute("data.filter", json!({"range": "A1:A9"})).unwrap();
        let non_blank = 7;
        fn format_calls(f: impl FnOnce()) -> usize {
            FORMAT_CALLS.with(|n| n.set(0));
            f();
            FORMAT_CALLS.with(std::cell::Cell::get)
        }
        // The entries as the dropdown built them before it formatted each row once.
        let expected = |text_checked: bool| {
            [
                ("1.50", Some("d:n:1.5:1.50")),
                ("3", Some("d:n:3:3")),
                ("3.0", Some("d:n:3:3.0")),
                ("7.0 kg", Some("d:n:7:7.0%20kg")),
                ("42", Some("w:n:42:42:")),
                ("3/15/2023", Some("d:n:45000:3%2F15%2F2023")),
                ("text", Some("d:t:text:text")),
                ("(Blanks)", None),
            ]
            .map(|(label, identity): (&str, Option<&str>)| FilterChoice {
                label: label.into(),
                value: identity.map(|_| label.into()),
                identity: identity.map(Into::into),
                checked: label != "text" || text_checked,
                day: (label == "3/15/2023").then_some((2023, 3, 15)),
            })
            .to_vec()
        };
        let wb = s.doc().unwrap().wb.clone();
        assert_eq!(format_calls(|| drop(filter_choices(&wb, 0, 0))), non_blank, "no criterion");
        let choices = filter_choices(&wb, 0, 0);
        assert_eq!(choices, expected(true));
        let checks: Vec<_> = choices.iter().map(|c| (c, c.label != "text")).collect();
        s.execute("data.filterBy", filter_choices_params("A", &checks)).unwrap();
        let mut wb = (*s.doc().unwrap().wb).clone();
        assert!(wb.active().unwrap().is_row_hidden(3) && !wb.active().unwrap().is_row_hidden(1));
        assert_eq!(format_calls(|| drop(filter_choices(&wb, 0, 0))), non_blank, "with a criterion on the column");
        assert_eq!(filter_choices(&wb, 0, 0), expected(false));
        assert_eq!(format_calls(|| apply_filter(&mut wb, 0)), non_blank, "applying the criterion");

        // A canonical spelling with no matching label needs the whole column scanned before
        // checking rows. The scan's formatted text is reused by both consumers.
        s.execute("data.filterBy", json!({"column": "A", "values": ["1.5"]})).unwrap();
        let mut wb = (*s.doc().unwrap().wb).clone();
        let mut choices = Vec::new();
        assert_eq!(format_calls(|| choices = filter_choices(&wb, 0, 0)), non_blank, "with a criterion without identities");
        assert_eq!(choices.iter().filter(|c| c.checked).map(|c| c.label.as_str()).collect::<Vec<_>>(), ["1.50"]);
        assert_eq!(format_calls(|| apply_filter(&mut wb, 0)), non_blank, "applying a criterion without identities");
        assert!(!wb.active().unwrap().is_row_hidden(1) && wb.active().unwrap().is_row_hidden(2));
    }

    /// The date-tree index answers what the item list answers, at every level of item (a year, a month,
    /// a day, a day with an hour, a day with no month) and for every day of a span of years.
    #[test]
    fn date_items_answer_as_the_item_list_does() {
        let item = |year: u16, month: Option<u8>, day: Option<u8>, hour: Option<u8>| DateGroup { year, month, day, hour, minute: None, second: None };
        let groups = [
            item(2024, None, None, None),
            item(2023, Some(2), None, None),
            item(2022, Some(12), Some(31), None),
            item(2021, Some(7), Some(4), Some(9)),
            item(2020, None, Some(29), None),
        ];
        let items = DateItems::new(&groups);
        let mut hits = 0;
        for serial in 43_800..46_000 {
            for fraction in [0.0, 0.4, 0.5] {
                let t = datetime_from_serial(DateSystem::D1900, f64::from(serial) + fraction).unwrap();
                let listed = groups.iter().any(|g| group_contains(g, &t));
                assert_eq!(items.contains(&t), listed, "{}-{}-{} {}", t.year, t.month, t.day, t.hour);
                hits += usize::from(listed);
            }
        }
        assert!(hits > 0, "the span holds dates the items name");
    }

    /// Items that name an hour, a minute or a day with no month are answered from the index like the others:
    /// a thousand of them agree with the item list at every probed moment, and the index holds one set for
    /// each combination of named levels, not one entry per item.
    #[test]
    fn timed_date_items_are_answered_from_the_index_by_their_levels() {
        let groups: Vec<DateGroup> = (0..1_000u32)
            .map(|i| DateGroup {
                year: 2000 + (i % 40) as u16,
                month: (i % 3 != 0).then_some((i % 12 + 1) as u8),
                day: (i % 4 != 1).then_some((i % 28 + 1) as u8),
                hour: (i % 5 != 2).then_some((i % 24) as u8),
                minute: (i % 7 == 3).then_some((i % 60) as u8),
                second: None,
            })
            .collect();
        let items = DateItems::new(&groups);
        assert!(items.by_levels.len() <= 32, "{} sets", items.by_levels.len());
        let mut hits = 0;
        for day in 36_526..36_546 {
            for minute in (0..1_440).step_by(13) {
                let t = datetime_from_serial(DateSystem::D1900, f64::from(day) + f64::from(minute) / 1_440.0).unwrap();
                let listed = groups.iter().any(|g| group_contains(g, &t));
                assert_eq!(items.contains(&t), listed, "{}-{}-{} {}:{}", t.year, t.month, t.day, t.hour, t.minute);
                hits += usize::from(listed);
            }
        }
        assert!(hits > 0, "the probes hit timed items");
    }
}
