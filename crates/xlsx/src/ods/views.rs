//! The view settings of an ODS file (`settings.xml`): the active sheet and, for each sheet, its
//! frozen or split panes, zoom and gridlines. A setting a file does not state keeps the default.

use std::collections::BTreeMap;

use craft_xml::El;

/// One split of a sheet's window. `mode` is 0 for none, 1 for a split (`position` in twips) and 2
/// for a freeze (`position` a count of rows or columns).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Split {
    pub(super) mode: i64,
    pub(super) position: i64,
}

/// The view of one sheet.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct TableView {
    pub(super) horizontal: Split,
    pub(super) vertical: Split,
    pub(super) zoom: Option<i64>,
    pub(super) grid: Option<bool>,
    /// The cursor's cell as (column, row), from `CursorPositionX` and `CursorPositionY`.
    pub(super) cursor: Option<(i64, i64)>,
    /// The first cell shown as (column, row), from `PositionLeft` and `PositionTop`.
    pub(super) scroll: Option<(i64, i64)>,
}

/// The view settings of the document: the sheet that was active, and the view of each sheet by
/// its name in the document.
#[derive(Debug, Default)]
pub(super) struct Views {
    pub(super) active: Option<String>,
    /// The index of the active sheet, set once the sheet names are known.
    pub(super) active_sheet: Option<usize>,
    pub(super) tables: BTreeMap<String, TableView>,
}

impl Views {
    /// Finds the active sheet among the document's sheet names, in order.
    pub(super) fn resolve(&mut self, names: &[String]) {
        self.active_sheet = self.active.as_deref().and_then(|active| names.iter().position(|n| n == active));
    }
}

/// Reads the view settings from the root of `settings.xml`. A part without the view settings
/// gives the defaults.
pub(super) fn read(settings: &El) -> Views {
    let mut out = Views::default();
    let Some(views) = find(settings, "config:config-item-map-indexed", Some(("config:name", "Views"))) else {
        return out;
    };
    // The first view is the window the document was saved with.
    let Some(view) = views.elements().find(|e| e.name == "config:config-item-map-entry") else {
        return out;
    };
    out.active = item(view, "ActiveTable");
    if let Some(tables) = view.elements().find(|e| e.name == "config:config-item-map-named" && e.attr("config:name") == Some("Tables")) {
        for entry in tables.elements().filter(|e| e.name == "config:config-item-map-entry") {
            let Some(name) = entry.attr("config:name") else { continue };
            let table = TableView {
                horizontal: split(entry, "Horizontal"),
                vertical: split(entry, "Vertical"),
                zoom: item(entry, "ZoomValue").and_then(|v| v.parse().ok()),
                grid: item(entry, "ShowGrid").and_then(|v| match v.as_str() {
                    "true" => Some(true),
                    "false" => Some(false),
                    _ => None,
                }),
                cursor: pair(entry, "CursorPositionX", "CursorPositionY"),
                scroll: pair(entry, "PositionLeft", "PositionTop"),
            };
            out.tables.insert(name.to_string(), table);
        }
    }
    out
}

/// A position read from two items (column, then row), when both are whole numbers.
fn pair(entry: &El, x: &str, y: &str) -> Option<(i64, i64)> {
    let x = item(entry, x)?.parse().ok()?;
    let y = item(entry, y)?.parse().ok()?;
    Some((x, y))
}

/// One direction's split: `{axis}SplitMode` and `{axis}SplitPosition`.
fn split(entry: &El, axis: &str) -> Split {
    Split {
        mode: item(entry, &format!("{axis}SplitMode")).and_then(|v| v.parse().ok()).unwrap_or(0),
        position: item(entry, &format!("{axis}SplitPosition")).and_then(|v| v.parse().ok()).unwrap_or(0),
    }
}

/// The text of the `config:config-item` called `name` in a map entry.
fn item(entry: &El, name: &str) -> Option<String> {
    entry.elements().find(|e| e.name == "config:config-item" && e.attr("config:name") == Some(name)).map(|e| e.deep_text().trim().to_string())
}

/// The first element called `name` (with `key`, when given) below `root`, in document order.
fn find<'e>(root: &'e El, name: &str, key: Option<(&str, &str)>) -> Option<&'e El> {
    let mut stack = vec![root];
    while let Some(el) = stack.pop() {
        if el.name == name && key.is_none_or(|(k, v)| el.attr(k) == Some(v)) {
            return Some(el);
        }
        let mut children: Vec<&El> = el.elements().collect();
        children.reverse();
        stack.extend(children);
    }
    None
}
