//! Play: what a key press starts, how it looks at the top of the window
//! and at the bottom, and what becomes of what the runner reports.

use std::path::PathBuf;
use std::time::Duration;

use eframe::egui::{self, Align2, Button, CornerRadius, RichText, Sense, Stroke, TextEdit, Ui, Vec2};
use serde::{Deserialize, Serialize};

use crate::commands;
use crate::document::{Document, Id};
use crate::editor::{Editor, Request};
use crate::game_view::{Crashed, Size};
use crate::level::Level;
use crate::log::{Level as Weight, Page};
use crate::problems::{Fix, Place};
use crate::runner::{Building, Event, Game, Plan};
use crate::theme::{self, size, space, theme};
use crate::{code, icons, settings, transform, widgets};

/// How this project is played: kept for the next time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// How many games start, each a player.
    pub players: usize,
    /// The arguments for each.
    pub args: Vec<String>,
    /// The program to start, if not the project's first.
    pub program: Option<String>,
    /// How bad the connection between the players is; good without one.
    pub link: Option<String>,
    /// Builds when the code changes, not only at Play.
    pub background: bool,
    /// Changed code goes into the running game, which keeps its state.
    pub changes_code: bool,
    /// The game has a window of its own, not one in the editor's.
    pub own_window: bool,
    /// The size of its screen in here.
    pub size: Size,
    /// Its picture has a pixel for each of the game's, not the tab's size.
    pub true_pixels: bool,
    /// Nothing of it is heard.
    pub quiet: bool,
    /// How many seconds the last build took.
    pub build_took: Option<f32>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            players: 1,
            args: vec![String::new(); MOST],
            program: None,
            link: None,
            background: true,
            changes_code: false,
            own_window: false,
            size: Size::default(),
            true_pixels: false,
            quiet: false,
            build_took: None,
        }
    }
}

/// The most players at once.
const MOST: usize = 4;

/// Where a game starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum From {
    /// In the level that is in front.
    #[default]
    Level,
    /// In that level, with the player where the view looks.
    Here,
    /// As it does for a player.
    Beginning,
}

impl Editor {
    /// Starts the game, with everything as it is in the editor; nothing is
    /// saved for it.
    pub fn play(&mut self, from: From) {
        self.question = None;
        if !self.ready_to_play() {
            return;
        }
        if let Some(plan) = self.plan(from) {
            self.runner.program.clone_from(&self.workspace.play.program);
            self.runner.changes_code = self.workspace.play.changes_code && plan.players.len() == 1;
            self.played_from = from;
            self.note_levels();
            self.runner.play(plan);
            self.log.crash = None;
        }
    }

    /// Starts the last version of the game that could be built.
    pub fn play_old(&mut self) {
        if let Some(plan) = self.plan(From::Level) {
            self.note_levels();
            self.runner.play_old(plan);
        }
    }

    fn plan(&mut self, from: From) -> Option<Plan> {
        let root = self.project.as_ref()?.root.clone();
        let edits = match self.write_edits(&root.join("target/ponko-editor/edits"), from) {
            Ok(edits) => edits,
            Err(why) => {
                self.toast(Weight::Error, format!("The unsaved changes can't be played: {why}"));
                return None;
            }
        };
        let level = (from != From::Beginning)
            .then(|| self.level_to_play().map(|l| l.name.clone()))
            .flatten();
        let players = self.workspace.play.players.clamp(1, MOST);
        let shown = self.await_games(players);
        let options = &self.workspace.play;
        let args = options.args.iter().cloned().chain(std::iter::repeat(String::new()));
        Some(Plan {
            level,
            edits,
            link: options.link.clone().filter(|_| options.players > 1),
            players: args.take(players).collect(),
            shown,
        })
    }

    /// Writes the levels that aren't saved into `folder`, where the game
    /// looks before `assets`. `None` if there are none.
    fn write_edits(&self, folder: &std::path::Path, from: From) -> Result<Option<PathBuf>, String> {
        let _ = std::fs::remove_dir_all(folder);
        let mut any = false;
        let front = self.level().map(|l| l.name.clone());
        for level in self.levels() {
            let moved = if from == From::Here && Some(&level.name) == front.as_ref() {
                with_player_here(level)
            } else {
                None
            };
            if !level.doc.is_dirty() && moved.is_none() {
                continue;
            }
            let text = moved.as_ref().unwrap_or(&level.doc).text();
            settings::write_file(&folder.join(&level.name), &text).map_err(|e| e.to_string())?;
            any = true;
        }
        let assets = self.project.as_ref().map(crate::project::Project::assets_folder);
        let files = self.levels().flat_map(|level| level.doc.maps()).cloned().collect();
        for (file, bytes) in crate::maps::unsaved(&files) {
            if let Some(name) = assets.as_ref().and_then(|assets| file.strip_prefix(assets).ok()) {
                settings::write_bytes(&folder.join(name), &bytes).map_err(|e| e.to_string())?;
                any = true;
            }
        }
        Ok(any.then(|| folder.to_path_buf()))
    }

    /// Whether the level in front has a player to start somewhere else.
    pub fn has_player(&self) -> bool {
        self.level().is_some_and(|l| player(&l.doc).is_some())
    }

    // What comes back ---------------------------------------------------

    pub fn take_played(&mut self, event: Event) {
        match event {
            Event::BuildStarted => self.log.build_started(),
            Event::BuildLine(line) => self.log.built(line),
            Event::Problem(problem) => self.log.problem(problem),
            Event::Built => {
                let took = self.runner.last_build.map(|t| t.as_secs_f32());
                // One that had nothing to do says nothing about the next.
                if let Some(took) = took.filter(|t| *t > 1.0) {
                    self.workspace.play.build_took = Some(took);
                }
            }
            Event::BuildFailed { wanted } => {
                self.log.page = Page::Problems;
                // Brought to the front only for somebody who waits for the game.
                if wanted {
                    self.request(Request::Panel("log"));
                }
            }
            Event::Missing(missing) => {
                self.log.missing = Some(missing);
                self.log.page = Page::Problems;
                self.request(Request::Panel("log"));
            }
            Event::Components(list) => {
                self.catalog.forget_game();
                self.catalog.add(&list, true);
                self.know_project();
            }
            Event::GameStarted => {
                self.log.game_started();
                self.log.page = Page::Game;
                self.running_began();
                self.game_view_began();
            }
            Event::Attached(name) => self.attached(&name),
            Event::Looked(player, answer) => self.take_look(player, answer),
            Event::MenuValues(answer) => crate::menus::take_values(self, &answer),
            Event::Times(player, times) => self.take_times(player, &times),
            Event::Refused(why) => self.toast(Weight::Warn, why),
            Event::GameLine(player, line) => self.log.print(player, &line),
            Event::Ended(None) => {
                self.running_ended();
                self.game_view_ended(None);
            }
            Event::Ended(Some(crash)) => {
                self.running_ended();
                self.game_view_ended(Some(Crashed {
                    player: crash.player,
                    text: crash.text.clone(),
                }));
                if self.log.crash.is_none() {
                    self.log.crash = Some(crash);
                }
                self.log.page = Page::Problems;
                self.request(Request::Panel("log"));
            }
            Event::Trouble(text) => {
                self.log.say(Weight::Error, &text);
                self.toast(Weight::Error, text);
            }
            Event::WantsHelper => {
                self.game_view_ended(None);
                self.helper = Helper::Asked;
            }
            Event::Patched(took, ran_already) => {
                self.log.say(
                    Weight::Info,
                    format!("New code runs in the game ({took} ms after saving)"),
                );
                if let Some(name) = ran_already.first() {
                    let text = format!("{name} ran when the game started: Restart to see that change");
                    self.log.say(Weight::Warn, &text);
                    self.toast(Weight::Warn, text);
                }
            }
            Event::NeedsRestart(why) => {
                let text = format!("The game starts again once this is built: {why}");
                self.log.say(Weight::Info, &text);
                self.toast(Weight::Info, text);
            }
            Event::CanRestart => self.play(self.played_from),
            Event::CodeChanged => {
                if self.workspace.play.background && self.builds_ahead {
                    self.runner.build_ahead();
                }
            }
        }
    }

    // The code -----------------------------------------------------------

    /// Opens the file where type `name` of the game is written.
    pub fn open_type(&mut self, name: &str) {
        let source = self.project.as_ref().map(|p| p.root.join("src"));
        match source.and_then(|folder| code::find(&folder, name)) {
            Some((file, line)) => self.open_code(&Place { file, line, column: 1 }),
            None => self.toast(Weight::Error, format!("Found no {name} in the game's code")),
        }
    }

    /// Opens a place of the project in the person's code editor. The first
    /// time without one that is known, asks which program that is.
    pub fn open_code(&mut self, place: &Place) {
        let Some(root) = self.project.as_ref().map(|p| p.root.clone()) else {
            return;
        };
        if !self.opens_programs {
            return;
        }
        let first = || code::installed_once().first().map(|i| i.name.to_string());
        let done = match self.settings.code_editor.clone().or_else(first) {
            Some(with) if with == code::SYSTEM => code::open_with_system(&place.file),
            Some(with) => code::open(&with, &root, &place.file, place.line, place.column),
            None => {
                self.code_wanted = Some(place.clone());
                return;
            }
        };
        if let Err(why) = done {
            self.toast(Weight::Error, why);
        }
    }

    /// Makes a change the compiler offers, and builds again.
    pub fn apply_fix(&mut self, fix: &Fix) {
        match fix.apply() {
            Ok(()) => self.runner.build(),
            Err(why) => self.toast(Weight::Error, why),
        }
    }

    /// Chooses the code editor.
    pub fn code_editor_menu(&mut self, ui: &mut Ui) {
        let installed = code::installed_once();
        let first = installed.first().map(|i| i.name.to_string());
        let now = self.settings.code_editor.clone().or(first);
        let name = now.as_deref().unwrap_or("Code editor").to_string();
        ui.menu_button(format!("{}  {name}", icons::CODE), |ui| {
            let mut chosen = None;
            for editor in installed.iter() {
                if ui
                    .selectable_label(now.as_deref() == Some(editor.name), editor.name)
                    .clicked()
                {
                    chosen = Some(editor.name.to_string());
                    ui.close();
                }
            }
            if ui
                .selectable_label(now.as_deref() == Some(code::SYSTEM), code::SYSTEM)
                .clicked()
            {
                chosen = Some(code::SYSTEM.to_string());
                ui.close();
            }
            ui.separator();
            ui.label(RichText::new("Another: its command").size(size::SMALL));
            let known =
                now.as_deref() == Some(code::SYSTEM) || installed.iter().any(|i| now.as_deref() == Some(i.name));
            let mut own = if known {
                String::new()
            } else {
                now.clone().unwrap_or_default()
            };
            let edit = TextEdit::singleline(&mut own)
                .hint_text("my-editor {file}:{line}")
                .desired_width(200.0);
            if ui.add(edit).changed() {
                chosen = Some(own);
            }
            if let Some(chosen) = chosen {
                self.settings.code_editor = (!chosen.trim().is_empty()).then_some(chosen);
                self.settings.save();
            }
        });
    }
}

/// The helper that makes the patches for a running game, which has to be
/// fetched once.
#[derive(Debug, Default)]
pub enum Helper {
    #[default]
    Unasked,
    Asked,
    /// On its way; what comes of it.
    Coming(std::sync::mpsc::Receiver<Result<PathBuf, String>>),
    Failed(String),
}

/// Asks whether to fetch the helper for changing code in a running game.
pub fn helper_question(ctx: &egui::Context, editor: &mut Editor) {
    if let Helper::Coming(done) = &editor.helper {
        match done.try_recv() {
            Ok(Ok(_)) => {
                editor.helper = Helper::Unasked;
                editor.play(editor.played_from);
                return;
            }
            Ok(Err(why)) => editor.helper = Helper::Failed(why),
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                editor.helper = Helper::Failed("the download stopped".into());
            }
        }
    }
    if matches!(editor.helper, Helper::Unasked) {
        return;
    }
    let t = theme::of(ctx);
    let (mut get, mut without) = (false, false);
    let closed = widgets::modal(ctx, "helper question", 460.0, |ui| {
        ui.label(RichText::new("Change code while the game runs").font(theme::medium(size::TITLE)));
        ui.add_space(space::S);
        ui.label(RichText::new(ponko_cli::hot::QUESTION).color(t.text_dim));
        ui.add_space(space::M);
        match &editor.helper {
            Helper::Coming(_) => {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(14.0).color(t.accent));
                    ui.label("Fetching it…");
                });
            }
            now => {
                if let Helper::Failed(why) = now {
                    ui.label(RichText::new(why).color(t.error));
                    ui.add_space(space::S);
                }
                ui.horizontal(|ui| {
                    get = widgets::main_button(ui, icons::DOWNLOAD_SIMPLE, "Get it and play").clicked();
                    without = widgets::button(ui, icons::PLAY, "Play without").clicked();
                });
            }
        }
    });
    if get {
        let (send, done) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        crate::runner::spawn("helper", move || {
            let _ = send.send(ponko_cli::hot::install());
            ctx.request_repaint();
        });
        editor.helper = Helper::Coming(done);
    } else if without {
        editor.helper = Helper::Unasked;
        editor.workspace.play.changes_code = false;
        editor.play(editor.played_from);
    } else if closed {
        editor.helper = Helper::Unasked;
    }
}

/// Asks which program is for code, when none of the known ones was found.
pub fn code_question(ctx: &egui::Context, editor: &mut Editor) {
    let Some(place) = editor.code_wanted.take() else { return };
    let t = theme::of(ctx);
    let mut chosen = None;
    let id = egui::Id::unique("own code editor");
    let closed = widgets::modal(ctx, "code question", 440.0, |ui| {
        ui.label(RichText::new("Which program is for code?").font(theme::medium(size::TITLE)));
        ui.add_space(space::S);
        let small = |text: &str| RichText::new(text).size(size::SMALL).color(t.text_dim);
        ui.label(small(
            "None of the usual ones was found, like VS Code, Zed or RustRover. The Log panel changes this later.",
        ));
        ui.add_space(space::M);
        let mut own = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
        ui.horizontal(|ui| {
            let edit = TextEdit::singleline(&mut own)
                .hint_text("my-editor {file}:{line}")
                .margin(egui::Margin::symmetric(8, 5))
                .desired_width(ui.available_width() - 80.0);
            ui.add(edit);
            let ready = !own.trim().is_empty();
            let use_it = ui
                .add_enabled_ui(ready, |ui| widgets::main_button(ui, "", "Use it"))
                .inner;
            if use_it.clicked() {
                chosen = Some(own.trim().to_string());
            }
        });
        ui.data_mut(|d| d.insert_temp(id, own));
        ui.add_space(space::S);
        if widgets::button(ui, icons::FILE_CODE, "The system's program for such files").clicked() {
            chosen = Some(code::SYSTEM.to_string());
        }
    });
    if let Some(chosen) = chosen {
        editor.settings.code_editor = Some(chosen);
        editor.settings.save();
        editor.open_code(&place);
    } else if !closed {
        editor.code_wanted = Some(place);
    }
}

/// The entity that is the player: by its component, else by its name.
fn player(doc: &Document) -> Option<Id> {
    let ids = || doc.ids().iter().copied();
    let placed = |id: &Id| doc.component(*id, "Transform2D").is_some() || doc.component(*id, "Transform3D").is_some();
    let has = |id: &Id| doc.component(*id, "Player").is_some();
    ids()
        .filter(placed)
        .find(has)
        .or_else(|| ids().filter(placed).find(|id| doc.label(*id) == "Player"))
}

/// `level` with its player where the view looks.
fn with_player_here(level: &Level) -> Option<Document> {
    let mut doc = Document::parse(&level.doc.text()).ok()?;
    let id = player(&doc)?;
    doc.edit("Play Here", |tx| {
        if let Some(mut at) = transform::world_2d(tx.doc(), id) {
            at.position = level.camera.center;
            transform::place_2d(tx, id, &at);
        } else if let Some(mut at) = transform::world_3d(tx.doc(), id) {
            at.position = level.camera.pivot();
            transform::place_3d(tx, id, &at);
        }
    });
    Some(doc)
}

// How it looks ----------------------------------------------------------

/// The buttons in the middle of the top bar.
pub fn buttons(ui: &mut Ui, editor: &mut Editor) {
    let t = theme(ui);
    ui.spacing_mut().item_spacing.x = space::S;
    let hint = commands::find("play.start").map_or_else(String::new, |c| widgets::hint(ui.ctx(), c));
    let building = editor.runner.building().cloned().filter(|_| editor.runner.is_waiting());
    let (rect, response) = ui.allocate_exact_size(Vec2::new(104.0, 26.0), Sense::click());
    let round = CornerRadius {
        ne: 0,
        se: 0,
        ..CornerRadius::same(space::ROUND)
    };
    let fill = if response.hovered() {
        t.accent.gamma_multiply(0.9)
    } else {
        t.accent
    };
    let (text, color) = match &building {
        // The button fills up while it waits.
        Some(now) => {
            ui.painter().rect_filled(rect, round, t.selected);
            let mut full = rect;
            full.set_width(rect.width() * part(now, editor.workspace.play.build_took));
            ui.painter().rect_filled(full, round, t.accent.gamma_multiply(0.55));
            ("Building".to_string(), t.text)
        }
        None => {
            ui.painter().rect_filled(rect, round, fill);
            let again = editor.runner.game().is_some() && editor.runner.attached().is_none();
            let (icon, word) = if again {
                (icons::ARROW_CLOCKWISE, "Restart")
            } else {
                (icons::PLAY, "Play")
            };
            (format!("{icon}  {word}"), t.on_accent)
        }
    };
    let font = theme::medium(size::BODY);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, text, font, color);
    let info = egui::WidgetInfo::labeled(egui::Role::Button, true, "Play");
    response.widget_info(|| info.clone());
    if response.on_hover_text(hint).clicked() {
        editor.request(Request::Command("play.start"));
    }
    ui.spacing_mut().item_spacing.x = 1.0;
    more(ui, editor);
    ui.spacing_mut().item_spacing.x = space::S;
    if editor.project.is_some() {
        widgets::command_button(ui, editor, "play.change_code", editor.workspace.play.changes_code);
    }
    if editor.runner.is_playing() {
        if editor.runner.attached().is_some() {
            if widgets::icon_button(ui, icons::LINK_BREAK, false, "Let go of the game, which goes on").clicked() {
                editor.request(Request::Command("play.stop"));
            }
        } else {
            widgets::command_button(ui, editor, "play.stop", false);
        }
        let paused = editor.runner.game().is_some_and(|g| g.paused);
        widgets::command_button(ui, editor, "play.pause", paused);
        widgets::command_button(ui, editor, "play.back", false);
        widgets::command_button(ui, editor, "play.step", false);
        through_time(ui, editor);
    }
}

/// The slider over the last seconds of the game. Dragged, the game stands
/// where the handle is; let go, it runs on from there if it ran before.
fn through_time(ui: &mut Ui, editor: &mut Editor) {
    let Some(game) = editor.runner.game() else { return };
    let (Some(past), paused) = (game.past.clone(), game.paused) else {
        return;
    };
    let id = egui::Id::unique("through time");
    // Where the handle is held, and whether the game ran before.
    let mut held: Option<(u64, bool)> = ui.data(|d| d.get_temp(id));
    let mut tick = held.map_or(past.now, |(tick, _)| tick);
    let some = past.oldest < past.newest;
    ui.spacing_mut().slider_width = 120.0;
    // With nowhere to go the handle is at the end, which is now.
    let newest = past.newest.max(1);
    let slider = egui::Slider::new(&mut tick, past.oldest.min(newest - 1)..=newest).show_value(false);
    let hint = match &past.problem {
        Some(problem) => format!("The game can't go back in time: {problem}"),
        None => {
            let mut hint = "Drag to take the game back in time. It runs on from where you let go".to_string();
            if !past.left_out.is_empty() {
                hint += "\n\nThese resources keep their present values \
                         (`ctx.world.snapshot_resource` takes one along):\n";
                hint += &past.left_out.join("\n");
            }
            hint
        }
    };
    let slider = ui
        .add_enabled(some, slider)
        .on_hover_text(&hint)
        .on_disabled_hover_text(&hint);
    let info = egui::WidgetInfo::slider(some, tick as f64, "Back in Time");
    slider.widget_info(|| info.clone());
    if slider.is_pointer_button_down_on() || slider.changed() {
        if held.is_none() && !paused {
            editor.runner.pause(true);
        }
        if held.map_or(past.now, |(tick, _)| tick) != tick {
            editor.runner.go_to(tick);
        }
        held = Some((tick, held.map_or(!paused, |(_, ran)| ran)));
    } else if let Some((_, ran)) = held.take()
        && ran
    {
        editor.runner.pause(false);
    }
    ui.data_mut(|d| match held {
        Some(held) => {
            d.insert_temp(id, held);
        }
        None => d.remove::<(u64, bool)>(id),
    });
    let ago = past.newest.saturating_sub(tick) as f64 * past.seconds;
    let text = match ago {
        0.0 => String::new(),
        0.1.. => format!("−{ago:.1} s"),
        _ => format!("−{ago:.2} s"),
    };
    let text = RichText::new(text).size(size::SMALL).color(theme(ui).text_dim);
    ui.add_sized(Vec2::new(40.0, 20.0), egui::Label::new(text));
}

/// How much of a build is done, by its parts, or by the time the last took.
fn part(now: &Building, last: Option<f32>) -> f32 {
    match (now.parts, last) {
        (Some((done, all)), _) if all > 4 => done as f32 / all as f32,
        (_, Some(last)) => (now.since.elapsed().as_secs_f32() / last).min(0.95),
        _ => 0.05,
    }
}

/// The menu beside Play: from where, how many players, which program.
fn more(ui: &mut Ui, editor: &mut Editor) {
    let t = theme(ui);
    let round = CornerRadius {
        nw: 0,
        sw: 0,
        ..CornerRadius::same(space::ROUND)
    };
    let button = Button::new(RichText::new(icons::CARET_DOWN).size(size::SMALL).color(t.on_accent))
        .fill(t.accent)
        .stroke(Stroke::NONE)
        .corner_radius(round)
        .min_size(Vec2::new(20.0, 26.0));
    egui::containers::menu::MenuButton::from_button(button)
        .config(egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside))
        .ui(ui, |ui| {
            ui.set_width(300.0);
            for id in ["play.start", "play.here", "play.beginning", "play.old"] {
                if commands::find(id).is_some_and(|c| id != "play.old" || c.can(editor)) {
                    widgets::command_item(ui, editor, id);
                }
            }
            ui.separator();
            let mut elsewhere = None;
            let mut play = editor.workspace.play.clone();
            play.args.resize(MOST, String::new());
            ui.horizontal(|ui| {
                ui.label("Players");
                for n in 1..=MOST {
                    let button =
                        Button::selectable(play.players == n, n.to_string()).min_size(Vec2::new(28.0, space::ROW));
                    if ui.add(button).clicked() {
                        play.players = n;
                    }
                }
            });
            for (i, args) in play.args.iter_mut().enumerate().take(play.players) {
                ui.horizontal(|ui| {
                    if play.players > 1 {
                        ui.label(RichText::new(format!("{}", i + 1)).color(t.accent));
                    }
                    let edit = TextEdit::singleline(args)
                        .hint_text("Arguments, as in --join localhost")
                        .margin(egui::Margin::symmetric(8, 5));
                    ui.add(edit.desired_width(f32::INFINITY));
                });
            }
            if play.players > 1 {
                link(ui, &mut play.link);
            }
            let programs: Vec<String> = editor.runner.programs().iter().map(|p| p.name.clone()).collect();
            if programs.len() > 1 {
                let now = editor.runner.chosen().map(|p| p.name.clone()).unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.label("Program");
                    egui::ComboBox::from_id_salt("program")
                        .selected_text(&now)
                        .show_ui(ui, |ui| {
                            for name in &programs {
                                if ui.selectable_label(*name == now, name).clicked() {
                                    play.program = Some(name.clone());
                                }
                            }
                        });
                });
            }
            ui.horizontal(|ui| {
                ui.label("Plays");
                for (own, name, hint) in [
                    (false, "In here", "In a tab beside the level"),
                    (true, "In its own window", "For a second screen, and to measure"),
                ] {
                    let on = play.own_window == own;
                    let button = Button::selectable(on, format!(" {name} ")).min_size(Vec2::new(0.0, space::ROW));
                    if ui.add(button).on_hover_text(hint).clicked() && !on {
                        elsewhere = Some(own);
                    }
                }
            });
            ui.checkbox(&mut play.background, "Build when the code changes")
                .on_hover_text("So that Play starts at once. Not on battery.");
            ui.add_enabled_ui(play.players == 1, |ui| {
                ui.checkbox(&mut play.changes_code, "Change code while it runs")
                    .on_hover_text("Saved code runs in the game from the next frame on, which goes on where it is.")
                    .on_disabled_hover_text("With one player");
            });
            if play != editor.workspace.play {
                editor.runner.program.clone_from(&play.program);
                editor.workspace.play = play;
            }
            if let Some(own) = elsewhere {
                editor.play_where(own);
            }
            started_elsewhere(ui, editor);
        });
}

/// The games that run without the editor's doing, to look into.
fn started_elsewhere(ui: &mut Ui, editor: &mut Editor) {
    editor.look_elsewhere();
    // Others come and go while the menu is open.
    ui.ctx().request_repaint_after(Duration::from_secs(1));
    if editor.elsewhere.found.is_empty() || editor.runner.attached().is_some() {
        return;
    }
    let t = theme(ui);
    ui.separator();
    ui.label(RichText::new("Started elsewhere").size(size::SMALL).color(t.text_dim));
    for found in editor.elsewhere.found.clone() {
        let text = format!("{}  {}", found.name, found.age());
        let can = found.ours && !editor.runner.is_playing();
        let place = found
            .folder
            .as_ref()
            .map_or_else(|| "In a browser".into(), |f| f.display().to_string());
        let hint = if !found.ours {
            format!("Of another project: {place}")
        } else if can {
            format!("Look into it, and change its values. {place}")
        } else {
            "Stop the game that runs in the editor first".to_string()
        };
        let row = widgets::menu_item(ui, icons::MAGNIFYING_GLASS, &text, None, can);
        if row.on_hover_text(&hint).on_disabled_hover_text(&hint).clicked() {
            editor.attach(&found);
            ui.close();
        }
    }
}

/// The connections `PONKO_NET_LINK` knows by name, and what each is like.
const LINKS: [(&str, &str, &str); 5] = [
    ("", "Perfect", "As on this computer"),
    ("good", "Good", "A cable at home"),
    ("wifi", "Wi-Fi", "Some delay, now and then a lost packet"),
    ("mobile", "Mobile", "A phone on the way"),
    ("bad", "Bad", "The worst that players still put up with"),
];

fn link(ui: &mut Ui, link: &mut Option<String>) {
    ui.horizontal(|ui| {
        ui.label("Connection");
        for (id, name, help) in LINKS {
            let on = link.as_deref().unwrap_or_default() == id;
            if ui.selectable_label(on, name).on_hover_text(help).clicked() {
                *link = (!id.is_empty()).then(|| id.to_string());
            }
        }
    });
}

/// What goes on, at the left of the bar at the bottom. Whether anything.
pub fn status(ui: &mut Ui, editor: &Editor) -> bool {
    let t = theme(ui);
    let small = |text: String| RichText::new(text).size(size::SMALL).color(t.text_dim);
    let mut any = false;
    if let Some(game) = editor.runner.game() {
        any = true;
        // In here it is as fast as its pictures come, and draws none while
        // another tab is in front.
        let in_here = !editor.game.games.is_empty();
        let fps = if in_here {
            editor.game.rate(game.player)
        } else {
            game.fps
        };
        let (color, text) = game_text(game, fps);
        ui.label(RichText::new("●").size(9.0).color(match color {
            Look::Fine => t.ok,
            Look::Paused => t.warn,
            Look::Stuck => t.error,
        }));
        let players = editor.runner.games().count();
        let players = if players > 1 {
            format!("{players} players  ·  ")
        } else {
            String::new()
        };
        let old = if editor.runner.has_old() {
            "The last version that could be built  ·  "
        } else {
            ""
        };
        let whose = editor.runner.attached();
        let whose = whose.map_or_else(String::new, |name| format!("{name}, started elsewhere  ·  "));
        let code = if editor.runner.takes_code() {
            "  ·  Takes changed code"
        } else {
            ""
        };
        ui.label(small(format!("{old}{whose}{players}{text}{code}")));
    }
    if let Some(now) = editor.runner.building() {
        any = true;
        ui.add(egui::Spinner::new().size(11.0).color(t.accent));
        let text = building_text(now, editor.workspace.play.build_took);
        ui.add(egui::Label::new(small(text)).truncate());
        // The seconds count on although nothing else moves.
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
    any
}

enum Look {
    Fine,
    Paused,
    Stuck,
}

fn game_text(game: &Game, fps: Option<f64>) -> (Look, String) {
    if let Some(since) = game.silent {
        let seconds = since.elapsed().as_secs();
        let text = if game.connected {
            format!("The game hasn't answered for {} s", seconds + 2)
        } else {
            format!("The game has been starting for {seconds} s")
        };
        return (Look::Stuck, text);
    }
    if !game.connected {
        return (Look::Fine, "Starting…".into());
    }
    let time = format!("{}:{:02}", game.time as u64 / 60, game.time as u64 % 60);
    let mut parts = vec![if game.paused { "Paused" } else { "Running" }.to_string(), time];
    parts.extend(fps.map(|fps| format!("{fps:.0} fps")));
    parts.push(format!("{} entities", game.entities));
    (if game.paused { Look::Paused } else { Look::Fine }, parts.join("  ·  "))
}

fn building_text(now: &Building, last: Option<f32>) -> String {
    if now.waiting {
        return "Another cargo is building; this waits for it".into();
    }
    let seconds = |s: f32| {
        if s < 90.0 {
            format!("{s:.0} s")
        } else {
            format!("{:.0} min", s / 60.0)
        }
    };
    let mut text = "Building".to_string();
    if let Some((done, all)) = now.parts {
        text = format!("{text} {done} of {all}");
    }
    if !now.now.is_empty() {
        text = format!("{text}  ·  {}", now.now);
    }
    text = format!("{text}  ·  {}", seconds(now.since.elapsed().as_secs_f32()));
    match last {
        Some(last) => text = format!("{text}, last time {}", seconds(last)),
        None => text.push_str(", the first time takes some minutes"),
    }
    text
}
