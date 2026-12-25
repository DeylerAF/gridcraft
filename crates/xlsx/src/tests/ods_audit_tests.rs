//! The field audit of the OpenDocument spreadsheet writer. Every public field of the audited model
//! structs has exactly one decision here:
//!
//! - `Kept(test)`: the field comes back through a write and a read. The named test must exist.
//! - `Named(phrase)`: the file cannot hold the field's value, and the writer names it in its warnings.
//!   A runtime trigger in `triggers` sets the field, and `every_named_decision_is_named_when_its_field_is_set`
//!   checks that the warning carries the phrase.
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

use std::sync::Arc;

use gridcraft_core::{CellRef, RangeRef, Value};
use gridcraft_model::{CalcMode, PrintSettings, Sheet, SheetProtection, Workbook};

use crate::write_ods_report;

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

/// The tests that name the `Kept` decisions.
const TESTS: &str = concat!(
    include_str!("ods_cond_tests.rs"),
    include_str!("ods_filter_tests.rs"),
    include_str!("ods_format_tests.rs"),
    include_str!("ods_named_style_tests.rs"),
    include_str!("ods_numfmt_tests.rs"),
    include_str!("ods_objects_tests.rs"),
    include_str!("ods_pivot_tests.rs"),
    include_str!("ods_print_tests.rs"),
    include_str!("ods_protection_tests.rs"),
    include_str!("ods_settings_tests.rs"),
    include_str!("ods_sparkline_tests.rs"),
);

const NOT_YET: &str = "not yet checked by this audit";
const OF_MACROS: &str = "the name the macros of an XLSX workbook use, which an ODS does not hold";
/// How the window of a program showed the workbook is not its content: a save that leaves it out loses nothing.
const VIEW_ONLY: &str = "how the window showed the workbook, not its content";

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
    ("Workbook", "cell_styles", Kept("the_named_cell_styles_of_a_workbook_read_back_as_written")),
    ("Workbook", "preserved_table_styles", Open(NOT_YET)),
    ("Workbook", "phonetics", Open(NOT_YET)),
    ("Workbook", "vba_project", Open(NOT_YET)),
    ("Workbook", "code_name", Session(OF_MACROS)),
    ("Workbook", "csv_delimiter", Session("how the text file the workbook came from is written")),
    ("Workbook", "text_form", Session("how the text file the workbook came from is written")),
    ("Workbook", "picture_sources", Kept("a_picture_keeps_its_format_and_what_it_is_a_bitmap_of")),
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
    ("Sheet", "code_name", Session(OF_MACROS)),
    ("Sheet", "cells", Open(NOT_YET)),
    ("Sheet", "csv_min_columns", Session("how the text file the workbook came from is written")),
    ("Sheet", "cell_pictures", Named("pictures in cells")),
    ("Sheet", "spill", Open(NOT_YET)),
    ("Sheet", "spill_ranges", Open(NOT_YET)),
    ("Sheet", "cols", Open(NOT_YET)),
    ("Sheet", "rows", Open(NOT_YET)),
    ("Sheet", "default_col_width", Open(NOT_YET)),
    ("Sheet", "xlsx_default_col_width", Session("the width in XLSX units; the ODS keeps the default width instead")),
    ("Sheet", "xlsx_base_col_width", Session("where the XLSX file takes the default width from; the ODS keeps the width")),
    ("Sheet", "default_row_height", Open(NOT_YET)),
    ("Sheet", "hides_unused_rows", Kept("the_rows_nobody_uses_stay_hidden")),
    ("Sheet", "xlsx_default_row", Session("the height as the XLSX file gave it; the ODS keeps the default height instead")),
    ("Sheet", "merges", Open(NOT_YET)),
    ("Sheet", "freeze", Open(NOT_YET)),
    ("Sheet", "split_pane", Open(NOT_YET)),
    ("Sheet", "tab_color", Kept("a_theme_tab_colour_is_written_as_the_rgb_it_resolves_to")),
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
    ("Sheet", "cond_formats", Kept("every_kind_of_rule_reads_back_as_it_was_written")),
    ("Sheet", "validations", Open(NOT_YET)),
    ("Sheet", "tables", Kept("autofilters_and_tables_are_written_and_read_back_the_same")),
    ("Sheet", "autofilter", Kept("autofilters_and_tables_are_written_and_read_back_the_same")),
    ("Sheet", "ignored_errors", Named("the errors marked to be ignored")),
    ("Sheet", "comments", Open(NOT_YET)),
    ("Sheet", "hyperlinks", Open(NOT_YET)),
    ("Sheet", "charts", Open("known loss: chart titles, axes, legends, labels, colours and trendlines")),
    ("Sheet", "images", Open("known loss: picture alt texts and names")),
    ("Sheet", "shapes", Open("known loss: shape alt texts and names")),
    ("Sheet", "kept_objects", Named("objects kept from the file")),
    ("Sheet", "sparklines", Kept("the_sparklines_of_a_workbook_read_back_with_their_settings")),
    ("Sheet", "slicers", Named("slicers")),
    ("Sheet", "controls", Named("form controls")),
    ("Sheet", "stacking", Open(NOT_YET)),
    ("Sheet", "pivots", Kept("a_definition_survives_a_round_trip")),
    ("Sheet", "protection", Kept("the_operations_a_protected_sheet_allows_read_back")),
    ("Sheet", "edit_ranges", Open(NOT_YET)),
    ("Sheet", "print", Open(NOT_YET)),
    ("Sheet", "view_active", Open(NOT_YET)),
    ("Sheet", "view_top_left", Open(NOT_YET)),
    ("Sheet", "view_range", Session(VIEW_ONLY)),
    ("Sheet", "view", Session(VIEW_ONLY)),
    ("Sheet", "view_zooms", Session(VIEW_ONLY)),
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
    ("Style", "num_fmt", Kept("every_code_reads_back_with_the_same_display")),
    ("Style", "protection", Kept("the_cell_protection_states_read_back")),
    ("Style", "quote_prefix", Session("a text of an ODS stays one when it is edited, without an apostrophe that says so")),
    ("Style", "dxf_stated", Session("the XLSX conditional-format flag; the ODS has no equivalent")),
    // Protection (cell)
    ("Protection", "locked", Kept("the_cell_protection_states_read_back")),
    ("Protection", "hidden", Kept("the_cell_protection_states_read_back")),
    // Alignment
    ("Alignment", "h", Open(NOT_YET)),
    ("Alignment", "v", Kept("the_place_of_a_text_in_its_cell_reads_back")),
    ("Alignment", "wrap", Kept("the_place_of_a_text_in_its_cell_reads_back")),
    ("Alignment", "shrink", Kept("the_place_of_a_text_in_its_cell_reads_back")),
    ("Alignment", "indent", Kept("the_place_of_a_text_in_its_cell_reads_back")),
    ("Alignment", "rotation", Kept("the_place_of_a_text_in_its_cell_reads_back")),
    ("Alignment", "reading_order", Open(NOT_YET)),
    ("Alignment", "padding", Kept("the_place_of_a_text_in_its_cell_reads_back")),
    ("Alignment", "upright", Kept("the_place_of_a_text_in_its_cell_reads_back")),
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
    ("DocProps", "created", Kept("the_document_properties_read_back_with_the_company")),
    ("DocProps", "modified", Kept("the_document_properties_read_back_with_the_company")),
    ("DocProps", "last_saved_by", Kept("the_author_and_company_are_left_out_when_personal_information_is_removed")),
    ("DocProps", "application", Session("the program of an XLSX file, for the programs that read one")),
    ("DocProps", "app_version", Session("the program of an XLSX file, for the programs that read one")),
    ("DocProps", "others", Named("the category, the status and the manager of the document")),
    ("DocProps", "custom_properties", Named("custom document properties")),
    // WorkbookView
    ("WorkbookView", "show_sheet_tabs", Kept("the_window_options_of_the_document_read_back")),
    ("WorkbookView", "show_horizontal_scroll", Session(VIEW_ONLY)),
    ("WorkbookView", "show_vertical_scroll", Session(VIEW_ONLY)),
    ("WorkbookView", "tab_ratio", Session(VIEW_ONLY)),
    ("WorkbookView", "first_tab", Session(VIEW_ONLY)),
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
    ("Font", "vert", Kept("raised_letters_are_a_part_of_the_text_too")),
    ("Font", "charset", Open(NOT_YET)),
    ("Font", "family", Open("known loss: font family")),
    ("Font", "minor", Open(NOT_YET)),
    ("Font", "outline", Open("known loss: outline letters")),
    ("Font", "shadow", Open("known loss: shadow letters")),
    ("Font", "condense", Open(NOT_YET)),
    ("Font", "extend", Open(NOT_YET)),
    ("Font", "auto_color", Kept("a_text_without_a_colour_has_none_in_an_xlsx_either")),
    // Fill
    ("Fill", "pattern", Open(NOT_YET)),
    ("Fill", "fg", Open(NOT_YET)),
    ("Fill", "bg", Open(NOT_YET)),
    ("Fill", "gradient", Open(NOT_YET)),
    // PrintSettings: the page setup of each sheet. The writer keeps the page layout and names the rest.
    ("PrintSettings", "orientation", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "paper", Kept("paper_names_come_back_in_either_orientation")),
    ("PrintSettings", "margins", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "print_area", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "title_rows", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "title_cols", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "scale", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "fit_to", Kept("fit_to_centring_and_the_first_page_footer_read_back")),
    ("PrintSettings", "gridlines", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "headings", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "draft", Named("draft printing")),
    ("PrintSettings", "center_h", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "center_v", Kept("fit_to_centring_and_the_first_page_footer_read_back")),
    ("PrintSettings", "error_print_mode", Named("error display when printing")),
    ("PrintSettings", "header", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "footer", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "row_breaks", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "col_breaks", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "black_and_white", Named("black-and-white printing")),
    ("PrintSettings", "different_first", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "different_odd_even", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "first_header", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "first_footer", Kept("fit_to_centring_and_the_first_page_footer_read_back")),
    ("PrintSettings", "even_header", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "even_footer", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "hf_scale_with_doc", Named("headers and footers that do not scale with the document")),
    ("PrintSettings", "hf_align_with_margins", Named("headers and footers not aligned with the margins")),
    ("PrintSettings", "page_order", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "excluded", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "first_page_number", Kept("print_settings_survive_a_write_and_a_read_and_a_second_round")),
    ("PrintSettings", "note_print_mode", Named("notes printed at the end of the sheet")),
];

/// The fields of each audited struct, from the compiler's point of view.
fn audited() -> Vec<(&'static str, Vec<&'static str>)> {
    use gridcraft_model::style::{Alignment, BorderLine, Borders, Fill, Font, Protection, Style};
    use gridcraft_model::{
        CalcSettings, Cell, Comment, DefinedName, DocProps, Hyperlink, LineInfo, PrintSettings, Sheet, SheetProtection, Workbook, WorkbookView,
    };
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
            code_name,
            csv_delimiter,
            text_form,
            picture_sources,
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
            code_name,
            cells,
            csv_min_columns,
            cell_pictures,
            spill,
            spill_ranges,
            cols,
            rows,
            default_col_width,
            xlsx_default_col_width,
            xlsx_base_col_width,
            default_row_height,
            xlsx_default_row,
            hides_unused_rows,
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
            ignored_errors,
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
        fields_of!(Style { font, fill, borders, align, num_fmt, protection, quote_prefix, dxf_stated }),
        fields_of!(Protection { locked, hidden }),
        fields_of!(Alignment { h, v, wrap, shrink, indent, rotation, reading_order, padding, upright }),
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
        fields_of!(PrintSettings {
            orientation,
            paper,
            margins,
            print_area,
            title_rows,
            title_cols,
            scale,
            fit_to,
            gridlines,
            headings,
            draft,
            center_h,
            center_v,
            error_print_mode,
            header,
            footer,
            row_breaks,
            col_breaks,
            black_and_white,
            different_first,
            different_odd_even,
            first_header,
            first_footer,
            even_header,
            even_footer,
            hf_scale_with_doc,
            hf_align_with_margins,
            page_order,
            excluded,
            first_page_number,
            note_print_mode,
        }),
        fields_of!(CalcSettings { mode, iterative, max_iterations, max_change, precision_as_displayed, r1c1, indirect_reference_syntax }),
        fields_of!(DocProps {
            title,
            subject,
            author,
            company,
            keywords,
            description,
            created,
            modified,
            last_saved_by,
            application,
            app_version,
            others,
            custom_properties
        }),
        fields_of!(WorkbookView { show_sheet_tabs, show_horizontal_scroll, show_vertical_scroll, tab_ratio, first_tab }),
        fields_of!(DefinedName { name, scope, formula, comment, hidden }),
        fields_of!(Borders { left, right, top, bottom, diag_down, diag_up }),
        fields_of!(BorderLine { style, color }),
        fields_of!(Font {
            name,
            size,
            bold,
            italic,
            underline,
            strike,
            color,
            vert,
            charset,
            family,
            minor,
            outline,
            shadow,
            condense,
            extend,
            auto_color
        }),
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
            // Checked by running the writer: see `every_named_decision_is_named_when_its_field_is_set`.
            Named(_) => {}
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
const OPEN_DECISIONS: usize = 98;

/// Sets one field so that the writer must name it: one trigger per `Named` decision.
type Trigger = fn(&mut Workbook);

fn first_sheet(wb: &mut Workbook) -> &mut Sheet {
    wb.sheet_mut(0).expect("the workbook has a sheet")
}

/// A second sheet, which is not the active one, so a value set on it differs from the file's one value.
fn other_sheet(wb: &mut Workbook) -> &mut Sheet {
    if wb.sheets.len() < 2 {
        wb.sheets.push(Arc::new(Sheet::new("Second")));
    }
    wb.sheet_mut(1).expect("the workbook has a second sheet")
}

fn protection(wb: &mut Workbook) -> &mut SheetProtection {
    first_sheet(wb).protection.get_or_insert_with(SheetProtection::default)
}

/// The trigger of every field the writer names: `(type, field, trigger)`.
fn triggers() -> Vec<(&'static str, &'static str, Trigger)> {
    use gridcraft_model::{
        Anchor, CellPicture, CustomProperties, ErrorPrintMode, FormControl, Hyperlink, IndirectReferenceSyntax, KeptKind, KeptObject, NotePrintMode,
        PasswordHash, ShowObjects, Slicer,
    };
    let table: &[(&str, &str, Trigger)] = &[
        ("Workbook", "show_objects", |wb| wb.show_objects = ShowObjects::None),
        ("Workbook", "structure_password", |wb| wb.structure_password = Some(PasswordHash::new_sha256_digest("secret"))),
        ("Sheet", "cell_pictures", |wb| {
            first_sheet(wb)
                .cell_pictures
                .insert(CellRef::new(0, 0), Arc::new(CellPicture { data: vec![1], mime: "image/png".into(), alt: String::new() }));
        }),
        ("Sheet", "ignored_errors", |wb| {
            let checks = vec![gridcraft_model::ErrorCheck::NumberStoredAsText];
            first_sheet(wb).ignored_errors.push(gridcraft_model::IgnoredErrors { ranges: vec![RangeRef::parse("A1").unwrap()], checks });
        }),
        ("Sheet", "show_headings", |wb| other_sheet(wb).show_headings = false),
        ("Sheet", "show_formulas", |wb| first_sheet(wb).show_formulas = true),
        ("Sheet", "show_zeros", |wb| other_sheet(wb).show_zeros = false),
        ("Sheet", "show_outline_symbols", |wb| other_sheet(wb).show_outline_symbols = false),
        ("Sheet", "summary_below", |wb| first_sheet(wb).summary_below = false),
        ("Sheet", "summary_right", |wb| first_sheet(wb).summary_right = false),
        ("Sheet", "show_page_breaks", |wb| other_sheet(wb).show_page_breaks = true),
        ("Sheet", "kept_objects", |wb| {
            first_sheet(wb).kept_objects.push(KeptObject {
                id: 1,
                anchor: Anchor::default(),
                kind: KeptKind::Group,
                name: String::new(),
                alt: String::new(),
                drawing: Vec::new(),
            });
        }),
        ("Sheet", "slicers", |wb| {
            first_sheet(wb).slicers.push(Slicer {
                id: 1,
                table: String::new(),
                pivot: None,
                column: "Region".into(),
                caption: "Region".into(),
                anchor: Anchor::default(),
                selected: None,
                columns: 1,
            });
        }),
        ("Sheet", "controls", |wb| first_sheet(wb).controls.push(FormControl { id: 1, ..Default::default() })),
        ("Hyperlink", "tooltip", |wb| {
            first_sheet(wb).hyperlinks.insert(
                CellRef::new(0, 0),
                Hyperlink { target: "https://example.com/".into(), tooltip: Some("Tip".into()), external: true, auto_pasted: false },
            );
        }),
        ("SheetProtection", "password", |wb| protection(wb).password = Some(PasswordHash::new_sha256_digest("secret"))),
        ("SheetProtection", "legacy_password_hash", |wb| protection(wb).legacy_password_hash = Some(0x1234)),
        ("SheetProtection", "format_cells", |wb| protection(wb).format_cells = true),
        ("SheetProtection", "format_columns", |wb| protection(wb).format_columns = true),
        ("SheetProtection", "format_rows", |wb| protection(wb).format_rows = true),
        ("SheetProtection", "insert_hyperlinks", |wb| protection(wb).insert_hyperlinks = true),
        ("SheetProtection", "sort", |wb| protection(wb).sort = true),
        ("SheetProtection", "edit_objects", |wb| protection(wb).edit_objects = true),
        ("SheetProtection", "edit_scenarios", |wb| protection(wb).edit_scenarios = true),
        ("CalcSettings", "mode", |wb| wb.calc.mode = CalcMode::AutomaticExceptTables),
        ("CalcSettings", "r1c1", |wb| wb.calc.r1c1 = true),
        ("CalcSettings", "indirect_reference_syntax", |wb| wb.calc.indirect_reference_syntax = Some(IndirectReferenceSyntax::CalcA1)),
        ("DocProps", "others", |wb| wb.props.others = [("category".to_string(), "Reports".to_string())].into()),
        ("DocProps", "custom_properties", |wb| wb.props.custom_properties = Some(CustomProperties::XlsxOnly)),
        ("PrintSettings", "draft", |wb| first_sheet(wb).print.draft = true),
        ("PrintSettings", "error_print_mode", |wb| first_sheet(wb).print.error_print_mode = Some(ErrorPrintMode::Blank)),
        ("PrintSettings", "black_and_white", |wb| first_sheet(wb).print.black_and_white = Some(true)),
        ("PrintSettings", "hf_scale_with_doc", |wb| first_sheet(wb).print.hf_scale_with_doc = false),
        ("PrintSettings", "hf_align_with_margins", |wb| first_sheet(wb).print.hf_align_with_margins = false),
        ("PrintSettings", "note_print_mode", |wb| first_sheet(wb).print.note_print_mode = Some(NotePrintMode::AtEnd)),
    ];
    table.to_vec()
}

#[test]
fn every_named_decision_is_named_when_its_field_is_set() {
    let triggers = triggers();
    for (ty, field, decision) in DECISIONS {
        let Named(phrase) = decision else { continue };
        let Some((_, _, trigger)) = triggers.iter().find(|(t, f, _)| t == ty && f == field) else {
            panic!("{ty}.{field} is Named but has no trigger in `triggers`");
        };
        let mut wb = Workbook::new();
        trigger(&mut wb);
        let (_, warnings) = write_ods_report(&wb, &|_, _| String::new()).expect("the workbook is written");
        let text = warnings.join("\n");
        assert!(text.contains(phrase), "{ty}.{field} is set but the writer does not name `{phrase}`: {text}");
    }
}

#[test]
fn every_trigger_belongs_to_a_named_decision() {
    for (ty, field, _) in triggers() {
        let named = DECISIONS.iter().any(|(t, f, d)| *t == ty && *f == field && matches!(d, Named(_)));
        assert!(named, "{ty}.{field} has a trigger but no Named decision");
    }
}

/// A page-setup field and what sets it.
type PrintProbe = (&'static str, fn(&mut PrintSettings));

/// One page-setup field set to a value that is not the default, with whatever else the file needs to
/// hold it (a different first page for a first-page header, say). Each `Kept` page-setup field has one.
fn print_probes() -> Vec<PrintProbe> {
    use gridcraft_model::{Orientation, PageOrder};
    let table: [PrintProbe; 25] = [
        ("orientation", |p| p.orientation = Orientation::Landscape),
        ("paper", |p| p.paper = "A4".into()),
        ("margins", |p| p.margins = [0.5, 0.6, 1.0, 1.1, 0.4, 0.45]),
        ("print_area", |p| p.print_area = RangeRef::parse("A1:C5")),
        ("title_rows", |p| p.title_rows = Some((0, 1))),
        ("title_cols", |p| p.title_cols = Some((0, 0))),
        ("scale", |p| p.scale = 85),
        ("fit_to", |p| p.fit_to = Some((1, 2))),
        ("gridlines", |p| p.gridlines = true),
        ("headings", |p| p.headings = true),
        ("center_h", |p| p.center_h = true),
        ("center_v", |p| p.center_v = true),
        ("header", |p| p.header = "&LLeft&CMiddle".into()),
        ("footer", |p| p.footer = "&CPage &P".into()),
        ("row_breaks", |p| p.row_breaks = vec![5, 20]),
        ("col_breaks", |p| p.col_breaks = vec![3]),
        ("different_first", |p| p.different_first = true),
        ("different_odd_even", |p| p.different_odd_even = true),
        ("first_header", |p| {
            p.different_first = true;
            p.first_header = "&CFirst".into();
        }),
        ("first_footer", |p| {
            p.different_first = true;
            p.first_footer = "&CFirst footer".into();
        }),
        ("even_header", |p| {
            p.different_odd_even = true;
            p.even_header = "&REven".into();
        }),
        ("even_footer", |p| {
            p.different_odd_even = true;
            p.even_footer = "&C&A".into();
        }),
        ("page_order", |p| p.page_order = PageOrder::OverThenDown),
        ("excluded", |p| p.excluded = true),
        ("first_page_number", |p| p.first_page_number = Some(3)),
    ];
    table.to_vec()
}

#[test]
fn every_kept_page_setup_field_comes_back_when_it_is_set() {
    // The claim behind `Kept`: the field is written, read back, and holds the value it was set to.
    // Checked by running the writer and the reader, not by finding the test's name in the source.
    let probes = print_probes();
    for (ty, field, decision) in DECISIONS {
        if *ty == "PrintSettings" && matches!(decision, Kept(_)) {
            assert!(probes.iter().any(|(f, _)| f == field), "PrintSettings.{field} is Kept but has no probe");
        }
    }
    for (field, set) in probes {
        let mut want = PrintSettings::default();
        set(&mut want);
        let mut wb = Workbook::new();
        // Cells in two rows: the writer drops print titles that have no rows to repeat.
        first_sheet(&mut wb).set_value(CellRef::new(0, 0), Value::Number(1.0));
        first_sheet(&mut wb).set_value(CellRef::new(4, 2), Value::Number(2.0));
        first_sheet(&mut wb).print = want.clone();
        let (bytes, warnings) = write_ods_report(&wb, &|_, _| String::new()).expect("the workbook is written");
        assert!(warnings.is_empty(), "PrintSettings.{field}: the writer names {warnings:?}");
        let (back, report) = crate::read_ods(&bytes).expect("the file reads");
        assert!(report.warnings.is_empty(), "PrintSettings.{field}: the reader names {:?}", report.warnings);
        let mut got = back.sheets[0].print.clone();
        for (i, (g, w)) in got.margins.iter_mut().zip(want.margins).enumerate() {
            assert!((*g - w).abs() < 1e-4, "PrintSettings.{field}: margin {i} is {g}, not {w}");
            *g = w;
        }
        assert_eq!(got, want, "PrintSettings.{field} does not come back as it was set");
    }
}
