# OpenDocument spreadsheets

GridCraft opens and saves OpenDocument spreadsheets (`.ods`). Open one with File → Open, drag it
onto GridCraft, or pass it to the CLI. An `.ods` file is the document itself: Save writes it back
to the same file as `.ods`, and Save As offers `.ods` among its types. `file.saveBytes` with
`format: "ods"` returns the same file.

An OpenDocument spreadsheet template (`.ots`) opens as a new document based on it. Save then asks
for a file, as it does for any other import. The flat XML form (`.fods`) is neither opened nor
saved.

## What is read

Sheets, numbers, text, booleans, dates and times, repeated cells and rows, merged cells, column
widths and row heights, hidden and grouped rows and columns, cell styles (font, fill, borders,
alignment, number format, protection), data validations, pictures, charts and drawn shapes, names,
notes, hyperlinks, frozen panes, zoom, gridlines, tab colours, hidden sheets and the active sheet.

A formula GridCraft reads becomes a live formula. A formula it does not read keeps its **last
saved result**, which may be out of date if the source application did not recalculate before
saving. A value that cannot be read keeps its displayed text and produces a warning. The import
report lists, one warning per kind, what was left out.

## What is written

The same set of workbook features: values with their displayed text, formulas in OpenFormula form,
number formats where they translate to a data style, cell styles, column widths, row heights,
hidden and grouped lines, repeated cells and rows, merges, names (workbook and sheet scope), notes,
hyperlinks, frozen and split panes, zoom, gridlines, the active sheet, tab colours, hidden sheets,
data validations, pictures, charts and drawn shapes.

`file.save`, `file.saveAs` and `file.saveBytes` return a `warnings` list naming what the file cannot
hold yet:

- sparklines, PivotTables, slicers, form controls, pictures in cells and objects kept from an XLSX
  file;
- icons, ink, WordArt and equations; treemap, sunburst and box-and-whisker charts; pictures in a
  format the file does not hold; objects under merged cells (histogram, Pareto, waterfall, funnel
  and stock charts are written as the nearest chart kind);
- conditional formats, tables and filters;
- print settings;
- sheet view options: headings, shown formulas, hidden zeros, outline symbols, summary position
  and page breaks;
- formulas the file cannot express, which are written as their values;
- number formats with no data-style equivalent, which keep their value and text;
- pattern fills, which keep only the pattern's colour;
- characters XML cannot hold, which are left out and counted.

Very hidden sheets are written as hidden, and threaded comments are written as notes.

The axes of a chart keep their ends, steps, order, crossing, number format, labels and marks, and its
bars their gap and overlap. The display unit of an axis is written in the extension LibreOffice uses for
it (`loext:display-units`), which has the units from hundreds to trillions and no others. The small step
of an axis is written as how many of them are in the large one: a step that is no whole part of the large
one is rounded to one that is, and named as a loss, as is one beside an automatic large step.

## Example

```sh
gridcraft-cli info source.ods
gridcraft-cli convert source.ods imported.xlsx
gridcraft-cli convert book.xlsx copy.ods
```

CLI warnings go to stderr, leaving structured output on stdout available for scripts. `convert` to
`.ods` prints the workbook's own pre-save warnings only; the writer's list (formulas written as
values, formats left out) is not printed there yet.
