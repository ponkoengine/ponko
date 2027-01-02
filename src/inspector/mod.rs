//! The runtime inspector: an egui overlay, toggled with the
//! backquote key (`` ` ``, left of 1), that shows the running game: sim
//! controls (pause, step, speed), frame and system times, the tree of
//! entities, each entity with its components, live editing of reflected
//! components and resources, and picking units in the world.
//!
//! It is for looking into a game and trying values. Levels are made with
//! the editor (`crates/ponko_editor`). What is changed here goes through
//! [`crate::editor`], so it can be undone, by an agent at the control
//! endpoint too.
//!
//! Built with the `inspector` feature; turned on per game with
//! [`Game::inspector`](crate::game::Game::inspector) (on in debug builds). While
//! closed, it costs nothing: egui doesn't run and no events are kept.

use std::collections::HashSet;

use egui::{Button, CollapsingHeader, Color32, DragValue, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, vec2};
use glam::Vec2;
use ponko_ecs::{ComponentId, Entity, World};
use serde_json::Value;

use crate::console::Console;
use crate::input::Key;
use crate::render::egui_overlay::Overlay;
use crate::{ctx::Ctx, reflect::WorldReflect};

mod debug;
#[cfg(any(feature = "physics", feature = "physics3d"))]
mod layers;
mod messages;
mod net;
mod tree;
mod view;

/// Environment variable that turns the inspector on (`1`) or off (`0`),
/// overriding [`Game::inspector`](crate::game::Game::inspector).
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) const ENV_INSPECTOR: &str = "PONKO_INSPECTOR";

/// The key that opens and closes the inspector. The window takes it before
/// the game's input, so no other tool can use it while the inspector is on.
pub(crate) const TOGGLE_KEY: Key = Key::Backquote;

/// What to tell a game whose console has the inspector's key.
fn key_clash(console: &Console, console_key: Key) -> Option<String> {
    (console.enabled() && console_key == TOGGLE_KEY).then(|| {
        format!(
            "ponko: the developer console and the inspector both use the {TOGGLE_KEY:?} key, which opens the \
             inspector. Pick another key with Game::console_key, or turn the inspector off with \
             Game::inspector(false)."
        )
    })
}

/// Prints [`key_clash`], once. A game can turn its console on at any time by
/// registering an entry, so the key itself asks again.
pub(crate) fn warn_key_clash(console: &Console, console_key: Key) {
    static TOLD: std::sync::Once = std::sync::Once::new();
    if let Some(message) = key_clash(console, console_key) {
        TOLD.call_once(|| ponko_base::messages::say_plain(ponko_base::messages::Level::Warn, None, &message));
    }
}

#[cfg(test)]
mod key_tests {
    use super::*;

    #[test]
    fn the_console_and_the_inspector_have_their_own_keys_unless_the_game_says_otherwise() {
        let mut console = Console::default();
        console.enabled = Some(true);
        assert_eq!(key_clash(&console, crate::console::DEFAULT_KEY), None);
        let warning = key_clash(&console, TOGGLE_KEY).expect("both tools use the key");
        assert!(warning.contains("console") && warning.contains("inspector"));
        assert_eq!(key_clash(&Console::default(), TOGGLE_KEY), None, "the console is off");
    }
}

/// Whether the inspector is on, and whether it starts open:
/// `PONKO_INSPECTOR` (`1`, `0` or `open`) if set, else the game's choice.
/// In web builds, the page's `?inspector` (`=1`, `=0`, `=open`) instead.
pub(crate) fn enabled(game_default: bool) -> (bool, bool) {
    #[cfg(target_arch = "wasm32")]
    let setting = crate::web::query_param("inspector").map(|v| if v.is_empty() { "1".into() } else { v });
    #[cfg(not(target_arch = "wasm32"))]
    let setting = std::env::var(ENV_INSPECTOR).ok();
    match setting.as_deref() {
        Some("1") => (true, false),
        Some("open") => (true, true),
        Some("0") => (false, false),
        _ => (game_default, false),
    }
}

/// Frames kept for the frame-time graph.
const HISTORY: usize = 240;
/// Height of one row in the entity list.
const ROW_HEIGHT: f32 = 18.0;

/// The inspector's panels and what's selected in them. Independent of the
/// window, so it can be run (and tested) on any egui context.
#[derive(Default)]
pub(crate) struct Panels {
    pub selected: Option<Entity>,
    /// The rest of a multi-selection (Shift-click), without `selected`.
    others: Vec<Entity>,
    /// The world has 3D entities: picking and looking around are 3D.
    view3d: bool,
    /// The right button went down over the 3D world: it looks around and
    /// WASD/QE fly until it goes up.
    flying: bool,
    /// Only list entities with this component.
    filter: Option<ComponentId>,
    /// The next click in the world selects the entity under it.
    pub picking: bool,
    /// A click to pick at (window pixels), from the window events.
    pub pick_at: Option<Vec2>,
    /// The last edit that failed, shown until the next one.
    error: Option<String>,
    frame_ms: Vec<f32>,
    /// Which frame each of them was, as [`Perf::slow_frames`] counts them.
    frame_of: Vec<u64>,
    frame_at: usize,
    /// The slow frame whose red bar was clicked.
    slow_shown: Option<u64>,
    /// Non-empty archetypes that pass the filter, and the first row of each.
    rows: Vec<(usize, usize)>,
    reflected: HashSet<String>,
    /// Paused with the panels open: the mouse in the world picks and looks
    /// around, and the game doesn't see it.
    pub looking: bool,
    /// What the tree is searched for.
    tree_search: String,
    /// What **Add component**'s list is filtered by.
    add_search: String,
    /// `Ctx::scene_loads` when the panels last ran: a load since then
    /// replaced the entities, so the selection may name another one.
    scene_loads: u64,
    /// Whether what is selected can be seen, and when that was looked up.
    seen: Option<(Entity, std::time::Instant, crate::visibility::Visibility)>,
    /// The next frame starts with no key or modifier held (see
    /// [`Panels::input_lost`]).
    forget_held: bool,
    /// The slider of `ctx.rewind`.
    past: Past,
}

/// How long the inspector has a game keep what was, unless it does itself.
const PAST_SECONDS: f32 = 10.0;

/// The slider that takes the game back in time.
#[derive(Default)]
struct Past {
    /// The user doesn't want it.
    off: bool,
    /// The game keeps its past for the inspector.
    ours: bool,
    /// Dragged, and whether the game ran before that.
    held: Option<bool>,
}

impl Past {
    fn show(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        if !self.off && ctx.rewind.seconds() == 0.0 {
            ctx.rewind.keep_for_tool(PAST_SECONDS);
            self.ours = true;
        }
        ui.horizontal(|ui| {
            let mut on = !self.off;
            let toggle = ui.checkbox(&mut on, "Rewind").on_hover_text(
                "Keeps the last seconds of the game while the inspector is open, which costs a copy of the world with every tick",
            );
            if toggle.changed() {
                self.off = !on;
                self.close(ctx);
            }
            if self.off {
                return;
            }
            if let Some(problem) = ctx.rewind.problem() {
                ui.label(RichText::new(problem).small());
                return;
            }
            self.slider(ui, ctx);
        });
    }

    fn slider(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        let now = ctx.time.sim_tick();
        let ticks = ctx.rewind.ticks().unwrap_or(now..=now);
        let (oldest, newest) = (*ticks.start(), now.max(*ticks.end()));
        let mut tick = now;
        ui.spacing_mut().slider_width = (ui.available_width() - 60.0).max(60.0);
        let slider = egui::Slider::new(&mut tick, oldest.min(newest.max(1) - 1)..=newest.max(1)).show_value(false);
        let mut slider = ui.add_enabled(oldest < newest, slider);
        ui.label(format!("−{:.1} s", (newest - now) as f32 * ctx.time.fixed_dt()));
        if slider.hovered() && !slider.dragged() {
            ctx.rewind.note_left_out(ctx.world.resources_without_snapshots());
            let mut hint = "Drag to go back in time; let go and the game runs on from there".to_string();
            if !ctx.rewind.left_out().is_empty() {
                hint +=
                    "\n\nThese resources keep their present values (derive Resource and Clone to take one along):\n";
                hint += &ctx.rewind.left_out().join("\n");
            }
            slider = slider.on_hover_text(hint);
        }
        if slider.drag_started() || (slider.changed() && self.held.is_none()) {
            self.held = Some(!ctx.time.paused_by_hand());
            ctx.time.pause();
        }
        if tick != now {
            ctx.rewind.to(tick);
        }
        if !slider.is_pointer_button_down_on() && !slider.dragged() {
            self.let_go(ctx);
        }
    }

    fn let_go(&mut self, ctx: &mut Ctx) {
        if self.held.take() == Some(true) {
            ctx.time.resume();
        }
    }

    /// The inspector closed: the game keeps its past only for itself.
    fn close(&mut self, ctx: &mut Ctx) {
        self.let_go(ctx);
        if std::mem::take(&mut self.ours) {
            ctx.rewind.keep_seconds(0.0);
        }
    }
}

impl Panels {
    /// The keyboard was elsewhere: the window's focus changed, or a system
    /// dialog had it. Keys let go meanwhile never send their key-up here, so
    /// the next frame forgets every key and modifier held (Ctrl from Ctrl+O,
    /// the Enter that confirmed a dialog); keys still down press again.
    pub(crate) fn input_lost(&mut self) {
        self.forget_held = true;
    }

    /// The window's focus changed (`focused`: it came back). Either way the
    /// held keys are forgotten: keys let go while it was away never send
    /// their key-up here, and on macOS egui-winit reads a late focus loss as
    /// focused (it asks the window), so egui would keep them held.
    pub(crate) fn focus_changed(&mut self, focused: bool) {
        let _ = focused;
        self.input_lost();
    }

    /// Runs one frame of the panels on `egui` with input `raw`: what
    /// [`Panels::input_lost`] asked to forget first, then `raw`'s events.
    pub fn run(&mut self, egui: &egui::Context, mut raw: egui::RawInput, ctx: &mut Ctx) -> egui::FullOutput {
        if std::mem::take(&mut self.forget_held) {
            // egui's own reset for a window that lost focus: no key down,
            // no modifier held.
            raw.events.insert(0, egui::Event::WindowFocused(false));
        }
        egui.run_ui(raw, |ui| self.show(ui, ctx))
    }

    /// Draws the inspector into `ui` and applies what was changed in it to `ctx`.
    pub fn show(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        self.begin_frame(ui, ctx);
        egui::Panel::right("ponko-inspector")
            .default_size(360.0)
            .resizable(true)
            .show(ui, |ui| {
                ScrollArea::vertical().id_salt("inspector-scroll").show(ui, |ui| {
                    self.sim_controls(ui, ctx);
                    self.frame_graph(ui, ctx);
                    if let Some(error) = &self.error {
                        ui.colored_label(Color32::LIGHT_RED, error);
                    }
                    if let Some(e) = self.selected {
                        ui.separator();
                        self.entity(ui, ctx, e);
                        ui.separator();
                    }
                    messages::panel(ui);
                    CollapsingHeader::new("Hierarchy")
                        .default_open(ctx.world.len() <= tree::OPEN_UP_TO)
                        .show(ui, |ui| self.tree(ui, ctx));
                    CollapsingHeader::new("Entities")
                        .default_open(true)
                        .show(ui, |ui| self.entity_list(ui, ctx));
                    if !ctx.world.reflected_resources().is_empty() {
                        CollapsingHeader::new("Resources")
                            .default_open(true)
                            .show(ui, |ui| self.resources(ui, ctx));
                    }
                    CollapsingHeader::new("Systems")
                        .default_open(true)
                        .show(ui, |ui| systems(ui, ctx));
                    net::network(ui, ctx);
                    CollapsingHeader::new("GPU passes")
                        .default_open(false)
                        .show(ui, |ui| gpu_passes(ui, ctx));
                    #[cfg(any(feature = "physics", feature = "physics3d"))]
                    CollapsingHeader::new("Collision layers")
                        .default_open(false)
                        .show(ui, |ui| layers::panel(ui, ctx));
                    let toggles = ctx.debug.toggles().next().is_some();
                    CollapsingHeader::new("Debug drawing")
                        .default_open(toggles)
                        .show(ui, |ui| debug::panel(ui, ctx));
                });
            });
        if self.looking {
            self.look_around(ui, ctx);
        }
        self.highlight(ui, ctx);
    }

    /// What every frame of the panels starts with: the frame time, the
    /// reflected names, and a selection that still names live entities of
    /// this world.
    pub(crate) fn begin_frame(&mut self, ui: &Ui, ctx: &mut Ctx) {
        self.looking = ctx.time.is_paused();
        self.record_frame(ctx.time.dt() * 1000.0, ctx.perf.slow.frame().saturating_sub(1));
        // A number dragged in the panels is one undo step until the button
        // goes up.
        if !ui.input(|i| i.pointer.any_down()) {
            ctx.editor.end_merge();
        }
        self.reflected.clear();
        self.reflected
            .extend(ctx.world.reflected_components().into_iter().map(str::to_owned));
        if self.scene_loads != ctx.scene_loads {
            self.scene_loads = ctx.scene_loads;
            self.select(None, false);
        }
        if self.selected.is_some_and(|e| !ctx.world.is_alive(e)) {
            self.selected = None;
        }
        self.others
            .retain(|&e| ctx.world.is_alive(e) && Some(e) != self.selected);
        if self.selected.is_none() && !self.others.is_empty() {
            self.selected = Some(self.others.remove(0));
        }
        self.view3d = view::is_3d(ctx);
        if let Some(at) = self.pick_at.take() {
            self.picking = false;
            if let Some(e) = self.pick(ctx, at) {
                self.select(Some(e), false);
            }
        }
    }

    /// The selection: the primary entity first, then the others.
    fn selection(&self) -> Vec<Entity> {
        let mut out: Vec<Entity> = self.selected.into_iter().collect();
        for &e in &self.others {
            if !out.contains(&e) {
                out.push(e);
            }
        }
        out
    }

    /// Selects `e` alone, or with `add` toggles it in the selection.
    fn select(&mut self, e: Option<Entity>, add: bool) {
        match (e, add) {
            (Some(e), true) => {
                if self.selected == Some(e) {
                    self.selected = self.others.pop();
                } else if let Some(at) = self.others.iter().position(|&o| o == e) {
                    self.others.remove(at);
                } else {
                    if let Some(old) = self.selected {
                        self.others.push(old);
                    }
                    self.selected = Some(e);
                }
            }
            (e, _) => {
                self.selected = e;
                self.others.clear();
            }
        }
    }

    /// Shows an edit's error, or forgets the last one.
    fn report<T, E: Into<String>>(&mut self, result: Result<T, E>) -> Option<T> {
        match result {
            Ok(v) => {
                self.error = None;
                Some(v)
            }
            Err(e) => {
                self.error = Some(e.into());
                None
            }
        }
    }

    /// The frame that ended, `frame`, took `ms`.
    fn record_frame(&mut self, ms: f32, frame: u64) {
        if self.frame_ms.len() < HISTORY {
            self.frame_ms.push(ms);
            self.frame_of.push(frame);
        } else {
            self.frame_ms[self.frame_at] = ms;
            self.frame_of[self.frame_at] = frame;
        }
        self.frame_at = (self.frame_at + 1) % HISTORY;
    }

    fn sim_controls(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        ui.horizontal(|ui| {
            if ctx.time.is_paused() {
                if ui.button("Resume").clicked() {
                    ctx.time.resume();
                }
            } else if ui.button("Pause").clicked() {
                ctx.time.pause();
            }
            if ui.button("Step").on_hover_text("Run one tick (pauses)").clicked() {
                ctx.time.pause();
                ctx.time.step();
            }
            let mut speed = ctx.time.speed();
            let drag = DragValue::new(&mut speed).range(0.0..=16.0).speed(0.02).suffix("×");
            if ui.add(drag).on_hover_text("Simulation speed").changed() {
                ctx.time.set_speed(speed);
            }
            let undo = ui.add_enabled(ctx.editor.can_undo(), Button::new("Undo"));
            if undo
                .on_hover_text("Take back the last change made here or by a tool")
                .clicked()
            {
                let undone = ctx.edit(|ed, ctx| ed.undo(ctx));
                self.report(undone);
            }
        });
        self.past.show(ui, ctx);
        ui.label(format!(
            "tick {}   {:.0} fps   {} entities",
            ctx.time.sim_tick(),
            ctx.time.fps(),
            ctx.world.len()
        ));
    }

    /// The last frames' times as bars; the line marks 60 fps. A click on a
    /// red one says why that frame was slow.
    fn frame_graph(&mut self, ui: &mut Ui, ctx: &Ctx) {
        let width = ui.available_width();
        let (rect, response) = ui.allocate_exact_size(vec2(width, 40.0), Sense::click());
        let painter = ui.painter();
        painter.rect_filled(rect, 2.0, Color32::from_black_alpha(80));
        let target = 1000.0 / 60.0;
        // Scaled to the slowest frame, but at most 4× the target, so one
        // long frame (loading) doesn't flatten the rest.
        let top = self
            .frame_ms
            .iter()
            .copied()
            .fold(target * 2.0, f32::max)
            .min(target * 4.0);
        let bar = rect.width() / HISTORY as f32;
        let n = self.frame_ms.len();
        for i in 0..n {
            // Oldest on the left.
            let at = if n < HISTORY { i } else { (self.frame_at + i) % HISTORY };
            let ms = self.frame_ms[at];
            let h = rect.height() * (ms / top).min(1.0);
            let x = rect.left() + i as f32 * bar;
            let slow = ctx.perf.slow_frames().any(|slow| slow.frame == self.frame_of[at]);
            let color = if slow || ms > target * 1.5 {
                Color32::from_rgb(230, 90, 70)
            } else {
                Color32::from_rgb(90, 180, 120)
            };
            painter.rect_filled(
                egui::Rect::from_min_max(egui::pos2(x, rect.bottom() - h), egui::pos2(x + bar, rect.bottom())),
                0.0,
                color,
            );
        }
        let y = rect.bottom() - rect.height() * target / top;
        painter.hline(rect.x_range(), y, Stroke::new(1.0, Color32::from_white_alpha(60)));
        if n > 0 {
            let last = self.frame_ms[(self.frame_at + HISTORY - 1) % HISTORY];
            let response = response.on_hover_text(format!(
                "frame time; last {last:.2} ms, line at 60 fps. Click a red bar to see why that frame was slow"
            ));
            if let Some(at) = response.interact_pointer_pos().filter(|_| response.clicked()) {
                let i = ((at.x - rect.left()) / bar) as usize;
                // A bar is two points wide: the slow frame nearest to the click.
                self.slow_shown = (0..n)
                    .map(|j| {
                        (
                            j.abs_diff(i),
                            if n < HISTORY { j } else { (self.frame_at + j) % HISTORY },
                        )
                    })
                    .filter(|(away, _)| *away <= 5)
                    .filter(|(_, at)| ctx.perf.slow_frames().any(|slow| slow.frame == self.frame_of[*at]))
                    .min_by_key(|(away, _)| *away)
                    .map(|(_, at)| self.frame_of[at]);
            }
        }
        let shown = ctx.perf.slow_frames().find(|slow| Some(slow.frame) == self.slow_shown);
        if let Some(slow) = shown {
            ui.label(RichText::new(slow.to_string()).small());
        }
    }

    fn resources(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        let names: Vec<String> = ctx.world.reflected_resources().into_iter().map(str::to_owned).collect();
        for name in names {
            let Ok(mut value) = ctx.world.resource_json(&name) else {
                ui.label(RichText::new(format!("{name} (not inserted)")).weak());
                continue;
            };
            CollapsingHeader::new(&name)
                .id_salt(("resource", &name))
                .show(ui, |ui| {
                    let before = value.clone();
                    let schema = crate::reflect::resource_schema(&ctx.world, &name);
                    if edit_value(ui, &mut value, &schema) {
                        let set = set_edited(&before, value, |value| {
                            ctx.edit(|ed, ctx| ed.set_resource_merged(ctx, &name, value))
                        });
                        self.report(set);
                    }
                });
        }
    }

    fn entity_list(&mut self, ui: &mut Ui, ctx: &mut Ctx) {
        let world = &ctx.world;
        ui.horizontal(|ui| {
            ui.label("With");
            let label = self
                .filter
                .map_or("anything".to_owned(), |id| component_name(world, id));
            egui::ComboBox::from_id_salt("inspector-filter")
                .selected_text(label)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.filter, None, "anything");
                    for i in 0..world.components().len() {
                        let Some(id) = world.component_at(i) else { continue };
                        ui.selectable_value(&mut self.filter, Some(id), component_name(world, id));
                    }
                });
            let pick = ui
                .selectable_label(self.picking, "Pick")
                .on_hover_text("Click a unit in the world to select it");
            if pick.clicked() {
                self.picking = !self.picking;
            }
        });
        let total = list_rows(world, self.filter, &mut self.rows);
        ui.label(RichText::new(format!("{total} matching")).weak());
        let mut clicked = None;
        ScrollArea::vertical()
            .id_salt("inspector-entities")
            .max_height(220.0)
            .auto_shrink([false, true])
            .show_rows(ui, ROW_HEIGHT, total, |ui, range| {
                for row in range {
                    let Some(e) = entity_at(world, &self.rows, row) else {
                        continue;
                    };
                    let text = format!("{e:?}  {}", components_label(world, e));
                    let selected = self.selected == Some(e) || self.others.contains(&e);
                    if ui.selectable_label(selected, text).clicked() {
                        clicked = Some(e);
                    }
                }
            });
        if clicked.is_some() {
            let add = ui.input(|i| i.modifiers.shift || i.modifiers.command);
            self.select(clicked, add);
        }
    }

    fn entity(&mut self, ui: &mut Ui, ctx: &mut Ctx, e: Entity) {
        ui.horizontal(|ui| {
            ui.heading(format!("{e:?}"));
            if ui.button("Look at").on_hover_text("Move the camera to it").clicked() {
                self.look_at(ctx, e);
            }
            if ui.button("Despawn").clicked() {
                let deleted = ctx.edit(|ed, ctx| ed.delete(ctx, e));
                self.report(deleted);
                self.select(None, false);
            }
        });
        if self.selected.is_none() {
            return;
        }
        self.why_not_visible(ui, ctx, e);
        let ids: Vec<ComponentId> = ctx.world.components_of(e).map(<[_]>::to_vec).unwrap_or_default();
        let has: HashSet<String> = ids.iter().map(|&id| component_name(&ctx.world, id)).collect();
        for id in ids {
            let name = component_name(&ctx.world, id);
            if !self.reflected.contains(&name) {
                ui.label(RichText::new(format!("{name} (not reflected)")).weak())
                    .on_hover_text("derive Component, Serialize and Deserialize to read and edit it here");
                continue;
            }
            let Ok(mut value) = ctx.world.get_json(e, &name) else {
                continue;
            };
            let no_fields = ctx.world.component_info(id).layout().size() == 0;
            let before = value.clone();
            let mut remove = false;
            CollapsingHeader::new(&name)
                .id_salt(("component", &name))
                .default_open(true)
                .show(ui, |ui| {
                    // What is being typed belongs to this entity's field,
                    // not to the next selected one's.
                    let schema = crate::reflect::component_schema(&ctx.world, &name);
                    let edit = |ui: &mut Ui| edit_value(ui, &mut value, &schema);
                    let changed = !no_fields && ui.push_id(e.to_bits(), edit).inner;
                    if changed {
                        let set = set_edited(&before, value, |value| {
                            ctx.edit(|ed, ctx| ed.set_merged(ctx, e, &name, value))
                        });
                        self.report(set);
                    }
                    remove = ui.small_button("Remove").clicked();
                });
            if remove {
                let removed = ctx.edit(|ed, ctx| ed.remove(ctx, e, &name));
                self.report(removed);
            }
        }
        let addable: Vec<&String> = self.reflected.iter().filter(|n| !has.contains(*n)).collect();
        let mut add = None;
        egui::ComboBox::from_id_salt("inspector-add")
            .selected_text("Add component")
            .show_ui(ui, |ui| {
                // Typing filters the list; Enter adds the first name left.
                let field = ui.add(
                    TextEdit::singleline(&mut self.add_search)
                        .id_salt("inspector-add-search")
                        .hint_text("Search")
                        .desired_width(160.0),
                );
                if !field.has_focus() && !field.lost_focus() {
                    field.request_focus();
                }
                // After the field, so what was typed this frame counts.
                let found = matching(&addable, &self.add_search);
                if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    add = found.first().map(|n| (*n).clone());
                    ui.close();
                }
                if found.is_empty() {
                    ui.label(RichText::new("no component by that name").weak());
                }
                for name in &found {
                    if ui.selectable_label(false, name.as_str()).clicked() {
                        add = Some((*name).clone());
                    }
                }
            });
        if let Some(name) = add {
            self.add_search.clear();
            let added = ctx.edit(|ed, ctx| ed.add(ctx, e, &name));
            self.report(added);
        }
        crate::ai::debug_view::show(ui, &ctx.world, e);
        #[cfg(any(feature = "physics", feature = "physics3d"))]
        if let [other] = self.others[..] {
            CollapsingHeader::new("Why don't they touch?")
                .default_open(false)
                .show(ui, |ui| {
                    for reason in ctx.why_no_contact(e, other) {
                        ui.label(format!("• {reason}"));
                    }
                });
        }
    }
}

/// The names that hold every word of `query` (any case), sorted; those that
/// start with it come first.
fn matching<'a>(names: &[&'a String], query: &str) -> Vec<&'a String> {
    let query = query.trim().to_lowercase();
    let mut found: Vec<&String> = names
        .iter()
        .copied()
        .filter(|n| query.split_whitespace().all(|word| n.to_lowercase().contains(word)))
        .collect();
    found.sort_by_key(|n| (!n.to_lowercase().starts_with(&query), *n));
    found
}

/// Short name of component `id`, as reflection and the control endpoint name it.
fn component_name(world: &World, id: ComponentId) -> String {
    crate::reflect::name_of(world, id)
}

/// The components of `e`, comma separated.
fn components_label(world: &World, e: Entity) -> String {
    let Some(ids) = world.components_of(e) else {
        return String::new();
    };
    let mut out = String::new();
    for (i, &id) in ids.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&component_name(world, id));
    }
    out
}

/// Fills `rows` with each non-empty archetype that has `filter` and the row
/// its entities start at. Returns the number of rows.
fn list_rows(world: &World, filter: Option<ComponentId>, rows: &mut Vec<(usize, usize)>) -> usize {
    rows.clear();
    let mut total = 0;
    for (i, arch) in world.raw_ref().archetypes().iter().enumerate() {
        if arch.is_empty() || filter.is_some_and(|id| !arch.has(id)) {
            continue;
        }
        rows.push((i, total));
        total += arch.len();
    }
    total
}

/// The entity on `row` of a list made by [`list_rows`].
fn entity_at(world: &World, rows: &[(usize, usize)], row: usize) -> Option<Entity> {
    let k = rows.partition_point(|&(_, start)| start <= row).checked_sub(1)?;
    let (arch, start) = rows[k];
    world.raw_ref().archetypes()[arch].entities().get(row - start).copied()
}

/// The names a value of `schema` can be, if it is one of a few.
fn choices(schema: &Value) -> Vec<&str> {
    let forms = schema["anyOf"].as_array().into_iter().flatten();
    [schema]
        .into_iter()
        .chain(forms)
        .filter_map(|form| form["enum"].as_array())
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// The schema of the field `key`: null when nothing describes it.
fn field_schema<'a>(schema: &'a Value, key: &str) -> &'a Value {
    let forms = schema["anyOf"].as_array().into_iter().flatten();
    [schema]
        .into_iter()
        .chain(forms)
        .find_map(|form| form["properties"].get(key))
        .unwrap_or(&Value::Null)
}

/// Edits a JSON value in place with the widget that fits it and its JSON
/// Schema (null when it has none). Returns whether it changed.
fn edit_value(ui: &mut Ui, value: &mut Value, schema: &Value) -> bool {
    match value {
        Value::String(s) if !choices(schema).is_empty() => {
            let mut changed = false;
            egui::ComboBox::from_id_salt(ui.next_auto_id())
                .selected_text(s.as_str())
                .show_ui(ui, |ui| {
                    for name in choices(schema) {
                        changed |= ui.selectable_value(s, name.to_owned(), name).changed();
                    }
                });
            changed
        }
        Value::Null => match new_value(ui, "none: type a value") {
            Some(new) => {
                *value = new;
                true
            }
            None => false,
        },
        Value::Bool(b) => ui.checkbox(b, "").changed(),
        Value::Number(n) => edit_number(ui, n),
        Value::String(s) => {
            // Applied when editing ends, not per key: a half-typed enum
            // variant ("Blu") would be refused and overwritten.
            let id = ui.next_auto_id();
            let mut draft = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| s.clone());
            let response = ui.text_edit_singleline(&mut draft);
            if response.has_focus() {
                ui.data_mut(|d| d.insert_temp(id, draft));
                false
            } else {
                ui.data_mut(|d| d.remove::<String>(id));
                let changed = response.lost_focus() && draft != *s;
                if changed {
                    *s = draft;
                }
                changed
            }
        }
        Value::Array(items) if items.is_empty() => match new_value(ui, "empty list: type its first item") {
            Some(new) => {
                items.push(new);
                true
            }
            None => false,
        },
        Value::Array(items) if items.len() <= 4 && items.iter().all(Value::is_number) => {
            // Vectors, colors and short lists of numbers, which look the
            // same here: one row, with the list's edits in its menu.
            let mut changed = false;
            let mut edit = None;
            ui.horizontal(|ui| {
                for (i, item) in items.iter_mut().enumerate() {
                    if let Value::Number(n) = item {
                        let field = number_field(ui, n);
                        changed |= field.changed();
                        field.context_menu(|ui| {
                            ui.label(RichText::new("In a list:").weak());
                            if ui.button("Add an item").clicked() {
                                edit = Some(ListEdit::Add);
                                ui.close();
                            }
                            if ui.button("Remove this item").clicked() {
                                edit = Some(ListEdit::Remove(i));
                                ui.close();
                            }
                        });
                    }
                }
            });
            changed | edit_list(items, edit)
        }
        Value::Array(items) => {
            let mut changed = false;
            let mut edit = None;
            CollapsingHeader::new(format!("[{}]", items.len()))
                .id_salt(ui.next_auto_id())
                .show(ui, |ui| {
                    for (i, item) in items.iter_mut().enumerate() {
                        ui.push_id(i, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(i.to_string());
                                changed |= edit_value(ui, item, &schema["items"]);
                                if ui.small_button("×").on_hover_text("Remove this item").clicked() {
                                    edit = Some(ListEdit::Remove(i));
                                }
                            });
                        });
                    }
                    if ui
                        .small_button("+ item")
                        .on_hover_text("Add a copy of the last item")
                        .clicked()
                    {
                        edit = Some(ListEdit::Add);
                    }
                });
            changed | edit_list(items, edit)
        }
        Value::Object(fields) => {
            let mut changed = false;
            egui::Grid::new(ui.next_auto_id())
                .num_columns(2)
                .striped(true)
                .show(ui, |ui| {
                    for (key, field) in fields.iter_mut() {
                        ui.label(key);
                        ui.push_id(key, |ui| changed |= edit_value(ui, field, field_schema(schema, key)));
                        ui.end_row();
                    }
                });
            changed
        }
    }
}

/// What a list's buttons ask for.
#[derive(Clone, Copy)]
enum ListEdit {
    /// A copy of the last item, at the end.
    Add,
    Remove(usize),
}

fn edit_list(items: &mut Vec<Value>, edit: Option<ListEdit>) -> bool {
    match edit {
        Some(ListEdit::Add) => items.extend(items.last().cloned()),
        Some(ListEdit::Remove(i)) => drop(items.remove(i)),
        None => return false,
    }
    true
}

/// A field for a value that isn't there yet, whose type JSON doesn't tell:
/// what is typed is read as JSON (`3`, `true`, `[1, 2]`, `{"x": 1}`), else
/// taken as text. `Some` once editing ends.
fn new_value(ui: &mut Ui, hint: &str) -> Option<Value> {
    let id = ui.next_auto_id();
    let mut draft = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_default();
    let response = ui
        .add(TextEdit::singleline(&mut draft).hint_text(hint).desired_width(180.0))
        .on_hover_text("A number, true or false, text, or JSON such as [1, 2] or {\"x\": 1}");
    if response.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, draft));
        return None;
    }
    ui.data_mut(|d| d.remove::<String>(id));
    let text = draft.trim();
    (response.lost_focus() && !text.is_empty())
        .then(|| serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned())))
}

/// Writes an edited value with `set`. JSON doesn't say whether a whole
/// number's field is signed, so the widgets let every one go below zero. If
/// `set` refuses, those that just did are unsigned: they stop at 0.
fn set_edited<E>(before: &Value, value: Value, mut set: impl FnMut(Value) -> Result<(), E>) -> Result<(), E> {
    let mut stopped = value.clone();
    let below = stop_at_zero(before, &mut stopped);
    match set(value) {
        Err(_) if below && stopped == *before => Ok(()),
        Err(_) if below => set(stopped),
        done => done,
    }
}

/// Sets the whole numbers of `value` that went below zero since `before`
/// to 0; returns whether there were any.
fn stop_at_zero(before: &Value, value: &mut Value) -> bool {
    match (before, value) {
        (Value::Number(then), Value::Number(now)) => {
            let below = then.is_u64() && now.as_i64().is_some_and(|n| n < 0);
            if below {
                *now = 0.into();
            }
            below
        }
        (Value::Array(then), Value::Array(now)) => then
            .iter()
            .zip(now)
            .fold(false, |below, (then, now)| stop_at_zero(then, now) | below),
        (Value::Object(then), Value::Object(now)) => now.iter_mut().fold(false, |below, (key, now)| {
            then.get(key).is_some_and(|then| stop_at_zero(then, now)) | below
        }),
        _ => false,
    }
}

fn edit_number(ui: &mut Ui, n: &mut serde_json::Number) -> bool {
    number_field(ui, n).changed()
}

/// Keeps the number's kind: whole numbers stay whole. Any of them may go
/// below zero (see [`set_edited`]).
fn number_field(ui: &mut Ui, n: &mut serde_json::Number) -> egui::Response {
    if let Some(mut v) = n.as_i64() {
        let response = ui.add(DragValue::new(&mut v));
        if response.changed() {
            *n = v.into();
        }
        response
    } else if let Some(mut v) = n.as_u64() {
        // Too large for a signed number.
        let response = ui.add(DragValue::new(&mut v));
        if response.changed() {
            *n = v.into();
        }
        response
    } else {
        let mut v = n.as_f64().unwrap_or(0.0);
        let speed = (v.abs() * 0.01).clamp(0.001, 10.0);
        let response = ui.add(DragValue::new(&mut v).speed(speed));
        if response.changed()
            && let Some(f) = serde_json::Number::from_f64(v)
        {
            *n = f;
        }
        response
    }
}

/// Each system's time this frame, slowest first.
fn systems(ui: &mut Ui, ctx: &Ctx) {
    let timings = ctx.perf.system_timings();
    if timings.is_empty() {
        ui.label(RichText::new("no systems").weak());
        return;
    }
    let top = timings.iter().map(|t| t.avg_ms).fold(0.001, f32::max);
    egui::Grid::new("inspector-systems").num_columns(3).show(ui, |ui| {
        for t in timings {
            let name = t.name.rsplit("::").next().unwrap_or(t.name);
            ui.label(if t.sim {
                format!("{name} (sim)")
            } else {
                name.to_owned()
            })
            .on_hover_text(t.name);
            ui.label(format!("{:.3} ms", t.avg_ms));
            let (rect, _) = ui.allocate_exact_size(vec2(60.0, 8.0), Sense::hover());
            let mut bar = rect;
            bar.set_width(rect.width() * t.avg_ms / top);
            ui.painter().rect_filled(bar, 1.0, Color32::from_rgb(242, 140, 40));
            ui.end_row();
        }
    });
}

/// One row of the GPU pass list: a pass's name and its time, or `None` when
/// it ran but couldn't be timed (shown as "not timed", never as 0 ms).
type GpuPassRow = (&'static str, Option<f32>);

/// The latest timed frame's GPU passes in the order they run, then the
/// passes that ran but couldn't be timed.
fn gpu_pass_rows(passes: &[crate::perf::GpuPass], not_timed: &[&'static str]) -> Vec<GpuPassRow> {
    let timed = passes.iter().map(|p| (p.name, Some(p.ms)));
    timed.chain(not_timed.iter().map(|&name| (name, None))).collect()
}

/// What the pass list says when the GPU timer had no room for `over`
/// passes of the latest timed frame (`limit` is its room now); `None` when
/// every pass had room.
fn gpu_over_limit_text(over: u32, limit: u32) -> Option<String> {
    (over > 0).then(|| {
        format!(
            "{over} more pass{} not timed: the timer has room for {limit} a frame",
            if over == 1 { "" } else { "es" }
        )
    })
}

/// Each GPU pass's time; a pass that ran but couldn't be timed says
/// "not timed". Empty until a frame's times have come back (windowed games
/// time one frame in 16 unless profiling is on). When the latest frame has
/// no usable GPU time, it says why ([`Perf::gpu_untimed`](crate::perf::Perf::gpu_untimed)).
fn gpu_passes(ui: &mut Ui, ctx: &Ctx) {
    let rows = gpu_pass_rows(ctx.perf.gpu_passes(), ctx.perf.gpu_passes_not_timed());
    let untimed = ctx.perf.gpu_untimed();
    if rows.is_empty() {
        let text = match untimed {
            Some(why) => format!("no GPU pass times: {why}"),
            None => "no GPU pass times yet".to_owned(),
        };
        ui.label(RichText::new(text).weak());
        return;
    }
    if let Some(why) = untimed {
        ui.label(RichText::new(format!("from an earlier frame: {why}")).weak());
    }
    if let Some(text) = gpu_over_limit_text(ctx.perf.gpu_passes_over_limit, ctx.perf.gpu_pass_limit) {
        ui.label(RichText::new(text).weak());
    }
    let top = rows.iter().filter_map(|r| r.1).fold(0.001, f32::max);
    egui::Grid::new("inspector-gpu-passes").num_columns(3).show(ui, |ui| {
        for (name, ms) in rows {
            ui.label(name);
            match ms {
                Some(ms) => {
                    ui.label(format!("{ms:.3} ms"));
                    let (rect, _) = ui.allocate_exact_size(vec2(60.0, 8.0), Sense::hover());
                    let mut bar = rect;
                    bar.set_width(rect.width() * ms / top);
                    ui.painter().rect_filled(bar, 1.0, Color32::from_rgb(90, 150, 230));
                }
                None => {
                    ui.label(RichText::new("not timed").weak()).on_hover_text(
                        "the pass ran, but the GPU wrote no usable timestamps for it (a pass with nothing to do, or a backend that can't time that kind of pass); the frame's GPU time still includes it",
                    );
                    ui.label("");
                }
            }
            ui.end_row();
        }
    });
}

/// The overlay as part of the windowed loop: egui's context and window
/// input, around [`Panels`].
pub(crate) struct Inspector {
    pub open: bool,
    egui: egui::Context,
    input: egui_winit::State,
    pub panels: Panels,
}

impl Inspector {
    pub fn new(window: &winit::window::Window, max_texture_side: usize) -> Self {
        let egui = egui::Context::default();
        let input = egui_winit::State::new(
            egui.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            None,
            Some(max_texture_side),
        );
        Self {
            open: false,
            egui,
            input,
            panels: Panels::default(),
        }
    }

    /// Feeds a window event to egui. Returns `true` if the game shouldn't
    /// see it: egui uses it, or it's the click that picks an entity.
    pub fn on_event(&mut self, window: &winit::window::Window, event: &winit::event::WindowEvent) -> bool {
        use winit::event::{ElementState, MouseButton, WindowEvent};
        if let WindowEvent::Focused(focused) = event {
            // Also while closed: the panels forget what was held when
            // they're opened again.
            self.panels.focus_changed(*focused);
        }
        if !self.open {
            return false;
        }
        if let WindowEvent::Focused(_) = event {
            self.forget_modifiers(window);
        }
        let consumed = self.input.on_window_event(window, event).consumed;
        if self.panels.picking
            && !self.egui.is_pointer_over_egui()
            && let WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } = event
        {
            let at = self.egui.input(|i| i.pointer.latest_pos());
            self.panels.pick_at = at.map(|p| Vec2::new(p.x, p.y));
            return true;
        }
        let input = matches!(
            event,
            WindowEvent::KeyboardInput { .. } | WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. }
        );
        if self.panels.looking && input {
            // Paused: the mouse in the world is the inspector's, and the
            // keys while it flies.
            let mouse = !matches!(event, WindowEvent::KeyboardInput { .. });
            return consumed || mouse || self.panels.flying;
        }
        consumed && input
    }

    /// Runs the panels for this frame and hands their drawing to the renderer.
    pub fn frame(&mut self, window: &winit::window::Window, ctx: &mut Ctx) {
        ctx.ui.overlay_open = self.open;
        ctx.ui.overlay_has_pointer = false;
        ctx.ui.overlay_wants_keyboard = false;
        if !self.open {
            self.panels.past.close(ctx);
            return;
        }
        let raw = self.input.take_egui_input(window);
        let panels = &mut self.panels;
        let output = panels.run(&self.egui, raw, ctx);
        ctx.ui.overlay_has_pointer = self.egui.is_pointer_over_egui();
        ctx.ui.overlay_wants_keyboard = self.egui.egui_wants_keyboard_input();
        self.input.handle_platform_output(window, output.platform_output);
        let primitives = self.egui.tessellate(output.shapes, output.pixels_per_point);
        if let Some(renderer) = ctx.gfx.renderer.as_mut() {
            renderer.set_overlay(Overlay {
                primitives,
                textures: output.textures_delta,
                pixels_per_point: output.pixels_per_point,
            });
        }
    }

    /// With [`Panels::input_lost`]: egui-winit stamps the modifiers it saw
    /// last on every key event, so they're released there too.
    fn forget_modifiers(&mut self, window: &winit::window::Window) {
        let released = winit::event::WindowEvent::ModifiersChanged(winit::event::Modifiers::default());
        let _ = self.input.on_window_event(window, &released);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::d2::Transform as Transform2D;
    use ponko_ecs::Component;
    use serde::{Deserialize, Serialize};
    use serde_json::json;

    #[derive(Serialize, Deserialize, Component)]
    struct Health {
        current: f32,
        max: u32,
    }
    #[derive(Component)]
    struct Secret;

    fn run(panels: &mut Panels, ctx: &mut Ctx) -> egui::FullOutput {
        let egui = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0))),
            ..Default::default()
        };
        let mut out = egui.run_ui(input, |ui| panels.show(ui, ctx));
        out.textures_delta.clear();
        out
    }

    fn game() -> (Ctx, Entity) {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(1280.0, 720.0));
        ctx.world.reflect::<Health>();
        ctx.world.reflect::<Transform2D>();
        let e = ctx.world.spawn((
            Transform2D::at(Vec2::new(10.0, 0.0)),
            Health { current: 3.0, max: 10 },
            Secret,
        ));
        for i in 0..100 {
            ctx.world.spawn((Transform2D::at(Vec2::new(i as f32 * 100.0, 500.0)),));
        }
        (ctx, e)
    }

    /// Runs one frame of `panels` on a lasting egui context (pointer state
    /// carries over between frames) with these input events.
    fn frame(egui: &egui::Context, panels: &mut Panels, ctx: &mut Ctx, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0))),
            events,
            ..Default::default()
        };
        let mut out = egui.run_ui(input, |ui| panels.show(ui, ctx));
        out.textures_delta.clear();
    }
    fn button(x: f32, y: f32, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: egui::pos2(x, y),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }
    fn edit_scene() -> (egui::Context, Panels, Ctx, Entity) {
        let (mut ctx, _) = game();
        ctx.time.pause();
        let e = ctx.world.spawn((
            Transform2D::at(Vec2::new(300.0, 300.0)),
            Health { current: 1.0, max: 1 },
        ));
        let egui = egui::Context::default();
        let mut panels = Panels::default();
        frame(&egui, &mut panels, &mut ctx, vec![]); // lay the panels out once
        (egui, panels, ctx, e)
    }

    #[test]
    fn paused_a_click_selects_and_a_right_drag_pans() {
        let (egui, mut panels, mut ctx, e) = edit_scene();
        let at = egui::pos2(305.0, 302.0);
        frame(
            &egui,
            &mut panels,
            &mut ctx,
            vec![egui::Event::PointerMoved(at), button(at.x, at.y, true)],
        );
        assert_eq!(panels.selected, Some(e));
        frame(&egui, &mut panels, &mut ctx, vec![button(at.x, at.y, false)]);
        let right = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Default::default(),
        };
        let before = ctx.camera.position;
        frame(&egui, &mut panels, &mut ctx, vec![right(true)]);
        frame(
            &egui,
            &mut panels,
            &mut ctx,
            vec![egui::Event::PointerMoved(at + vec2(-50.0, 0.0))],
        );
        assert_eq!(ctx.camera.position, before + Vec2::new(50.0, 0.0));
        assert_eq!(
            ctx.world.get::<Transform2D>(e).unwrap().position,
            Vec2::new(300.0, 300.0)
        );
    }

    #[test]
    fn the_tree_and_add_component_find_names_by_their_words() {
        let names = ["Transform2D", "Health", "ParticleEmitter2D"].map(String::from);
        let names: Vec<&String> = names.iter().collect();
        assert_eq!(matching(&names, "2d em"), ["ParticleEmitter2D"]);
        assert_eq!(matching(&names, "").len(), 3);
    }

    #[test]
    fn the_slider_takes_the_game_back_and_letting_go_runs_it_on() {
        let (egui, mut panels) = (egui::Context::default(), Panels::default());
        let ticks = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let into = ticks.clone();
        let mut at = egui::Pos2::ZERO;
        crate::game::Game::new("rewind", 800, 600)
            .headless_frames(true)
            .headless_frame_rate(60.0)
            .system(move |ctx: &mut Ctx| {
                let mut ticks = into.lock().unwrap();
                ticks.push(ctx.time.sim_tick());
                // Without a window a pause doesn't hold the ticks up.
                assert_eq!(ctx.time.is_paused(), (31..=40).contains(&ticks.len()));
                let events = match ticks.len() {
                    30 => {
                        // The slider ends before the seconds.
                        let texts = overlay_texts(&egui, &mut panels, ctx);
                        let seconds = texts
                            .iter()
                            .find(|(text, _)| text.ends_with(" s") && text.starts_with('−'));
                        at = seconds.expect("the slider is there").1 - vec2(35.0, 0.0);
                        vec![egui::Event::PointerMoved(at), button(at.x, at.y, true)]
                    }
                    31 => vec![egui::Event::PointerMoved(at - vec2(60.0, 0.0))],
                    40 => vec![button(at.x - 60.0, at.y, false)],
                    45 => {
                        assert_eq!(ctx.rewind.seconds(), PAST_SECONDS);
                        panels.past.close(ctx);
                        assert_eq!((ctx.rewind.seconds(), ctx.rewind.ticks()), (0.0, None));
                        return;
                    }
                    _ => Vec::new(),
                };
                tall_frame(&egui, &mut panels, ctx, events);
            })
            .run_headless(45);
        let ticks = ticks.lock().unwrap();
        assert!(ticks[31] < 25 && ticks[39] < 25, "{ticks:?}");
        assert!(ticks[41..].windows(2).all(|pair| pair[1] == pair[0] + 1), "{ticks:?}");
    }

    #[test]
    fn running_the_world_clicks_go_to_the_game() {
        let (egui, mut panels, mut ctx, e) = edit_scene();
        ctx.time.resume();
        frame(
            &egui,
            &mut panels,
            &mut ctx,
            vec![
                egui::Event::PointerMoved(egui::pos2(300.0, 300.0)),
                button(300.0, 300.0, true),
            ],
        );
        assert_eq!(panels.selected, None);
        assert!(!panels.looking);
        let _ = e;
    }

    #[test]
    fn a_scene_load_clears_the_selection() {
        let (egui, mut panels, mut ctx, e) = edit_scene();
        panels.selected = Some(e);
        frame(&egui, &mut panels, &mut ctx, vec![]);
        assert_eq!(panels.selected, Some(e));
        // The same ids again, from a load: `e` may be another entity now.
        let save = WorldReflect::save(&ctx.world).unwrap();
        ctx.replace_world(&save).unwrap();
        assert!(ctx.world.is_alive(e));
        frame(&egui, &mut panels, &mut ctx, vec![]);
        assert_eq!(panels.selected, None, "the selection named the old world's entity");
        panels.selected = Some(e);
        frame(&egui, &mut panels, &mut ctx, vec![]);
        assert_eq!(panels.selected, Some(e), "a new selection stays");
    }

    #[test]
    fn panels_draw_a_selected_entity_with_reflected_and_hidden_components() {
        let (mut ctx, e) = game();
        let mut panels = Panels {
            selected: Some(e),
            ..Default::default()
        };
        let out = run(&mut panels, &mut ctx);
        assert!(!out.shapes.is_empty());
        assert_eq!(panels.selected, Some(e));
        assert!(panels.error.is_none());
    }

    #[test]
    fn a_despawned_selection_is_dropped() {
        let (mut ctx, e) = game();
        let mut panels = Panels {
            selected: Some(e),
            ..Default::default()
        };
        ctx.world.despawn(e);
        let _ = run(&mut panels, &mut ctx);
        assert_eq!(panels.selected, None);
    }

    #[test]
    fn rows_cover_every_matching_entity_once() {
        let (ctx, e) = game();
        let mut rows = Vec::new();
        let total = list_rows(&ctx.world, None, &mut rows);
        assert_eq!(total, 101);
        let listed: HashSet<Entity> = (0..total).filter_map(|r| entity_at(&ctx.world, &rows, r)).collect();
        assert_eq!(listed.len(), 101);
        assert!(listed.contains(&e));
        assert_eq!(entity_at(&ctx.world, &rows, total), None);

        let health = ctx
            .world
            .raw_ref()
            .component_by_name(std::any::type_name::<Health>())
            .unwrap();
        assert_eq!(list_rows(&ctx.world, Some(health), &mut rows), 1);
        assert_eq!(entity_at(&ctx.world, &rows, 0), Some(e));
    }

    #[test]
    fn a_pick_selects_the_nearest_entity_under_the_click() {
        let (mut ctx, e) = game();
        let at = ctx.camera.world_to_screen(Vec2::new(12.0, 3.0));
        let mut panels = Panels {
            picking: true,
            pick_at: Some(at),
            ..Default::default()
        };
        let _ = run(&mut panels, &mut ctx);
        assert_eq!(panels.selected, Some(e));
        assert!(!panels.picking, "picking ends after one click");

        let far = ctx.camera.world_to_screen(Vec2::new(55.0, -300.0));
        assert_eq!(view::pick2d(&mut ctx, far), None, "nothing within reach");
    }

    #[test]
    fn number_edits_keep_their_kind() {
        let egui = egui::Context::default();
        let mut value = json!({ "current": 2.5, "max": 7, "offset": -3, "name": "crab", "on": true });
        egui.run_ui(egui::RawInput::default(), |ui| {
            assert!(
                !edit_value(ui, &mut value, &Value::Null),
                "nothing changes without input"
            );
        })
        .drop_without_applying_deltas();
        assert_eq!(
            value,
            json!({ "current": 2.5, "max": 7, "offset": -3, "name": "crab", "on": true })
        );
        assert!(value["max"].is_u64() && value["offset"].is_i64() && value["current"].is_f64());
    }

    #[test]
    fn a_whole_number_goes_below_zero_unless_its_field_is_unsigned() {
        #[derive(Serialize, Deserialize, Component, PartialEq, Debug)]
        struct Layers {
            layer: i32,
            count: u32,
        }
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(1280.0, 720.0));
        ctx.world.reflect::<Layers>();
        let e = ctx.world.spawn((Layers { layer: 0, count: 2 },));
        let mut set = |layer: i64, count: i64| {
            let before = ctx.world.get_json(e, "Layers").unwrap();
            let value = json!({ "layer": layer, "count": count });
            set_edited(&before, value, |v| {
                ctx.edit(|ed, ctx| ed.set_merged(ctx, e, "Layers", v))
            })
            .unwrap();
            ctx.world.get_json(e, "Layers").unwrap()
        };
        assert_eq!(set(-1, 2), json!({ "layer": -1, "count": 2 }));
        assert_eq!(set(-1, -3), json!({ "layer": -1, "count": 0 }));
        assert_eq!(
            set(-1, -1),
            json!({ "layer": -1, "count": 0 }),
            "stays, without an error"
        );
    }

    #[test]
    fn an_empty_option_and_list_take_a_typed_value_and_lists_change_length() {
        let egui = egui::Context::default();
        let typed = |value: &mut Value, text: &str| {
            let mut changed = false;
            let mut field = None;
            for step in 0..3 {
                let events = match step {
                    1 => vec![egui::Event::Text(text.into())],
                    _ => vec![],
                };
                let input = egui::RawInput {
                    events,
                    ..Default::default()
                };
                egui.run_ui(input, |ui| {
                    match step {
                        0 => {
                            let id = ui.next_auto_id();
                            ui.memory_mut(|m| m.request_focus(id));
                            field = Some(id);
                        }
                        2 => ui.memory_mut(|m| field.into_iter().for_each(|id| m.surrender_focus(id))),
                        _ => {}
                    }
                    changed |= edit_value(ui, value, &Value::Null);
                })
                .drop_without_applying_deltas();
            }
            changed
        };
        let mut value = Value::Null;
        assert!(typed(&mut value, "3"));
        assert_eq!(value, json!(3));
        let mut value = json!([]);
        assert!(typed(&mut value, "gate"));
        assert_eq!(value, json!(["gate"]));

        let mut items = vec![json!(1), json!(2)];
        assert!(edit_list(&mut items, Some(ListEdit::Add)));
        assert!(edit_list(&mut items, Some(ListEdit::Remove(0))));
        assert_eq!(items, [json!(2), json!(2)]);
    }

    /// Every text drawn on the screen of one headless egui frame.
    fn drawn_texts(ctx: &Ctx) -> Vec<String> {
        fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let egui = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 300.0))),
            ..Default::default()
        };
        let mut out = egui.run_ui(input, |ui| gpu_passes(ui, ctx));
        out.textures_delta.clear();
        let mut texts = Vec::new();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        texts
    }

    /// Passes the timer had no room for are counted in the pass list's
    /// header, not dropped silently; with room for all of them, it says nothing.
    #[test]
    fn passes_without_room_in_the_gpu_timer_are_counted() {
        assert_eq!(gpu_over_limit_text(0, 336), None);
        assert_eq!(
            gpu_over_limit_text(1, 336).as_deref(),
            Some("1 more pass not timed: the timer has room for 336 a frame")
        );
        assert_eq!(
            gpu_over_limit_text(12, 336).as_deref(),
            Some("12 more passes not timed: the timer has room for 336 a frame")
        );
    }

    #[test]
    fn gpu_passes_that_ran_but_could_not_be_timed_show_as_not_timed_not_as_zero() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(400.0, 300.0));
        // As in a windowed game whose latest frame was timed.
        ctx.perf.gpu_untimed = None;
        ctx.perf.gpu_passes = vec![
            crate::perf::GpuPass {
                name: "opaque",
                ms: 1.5,
            },
            crate::perf::GpuPass { name: "post", ms: 0.25 },
        ];
        ctx.perf.gpu_passes_not_timed = vec!["crowd cull"];
        let texts = drawn_texts(&ctx);
        assert!(texts.contains(&"1.500 ms".to_owned()), "{texts:?}");
        assert!(texts.contains(&"0.250 ms".to_owned()), "{texts:?}");
        let at = |name: &str| {
            texts
                .iter()
                .position(|t| t == name)
                .unwrap_or_else(|| panic!("{name} missing: {texts:?}"))
        };
        assert_eq!(texts[at("crowd cull") + 1], "not timed", "{texts:?}");
        assert!(at("crowd cull") > at("post"), "timed passes come first: {texts:?}");
        assert_eq!(
            texts.iter().filter(|t| t.as_str() == "not timed").count(),
            1,
            "{texts:?}"
        );
        assert!(!texts.iter().any(|t| t.starts_with("0.000")), "no 0 ms row: {texts:?}");

        // Nothing came back yet: a plain note, no rows.
        ctx.perf.gpu_passes.clear();
        ctx.perf.gpu_passes_not_timed.clear();
        assert_eq!(drawn_texts(&ctx), ["no GPU pass times yet"]);
    }

    /// No GPU time: the panel says why, with rows or without.
    #[test]
    fn the_gpu_panel_says_why_a_frame_has_no_gpu_time() {
        use crate::perf::GpuUntimed;
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(400.0, 300.0));
        ctx.perf.gpu_untimed = Some(GpuUntimed::QuerySetBudget);
        assert_eq!(
            drawn_texts(&ctx),
            [format!("no GPU pass times: {}", GpuUntimed::QuerySetBudget.message())]
        );
        ctx.perf.gpu_passes = vec![crate::perf::GpuPass {
            name: "opaque",
            ms: 1.5,
        }];
        ctx.perf.gpu_untimed = Some(GpuUntimed::DeviceLost);
        let texts = drawn_texts(&ctx);
        assert_eq!(
            texts[0],
            format!("from an earlier frame: {}", GpuUntimed::DeviceLost.message())
        );
        assert!(texts.contains(&"1.500 ms".to_owned()), "{texts:?}");
    }

    #[test]
    fn frame_history_wraps_around() {
        let mut panels = Panels::default();
        for i in 0..HISTORY + 10 {
            panels.record_frame(i as f32, i as u64);
        }
        assert_eq!(panels.frame_ms.len(), HISTORY);
        assert_eq!(panels.frame_at, 10);
        assert_eq!(panels.frame_ms[9], (HISTORY + 9) as f32);
    }

    #[test]
    fn a_click_on_a_red_bar_explains_slow_frames() {
        let (egui, mut panels, mut ctx, _) = small_scene();
        for frame in 0..100 {
            panels.record_frame(if frame == 50 { 60.0 } else { 5.0 }, frame);
        }
        ctx.perf.slow.keep(crate::perf::SlowFrame {
            frame: 50,
            ms: 60.0,
            usual_ms: 5.0,
            causes: vec![],
            advice: "Load it earlier",
        });
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, TALL)),
            ..Default::default()
        };
        let mut out = egui.run_ui(input, |ui| panels.show(ui, &mut ctx));
        out.textures_delta.clear();
        let red = Color32::from_rgb(230, 90, 70);
        let bars = out.shapes.iter().filter_map(|c| match &c.shape {
            egui::Shape::Rect(r) if r.fill == red => Some(r.rect.center()),
            _ => None,
        });
        let bars: Vec<_> = bars.collect();
        assert_eq!(bars.len(), 1, "one red bar");
        let says = |texts: &[(String, egui::Pos2)]| texts.iter().any(|(t, _)| t.starts_with("slow frame 50: 60 ms"));
        assert!(!says(&overlay_texts(&egui, &mut panels, &mut ctx)));
        // Two bars beside it is near enough.
        let at = egui::pos2(bars[0].x + 4.0, bars[0].y);
        tall_frame(&egui, &mut panels, &mut ctx, vec![egui::Event::PointerMoved(at)]);
        tall_frame(&egui, &mut panels, &mut ctx, vec![button(at.x, at.y, true)]);
        tall_frame(&egui, &mut panels, &mut ctx, vec![button(at.x, at.y, false)]);
        assert!(says(&overlay_texts(&egui, &mut panels, &mut ctx)));
    }

    // The overlay's sections and buttons, each used once: a section opens
    // onto something (an empty game included), a button changes what a
    // person sees. A section or button added without its effect fails.

    /// A window tall enough for every section of the panel at once.
    const TALL: egui::Vec2 = egui::vec2(1280.0, 2400.0);

    /// One frame of the panels in a [`TALL`] window.
    fn tall_frame(egui: &egui::Context, panels: &mut Panels, ctx: &mut Ctx, events: Vec<egui::Event>) {
        // Sections open and close at once: no time passes between frames.
        egui.all_styles_mut(|s| s.animation_time = 0.0);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, TALL)),
            events,
            ..Default::default()
        };
        let mut out = egui.run_ui(input, |ui| panels.show(ui, ctx));
        out.textures_delta.clear();
    }

    /// Every text drawn in a [`TALL`] window, with where it is.
    fn overlay_texts(egui: &egui::Context, panels: &mut Panels, ctx: &mut Ctx) -> Vec<(String, egui::Pos2)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, egui::Pos2)>) {
            match shape {
                egui::Shape::Text(t) => out.push((
                    t.galley.text().to_string(),
                    t.galley.rect.translate(t.pos.to_vec2()).center(),
                )),
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, TALL)),
            ..Default::default()
        };
        egui.all_styles_mut(|s| s.animation_time = 0.0);
        let mut out = egui.run_ui(input, |ui| panels.show(ui, ctx));
        out.textures_delta.clear();
        let mut texts = Vec::new();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        texts
    }

    /// Clicks the text `text` (a button's label, a section's heading).
    fn click_on(egui: &egui::Context, panels: &mut Panels, ctx: &mut Ctx, text: &str) {
        let texts = overlay_texts(egui, panels, ctx);
        let at = texts
            .iter()
            .find(|(t, _)| t == text)
            .unwrap_or_else(|| {
                panic!(
                    "\"{text}\" is drawn: {:?}",
                    texts.iter().map(|t| &t.0).collect::<Vec<_>>()
                )
            })
            .1;
        tall_frame(egui, panels, ctx, vec![egui::Event::PointerMoved(at)]);
        tall_frame(egui, panels, ctx, vec![button(at.x, at.y, true)]);
        tall_frame(egui, panels, ctx, vec![button(at.x, at.y, false)]);
        tall_frame(egui, panels, ctx, vec![]);
    }

    #[derive(Serialize, Deserialize)]
    struct Score {
        red: u32,
    }

    /// A paused game with two entities, the first selected and reflected,
    /// and a reflected resource.
    fn small_scene() -> (egui::Context, Panels, Ctx, Entity) {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(1280.0, 720.0));
        ctx.world.reflect::<Health>();
        ctx.world.reflect::<Transform2D>();
        ctx.world.reflect_resource::<Score>();
        ctx.world.insert_resource(Score { red: 3 });
        let e = ctx.world.spawn((
            Transform2D::at(Vec2::new(300.0, 300.0)),
            Health { current: 1.0, max: 1 },
        ));
        ctx.world.spawn((Transform2D::at(Vec2::new(500.0, 300.0)),));
        ctx.time.pause();
        let egui = egui::Context::default();
        let mut panels = Panels::default();
        frame(&egui, &mut panels, &mut ctx, vec![]);
        panels.select(Some(e), false);
        frame(&egui, &mut panels, &mut ctx, vec![]);
        (egui, panels, ctx, e)
    }

    /// What a person can see change after using a button.
    fn overlay_state(panels: &Panels, ctx: &Ctx) -> String {
        format!(
            "error {:?} selection {:?} picking {} undo {} paused {} camera {:?} world {:?}",
            panels.error,
            panels.selection(),
            panels.picking,
            ctx.editor.can_undo(),
            ctx.time.is_paused(),
            ctx.camera.center(),
            ctx.world.save().unwrap(),
        )
    }

    #[test]
    fn every_section_opens_onto_something_even_in_an_empty_game() {
        let sections = [
            "Hierarchy",
            "Entities",
            "Resources",
            "Systems",
            "GPU passes",
            "Debug drawing",
            #[cfg(any(feature = "physics", feature = "physics3d"))]
            "Collision layers",
        ];
        for game in ["empty", "small"] {
            for section in sections {
                if game == "empty" && section == "Resources" {
                    continue; // shown only for a game with reflected resources
                }
                // Each section from the panels' first frame, so the ones
                // above it are as they start.
                let (egui, mut panels, mut ctx) = if game == "empty" {
                    let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(1280.0, 720.0));
                    ctx.time.pause();
                    (egui::Context::default(), Panels::default(), ctx)
                } else {
                    let (egui, panels, ctx, _) = small_scene();
                    (egui, panels, ctx)
                };
                tall_frame(&egui, &mut panels, &mut ctx, vec![]);
                let texts = |egui: &egui::Context, panels: &mut Panels, ctx: &mut Ctx| -> Vec<String> {
                    overlay_texts(egui, panels, ctx).into_iter().map(|t| t.0).collect()
                };
                let before = texts(&egui, &mut panels, &mut ctx);
                click_on(&egui, &mut panels, &mut ctx, section);
                let after = texts(&egui, &mut panels, &mut ctx);
                // Open or closed, one of the two shows the section's body.
                let (open, closed) = if after.len() > before.len() {
                    (after, before)
                } else {
                    (before, after)
                };
                let body: Vec<&String> = open.iter().filter(|t| !t.is_empty() && !closed.contains(t)).collect();
                assert!(
                    !body.is_empty(),
                    "{game}: {section} opens onto nothing:\n{open:?}\n{closed:?}"
                );
            }
        }
    }

    #[test]
    fn every_button_of_the_overlay_does_what_it_says() {
        type Check = fn(&Panels, &mut Ctx, Entity, usize) -> bool;
        let cases: [(&str, &[&str], Check); 8] = [
            ("Resume", &[], |_, ctx, _, _| !ctx.time.is_paused()),
            ("Pause", &["Resume"], |_, ctx, _, _| ctx.time.is_paused()),
            ("Step", &[], |_, ctx, _, _| ctx.take_pending_steps() == 1),
            ("Undo", &["Despawn"], |_, ctx, _, n| ctx.world.len() == n + 1),
            ("Look at", &[], |_, ctx, _, _| {
                ctx.camera.center() == Vec2::new(300.0, 300.0)
            }),
            ("Despawn", &[], |_, ctx, e, _| !ctx.world.is_alive(e)),
            ("Pick", &[], |p, _, _, _| p.picking),
            // The first component's Remove (the panel lists them in the
            // world's order).
            ("Remove", &[], |_, ctx, e, _| {
                ctx.world.components_of(e).map(<[_]>::len) == Some(1)
            }),
        ];
        for (name, first, check) in cases {
            let (egui, mut panels, mut ctx, e) = small_scene();
            for step in first {
                click_on(&egui, &mut panels, &mut ctx, step);
            }
            let count = ctx.world.len();
            let before = overlay_state(&panels, &ctx);
            click_on(&egui, &mut panels, &mut ctx, name);
            if name != "Step" {
                // A step is waiting for the game's next tick: `check` sees it.
                assert_ne!(before, overlay_state(&panels, &ctx), "{name} did nothing");
            }
            assert!(
                check(&panels, &mut ctx, e, count),
                "{name}: {}",
                overlay_state(&panels, &ctx)
            );
        }
    }
}
