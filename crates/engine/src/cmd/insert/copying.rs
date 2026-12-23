//! Copying a floating object: a chart, a picture, a shape, a slicer, a form control, or a drawing GridCraft only shows.

use std::sync::Arc;

use gridcraft_model::{PreservedChart, PreservedObject};

use super::objects::object_param;
use super::{Anchor, CellRef, Chart, EngineError, Json, ObjKind, ObjRef, PROTECTED, Result, Session, Workbook, bad, cell_param, edit, json};

/// How far each paste goes from the one before when it is not told where, in points, so that it does not cover it.
const STEP: f32 = 12.0;

/// The floating object that was copied last. Like the cells' [`crate::Clipboard`] it holds the workbook as it was then, so an
/// object that was cut, or deleted since, can still be pasted.
#[derive(Clone, Debug)]
pub struct ObjectClip {
    pub wb: Arc<Workbook>,
    pub sheet: usize,
    pub object: ObjRef,
    /// Document uid of the source: in another workbook the object can't follow the cells it was about.
    pub doc_uid: u64,
    /// Where the next paste goes from when it is not told where.
    next: Anchor,
}

/// The parameters' object, copied; and the sheet it is on.
fn copied(s: &Session, p: &Json, cmd: &str) -> Result<(usize, ObjectClip)> {
    let (sheet, object) = object_param(s, p, cmd)?;
    let d = s.doc()?;
    let next = d.wb.sheet(sheet).and_then(|sh| sh.object_anchor(object)).ok_or_else(|| bad(cmd, "no such object"))?;
    Ok((sheet, ObjectClip { wb: d.wb.clone(), sheet, object, doc_uid: d.uid, next }))
}

pub(super) fn copy_object(s: &mut Session, p: &Json) -> Result<Json> {
    let (_, mut clip) = copied(s, p, "object.copy")?;
    clip.next = beside(clip.next);
    let object = clip.object;
    s.object_clip = Some(clip);
    Ok(json!({"copied": object}))
}

pub(super) fn cut_object(s: &mut Session, p: &Json) -> Result<Json> {
    let (sheet, clip) = copied(s, p, "object.cut")?;
    let object = clip.object;
    edit(s, |cx| {
        cx.sheet_mut(sheet)?.remove_object(object);
        Ok(Json::Null)
    })?;
    s.object_clip = Some(clip);
    Ok(json!({"cut": object}))
}

/// The place beside another one.
fn beside(at: Anchor) -> Anchor {
    Anchor { dx: at.dx + STEP, dy: at.dy + STEP, ..at }
}

pub(super) fn paste_object(s: &mut Session, p: &Json) -> Result<Json> {
    let clip = s.object_clip.clone().ok_or_else(|| EngineError::Other("No object has been copied.".into()))?;
    let at: Option<CellRef> = cell_param(s, p, "at")?;
    let d = s.doc()?;
    if d.wb.active().is_some_and(|sh| sh.locks_objects()) {
        return Err(EngineError::Other(PROTECTED.into()));
    }
    let same = d.uid == clip.doc_uid;
    // The object as it is now, when it is still there: the rows and the names its references went through since are the
    // workbook's, which the copy knows nothing about.
    let uid = clip.wb.sheet(clip.sheet).map(|sh| sh.uid.get());
    let live = d.wb.sheets.iter().position(|sh| same && Some(sh.uid.get()) == uid && sh.has_object(clip.object));
    let (from, sheet) = live.map_or_else(|| (clip.wb.clone(), clip.sheet), |sheet| (d.wb.clone(), sheet));
    let source = from.sheet(sheet).ok_or_else(|| bad("object.paste", "no such object"))?;
    let (old, id) = (clip.object.id, d.wb.next_object_id());
    let anchor = at.map_or(clip.next, |cell| Anchor { cell, dx: 0.0, dy: 0.0, ..clip.next });
    let gone = || bad("object.paste", "no such object");
    let to = d.wb.active_sheet();
    let kept = source.preserved.as_deref();
    let file = kept.and_then(|k| k.objects.iter().find(|k| k.id == old)).map(|k| PreservedObject { id, ..k.clone() });
    let chart_file = kept.filter(|_| same).and_then(|k| k.charts.iter().find(|k| k.id == old)).map(|k| PreservedChart { id, ..k.clone() });
    // The name its sheet has now, when the copy goes to another one.
    let home = d.wb.sheets.iter().find(|sh| Some(sh.uid.get()) == uid).map_or_else(|| source.name.clone(), |sh| sh.name.clone());
    let elsewhere = (same && d.wb.sheet(to).map(|sh| sh.uid.get()) != uid).then_some(home);
    let object = ObjRef::new(clip.object.kind, id);
    if object.kind == ObjKind::Slicer {
        let slicer = source.slicers.iter().find(|x| x.id == old).ok_or_else(gone)?;
        let there = same
            && match slicer.pivot {
                Some(pivot) => d.wb.sheets.iter().any(|sh| sh.pivots.iter().any(|x| x.id == pivot)),
                None => d.wb.table(&slicer.table).is_some(),
            };
        if !there {
            return Err(EngineError::Other("A slicer only works in the workbook that has its table or PivotTable.".into()));
        }
    }
    edit(s, |cx| {
        let sh = cx.sheet_mut(to)?;
        match object.kind {
            ObjKind::Chart => {
                let chart = source.charts.iter().find(|x| x.id == old).ok_or_else(gone)?;
                let chart = if same { chart.clone() } else { with_its_data(&from, sheet, chart) };
                sh.charts.push(Chart { id, anchor, ..chart });
            }
            ObjKind::Image => {
                sh.images.push(gridcraft_model::Image { id, anchor, ..source.images.iter().find(|x| x.id == old).ok_or_else(gone)?.clone() })
            }
            ObjKind::Shape | ObjKind::Equation => {
                sh.shapes.push(gridcraft_model::Shape { id, anchor, ..source.shapes.iter().find(|x| x.id == old).ok_or_else(gone)?.clone() });
            }
            ObjKind::Slicer => {
                sh.slicers.push(gridcraft_model::Slicer { id, anchor, ..source.slicers.iter().find(|x| x.id == old).ok_or_else(gone)?.clone() })
            }
            ObjKind::Control => {
                let mut control = source.controls.iter().find(|x| x.id == old).ok_or_else(gone)?.clone();
                if !same {
                    // its cells and what it runs are of the other workbook
                    (control.link, control.source, control.action) = (None, None, None);
                } else if let Some(name) = &elsewhere {
                    // its cells stay the ones they were: a reference without a sheet is about the sheet it is on
                    for text in [&mut control.link, &mut control.source].into_iter().flatten() {
                        crate::cmd::controls::on_sheet(text, name);
                    }
                }
                sh.controls.push(gridcraft_model::FormControl { id, anchor, name: String::new(), ..control });
            }
            ObjKind::Kept => sh.kept_objects.push(gridcraft_model::KeptObject {
                id,
                anchor,
                ..source.kept_objects.iter().find(|x| x.id == old).ok_or_else(gone)?.clone()
            }),
        }
        if file.is_some() || chart_file.is_some() {
            let kept = Arc::make_mut(sh.preserved.get_or_insert_default());
            kept.objects.extend(file);
            kept.charts.extend(chart_file);
        }
        Ok(Json::Null)
    })?;
    if let Some(clip) = &mut s.object_clip {
        clip.next = beside(anchor);
    }
    Ok(json!({"pasted": object}))
}

/// `chart` with the values it plots in it, in place of the cells of its workbook.
fn with_its_data(wb: &Workbook, sheet: usize, chart: &Chart) -> Chart {
    let data = gridcraft_chart::resolve(wb, sheet, chart);
    let numbers = |values: &[Option<f64>]| {
        let items: Vec<String> = values.iter().map(|v| v.filter(|v| v.is_finite()).map_or_else(|| "#N/A".to_string(), |v| v.to_string())).collect();
        format!("{{{}}}", items.join(","))
    };
    let texts = |values: &[String]| {
        let items: Vec<String> = values.iter().map(|v| format!("\"{}\"", v.replace('"', "\"\""))).collect();
        format!("{{{}}}", items.join(","))
    };
    let mut chart = Chart { source: None, pivot: None, ..chart.clone() };
    for (series, seen) in chart.series.iter_mut().zip(&data.series) {
        series.name = Some(seen.name.clone());
        series.values = numbers(&seen.values);
        series.number_format = Some(seen.number_format.clone());
        series.categories = match &seen.x {
            Some(x) => Some(numbers(x)),
            None => series.categories.as_ref().map(|_| texts(&data.categories)),
        };
        series.innermost_categories = false;
        series.bubble_sizes = seen.sizes.as_deref().map(numbers);
    }
    chart
}

#[cfg(test)]
mod tests {
    use gridcraft_model::{Color, Sheet};
    use serde_json::json;

    use super::*;

    fn session() -> Session {
        let mut s = Session::new();
        s.execute("file.new", json!({})).unwrap();
        s.execute("range.setValues", json!({"range": "A1", "values": [["Fruit", "Sold"], ["Pears", 3], ["Figs \"dry\"", 5], ["Plums", null]]}))
            .unwrap();
        s
    }

    fn sheet(s: &Session, i: usize) -> Sheet {
        s.doc().unwrap().wb.sheets[i].as_ref().clone()
    }

    fn id_of(made: &Json, key: &str) -> u64 {
        made[key].as_u64().or_else(|| made[key]["id"].as_u64()).unwrap()
    }

    #[test]
    fn a_shape_is_pasted_beside_the_original_or_at_a_cell() {
        let mut s = session();
        let made =
            s.execute("insert.shape", json!({"kind": "ellipse", "at": "D2", "width": 80, "height": 40, "fill": "#FF0000", "text": "hi"})).unwrap();
        let id = id_of(&made, "shape");
        assert!(s.execute("object.paste", json!({})).is_err(), "nothing was copied");
        s.execute("object.copy", json!({"kind": "shape", "id": id})).unwrap();
        for _ in 0..2 {
            s.execute("object.paste", json!({})).unwrap();
        }
        let last = s.execute("object.paste", json!({"at": "B9"})).unwrap();
        let shapes = sheet(&s, 0).shapes;
        assert_eq!(
            shapes.iter().map(|x| (x.anchor.cell.a1(), x.anchor.dx)).collect::<Vec<_>>(),
            [("D2".into(), 0.0), ("D2".into(), 12.0), ("D2".into(), 24.0), ("B9".into(), 0.0)]
        );
        assert!(shapes.iter().all(|x| (x.anchor.width, x.anchor.height, x.fill, x.text.as_str()) == (80.0, 40.0, Color::rgb(255, 0, 0), "hi")));
        assert_eq!(u64::from(shapes[3].id), id_of(&last, "pasted"));
        // one step to undo each, and the copies are objects of their own
        s.execute("object.move", json!({"kind": "shape", "id": shapes[3].id, "width": 10})).unwrap();
        assert_eq!(sheet(&s, 0).shapes[0].anchor.width, 80.0);
        for _ in 0..4 {
            s.execute("edit.undo", json!({})).unwrap();
        }
        assert_eq!(sheet(&s, 0).shapes.len(), 1);
    }

    #[test]
    fn an_object_that_was_cut_goes_to_another_sheet() {
        let mut s = session();
        let chart = id_of(&s.execute("insert.chart", json!({"range": "A1:B4", "type": "columnClustered"})).unwrap(), "chart");
        s.execute("object.cut", json!({"kind": "chart", "id": chart})).unwrap();
        assert!(sheet(&s, 0).charts.is_empty());
        s.execute("home.insertSheet", json!({})).unwrap();
        s.execute("object.paste", json!({"at": "C3"})).unwrap();
        s.execute("object.paste", json!({})).unwrap();
        let charts = sheet(&s, 1).charts;
        assert_eq!(charts.len(), 2);
        assert!(charts[0].series[0].values.contains("Sheet1"), "it still plots its cells: {}", charts[0].series[0].values);
        assert_ne!(charts[0].id, charts[1].id);
    }

    #[test]
    fn a_copy_follows_the_cells_its_original_followed() {
        let mut s = session();
        let chart = id_of(&s.execute("insert.chart", json!({"range": "A1:B4", "type": "line"})).unwrap(), "chart");
        s.execute("object.copy", json!({"kind": "chart", "id": chart})).unwrap();
        s.execute("home.insertRows", json!({"at": 1, "count": 2, "range": "A1:A2"})).unwrap();
        s.execute("object.paste", json!({})).unwrap();
        let charts = sheet(&s, 0).charts;
        assert_eq!(charts[0].series, charts[1].series);
    }

    #[test]
    fn in_another_workbook_a_chart_keeps_its_values_and_a_control_works_nothing() {
        let mut s = session();
        let chart = id_of(&s.execute("insert.chart", json!({"range": "A1:B4", "type": "columnClustered"})).unwrap(), "chart");
        let slider = s.execute("insert.slider", json!({"at": "F2", "link": "$D$1"})).unwrap();
        let slider = sheet(&s, 0).controls[0].id.max(slider["control"].as_u64().unwrap_or_default() as u32);
        let before = gridcraft_chart::resolve(&s.doc().unwrap().wb, 0, &sheet(&s, 0).charts[0]);
        s.execute("object.copy", json!({"kind": "chart", "id": chart})).unwrap();
        s.execute("file.new", json!({})).unwrap();
        s.execute("object.paste", json!({"at": "B2"})).unwrap();
        let copy = sheet(&s, 0).charts[0].clone();
        assert_eq!(copy.series[0].values, "{3,5,#N/A}");
        let after = gridcraft_chart::resolve(&s.doc().unwrap().wb, 0, &copy);
        assert_eq!(
            (&after.categories, &after.series[0].name, &after.series[0].values),
            (&before.categories, &before.series[0].name, &before.series[0].values)
        );
        // and through a file
        let bytes = crate::io::save_bytes(&s.doc().unwrap().wb, "x.xlsx").unwrap();
        let (read, _) = crate::io::open_bytes("x.xlsx", &bytes).unwrap();
        let again = gridcraft_chart::resolve(&read, 0, &read.sheets[0].charts[0]);
        assert_eq!((&again.categories, &again.series[0].values), (&before.categories, &before.series[0].values));

        s.execute("window.next", json!({})).ok();
        let clip = s.object_clip.clone().unwrap();
        let wb = clip.wb.clone();
        s.object_clip = Some(ObjectClip { object: ObjRef::new(ObjKind::Control, slider), wb, ..clip });
        s.execute("file.new", json!({})).unwrap();
        s.execute("object.paste", json!({})).unwrap();
        let control = sheet(&s, 0).controls[0].clone();
        assert_eq!((control.link, control.action), (None, None));
    }

    #[test]
    fn a_control_pasted_on_another_sheet_still_works_its_own_cells() {
        let mut s = session();
        s.execute("sheet.rename", json!({"name": "My data"})).unwrap();
        let list = s.execute("insert.listBox", json!({"at": "F2", "source": "$A$2:$A$4", "link": "$D$1"})).unwrap()["control"].clone();
        s.execute("object.copy", json!({"kind": "control", "id": list})).unwrap();
        s.execute("object.paste", json!({"at": "H2"})).unwrap();
        let told = |s: &Session, at: usize| sheet(s, at).controls.last().map(|c| (c.source.clone().unwrap(), c.link.clone().unwrap())).unwrap();
        assert_eq!(told(&s, 0), ("$A$2:$A$4".to_string(), "$D$1".to_string()));
        s.execute("home.insertSheet", json!({})).unwrap();
        s.execute("object.paste", json!({"at": "B2"})).unwrap();
        assert_eq!(told(&s, 1), ("'My data'!$A$2:$A$4".to_string(), "'My data'!$D$1".to_string()));
        let copy = sheet(&s, 1).controls[0].id;
        s.execute("control.setValue", json!({"id": copy, "value": 2})).unwrap();
        assert_eq!(sheet(&s, 0).value(CellRef::new(0, 3)), gridcraft_core::Value::Number(2.0));
        // In another workbook there are no such cells.
        s.execute("file.new", json!({})).unwrap();
        s.execute("object.paste", json!({"at": "B2"})).unwrap();
        let control = sheet(&s, 0).controls[0].clone();
        assert_eq!((control.source, control.link, control.action), (None, None, None));
    }

    #[test]
    fn a_slicer_stays_in_the_workbook_of_its_table() {
        let mut s = session();
        s.execute("insert.table", json!({"range": "A1:B4", "header": true})).unwrap();
        s.execute("insert.slicer", json!({"column": "Fruit"})).unwrap();
        let slicer = sheet(&s, 0).slicers[0].id;
        s.execute("object.copy", json!({"kind": "slicer", "id": slicer})).unwrap();
        s.execute("home.insertSheet", json!({})).unwrap();
        s.execute("object.paste", json!({"at": "A1"})).unwrap();
        assert_eq!(sheet(&s, 1).slicers.len(), 1);
        s.execute("file.new", json!({})).unwrap();
        assert!(s.execute("object.paste", json!({"at": "A1"})).unwrap_err().to_string().contains("slicer"));
    }

    #[test]
    fn nothing_is_pasted_on_a_protected_sheet() {
        let mut s = session();
        let id = id_of(&s.execute("insert.shape", json!({"kind": "rectangle"})).unwrap(), "shape");
        s.execute("object.copy", json!({"kind": "shape", "id": id})).unwrap();
        s.execute("review.protectSheet", json!({})).unwrap();
        assert!(s.execute("object.paste", json!({})).is_err());
        assert_eq!(sheet(&s, 0).shapes.len(), 1);
    }
}
