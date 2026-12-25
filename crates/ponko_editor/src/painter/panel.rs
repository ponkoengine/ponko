//! The Tiles panel: the layers of the map that is painted, the tiles to
//! paint with, and what the chosen ones are.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Key, PopupCloseBehavior, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, TextEdit, Ui, Vec2, pos2,
};
use ponko::prelude::{IVec2, Vec2 as Way, ivec2};
use ponko::tilemap::TileShape;

use super::decor::Decorations;
use super::sheet;
use super::terrain::Terrains;
use super::tile::{Tile, row};
use super::{TILES, Target, start};
use crate::document::Id;
use crate::editor::{Editor, Request};
use crate::import;
use crate::level::Level;
use crate::maps::cells::{self, Stamp};
use crate::maps::guess::Cuts;
use crate::maps::sets::{self, Set};
use crate::maps::{self, Change, Kind as Holds, Layer, Map, decor, shape, terrain};
use crate::panels::files::DraggedFile;
use crate::panels::{Panel, PanelDef, Place, sections};
use crate::project::AssetKind;
use crate::theme::{self, size, space, theme};
use crate::view::Kind;
use crate::{icons, transform, widgets};

inventory::submit! {
    PanelDef {
        id: TILES,
        title: "Tiles",
        icon: icons::GRID_NINE,
        place: Place::Right,
        order: 5,
        open_by_default: false,
        make: || Box::new(TilesPanel::default()),
    }
}

/// Steps of cutting join while a number is dragged.
pub const CUT: u64 = 0x7469_6C65_7300_0002;

const ROW: f32 = 24.0;
/// The middles of the columns of a layer, from the right.
const SOLID: f32 = 56.0;
const EYE: f32 = 34.0;
const LOCK: f32 = 14.0;

/// The folder for pictures that are dropped on the panel.
const DROPPED: &str = "tiles";

#[derive(Default)]
struct TilesPanel {
    /// The tileset that is shown, and what was in hand when that was chosen.
    set: usize,
    seen: Option<Stamp>,
    /// How large a pixel of its picture is; 0 has it fit.
    zoom: f32,
    /// Where in it a drag began.
    from: Option<IVec2>,
    /// Shows what is solid over the tiles.
    marks: bool,
    tile: Tile,
    terrains: Terrains,
    decorations: Decorations,
    /// The parts that were closed or opened.
    open: BTreeMap<String, bool>,
    /// The layer whose name is typed.
    renaming: Option<(u32, String, bool)>,
    /// The pictures there were before one was dropped.
    before: Option<Vec<String>>,
    /// The pictures that got more rows, and how large they are now.
    grown: HashSet<(PathBuf, IVec2)>,
    search: String,
}

impl Panel for TilesPanel {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let flat = editor.level().map(|level| level.camera.kind == Kind::Flat);
        if flat != Some(true) {
            let text = "Tiles are painted in 2D levels.";
            widgets::empty(ui, icons::GRID_NINE, "No 2D level open", text, |_| {});
            return;
        }
        let whole = ui.available_rect_before_wrap();
        let target = target(editor);
        self.take_files(ui, editor, whole, target.as_ref());
        let Some(target) = target else {
            self.choose(ui, editor, None);
            return;
        };
        if target.name.is_empty() {
            self.choose(ui, editor, Some(target.id));
            return;
        }
        let map = match maps::get(&target.file) {
            Ok(map) => map,
            Err(why) => {
                let text = format!("{}: {why}", target.name);
                widgets::empty(ui, icons::WARNING, "The map can't be read", &text, |_| {});
                return;
            }
        };
        self.top(ui, editor, &target, &map);
        if !maps::can_paint(&target.name) {
            shown_only(ui, editor, &target);
            return;
        }
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.layers(ui, editor, &target, &map);
            self.sheet(ui, editor, &target, &map);
        });
    }
}

/// The map that is painted, or would be.
pub fn target(editor: &mut Editor) -> Option<Target> {
    let mut parts = editor.level_mut()?.at_hand();
    let stage = parts.stage.as_deref_mut()?;
    super::with(|p| p.target(parts.doc, parts.selection, stage))
}

/// Does `change` in the level in front.
fn edit(editor: &mut Editor, label: &str, change: Option<Change>) {
    if let (Some(change), Some(level)) = (change, editor.level_mut()) {
        level.doc.edit(label, |tx| tx.map(change));
    }
}

/// What stands for a map that another program made.
fn shown_only(ui: &mut Ui, editor: &mut Editor, target: &Target) {
    if start::is_ldtk(&target.file) {
        let text = "The editor shows maps of LDtk and doesn't change them. It sees when LDtk saves one.";
        widgets::empty(ui, icons::GRID_NINE, "Made with LDtk", text, |ui| {
            if widgets::main_button(ui, icons::ARROW_SQUARE_OUT, "Open in LDtk").clicked() {
                editor
                    .ctx
                    .open_url(egui::OpenUrl::new_tab(format!("file://{}", target.file.display())));
            }
        });
        return;
    }
    let text = "This map is in Tiled's older format. A copy in the newer one can be painted here, and in Tiled.";
    widgets::empty(ui, icons::GRID_NINE, "Only shown", text, |ui| {
        if widgets::main_button(ui, icons::COPY, "Make a Copy to Paint").clicked() {
            start::copy_of(editor, target.id, &target.name);
        }
    });
}

impl TilesPanel {
    /// Pictures that are dragged here, out of the files or from outside.
    fn take_files(&mut self, ui: &mut Ui, editor: &mut Editor, whole: Rect, target: Option<&Target>) {
        editor.drop_spot(whole, import::Target::Folder(DROPPED.into()));
        let over = matches!(editor.dropping_over(), Some(import::Target::Folder(folder)) if folder == DROPPED);
        let Some(project) = &editor.project else { return };
        let mut taken = None;
        if over {
            self.before = Some(start::pictures(project));
        } else if let Some(before) = &self.before {
            let new = start::pictures(project).into_iter().find(|name| !before.contains(name));
            if new.is_some() {
                taken = new;
                self.before = None;
            }
        }
        let fits = |name: &str| {
            let ending = name.to_ascii_lowercase();
            project.kind(name) == AssetKind::Image || ending.ends_with(".tsj") || ending.ends_with(".tsx")
        };
        let area = ui.interact(whole, ui.scope_id().with("drop"), Sense::hover());
        let held = area.dnd_hover_payload::<DraggedFile>().filter(|file| fits(&file.0));
        if over || held.is_some() {
            let line = Stroke::new(2.0, theme(ui).accent);
            ui.painter().rect_stroke(whole, 0.0, line, StrokeKind::Inside);
        }
        if held.is_some()
            && let Some(file) = area.dnd_release_payload::<DraggedFile>()
        {
            taken = Some(file.0.clone());
        }
        let Some(name) = taken else { return };
        match target.filter(|target| !target.name.is_empty()) {
            Some(target) => start::add_tiles(editor, target, &name),
            None => start::begin(editor, target.map(|target| target.id), &name),
        }
    }

    /// The pictures to begin a map with.
    fn choose(&mut self, ui: &mut Ui, editor: &mut Editor, id: Option<crate::document::Id>) {
        let any = editor
            .project
            .as_ref()
            .is_some_and(|project| !start::pictures(project).is_empty());
        if !any {
            let text = "Drop a picture with tiles here. The size of its tiles is seen by itself.";
            widgets::empty(ui, icons::GRID_NINE, "Start with a picture", text, |_| {});
            return;
        }
        egui::Frame::new().inner_margin(egui::Margin::same(12)).show(ui, |ui| {
            let t = theme(ui);
            ui.label(RichText::new("Start with a picture").font(theme::medium(size::TITLE)));
            let text = "Choose one with tiles, or drop one here. The size of its tiles is seen by itself.";
            ui.label(RichText::new(text).color(t.text_dim));
            ui.add_space(8.0);
            if let Some(name) = self.gallery(ui, editor) {
                start::begin(editor, id, &name);
            }
        });
    }

    /// All pictures of the project; the one that was clicked.
    fn gallery(&mut self, ui: &mut Ui, editor: &mut Editor) -> Option<String> {
        let t = theme(ui);
        let mut list = start::pictures(editor.project.as_ref()?);
        if list.len() > 12 {
            widgets::search(ui, &mut self.search, "Find a picture", ui.available_width());
            ui.add_space(6.0);
            let words = self.search.to_lowercase();
            list.retain(|name| name.to_lowercase().contains(&words));
        }
        let mut picked = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(6.0);
            ui.horizontal_wrapped(|ui| {
                for name in &list {
                    let (rect, response) = ui.allocate_exact_size(Vec2::new(98.0, 104.0), Sense::click());
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    let title = name.rsplit('/').next().unwrap_or(name);
                    let info = egui::WidgetInfo::labeled(egui::Role::Button, true, title);
                    response.widget_info(|| info.clone());
                    let fill = if response.hovered() { t.hover } else { t.raised };
                    ui.painter().rect_filled(rect, CornerRadius::same(space::ROUND), fill);
                    let room = Rect::from_min_size(rect.min + Vec2::splat(6.0), Vec2::new(86.0, 72.0));
                    let project = editor.project.as_ref();
                    let picture = project.and_then(|project| editor.thumbnails.get(ui.ctx(), project, name));
                    if let Some(picture) = picture {
                        picture.paint(ui.painter(), room, t.text_dim);
                    }
                    let text = ui.painter().with_clip_rect(rect.shrink(4.0).intersect(ui.clip_rect()));
                    let at = pos2(rect.center().x, rect.bottom() - 13.0);
                    let font = theme::regular(size::SMALL);
                    let wide = text.layout_no_wrap(title.to_string(), font.clone(), t.text).size().x;
                    if wide > 90.0 {
                        text.text(pos2(rect.left() + 5.0, at.y), Align2::LEFT_CENTER, title, font, t.text);
                    } else {
                        text.text(at, Align2::CENTER_CENTER, title, font, t.text);
                    }
                    if response.on_hover_text(name).clicked() {
                        picked = Some(name.clone());
                    }
                }
            });
        });
        picked
    }

    fn top(&mut self, ui: &mut Ui, editor: &mut Editor, target: &Target, map: &Map) {
        let t = theme(ui);
        widgets::toolbar(ui, |ui| {
            let on = editor.tool == TILES;
            if !on
                && widgets::button(ui, icons::PENCIL_SIMPLE, "Paint")
                    .on_hover_text("Tab in the view")
                    .clicked()
            {
                editor.tool = TILES;
            }
            let title = target.name.rsplit('/').next().unwrap_or(&target.name);
            let room = (ui.available_width() - 60.0).max(20.0);
            let text = RichText::new(title).font(theme::medium(size::BODY)).color(t.text);
            let left = egui::Layout::left_to_right(egui::Align::Center);
            ui.allocate_ui_with_layout(Vec2::new(room, space::ROW), left, |ui| {
                ui.set_min_width(room);
                ui.add(egui::Label::new(text).truncate()).on_hover_text(&target.name);
            });
            if !maps::can_paint(&target.name) {
                return;
            }
            let add = widgets::icon_button(ui, icons::PLUS, false, "Add tiles from another picture");
            egui::Popup::menu(&add)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_width(326.0);
                    ui.set_height(300.0);
                    if let Some(name) = self.gallery(ui, editor) {
                        start::add_tiles(editor, target, &name);
                        ui.close();
                    }
                });
            let gear = widgets::icon_button(ui, icons::GEAR, false, "The map");
            egui::Popup::menu(&gear)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| map_menu(ui, editor, target, map));
        });
    }

    // Layers -----------------------------------------------------------

    fn layers(&mut self, ui: &mut Ui, editor: &mut Editor, target: &Target, map: &Map) {
        let t = theme(ui);
        let layers = map.layers();
        let now = super::with(|p| p.layer(&target.file, map));
        let part = sections::Part {
            key: "tiles.layers",
            icon: icons::STACK,
            title: "Layers",
            about: now.as_ref().map_or("", |layer| &layer.name),
            reset: None,
            open: true,
        };
        if !sections::head(ui, &mut self.open, &part).open {
            return;
        }
        for layer in layers.iter().rev() {
            let chosen = now.as_ref().is_some_and(|now| now.id == layer.id);
            self.layer(ui, editor, target, map, layer, chosen);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            ui.add_space(6.0);
            let id = now.as_ref().map(|layer| layer.id);
            if widgets::icon_button(ui, icons::PLUS, false, "Add a layer in front of the chosen one").clicked() {
                self.add_layer(editor, target, id);
            }
            let at = layers.iter().position(|layer| Some(layer.id) == id);
            let up = at.and_then(|at| layers.get(at + 1));
            let down = at.filter(|at| *at > 0);
            let button = |ui: &mut Ui, icon, hint, on| {
                ui.add_enabled_ui(on, |ui| widgets::icon_button(ui, icon, false, hint))
                    .inner
                    .clicked()
            };
            if button(ui, icons::ARROW_UP, "In front of the next one", up.is_some())
                && let (Some(id), Some(up)) = (id, up)
            {
                let change = Change::map(&target.file, |map| map.move_layer(id, Some(up.id)));
                edit(editor, "Move Layer", change);
            }
            if button(ui, icons::ARROW_DOWN, "Behind the one before it", down.is_some())
                && let (Some(id), Some(at)) = (id, down)
            {
                let after = at.checked_sub(2).map(|at| layers[at].id);
                let change = Change::map(&target.file, |map| map.move_layer(id, after));
                edit(editor, "Move Layer", change);
            }
            let bright = super::with(|p| p.bright);
            let hint = "The other layers as clear as the chosen one   H";
            if widgets::icon_button(ui, icons::SUN, bright, hint).clicked() {
                super::with(|p| p.bright = !bright);
            }
            let text = RichText::new("Alt and the wheel go through them").size(size::SMALL);
            ui.add(egui::Label::new(text.color(t.text_faint)).truncate());
        });
        ui.add_space(4.0);
    }

    fn add_layer(&mut self, editor: &mut Editor, target: &Target, after: Option<u32>) {
        let mut new = 0;
        let change = Change::map(&target.file, |map| {
            let count = map.layers().len() + 1;
            new = map.add_layer(&format!("Layer {count}"), after);
        });
        edit(editor, "Add Layer", change);
        super::with(|p| p.choose_layer(&target.file, new));
        self.renaming = Some((new, String::new(), true));
    }

    fn layer(&mut self, ui: &mut Ui, editor: &mut Editor, target: &Target, map: &Map, layer: &Layer, chosen: bool) {
        let t = theme(ui);
        let file = &target.file;
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::click());
        let info = egui::WidgetInfo::selected(egui::Role::ListItem, true, chosen, &layer.name);
        response.widget_info(|| info.clone());
        let tiles = layer.kind == Holds::Tiles;
        if chosen || response.hovered() {
            let fill = if chosen { t.selected } else { t.raised };
            let inner = rect.shrink2(Vec2::new(4.0, 0.5));
            ui.painter().rect_filled(inner, CornerRadius::same(space::ROUND), fill);
        }
        let y = rect.center().y;
        let [hidden, locked] = super::with(|p| [p.is_hidden(file, layer.id), p.is_locked(file, layer.id)]);
        let icon = match layer.kind {
            Holds::Tiles if layer.decorates.is_some() => icons::FLOWER,
            Holds::Tiles => icons::GRID_NINE,
            Holds::Objects => icons::SHAPES,
            Holds::Image => icons::IMAGE,
        };
        let sign = |ui: &Ui, x: f32, icon: &str, size: f32, color| {
            ui.painter()
                .text(pos2(x, y), Align2::CENTER_CENTER, icon, theme::regular(size), color);
        };
        let color = if chosen { t.accent } else { t.text_dim };
        sign(ui, rect.left() + 18.0, icon, size::ICON, color);
        let mut columns = vec![(
            EYE,
            hidden,
            [icons::EYE, icons::EYE_SLASH],
            "Hide or show it in the view; the game isn't changed",
        )];
        if tiles {
            columns.push((
                LOCK,
                locked,
                [icons::LOCK_OPEN, icons::LOCK],
                "Lock it, so nothing in it is changed",
            ));
            let hint = "Whether all tiles in it are solid. Single tiles are made solid below";
            columns.push((SOLID, layer.solid || layer.one_way, [icons::BOUNDING_BOX; 2], hint));
        }
        for (right, on, icons, hint) in columns {
            let place = Rect::from_center_size(pos2(rect.right() - right, y), Vec2::new(20.0, ROW));
            let button = ui.interact(place, response.id.with(right as u32), Sense::click());
            let info = egui::WidgetInfo::selected(egui::Role::Button, true, on, hint);
            button.widget_info(|| info.clone());
            let color = match (button.hovered(), on, right == SOLID) {
                (true, ..) => t.text,
                (_, true, true) => t.guide,
                (_, true, _) => t.text_dim,
                _ => t.text_faint,
            };
            sign(ui, place.center().x, icons[usize::from(on)], size::BODY, color);
            if button.clicked() {
                if right == SOLID {
                    let to = !(layer.solid || layer.one_way);
                    set_solid(editor, target, layer.id, to, false);
                } else {
                    super::with(|p| {
                        let list = if right == EYE { &mut p.hidden } else { &mut p.locked };
                        let list = list.entry(file.clone()).or_default();
                        if !list.remove(&layer.id) {
                            list.insert(layer.id);
                        }
                    });
                }
            }
            button.on_hover_text(hint);
        }
        let area = Rect::from_x_y_ranges(rect.left() + 28.0..=rect.right() - 68.0, rect.y_range());
        if self.renaming.as_ref().is_some_and(|(id, ..)| *id == layer.id) {
            self.rename(ui, editor, target, layer, area);
            return;
        }
        let faint = hidden || !layer.visible;
        let color = if faint { t.text_faint } else { t.text };
        let text = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        let at = pos2(rect.left() + 32.0, y);
        text.text(at, Align2::LEFT_CENTER, &layer.name, theme::regular(size::BODY), color);
        if response.double_clicked() {
            self.renaming = Some((layer.id, layer.name.clone(), true));
        } else if response.clicked() && tiles {
            super::with(|p| p.choose_layer(file, layer.id));
        }
        response.context_menu(|ui| self.layer_menu(ui, editor, target, map, layer));
    }

    fn rename(&mut self, ui: &mut Ui, editor: &mut Editor, target: &Target, layer: &Layer, at: Rect) {
        let Some((_, name, start)) = self.renaming.as_mut() else {
            return;
        };
        let edit_box = TextEdit::singleline(name)
            .hint_text(&layer.name)
            .align(Align2::LEFT_CENTER)
            .margin(egui::Margin::symmetric(4, 1));
        let response = ui
            .new_child(egui::UiBuilder::new().max_rect(at))
            .put(at.shrink2(Vec2::new(0.0, 1.0)), edit_box);
        if std::mem::take(start) {
            widgets::go_to(ui, &response, name);
            return;
        }
        if !response.lost_focus() {
            return;
        }
        let kept = !ui.input(|i| i.key_pressed(Key::Escape));
        let name = std::mem::take(name);
        self.renaming = None;
        if kept && !name.trim().is_empty() && name != layer.name {
            let change = change_layer(target, layer.id, |json| json["name"] = name.trim().into());
            edit(editor, "Rename Layer", change);
        }
    }

    fn layer_menu(&mut self, ui: &mut Ui, editor: &mut Editor, target: &Target, map: &Map, layer: &Layer) {
        let id = layer.id;
        let item = |ui: &mut Ui, icon: &str, name: &str| widgets::menu_item(ui, icon, name, None, true).clicked();
        if item(ui, icons::PENCIL_SIMPLE, "Rename") {
            self.renaming = Some((id, layer.name.clone(), true));
        }
        if layer.kind == Holds::Tiles {
            ui.separator();
            for (solid, one_way, name) in [
                (false, false, "Its Tiles Say What Is Solid"),
                (true, false, "All of It Is Solid"),
                (false, true, "All of It Is One-Way"),
            ] {
                let on = (layer.solid, layer.one_way) == (solid, one_way);
                if item(ui, if on { icons::CHECK } else { "" }, name) {
                    set_solid(editor, target, id, solid, one_way);
                }
            }
        }
        ui.separator();
        let shown = if layer.visible { "" } else { icons::CHECK };
        if item(ui, shown, "Not Seen in the Game") {
            let to = !layer.visible;
            let change = change_layer(target, id, |json| json["visible"] = to.into());
            edit(editor, "Show or Hide Layer", change);
        }
        if item(ui, icons::SHAPES, "The Level's Things Go in Front of This") {
            let empty = |layer: &&Layer| layer.kind == Holds::Objects && is_empty(map, layer.id);
            let there = map.layers().iter().find(empty).map(|layer| layer.id);
            let change = Change::map(&target.file, |map| match there {
                Some(there) => map.move_layer(there, Some(id)),
                None => {
                    map.add_things(Some(id));
                }
            });
            edit(editor, "Order Layers", change);
        }
        ui.separator();
        if item(ui, icons::PLUS, "Add Layer in Front") {
            self.add_layer(editor, target, Some(id));
        }
        if item(ui, icons::COPY, "Duplicate Layer") {
            let change = Change::map(&target.file, |map| {
                map.copy_layer(id);
            });
            edit(editor, "Duplicate Layer", change);
        }
        if item(ui, icons::TRASH, "Delete Layer") {
            let change = Change::map(&target.file, |map| map.remove_layer(id));
            edit(editor, "Delete Layer", change);
        }
    }

    // Tiles ------------------------------------------------------------

    fn sheet(&mut self, ui: &mut Ui, editor: &mut Editor, target: &Target, map: &Map) {
        let list = maps::sets(map, &target.file);
        let stamp = super::with(|p| p.stamp.clone());
        // What was picked in the view is shown here.
        if self.seen.as_ref() != Some(&stamp) {
            let first = stamp.tiles().next().map(|(_, gid)| cells::tile(gid));
            if let Some(at) = first.and_then(|gid| list.iter().rposition(|set| set.first <= gid)) {
                self.set = at;
            }
            self.seen = Some(stamp.clone());
        }
        self.set = self.set.min(list.len().saturating_sub(1));
        let Some(set) = list.get(self.set) else {
            ui.add_space(12.0);
            sections::hint(ui, "Drop a picture with tiles here, or press the plus above.");
            return;
        };
        let ids = chosen_in(set, &stamp);
        // Their borders are those of cells with four sides.
        let grounds = !map.lay().hexagons();
        let part = sections::Part {
            key: "tiles.terrains",
            icon: icons::MOUNTAINS,
            title: "Terrains",
            about: "",
            reset: None,
            open: true,
        };
        if grounds && sections::head(ui, &mut self.open, &part).open {
            ui.add_space(6.0);
            self.terrains.list(ui, editor, &list, set, &ids);
        }
        if grounds && list.iter().any(|set| !terrain::of(set).is_empty()) {
            let rules = list.iter().map(|set| decor::rules(set).len()).sum::<usize>();
            let about = if rules == 0 { String::new() } else { rules.to_string() };
            let part = sections::Part {
                key: "tiles.decorations",
                icon: icons::FLOWER,
                title: "Decorations",
                about: &about,
                reset: None,
                open: rules > 0,
            };
            if sections::head(ui, &mut self.open, &part).open {
                ui.add_space(6.0);
                self.decorations.ui(ui, editor, target, &list, set);
            }
        }
        let part = sections::Part {
            key: "tiles.sheet",
            icon: icons::GRID_NINE,
            title: "Tiles",
            about: &set.name(),
            reset: None,
            open: true,
        };
        if sections::head(ui, &mut self.open, &part).open {
            if list.len() > 1 {
                ui.add_space(5.0);
                self.tabs(ui, editor, target, &list);
            }
            self.tools(ui, editor, target, set);
            self.terrains.bar(ui, set);
            self.picture(ui, editor, set, &stamp);
        }
        if grounds && self.terrains.is_marking(set) {
            let part = sections::Part {
                key: "tiles.terrain",
                icon: icons::MOUNTAINS,
                title: "Terrain",
                about: "",
                reset: None,
                open: true,
            };
            if sections::head(ui, &mut self.open, &part).open {
                sections::body(ui, |ui| self.terrains.page(ui, editor, &list, set, &ids));
            }
            return;
        }
        let title = if ids.len() > 1 {
            format!("{} Tiles", ids.len())
        } else {
            "Tile".into()
        };
        let part = sections::Part {
            key: "tiles.tile",
            icon: icons::SQUARE,
            title: &title,
            about: "",
            reset: None,
            open: true,
        };
        if sections::head(ui, &mut self.open, &part).open {
            sections::body(ui, |ui| {
                if let Some(level) = editor.level_mut() {
                    self.tile.ui(ui, &mut level.doc, set, &ids);
                }
            });
        }
    }

    /// The tilesets of the map.
    fn tabs(&mut self, ui: &mut Ui, editor: &mut Editor, target: &Target, list: &[Set]) {
        let t = theme(ui);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(3.0);
            ui.add_space(6.0);
            for (i, set) in list.iter().enumerate() {
                let on = i == self.set;
                let text = RichText::new(set.name()).size(size::SMALL);
                let text = text.color(if on { t.text } else { t.text_dim });
                let button = egui::Button::new(text).fill(if on { t.selected } else { t.field });
                let response = ui.add(button);
                if response.clicked() {
                    self.set = i;
                }
                response.context_menu(|ui| {
                    if widgets::menu_item(ui, icons::TRASH, "Take Out, with All Its Tiles", None, true).clicked() {
                        let change = Change::map(&target.file, |map| map.remove_set(set.index));
                        edit(editor, "Take Tiles Out", change);
                    }
                });
            }
        });
    }

    /// The size of the tiles, and what else there is to see.
    fn tools(&mut self, ui: &mut Ui, editor: &mut Editor, target: &Target, set: &Set) {
        let t = theme(ui);
        if let Some(why) = &set.broken {
            ui.add_space(6.0);
            sections::note(
                ui,
                icons::WARNING,
                t.warn,
                &format!("{} can't be read: {why}", set.name()),
            );
        }
        let image = set.image();
        if let Some(image) = image.as_ref().filter(|image| !image.exists()) {
            let name = image
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            ui.add_space(6.0);
            let text = format!("{name} is missing. Its tiles are seen as numbers, and stay.");
            sections::note(ui, icons::WARNING, t.warn, &text);
        }
        if let Some(size) = image
            .as_ref()
            .and_then(|image| sheet::picture(ui.ctx(), image))
            .map(|p| p.size())
        {
            let size = ivec2(size[0] as i32, size[1] as i32);
            if set.is_ours() && size != set.image_size() {
                self.grown(ui, editor, target, set, size);
            }
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            ui.set_height(30.0);
            ui.add_space(6.0);
            let tile = set.tile();
            let text = format!("{} × {} pixels", tile.x, tile.y);
            let cut = ui
                .add_enabled_ui(set.is_ours(), |ui| widgets::button(ui, icons::SCISSORS, &text))
                .inner;
            let cut = cut.on_hover_text("How large the tiles are, and how far apart");
            egui::Popup::menu(&cut)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    if let Some(level) = editor.level_mut() {
                        cut_menu(ui, level, target, set);
                    }
                });
            let hint = "Show over the tiles what is solid";
            if widgets::icon_button(ui, icons::BOUNDING_BOX, self.marks, hint).clicked() {
                self.marks = !self.marks;
            }
            if widgets::icon_button(ui, icons::MINUS, false, "Smaller").clicked() {
                self.zoom = (self.zoom / 1.5).max(0.1);
            }
            if widgets::icon_button(ui, icons::PLUS, false, "Larger").clicked() {
                self.zoom *= 1.5;
            }
        });
    }

    /// The picture has another size than it had. Rows below are taken in at
    /// once: all tiles stay which they are.
    fn grown(&mut self, ui: &mut Ui, editor: &mut Editor, target: &Target, set: &Set, size: IVec2) {
        let by = Cuts {
            tile: set.tile(),
            margin: set.margin(),
            spacing: set.spacing(),
        };
        let fits = sets::fits(size, by.tile, by.margin, by.spacing);
        let same = fits.x == set.columns() && fits.y >= set.rows();
        let next = maps::get(&target.file).ok().map(|map| maps::sets(&map, &target.file));
        let next = next
            .into_iter()
            .flatten()
            .map(|other| other.first)
            .filter(|first| *first > set.first)
            .min();
        let room = next.is_none_or(|next| set.first + (fits.x * fits.y) as u32 <= next);
        // Once, so that it can be undone.
        if same && room && self.grown.insert((target.file.clone(), size)) {
            if let (Some(change), Some(level)) =
                (set.change(|json| sets::cut_again(json, size, by)), editor.level_mut())
            {
                level.doc.edit("Take In New Tiles", |tx| tx.map(change));
            }
            return;
        }
        if same && room {
            let mut take = false;
            ui.horizontal(|ui| {
                ui.label("Its picture has more tiles now.");
                take = widgets::small_button(ui, "Take Them In").clicked();
            });
            if take {
                self.grown.remove(&(target.file.clone(), size));
            }
            return;
        }
        let text = if same {
            "Its picture has more tiles than there are numbers for before the next picture."
        } else {
            "Its picture has another width: tiles that are painted would become others."
        };
        ui.add_space(6.0);
        sections::note(ui, icons::WARNING, theme(ui).warn, text);
    }

    /// The picture of the tiles, to choose from.
    fn picture(&mut self, ui: &mut Ui, editor: &mut Editor, set: &Set, stamp: &Stamp) {
        let marking = self.terrains.is_marking(set);
        let t = theme(ui);
        let whole = set.image_size().max(IVec2::ONE).as_vec2();
        let wide = ui.available_width() - 12.0;
        let tile = set.tile().as_vec2();
        if self.zoom <= 0.1 {
            // As wide as there is room, but no tile too small to hit.
            self.zoom = (wide / whole.x)
                .max(18.0 / tile.min_element())
                .min(48.0 / tile.min_element());
        }
        let zoom = self.zoom.clamp(0.1, 40.0);
        self.zoom = zoom;
        let high = (whole.y * zoom + 4.0).min((ui.ctx().content_rect().height() * 0.42).max(140.0));
        let area = ScrollArea::both()
            .id_salt("sheet")
            .max_height(high)
            .min_scrolled_height(high)
            .auto_shrink([false, true]);
        let frame = egui::Frame::new().inner_margin(egui::Margin::symmetric(6, 2));
        let shown = frame.show(ui, |ui| {
            area.show(ui, |ui| {
                let room = Vec2::new(whole.x, whole.y) * zoom;
                let (rect, response) = ui.allocate_exact_size(room, Sense::click_and_drag());
                let info = egui::WidgetInfo::labeled(egui::Role::Image, true, "Tiles to paint with");
                response.widget_info(|| info.clone());
                let seen = rect.intersect(ui.clip_rect());
                crate::fields::color::checkers(ui, seen);
                if let Some(picture) = set.image().and_then(|image| sheet::picture(ui.ctx(), &image)) {
                    let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    ui.painter().image(picture.id(), rect, all, Color32::WHITE);
                }
                let place = |id: u32| {
                    let at = set.pixel(id).as_vec2() * zoom;
                    Rect::from_min_size(rect.min + Vec2::new(at.x, at.y), Vec2::new(tile.x, tile.y) * zoom)
                };
                let step = (set.tile() + set.spacing()).as_vec2() * zoom;
                let at = |point: egui::Pos2| {
                    let from = (point - rect.min) - Vec2::splat(set.margin() as f32 * zoom);
                    let last = ivec2(set.columns(), set.rows()) - 1;
                    ivec2((from.x / step.x).floor() as i32, (from.y / step.y).floor() as i32)
                        .clamp(IVec2::ZERO, last.max(IVec2::ZERO))
                };
                self.lines(ui, set, seen, &at, &place);
                let pointer = response.interact_pointer_pos().or(response.hover_pos());
                let cell = pointer.map(at);
                if marking {
                    let tiles: Vec<(u32, Rect)> = cells::area(at(seen.min), at(seen.max))
                        .filter_map(|at| set.id_at(at))
                        .map(|id| (id, place(id)))
                        .collect();
                    self.terrains.mark(ui, editor, set, &response, &tiles);
                    return response.contains_pointer();
                }
                if ui.input(|i| i.pointer.primary_pressed()) && response.is_pointer_button_down_on() {
                    self.from = cell;
                }
                if let (Some(from), Some(to)) = (self.from, cell) {
                    let more = ui.input(|i| i.modifiers.command);
                    let new = if more {
                        let gid = set.id_at(to).map_or(0, |id| set.first + id);
                        self.from = None;
                        one_more(stamp, gid)
                    } else {
                        choose(set, from, to)
                    };
                    super::with(|p| {
                        p.dice |= more;
                        p.take(new.clone());
                    });
                    self.seen = Some(new);
                }
                if !ui.input(|i| i.pointer.primary_down()) {
                    self.from = None;
                }
                for id in chosen_in(set, stamp).into_iter().take(1024) {
                    let rect = place(id);
                    ui.painter().rect_filled(rect, 0.0, t.accent.gamma_multiply(0.25));
                    let line = Stroke::new(2.0, t.accent);
                    ui.painter().rect_stroke(rect, 0.0, line, StrokeKind::Inside);
                }
                if let Some(id) = cell.and_then(|cell| set.id_at(cell)).filter(|_| response.hovered()) {
                    let line = Stroke::new(1.0, t.text);
                    ui.painter().rect_stroke(place(id), 0.0, line, StrokeKind::Inside);
                }
                response.contains_pointer()
            })
            .inner
        });
        let by = ui.input(egui::InputState::zoom_delta);
        if shown.inner && (by - 1.0).abs() > 1e-4 {
            self.zoom = (zoom * by).clamp(0.2, 40.0);
        }
        if marking {
            return;
        }
        sections::hint(
            ui,
            "Drag over several to paint them together. With Command or Ctrl, any of them comes.",
        );
        ui.add_space(4.0);
    }

    /// The edges of the tiles, and what they hold.
    fn lines(&self, ui: &Ui, set: &Set, seen: Rect, at: &dyn Fn(egui::Pos2) -> IVec2, place: &dyn Fn(u32) -> Rect) {
        let t = theme(ui);
        if place(0).width() < 7.0 || !seen.is_positive() {
            return;
        }
        let line = Stroke::new(1.0, t.text_faint.gamma_multiply(0.45));
        for cell in cells::area(at(seen.min), at(seen.max)) {
            let Some(id) = set.id_at(cell) else { continue };
            let rect = place(id);
            ui.painter().rect_stroke(rect, 0.0, line, StrokeKind::Middle);
            if self.marks {
                sheet::mark(ui.painter(), &t, set, id, rect);
            }
        }
    }
}

/// The tiles of `set` in a stamp, each once.
fn chosen_in(set: &Set, stamp: &Stamp) -> Vec<u32> {
    let mut ids = Vec::new();
    for (_, gid) in stamp.tiles() {
        let number = cells::tile(gid);
        if set.has(number) && !ids.contains(&(number - set.first)) {
            ids.push(number - set.first);
        }
        if ids.len() > 2048 {
            break;
        }
    }
    ids
}

/// The tiles of the sheet from corner to corner.
fn choose(set: &Set, from: IVec2, to: IVec2) -> Stamp {
    let [lo, hi] = cells::corners(from, to);
    Stamp {
        size: hi - lo + 1,
        cells: cells::area(lo, hi)
            .map(|cell| set.id_at(cell).map_or(0, |id| set.first + id))
            .collect(),
    }
}

/// The tiles of a stamp in a row, with `gid` or without it.
fn one_more(stamp: &Stamp, gid: u32) -> Stamp {
    let mut list: Vec<u32> = stamp.tiles().map(|(_, gid)| gid).collect();
    match list.iter().position(|there| *there == gid) {
        Some(at) if list.len() > 1 => drop(list.remove(at)),
        Some(_) => {}
        None if gid != 0 => list.push(gid),
        None => {}
    }
    Stamp {
        size: ivec2(list.len() as i32, 1),
        cells: list,
    }
}

fn change_layer(target: &Target, id: u32, with: impl FnOnce(&mut serde_json::Value)) -> Option<Change> {
    Change::map(&target.file, |map| {
        if let Some(layer) = map.layer_mut(id) {
            with(layer);
        }
    })
}

fn set_solid(editor: &mut Editor, target: &Target, id: u32, solid: bool, one_way: bool) {
    let change = change_layer(target, id, |json| {
        maps::set_property(json, "collides", None);
        maps::set_property(json, "solid", solid.then_some(true.into()));
        maps::set_property(json, "one_way", one_way.then_some(true.into()));
    });
    edit(editor, "Change Layer", change);
}

/// Whether nothing is in an object layer.
fn is_empty(map: &Map, id: u32) -> bool {
    let mut map = map.clone();
    let layer = map.layer_mut(id);
    layer.is_some_and(|layer| layer["objects"].as_array().is_none_or(Vec::is_empty))
}

/// Changes the map of `id` and has it be `by` further on.
fn moved(tx: &mut crate::document::Tx, id: Id, change: Change, by: Way) {
    tx.map(change);
    if by == Way::ZERO {
        return;
    }
    if let Some(mut at) = tx.doc().component(id, "Transform2D").map(transform::read_2d) {
        at.position += by;
        tx.set(id, "Transform2D", transform::write_2d(&at));
    }
}

/// How its cells lie, and how large they are.
fn lay_rows(ui: &mut Ui, editor: &mut Editor, target: &Target, map: &Map) {
    let lay = map.lay();
    let (mut shape, mut cell) = (lay.shape, lay.cell.as_ivec2());
    let kind = |shape: &TileShape| std::mem::discriminant(shape);
    row(ui, "Shape", |ui| {
        let name = shape::ALL.iter().find(|(_, of)| kind(of) == kind(&shape));
        egui::ComboBox::from_id_salt("map-shape")
            .selected_text(name.map_or("", |(name, _)| *name))
            .show_ui(ui, |ui| {
                for (name, of) in shape::ALL {
                    if ui.selectable_label(kind(&of) == kind(&shape), name).clicked() && kind(&of) != kind(&shape) {
                        shape = of;
                        // As the pictures are made for.
                        if let Some(set) = maps::sets(map, &target.file).first() {
                            cell = shape::cell_for(of, set.tile());
                        }
                    }
                }
            });
    });
    row(ui, "Cell Size", |ui| {
        ui.add(egui::DragValue::new(&mut cell.x).range(1..=4096).speed(0.2));
        ui.label("×");
        ui.add(egui::DragValue::new(&mut cell.y).range(1..=4096).speed(0.2));
    });
    match &mut shape {
        TileShape::Square | TileShape::Isometric => {}
        TileShape::Staggered { columns, even } => {
            row(ui, "Every Other", |ui| {
                ui.selectable_value(columns, false, "Row");
                ui.selectable_value(columns, true, "Column");
            });
            first_too(ui, even);
        }
        TileShape::Hexagon { pointy, even, side } => {
            row(ui, "At the Top", |ui| {
                ui.selectable_value(pointy, true, "Corner");
                ui.selectable_value(pointy, false, "Side");
            });
            let along = if *pointy { cell.y } else { cell.x };
            let mut length = (*side * along as f32).round() as i32;
            row(ui, "Side Length", |ui| {
                if ui
                    .add(egui::DragValue::new(&mut length).range(0..=along).speed(0.2))
                    .changed()
                {
                    *side = length as f32 / along as f32;
                }
            });
            first_too(ui, even);
        }
    }
    if (shape, cell) == (lay.shape, lay.cell.as_ivec2()) {
        return;
    }
    let change = Change::map(&target.file, |map| map.set_shape(shape, cell));
    if let (Some(change), Some(level)) = (change, editor.level_mut()) {
        level
            .doc
            .edit_merged("Change the Cells of the Map", 0x6D61_705F_6C61_7900, |tx| {
                tx.map(change)
            });
    }
}

/// Which rows or columns are moved.
fn first_too(ui: &mut Ui, even: &mut bool) {
    row(ui, "Moved", |ui| {
        ui.selectable_value(even, false, "2nd, 4th, …");
        ui.selectable_value(even, true, "1st, 3rd, …");
    });
}

/// How far the map goes, how its cells lie, and its file.
fn map_menu(ui: &mut Ui, editor: &mut Editor, target: &Target, map: &Map) {
    ui.set_width(270.0);
    let mut grows = map.is_infinite();
    let text = "Grows as You Paint";
    if ui.checkbox(&mut grows, text).changed() {
        let mut by = Way::ZERO;
        let change = Change::map(&target.file, |map| by = map.set_infinite(grows));
        if let (Some(change), Some(level)) = (change, editor.level_mut()) {
            // Its first cell is another one now: nothing is seen to move.
            level
                .doc
                .edit("Change the Edge of the Map", |tx| moved(tx, target.id, change, by));
        }
    }
    if map.is_infinite() {
        sections::hint(ui, "It has no edge: where you paint, there it is.");
    } else {
        let mut size = map.size();
        row(ui, "Cells", |ui| {
            let x = ui.add(egui::DragValue::new(&mut size.x).range(1..=20_000)).changed();
            ui.label("×");
            let y = ui.add(egui::DragValue::new(&mut size.y).range(1..=20_000)).changed();
            if x || y {
                let mut by = Way::ZERO;
                let change = Change::map(&target.file, |map| by = map.set_size(size));
                if let (Some(change), Some(level)) = (change, editor.level_mut()) {
                    level.doc.edit("Resize the Map", |tx| moved(tx, target.id, change, by));
                }
            }
        });
    }
    ui.separator();
    lay_rows(ui, editor, target, map);
    ui.separator();
    if widgets::menu_item(ui, icons::FOLDER_OPEN, "Show the File", None, true).clicked() {
        editor.request(Request::Reveal(PathBuf::from(&target.file)));
        ui.close();
    }
}

/// How the picture is cut into tiles.
fn cut_menu(ui: &mut Ui, level: &mut Level, target: &Target, set: &Set) {
    ui.set_width(290.0);
    let now = Cuts {
        tile: set.tile(),
        margin: set.margin(),
        spacing: set.spacing(),
    };
    let mut by = now;
    let common = [8, 16, 18, 24, 32, 48, 64, 128];
    let list = common.map(|side| (side.to_string(), format!("{side} × {side} pixels")));
    let on = common.iter().position(|side| IVec2::splat(*side) == by.tile);
    if let Some(i) = sections::chips(ui, on, &list) {
        by.tile = IVec2::splat(common[i]);
    }
    let mut done = false;
    let field = |ui: &mut Ui, value: &mut i32, least: i32, done: &mut bool| {
        let response = ui.add(egui::DragValue::new(value).range(least..=4096).speed(0.1));
        *done |= response.drag_stopped() || response.lost_focus();
    };
    row(ui, "Tile", |ui| {
        field(ui, &mut by.tile.x, 1, &mut done);
        ui.label("×");
        field(ui, &mut by.tile.y, 1, &mut done);
    });
    row(ui, "Between", |ui| field(ui, &mut by.spacing, 0, &mut done));
    row(ui, "Around", |ui| field(ui, &mut by.margin, 0, &mut done));
    if ui.button(format!("{}  See for Yourself", icons::MAGIC_WAND)).clicked()
        && let Some(seen) = start::seen(set)
    {
        by = seen;
    }
    let count = sets::fits(set.image_size(), by.tile, by.margin, by.spacing);
    sections::hint(ui, &format!("{} × {} tiles", count.x, count.y));
    if by != now {
        start::cut_again(&mut level.doc, target, set, by);
    }
    if done {
        level.doc.seal();
    }
}
