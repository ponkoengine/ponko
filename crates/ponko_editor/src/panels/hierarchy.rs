//! The Hierarchy panel: the entities of the level in front as a tree, in
//! their folders. Only the rows in sight are laid out, so a level of tens
//! of thousands scrolls as smoothly as a small one.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, DragAndDrop, EventFilter, Key, Modifiers, Pos2, Rect, Response,
    ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, Vec2,
};

use super::files::DraggedFile;
use super::{Panel, PanelDef, Place, live};
use crate::arrange::{self, Put};
use crate::document::{Document, Entity, Id, Tree};
use crate::editor::{Editor, Request};
use crate::find::{self, Search};
use crate::folders::{self, FolderId, Item, Shelves};
use crate::level::{Framing, Level};
use crate::menus::styles;
use crate::palette::Palette;
use crate::theme::{self, Theme, size, space, theme};
use crate::view::Kind;
use crate::{entities, icons, level_view, order, overrides, similar, stage, widgets};

inventory::submit! {
    PanelDef {
        id: "hierarchy",
        title: "Hierarchy",
        icon: icons::TREE_VIEW,
        place: Place::Left,
        order: 0,
        open_by_default: true,
        make: || Box::new(Hierarchy::default()),
    }
}

/// One line of the tree.
#[derive(Clone, Copy)]
struct Row {
    item: Item,
    depth: u16,
    /// Whether there is something under it.
    parent: bool,
    /// Whether it is what was searched, not only above that.
    found: bool,
}

/// What the rows are made from.
#[derive(PartialEq)]
struct Made {
    level: String,
    revision: u64,
    folds: usize,
    search: Search,
    /// What a search may ask for that isn't in the document.
    marks: [usize; 3],
}

#[derive(Default)]
struct Hierarchy {
    search: String,
    rows: Vec<Row>,
    made: Option<Made>,
    shelves: Shelves,
    /// Goes up when a branch is opened or closed.
    folds: usize,
    /// The name being typed for `editor.renaming`.
    name: String,
    named: Option<Item>,
    /// Where a range picked with Shift begins and ends.
    anchor: Option<Item>,
    cursor: Option<Item>,
    /// The primary selection last scrolled to.
    shown: Option<Id>,
    /// How far down the list is.
    offset: f32,
    sweep: Option<Sweep>,
    /// The closed row something is held over, and since when.
    held: Option<(Item, f64)>,
    /// The row that is to have the keys.
    focus: Option<Item>,
}

/// The mouse button held down in one of the columns: what it does to one
/// row it does to all it comes over.
#[derive(Clone, Copy)]
struct Sweep {
    column: Column,
    to: To,
    /// Where the pointer was.
    y: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Column {
    Eye,
    Lock,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum To {
    On,
    Off,
    /// Shown besides the ones shown alone.
    Also,
}

/// Entities dragged from the hierarchy.
pub struct Dragged(pub Vec<Id>);

/// A folder dragged from the hierarchy.
struct DraggedFolder(FolderId);

/// What is dragged over the list.
enum Load {
    Entities(Arc<Dragged>),
    Folder(FolderId),
    File(Arc<DraggedFile>),
}

const ROW: f32 = 23.0;
const STEP: f32 = 14.0;
/// The middles of the columns, from the right.
const EYE: f32 = 34.0;
const LOCK: f32 = 14.0;
/// How long a closed row is held over before it opens, in seconds.
const OPENS: f64 = 0.6;

/// The rows drawn this frame, for what comes after them.
struct Drawn {
    top: f32,
    body: Rect,
    responses: Vec<Response>,
}

impl Hierarchy {
    fn list(&mut self, level: &Level) {
        let doc = &level.doc;
        let search = Search::new(&self.search);
        let troubles = level.stage_now().map_or(0, stage::Stage::troubles);
        let marks = [level.hidden.len(), level.locked.len(), troubles];
        let now = Made {
            level: level.name.clone(),
            // A search may ask for values.
            revision: if search.is_empty() {
                doc.outline()
            } else {
                doc.revision()
            },
            folds: self.folds,
            marks: if search.is_empty() { [0; 3] } else { marks },
            search,
        };
        if self.made.as_ref() == Some(&now) {
            return;
        }
        let same = |made: &Made| made.level == now.level && made.revision == now.revision;
        if !self.made.as_ref().is_some_and(same) {
            self.shelves = Shelves::new(doc);
        }
        let shelves = &self.shelves;
        let tree = doc.tree();
        // What fits, and everything above that.
        let found: Option<(HashSet<Item>, HashSet<Item>)> = (!now.search.is_empty()).then(|| {
            let (mut found, mut kept) = (HashSet::new(), HashSet::new());
            let entities = doc.ids().iter().copied().filter(|&id| now.search.fits(level, id));
            let folders = shelves.folders.values().filter(|f| now.search.fits_folder(&f.name));
            for item in entities.map(Item::Entity).chain(folders.map(|f| Item::Folder(f.id))) {
                found.insert(item);
                let mut up = Some(item);
                while let Some(item) = up.filter(|&item| kept.insert(item)) {
                    up = above(doc, shelves, item);
                }
            }
            (found, kept)
        });
        self.rows.clear();
        let mut open: Vec<(Item, u16)> = shelves.top.iter().rev().map(|&item| (item, 0)).collect();
        while let Some((item, depth)) = open.pop() {
            if found.as_ref().is_some_and(|(_, kept)| !kept.contains(&item)) {
                continue;
            }
            let under = match item {
                Item::Entity(id) => tree.children(id).len(),
                Item::Folder(id) => shelves.items(id).len(),
            };
            self.rows.push(Row {
                item,
                depth,
                parent: under > 0,
                found: found.as_ref().is_none_or(|(found, _)| found.contains(&item)),
            });
            if found.is_some() || !level.closed.contains(&item) {
                match item {
                    Item::Entity(id) => {
                        let children = tree.children(id).iter().rev();
                        open.extend(children.map(|&id| (Item::Entity(id), depth + 1)));
                    }
                    Item::Folder(id) => open.extend(shelves.items(id).iter().rev().map(|&item| (item, depth + 1))),
                }
            }
        }
        self.made = Some(now);
    }

    fn fold(&mut self, level: &mut Level, item: Item, close: bool) -> bool {
        let changed = if close {
            level.closed.insert(item)
        } else {
            level.closed.remove(&item)
        };
        self.folds += usize::from(changed);
        changed
    }

    /// Opens every branch above `item`.
    fn uncover(&mut self, level: &mut Level, item: Item) {
        let mut up = above(&level.doc, &self.shelves, item);
        for _ in 0..256 {
            let Some(item) = up else { return };
            self.fold(level, item, false);
            up = above(&level.doc, &self.shelves, item);
        }
    }

    fn at(&self, item: Item) -> Option<usize> {
        self.rows.iter().position(|r| r.item == item)
    }

    /// Selects `item`: a folder with everything in it.
    fn select(&mut self, level: &mut Level, item: Item) {
        match item {
            Item::Entity(id) => level.selection.set([id]),
            Item::Folder(id) => level.selection.set_folder(id, self.shelves.entities(id)),
        }
        self.anchor = Some(item);
        self.cursor = Some(item);
    }

    /// Selects from where the last range began to `item`.
    fn select_to(&mut self, level: &mut Level, item: Item) {
        let anchor = self.anchor.and_then(|anchor| self.at(anchor));
        let (Some(from), Some(to)) = (anchor, self.at(item)) else {
            return self.select(level, item);
        };
        let mut ids: Vec<Id> = Vec::new();
        for row in &self.rows[from.min(to)..=from.max(to)] {
            match row.item {
                Item::Entity(id) => ids.push(id),
                // One that is open has its rows in the range.
                Item::Folder(id) if level.closed.contains(&row.item) => ids.extend(self.shelves.entities(id)),
                Item::Folder(_) => {}
            }
        }
        if let Item::Entity(id) = item {
            ids.retain(|&other| other != id);
            ids.push(id);
        }
        level.selection.set(ids);
        self.cursor = Some(item);
    }

    fn click(&mut self, level: &mut Level, item: Item, keys: Modifiers) {
        if keys.shift && self.anchor.is_some() {
            self.select_to(level, item);
        } else if keys.command {
            match item {
                Item::Entity(id) => level.selection.toggle(id),
                Item::Folder(id) => level.selection.add(self.shelves.entities(id)),
            }
            self.anchor = Some(item);
            self.cursor = Some(item);
        } else {
            self.select(level, item);
        }
    }

    /// The row the keys start from.
    fn current(&self, level: &Level) -> Option<usize> {
        let picked = level.selection.folder().map(Item::Folder);
        let picked = picked.or_else(|| level.selection.primary().map(Item::Entity))?;
        let still = self.cursor.filter(|&item| match item {
            Item::Entity(id) => level.selection.contains(id),
            Item::Folder(_) => true,
        });
        still.and_then(|item| self.at(item)).or_else(|| self.at(picked))
    }

    /// The arrow keys and Enter, while the pointer or the focus is here.
    fn keys(&mut self, ui: &Ui, editor: &mut Editor, level: &mut Level) {
        if self.rows.is_empty() {
            return;
        }
        let pressed = |keys, key| ui.input_mut(|i| i.consume_key(keys, key));
        let Some(at) = self.current(level) else {
            if pressed(Modifiers::NONE, Key::ArrowDown) {
                self.select(level, self.rows[0].item);
            }
            return;
        };
        let row = self.rows[at];
        let last = self.rows.len() - 1;
        for (keys, extend) in [(Modifiers::SHIFT, true), (Modifiers::NONE, false)] {
            let to = if pressed(keys, Key::ArrowDown) {
                (at + 1).min(last)
            } else if pressed(keys, Key::ArrowUp) {
                at.saturating_sub(1)
            } else {
                continue;
            };
            let item = self.rows[to].item;
            if extend {
                self.anchor = self.anchor.or(Some(row.item));
                self.select_to(level, item);
            } else {
                self.select(level, item);
            }
            self.scroll_to(to, ui.available_height());
            return;
        }
        let open = row.parent && (!level.closed.contains(&row.item) || !self.search.is_empty());
        if pressed(Modifiers::NONE, Key::ArrowRight) {
            if open {
                self.select(level, self.rows[(at + 1).min(last)].item);
            } else if row.parent {
                self.fold(level, row.item, false);
            }
        } else if pressed(Modifiers::NONE, Key::ArrowLeft) {
            if open && self.search.is_empty() {
                self.fold(level, row.item, true);
            } else if let Some(up) = above(&level.doc, &self.shelves, row.item) {
                self.select(level, up);
            }
        } else if pressed(Modifiers::NONE, Key::Enter) {
            editor.renaming = Some(row.item);
        }
    }

    /// Scrolls just as far as brings row `at` into sight.
    fn scroll_to(&mut self, at: usize, height: f32) {
        let (top, bottom) = (at as f32 * ROW, (at + 1) as f32 * ROW);
        self.offset = self.offset.min(top).max(bottom - height).max(0.0);
    }

    /// Does what the button held in a column does to `item`.
    fn sweep_row(&self, level: &mut Level, item: Item, sweep: Sweep) {
        let ids = self.ids(level, item, true);
        match (sweep.column, sweep.to) {
            (Column::Eye, To::Also) => level.hide(&ids, false),
            (Column::Eye, to) => level.hide(&ids, to == To::On),
            (Column::Lock, to) => level.lock(&ids, to == To::On),
        }
    }

    /// The entities row `item` stands for; with `selected` all that are
    /// selected, if it is one of them.
    fn ids(&self, level: &Level, item: Item, selected: bool) -> Vec<Id> {
        match item {
            Item::Entity(id) if selected && level.selection.contains(id) => level.selection.ids().to_vec(),
            Item::Entity(id) => vec![id],
            Item::Folder(id) => self.shelves.entities(id),
        }
    }
}

/// What `item` is in or under.
fn above(doc: &Document, shelves: &Shelves, item: Item) -> Option<Item> {
    match item {
        Item::Entity(id) => match arrange::parent(doc, id) {
            Some(up) => Some(Item::Entity(up)),
            None => {
                let folder = folders::of(doc.entity(id)?)?;
                shelves.folders.contains_key(&folder).then_some(Item::Folder(folder))
            }
        },
        Item::Folder(id) => shelves.folders.get(&id)?.within.map(Item::Folder),
    }
}

fn name_of(doc: &Document, shelves: &Shelves, item: Item) -> String {
    match item {
        Item::Entity(id) => doc.label(id),
        Item::Folder(id) => shelves.folders.get(&id).map_or(String::new(), |f| f.name.clone()),
    }
}

impl Panel for Hierarchy {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        if live::page(ui, editor) || crate::menus::outline(ui, editor) || styles::outline(ui, editor) {
            return;
        }
        let Some(name) = editor.level().map(|l| l.name.clone()) else {
            let text = "Open a level to see what is in it.";
            widgets::empty(ui, icons::TREE_VIEW, "No level open", text, |_| {});
            return;
        };
        let mut jump = false;
        widgets::toolbar(ui, |ui| {
            let add = widgets::icon_button(ui, icons::PLUS, false, "Add something to the level");
            egui::Popup::menu(&add)
                .width(220.0)
                .show(|ui| add_menu(ui, editor, None));
            let width = ui.available_width();
            let search = widgets::search(ui, &mut self.search, "Search", width);
            jump = search.lost_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
            if std::mem::take(&mut editor.finding) {
                widgets::go_to(ui, &search, &self.search);
            }
            search.on_hover_text(find::HELP);
        });
        let problems = editor.problems();
        let Some(mut level) = editor.take_level(&name) else {
            return;
        };
        self.list(&level);
        if jump && let Some(row) = self.rows.iter().find(|row| row.found) {
            // Enter in the search box goes on with the first it found.
            let item = row.item;
            self.select(&mut level, item);
            self.focus = Some(item);
        }
        let empty = level.doc.is_empty() && self.shelves.folders.is_empty();
        if !empty && self.rows.is_empty() {
            let text = "Nothing has this name, component or file.";
            widgets::empty(ui, icons::MAGNIFYING_GLASS, "Nothing found", text, |_| {});
        }
        let drawn = if empty {
            None
        } else {
            Some(self.tree(ui, editor, &mut level, &problems))
        };
        editor.put_level(level);
        // The menus want the level at hand.
        if let Some(drawn) = drawn {
            for row in &drawn.responses {
                row.context_menu(|ui| menu(ui, editor, None));
            }
        } else {
            begin(ui, editor);
        }
    }
}

/// How to begin, in an empty level.
fn begin(ui: &mut Ui, editor: &mut Editor) {
    let text = "Add something to begin with, or drag a file into the view.";
    let Some(kind) = editor.level().map(|l| l.camera.kind) else {
        return;
    };
    widgets::empty(ui, icons::SHAPES, "An empty level", text, |ui| {
        let presets = entities::presets(kind);
        for name in ["Square", "Cube", "Solid Ground", "Character"] {
            if let Some(preset) = presets.iter().find(|p| p.name == name)
                && widgets::button(ui, preset.icon, name).clicked()
            {
                entities::add_from_menu(editor, preset, None);
            }
        }
        if widgets::small_button(ui, "Something else…").clicked() {
            editor.request(Request::Command("entity.add"));
        }
    });
}

impl Hierarchy {
    /// Everything below the search box.
    fn tree(&mut self, ui: &mut Ui, editor: &mut Editor, level: &mut Level, problems: &HashMap<Id, String>) -> Drawn {
        let t = theme(ui);
        let body = ui.available_rect_before_wrap();
        let over = ui.rect_contains_pointer(body);
        if let Some(item) = self.focus.take() {
            ui.memory_mut(|m| m.request_focus(ui.scope_id().with(item)));
        }
        let quiet = !ui.ctx().text_edit_focused() && editor.palette.is_none() && !egui::Popup::is_any_open(ui.ctx());
        let focused = ui.memory(|m| m.focused());
        let mine = |item: Item| focused == Some(ui.scope_id().with(item));
        let focused = focused.is_some() && self.rows.iter().any(|row| mine(row.item));
        if (over || focused) && quiet {
            self.keys(ui, editor, level);
            self.list(level);
            editor.found = (!self.search.trim().is_empty()).then(|| {
                let found = self.rows.iter().filter(|row| row.found);
                let ids = found.filter_map(|row| match row.item {
                    Item::Entity(id) => Some(id),
                    Item::Folder(_) => None,
                });
                ids.collect()
            });
        }
        // Something picked in the view comes into sight here.
        let primary = level.selection.primary();
        if primary != self.shown {
            self.shown = primary;
            if let Some(id) = primary.filter(|_| level.selection.folder().is_none()) {
                self.uncover(level, Item::Entity(id));
                self.list(level);
                if let Some(at) = self.at(Item::Entity(id)) {
                    let (top, height) = (at as f32 * ROW, body.height() - ROW * 2.0);
                    if top < self.offset || top > self.offset + height {
                        self.offset = (top - height / 2.0).max(0.0);
                    }
                }
            }
        }
        if editor.renaming.is_some_and(|item| self.at(item).is_none()) {
            // The row may be in something closed.
            if let Some(item) = editor.renaming {
                self.uncover(level, item);
                self.list(level);
                match self.at(item) {
                    Some(at) => self.scroll_to(at, body.height()),
                    None => editor.renaming = None,
                }
            }
        }
        self.offset += self.at_the_edge(ui, body);
        ui.spacing_mut().item_spacing.y = 0.0;
        let rows = std::mem::take(&mut self.rows);
        let tree = level.doc.tree();
        let mut responses = Vec::new();
        let scroll = ScrollArea::vertical()
            .auto_shrink(false)
            .vertical_scroll_offset(self.offset);
        let id = ui.scope_id();
        let shown = scroll.show_rows(ui, ROW, rows.len(), |ui, range| {
            for row in &rows[range] {
                let problem = match row.item {
                    Item::Entity(id) => problems.get(&id),
                    Item::Folder(_) => None,
                };
                responses.push(self.row(ui, id, editor, level, &tree, *row, problem));
            }
        });
        self.offset = shown.state.clamped_offset().y;
        self.rows = rows;
        let top = shown.inner_rect.top() - self.offset;
        self.go_on_sweeping(ui, level, top);
        // Below the last row nothing is selected.
        let used = top + self.rows.len() as f32 * ROW;
        if used < body.bottom() {
            let rest = Rect::from_min_max(egui::pos2(body.left(), used.max(body.top())), body.max);
            let rest = ui.interact(rest, id.with("rest"), Sense::click());
            if rest.clicked() || rest.secondary_clicked() {
                level.selection.clear();
            }
            responses.push(rest);
        }
        let drawn = Drawn { top, body, responses };
        self.drop_here(ui, editor, level, &drawn, &t);
        drawn
    }

    /// How far to scroll because something is held at the edge.
    fn at_the_edge(&self, ui: &Ui, body: Rect) -> f32 {
        const EDGE: f32 = 26.0;
        let holds = self.sweep.is_some() || load(ui.ctx()).is_some();
        let Some(at) = ui
            .input(|i| i.pointer.interact_pos())
            .filter(|at| holds && body.contains(*at))
        else {
            return 0.0;
        };
        let (above, below) = (body.top() + EDGE - at.y, at.y - (body.bottom() - EDGE));
        let far = if above > 0.0 { -above } else { below.max(0.0) };
        if far != 0.0 {
            ui.ctx().request_repaint();
        }
        far * ui.input(|i| i.stable_dt).min(0.05) * 25.0
    }

    /// Has the rows the pointer came over since the last frame do what the
    /// first did.
    fn go_on_sweeping(&mut self, ui: &Ui, level: &mut Level, top: f32) {
        let Some(sweep) = self.sweep else { return };
        let (down, at) = ui.input(|i| (i.pointer.primary_down(), i.pointer.interact_pos()));
        let Some(at) = at.filter(|_| down) else {
            self.sweep = None;
            return;
        };
        let row = |y: f32| ((y - top) / ROW).floor().max(0.0) as usize;
        let (from, to) = (row(sweep.y), row(at.y));
        if from != to {
            let between = from.min(to)..=from.max(to);
            for i in between.filter(|&i| i != from) {
                if let Some(row) = self.rows.get(i) {
                    self.sweep_row(level, row.item, sweep);
                }
            }
        }
        self.sweep = Some(Sweep { y: at.y, ..sweep });
    }

    /// Shows where what is dragged would go, and puts it there.
    fn drop_here(&mut self, ui: &Ui, editor: &mut Editor, level: &mut Level, drawn: &Drawn, t: &Theme) {
        let load = load(ui.ctx());
        let at = ui.input(|i| i.pointer.interact_pos());
        let (Some(load), Some(at)) = (load, at.filter(|_| ui.rect_contains_pointer(drawn.body))) else {
            self.held = None;
            return;
        };
        let Some((to, line)) = self.target(level, &load, at, drawn) else {
            self.held = None;
            return;
        };
        let painter = ui.painter().with_clip_rect(drawn.body);
        let stroke = Stroke::new(1.5, t.accent);
        match to {
            Put::Into(item) => {
                painter.rect_stroke(line, CornerRadius::same(space::ROUND), stroke, StrokeKind::Inside);
                self.open_held(ui, level, item);
            }
            _ => {
                painter.circle_filled(line.left_center(), 3.0, t.accent);
                painter.hline(line.x_range(), line.center().y, Stroke::new(2.0, t.accent));
                self.held = None;
            }
        }
        if !ui.input(|i| i.pointer.any_released()) {
            return;
        }
        self.held = None;
        DragAndDrop::clear_payload(ui.ctx());
        let numbers = ui.input(|i| i.modifiers.alt);
        match load {
            Load::Entities(dragged) => {
                arrange::put(level, &dragged.0, to, numbers);
            }
            Load::Folder(id) => {
                arrange::put_folder(level, id, to);
            }
            Load::File(files) => {
                let Some(project) = &editor.project else { return };
                let steps = level.doc.steps();
                let mut added = Vec::new();
                let mut why = None;
                for name in &files.1 {
                    let middle = level_view::middle(level);
                    let entity = match level.entity_for(project, name, middle) {
                        Ok(entity) => entity,
                        Err(error) => {
                            why.get_or_insert(error);
                            continue;
                        }
                    };
                    let id = entities::add(level, entity, middle);
                    added.push(id);
                }
                // In something, they begin where that is.
                arrange::put(level, &added, to, false);
                if let Put::Into(Item::Entity(up)) = to {
                    for &id in &added {
                        entities::place_like(level, id, up);
                    }
                }
                level.doc.join_since(steps);
                if !added.is_empty() {
                    level.selection.set(added);
                }
                editor.renaming = None;
                if let Some(why) = why {
                    editor.toast(crate::log::Level::Warn, why);
                }
            }
        }
        if let Put::Into(item) = to {
            self.fold(level, item, false);
        }
    }

    /// Opens the closed row something is held over for a while.
    fn open_held(&mut self, ui: &Ui, level: &mut Level, item: Item) {
        if !level.closed.contains(&item) {
            self.held = None;
            return;
        }
        let now = ui.input(|i| i.time);
        match self.held {
            Some((of, since)) if of == item => {
                if now - since > OPENS {
                    self.held = None;
                    self.fold(level, item, false);
                }
            }
            _ => self.held = Some((item, now)),
        }
        ui.ctx().request_repaint_after_secs(0.1);
    }

    /// Where `load` goes if it is dropped at `at`, and the row or the line
    /// that shows it. `None` where it can't be.
    fn target(&self, level: &Level, load: &Load, at: Pos2, drawn: &Drawn) -> Option<(Put, Rect)> {
        let (left, right) = (drawn.body.left() + 4.0, drawn.body.right() - 4.0);
        let line = |row: usize, depth: u16| {
            let y = drawn.top + row as f32 * ROW;
            Rect::from_x_y_ranges(left + 8.0 + f32::from(depth) * STEP..=right, y..=y)
        };
        let i = ((at.y - drawn.top) / ROW).floor();
        let Some(row) = self.rows.get(i as usize).copied().filter(|_| i >= 0.0) else {
            return Some((Put::End, line(self.rows.len(), 0)));
        };
        let i = i as usize;
        let part = (at.y - drawn.top) / ROW - i as f32;
        let into = match (load, row.item) {
            (_, Item::Folder(_)) => true,
            (Load::Folder(_), Item::Entity(_)) => false,
            (Load::Entities(ids), Item::Entity(id)) => !ids.0.contains(&id),
            (Load::File(_), Item::Entity(id)) => level
                .doc
                .entity(id)
                .is_some_and(|e| e.has("Transform2D") || e.has("Transform3D")),
        };
        let edge = if into { 0.27 } else { 0.5 };
        let next = self.rows.get(i + 1);
        let (to, shown) = if part < edge {
            (Put::Before(row.item), line(i, row.depth))
        } else if part <= 1.0 - edge {
            let rect = Rect::from_x_y_ranges(
                left..=right,
                drawn.top + i as f32 * ROW..=drawn.top + (i + 1) as f32 * ROW,
            );
            (Put::Into(row.item), rect.shrink2(Vec2::new(0.0, 0.5)))
        } else if let Some(child) = next.filter(|next| next.depth > row.depth) {
            (Put::Before(child.item), line(i + 1, child.depth))
        } else {
            // After the last one of several levels: how far left the
            // pointer is says of which.
            let least = next.map_or(0, |next| next.depth);
            let wanted = ((at.x - left - 12.0) / STEP).floor().max(0.0) as u16;
            let depth = wanted.clamp(least, row.depth);
            let of = self.rows[..=i].iter().rev().find(|row| row.depth == depth)?;
            (Put::After(of.item), line(i + 1, depth))
        };
        let inside = |ids: &[Id], item: Item| match item {
            Item::Entity(id) => {
                std::iter::successors(arrange::parent(&level.doc, id), |&up| arrange::parent(&level.doc, up))
                    .take(level.doc.len())
                    .any(|up| ids.contains(&up))
            }
            Item::Folder(_) => false,
        };
        let (Put::Into(item) | Put::Before(item) | Put::After(item)) = to else {
            return Some((to, shown));
        };
        let can = match load {
            Load::Entities(ids) => !inside(&ids.0, item),
            Load::File(_) => true,
            Load::Folder(id) => {
                let within = match (to, item) {
                    (Put::Into(_), Item::Folder(to)) => Some(to),
                    _ => match above(&level.doc, &self.shelves, item) {
                        Some(Item::Entity(_)) => return None,
                        Some(Item::Folder(to)) => Some(to),
                        None => None,
                    },
                };
                within.is_none_or(|to| !self.shelves.is_in(to, *id))
            }
        };
        can.then_some((to, shown))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one row of the panel's list, drawn in one place"
    )]
    fn row(
        &mut self,
        ui: &mut Ui,
        list: egui::Id,
        editor: &mut Editor,
        level: &mut Level,
        tree: &Tree,
        row: Row,
        problem: Option<&String>,
    ) -> Response {
        let t = theme(ui);
        let Row {
            item,
            depth,
            parent,
            found,
        } = row;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::hover());
        let response = ui.interact(rect, list.with(item), Sense::click_and_drag());
        let entity = match item {
            Item::Entity(id) => level.doc.entity(id).cloned(),
            Item::Folder(_) => None,
        };
        let label = name_of(&level.doc, &self.shelves, item);
        let on = match item {
            Item::Entity(id) => level.selection.contains(id),
            Item::Folder(id) => level.selection.folder() == Some(id),
        };
        let info = egui::WidgetInfo::selected(egui::Role::ListItem, true, on, &label);
        response.widget_info(|| info.clone());
        if response.has_focus() {
            // The arrows are for the tree, not for going to the next widget.
            let filter = EventFilter {
                vertical_arrows: true,
                horizontal_arrows: true,
                ..EventFilter::default()
            };
            ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
        }
        let carried = load(ui.ctx()).is_some();
        let hot = response.contains_pointer() && !carried;
        let inner = rect.shrink2(Vec2::new(4.0, 0.5));
        let round = CornerRadius::same(space::ROUND);
        if on {
            ui.painter().rect_filled(inner, round, t.selected);
        } else if hot {
            ui.painter().rect_filled(inner, round, t.raised);
        }
        if response.has_focus() {
            ui.painter()
                .rect_stroke(inner, round, Stroke::new(1.0, t.accent), StrokeKind::Inside);
        }
        let y = rect.center().y;
        let left = rect.left() + 10.0 + f32::from(depth) * STEP;
        // Faint lines lead from the parents down to their children.
        for step in 0..depth {
            let x = rect.left() + 16.0 + f32::from(step) * STEP;
            ui.painter().vline(x, rect.y_range(), Stroke::new(1.0, t.line));
        }
        let closed = level.closed.contains(&item) && self.search.trim().is_empty();
        if parent {
            let at = Rect::from_center_size(egui::pos2(left + 6.0, y), Vec2::splat(18.0));
            let fold = ui.interact(at, response.id.with("fold"), Sense::click());
            let icon = if closed { icons::CARET_RIGHT } else { icons::CARET_DOWN };
            let color = if fold.hovered() { t.text } else { t.text_faint };
            sign(ui, at.center(), icon, size::SMALL, color);
            if fold.clicked() {
                self.fold(level, item, !closed);
                if ui.input(|i| i.modifiers.alt) {
                    self.fold_under(level, tree, item, !closed);
                }
            }
        }
        let mut look = Look::of(level, &self.shelves, item, entity.as_deref(), found);
        if let (Item::Entity(id), true) = (item, entity.as_deref().is_some_and(may_differ)) {
            look.differs = !overrides::differences(&editor.catalog, &level.doc, id).is_empty();
        }
        let (icon, color) = match &entity {
            Some(entity) => {
                let (icon, look) = entities::icon(entity);
                (icon, look.color(&t))
            }
            None => (
                if closed || !parent {
                    icons::FOLDER
                } else {
                    icons::FOLDER_OPEN
                },
                t.text_dim,
            ),
        };
        let color = if look.faint() { t.text_faint } else { color };
        sign(ui, egui::pos2(left + 22.0, y), icon, size::ICON, color);
        let text_left = left + 34.0;
        self.columns(ui, level, &response, item, rect, &look, hot);
        if editor.renaming == Some(item) {
            let at = Rect::from_min_max(
                egui::pos2(text_left - 4.0, rect.top()),
                egui::pos2(rect.right() - 46.0, rect.bottom()),
            );
            self.rename(ui, editor, level, item, at);
            return response;
        }
        let mut right = rect.right() - if hot || look.hidden || look.locked { 46.0 } else { 8.0 };
        if let Item::Entity(id) = item
            && !hot
            && !look.hidden
            && !look.locked
            && level.camera.kind == Kind::Flat
            && let Some(z) = order::of(&level.doc, id).filter(|z| *z != 0.0)
        {
            // How far in front it is in 2D.
            let small = theme::regular(size::SMALL);
            let text = ui.painter().text(
                egui::pos2(right - 2.0, y),
                Align2::RIGHT_CENTER,
                super::layers::number(z),
                small,
                t.text_faint,
            );
            right = text.left() - 6.0;
        }
        self.texts(
            ui,
            level,
            &response,
            item,
            entity.as_deref(),
            &label,
            &look,
            problem,
            (text_left, right, y),
        );
        if response.clicked() {
            self.click(level, item, ui.input(|i| i.modifiers));
        }
        if response.double_clicked() {
            level.framing = Some(Framing::Selection);
        }
        if response.secondary_clicked() && !on {
            self.select(level, item);
        }
        if response.drag_started() {
            match item {
                Item::Entity(id) => {
                    let ids = if on { level.selection.ids().to_vec() } else { vec![id] };
                    response.dnd_set_drag_payload(Dragged(ids));
                }
                Item::Folder(id) => response.dnd_set_drag_payload(DraggedFolder(id)),
            }
        }
        if response.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            let count = if on && entity.is_some() {
                level.selection.len()
            } else {
                1
            };
            let mut text = if count == 1 { label } else { format!("{count} entities") };
            if ui.input(|i| i.modifiers.alt) {
                text.push_str(", with the numbers of its place");
            }
            beside_pointer(ui, rect, text);
        }
        response
    }

    /// Opens or closes everything under `item`.
    fn fold_under(&mut self, level: &mut Level, tree: &Tree, item: Item, close: bool) {
        let mut open = vec![item];
        while let Some(item) = open.pop() {
            match item {
                Item::Entity(id) => {
                    let parents = tree.children(id).iter().filter(|&&id| !tree.children(id).is_empty());
                    open.extend(parents.map(|&id| Item::Entity(id)));
                }
                Item::Folder(id) => open.extend(self.shelves.items(id)),
            }
            self.fold(level, item, close);
        }
    }

    /// The eye and the padlock.
    #[expect(
        clippy::too_many_arguments,
        reason = "part of a row, which knows all of this already"
    )]
    fn columns(&mut self, ui: &Ui, level: &mut Level, row: &Response, item: Item, rect: Rect, look: &Look, hot: bool) {
        let t = theme(ui);
        for (column, from_right, on, icons, hint) in [
            (
                Column::Eye,
                EYE,
                look.hidden,
                [icons::EYE, icons::EYE_SLASH],
                "Hide or show in the view; the game isn't changed. Drag down for several, \
                 Alt+click to show only this.",
            ),
            (
                Column::Lock,
                LOCK,
                look.locked,
                [icons::LOCK_OPEN, icons::LOCK],
                "Lock, so clicks in the view go through it. Drag down for several.",
            ),
        ] {
            let sweeping = self.sweep.is_some_and(|s| s.column == column);
            if !on && !hot && !sweeping {
                continue;
            }
            let at = Rect::from_center_size(
                egui::pos2(rect.right() - from_right, rect.center().y),
                Vec2::new(20.0, ROW),
            );
            let button = ui.interact(at, row.id.with(from_right as u32), Sense::click_and_drag());
            let info = egui::WidgetInfo::selected(egui::Role::Button, true, on, hint);
            button.widget_info(|| info.clone());
            let color = match (button.hovered(), on) {
                (true, _) => t.text,
                (false, true) => t.text_dim,
                (false, false) => t.text_faint,
            };
            sign(ui, at.center(), icons[usize::from(on)], size::BODY, color);
            let (pressed, alt, pointer) = ui.input(|i| {
                let at = i.pointer.interact_pos();
                (i.pointer.primary_pressed(), i.modifiers.alt, at)
            });
            if pressed && button.contains_pointer() && self.sweep.is_none() {
                let y = pointer.map_or(at.center().y, |at| at.y);
                let mut sweep = Sweep {
                    column,
                    to: if on { To::Off } else { To::On },
                    y,
                };
                if alt && column == Column::Eye {
                    level.show_only(&self.ids(level, item, true));
                    sweep.to = To::Also;
                } else {
                    self.sweep_row(level, item, sweep);
                }
                self.sweep = Some(sweep);
            }
            if button.clicked() && !pressed && ui.input(|i| i.pointer.interact_pos().is_none()) {
                // By a screen reader or the keyboard.
                let to = if on { To::Off } else { To::On };
                self.sweep_row(level, item, Sweep { column, to, y: 0.0 });
            }
            if self.sweep.is_none() {
                button.on_hover_text(hint);
            }
        }
    }

    /// The name and what is said beside it.
    #[expect(
        clippy::too_many_arguments,
        reason = "part of a row, which knows all of this already"
    )]
    fn texts(
        &mut self,
        ui: &Ui,
        level: &mut Level,
        row: &Response,
        item: Item,
        entity: Option<&Entity>,
        label: &str,
        look: &Look,
        problem: Option<&String>,
        (left, right, y): (f32, f32, f32),
    ) {
        let t = theme(ui);
        let clip = Rect::from_x_y_ranges(left..=right.max(left), row.rect.y_range());
        let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
        let named = entity.is_none_or(|e| e.has("EntityName"));
        let color = match (look.faint(), named) {
            (true, _) => t.text_faint,
            (false, true) => t.text,
            (false, false) => t.text_dim,
        };
        let at = |x: f32| egui::pos2(x, y);
        let body = theme::regular(size::BODY);
        let mut end = painter.text(at(left), Align2::LEFT_CENTER, label, body, color).right();
        if clip.right() < end {
            row.clone().on_hover_text(label);
        }
        let small = theme::regular(size::SMALL);
        if let (Item::Folder(id), true) = (item, level.closed.contains(&item)) {
            let count = self.shelves.entities(id).len().to_string();
            end = painter
                .text(at(end + 8.0), Align2::LEFT_CENTER, count, small.clone(), t.text_faint)
                .right();
        }
        let Item::Entity(id) = item else { return };
        let stage = level.stage_now();
        let missing = stage.and_then(|stage| stage.missing_of(id));
        let missing = missing.map(|file| format!("{file} is missing"));
        // A prefab can be there and damaged.
        let damaged = stage.and_then(|stage| stage.problem(id, "prefab"));
        let damaged = damaged.filter(|why| !why.ends_with("the file is missing"));
        let trouble = damaged.map(str::to_string).or(missing).or_else(|| problem.cloned());
        if let Some(trouble) = &trouble {
            let around = Rect::from_center_size(at((end + 12.0).min(right - 8.0)), Vec2::splat(16.0));
            sign(ui, around.center(), icons::WARNING, size::SMALL, t.warn);
            ui.interact(around, row.id.with("problem"), Sense::hover())
                .on_hover_text(trouble);
            end = around.right();
        }
        if look.differs {
            let dot = at(end + 10.0);
            painter.circle_filled(dot, 2.5, t.accent);
            let around = Rect::from_center_size(dot, Vec2::splat(14.0));
            ui.interact(around, row.id.with("differs"), Sense::hover())
                .on_hover_text("Differs from its prefab");
            end += 14.0;
        }
        if look.added {
            let around = Rect::from_center_size(at(end + 11.0), Vec2::splat(14.0));
            sign(ui, around.center(), icons::PLUS, size::SMALL - 1.0, t.accent);
            ui.interact(around, row.id.with("added"), Sense::hover())
                .on_hover_text("Added here: the prefab it hangs off doesn't have it");
            end += 16.0;
        }
        // What is switched off in the game says so, and a click ends it.
        for (switch, on, text, hint) in [
            (
                "Disabled",
                look.disabled,
                "off",
                "Not in the game until it is switched on. Click to switch it on.",
            ),
            (
                "Hidden",
                look.unseen,
                "hidden",
                "Not drawn in the game until it is shown. Click to show it.",
            ),
        ] {
            if !on {
                continue;
            }
            let text = painter.layout_no_wrap(text.into(), small.clone(), t.text_dim);
            let around = Rect::from_min_size(at(end + 8.0) - Vec2::new(0.0, 7.5), text.size().max(Vec2::splat(15.0)));
            let around = around.expand2(Vec2::new(4.0, 0.0)).translate(Vec2::new(4.0, 0.0));
            let chip = ui.interact(around.intersect(clip), row.id.with(switch), Sense::click());
            let fill = if chip.hovered() { t.active } else { t.line };
            painter.rect_filled(around, CornerRadius::same(space::ROUND), fill);
            painter.galley(around.center() - text.size() / 2.0, text, t.text_dim);
            end = around.right();
            if chip.on_hover_text(hint).clicked() {
                entities::set_off(level, &[id], switch, false);
            }
        }
        if let Some(trouble) = trouble {
            painter.text(at(end + 8.0), Align2::LEFT_CENTER, trouble, small, t.text_faint);
        }
    }

    fn rename(&mut self, ui: &mut Ui, editor: &mut Editor, level: &mut Level, item: Item, at: Rect) {
        let start = self.named != Some(item);
        let before = name_of(&level.doc, &self.shelves, item);
        if start {
            self.named = Some(item);
            self.name.clone_from(&before);
        }
        let edit = TextEdit::singleline(&mut self.name)
            .font(theme::regular(size::BODY))
            .align(Align2::LEFT_CENTER)
            .margin(egui::Margin::symmetric(4, 1));
        // In an area of its own, so the rows below stay where they are.
        let edit = ui
            .new_child(egui::UiBuilder::new().max_rect(at))
            .put(at.shrink2(Vec2::new(0.0, 1.0)), edit);
        if start {
            edit.request_focus();
            // Typing replaces the whole name.
            if let Some(mut state) = egui::text_edit::TextEditState::load(ui.ctx(), edit.id) {
                let all = egui::text::CCursorRange::two(
                    egui::text::CCursor::new(0),
                    egui::text::CCursor::new(self.name.chars().count()),
                );
                state.cursor.set_char_range(Some(all));
                state.store(ui.ctx(), edit.id);
            }
        } else if edit.lost_focus() {
            if !ui.input(|i| i.key_pressed(Key::Escape)) && self.name != before {
                match item {
                    Item::Entity(id) => entities::rename(level, id, &self.name),
                    Item::Folder(id) if !self.name.trim().is_empty() => {
                        let name = self.name.trim();
                        level
                            .doc
                            .edit(format!("Rename {before}"), |tx| folders::rename(tx, id, name));
                    }
                    Item::Folder(_) => {}
                }
            }
            editor.renaming = None;
            self.named = None;
        }
    }
}

/// What a row says about its entity or folder.
struct Look {
    /// In the view.
    hidden: bool,
    locked: bool,
    /// `Disabled` and `Hidden`, of itself.
    disabled: bool,
    unseen: bool,
    /// One of the two of something above it.
    off_above: bool,
    found: bool,
    /// From its prefab.
    differs: bool,
    /// It hangs off an instance, whose prefab doesn't have it.
    added: bool,
}

impl Look {
    fn of(level: &Level, shelves: &Shelves, item: Item, entity: Option<&Entity>, found: bool) -> Self {
        let mut look = Self {
            hidden: false,
            locked: false,
            disabled: false,
            unseen: false,
            off_above: false,
            found,
            differs: false,
            added: false,
        };
        match item {
            Item::Entity(id) if entity.is_some() => {
                let disabled = entities::off(&level.doc, id, "Disabled");
                let hidden = entities::off(&level.doc, id, "Hidden");
                look.hidden = level.hidden.contains(&id);
                look.locked = level.locked.contains(&id);
                (look.disabled, look.unseen) = (disabled.itself, hidden.itself);
                look.off_above = disabled.above || hidden.above;
                let up = entity.and_then(Entity::parent).and_then(|up| level.doc.entity(up));
                look.added = up.is_some_and(|up| up.prefab().is_some());
            }
            Item::Entity(_) => {}
            Item::Folder(id) => {
                let ids = shelves.entities(id);
                look.hidden = !ids.is_empty() && ids.iter().all(|id| level.hidden.contains(id));
                look.locked = !ids.is_empty() && ids.iter().all(|id| level.locked.contains(id));
            }
        }
        look
    }

    fn faint(&self) -> bool {
        self.hidden || self.disabled || self.unseen || self.off_above || !self.found
    }
}

/// Whether an instance of a prefab has anything of its own but its place,
/// which [`overrides::differences`] then looks at closely.
fn may_differ(entity: &Entity) -> bool {
    let place = ["Attached", "Attached3D"];
    entity.prefab().is_some()
        && (entity.components.keys().any(|name| !place.contains(&name.as_str()))
            || entity.extra.contains_key("remove")
            || entity.extra.contains_key("parts"))
}

/// Says beside the pointer what is dragged out of the row at `rect`.
pub fn beside_pointer(ui: &Ui, rect: Rect, text: String) {
    let t = theme(ui);
    let at = ui.input(|i| i.pointer.hover_pos()).unwrap_or(rect.center());
    let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("dragged"));
    let painter = ui.ctx().layer_painter(layer);
    let text = painter.layout_no_wrap(text, theme::medium(size::BODY), t.text);
    let around = Rect::from_min_size(at + Vec2::new(14.0, 4.0), text.size() + Vec2::new(12.0, 6.0));
    let round = CornerRadius::same(space::ROUND);
    painter.rect(around, round, t.raised, Stroke::new(1.0, t.line), StrokeKind::Inside);
    painter.galley(around.min + Vec2::new(6.0, 3.0), text, t.text);
}

fn sign(ui: &Ui, at: Pos2, icon: &str, size: f32, color: Color32) {
    let font = theme::regular(size);
    ui.painter().text(at, Align2::CENTER_CENTER, icon, font, color);
}

/// What is being dragged, if it can go into the list.
fn load(ctx: &egui::Context) -> Option<Load> {
    if let Some(ids) = DragAndDrop::payload::<Dragged>(ctx) {
        return Some(Load::Entities(ids));
    }
    if let Some(folder) = DragAndDrop::payload::<DraggedFolder>(ctx) {
        return Some(Load::Folder(folder.0));
    }
    let files = DragAndDrop::payload::<DraggedFile>(ctx);
    files.filter(|files| !files.1.is_empty()).map(Load::File)
}

/// What can be added to the level in front: the presets, and the prefabs it
/// uses already. It goes to `place`, or where the view looks.
fn add_menu(ui: &mut Ui, editor: &mut Editor, place: Option<stage::Place>) {
    ui.set_max_width(220.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    let Some(level) = editor.level() else { return };
    let prefabs = arrange::prefabs_used(&level.doc);
    let mut group = "";
    for preset in entities::presets(level.camera.kind) {
        if !group.is_empty() && group != preset.group {
            ui.separator();
        }
        group = preset.group;
        if widgets::menu_item(ui, preset.icon, preset.name, None, true).clicked() {
            entities::add_from_menu(editor, preset, place);
            ui.close();
        }
        if preset.group == "Effects" {
            crate::effects::bar::ready_item(ui, editor, place);
        }
    }
    if !prefabs.is_empty() {
        ui.separator();
    }
    for file in prefabs.iter().take(6) {
        let name = file.rsplit('/').next().unwrap_or(file);
        let name = name.strip_suffix(".json").unwrap_or(name);
        if widgets::menu_item(ui, icons::PACKAGE, name, None, true).clicked() {
            entities::add_file(editor, file, place);
            ui.close();
        }
    }
    ui.separator();
    widgets::command_item(ui, editor, "entity.folder");
    let keys = crate::keys::of("entity.add");
    if widgets::menu_item(ui, icons::MAGNIFYING_GLASS, "Find by Name…", keys.as_ref(), true).clicked() {
        editor.palette = Some(Palette::entities().at(place));
        ui.close();
    }
}

/// What others can have in common with the entity selected last, with how
/// many there are.
fn similar_menu(ui: &mut Ui, editor: &mut Editor) {
    ui.set_max_width(260.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    let Some(level) = editor.level() else { return };
    let Some(id) = level.selection.primary() else { return };
    let ways: Vec<_> = similar::ways(&level.doc, id)
        .into_iter()
        .map(|way| (similar::find(&level.doc, &way), way))
        .collect();
    for (found, way) in ways {
        let text = format!("{} ({})", way.text(), found.len());
        let icon = way.icon(editor);
        if widgets::menu_item(ui, icon, &text, None, found.len() > 1).clicked() {
            if let Some(level) = editor.level_mut() {
                similar::select_all(level, id, found);
            }
            ui.close();
        }
    }
}

/// What can be done with the selected entities, for a right click on them.
/// What can be done with an instance and its prefab.
fn prefab_menu(ui: &mut Ui, editor: &mut Editor) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let groups: [&[&str]; 3] = [
        &["prefab.edit", "prefab.open"],
        &["prefab.swap", "prefab.variant"],
        &["prefab.unpack", "prefab.unpack_all"],
    ];
    for (i, group) in groups.iter().enumerate() {
        if i > 0 {
            ui.separator();
        }
        for id in *group {
            widgets::command_item(ui, editor, id);
        }
    }
}

/// What is added goes to `place`, or where the view looks.
pub fn menu(ui: &mut Ui, editor: &mut Editor, place: Option<stage::Place>) {
    ui.set_max_width(260.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    let add = widgets::sub_menu(ui, icons::PLUS, "Add");
    egui::containers::menu::SubMenu::new().show(ui, &add, |ui| add_menu(ui, editor, place));
    if editor.level().is_some_and(|level| level.selection.is_empty()) {
        for id in ["edit.paste", "entity.folder", "edit.select_all"] {
            widgets::command_item(ui, editor, id);
        }
        return;
    }
    let groups: [&[&str]; 5] = [
        &["entity.child", "entity.add_component"],
        &[
            "edit.cut",
            "edit.copy",
            "edit.paste",
            "edit.paste_child",
            "edit.duplicate",
            "edit.delete",
        ],
        &[
            "entity.rename",
            "entity.group",
            "entity.ungroup",
            "entity.attach",
            "entity.detach",
            "entity.folder",
            "timeline.animate",
        ],
        &["view.frame", "entity.only", "entity.hide", "entity.lock"],
        &["entity.disabled", "entity.hidden"],
    ];
    for (i, group) in groups.iter().enumerate() {
        if i > 0 {
            ui.separator();
        }
        for id in *group {
            widgets::command_item(ui, editor, id);
        }
        if i == 2 {
            ui.separator();
            let first = editor.level().and_then(|l| l.doc.entity(l.selection.primary()?));
            if first.is_some_and(|e| e.prefab().is_some()) {
                let line = widgets::sub_menu(ui, icons::PACKAGE, "Prefab");
                egui::containers::menu::SubMenu::new().show(ui, &line, |ui| prefab_menu(ui, editor));
            } else {
                widgets::command_item(ui, editor, "prefab.make");
            }
        }
        if i == 3 {
            let line = widgets::sub_menu(ui, icons::SELECTION_ALL, "Select Similar");
            egui::containers::menu::SubMenu::new().show(ui, &line, |ui| similar_menu(ui, editor));
        }
    }
}
