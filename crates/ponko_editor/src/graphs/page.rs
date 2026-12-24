//! The page of an animation graph: its states in the middle, and beside
//! them the character that moves by it, what is picked, and the values.

use eframe::egui::{self, CornerRadius, Popup, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use ponko::prelude::{Quat, Vec3};
use serde_json::{Value, json};

use super::canvas::{Act, Canvas};
use super::checks::{self, Flaws};
use super::detail::{self, Shown};
use super::file::{self, ANY};
use super::preview::{Now, Preview, Say};
use super::start::Start;
use super::{Cast, Picked, change, of, state, tidy};
use crate::editor::{Editor, Request};
use crate::editors::{AssetEditor, EditorDef};
use crate::overlay::island;
use crate::panels::sections::{self, Part, body};
use crate::project::AssetKind;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

inventory::submit! {
    EditorDef {
        opens: |kind| matches!(kind, AssetKind::Graph | AssetKind::Skeleton),
        make: |name| Box::new(Page::new(name)),
    }
}

/// Behind the clips in a column of their own, there has to be this much.
const WITH_CLIPS: f32 = 900.0;

struct Page {
    name: String,
    canvas: Canvas,
    preview: Preview,
    start: Start,
    /// Who moves by it, and when that was read.
    cast: Option<((String, u64), Option<Cast>)>,
    /// What is looked for among the clips.
    search: String,
    /// The box to look for a state is open.
    finding: bool,
}

impl Page {
    fn new(name: String) -> Self {
        Self {
            name,
            canvas: Canvas::default(),
            preview: Preview::default(),
            start: Start::default(),
            cast: None,
            search: String::new(),
            finding: false,
        }
    }

    /// Reads the clips of the character again when it or its file changed.
    fn cast(&mut self, editor: &Editor, whole: &Value) -> Option<Cast> {
        let character = if super::is_flat(whole) {
            self.name.clone()
        } else {
            whole["character"].as_str().filter(|c| !c.is_empty())?.to_string()
        };
        let key = (character, editor.project.as_ref().map_or(0, |p| p.revision));
        if self.cast.as_ref().is_none_or(|(of, _)| *of != key) {
            let cast = Cast::of(editor, &key.0);
            self.cast = Some((key, cast));
        }
        self.cast.as_ref().and_then(|(_, cast)| cast.clone())
    }

    fn tools(&mut self, ui: &mut Ui, editor: &mut Editor, whole: &Value, flaws: &Flaws) {
        let graph = of(whole);
        let layer = state(editor, &self.name).layer;
        widgets::toolbar(ui, |ui| {
            if widgets::icon_button(ui, icons::PLUS, false, "New state").clicked() {
                self.act(editor, whole, Act::New(self.canvas.middle()));
            }
            widgets::command_button(ui, editor, "edit.undo", false);
            widgets::command_button(ui, editor, "edit.redo", false);
            ui.separator();
            if !super::is_flat(whole) {
                self.layers(ui, editor, graph, layer);
                ui.separator();
            }
            if widgets::icon_button(ui, icons::FRAME_CORNERS, false, "See all states   F").clicked() {
                self.canvas.framed = false;
            }
            let hint = "Look for a state";
            if widgets::icon_button(ui, icons::MAGNIFYING_GLASS, self.finding, hint).clicked() {
                self.finding = !self.finding;
                self.canvas.search.clear();
            }
            if self.finding {
                let search = widgets::search(ui, &mut self.canvas.search, "State or clip", 140.0);
                if self.canvas.search.is_empty() && !search.has_focus() {
                    search.request_focus();
                }
            }
            if flaws.count() > 0 {
                let many = flaws.count();
                let t = theme(ui);
                let text = RichText::new(format!("{}  {many}", icons::WARNING)).color(t.warn);
                let button = ui.add(egui::Button::new(text).frame_when_inactive(false));
                let help = match many {
                    1 => "Something here isn't right. Click to see it".to_string(),
                    many => format!("{many} things here aren't right. Click to see the first"),
                };
                if button.on_hover_text(help).clicked()
                    && let Some(first) = flaws.first()
                {
                    state(editor, &self.name).picked = first;
                }
            }
            detail::at_right(ui, |ui| self.actions(ui, editor, whole));
        });
    }

    /// Which layer is shown, and a new one.
    fn layers(&self, ui: &mut Ui, editor: &mut Editor, graph: &Value, now: Option<usize>) {
        let names = file::names(&graph["layers"]);
        let title = now.and_then(|i| names.get(i)).map_or("Whole body", String::as_str);
        let button = ui.button(format!("{}  {title}  {}", icons::STACK, icons::CARET_DOWN));
        let button = button.on_hover_text("Layers play over the rest, on a part of the body");
        Popup::menu(&button).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut to = None;
            let icon = |on: bool| if on { icons::CHECK } else { icons::PERSON };
            if widgets::menu_item(ui, icon(now.is_none()), "Whole body", None, true).clicked() {
                to = Some(None);
            }
            for (i, name) in names.iter().enumerate() {
                if widgets::menu_item(ui, icon(now == Some(i)), name, None, true).clicked() {
                    to = Some(Some(i));
                }
            }
            ui.separator();
            if widgets::menu_item(ui, icons::PLUS, "New Layer", None, true).clicked() {
                let joints: Vec<String> = match &self.cast {
                    Some((_, Some(cast))) => cast.joints.iter().map(|(name, _)| name.clone()).collect(),
                    _ => Vec::new(),
                };
                let joints: Vec<&str> = super::ready::upper_body(&joints).into_iter().collect();
                let name = file::fresh("arms", &names);
                change(editor, &self.name, "New Layer", None, |graph| {
                    let nothing = json!({ "name": "nothing" });
                    let layout = json!({ "nothing": [80.0, 120.0] });
                    let layer = json!({ "name": name, "joints": joints, "states": [nothing], "layout": layout });
                    file::list_mut(graph, "layers").push(layer);
                });
                to = Some(Some(names.len()));
            }
            if let Some(to) = to {
                let state = state(editor, &self.name);
                (state.layer, state.picked, state.framing) = (to, Picked::Nothing, true);
                ui.close();
            }
        });
    }

    /// What can be done with the whole graph.
    fn actions(&self, ui: &mut Ui, editor: &mut Editor, whole: &Value) {
        let flat = super::is_flat(whole);
        let dots = widgets::icon_button(ui, icons::DOTS_THREE, false, "What to do with it");
        Popup::menu(&dots).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let item = |ui: &mut Ui, icon, text: &str| {
                let clicked = widgets::menu_item(ui, icon, text, None, true).clicked();
                if clicked {
                    ui.close();
                }
                clicked
            };
            if !flat {
                if item(ui, icons::PERSON, "Show Another Character") {
                    change(editor, &self.name, "Show Another Character", None, |graph| {
                        file::take(graph, "character");
                    });
                }
                if item(ui, icons::CODE, "Copy the Code to Use It") {
                    let character = whole["character"].as_str().unwrap_or("models/hero.glb");
                    ui.ctx().copy_text(format!(
                        "ctx.gfx.load_character(\"{character}\").with_graph(\"{}\")",
                        self.name
                    ));
                }
            }
            if item(ui, icons::ARROW_COUNTER_CLOCKWISE, "Start from Another Arrangement") {
                change(editor, &self.name, "Start from Another Arrangement", None, |graph| {
                    for key in ["layers", "transitions", "parameters", "initial", "layout"] {
                        file::take(graph, key);
                    }
                    graph["states"] = json!([]);
                });
                state(editor, &self.name).layer = None;
            }
            if item(ui, icons::FOLDER_OPEN, "Show in Files") {
                editor.show_in_files = Some(self.name.clone());
                editor.request(Request::Panel("files"));
            }
        });
        if editor.level().is_some() && super::entity(&self.name, whole).is_some() {
            let hint = "The character, moved by this graph. Dragging the file into the view does the same";
            if widgets::small_button(ui, &format!("{}  Put into the Level", icons::PLUS))
                .on_hover_text(hint)
                .clicked()
            {
                super::put_into_level(editor, &self.name);
            }
        }
    }

    /// Makes a change of what was done in the picture.
    fn act(&mut self, editor: &mut Editor, whole: &Value, act: Act) {
        let layer = state(editor, &self.name).layer;
        let machine = file::machine(of(whole), layer);
        let name = self.name.clone();
        match act {
            Act::Moved(moved) => {
                let label = match moved.as_slice() {
                    [(one, _)] => format!("Move {one}"),
                    many => format!("Move {} States", many.len()),
                };
                change(editor, &name, label, None, |graph| {
                    let machine = file::machine_mut(graph, layer);
                    moved.iter().for_each(|(state, at)| file::place(machine, state, *at));
                });
            }
            Act::Connect(from, to) => {
                let label = format!("Go from {from} to {to}");
                let from = Some(from.as_str()).filter(|from| *from != ANY);
                let new = change(editor, &name, label, None, |graph| {
                    file::add_transition(file::machine_mut(graph, layer), from, &to)
                });
                if let Some(new) = new {
                    state(editor, &name).picked = Picked::Transition(new);
                }
            }
            Act::Clip(clip, Some(onto), _) => {
                let label = format!("Mix {} into {onto}", file::plain(&clip));
                change(editor, &name, label, None, |graph| {
                    let alone =
                        file::state(file::machine(graph, layer), &onto).is_some_and(|s| file::clips(s).is_empty());
                    if let (true, Some(state)) = (alone, file::state_mut(file::machine_mut(graph, layer), &onto)) {
                        state["clip"] = file::plain(&clip).into();
                        if !file::loops(&clip) {
                            state["loop"] = false.into();
                        }
                    } else {
                        file::blend_in(graph, layer, &onto, &clip);
                    }
                });
                state(editor, &name).picked = Picked::States(vec![onto]);
            }
            Act::Clip(clip, None, at) => {
                let label = format!("Add {}", file::plain(&clip));
                let new = change(editor, &name, label, None, |graph| {
                    file::add_state(file::machine_mut(graph, layer), Some(&clip), at)
                });
                if let Some(new) = new {
                    state(editor, &name).picked = Picked::States(vec![new.clone()]);
                    self.preview.say.push(Say::Go(new));
                }
            }
            Act::New(at) => {
                let new = change(editor, &name, "New State", None, |graph| {
                    file::add_state(file::machine_mut(graph, layer), None, at)
                });
                if let Some(new) = new {
                    let state = state(editor, &name);
                    (state.picked, state.renaming) = (Picked::States(vec![new]), true);
                }
            }
            Act::Paste(at) => super::paste(editor, &name, Some(at)),
            Act::Try(name) => self.preview.say.push(Say::Go(name)),
            Act::Run(command) => {
                super::run(editor, command);
            }
            Act::Begin(first) => {
                if file::state(machine, &first).is_some() {
                    change(editor, &name, format!("Begin with {first}"), None, |graph| {
                        file::machine_mut(graph, layer)["initial"] = first.into();
                    });
                }
            }
        }
    }

    /// The character, with what stops and starts it over it.
    fn character(&mut self, ui: &mut Ui, editor: &Editor, whole: &Value, layer: Option<usize>, game: bool) {
        let t = theme(ui);
        let rect = ui.available_rect_before_wrap();
        ui.painter().rect_filled(rect, 0.0, t.field);
        if let Err(why) = self.preview.ui(ui, editor, &self.name, whole, layer) {
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                widgets::empty(ui, icons::WARNING, "The character can't be shown", &why, |_| {});
            });
            return;
        }
        let at = Rect::from_min_size(rect.left_bottom() + vec2(6.0, -38.0), vec2(70.0, 32.0));
        island(ui, at, false, |ui| {
            let (icon, hint) = if self.preview.paused {
                (icons::PLAY, "Go on")
            } else {
                (icons::PAUSE, "Hold it")
            };
            if widgets::icon_button(ui, icon, false, hint).clicked() {
                self.preview.paused = !self.preview.paused;
            }
            let hint = "From the start, with the values as the game begins";
            if widgets::icon_button(ui, icons::ARROW_COUNTER_CLOCKWISE, false, hint).clicked() {
                self.preview.start_over();
            }
        });
        let text = match (&self.preview.now, game) {
            (_, true) => "In the game".to_string(),
            (Some(now), _) => match &now.from {
                Some((from, _)) => format!("{from}  \u{2192}  {}", now.state),
                None => now.state.clone(),
            },
            _ => return,
        };
        let at = Rect::from_min_max(
            pos2(rect.left() + 84.0, rect.bottom() - 38.0),
            rect.max - vec2(6.0, 6.0),
        );
        island(ui, at, true, |ui| {
            ui.add_space(space::XS);
            let color = if game { t.ok } else { t.text };
            ui.label(RichText::new(text).size(size::SMALL).color(color));
            ui.add_space(space::XS);
        });
    }

    /// The parts beside the picture.
    fn side(&mut self, ui: &mut Ui, editor: &mut Editor, shown: &Shown, clips: bool, game: Option<&Value>) {
        let mut open = std::mem::take(&mut editor.workspace.fields.open);
        let picked = state(editor, shown.name).picked.clone();
        let title = match &picked {
            Picked::States(all) if all.len() == 1 => "State",
            Picked::States(_) => "States",
            Picked::Transition(_) => "Transition",
            Picked::Nothing if shown.layer.is_some() => "Layer",
            Picked::Nothing => "Graph",
        };
        let part = |key, icon, title, open| Part {
            key,
            icon,
            title,
            about: "",
            reset: None,
            open,
        };
        let icon = match &picked {
            Picked::Transition(_) => icons::ARROW_RIGHT,
            Picked::Nothing if shown.layer.is_some() => icons::STACK,
            _ => icons::GRAPH,
        };
        if sections::head(ui, &mut open, &part("graph/picked", icon, title, true)).open {
            body(ui, |ui| detail::picked(ui, editor, shown, &mut self.preview));
        }
        let title = if game.is_some() { "Values in the Game" } else { "Try It" };
        if sections::head(
            ui,
            &mut open,
            &part("graph/values", icons::SLIDERS_HORIZONTAL, title, true),
        )
        .open
        {
            body(ui, |ui| detail::values(ui, editor, shown, &mut self.preview, game));
        }
        if clips && sections::head(ui, &mut open, &part("graph/clips", icons::FILM_STRIP, "Clips", true)).open {
            body(ui, |ui| detail::clips(ui, shown, &mut self.preview, &mut self.search));
        }
        editor.workspace.fields.open = open;
    }
}

/// The animator of the character of the running game that is looked at, if
/// it moves by graph `name`, with all the values of `graph`.
fn in_game(editor: &Editor, name: &str, graph: &Value) -> Option<Value> {
    if !editor.running.shown || !editor.running.is_live() {
        return None;
    }
    let all = &editor.running.values;
    let animator = all.get("CharacterAnimator").filter(|a| a["graph"] == name)?;
    let mut animator = animator.clone();
    let Some(character) = all.get("Character3D") else {
        return Some(animator);
    };
    // The game doesn't tell those that follow how it moves: they are what
    // its body does.
    let three = |v: &Value| Vec3::from_array(std::array::from_fn(|i| v[i].as_f64().unwrap_or(0.0) as f32));
    let velocity = three(&character["velocity"]);
    let turn = all.get("Transform3D").map(|at| &at["rotation"]);
    let w = turn.and_then(|turn| turn[3].as_f64()).unwrap_or(1.0) as f32;
    let facing = Quat::from_vec4(turn.map_or(Vec3::ZERO, three).extend(w));
    let along = |axis: Vec3| velocity.dot((facing * axis).with_y(0.0).normalize_or_zero());
    for value in file::list(graph, "parameters") {
        let Some(name) = value["name"]
            .as_str()
            .filter(|name| animator["values"][*name].is_null())
        else {
            continue;
        };
        let now = match value["from"].as_str() {
            Some("speed") => velocity.with_y(0.0).length().into(),
            Some("forward") => along(Vec3::Z).into(),
            Some("sideways") => along(Vec3::NEG_X).into(),
            Some("rising") => velocity.y.into(),
            Some("on_floor") => character["grounded"].clone(),
            _ => continue,
        };
        animator["values"][name] = now;
    }
    Some(animator)
}

impl AssetEditor for Page {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let whole = match editor.sheet(&self.name) {
            Ok(sheet) => match &sheet.broken {
                Some(why) => Err(why.clone()),
                None => Ok(sheet.value().clone()),
            },
            Err(why) => Err(why),
        };
        let whole = match whole {
            Ok(whole) => whole,
            Err(why) => {
                widgets::empty(ui, icons::WARNING, "This graph can't be read", &why, |ui| {
                    if widgets::button(ui, icons::APP_WINDOW, "Open It as Text").clicked() {
                        crate::files::open_outside(editor, &format!("assets/{}", self.name));
                    }
                });
                return;
            }
        };
        let graph = of(&whole);
        if let Some(other) = graph.as_str() {
            let text = "The skeleton's graph is in a file of its own.";
            widgets::empty(ui, icons::GRAPH, other, text, |ui| {
                if widgets::main_button(ui, icons::GRAPH, "Open It").clicked() {
                    editor.request(Request::Open(other.to_string()));
                }
            });
            return;
        }
        tidy(editor, &self.name, graph);
        let cast = self.cast(editor, &whole);
        let flat = super::is_flat(&whole);
        ui.spacing_mut().item_spacing.y = 0.0;
        let nobody = !flat && whole["character"].as_str().is_none_or(str::is_empty);
        if nobody || file::list(graph, "states").is_empty() {
            if editor.sheet(&self.name).is_ok_and(|s| s.undo_label().is_some()) {
                widgets::toolbar(ui, |ui| {
                    widgets::command_button(ui, editor, "edit.undo", false);
                    widgets::command_button(ui, editor, "edit.redo", false);
                });
            }
            self.start
                .ui(ui, editor, &self.name, &whole, cast.as_ref().filter(|_| !nobody));
            return;
        }
        let layer = state(editor, &self.name).layer;
        let machine = file::machine(graph, layer);
        let names = cast.as_ref().map(Cast::names);
        let flaws = checks::of(machine, names.as_deref(), layer.is_none());
        self.tools(ui, editor, &whole, &flaws);
        let layer = state(editor, &self.name)
            .layer
            .filter(|i| *i < file::list(graph, "layers").len());
        let machine = file::machine(graph, layer);
        let game = in_game(editor, &self.name, graph);
        self.preview.mirror(game.as_ref().filter(|_| layer.is_none()));
        let game_now = game.as_ref().filter(|_| layer.is_none()).map(|game| Now {
            state: game["play"].as_str().unwrap_or("").to_string(),
            ..Now::default()
        });
        let shown = Shown {
            name: &self.name.clone(),
            graph,
            flat,
            layer,
            cast: cast.as_ref(),
            flaws: &flaws,
        };
        let t = theme(ui);
        let room = ui.available_size();
        let frame = egui::Frame::new().fill(t.panel);
        let id = egui::Id::unique(("graph", &self.name));
        let beside = room.x > 560.0;
        let own_clips = room.x > WITH_CLIPS;
        let panel = if beside {
            let wide = (room.x * 0.34).clamp(270.0, 340.0);
            egui::Panel::right(id)
                .default_size(wide)
                .size_range(250.0..=room.x - 220.0)
        } else {
            let high = room.y * 0.55;
            egui::Panel::bottom(id)
                .default_size(high)
                .size_range(90.0..=(room.y - 110.0).max(95.0))
        };
        panel.resizable(true).frame(frame).show(ui, |ui| {
            let room = ui.available_size();
            let picture = if beside {
                egui::Panel::top(id.with("character")).default_size((room.y * 0.36).clamp(120.0, 260.0))
            } else {
                egui::Panel::left(id.with("character")).default_size((room.x * 0.36).clamp(110.0, 200.0))
            };
            picture.resizable(true).frame(egui::Frame::new()).show(ui, |ui| {
                self.character(ui, editor, &whole, layer, game.is_some());
            });
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                self.side(ui, editor, &shown, !own_clips, game.as_ref());
                ui.add_space(space::XL);
            });
        });
        if own_clips {
            let panel = egui::Panel::left(id.with("clips"))
                .default_size(180.0)
                .size_range(130.0..=320.0);
            panel.resizable(true).frame(frame).show(ui, |ui| {
                ui.add_space(space::S);
                let head = RichText::new("Clips").font(theme::medium(size::BODY)).color(t.text);
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.set_min_height(space::ROW);
                    ui.label(head);
                });
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    detail::clips(ui, &shown, &mut self.preview, &mut self.search);
                });
            });
        }
        if std::mem::take(&mut state(editor, &self.name).framing) {
            self.canvas.framed = false;
        }
        let mut picked = state(editor, &self.name).picked.clone();
        let whole_view = ui.available_rect_before_wrap();
        let now = game_now.as_ref().or(self.preview.now.as_ref());
        let acts = self.canvas.ui(ui, machine, &mut picked, &flaws, now);
        state(editor, &self.name).picked = picked;
        if let Some(why) = &self.preview.refused {
            refused(ui, whole_view, why);
        }
        for act in acts {
            self.act(editor, &whole, act);
        }
        // The rest of the editor asks whether something still loads.
        editor.page_loads |= self.preview.is_busy();
    }
}

/// Says over the picture why the graph as it is isn't what moves the
/// character.
fn refused(ui: &Ui, rect: Rect, why: &str) {
    let t = theme(ui);
    let painter = ui.painter_at(rect);
    let text = format!(
        "{}  The character goes on with the graph as it was: {why}",
        icons::WARNING
    );
    let text = painter.layout(text, theme::regular(size::SMALL), t.warn, rect.width() - 44.0);
    let at = rect.left_top() + vec2(12.0, 12.0);
    let card = Rect::from_min_size(at, text.size() + vec2(20.0, 12.0));
    let round = CornerRadius::same(space::ROUND);
    painter.rect(card, round, t.raised, Stroke::new(1.0, t.warn), StrokeKind::Inside);
    painter.galley(card.min + vec2(10.0, 6.0), text, t.warn);
    ui.interact(card, ui.scope_id().with("refused"), Sense::hover());
}
