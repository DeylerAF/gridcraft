use super::{Arc, Ctx, EngineError, Json, Result, Session, Visibility, bad, bool_param, edit, json, ok, str_param, target_sheet};

pub(super) fn insert_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    if s.doc()?.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    let name = match str_param(p, "name") {
        Some(n) => n.to_string(),
        None => s.doc()?.wb.next_sheet_name(),
    };
    s.doc()?.wb.check_sheet_name(&name, None).map_err(EngineError::Other)?;
    let d = s.doc_mut()?;
    let before = p.get("before").and_then(Json::as_u64).map(|v| v as usize);
    let idx = edit_doc(d, |cx| {
        // Excel inserts before the active sheet; the "+" button appends after it.
        let at = before.unwrap_or(cx.wb.active_sheet() + 1).min(cx.wb.sheets.len());
        let sheet = cx.wb.blank_sheet(name.clone());
        cx.wb.sheets.insert(at, Arc::new(sheet));
        // Names scoped to later sheets shift.
        for n in cx.wb.names_mut().iter_mut() {
            if let Some(sc) = n.scope.as_mut()
                && *sc >= at
            {
                *sc += 1;
            }
        }
        cx.wb.set_active_sheet(at);
        *cx.sel = crate::Selection::default();
        cx.structural = true;
        Ok(at)
    })?;
    d.sheet_selections.insert(idx.min(d.sheet_selections.len()), crate::Selection::default());
    Ok(json!({"index": idx, "name": name}))
}

fn edit_doc<R>(d: &mut crate::DocState, f: impl FnOnce(&mut Ctx) -> Result<R>) -> Result<R> {
    crate::cmd::commit(d, f)
}

pub(super) fn delete_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    let i = target_sheet(s, p)?;
    let d = s.doc()?;
    if d.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    if d.wb.sheets.iter().filter(|s| s.visibility == Visibility::Visible).count() <= 1 {
        return Err(EngineError::Other("A workbook must contain at least one visible worksheet.".into()));
    }
    let name = d.wb.sheet(i).map(|s| s.name.clone()).unwrap_or_default();
    let order: Vec<String> = d.wb.sheets.iter().map(|s| s.name.clone()).collect();
    let d = s.doc_mut()?;
    edit_doc(d, |cx| {
        // The PivotTables of the sheet go with it, and so do the slicers that filter them, on any sheet
        // (as pivot.delete removes them).
        let gone: Vec<u32> = cx.wb.sheet(i).map(|sh| sh.pivots.iter().map(|p| p.id).collect()).unwrap_or_default();
        for j in 0..cx.wb.sheets.len() {
            if cx.wb.sheet(j).is_some_and(|sh| sh.slicers.iter().any(|sl| sl.pivot.is_some_and(|p| gone.contains(&p))))
                && let Some(sh) = cx.wb.sheet_mut(j)
            {
                sh.slicers.retain(|sl| !sl.pivot.is_some_and(|p| gone.contains(&p)));
            }
        }
        cx.wb.sheets.remove(i);
        cx.wb.names_mut().retain(|n| n.scope != Some(i));
        // Every reference into the deleted sheet becomes #REF!.
        cx.wb.rewrite_references(&|_, e| gridcraft_formula::adjust::delete_sheet(e, &name, &order));
        crate::cmd::edit::rewrite_python_refs(&mut cx.wb, &|_, e| gridcraft_formula::adjust::delete_sheet(e, &name, &order))?;
        for n in cx.wb.names_mut().iter_mut() {
            if let Some(sc) = n.scope.as_mut()
                && *sc > i
            {
                *sc -= 1;
            }
        }
        if cx.wb.active_sheet() >= cx.wb.sheets.len() || cx.wb.active_sheet() > i {
            cx.wb.set_active_sheet(cx.wb.active_sheet().saturating_sub(1).min(cx.wb.sheets.len().saturating_sub(1)));
        }
        *cx.sel = crate::Selection::default();
        cx.structural = true;
        Ok(())
    })?;
    if i < d.sheet_selections.len() {
        d.sheet_selections.remove(i);
    }
    ok()
}

pub(super) fn rename_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    if s.doc()?.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    let i = target_sheet(s, p)?;
    let Some(name) = str_param(p, "name").map(|n| n.trim().to_string()) else { return Err(bad("sheet.rename", "missing `name`")) };
    s.doc()?.wb.check_sheet_name(&name, Some(i)).map_err(EngineError::Other)?;
    edit(s, |cx| {
        let old = cx.wb.sheet(i).map(|s| s.name.clone()).unwrap_or_default();
        cx.sheet_mut(i)?.name = name.clone();
        // Every reference the workbook holds follows the sheet.
        cx.wb.rewrite_references(&|_, e| gridcraft_formula::adjust::rename_sheet(e, &old, &name));
        // A PivotChart follows its PivotTable's sheet. Only a sheet holding such a chart is
        // copied, so the others stay shared with undo snapshots.
        let on_old = |link: Option<&str>| link.and_then(crate::pivot::parse_chart_link).is_some_and(|(sheet, _)| sheet.eq_ignore_ascii_case(&old));
        for si in 0..cx.wb.sheets.len() {
            if !cx.wb.sheets.get(si).is_some_and(|sh| sh.charts.iter().any(|ch| on_old(ch.pivot.as_deref()))) {
                continue;
            }
            let Some(sh) = cx.wb.sheet_mut(si) else { continue };
            for ch in sh.charts.iter_mut() {
                if let Some((sheet, pivot)) = ch.pivot.as_deref().and_then(crate::pivot::parse_chart_link)
                    && sheet.eq_ignore_ascii_case(&old)
                {
                    ch.pivot = Some(crate::pivot::chart_link(&name, &pivot));
                }
            }
        }
        crate::cmd::edit::rewrite_python_refs(&mut cx.wb, &|_, e| gridcraft_formula::adjust::rename_sheet(e, &old, &name))?;
        cx.structural = true;
        Ok(Json::Null)
    })
}

pub(super) fn move_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    if s.doc()?.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    let i = target_sheet(s, p)?;
    let copy = bool_param(p, "copy").unwrap_or(false);
    let to = p.get("to").and_then(Json::as_u64).map(|v| v as usize).ok_or_else(|| bad("sheet.move", "missing `to`"))?;
    // Each sheet keeps its remembered selection through the move: the active sheet's is stored first,
    // the list follows the sheets afterwards, and a copy starts on the selection of its source.
    let d = s.doc_mut()?;
    d.remember_active_selection();
    let before = crate::DocState::sheet_uids(&d.wb);
    let source = before.get(i).copied();
    let out = edit(s, |cx| {
        let n = cx.wb.sheets.len();
        let Some(src) = cx.wb.sheets.get(i).cloned() else { return Err(bad("sheet.move", "no such sheet")) };
        if copy {
            let mut sh = (*src).clone();
            // The copy is a sheet of its own, not the one it was copied from.
            sh.uid = gridcraft_model::SheetUid::fresh();
            let base = sh.name.clone();
            // `Name (2)`: the name is shortened so the suffix fits in Excel's 31 characters.
            let name = (2..)
                .map(|k| {
                    let suffix = format!(" ({k})");
                    let keep = 31usize.saturating_sub(suffix.chars().count());
                    format!("{}{suffix}", base.chars().take(keep).collect::<String>().trim_end())
                })
                .find(|nm| cx.wb.sheet_index(nm).is_none())
                .unwrap_or(base.clone());
            sh.name = name;
            // A copied sheet's charts plot the copy's own data, as Excel's do (its formulas keep
            // what they name).
            // Text that names no other sheet is kept as written (a leading `=` included).
            let copy = sh.name.clone();
            let fix = |t: &mut String| {
                let Ok(e) = gridcraft_formula::parse(t.trim_start_matches('=')) else { return };
                let before = gridcraft_formula::print(&e);
                let after = gridcraft_formula::print(&gridcraft_formula::adjust::rename_sheet(e, &base, &copy));
                if after != before {
                    *t = if t.starts_with('=') { format!("={after}") } else { after };
                }
            };
            for ch in &mut sh.charts {
                for se in &mut ch.series {
                    fix(&mut se.values);
                    for t in [&mut se.categories, &mut se.name, &mut se.bubble_sizes].into_iter().flatten() {
                        fix(t);
                    }
                }
                if let Some(t) = ch.source.as_mut() {
                    fix(t);
                }
            }
            crate::cmd::sparkline::of_copied_sheet(&mut sh, &base);
            // Before the ids below: the copy's tables are the objects numbered last.
            let tables = own_tables(&cx.wb, &mut sh);
            // The copied pictures, shapes and kept objects (groups, SmartArt, OLE objects) keep their file
            // content (XML and parts) under their new ids. The sheet's own file content (its legacy drawing
            // for form controls, its other parts and the original chart parts) is not copied: it stays with
            // the original, and the copy is written from the model.
            let file_objects = sh.preserved.as_deref().map(|p| p.objects.clone()).unwrap_or_default();
            sh.preserved = None;
            // Two sheets of one name would be one to the macros.
            sh.code_name = None;
            // The copy's PivotTables are PivotTables of their own. A slicer finds its PivotTable by id,
            // so the copy's slicers are linked to the copy's PivotTables, not to the original's.
            let pivot_ids =
                crate::pivot::fresh_pivot_ids(&cx.wb, sh.pivots.len()).ok_or_else(|| bad("sheet.move", "no free PivotTable ids are left"))?;
            let renamed: Vec<(u32, u32)> = sh.pivots.iter().map(|p| p.id).zip(pivot_ids.iter().copied()).collect();
            for (pt, id) in sh.pivots.iter_mut().zip(pivot_ids) {
                pt.id = id;
            }
            for sl in sh.slicers.iter_mut() {
                if let Some((_, new)) = sl.pivot.and_then(|old| renamed.iter().find(|(o, _)| *o == old)) {
                    sl.pivot = Some(*new);
                }
            }
            // Object ids are unique across the workbook (selection and the `{kind, id}` commands
            // rely on it), so the copied objects get fresh ones (free ones, even when a file used
            // the largest id).
            let count = sh.charts.len() + sh.images.len() + sh.shapes.len() + sh.slicers.len() + sh.controls.len() + sh.kept_objects.len();
            let mut ids = cx.wb.free_object_ids(count + sh.tables.len());
            if ids.len() < count + sh.tables.len() {
                return Err(bad("sheet.move", "no free object ids are left for the copied objects"));
            }
            for (t, id) in sh.tables.iter_mut().zip(ids.split_off(count)) {
                t.id = id;
            }
            // In the order they lie in, so that the copies lie the same way.
            let moved: std::collections::HashMap<u32, u32> = sh.stacked().into_iter().map(|(o, _)| o.id).zip(ids).collect();
            let targets = sh
                .charts
                .iter_mut()
                .map(|o| &mut o.id)
                .chain(sh.images.iter_mut().map(|o| &mut o.id))
                .chain(sh.shapes.iter_mut().map(|o| &mut o.id))
                .chain(sh.kept_objects.iter_mut().map(|o| &mut o.id))
                .chain(sh.slicers.iter_mut().map(|o| &mut o.id))
                .chain(sh.controls.iter_mut().map(|o| &mut o.id));
            for id in targets {
                *id = moved.get(id).copied().unwrap_or(u32::MAX);
            }
            sh.stacking.clear();
            let objects: Vec<gridcraft_model::PreservedObject> = file_objects
                .into_iter()
                .filter_map(|mut k| {
                    k.id = *moved.get(&k.id)?;
                    Some(k)
                })
                .collect();
            if !objects.is_empty() {
                sh.preserved = Some(std::sync::Arc::new(gridcraft_model::preserved::Preserved { objects, ..Default::default() }));
            }
            let at = to.min(n);
            // The copy gets its own copies of the sheet's names, referring to the copy.
            let copies: Vec<gridcraft_model::DefinedName> = cx
                .wb
                .names
                .iter()
                .filter(|nm| nm.scope == Some(i))
                .map(|nm| {
                    let formula = gridcraft_formula::parse_name(&nm.formula)
                        .map(|e| gridcraft_formula::print(&gridcraft_formula::adjust::rename_sheet(e, &base, &sh.name)))
                        .unwrap_or_else(|_| nm.formula.clone());
                    gridcraft_model::DefinedName { scope: Some(at), formula, ..nm.clone() }
                })
                .collect();
            let mut names = cx.wb.names_mut();
            for nm in names.iter_mut() {
                if let Some(sc) = nm.scope.as_mut()
                    && *sc >= at
                {
                    *sc += 1;
                }
            }
            names.extend(copies);
            drop(names);
            let copy = sh.name.clone();
            cx.wb.sheets.insert(at, Arc::new(sh));
            if !tables.is_empty() {
                // The copy's formulas read the copy's tables, as its charts plot the copy's cells. A bare
                // name that is a defined name there is that name, not the table.
                let shadowed: Vec<bool> = tables.iter().map(|(old, _)| cx.wb.name(old, at).is_some()).collect();
                let follow = |e: gridcraft_formula::Expr| {
                    tables.iter().zip(&shadowed).fold(e, |e, ((old, new), shadowed)| crate::cmd::insert::rename_table(e, old, new, *shadowed))
                };
                cx.wb.rewrite_references(&|host, e| if host.sheet == Some(at) { follow(e) } else { e });
                crate::cmd::edit::rewrite_python_refs(&mut cx.wb, &|host, e| if host.eq_ignore_ascii_case(&copy) { follow(e) } else { e })?;
            }
            cx.wb.set_active_sheet(at);
        } else {
            let sh = cx.wb.sheets.remove(i);
            let at = to.min(n - 1);
            cx.wb.sheets.insert(at, sh);
            cx.wb.set_active_sheet(at);
            // Sheet-level names follow their sheet.
            for nm in cx.wb.names_mut().iter_mut() {
                if let Some(sc) = nm.scope.as_mut() {
                    *sc = match *sc {
                        x if x == i => at,
                        x if i < x && x <= at => x - 1,
                        x if at <= x && x < i => x + 1,
                        x => x,
                    };
                }
            }
        }
        cx.structural = true;
        Ok(Json::Null)
    })?;
    let d = s.doc_mut()?;
    d.follow_sheets(&before);
    if let Some(uid) = source.filter(|_| copy) {
        let now = crate::DocState::sheet_uids(&d.wb);
        let sel = now.iter().position(|u| *u == uid).and_then(|src| d.sheet_selections.get(src).cloned());
        if let (Some(sel), Some(slot)) = (sel, d.sheet_selections.get_mut(to.min(before.len()))) {
            *slot = sel;
        }
    }
    let active = d.wb.active_sheet();
    d.selection = d.remembered_sheet_selection(active);
    Ok(out)
}

/// Makes the tables of `sh`, a copy of a sheet of `wb`, tables of their own: a table's name is its
/// alone in a workbook, so each takes the next free one (`Sales` gives `Sales2`), and the copy's slicers
/// follow. The copies aren't joined to the query or the XML map that fills the original. Gives the
/// names before and after.
fn own_tables(wb: &gridcraft_model::Workbook, sh: &mut gridcraft_model::Sheet) -> Vec<(String, String)> {
    let mut renamed: Vec<(String, String)> = Vec::with_capacity(sh.tables.len());
    for t in &mut sh.tables {
        let free = |n: &String| {
            wb.table(n).is_none()
                && !wb.names.iter().any(|d| d.name.eq_ignore_ascii_case(n))
                && !renamed.iter().any(|(_, taken)| taken.eq_ignore_ascii_case(n))
        };
        // 255 characters is the longest name a table may have.
        let base: String = t.name.chars().take(245).collect();
        let Some(name) = (2u32..).map(|k| format!("{base}{k}")).find(free) else { continue };
        renamed.push((std::mem::replace(&mut t.name, name.clone()), name));
        t.table_type = None;
        t.connection_id = None;
        t.query_table = None;
        for c in &mut t.columns {
            c.unique_name = None;
            c.query_field_id = None;
            c.xml = None;
        }
    }
    for (old, new) in &renamed {
        for t in &mut sh.tables {
            crate::cmd::insert::rename_table_in_columns(t, old, new);
        }
        for sl in sh.slicers.iter_mut().filter(|sl| sl.table.eq_ignore_ascii_case(old)) {
            sl.table = new.clone();
        }
    }
    renamed
}

pub(super) fn tab_color(s: &mut Session, p: &Json) -> Result<Json> {
    let i = target_sheet(s, p)?;
    let c = crate::cmd::format::color_param(p.get("color"));
    edit(s, |cx| {
        cx.sheet_mut(i)?.tab_color = c.filter(|c| *c != gridcraft_model::Color::Auto);
        Ok(Json::Null)
    })
}

pub(super) fn hide_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    if s.doc()?.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    let i = target_sheet(s, p)?;
    if s.doc()?.wb.sheets.iter().filter(|s| s.visibility == Visibility::Visible).count() <= 1 {
        return Err(EngineError::Other("A workbook must contain at least one visible worksheet.".into()));
    }
    edit(s, |cx| {
        cx.sheet_mut(i)?.visibility = Visibility::Hidden;
        if cx.wb.active_sheet() == i {
            cx.wb.set_active_sheet(cx.wb.sheets.iter().position(|s| s.visibility == Visibility::Visible).unwrap_or(0));
        }
        Ok(Json::Null)
    })
}

pub(super) fn unhide_sheet(s: &mut Session, p: &Json) -> Result<Json> {
    if s.doc()?.wb.protected_structure {
        return Err(EngineError::Other("The workbook is protected and cannot be changed.".into()));
    }
    if p.get("sheet").is_none() {
        let hidden: Vec<String> = s.doc()?.wb.sheets.iter().filter(|s| s.visibility != Visibility::Visible).map(|s| s.name.clone()).collect();
        if hidden.is_empty() {
            return Err(EngineError::Other("No sheets are hidden.".into()));
        }
        s.ui_requests.push(crate::UiRequest::Dialog("unhideSheet".into(), json!({"sheets": hidden})));
        return ok();
    }
    let i = target_sheet(s, p)?;
    edit(s, |cx| {
        cx.sheet_mut(i)?.visibility = Visibility::Visible;
        cx.wb.set_active_sheet(i);
        Ok(Json::Null)
    })
}

pub(super) fn activate(s: &mut Session, p: &Json) -> Result<Json> {
    let i = target_sheet(s, p)?;
    let d = s.doc_mut()?;
    // Clicking the worksheet already shown after opening a chart-active file is an explicit
    // choice too, even though there is no grid selection to restore from another worksheet.
    d.wb.active_sheet.set_imported_chart(None);
    d.wb_switch_sheet(i);
    Ok(json!({"sheet": i, "name": d.wb.active().map(|s| s.name.clone())}))
}

pub(super) fn step_sheet(s: &mut Session, dir: isize) -> Result<Json> {
    let d = s.doc()?;
    let mut i = d.wb.active_sheet();
    while let Some(next) = i.checked_add_signed(dir) {
        let Some(sheet) = d.wb.sheet(next) else { break };
        if sheet.visibility == Visibility::Visible {
            s.doc_mut()?.wb_switch_sheet(next);
            return ok();
        }
        i = next;
    }
    // No visible sheet in this direction: keep the current sheet and its selection.
    ok()
}
