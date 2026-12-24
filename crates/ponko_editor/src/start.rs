//! What the editor shows without a project: the recent ones, and a new one
//! from a template.

use std::path::PathBuf;

use eframe::egui::{
    self, Align2, CornerRadius, Frame, Margin, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, Vec2,
};
use ponko_cli::templates::{Kind, Kit};

use crate::editor::{Editor, Request};
use crate::log::Level as Weight;
use crate::settings::{self, Settings};
use crate::theme::{self, size, space, theme};
use crate::widgets::{self, icon};
use crate::{icons, logo, project};

pub struct Start {
    name: String,
    folder: String,
    kind: Kind,
    /// Whether the name box should get the keyboard.
    focus: bool,
}

/// The templates offered, with what they are for.
const TEMPLATES: [(Kind, &str, &str, &str); 7] = [
    (
        Kind::Kit(Kit::Platformer),
        "Platformer",
        "A small finished game to change: three levels and a boss",
        icons::GAME_CONTROLLER,
    ),
    (
        Kind::Kit(Kit::TopDown),
        "Top-down",
        "A small finished game to change: aim, dash and waves of enemies",
        icons::CROSSHAIR,
    ),
    (
        Kind::Kit(Kit::Adventure),
        "Adventure",
        "A small finished 3D game to change: a village, a crypt and a boss",
        icons::FLAG_BANNER,
    ),
    (
        Kind::Kit(Kit::FirstPerson),
        "First person",
        "A small finished 3D game to change: sneak, look for keys and gems",
        icons::EYE,
    ),
    (
        Kind::TwoD,
        "2D game",
        "Sprites, physics and a player to move",
        icons::IMAGE,
    ),
    (
        Kind::ThreeD,
        "3D game",
        "Models, lights, physics and a camera in a small scene",
        icons::CUBE,
    ),
    (
        Kind::Headless,
        "Simulation",
        "No window: rules and tests only",
        icons::TERMINAL_WINDOW,
    ),
];

fn home() -> PathBuf {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).map_or_else(|| PathBuf::from("."), PathBuf::from)
}

impl Start {
    pub fn new(settings: &Settings) -> Self {
        let folder = settings.projects_folder.clone().unwrap_or_else(|| home().join("ponko"));
        Self {
            name: String::new(),
            folder: short(&folder),
            kind: Kind::TwoD,
            focus: false,
        }
    }

    /// Puts the cursor into the name of the new project.
    pub fn new_project(&mut self) {
        self.focus = true;
    }

    #[cfg(test)]
    pub fn asks_for_name(&self) -> bool {
        self.focus
    }

    /// Fills the form in, for pictures of it.
    pub fn fill(&mut self, name: &str) {
        self.name = name.to_string();
    }

    /// Why the project can't be made yet.
    fn problem(&self) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some(String::new());
        }
        if let Err(why) = ponko_cli::new::crate_name(self.name.trim()) {
            return Some(why);
        }
        let taken = whole(&self.folder).join(self.name.trim()).exists();
        taken.then(|| "There is a folder with this name already.".to_string())
    }
}

pub fn ui(ui: &mut Ui, editor: &mut Editor) {
    let t = theme(ui);
    egui::CentralPanel::no_frame().show(ui, |ui| {
        ui.painter().rect_filled(ui.max_rect(), 0.0, t.base);
        let area = ui.max_rect();
        let width = (area.width() - 80.0).clamp(300.0, 940.0);
        let height = (area.height() - 60.0).clamp(300.0, 600.0);
        let card = egui::Rect::from_center_size(area.center(), Vec2::new(width, height));
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(card));
        ui.horizontal(|ui| {
            logo::show(ui, 52.0);
            ui.add_space(space::S);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("Ponko").font(theme::semibold(24.0)));
                let version = concat!("Editor ", env!("CARGO_PKG_VERSION"));
                ui.label(RichText::new(version).size(size::SMALL).color(t.text_faint));
            });
        });
        ui.add_space(space::XL);
        let left = (width * 0.5 - space::XL).max(140.0);
        let rest = ui.available_height();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = space::XXL;
            ui.allocate_ui(Vec2::new(left, rest), |ui| recent(ui, editor));
            ui.allocate_ui(Vec2::new(ui.available_width(), rest), |ui| new_project(ui, editor));
        });
    });
}

/// A heading, and what is at its right end.
fn heading(ui: &mut Ui, text: &str, right: impl FnOnce(&mut Ui)) {
    let row = Vec2::new(ui.available_width(), 28.0);
    ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_size(row);
        ui.label(RichText::new(text).font(theme::semibold(size::TITLE)));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
    ui.add_space(space::S);
}

fn recent(ui: &mut Ui, editor: &mut Editor) {
    let t = theme(ui);
    ui.vertical(|ui| {
        heading(ui, "Projects", |ui| {
            if widgets::button(ui, icons::FOLDER_OPEN, "Open…").clicked() {
                editor.pick_project();
            }
        });
        if editor.settings.recent.is_empty() {
            let frame = Frame::new()
                .fill(t.panel)
                .corner_radius(CornerRadius::same(space::ROUND_LARGE))
                .inner_margin(Margin::same(20));
            frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Nothing here yet").font(theme::medium(size::BODY)));
                let text = "Projects you open or make are listed here. Make one on the right, or open a folder that has a Cargo.toml.";
                ui.label(RichText::new(text).color(t.text_dim));
            });
            return;
        }
        let mut forget = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = space::S;
            for (i, recent) in editor.settings.recent.clone().into_iter().enumerate() {
                let there = recent.path.join("Cargo.toml").is_file();
                let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 54.0), Sense::click());
                let info = egui::WidgetInfo::labeled(egui::Role::Button, there, &recent.name);
                response.widget_info(|| info.clone());
                let hot = response.hovered() || response.has_focus();
                let round = CornerRadius::same(space::ROUND_LARGE);
                ui.painter().rect_filled(rect, round, if hot { t.raised } else { t.panel });
                let tile = egui::Rect::from_center_size(rect.left_center() + Vec2::new(29.0, 0.0), Vec2::splat(34.0));
                ui.painter().rect_filled(tile, CornerRadius::same(7), t.field);
                let color = if there { t.accent } else { t.text_faint };
                ui.painter()
                    .text(tile.center(), Align2::CENTER_CENTER, icons::GAME_CONTROLLER, theme::regular(18.0), color);
                let text = rect.left_center() + Vec2::new(58.0, 0.0);
                let clip = ui.painter().with_clip_rect(egui::Rect::from_min_max(
                    rect.min,
                    egui::pos2(rect.right() - 96.0, rect.bottom()),
                ));
                let name_color = if there { t.text } else { t.text_faint };
                clip.text(
                    text - Vec2::new(0.0, 9.0),
                    Align2::LEFT_CENTER,
                    &recent.name,
                    theme::medium(14.0),
                    name_color,
                );
                let place = if there { end_of(short(&recent.path)) } else { "The folder is gone".to_string() };
                clip.text(text + Vec2::new(0.0, 9.0), Align2::LEFT_CENTER, place, theme::regular(size::SMALL), t.text_faint);
                let right = rect.right_center() - Vec2::new(14.0, 0.0);
                if hot {
                    let at = egui::Rect::from_center_size(right - Vec2::new(4.0, 0.0), Vec2::splat(24.0));
                    let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(at));
                    if widgets::icon_button(&mut corner, icons::X, false, "Take off this list").clicked() {
                        forget = Some(i);
                    }
                } else if recent.opened > 0 {
                    ui.painter().text(
                        right,
                        Align2::RIGHT_CENTER,
                        settings::ago(recent.opened),
                        theme::regular(size::SMALL),
                        t.text_faint,
                    );
                }
                if response.clicked() && forget.is_none() {
                    editor.request(Request::OpenProject(recent.path));
                }
            }
        });
        if let Some(i) = forget {
            editor.settings.recent.remove(i);
            editor.settings.save();
        }
    });
}

/// A path with the home folder as `~`.
fn short(path: &std::path::Path) -> String {
    path.strip_prefix(home())
        .map_or_else(|_| path.display().to_string(), |rest| format!("~/{}", rest.display()))
}

/// What was typed as a path, with `~` for the home folder.
fn whole(text: &str) -> PathBuf {
    let text = text.trim();
    match text.strip_prefix('~') {
        Some(rest) => home().join(rest.trim_start_matches(['/', '\\'])),
        None => PathBuf::from(text),
    }
}

/// The end of a long path.
fn end_of(text: String) -> String {
    let long = text.chars().count().saturating_sub(46);
    if long == 0 {
        text
    } else {
        text.chars()
            .skip(long)
            .fold("…".to_string(), |cut, c| cut + c.encode_utf8(&mut [0; 4]))
    }
}

fn new_project(ui: &mut Ui, editor: &mut Editor) {
    let t = theme(ui);
    ui.vertical(|ui| {
        heading(ui, "New project", |_| {});
        for (kind, name, text, picture) in TEMPLATES {
            let on = editor.start.kind == kind;
            let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 54.0), Sense::click());
            let info = egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name);
            response.widget_info(|| info.clone());
            let round = CornerRadius::same(space::ROUND_LARGE);
            let fill = if on || response.hovered() { t.raised } else { t.panel };
            let line = if on { Stroke::new(1.5, t.accent) } else { Stroke::NONE };
            ui.painter().rect(rect, round, fill, line, egui::StrokeKind::Inside);
            let color = if on { t.accent } else { t.text_dim };
            let at = rect.left_center();
            ui.painter().text(
                at + Vec2::new(29.0, 0.0),
                Align2::CENTER_CENTER,
                picture,
                theme::regular(22.0),
                color,
            );
            let line = |dy: f32| at + Vec2::new(58.0, dy);
            ui.painter()
                .text(line(-9.0), Align2::LEFT_CENTER, name, theme::medium(14.0), t.text);
            ui.painter().text(
                line(9.0),
                Align2::LEFT_CENTER,
                text,
                theme::regular(size::SMALL),
                t.text_dim,
            );
            if response.clicked() {
                editor.start.kind = kind;
            }
        }
        ui.add_space(space::M);
        let label = |ui: &mut Ui, text: &str| ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
        label(ui, "Name");
        let edit = TextEdit::singleline(&mut editor.start.name)
            .hint_text(RichText::new("my-game").color(t.text_faint))
            .margin(Margin::symmetric(8, 6))
            .desired_width(f32::INFINITY);
        let name = ui.add(edit);
        if std::mem::take(&mut editor.start.focus) {
            name.request_focus();
        }
        ui.add_space(space::S);
        label(ui, "Folder");
        let edit = TextEdit::singleline(&mut editor.start.folder)
            .margin(Margin::symmetric(8, 6))
            .desired_width(f32::INFINITY);
        ui.add(edit);
        ui.add_space(space::L);
        let problem = editor.start.problem();
        let enter = name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.horizontal(|ui| {
            let make = ui.add_enabled_ui(problem.is_none(), |ui| {
                widgets::main_button(ui, icons::PLUS, "Create project")
            });
            if problem.is_none() && (make.inner.clicked() || enter) {
                create(editor);
            }
            if let Some(why) = problem.filter(|why| !why.is_empty()) {
                ui.label(icon(icons::WARNING_CIRCLE).color(t.warn));
                ui.add(egui::Label::new(RichText::new(why).size(size::SMALL).color(t.text_dim)).wrap());
            }
        });
    });
}

fn create(editor: &mut Editor) {
    let folder = whole(&editor.start.folder);
    let name = editor.start.name.trim().to_string();
    match project::create(&folder, &name, editor.start.kind) {
        Ok(path) => {
            editor.settings.projects_folder = Some(folder);
            editor.request(Request::OpenProject(path));
        }
        Err(error) => editor.toast(Weight::Error, error),
    }
}
