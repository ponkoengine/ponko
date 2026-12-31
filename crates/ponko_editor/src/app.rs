//! The window: the bar at the top, the docked tabs, the line at the
//! bottom, and what lies over them (palette, questions, messages).

use std::path::Path;
use std::time::Instant;

use eframe::egui::{
    self, Align, Align2, CornerRadius, Frame, Id, Layout, Margin, Order, Panel, RichText, Sense, Stroke, Ui, Vec2,
};
use egui_dock::DockState;

use crate::commands::{self, Menu};
use crate::dock::{self, Open, Tab};
use crate::editor::{Editor, Leaving, Request};
use crate::level::Level;
use crate::log::Level as Weight;
use crate::panels::Panel as _;
use crate::panels::files::Files;
use crate::settings::Settings;
use crate::stage::Gpu;
use crate::theme::{self, size, space, theme};
use crate::widgets::{self, icon, icon_button};
use crate::{
    icons, import, keys, logo, new_component, outside, palette, panels, playing, preview, rearrange, sizes, start,
};

pub struct App {
    pub editor: Editor,
    dock: DockState<Tab>,
    open: Open,
    /// The size the first layout is made for.
    size: Vec2,
    saved: Instant,
    /// Whether something was pressed or typed into, to end joined edits.
    focus: Option<Id>,
    title: String,
    /// The files shown over the view, and whether they were just now.
    drawer: Files,
    drawn: bool,
}

impl App {
    pub fn new(ctx: &egui::Context, gpu: Option<Gpu>, settings: Settings, size: Vec2) -> Self {
        theme::install_fonts(ctx);
        theme::apply(ctx, settings.theme);
        keys::apply(&settings.keys);
        if settings.zoom > 0.0 {
            // `set_zoom_factor` keeps the size of the window as it was the
            // frame before. Ahead of the first that is egui's 10000 x 10000,
            // and the view of a level that large takes gigabytes.
            ctx.options_mut(|options| options.zoom_factor = settings.zoom);
        }
        Self {
            editor: Editor::new(ctx, gpu, settings),
            dock: DockState::new(vec![Tab::Welcome]),
            open: Open::default(),
            size,
            saved: Instant::now(),
            focus: None,
            title: String::new(),
            drawer: Files::default(),
            drawn: false,
        }
    }

    /// Draws one frame of the window and does what was asked for in it.
    pub fn frame(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.size = ui.max_rect().size();
        self.editor.update();
        outside::update(&mut self.editor);
        self.editor.page_loads = false;
        // What a press begins is never a part of what was typed before.
        if ctx.input(|i| i.pointer.any_pressed()) {
            self.editor.seal();
        }
        import::update(&ctx, &mut self.editor);
        let close = ctx.input(|i| i.viewport().close_requested());
        if (close || std::mem::take(&mut self.editor.closes)) && !self.editor.quit {
            self.remember();
            match ctx.memory(egui::Memory::focused).filter(|_| ctx.text_edit_focused()) {
                // What is typed counts, once its field has taken it over.
                Some(field) => {
                    ctx.memory_mut(|m| m.surrender_focus(field));
                    self.editor.closes = true;
                    ctx.request_repaint();
                }
                None => self.editor.leave(Leaving::Window),
            }
            if close && !self.editor.quit {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
        }
        if !self.editor.is_covered() {
            commands::handle_shortcuts(&ctx, &mut self.editor);
        }
        self.do_requests();
        crate::timelines::step(&mut self.editor);

        if self.editor.game.full.is_some() && self.editor.game.open {
            egui::CentralPanel::no_frame().show(ui, |ui| panels::game::full(ui, &mut self.editor));
        } else if self.editor.project.is_some() {
            top_bar(ui, &mut self.editor);
            status_bar(ui, &mut self.editor);
            question(ui, &mut self.editor);
            import::question(ui, &mut self.editor);
            rearrange::bar(ui, &mut self.editor);
            crate::physics::bar(ui, &mut self.editor);
            let around = Frame::new().fill(theme(ui).base).inner_margin(Margin::same(4));
            let shown = egui::CentralPanel::no_frame().show(ui, |ui| {
                around.show(ui, |ui| dock::ui(ui, &mut self.editor, &mut self.dock, &mut self.open));
            });
            self.drawer(&ctx, shown.response.rect);
        } else {
            question(ui, &mut self.editor);
            start::ui(ui, &mut self.editor);
        }
        preview::ui(&ctx, &mut self.editor);
        palette::ui(&ctx, &mut self.editor);
        rearrange::window(&ctx, &mut self.editor);
        crate::menus::styles::ask(&ctx, &mut self.editor);
        new_component::ui(&ctx, &mut self.editor);
        crate::effects::gallery::ui(&ctx, &mut self.editor);
        playing::code_question(&ctx, &mut self.editor);
        playing::helper_question(&ctx, &mut self.editor);
        panels::live::left(&ctx, &mut self.editor);
        toasts(&ctx, &mut self.editor);
        self.editor.after_game();
        self.do_requests();
        self.end_joined_edits(&ctx);
        if self.saved.elapsed().as_secs() > 10 {
            self.saved = Instant::now();
            self.remember();
        }
        self.name_window(&ctx);
        if self.editor.quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// The files over the lower part of the window, for one drag out of
    /// them.
    fn drawer(&mut self, ctx: &egui::Context, room: egui::Rect) {
        let opens = self.editor.drawer && !self.drawn;
        self.drawn = self.editor.drawer;
        if !self.editor.drawer {
            return;
        }
        if opens {
            self.drawer.focus();
        }
        let top = room.bottom() - (room.height() * 0.45).max(230.0).min(room.height());
        let place = egui::Rect::from_min_max(egui::pos2(room.left() + 10.0, top), room.max - Vec2::splat(10.0));
        // Out of the way of what is dragged from it.
        let dragged = egui::DragAndDrop::has_payload_of_type::<panels::files::DraggedFile>(ctx);
        let at = ctx.input(|i| i.pointer.latest_pos());
        if dragged && at.is_some_and(|at| !place.contains(at)) {
            return;
        }
        let t = theme::of(ctx);
        let area = egui::Area::new(Id::unique("files drawer"))
            .order(Order::Middle)
            .fixed_pos(place.min);
        area.show(ctx, |ui| {
            let frame = Frame::new()
                .fill(t.panel)
                .stroke(Stroke::new(1.0, t.active))
                .corner_radius(CornerRadius::same(space::ROUND_LARGE))
                .shadow(ui.visuals().window_shadow);
            ui.painter().add(frame.paint(place));
            ui.allocate_rect(place, Sense::click());
            let inside = egui::UiBuilder::new().max_rect(place.shrink(4.0));
            let mut ui = ui.new_child(inside.layout(Layout::top_down(Align::Min)));
            ui.set_clip_rect(place);
            self.drawer.ui(&mut ui, &mut self.editor);
        });
        let quiet = !ctx.text_edit_focused() && !self.editor.is_covered() && !dragged;
        let away = ctx.input(|i| {
            let pressed = i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten();
            pressed.is_some_and(|at| !place.contains(at))
        });
        let away = away && !egui::Popup::is_any_open(ctx) && !opens;
        if away || (quiet && ctx.input(|i| i.key_pressed(egui::Key::Escape))) {
            self.editor.drawer = false;
        }
    }

    /// A drag or a typed number is one undo step: it ends when the mouse
    /// button or the keyboard focus goes. The press that begins a drag takes
    /// the focus from what had it, a moment later: that ends nothing.
    fn end_joined_edits(&mut self, ctx: &egui::Context) {
        let focus = ctx.memory(|m| m.focused());
        let moved = std::mem::replace(&mut self.focus, focus) != focus;
        let (released, down) = ctx.input(|i| (i.pointer.any_released(), i.pointer.any_down()));
        if released || (moved && !down) {
            self.editor.seal();
        }
    }

    /// What programs ask for while the window can't be seen.
    pub fn while_hidden(&mut self) {
        self.editor.update();
        outside::update(&mut self.editor);
        self.do_requests();
    }

    fn do_requests(&mut self) {
        // A command may ask for more; a few rounds are enough for all.
        for _ in 0..4 {
            let requests = self.editor.take_requests();
            if requests.is_empty() {
                break;
            }
            for request in requests {
                self.do_request(request);
            }
        }
        // Not only where a view is drawn: with the game in front none is.
        self.editor.levels.iter_mut().for_each(Level::forget_gone);
        if self.editor.project.is_some() {
            dock::tidy(&self.editor, &mut self.dock, &mut self.open);
        }
    }

    fn do_request(&mut self, request: Request) {
        match request {
            Request::Command(id) => self.editor.run(id),
            Request::Panel("game") => dock::show_game(&mut self.dock, &mut self.open),
            Request::Panel(id) => dock::show(&mut self.dock, Tab::Panel(id.to_string())),
            Request::Another(id) => dock::another(&mut self.dock, id),
            Request::Open(name) => dock::open_asset(&mut self.editor, &mut self.dock, &name),
            Request::Show(name, entity) => {
                dock::open_asset(&mut self.editor, &mut self.dock, &name);
                if let Some(id) = entity
                    && let Some(level) = self.editor.level_mut().filter(|l| l.name == name)
                    && level.doc.entity(id).is_some()
                {
                    level.selection.set([id]);
                    level.framing = Some(crate::level::Framing::Selection);
                }
            }
            Request::LevelInFront => {
                let tab = self.editor.level().map(|l| self.editor.tab_of(&l.name));
                if let Some(tab) = tab {
                    self.editor.sheets.front = None;
                    dock::show(&mut self.dock, Tab::Level(tab));
                }
            }
            Request::Enter(id, part, alone) => {
                let file = self
                    .editor
                    .level()
                    .and_then(|l| l.doc.entity(id)?.prefab().map(str::to_string));
                match file.filter(|_| alone) {
                    Some(file) => dock::open_asset(&mut self.editor, &mut self.dock, &file),
                    None => crate::inside::enter(&mut self.editor, id, part.as_deref()),
                }
            }
            Request::Back(name) => crate::inside::back_to(&mut self.editor, &name),
            Request::OpenProject(folder) => self.editor.leave(Leaving::OpenProject(folder)),
            Request::SwitchProject(folder) => self.open_project(&folder),
            Request::Renamed(from, to) => dock::rename(&mut self.dock, &mut self.open, &from, &to),
            Request::ResetLayout => {
                let kept: Vec<Tab> = self
                    .dock
                    .iter_all_tabs()
                    .map(|(_, tab)| tab.clone())
                    .filter(|tab| matches!(tab, Tab::Level(_) | Tab::Asset(_)))
                    .collect();
                self.dock = dock::first_layout(self.size, self.editor.project.as_ref().is_some_and(|p| p.solid));
                for tab in kept {
                    dock::show(&mut self.dock, tab);
                }
            }
            Request::Preview(name) => {
                self.editor.workspace.files.used(&name);
                self.editor.preview = Some(preview::Preview::new(name));
            }
            Request::Reveal(_) if !self.editor.opens_programs => {}
            Request::Reveal(path) => {
                if let Err(error) = reveal(&path) {
                    self.editor
                        .toast(Weight::Error, format!("Can't show the folder: {error}"));
                }
            }
        }
    }

    fn open_project(&mut self, folder: &Path) {
        self.remember();
        self.editor.open_project(folder);
        if self.editor.project.is_none() {
            return;
        }
        self.open = Open::default();
        self.dock = match self.editor.workspace.dock.take() {
            Some(dock) => dock,
            None => dock::first_layout(self.size, self.editor.project.as_ref().is_some_and(|p| p.solid)),
        };
        // The levels that were open, else the only one or the main one.
        let open: Vec<String> = self
            .dock
            .iter_all_tabs()
            .filter_map(|(_, tab)| match tab {
                Tab::Level(name) => Some(name.clone()),
                _ => None,
            })
            .collect();
        for name in &open {
            // One that is gone or broken loses its tab.
            let _ = self.editor.load_level(name);
        }
        if open.is_empty() {
            let levels = self
                .editor
                .project
                .as_ref()
                .map_or_else(Vec::new, |p| p.of_kind(crate::project::AssetKind::Level));
            let main = levels.iter().find(|n| n.ends_with("main.json")).or(levels.first());
            if let Some(name) = main {
                dock::open_asset(&mut self.editor, &mut self.dock, name);
            }
        }
    }

    /// Writes down the layout and the cameras of the open project.
    pub fn remember(&mut self) {
        let Some(root) = self.editor.project.as_ref().map(|p| p.root.clone()) else {
            return;
        };
        let own = self.editor.levels().filter(|l| l.home.is_none());
        let views: Vec<_> = own.map(|l| (l.name.clone(), l.view())).collect();
        self.editor.workspace.views.extend(views);
        self.editor.workspace.dock = Some(self.dock.clone());
        self.editor.workspace.save(&root);
    }

    fn name_window(&mut self, ctx: &egui::Context) {
        let project = self.editor.project.as_ref().map(|p| p.name.as_str());
        let level = self.editor.level().map(crate::level::Level::title);
        let title = match (project, level) {
            (Some(project), Some(level)) => format!("{level} – {project} – Ponko"),
            (Some(project), None) => format!("{project} – Ponko"),
            _ => "Ponko".to_string(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

/// Shows `path` in the system's file manager.
fn reveal(path: &Path) -> std::io::Result<()> {
    use std::process::Command;
    let folder = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    let mut command = if cfg!(target_os = "macos") {
        let mut open = Command::new("open");
        if path.is_file() {
            open.arg("-R").arg(path);
        } else {
            open.arg(folder);
        }
        open
    } else if cfg!(windows) {
        let mut open = Command::new("explorer");
        open.arg(folder);
        open
    } else {
        let mut open = Command::new("xdg-open");
        open.arg(folder);
        open
    };
    let mut child = command.spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

fn menus(ui: &mut Ui, editor: &mut Editor) {
    let t = theme(ui);
    let own = !editor.outside.own.commands.is_empty();
    for menu in Menu::ALL.into_iter().filter(|menu| *menu != Menu::Project || own) {
        let label = RichText::new(menu.name()).color(t.text_dim);
        let button = ui.add(
            egui::Button::new(label)
                .frame_when_inactive(false)
                .min_size(Vec2::new(0.0, space::ROW)),
        );
        let shown = egui::Popup::menu(&button).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut last = None;
            for (at, command) in commands::of_menu(menu) {
                if last.is_some_and(|last| at - last >= 10) {
                    ui.separator();
                }
                last = Some(at);
                widgets::command_item(ui, editor, command.id);
            }
            if menu == Menu::Project {
                outside::own::menu(ui, editor);
            }
            if menu == Menu::View {
                ui.separator();
                for panel in panels::all().into_iter().filter(|p| p.place != panels::Place::Middle) {
                    if widgets::menu_item(ui, panel.icon, panel.title, None, true).clicked() {
                        editor.request(Request::Panel(panel.id));
                        ui.close();
                    }
                }
            }
        });
        // With one menu open, going over another opens that one.
        if shown.is_none() && button.hovered() && egui::Popup::is_any_open(ui.ctx()) {
            let open = Menu::ALL
                .iter()
                .any(|m| ui.data(|d| d.get_temp::<bool>(menu_id(*m)).unwrap_or(false)));
            if open {
                egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&button));
            }
        }
        let is_open = shown.is_some();
        ui.data_mut(|d| d.insert_temp(menu_id(menu), is_open));
    }
}

fn menu_id(menu: Menu) -> Id {
    Id::unique(("menu open", menu.name()))
}

fn top_bar(ui: &mut Ui, editor: &mut Editor) {
    let t = theme(ui);
    let frame = Frame::new().fill(t.base).inner_margin(Margin::symmetric(10, 0));
    Panel::top("top")
        .exact_size(space::TOP_BAR)
        .frame(frame)
        .show_separator_line(false)
        .show(ui, |ui| {
            let bar = ui.max_rect();
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = space::XS;
                logo::show(ui, 26.0);
                ui.add_space(space::S);
                menus(ui, editor);
            });
            // In the middle of the window, whatever is on its sides.
            let id = Id::unique("play buttons");
            let width = ui.data(|d| d.get_temp(id)).unwrap_or(90.0);
            let middle = egui::Rect::from_center_size(bar.center(), Vec2::new(width, 30.0));
            let layout = Layout::left_to_right(Align::Center);
            let mut center = ui.new_child(egui::UiBuilder::new().max_rect(middle).layout(layout));
            playing::buttons(&mut center, editor);
            let used = center.min_rect().width();
            if (used - width).abs() > 0.5 {
                // How wide they are is known now, for the next frame.
                ui.data_mut(|d| d.insert_temp(id, used));
                ui.ctx().request_repaint();
            }
            let side = egui::Rect::from_min_max(egui::pos2(middle.right() + 8.0, bar.top()), bar.max);
            let layout = Layout::right_to_left(Align::Center);
            let mut right = ui.new_child(egui::UiBuilder::new().max_rect(side).layout(layout));
            right.spacing_mut().item_spacing.x = space::S;
            let dark = t.mode == theme::Mode::Dark;
            let look = if dark { icons::SUN } else { icons::MOON };
            if icon_button(&mut right, look, false, "Switch between dark and light").clicked() {
                editor.request(Request::Command("view.theme"));
            }
            finder(&mut right, editor);
        });
}

/// The box that opens the palette.
fn finder(ui: &mut Ui, editor: &mut Editor) {
    let t = theme(ui);
    let width = (ui.available_width() - space::M).min(230.0);
    if width < 60.0 {
        return;
    }
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::click());
    let info = egui::WidgetInfo::labeled(egui::Role::Button, true, "Find anything");
    response.widget_info(|| info.clone());
    let line = if response.hovered() { t.active } else { t.line };
    let round = CornerRadius::same(space::ROUND);
    ui.painter()
        .rect(rect, round, t.panel, Stroke::new(1.0, line), egui::StrokeKind::Inside);
    let at = |x: f32| egui::pos2(x, rect.center().y);
    let small = theme::regular(size::SMALL);
    let icon_font = theme::regular(size::BODY);
    ui.painter().text(
        at(rect.left() + 14.0),
        Align2::CENTER_CENTER,
        icons::MAGNIFYING_GLASS,
        icon_font,
        t.text_faint,
    );
    ui.painter().text(
        at(rect.left() + 26.0),
        Align2::LEFT_CENTER,
        "Find anything",
        small.clone(),
        t.text_faint,
    );
    if let Some(keys) = keys::of("palette.open") {
        let text = commands::keys_text(ui.ctx(), &keys);
        ui.painter()
            .text(at(rect.right() - 8.0), Align2::RIGHT_CENTER, text, small, t.text_faint);
    }
    if response.clicked() {
        editor.request(Request::Command("palette.open"));
    }
}

fn status_bar(ui: &mut Ui, editor: &mut Editor) {
    let t = theme(ui);
    let frame = Frame::new().fill(t.base).inner_margin(Margin::symmetric(12, 0));
    Panel::bottom("status")
        .exact_size(24.0)
        .frame(frame)
        .show_separator_line(false)
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = space::L;
                let small = |text: String| RichText::new(text).size(size::SMALL).color(t.text_dim);
                if !playing::status(ui, editor)
                    && let Some(project) = &editor.project
                {
                    ui.label(small(format!("{}  {}", icons::FOLDER, project.name)));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = space::L;
                    let (errors, warnings) = (editor.log.count(Weight::Error), editor.log.count(Weight::Warn));
                    for (count, icon, color) in [(warnings, icons::WARNING, t.warn), (errors, icons::X_CIRCLE, t.error)]
                    {
                        if count > 0 {
                            let text = RichText::new(format!("{icon} {count}")).size(size::SMALL).color(color);
                            if ui.add(egui::Label::new(text).sense(Sense::click())).clicked() {
                                editor.request(Request::Panel("log"));
                            }
                        }
                    }
                    outside::chip(ui, editor);
                    if let Some(done) = editor.done_now() {
                        ui.label(RichText::new(done).size(size::SMALL).color(t.text));
                    }
                    if let Some(level) = editor.level() {
                        let count = level.doc.len();
                        let what = if count == 1 { "entity" } else { "entities" };
                        ui.label(small(format!("{count} {what}")));
                        if level.selection.len() > 1 {
                            ui.label(small(format!("{} selected", level.selection.len())));
                            if let Some(size) = size_of_selected(ui, level) {
                                ui.label(small(size))
                                    .on_hover_text("The size of all that is selected together");
                            }
                        }
                        // It goes on once the level is looked at again.
                        let loading = level.stage_now().and_then(crate::stage::Stage::progress);
                        if let Some((done, all)) = loading.filter(|_| editor.sheets.front.is_none()) {
                            ui.label(small(format!("Loading {done} of {all} assets")));
                        }
                    }
                });
            });
        });
}

/// The level, its revision, how many are selected, the first and the last of
/// them, and what is still loading.
type Selected = (String, u64, usize, Option<u64>, Option<u64>, Option<(usize, usize)>);

/// How large all that is selected is together.
fn size_of_selected(ui: &Ui, level: &Level) -> Option<String> {
    let stage = level.stage_now()?;
    let ids = level.selection.ids();
    let id = egui::Id::unique("the size of what is selected");
    // Thousands take a while, and what is dragged stays as large as it is.
    let of: Selected = (
        level.name.clone(),
        level.doc.revision(),
        ids.len(),
        ids.first().copied(),
        ids.last().copied(),
        stage.progress(),
    );
    let known = ui.data(|d| d.get_temp::<(Selected, usize, Option<String>)>(id));
    let drags = ui.input(|i| i.pointer.any_down());
    if let Some((known, reads, text)) = known {
        // Read twice: the first time the stage may not have the change.
        if (known == of && reads > 1) || (drags && known.2 == of.2) {
            return text;
        }
        let reads = if known == of { reads + 1 } else { 0 };
        ui.ctx().request_repaint();
        let text = sizes::of_all(stage, ids).map(|(size, solid)| sizes::text(size, solid));
        ui.data_mut(|d| d.insert_temp(id, (of, reads, text.clone())));
        return text;
    }
    ui.data_mut(|d| d.insert_temp(id, (of, 0usize, None::<String>)));
    ui.ctx().request_repaint();
    None
}

/// The question whether to save, as a bar under the top.
fn question(ui: &mut Ui, editor: &mut Editor) {
    let Some(leaving) = editor.leaving.clone() else { return };
    let t = theme(ui);
    let unsaved = editor.leaving_unsaved();
    let text = match unsaved.as_slice() {
        [one] => format!("{one} has unsaved changes."),
        many => format!("{} levels have unsaved changes.", many.len()),
    };
    let leave = match leaving {
        Leaving::Window => "Quit",
        Leaving::Project | Leaving::NewProject | Leaving::OpenProject(_) | Leaving::Level(_) => "Close",
    };
    widgets::bar(ui, "question", |ui| {
        ui.label(icon(icons::WARNING_CIRCLE).color(t.accent));
        ui.label(text);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::main_button(ui, "", &format!("Save and {}", leave.to_lowercase())).clicked() {
                editor.answer_leaving(true);
            }
            if ui.button(format!("{leave} without saving")).clicked() {
                editor.answer_leaving(false);
            }
            if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                editor.leaving = None;
            }
        });
    });
}

fn toasts(ctx: &egui::Context, editor: &mut Editor) {
    if editor.toasts.is_empty() {
        return;
    }
    let t = theme::of(ctx);
    let mut gone = None;
    let mut run = None;
    egui::Area::new(Id::unique("toasts"))
        .order(Order::Foreground)
        .anchor(Align2::RIGHT_BOTTOM, Vec2::new(-16.0, -36.0))
        .show(ctx, |ui| {
            // From the top, so that one with several lines has room for them.
            ui.with_layout(Layout::top_down(Align::Max), |ui| {
                let first = editor.toasts.len().saturating_sub(4);
                for (i, toast) in editor.toasts.iter().enumerate().skip(first) {
                    let (icon, color) = match toast.weight {
                        Weight::Info => (icons::CHECK_CIRCLE, t.ok),
                        Weight::Warn => (icons::WARNING, t.warn),
                        Weight::Error => (icons::WARNING_CIRCLE, t.error),
                    };
                    let card = Frame::new()
                        .fill(t.raised)
                        .stroke(Stroke::new(1.0, t.active))
                        .corner_radius(CornerRadius::same(space::ROUND_LARGE))
                        .shadow(ui.visuals().popup_shadow)
                        .inner_margin(Margin::symmetric(12, 9));
                    let shown = card.show(ui, |ui| {
                        ui.set_max_width(360.0);
                        let line = Vec2::new(360.0, 18.0);
                        ui.allocate_ui_with_layout(line, Layout::left_to_right(Align::Center), |ui| {
                            ui.label(widgets::icon(icon).color(color));
                            let button = if toast.button.is_some() { 64.0 } else { 0.0 };
                            ui.scope(|ui| {
                                ui.set_max_width(ui.available_width() - button);
                                ui.add(egui::Label::new(toast.text.as_str()).wrap());
                            });
                            if let Some((text, command)) = toast.button
                                && widgets::small_button(ui, text).clicked()
                            {
                                run = Some(command);
                                gone = Some(i);
                            }
                        });
                    });
                    if shown.response.interact(Sense::click()).clicked() {
                        gone = Some(i);
                    }
                    ui.add_space(space::M);
                }
            });
        });
    if let Some(i) = gone {
        editor.toasts.remove(i);
    }
    if let Some(command) = run {
        editor.request(Request::Command(command));
    }
}

/// The colour behind everything, before the first frame.
pub fn clear_color(ctx: &egui::Context) -> [f32; 4] {
    egui::Rgba::from(theme::of(ctx).base).to_array()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zoomed_editor_starts_at_the_size_of_its_window() {
        let ctx = egui::Context::default();
        let settings = Settings {
            zoom: 1.25,
            ..Settings::default()
        };
        let size = Vec2::new(800.0, 600.0);
        let _app = App::new(&ctx, None, settings, size);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size / ctx.zoom_factor())),
            ..Default::default()
        };
        let mut first = Vec2::ZERO;
        let mut output = ctx.run_ui(input, |ui| first = ui.ctx().content_rect().size());
        output.textures_delta.clear();
        assert_eq!(first, size / 1.25);
    }
}
