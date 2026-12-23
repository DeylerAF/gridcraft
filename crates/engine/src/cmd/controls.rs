//! Form controls (Insert › Controls): buttons that run a macro or a command; sliders and spin
//! buttons that hold a whole number from 0 to 30000; check boxes and option buttons that hold a
//! state; drop-downs and list boxes that hold a position in a range of cells; group boxes and
//! labels that only sit on the sheet.
//!
//! A control's value lives on the control and, when it has a link, in its linked cell. Setting it
//! goes through `cell.set` (or the commands of its kind), so dependents recalculate and Undo takes
//! both back as one step; editing a linked cell moves the control (see [`sync_linked_values`]).
//! A control's action runs after its value changes, through the macro policy with the document's
//! trust, so a control from a file someone else made asks before it runs anything. What a list
//! offers and which option buttons form a group is in [`choices`].

mod choices;

use gridcraft_core::{CellError, CellRef, Value};
use gridcraft_model::{
    Anchor, AnchorMode, CONTROL_MAX, CheckState, ControlAction, ControlKind, DEFAULT_LINES, FormControl, ListSelection, MAX_MACRO_NAME, MacroInput,
    ObjKind, Sheet, Workbook,
};
use serde_json::{Value as Json, json};

use choices::source_range;
pub use choices::{MAX_ITEMS, group_of, item_at, item_count, items};
pub(crate) use choices::{mark_first_buttons, sync_linked_values};

use super::{
    CommandSpec, EngineError, Result, Session, anchor_mode_param, bad, bool_param, cell_param, cmd, edit, f64_param, find_command, has_doc,
    split_sheet, stash, str_param, u32_param,
};
use crate::macros::policy::{Policy, macro_policy};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "insert.button",
            "Button",
            ["Insert", "Controls"],
            None,
            "{at?: \"B2\" (or cell), dx?, dy?, width?, height?, text?, macro?: name, input?: \"selection\" | \"B2:D9\", output?: \"F2\", command?: id, params?: {..}} places a button; pressing it runs the macro or the command → {control: id}",
            has_doc,
            insert_button
        ),
        cmd!(
            "insert.slider",
            "Slider",
            ["Insert", "Controls"],
            None,
            "{at?: \"B2\" (or cell), dx?, dy?, width?, height?, link?: \"$B$1\" | \"Sheet2!$B$1\", min?: 0, max?: 100, step?: 1, page?: 10, value?, horizontal?: true} whole numbers, 0 ≤ min < max ≤ 30000, 1 ≤ step ≤ max − min, page ≥ step → {control: id}",
            has_doc,
            |s, p| insert_number_control(s, p, ControlKind::Slider)
        ),
        cmd!(
            "insert.spinButton",
            "Spin Button",
            ["Insert", "Controls"],
            None,
            "{at?: \"B2\" (or cell), dx?, dy?, width?, height?, link?: \"$B$1\", min?: 0, max?: 100, step?: 1, value?} whole numbers, 0 ≤ min < max ≤ 30000, 1 ≤ step ≤ max − min → {control: id}",
            has_doc,
            |s, p| insert_number_control(s, p, ControlKind::Spin)
        ),
        cmd!(
            "insert.checkBoxControl",
            "Check Box",
            ["Insert", "Controls"],
            None,
            "{at?: \"B2\" (or cell), dx?, dy?, width?, height?, text?, link?: \"$B$1\" | \"Sheet2!$B$1\", value?: true | false | \"mixed\", flat?} a check box: TRUE, FALSE or #N/A in its linked cell → {control: id}",
            has_doc,
            |s, p| insert_choice(s, p, ControlKind::CheckBox)
        ),
        cmd!(
            "insert.optionButton",
            "Option Button",
            ["Insert", "Controls"],
            None,
            "{at?: \"B2\" (or cell), dx?, dy?, width?, height?, text?, link?: \"$B$1\", value?: true, flat?} an option button: one of its group (the option buttons inside the same group box, or all outside one); choosing it writes its position in the group to the group's cell → {control: id}",
            has_doc,
            |s, p| insert_choice(s, p, ControlKind::OptionButton)
        ),
        cmd!(
            "insert.dropDownControl",
            "Drop Down",
            ["Insert", "Controls"],
            None,
            "{at?: \"B2\" (or cell), dx?, dy?, width?, height?, source: \"$A$1:$A$9\" | \"Sheet2!$A$1:$A$9\", link?: \"$B$1\", lines?: 8, value?: position} a drop-down of the cells of source; its choice (a position from 1) is written to the linked cell → {control: id}",
            has_doc,
            |s, p| insert_choice(s, p, ControlKind::DropDown)
        ),
        cmd!(
            "insert.listBox",
            "List Box",
            ["Insert", "Controls"],
            None,
            "{at?: \"B2\" (or cell), dx?, dy?, width?, height?, source: \"$A$1:$A$9\", link?: \"$B$1\", selection?: \"single\" | \"multi\" | \"extend\", value?: position, selected?: [positions]} a list box of the cells of source; one choice goes to the linked cell, several stay in the control → {control: id}",
            has_doc,
            |s, p| insert_choice(s, p, ControlKind::ListBox)
        ),
        cmd!(
            "insert.groupBox",
            "Group Box",
            ["Insert", "Controls"],
            None,
            "{at?: \"B2\" (or cell), dx?, dy?, width?, height?, text?} a frame that groups the option buttons inside it; it does nothing → {control: id}",
            has_doc,
            |s, p| insert_choice(s, p, ControlKind::GroupBox)
        ),
        cmd!(
            "insert.labelControl",
            "Label",
            ["Insert", "Controls"],
            None,
            "{at?: \"B2\" (or cell), dx?, dy?, width?, height?, text?} a caption on the sheet; it does nothing → {control: id}",
            has_doc,
            |s, p| insert_choice(s, p, ControlKind::Label)
        ),
        cmd!(
            "control.format",
            "Format Control",
            [],
            None,
            "{id, text?, name?, link?: \"$B$1\" | \"\" (no link), min?, max?, step?, page?, value?, horizontal?, print?, locked?, flat?, source?, lines?, selection?, selected?} sets the properties the control's kind has and refuses the others → the control (as control.list)",
            has_doc,
            format
        ),
        cmd!(
            "control.assign",
            "Assign Action",
            [],
            None,
            "{id, macro?: name, input?: \"selection\" | \"B2:D9\", output?: \"F2\" | command?: id, params?: {..} | clear?: true} sets what a control runs (a button when pressed; any value control after its value changes) → the control",
            has_doc,
            assign
        ),
        cmd!(
            "control.setValue",
            "Change Control Value",
            [],
            None,
            "{id, value, selected?} sets a control's value and writes its linked cell: a number (slider, spin button, drop-down, single-choice list: a position, 0 = none), true | false | \"mixed\" (check box), true (option button), or selected: [positions] (a list with several choices; writes no cell) → {value}",
            has_doc,
            set_value
        ),
        cmd!(
            "control.press",
            "Press Button",
            [],
            None,
            "{id, approve?: bool, onConflict?, overwrite?} runs a button's macro or command (through the macro policy, with the workbook's trust; a workbook from a file asks first) → what the macro or command returned",
            has_doc,
            press
        ),
        cmd!(query "control.list", "Form Controls", [], None, "{} → the active sheet's controls: [{id, kind, name, text?, at, link?, source?, value?, state?, selected?, items?, count?, action?, …}]; a list's items are its cells as shown (at most 500), count is all of them", has_doc, list),
    ]
}

/// The longest caption or name a control takes.
const MAX_TEXT: usize = 1_024;
/// The largest position (row number) a list's choice takes.
const MAX_POSITION: u32 = 1_048_576;
/// The most positions a list with several choices takes in one command.
const MAX_SELECTED: usize = 10_000;

/// A state as the commands report it: true, false or "mixed".
fn state_json(st: CheckState) -> Json {
    match st {
        CheckState::Checked => json!(true),
        CheckState::Unchecked => json!(false),
        CheckState::Mixed => json!("mixed"),
    }
}

/// The control as the commands report it: its kind, place and properties; for a list, its items
/// (at most [`items`]'s 500, as shown in the cells) and their count.
fn control_json(wb: &Workbook, host: usize, c: &FormControl) -> Json {
    let kind = match c.kind {
        ControlKind::Button => "button",
        ControlKind::Slider => "slider",
        ControlKind::Spin => "spinButton",
        ControlKind::CheckBox => "checkBox",
        ControlKind::OptionButton => "optionButton",
        ControlKind::DropDown => "dropDown",
        ControlKind::ListBox => "listBox",
        ControlKind::GroupBox => "groupBox",
        ControlKind::Label => "label",
    };
    let mut o = json!({
        "id": c.id,
        "kind": kind,
        "name": c.display_name(),
        "at": c.anchor.cell.a1(),
        "width": c.anchor.width,
        "height": c.anchor.height,
        "print": c.print,
        "locked": c.locked,
        "flat": c.flat,
    });
    if c.kind.has_text() {
        o["text"] = json!(c.text);
    }
    if let Some(a) = &c.action {
        o["action"] = serde_json::to_value(a).unwrap_or(Json::Null);
    }
    if let Some(l) = &c.link {
        o["link"] = json!(l);
    }
    match c.kind {
        ControlKind::Button | ControlKind::GroupBox | ControlKind::Label => {}
        ControlKind::Slider | ControlKind::Spin => {
            o["value"] = json!(c.value);
            o["min"] = json!(c.min);
            o["max"] = json!(c.max);
            o["step"] = json!(c.step);
            if c.kind == ControlKind::Slider {
                o["page"] = json!(c.page);
                o["horizontal"] = json!(c.horizontal);
            }
        }
        ControlKind::CheckBox => o["value"] = state_json(c.state),
        ControlKind::OptionButton => o["value"] = json!(c.state == CheckState::Checked),
        ControlKind::DropDown | ControlKind::ListBox => {
            if let Some(src) = &c.source {
                o["source"] = json!(src);
            }
            o["count"] = json!(item_count(wb, host, c));
            o["items"] = json!(items(wb, host, c));
            if c.kind == ControlKind::DropDown {
                o["value"] = json!(c.value);
                o["lines"] = json!(c.lines);
            } else {
                o["selection"] = json!(match c.selection {
                    ListSelection::Single => "single",
                    ListSelection::Multi => "multi",
                    ListSelection::Extend => "extend",
                });
                if c.selection == ListSelection::Single {
                    o["value"] = json!(c.value);
                } else {
                    o["selected"] = json!(c.selected);
                }
            }
        }
    }
    o
}

fn list(s: &mut Session, _: &Json) -> Result<Json> {
    let d = s.doc()?;
    let host = d.wb.active_sheet();
    let sh = d.wb.active().ok_or(EngineError::NoDocument)?;
    Ok(Json::Array(sh.controls.iter().map(|c| control_json(&d.wb, host, c)).collect()))
}

/// A whole number from 0 to 30000 named `key`, if given. Numbers in text (`"12"`) count; anything
/// else is refused with a message that names the parameter.
fn whole(cmd: &str, p: &Json, key: &str) -> Result<Option<u32>> {
    let v = match p.get(key) {
        None | Some(Json::Null) => return Ok(None),
        Some(Json::Number(n)) => n.as_f64(),
        Some(Json::String(t)) => t.trim().parse::<f64>().ok(),
        Some(_) => None,
    };
    match v {
        Some(x) if x.is_finite() && x.fract() == 0.0 && (0.0..=CONTROL_MAX as f64).contains(&x) => Ok(Some(x as u32)),
        _ => Err(bad(cmd, format!("`{key}` must be a whole number from 0 to {CONTROL_MAX}"))),
    }
}

fn text_param(cmd: &str, p: &Json, key: &str) -> Result<Option<String>> {
    match p.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::String(t)) if t.chars().count() <= MAX_TEXT => Ok(Some(t.clone())),
        Some(Json::String(_)) => Err(bad(cmd, format!("`{key}` is longer than {MAX_TEXT} characters"))),
        Some(_) => Err(bad(cmd, format!("`{key}` must be text"))),
    }
}

/// The cell a link names, from the control's sheet `host`: `(sheet index, cell)`. `None` when it
/// doesn't name one cell of an existing sheet (a link into a deleted sheet reads `#REF!`).
pub fn link_target(wb: &Workbook, host: usize, link: &str) -> Option<(usize, CellRef)> {
    let text = link.trim().trim_start_matches('=');
    let (sheet, body) = split_sheet(text);
    let si = match sheet {
        Some(n) => wb.sheet_index(&n)?,
        None => host,
    };
    wb.sheet(si)?;
    Some((si, CellRef::parse(body.trim())?))
}

/// Says the sheet of a stored reference that names none, for a control that goes to another sheet.
pub(crate) fn on_sheet(reference: &mut String, sheet: &str) {
    let text = reference.trim().trim_start_matches('=');
    if !text.is_empty() && split_sheet(text).0.is_none() {
        *reference = format!("{}!{text}", gridcraft_formula::quote_sheet(sheet));
    }
}

/// A link parameter in its stored form: `$B$2` on the host sheet, `'My Sheet'!$B$2` elsewhere.
/// An empty text removes the link.
fn link_param(cmd: &str, wb: &Workbook, host: usize, p: &Json) -> Result<Option<Option<String>>> {
    let text = match p.get("link") {
        None => return Ok(None),
        Some(Json::Null) => return Ok(Some(None)),
        Some(Json::String(t)) => t.trim(),
        Some(_) => return Err(bad(cmd, "`link` must be a cell reference such as $B$1")),
    };
    if text.is_empty() {
        return Ok(Some(None));
    }
    let (si, c) = link_target(wb, host, text)
        .ok_or_else(|| bad(cmd, format!("`{text}` isn't a cell of this workbook; the link must be one cell, such as $B$1")))?;
    let abs = format!("${}${}", gridcraft_core::col_to_letters(c.col), c.row as u64 + 1);
    Ok(Some(Some(if si == host {
        abs
    } else {
        let name = wb.sheet(si).map(|sh| sh.name.clone()).unwrap_or_default();
        format!("{}!{abs}", gridcraft_formula::quote_sheet(&name))
    })))
}

/// The anchor of a new control: `at` or `cell` (default the active cell), with its size.
fn new_anchor(s: &Session, p: &Json, size: (f32, f32)) -> Result<Anchor> {
    let cell = match cell_param(s, p, "at")? {
        Some(c) => c,
        None => cell_param(s, p, "cell")?.unwrap_or(s.doc()?.selection.active),
    };
    let dim = |k: &str, v: f32| f64_param(p, k).filter(|x| x.is_finite()).map_or(v, |x| x.clamp(4.0, 10_000.0) as f32);
    let off = |k: &str| f64_param(p, k).filter(|x| x.is_finite()).map_or(0.0, |x| x.clamp(-10_000.0, 10_000.0) as f32);
    Ok(Anchor {
        cell,
        dx: off("dx"),
        dy: off("dy"),
        width: dim("width", size.0),
        height: dim("height", size.1),
        mode: anchor_mode_param(p).unwrap_or(AnchorMode::MoveOnly),
    })
}

fn insert_button(s: &mut Session, p: &Json) -> Result<Json> {
    const CMD: &str = "insert.button";
    let anchor = new_anchor(s, p, (96.0, 28.0))?;
    let action = action_param(s, CMD, p)?;
    let d = s.doc()?;
    crate::cmd::refuse_locked_objects(s, d.wb.active_sheet())?;
    let id = d.wb.next_object_id();
    let text = text_param(CMD, p, "text")?.unwrap_or_else(|| format!("Button {id}"));
    let sheet = d.wb.active_sheet();
    let font = new_letters(&d.wb);
    let control = FormControl { id, kind: ControlKind::Button, anchor, text, font, action, ..FormControl::default() };
    edit(s, |cx| {
        cx.sheet_mut(sheet)?.controls.push(control);
        Ok(json!({"control": id}))
    })
}

fn insert_number_control(s: &mut Session, p: &Json, kind: ControlKind) -> Result<Json> {
    let cmd = if kind == ControlKind::Slider { "insert.slider" } else { "insert.spinButton" };
    let horizontal = bool_param(p, "horizontal").unwrap_or(true);
    let size = match kind {
        ControlKind::Slider if horizontal => (144.0, 18.0),
        ControlKind::Slider => (18.0, 144.0),
        _ => (18.0, 36.0),
    };
    let anchor = new_anchor(s, p, size)?;
    let d = s.doc()?;
    let sheet = d.wb.active_sheet();
    crate::cmd::refuse_locked_objects(s, sheet)?;
    let id = d.wb.next_object_id();
    let mut c = FormControl { id, kind, anchor, horizontal, ..FormControl::default() };
    numbers(cmd, p, &mut c)?;
    if let Some(link) = link_param(cmd, &d.wb, sheet, p)? {
        c.link = link;
    }
    let given = whole(cmd, p, "value")?;
    // Without a value, a control starts at the number its linked cell holds (or its minimum).
    let start = given.map(f64::from).or_else(|| linked_number(&d.wb, sheet, &c)).unwrap_or(c.min as f64);
    c.value = c.snap(start);
    let value = c.value;
    let link = c.link.clone();
    s.grouped(&format!("Insert {}", kind.label()), |s| {
        edit(s, |cx| {
            cx.sheet_mut(sheet)?.controls.push(c);
            Ok(())
        })?;
        if given.is_some() {
            write_link(s, sheet, link.as_deref(), value)?;
        }
        Ok(json!({"control": id}))
    })
}

/// Applies `min`, `max`, `step`, `page` and `value` from `p` to `c` and checks the result.
fn numbers(cmd: &str, p: &Json, c: &mut FormControl) -> Result<()> {
    for (key, slot) in [("min", &mut c.min), ("max", &mut c.max), ("step", &mut c.step), ("page", &mut c.page)] {
        if let Some(v) = whole(cmd, p, key)? {
            *slot = v;
        }
    }
    // A new slider's page follows a larger step unless it was given.
    if p.get("page").is_none() && c.page < c.step {
        c.page = c.step;
    }
    c.check_numbers().map_err(|e| bad(cmd, e))
}

/// The number the control's linked cell holds, if it holds one.
fn linked_number(wb: &Workbook, host: usize, c: &FormControl) -> Option<f64> {
    let (si, cell) = link_target(wb, host, c.link.as_deref()?)?;
    wb.sheet(si)?.cell(cell)?.value.as_f64()
}

/// Writes `value` to the linked cell through `cell.set` (nothing without a link, or when the cell
/// already shows `value`, formula or not: Format Control's OK sends the value back every time, and
/// a write that changes nothing must not turn a formula into a constant or fail on a locked cell
/// of a protected sheet; a real change replaces a formula with the constant, as in Excel).
fn write_link(s: &mut Session, host: usize, link: Option<&str>, value: u32) -> Result<()> {
    let Some(link) = link else { return Ok(()) };
    let Some((si, cell)) = link_target(&s.doc()?.wb, host, link) else { return Ok(()) };
    let holds = s.doc()?.wb.sheet(si).and_then(|sh| sh.cell(cell)).and_then(|c| c.value.as_f64());
    if holds == Some(value as f64) {
        return Ok(());
    }
    s.execute("cell.set", json!({"sheet": si, "cell": cell.a1(), "input": value.to_string()}))?;
    Ok(())
}

/// The control `id` names on the active sheet: (sheet, its index in `controls`, a copy).
fn find(s: &Session, cmd: &str, p: &Json) -> Result<(usize, usize, FormControl)> {
    let id = u32_param(p, "id").ok_or_else(|| bad(cmd, "missing `id` (a control id from control.list)"))?;
    let d = s.doc()?;
    let sheet = d.wb.active_sheet();
    let sh = d.wb.sheet(sheet).ok_or(EngineError::NoDocument)?;
    let i = sh.controls.iter().position(|c| c.id == id).ok_or_else(|| bad(cmd, format!("there is no control {id} on this sheet")))?;
    let c = sh.controls.get(i).cloned().ok_or_else(|| bad(cmd, "no such control"))?;
    Ok((sheet, i, c))
}

/// Drawing objects on a protected sheet can't be changed while they are locked.
/// For the object commands (`object.move`, `object.delete`, `object.setAnchorMode`, `arrange.*`,
/// `arrange.align`): refuses to change the objects `ids` on `sheet` when its protection locks them. A
/// form control says itself whether it is locked, as `control.format` and `control.assign` have it.
pub(crate) fn check_objects_unlocked(s: &Session, sheet: usize, kind: ObjKind, ids: &[u32]) -> Result<()> {
    let free = |sh: &Sheet| kind == ObjKind::Control && !sh.controls.iter().any(|c| c.locked && ids.contains(&c.id));
    if s.doc()?.wb.sheet(sheet).is_some_and(free) {
        return Ok(());
    }
    crate::cmd::refuse_locked_objects(s, sheet)
}

fn check_unlocked(s: &Session, sheet: usize, c: &FormControl) -> Result<()> {
    if c.locked { crate::cmd::refuse_locked_objects(s, sheet) } else { Ok(()) }
}

/// A whole number from `min` to `max` named `key`, if given (numbers in text count). Anything
/// else is refused with a message that names the parameter and its range.
fn int_param(cmd: &str, p: &Json, key: &str, min: u64, max: u64) -> Result<Option<u64>> {
    let v = match p.get(key) {
        None | Some(Json::Null) => return Ok(None),
        Some(Json::Number(n)) => n.as_f64(),
        Some(Json::String(t)) => t.trim().parse::<f64>().ok(),
        Some(_) => None,
    };
    match v {
        Some(x) if x.is_finite() && x.fract() == 0.0 && x >= min as f64 && x <= max as f64 => Ok(Some(x as u64)),
        _ => Err(bad(cmd, format!("`{key}` must be a whole number from {min} to {max}"))),
    }
}

/// The number `value` names, for a slider or spin button.
fn number_arg(cmd: &str, p: &Json) -> Result<f64> {
    match p.get("value") {
        Some(Json::Number(n)) => n.as_f64(),
        Some(Json::String(t)) => t.trim().parse::<f64>().ok(),
        _ => None,
    }
    .filter(|v| v.is_finite())
    .ok_or_else(|| bad(cmd, "`value` must be a number"))
}

/// A check box's state from `value`: true, false or "mixed" (any case). None when absent.
fn state_arg(cmd: &str, p: &Json) -> Result<Option<CheckState>> {
    let word = match p.get("value") {
        None | Some(Json::Null) => return Ok(None),
        Some(Json::Bool(b)) => (if *b { "true" } else { "false" }).to_string(),
        Some(Json::String(t)) => t.trim().to_ascii_lowercase(),
        Some(_) => String::new(),
    };
    match word.as_str() {
        "true" => Ok(Some(CheckState::Checked)),
        "false" => Ok(Some(CheckState::Unchecked)),
        "mixed" => Ok(Some(CheckState::Mixed)),
        _ => Err(bad(cmd, "`value` must be true, false or \"mixed\"")),
    }
}

/// Whether `value` chooses an option button. Absent does not; true does. False and "mixed" are
/// refused: an option button is cleared only by choosing another one of its group, or by its
/// group's cell.
fn option_arg(cmd: &str, p: &Json) -> Result<bool> {
    match state_arg(cmd, p)? {
        None => Ok(false),
        Some(CheckState::Checked) => Ok(true),
        Some(_) => Err(bad(cmd, "an option button is only chosen (`value` true): choosing another one of its group clears it")),
    }
}

/// A list's position from `value`: 0 (none) up to `count` and no further than a row number.
fn position_arg(cmd: &str, p: &Json, count: u64) -> Result<Option<u32>> {
    let max = count.min(u64::from(MAX_POSITION));
    Ok(int_param(cmd, p, "value", 0, max)?.map(|n| n as u32))
}

/// The positions a list with several choices takes from `selected`: whole numbers from 1 to
/// `count`, in order and without repeats. None when absent.
fn selected_arg(cmd: &str, p: &Json, count: u64) -> Result<Option<Vec<u32>>> {
    let arr = match p.get("selected") {
        None | Some(Json::Null) => return Ok(None),
        Some(Json::Array(a)) => a,
        Some(_) => return Err(bad(cmd, "`selected` must be a list of positions")),
    };
    let max = count.min(u64::from(MAX_POSITION)) as f64;
    if arr.len() > MAX_SELECTED {
        return Err(bad(cmd, format!("`selected` takes at most {MAX_SELECTED} positions")));
    }
    let mut out = Vec::with_capacity(arr.len());
    for x in arr {
        let n = match x {
            Json::Number(n) => n.as_f64(),
            Json::String(t) => t.trim().parse::<f64>().ok(),
            _ => None,
        };
        match n {
            Some(n) if n.fract() == 0.0 && n >= 1.0 && n <= max => out.push(n as u32),
            _ => return Err(bad(cmd, format!("`selected` must be positions from 1 to {}", max as u64))),
        }
    }
    out.sort_unstable();
    out.dedup();
    Ok(Some(out))
}

/// A list's `source` from `p`: reference text naming one range of this workbook (`$A$1:$A$9`,
/// `Data!$A$1:$A$9`). Empty removes it. None when absent.
fn source_arg(cmd: &str, wb: &Workbook, host: usize, p: &Json) -> Result<Option<Option<String>>> {
    let text = match p.get("source") {
        None => return Ok(None),
        Some(Json::Null) => return Ok(Some(None)),
        Some(Json::String(t)) => t.trim().trim_start_matches('=').trim().to_string(),
        Some(_) => return Err(bad(cmd, "`source` must be a range such as $A$1:$A$9")),
    };
    if text.is_empty() {
        return Ok(Some(None));
    }
    if text.chars().count() > 300 {
        return Err(bad(cmd, "`source` is longer than 300 characters"));
    }
    if source_range(wb, host, &text).is_none() {
        return Err(bad(cmd, format!("`{text}` isn't a range of this workbook; the source must be a range such as $A$1:$A$9")));
    }
    // A sheet name that needs quotes is quoted as a link's is, or Excel and LibreOffice drop the list.
    let (sheet, body) = split_sheet(&text);
    let stored = match sheet {
        Some(name) => format!("{}!{}", gridcraft_formula::quote_sheet(&name), body.trim()),
        None => text.to_string(),
    };
    Ok(Some(Some(stored)))
}

/// A drop-down's rows from `lines`: 1 to 100.
fn lines_arg(cmd: &str, p: &Json) -> Result<Option<u32>> {
    Ok(int_param(cmd, p, "lines", 1, 100)?.map(|n| n as u32))
}

/// A list box's choice type from `selection`: "single", "multi" or "extend".
fn selection_arg(cmd: &str, p: &Json) -> Result<Option<ListSelection>> {
    match str_param(p, "selection").map(|t| t.trim().to_ascii_lowercase()) {
        None => Ok(None),
        Some(t) => match t.as_str() {
            "single" => Ok(Some(ListSelection::Single)),
            "multi" => Ok(Some(ListSelection::Multi)),
            "extend" => Ok(Some(ListSelection::Extend)),
            _ => Err(bad(cmd, "`selection` must be \"single\", \"multi\" or \"extend\"")),
        },
    }
}

/// The command that inserts a control of `kind`.
fn insert_name(kind: ControlKind) -> &'static str {
    match kind {
        ControlKind::Button => "insert.button",
        ControlKind::Slider => "insert.slider",
        ControlKind::Spin => "insert.spinButton",
        ControlKind::CheckBox => "insert.checkBoxControl",
        ControlKind::OptionButton => "insert.optionButton",
        ControlKind::DropDown => "insert.dropDownControl",
        ControlKind::ListBox => "insert.listBox",
        ControlKind::GroupBox => "insert.groupBox",
        ControlKind::Label => "insert.labelControl",
    }
}

/// The letters of a new caption: the ones of the workbook's cells, at 10 points. A file that says them looks the same
/// in every program, and LibreOffice reads only the captions that do.
fn new_letters(wb: &Workbook) -> std::collections::BTreeMap<String, String> {
    let face = wb.styles.get(gridcraft_model::StyleId::DEFAULT).font.name.clone();
    [("color", "#000000".to_string()), ("face", face), ("size", "200".to_string())].into_iter().map(|(key, value)| (key.to_string(), value)).collect()
}

/// The size a new control of `kind` takes, in points.
fn new_size(kind: ControlKind) -> (f32, f32) {
    match kind {
        ControlKind::CheckBox | ControlKind::OptionButton | ControlKind::Label => (96.0, 18.0),
        ControlKind::DropDown => (120.0, 20.0),
        ControlKind::ListBox => (120.0, 80.0),
        ControlKind::GroupBox => (160.0, 100.0),
        _ => (96.0, 28.0),
    }
}

/// Inserts a check box, option button, drop-down, list box, group box or label at the active cell
/// (or `at`), with its caption, source, link and value from `p`. A value is written to the linked
/// cell. → {control: id}
fn insert_choice(s: &mut Session, p: &Json, kind: ControlKind) -> Result<Json> {
    let cmd = insert_name(kind);
    let anchor = new_anchor(s, p, new_size(kind))?;
    let d = s.doc()?;
    let sheet = d.wb.active_sheet();
    crate::cmd::refuse_locked_objects(s, sheet)?;
    let id = d.wb.next_object_id();
    let mut c = FormControl { id, kind, anchor, ..FormControl::default() };
    if kind.has_text() {
        c.text = text_param(cmd, p, "text")?.unwrap_or_else(|| format!("{} {id}", kind.label()));
        c.font = new_letters(&d.wb);
    }
    if let Some(link) = link_param(cmd, &d.wb, sheet, p)? {
        c.link = link;
    }
    c.flat = bool_param(p, "flat").unwrap_or(false);
    if kind.has_source()
        && let Some(src) = source_arg(cmd, &d.wb, sheet, p)?
    {
        c.source = src;
    }
    if kind == ControlKind::DropDown {
        c.lines = lines_arg(cmd, p)?.unwrap_or(DEFAULT_LINES);
    }
    if kind == ControlKind::ListBox {
        c.selection = selection_arg(cmd, p)?.unwrap_or_default();
    }
    let count = item_count(&d.wb, sheet, &c);
    let mut state = None;
    let mut chosen = false;
    let mut position = None;
    match kind {
        ControlKind::CheckBox => state = state_arg(cmd, p)?,
        ControlKind::OptionButton => chosen = option_arg(cmd, p)?,
        ControlKind::DropDown => position = position_arg(cmd, p, count)?,
        ControlKind::ListBox if c.selection == ListSelection::Single => position = position_arg(cmd, p, count)?,
        ControlKind::ListBox => {
            if let Some(sel) = selected_arg(cmd, p, count)? {
                c.selected = sel;
            }
        }
        _ => {}
    }
    if let Some(st) = state {
        c.state = st;
    }
    if let Some(v) = position {
        c.value = v;
    }
    let (link, value, st) = (c.link.clone(), c.value, c.state);
    s.grouped(&format!("Insert {}", kind.label()), |s| {
        edit(s, |cx| {
            cx.sheet_mut(sheet)?.controls.push(c);
            Ok(())
        })?;
        if state.is_some() {
            write_state(s, sheet, link.as_deref(), st)?;
        }
        if chosen {
            choose_option(s, sheet, id)?;
        }
        if position.is_some() {
            write_link(s, sheet, link.as_deref(), value)?;
        }
        Ok(json!({"control": id}))
    })
}

/// Writes a check box's state to its linked cell: TRUE, FALSE or #N/A. Nothing without a link, or
/// when the cell already holds it (the way Format Control's OK sends the value back every time).
fn write_state(s: &mut Session, host: usize, link: Option<&str>, st: CheckState) -> Result<()> {
    let Some(link) = link else { return Ok(()) };
    let Some((si, cell)) = link_target(&s.doc()?.wb, host, link) else { return Ok(()) };
    let (input, want) = match st {
        CheckState::Checked => ("TRUE", Value::Bool(true)),
        CheckState::Unchecked => ("FALSE", Value::Bool(false)),
        CheckState::Mixed => ("#N/A", Value::Error(CellError::NA)),
    };
    let holds = s.doc()?.wb.sheet(si).and_then(|sh| sh.cell(cell)).map(|x| x.value.clone());
    if holds.as_ref() == Some(&want) {
        return Ok(());
    }
    s.execute("cell.set", json!({"sheet": si, "cell": cell.a1(), "input": input}))?;
    Ok(())
}

/// Chooses option button `id` of `sheet`: it is checked, the others of its group are cleared, and
/// the cell the group shares takes its position in the group (creation order, from 1). The shared
/// cell is the group's first link in creation order, the one [`choices::linked_changes`] reads, so
/// a button's own link is never written apart from its group's.
fn choose_option(s: &mut Session, sheet: usize, id: u32) -> Result<()> {
    let (members, pos, link) = {
        let d = s.doc()?;
        let sh = d.wb.sheet(sheet).ok_or(EngineError::NoDocument)?;
        let members = group_of(sh, id);
        if members.is_empty() {
            return Ok(());
        }
        let link_of = |m: u32| sh.controls.iter().find(|c| c.id == m).and_then(|c| c.link.clone());
        let pos = members.iter().position(|&m| m == id).unwrap_or(0);
        let link = members.iter().find_map(|&m| link_of(m));
        (members, pos, link)
    };
    edit(s, |cx| {
        let sh = cx.sheet_mut(sheet)?;
        for c in sh.controls.iter_mut().filter(|c| members.contains(&c.id)) {
            c.state = if c.id == id { CheckState::Checked } else { CheckState::Unchecked };
        }
        Ok(())
    })?;
    write_link(s, sheet, link.as_deref(), pos as u32 + 1)
}

/// Changes control `i` of `sheet` in one edit.
fn set_field(s: &mut Session, sheet: usize, i: usize, f: impl FnOnce(&mut FormControl)) -> Result<()> {
    edit(s, |cx| {
        if let Some(slot) = cx.sheet_mut(sheet)?.controls.get_mut(i) {
            f(slot);
        }
        Ok(())
    })
}

/// The properties control.format takes, of every kind. Each kind takes its own (see [`takes`]).
const FORMAT_PROPERTIES: &[&str] = &["text", "link", "min", "max", "step", "page", "value", "horizontal", "source", "lines", "selection", "selected"];

/// Whether control.format takes property `key` for a control of `kind`. Name, print, locked and
/// flat are every kind's.
fn takes(kind: ControlKind, key: &str) -> bool {
    if matches!(key, "name" | "print" | "locked" | "flat") {
        return true;
    }
    match kind {
        ControlKind::Button | ControlKind::GroupBox | ControlKind::Label => key == "text",
        ControlKind::Slider => matches!(key, "link" | "min" | "max" | "step" | "page" | "value" | "horizontal"),
        ControlKind::Spin => matches!(key, "link" | "min" | "max" | "step" | "value"),
        ControlKind::CheckBox | ControlKind::OptionButton => matches!(key, "text" | "link" | "value"),
        ControlKind::DropDown => matches!(key, "link" | "source" | "lines" | "value"),
        ControlKind::ListBox => matches!(key, "link" | "source" | "selection" | "value" | "selected"),
    }
}

/// Refuses a property of control.format that the control's kind doesn't have.
fn refuse_foreign(cmd: &str, p: &Json, kind: ControlKind) -> Result<()> {
    for key in FORMAT_PROPERTIES {
        if !matches!(p.get(key), None | Some(Json::Null)) && !takes(kind, key) {
            return Err(bad(cmd, format!("`{key}` is not a property of this control ({})", kind.label())));
        }
    }
    Ok(())
}

fn format(s: &mut Session, p: &Json) -> Result<Json> {
    const CMD: &str = "control.format";
    let (sheet, i, mut c) = find(s, CMD, p)?;
    check_unlocked(s, sheet, &c)?;
    refuse_foreign(CMD, p, c.kind)?;
    if let Some(t) = text_param(CMD, p, "text")? {
        c.text = t;
    }
    if let Some(n) = text_param(CMD, p, "name")? {
        c.name = n.trim().to_string();
    }
    for (key, slot) in [("print", &mut c.print), ("locked", &mut c.locked), ("flat", &mut c.flat), ("horizontal", &mut c.horizontal)] {
        if let Some(v) = bool_param(p, key) {
            *slot = v;
        }
    }
    let mut given = None;
    if matches!(c.kind, ControlKind::Slider | ControlKind::Spin) {
        for (key, slot) in [("min", &mut c.min), ("max", &mut c.max), ("step", &mut c.step), ("page", &mut c.page)] {
            if let Some(v) = whole(CMD, p, key)? {
                *slot = v;
            }
        }
        c.check_numbers().map_err(|e| bad(CMD, e))?;
        given = whole(CMD, p, "value")?;
    }
    if let Some(link) = link_param(CMD, &s.doc()?.wb, sheet, p)? {
        c.link = link;
    }
    if c.kind.has_source() {
        if let Some(src) = source_arg(CMD, &s.doc()?.wb, sheet, p)? {
            c.source = src;
        }
        if let Some(n) = lines_arg(CMD, p)? {
            c.lines = n;
        }
    }
    if c.kind == ControlKind::ListBox {
        if let Some(sel) = selection_arg(CMD, p)? {
            c.selection = sel;
        }
        if c.selection == ListSelection::Single {
            c.selected.clear();
        }
    }
    let count = item_count(&s.doc()?.wb, sheet, &c);
    let mut state = None;
    let mut chosen = false;
    let mut position = None;
    match c.kind {
        ControlKind::CheckBox => state = state_arg(CMD, p)?,
        ControlKind::OptionButton => chosen = option_arg(CMD, p)?,
        ControlKind::DropDown => position = position_arg(CMD, p, count)?,
        ControlKind::ListBox if c.selection == ListSelection::Single => position = position_arg(CMD, p, count)?,
        ControlKind::ListBox => {
            if let Some(sel) = selected_arg(CMD, p, count)? {
                c.selected = sel;
            }
        }
        _ => {}
    }
    if let Some(v) = position {
        c.value = v;
    }
    if let Some(st) = state {
        c.state = st;
    }
    if matches!(c.kind, ControlKind::Slider | ControlKind::Spin) {
        c.value = c.snap(given.map_or(c.value as f64, f64::from));
    }
    let numeric = matches!(c.kind, ControlKind::Slider | ControlKind::Spin);
    let write_number = numeric && (given.is_some() || p.get("min").is_some() || p.get("max").is_some() || p.get("step").is_some());
    let (id, value, link) = (c.id, c.value, c.link.clone());
    s.grouped("Format Control", |s| {
        edit(s, |cx| {
            if let Some(slot) = cx.sheet_mut(sheet)?.controls.get_mut(i) {
                *slot = c;
            }
            Ok(())
        })?;
        if chosen {
            choose_option(s, sheet, id)?;
        }
        if write_number || position.is_some() {
            write_link(s, sheet, link.as_deref(), value)?;
        }
        if let Some(st) = state {
            write_state(s, sheet, link.as_deref(), st)?;
        }
        Ok(())
    })?;
    // The reply is the control as committed: a new link to a cell holding another value has
    // moved the control there.
    let (_, _, c) = find(s, CMD, p)?;
    Ok(control_json(&s.doc()?.wb, sheet, &c))
}

/// Commands a button never runs, beyond the macro policy's lists: a button has no way to show
/// what its command would open, so a web page is refused when the action is assigned or comes in
/// from a file. A command that turns out to open a page or a dialog when it runs is refused
/// then, by [`press`].
const BUTTON_DENIED: &[(&str, &str)] = &[("link.open", "buttons don't open web pages")];

/// The macro policy for a button's command, with the button's own refusals first.
fn button_policy(id: &str, params: &Json, trust: crate::Trust) -> Policy {
    match BUTTON_DENIED.iter().find(|(d, _)| *d == id) {
        Some((_, why)) => Policy::Deny((*why).into()),
        None => macro_policy(id, params, trust),
    }
}

/// Drops the UI requests a button's command queued from `queued` on, keeping messages for the
/// person, and says why the press is refused when one would open a dialog or a web page, which
/// buttons don't do (`name` is the button's). A cell edit the command asked for is dropped too.
pub(crate) fn take_requests(s: &mut Session, queued: usize, name: &str) -> Option<String> {
    use crate::UiRequest;
    let mut blocked = None;
    let asked: Vec<UiRequest> = s.ui_requests.drain(queued.min(s.ui_requests.len())..).collect();
    for q in asked {
        match q {
            UiRequest::Dialog(d, _) => blocked = Some(format!("'{name}' would open the {d} dialog; give its command the parameters it needs.")),
            UiRequest::OpenUrl(_) => blocked = Some(format!("'{name}' would open a web page, which buttons don't do.")),
            UiRequest::EditCell(_) | UiRequest::InsertName(_) => {}
            m @ UiRequest::Message(_) => s.ui_requests.push(m),
        }
    }
    blocked
}

/// The stored name of the workbook's macro `name` when it exists and declares no inputs: a fixed
/// input range would make every press fail (`macro.run` refuses inputs it doesn't take), so such
/// an assignment is refused when it is made and dropped to the selection when a file brings one
/// in. A macro the workbook doesn't have (yet) is not checked: the assignment is kept as given.
fn takes_no_inputs(wb: &Workbook, name: &str) -> Option<String> {
    crate::macros::find(wb, name).and_then(|i| wb.macros.get(i)).filter(|m| m.inputs.is_empty()).map(|m| m.name.clone())
}

/// A button action from `macro` (with `input` and `output`) or `command` (with `params`).
fn action_param(s: &Session, cmd: &str, p: &Json) -> Result<Option<ControlAction>> {
    if let Some(name) = str_param(p, "macro").map(str::trim).filter(|n| !n.is_empty()) {
        if name.chars().count() > MAX_MACRO_NAME {
            return Err(bad(cmd, "`macro` is not a macro name"));
        }
        let input = match str_param(p, "input").map(str::trim) {
            None | Some("") => MacroInput::Selection,
            Some(t) if t.eq_ignore_ascii_case("selection") => MacroInput::Selection,
            Some(t) => {
                let (_, body) = split_sheet(t);
                if gridcraft_core::RangeRef::parse(body).is_none() {
                    return Err(bad(cmd, format!("`input` must be \"selection\" or a range such as B2:D9, not `{t}`")));
                }
                if let Some(stored) = takes_no_inputs(&s.doc()?.wb, name) {
                    return Err(bad(cmd, format!("macro '{stored}' takes no inputs, so `input` must be \"selection\"")));
                }
                MacroInput::Fixed(t.to_string())
            }
        };
        let output = str_param(p, "output").map(str::trim).filter(|o| !o.is_empty()).map(str::to_string);
        if let Some(o) = &output
            && gridcraft_core::RangeRef::parse(split_sheet(o).1).is_none()
        {
            return Err(bad(cmd, format!("`output` must be a cell such as F2, not `{o}`")));
        }
        return Ok(Some(ControlAction::Macro { name: name.to_string(), input, output }));
    }
    if let Some(id) = str_param(p, "command").map(str::trim).filter(|n| !n.is_empty()) {
        if find_command(id).is_none() {
            return Err(bad(cmd, format!("there is no command `{id}`")));
        }
        let params = p.get("params").cloned().unwrap_or_else(|| json!({}));
        if !params.is_object() {
            return Err(bad(cmd, "`params` must be an object"));
        }
        let trust = s.doc()?.trust;
        if let Policy::Deny(why) = button_policy(id, &params, trust) {
            return Err(EngineError::Other(format!("A button can't run {id}: {why}.")));
        }
        return Ok(Some(ControlAction::Command { id: id.to_string(), params }));
    }
    Ok(None)
}
fn assign(s: &mut Session, p: &Json) -> Result<Json> {
    const CMD: &str = "control.assign";
    let (sheet, i, mut c) = find(s, CMD, p)?;
    check_unlocked(s, sheet, &c)?;
    if matches!(c.kind, ControlKind::GroupBox | ControlKind::Label) {
        return Err(bad(CMD, format!("a {} does nothing, so it can't run an action", c.kind.label().to_lowercase())));
    }
    let action = action_param(s, CMD, p)?;
    if action.is_none() && bool_param(p, "clear") != Some(true) {
        return Err(bad(CMD, "pass `macro` or `command` (or `clear: true` to remove the action)"));
    }
    c.action = action;
    let out = control_json(&s.doc()?.wb, sheet, &c);
    edit(s, |cx| {
        if let Some(slot) = cx.sheet_mut(sheet)?.controls.get_mut(i) {
            *slot = c;
        }
        Ok(out)
    })
}

/// Sets a control's value (or, for a list with several choices, its selection) and writes it to the
/// linked cell. An option button is chosen (true): its group is cleared and its group's cell takes
/// its position. Its action runs after the value changed, inside the same group, so a refused
/// action (an approval the person has not given) rolls the change back too. A macro the workbook
/// does not have is no reason to: those of Excel are kept in a file and not run, and the answer
/// names it (`missingMacro`).
fn set_value(s: &mut Session, p: &Json) -> Result<Json> {
    const CMD: &str = "control.setValue";
    // A locked control is not refused here: its linked cell is, when the sheet is protected, as
    // it always was (the write goes through cell.set).
    let (sheet, i, c) = find(s, CMD, p)?;
    let count = item_count(&s.doc()?.wb, sheet, &c);
    let mut next = c.clone();
    let mut write_number = false;
    let mut write_cell_state = false;
    let mut choose = false;
    match c.kind {
        ControlKind::Button => return Err(bad(CMD, "a button has no value; use control.press")),
        ControlKind::GroupBox | ControlKind::Label => return Err(bad(CMD, format!("a {} has no value", c.kind.label().to_lowercase()))),
        ControlKind::Slider | ControlKind::Spin => {
            next.value = c.snap(number_arg(CMD, p)?);
            write_number = true;
        }
        ControlKind::CheckBox => {
            next.state = state_arg(CMD, p)?.ok_or_else(|| bad(CMD, "`value` must be true, false or \"mixed\""))?;
            write_cell_state = true;
        }
        ControlKind::OptionButton => {
            if !option_arg(CMD, p)? {
                return Err(bad(CMD, "`value` must be true: an option button is chosen, and the other buttons of its group clear"));
            }
            next.state = CheckState::Checked;
            choose = true;
        }
        ControlKind::DropDown => {
            next.value =
                position_arg(CMD, p, count)?.ok_or_else(|| bad(CMD, "`value` must be a position: 0 for none, or one up to the source's count"))?;
            write_number = true;
        }
        ControlKind::ListBox if c.selection == ListSelection::Single => {
            next.value =
                position_arg(CMD, p, count)?.ok_or_else(|| bad(CMD, "`value` must be a position: 0 for none, or one up to the source's count"))?;
            write_number = true;
        }
        ControlKind::ListBox => {
            next.selected = selected_arg(CMD, p, count)?.ok_or_else(|| bad(CMD, "`selected` must be a list of positions"))?;
        }
    }
    let changed = next.value != c.value || next.state != c.state || next.selected != c.selected;
    let mut reply = match c.kind {
        ControlKind::CheckBox => json!({"value": state_json(next.state)}),
        ControlKind::OptionButton => json!({"value": true}),
        ControlKind::ListBox if c.selection != ListSelection::Single => json!({"selected": next.selected}),
        _ => json!({"value": next.value}),
    };
    let (id, link, value, state) = (c.id, c.link.clone(), next.value, next.state);
    s.grouped(&format!("Change {}", c.kind.label()), |s| {
        if changed {
            set_field(s, sheet, i, |slot| *slot = next.clone())?;
        }
        if write_number {
            write_link(s, sheet, link.as_deref(), value)?;
        }
        if write_cell_state {
            write_state(s, sheet, link.as_deref(), state)?;
        }
        if choose && changed {
            choose_option(s, sheet, id)?;
        }
        if changed {
            match missing_macro(&s.doc()?.wb, &next) {
                Some(name) => reply["missingMacro"] = json!(name),
                None => {
                    run_action(s, &next, p)?;
                }
            }
        }
        Ok(reply)
    })
}

/// The macro a control runs, where the workbook has none of that name.
fn missing_macro<'a>(wb: &Workbook, c: &'a FormControl) -> Option<&'a str> {
    match &c.action {
        Some(ControlAction::Macro { name, .. }) if crate::macros::find(wb, name).is_none() => Some(name),
        _ => None,
    }
}

/// What a control does when a button is pressed or a control's value changes: its action, through
/// the macro policy with the document's trust (a macro from a file someone else made asks first, a
/// command is checked against [`BUTTON_DENIED`]). `p` carries `approve`, `onConflict`, `overwrite`
/// and `timeLimit` for a macro, from the person who pressed or changed the control; a macro step
/// that changes it gives none (see below). A control without an action does nothing.
fn run_action(s: &mut Session, c: &FormControl, p: &Json) -> Result<Json> {
    // A control a macro step changes runs its action for that macro, which asks like any other
    // macro from a file: the `approve`, `onConflict`, `overwrite` and `timeLimit` of the step's
    // parameters are the macro's to give, not the person's, so they don't count here.
    let no_approval = json!({});
    let p = if s.macro_nest > 0 { &no_approval } else { p };
    let name = c.display_name();
    match c.action.clone() {
        None => Ok(Json::Null),
        Some(ControlAction::Macro { name: mac, input, output }) => {
            let mut params = json!({"name": mac});
            if let MacroInput::Fixed(r) = input {
                params["inputs"] = json!(r);
            }
            if let Some(o) = output {
                params["output"] = json!(o);
            }
            for key in ["approve", "onConflict", "overwrite", "timeLimit"] {
                if let Some(v) = p.get(key) {
                    params[key] = v.clone();
                }
            }
            // The macro runner gates every step with the document's trust.
            crate::macros::run::run(s, &mac, &params)
        }
        Some(ControlAction::Command { id, params }) => {
            let d = s.doc()?;
            let (doc, trust) = (d.uid, d.trust);
            let policy = button_policy(&id, &params, trust);
            let file_command = matches!(policy, Policy::NeedsPermission(_));
            let why = match policy {
                Policy::Allow => None,
                Policy::Ask(why) | Policy::NeedsPermission(why) => Some(why),
                Policy::Deny(why) => return Err(EngineError::Other(format!("'{name}' can't run {id}: {why}."))),
            };
            if let Some(why) = why {
                let key = (doc, approval_key(&id, &params));
                if !s.macro_approvals.contains(&key) {
                    if bool_param(p, "approve") != Some(true) {
                        return Err(EngineError::Approve(format!("Run {id} from '{name}'? It {why}{}.", path_note(&params))));
                    }
                    s.macro_approvals.insert(key);
                }
            }
            // As a macro step: only an approved file command reaches the file system, so a
            // command that reads or writes a file under another parameter name can't.
            let _sandbox = (!file_command).then(crate::io::ScriptSandbox::enter);
            s.grouped(&name, |s| {
                let queued = s.ui_requests.len();
                // A command that changes another control runs the action of that one: as a macro step it is
                // nested, so its parameters (which a file wrote) approve nothing and the chain has an end.
                let r = crate::macros::run::nested(s, &id, |s| s.execute(&id, params.clone()));
                // As a macro step: a command that would open a dialog or a web page is refused
                // and its group rolled back; messages for the person stay queued.
                let blocked = take_requests(s, queued, &name);
                let r = r?;
                match blocked {
                    Some(why) => Err(EngineError::Other(why)),
                    None => Ok(r),
                }
            })
        }
    }
}

fn press(s: &mut Session, p: &Json) -> Result<Json> {
    const CMD: &str = "control.press";
    let (_, _, c) = find(s, CMD, p)?;
    if c.kind != ControlKind::Button {
        return Err(bad(CMD, "only buttons can be pressed; use control.setValue for a control with a value"));
    }
    if c.action.is_none() {
        return Err(EngineError::Other(format!("'{}' has no action. Right-click it and choose Assign Action.", c.display_name())));
    }
    run_action(s, &c, p)
}

/// The file a button's command names in its `path`, as ` (path)` for its approval question, so
/// the person sees what it reads or writes before saying yes. Empty without a `path`; a long one
/// is shortened in the middle.
fn path_note(params: &Json) -> String {
    let text = match params.get("path") {
        None | Some(Json::Null) => return String::new(),
        Some(Json::String(t)) => t.clone(),
        Some(other) => other.to_string(),
    };
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let n = text.chars().count();
    let shown = if n > 200 {
        let head: String = text.chars().take(100).collect();
        let tail: String = text.chars().skip(n - 99).collect();
        format!("{head}…{tail}")
    } else {
        text
    };
    format!(" ({shown})")
}

/// The approval key of a button's command: its id and parameters, with a prefix that keeps it
/// apart from a macro's fingerprint (canonical JSON, which starts with `{`).
fn approval_key(id: &str, params: &Json) -> String {
    format!("control-command\u{0}{id}\u{0}{params}")
}

// ---------------------------------------------------------------- xlsx

/// The hidden-data key of the button actions xlsx has no place for.
pub(crate) const ACTIONS_KEY: &str = "control_actions";

/// A button's action that xlsx carries itself: a macro on the selection (`macro="[0]!Name"`).
fn plain(a: &ControlAction) -> bool {
    matches!(a, ControlAction::Macro { input: MacroInput::Selection, output: None, .. })
}

/// A copy of `wb` for xlsx with the button actions xlsx can't express (commands, fixed inputs,
/// output cells) in a hidden name, keyed by sheet name and the control's place on the sheet, with
/// the button's name and anchor cell to check it is still the same button when the file comes
/// back. `None` when there is nothing to store.
pub(crate) fn with_action_names(wb: &Workbook) -> Result<Option<Workbook>> {
    let mut items = Vec::new();
    for sh in &wb.sheets {
        for (i, c) in sh.controls.iter().enumerate() {
            if let Some(a) = c.action.as_ref().filter(|a| !plain(a)) {
                items.push(json!({"sheet": sh.name, "index": i, "name": c.display_name(), "at": c.anchor.cell.a1(), "action": a}));
            }
        }
    }
    let stale = stash::get(wb, ACTIONS_KEY).is_some();
    if items.is_empty() && !stale {
        return Ok(None);
    }
    let mut out = wb.clone();
    stash::remove(&mut out, ACTIONS_KEY);
    if !items.is_empty() {
        stash::set_json(&mut out, ACTIONS_KEY, &Json::Array(items))?;
    }
    Ok(Some(out))
}

/// After a file is opened: gives buttons back the actions kept in the hidden name, and removes
/// it. Entries that don't parse, or don't match a button, are dropped: an entry must carry the
/// button's name and anchor cell, the button at the stored place must have that name and anchor
/// cell (another application may have added, removed or reordered controls), and it must not
/// have been given another macro since (a stored macro action comes back only on a button that
/// still runs that macro, a stored command only on one the file gives no macro). A stored fixed
/// input for a macro that takes no inputs becomes the selection (see [`takes_no_inputs`]).
pub(crate) fn load_action_names(wb: &mut Workbook) {
    let Some(items) = stash::get_json(wb, ACTIONS_KEY) else { return };
    stash::remove(wb, ACTIONS_KEY);
    for item in items.as_array().into_iter().flatten().take(100_000) {
        let (Some(sheet), Some(index)) = (item.get("sheet").and_then(Json::as_str), item.get("index").and_then(Json::as_u64)) else { continue };
        let Ok(action) = serde_json::from_value::<ControlAction>(item.get("action").cloned().unwrap_or(Json::Null)) else { continue };
        let valid = match &action {
            ControlAction::Macro { name, .. } => !name.trim().is_empty() && name.chars().count() <= MAX_MACRO_NAME,
            ControlAction::Command { id, params } => !id.is_empty() && id.len() <= 200 && params.is_object(),
        };
        let Some(si) = wb.sheet_index(sheet) else { continue };
        let Ok(index) = usize::try_from(index) else { continue };
        let text = |k: &str| item.get(k).and_then(Json::as_str);
        let same = |c: &FormControl| {
            c.kind == ControlKind::Button
                && text("name").is_some_and(|n| n == c.display_name())
                && text("at").is_some_and(|a| a == c.anchor.cell.a1())
                && match (&c.action, &action) {
                    (None, ControlAction::Command { .. }) => true,
                    (Some(ControlAction::Macro { name: now, .. }), ControlAction::Macro { name: kept, .. }) => now.eq_ignore_ascii_case(kept),
                    _ => false,
                }
        };
        if !valid || !wb.sheet(si).is_some_and(|sh| sh.controls.get(index).is_some_and(same)) {
            continue;
        }
        let action = match action {
            // The macro takes no inputs now: the stored range would fail every press, so the
            // button runs the macro on the selection, as the file itself assigns it.
            ControlAction::Macro { name, input: MacroInput::Fixed(_), output } if takes_no_inputs(wb, &name).is_some() => {
                ControlAction::Macro { name, input: MacroInput::Selection, output }
            }
            other => other,
        };
        if let Some(c) = wb.sheet_mut(si).and_then(|sh| sh.controls.get_mut(index)) {
            c.action = Some(action);
        }
    }
}
