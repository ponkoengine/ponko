//! The Files panel: the project's assets folder as tiles with pictures.
//! Files can be dragged into the views and onto fields of the inspector.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, Key, Layout, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, TextEdit, Ui, Vec2,
};
use ponko::assets::{BUILT_IN_MESHES, BUILT_IN_TEXTURES};

use super::{Panel, PanelDef, Place};
use crate::editor::{Editor, Request};
use crate::log::Level as Weight;
use crate::project::{AssetKind, kind_of};
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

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

/// An asset being dragged, by its name.
pub struct DraggedFile(pub String);

#[derive(Default)]
struct Files {
    /// The folder shown; empty for the top.
    folder: String,
    search: String,
    picked: Option<String>,
    /// The file whose name is being typed, and the name so far.
    renaming: Option<(String, String)>,
}

/// The folder of the engine's own shapes, which has no place on the disk.
const BUILT_IN: &str = "shape:";

struct Tile {
    name: String,
    title: String,
    kind: AssetKind,
    folder: bool,
}

impl Files {
    fn tiles(&self, editor: &Editor) -> Vec<Tile> {
        let Some(project) = &editor.project else {
            return Vec::new();
        };
        let tile = |name: &str, folder: bool, kind: AssetKind| {
            let title = match name.strip_prefix(BUILT_IN) {
                Some(shape) => crate::document::words(shape),
                None => name.rsplit('/').next().unwrap_or(name).to_string(),
            };
            Tile {
                name: name.to_string(),
                title,
                kind,
                folder,
            }
        };
        let built_in = || {
            let names = BUILT_IN_TEXTURES.iter().chain(&BUILT_IN_MESHES);
            names.map(|name| tile(name, false, kind_of(name))).collect::<Vec<_>>()
        };
        if self.folder == BUILT_IN {
            return built_in();
        }
        let typed = self.search.to_lowercase();
        let mut tiles: Vec<Tile> = project
            .assets
            .iter()
            .filter(|a| {
                if typed.is_empty() {
                    a.parent() == self.folder
                } else {
                    !a.folder && a.name.to_lowercase().contains(&typed)
                }
            })
            .map(|a| tile(&a.name, a.folder, a.kind))
            .collect();
        tiles.sort_by_key(|t| !t.folder);
        if typed.is_empty() && self.folder.is_empty() {
            let mut shapes = tile(BUILT_IN, true, AssetKind::Other);
            shapes.title = "Built-in shapes".into();
            tiles.insert(0, shapes);
        }
        tiles
    }

    /// The way from the top to the folder shown, each part to click.
    fn path(&mut self, ui: &mut Ui, editor: &Editor) {
        let t = theme(ui);
        let mut to = None;
        let part = |ui: &mut Ui, text: &str, last: bool| {
            let color = if last { t.text } else { t.text_dim };
            let button = egui::Button::new(RichText::new(text).color(color)).frame_when_inactive(false);
            ui.add(button).clicked()
        };
        let top = editor.project.as_ref().map_or("assets", |p| p.name.as_str());
        if part(ui, top, self.folder.is_empty()) {
            to = Some(String::new());
        }
        let mut so_far = String::new();
        let parts: Vec<&str> = self.folder.split('/').filter(|p| !p.is_empty()).collect();
        for (i, name) in parts.iter().enumerate() {
            ui.label(RichText::new(icons::CARET_RIGHT).size(size::SMALL).color(t.text_faint));
            if i > 0 {
                so_far.push('/');
            }
            so_far.push_str(name);
            let shown = if *name == BUILT_IN { "Built-in shapes" } else { name };
            if part(ui, shown, i + 1 == parts.len()) {
                to = Some(so_far.clone());
            }
        }
        if let Some(to) = to {
            self.folder = to;
        }
    }

    fn new_folder(&mut self, editor: &mut Editor) {
        let Some(project) = &mut editor.project else { return };
        let name = project.free_name(&self.folder, "folder", "");
        match std::fs::create_dir_all(project.file(&name)) {
            Ok(()) => {
                project.rescan();
                let title = name.rsplit('/').next().unwrap_or(&name).to_string();
                self.renaming = Some((name, title));
            }
            Err(error) => editor.toast(Weight::Error, format!("Can't make a folder: {error}")),
        }
    }

    fn rename(&mut self, editor: &mut Editor, from: &str, to: &str) {
        let to = to.trim();
        let Some(project) = &mut editor.project else { return };
        let bad = to.is_empty() || to.starts_with('.') || to.contains(['/', '\\', ':']);
        let parent = from
            .rsplit_once('/')
            .map(|(parent, _)| format!("{parent}/"))
            .unwrap_or_default();
        let target = format!("{parent}{to}");
        if bad || target == from {
            return;
        }
        if project.file(&target).exists() {
            editor.toast(Weight::Warn, format!("There is a {to} already."));
            return;
        }
        if let Err(error) = std::fs::rename(project.file(from), project.file(&target)) {
            editor.toast(Weight::Error, format!("Not renamed: {error}"));
            return;
        }
        project.rescan();
        self.picked = Some(target.clone());
        // What is open goes on under its new name.
        editor.renamed(from, &target);
    }
}

/// Has the panel show asset `name` and pick it.
pub fn show(ctx: &egui::Context, name: &str) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("file to show"), name.to_string()));
}

impl Panel for Files {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        if let Some(name) = ui.data_mut(|d| d.remove_temp::<String>(egui::Id::unique("file to show"))) {
            self.search.clear();
            self.folder = name.rsplit_once('/').map_or(String::new(), |(folder, _)| folder.into());
            self.picked = Some(name);
        }
        widgets::toolbar(ui, |ui| {
            self.path(ui, editor);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let real = self.folder != BUILT_IN;
                ui.add_enabled_ui(real, |ui| {
                    if widgets::icon_button(ui, icons::FOLDER_PLUS, false, "New folder").clicked() {
                        self.new_folder(editor);
                    }
                    if widgets::icon_button(ui, icons::FILE_PLUS, false, "New level here").clicked() {
                        let folder = if self.folder.is_empty() { "levels" } else { &self.folder };
                        editor.new_level(folder);
                    }
                });
                widgets::search(ui, &mut self.search, "Search files", 170.0);
            });
        });
        let tiles = self.tiles(editor);
        if tiles.is_empty() {
            let (title, text) = if self.search.is_empty() {
                (
                    "An empty folder",
                    "Put images, models and sounds into your project's assets folder; they show up here.",
                )
            } else {
                ("Nothing found", "No file has this in its name.")
            };
            widgets::empty(ui, icons::FOLDER_OPEN, title, text, |ui| {
                if self.search.is_empty()
                    && widgets::button(ui, icons::ARROW_SQUARE_OUT, "Show the folder").clicked()
                    && let Some(project) = &editor.project
                {
                    let folder = project.file(&self.folder);
                    editor.request(Request::Reveal(folder));
                }
            });
            return;
        }
        let tile = Vec2::new(92.0, 98.0);
        let gap = space::S;
        let width = ui.available_width() - 16.0;
        let columns = (((width + gap) / (tile.x + gap)) as usize).max(1);
        let rows = tiles.len().div_ceil(columns);
        ui.add_space(space::S);
        ui.spacing_mut().item_spacing = Vec2::splat(gap);
        let area = ScrollArea::vertical().auto_shrink(false);
        area.show_rows(ui, tile.y, rows, |ui, range| {
            for row in range {
                ui.horizontal(|ui| {
                    ui.add_space(space::M);
                    for item in tiles.iter().skip(row * columns).take(columns) {
                        self.tile(ui, editor, item, tile);
                    }
                });
            }
        });
    }
}

impl Files {
    fn tile(&mut self, ui: &mut Ui, editor: &mut Editor, item: &Tile, size: Vec2) {
        let t = theme(ui);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let on = self.picked.as_deref() == Some(&item.name);
        let info = egui::WidgetInfo::selected(egui::Role::ListItem, true, on, &item.title);
        response.widget_info(|| info.clone());
        let round = CornerRadius::same(space::ROUND + 1);
        if on {
            ui.painter().rect_filled(rect, round, t.selected);
        } else if response.hovered() {
            ui.painter().rect_filled(rect, round, t.raised);
        }
        let picture = Rect::from_center_size(rect.center_top() + Vec2::new(0.0, 38.0), Vec2::splat(60.0));
        let file = editor.project.as_ref().map(|p| p.file(&item.name));
        let shown = file
            .clone()
            .filter(|_| item.kind == AssetKind::Image && !item.folder)
            .and_then(|file| editor.thumbnails.get(ui.ctx(), &item.name, file));
        if let Some(shown) = shown {
            let fit = Rect::from_center_size(picture.center(), shown.fit(picture.size(), 3.0));
            let whole = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
            ui.painter().image(shown.texture.id(), fit, whole, Color32::WHITE);
        } else {
            let (icon, color) = match (item.folder, item.kind) {
                (true, _) if item.name == BUILT_IN => (icons::SHAPES, t.accent),
                (true, _) => (icons::FOLDER, t.text_dim),
                (_, AssetKind::Level) => (item.kind.icon(), t.accent),
                (_, AssetKind::Model) => (model_icon(&item.name), t.kind_3d),
                (_, AssetKind::Image) => (item.kind.icon(), t.kind_2d),
                (_, kind) => (kind.icon(), t.text_faint),
            };
            ui.painter().text(
                picture.center(),
                Align2::CENTER_CENTER,
                icon,
                theme::regular(36.0),
                color,
            );
        }
        let below = Rect::from_min_max(
            egui::pos2(rect.left() + 3.0, rect.bottom() - 26.0),
            rect.max - Vec2::splat(3.0),
        );
        if self.renaming.as_ref().is_some_and(|(of, _)| *of == item.name) {
            self.type_name(ui, editor, below);
            return;
        }
        let title = egui::Label::new(RichText::new(&item.title).size(size::SMALL).color(t.text)).truncate();
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(below)
                .layout(Layout::centered_and_justified(egui::Direction::TopDown)),
            |ui| ui.add(title.selectable(false)),
        );

        if response.clicked() {
            self.picked = Some(item.name.clone());
        }
        let enter =
            on && !ui.ctx().text_edit_focused() && response.hovered() && ui.input(|i| i.key_pressed(Key::Enter));
        if response.double_clicked() || enter {
            if item.folder {
                self.folder.clone_from(&item.name);
                self.search.clear();
            } else if !item.name.starts_with(BUILT_IN) {
                editor.request(Request::Open(item.name.clone()));
            }
        }
        if !item.folder {
            response.dnd_set_drag_payload(DraggedFile(item.name.clone()));
            if response.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                ghost(ui, item);
            }
        }
        let built_in = item.name.starts_with(BUILT_IN);
        if !built_in {
            response.context_menu(|ui| {
                if !item.folder && widgets::menu_item(ui, icons::ARROW_SQUARE_OUT, "Open", None, true).clicked() {
                    editor.request(Request::Open(item.name.clone()));
                    ui.close();
                }
                if widgets::menu_item(ui, icons::PENCIL_SIMPLE, "Rename", None, true).clicked() {
                    self.renaming = Some((item.name.clone(), item.title.clone()));
                    ui.close();
                }
                if widgets::menu_item(ui, icons::COPY, "Copy Name", None, true).clicked() {
                    ui.ctx().copy_text(item.name.clone());
                    ui.close();
                }
                if widgets::menu_item(ui, icons::FOLDER_OPEN, "Show in Folder", None, true).clicked() {
                    if let Some(file) = &file {
                        editor.request(Request::Reveal(file.clone()));
                    }
                    ui.close();
                }
            });
        }
        if !response.dragged() && !built_in {
            response.on_hover_text(&item.name);
        }
    }

    fn type_name(&mut self, ui: &mut Ui, editor: &mut Editor, at: Rect) {
        let Some((from, mut name)) = self.renaming.take() else {
            return;
        };
        let id = ui.scope_id().with(("name of", &from));
        let started = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
        let edit = ui.put(at, TextEdit::singleline(&mut name).font(theme::regular(size::SMALL)));
        if !started {
            edit.request_focus();
            ui.data_mut(|d| d.insert_temp(id, true));
        } else if edit.lost_focus() {
            ui.data_mut(|d| d.remove::<bool>(id));
            if !ui.input(|i| i.key_pressed(Key::Escape)) {
                self.rename(editor, &from, &name);
            }
            return;
        }
        self.renaming = Some((from, name));
    }
}

fn model_icon(name: &str) -> &'static str {
    match name.strip_prefix(BUILT_IN) {
        Some("sphere") => icons::SPHERE,
        Some("cylinder" | "capsule") => icons::CYLINDER,
        Some("cone") => icons::TRIANGLE,
        Some("plane") => icons::SQUARE_HALF,
        _ => icons::CUBE,
    }
}

/// The name of what is dragged, beside the pointer.
fn ghost(ui: &Ui, item: &Tile) {
    let t = theme(ui);
    let Some(at) = ui.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("dragged file"));
    let painter = ui.ctx().layer_painter(layer);
    let text = format!("{}  {}", item.kind.icon(), item.title);
    let galley = painter.layout_no_wrap(text, theme::regular(size::BODY), t.text);
    let card = Rect::from_min_size(at + Vec2::new(12.0, 8.0), galley.size() + Vec2::new(16.0, 8.0));
    let round = CornerRadius::same(space::ROUND);
    painter.rect(card, round, t.raised, Stroke::new(1.0, t.accent), StrokeKind::Inside);
    painter.galley(card.min + Vec2::new(8.0, 4.0), galley, t.text);
}
