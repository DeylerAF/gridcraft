//! `table:calculation-settings`, which sits before the sheets: whether values are kept as shown
//! (precision as shown), the iteration of circular references, and the null date, which is the
//! 1904 date system when the workbook counts its dates from 1904.

use craft_xml::El;
use gridcraft_core::DateSystem;
use gridcraft_model::{CalcSettings, Workbook};

use crate::ReadReport;

/// The null date of the 1900 date system, as LibreOffice writes it.
const NULL_1900: &str = "1899-12-30";
/// The null date of the 1904 date system.
const NULL_1904: &str = "1904-01-01";
/// The days from the null date of the 1900 date system to the one of 1904.
pub(super) const DAYS_TO_1904: f64 = 1462.0;

/// Reads `table:calculation-settings` into the workbook's calculation settings and date system.
/// A null date that is neither system's is read as 1900 with a warning.
pub(super) fn read(el: &El, wb: &mut Workbook, report: &mut ReadReport) {
    wb.calc.precision_as_displayed = el.attr("table:precision-as-shown") == Some("true");
    if let Some(it) = el.elements().find(|e| e.name == "table:iteration") {
        wb.calc.iterative = it.attr("table:status") == Some("enable");
        if let Some(steps) = it.attr("table:steps").and_then(|v| v.parse::<u32>().ok()) {
            wb.calc.set_max_iterations(steps);
        }
        if let Some(change) = it.attr("table:maximum-difference").and_then(|v| v.parse::<f64>().ok()) {
            wb.calc.set_max_change(change);
        }
    }
    if let Some(null) = el.elements().find(|e| e.name == "table:null-date") {
        match null.attr("table:date-value") {
            Some(NULL_1904) => wb.date_system = DateSystem::D1904,
            Some(NULL_1900) | None => wb.date_system = DateSystem::D1900,
            Some(other) => {
                wb.date_system = DateSystem::D1900;
                report.warn(format!("The null date {other} is not kept: the workbook counts its dates from 1899-12-30."));
            }
        }
    }
}

/// `table:calculation-settings` as the writer gives it: the date system, precision as shown and
/// iteration. Formulas compare text without regard to case, as the XLSX formulas do.
pub(super) fn block(wb: &Workbook) -> String {
    let null = match wb.date_system {
        DateSystem::D1904 => NULL_1904,
        DateSystem::D1900 => NULL_1900,
    };
    let status = if wb.calc.iterative { "enable" } else { "disable" };
    let steps = wb.calc.max_iterations.clamp(1, CalcSettings::MAX_ITERATIONS);
    let change = if wb.calc.max_change.is_finite() { wb.calc.max_change.abs() } else { CalcSettings::DEFAULT_CHANGE };
    let precision = if wb.calc.precision_as_displayed { "true" } else { "false" };
    format!(
        "<table:calculation-settings table:case-sensitive=\"false\" table:precision-as-shown=\"{precision}\" \
         table:automatic-find-labels=\"false\" table:use-regular-expressions=\"false\" table:use-wildcards=\"true\">\
         <table:null-date table:date-value=\"{null}\"/>\
         <table:iteration table:status=\"{status}\" table:steps=\"{steps}\" table:maximum-difference=\"{change}\"/>\
         </table:calculation-settings>"
    )
}
