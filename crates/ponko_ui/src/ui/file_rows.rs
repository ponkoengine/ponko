//! Lists whose rows are a UI file: [`Ui::fill`] keeps what every item shows,
//! and the rows on screen, each a copy of the file, show it.

use std::hash::{DefaultHasher, Hash, Hasher};

use serde_json::Value;

use super::file::Kind;
use super::file_tree::UiVar;
use super::retained::*;
use super::{UiDirection, UiLayout, UiPin};

/// One value of every item.
#[derive(Clone)]
struct Column {
    name: String,
    cells: Vec<Option<UiVar<'static>>>,
    /// The last row that set it, plus one.
    set: usize,
    /// It is there for a file that wants it: no word if none does.
    offered: bool,
}

/// A list in the rows: what every item's own one holds.
#[derive(Clone)]
struct Inner {
    name: String,
    of: Vec<Option<Items>>,
    /// The last row that filled it, plus one.
    set: usize,
}

/// What a list shows, item by item.
#[derive(Clone, Default)]
struct Items {
    columns: Vec<Column>,
    /// Which item each row is, if the game said: its place otherwise.
    keys: Vec<u64>,
    len: usize,
    inner: Vec<Inner>,
}

/// A list filled from the game.
#[doc(hidden)]
pub struct Filled {
    pub list: UiId,
    /// Where it is found again when its screen's file made it anew.
    screen: UiId,
    name: String,
    /// The file of a row.
    file: String,
    items: Items,
    /// The keys before the last `fill`, while the rows still show them.
    old_keys: Option<Vec<u64>>,
    changed: bool,
    /// What the rows were given last: the first item and how many.
    shown: (usize, usize),
    hosts: Vec<Host>,
    /// Says that there is nothing.
    empty: Option<UiId>,
    /// Where the focus goes once that row is there.
    go: Option<Go>,
}

#[derive(Clone, Copy)]
struct Go {
    item: usize,
    /// Which node of the row.
    control: usize,
    /// How far on to look if nothing in that row can be used.
    step: isize,
}

/// The copy of the file in one row.
#[derive(Clone, Copy)]
struct Host {
    row: UiId,
    root: UiId,
    /// The item it shows.
    who: Option<u64>,
}

/// One row of a list while [`Ui::fill`] fills it: gives the row's file its
/// values.
/// ```no_run
/// # use ponko::prelude::*;
/// # struct Item { id: u32, title: String, price: u32 }
/// # fn f(ctx: &mut Ctx, shop: ponko::ui::UiId, stock: &[Item]) {
/// ctx.ui.fill(shop, "goods", stock, |item, row| {
///     row.key(item.id);
///     row.set("title", &item.title);
///     row.set("price", item.price);
/// });
/// # }
/// ```
pub struct UiRow<'a> {
    list: &'a mut Items,
    row: usize,
    changed: &'a mut bool,
}

impl UiRow<'_> {
    /// Gives the row's file a value, as [`Ui::set`] does a screen's.
    pub fn set<'v>(&mut self, name: &str, value: impl Into<UiVar<'v>>) -> &mut Self {
        let value = value.into();
        let list = &mut *self.list;
        let column = match list.columns.iter().position(|c| c.name == name) {
            Some(at) => &mut list.columns[at],
            None => {
                list.columns.push(Column {
                    name: name.to_string(),
                    cells: Vec::new(),
                    set: 0,
                    offered: false,
                });
                list.columns.last_mut().expect("invariant: one was just pushed")
            }
        };
        if column.cells.len() <= self.row {
            column.cells.resize(self.row + 1, None);
        }
        column.set = self.row + 1;
        let cell = &mut column.cells[self.row];
        if cell.as_ref() != Some(&value) {
            *cell = Some(value.kept());
            *self.changed = true;
        }
        self
    }

    /// [`set`](Self::set) for what the row's file may well not show.
    #[doc(hidden)]
    pub fn offer<'v>(&mut self, name: &str, value: impl Into<UiVar<'v>>) -> &mut Self {
        self.set(name, value);
        if let Some(column) = self.list.columns.iter_mut().find(|c| c.name == name) {
            column.offered = true;
        }
        self
    }

    /// Fills list `name` of the row's file, as [`Ui::fill`] does a screen's:
    /// the quests of a day, the slots of a chest.
    /// [`Ui::action_rows`] says in which rows the player pressed something.
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # struct Day { name: String, quests: Vec<String> }
    /// # fn f(ctx: &mut Ctx, log: ponko::ui::UiId, days: &[Day]) {
    /// ctx.ui.fill(log, "days", days, |day, row| {
    ///     row.set("day", &day.name);
    ///     row.fill("quests", &day.quests, |quest, row| {
    ///         row.set("title", quest);
    ///     });
    /// });
    /// # }
    /// ```
    pub fn fill<T>(
        &mut self,
        name: &str,
        items: impl IntoIterator<Item = T>,
        row: impl FnMut(T, &mut UiRow<'_>),
    ) -> &mut Self {
        let list = &mut *self.list;
        let at = list.inner.iter().position(|inner| inner.name == name);
        let at = at.unwrap_or_else(|| {
            list.inner.push(Inner {
                name: name.to_string(),
                of: Vec::new(),
                set: 0,
            });
            list.inner.len() - 1
        });
        let inner = &mut list.inner[at];
        if inner.of.len() <= self.row {
            inner.of.resize(self.row + 1, None);
        }
        inner.set = self.row + 1;
        let own = &mut inner.of[self.row];
        *self.changed |= own.is_none();
        let own = own.get_or_insert_default();
        let old_keys = own.take(items, row, self.changed);
        *self.changed |= old_keys != own.keys;
        self
    }

    /// Says which item this is, by an id or a name that no other row has.
    /// When the items change their places, the focus and what moves go with
    /// them. Without one, a row is its place in the list.
    pub fn key(&mut self, key: impl Hash) -> &mut Self {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        if self.list.keys.len() == self.row {
            self.list.keys.push(hasher.finish());
        }
        self
    }
}

impl Items {
    fn as_json(&self, most: usize, json: &dyn Fn(&UiVar) -> Option<Value>) -> Value {
        let row = |item: usize| {
            let cell = |column: &Column| {
                let var = column.cells.get(item)?.as_ref()?;
                Some((column.name.clone(), json(var)?))
            };
            let list = |inner: &Inner| {
                let own = inner.of.get(item)?.as_ref()?;
                Some((inner.name.clone(), own.as_json(most, json)))
            };
            let cells = self.columns.iter().filter_map(cell);
            Value::Object(cells.chain(self.inner.iter().filter_map(list)).collect())
        };
        (0..self.len.min(most)).map(row).collect()
    }

    /// Takes in what `items` show now. Gives the keys they had before;
    /// `changed` is set if anything else is another.
    fn take<T>(
        &mut self,
        items: impl IntoIterator<Item = T>,
        mut row: impl FnMut(T, &mut UiRow<'_>),
        changed: &mut bool,
    ) -> Vec<u64> {
        let old_keys = std::mem::take(&mut self.keys);
        let old_len = self.len;
        self.keys.reserve(old_keys.len());
        let mut len = 0;
        for item in items {
            for column in &mut self.columns {
                column.set = 0;
            }
            for inner in &mut self.inner {
                inner.set = 0;
            }
            row(
                item,
                &mut UiRow {
                    list: self,
                    row: len,
                    changed,
                },
            );
            // What this row doesn't say is not what it said before.
            for column in &mut self.columns {
                if column.set != len + 1
                    && let Some(cell) = column.cells.get_mut(len)
                    && cell.take().is_some()
                {
                    *changed = true;
                }
            }
            for inner in &mut self.inner {
                if inner.set != len + 1
                    && let Some(own) = inner.of.get_mut(len)
                    && own.take().is_some()
                {
                    *changed = true;
                }
            }
            len += 1;
        }
        for column in &mut self.columns {
            column.cells.truncate(len);
        }
        for inner in &mut self.inner {
            inner.of.truncate(len);
        }
        if self.keys.len() != len {
            // Some rows said who they are and others didn't.
            self.keys.clear();
        }
        self.len = len;
        *changed |= len != old_len;
        old_keys
    }
}

impl Filled {
    pub fn screen(&self) -> UiId {
        self.screen
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// What its rows were given, `most` of them, each value as `json` says it.
    pub fn as_json(&self, most: usize, json: &dyn Fn(&UiVar) -> Option<Value>) -> Value {
        self.items.as_json(most, json)
    }

    fn who(&self, item: usize) -> u64 {
        self.items.keys.get(item).copied().unwrap_or(item as u64)
    }
}

/// # Lists from files
impl Ui {
    /// Fills list `name` of a screen from a file: a row for each of `items`,
    /// drawn by the file that the list's `row` names. `row` is called for
    /// every item and gives that file its values, as [`set`](Self::set) does
    /// a screen's.
    ///
    /// Call it when the items change; with the same ones again nothing
    /// happens. Only the rows on screen are nodes, so ten thousand items
    /// cost no more to draw than ten. [`action_row`](Self::action_row) says
    /// in which row the player pressed something.
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # struct Item { title: String, price: u32 }
    /// # fn f(ctx: &mut Ctx, shop: ponko::ui::UiId, stock: &mut Vec<Item>) {
    /// ctx.ui.fill(shop, "goods", &*stock, |item, row| {
    ///     row.set("title", &item.title);
    ///     row.set("price", item.price);
    /// });
    /// if let Some(i) = ctx.ui.action_row(shop, "goods/buy") {
    ///     stock.remove(i);
    /// }
    /// # }
    /// ```
    pub fn fill<T>(
        &mut self,
        screen: UiId,
        name: &str,
        items: impl IntoIterator<Item = T>,
        row: impl FnMut(T, &mut UiRow<'_>),
    ) {
        let Some(at) = self.filled(screen, name) else { return };
        let filled = &mut self.files.fills[at];
        let was_changed = std::mem::take(&mut filled.changed);
        let old_keys = filled.items.take(items, row, &mut filled.changed);
        self.filled_anew(at, old_keys, was_changed);
    }

    /// What list `name` of `screen` is filled with, nothing at first; `None`
    /// if it can't be.
    fn filled(&mut self, screen: UiId, name: &str) -> Option<usize> {
        let known = |f: &Filled| f.screen == screen && f.name == name;
        let at = match self.files.fills.iter().position(known) {
            // The game removed the list.
            Some(at) => self.node(self.files.fills[at].list).is_some().then_some(at)?,
            None => {
                let (list, file) = self.list_with_rows(screen, name)?;
                self.files.fills.push(Filled {
                    list,
                    screen,
                    name: name.to_string(),
                    file,
                    items: Items::default(),
                    old_keys: None,
                    changed: true,
                    shown: (0, 0),
                    hosts: Vec::new(),
                    empty: None,
                    go: None,
                });
                self.files.fills.len() - 1
            }
        };
        Some(at)
    }

    /// Gives list `name` of the row `screen` the items it has there.
    fn fill_inner(&mut self, screen: UiId, name: &str, items: &Items) {
        let Some(at) = self.filled(screen, name) else { return };
        let filled = &mut self.files.fills[at];
        let was_changed = std::mem::replace(&mut filled.changed, true);
        let old = std::mem::replace(&mut filled.items, items.clone());
        self.filled_anew(at, old.keys, was_changed);
    }

    /// After a list was filled.
    fn filled_anew(&mut self, at: usize, old_keys: Vec<u64>, was_changed: bool) {
        let filled = &mut self.files.fills[at];
        let len = filled.items.len;
        let list = filled.list;
        let moved = !old_keys.is_empty() && old_keys != filled.items.keys;
        if moved {
            filled.changed = true;
            self.rows_moved(at, old_keys);
        }
        self.set_list_len(list, len);
        self.drop_item_texts(list);
        self.rows_wait(at, was_changed);
        if moved && let Some(e) = self.extra_mut(list) {
            e.list.shown = usize::MAX;
        }
        self.show_empty(at);
    }

    /// The texts a list had as its `items` don't show through its rows.
    fn drop_item_texts(&mut self, list: UiId) {
        if self.items(list).is_none_or(<[String]>::is_empty) {
            return;
        }
        let Some(e) = self.extra_mut(list) else { return };
        e.items.clear();
        for row in e.parts.clone() {
            if let Some(n) = self.node_mut(row) {
                n.put_text("");
            }
        }
    }

    /// The rows of a list say something else, which the next layout shows: a
    /// UI at rest has to be told that there is one to do. `known`: it was
    /// told before.
    fn rows_wait(&mut self, at: usize, known: bool) {
        let filled = &mut self.files.fills[at];
        if filled.changed || filled.go.is_some() {
            let list = filled.list;
            self.node_mut(list);
        }
        self.files.fills[at].changed |= known;
    }

    /// In which row of a list the player used something with the action
    /// `name` since this system last ran, and `None` if they didn't: which of
    /// the items was bought. The action in the row's file is `buy`, and
    /// `goods/buy` from outside, by the name of the list.
    ///
    /// It is the row's place when the player pressed it, also if the list was
    /// filled anew since.
    /// ```no_run
    /// # fn f(ui: &mut ponko::ui::Ui, shop: ponko::ui::UiId, stock: &[&str]) {
    /// if let Some(i) = ui.action_row(shop, "goods/buy") {
    ///     println!("sold: {}", stock[i]);
    /// }
    /// # }
    /// ```
    pub fn action_row(&mut self, screen: UiId, name: &str) -> Option<usize> {
        self.used_action(screen, name, |rows| rows.last().copied())?
    }

    /// [`action_row`](Self::action_row) for a list in the row of another
    /// one, which [`UiRow::fill`] filled: the rows from the outer list's to
    /// the one it was in. Without a list around it there are none.
    /// ```no_run
    /// # fn f(ui: &mut ponko::ui::Ui, log: ponko::ui::UiId) {
    /// if let Some([day, quest]) = ui.action_rows(log, "days/quests/claim").as_deref() {
    ///     println!("quest {quest} of day {day}");
    /// }
    /// # }
    /// ```
    pub fn action_rows(&mut self, screen: UiId, name: &str) -> Option<Vec<usize>> {
        self.used_action(screen, name, <[usize]>::to_vec)
    }

    /// From which row to which the player dragged something since this
    /// system last ran: out of list `from` and onto a row of list `to`,
    /// which can be the same one. The row's file says what can be dragged,
    /// `"draggable": true`, and what it can be let go on, `"drop_target":
    /// true`. Nothing moves by itself.
    ///
    /// They are the rows' places when the player picked it up and let it go.
    /// ```no_run
    /// # fn f(ui: &mut ponko::ui::Ui, screen: ponko::ui::UiId, bag: &mut Vec<u32>, chest: &mut Vec<u32>) {
    /// if let Some((from, to)) = ui.dropped_row(screen, "bag", "bag") {
    ///     bag.swap(from, to);
    /// }
    /// if let Some((from, to)) = ui.dropped_row(screen, "bag", "chest") {
    ///     std::mem::swap(&mut bag[from], &mut chest[to]);
    /// }
    /// # }
    /// ```
    pub fn dropped_row(&mut self, screen: UiId, from: &str, to: &str) -> Option<(usize, usize)> {
        let (from, to) = (self.find_in(screen, from)?, self.find_in(screen, to)?);
        self.events.row_drop(from, to)
    }

    /// The list `name` and the file of its rows; says why there is none.
    fn list_with_rows(&mut self, screen: UiId, name: &str) -> Option<(UiId, String)> {
        let list = self.find_in(screen, name)?;
        let row = self.row_file(screen, name);
        if row.is_none() {
            let what = format!(
                "\"{name}\" can't be filled: that takes a list with the file of its rows, {{ \"kind\": \"list\", \"row\": \"ui/row.json\" }}"
            );
            self.tell_once(screen, what);
        }
        Some((list, row?))
    }

    /// Items changed their places: the choice, the focus and what is seen go
    /// along.
    fn rows_moved(&mut self, at: usize, old_keys: Vec<u64>) {
        let filled = &self.files.fills[at];
        let list = filled.list;
        let now = |old: usize| {
            let key = *old_keys.get(old)?;
            filled.items.keys.iter().position(|&k| k == key)
        };
        let chosen = self.selected(list);
        let choice = chosen.and_then(now);
        let focused = self.focus.and_then(|f| self.row_around(f)).filter(|r| r.0 == list);
        let focused = focused.and_then(|(_, item)| now(item));
        if self.files.fills[at].old_keys.is_none() {
            self.files.fills[at].old_keys = Some(old_keys);
        }
        if choice != chosen
            && let Some(e) = self.extra_mut(list)
        {
            e.selected = choice;
        }
        if let Some(item) = focused {
            // It is among the rows on screen before they are given out.
            if let Some(e) = self.extra_mut(list) {
                e.list.len = e.list.len.max(item + 1);
            }
            self.scroll_to_item(list, item);
        }
    }

    /// Gives the rows of `list` to the items that go to these places: a row
    /// whose item is still seen goes with it.
    pub(super) fn follow_keys(&mut self, list: UiId, rows: &mut [UiId], item_at: impl Fn(usize) -> usize) -> bool {
        let Some(filled) = self.files.fills.iter_mut().find(|f| f.list == list) else {
            return false;
        };
        if filled.old_keys.take().is_none() {
            return false;
        }
        for slot in 0..rows.len() {
            let item = item_at(slot);
            if item >= filled.items.len {
                continue;
            }
            let who = filled.who(item);
            let host = filled.hosts.iter().find(|h| h.who == Some(who));
            let Some(row) = host.map(|h| h.row) else { continue };
            if let Some(from) = rows.iter().position(|&r| r == row)
                && from != slot
            {
                rows.swap(slot, from);
            }
        }
        true
    }

    /// The list row that `id` is in, or is, and the item it shows.
    pub(super) fn row_around(&self, id: UiId) -> Option<(UiId, usize)> {
        let mut at = Some(id);
        while let Some(id) = at {
            if let Some(item) = self.list_item(id) {
                return Some((self.extra(id)?.owner?, item));
            }
            at = self.parent(id);
        }
        None
    }

    /// The item of `list` whose row `id` is in.
    fn item_around(&self, list: UiId, id: UiId) -> Option<usize> {
        let mut at = id;
        while let Some((of, item)) = self.row_around(at) {
            if of == list {
                return Some(item);
            }
            at = of;
        }
        None
    }

    /// The items whose rows `id` is in, the outer list's first.
    pub(super) fn rows_around(&self, id: UiId) -> Vec<usize> {
        let mut rows = Vec::new();
        let mut at = id;
        while let Some((list, item)) = self.row_around(at) {
            rows.insert(0, item);
            at = list;
        }
        rows
    }

    /// Whether list `list` is drawn by a file with something to press in it:
    /// the focus goes to that, and not to the list.
    pub(super) fn rows_act(&self, list: UiId) -> bool {
        let filled = self.files.fills.iter().find(|f| f.list == list);
        filled.is_some_and(|f| f.hosts.first().is_some_and(|h| self.acts_inside(h.root)))
    }

    /// Gives the rows of `list` on screen what their items show. True if it
    /// made nodes, which want a layout.
    pub(super) fn show_rows(&mut self, list: UiId) -> bool {
        let mut made = self.show_rows_once(list);
        // The focus went to a row with nothing to use in it: on to the next.
        while let Some(at) = self.files.fills.iter().position(|f| f.list == list)
            && let Some(go) = self.files.fills[at].go
        {
            self.scroll_to_item(list, go.item);
            self.sync_list(list);
            self.show_rows_once(list);
            made = true;
        }
        // The focus came to a list whose rows take it.
        if self.focus == Some(list) && self.rows_act(list) {
            self.focus = self.first_control(list).or(self.focus);
        }
        made
    }

    /// What can be used first in the rows of `list` that are on screen.
    fn first_control(&self, list: UiId) -> Option<UiId> {
        let filled = self.files.fills.iter().find(|f| f.list == list)?;
        let seen = |host: &Host| Some((self.list_item(host.row).filter(|_| host.who.is_some())?, host.root));
        let mut hosts: Vec<_> = filled.hosts.iter().filter_map(seen).collect();
        hosts.sort_unstable_by_key(|host| host.0);
        hosts
            .iter()
            .find_map(|&(_, root)| self.controls_in(root).first().map(|control| control.1))
    }

    fn show_rows_once(&mut self, list: UiId) -> bool {
        let Some(at) = self.files.fills.iter().position(|f| f.list == list) else {
            return false;
        };
        let Some(e) = self.extra(list).filter(|e| e.list.shown != usize::MAX) else {
            return false;
        };
        let now = (e.list.first, e.list.shown);
        let filled = &mut self.files.fills[at];
        if now == filled.shown && !filled.changed && filled.go.is_none() {
            return false;
        }
        filled.shown = now;
        filled.changed = false;
        let rows: Vec<(UiId, usize)> = self.list_rows(list).collect();
        let focus = self.focus.and_then(|id| self.control_in_row(at, id));
        let mut made = false;
        // Lent out, for the values in it to be read while the nodes change.
        let mut filled = self.files.fills.swap_remove(at);
        for &(row, item) in &rows {
            if item >= filled.items.len {
                continue;
            }
            let who = filled.who(item);
            let h = match filled.hosts.iter().position(|h| h.row == row) {
                Some(h) => h,
                None => {
                    made = true;
                    let quiet = !filled.hosts.is_empty();
                    let root = self.row_from_file(row, &filled.file, &filled.name, quiet);
                    filled.hosts.push(Host { row, root, who: None });
                    filled.hosts.len() - 1
                }
            };
            let host = &mut filled.hosts[h];
            if host.who != Some(who) {
                if host.who.is_some() {
                    self.forget_player(host.root);
                }
                host.who = Some(who);
            }
            let root = host.root;
            for column in &filled.items.columns {
                if column.offered && !self.file_shows(root, &column.name) {
                    continue;
                }
                match column.cells.get(item).and_then(Option::as_ref) {
                    Some(value) => self.set(root, &column.name, value.lent()),
                    None => self.unset(root, &column.name),
                }
            }
            for inner in &filled.items.inner {
                match inner.of.get(item).and_then(Option::as_ref) {
                    Some(own) => self.fill_inner(root, &inner.name, own),
                    None => self.fill_inner(root, &inner.name, &Items::default()),
                }
            }
        }
        // A row that is hidden shows no item.
        for host in &mut filled.hosts {
            if !rows.iter().any(|r| r.0 == host.row) {
                host.who = None;
            }
        }
        let go = filled.go.take();
        let mut on = None;
        let host_of = |item: usize| filled.hosts.iter().find(|h| h.who == Some(filled.who(item)));
        let control = |ui: &Self, item: usize, control: usize| {
            let controls = ui.controls_in(host_of(item)?.root);
            let same = controls.iter().find(|c| c.0 == control);
            Some(same.or(controls.first())?.1)
        };
        if let Some(go) = go {
            match control(self, go.item, go.control) {
                Some(id) => self.focus = Some(id),
                None => {
                    let next = go.item.checked_add_signed(go.step).filter(|&i| i < filled.items.len);
                    on = next.map(|item| Go { item, ..go });
                }
            }
        } else if let Some(((item, who), place)) = focus
            && !filled.hosts.iter().any(|h| h.who == Some(who))
        {
            // The focus stays on its item, or on the nearest one that is
            // seen.
            let last = (now.0 + now.1).min(filled.items.len).saturating_sub(1);
            if let Some(id) = control(self, item.clamp(now.0.min(last), last), place) {
                self.focus = Some(id);
            }
        }
        filled.go = on;
        self.files.fills.push(filled);
        made
    }

    /// The item of filled list `at` that `id` is in, who it is, and which
    /// control of its row `id` is.
    fn control_in_row(&self, at: usize, id: UiId) -> Option<((usize, u64), usize)> {
        let filled = &self.files.fills[at];
        let host = filled.hosts.iter().find(|h| self.is_inside(id, h.root))?;
        let item = self.list_item(host.row)?;
        // In a list in the row, that list.
        let mut own = id;
        while let Some((list, _)) = self.row_around(own).filter(|&(list, _)| list != filled.list) {
            own = list;
        }
        Some(((item, host.who?), self.place_in_file(host.root, own)?))
    }

    /// Whether the focus is on its way to a row that wasn't seen yet.
    pub(super) fn goes_to_row(&self) -> bool {
        self.files.fills.iter().any(|f| f.go.is_some())
    }

    /// Moves the focus one row on, `way` the arrow says, when the list has
    /// one there and nothing in the row it is in is further that way. `to`
    /// is where the focus would go otherwise.
    pub(super) fn step_rows(&mut self, way: UiDirection, to: Option<UiId>) -> bool {
        let Some(focus) = self.focus else { return false };
        // A list in the row of another one comes first.
        let mut at = focus;
        while let Some((list, item)) = self.row_around(at) {
            if self.step_list(list, item, focus, way, to) {
                return true;
            }
            at = list;
        }
        false
    }

    fn step_list(&mut self, list: UiId, item: usize, focus: UiId, way: UiDirection, to: Option<UiId>) -> bool {
        let Some(at) = self.files.fills.iter().position(|f| f.list == list) else {
            return false;
        };
        let Some((_, control)) = self.control_in_row(at, focus) else {
            return false;
        };
        let to = to.and_then(|id| self.item_around(list, id));
        if to == Some(item) {
            return false;
        }
        let Some(e) = self.extra(list) else { return false };
        let (len, columns) = (e.list.len, e.list.columns.max(1));
        let next = match way {
            // The last row may be a short one.
            UiDirection::Down => {
                let last_row = (len.max(1) - 1) / columns;
                (item / columns < last_row).then(|| (item + columns).min(len - 1))
            }
            UiDirection::Up => item.checked_sub(columns),
            UiDirection::Right => (item % columns + 1 < columns && item + 1 < len).then_some(item + 1),
            UiDirection::Left => (!item.is_multiple_of(columns)).then(|| item.saturating_sub(1)),
        };
        let Some(next) = next else { return false };
        self.scroll_to_item(list, next);
        self.files.fills[at].go = Some(Go {
            item: next,
            control,
            step: next as isize - item as isize,
        });
        self.rows_wait(at, false);
        true
    }

    /// Tab through the rows of a list: the controls of a row, then the next
    /// row, which may not be on screen yet.
    pub(super) fn tab_rows(&mut self, back: bool) -> bool {
        let Some(focus) = self.focus else { return false };
        // A list in the row of another one comes first.
        let mut at = focus;
        let mut inner = None;
        while let Some((list, item)) = self.row_around(at) {
            if self.tab_list(list, item, focus, back) {
                return true;
            }
            inner = Some(list);
            at = list;
        }
        inner.is_some_and(|list| self.tab_out(list, back))
    }

    fn tab_list(&mut self, list: UiId, item: usize, focus: UiId, back: bool) -> bool {
        let Some(at) = self.files.fills.iter().position(|f| f.list == list) else {
            return false;
        };
        let Some((_, control)) = self.control_in_row(at, focus) else {
            return false;
        };
        let filled = &self.files.fills[at];
        let Some(host) = filled.hosts.iter().find(|h| h.who == Some(filled.who(item))) else {
            return false;
        };
        let controls = self.controls_in(host.root);
        let step = if back { -1 } else { 1 };
        let here = controls.iter().position(|c| c.0 == control);
        if let Some(&(_, id)) = here.and_then(|i| controls.get(i.checked_add_signed(step)?)) {
            // Into the rows of a list there.
            self.focus = self.first_control(id).filter(|_| self.rows_act(id)).or(Some(id));
            return true;
        }
        let Some(next) = item.checked_add_signed(step).filter(|&i| i < filled.items.len) else {
            return false;
        };
        let end = if back { controls.last() } else { controls.first() };
        let control = end.map_or(0, |c| c.0);
        self.scroll_to_item(list, next);
        self.files.fills[at].go = Some(Go {
            item: next,
            control,
            step,
        });
        self.rows_wait(at, false);
        true
    }

    /// Past the last row, or before the first: the next control that is not
    /// in the list. Its rows are nodes in another order than their items.
    fn tab_out(&mut self, list: UiId, back: bool) -> bool {
        let outside = |id: &UiId| !self.is_inside(*id, list) && self.focusable(*id);
        let Some(at) = self.visible.iter().position(|&id| id == list) else {
            return false;
        };
        let (before, after) = self.visible.split_at(at);
        let next = if back {
            before.iter().rev().chain(after.iter().rev()).copied().find(outside)
        } else {
            after.iter().chain(before).copied().find(outside)
        };
        if next.is_some() {
            self.focus = next;
        }
        next.is_some()
    }

    /// Says that an empty list is empty.
    fn show_empty(&mut self, at: usize) {
        let filled = &self.files.fills[at];
        let (list, was, none) = (filled.list, filled.empty, filled.items.len == 0);
        let text = none.then(|| self.empty_text(filled.screen, &filled.name)).flatten();
        let id = match (was.filter(|&id| self.node(id).is_some()), text.is_some()) {
            (Some(id), true) => Some(id),
            (None, true) => {
                let color = self.paint(list).map(|p| p.color);
                let label = self.label(list, "").wrap().id();
                self.set_layout(label, UiLayout::auto().pin(UiPin::Center));
                if let (Some(color), Some(mut paint)) = (color, self.paint(label)) {
                    paint.color = color.with_alpha(color.a * 0.7);
                    self.set_paint(label, paint);
                }
                Some(label)
            }
            (Some(id), false) => {
                self.remove(id);
                None
            }
            (None, false) => None,
        };
        self.files.fills[at].empty = id;
        match (id, text) {
            (Some(id), Some((text, true))) => {
                if self.text_key(id) != Some(text.as_str()) {
                    self.set_text_key(id, &text, &[]);
                }
            }
            (Some(id), Some((text, false))) => self.set_text(id, &text),
            _ => {}
        }
    }

    /// A screen was made anew from its file: its lists are filled again.
    pub(super) fn refill(&mut self, screen: UiId) {
        for at in 0..self.files.fills.len() {
            if self.files.fills[at].screen != screen {
                continue;
            }
            let name = self.files.fills[at].name.clone();
            let Some(list) = self.named_in(screen, &name) else {
                continue;
            };
            let file = self.row_file(screen, &name);
            let filled = &mut self.files.fills[at];
            let other = file.as_ref().is_some_and(|f| *f != filled.file);
            if let Some(file) = file {
                filled.file = file;
            }
            filled.changed = true;
            if filled.list != list || other {
                filled.list = list;
                filled.shown = (0, 0);
                for host in std::mem::take(&mut filled.hosts) {
                    self.remove(host.root);
                }
                let filled = &mut self.files.fills[at];
                filled.empty = filled.empty.filter(|_| other);
                let len = filled.items.len;
                self.set_list_len(list, len);
                if let Some(e) = self.extra_mut(list) {
                    e.list.shown = usize::MAX;
                }
            }
            self.show_empty(at);
        }
    }

    /// Lists that are gone need nothing any more.
    pub(super) fn drop_fills(&mut self) {
        if !self.files.fills.is_empty() {
            let mut fills = std::mem::take(&mut self.files.fills);
            fills.retain(|f| self.node(f.screen).is_some());
            self.files.fills = fills;
        }
    }

    /// Whether something in a file's nodes can be pressed.
    fn acts_inside(&self, root: UiId) -> bool {
        self.kinds_in(root).any(Kind::acts)
    }
}
