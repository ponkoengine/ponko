//! The character on the page of a graph: moved by the engine itself, by the
//! graph as it is on the page and the values that are tried.

use std::collections::BTreeMap;

use eframe::egui::Ui;
use ponko::anim::{AnimationParameter, CharacterAnimator, GraphValue};
use ponko::skeleton2d::Skeleton;
use serde_json::{Value, json};

use super::file::{self, ANY};
use crate::document::{Document, Entity};
use crate::editor::Editor;
use crate::stage::Stage;
use crate::studio;
use crate::theme::theme;
use crate::turntable::Turntable;

/// What the graph does at the moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Now {
    pub state: String,
    /// How far through its clip it is.
    pub part: f32,
    /// What it comes from, and how much of the new one shows.
    pub from: Option<(String, f32)>,
    /// The transition it came by.
    pub came_by: Option<usize>,
}

impl Now {
    /// How much of `state` is seen.
    pub fn share(&self, state: &str) -> f32 {
        match &self.from {
            Some((_, share)) if self.state == state => share.max(0.25),
            Some((from, share)) if from == state => 1.0 - share,
            None if self.state == state => 1.0,
            _ => 0.0,
        }
    }

    /// Finds the transition of `machine` it is on: the first that leads this
    /// way, once it has begun.
    fn by(mut self, machine: &Value, before: Option<&Self>) -> Self {
        let Some((from, _)) = &self.from else { return self };
        self.came_by = before
            .filter(|b| b.state == self.state && b.from.as_ref().is_some_and(|(f, _)| f == from))
            .and_then(|b| b.came_by)
            .or_else(|| {
                let from_here = |t: &Value| t["from"].as_str().is_none_or(|f| f == from || f == ANY);
                let all = file::list(machine, "transitions").iter();
                all.enumerate()
                    .find(|(_, t)| t["to"] == *self.state && from_here(t))
                    .map(|(i, _)| i)
            });
        self
    }
}

/// What is said to the character next.
#[derive(Debug, Clone, PartialEq)]
pub enum Say {
    Fire(String),
    /// Goes to a state at once.
    Go(String),
}

#[derive(Default)]
pub struct Preview {
    table: Option<Result<Turntable, String>>,
    /// Whose it is, and the graph's file.
    of: (String, String),
    /// The graph that it has, and how often files were loaded again.
    shown: Value,
    drawn: u64,
    /// What was tried: the rest is as the file says.
    pub values: BTreeMap<String, GraphValue>,
    /// What they are in the running game, while it is followed.
    in_game: Option<BTreeMap<String, GraphValue>>,
    pub say: Vec<Say>,
    pub paused: bool,
    pub now: Option<Now>,
    /// Why the graph as it is can't be played; the last good one goes on.
    pub refused: Option<String>,
}

/// The value `value` of a graph begins with.
pub fn start(value: &Value) -> GraphValue {
    match file::kind(value) {
        "float" => GraphValue::Number(value["float"].as_f64().unwrap_or(0.0) as f32),
        kind => GraphValue::Flag(value[kind] == true),
    }
}

impl Preview {
    fn set_table(&self, editor: &Editor, whole: &Value) -> Result<Turntable, String> {
        let gpu = editor.gpu.as_ref().ok_or("There is no graphics card to draw it")?;
        let project = editor.project.as_ref().ok_or("No project is open")?;
        let flat = super::is_flat(whole);
        let mut thing = super::entity(&self.of.1, whole).ok_or("Nobody is chosen")?;
        thing[if flat { "Transform2D" } else { "Transform3D" }] = json!({});
        let stage = Stage::new(gpu, Some(&project.assets_folder()))?;
        let mut doc = Document::new();
        doc.edit("Show", |tx| tx.spawn(Entity::new(thing)));
        let mut camera = studio::camera(!flat, false);
        camera.pitch = -0.2;
        Ok(Turntable {
            stage,
            doc,
            camera,
            map: None,
            away: 1.12,
            framed: false,
        })
    }

    /// Shows the character of graph file `name`, whose text is `whole`, in
    /// all of `ui`. `layer` is the one whose states are to be told.
    ///
    /// # Errors
    /// Says why nobody can be seen.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        editor: &Editor,
        name: &str,
        whole: &Value,
        layer: Option<usize>,
    ) -> Result<(), String> {
        let graph = super::of(whole);
        let flat = super::is_flat(whole);
        let of = (whole["character"].as_str().unwrap_or("").to_string(), name.to_string());
        // A flat one has its graph with all the rest in its file.
        let anew = self.of != of || self.drawn != editor.drawn || flat && self.shown != *graph;
        if anew || self.table.is_none() {
            let camera = self
                .table
                .take()
                .and_then(Result::ok)
                .filter(|t| t.framed && self.of == of);
            let camera = camera.map(|t| t.camera);
            (self.of, self.drawn) = (of, editor.drawn);
            let mut table = self.set_table(editor, whole);
            if let (Ok(table), Some(camera)) = (&mut table, camera) {
                (table.camera, table.framed) = (camera, true);
            }
            self.table = Some(table);
            self.shown = graph.clone();
            self.refused = refused(graph);
        }
        let table = match self.table.as_mut().expect("set just above") {
            Ok(table) => table,
            Err(why) => return Err(why.clone()),
        };
        if self.shown != *graph {
            // Where its boxes are is nothing for the engine.
            let same = without_layout(&self.shown) == without_layout(graph);
            self.shown = graph.clone();
            if !same {
                self.refused = refused(graph).or_else(|| {
                    let done = table.stage.engine().reload_graph(name);
                    done.err().map(|e| e.message().to_string())
                });
            }
        }
        let values: Vec<(String, GraphValue)> = file::list(graph, "parameters")
            .iter()
            .filter(|v| file::kind(v) != "trigger")
            .filter_map(|v| {
                let name = v["name"].as_str()?;
                let values = self.in_game.as_ref().unwrap_or(&self.values);
                Some((name.to_string(), values.get(name).copied().unwrap_or_else(|| start(v))))
            })
            .collect();
        let say = std::mem::take(&mut self.say);
        let layer_name = layer.and_then(|i| graph["layers"][i]["name"].as_str());
        let mut now = None;
        if let Some(id) = table.doc.ids().first() {
            let entity = ponko::prelude::Entity::from_bits(*id);
            let world = table.stage.world();
            if let Some(animator) = world.get_mut::<CharacterAnimator>(entity) {
                for (name, value) in &values {
                    animator.set(name, *value);
                }
                for say in &say {
                    match say {
                        Say::Fire(name) => animator.fire(name),
                        Say::Go(state) => animator.play(state),
                    }
                }
                now = animator.graph_now(layer_name).map(|n| Now {
                    state: n.state.to_string(),
                    part: n.through.rem_euclid(1.0) as f32,
                    from: n.from.map(|(from, share)| (from.to_string(), share)),
                    came_by: None,
                });
            } else if let Some(skeleton) = world.get_mut::<Skeleton>(entity) {
                now = tell_flat(skeleton, &values, &say);
            }
        }
        let before = self.now.take();
        self.now = now.map(|now| now.by(file::machine(graph, layer), before.as_ref()));
        let seconds = if self.paused {
            0.0
        } else {
            ui.input(|i| i.stable_dt).min(0.1)
        };
        let shown = table.ui(ui, theme(ui).field, seconds);
        if let Err(why) = &shown {
            self.table = Some(Err(why.clone()));
        }
        shown
    }

    /// Has the character do what `game`, the one of the running game, does;
    /// or what is tried here.
    pub fn mirror(&mut self, game: Option<&Value>) {
        self.in_game = game.map(|game| {
            let all = game["values"].as_object().into_iter().flatten();
            let all = all.filter_map(|(name, now)| {
                let now = match now {
                    Value::Bool(on) => GraphValue::Flag(*on),
                    now => GraphValue::Number(now.as_f64()? as f32),
                };
                Some((name.clone(), now))
            });
            all.collect()
        });
        let state = game.and_then(|game| game["play"].as_str());
        if let (Some(state), Some(now)) = (state, &self.now)
            && now.state != state
        {
            self.say.push(Say::Go(state.to_string()));
        }
    }

    /// Whether what it shows is still being loaded.
    pub fn is_busy(&self) -> bool {
        matches!(&self.table, Some(Ok(table)) if table.is_busy())
    }

    /// Begins from the start, with nothing tried.
    pub fn start_over(&mut self) {
        self.values.clear();
        self.say.clear();
        // Another drawing: the table is set anew, and seen as before.
        self.drawn = u64::MAX;
    }
}

fn tell_flat(skeleton: &mut Skeleton, values: &[(String, GraphValue)], say: &[Say]) -> Option<Now> {
    let kind = |s: &Skeleton, name: &str| s.parameter_id(name).and_then(|p| Some((p, s.parameter(p)?)));
    for (name, value) in values {
        match (kind(skeleton, name), value) {
            (Some((p, AnimationParameter::Float(_))), GraphValue::Number(v)) => skeleton.set_float(p, *v),
            (Some((p, AnimationParameter::Bool(_))), GraphValue::Flag(v)) => skeleton.set_bool(p, *v),
            _ => {}
        }
    }
    let graph = skeleton.data().graph()?.clone();
    for say in say {
        match say {
            Say::Fire(name) => {
                if let Some((p, AnimationParameter::Trigger(_))) = kind(skeleton, name) {
                    skeleton.set_trigger(p, true);
                }
            }
            Say::Go(state) => {
                if let Some(state) = graph.state(state) {
                    skeleton.crossfade_state(state, file::FADE as f32, 0.0);
                }
            }
        }
    }
    let (_, state, ..) = skeleton.playing().filter(|p| p.0)?;
    Some(Now {
        state: state.to_string(),
        part: skeleton.normalized_time().rem_euclid(1.0),
        ..Now::default()
    })
}

/// Why the engine can't play `graph`, in its words. One without states is
/// only not begun yet.
fn refused(graph: &Value) -> Option<String> {
    if file::list(graph, "states").is_empty() {
        return None;
    }
    let mut graph = graph.clone();
    if graph["format"].is_null() {
        graph["format"] = super::FORMAT.into();
    }
    let read = ponko::anim::GraphFile::from_json(&graph.to_string());
    read.and_then(|file| file.read()).err()
}

fn without_layout(graph: &Value) -> Value {
    let mut graph = graph.clone();
    file::take(&mut graph, "layout");
    for layer in graph
        .get_mut("layers")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        file::take(layer, "layout");
    }
    graph
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arrow_that_is_lit_is_the_one_it_went() {
        let machine = json!({ "transitions": [
            { "from": "walk", "to": "jump" }, { "from": "idle", "to": "jump" }, { "to": "hurt" },
        ] });
        let now = |state: &str, from: &str| {
            let now = Now {
                state: state.into(),
                from: Some((from.into(), 0.4)),
                ..Now::default()
            };
            now.by(&machine, None)
        };
        assert_eq!(now("jump", "idle").came_by, Some(1));
        assert_eq!(now("hurt", "idle").came_by, Some(2));
        assert_eq!(now("jump", "idle").share("idle"), 0.6);
    }
}
