//! The table: rows of any length under a header of columns, for the long
//! lists of things with numbers that management, strategy and simulation
//! games show (units, routes, cities, accounts).
//!
//! A table is a node with two children: a header row of one button per
//! column, and a [list](Ui::list) of rows. The list keeps nodes only for
//! the rows on screen and gives them the items scrolled into view, so a
//! table of 100,000 rows has the nodes of a table of twenty-five; the
//! table gives each row node a cell per column. The header stays where it
//! is while the rows scroll.
//!
//! The table owns no data: the game says how many rows there are
//! ([`Ui::set_table_len`]) and fills the cells shown
//! ([`Ui::table_shown`], [`Ui::table_cell`]). Clicking a header sorts by
//! that column: the table queues [`UiEvent::Sorted`] and shows the arrow;
//! the game sorts its rows and fills the cells again.
//!
//! The header and every row lay their columns out by the same widths and
//! shares in the same room (the header leaves out what the rows' scroll bar
//! takes), so the cells line up under their headers.

use super::UiRole;
use super::build::{UiBuilder, UiLayout};
use super::retained::{Drag, Ui, UiEvent, UiId, UiInput, UiWidget};
use super::still::Sought;
use crate::color::Color;
use crate::text::TextAlign;
use std::sync::Arc;
use taffy::prelude::*;

/// Which way a table is sorted by a column ([`UiEvent::Sorted`]).
/// ```
/// use ponko::ui::UiSortDirection;
/// assert_eq!(UiSortDirection::Ascending.reversed(), UiSortDirection::Descending);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiSortDirection {
    /// Smallest first: A to Z, 0 to 9.
    Ascending,
    /// Largest first.
    Descending,
}

impl UiSortDirection {
    /// The other direction.
    /// ```
    /// use ponko::ui::UiSortDirection;
    /// assert_eq!(UiSortDirection::Descending.reversed(), UiSortDirection::Ascending);
    /// ```
    #[must_use]
    pub fn reversed(self) -> Self {
        match self {
            Self::Ascending => Self::Descending,
            Self::Descending => Self::Ascending,
        }
    }
}

/// One column of a [table](Ui::table): its header's title, how wide it is,
/// how its cells align, and whether the player sorts by it and resizes it.
/// ```
/// use ponko::text::TextAlign;
/// use ponko::ui::UiColumn;
/// let name = UiColumn::new("Name").with_flex(1.0);
/// let profit = UiColumn::new("Profit").with_width(90.0).with_align(TextAlign::End);
/// assert_eq!(profit.width, 90.0);
/// assert!(name.sortable && name.resizable);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct UiColumn {
    /// The header's text; [`Ui::table_header`] gives the header node, to
    /// give it a string table key instead.
    pub title: String,
    /// Its width in UI units, when [`flex`](Self::flex) is 0. Default 100.
    pub width: f32,
    /// A share of the width the fixed columns leave: two columns of flex
    /// 1 and 2 take a third and two thirds of it. 0 (the default): fixed
    /// at [`width`](Self::width).
    pub flex: f32,
    /// The narrowest it gets, by flex or by dragging, in UI units. Default 24.
    pub min_width: f32,
    /// Where its cells' and its header's text sits: `Start` (the default)
    /// at the reading start, `End` for numbers. A right-to-left table
    /// ([`Ui::localize`]) mirrors it.
    pub align: TextAlign,
    /// Clicking its header sorts by it ([`UiEvent::Sorted`]). Default true.
    /// A header that doesn't sort is a plain button: clicking it queues
    /// [`UiEvent::Clicked`] for it.
    pub sortable: bool,
    /// Dragging its header's trailing edge resizes it. Default true.
    pub resizable: bool,
}

impl Default for UiColumn {
    fn default() -> Self {
        Self {
            title: String::new(),
            width: 100.0,
            flex: 0.0,
            min_width: 24.0,
            align: TextAlign::Start,
            sortable: true,
            resizable: true,
        }
    }
}

impl UiColumn {
    /// A column titled `title`, 100 units wide, sortable and resizable.
    /// ```
    /// assert_eq!(ponko::ui::UiColumn::new("City").title, "City");
    /// ```
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }
    /// Sets [`width`](Self::width), fixed: its flex goes back to 0.
    /// ```
    /// let c = ponko::ui::UiColumn::new("Gold").with_flex(1.0).with_width(80.0);
    /// assert_eq!((c.width, c.flex), (80.0, 0.0));
    /// ```
    #[must_use]
    pub fn with_width(mut self, width: f32) -> Self {
        self.width = width;
        self.flex = 0.0;
        self
    }
    /// Sets [`flex`](Self::flex).
    /// ```
    /// assert_eq!(ponko::ui::UiColumn::new("Name").with_flex(2.0).flex, 2.0);
    /// ```
    #[must_use]
    pub fn with_flex(mut self, flex: f32) -> Self {
        self.flex = flex;
        self
    }
    /// Sets [`min_width`](Self::min_width).
    /// ```
    /// assert_eq!(ponko::ui::UiColumn::new("Name").with_min_width(60.0).min_width, 60.0);
    /// ```
    #[must_use]
    pub fn with_min_width(mut self, min_width: f32) -> Self {
        self.min_width = min_width;
        self
    }
    /// Sets [`align`](Self::align).
    /// ```
    /// use ponko::text::TextAlign;
    /// assert_eq!(ponko::ui::UiColumn::new("Gold").with_align(TextAlign::End).align, TextAlign::End);
    /// ```
    #[must_use]
    pub fn with_align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self
    }
    /// Sets [`sortable`](Self::sortable).
    /// ```
    /// assert!(!ponko::ui::UiColumn::new("Icon").with_sortable(false).sortable);
    /// ```
    #[must_use]
    pub fn with_sortable(mut self, sortable: bool) -> Self {
        self.sortable = sortable;
        self
    }
    /// Sets [`resizable`](Self::resizable).
    /// ```
    /// assert!(!ponko::ui::UiColumn::new("Icon").with_resizable(false).resizable);
    /// ```
    #[must_use]
    pub fn with_resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }
    fn room(&self) -> Room {
        let min = finite_or(self.min_width, 0.0).max(0.0);
        Room {
            min,
            width: finite_or(self.width, 100.0).max(min),
            share: if self.flex.is_finite() { self.flex.max(0.0) } else { 0.0 },
        }
    }
}

/// The room a column takes: its own width, or a share of what those leave.
#[derive(Clone, Copy)]
struct Room {
    min: f32,
    width: f32,
    share: f32,
}

impl Room {
    /// Gives it to the column's header or one of its cells. Never how wide
    /// that was: a table that is as wide as its rows would creep from frame
    /// to frame.
    fn put(self, s: &mut Style) {
        if self.share > 0.0 {
            s.size.width = auto();
            s.flex_basis = length(0.0);
            // Shares that add up to less than one would leave room.
            s.flex_grow = self.share * 1000.0;
        } else {
            s.size.width = length(self.width);
            s.flex_basis = auto();
            s.flex_grow = 0.0;
        }
        s.flex_shrink = 0.0;
        s.min_size.width = length(self.min);
        s.size.height = percent(1.0);
    }
}

/// How a [table](Ui::table) looks and chooses rows.
/// ```
/// use ponko::ui::UiTableOptions;
/// let options = UiTableOptions::default().with_row_height(20.0).with_multi_select(true);
/// assert!(options.zebra && options.multi_select);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiTableOptions {
    /// Each row's height, in UI units. Default 24.
    pub row_height: f32,
    /// The header's height, in UI units. Default 28.
    pub header_height: f32,
    /// Every other row is shaded a little (from the theme's text color over
    /// its panel), to follow a row across. Default true.
    pub zebra: bool,
    /// Shift with a click or the arrows chooses every row from the last one
    /// chosen ([`Ui::table_selection`]). Default false: one row.
    pub multi_select: bool,
}

impl Default for UiTableOptions {
    fn default() -> Self {
        Self {
            row_height: 24.0,
            header_height: 28.0,
            zebra: true,
            multi_select: false,
        }
    }
}

impl UiTableOptions {
    /// Sets [`row_height`](Self::row_height).
    /// ```
    /// assert_eq!(ponko::ui::UiTableOptions::default().with_row_height(30.0).row_height, 30.0);
    /// ```
    #[must_use]
    pub fn with_row_height(mut self, row_height: f32) -> Self {
        self.row_height = row_height;
        self
    }
    /// Sets [`header_height`](Self::header_height).
    /// ```
    /// assert_eq!(ponko::ui::UiTableOptions::default().with_header_height(32.0).header_height, 32.0);
    /// ```
    #[must_use]
    pub fn with_header_height(mut self, header_height: f32) -> Self {
        self.header_height = header_height;
        self
    }
    /// Sets [`zebra`](Self::zebra).
    /// ```
    /// assert!(!ponko::ui::UiTableOptions::default().with_zebra(false).zebra);
    /// ```
    #[must_use]
    pub fn with_zebra(mut self, zebra: bool) -> Self {
        self.zebra = zebra;
        self
    }
    /// Sets [`multi_select`](Self::multi_select).
    /// ```
    /// assert!(ponko::ui::UiTableOptions::default().with_multi_select(true).multi_select);
    /// ```
    #[must_use]
    pub fn with_multi_select(mut self, multi_select: bool) -> Self {
        self.multi_select = multi_select;
        self
    }
}

/// What makes a column's cell content ([`Ui::set_table_cells`]).
type CellMaker = Arc<dyn Fn(&mut Ui, UiId) -> UiId + Send + Sync>;

/// One row node of the table's list, with what the table put in it.
#[derive(Debug)]
struct RowCells {
    row: UiId,
    /// The row's one child: the cells side by side.
    strip: UiId,
    /// One per column.
    cells: Vec<UiId>,
    /// What [`Ui::table_cell`] gives: a cell, or what its column's maker made.
    contents: Vec<UiId>,
}

/// What a table keeps on its node.
#[derive(Default)]
pub(crate) struct TableState {
    columns: Vec<UiColumn>,
    options: UiTableOptions,
    /// The header row and its buttons, one per column.
    header: Option<UiId>,
    headers: Vec<UiId>,
    /// The list of rows.
    body: Option<UiId>,
    rows: Vec<RowCells>,
    makers: Vec<Option<CellMaker>>,
    sort: Option<(usize, UiSortDirection)>,
    /// The row last chosen (the list's choice), where a Shift range starts,
    /// and the rows chosen.
    cursor: Option<usize>,
    anchor: Option<usize>,
    range: Option<(usize, usize)>,
    /// A row was clicked this frame, the chosen one too.
    clicked: bool,
}

impl std::fmt::Debug for TableState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TableState")
            .field("columns", &self.columns)
            .field("rows", &self.rows.len())
            .field("sort", &self.sort)
            .field("range", &self.range)
            .finish_non_exhaustive()
    }
}

fn finite_or(v: f32, or: f32) -> f32 {
    if v.is_finite() { v } else { or }
}

/// Where a cell's text sits for a column aligned `align`, mirrored in a
/// right-to-left table.
fn cell_align(align: TextAlign, rtl: bool) -> TextAlign {
    match (align, rtl) {
        (TextAlign::Start, true) => TextAlign::End,
        (TextAlign::End, true) => TextAlign::Start,
        (a, _) => a,
    }
}

/// How wide the strip at a column's trailing edge that resizes it is, in
/// UI units.
const EDGE: f32 = 6.0;
/// The rows' scroll bar, in UI units (as the list draws it).
const BAR: f32 = 12.0;

impl UiBuilder<'_> {
    /// A table's row height, header height, zebra rows and multiple choice
    /// ([`Ui::set_table_options`]).
    /// ```
    /// use ponko::ui::{Ui, UiColumn, UiTableOptions};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let options = UiTableOptions::default().with_row_height(20.0);
    /// let table = ui.table(root, [UiColumn::new("Name")]).table_options(options).id();
    /// assert_eq!(ui.table_options(table), Some(options));
    /// ```
    pub fn table_options(self, options: UiTableOptions) -> Self {
        self.ui.set_table_options(self.id, options);
        self
    }
}

impl Ui {
    fn table_state(&self, table: UiId) -> Option<&TableState> {
        self.extra(table)?.table.as_deref()
    }
    fn table_state_mut(&mut self, table: UiId) -> Option<&mut TableState> {
        if self.widget(table) != Some(UiWidget::Table) {
            return None;
        }
        Some(self.extra_mut(table)?.table.get_or_insert_with(Default::default))
    }

    /// Add a table: a header of `columns` over rows of any length that
    /// scroll under it. Only the rows on screen are nodes, each with a cell
    /// per column. Say how many rows there are with
    /// [`Ui::set_table_len`], and fill the cells shown
    /// ([`Ui::table_shown`], [`Ui::table_cell`]) after
    /// [`UiEvent::RowsShown`] for the table, or every frame.
    ///
    /// Clicking a header (or confirming it) sorts by its column: the table
    /// queues [`UiEvent::Sorted`] and the game sorts its rows. Clicking a
    /// row, or the arrows while the rows have focus, chooses it
    /// ([`UiEvent::Changed`] for the table, [`Ui::selected`]); confirm
    /// queues [`UiEvent::Submitted`]. Dragging a header's trailing edge
    /// resizes its column.
    ///
    /// Its height works as a [list](Ui::list)'s: given, what the siblings
    /// leave, or the header and eight rows.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::text::TextAlign;
    /// use ponko::ui::{Ui, UiColumn, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let cities = ui
    ///     .table(root, [
    ///         UiColumn::new("City").with_flex(1.0),
    ///         UiColumn::new("People").with_width(90.0).with_align(TextAlign::End),
    ///     ])
    ///     .layout(UiLayout::fixed(300.0, 268.0))
    ///     .id();
    /// ui.set_table_len(cities, 100_000);
    /// ui.push_modeless(root);
    /// ui.layout(vec2(320.0, 300.0));
    /// // A 28-unit header and 240 units of 24-unit rows: 10 rows, and one
    /// // scrolling in.
    /// assert_eq!(ui.table_shown(cities), 0..11);
    /// for row in ui.table_shown(cities) {
    ///     let cell = ui.table_cell(cities, row, 0).unwrap();
    ///     ui.set_text(cell, format_args!("City {row}"));
    /// }
    /// ```
    pub fn table(&mut self, parent: UiId, columns: impl IntoIterator<Item = UiColumn>) -> UiBuilder<'_> {
        let builder = self.build(parent, UiWidget::Table);
        let (ui, table) = (builder.ui, builder.id);
        // The header is drawn on the table.
        let header = ui.add_bare(table, UiLayout::auto());
        let body = ui.add_child(table, UiWidget::List, UiLayout::auto());
        ui.set_clip_children(header, true);
        ui.with_table_extra(header, |e| {
            e.owner = Some(table);
            e.role = Some(UiRole::TableRow);
        });
        ui.with_table_extra(body, |e| {
            e.owner = Some(table);
            e.role = Some(UiRole::Table);
            e.list.columns = 1;
            e.list.row_height = UiTableOptions::default().row_height;
        });
        if let Some(p) = ui.paint_mut(body) {
            // The rows are drawn on the table's panel, under the header.
            p.background = Color::TRANSPARENT;
            p.border_width = 0.0;
        }
        if let Some(state) = ui.table_state_mut(table) {
            state.header = Some(header);
            state.body = Some(body);
        }
        ui.set_table_columns(table, columns);
        UiBuilder { ui, id: table }
    }

    fn with_table_extra(&mut self, id: UiId, f: impl FnOnce(&mut super::widgets::Extra)) {
        if let Some(e) = self.extra_mut(id) {
            f(e);
        }
    }

    /// Replace a table's columns. Headers are made or removed to match, and
    /// each shown row gets its cells again (a column's cell maker,
    /// [`Ui::set_table_cells`], stays with its index). The sort is kept if
    /// its column still exists.
    /// ```
    /// use ponko::ui::{Ui, UiColumn};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).id();
    /// ui.set_table_columns(table, [UiColumn::new("Name"), UiColumn::new("Gold")]);
    /// assert_eq!(ui.table_columns(table).map(|c| c.len()), Some(2));
    /// ```
    pub fn set_table_columns(&mut self, table: UiId, columns: impl IntoIterator<Item = UiColumn>) {
        let Some(state) = self.table_state_mut(table) else {
            return;
        };
        state.columns.clear();
        state.columns.extend(columns);
        let count = state.columns.len();
        state.makers.resize(count, None);
        if state.sort.is_some_and(|(c, _)| c >= count) {
            state.sort = None;
        }
        // Rows get their cells again at the next layout.
        let rows = std::mem::take(&mut state.rows);
        let headers = std::mem::take(&mut state.headers);
        let header = state.header;
        for r in rows {
            self.remove(r.strip);
        }
        for h in headers {
            self.remove(h);
        }
        let Some(header) = header else { return };
        for c in 0..count {
            let title = self
                .table_state(table)
                .map(|s| s.columns[c].title.clone())
                .unwrap_or_default();
            let button = self.add_child(header, UiWidget::Button, UiLayout::auto());
            self.set_text(button, title);
            self.with_table_extra(button, |e| {
                e.owner = Some(table);
                e.index = c;
                e.role = Some(UiRole::ColumnHeader);
            });
            if let Some(p) = self.paint_mut(button) {
                p.border_width = 0.0;
            }
            if let Some(state) = self.table_state_mut(table) {
                state.headers.push(button);
            }
        }
    }

    /// A table's columns, as they are now (a resized column has its new
    /// width, fixed).
    /// ```
    /// use ponko::ui::{Ui, UiColumn};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).id();
    /// assert_eq!(ui.table_columns(table).unwrap()[0].title, "Name");
    /// ```
    pub fn table_columns(&self, table: UiId) -> Option<&[UiColumn]> {
        Some(&self.table_state(table)?.columns)
    }

    /// The width column `column` was laid out at, in UI units.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiColumn, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let table = ui
    ///     .table(root, [UiColumn::new("Name").with_flex(1.0), UiColumn::new("Gold").with_width(60.0)])
    ///     .layout(UiLayout::fixed(300.0, 200.0))
    ///     .id();
    /// ui.push_modeless(root);
    /// ui.layout(vec2(400.0, 300.0));
    /// assert_eq!(ui.table_column_width(table, 0), Some(240.0));
    /// assert_eq!(ui.table_column_width(table, 1), Some(60.0));
    /// ```
    pub fn table_column_width(&self, table: UiId, column: usize) -> Option<f32> {
        let header = *self.table_state(table)?.headers.get(column)?;
        Some(self.rect(header)?.size().x / self.scale())
    }

    /// Set a table's options ([`UiTableOptions`]).
    /// ```
    /// use ponko::ui::{Ui, UiColumn, UiTableOptions};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).id();
    /// ui.set_table_options(table, UiTableOptions::default().with_zebra(false));
    /// assert!(!ui.table_options(table).unwrap().zebra);
    /// ```
    pub fn set_table_options(&mut self, table: UiId, options: UiTableOptions) {
        let Some(state) = self.table_state_mut(table) else {
            return;
        };
        state.options = options;
        let body = state.body;
        let height = finite_or(options.row_height, 24.0).max(1.0);
        if let Some(body) = body {
            self.with_table_extra(body, |e| {
                if e.list.row_height != height {
                    e.list.row_height = height;
                    e.list.shown = usize::MAX;
                }
            });
        }
    }

    /// A table's options.
    /// ```
    /// use ponko::ui::{Ui, UiColumn, UiTableOptions};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).id();
    /// assert_eq!(ui.table_options(table), Some(UiTableOptions::default()));
    /// ```
    pub fn table_options(&self, table: UiId) -> Option<UiTableOptions> {
        Some(self.table_state(table)?.options)
    }

    /// Set how many rows a table has. A choice past the end is dropped.
    /// ```
    /// use ponko::ui::{Ui, UiColumn};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).id();
    /// ui.set_table_len(table, 100_000);
    /// assert_eq!(ui.table_len(table), Some(100_000));
    /// ```
    pub fn set_table_len(&mut self, table: UiId, len: usize) {
        let Some(body) = self.table_body(table) else { return };
        if self.list_len(body) == Some(len) {
            return;
        }
        self.set_list_len(body, len);
        let Some(state) = self.table_state_mut(table) else {
            return;
        };
        if state.range.is_some_and(|(_, last)| last >= len) {
            state.range = None;
            state.cursor = None;
            state.anchor = None;
        }
        let cursor = state.cursor;
        self.with_table_extra(table, |e| e.selected = cursor);
    }

    /// How many rows a table has.
    /// ```
    /// use ponko::ui::{Ui, UiColumn};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).id();
    /// assert_eq!(ui.table_len(table), Some(0));
    /// ```
    pub fn table_len(&self, table: UiId) -> Option<usize> {
        self.list_len(self.table_body(table)?)
    }

    /// The node holding a table's rows: it scrolls, takes the focus (give
    /// it with [`Ui::set_focus`]) and draws the scroll bar.
    /// ```
    /// use ponko::ui::{Ui, UiColumn, UiWidget};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).id();
    /// assert_eq!(ui.widget(ui.table_body(table).unwrap()), Some(UiWidget::List));
    /// ```
    pub fn table_body(&self, table: UiId) -> Option<UiId> {
        self.table_state(table)?.body
    }

    /// Column `column`'s header button: give it a string table key
    /// ([`Ui::set_text_key`]) or a tooltip, or focus it.
    /// ```
    /// use ponko::ui::{Ui, UiColumn};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).id();
    /// let name = ui.table_header(table, 0).unwrap();
    /// assert_eq!(ui.text(name), Some("Name"));
    /// ```
    pub fn table_header(&self, table: UiId, column: usize) -> Option<UiId> {
        self.table_state(table)?.headers.get(column).copied()
    }

    /// The rows a table shows now, as of its last layout (one past the last
    /// on screen: the row scrolling in). Fill their cells from here.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiColumn, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).layout(UiLayout::fixed(200.0, 100.0)).id();
    /// ui.set_table_len(table, 3);
    /// ui.push_modeless(root);
    /// ui.layout(vec2(320.0, 240.0));
    /// assert_eq!(ui.table_shown(table), 0..3);
    /// ```
    pub fn table_shown(&self, table: UiId) -> std::ops::Range<usize> {
        let Some(e) = self.table_body(table).and_then(|b| self.extra(b)) else {
            return 0..0;
        };
        if e.list.shown == usize::MAX {
            return 0..0;
        }
        e.list.first..e.list.first + e.list.shown
    }

    /// The node showing row `row`'s cell in column `column`: a label to
    /// give text, or what the column's cell maker made
    /// ([`Ui::set_table_cells`]). `None` for a row not shown
    /// ([`Ui::table_shown`]).
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiColumn, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).layout(UiLayout::fixed(200.0, 100.0)).id();
    /// ui.set_table_len(table, 1000);
    /// ui.push_modeless(root);
    /// ui.layout(vec2(320.0, 240.0));
    /// assert!(ui.table_cell(table, 1, 0).is_some());
    /// assert!(ui.table_cell(table, 999, 0).is_none()); // not on screen
    /// ```
    pub fn table_cell(&self, table: UiId, row: usize, column: usize) -> Option<UiId> {
        let state = self.table_state(table)?;
        let r = state.rows.iter().find(|r| self.list_item(r.row) == Some(row))?;
        r.contents.get(column).copied()
    }

    /// The row a table's cell (or anything inside it) shows, `None` for a
    /// node outside the table's rows. For a button in a cell: which row
    /// was its click for.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiColumn, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).layout(UiLayout::fixed(200.0, 100.0)).id();
    /// ui.set_table_len(table, 10);
    /// ui.push_modeless(root);
    /// ui.layout(vec2(320.0, 240.0));
    /// let cell = ui.table_cell(table, 2, 0).unwrap();
    /// assert_eq!(ui.table_row_of(cell), Some(2));
    /// ```
    pub fn table_row_of(&self, node: UiId) -> Option<usize> {
        let mut at = Some(node);
        while let Some(id) = at {
            if self.widget(id) == Some(UiWidget::ListItem) {
                return self.list_item(id);
            }
            at = self.parent(id);
        }
        None
    }

    /// Give every cell of column `column` content of its own: `make` is
    /// called once for each cell node, now and for the rows the table makes
    /// later, with the cell, and returns the node [`Ui::table_cell`] gives
    /// for it. Use it for a bar, an icon or a button in a cell. Cells are
    /// reused for other rows as the table scrolls: fill what `make` made
    /// from the row each time.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiColumn, UiLayout, UiWidget};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let table = ui.table(root, [UiColumn::new("Name"), UiColumn::new("Load")]).layout(UiLayout::fixed(300.0, 100.0)).id();
    /// ui.set_table_cells(table, 1, |ui, cell| ui.progress_bar(cell).layout(UiLayout::fill()).id());
    /// ui.set_table_len(table, 50);
    /// ui.push_modeless(root);
    /// ui.layout(vec2(320.0, 240.0));
    /// let bar = ui.table_cell(table, 0, 1).unwrap();
    /// assert_eq!(ui.widget(bar), Some(UiWidget::Progress));
    /// ui.set_value(bar, 0.75);
    /// ```
    pub fn set_table_cells(
        &mut self,
        table: UiId,
        column: usize,
        make: impl Fn(&mut Ui, UiId) -> UiId + Send + Sync + 'static,
    ) {
        let make: CellMaker = Arc::new(make);
        let Some(state) = self.table_state_mut(table) else {
            return;
        };
        let Some(slot) = state.makers.get_mut(column) else {
            return;
        };
        *slot = Some(make.clone());
        let rows = state.rows.len();
        for r in 0..rows {
            let Some(cell) = self.table_state(table).map(|s| s.rows[r].cells[column]) else {
                return;
            };
            // What an earlier maker put there goes.
            while let Some(&old) = self.node(cell).and_then(|n| n.children.last()) {
                self.remove(old);
            }
            let content = make(self, cell);
            if let Some(state) = self.table_state_mut(table) {
                state.rows[r].contents[column] = content;
            }
        }
    }

    /// The column a table is sorted by and which way, as the player last
    /// chose or [`Ui::set_table_sort`] set; `None`: unsorted.
    /// ```
    /// use ponko::ui::{Ui, UiColumn, UiSortDirection};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).id();
    /// assert_eq!(ui.table_sort(table), None);
    /// ui.set_table_sort(table, Some((0, UiSortDirection::Descending)));
    /// assert_eq!(ui.table_sort(table), Some((0, UiSortDirection::Descending)));
    /// ```
    pub fn table_sort(&self, table: UiId) -> Option<(usize, UiSortDirection)> {
        self.table_state(table)?.sort
    }

    /// Show a table as sorted by a column (its header's arrow), or
    /// unsorted. Queues no event.
    /// ```
    /// use ponko::ui::{Ui, UiColumn, UiSortDirection};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).id();
    /// ui.set_table_sort(table, Some((0, UiSortDirection::Ascending)));
    /// ui.set_table_sort(table, Some((5, UiSortDirection::Ascending))); // no such column
    /// assert_eq!(ui.table_sort(table), None);
    /// ```
    pub fn set_table_sort(&mut self, table: UiId, sort: Option<(usize, UiSortDirection)>) {
        let Some(state) = self.table_state_mut(table) else {
            return;
        };
        state.sort = sort.filter(|&(c, _)| c < state.columns.len());
    }

    /// The rows chosen: the one chosen ([`Ui::selected`]) or, with
    /// [`UiTableOptions::multi_select`], every row from where a Shift
    /// choice started to it. Empty when none is.
    /// ```
    /// use ponko::ui::{Ui, UiColumn};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).id();
    /// ui.set_table_len(table, 10);
    /// ui.set_table_selection(table, 2..5);
    /// assert_eq!(ui.table_selection(table), 2..5);
    /// assert_eq!(ui.selected(table), Some(4));
    /// ```
    pub fn table_selection(&self, table: UiId) -> std::ops::Range<usize> {
        match self.table_state(table).and_then(|s| s.range) {
            Some((first, last)) => first..last + 1,
            None => 0..0,
        }
    }

    /// Choose rows `rows` (empty: none); the last one is the row chosen
    /// ([`Ui::selected`]), and a Shift choice extends from the first.
    /// Queues no event.
    /// ```
    /// use ponko::ui::{Ui, UiColumn};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).id();
    /// ui.set_table_len(table, 10);
    /// ui.set_table_selection(table, 0..0);
    /// assert_eq!(ui.selected(table), None);
    /// ```
    pub fn set_table_selection(&mut self, table: UiId, rows: std::ops::Range<usize>) {
        let len = self.table_len(table).unwrap_or(0);
        let end = rows.end.min(len);
        if rows.start >= end {
            self.select_table_row(table, None);
            return;
        }
        self.select_table_row(table, Some(end - 1));
        if let Some(state) = self.table_state_mut(table) {
            state.anchor = Some(rows.start);
            state.range = Some((rows.start, end - 1));
        }
    }

    /// Chooses row `index` of `table` (`Ui::set_selected`); true if the
    /// choice changed.
    pub(super) fn select_table_row(&mut self, table: UiId, index: Option<usize>) -> bool {
        let Some(body) = self.table_body(table) else {
            return false;
        };
        let before = self.selected(body);
        self.set_selected(body, index);
        let now = self.selected(body);
        if let Some(state) = self.table_state_mut(table) {
            state.cursor = now;
            state.anchor = now;
            state.range = now.map(|i| (i, i));
        }
        self.with_table_extra(table, |e| e.selected = now);
        before != now
    }

    /// Scroll a table so row `row` is on screen.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiColumn, UiLayout};
    /// let mut ui = Ui::default();
    /// let root = ui.root().layout(UiLayout::fill()).id();
    /// let table = ui.table(root, [UiColumn::new("Name")]).layout(UiLayout::fixed(200.0, 128.0)).id();
    /// ui.set_table_len(table, 100_000);
    /// ui.push_modeless(root);
    /// ui.layout(vec2(320.0, 240.0));
    /// ui.scroll_to_row(table, 50_000);
    /// ui.layout(vec2(320.0, 240.0));
    /// assert!(ui.table_shown(table).contains(&50_000));
    /// ```
    pub fn scroll_to_row(&mut self, table: UiId, row: usize) {
        if let Some(body) = self.table_body(table) {
            self.scroll_to_item(body, row);
        }
    }

    // ---- input --------------------------------------------------------------

    /// A press on `id`: a drag of a column's edge if it is a resizable
    /// column's header, pressed by its trailing edge.
    pub(super) fn table_edge_press(&self, id: UiId, pointer: glam::Vec2) -> Option<Drag> {
        let (table, column) = self.header_of(id)?;
        let state = self.table_state(table)?;
        if !state.columns.get(column)?.resizable {
            return None;
        }
        let r = self.rect(id)?;
        let edge = EDGE * self.scale();
        let rtl = self.locale.numbers.rtl;
        let near = if rtl {
            pointer.x <= r.min.x + edge
        } else {
            pointer.x >= r.max.x - edge
        };
        near.then(|| Drag::Column(table, column, pointer.x, r.size().x / self.scale()))
    }

    /// The table and column of a header button.
    fn header_of(&self, id: UiId) -> Option<(UiId, usize)> {
        let e = self.extra(id)?;
        let table = e.owner?;
        let state = self.table_state(table)?;
        (state.headers.get(e.index) == Some(&id)).then_some((table, e.index))
    }

    /// A column's edge dragged `dx` window units from where it was pressed,
    /// when the column was `width` units wide: the column is fixed at its
    /// new width.
    pub(super) fn drag_column(&mut self, table: UiId, column: usize, dx: f32, width: f32) {
        let scale = self.scale();
        let rtl = self.locale.numbers.rtl;
        let Some(state) = self.table_state_mut(table) else {
            return;
        };
        let Some(c) = state.columns.get_mut(column) else { return };
        let along = if rtl { -dx } else { dx };
        let new = (width + along / scale).max(finite_or(c.min_width, 0.0).max(0.0));
        c.width = new;
        c.flex = 0.0;
    }

    /// The end of each frame: a choice the list made becomes the table's
    /// (extended with Shift), and the events of the table's parts become
    /// the table's: a header's click sorts.
    pub(super) fn frame_tables(&mut self, input: &UiInput) {
        for i in 0..self.nodes.sought(Sought::Tables).len() {
            let table = self.nodes.sought(Sought::Tables)[i];
            let Some(body) = self.table_body(table) else { continue };
            let now = self.selected(body);
            if self.table_state(table).is_none_or(|s| s.cursor == now && !s.clicked) {
                continue;
            }
            let Some(state) = self.table_state_mut(table) else {
                continue;
            };
            state.clicked = false;
            let moved = state.cursor != now;
            let before = state.range;
            state.cursor = now;
            match (now, state.anchor) {
                (Some(i), Some(a)) if input.shift && state.options.multi_select => {
                    state.range = Some((a.min(i), a.max(i)));
                }
                (Some(i), _) => {
                    state.anchor = Some(i);
                    state.range = Some((i, i));
                }
                (None, _) => {
                    state.anchor = None;
                    state.range = None;
                }
            }
            // The list says when its row changes, not when a click on the
            // same row lets the others go.
            if !moved && state.range != before {
                self.events.push(UiEvent::Changed(table));
            }
            self.with_table_extra(table, |e| e.selected = now);
        }
        // The events of a table's parts become the table's.
        for i in 0..self.events.sent_now() {
            let Some(event) = self.events.now(i) else { continue };
            let translated = match event {
                UiEvent::Changed(id) | UiEvent::Submitted(id) | UiEvent::RowsShown(id) => {
                    match self.extra(id).and_then(|e| e.owner) {
                        Some(table)
                            if self.widget(id) == Some(UiWidget::List)
                                && self.widget(table) == Some(UiWidget::Table) =>
                        {
                            Some(match event {
                                UiEvent::Changed(_) => UiEvent::Changed(table),
                                UiEvent::Submitted(_) => UiEvent::Submitted(table),
                                _ => UiEvent::RowsShown(table),
                            })
                        }
                        _ => None,
                    }
                }
                UiEvent::Clicked(id) => self
                    .header_of(id)
                    .and_then(|(table, column)| self.sort_by(table, column)),
                _ => None,
            };
            if let Some(t) = translated {
                self.events.replace(i, t);
            }
        }
    }

    /// The player sorts `table` by `column`: ascending first, then the other
    /// way each time. `None` if the column doesn't sort.
    /// A row of `list` was clicked: if it is a table's, only that row stays
    /// chosen, or the range up to it ([`frame_tables`](Self::frame_tables)).
    pub(super) fn table_row_clicked(&mut self, list: UiId) {
        if let Some(table) = self.extra(list).and_then(|e| e.owner)
            && let Some(state) = self.table_state_mut(table)
        {
            state.clicked = true;
        }
    }

    fn sort_by(&mut self, table: UiId, column: usize) -> Option<UiEvent> {
        let state = self.table_state_mut(table)?;
        if !state.columns.get(column)?.sortable {
            return None;
        }
        let direction = match state.sort {
            Some((c, d)) if c == column => d.reversed(),
            _ => UiSortDirection::Ascending,
        };
        state.sort = Some((column, direction));
        Some(UiEvent::Sorted {
            table,
            column: column as u32,
            direction,
        })
    }

    // ---- layout -------------------------------------------------------------

    /// After the lists' layout: each table's parts get their places, its
    /// columns their widths and its rows their cells. True if anything
    /// moved, so layout runs again.
    pub(super) fn sync_tables(&mut self) -> bool {
        let mut moved = false;
        // Making a table's cells may add tables.
        let mut i = 0;
        while let Some(&table) = self.nodes.sought(Sought::Tables).get(i) {
            moved |= self.sync_table(table);
            i += 1;
        }
        moved
    }

    fn sync_table(&mut self, table: UiId) -> bool {
        let rtl = self.locale.numbers.rtl;
        let theme = *self.theme();
        let Some(state) = self.table_state(table) else {
            return false;
        };
        let (Some(header), Some(body)) = (state.header, state.body) else {
            return false;
        };
        let options = state.options;
        let mut moved = false;
        // The header on top, the rows filling the rest.
        moved |= self.restyle_data(table, |s| {
            // Whatever layout it was given, its header is above its rows.
            if s.display == Display::Grid {
                s.display = Display::Flex;
            }
            s.flex_direction = FlexDirection::Column;
            s.align_items = AlignItems::STRETCH;
            // Its siblings may squeeze it: the rows scroll.
            if s.min_size.height.is_auto() {
                s.min_size.height = length(0.0);
            }
        });
        let head = finite_or(options.header_height, 28.0).max(0.0);
        let Some(b) = self.node(body) else { return moved };
        let bar = if b.max_scroll.y > 0.0 { BAR } else { 0.0 };
        moved |= self.restyle_data(header, |s| {
            s.direction = taffy::Direction::Ltr;
            s.flex_direction = if rtl {
                FlexDirection::RowReverse
            } else {
                FlexDirection::Row
            };
            s.size = Size {
                width: auto(),
                height: length(head),
            };
            s.flex_shrink = 0.0;
            // Over the rows' scroll bar: nothing.
            s.padding.right = length(bar);
            s.padding.left = length(0.0);
        });
        moved |= self.restyle_data(body, |s| {
            s.flex_grow = 1.0;
            s.flex_shrink = 1.0;
            s.flex_basis = length(0.0);
            s.min_size = Size::length(0.0);
        });
        let Some(state) = self.table_state(table) else {
            return moved;
        };
        let count = state.columns.len();
        let sort = state.sort;
        // Headers: as wide as their columns, their text where the cells'
        // is. The sorted one's code goes in its value: drawn with an arrow.
        for c in 0..count {
            let Some(state) = self.table_state(table) else { break };
            let (button, column) = (state.headers[c], &state.columns[c]);
            let (room, align) = (column.room(), cell_align(column.align, rtl));
            moved |= self.restyle_data(button, |s| room.put(s));
            self.repaint(button, |p| p.align = align);
            let code = match sort {
                Some((s, UiSortDirection::Ascending)) if s == c => 1.0,
                Some((s, UiSortDirection::Descending)) if s == c => 2.0,
                _ => 0.0,
            };
            self.nodes.set(button, |n| &mut n.value, code);
        }
        // New row nodes from the list get their cells.
        let parts = self.extra(body).map_or(0, |e| e.parts.len());
        let have = self.table_state(table).map_or(0, |s| s.rows.len());
        for p in 0..parts {
            if have == parts {
                break;
            }
            let Some(row) = self.extra(body).map(|e| e.parts[p]) else {
                break;
            };
            // Rows with keys change places, so the new ones aren't always last.
            if self
                .table_state(table)
                .is_none_or(|s| s.rows.iter().any(|r| r.row == row))
            {
                continue;
            }
            self.with_table_extra(row, |e| e.role = Some(UiRole::TableRow));
            let strip = self.add_bare(row, UiLayout::auto());
            self.set_pointer_events(strip, false);
            let mut cells = Vec::with_capacity(count);
            for _ in 0..count {
                let cell = self.add_child(strip, UiWidget::Label, UiLayout::auto());
                self.set_pointer_events(cell, false);
                self.set_label_vertical_center(cell, true);
                self.with_table_extra(cell, |e| e.role = Some(UiRole::TableCell));
                cells.push(cell);
            }
            let mut contents = cells.clone();
            for (c, content) in contents.iter_mut().enumerate() {
                if let Some(make) = self.table_state(table).and_then(|s| s.makers[c].clone()) {
                    *content = make(self, cells[c]);
                }
            }
            if let Some(state) = self.table_state_mut(table) {
                state.rows.push(RowCells {
                    row,
                    strip,
                    cells,
                    contents,
                });
            }
            moved = true;
        }
        // Each row: its cells as wide as their columns, shaded by its row's
        // parity and choice.
        let padding = theme.spacing * 0.5;
        let zebra = mix(theme.panel, theme.text, 0.06);
        let chosen = Color::rgba(theme.accent.r, theme.accent.g, theme.accent.b, 0.35);
        let rows = self.table_state(table).map_or(0, |s| s.rows.len());
        for r in 0..rows {
            let Some(state) = self.table_state(table) else { break };
            let (row, strip) = (state.rows[r].row, state.rows[r].strip);
            let range = state.range;
            let item = self.list_item(row);
            moved |= self.restyle_data(strip, |s| {
                s.direction = taffy::Direction::Ltr;
                s.flex_direction = if rtl {
                    FlexDirection::RowReverse
                } else {
                    FlexDirection::Row
                };
                s.size = Size {
                    width: percent(1.0),
                    height: percent(1.0),
                };
            });
            for c in 0..count {
                let Some(state) = self.table_state(table) else { break };
                let (cell, column) = (state.rows[r].cells[c], &state.columns[c]);
                let (room, align) = (column.room(), cell_align(column.align, rtl));
                moved |= self.restyle_data(cell, |s| {
                    room.put(s);
                    s.padding = taffy::Rect {
                        left: length(padding),
                        right: length(padding),
                        top: length(0.0),
                        bottom: length(0.0),
                    };
                    s.overflow = taffy::Point {
                        x: taffy::Overflow::Hidden,
                        y: taffy::Overflow::Hidden,
                    };
                });
                self.repaint(cell, |p| p.align = align);
            }
            // The list tints the row last chosen; the others of a range
            // are tinted here.
            let background = match item {
                Some(i) if range.is_some_and(|(a, b)| a <= i && i <= b) && Some(i) != self.selected(body) => chosen,
                Some(i) if options.zebra && i % 2 == 1 => zebra,
                _ => Color::TRANSPARENT,
            };
            self.repaint(row, |p| p.background = background);
        }
        moved
    }

    /// Changes node `id`'s Taffy style with `f`; true if that changed it.
    pub(super) fn restyle_data(&mut self, id: UiId, f: impl FnOnce(&mut Style)) -> bool {
        let Some(layout) = self.node(id).map(|n| n.layout) else {
            return false;
        };
        let Ok(style) = self.tree.style(layout) else {
            return false;
        };
        let mut changed = style.clone();
        f(&mut changed);
        if &changed == style {
            return false;
        }
        let _ = self.tree.set_style(layout, changed);
        true
    }

    /// What a column header draws besides its text: its sort arrow.
    pub(super) fn header_content(&self, id: UiId) -> Option<u64> {
        self.header_of(id)?;
        Some(self.node(id)?.value as u64 + 1)
    }
}

/// `b` over `a`, `t` of the way.
pub(super) fn mix(a: Color, b: Color, t: f32) -> Color {
    let m = |x: f32, y: f32| x + (y - x) * t;
    Color::rgba(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b), a.a.max(0.01))
}

impl crate::ctx::Ctx {
    /// A column header's sort arrow and the line at its trailing edge, in
    /// `content`; `text` is narrowed to leave room for the arrow.
    pub(super) fn draw_column_header(
        &mut self,
        ui: &Ui,
        id: UiId,
        content: crate::camera::Rect,
        text: &mut crate::camera::Rect,
        z: f32,
    ) {
        if ui.header_of(id).is_none() {
            return;
        }
        let Some(n) = ui.node(id) else { return };
        let scale = ui.scale();
        let rtl = ui.locale.numbers.rtl;
        let ink = n.paint.color;
        // The line between this column and the next.
        let r = n.rect;
        let x = if rtl { r.min.x } else { r.max.x - scale };
        let line = Color::rgba(ink.r, ink.g, ink.b, ink.a * 0.25);
        self.gfx.ui_fill(
            crate::camera::Rect::new(x, r.min.y + 4.0 * scale, scale, (r.size().y - 8.0 * scale).max(0.0)),
            line,
            z + 0.4,
        );
        let up = match n.value {
            1.0 => true,
            2.0 => false,
            _ => return,
        };
        // An arrow at the end the text leaves free: up for ascending.
        let (w, h) = (8.0 * scale, 6.0 * scale);
        let at_left = matches!(n.paint.align, TextAlign::End);
        let cx = if at_left {
            content.min.x + w * 0.5
        } else {
            content.max.x - w * 0.5
        };
        let top = content.center().y - h * 0.5;
        for step in 0..3 {
            let row = if up { step } else { 2 - step };
            let width = w * (row + 1) as f32 / 3.0;
            self.gfx.ui_fill(
                crate::camera::Rect::new(cx - width * 0.5, top + step as f32 * h / 3.0, width, h / 3.0),
                ink,
                z + 0.4,
            );
        }
        if at_left {
            text.min.x += w + 4.0 * scale;
        } else {
            text.max.x -= w + 4.0 * scale;
        }
    }
}
