//! The field audit of the OpenDocument spreadsheet writer. Every public field of the audited model
//! structs has exactly one decision here:
//!
//! - `Kept(test)`: the field comes back through a write and a read. The named test must exist.
//! - `Named(phrase)`: the file cannot hold the field, and the writer names it in its warnings. The
//!   phrase must appear in the writer's source.
//! - `Session(reason)`: the field is session state or a derived value, not document content.
//! - `Open(reason)`: no decision yet; the reason says what is missing. Each is a loss to repair or to
//!   verify.
//!
//! The field lists come from a macro that destructures each struct without `..`. Adding a field to
//! one of them is therefore a compile error here until the field is listed, and the test then fails
//! until the field has its decision. Structs not listed below are not audited yet.

#[derive(Debug, Clone, Copy)]
enum Decision {
    Kept(&'static str),
    Named(&'static str),
    Session(&'static str),
    Open(&'static str),
}

use Decision::{Kept, Named, Open, Session};

/// A field list of the struct `$ty`, written as a destructuring pattern so that every field must be
/// named. The pattern has no `..`: a new field makes this macro fail to compile.
macro_rules! fields_of {
    ($ty:ident { $($field:ident),+ $(,)? }) => {{
        #[allow(dead_code)]
        fn destructure(v: &$ty) {
            let $ty { $($field: _),+ } = v;
        }
        (stringify!($ty), vec![$(stringify!($field)),+])
    }};
}

/// The writer's source, where the warnings are written.
const WRITER: &str = concat!(
    include_str!("../ods/write/mod.rs"),
    include_str!("../ods/write/content.rs"),
    include_str!("../ods/write/styles.rs"),
    include_str!("../ods/protection.rs"),
    include_str!("../ods/calc.rs"),
);

/// The tests that name the `Kept` decisions.
const TESTS: &str = concat!(include_str!("ods_settings_tests.rs"), include_str!("ods_protection_tests.rs"),);

const NOT_YET: &str = "not yet checked by this audit";

/// The decisions, one per field.
const DECISIONS: &[(&str, &str, Decision)] = &[
    // Workbook
    ("Workbook", "sheets", Open(NOT_YET)),
    ("Workbook", "names", Open(NOT_YET)),
    ("Workbook", "styles", Open(NOT_YET)),
    ("Workbook", "theme", Open(NOT_YET)),
    ("Workbook", "date_system", Kept("the_calculation_settings_and_the_null_date_read_back")),
    ("Workbook", "calc", Kept("the_calculation_settings_and_the_null_date_read_back")),
    ("Workbook", "show_objects", Named("whether objects are shown")),
    ("Workbook", "remove_personal_info", Kept("the_author_and_company_are_left_out_when_personal_information_is_removed")),
    ("Workbook", "active_sheet", Open(NOT_YET)),
    ("Workbook", "view", Kept("the_window_options_of_the_document_read_back")),
    ("Workbook", "props", Kept("the_document_properties_read_back_with_the_company")),
    ("Workbook", "protected_structure", Kept("the_workbook_structure_protection_is_written_and_read_back")),
    ("Workbook", "structure_password", Named("the password of the workbook's structure protection")),
    ("Workbook", "write_reservation", Open(NOT_YET)),
    ("Workbook", "custom_lists", Open(NOT_YET)),
    ("Workbook", "cell_styles", Open(NOT_YET)),
    ("Workbook", "preserved_table_styles", Open(NOT_YET)),
    ("Workbook", "phonetics", Open(NOT_YET)),
    ("Workbook", "vba_project", Open(NOT_YET)),
    ("Workbook", "csv_delimiter", Open(NOT_YET)),
    ("Workbook", "macros", Open(NOT_YET)),
    ("Workbook", "macros_read", Session("whether the source file's macros were read")),
    ("Workbook", "macros_unread", Session("whether the source file's macros were read")),
    ("Workbook", "text_defaults", Open(NOT_YET)),
    ("Workbook", "preserved", Open(NOT_YET)),
    ("Workbook", "dropped_model", Open(NOT_YET)),
    ("Workbook", "source_dir", Session("the folder the workbook was opened from")),
    ("Workbook", "region", Open(NOT_YET)),
    ("Workbook", "source_path", Session("the file the workbook was opened from")),
    // Sheet
    ("Sheet", "name", Open(NOT_YET)),
    ("Sheet", "uid", Session("the identity of the sheet in the source file")),
    ("Sheet", "file_id", Session("the identity of the sheet in the source file")),
    ("Sheet", "cells", Open(NOT_YET)),
    ("Sheet", "csv_min_columns", Open(NOT_YET)),
    ("Sheet", "cell_pictures", Named("pictures in cells")),
    ("Sheet", "spill", Open(NOT_YET)),
    ("Sheet", "spill_ranges", Open(NOT_YET)),
    ("Sheet", "cols", Open(NOT_YET)),
    ("Sheet", "rows", Open(NOT_YET)),
    ("Sheet", "default_col_width", Open(NOT_YET)),
    ("Sheet", "xlsx_default_col_width", Session("the width in XLSX units; the ODS keeps the default width instead")),
    ("Sheet", "default_row_height", Open(NOT_YET)),
    ("Sheet", "merges", Open(NOT_YET)),
    ("Sheet", "freeze", Open(NOT_YET)),
    ("Sheet", "split_pane", Open(NOT_YET)),
    ("Sheet", "tab_color", Open(NOT_YET)),
    ("Sheet", "visibility", Open(NOT_YET)),
    ("Sheet", "show_gridlines", Open(NOT_YET)),
    ("Sheet", "show_headings", Named("headings, zero values, outline symbols and page breaks set differently on each sheet")),
    ("Sheet", "show_formulas", Named("show formulas")),
    ("Sheet", "show_zeros", Named("headings, zero values, outline symbols and page breaks set differently on each sheet")),
    ("Sheet", "show_outline_symbols", Named("headings, zero values, outline symbols and page breaks set differently on each sheet")),
    ("Sheet", "summary_below", Named("the place of the outline summary rows and columns")),
    ("Sheet", "summary_right", Named("the place of the outline summary rows and columns")),
    ("Sheet", "right_to_left", Open(NOT_YET)),
    ("Sheet", "show_page_breaks", Named("headings, zero values, outline symbols and page breaks set differently on each sheet")),
    ("Sheet", "zoom", Open(NOT_YET)),
    ("Sheet", "cond_formats", Open(NOT_YET)),
    ("Sheet", "validations", Open(NOT_YET)),
    ("Sheet", "tables", Open(NOT_YET)),
    ("Sheet", "autofilter", Open(NOT_YET)),
    ("Sheet", "comments", Open(NOT_YET)),
    ("Sheet", "hyperlinks", Open(NOT_YET)),
    ("Sheet", "charts", Open("known loss: chart titles, axes, legends, labels, colours and trendlines")),
    ("Sheet", "images", Open("known loss: picture alt texts and names")),
    ("Sheet", "shapes", Open("known loss: shape alt texts and names")),
    ("Sheet", "kept_objects", Named("objects kept from the file")),
    ("Sheet", "sparklines", Named("sparklines")),
    ("Sheet", "slicers", Named("slicers")),
    ("Sheet", "controls", Named("form controls")),
    ("Sheet", "stacking", Open(NOT_YET)),
    ("Sheet", "pivots", Named("PivotTables")),
    ("Sheet", "protection", Kept("the_operations_a_protected_sheet_allows_read_back")),
    ("Sheet", "edit_ranges", Open(NOT_YET)),
    ("Sheet", "print", Open(NOT_YET)),
    ("Sheet", "view_active", Open(NOT_YET)),
    ("Sheet", "view_top_left", Open(NOT_YET)),
    ("Sheet", "view_range", Named("the selected range of each sheet")),
    ("Sheet", "view", Named("the page layout and page break preview views")),
    ("Sheet", "view_zooms", Named("the zoom of the page layout and page break views")),
    ("Sheet", "preserved", Open(NOT_YET)),
    // LineInfo
    ("LineInfo", "size", Kept("the_outline_levels_and_hidden_state_of_columns_read_back")),
    ("LineInfo", "xlsx_width", Session("the width in XLSX units; the ODS keeps its own width")),
    ("LineInfo", "hidden", Kept("the_outline_levels_and_hidden_state_of_columns_read_back")),
    ("LineInfo", "outline", Kept("the_outline_levels_and_hidden_state_of_columns_read_back")),
    ("LineInfo", "collapsed", Open(NOT_YET)),
    ("LineInfo", "style", Open(NOT_YET)),
    ("LineInfo", "custom", Open(NOT_YET)),
    // Cell
    ("Cell", "value", Open(NOT_YET)),
    ("Cell", "formula", Open(NOT_YET)),
    ("Cell", "style", Open(NOT_YET)),
    ("Cell", "py", Open(NOT_YET)),
    ("Cell", "rich", Open(NOT_YET)),
    // Style
    ("Style", "font", Open(NOT_YET)),
    ("Style", "fill", Open(NOT_YET)),
    ("Style", "borders", Open(NOT_YET)),
    ("Style", "align", Open(NOT_YET)),
    ("Style", "num_fmt", Open(NOT_YET)),
    ("Style", "protection", Kept("the_cell_protection_states_read_back")),
    ("Style", "dxf_stated", Session("the XLSX conditional-format flag; the ODS has no equivalent")),
    // Protection (cell)
    ("Protection", "locked", Kept("the_cell_protection_states_read_back")),
    ("Protection", "hidden", Kept("the_cell_protection_states_read_back")),
    // Alignment
    ("Alignment", "h", Open(NOT_YET)),
    ("Alignment", "v", Open(NOT_YET)),
    ("Alignment", "wrap", Open(NOT_YET)),
    ("Alignment", "shrink", Open("known loss: shrink to fit")),
    ("Alignment", "indent", Open("known loss: indents")),
    ("Alignment", "rotation", Open("known loss: text rotation")),
    ("Alignment", "reading_order", Open(NOT_YET)),
    ("Alignment", "padding", Open(NOT_YET)),
    // Comment
    ("Comment", "uid", Session("the identifier of a threaded comment in the source file")),
    ("Comment", "author", Open(NOT_YET)),
    ("Comment", "text", Open(NOT_YET)),
    ("Comment", "replies", Open(NOT_YET)),
    ("Comment", "other_threads", Open(NOT_YET)),
    ("Comment", "threaded", Open(NOT_YET)),
    ("Comment", "resolved", Open(NOT_YET)),
    ("Comment", "visible", Kept("the_date_of_a_note_reads_back")),
    ("Comment", "dates", Kept("the_date_of_a_note_reads_back")),
    ("Comment", "note_box", Open("known loss: the note's size and position")),
    ("Comment", "preserved_note_text", Open(NOT_YET)),
    // Hyperlink
    ("Hyperlink", "target", Open(NOT_YET)),
    ("Hyperlink", "tooltip", Named("hyperlink tooltips")),
    ("Hyperlink", "external", Open(NOT_YET)),
    ("Hyperlink", "auto_pasted", Open(NOT_YET)),
    // SheetProtection
    ("SheetProtection", "password", Named("the password of the sheet protection")),
    ("SheetProtection", "legacy_password_hash", Named("the password of the sheet protection")),
    ("SheetProtection", "select_locked", Kept("every_operation_the_file_holds_reads_back")),
    ("SheetProtection", "select_unlocked", Kept("every_operation_the_file_holds_reads_back")),
    ("SheetProtection", "format_cells", Named("the sheet protection of formatting, sorting, hyperlinks, objects and scenarios")),
    ("SheetProtection", "format_columns", Named("the sheet protection of formatting, sorting, hyperlinks, objects and scenarios")),
    ("SheetProtection", "format_rows", Named("the sheet protection of formatting, sorting, hyperlinks, objects and scenarios")),
    ("SheetProtection", "insert_hyperlinks", Named("the sheet protection of formatting, sorting, hyperlinks, objects and scenarios")),
    ("SheetProtection", "insert_columns", Kept("every_operation_the_file_holds_reads_back")),
    ("SheetProtection", "insert_rows", Kept("every_operation_the_file_holds_reads_back")),
    ("SheetProtection", "delete_columns", Kept("every_operation_the_file_holds_reads_back")),
    ("SheetProtection", "delete_rows", Kept("every_operation_the_file_holds_reads_back")),
    ("SheetProtection", "sort", Named("the sheet protection of formatting, sorting, hyperlinks, objects and scenarios")),
    ("SheetProtection", "autofilter", Kept("every_operation_the_file_holds_reads_back")),
    ("SheetProtection", "edit_objects", Named("the sheet protection of formatting, sorting, hyperlinks, objects and scenarios")),
    ("SheetProtection", "edit_scenarios", Named("the sheet protection of formatting, sorting, hyperlinks, objects and scenarios")),
    // CalcSettings
    ("CalcSettings", "mode", Named("automatic calculation except data tables")),
    ("CalcSettings", "iterative", Kept("the_calculation_settings_and_the_null_date_read_back")),
    ("CalcSettings", "max_iterations", Kept("the_calculation_settings_and_the_null_date_read_back")),
    ("CalcSettings", "max_change", Kept("the_calculation_settings_and_the_null_date_read_back")),
    ("CalcSettings", "precision_as_displayed", Kept("the_calculation_settings_and_the_null_date_read_back")),
    ("CalcSettings", "r1c1", Named("the R1C1 reference style")),
    ("CalcSettings", "indirect_reference_syntax", Named("the reference syntax of INDIRECT")),
    // DocProps
    ("DocProps", "title", Kept("the_document_properties_read_back_with_the_company")),
    ("DocProps", "subject", Kept("the_document_properties_read_back_with_the_company")),
    ("DocProps", "author", Kept("the_author_and_company_are_left_out_when_personal_information_is_removed")),
    ("DocProps", "company", Kept("the_author_and_company_are_left_out_when_personal_information_is_removed")),
    ("DocProps", "keywords", Kept("the_document_properties_read_back_with_the_company")),
    ("DocProps", "description", Kept("the_document_properties_read_back_with_the_company")),
    ("DocProps", "custom_properties", Named("custom document properties")),
    // WorkbookView
    ("WorkbookView", "show_sheet_tabs", Kept("the_window_options_of_the_document_read_back")),
    ("WorkbookView", "show_horizontal_scroll", Named("the scroll bars of the window")),
    ("WorkbookView", "show_vertical_scroll", Named("the scroll bars of the window")),
    ("WorkbookView", "tab_ratio", Named("the width of the sheet tab bar")),
    // DefinedName
    ("DefinedName", "name", Open(NOT_YET)),
    ("DefinedName", "scope", Open(NOT_YET)),
    ("DefinedName", "formula", Open(NOT_YET)),
    ("DefinedName", "comment", Open(NOT_YET)),
    ("DefinedName", "hidden", Open(NOT_YET)),
    // Borders and BorderLine
    ("Borders", "left", Open(NOT_YET)),
    ("Borders", "right", Open(NOT_YET)),
    ("Borders", "top", Open(NOT_YET)),
    ("Borders", "bottom", Open(NOT_YET)),
    ("Borders", "diag_down", Open("known loss: diagonal borders")),
    ("Borders", "diag_up", Open("known loss: diagonal borders")),
    ("BorderLine", "style", Open("known loss: double lines")),
    ("BorderLine", "color", Open(NOT_YET)),
    // Font
    ("Font", "name", Open(NOT_YET)),
    ("Font", "size", Open(NOT_YET)),
    ("Font", "bold", Open(NOT_YET)),
    ("Font", "italic", Open(NOT_YET)),
    ("Font", "underline", Open(NOT_YET)),
    ("Font", "strike", Open(NOT_YET)),
    ("Font", "color", Open(NOT_YET)),
    ("Font", "vert", Open(NOT_YET)),
    ("Font", "charset", Open(NOT_YET)),
    ("Font", "family", Open("known loss: font family")),
    ("Font", "minor", Open(NOT_YET)),
    ("Font", "outline", Open("known loss: outline letters")),
    ("Font", "shadow", Open("known loss: shadow letters")),
    ("Font", "condense", Open(NOT_YET)),
    ("Font", "extend", Open(NOT_YET)),
    // Fill
    ("Fill", "pattern", Open(NOT_YET)),
    ("Fill", "fg", Open(NOT_YET)),
    ("Fill", "bg", Open(NOT_YET)),
    ("Fill", "gradient", Open(NOT_YET)),
];

/// The fields of each audited struct, from the compiler's point of view.
fn audited() -> Vec<(&'static str, Vec<&'static str>)> {
    use gridcraft_model::style::{Alignment, BorderLine, Borders, Fill, Font, Protection, Style};
    use gridcraft_model::{CalcSettings, Cell, Comment, DefinedName, DocProps, Hyperlink, LineInfo, Sheet, SheetProtection, Workbook, WorkbookView};
    vec![
        fields_of!(Workbook {
            sheets,
            names,
            styles,
            theme,
            date_system,
            calc,
            show_objects,
            remove_personal_info,
            active_sheet,
            view,
            props,
            protected_structure,
            structure_password,
            write_reservation,
            custom_lists,
            cell_styles,
            preserved_table_styles,
            phonetics,
            vba_project,
            csv_delimiter,
            macros,
            macros_read,
            macros_unread,
            text_defaults,
            preserved,
            dropped_model,
            source_dir,
            region,
            source_path,
        }),
        fields_of!(Sheet {
            name,
            uid,
            file_id,
            cells,
            csv_min_columns,
            cell_pictures,
            spill,
            spill_ranges,
            cols,
            rows,
            default_col_width,
            xlsx_default_col_width,
            default_row_height,
            merges,
            freeze,
            split_pane,
            tab_color,
            visibility,
            show_gridlines,
            show_headings,
            show_formulas,
            show_zeros,
            show_outline_symbols,
            summary_below,
            summary_right,
            right_to_left,
            show_page_breaks,
            zoom,
            cond_formats,
            validations,
            tables,
            autofilter,
            comments,
            hyperlinks,
            charts,
            images,
            shapes,
            kept_objects,
            sparklines,
            slicers,
            controls,
            stacking,
            pivots,
            protection,
            edit_ranges,
            print,
            view_active,
            view_top_left,
            view_range,
            view,
            view_zooms,
            preserved,
        }),
        fields_of!(LineInfo { size, xlsx_width, hidden, outline, collapsed, style, custom }),
        fields_of!(Cell { value, formula, style, py, rich }),
        fields_of!(Style { font, fill, borders, align, num_fmt, protection, dxf_stated }),
        fields_of!(Protection { locked, hidden }),
        fields_of!(Alignment { h, v, wrap, shrink, indent, rotation, reading_order, padding }),
        fields_of!(Comment { uid, author, text, replies, other_threads, threaded, resolved, visible, dates, note_box, preserved_note_text }),
        fields_of!(Hyperlink { target, tooltip, external, auto_pasted }),
        fields_of!(SheetProtection {
            password,
            legacy_password_hash,
            select_locked,
            select_unlocked,
            format_cells,
            format_columns,
            format_rows,
            insert_hyperlinks,
            insert_columns,
            insert_rows,
            delete_columns,
            delete_rows,
            sort,
            autofilter,
            edit_objects,
            edit_scenarios,
        }),
        fields_of!(CalcSettings { mode, iterative, max_iterations, max_change, precision_as_displayed, r1c1, indirect_reference_syntax }),
        fields_of!(DocProps { title, subject, author, company, keywords, description, custom_properties }),
        fields_of!(WorkbookView { show_sheet_tabs, show_horizontal_scroll, show_vertical_scroll, tab_ratio }),
        fields_of!(DefinedName { name, scope, formula, comment, hidden }),
        fields_of!(Borders { left, right, top, bottom, diag_down, diag_up }),
        fields_of!(BorderLine { style, color }),
        fields_of!(Font { name, size, bold, italic, underline, strike, color, vert, charset, family, minor, outline, shadow, condense, extend }),
        fields_of!(Fill { pattern, fg, bg, gradient }),
    ]
}

#[test]
fn every_audited_field_has_exactly_one_ods_decision() {
    let structs = audited();
    for (ty, fields) in &structs {
        for field in fields {
            let hits = DECISIONS.iter().filter(|(t, f, _)| t == ty && f == field).count();
            assert_eq!(hits, 1, "{ty}.{field} has {hits} ODS decisions; it needs exactly one");
        }
    }
    for (ty, field, _) in DECISIONS {
        let listed = structs.iter().any(|(t, fields)| t == ty && fields.contains(field));
        assert!(listed, "{ty}.{field} has a decision but is not a field of the audited struct");
    }
}

#[test]
fn every_decision_is_backed_by_its_test_or_its_warning_or_its_reason() {
    for (ty, field, decision) in DECISIONS {
        match decision {
            Kept(test) => assert!(TESTS.contains(&format!("fn {test}(")), "{ty}.{field} says it is kept by the test `{test}`, which does not exist"),
            Named(phrase) => assert!(WRITER.contains(phrase), "{ty}.{field} says the writer names `{phrase}`, which is not in the writer's source"),
            Session(reason) | Open(reason) => assert!(!reason.is_empty(), "{ty}.{field} has no reason"),
        }
    }
}

#[test]
fn the_audit_names_every_field_it_checks() {
    let total: usize = audited().iter().map(|(_, fields)| fields.len()).sum();
    assert_eq!(total, DECISIONS.len(), "one decision per audited field");
    let open = DECISIONS.iter().filter(|(_, _, d)| matches!(d, Open(_))).count();
    // The count is a record of what is still open. Lowering it means a decision was made; raising it
    // means a field was added without one and must be decided first.
    assert_eq!(open, OPEN_DECISIONS, "fields with no decision yet (Open)");
}

/// The number of fields still `Open`. See `the_audit_names_every_field_it_checks`.
const OPEN_DECISIONS: usize = 113;
