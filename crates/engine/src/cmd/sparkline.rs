//! Sparklines: made beside their data, changed together with the others of their group, and taken
//! along when their cells are copied or moved.

use std::collections::{HashMap, HashSet};

use gridcraft_core::{CellRef, RangeRef};
use gridcraft_formula::{Expr, SheetSel, adjust};
use gridcraft_model::{
    Color, Sheet, Sparkline, SparklineAxis, SparklineColors, SparklineEmpty, SparklineGroup, SparklineKind, SparklineLook, Workbook,
};
use serde_json::{Value as Json, json};

use super::edit::paste_special::{CondCopy, tile_count, tile_size};
use super::format::color_param;
use super::{
    CommandSpec, Ctx, EngineError, PROTECTED, Result, Session, bad, bool_param, cmd, edit, has_doc, split_sheet, str_param, target_ranges,
    target_sheet,
};

#[cfg(test)]
mod tests;

/// Most sparklines one call makes or copies.
const MOST: u64 = 100_000;
const TOO_MANY: &str = "Too many sparklines at once.";
const NONE_THERE: &str = "There are no sparklines in these cells.";
const INSERT: &str = "insert.sparkline";
const SET: &str = "sparkline.set";

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            "insert.sparkline",
            "Sparklines",
            ["Insert", "Sparklines"],
            None,
            "{range: \"B2:M2\", location: \"N2\" (or a row or column of cells, \"N2:N9\": one sparkline for each row or column of the data), type?: line|column|winLoss, markers?, … (the look, as in sparkline.set)}",
            has_doc,
            insert
        ),
        cmd!(
            "sparkline.set",
            "Sparkline Properties",
            ["Sparkline", "Style"],
            None,
            "{range? (the groups of its sparklines change as a whole), source?: \"B2:M2\" (the data of the only sparkline in the range), type?: line|column|winLoss, color?, weight?: points, markers?, high?, low?, first?, last?, negative?, axis?: bool, colors?: {markers|high|low|first|last|negative|axis: \"#D00000\"|null}, rightToLeft?, dates?: \"B1:M1\"|null, emptyCells?: gap|zero|span, hiddenCells?: bool, minimum?: auto|group|number, maximum?: auto|group|number}",
            has_doc,
            set
        ),
        cmd!(
            "sparkline.clear",
            "Clear Sparklines",
            ["Sparkline", "Group"],
            None,
            "{range?, groups?: bool (the others of their groups too)}",
            has_doc,
            clear
        ),
        cmd!("sparkline.group", "Group Sparklines", ["Sparkline", "Group"], None, "{range?} (all as the one of the active cell)", has_doc, group),
        cmd!("sparkline.ungroup", "Ungroup Sparklines", ["Sparkline", "Group"], None, "{range?}", has_doc, ungroup),
    ]
}

/// What a sparkline can show besides its values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Markers,
    High,
    Low,
    First,
    Last,
    Negative,
    Axis,
}

impl Part {
    const ALL: [(&'static str, Part); 7] = [
        ("markers", Part::Markers),
        ("high", Part::High),
        ("low", Part::Low),
        ("first", Part::First),
        ("last", Part::Last),
        ("negative", Part::Negative),
        ("axis", Part::Axis),
    ];

    fn shown<'a>(self, look: &'a mut SparklineLook, markers: &'a mut bool) -> &'a mut bool {
        match self {
            Part::Markers => markers,
            Part::High => &mut look.high,
            Part::Low => &mut look.low,
            Part::First => &mut look.first,
            Part::Last => &mut look.last,
            Part::Negative => &mut look.negative,
            Part::Axis => &mut look.axis,
        }
    }

    fn color(self, colors: &mut SparklineColors) -> &mut Option<Color> {
        match self {
            Part::Markers => &mut colors.markers,
            Part::High => &mut colors.high,
            Part::Low => &mut colors.low,
            Part::First => &mut colors.first,
            Part::Last => &mut colors.last,
            Part::Negative => &mut colors.negative,
            Part::Axis => &mut colors.axis,
        }
    }
}

/// What a call says of how sparklines are plotted and drawn. The rest stays as it is.
#[derive(Default)]
struct Change {
    kind: Option<SparklineKind>,
    color: Option<Color>,
    weight: Option<f64>,
    shown: Vec<(Part, bool)>,
    colors: Vec<(Part, Option<Color>)>,
    right_to_left: Option<bool>,
    dates: Option<Option<String>>,
    empty: Option<SparklineEmpty>,
    hidden: Option<bool>,
    minimum: Option<Option<SparklineAxis>>,
    maximum: Option<Option<SparklineAxis>>,
}

impl Change {
    fn read(id: &str, p: &Json) -> Result<Change> {
        let kinds = [("line", SparklineKind::Line), ("column", SparklineKind::Column), ("winLoss", SparklineKind::WinLoss)];
        let color = |value: &Json| color_param(Some(value)).ok_or_else(|| bad(id, format!("not a color: `{value}`")));
        let mut change = Change {
            kind: one_of(id, p, "type", &kinds)?,
            color: p.get("color").map(color).transpose()?,
            right_to_left: flag(id, p, "rightToLeft")?,
            empty: empty_cells(id, p)?,
            hidden: flag(id, p, "hiddenCells")?,
            minimum: axis(id, p, "minimum")?,
            maximum: axis(id, p, "maximum")?,
            ..Change::default()
        };
        if let Some(weight) = p.get("weight") {
            let points = weight.as_f64().filter(|points| (0.0..=SparklineLook::MAX_WEIGHT).contains(points));
            change.weight = Some(points.ok_or_else(|| bad(id, format!("`weight` must be 0 to {} points", SparklineLook::MAX_WEIGHT)))?);
        }
        for (name, part) in Part::ALL {
            change.shown.extend(flag(id, p, name)?.map(|on| (part, on)));
        }
        if let Some(colors) = p.get("colors") {
            for (name, value) in colors.as_object().ok_or_else(|| bad(id, "`colors` must be an object"))? {
                let part = Part::ALL.iter().find(|(known, _)| known == name);
                let (_, part) = part.ok_or_else(|| bad(id, format!("a sparkline has no color for `{name}`")))?;
                change.colors.push((*part, if value.is_null() { None } else { Some(color(value)?) }));
            }
        }
        if let Some(dates) = p.get("dates") {
            change.dates = Some(match dates {
                Json::Null => None,
                Json::String(cells) if reference(cells).is_some() => Some(cells.trim().trim_start_matches('=').to_string()),
                other => return Err(bad(id, format!("`dates` are not cells: `{other}`"))),
            });
        }
        Ok(change)
    }

    /// Changes a sparkline, which joins the group `id` when it has none and gets something only a group has.
    fn apply(&self, sp: &mut Sparkline, id: usize) {
        // first, because a look that is not told is the one of the kind
        sp.kind = self.kind.unwrap_or(sp.kind);
        sp.color = self.color.unwrap_or(sp.color);
        let mut look = sp.looks();
        look.weight = self.weight.unwrap_or(look.weight);
        look.right_to_left = self.right_to_left.unwrap_or(look.right_to_left);
        if let Some(dates) = &self.dates {
            look.dates.clone_from(dates);
        }
        for (part, color) in &self.colors {
            *part.color(&mut look.colors) = *color;
        }
        for (part, on) in &self.shown {
            *part.shown(&mut look, &mut sp.markers) = *on;
            // what is shown says its colour, and is then the same in every program
            let own = match part {
                Part::Markers => None,
                Part::Axis => Some(SparklineColors::AXIS),
                _ => Some(SparklineColors::SET_OFF),
            };
            if *on {
                let color = part.color(&mut look.colors);
                *color = color.or(own);
            }
        }
        sp.set_look(look);
        if self.empty.is_none() && self.hidden.is_none() && self.minimum.is_none() && self.maximum.is_none() {
            return;
        }
        let group = sp.group.get_or_insert(SparklineGroup::alone(id));
        group.empty = self.empty.or(group.empty);
        group.display_hidden = self.hidden.map_or(group.display_hidden, |on| on.then_some(true));
        group.minimum = self.minimum.unwrap_or(group.minimum);
        group.maximum = self.maximum.unwrap_or(group.maximum);
    }
}

/// One of the values a parameter knows, by its name.
fn one_of<T: Copy>(id: &str, p: &Json, key: &str, known: &[(&str, T)]) -> Result<Option<T>> {
    let Some(value) = p.get(key) else { return Ok(None) };
    let found = value.as_str().and_then(|name| known.iter().find(|(known, _)| *known == name));
    let names = || known.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", ");
    found.map(|(_, value)| Some(*value)).ok_or_else(|| bad(id, format!("`{key}` must be one of {}, not {value}", names())))
}

fn flag(id: &str, p: &Json, key: &str) -> Result<Option<bool>> {
    p.get(key).map(|value| value.as_bool().ok_or_else(|| bad(id, format!("`{key}` must be true or false")))).transpose()
}

/// How empty cells are plotted, as charts and sparklines are told it.
pub(crate) fn empty_cells(id: &str, p: &Json) -> Result<Option<SparklineEmpty>> {
    one_of(id, p, "emptyCells", &[("gap", SparklineEmpty::Gap), ("zero", SparklineEmpty::Zero), ("span", SparklineEmpty::Span)])
}

/// An end of the scale: a number, the one of the values, or one for the whole group.
fn axis(id: &str, p: &Json, key: &str) -> Result<Option<Option<SparklineAxis>>> {
    if let Some(end) = p.get(key).and_then(Json::as_f64) {
        return Ok(Some(Some(SparklineAxis::Custom(Some(end)))));
    }
    one_of(id, p, key, &[("auto", None), ("group", Some(SparklineAxis::Group))])
}

/// What a sparkline is told to plot, when it can be read as a formula.
fn reference(text: &str) -> Option<Expr> {
    gridcraft_formula::parse(text.trim().trim_start_matches('=')).ok()
}

/// Refuses to change the sparklines of a protected sheet: they are no contents of its cells, so the check
/// of an edit does not see them.
fn unprotected(s: &Session, sheet: usize) -> Result<()> {
    match s.doc()?.wb.sheet(sheet) {
        Some(sh) if sh.is_protected() => Err(EngineError::Other(PROTECTED.into())),
        Some(_) => Ok(()),
        None => Err(EngineError::NoDocument),
    }
}

/// A group number that no sparkline of the sheet has.
pub(super) fn free_group(sh: &Sheet) -> usize {
    sh.sparklines.iter().filter_map(|sp| sp.group).map(|group| group.id.saturating_add(1)).max().unwrap_or(0)
}

/// The settings of a group that has only one sparkline are not told where they are the ones it has without.
fn settle(sh: &mut Sheet) {
    let mut members: HashMap<usize, usize> = HashMap::new();
    for group in sh.sparklines.iter().filter_map(|sp| sp.group) {
        *members.entry(group.id).or_default() += 1;
    }
    for sp in &mut sh.sparklines {
        sp.group = sp.group.filter(|group| members.get(&group.id) != Some(&1) || *group != SparklineGroup::alone(group.id));
    }
}

// ---------------------------------------------------------------- the functions

fn insert(s: &mut Session, p: &Json) -> Result<Json> {
    let source = str_param(p, "range").ok_or_else(|| bad(INSERT, "missing `range`"))?;
    let told = str_param(p, "location").ok_or_else(|| bad(INSERT, "missing `location`"))?;
    let sheet = s.doc()?.wb.active_sheet();
    let (named, body) = split_sheet(told);
    if named.is_some_and(|name| s.doc().is_ok_and(|d| d.wb.sheet_index(&name) != Some(sheet))) {
        return Err(bad(INSERT, format!("`{told}` is not on the sheet in front")));
    }
    let at = RangeRef::parse(body).ok_or_else(|| bad(INSERT, format!("`location` is not a cell or a row or column of them: `{told}`")))?;
    if at.width() > 1 && at.height() > 1 {
        return Err(EngineError::Other("Sparklines go in one row or one column of cells.".into()));
    }
    let sources = parts(source, at)?;
    let change = Change::read(INSERT, p)?;
    unprotected(s, sheet)?;
    let count = sources.len();
    edit(s, |cx| {
        let sh = cx.sheet_mut(sheet)?;
        sh.sparklines.retain(|sp| !at.contains(sp.cell));
        let id = free_group(sh);
        let group = (count > 1).then(|| SparklineGroup::alone(id));
        for (cell, source) in at.iter().zip(sources) {
            let mut sp = Sparkline { group, ..Sparkline::new(cell, source, SparklineKind::Line, Color::Theme(4, 0)) };
            change.apply(&mut sp, id);
            sh.sparklines.push(sp);
        }
        settle(sh);
        Ok(json!({"sparklines": count, "location": at.a1()}))
    })
}

/// What each sparkline at `at` plots: all of the data for a single one, else one row or column of it.
fn parts(source: &str, at: RangeRef) -> Result<Vec<String>> {
    let count = at.width().max(at.height());
    if count == 1 {
        return Ok(vec![source.to_string()]);
    }
    if u64::from(count) > MOST {
        return Err(EngineError::Other(TOO_MANY.into()));
    }
    let (sheet, body) = split_sheet(source.trim().trim_start_matches('='));
    let data = RangeRef::parse(body).ok_or_else(|| bad(INSERT, format!("`range` is not a range of cells: `{source}`")))?;
    let (rows, cols) = (data.height() == count, data.width() == count);
    if !rows && !cols {
        return Err(EngineError::Other("The sparklines need as many cells as their data has rows or columns.".into()));
    }
    // of a square the ones in a column plot the rows beside them, and the ones in a row the columns above
    let by_rows = rows && (at.height() > 1 || !cols);
    let sheet = sheet.map(|name| format!("{}!", gridcraft_formula::quote_sheet(&name))).unwrap_or_default();
    let part = |index: u32| {
        let (row, col) = (data.start.row + index, data.start.col + index);
        let line = if by_rows {
            RangeRef::new(CellRef::new(row, data.start.col), CellRef::new(row, data.end.col))
        } else {
            RangeRef::new(CellRef::new(data.start.row, col), CellRef::new(data.end.row, col))
        };
        format!("{sheet}{}", line.a1())
    };
    Ok((0..count).map(part).collect())
}

/// Changes the sparklines of the cells, and with `whole` the others of their groups, or says that there
/// are none. `change` gets them with a group number that is free.
fn change_chosen<T>(
    s: &mut Session,
    p: &Json,
    whole: bool,
    change: impl FnOnce(&mut Vec<Sparkline>, &HashSet<CellRef>, usize) -> Result<T>,
) -> Result<T> {
    let sheet = target_sheet(s, p)?;
    let ranges = target_ranges(s, p)?;
    unprotected(s, sheet)?;
    let sh = s.doc()?.wb.sheet(sheet).ok_or(EngineError::NoDocument)?;
    let inside = |sp: &&Sparkline| ranges.iter().any(|range| range.contains(sp.cell));
    let groups: HashSet<usize> = sh.sparklines.iter().filter(inside).filter_map(|sp| sp.group.filter(|_| whole)).map(|group| group.id).collect();
    let of_them = |sp: &&Sparkline| inside(sp) || sp.group.is_some_and(|group| groups.contains(&group.id));
    let cells: HashSet<CellRef> = sh.sparklines.iter().filter(of_them).map(|sp| sp.cell).collect();
    if cells.is_empty() {
        return Err(EngineError::Other(NONE_THERE.into()));
    }
    edit(s, |cx| {
        let sh = cx.sheet_mut(sheet)?;
        let id = free_group(sh);
        let out = change(&mut sh.sparklines, &cells, id)?;
        settle(sh);
        Ok(out)
    })
}

fn set(s: &mut Session, p: &Json) -> Result<Json> {
    let change = Change::read(SET, p)?;
    let ranges = target_ranges(s, p)?;
    let source = match str_param(p, "source") {
        Some(text) if reference(text).is_none() => return Err(bad(SET, format!("`source` is not a range of cells: `{text}`"))),
        other => other,
    };
    change_chosen(s, p, true, |sparklines, cells, id| {
        if let Some(source) = source {
            let mut inside = sparklines.iter_mut().filter(|sp| ranges.iter().any(|range| range.contains(sp.cell)));
            match (inside.next(), inside.next()) {
                (Some(only), None) => only.source = source.to_string(),
                _ => return Err(bad(SET, "`source` is the data of one sparkline: choose its cell")),
            }
        }
        // The ones without a group that get a scale for all of them are a group from now on: one for each look, which a
        // group has only one of.
        let shared = [change.minimum, change.maximum].contains(&Some(Some(SparklineAxis::Group)));
        let mut made: Vec<Sparkline> = Vec::new();
        for (index, sp) in sparklines.iter_mut().filter(|sp| cells.contains(&sp.cell)).enumerate() {
            let alone = sp.group.is_none();
            change.apply(sp, id.saturating_add(index));
            if alone && shared {
                match made.iter().find(|first| first.looks_like(sp)) {
                    Some(first) => sp.group = first.group,
                    None => made.push(sp.clone()),
                }
            }
        }
        Ok(json!({"sparklines": cells.len()}))
    })
}

fn clear(s: &mut Session, p: &Json) -> Result<Json> {
    change_chosen(s, p, bool_param(p, "groups").unwrap_or(false), |sparklines, cells, _| {
        sparklines.retain(|sp| !cells.contains(&sp.cell));
        Ok(json!({"cleared": cells.len()}))
    })
}

fn group(s: &mut Session, p: &Json) -> Result<Json> {
    let active = s.doc()?.selection.active;
    change_chosen(s, p, false, |sparklines, cells, id| {
        let chosen = || sparklines.iter().filter(|sp| cells.contains(&sp.cell));
        let Some(first) = chosen().find(|sp| sp.cell == active).or_else(|| chosen().next()).cloned() else { return Ok(Json::Null) };
        let group = SparklineGroup { id, ..first.group.unwrap_or(SparklineGroup::alone(id)) };
        for sp in sparklines.iter_mut().filter(|sp| cells.contains(&sp.cell)) {
            *sp = Sparkline { cell: sp.cell, source: std::mem::take(&mut sp.source), group: Some(group), ..first.clone() };
        }
        Ok(json!({"sparklines": cells.len()}))
    })
}

fn ungroup(s: &mut Session, p: &Json) -> Result<Json> {
    change_chosen(s, p, false, |sparklines, cells, id| {
        for (index, sp) in sparklines.iter_mut().filter(|sp| cells.contains(&sp.cell)).enumerate() {
            sp.group = sp.group.map(|group| SparklineGroup { id: id.saturating_add(index), ..group });
        }
        Ok(json!({"sparklines": cells.len()}))
    })
}

// ---------------------------------------------------------------- with their cells

/// The new groups of sparklines that are copied: one for each group they come from, and one for the
/// copies of each sparkline that has none.
struct Groups {
    next: usize,
    from: HashMap<(Option<usize>, CellRef), usize>,
}

impl Groups {
    fn of(&mut self, sp: &Sparkline) -> SparklineGroup {
        let key = match sp.group {
            Some(group) => (Some(group.id), CellRef::default()),
            None => (None, sp.cell),
        };
        let id = *self.from.entry(key).or_insert_with(|| {
            self.next = self.next.saturating_add(1);
            self.next - 1
        });
        SparklineGroup { id, ..sp.group.unwrap_or(SparklineGroup::alone(id)) }
    }
}

/// Changes each reference to the sheet `from` into one to the sheet `to`.
fn on_sheet(e: Expr, from: &SheetSel, to: &SheetSel) -> Expr {
    let same = |sheet: &SheetSel| match (sheet, from) {
        (SheetSel::Named(name), SheetSel::Named(from)) => name.eq_ignore_ascii_case(from),
        (sheet, from) => sheet == from,
    };
    e.map(&mut |part| match part {
        Expr::Ref(mut found) if same(&found.sheet) => {
            found.sheet = to.clone();
            Expr::Ref(found)
        }
        other => other,
    })
}

/// Rewrites what a sparkline plots and the dates it plots it by.
fn rewrite(sp: &mut Sparkline, data: impl Fn(Expr) -> Expr, dates: impl Fn(Expr) -> Expr) {
    let written = |text: &str, change: &dyn Fn(Expr) -> Expr| {
        let sign = if text.starts_with('=') { "=" } else { "" };
        reference(text).map(|e| format!("{sign}{}", gridcraft_formula::print(&change(e))))
    };
    if let Some(source) = written(&sp.source, &data) {
        sp.source = source;
    }
    let mut look = sp.looks();
    if let Some(days) = look.dates.as_deref().and_then(|days| written(days, &dates)) {
        look.dates = Some(days);
        sp.set_look(look);
    }
}

/// Puts copies of the sparklines that `from` has in the block of `plan` on the sheet `to`, in place of
/// the ones there. Their data moves with them as the references of a formula do, and data on their own
/// sheet is on the new one. The copies are groups of their own, and with `join`, which is for a copy
/// on the same sheet, more of the ones they are copied from, as in a fill.
pub(crate) fn copy(cx: &mut Ctx, to: usize, from: &Sheet, plan: &CondCopy, join: bool) -> Result<()> {
    let copied: Vec<&Sparkline> = from.sparklines.iter().filter(|sp| plan.src.contains(sp.cell)).collect();
    if copied.is_empty() && !cx.wb.sheet(to).is_some_and(|sh| sh.sparklines.iter().any(|sp| plan.area.contains(sp.cell))) {
        return Ok(());
    }
    if tile_count(&plan.rows).saturating_mul(tile_count(&plan.cols)).saturating_mul(copied.len() as u64) > MOST {
        return Err(EngineError::Other(TOO_MANY.into()));
    }
    let (h, w) = tile_size(plan.src, plan.transpose);
    let mut groups = Groups { next: cx.wb.sheet(to).map_or(0, free_group), from: HashMap::new() };
    let mut copies: Vec<Sparkline> = Vec::new();
    for sp in &copied {
        let (row, col) = (i64::from(sp.cell.row - plan.src.start.row), i64::from(sp.cell.col - plan.src.start.col));
        let (row, col) = if plan.transpose { (col, row) } else { (row, col) };
        for (tile_row, tile_col) in plan.rows.clone().flat_map(|r| plan.cols.clone().map(move |c| (r, c))) {
            let Some(at) = plan.anchor.offset(tile_row * h + row, tile_col * w + col) else { continue };
            if !plan.area.contains(at) || plan.skip_rows.contains(&at.row) {
                continue;
            }
            let moved = |e: Expr| {
                if plan.transpose {
                    adjust::transpose_relative(e, sp.cell, at)
                } else {
                    adjust::shift_relative(e, i64::from(at.row) - i64::from(sp.cell.row), i64::from(at.col) - i64::from(sp.cell.col))
                }
            };
            let here = |e: Expr| if plan.same_sheet { e } else { on_sheet(e, &SheetSel::Named(from.name.clone()), &SheetSel::Current) };
            let mut copy = Sparkline { cell: at, ..(*sp).clone() };
            rewrite(&mut copy, |e| moved(here(e)), here);
            copy.group = if join && sp.group.is_some() { sp.group } else { Some(groups.of(sp)) };
            copies.push(copy);
        }
    }
    let landed: HashSet<CellRef> = copies.iter().map(|sp| sp.cell).collect();
    let sh = cx.sheet_mut(to)?;
    sh.sparklines.retain(|sp| match plan.skip_blanks {
        Some(_) => !landed.contains(&sp.cell),
        None => !plan.area.contains(sp.cell) || plan.skip_rows.contains(&sp.cell.row),
    });
    if join {
        // one that was alone is in the group of its copies
        for sp in copied.iter().filter(|sp| sp.group.is_none()) {
            let group = groups.of(sp);
            sh.sparklines.iter_mut().filter(|own| own.cell == sp.cell).for_each(|own| own.group = Some(group));
        }
    }
    sh.sparklines.extend(copies);
    settle(sh);
    Ok(())
}

/// Takes the sparklines of a cut from the block `src` of the sheet `from` to the one at `at` of the sheet
/// `to`, in place of the ones there. `snapshot` is the first sheet before the cut. What they plot is
/// where it was: on another sheet it names the one it was on, and what moved with them is for the
/// rewrite of the references. They stay in their groups on the same sheet only.
pub(crate) fn move_cut(cx: &mut Ctx, snapshot: &Sheet, (from, to): (usize, usize), src: RangeRef, at: CellRef) -> Result<()> {
    let block = RangeRef::new(at, at.offset_clamped(i64::from(src.height()) - 1, i64::from(src.width()) - 1));
    let mut groups = Groups { next: cx.wb.sheet(to).map_or(0, free_group), from: HashMap::new() };
    let mut moved: Vec<Sparkline> = Vec::new();
    for sp in snapshot.sparklines.iter().filter(|sp| src.contains(sp.cell)) {
        let (row, col) = (i64::from(sp.cell.row - src.start.row), i64::from(sp.cell.col - src.start.col));
        let Some(cell) = at.offset(row, col) else { continue };
        let mut sp = Sparkline { cell, group: if from == to { sp.group } else { Some(groups.of(sp)) }, ..sp.clone() };
        if from != to {
            let there = |e: Expr| on_sheet(e, &SheetSel::Current, &SheetSel::Named(snapshot.name.clone()));
            rewrite(&mut sp, there, there);
        }
        moved.push(sp);
    }
    let covered = cx.wb.sheet(to).is_some_and(|sh| sh.sparklines.iter().any(|sp| block.contains(sp.cell)));
    if moved.is_empty() && !covered {
        return Ok(());
    }
    cx.sheet_mut(from)?.sparklines.retain(|sp| !src.contains(sp.cell));
    let there = &mut cx.sheet_mut(to)?.sparklines;
    there.retain(|sp| !block.contains(sp.cell));
    there.extend(moved);
    // not before: the ones that are left and the moved ones can be of one group
    settle(cx.sheet_mut(from)?);
    settle(cx.sheet_mut(to)?);
    Ok(())
}

/// The sparklines of a copied sheet plot the cells of the copy, as its charts do.
pub(super) fn of_copied_sheet(sh: &mut Sheet, original: &str) {
    let (from, to) = (SheetSel::Named(original.to_string()), SheetSel::Named(sh.name.clone()));
    let names = |text: &str| reference(text).is_some_and(|e| on_sheet(e.clone(), &from, &to) != e);
    for sp in &mut sh.sparklines {
        let dates = sp.look.as_ref().and_then(|look| look.dates.as_deref());
        if names(&sp.source) || dates.is_some_and(names) {
            let own = |e: Expr| on_sheet(e, &from, &to);
            rewrite(sp, own, own);
        }
    }
}

/// Whether a sheet that is protected has a sparkline in one of its locked cells among `cells`.
pub(super) fn locked(wb: &Workbook, sh: &Sheet, cells: impl Fn(CellRef) -> bool) -> Option<CellRef> {
    let mut found = sh.sparklines.iter().map(|sp| sp.cell).filter(|cell| cells(*cell));
    found.find(|cell| wb.styles.get(sh.style_id(*cell)).protection.locked)
}
