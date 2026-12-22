<!-- area: UI, text and input -->
### Added
- A table for the retained UI: `Ui::table(parent, columns)` with
  `UiColumn` (fixed or flexible width, a minimum, alignment, sortable,
  resizable) and `UiTableOptions` (row and header height, zebra rows,
  ranges of rows). Rows are virtual: a table of 100 000 rows has nodes only
  for the rows on screen, and the game fills them (`table_shown`,
  `table_cell`; any node in a cell with `set_table_cells`). Clicking or
  confirming on a header raises `UiEvent::Sorted { table, column, direction }`
  and shows an arrow; the game sorts its own data. Dragging a header's edge
  resizes its column. Rows are chosen with the mouse, the keys or a gamepad
  (Shift extends a range); the header stays at the top. Right-to-left
  languages mirror the columns.
- Charts for the retained UI: `Ui::line_chart` (several series, a fill,
  points), `Ui::bar_chart` (grouped or stacked, `UiChartKind`) and
  `Ui::sparkline`, set up with `UiChartOptions`. Axes have ticks at 1, 2 or
  5 times a power of ten and numbers written in the locale's style; a grid,
  a legend, and a tooltip with the nearest value on hover or with the
  arrows (`chart_point_at` for the game). `push_series` appends a value
  into a ring of the chart's capacity without making nodes or allocating.
  Long lines are downsampled to the first, lowest, highest and last value
  of each pixel column.
- `UiTheme::palette`: eight series colors, by default the colorblind-safe
  Okabe-Ito colors (ordered for the dark and for the light theme).
- `UiRole::Table`, `TableRow`, `TableCell`, `ColumnHeader` and `Chart`,
  given to AccessKit as a table, row, cell, column header and figure.
- The `ui_data` example and the guide's "Tables and charts" section in the
  widget gallery; `ui/table-*` and `ui/chart-*` benchmarks.

### Breaking changes
- `UiTheme` has a new field, `palette`.
  It holds the eight colors a chart gives its series. A literal that ends in `..Default::default()` or `..UiTheme::dark()` still compiles; one that lists every field does not.
  Instead: end the literal with a built-in theme, or set `palette`.
  Before:
  ```rust
  use ponko::ui::UiTheme;
  let theme = UiTheme {
      text: Color::YELLOW,
      text_size: 14.0,
      // ... every other field of 0.2.0
  };
  ```
  After:
  ```rust
  use ponko::ui::UiTheme;
  let theme = UiTheme {
      text: Color::YELLOW,
      text_size: 14.0,
      ..UiTheme::dark()
  };
  # let _ = theme;
  ```
