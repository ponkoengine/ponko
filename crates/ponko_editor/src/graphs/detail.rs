//! What is beside the picture of the states: the picked state, transition or
//! layer with all that is set in it, the values to try, and the clips.

use std::hash::{DefaultHasher, Hash, Hasher};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, DragAndDrop, Layout, Popup, PopupCloseBehavior, Pos2, Rect,
    RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use ponko::anim::GraphValue;
use serde_json::{Value, json};

use super::checks::Flaws;
use super::file::{self, ANY};
use super::preview::{Preview, Say, start};
use super::{Cast, DraggedClip, Picked, change, state};
use crate::editor::Editor;
use crate::fields::number::short;
use crate::fields::{field_text, pick, text};
use crate::panels::sections::{hint, note};
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

/// The width of the names of what is set.
const LABEL: f32 = 84.0;

/// What a graph can follow by itself: the word in the file, and for people.
const FOLLOWS: [(&str, &str, &str, &str); 5] = [
    (
        "speed",
        "Its speed",
        "float",
        "How fast it goes over the ground, in meters per second",
    ),
    (
        "forward",
        "Speed forward",
        "float",
        "How fast it goes where it looks; below 0 it goes back",
    ),
    (
        "sideways",
        "Speed sideways",
        "float",
        "How fast it goes to its right; below 0 to its left",
    ),
    (
        "rising",
        "Speed upward",
        "float",
        "How fast it goes up; below 0 it falls",
    ),
    (
        "on_floor",
        "It stands on something",
        "bool",
        "Whether there is ground under it",
    ),
];

/// The page's file and what is known of it.
pub struct Shown<'a> {
    pub name: &'a str,
    pub graph: &'a Value,
    pub flat: bool,
    pub layer: Option<usize>,
    pub cast: Option<&'a Cast>,
    pub flaws: &'a Flaws,
}

impl Shown<'_> {
    fn machine(&self) -> &Value {
        file::machine(self.graph, self.layer)
    }

    /// Changes something in the machine that is shown.
    fn edit(&self, editor: &mut Editor, label: &str, joins: Option<&str>, edit: impl FnOnce(&mut Value)) {
        let joins = joins.map(|joins| {
            let mut key = DefaultHasher::new();
            (self.name, joins).hash(&mut key);
            key.finish()
        });
        let layer = self.layer;
        change(editor, self.name, label, joins, |graph| {
            edit(file::machine_mut(graph, layer))
        });
    }

    /// The names of the values of one kind.
    fn values(&self, kind: &str) -> Vec<String> {
        let all = file::list(self.graph, "parameters")
            .iter()
            .filter(|v| file::kind(v) == kind);
        all.filter_map(|v| Some(v["name"].as_str()?.to_string())).collect()
    }
}

fn row<R>(ui: &mut Ui, name: &str, help: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let t = theme(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S;
        ui.add_space(8.0);
        let (rect, label) = ui.allocate_exact_size(Vec2::new(LABEL, space::ROW), Sense::hover());
        field_text(ui, rect, name, t.text_dim);
        if !help.is_empty() {
            label.on_hover_text(help);
        }
        add(ui)
    })
    .inner
}

/// A number field; what it is changed to.
fn number(ui: &mut Ui, width: f32, now: f64, speed: f64, least: f64, unit: &'static str) -> Option<f64> {
    let mut value = now;
    let field = widgets::drag(&mut value)
        .speed(speed)
        .range(least..=1e5)
        .clamp_existing_to_range(false)
        .custom_formatter(move |x, _| format!("{}{unit}", short((x * 1e3).round() / 1e3)));
    let changed = ui.add_sized(Vec2::new(width, space::ROW), field).changed();
    let value = (value * 1e3).round() / 1e3;
    (changed && value != now).then_some(value)
}

fn tick(ui: &mut Ui, now: bool, words: &str) -> bool {
    let mut on = now;
    let clicked = text::tick(ui, &mut on, false);
    let label = ui.add(egui::Label::new(words).sense(Sense::click()));
    clicked || label.clicked()
}

/// A field that opens a list of names; the one that is picked.
fn choose(ui: &mut Ui, width: f32, now: Option<&str>, none: &str, all: &[String]) -> Option<usize> {
    let head = pick::head(ui, width, now.unwrap_or(none), now.is_none());
    let list = pick::List {
        count: all.len(),
        now: all.iter().position(|name| Some(name.as_str()) == now),
        name: &|i| all[i].clone(),
        about: &|_| String::new(),
        icon: None,
    };
    pick::list(ui, &head, list)
}

/// A name to type; what it is changed to, once that is done.
fn name_field(ui: &mut Ui, id: egui::Id, width: f32, now: &str, focus: bool) -> Option<String> {
    let mut typed = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| now.to_string());
    let edit = egui::TextEdit::singleline(&mut typed)
        .id(id.with("edit"))
        .desired_width(width - 8.0);
    let response = ui.add(edit);
    if focus {
        widgets::go_to(ui, &response, &typed);
    }
    if response.has_focus() {
        ui.data_mut(|d| d.insert_temp(id, typed));
        return None;
    }
    let ended = response.lost_focus();
    ui.data_mut(|d| d.remove::<String>(id));
    let typed = typed.trim().to_string();
    let left = ui.input(|i| i.key_pressed(egui::Key::Escape));
    (ended && !left && !typed.is_empty() && typed != now).then_some(typed)
}

/// Shows what is picked.
pub fn picked(ui: &mut Ui, editor: &mut Editor, shown: &Shown, preview: &mut Preview) {
    match state(editor, shown.name).picked.clone() {
        Picked::States(all) => match all.as_slice() {
            [one] => one_state(ui, editor, shown, preview, one),
            many => {
                let text = format!(
                    "{} states are picked: they move, are copied and deleted together.",
                    many.len()
                );
                hint(ui, &text);
            }
        },
        Picked::Transition(i) => transition(ui, editor, shown, i),
        Picked::Nothing => match shown.layer {
            Some(layer) => one_layer(ui, editor, shown, layer),
            None => nothing(ui, shown),
        },
    }
}

fn nothing(ui: &mut Ui, shown: &Shown) {
    let text = if file::list(shown.machine(), "transitions").is_empty() {
        "Drag a clip onto the picture for a new state. Pull an arrow out of a state's edge to go on to another."
    } else {
        "Click a state or an arrow to change it. Drag a clip onto a state to mix it in."
    };
    hint(ui, text);
}

// A state ---------------------------------------------------------------

fn one_state(ui: &mut Ui, editor: &mut Editor, shown: &Shown, preview: &mut Preview, name: &str) {
    let machine = shown.machine();
    let Some(now) = file::state(machine, name) else { return };
    if let Some(why) = shown.flaws.of_state(name) {
        note(ui, icons::WARNING, theme(ui).warn, why);
        lost(ui, editor, shown, now);
    }
    let focus = std::mem::take(&mut state(editor, shown.name).renaming);
    row(ui, "Name", "What code calls it, too", |ui| {
        let id = egui::Id::unique(("state's name", shown.name, name));
        let wide = ui.available_width() - 8.0;
        if let Some(new) = name_field(ui, id, wide, name, focus) {
            let taken = file::names(&machine["states"]);
            let new = file::fresh(&new, &taken);
            shown.edit(editor, &format!("Rename {name}"), None, |m| {
                file::rename_state(m, name, &new)
            });
            state(editor, shown.name).picked = Picked::States(vec![new]);
        }
    });
    let clips = shown.cast.map(Cast::names).unwrap_or_default();
    let plain: Vec<String> = clips.iter().map(|c| file::plain(c).to_string()).collect();
    if now.get("blend1d").is_some() || now.get("blend2d").is_some() {
        blend(ui, editor, shown, preview, name, now, &plain);
    } else {
        let clip = now["clip"].as_str();
        row(ui, "Plays", "The clip it shows", |ui| {
            let wide = ui.available_width() - 38.0;
            if let Some(i) = choose(ui, wide, clip, "Nothing", &plain) {
                let label = format!("Play {} in {name}", plain[i]);
                shown.edit(editor, &label, None, |m| {
                    if let Some(state) = file::state_mut(m, name) {
                        state["clip"] = plain[i].clone().into();
                        file::take(state, "loop");
                        if !file::loops(&plain[i]) {
                            state["loop"] = false.into();
                        }
                    }
                });
            }
            mix_button(ui, editor, shown, name, &plain);
        });
        if clip.is_some() {
            let on = now["loop"].as_bool().unwrap_or(true);
            row(ui, "", "", |ui| {
                if tick(ui, on, "Again and again") {
                    shown.edit(editor, "Change Repeating", None, |m| {
                        if let Some(state) = file::state_mut(m, name) {
                            state["loop"] = (!on).into();
                        }
                    });
                }
            });
        }
    }
    row(ui, "Speed", "1 is as the clip was made", |ui| {
        let by = now["speed"].as_f64().unwrap_or(1.0);
        if let Some(new) = number(ui, 62.0, by, 0.01, 0.0, "\u{d7}") {
            shown.edit(editor, "Change Speed", Some("speed"), |m| {
                if let Some(state) = file::state_mut(m, name) {
                    state["speed"] = json!(new);
                }
            });
        }
        let mut all = vec!["By no value".to_string()];
        all.extend(shown.values("float"));
        let wide = ui.available_width() - 8.0;
        let now = now["speed_by"].as_str();
        if let Some(i) = choose(ui, wide, now, "By no value", &all) {
            shown.edit(editor, "Change What Speeds It Up", None, |m| {
                let Some(state) = file::state_mut(m, name) else { return };
                file::take(state, "speed_by");
                if i > 0 {
                    state["speed_by"] = all[i].clone().into();
                }
            });
        }
    });
    events(ui, editor, shown, name, now);
    ways(ui, editor, shown, name);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        ui.spacing_mut().item_spacing.x = space::S;
        if widgets::small_button(ui, &format!("{}  Show It", icons::PLAY)).clicked() {
            preview.say.push(Say::Go(name.to_string()));
        }
        if file::initial(machine) != Some(name) {
            let button = widgets::small_button(ui, &format!("{}  Begin with It", icons::FLAG_BANNER));
            if button
                .on_hover_text("The character is in this state at first")
                .clicked()
            {
                begin(editor, shown, name);
            }
        }
    });
}

pub fn begin(editor: &mut Editor, shown: &Shown, name: &str) {
    shown.edit(editor, &format!("Begin with {name}"), None, |m| {
        m["initial"] = name.into()
    });
}

/// Clips that are gone, with the ones likely meant.
fn lost(ui: &mut Ui, editor: &mut Editor, shown: &Shown, now: &Value) {
    let own = file::clips(now);
    let near = shown.flaws.lost.iter().filter(|(clip, _)| own.contains(clip));
    for (clip, near) in near.filter_map(|(clip, near)| Some((clip, near.as_ref()?))) {
        ui.horizontal(|ui| {
            ui.add_space(26.0);
            let button = widgets::small_button(ui, &format!("\"{clip}\" is now \"{near}\""));
            if button
                .on_hover_text("Puts the new name wherever the old one is")
                .clicked()
            {
                change(editor, shown.name, format!("Use {near} for {clip}"), None, |graph| {
                    file::rename_clip(graph, clip, near);
                });
            }
        });
    }
}

fn mix_button(ui: &mut Ui, editor: &mut Editor, shown: &Shown, name: &str, clips: &[String]) {
    let button = widgets::icon_button(ui, icons::PLUS, false, "Mix another clip in, by a value");
    let list = pick::List {
        count: clips.len(),
        now: None,
        name: &|i| clips[i].clone(),
        about: &|_| String::new(),
        icon: None,
    };
    if let Some(i) = pick::list(ui, &button, list) {
        mix(editor, shown, name, &clips[i]);
    }
}

/// Has state `name` mix `clip` with what it plays.
pub fn mix(editor: &mut Editor, shown: &Shown, name: &str, clip: &str) {
    let layer = shown.layer;
    let label = format!("Mix {} into {name}", file::plain(clip));
    change(editor, shown.name, label, None, |graph| {
        file::blend_in(graph, layer, name, clip)
    });
}

/// The clips a state mixes: on a line by one value, or in a field by two.
fn blend(
    ui: &mut Ui,
    editor: &mut Editor,
    shown: &Shown,
    preview: &mut Preview,
    name: &str,
    now: &Value,
    clips: &[String],
) {
    let field = now.get("blend2d").is_some();
    let key = if field { "blend2d" } else { "blend1d" };
    let floats = shown.values("float");
    let axes: &[(&str, &str)] = if field {
        &[("x", "Sideways by"), ("y", "Upward by")]
    } else {
        &[("parameter", "Mixed by")]
    };
    for (axis, title) in axes {
        row(ui, title, "The value that says how much of which clip is seen", |ui| {
            let wide = ui.available_width() - if *axis == "x" { 8.0 } else { 38.0 };
            if let Some(i) = choose(ui, wide, now[key][*axis].as_str(), "No value", &floats) {
                shown.edit(editor, &format!("Mix by {}", floats[i]), None, |m| {
                    if let Some(state) = file::state_mut(m, name) {
                        state[key][*axis] = floats[i].clone().into();
                    }
                });
            }
            if *axis != "x" {
                mix_button(ui, editor, shown, name, clips);
            }
        });
    }
    let places: Vec<(Vec2, String)> = file::list(&now[key], "clips")
        .iter()
        .map(|c| {
            let at = |i: usize| c[i].as_f64().unwrap_or(0.0) as f32;
            if field {
                (vec2(at(0), at(1)), c[2].as_str().unwrap_or("").to_string())
            } else {
                (vec2(at(0), 0.0), c[1].as_str().unwrap_or("").to_string())
            }
        })
        .collect();
    let value_of = |axis: &str| {
        let value = now[key][axis].as_str()?;
        let of = file::list(shown.graph, "parameters")
            .iter()
            .find(|v| v["name"] == value)?;
        match preview.values.get(value).copied().unwrap_or_else(|| start(of)) {
            GraphValue::Number(v) => Some((value.to_string(), v)),
            GraphValue::Flag(_) => None,
        }
    };
    let (x, y) = (value_of(axes[0].0), field.then(|| value_of("y")).flatten());
    let drawn = plane(ui, &places, x.as_ref().map(|v| v.1), field, y.as_ref().map(|v| v.1));
    match drawn {
        Some(Plane::Place(i, at)) => {
            shown.edit(
                editor,
                &format!("Move {}", file::plain(&places[i].1)),
                Some("place"),
                |m| {
                    if let Some(state) = file::state_mut(m, name) {
                        let clip = &mut file::list_mut(&mut state[key], "clips")[i];
                        clip[0] = json!(round(at.x));
                        if field {
                            clip[1] = json!(round(at.y));
                        }
                    }
                },
            );
        }
        Some(Plane::Try(at)) => {
            for (value, at) in [(x, at.x), (y, at.y)] {
                if let Some((value, _)) = value {
                    preview.values.insert(value, GraphValue::Number(at));
                }
            }
        }
        None => {}
    }
    for (i, (at, clip)) in places.iter().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                ui.add_space(8.0);
                let mut new = [None, None];
                let wide = if field { 48.0 } else { 62.0 };
                new[0] = number(ui, wide, f64::from(at.x), 0.02, -1e5, "");
                if field {
                    new[1] = number(ui, wide, f64::from(at.y), 0.02, -1e5, "");
                }
                if new != [None, None] {
                    shown.edit(editor, &format!("Move {}", file::plain(clip)), Some("place"), |m| {
                        let Some(state) = file::state_mut(m, name) else { return };
                        let clip = &mut file::list_mut(&mut state[key], "clips")[i];
                        for (axis, new) in new.iter().enumerate() {
                            if let Some(new) = new {
                                clip[axis] = json!(new);
                            }
                        }
                    });
                }
                let there = shown.cast.is_none_or(|cast| cast.length(clip).is_some());
                let wide = ui.available_width() - 38.0;
                let last = if field { 2 } else { 1 };
                ui.scope(|ui| {
                    if !there {
                        ui.visuals_mut().override_text_color = Some(theme(ui).warn);
                    }
                    if let Some(picked) = choose(ui, wide, Some(file::plain(clip)), "", clips) {
                        shown.edit(editor, "Change Clip", None, |m| {
                            if let Some(state) = file::state_mut(m, name) {
                                file::list_mut(&mut state[key], "clips")[i][last] = clips[picked].clone().into();
                            }
                        });
                    }
                });
                if widgets::icon_button(ui, icons::X, false, "Take it out").clicked() {
                    shown.edit(editor, &format!("Take {} Out", file::plain(clip)), None, |m| {
                        if let Some(state) = file::state_mut(m, name) {
                            file::take_out(state, i);
                        }
                    });
                }
            });
        });
    }
    if places.len() > 1 {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let (text, help) = if field {
                (
                    "Mix by one value",
                    "The clips on a line again, like stand, walk and run by the speed",
                )
            } else {
                (
                    "Mix by two values",
                    "The clips in a field, like the four directions one can walk in",
                )
            };
            if widgets::small_button(ui, text).on_hover_text(help).clicked() {
                let layer = shown.layer;
                change(editor, shown.name, text, None, |graph| {
                    file::turn_blend(graph, layer, name)
                });
            }
        });
    }
}

fn round(at: f32) -> f64 {
    (f64::from(at) * 20.0).round() / 20.0
}

enum Plane {
    /// A clip was dragged there.
    Place(usize, Vec2),
    /// Somebody wants to see what is there.
    Try(Vec2),
}

/// The clips of a blend where their values are, with what is tried between
/// them.
fn plane(ui: &mut Ui, places: &[(Vec2, String)], x: Option<f32>, field: bool, y: Option<f32>) -> Option<Plane> {
    let t = theme(ui);
    let high = if field { 150.0 } else { 46.0 };
    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::hover());
    let rect = Rect::from_min_max(whole.min + vec2(8.0, 2.0), whole.max - vec2(8.0, 2.0));
    let round = CornerRadius::same(space::ROUND);
    ui.painter()
        .rect(rect, round, t.field, Stroke::new(1.0, t.line), StrokeKind::Inside);
    let mut low = Vec2::splat(f32::INFINITY);
    let mut top = Vec2::splat(f32::NEG_INFINITY);
    for (at, _) in places {
        (low, top) = (low.min(*at), top.max(*at));
    }
    if !low.x.is_finite() {
        return None;
    }
    if field {
        // The middle stays the middle.
        let far = low.abs().max(top.abs()).max_elem().max(0.5);
        (low, top) = (Vec2::splat(-far), Vec2::splat(far));
    }
    let span = (top - low).max(Vec2::splat(0.5));
    let room = rect.shrink2(vec2(if field { 26.0 } else { 30.0 }, if field { 20.0 } else { 0.0 }));
    let out = |at: Vec2| {
        let part = (at - low) / span;
        let y = if field {
            room.bottom() - part.y * room.height()
        } else {
            rect.top() + 28.0
        };
        pos2(room.left() + part.x * room.width(), y)
    };
    let back = |at: Pos2| {
        let part = vec2(
            (at.x - room.left()) / room.width(),
            (room.bottom() - at.y) / room.height().max(1.0),
        );
        low + part * span
    };
    let painter = ui.painter_at(rect);
    if field {
        let middle = out(Vec2::ZERO);
        painter.vline(middle.x, rect.y_range(), Stroke::new(1.0, t.line));
        painter.hline(rect.x_range(), middle.y, Stroke::new(1.0, t.line));
        // What is mixed with what: the corners of a triangle.
        let points: Vec<_> = places.iter().map(|(at, _)| ponko::prelude::vec2(at.x, at.y)).collect();
        let mix = ponko::anim::BlendField::new(&points);
        let inside = mix.triangles().iter().flat_map(|&[a, b, c]| [[a, b], [b, c], [a, c]]);
        let mut sides: Vec<[usize; 2]> = inside.chain(mix.edges().iter().copied()).collect();
        sides.iter_mut().for_each(|side| side.sort_unstable());
        sides.sort_unstable();
        sides.dedup();
        for side in sides {
            painter.line_segment(
                side.map(|i| out(places[i].0)),
                Stroke::new(1.0, t.text_dim.gamma_multiply(0.6)),
            );
        }
    } else {
        painter.line_segment([out(low), out(top)], Stroke::new(2.0, t.line));
    }
    let ground = ui.interact(rect, ui.scope_id().with("plane"), Sense::click_and_drag());
    let mut done = None;
    if let Some(at) = ground
        .interact_pointer_pos()
        .filter(|_| ground.dragged() || ground.clicked())
    {
        done = Some(Plane::Try(back(at).clamp(low, top)));
    }
    for (i, (at, clip)) in places.iter().enumerate() {
        let at = out(*at);
        let dot = ui.interact(
            Rect::from_center_size(at, Vec2::splat(18.0)),
            ui.scope_id().with(("dot", i)),
            Sense::drag(),
        );
        if dot.dragged()
            && let Some(to) = dot.interact_pointer_pos()
        {
            done = Some(Plane::Place(i, back(to)));
        }
        let lit = dot.hovered() || dot.dragged();
        if lit {
            ui.ctx().set_cursor_icon(if field {
                CursorIcon::Move
            } else {
                CursorIcon::ResizeHorizontal
            });
        }
        painter.circle(
            at,
            5.0,
            if lit { t.accent } else { t.text_dim },
            Stroke::new(2.0, t.field),
        );
        let font = theme::regular(size::SMALL);
        painter.text(
            at - vec2(0.0, 8.0),
            Align2::CENTER_BOTTOM,
            file::plain(clip),
            font,
            t.text_dim,
        );
    }
    if let Some(x) = x {
        let at = out(vec2(x, y.unwrap_or(0.0)).clamp(low, top));
        painter.circle(at, 4.0, t.ok, Stroke::new(1.5, t.field));
    }
    done
}

fn events(ui: &mut Ui, editor: &mut Editor, shown: &Shown, name: &str, now: &Value) {
    let all = file::list(now, "events");
    for (i, event) in all.iter().enumerate() {
        ui.push_id(("event", i), |ui| {
            row(
                ui,
                if i == 0 { "Tells" } else { "" },
                "What the game hears, and when: a step, a hit",
                |ui| {
                    let part = event["at"].as_f64().unwrap_or(0.0) * 100.0;
                    if let Some(new) = number(ui, 52.0, part, 0.5, 0.0, " %") {
                        shown.edit(editor, "Move Event", Some("event"), |m| {
                            if let Some(state) = file::state_mut(m, name) {
                                file::list_mut(state, "events")[i]["at"] = json!((new / 100.0).min(0.99));
                            }
                        });
                    }
                    let word = event["name"].as_str().unwrap_or("");
                    let id = egui::Id::unique(("event's name", shown.name, name, i));
                    let wide = ui.available_width() - 34.0;
                    if let Some(new) = name_field(ui, id, wide, word, false) {
                        shown.edit(editor, "Rename Event", None, |m| {
                            if let Some(state) = file::state_mut(m, name) {
                                file::list_mut(state, "events")[i]["name"] = new.into();
                            }
                        });
                    }
                    if widgets::icon_button(ui, icons::X, false, "Take it away").clicked() {
                        shown.edit(editor, "Delete Event", None, |m| {
                            if let Some(state) = file::state_mut(m, name) {
                                file::list_mut(state, "events").remove(i);
                                if file::list(state, "events").is_empty() {
                                    file::take(state, "events");
                                }
                            }
                        });
                    }
                },
            );
        });
    }
    row(
        ui,
        if all.is_empty() { "Tells" } else { "" },
        "What the game hears, and when: a step, a hit",
        |ui| {
            if widgets::small_button(ui, &format!("{}  Event", icons::PLUS)).clicked() {
                shown.edit(editor, "Add Event", None, |m| {
                    if let Some(state) = file::state_mut(m, name) {
                        file::list_mut(state, "events").push(json!({ "at": 0.5, "name": "step" }));
                    }
                });
            }
        },
    );
}

/// What leads from state `name` on, in the order it is waited for.
fn ways(ui: &mut Ui, editor: &mut Editor, shown: &Shown, name: &str) {
    let all = file::list(shown.machine(), "transitions");
    let own: Vec<usize> = (0..all.len()).filter(|i| all[*i]["from"] == name).collect();
    if own.is_empty() {
        return;
    }
    let t = theme(ui);
    ui.add_space(space::S);
    for (n, i) in own.iter().enumerate() {
        ui.push_id(("way", i), |ui| {
            row(
                ui,
                if n == 0 { "Goes to" } else { "" },
                "The first whose time has come is taken",
                |ui| {
                    let wide = ui.available_width() - if own.len() > 1 { 36.0 } else { 8.0 };
                    let (rect, response) = ui.allocate_exact_size(vec2(wide, 34.0), Sense::click());
                    let round = CornerRadius::same(space::ROUND);
                    let fill = if response.hovered() { t.hover } else { t.field };
                    ui.painter().rect_filled(rect, round, fill);
                    let to = all[*i]["to"].as_str().unwrap_or("");
                    let color = if shown.flaws.of_transition(*i).is_some() {
                        t.warn
                    } else {
                        t.text_dim
                    };
                    let line = |y: f32| Rect::from_min_size(rect.min + vec2(8.0, y), vec2(wide - 14.0, 16.0));
                    field_text(ui, line(2.0), to, t.text);
                    let when = RichText::new(format!("when {}", file::when(&all[*i])))
                        .size(size::SMALL)
                        .color(color);
                    let when = egui::WidgetText::from(when);
                    let truncate = Some(egui::TextWrapMode::Truncate);
                    let when = when.into_galley(ui, truncate, wide - 14.0, egui::TextStyle::Body);
                    ui.painter().galley(line(17.0).min, when, color);
                    if response.clicked() {
                        state(editor, shown.name).picked = Picked::Transition(*i);
                    }
                    if n > 0 && widgets::icon_button(ui, icons::ARROW_UP, false, "Before the others").clicked() {
                        let other = own[n - 1];
                        shown.edit(editor, "Change the Order", None, |m| {
                            file::list_mut(m, "transitions").swap(*i, other);
                        });
                    }
                },
            );
        });
    }
    ui.add_space(space::S);
}

// A transition ----------------------------------------------------------

fn transition(ui: &mut Ui, editor: &mut Editor, shown: &Shown, i: usize) {
    let machine = shown.machine();
    let all = file::list(machine, "transitions");
    let Some(now) = all.get(i) else { return };
    let edit = |editor: &mut Editor, label: &str, joins: Option<&str>, edit: &mut dyn FnMut(&mut Value)| {
        shown.edit(editor, label, joins, |m| edit(&mut file::list_mut(m, "transitions")[i]));
    };
    if let Some(why) = shown.flaws.of_transition(i) {
        note(ui, icons::WARNING, theme(ui).warn, why);
    }
    let mut states = file::names(&machine["states"]);
    row(ui, "To", "", |ui| {
        let wide = ui.available_width() - 8.0;
        if let Some(at) = choose(ui, wide, now["to"].as_str(), "", &states) {
            edit(editor, "Lead Elsewhere", None, &mut |t| {
                t["to"] = states[at].clone().into()
            });
        }
    });
    states.insert(0, ANY.into());
    row(ui, "From", "", |ui| {
        let wide = ui.available_width() - 8.0;
        if let Some(at) = choose(ui, wide, Some(now["from"].as_str().unwrap_or(ANY)), "", &states) {
            edit(editor, "Lead from Elsewhere", None, &mut |t| {
                file::take(t, "from");
                if at > 0 {
                    t["from"] = states[at].clone().into();
                }
            });
        }
    });
    ui.add_space(space::S);
    let when = file::list(now, "when");
    let values = file::list(shown.graph, "parameters");
    for (n, c) in when.iter().enumerate() {
        ui.push_id(("condition", n), |ui| {
            row(ui, if n == 0 { "When" } else { "and" }, "", |ui| {
                if let Some(new) = condition(ui, c, values) {
                    edit(editor, "Change Condition", Some("condition"), &mut |t| {
                        file::list_mut(t, "when")[n] = new.clone();
                    });
                }
                if widgets::icon_button(ui, icons::X, false, "Don't ask for it").clicked() {
                    edit(editor, "Delete Condition", None, &mut |t| {
                        file::list_mut(t, "when").remove(n);
                        if file::list(t, "when").is_empty() {
                            file::take(t, "when");
                        }
                    });
                }
            });
        });
    }
    let title = if when.is_empty() { "When" } else { "and" };
    row(ui, title, "", |ui| add_condition(ui, editor, shown, i, values));
    let exit = now["exit_time"].as_f64();
    row(ui, if when.is_empty() { "" } else { "and" }, "", |ui| {
        if tick(ui, exit.is_some(), "the clip is through") {
            edit(editor, "Change Waiting", None, &mut |t| {
                if exit.is_some() {
                    file::take(t, "exit_time");
                } else {
                    t["exit_time"] = json!(1.0);
                }
            });
        }
        if let Some(exit) = exit
            && let Some(new) = number(ui, 62.0, exit * 100.0, 0.5, 0.0, " %")
        {
            edit(editor, "Change Waiting", Some("exit"), &mut |t| {
                t["exit_time"] = json!(new / 100.0)
            });
        }
    });
    let fade = now["duration"].as_f64().unwrap_or(0.0);
    row(ui, "Goes over in", "How long one fades into the other", |ui| {
        if let Some(new) = number(ui, 62.0, fade, 0.005, 0.0, " s") {
            edit(editor, "Change Fade", Some("fade"), &mut |t| t["duration"] = json!(new));
        }
        let from = now["offset"].as_f64().unwrap_or(0.0);
        if from > 0.0 {
            let text = format!("into its {:.0} %", from * 100.0);
            ui.label(RichText::new(text).size(size::SMALL).color(theme(ui).text_dim));
        }
    });
    if let Some(bars) = bars(ui, shown, machine, now) {
        edit(editor, bars.label, Some(bars.label), &mut |t| {
            t[bars.key] = json!(bars.to)
        });
    }
}

/// One condition as a sentence of fields.
fn condition(ui: &mut Ui, c: &Value, values: &[Value]) -> Option<Value> {
    let (kind, name, wanted) = file::condition(c)?;
    let names: Vec<String> = values
        .iter()
        .filter_map(|v| Some(v["name"].as_str()?.to_string()))
        .collect();
    let room = ui.available_width() - 34.0;
    let is_number = matches!(kind, "greater" | "less");
    let first = if is_number {
        room - 58.0 - 54.0 - 8.0
    } else {
        room - 76.0 - 4.0
    };
    let mut new = None;
    if let Some(i) = choose(ui, first, Some(name), "", &names) {
        let same = file::kind(&values[i]) == if is_number { "float" } else { kind };
        new = Some(if same {
            let mut c = c.clone();
            for of in c.as_object_mut().into_iter().flat_map(serde_json::Map::values_mut) {
                match of {
                    Value::Array(pair) => pair[0] = names[i].clone().into(),
                    of => *of = names[i].clone().into(),
                }
            }
            c
        } else {
            file::new_condition(&names[i], file::kind(&values[i]))
        });
    }
    match kind {
        "greater" | "less" => {
            let words = ["over", "under"].map(str::to_string);
            let now = usize::from(kind == "less");
            if let Some(i) = choose(ui, 58.0, Some(&words[now]), "", &words) {
                new = Some(json!({ ["greater", "less"][i]: [name, wanted] }));
            }
            if let Some(to) = number(ui, 54.0, wanted.as_f64().unwrap_or(0.0), 0.02, -1e5, "") {
                new = Some(json!({ kind: [name, to] }));
            }
        }
        "bool" => {
            let words = ["is on", "is off"].map(str::to_string);
            let now = usize::from(wanted == false);
            if let Some(i) = choose(ui, 76.0, Some(&words[now]), "", &words) {
                new = Some(json!({ "bool": [name, i == 0] }));
            }
        }
        _ => {
            ui.label(RichText::new("happens").color(theme(ui).text_dim));
            ui.allocate_space(vec2((ui.available_width() - 30.0).max(0.0), 1.0));
        }
    }
    new
}

fn add_condition(ui: &mut Ui, editor: &mut Editor, shown: &Shown, i: usize, values: &[Value]) {
    let button = widgets::small_button(ui, &format!("{}  Condition", icons::PLUS));
    let button = button.on_hover_text("Asks for a value of the graph before it goes on");
    let layer = shown.layer;
    let mut add = |ui: &mut Ui, name: &str, kind: &str| {
        let label = format!("Ask for {name}");
        change(editor, shown.name, label, None, |graph| {
            let name = file::need_value(graph, name, kind);
            let transition = &mut file::list_mut(file::machine_mut(graph, layer), "transitions")[i];
            // Waiting for the clip was only there so that it did something.
            if transition.get("when").is_none() && transition["exit_time"] == 1.0 {
                file::take(transition, "exit_time");
            }
            file::list_mut(transition, "when").push(file::new_condition(&name, kind));
        });
        ui.close();
    };
    Popup::menu(&button).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for value in values {
            let (Some(name), kind) = (value["name"].as_str(), file::kind(value)) else {
                continue;
            };
            if widgets::menu_item(ui, icon_of(kind), name, None, true).clicked() {
                add(ui, name, kind);
            }
        }
        if !values.is_empty() {
            ui.separator();
        }
        for (name, kind, text) in [
            ("jump", "trigger", "New: Something Happens"),
            ("armed", "bool", "New: On or Off"),
            ("speed", "float", "New: A Number"),
        ] {
            if widgets::menu_item(ui, icon_of(kind), text, None, true).clicked() {
                let taken = file::names(&shown.graph["parameters"]);
                add(ui, &file::fresh(name, &taken), kind);
            }
        }
    });
}

fn icon_of(kind: &str) -> &'static str {
    match kind {
        "bool" => icons::CHECK_SQUARE,
        "trigger" => icons::LIGHTNING,
        _ => icons::SLIDERS_HORIZONTAL,
    }
}

struct Bars {
    label: &'static str,
    key: &'static str,
    to: f64,
}

/// The two clips as bars, one fading into the other; what was dragged.
fn bars(ui: &mut Ui, shown: &Shown, machine: &Value, now: &Value) -> Option<Bars> {
    let cast = shown.cast?;
    let long = |name: &Value| {
        let state = file::state(machine, name.as_str()?)?;
        let clips = file::clips(state);
        let long = clips.iter().filter_map(|c| cast.length(c)).fold(0.0, f32::max);
        let speed = state["speed"].as_f64().unwrap_or(1.0) as f32;
        (long > 0.0 && speed > 0.0).then_some(long / speed)
    };
    let to = long(&now["to"])?;
    let from = long(&now["from"]).unwrap_or(1.0);
    let exit = now["exit_time"].as_f64().map(|e| e as f32);
    let fade = now["duration"].as_f64().unwrap_or(0.0) as f32;
    let offset = now["offset"].as_f64().unwrap_or(0.0) as f32;
    let t = theme(ui);
    let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::hover());
    let rect = Rect::from_min_max(whole.min + vec2(8.0, 4.0), whole.max - vec2(8.0, 4.0));
    let at = exit.map_or(from * 0.6, |e| e.min(1.0) * from);
    let total = (from.max(at + fade) + 0.05).max(at + to * 0.8);
    let scale = rect.width() / total;
    let x = |time: f32| rect.left() + time * scale;
    let painter = ui.painter_at(rect);
    let round = CornerRadius::same(space::ROUND);
    painter.rect_filled(rect, round, t.field);
    let bar = |y: f32, from: f32, to: f32| {
        Rect::from_min_max(pos2(x(from), rect.top() + y), pos2(x(to), rect.top() + y + 21.0))
    };
    let (upper, lower) = (bar(4.0, 0.0, from), bar(29.0, at, at + to * (1.0 - offset)));
    painter.rect_filled(upper, round, t.active);
    painter.rect_filled(lower, round, t.active);
    // What is seen of each: all, and less and less.
    let strong = t.accent.gamma_multiply(0.45);
    let slope = |a: Rect, down: bool| {
        let (left, right) = (x(at), x(at + fade));
        let points = if down {
            vec![
                a.left_top(),
                pos2(left, a.top()),
                pos2(right, a.bottom()),
                a.left_bottom(),
            ]
        } else {
            vec![
                pos2(left, a.bottom()),
                pos2(right, a.top()),
                a.right_top(),
                a.right_bottom(),
            ]
        };
        painter.add(egui::Shape::convex_polygon(points, strong, Stroke::NONE));
    };
    slope(upper, true);
    slope(lower, false);
    let font = theme::regular(size::SMALL);
    let title = |r: Rect, name: &Value| {
        let clip = painter.with_clip_rect(r.intersect(rect));
        let name = name.as_str().unwrap_or(ANY);
        clip.text(
            r.left_center() + vec2(7.0, 0.0),
            Align2::LEFT_CENTER,
            name,
            font.clone(),
            t.text,
        );
    };
    title(upper, &now["from"]);
    title(lower.with_min_x(x(at + fade).min(lower.right() - 30.0)), &now["to"]);
    let mut done = None;
    let handle = |name: &'static str, area: Rect, help: &str| {
        let response = ui.interact(area, ui.scope_id().with(name), Sense::drag());
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
            painter.rect_filled(area.shrink2(vec2(area.width() / 2.0 - 1.0, 0.0)), 0.0, t.text);
        }
        let by = response.drag_delta().x / scale;
        let dragged = response.dragged() && by != 0.0;
        response.on_hover_text(help);
        dragged.then_some(by)
    };
    let edge = |time: f32| Rect::from_center_size(pos2(x(time), rect.center().y), vec2(9.0, rect.height()));
    if let Some(exit) = exit
        && let Some(by) = handle("exit", edge(at), "When it begins to go over")
    {
        done = Some(Bars {
            label: "Change Waiting",
            key: "exit_time",
            to: f64::from((exit + by / from).max(0.0)),
        });
    }
    if let Some(by) = handle("fade", edge(at + fade.max(0.02)), "How long it goes over") {
        done = Some(Bars {
            label: "Change Fade",
            key: "duration",
            to: f64::from((fade + by).clamp(0.0, 5.0)),
        });
    }
    let body = lower.with_min_x((x(at + fade) + 8.0).min(lower.right()));
    let response = ui.interact(body, ui.scope_id().with("offset"), Sense::drag());
    if response.dragged() && response.drag_delta().x != 0.0 {
        let by = response.drag_delta().x / scale / to;
        done = Some(Bars {
            label: "Change Where It Begins",
            key: "offset",
            to: f64::from((offset - by).clamp(0.0, 0.95)),
        });
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }
    response.on_hover_text("Drag it to the left to begin further in");
    done
}

// A layer ---------------------------------------------------------------

fn one_layer(ui: &mut Ui, editor: &mut Editor, shown: &Shown, i: usize) {
    let layer = &shown.graph["layers"][i];
    let name = layer["name"].as_str().unwrap_or("").to_string();
    let edit = |editor: &mut Editor, label: &str, joins: Option<&str>, edit: &mut dyn FnMut(&mut Value)| {
        shown.edit(editor, label, joins, |layer| edit(layer));
    };
    hint(
        ui,
        "A layer plays over the rest, on a part of the body: the arms strike while the legs walk.",
    );
    row(ui, "Name", "", |ui| {
        let id = egui::Id::unique(("layer's name", shown.name, i));
        let wide = ui.available_width() - 8.0;
        if let Some(new) = name_field(ui, id, wide, &name, false) {
            edit(editor, "Rename Layer", None, &mut |l| l["name"] = new.clone().into());
        }
    });
    let own: Vec<&str> = file::list(layer, "joints").iter().filter_map(Value::as_str).collect();
    let joints = shown.cast.map_or(&[][..], |cast| &cast.joints);
    row(ui, "Moves", "The joints it is for, each with all below it", |ui| {
        let text = match own.as_slice() {
            [] => "All of it".to_string(),
            all => all.join(", "),
        };
        let wide = ui.available_width() - 8.0;
        let head = pick::head(ui, wide, &text, false);
        Popup::menu(&head)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .width(wide.max(220.0))
            .show(|ui| {
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    if let Some(new) = tree(ui, joints, &own) {
                        edit(editor, "Change What the Layer Moves", None, &mut |l| {
                            l["joints"] = json!(new);
                        });
                    }
                });
            });
    });
    row(ui, "Strength", "How much of it is seen over the rest", |ui| {
        let now = layer["weight"].as_f64().unwrap_or(1.0) * 100.0;
        if let Some(new) = number(ui, 62.0, now, 0.5, 0.0, " %") {
            edit(editor, "Change Strength", Some("weight"), &mut |l| {
                l["weight"] = json!((new / 100.0).min(1.0));
            });
        }
    });
    let adds = layer["additive"] == true;
    row(ui, "", "For a clip that only leans or breathes", |ui| {
        if tick(ui, adds, "On top of what is below") {
            edit(editor, "Change How It Mixes", None, &mut |l| {
                file::take(l, "additive");
                if !adds {
                    l["additive"] = true.into();
                }
            });
        }
    });
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        if widgets::small_button(ui, &format!("{}  Delete Layer", icons::TRASH)).clicked() {
            change(editor, shown.name, format!("Delete Layer {name}"), None, |graph| {
                file::list_mut(graph, "layers").remove(i);
                if file::list(graph, "layers").is_empty() {
                    file::take(graph, "layers");
                }
            });
            state(editor, shown.name).layer = None;
        }
    });
}

/// The skeleton as a tree with ticks; the joints that are ticked then.
fn tree(ui: &mut Ui, joints: &[(String, usize)], own: &[&str]) -> Option<Vec<String>> {
    let t = theme(ui);
    let mut new = None;
    let mut under: Option<usize> = None;
    ui.spacing_mut().item_spacing.y = 0.0;
    for (name, deep) in joints {
        let ticked = own.iter().any(|o| *o == name || file::plain(o) == file::plain(name));
        if under.is_some_and(|at| *deep <= at) {
            under = None;
        }
        let below = under.is_some();
        ui.horizontal(|ui| {
            ui.add_space(4.0 + *deep as f32 * 10.0);
            let mut on = ticked || below;
            let clicked = ui.add_enabled_ui(!below, |ui| text::tick(ui, &mut on, false)).inner;
            let color = if on { t.text } else { t.text_dim };
            let label = egui::Label::new(RichText::new(file::plain(name)).color(color)).sense(Sense::click());
            if clicked || ui.add(label).clicked() && !below {
                let mut all: Vec<String> = own.iter().map(|o| (*o).to_string()).collect();
                if ticked {
                    all.retain(|o| file::plain(o) != file::plain(name));
                } else {
                    all.push(name.clone());
                }
                new = Some(all);
            }
        });
        if ticked && !below {
            under = Some(*deep);
        }
    }
    if joints.is_empty() {
        ui.label(RichText::new("The character has no joints").color(t.text_faint));
    }
    new
}

// The values ------------------------------------------------------------

/// The values of the graph, to try them.
pub fn values(ui: &mut Ui, editor: &mut Editor, shown: &Shown, preview: &mut Preview, game: Option<&Value>) {
    let all = file::list(shown.graph, "parameters");
    let t = theme(ui);
    for value in all {
        let Some(name) = value["name"].as_str() else { continue };
        let kind = file::kind(value);
        ui.push_id(name, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                ui.add_space(4.0);
                let (rect, button) = ui.allocate_exact_size(vec2(LABEL + 8.0, space::ROW), Sense::click());
                if button.hovered() {
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(space::ROUND), t.hover);
                }
                let inside = rect.shrink2(vec2(4.0, 0.0));
                if let Some(from) = value["from"].as_str() {
                    let help = FOLLOWS.iter().find(|f| f.0 == from).map_or("", |f| f.3);
                    let text = format!(
                        "{help}: it follows that by itself in a game. Here it can be tried.\nClick to change it"
                    );
                    button.clone().on_hover_text(text);
                } else {
                    button
                        .clone()
                        .on_hover_text(format!("{}\nClick to change it", code(name, kind)));
                }
                field_text(ui, inside, name, t.text);
                if value["from"].is_string() {
                    let (at, font) = (inside.right_center(), theme::regular(size::SMALL));
                    ui.painter()
                        .text(at, Align2::RIGHT_CENTER, icons::PERSON, font, t.text_faint);
                }
                about_value(editor, shown, &button, value);
                if let Some(now) = game.map(|game| &game["values"][name]) {
                    let text = match now {
                        Value::Number(n) => short((n.as_f64().unwrap_or(0.0) * 100.0).round() / 100.0),
                        Value::Bool(on) => if *on { "on" } else { "off" }.into(),
                        _ => "\u{2013}".into(),
                    };
                    ui.label(RichText::new(text).color(t.ok));
                    return;
                }
                let now = preview.values.get(name).copied().unwrap_or_else(|| start(value));
                match (kind, now) {
                    ("trigger", _) => {
                        let button = widgets::small_button(ui, &format!("{}  Now", icons::LIGHTNING));
                        if button.on_hover_text("It happens").clicked() {
                            preview.say.push(Say::Fire(name.to_string()));
                        }
                    }
                    ("bool", now) => {
                        let on = now == GraphValue::Flag(true);
                        if tick(ui, on, if on { "on" } else { "off" }) {
                            preview.values.insert(name.to_string(), GraphValue::Flag(!on));
                        }
                    }
                    (_, now) => {
                        let mut to = if let GraphValue::Number(v) = now { v } else { 0.0 };
                        let range = &value["range"];
                        let end = |i: usize| range[i].as_f64().map(|v| v as f32);
                        let (low, high) = (end(0).unwrap_or(0.0), end(1).unwrap_or(1.0));
                        ui.spacing_mut().slider_width = (ui.available_width() - 62.0).max(40.0);
                        let slider = egui::Slider::new(&mut to, low..=high.max(low + 1e-3))
                            .show_value(true)
                            .max_decimals(2);
                        if ui.add(slider).changed() {
                            preview.values.insert(name.to_string(), GraphValue::Number(to));
                        }
                    }
                }
            });
        });
    }
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        let button = widgets::small_button(ui, &format!("{}  Value", icons::PLUS));
        let button = button.on_hover_text("Something the game tells the graph, which says what comes next");
        Popup::menu(&button).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut new = None;
            for (name, kind, text) in [
                ("value", "float", "A Number"),
                ("on", "bool", "On or Off"),
                ("happens", "trigger", "Something Happens"),
            ] {
                if widgets::menu_item(ui, icon_of(kind), text, None, true).clicked() {
                    new = Some((name, kind, None));
                }
            }
            if !shown.flat {
                ui.separator();
                for (from, text, kind, _) in FOLLOWS {
                    let there = all.iter().any(|v| v["from"] == from);
                    if !there && widgets::menu_item(ui, icons::PERSON, text, None, true).clicked() {
                        new = Some((from, kind, Some(from)));
                    }
                }
            }
            if let Some((name, kind, from)) = new {
                change(editor, shown.name, "Add Value", None, |graph| {
                    let taken = file::names(&graph["parameters"]);
                    let name = file::need_value(graph, &file::fresh(name, &taken), kind);
                    if let Some(from) = from {
                        follow(graph, &name, Some(from));
                    }
                });
                ui.close();
            }
        });
    });
}

/// Has a value follow something about the character.
fn follow(graph: &mut Value, name: &str, from: Option<&str>) {
    let mut values = file::list_mut(graph, "parameters").iter_mut();
    let Some(value) = values.find(|v| v["name"] == name) else {
        return;
    };
    file::take(value, "from");
    if let Some(from) = from {
        value["from"] = from.into();
        if file::kind(value) == "float" && value.get("range").is_none() {
            value["range"] = match from {
                "speed" => json!([0.0, 6.0]),
                "rising" => json!([-10.0, 10.0]),
                _ => json!([-4.0, 4.0]),
            };
        }
    }
}

/// The line of code that says it.
fn code(name: &str, kind: &str) -> String {
    match kind {
        "trigger" => format!("animator.fire(\"{name}\");"),
        "bool" => format!("animator.set(\"{name}\", true);"),
        _ => format!("animator.set(\"{name}\", 1.0);"),
    }
}

fn about_value(editor: &mut Editor, shown: &Shown, button: &egui::Response, value: &Value) {
    let name = value["name"].as_str().unwrap_or("").to_string();
    let kind = file::kind(value);
    let popup = Popup::menu(button).close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    popup.width(270.0).show(|ui| {
        ui.spacing_mut().item_spacing.y = space::S;
        row(ui, "Name", "", |ui| {
            let id = egui::Id::unique(("value's name", shown.name, &name));
            let wide = ui.available_width() - 8.0;
            if let Some(new) = name_field(ui, id, wide, &name, false) {
                let new = file::fresh(&new, &file::names(&shown.graph["parameters"]));
                change(editor, shown.name, format!("Rename {name}"), None, |graph| {
                    file::rename_value(graph, &name, &new);
                });
                ui.close();
            }
        });
        let set = |editor: &mut Editor, label: &str, key: &str, to: Value| {
            let joins = label.len() as u64;
            change(editor, shown.name, label, Some(joins), |graph| {
                let mut values = file::list_mut(graph, "parameters").iter_mut();
                if let Some(value) = values.find(|v| v["name"] == *name) {
                    value[key] = to;
                }
            });
        };
        if kind != "trigger" && !shown.flat {
            row(ui, "Follows", "What it is by itself, without a line of code", |ui| {
                let fits: Vec<_> = FOLLOWS.iter().filter(|f| f.2 == kind).collect();
                let mut all = vec!["The game's code".to_string()];
                all.extend(fits.iter().map(|f| f.1.to_string()));
                let now = fits.iter().position(|f| value["from"] == f.0).map_or(0, |i| i + 1);
                let wide = ui.available_width() - 8.0;
                if let Some(i) = choose(ui, wide, Some(&all[now]), "", &all) {
                    let from = i.checked_sub(1).map(|i| fits[i].0);
                    change(editor, shown.name, "Change What It Follows", None, |graph| {
                        follow(graph, &name, from)
                    });
                }
            });
        }
        if kind == "float" {
            row(ui, "Slider", "From where to where it goes here", |ui| {
                let range = &value["range"];
                let now = [range[0].as_f64().unwrap_or(0.0), range[1].as_f64().unwrap_or(1.0)];
                for i in 0..2 {
                    ui.push_id(i, |ui| {
                        if let Some(new) = number(ui, 62.0, now[i], 0.05, -1e5, "") {
                            let mut now = now;
                            now[i] = new;
                            set(editor, "Change Slider", "range", json!(now));
                        }
                    });
                }
            });
        }
        if kind != "trigger" {
            row(ui, "Begins as", "What it is until somebody says it", |ui| {
                match start(value) {
                    GraphValue::Number(v) => {
                        if let Some(new) = number(ui, 62.0, f64::from(v), 0.02, -1e5, "") {
                            set(editor, "Change Start", "float", json!(new));
                        }
                    }
                    GraphValue::Flag(on) => {
                        if tick(ui, on, if on { "on" } else { "off" }) {
                            set(editor, "Change Start", "bool", json!(!on));
                        }
                    }
                }
            });
        }
        ui.separator();
        ui.spacing_mut().item_spacing.y = 0.0;
        if value["from"].is_null() && widgets::menu_item(ui, icons::CODE, "Copy the Line of Code", None, true).clicked()
        {
            ui.ctx().copy_text(code(&name, kind));
            ui.close();
        }
        let uses = file::uses(shown.graph, &name);
        let text = match uses {
            0 => "Delete".to_string(),
            1 => "Delete, with 1 Use".to_string(),
            many => format!("Delete, with {many} Uses"),
        };
        if widgets::menu_item(ui, icons::TRASH, &text, None, true).clicked() {
            change(editor, shown.name, format!("Delete {name}"), None, |graph| {
                file::remove_value(graph, &name)
            });
            ui.close();
        }
    });
}

// The clips -------------------------------------------------------------

/// The clips of the character, to drag them into the picture.
pub fn clips(ui: &mut Ui, shown: &Shown, preview: &mut Preview, search: &mut String) {
    let Some(cast) = shown.cast else { return };
    let t = theme(ui);
    if cast.clips.len() > 9 {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let wide = ui.available_width() - 8.0;
            widgets::search(ui, search, "Clips", wide);
        });
        ui.add_space(space::S);
    }
    let words = search.to_lowercase();
    let machines = std::iter::once(shown.graph).chain(file::list(shown.graph, "layers"));
    let used: Vec<String> = machines
        .flat_map(|m| file::list(m, "states"))
        .flat_map(file::clips)
        .collect();
    ui.spacing_mut().item_spacing.y = 0.0;
    for (clip, long) in &cast.clips {
        if !clip.to_lowercase().contains(&words) {
            continue;
        }
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click_and_drag());
        if response.drag_started() {
            DragAndDrop::set_payload(ui.ctx(), DraggedClip(clip.clone()));
        }
        if response.hovered() {
            let inner = rect.shrink2(vec2(4.0, 1.0));
            ui.painter()
                .rect_filled(inner, CornerRadius::same(space::ROUND), t.hover);
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        let is_used = used.iter().any(|u| super::checks::has(std::slice::from_ref(clip), u));
        let color = if is_used { t.text_dim } else { t.text };
        let font = theme::regular(size::ICON);
        let at = rect.left_center() + vec2(18.0, 0.0);
        ui.painter().text(
            at,
            Align2::CENTER_CENTER,
            icons::FILM_STRIP,
            font,
            color_of(is_used, &t),
        );
        let name = Rect::from_min_max(rect.min + vec2(32.0, 0.0), rect.max - vec2(50.0, 0.0));
        field_text(ui, name, file::plain(clip), color);
        let long = format!("{} s", short((f64::from(*long) * 100.0).round() / 100.0));
        let font = theme::regular(size::SMALL);
        ui.painter().text(
            rect.right_center() - vec2(10.0, 0.0),
            Align2::RIGHT_CENTER,
            long,
            font,
            t.text_faint,
        );
        if response.double_clicked() {
            // Whichever state plays it shows it.
            let states = file::list(shown.machine(), "states").iter();
            let state = states.clone().find(|s| {
                file::clips(s)
                    .iter()
                    .any(|c| super::checks::has(std::slice::from_ref(clip), c))
            });
            if let Some(name) = state.and_then(|s| s["name"].as_str()) {
                preview.say.push(Say::Go(name.to_string()));
            }
        }
        response.on_hover_text("Drag it into the picture for a new state, or onto a state to mix it in");
    }
    // What is dragged goes along.
    if let Some(clip) = DragAndDrop::payload::<DraggedClip>(ui.ctx())
        && let Some(at) = ui.ctx().pointer_latest_pos()
    {
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("dragged clip"));
        let painter = ui.ctx().layer_painter(layer);
        let text = format!("{}  {}", icons::FILM_STRIP, file::plain(&clip.0));
        let text = painter.layout_no_wrap(text, theme::regular(size::BODY), t.text);
        let card = Rect::from_min_size(at + vec2(14.0, 8.0), text.size() + vec2(16.0, 8.0));
        painter.rect(
            card,
            CornerRadius::same(space::ROUND),
            t.raised,
            Stroke::new(1.0, t.line),
            StrokeKind::Inside,
        );
        painter.galley(card.min + vec2(8.0, 4.0), text, t.text);
    }
}

fn color_of(used: bool, t: &theme::Theme) -> Color32 {
    if used { t.ok } else { t.text_dim }
}

/// Buttons at the right of a strip.
pub fn at_right(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::right_to_left(Align::Center), add);
}
