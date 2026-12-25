//! Ready arrangements of states for the usual characters, and which clip of a
//! model is which by its name.

use serde_json::{Value, json};

use super::file::{self, FADE};
use crate::icons;

/// A clip that an arrangement has a place for.
pub struct Role {
    pub key: &'static str,
    pub title: &'static str,
    /// Words in the names of such clips, the surest first.
    words: &'static [&'static str],
    /// Words that say it is another.
    not: &'static [&'static str],
    /// Whether the arrangement is nothing without it.
    pub needed: bool,
}

const fn role(
    key: &'static str,
    title: &'static str,
    words: &'static [&'static str],
    not: &'static [&'static str],
    needed: bool,
) -> Role {
    Role {
        key,
        title,
        words,
        not,
        needed,
    }
}

const AWAY: &[&str] = &[
    "left", "right", "back", "strafe", "crouch", "sneak", "gun", "sword", "injured", "carry",
];
const IDLE: Role = role("idle", "Stands", &["idle", "stand", "rest", "breath"], AWAY, true);
const WALK: Role = role("walk", "Walks", &["walk", "crawl", "move", "stroll"], AWAY, false);
const RUN: Role = role("run", "Runs", &["run", "jog", "sprint"], AWAY, false);
const BACK: Role = role("back", "Goes back", &["walkback", "backward", "back"], &["run"], false);
const LEFT: Role = role(
    "left",
    "To its left",
    &["strafeleft", "walkleft", "left"],
    &["turn", "run"],
    false,
);
const RIGHT: Role = role(
    "right",
    "To its right",
    &["straferight", "walkright", "right"],
    &["turn", "run"],
    false,
);
const JUMP: Role = role(
    "jump",
    "Jumps",
    &["jumpstart", "jumpup", "takeoff", "jump", "hop"],
    &["land", "fall"],
    false,
);
const FALL: Role = role(
    "fall",
    "Falls",
    &["jumploop", "fall", "jumpidle", "inair", "air"],
    &["land"],
    false,
);
const LAND: Role = role("land", "Lands", &["jumpland", "land", "jumpend"], &[], false);
const ACTION: Role = role(
    "action",
    "Uses its arms",
    &[
        "attack", "punch", "slash", "pulse", "shoot", "wave", "throw", "swing", "use",
    ],
    &[],
    true,
);

pub struct Arrangement {
    pub title: &'static str,
    pub about: &'static str,
    pub icon: &'static str,
    pub roles: &'static [Role],
    /// Whether 2D skeletons can have it too.
    pub flat: bool,
    build: fn(&mut Value, Clip),
}

pub const ALL: [Arrangement; 5] = [
    Arrangement {
        title: "Walk, Run and Jump",
        about: "Goes from standing over walking to running by its speed, jumps, falls and lands",
        icon: icons::PERSON,
        roles: &[IDLE, WALK, RUN, JUMP, FALL, LAND],
        flat: true,
        build: |graph, clip| {
            ground(graph, clip);
            air(graph, clip);
        },
    },
    Arrangement {
        title: "Walk and Run",
        about: "Goes from standing over walking to running by its speed",
        icon: icons::PATH,
        roles: &[IDLE, WALK, RUN],
        flat: true,
        build: ground,
    },
    Arrangement {
        title: "Every Direction",
        about: "Looks one way and walks forward, back and sideways",
        icon: icons::ARROWS_OUT_CARDINAL,
        roles: &[IDLE, WALK, BACK, LEFT, RIGHT, JUMP, FALL, LAND],
        flat: false,
        build: |graph, clip| {
            directions(graph, clip);
            air(graph, clip);
        },
    },
    Arrangement {
        title: "Walk and Use the Arms",
        about: "The arms strike or wave while the legs go on walking",
        icon: icons::STACK,
        roles: &[IDLE, WALK, RUN, ACTION],
        flat: false,
        build: |graph, clip| {
            ground(graph, clip);
            arms(graph, clip);
        },
    },
    Arrangement {
        title: "Empty",
        about: "Drag clips in and connect them yourself",
        icon: icons::FILE,
        roles: &[],
        flat: true,
        build: |_, _| {},
    },
];

/// The letters of a name, small, without what is between them.
fn letters(name: &str) -> String {
    let name = file::plain(name);
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Which of `clips` is likely the one for `role`.
pub fn guess<'c>(role: &Role, clips: &'c [String]) -> Option<&'c str> {
    let fits = |clip: &&String, word: &str| {
        let name = letters(clip);
        name.contains(word) && !role.not.iter().any(|not| !word.contains(not) && name.contains(not))
    };
    role.words.iter().find_map(|word| {
        // The shortest says it most plainly: "Walk" before "Walk_Carry".
        let found = clips.iter().filter(|clip| fits(clip, word));
        found.min_by_key(|clip| letters(clip).len()).map(String::as_str)
    })
}

/// How many of the first arrangement's clips are there, by their names.
pub fn known(clips: &[String]) -> usize {
    ALL[0].roles.iter().filter(|role| guess(role, clips).is_some()).count()
}

impl Arrangement {
    /// Whether a character with these clips can do something with it.
    pub fn fits(&self, clips: &[String]) -> bool {
        let found = |role: &&Role| guess(role, clips).is_some();
        // It has to go somewhere, too, not only stand.
        self.roles.iter().filter(|role| role.needed).all(|role| found(&role))
            && (self.roles.is_empty() || self.roles.iter().filter(found).count() > 1)
    }

    /// The graph, with the clip of each role as `clip` says.
    pub fn graph(&self, character: &str, clip: &dyn Fn(&str) -> Option<String>) -> Value {
        let mut graph = json!({ "format": "ponko-graph", "character": character, "states": [] });
        (self.build)(&mut graph, &|key| clip(key).map(|c| file::plain(&c).to_string()));
        graph
    }
}

type Clip<'a> = &'a dyn Fn(&str) -> Option<String>;

fn value(graph: &mut Value, value: Value) {
    file::list_mut(graph, "parameters").push(value);
}

fn state(graph: &mut Value, state: Value, at: [f32; 2]) {
    let name = state["name"].as_str().unwrap_or_default().to_string();
    file::list_mut(graph, "states").push(state);
    file::place(graph, &name, at);
}

fn way(graph: &mut Value, from: &str, to: &str, when: Value, exit: Option<f64>, fade: f64) {
    let mut way = json!({ "from": from, "to": to, "when": when, "duration": fade });
    if let Some(exit) = exit {
        way["exit_time"] = exit.into();
    }
    file::list_mut(graph, "transitions").push(way);
}

/// Standing, walking and running on one line by the speed.
fn ground(graph: &mut Value, clip: Clip) {
    let mut line = Vec::new();
    for (key, at) in [("idle", 0.0), ("walk", 1.5), ("run", 5.0)] {
        if let Some(clip) = clip(key) {
            line.push(json!([at, clip]));
        }
    }
    speed(graph, if clip("run").is_some() { 6.0 } else { 2.0 });
    state(
        graph,
        json!({ "name": "move", "blend1d": { "parameter": "speed", "clips": line } }),
        [60.0, 120.0],
    );
}

/// The value for how fast it goes, up to `most`.
fn speed(graph: &mut Value, most: f64) {
    value(
        graph,
        json!({ "name": "speed", "float": 0.0, "range": [0.0, most], "from": "speed" }),
    );
}

fn directions(graph: &mut Value, clip: Clip) {
    let mut field = Vec::new();
    for (key, x, y) in [
        ("idle", 0.0, 0.0),
        ("walk", 0.0, 1.5),
        ("back", 0.0, -1.5),
        ("left", -1.5, 0.0),
        ("right", 1.5, 0.0),
    ] {
        if let Some(clip) = clip(key) {
            field.push(json!([x, y, clip]));
        }
    }
    for name in ["sideways", "forward"] {
        value(
            graph,
            json!({ "name": name, "float": 0.0, "range": [-2.0, 2.0], "from": name }),
        );
    }
    state(
        graph,
        json!({ "name": "move", "blend2d": { "x": "sideways", "y": "forward", "clips": field } }),
        [60.0, 120.0],
    );
}

/// Off the ground and back on it.
fn air(graph: &mut Value, clip: Clip) {
    let (jump, fall, land) = (clip("jump"), clip("fall"), clip("land"));
    if jump.is_none() && fall.is_none() {
        return;
    }
    value(graph, json!({ "name": "on_floor", "bool": true, "from": "on_floor" }));
    let on = json!([{ "bool": ["on_floor", true] }]);
    let off = json!([{ "bool": ["on_floor", false] }]);
    let down = if land.is_some() { "land" } else { "move" };
    if let Some(clip) = jump {
        value(graph, json!({ "name": "jump", "trigger": false }));
        value(
            graph,
            json!({ "name": "rising", "float": 0.0, "range": [-10.0, 10.0], "from": "rising" }),
        );
        state(
            graph,
            json!({ "name": "jump", "clip": clip, "loop": false }),
            [260.0, 20.0],
        );
        way(graph, "move", "jump", json!([{ "trigger": "jump" }]), None, 0.1);
        let up = json!([{ "bool": ["on_floor", false] }, { "greater": ["rising", 1.0] }]);
        way(graph, "move", "jump", up, None, 0.1);
        // Not at the very start: its feet may still be on the ground.
        way(graph, "jump", down, on.clone(), Some(0.5), 0.1);
    }
    if let Some(clip) = fall {
        state(graph, json!({ "name": "fall", "clip": clip }), [460.0, 120.0]);
        if file::state(graph, "jump").is_some() {
            way(graph, "jump", "fall", off.clone(), Some(0.9), FADE);
        }
        way(graph, "move", "fall", off, None, 0.2);
        way(graph, "fall", down, on, None, 0.1);
    }
    if let Some(clip) = land {
        state(
            graph,
            json!({ "name": "land", "clip": clip, "loop": false }),
            [260.0, 220.0],
        );
        let has_speed = |graph: &mut Value| file::list_mut(graph, "parameters").iter().any(|p| p["name"] == "speed");
        if !has_speed(graph) {
            speed(graph, 2.0);
        }
        way(graph, "land", "move", json!([]), Some(0.7), FADE);
        way(
            graph,
            "land",
            "move",
            json!([{ "greater": ["speed", 1.0] }]),
            Some(0.2),
            FADE,
        );
    }
}

/// A layer for the arms and what they do when `action` happens.
fn arms(graph: &mut Value, clip: Clip) {
    let Some(clip) = clip("action") else { return };
    let name = clip.to_lowercase();
    value(graph, json!({ "name": name, "trigger": false }));
    let mut layer = json!({ "name": "arms", "joints": [], "states": [] });
    state(&mut layer, json!({ "name": "nothing" }), [60.0, 120.0]);
    state(
        &mut layer,
        json!({ "name": name, "clip": clip, "loop": false }),
        [300.0, 120.0],
    );
    way(&mut layer, "nothing", &name, json!([{ "trigger": name }]), None, 0.1);
    way(&mut layer, &name, "nothing", json!([]), Some(0.85), FADE);
    file::list_mut(graph, "layers").push(layer);
}

/// The joint from which a body is above its legs, by its name.
pub fn upper_body(joints: &[String]) -> Option<&str> {
    ["spine", "abdomen", "torso", "chest", "upperbody"]
        .iter()
        .find_map(|word| {
            let is = |joint: &&String| letters(joint).contains(word);
            joints.iter().find(is).map(String::as_str)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clips(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| (*n).to_string()).collect()
    }

    #[test]
    fn clips_are_known_by_what_people_call_them() {
        let of = |role: &Role, names: &[&str]| guess(role, &clips(names)).map(str::to_string);
        let mixamo = [
            "mixamo.com|Walking_Left",
            "Armature|Walking",
            "Breathing Idle",
            "Jump_Land",
            "Jump_Start",
        ];
        assert_eq!(of(&WALK, &mixamo).unwrap(), "Armature|Walking");
        assert_eq!(of(&IDLE, &mixamo).unwrap(), "Breathing Idle");
        assert_eq!(of(&JUMP, &mixamo).unwrap(), "Jump_Start");
        assert_eq!(of(&LAND, &mixamo).unwrap(), "Jump_Land");
        assert_eq!(of(&LEFT, &mixamo).unwrap(), "mixamo.com|Walking_Left");
        assert!(of(&FALL, &mixamo).is_none());
        assert_eq!(of(&BACK, &["Walk", "WalkBack", "RunBack"]).unwrap(), "WalkBack");
        assert_eq!(
            of(&WALK, &["CharacterArmature|Walk_Gun", "CharacterArmature|Walk"]).unwrap(),
            "CharacterArmature|Walk"
        );
    }

    #[test]
    fn the_engine_takes_every_arrangement() {
        for all in [true, false] {
            for arrangement in &ALL[..4] {
                let clip = |key: &str| (all || ["idle", "walk", "jump", "action"].contains(&key)).then(|| key.into());
                let graph = arrangement.graph("hero.glb", &clip);
                let read = ponko::anim::GraphFile::from_json(&graph.to_string()).and_then(|file| file.read());
                assert!(read.is_ok(), "{}: {:?}", arrangement.title, read.err());
            }
        }
    }
}
