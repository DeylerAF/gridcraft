//! The protection of a sheet. OpenDocument marks a protected table with `table:protected="true"`
//! and says which operations stay allowed in `loext:table-protection`, LibreOffice's element, whose
//! attributes are `true` for each operation that is allowed. An attribute that is absent means not
//! allowed, so a file written by LibreOffice names only what it allows. The sheet's password is not
//! written: OpenDocument keeps a digest of another kind, which needs the password itself to make.

use craft_xml::El;
use gridcraft_model::SheetProtection;

/// The operations `loext:table-protection` holds, each with the flag it writes and reads.
fn operations(p: &SheetProtection) -> [(&'static str, bool); 7] {
    [
        ("select-protected-cells", p.select_locked),
        ("select-unprotected-cells", p.select_unlocked),
        ("insert-columns", p.insert_columns),
        ("insert-rows", p.insert_rows),
        ("delete-columns", p.delete_columns),
        ("delete-rows", p.delete_rows),
        ("use-autofilter", p.autofilter),
    ]
}

/// The `loext:table-protection` element of a protected sheet, or nothing for an unprotected one.
pub(super) fn element(protection: Option<&SheetProtection>) -> String {
    let Some(p) = protection else { return String::new() };
    let attrs: String = operations(p).iter().filter(|(_, allowed)| *allowed).map(|(name, _)| format!(" loext:{name}=\"true\"")).collect();
    format!("<loext:table-protection{attrs}/>")
}

/// Reads the operations of a `loext:table-protection` element into `protection`. The others keep
/// their values: a file does not state them, so they stay not allowed.
pub(super) fn read(el: &El, protection: &mut SheetProtection) {
    let allowed = |name: &str| el.attr(&format!("loext:{name}")) == Some("true");
    protection.select_locked = allowed("select-protected-cells");
    protection.select_unlocked = allowed("select-unprotected-cells");
    protection.insert_columns = allowed("insert-columns");
    protection.insert_rows = allowed("insert-rows");
    protection.delete_columns = allowed("delete-columns");
    protection.delete_rows = allowed("delete-rows");
    protection.autofilter = allowed("use-autofilter");
}

/// The parts of a sheet's protection the file cannot hold, one name each: the password, and each
/// operation that is allowed and has no place in the file (formatting, sorting, hyperlinks, objects
/// and scenarios).
pub(super) fn unsaved(p: &SheetProtection) -> Vec<&'static str> {
    let mut names = Vec::new();
    if p.password.is_some() || p.legacy_password_hash.is_some() {
        names.push("the password of the sheet protection");
    }
    let kept_elsewhere = [p.format_cells, p.format_columns, p.format_rows, p.insert_hyperlinks, p.sort, p.edit_objects, p.edit_scenarios];
    if kept_elsewhere.iter().any(|&allowed| allowed) {
        names.push("the sheet protection of formatting, sorting, hyperlinks, objects and scenarios");
    }
    names
}
