//! The tabs of the window: panels, levels and other assets, which can be
//! dragged into any arrangement. The arrangement is kept per project.

use std::collections::HashMap;

use eframe::egui::{
    self, CornerRadius, DragAndDrop, Id, LayerId, Order, Rect, RichText, Stroke, StrokeKind, Ui, Vec2, WidgetText,
};
use egui_dock::tab_viewer::OnCloseResponse;
use egui_dock::{DockState, Node, NodeIndex, NodePath, Split, SurfaceIndex, TabViewer};
use serde::{Deserialize, Serialize};

use crate::editor::{Editor, Leaving, Request};
use crate::editors::{self, AssetEditor};
use crate::panels::hierarchy::Dragged;
use crate::panels::{self, Panel, Place};
use crate::project::{AssetKind, kind_of};
use crate::theme::{self, size, space, theme};
use crate::{files, icons, level_view, widgets};

/// What a tab shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tab {
    /// A panel by its id.
    Panel(String),
    /// A level by its name.
    Level(String),
    /// Another asset by its name.
    Asset(String),
    /// The middle while nothing is open there.
    Welcome,
}

/// The panels and asset editors that are open, with their state.
#[derive(Default)]
pub struct Open {
    panels: HashMap<String, Box<dyn Panel>>,
    assets: HashMap<String, Box<dyn AssetEditor>>,
    /// Assets whose tabs go away after this frame.
    closed: Vec<String>,
    /// The tab that was in front before the running game.
    before_game: Option<Tab>,
}

/// The arrangement a project starts with: the hierarchy left, the
/// inspector right, files and log below, the levels in the middle. A 3D
/// game has no use for the list of layers.
pub fn first_layout(size: egui::Vec2, solid: bool) -> DockState<Tab> {
    let tabs = |place: Place| -> Vec<Tab> {
        let list = panels::all()
            .into_iter()
            .filter(|p| p.place == place && p.open_by_default && !(solid && p.id == "layers"));
        list.map(|p| Tab::Panel(p.id.to_string())).collect()
    };
    let part = |points: f32, of: f32| (points / of.max(1.0)).clamp(0.12, 0.45);
    let mut dock = DockState::new(vec![Tab::Welcome]);
    let tree = dock.main_surface_mut();
    let mut middle = NodeIndex::root();
    let right = tabs(Place::Right);
    if !right.is_empty() {
        [middle, _] = tree.split_right(middle, 1.0 - part(320.0, size.x), right);
    }
    let left = tabs(Place::Left);
    if !left.is_empty() {
        [middle, _] = tree.split_left(middle, part(250.0, size.x - 320.0), left);
    }
    let bottom = tabs(Place::Bottom);
    if !bottom.is_empty() {
        tree.split_below(middle, 1.0 - part(300.0, size.y), bottom);
    }
    dock
}

/// Whether panel `id` is opened among the levels.
fn in_middle(id: &str) -> bool {
    panels::find(id).is_some_and(|p| p.place == Place::Middle)
}

/// Brings `tab` to the front, opening it in the middle if it isn't open.
pub fn show(dock: &mut DockState<Tab>, tab: Tab) {
    if let Some(at) = dock.find_tab(&tab) {
        let _ = dock.set_active_tab(at);
        return;
    }
    let middle = matches!(&tab, Tab::Panel(id) if in_middle(id));
    if let Tab::Panel(id) = &tab
        && !middle
    {
        // Beside another panel of its place, if there is one.
        let place = panels::find(id).map(|p| p.place);
        let beside = panels::all()
            .into_iter()
            .filter(|p| Some(p.place) == place && p.id != id)
            .find_map(|p| dock.find_tab(&Tab::Panel(p.id.to_string())));
        if let Some(at) = beside {
            dock.set_focused_node_and_surface(at.node_path());
            dock.push_to_focused_leaf(tab);
            return;
        }
    } else {
        if !middle && let Some((_, welcome)) = dock.iter_all_tabs_mut().find(|(_, open)| **open == Tab::Welcome) {
            *welcome = tab;
            return;
        }
        let beside = dock.find_tab_from(|open| !matches!(open, Tab::Panel(_)));
        if let Some(at) = beside {
            dock.set_focused_node_and_surface(at.node_path());
            dock.push_to_focused_leaf(tab);
            return;
        }
    }
    dock.push_to_first_leaf(tab);
}

fn game() -> Tab {
    Tab::Panel("game".into())
}

/// Brings the running game to the front, among the levels or where somebody
/// moved it.
pub fn show_game(dock: &mut DockState<Tab>, open: &mut Open) {
    let beside = dock
        .find_tab(&game())
        .or_else(|| dock.find_tab_from(|open| !matches!(open, Tab::Panel(_))));
    let leaf = beside.and_then(|at| dock.leaf(at.node_path()).ok());
    let front = leaf.and_then(|leaf| leaf.tabs.get(leaf.active.0)).cloned();
    if front != Some(game()) {
        open.before_game = front;
    }
    show(dock, game());
}

/// Whether the game's tab stays without a game: where it has a place of its
/// own, not among the levels.
fn game_has_place(dock: &DockState<Tab>) -> bool {
    let leaf = dock.find_tab(&game()).and_then(|at| dock.leaf(at.node_path()).ok());
    leaf.is_some_and(|leaf| leaf.tabs.iter().all(|tab| matches!(tab, Tab::Panel(_))))
}

/// Opens one more panel `id`, below the first.
pub fn another(dock: &mut DockState<Tab>, id: &str) {
    let first = Tab::Panel(id.to_string());
    let Some(at) = dock.find_tab(&first) else {
        return show(dock, first);
    };
    let free = (2..).map(|n| Tab::Panel(format!("{id}#{n}")));
    if let Some(tab) = free.into_iter().find(|tab| dock.find_tab(tab).is_none()) {
        dock.split(at.node_path(), Split::Below, 0.5, Node::leaf(tab));
    }
}

/// Gives the tabs of asset `from`, or of all in folder `from`, their new
/// names.
pub fn rename(dock: &mut DockState<Tab>, open: &mut Open, from: &str, to: &str) {
    for (_, tab) in dock.iter_all_tabs_mut() {
        if let Tab::Level(name) | Tab::Asset(name) = tab
            && let Some(rest) = name.strip_prefix(from)
            && (rest.is_empty() || rest.starts_with('/'))
        {
            // An asset's editor is made anew for the new name.
            open.assets.remove(name.as_str());
            *name = format!("{to}{rest}");
        }
    }
}

/// Shows the asset called `name` in its editor.
pub fn open_asset(editor: &mut Editor, dock: &mut DockState<Tab>, name: &str) {
    editor.workspace.files.used(name);
    match kind(editor, name) {
        // A shape that is built in has nothing to set.
        _ if name.contains(':') => editor.request(Request::Preview(name.to_string())),
        AssetKind::Level | AssetKind::Prefab | AssetKind::Effect => match editor.load_level(name) {
            Ok(()) => {
                editor.sheets.front = None;
                show(dock, Tab::Level(name.to_string()));
            }
            Err(error) => {
                let weight = crate::log::Level::Error;
                editor.toast(weight, format!("Can't open {name}: {error}"));
                // There a click leads to the line.
                editor.log.say(weight, format!("{name}: {error}"));
            }
        },
        kind if editors::for_kind(kind).is_some() => {
            editor.sheets.front = Some(name.to_string());
            show(dock, Tab::Asset(name.to_string()));
        }
        AssetKind::Model | AssetKind::Terrain => {
            editor.request(Request::Preview(name.to_string()));
        }
        AssetKind::Timeline => crate::timelines::open(editor, name),
        AssetKind::Scatter => editor.request(Request::Panel(crate::scatter::SCATTER)),
        _ if is_language(editor, name) => {
            editor.texts.choose(crate::texts::folder_of(name).to_string());
            editor.request(Request::Panel("texts"));
        }
        // What the system has for it.
        _ => files::open_outside(editor, &format!("assets/{name}")),
    }
}

/// Whether asset `name` has the texts of one language.
fn is_language(editor: &Editor, name: &str) -> bool {
    let facts = editor.project.as_ref().and_then(|p| p.index.facts(name));
    facts.is_some_and(|facts| facts.language)
}

/// The kind of asset `name`, by what is in it.
fn kind(editor: &Editor, name: &str) -> AssetKind {
    editor.project.as_ref().map_or_else(|| kind_of(name), |p| p.kind(name))
}

/// Draws all tabs into `ui`.
/// What is dragged from the hierarchy into the files becomes a prefab.
fn make_prefab(ui: &Ui, editor: &mut Editor, whole: Rect) {
    let Some(dragged) = DragAndDrop::payload::<Dragged>(ui.ctx()) else {
        return;
    };
    let Some(at) = ui.input(|i| i.pointer.latest_pos()).filter(|at| whole.contains(*at)) else {
        return;
    };
    let t = theme(ui);
    let painter = ui
        .ctx()
        .layer_painter(LayerId::new(Order::Tooltip, Id::unique("prefab drop")));
    let round = CornerRadius::same(space::ROUND);
    painter.rect_stroke(whole.shrink(2.0), round, Stroke::new(1.5, t.accent), StrokeKind::Inside);
    let text = format!("{}  Make a prefab", icons::PACKAGE);
    let text = painter.layout_no_wrap(text, theme::regular(size::BODY), t.text);
    // Under the name of what is dragged.
    let card = Rect::from_min_size(at + Vec2::new(14.0, 34.0), text.size() + Vec2::new(16.0, 10.0));
    painter.rect(card, round, t.raised, Stroke::new(1.0, t.line), StrokeKind::Inside);
    painter.galley(card.min + Vec2::new(8.0, 5.0), text, t.text);
    if ui.input(|i| i.pointer.any_released()) {
        DragAndDrop::clear_payload(ui.ctx());
        if let Some(level) = editor.level_mut() {
            level.selection.set(dragged.0.iter().copied());
        }
        editor.request(Request::Command("prefab.make"));
    }
}

pub fn ui(ui: &mut Ui, editor: &mut Editor, dock: &mut DockState<Tab>, open: &mut Open) {
    let style = theme::dock_style(ui.ctx());
    egui_dock::DockArea::new(dock)
        .style(style)
        .show_leaf_close_all_buttons(false)
        .show_leaf_collapse_buttons(false)
        .show_inside(ui, &mut Tabs { editor, open });
}

/// What a page is laid out for at the least, in points.
const LEAST_WIDTH: f32 = 200.0;

struct Tabs<'a> {
    editor: &'a mut Editor,
    open: &'a mut Open,
}

impl Tabs<'_> {
    /// `tab` was clicked: undo is for the page in it, or for the level.
    fn undo_is_for(&mut self, tab: &Tab) {
        if crate::timelines::pressed(self.editor, tab) {
            return;
        }
        match tab {
            Tab::Asset(name) => self.editor.sheets.front = Some(name.clone()),
            Tab::Level(_) => self.editor.sheets.front = None,
            // They show the menu or the theme that is in front.
            Tab::Panel(id) if id != "layers" && crate::menus::has_panels(self.editor) => {}
            Tab::Panel(id) if matches!(id.as_str(), "hierarchy" | "inspector" | "layers") => {
                self.editor.sheets.front = None;
            }
            _ => {}
        }
    }
}

impl TabViewer for Tabs<'_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> Id {
        Id::unique(("tab", &*tab))
    }

    fn title(&mut self, tab: &mut Tab) -> WidgetText {
        let (icon, name, changed) = match tab {
            Tab::Panel(id) => panels::find(id).map_or((icons::QUESTION, id.clone(), false), |p| {
                let number = panels::number(id).map_or(String::new(), |n| format!(" {n}"));
                (p.icon, format!("{}{number}", p.title), false)
            }),
            Tab::Level(name) => {
                let level = |name: &str| self.editor.level_named(name);
                let mut title = level(name).map_or(name.as_str(), |l| l.title()).to_string();
                // The prefab that is edited in it is a part of it.
                let shown = self.editor.innermost(name);
                if let Some(inner) = level(&shown).filter(|_| shown != *name) {
                    title = format!("{title} › {}", inner.title());
                }
                let all = self.editor.in_tab(name);
                let changed = all.iter().any(|name| level(name).is_some_and(|l| l.doc.is_dirty()));
                let icon = level(name).map_or(icons::MAP_TRIFOLD, |l| crate::effects::icon_of(&l.doc));
                (icon, title, changed)
            }
            Tab::Asset(name) => {
                let kind = kind(self.editor, name);
                let title = match kind {
                    AssetKind::Project | AssetKind::Controls => kind.name(),
                    _ => name.rsplit('/').next().unwrap_or(name),
                };
                (kind.icon(), title.to_string(), false)
            }
            Tab::Welcome => (icons::MAP_TRIFOLD, "Levels".to_string(), false),
        };
        let mark = if changed { " •" } else { "" };
        RichText::new(format!("{icon}  {name}{mark}")).into()
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut Tab) {
        if matches!(tab, Tab::Level(_)) || *tab == Tab::Panel("hierarchy".into()) {
            // The inspector goes back from files to entities.
            let at = ui.input(|i| i.pointer.primary_pressed().then(|| i.pointer.interact_pos()).flatten());
            let inside = at.is_some_and(|at| ui.max_rect().contains(at));
            if inside && at.and_then(|at| ui.ctx().layer_id_at(at)) == Some(ui.layer_id()) {
                self.editor.chosen_files.clear();
            }
        }
        if let Tab::Asset(name) = tab {
            // Its settings are in the inspector.
            let clicked = ui.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
            let inside = clicked.is_some_and(|at| ui.max_rect().contains(at));
            if inside || !self.open.assets.contains_key(name) {
                self.editor.chosen_files = vec![name.clone()];
            }
        }
        if ui.rect_contains_pointer(ui.max_rect()) && ui.input(|i| i.pointer.any_pressed()) {
            self.undo_is_for(tab);
        }
        // What is narrower is cut off: rows that take what their buttons
        // leave would get less than nothing, and egui panics then.
        let mut room = ui.max_rect();
        room.set_width(room.width().max(LEAST_WIDTH));
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(room));
        match tab {
            Tab::Panel(id) => {
                let Some(def) = panels::find(id) else {
                    ui.label("This panel is gone.");
                    return;
                };
                let panel = self.open.panels.entry(id.clone()).or_insert_with(def.make);
                let whole = ui.max_rect();
                panel.ui(ui, self.editor);
                if def.id == "files" {
                    make_prefab(ui, self.editor, whole);
                }
            }
            Tab::Level(name) => {
                let shown = self.editor.innermost(name);
                level_view::ui(ui, self.editor, &shown);
            }
            Tab::Asset(name) => {
                if let Some(def) = editors::for_kind(kind(self.editor, name)) {
                    let make = || (def.make)(name.clone());
                    let shown = self.open.assets.entry(name.clone()).or_insert_with(make);
                    shown.ui(ui, self.editor);
                }
            }
            Tab::Welcome => welcome(ui, self.editor),
        }
    }

    fn context_menu(&mut self, ui: &mut Ui, tab: &mut Tab, _: egui_dock::NodePath) {
        let file = match tab {
            Tab::Level(name) => {
                self.editor.set_active(name);
                widgets::command_item(ui, self.editor, "level.save");
                Some(name)
            }
            Tab::Asset(name) => Some(name),
            Tab::Panel(_) | Tab::Welcome => None,
        };
        let file = file.and_then(|name| Some(self.editor.project.as_ref()?.file(name)));
        if let Some(file) = file
            && widgets::menu_item(ui, icons::ARROW_SQUARE_OUT, "Show in Folder", None, true).clicked()
        {
            self.editor.request(Request::Reveal(file));
            ui.close();
        }
    }

    fn on_tab_button(&mut self, tab: &mut Tab, response: &egui::Response) {
        if !response.clicked() {
            return;
        }
        self.undo_is_for(tab);
        match tab {
            Tab::Level(name) => {
                self.editor.set_active(name);
                self.editor.chosen_files.clear();
            }
            Tab::Asset(name) => self.editor.chosen_files = vec![name.clone()],
            Tab::Panel(_) | Tab::Welcome => {}
        }
    }

    fn on_close(&mut self, tab: &mut Tab) -> OnCloseResponse {
        // `tidy` takes the tab away, once what it shows is really closed.
        match tab {
            Tab::Level(name) => self.editor.leave(Leaving::Level(name.clone())),
            Tab::Asset(name) => {
                self.open.closed.push(name.clone());
                if self.editor.sheets.front.as_ref() == Some(name) {
                    self.editor.sheets.front = None;
                }
            }
            Tab::Panel(id) if id == "game" && self.editor.game.open => self.editor.stop_playing(),
            Tab::Panel(id) => {
                self.open.panels.remove(id.as_str());
                return OnCloseResponse::Close;
            }
            Tab::Welcome => {}
        }
        OnCloseResponse::Ignore
    }

    fn is_closeable(&self, tab: &Tab) -> bool {
        // The first of each kind stays; one that was opened besides can go.
        match tab {
            Tab::Panel(id) => panels::number(id).is_some() || in_middle(id),
            Tab::Level(_) | Tab::Asset(_) => true,
            Tab::Welcome => false,
        }
    }

    fn scroll_bars(&self, _: &Tab) -> [bool; 2] {
        [false, false]
    }
}

/// What the middle shows while nothing is open there: the project's levels.
fn welcome(ui: &mut Ui, editor: &mut Editor) {
    let levels = editor
        .project
        .as_ref()
        .map_or_else(Vec::new, |p| p.of_kind(AssetKind::Level));
    let (title, text) = if levels.is_empty() {
        ("No levels yet", "A level holds the entities of a part of your game.")
    } else {
        ("Open a level", "")
    };
    widgets::empty(ui, icons::MAP_TRIFOLD, title, text, |ui| {
        for name in levels.iter().take(8) {
            if widgets::button(ui, icons::MAP_TRIFOLD, name).clicked() {
                editor.request(Request::Open(name.clone()));
            }
        }
        ui.add_space(theme::space::S);
        if widgets::main_button(ui, icons::PLUS, "New level").clicked() {
            editor.new_level("levels");
        }
    });
}

/// Takes away the tabs of what was closed. The last one in the middle
/// becomes the welcome page, so the middle stays where it is.
pub fn tidy(editor: &Editor, dock: &mut DockState<Tab>, open: &mut Open) {
    let closed = std::mem::take(&mut open.closed);
    for name in &closed {
        open.assets.remove(name);
    }
    let game_stays = editor.game.open || game_has_place(dock);
    let stays = |tab: &Tab| match tab {
        Tab::Panel(id) if id == "game" => game_stays,
        // A prefab that is edited in a level is shown in that one's tab.
        Tab::Level(name) => editor.level_named(name).is_some_and(|l| l.home.is_none()),
        Tab::Panel(id) => panels::find(id).is_some(),
        Tab::Asset(name) => !closed.contains(name) && editor.project.as_ref().is_some_and(|p| p.asset(name).is_some()),
        Tab::Welcome => true,
    };
    if dock.iter_all_tabs().all(|(_, tab)| stays(tab)) {
        return;
    }
    // Where the game was in front, what was there before it is again.
    let front = |leaf: &egui_dock::LeafNode<Tab>| leaf.tabs.get(leaf.active.0) == Some(&game());
    let game_goes = !game_stays && dock.iter_leaves().any(|(_, leaf)| front(leaf));
    let middle = |tab: &Tab| !matches!(tab, Tab::Panel(_));
    if !dock.iter_all_tabs().any(|(_, tab)| middle(tab) && stays(tab))
        && let Some((_, last)) = dock.iter_all_tabs_mut().find(|(_, tab)| middle(tab))
    {
        *last = Tab::Welcome;
    }
    // The tab in front stays there, or else the one that takes its place.
    for (_, leaf) in dock.iter_leaves_mut() {
        let gone = leaf.tabs.iter().take(leaf.active.0).filter(|tab| !stays(tab)).count();
        let left = leaf.tabs.iter().filter(|tab| stays(tab)).count();
        leaf.active.0 = (leaf.active.0 - gone).min(left.saturating_sub(1));
    }
    take_out(dock, |tab| !stays(tab));
    let before = open.before_game.take_if(|_| !game_stays).filter(|_| game_goes);
    if let Some(at) = before.and_then(|tab| dock.find_tab(&tab)) {
        let _ = dock.set_active_tab(at);
    }
}

/// Takes away the tabs that are `gone`, and the small windows that had only
/// such: one without tabs can't be drawn.
fn take_out(dock: &mut DockState<Tab>, gone: impl Fn(&Tab) -> bool) {
    let windows_before = dock.iter_surfaces().count();
    dock.retain_tabs(|tab| !gone(tab));
    let windows = dock.iter_surfaces().enumerate().skip(1);
    let empty = windows.filter(|(_, window)| window.node_tree().is_some_and(|tree| tree.num_tabs() == 0));
    let empty: Vec<usize> = empty.map(|(at, _)| at).collect();
    for at in empty.into_iter().rev() {
        dock.remove_surface(SurfaceIndex(at));
    }
    // The dock names the window with the keys by its number, also when that
    // one is gone; drawing it panics then.
    if dock.iter_surfaces().count() < windows_before {
        let node = dock.main_surface().focused_leaf().unwrap_or(NodeIndex::root());
        let surface = SurfaceIndex::main();
        dock.set_focused_node_and_surface(NodePath { surface, node });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_window_goes_with_its_last_tab() {
        let mut dock = DockState::new(vec![Tab::Welcome]);
        let file = |name: &str| Tab::Asset(name.into());
        dock.add_window(vec![file("a.png")]);
        dock.add_window(vec![file("a.png"), file("b.png")]);
        take_out(&mut dock, |tab| *tab == file("a.png"));
        let left: Vec<&Tab> = dock.iter_all_tabs().map(|(_, tab)| tab).collect();
        assert_eq!(left, [&Tab::Welcome, &file("b.png")]);
        let windows = dock.iter_surfaces().filter(|window| !window.is_empty()).count();
        assert_eq!(windows, 2, "the page in the middle and one window");
    }

    #[test]
    fn no_window_that_is_gone_has_the_keys() {
        let mut dock = DockState::new(vec![Tab::Welcome]);
        let file = Tab::Asset("a.png".into());
        let window = dock.add_window(vec![file.clone()]);
        dock.set_focused_node_and_surface(NodePath {
            surface: window,
            node: NodeIndex::root(),
        });
        take_out(&mut dock, |tab| *tab == file);
        assert_eq!(dock.focused_leaf(), Some(NodePath::MAIN_ROOT));
    }
}
