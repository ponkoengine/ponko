//! The Files panel: the project's assets folder as tiles with pictures or
//! as a list. Files can be dragged into the views and onto fields of the
//! inspector, and files from the system's file manager into the panel.
//!
//! `list.rs` finds what to show, `draw.rs` draws it, `new.rs` makes files.

mod draw;
pub mod list;
mod new;

use std::collections::HashSet;
use std::ops::Range;

use eframe::egui::{
    self, Align, Event, Key, Layout, Modifiers, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use serde::{Deserialize, Serialize};

pub use self::draw::{bytes, ghost};
use self::list::{Item, Query, Sort, State};
pub use self::new::NewFile;
use super::{Panel, PanelDef, Place};
use crate::commands::COMMAND_SHIFT;
use crate::editor::{Editor, Request};
use crate::editors::said;
use crate::import::Target;
use crate::pieces;
use crate::project::AssetKind;
use crate::theme::{size, space, theme};
use crate::{files, icons, rearrange, widgets};

inventory::submit! {
    PanelDef {
        id: "files",
        title: "Files",
        icon: icons::FOLDER,
        place: Place::Bottom,
        order: 10,
        open_by_default: true,
        make: || Box::new(Files::default()),
    }
}

/// Something to do with files, in their menu: other modules add theirs.
pub struct FileAction {
    pub name: &'static str,
    pub icon: &'static str,
    /// Whether it is for files of these kinds together.
    pub fits: fn(&[AssetKind]) -> bool,
    pub run: fn(&mut Editor, &[String]),
}

inventory::collect!(FileAction);

/// What is dragged out of the Files panel: the one under the pointer, all
/// files, and all folders, which only fit into other folders.
pub struct DraggedFile(pub String, pub Vec<String>, pub Vec<String>);

/// The folder of the engine's own shapes, which has no place on the disk.
pub const BUILT_IN: &str = "shape:";
/// Two more folders that are only lists.
const FAVOURITES: &str = "favourites:";
const RECENT: &str = "recent:";

/// How the panel looks, kept for each project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looks {
    /// Rows instead of tiles.
    pub rows: bool,
    /// The side of a tile's picture, in points.
    pub tile: f32,
    pub sort: Sort,
    pub backwards: bool,
    pub favourites: Vec<String>,
    /// Files that were opened or put into a level, the last one first.
    pub recent: Vec<String>,
}

impl Default for Looks {
    fn default() -> Self {
        Self {
            rows: false,
            tile: 64.0,
            sort: Sort::Name,
            backwards: false,
            favourites: Vec::new(),
            recent: Vec::new(),
        }
    }
}

impl Looks {
    /// Notes that `name` was used just now.
    pub fn used(&mut self, name: &str) {
        self.recent.retain(|n| n != name);
        self.recent.insert(0, name.to_string());
        self.recent.truncate(40);
    }

    /// `from`, or what is in it, is called `to` now.
    pub fn renamed(&mut self, from: &str, to: &str) {
        for name in self.favourites.iter_mut().chain(&mut self.recent) {
            if let Some(rest) = name.strip_prefix(from)
                && (rest.is_empty() || rest.starts_with('/'))
            {
                *name = format!("{to}{rest}");
            }
        }
    }
}

#[derive(Default)]
pub struct Files {
    /// The folder shown; empty for the top.
    folder: String,
    search: String,
    /// What is shown, and what it was made from.
    items: Vec<Item>,
    made_from: Option<(u64, String, String, Looks)>,
    /// Folders in the tree that are open.
    open: HashSet<String>,
    picked: HashSet<String>,
    /// The item the keys go on from, and the one Shift selects from.
    at: Option<String>,
    from: Option<String>,
    /// Scroll to `at`.
    show: bool,
    scroll: f32,
    /// The file whose name is being typed, and the name so far.
    renaming: Option<(String, String)>,
    /// A file about to be made, and its name so far.
    making: Option<(&'static NewFile, String)>,
    /// Letters typed to jump to a name, and when.
    typed: (String, f64),
    /// Where the rectangle that selects began, in the content.
    rectangle: Option<Pos2>,
    /// Whether the panel has the keys: it was clicked last.
    keys: bool,
    /// What was selected when the inspector was last told of it.
    told: HashSet<String>,
}

/// Where the tiles or rows go.
#[derive(Clone, Copy)]
struct Grid {
    columns: usize,
    each: Vec2,
    gap: f32,
    /// Around all of them.
    edge: f32,
}

impl Grid {
    fn rows(&self, count: usize) -> usize {
        count.div_ceil(self.columns)
    }

    fn height(&self, count: usize) -> f32 {
        self.rows(count) as f32 * (self.each.y + self.gap) + self.edge * 2.0
    }

    /// Where item `i` is, from the top left of all.
    fn place(&self, i: usize) -> Rect {
        let (row, column) = (i / self.columns, i % self.columns);
        let step = self.each + Vec2::splat(self.gap);
        let at = Pos2::new(column as f32 * step.x, row as f32 * step.y) + Vec2::splat(self.edge);
        Rect::from_min_size(at, self.each)
    }

    /// The items of the rows between two heights.
    fn between(&self, top: f32, bottom: f32, count: usize) -> Range<usize> {
        let step = self.each.y + self.gap;
        let row = |y: f32| ((y - self.edge) / step).floor().max(0.0) as usize;
        let first = (row(top) * self.columns).min(count);
        first..((row(bottom) + 1) * self.columns).min(count)
    }
}

impl Files {
    /// Has the keys go to it, as if it was clicked.
    pub fn focus(&mut self) {
        self.keys = true;
    }

    /// Brings the list up to date.
    fn look(&mut self, editor: &Editor) {
        let Some(project) = &editor.project else {
            self.items.clear();
            self.made_from = None;
            return;
        };
        // A folder that is gone, or another project's.
        while !self.folder.is_empty() && !self.folder.ends_with(':') && project.asset(&self.folder).is_none() {
            self.folder = parent(&self.folder).to_string();
        }
        let looks = &editor.workspace.files;
        let same = self
            .made_from
            .as_ref()
            .is_some_and(|(revision, folder, search, before)| {
                *revision == project.revision && *folder == self.folder && *search == self.search && before == looks
            });
        if same {
            return;
        }
        self.items = list::items(project, &self.folder, &Query::parse(&self.search), looks);
        let there: HashSet<&str> = self.items.iter().map(|i| i.name.as_str()).collect();
        self.picked.retain(|name| there.contains(name.as_str()));
        self.made_from = Some((
            project.revision,
            self.folder.clone(),
            self.search.clone(),
            looks.clone(),
        ));
    }

    fn go_to(&mut self, folder: &str) {
        self.folder = folder.to_string();
        self.search.clear();
        self.picked.clear();
        (self.at, self.from) = (None, None);
        self.scroll = 0.0;
        self.making = None;
        // The way there is open in the tree.
        let mut up = folder;
        while !up.is_empty() {
            up = parent(up);
            self.open.insert(up.to_string());
        }
    }

    /// The names of the selected files and folders, in the order shown.
    fn chosen(&self) -> Vec<String> {
        let picked = self.items.iter().filter(|i| self.picked.contains(&i.name));
        picked.map(|i| i.name.clone()).collect()
    }

    fn pick(&mut self, name: &str) {
        self.picked = HashSet::from([name.to_string()]);
        (self.at, self.from) = (Some(name.to_string()), Some(name.to_string()));
    }

    fn index_of(&self, name: Option<&String>) -> Option<usize> {
        self.items.iter().position(|i| Some(&i.name) == name)
    }

    /// Selects what a click on item `i` with these keys held selects.
    fn click(&mut self, i: usize, keys: Modifiers) {
        let name = self.items[i].name.clone();
        if keys.shift {
            let from = self.index_of(self.from.as_ref()).unwrap_or(i);
            let range = from.min(i)..=from.max(i);
            let names = self.items[range].iter().map(|i| i.name.clone());
            if keys.command {
                self.picked.extend(names);
            } else {
                self.picked = names.collect();
            }
            self.at = Some(name);
        } else if keys.command {
            if !self.picked.remove(&name) {
                self.picked.insert(name.clone());
            }
            (self.at, self.from) = (Some(name.clone()), Some(name));
        } else {
            self.pick(&name);
        }
    }

    fn open_item(&mut self, editor: &mut Editor, item: &Item) {
        match item.state {
            _ if item.folder => self.go_to(&item.name),
            State::Missing => self.search = list::search_uses(&item.name),
            State::Code => files::open_outside(editor, &item.name),
            _ if item.is_built_in() => editor.request(Request::Preview(item.name.clone())),
            _ => {
                self.list_for_preview(editor);
                editor.request(Request::Open(item.name.clone()));
            }
        }
    }

    fn start_rename(&mut self, name: &str) {
        self.renaming = Some((name.to_string(), list::title(name).to_string()));
        self.pick(name);
        self.show = true;
    }

    /// The folder new files go into.
    fn real_folder(&self) -> &str {
        if self.folder.ends_with(':') { "" } else { &self.folder }
    }

    /// The keys that are the panel's while it was clicked last.
    fn keys(&mut self, ui: &Ui, editor: &mut Editor, grid: Grid) {
        let typing = ui.ctx().text_edit_focused() || self.renaming.is_some() || self.making.is_some();
        if !self.keys || typing || editor.is_covered() || editor.leaving.is_some() {
            return;
        }
        editor.has_keys(ui.ctx());
        let count = self.items.len();
        let at = self.index_of(self.at.as_ref());
        let page = (ui.available_height() / (grid.each.y + grid.gap)).max(1.0) as isize;
        let pressed = |key: Key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let mut to = None;
        let mut extend = false;
        let columns = grid.columns as isize;
        for (key, by) in [
            (Key::ArrowLeft, -1),
            (Key::ArrowRight, 1),
            (Key::ArrowUp, -columns),
            (Key::ArrowDown, columns),
            (Key::PageUp, -columns * page),
            (Key::PageDown, columns * page),
            (Key::Home, -(count as isize)),
            (Key::End, count as isize),
        ] {
            let shift = ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, key));
            if shift || pressed(key) {
                extend = shift;
                let next = at.map_or(0, |at| at as isize + by);
                to = Some(next.clamp(0, (count as isize - 1).max(0)) as usize);
            }
        }
        if let Some(to) = to.filter(|_| count > 0) {
            let keys = if extend { Modifiers::SHIFT } else { Modifiers::NONE };
            self.click(to, keys);
            self.show = true;
            return;
        }
        if pressed(Key::Enter)
            && let Some(item) = at.and_then(|at| self.items.get(at)).cloned()
        {
            self.open_item(editor, &item);
        }
        if pressed(Key::Escape) {
            self.picked.clear();
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
            self.picked = self.items.iter().map(|i| i.name.clone()).collect();
        }
        let back = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Backspace));
        if !back && pressed(Key::Backspace) {
            if self.search.is_empty() {
                let from = self.folder.clone();
                self.go_to(parent(&from));
                self.pick(&from);
            } else {
                self.search.clear();
            }
        }
        let real = |files: &Self| {
            let items = files
                .items
                .iter()
                .filter(|i| files.picked.contains(&i.name) && i.is_real());
            items.map(|i| i.name.clone()).collect::<Vec<_>>()
        };
        if back || pressed(Key::Delete) {
            let names = real(self);
            if !names.is_empty() {
                rearrange::delete(editor, names);
            }
        }
        if pressed(Key::F2)
            && let [name] = real(self).as_slice()
        {
            self.start_rename(name);
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::ALT, Key::F12))
            && let [name] = self.chosen().as_slice()
        {
            find_uses(editor, name);
        }
        // The one with more keys first.
        for (keys, redo) in [(COMMAND_SHIFT, true), (Modifiers::COMMAND, false)] {
            if ui.input_mut(|i| i.consume_key(keys, Key::Z)) {
                rearrange::undo(editor, redo);
            }
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::D)) {
            self.duplicate(editor, &real(self));
        }
        if self.typed.0.is_empty() && pressed(Key::Space) {
            self.preview(editor);
        }
        self.jump(ui);
    }

    fn duplicate(&mut self, editor: &mut Editor, names: &[String]) {
        let copies = files::duplicate(editor, names);
        if let [one] = copies.as_slice() {
            self.look(editor);
            self.start_rename(one);
        } else if !copies.is_empty() {
            self.picked = copies.into_iter().collect();
        }
    }

    fn preview(&self, editor: &mut Editor) {
        let at = self.at.clone().filter(|at| self.picked.contains(at));
        if let Some(name) = at.or_else(|| self.chosen().into_iter().next())
            && !self.items.iter().any(|i| i.name == name && i.folder)
        {
            self.list_for_preview(editor);
            editor.request(Request::Preview(name));
        }
    }

    /// The arrow keys go through all that is shown here.
    fn list_for_preview(&self, editor: &mut Editor) {
        let files = self.items.iter().filter(|i| !i.folder && i.state != State::Code);
        editor.preview_among = files.map(|i| i.name.clone()).collect();
    }

    /// Goes to the name that begins with what is typed.
    fn jump(&mut self, ui: &Ui) {
        let (now, text) = ui.input(|i| {
            let text = i.events.iter().filter_map(|event| match event {
                Event::Text(text) => Some(text.as_str()),
                _ => None,
            });
            (i.time, text.collect::<String>())
        });
        if now - self.typed.1 > 1.0 {
            self.typed.0.clear();
        }
        if text.trim().is_empty() && self.typed.0.is_empty() {
            return;
        }
        if text.is_empty() {
            return;
        }
        self.typed.0.push_str(&text.to_lowercase());
        self.typed.1 = now;
        let begins = |i: &&Item| i.title.to_lowercase().starts_with(&self.typed.0);
        if let Some(name) = self.items.iter().find(begins).map(|i| i.name.clone()) {
            self.pick(&name);
            self.show = true;
        }
    }

    /// The way from the top to the folder shown, each part to click.
    fn path(&mut self, ui: &mut Ui, editor: &mut Editor, room: f32) {
        let t = theme(ui);
        let top = editor.project.as_ref().map_or("assets", |p| p.name.as_str());
        let mut parts = vec![(top.to_string(), String::new())];
        if let Some(used) = Query::parse(&self.search).used() {
            parts = vec![(format!("What uses {}", list::title(used)), self.folder.clone())];
        } else if !self.search.is_empty() {
            let what = match self.items.len() {
                0 => "Nothing found".to_string(),
                1 => "1 found".to_string(),
                many => format!("{many} found"),
            };
            parts = vec![(what, self.folder.clone())];
        } else if self.folder.ends_with(':') {
            parts.push((special_title(&self.folder).to_string(), self.folder.clone()));
        } else {
            let mut so_far = String::new();
            for name in self.folder.split('/').filter(|p| !p.is_empty()) {
                if !so_far.is_empty() {
                    so_far.push('/');
                }
                so_far.push_str(name);
                parts.push((name.to_string(), so_far.clone()));
            }
        }
        // The last ones matter most.
        let width = |text: &str| text.chars().count() as f32 * 7.5 + 26.0;
        let mut left = room;
        let mut first = parts.len() - 1;
        for i in (0..parts.len()).rev() {
            left -= width(&parts[i].0);
            if left < 0.0 && i + 1 < parts.len() {
                break;
            }
            first = i;
        }
        let mut to = None;
        ui.spacing_mut().item_spacing.x = 0.0;
        if first > 0 {
            let up = widgets::icon_button(ui, icons::CARET_LEFT, false, &parts[first - 1].0);
            if up.clicked() {
                to = Some(parts[first - 1].1.clone());
            }
        }
        for (i, (name, folder)) in parts.iter().enumerate().skip(first) {
            let last = i + 1 == parts.len();
            if i > first {
                let caret = RichText::new(icons::CARET_RIGHT).size(size::SMALL);
                ui.label(caret.color(t.text_faint));
            }
            let color = if last { t.text } else { t.text_dim };
            let button = egui::Button::new(RichText::new(name).color(color)).frame_when_inactive(false);
            let response = ui.add(button.truncate());
            if !folder.ends_with(':') && self.search.is_empty() {
                editor.drop_spot(response.rect, Target::Folder(folder.clone()));
                take_drop(ui, editor, &response, folder);
            }
            if response.clicked() {
                to = Some(folder.clone());
            }
        }
        if let Some(to) = to {
            self.go_to(&to);
        }
    }

    fn bar(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let width = ui.available_width();
        widgets::toolbar(ui, |ui| {
            let search = if width > 620.0 {
                220.0
            } else {
                (width * 0.32).clamp(90.0, 170.0)
            };
            let slider = width > 760.0 && !editor.workspace.files.rows;
            let right = search + 130.0 + if slider { 86.0 } else { 0.0 };
            self.path(ui, editor, width - right - 24.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                self.new_menu(ui, editor);
                let looks = &mut editor.workspace.files;
                let (icon, hint) = if looks.rows {
                    (icons::SQUARES_FOUR, "Show pictures")
                } else {
                    (icons::LIST_BULLETS, "Show a list")
                };
                if widgets::icon_button(ui, icon, false, hint).clicked() {
                    looks.rows = !looks.rows;
                }
                if slider {
                    ui.spacing_mut().slider_width = 74.0;
                    let range = egui::Slider::new(&mut looks.tile, 40.0..=200.0).show_value(false);
                    ui.add(range).on_hover_text("How large the pictures are");
                }
                let hint = if search > 200.0 { "Search files" } else { "Search" };
                let box_ = widgets::search(ui, &mut self.search, hint, search);
                box_.clone().on_hover_ui(|ui| {
                    ui.label("Words of the name, and these:");
                    let small = |text: &str| RichText::new(text).size(size::SMALL);
                    for (word, means) in [
                        ("kind:sound", "only sounds, or another kind"),
                        ("unused", "nothing names them"),
                        ("missing", "named somewhere, but not there"),
                        ("changed", "since the last commit"),
                        ("broken", "can't be read"),
                    ] {
                        ui.horizontal(|ui| {
                            ui.label(small(word).monospace().color(theme(ui).accent));
                            ui.label(small(means));
                        });
                    }
                });
                if box_.changed() {
                    self.scroll = 0.0;
                }
                if box_.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !self.items.is_empty() {
                    // On from here with the arrow keys.
                    self.click(0, Modifiers::NONE);
                    self.keys = true;
                }
            });
        });
    }

    /// The items, as tiles or rows.
    fn grid(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let looks = editor.workspace.files.clone();
        let edge = if looks.rows { space::S } else { space::M };
        let width = ui.available_width() - 10.0;
        let grid = if looks.rows {
            self.header(ui, editor);
            Grid {
                columns: 1,
                each: Vec2::new(width - edge * 2.0, space::ROW + 2.0),
                gap: 0.0,
                edge,
            }
        } else {
            let each = Vec2::new((looks.tile + 26.0).max(84.0), looks.tile + 36.0);
            let gap = space::S;
            let columns = (((width - edge * 2.0 + gap) / (each.x + gap)) as usize).max(1);
            Grid {
                columns,
                each,
                gap,
                edge,
            }
        };
        self.keys(ui, editor, grid);
        // The one being made comes before all others.
        let extra = usize::from(self.making.is_some());
        let count = self.items.len() + extra;
        let mut area = ScrollArea::vertical().auto_shrink(false).id_salt("files");
        if self.show {
            self.show = false;
            if let Some(i) = self.index_of(self.at.as_ref()) {
                let at = grid.place(i + extra);
                let room = ui.available_height();
                let to = self
                    .scroll
                    .clamp((at.bottom() + edge - room).min(at.top() - edge), at.top() - edge);
                area = area.vertical_scroll_offset(to.max(0.0));
            }
        }
        if self.making.is_some() {
            area = area.vertical_scroll_offset(0.0);
        }
        let shown = area.show_viewport(ui, |ui, view| {
            ui.set_height(grid.height(count));
            ui.set_width(ui.available_width());
            let zero = ui.min_rect().min;
            let behind = Rect::from_min_size(zero + view.min.to_vec2(), view.size());
            let ground = ui.interact(behind, ui.scope_id().with("ground"), Sense::click_and_drag());
            for i in grid.between(view.top(), view.bottom(), count) {
                let place = grid.place(i).translate(zero.to_vec2());
                if i < extra {
                    self.making(ui, editor, place, looks.rows);
                    continue;
                }
                let item = self.items[i - extra].clone();
                if looks.rows {
                    self.row(ui, editor, i - extra, &item, place);
                } else {
                    self.tile(ui, editor, i - extra, &item, place);
                }
            }
            self.rectangle(ui, &ground, grid, zero, count - extra);
            if ground.clicked() && !ui.input(|i| i.modifiers.command || i.modifiers.shift) {
                self.picked.clear();
            }
            ground.context_menu(|ui| self.ground_menu(ui, editor));
        });
        self.scroll = shown.state.unclamped_offset().y;
    }

    /// Selects with a rectangle pulled up on the ground.
    fn rectangle(&mut self, ui: &Ui, ground: &egui::Response, grid: Grid, zero: Pos2, count: usize) {
        if ground.drag_started_by(egui::PointerButton::Primary) {
            let from = ui.input(|i| i.pointer.press_origin());
            self.rectangle = from.map(|at| at - zero.to_vec2());
        }
        let Some(from) = self.rectangle else { return };
        if !ground.dragged() {
            self.rectangle = None;
            return;
        }
        let Some(to) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let rect = Rect::from_two_pos(from, to - zero.to_vec2());
        let near = grid.between(rect.top(), rect.bottom(), count);
        let inside = near.filter(|i| grid.place(*i).shrink(4.0).intersects(rect));
        self.picked = inside.map(|i| self.items[i].name.clone()).collect();
        let t = theme(ui);
        let shown = rect.translate(zero.to_vec2());
        let line = Stroke::new(1.0, t.accent);
        ui.painter()
            .rect(shown, 2.0, t.accent.gamma_multiply(0.12), line, StrokeKind::Inside);
        // Beyond the edge, it scrolls along.
        let clip = ui.clip_rect();
        let beyond = (to.y - clip.bottom()).max(0.0) - (clip.top() - to.y).max(0.0);
        if beyond != 0.0 {
            ui.scroll_with_delta(Vec2::new(0.0, -beyond * 0.2));
            ui.ctx().request_repaint();
        }
    }

    fn ground_menu(&mut self, ui: &mut Ui, editor: &mut Editor) {
        if self.folder.ends_with(':') {
            return;
        }
        self.new_items(ui, editor);
        ui.separator();
        if widgets::menu_item(ui, icons::FOLDER_OPEN, "Show in File Manager", None, true).clicked() {
            if let Some(project) = &editor.project {
                editor.request(Request::Reveal(project.file(&self.folder)));
            }
            ui.close();
        }
    }

    /// What there is to say where nothing is shown.
    fn nothing(&mut self, ui: &mut Ui, editor: &mut Editor) {
        if !self.search.is_empty() {
            let query = Query::parse(&self.search);
            let (title, text) = match query.used() {
                Some(name) => (
                    format!("Nothing uses {}", list::title(name)),
                    "No level, prefab or line of code names it.",
                ),
                None if self.search.trim() == "unused" => (
                    "Nothing is unused".into(),
                    "Every file is named by a level, a prefab or the code.",
                ),
                None if self.search.trim() == "missing" => {
                    ("Nothing is missing".into(), "Every file that is named is there.")
                }
                None => ("Nothing found".into(), "No file in the project fits this search."),
            };
            widgets::empty(ui, icons::MAGNIFYING_GLASS, &title, text, |ui| {
                if widgets::button(ui, icons::X, "Clear the search").clicked() {
                    self.search.clear();
                }
            });
            return;
        }
        match self.folder.as_str() {
            FAVOURITES => {
                let text = "Right click a file or a folder to add it to the favourites.";
                widgets::empty(ui, icons::STAR, "No favourites yet", text, |_| {});
            }
            RECENT => {
                let text = "Files you open or put into a level show up here.";
                widgets::empty(ui, icons::CLOCK, "Nothing used yet", text, |_| {});
            }
            "" => {
                let text = "Drop images, models and sounds here from your file manager.";
                widgets::empty(ui, icons::TRAY_ARROW_DOWN, "No files yet", text, |ui| {
                    if widgets::main_button(ui, icons::SPARKLE, "Add a small free set to start with").clicked() {
                        files::add_starter(editor);
                    }
                });
            }
            _ => {
                let text = "Drop files here from your file manager.";
                widgets::empty(ui, icons::FOLDER_OPEN, "An empty folder", text, |_| {});
            }
        }
    }
}

impl Panel for Files {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        self.look(editor);
        if let Some(shown) = editor.show_in_files.take() {
            if let Some(uses) = shown.strip_prefix("uses:") {
                self.search = list::search_uses(uses);
            } else {
                self.go_to(parent(&shown));
                self.look(editor);
                self.pick(&shown);
                self.show = true;
            }
        }
        editor.import.folder = self.real_folder().to_string();
        let whole = ui.available_rect_before_wrap();
        editor.drop_spot(whole, Target::Folder(self.real_folder().to_string()));
        if let Some(at) = ui.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten()) {
            // Not where a menu or the palette lies over it.
            let on_top = ui.ctx().layer_id_at(at) == Some(ui.layer_id());
            self.keys = whole.contains(at) && on_top;
        }
        // What was dragged out of here is let go elsewhere: Delete is for the
        // thing in the level then, not for its file.
        if let Some(at) = ui.input(|i| i.pointer.any_released().then(|| i.pointer.interact_pos()).flatten()) {
            self.keys &= whole.contains(at);
        }
        self.bar(ui, editor);
        self.look(editor);
        self.footer(ui, editor);
        if whole.width() > 560.0 {
            self.tree(ui, editor);
        }
        if self.items.is_empty() && self.making.is_none() || self.is_untouched(editor) {
            let rest = ui.available_rect_before_wrap();
            let ground = ui.interact(rest, ui.scope_id().with("empty"), Sense::click());
            ground.context_menu(|ui| self.ground_menu(ui, editor));
            self.nothing(ui, editor);
        } else {
            self.grid(ui, editor);
        }
        let clicked = self.keys && ui.input(|i| i.pointer.any_released());
        if self.keys && (clicked || self.told != self.picked) {
            self.told.clone_from(&self.picked);
            let chosen = self.chosen();
            let some = editor.project.as_ref().is_some_and(|p| said::has_settings(p, &chosen));
            editor.chosen_files = if some { chosen } else { Vec::new() };
        }
        let over = editor.dropping_over();
        if let Some(Target::Folder(_)) = over {
            let t = theme(ui);
            ui.painter()
                .rect_stroke(whole.shrink(1.0), 0.0, Stroke::new(2.0, t.accent), StrokeKind::Inside);
        }
    }
}

impl Files {
    /// Whether the project has nothing but its first level yet.
    fn is_untouched(&self, editor: &Editor) -> bool {
        let files = editor.project.as_ref().map_or(&[][..], |p| p.assets.as_slice());
        files.is_empty() && self.folder.is_empty() && self.search.is_empty() && self.making.is_none()
    }
}

/// Lists what uses `name` in a panel of its own.
fn find_uses(editor: &mut Editor, name: &str) {
    editor.files.uses_of = Some(name.to_string());
    editor.request(Request::Panel("uses"));
}

/// Moves what is dropped on `response` into `folder`.
fn take_drop(ui: &Ui, editor: &mut Editor, response: &egui::Response, folder: &str) {
    let Some(over) = response.dnd_hover_payload::<DraggedFile>() else {
        return;
    };
    let names = [over.2.as_slice(), over.1.as_slice()].concat();
    let project = editor.project.as_ref();
    let moves = |name: &String| {
        // Not what is in a model.
        let real = pieces::file(name) == name && project.is_some_and(|p| p.asset(name).is_some());
        real && parent(name) != folder && *name != folder
    };
    let names: Vec<String> = names.into_iter().filter(moves).collect();
    if names.is_empty() {
        return;
    }
    let line = Stroke::new(1.5, theme(ui).accent);
    let round = egui::CornerRadius::same(space::ROUND);
    ui.painter().rect_stroke(response.rect, round, line, StrokeKind::Inside);
    if response.dnd_release_payload::<DraggedFile>().is_some() {
        rearrange::move_into(editor, &names, folder);
    }
}

/// The folder that `name` is in.
pub fn parent(name: &str) -> &str {
    name.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn special_title(folder: &str) -> &'static str {
    match folder {
        FAVOURITES => "Favourites",
        RECENT => "Recent",
        _ => "Built-in shapes",
    }
}
