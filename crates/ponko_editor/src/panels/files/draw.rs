//! How the Files panel draws: the folder tree, tiles and rows, the menus on
//! them, and the line at the bottom.

use eframe::egui::{
    self, Align, Align2, CornerRadius, CursorIcon, Key, Label, Layout, Pos2, Rect, Response, RichText, ScrollArea,
    Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2,
};

use super::list::{self, Item, Sort, State};
use super::{BUILT_IN, DraggedFile, FAVOURITES, Files, RECENT, find_uses, parent, special_title, take_drop};
use crate::editor::{Editor, Request};
use crate::import::Target;
use crate::log::Level as Weight;
use crate::project::{AssetKind, Project};
use crate::theme::{self, Theme, size, space, theme};
use crate::{files, icons, rearrange, settings, widgets};

/// The icon of an item and its colour.
fn icon(item: &Item, t: &Theme) -> (&'static str, egui::Color32) {
    match (&item.state, item.kind) {
        (State::Missing, _) => (icons::FILE_DASHED, t.warn),
        (State::Broken(_), kind) => (kind.icon(), t.text_faint),
        _ if item.name == BUILT_IN => (icons::SHAPES, t.accent),
        _ if item.folder => (icons::FOLDER, t.text_dim),
        (_, AssetKind::Level) => (item.kind.icon(), t.accent),
        (_, AssetKind::Model) => (model_icon(&item.name), t.kind_3d),
        (_, AssetKind::Image) => (item.kind.icon(), t.kind_2d),
        (_, AssetKind::Prefab) => (item.kind.icon(), t.kind_light),
        (_, kind) => (kind.icon(), t.text_dim),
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

/// How visible an item is.
fn strength(item: &Item) -> f32 {
    if item.state == State::Skipped { 0.45 } else { 1.0 }
}

impl Files {
    /// Selecting, opening, dragging and the menu of an item, the same for a
    /// tile and a row.
    fn answer(&mut self, ui: &Ui, editor: &mut Editor, i: usize, item: &Item, response: &Response) {
        let info = egui::WidgetInfo::selected(
            egui::Role::ListItem,
            true,
            self.picked.contains(&item.name),
            &item.title,
        );
        response.widget_info(|| info.clone());
        let on = self.picked.contains(&item.name);
        if response.clicked() {
            self.click(i, ui.input(|i| i.modifiers));
        }
        if response.secondary_clicked() && !on {
            self.pick(&item.name);
        }
        if response.double_clicked() {
            self.open_item(editor, item);
        }
        if response.drag_started_by(egui::PointerButton::Primary) && !on {
            self.pick(&item.name);
        }
        let gone = item.state == State::Missing || item.state == State::Code;
        if response.dragged() && !gone && item.name != BUILT_IN {
            let there = self
                .items
                .iter()
                .filter(|i| !matches!(i.state, State::Missing | State::Code));
            let all = there.filter(|i| self.picked.contains(&i.name) || i.name == item.name);
            let (folders, files): (Vec<_>, Vec<_>) = all.partition(|i| i.folder);
            ghost(ui, item, folders.len() + files.len());
            let names = |items: Vec<&Item>| items.into_iter().map(|i| i.name.clone()).collect();
            response.dnd_set_drag_payload(DraggedFile(item.name.clone(), names(files), names(folders)));
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if item.folder && item.name != BUILT_IN {
            editor.drop_spot(response.rect, Target::Folder(item.name.clone()));
            take_drop(ui, editor, response, &item.name);
        }
        if !item.name.ends_with(':') {
            response.context_menu(|ui| self.menu(ui, editor, item));
        }
        if !response.dragged() && !response.context_menu_opened() {
            self.hint(ui, editor, item, response);
        }
    }

    /// What is said about an item under the pointer.
    fn hint(&self, ui: &Ui, editor: &Editor, item: &Item, response: &Response) {
        let t = theme(ui);
        response.clone().on_hover_ui(|ui| {
            ui.label(&item.name);
            let small = |text: String| RichText::new(text).size(size::SMALL).color(t.text_dim);
            match &item.state {
                State::Broken(why) => drop(ui.label(RichText::new(why).size(size::SMALL).color(t.error))),
                State::Missing => {
                    let text = format!("There is no such file; it is {}.", item.note);
                    ui.label(RichText::new(text).size(size::SMALL).color(t.warn));
                }
                State::Skipped => {
                    ui.label(small("Left out of the shipped game by cook.json".into()));
                }
                State::Fine | State::Code => {}
            }
            if let Some(project) = &editor.project
                && let Some(about) = about(project, item)
            {
                ui.label(small(about));
            }
        });
    }

    pub(super) fn tile(&mut self, ui: &mut Ui, editor: &mut Editor, i: usize, item: &Item, rect: Rect) {
        let t = theme(ui);
        let response = ui.interact(
            rect,
            ui.scope_id().with(("file", &item.name, i)),
            Sense::click_and_drag(),
        );
        let on = self.picked.contains(&item.name);
        let round = CornerRadius::same(space::ROUND + 1);
        if on {
            ui.painter().rect_filled(rect, round, t.selected);
        } else if response.hovered() || response.context_menu_opened() {
            ui.painter().rect_filled(rect, round, t.raised);
        }
        if self.keys && self.at.as_deref() == Some(&item.name) {
            let line = Stroke::new(1.0, t.accent.gamma_multiply(0.7));
            ui.painter().rect_stroke(rect, round, line, StrokeKind::Inside);
        }
        let side = editor.workspace.files.tile;
        let picture = Rect::from_min_size(
            Pos2::new(rect.center().x - side / 2.0, rect.top() + 6.0),
            Vec2::splat(side),
        );
        self.picture(ui, editor, item, picture, true);
        let below = Rect::from_min_max(
            Pos2::new(rect.left() + 3.0, rect.bottom() - 24.0),
            rect.max - Vec2::splat(3.0),
        );
        self.name(ui, editor, item, below, Align::Center);
        self.answer(ui, editor, i, item, &response);
    }

    /// The name, or the box to change it.
    fn name(&mut self, ui: &mut Ui, editor: &mut Editor, item: &Item, at: Rect, align: Align) {
        if self.renaming.as_ref().is_some_and(|(of, _)| *of == item.name) {
            self.type_name(ui, editor, at);
            return;
        }
        let t = theme(ui);
        let color = if item.state == State::Missing { t.warn } else { t.text };
        let text = RichText::new(&item.title)
            .size(size::SMALL)
            .color(color.gamma_multiply(strength(item)));
        let layout = match align {
            Align::Center => Layout::centered_and_justified(egui::Direction::TopDown),
            _ => Layout::left_to_right(Align::Center),
        };
        ui.scope_builder(UiBuilder::new().max_rect(at).layout(layout), |ui| {
            ui.add(Label::new(text).truncate().selectable(false));
        });
    }

    /// The picture of an item, or its icon.
    fn picture(&self, ui: &Ui, editor: &mut Editor, item: &Item, room: Rect, badge: bool) {
        let t = theme(ui);
        let project = editor.project.as_ref();
        let real = !item.folder && !matches!(item.state, State::Missing | State::Code);
        let shown = project
            .filter(|_| real)
            .and_then(|p| editor.thumbnails.get(ui.ctx(), p, &item.name));
        let large = room.width() > 30.0;
        let mut painter = ui.painter().clone();
        painter.multiply_opacity(strength(item));
        if let Some(shown) = &shown {
            shown.paint(&painter, room, if on(self, item) { t.text } else { t.text_dim });
        } else {
            let (icon, color) = icon(item, &t);
            let size = if large {
                (room.width() * 0.56).clamp(26.0, 64.0)
            } else {
                size::ICON
            };
            painter.text(room.center(), Align2::CENTER_CENTER, icon, theme::regular(size), color);
        }
        // What it is, where the picture alone doesn't say it.
        let tells = matches!(
            item.kind,
            AssetKind::Prefab | AssetKind::Level | AssetKind::Tilemap | AssetKind::Terrain | AssetKind::Material
        );
        let (sign, color) = match &item.state {
            State::Broken(_) => (icons::WARNING, t.error),
            _ if shown.is_some() && tells => icon(item, &t),
            _ => return,
        };
        if badge {
            let at = room.right_bottom() - Vec2::splat(5.0);
            painter.circle(at, 9.5, t.panel, Stroke::new(1.0, t.line));
            painter.text(at, Align2::CENTER_CENTER, sign, theme::regular(12.0), color);
        }
    }

    pub(super) fn row(&mut self, ui: &mut Ui, editor: &mut Editor, i: usize, item: &Item, rect: Rect) {
        let t = theme(ui);
        let response = ui.interact(
            rect,
            ui.scope_id().with(("file", &item.name, i)),
            Sense::click_and_drag(),
        );
        let on = self.picked.contains(&item.name);
        let round = CornerRadius::same(space::ROUND);
        if on {
            ui.painter().rect_filled(rect, round, t.selected);
        } else if response.hovered() || response.context_menu_opened() {
            ui.painter().rect_filled(rect, round, t.raised);
        }
        let columns = Columns::of(rect.width());
        let icon = Rect::from_min_size(rect.min + Vec2::new(4.0, 2.0), Vec2::splat(rect.height() - 4.0));
        self.picture(ui, editor, item, icon, false);
        let end = rect.left() + columns.name;
        let name = Rect::from_min_max(Pos2::new(icon.right() + 8.0, rect.top()), Pos2::new(end, rect.bottom()));
        self.name(ui, editor, item, name, Align::Min);
        let facts = editor.project.as_ref().and_then(|p| Some((p, p.asset(&item.name)?)));
        let small = theme::regular(size::SMALL);
        let cell = |from: f32, text: String, color: egui::Color32| {
            let at = Pos2::new(rect.left() + from, rect.center().y);
            let room = Rect::from_min_max(Pos2::new(at.x, rect.top()), rect.max);
            ui.painter().with_clip_rect(room.intersect(ui.clip_rect())).text(
                at,
                Align2::LEFT_CENTER,
                text,
                small.clone(),
                color,
            );
        };
        let mut note = item.note.clone();
        let mut note_color = t.text_dim;
        if let State::Broken(why) = &item.state {
            (note, note_color) = (format!("{} {why}", icons::WARNING), t.error);
        } else if note.is_empty() && !self.search.is_empty() {
            note = parent(&item.name).to_string();
        }
        if !note.is_empty() {
            cell(columns.name + 8.0, note, note_color);
        } else if let Some(at) = columns.kind.filter(|_| item.is_built_in()) {
            cell(at, item.kind.name().to_string(), t.text_dim);
        } else if let Some((project, asset)) = facts {
            if let Some(at) = columns.kind {
                let kind = if asset.folder { "Folder" } else { asset.kind.name() };
                cell(at, kind.to_string(), t.text_dim);
            }
            if let Some(at) = columns.size.filter(|_| !asset.folder) {
                cell(at, bytes(asset.size), t.text_dim);
            }
            if let Some(at) = columns.used.filter(|_| !asset.folder) {
                let uses = project.index.uses(&asset.name).len();
                let text = if uses == 0 { "–".to_string() } else { uses.to_string() };
                cell(at, text, if uses == 0 { t.text_faint } else { t.text_dim });
            }
            if let Some(at) = columns.changed.filter(|_| !asset.folder) {
                cell(at, when(asset.changed), t.text_dim);
            }
        }
        self.answer(ui, editor, i, item, &response);
    }

    /// The names of the columns, to sort by.
    pub(super) fn header(&self, ui: &mut Ui, editor: &mut Editor) {
        let t = theme(ui);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
        let columns = Columns::of(rect.width() - 10.0 - space::S * 2.0);
        let left = rect.left() + space::S;
        let looks = &mut editor.workspace.files;
        for (at, text, sort) in [
            (Some(30.0), "Name", Some(Sort::Name)),
            (columns.kind, "Kind", Some(Sort::Kind)),
            (columns.size, "Size", Some(Sort::Size)),
            (columns.used, "Used in", None),
            (columns.changed, "Changed", Some(Sort::Changed)),
        ] {
            let Some(at) = at else { continue };
            let mut shown = text.to_string();
            if sort == Some(looks.sort) {
                let caret = if looks.backwards {
                    icons::CARET_UP
                } else {
                    icons::CARET_DOWN
                };
                shown = format!("{text}  {caret}");
            }
            let font = theme::regular(size::SMALL);
            let place = ui.painter().text(
                Pos2::new(left + at, rect.center().y),
                Align2::LEFT_CENTER,
                shown,
                font,
                t.text_faint,
            );
            if let Some(sort) = sort {
                let hit = ui.interact(place.expand(4.0), ui.scope_id().with(text), Sense::click());
                if hit.clicked() {
                    looks.backwards = looks.sort == sort && !looks.backwards;
                    looks.sort = sort;
                }
            }
        }
        ui.painter()
            .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, t.line));
    }

    fn type_name(&mut self, ui: &mut Ui, editor: &mut Editor, at: Rect) {
        let Some((from, mut name)) = self.renaming.take() else {
            return;
        };
        match name_box(ui, at, ("rename", &from), &mut name) {
            Typing::Goes => self.renaming = Some((from, name)),
            Typing::Done => {
                if let Err(error) = files::rename(editor, &from, &name) {
                    editor.toast(Weight::Error, error);
                }
            }
            Typing::Given => {}
        }
    }

    /// The tile or row of a file about to be made.
    pub(super) fn making(&mut self, ui: &mut Ui, editor: &mut Editor, rect: Rect, row: bool) {
        let Some((new, mut name)) = self.making.take() else {
            return;
        };
        let t = theme(ui);
        ui.painter()
            .rect_filled(rect, CornerRadius::same(space::ROUND + 1), t.selected);
        let (icon, below, size) = if row {
            let icon = Rect::from_min_size(rect.min + Vec2::new(4.0, 2.0), Vec2::splat(rect.height() - 4.0));
            let right = Pos2::new(rect.left() + 280.0, rect.bottom());
            (
                icon,
                Rect::from_min_max(Pos2::new(icon.right() + 6.0, rect.top()), right),
                size::ICON,
            )
        } else {
            let icon = Rect::from_min_max(rect.min, rect.max - Vec2::new(0.0, 26.0));
            let below = Rect::from_min_max(
                Pos2::new(rect.left() + 3.0, rect.bottom() - 24.0),
                rect.max - Vec2::splat(3.0),
            );
            (icon, below, 34.0)
        };
        ui.painter().text(
            icon.center(),
            Align2::CENTER_CENTER,
            new.icon,
            theme::regular(size),
            t.accent,
        );
        match name_box(ui, below, ("new", "file"), &mut name) {
            Typing::Goes => self.making = Some((new, name)),
            Typing::Done => self.make(editor, new, &name),
            Typing::Given => {}
        }
    }

    /// The menu of the right button on a file or folder.
    fn menu(&mut self, ui: &mut Ui, editor: &mut Editor, item: &Item) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let one = self.picked.len() < 2;
        let real = item.is_real();
        let entry = |ui: &mut Ui, icon: &str, text: &str, key: Option<Key>, command: bool| {
            let modifiers = if command {
                egui::Modifiers::COMMAND
            } else {
                egui::Modifiers::NONE
            };
            let keys = key.map(|key| egui::KeyboardShortcut::new(modifiers, key));
            let clicked = widgets::menu_item(ui, icon, text, keys.as_ref(), true).clicked();
            if clicked {
                ui.close();
            }
            clicked
        };
        if one && item.state != State::Missing {
            if entry(ui, icons::ARROW_SQUARE_OUT, "Open", Some(Key::Enter), false) {
                self.open_item(editor, item);
            }
            if !item.folder {
                if item.state != State::Code && entry(ui, icons::EYE, "Preview", Some(Key::Space), false) {
                    self.preview(editor);
                }
                if real && entry(ui, icons::APP_WINDOW, "Open in Its Own Program", None, false) {
                    files::open_outside(editor, &format!("assets/{}", item.name));
                }
            }
            if !item.is_built_in() && entry(ui, icons::FOLDER_OPEN, "Show in File Manager", None, false) {
                let project = editor.project.as_ref();
                let file = project.map(|p| {
                    if real {
                        p.file(&item.name)
                    } else {
                        p.root.join(&item.name)
                    }
                });
                if let Some(file) = file {
                    editor.request(Request::Reveal(file));
                }
            }
            ui.separator();
        }
        if one && !item.folder {
            if item.state != State::Code && !item.is_built_in() {
                let keys = egui::KeyboardShortcut::new(egui::Modifiers::ALT, Key::F12);
                if widgets::menu_item(ui, icons::LINK, "Find Uses", Some(&keys), true).clicked() {
                    ui.close();
                    find_uses(editor, &item.name);
                }
            }
            if entry(ui, icons::COPY, "Copy Path", None, false) {
                ui.ctx().copy_text(item.name.clone());
            }
            if item.state == State::Fine && entry(ui, icons::CODE, "Copy as Code", None, false) {
                let solid = editor.project.as_ref().is_some_and(|p| p.is_solid(&item.name));
                ui.ctx().copy_text(files::as_code(&item.name, item.kind, solid));
            }
        }
        if !real {
            return;
        }
        let chosen = self.chosen();
        let kinds: Vec<_> = editor
            .project
            .as_ref()
            .map_or_else(Vec::new, |p| chosen.iter().map(|name| p.kind(name)).collect());
        let mut made = false;
        for action in inventory::iter::<super::FileAction>.into_iter() {
            if !item.folder && !kinds.is_empty() && (action.fits)(&kinds) {
                if !std::mem::replace(&mut made, true) {
                    ui.separator();
                }
                if entry(ui, action.icon, action.name, None, false) {
                    (action.run)(editor, &chosen);
                }
            }
        }
        if made {
            ui.separator();
        }
        let looks = &mut editor.workspace.files;
        let favourite = looks.favourites.contains(&item.name);
        let text = if favourite {
            "Remove from Favourites"
        } else {
            "Add to Favourites"
        };
        if one && entry(ui, icons::STAR, text, None, false) {
            if favourite {
                looks.favourites.retain(|n| *n != item.name);
            } else {
                looks.favourites.push(item.name.clone());
            }
        }
        if one {
            ui.separator();
        }
        if entry(ui, icons::COPY_SIMPLE, "Duplicate", Some(Key::D), true) {
            self.duplicate(editor, &chosen);
        }
        if one && entry(ui, icons::PENCIL_SIMPLE, "Rename", Some(Key::F2), false) {
            self.start_rename(&item.name);
        }
        if entry(ui, icons::TRASH, "Move to Trash", Some(Key::Delete), false) {
            rearrange::delete(editor, chosen);
        }
    }

    /// The folders at the left.
    pub(super) fn tree(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let t = theme(ui);
        let frame = egui::Frame::new()
            .fill(t.panel)
            .inner_margin(egui::Margin::symmetric(4, 4));
        egui::Panel::left(ui.scope_id().with("folders"))
            .frame(frame)
            .default_size(176.0)
            .size_range(120.0..=360.0)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let area = ScrollArea::vertical().auto_shrink(false).id_salt("folders");
                area.show(ui, |ui| {
                    for (folder, icon) in [
                        (FAVOURITES, icons::STAR),
                        (RECENT, icons::CLOCK),
                        (BUILT_IN, icons::SHAPES),
                    ] {
                        self.branch(ui, editor, folder, special_title(folder), icon, 0, None);
                    }
                    ui.add_space(space::S);
                    let name = editor
                        .project
                        .as_ref()
                        .map_or("assets", |p| p.name.as_str())
                        .to_string();
                    self.branch(ui, editor, "", &name, icons::FOLDER, 0, None);
                    self.branches(ui, editor, "", 1);
                });
            });
    }

    fn branches(&mut self, ui: &mut Ui, editor: &mut Editor, folder: &str, depth: usize) {
        let Some(project) = &editor.project else { return };
        let is_open = |of: &str| list::children(&project.assets, of).any(|a| a.folder);
        let folders = list::children(&project.assets, folder).filter(|a| a.folder);
        let mut inside: Vec<(String, bool)> = folders.map(|a| (a.name.clone(), is_open(&a.name))).collect();
        inside.sort_by(|a, b| list::natural(&a.0, &b.0));
        for (name, more) in inside {
            let open = self.open.contains(&name);
            let icon = if open && more {
                icons::FOLDER_OPEN
            } else {
                icons::FOLDER
            };
            self.branch(ui, editor, &name, list::title(&name), icon, depth, more.then_some(open));
            if open {
                self.branches(ui, editor, &name, depth + 1);
            }
        }
    }

    #[expect(clippy::too_many_arguments, reason = "a line of the tree has that much to it")]
    fn branch(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        folder: &str,
        title: &str,
        icon: &str,
        depth: usize,
        open: Option<bool>,
    ) {
        let t = theme(ui);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 23.0), Sense::click());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let here = self.folder == folder && self.search.is_empty();
        let info = egui::WidgetInfo::selected(egui::Role::TreeItem, true, here, title);
        response.widget_info(|| info.clone());
        let round = CornerRadius::same(space::ROUND);
        if here {
            ui.painter().rect_filled(rect, round, t.selected);
        } else if response.hovered() {
            ui.painter().rect_filled(rect, round, t.raised);
        }
        let left = rect.left() + 6.0 + depth.saturating_sub(1) as f32 * 13.0;
        if let Some(open) = open {
            let at = Rect::from_center_size(Pos2::new(left + 5.0, rect.center().y), Vec2::new(16.0, 23.0));
            let caret = if open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
            ui.painter().text(
                at.center(),
                Align2::CENTER_CENTER,
                caret,
                theme::regular(10.0),
                t.text_faint,
            );
            if ui.interact(at, response.id.with("open"), Sense::click()).clicked() && !self.open.remove(folder) {
                self.open.insert(folder.to_string());
            }
        }
        let left = if depth > 0 { left + 14.0 } else { left };
        let color = if here { t.accent } else { t.text_dim };
        ui.painter().text(
            Pos2::new(left + 8.0, rect.center().y),
            Align2::CENTER_CENTER,
            icon,
            theme::regular(size::BODY),
            color,
        );
        let name = Rect::from_min_max(Pos2::new(left + 21.0, rect.top()), rect.max);
        let layout = Layout::left_to_right(Align::Center);
        ui.scope_builder(UiBuilder::new().max_rect(name).layout(layout), |ui| {
            let text = RichText::new(title).size(size::SMALL).color(t.text);
            ui.add(Label::new(text).truncate().selectable(false));
        });
        if !folder.ends_with(':') {
            editor.drop_spot(rect, Target::Folder(folder.to_string()));
        }
        if !folder.ends_with(':') {
            take_drop(ui, editor, &response, folder);
        }
        if response.clicked() {
            self.go_to(folder);
        }
        if response.double_clicked() && open.is_some() && !self.open.remove(folder) {
            self.open.insert(folder.to_string());
        }
    }

    /// What is selected, or how much there is.
    pub(super) fn footer(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let t = theme(ui);
        let frame = egui::Frame::new()
            .fill(t.panel)
            .inner_margin(egui::Margin::symmetric(12, 0));
        egui::Panel::bottom(ui.scope_id().with("about"))
            .exact_size(22.0)
            .frame(frame)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let small = |text: &str| RichText::new(text).size(size::SMALL);
                    let Some(project) = &editor.project else { return };
                    if let Some((done, all)) = editor.import.progress() {
                        ui.label(small(&format!("Copying {done} of {all} files…")).color(t.accent));
                        return;
                    }
                    let mut picked = self.items.iter().filter(|i| self.picked.contains(&i.name));
                    let (Some(item), None) = (picked.next().cloned(), picked.next()) else {
                        let count = |n: usize, one: &str| match n {
                            0 => None,
                            1 => Some(format!("1 {one}")),
                            n => Some(format!("{n} {one}s")),
                        };
                        let folders = self.items.iter().filter(|i| i.folder).count();
                        let files = count(
                            self.items.len() - folders,
                            if self.folder == BUILT_IN { "shape" } else { "file" },
                        );
                        let parts: Vec<String> = count(folders, "folder").into_iter().chain(files).collect();
                        let mut text = parts.join(", ");
                        if self.picked.len() > 1 {
                            text = format!("{} selected of {text}", self.picked.len());
                        }
                        ui.label(small(&text).color(t.text_faint));
                        return;
                    };
                    ui.label(small(&item.title).color(t.text));
                    if let State::Broken(why) = &item.state {
                        let text = format!("  ·  {}  {why}", icons::WARNING);
                        ui.add(Label::new(small(&text).color(t.error)).truncate());
                        return;
                    }
                    if let Some(about) = about(project, &item) {
                        ui.label(small(&format!("  ·  {about}")).color(t.text_dim));
                    }
                    if item.folder || item.is_built_in() || !project.index.ready || item.state == State::Code {
                        return;
                    }
                    let used = match files::used_in_words(project, std::slice::from_ref(&item.name)) {
                        Some(used) => used,
                        None if project.index.is_unused(&item.name, item.kind) => "not used".to_string(),
                        None => return,
                    };
                    ui.label(small("  ·  ").color(t.text_dim));
                    let used = Label::new(small(&used).color(t.text_dim))
                        .sense(Sense::click())
                        .truncate();
                    let used = ui.add(used).on_hover_text("Show where");
                    if used.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if used.clicked() {
                        find_uses(editor, &item.name);
                    }
                });
            });
    }
}

fn on(files: &Files, item: &Item) -> bool {
    files.picked.contains(&item.name)
}

/// Where the columns of the list begin; the narrower, the fewer.
struct Columns {
    name: f32,
    kind: Option<f32>,
    size: Option<f32>,
    used: Option<f32>,
    changed: Option<f32>,
}

impl Columns {
    fn of(width: f32) -> Self {
        const KIND: f32 = 90.0;
        const SIZE: f32 = 76.0;
        const USED: f32 = 66.0;
        const CHANGED: f32 = 110.0;
        let least = 170.0;
        let mut left = width;
        let mut take = |wide: f32| {
            let fits = left - wide >= least;
            if fits {
                left -= wide;
            }
            fits
        };
        let (kind, size, used, changed) = (take(KIND), take(SIZE), take(USED), take(CHANGED));
        let name = left;
        let mut at = name;
        let mut place = |there: bool, wide: f32| {
            let here = there.then_some(at);
            at += if there { wide } else { 0.0 };
            here
        };
        Self {
            name: name - 8.0,
            kind: place(kind, KIND),
            size: place(size, SIZE),
            used: place(used, USED),
            changed: place(changed, CHANGED),
        }
    }
}

enum Typing {
    Goes,
    Done,
    Given,
}

/// A box to type a file's name in; the part before the ending is selected.
fn name_box(ui: &mut Ui, at: Rect, id: (&str, &str), name: &mut String) -> Typing {
    let id = ui.scope_id().with(("name of", id));
    let started = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let edit = TextEdit::singleline(name)
        .id(id.with("box"))
        .font(theme::regular(size::SMALL))
        .margin(egui::Margin::symmetric(4, 2));
    let edit = ui.put(at, edit);
    if !started {
        edit.request_focus();
        ui.data_mut(|d| d.insert_temp(id, true));
        let stem = match name.rfind('.') {
            Some(dot) if dot > 0 => name[..dot].chars().count(),
            _ => name.chars().count(),
        };
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), edit.id).unwrap_or_default();
        let range = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(stem));
        state.cursor.set_char_range(Some(range));
        state.store(ui.ctx(), edit.id);
        return Typing::Goes;
    }
    if !edit.lost_focus() {
        return Typing::Goes;
    }
    ui.data_mut(|d| d.remove::<bool>(id));
    if ui.input(|i| i.key_pressed(Key::Escape)) {
        Typing::Given
    } else {
        Typing::Done
    }
}

/// "64 × 64 · 2 KB".
fn about(project: &Project, item: &Item) -> Option<String> {
    let asset = project.asset(&item.name);
    if item.folder {
        let inside = list::children(&project.assets, &item.name).count();
        return Some(if inside == 1 {
            "1 file".into()
        } else {
            format!("{inside} files")
        });
    }
    let asset = asset?;
    let mut parts = Vec::new();
    if let Some(facts) = project.index.facts(&item.name) {
        parts.extend(facts.pixels.map(|[w, h]| format!("{w} × {h}")));
        if matches!(item.kind, AssetKind::Level | AssetKind::Prefab) {
            parts.push(match facts.entities {
                1 => "1 entity".to_string(),
                many => format!("{many} entities"),
            });
        }
    }
    parts.push(bytes(asset.size));
    Some(parts.join("  ·  "))
}

/// A file's size in words.
pub fn bytes(size: u64) -> String {
    match size {
        0..1024 => format!("{size} B"),
        1024..1_048_576 => format!("{:.0} KB", size as f64 / 1024.0),
        _ => format!("{:.1} MB", size as f64 / 1_048_576.0),
    }
}

fn when(changed: Option<std::time::SystemTime>) -> String {
    let since = changed.and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
    since.map_or_else(String::new, |since| settings::ago(since.as_secs()))
}

/// The name of what is dragged, beside the pointer.
fn ghost(ui: &Ui, item: &Item, count: usize) {
    let t = theme(ui);
    let Some(at) = ui.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("dragged file"));
    let painter = ui.ctx().layer_painter(layer);
    let more = if count > 1 {
        format!("  and {} more", count - 1)
    } else {
        String::new()
    };
    let text = format!("{}  {}{more}", item.kind.icon(), item.title);
    let galley = painter.layout_no_wrap(text, theme::regular(size::BODY), t.text);
    let card = Rect::from_min_size(at + Vec2::new(12.0, 8.0), galley.size() + Vec2::new(16.0, 8.0));
    let round = CornerRadius::same(space::ROUND);
    painter.rect(card, round, t.raised, Stroke::new(1.0, t.accent), StrokeKind::Inside);
    painter.galley(card.min + Vec2::new(8.0, 4.0), galley, t.text);
}
