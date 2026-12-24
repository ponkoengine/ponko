//! What the editor knows of the running game and changes in it: the things
//! that are in it now, the one that is looked at, the numbers that are
//! watched, and every value changed by hand, until it is kept in a file or
//! let go. How it looks is in `panels/live.rs`.
//!
//! The game answers `live.look` ten times a second with only what is in
//! sight, and only while a panel shows it.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use serde_json::{Map, Value, json};

use crate::components::{self, Edit};
use crate::document::{Document, Entity, Id, words};
use crate::editor::{Editor, Request};
use crate::level::Level;
use crate::log::Level as Weight;
use crate::many::{self, Began, How};
use crate::maps;
use crate::overrides;
use crate::stage::maps::as_tile;

/// How long what somebody set stands against what the game says.
const MINE: Duration = Duration::from_millis(300);
/// How much of the past a graph shows.
pub const PAST: Duration = Duration::from_secs(10);

/// Where something in the game is from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Origin {
    /// The level it was loaded with, where it has the same id.
    pub level: Option<String>,
    /// The prefab, and what that calls this part of it.
    pub prefab: Option<(String, Option<String>)>,
}

impl Origin {
    fn read(from: &Value) -> Self {
        let text = |key: &str| from[key].as_str().map(str::to_string);
        Self {
            level: text("level"),
            prefab: text("prefab").map(|file| (file, text("part"))),
        }
    }

    /// The files a value can be kept in, the best one first.
    pub fn homes(&self) -> Vec<Home> {
        let mut homes = Vec::new();
        // A part belongs to its prefab: the level has only the whole.
        let part = self.prefab.as_ref().is_some_and(|(_, part)| part.is_some());
        if let Some(level) = self.level.clone().filter(|_| !part) {
            homes.push(Home::Level(level));
        }
        if let Some((file, part)) = self.prefab.clone() {
            homes.push(Home::Prefab(file, part));
        }
        homes
    }
}

/// A file a value can be kept in.
#[derive(Debug, Clone, PartialEq)]
pub enum Home {
    Level(String),
    Prefab(String, Option<String>),
}

impl Home {
    pub fn title(&self) -> String {
        match self {
            Self::Level(_) => "the level".into(),
            Self::Prefab(file, _) => overrides::title(file),
        }
    }
}

/// A value that somebody changed in the running game.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub entity: Id,
    /// What the entity is called.
    pub who: String,
    pub component: String,
    /// Where in it, as [`many::get`] reads it.
    pub path: String,
    pub before: Value,
    pub after: Value,
    pub from: Origin,
}

impl Change {
    fn is_at(&self, entity: Id, component: &str, path: &str) -> bool {
        self.entity == entity && self.component == component && self.path == path
    }

    /// "Speed", or what the component is called if it is only a value.
    pub fn what(&self) -> String {
        let named = self.path.split('.').rfind(|part| part.parse::<usize>().is_err());
        match named.filter(|name| !name.is_empty()) {
            Some(name) => words(&many::name(name)),
            None => crate::about::title(&self.component),
        }
    }
}

/// A number that is drawn over time.
pub struct Watch {
    pub entity: Id,
    pub component: String,
    pub path: String,
    pub label: String,
    /// When, and what it was.
    pub values: VecDeque<(Instant, f64)>,
}

/// The changes that weren't kept when the game ended, each with its tick.
pub type Left = Vec<(Change, bool)>;

#[derive(Default)]
pub struct Running {
    /// The Hierarchy and the Inspector show the game, not the level.
    pub shown: bool,
    /// It was clicked there last: keys for what is selected in the level
    /// aren't meant.
    pub keys: bool,
    /// Whose game, of several.
    pub player: usize,
    /// What the game said last, and when; it stays after the end.
    pub now: Value,
    heard: Option<Instant>,
    /// The rows in sight: which is the first, how many, what is open.
    pub first: usize,
    pub count: usize,
    pub open: Vec<Value>,
    pub search: String,
    pub entity: Option<Id>,
    /// What is searched for among its fields.
    pub fields: String,
    /// Where that entity is in the game's window, as `live.look` says it.
    pub corners: Vec<Option<[f32; 2]>>,
    /// The components of that entity, with what is being changed.
    pub values: Map<String, Value>,
    /// What somebody just set: component, path, and when.
    mine: Option<(String, String, Instant)>,
    /// The next click in the game picks.
    pub picking: bool,
    /// How often something was picked in each player's game.
    picks: HashMap<usize, u64>,
    pub changes: Vec<Change>,
    pub left: Option<Left>,
    pub watches: Vec<Watch>,
    /// The systems with their times, slowest first.
    pub systems: Vec<(String, f64)>,
    pub frames: VecDeque<(Instant, f64)>,
    pub views: Vec<&'static str>,
    /// Changes in the level don't go into the game.
    pub apart: bool,
    /// The levels as the game has them: when it started, and now.
    began: Levels,
    sent: Levels,
    loads: u64,
    /// What of the tile maps the game has, by when it was painted.
    painted: u64,
    /// The levels' changes seen so far.
    seen: HashMap<String, u64>,
    selected: Option<(String, Vec<Id>)>,
}

type Levels = HashMap<String, HashMap<Id, Arc<Entity>>>;

/// What the worker of a game asks it for, over and over.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sight {
    /// The parameters of `live.look`.
    pub look: Value,
    /// Ask for the times of the systems too.
    pub times: bool,
}

impl Running {
    /// Whether the game still runs and answers.
    pub fn is_live(&self) -> bool {
        self.heard.is_some()
    }

    /// Why what is changed here may not last, or isn't allowed.
    pub fn network(&self) -> Option<&str> {
        self.now["network"].as_str()
    }

    /// The entity looked at, as the game said it last.
    pub fn looked(&self) -> Option<&Value> {
        let entity = &self.now["entity"];
        (entity["id"].as_u64() == self.entity && self.entity.is_some()).then_some(entity)
    }

    pub fn origin(&self) -> Origin {
        self.looked().map_or_else(Origin::default, |e| Origin::read(&e["from"]))
    }

    pub fn look_at(&mut self, entity: Option<Id>) {
        if self.entity != entity {
            self.entity = entity;
            self.values.clear();
            self.mine = None;
        }
    }

    pub fn toggle_open(&mut self, what: &Value) {
        match self.open.iter().position(|open| open == what) {
            Some(at) => drop(self.open.remove(at)),
            None => self.open.push(what.clone()),
        }
    }

    fn sight(&self) -> Sight {
        let mut look = json!({});
        if self.shown {
            look["rows"] = json!({
                "first": self.first,
                "count": self.count.max(40),
                "open": self.open,
                "search": self.search,
            });
            look["entity"] = json!(self.entity);
        }
        look["pick"] = json!(self.picking);
        let watch = |w: &Watch| json!([w.entity, w.component, game_path(&w.path)]);
        look["watch"] = self.watches.iter().map(watch).collect();
        Sight {
            look,
            times: self.shown && self.entity.is_none(),
        }
    }

    /// Takes what the game said.
    fn take(&mut self, answer: Value, held: bool) -> Option<Value> {
        let now = Instant::now();
        self.heard = Some(now);
        if let Some(fps) = answer["fps"].as_f64() {
            self.frames.push_back((now, fps));
        }
        forget_past(&mut self.frames, now);
        for (watch, value) in self
            .watches
            .iter_mut()
            .zip(answer["watched"].as_array().into_iter().flatten())
        {
            if let Some(value) = value.as_f64() {
                watch.values.push_back((now, value));
            }
            forget_past(&mut watch.values, now);
        }
        let mut again = None;
        let entity = &answer["entity"];
        self.corners = serde_json::from_value(entity["corners"].clone()).unwrap_or_default();
        if entity["id"].as_u64() == self.entity && entity["alive"] == true {
            let mut values = entity["components"].as_object().cloned().unwrap_or_default();
            if let Some((component, path, since)) = &self.mine {
                if held || since.elapsed() < MINE {
                    // It is theirs until they let go, whatever the game does
                    // to it meanwhile.
                    let mine = self.values.get(component).and_then(|v| many::get(v, path)).cloned();
                    let slot = values.get_mut(component).and_then(|v| many::slot(v, path));
                    if let (Some(mine), Some(slot)) = (mine, slot)
                        && crate::fields::differs(&mine, slot)
                    {
                        again = Some(set(self.entity.unwrap_or_default(), component, path, &mine));
                        *slot = mine;
                    }
                } else {
                    self.mine = None;
                }
            }
            self.values = values;
        }
        self.now = answer;
        again
    }

    /// Notes what was changed of `component`, which was `before`; the calls
    /// that tell the game.
    pub fn changed(&mut self, component: &str, before: &Value, after: &Value) -> Vec<Value> {
        let Some(entity) = self.entity else { return Vec::new() };
        let mut paths = Vec::new();
        differences(before, after, &mut String::new(), &mut paths);
        let who = self
            .looked()
            .and_then(|e| e["name"].as_str())
            .unwrap_or("Entity")
            .to_string();
        let from = self.origin();
        let mut calls = Vec::new();
        for path in paths {
            let at = |value: &Value| many::get(value, &path).cloned().unwrap_or(Value::Null);
            let (was, is) = (at(before), at(after));
            calls.push(set(entity, component, &path, &is));
            self.mine = Some((component.to_string(), path.clone(), Instant::now()));
            match self.changes.iter().position(|c| c.is_at(entity, component, &path)) {
                Some(i) if !crate::fields::differs(&self.changes[i].before, &is) => {
                    self.changes.remove(i);
                }
                Some(i) => self.changes[i].after = is,
                None => self.changes.push(Change {
                    entity,
                    who: who.clone(),
                    component: component.to_string(),
                    path,
                    before: was,
                    after: is,
                    from: from.clone(),
                }),
            }
        }
        if !calls.is_empty() {
            self.values.insert(component.to_string(), after.clone());
        }
        calls
    }

    /// What `component` was before somebody changed it, for the marks.
    pub fn base(&self, component: &str) -> Option<Value> {
        let mut base = self.values.get(component)?.clone();
        for change in &self.changes {
            if Some(change.entity) == self.entity
                && change.component == component
                && let Some(slot) = many::slot(&mut base, &change.path)
            {
                slot.clone_from(&change.before);
            }
        }
        Some(base)
    }

    /// Draws `path` of a component of the entity, each number of it.
    pub fn watch(&mut self, component: &str, path: &str) {
        let (Some(entity), Some(value)) = (self.entity, self.values.get(component)) else {
            return;
        };
        let who = self
            .looked()
            .and_then(|e| e["name"].as_str())
            .unwrap_or("Entity")
            .to_string();
        let mut paths = Vec::new();
        numbers(many::get(value, path).unwrap_or(&Value::Null), path, &mut paths);
        for path in paths.into_iter().take(4) {
            if (self.watches.iter()).any(|w| w.entity == entity && w.component == component && w.path == path) {
                continue;
            }
            let mut parts: Vec<String> = path.split('.').filter(|p| !p.is_empty()).map(words).collect();
            if let Some(last) = parts.last_mut()
                && let Ok(n) = last.parse::<usize>()
                && let Some(axis) = ["X", "Y", "Z", "W"].get(n.wrapping_sub(1))
            {
                *last = (*axis).to_string();
            }
            let what = if parts.is_empty() {
                crate::about::title(component)
            } else {
                parts.join(" ")
            };
            self.watches.push(Watch {
                entity,
                component: component.to_string(),
                path,
                label: format!("{who}  {what}"),
                values: VecDeque::new(),
            });
        }
    }
}

fn forget_past(values: &mut VecDeque<(Instant, f64)>, now: Instant) {
    while values.front().is_some_and(|(at, _)| now.duration_since(*at) > PAST) {
        values.pop_front();
    }
}

/// The paths to all numbers in `value`.
fn numbers(value: &Value, path: &str, out: &mut Vec<String>) {
    match value {
        Value::Number(_) | Value::Bool(_) => out.push(path.to_string()),
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                numbers(item, &many::join(path, &(i + 1).to_string()), out);
            }
        }
        Value::Object(fields) => {
            for (name, value) in fields {
                numbers(value, &many::join(path, name), out);
            }
        }
        Value::Null | Value::String(_) => {}
    }
}

/// Whether there is a number in `value` to watch.
pub fn has_number(value: &Value) -> bool {
    let mut paths = Vec::new();
    numbers(value, "", &mut paths);
    !paths.is_empty()
}

/// `path` as the game counts: from 0.
fn game_path(path: &str) -> String {
    let part = |part: &str| match part.parse::<usize>() {
        Ok(n) => n.saturating_sub(1).to_string(),
        Err(_) => part.to_string(),
    };
    path.split('.').map(part).collect::<Vec<_>>().join(".")
}

/// Where `a` and `b` differ, each as one thing somebody would name: a
/// number, a place, a colour, a list.
fn differences(a: &Value, b: &Value, path: &mut String, out: &mut Vec<String>) {
    if !crate::fields::differs(a, b) {
        return;
    }
    let color = |v: &Value| ["r", "g", "b"].iter().all(|c| v.get(c).is_some());
    match (a, b) {
        (Value::Object(x), Value::Object(y)) if x.len() == y.len() && x.keys().eq(y.keys()) && !color(a) => {
            for (key, value) in x {
                let before = path.len();
                *path = many::join(path, key);
                differences(value, &y[key], path, out);
                path.truncate(before);
            }
        }
        _ => out.push(path.clone()),
    }
}

/// The parameters of `component.set` for one value.
fn set(entity: Id, component: &str, path: &str, value: &Value) -> Value {
    let mut whole = value.clone();
    for part in path.split('.').rev().filter(|part| !part.is_empty()) {
        whole = json!({ many::name(part): whole });
    }
    json!({ "entity": entity, "component": component, "value": whole })
}

/// The parameters of `level.set_tiles` for what was painted in a level
/// since `seen`. Other changes of a map reach the game when it is saved.
fn maps_into_game(level: &Level, seen: &mut u64) -> Vec<Value> {
    let now = maps::now();
    if *seen == now {
        return Vec::new();
    }
    let mut calls = Vec::new();
    for &id in level.doc.ids() {
        let Some(file) = level.stage_now().and_then(|stage| stage.map_file(id)) else {
            continue;
        };
        let (maps::Since::Painted(list), Ok(map)) = (maps::since(file, *seen), maps::get(file)) else {
            continue;
        };
        let firsts: Vec<u32> = maps::sets(&map, file).iter().map(|set| set.first).collect();
        let layers = map.layers();
        for painted in list {
            let Some(layer) = layers.iter().find(|layer| layer.id == painted.layer) else {
                continue;
            };
            let cell = |(cell, gid): &(ponko::prelude::IVec2, u32)| match as_tile(*gid, &firsts) {
                Some(tile) => json!([cell.x, cell.y, tile.tileset, tile.id, tile.flip]),
                None => json!([cell.x, cell.y]),
            };
            for some in painted.cells.chunks(10_000) {
                let cells: Vec<Value> = some.iter().map(cell).collect();
                calls.push(json!({ "entity": id, "layer": layer.index, "cells": cells }));
            }
        }
    }
    *seen = now;
    calls
}

// The editor -------------------------------------------------------------

impl Editor {
    /// Once a frame: says what the game is to show, and takes the changes
    /// of the level to it.
    pub fn update_running(&mut self) {
        let playing = self.runner.games().any(|g| g.connected);
        if !playing {
            self.running.heard = None;
            self.running.picking = false;
            return;
        }
        if self.runner.games().all(|g| g.player != self.running.player) {
            self.running.player = 0;
        }
        self.runner.watch_game(self.running.player, &self.running.sight());
        if !self.running.apart {
            self.level_into_game();
        }
        // Who clicks in the level wants to see that.
        let selected = self.level().map(|l| (l.name.clone(), l.selection.ids().to_vec()));
        if selected != self.running.selected {
            let picked = selected.as_ref().is_some_and(|(_, ids)| !ids.is_empty());
            if self.running.selected.is_some() && picked {
                self.running.shown = false;
            }
            self.running.selected = selected;
        }
    }

    /// The levels as they are when Play is pressed: what the game gets.
    pub fn note_levels(&mut self) {
        let snapshot = |doc: &Document| -> HashMap<Id, Arc<Entity>> {
            (doc.ids().iter())
                .filter_map(|&id| Some((id, doc.entity(id)?.clone())))
                .collect()
        };
        self.running.began = self.levels().map(|l| (l.name.clone(), snapshot(&l.doc))).collect();
    }

    /// A new game runs. What was open and watched stays.
    pub fn running_began(&mut self) {
        self.let_go();
        let old = std::mem::take(&mut self.running);
        self.running = Running {
            shown: old.shown,
            player: old.player,
            search: old.search,
            left: old.left,
            views: old.views,
            apart: old.apart,
            sent: old.began.clone(),
            painted: maps::now(),
            began: old.began,
            selected: old.selected,
            ..Running::default()
        };
        if !self.running.views.is_empty() {
            self.show_views();
        }
    }

    /// A game has ended.
    pub fn running_ended(&mut self) {
        if self.runner.games().next().is_some() {
            return;
        }
        self.running.heard = None;
        self.let_go();
    }

    /// Asks what to keep of the changes, whose game is gone.
    fn let_go(&mut self) {
        let changes = std::mem::take(&mut self.running.changes);
        if !changes.is_empty() {
            let left = self.running.left.get_or_insert_default();
            left.extend(changes.into_iter().map(|change| (change, false)));
        }
    }

    pub fn take_look(&mut self, player: usize, answer: Value) {
        if player != self.running.player {
            return;
        }
        let held = self.ctx.input(|i| i.pointer.any_down());
        let picks = answer["picks"].as_u64().unwrap_or(0);
        let picked = answer["picked"].as_u64();
        let loads = answer["loads"].as_u64().unwrap_or(0);
        if let Some(again) = self.running.take(answer, held) {
            self.runner.call(player, "component.set", again);
        }
        // Whatever was picked before the editor came is no news.
        let first = if self.runner.attached().is_some() { picks } else { 0 };
        if self.running.picks.insert(player, picks).unwrap_or(first) != picks {
            self.running.picking = false;
            if picked.is_some() {
                self.running.look_at(picked);
                self.running.shown = true;
                self.request(Request::Panel("inspector"));
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            } else {
                self.toast(Weight::Info, "Nothing to pick was there.");
            }
        }
        if loads != self.running.loads {
            // It has the files as they were when it was started.
            self.running.loads = loads;
            self.running.sent = self.running.began.clone();
            self.running.seen.clear();
        }
    }

    pub fn take_times(&mut self, player: usize, times: &Value) {
        if player != self.running.player {
            return;
        }
        let time = |of: &Value| Some((of["name"].as_str()?.to_string(), of["avg_ms"].as_f64()?));
        let mut systems: Vec<_> = times.as_array().into_iter().flatten().filter_map(time).collect();
        systems.sort_by(|a, b| b.1.total_cmp(&a.1));
        self.running.systems = systems;
    }

    /// Changes a value in the game, as `after` says it.
    pub fn change_running(&mut self, component: &str, before: &Value, after: &Value) {
        for call in self.running.changed(component, before, after) {
            self.runner.call(self.running.player, "component.set", call);
        }
    }

    /// Puts a changed value back.
    pub fn undo_running(&mut self, change: &Change) {
        let call = set(change.entity, &change.component, &change.path, &change.before);
        self.runner.call(self.running.player, "component.set", call);
        self.running.changes.retain(|c| c != change);
        self.running.mine = None;
    }

    /// Writes changed values into `home`, as one step to undo. Whether that
    /// went well.
    pub fn keep(&mut self, changes: &[Change], home: &Home) -> bool {
        match self.try_keep(changes, home) {
            Ok(()) => {
                self.running.changes.retain(|c| !changes.contains(c));
                let what = match changes {
                    [one] => one.what(),
                    many => format!("{} values", many.len()),
                };
                self.toast(Weight::Info, format!("{what} kept in {}", home.title()));
                true
            }
            Err(why) => {
                self.toast(Weight::Error, why);
                false
            }
        }
    }

    fn try_keep(&mut self, changes: &[Change], home: &Home) -> Result<(), String> {
        let Some(first) = changes.first() else { return Ok(()) };
        let label = match changes {
            [one] => format!("Keep {}", one.what()),
            _ => format!("Keep {} Values", changes.len()),
        };
        match home {
            Home::Level(name) => {
                let new = self.level_named(name).is_none();
                self.read_level(name)?;
                let mut level = self.take_level(name).ok_or("the level is gone")?;
                let steps = level.doc.steps();
                let mut done = Ok(());
                for (i, change) in changes.iter().enumerate() {
                    let id = change.entity;
                    if level.doc.entity(id).is_none() {
                        done = Err(format!("{} isn't in {name} any more.", change.who));
                        continue;
                    }
                    let edit = Edit {
                        catalog: &self.catalog,
                        ids: &[id],
                        name: &change.component,
                        shown: None,
                        world: true,
                        key: KEEP + i as u64,
                        label: label.clone(),
                    };
                    let to = many::Change {
                        path: change.path.clone(),
                        how: How::Set,
                        to: change.after.clone(),
                    };
                    if let Err((_, why)) = edit.make(&mut level, &[to], &mut Began::default()) {
                        done = Err(why);
                    } else if let (Some(sent), Some(entity)) = (self.running.sent.get_mut(name), level.doc.entity(id)) {
                        // The game has it already, and may have gone on.
                        sent.insert(id, entity.clone());
                    }
                }
                level.doc.join_since(steps);
                level.doc.seal();
                self.put_level(level);
                if new {
                    self.request(Request::Open(name.clone()));
                }
                done
            }
            Home::Prefab(file, part) => {
                let front = self.level().map(|l| l.name.clone());
                let front = front.ok_or("Open a level first: the step to undo it is kept there.")?;
                let mut level = self.take_level(&front).ok_or("the level is gone")?;
                let all: Vec<_> = (changes.iter())
                    .map(|c| (c.component.clone(), c.path.clone(), c.after.clone()))
                    .collect();
                let done = overrides::keep(&mut level, &self.catalog, file, part.as_deref(), &all, label);
                self.put_level(level);
                done.map_err(|why| format!("{} can't be kept: {why}", first.who))
            }
        }
    }

    /// Takes what was changed in the level into the game, where the same
    /// thing is there.
    fn level_into_game(&mut self) {
        let Some(name) = self.running.now["level"].as_str().map(str::to_string) else {
            return;
        };
        if self.running.network() == Some("lockstep") {
            return;
        }
        let Some(level) = self.levels.iter().find(|l| l.name == name) else {
            return;
        };
        let doc = &level.doc;
        let calls = maps_into_game(level, &mut self.running.painted);
        for call in calls {
            self.runner.call(self.running.player, "level.set_tiles", call);
        }
        if self.running.seen.insert(name.clone(), doc.revision()) == Some(doc.revision()) {
            return;
        }
        let Some(sent) = self.running.sent.get_mut(&name) else {
            return;
        };
        let mut calls = Vec::new();
        for &id in doc.ids() {
            let (Some(now), Some(old)) = (doc.entity(id), sent.get(&id)) else {
                continue;
            };
            if Arc::ptr_eq(now, old) {
                continue;
            }
            for name in components::names(doc, id) {
                // Of what hangs off something, the game knows the place in
                // the world.
                let is = components::value(&self.catalog, doc, id, name, true);
                let was = old.get(name).map(|old| self.catalog.filled(name, old));
                let own = now.get(name).map(|now| self.catalog.filled(name, now));
                if was == own {
                    continue;
                }
                let mut paths = Vec::new();
                match (&was, &own) {
                    (Some(was), Some(own)) => differences(was, own, &mut String::new(), &mut paths),
                    _ => paths.push(String::new()),
                }
                for path in paths {
                    if let Some(value) = many::get(&is, &path) {
                        calls.push(set(id, name, &path, value));
                    }
                }
            }
            sent.insert(id, now.clone());
        }
        for call in calls {
            self.runner.call(self.running.player, "component.set", call);
        }
    }

    /// Turns one of the engine's views of itself on or off in the game.
    pub fn toggle_view(&mut self, view: &'static str) {
        match self.running.views.iter().position(|v| *v == view) {
            Some(at) => drop(self.running.views.remove(at)),
            None => self.running.views.push(view),
        }
        self.show_views();
    }

    fn show_views(&mut self) {
        let views: Map<String, Value> = (VIEWS.iter())
            .map(|(view, ..)| ((*view).to_string(), json!(self.running.views.contains(view))))
            .collect();
        self.runner
            .call(self.running.player, "debug.draw", json!({ "on": true, "views": views }));
    }
}

/// What the engine can draw over the game: its name, what to call it, and
/// what it shows.
pub const VIEWS: [(&str, &str, &str); 5] = [
    ("colliders", "Colliders", "What things collide with"),
    ("navmesh", "Paths", "Where characters can walk"),
    ("lights", "Lights", "Where lights are and how far they reach"),
    ("bounds", "Bounds", "The boxes that decide what is drawn"),
    ("hierarchy", "Links", "What hangs off what"),
];

/// Where the keys of the undo steps begin: each value is a step of its own
/// until they are joined.
const KEEP: u64 = 0x6b65_6570_0000_0000;

#[cfg(test)]
mod tests {
    use super::*;

    fn running() -> Running {
        let mut running = Running {
            entity: Some(7),
            ..Running::default()
        };
        let entity = json!({
            "id": 7, "alive": true, "name": "Crab",
            "components": { "Walker": { "speed": 4.5, "at": [1.0, 2.0] } },
            "from": { "level": "levels/main.json" },
        });
        assert!(running.take(json!({ "entity": entity }), false).is_none());
        running
    }

    #[test]
    fn a_change_is_noted_once_with_what_it_was_and_gone_when_it_is_back() {
        let mut running = running();
        let before = running.values["Walker"].clone();
        let with = |speed: f64| json!({ "speed": speed, "at": [1.0, 2.0] });
        let calls = running.changed("Walker", &before, &with(5.0));
        assert_eq!(
            calls,
            [json!({ "entity": 7, "component": "Walker", "value": { "speed": 5.0 } })]
        );
        running.changed("Walker", &with(5.0), &with(7.5));
        let [change] = &running.changes[..] else { panic!() };
        assert_eq!((&change.before, &change.after), (&json!(4.5), &json!(7.5)));
        assert_eq!(change.from.homes(), [Home::Level("levels/main.json".into())]);
        assert_eq!(running.base("Walker"), Some(before));
        running.changed("Walker", &with(7.5), &with(4.5));
        assert_eq!(running.changes, []);
    }

    #[test]
    fn a_value_in_the_hand_stands_against_the_game() {
        let mut running = running();
        let before = running.values["Walker"].clone();
        running.changed("Walker", &before, &json!({ "speed": 4.5, "at": [9.0, 2.0] }));
        let said = json!({ "entity": {
            "id": 7, "alive": true,
            "components": { "Walker": { "speed": 6.0, "at": [1.5, 2.0] } },
        } });
        let again = running.take(said, true);
        assert_eq!(
            again,
            Some(json!({ "entity": 7, "component": "Walker", "value": { "at": [9.0, 2.0] } }))
        );
        assert_eq!(running.values["Walker"], json!({ "speed": 6.0, "at": [9.0, 2.0] }));
    }

    #[test]
    fn a_place_is_watched_as_its_numbers() {
        let mut running = running();
        running.watch("Walker", "at");
        running.watch("Walker", "at");
        let labels: Vec<_> = running.watches.iter().map(|w| w.label.as_str()).collect();
        assert_eq!(labels, ["Crab  At X", "Crab  At Y"]);
        assert_eq!(game_path(&running.watches[1].path), "at.1");
    }

    #[test]
    fn a_part_is_kept_in_its_prefab() {
        let from = json!({ "level": "levels/main.json", "prefab": "crab.json", "part": "2" });
        let homes = Origin::read(&from).homes();
        assert_eq!(homes, [Home::Prefab("crab.json".into(), Some("2".into()))]);
    }
}
