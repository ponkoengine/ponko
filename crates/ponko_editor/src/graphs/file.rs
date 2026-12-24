//! Changes to an animation graph as its file has it. A "machine" is the graph
//! itself or one of its layers: both have states and transitions.

use serde_json::{Map, Value, json};

/// What stands for "from wherever it is".
pub const ANY: &str = "Any state";
/// How long one thing goes over into another unless somebody says.
pub const FADE: f64 = 0.15;

/// The names of a list of things that have one.
pub fn names(list: &Value) -> Vec<String> {
    let of = |v: &Value| Some(v["name"].as_str()?.to_string());
    list.as_array().into_iter().flatten().filter_map(of).collect()
}

/// A name that isn't in `taken`, from `base`.
pub fn fresh(base: &str, taken: &[String]) -> String {
    let base = if base.trim().is_empty() { "state" } else { base.trim() };
    (1..)
        .map(|i| {
            if i == 1 {
                base.to_string()
            } else {
                format!("{base} {i}")
            }
        })
        .find(|name| !taken.contains(name) && name != ANY)
        .unwrap_or_default()
}

/// `"float"`, `"bool"` or `"trigger"`.
pub fn kind(value: &Value) -> &'static str {
    if value.get("bool").is_some() {
        "bool"
    } else if value.get("trigger").is_some() {
        "trigger"
    } else {
        "float"
    }
}

pub fn list<'a>(of: &'a Value, key: &str) -> &'a [Value] {
    of[key].as_array().map_or(&[], Vec::as_slice)
}

/// The list `key` of `of` to change; made if there is none.
pub fn list_mut<'a>(of: &'a mut Value, key: &str) -> &'a mut Vec<Value> {
    if !of.is_object() {
        *of = json!({});
    }
    if !of[key].is_array() {
        of[key] = json!([]);
    }
    of[key].as_array_mut().expect("made just above")
}

/// Takes `key` out of `of`.
pub fn take(of: &mut Value, key: &str) -> Option<Value> {
    of.as_object_mut()?.remove(key)
}

pub fn state<'a>(machine: &'a Value, name: &str) -> Option<&'a Value> {
    list(machine, "states").iter().find(|s| s["name"] == name)
}

pub fn state_mut<'a>(machine: &'a mut Value, name: &str) -> Option<&'a mut Value> {
    let states = machine.get_mut("states")?.as_array_mut()?;
    states.iter_mut().find(|s| s["name"] == name)
}

/// The state it begins in.
pub fn initial(machine: &Value) -> Option<&str> {
    let first = || list(machine, "states").first()?["name"].as_str();
    machine["initial"].as_str().or_else(first)
}

/// The clips a state plays, with where in it they are.
pub fn clips(state: &Value) -> Vec<String> {
    let word = |v: &Value| Some(v.as_str()?.to_string());
    let mut out: Vec<String> = word(&state["clip"]).into_iter().collect();
    out.extend(list(&state["blend1d"], "clips").iter().filter_map(|c| word(&c[1])));
    out.extend(list(&state["blend2d"], "clips").iter().filter_map(|c| word(&c[2])));
    out
}

/// Whether a clip of this name goes on and on.
pub fn loops(clip: &str) -> bool {
    let clip = clip.to_lowercase();
    let once = [
        "jump", "land", "attack", "hit", "hurt", "die", "death", "dead", "shoot", "wave", "roll", "dodge", "open",
        "close", "start", "stop", "end", "punch", "kick", "slash", "pick", "throw", "reload", "turn",
    ];
    clip.contains("loop") || clip.contains("idle") || !once.iter().any(|word| clip.contains(word))
}

/// `clip` without what its program put before and after its name.
pub fn plain(clip: &str) -> &str {
    let name = clip.rsplit(['|', ':']).next().unwrap_or(clip);
    match name.rsplit_once('.') {
        Some((stem, n)) if n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit()) => stem,
        _ => name,
    }
}

/// A new state that plays `clip`; its name.
pub fn add_state(machine: &mut Value, clip: Option<&str>, at: [f32; 2]) -> String {
    let taken = names(&machine["states"]);
    let name = fresh(
        &clip.map_or("state".into(), |c| plain(c).to_lowercase().replace('_', " ")),
        &taken,
    );
    let mut state = json!({ "name": name });
    if let Some(clip) = clip {
        state["clip"] = plain(clip).into();
        if !loops(clip) {
            state["loop"] = false.into();
        }
    }
    list_mut(machine, "states").push(state);
    place(machine, &name, at);
    name
}

/// Puts `name` at `at` in the picture of the machine.
pub fn place(machine: &mut Value, name: &str, at: [f32; 2]) {
    if !machine["layout"].is_object() {
        machine["layout"] = json!({});
    }
    machine["layout"][name] = json!([at[0].round(), at[1].round()]);
}

/// Where the file has `name`.
pub fn placed(machine: &Value, name: &str) -> Option<[f32; 2]> {
    let at = &machine["layout"][name];
    Some([at[0].as_f64()? as f32, at[1].as_f64()? as f32])
}

/// Takes states out, with what leads to and from them.
pub fn remove_states(machine: &mut Value, gone: &[String]) {
    let is = |v: &Value| v.as_str().is_some_and(|name| gone.iter().any(|g| g == name));
    list_mut(machine, "states").retain(|s| !is(&s["name"]));
    list_mut(machine, "transitions").retain(|t| !is(&t["from"]) && !is(&t["to"]));
    if is(&machine["initial"]) {
        take(machine, "initial");
    }
    if let Some(layout) = machine["layout"].as_object_mut() {
        layout.retain(|name, _| !gone.contains(name));
    }
}

/// Gives state `from` the name `to`, wherever it is named.
pub fn rename_state(machine: &mut Value, from: &str, to: &str) {
    if let Some(state) = state_mut(machine, from) {
        state["name"] = to.into();
    }
    for transition in list_mut(machine, "transitions") {
        for key in ["from", "to"] {
            if transition[key] == from {
                transition[key] = to.into();
            }
        }
    }
    if machine["initial"] == from {
        machine["initial"] = to.into();
    }
    if let Some(layout) = machine["layout"].as_object_mut()
        && let Some(at) = layout.remove(from)
    {
        layout.insert(to.into(), at);
    }
}

/// A new transition, and where in the list it is. Without a condition it
/// waits until the clip is through, so it does something at once.
pub fn add_transition(machine: &mut Value, from: Option<&str>, to: &str) -> usize {
    let once = from.and_then(|f| state(machine, f)).is_some_and(|s| s["loop"] == false);
    let mut transition = Map::new();
    if let Some(from) = from {
        transition.insert("from".into(), from.into());
        transition.insert("exit_time".into(), json!(if once { 0.9 } else { 1.0 }));
    }
    transition.insert("to".into(), to.into());
    transition.insert("duration".into(), json!(FADE));
    let all = list_mut(machine, "transitions");
    all.push(Value::Object(transition));
    all.len() - 1
}

/// What a condition asks: its kind, the value and what is wanted.
pub fn condition(c: &Value) -> Option<(&str, &str, Value)> {
    let (kind, of) = c.as_object()?.iter().next()?;
    match of {
        Value::String(name) => Some((kind, name, Value::Null)),
        Value::Array(pair) => Some((kind, pair.first()?.as_str()?, pair.get(1)?.clone())),
        _ => None,
    }
}

/// A condition on `name`, the way one of `kind` is asked at first.
pub fn new_condition(name: &str, kind: &str) -> Value {
    match kind {
        "bool" => json!({ "bool": [name, true] }),
        "trigger" => json!({ "trigger": name }),
        _ => json!({ "greater": [name, 0.1] }),
    }
}

/// The condition as somebody would say it.
pub fn sentence(c: &Value) -> String {
    let Some((kind, name, wanted)) = condition(c) else {
        return "something unknown".into();
    };
    match (kind, wanted) {
        ("greater", v) => format!("{name} is over {v}"),
        ("less", v) => format!("{name} is under {v}"),
        ("bool", Value::Bool(false)) => format!("{name} is off"),
        ("bool", _) => format!("{name} is on"),
        _ => format!("{name} happens"),
    }
}

/// Everything a transition waits for, in one line.
pub fn when(transition: &Value) -> String {
    let mut all: Vec<String> = list(transition, "when").iter().map(sentence).collect();
    if let Some(exit) = transition["exit_time"].as_f64() {
        all.push(match exit {
            e if e >= 0.995 => "the clip is through".into(),
            e => format!("{:.0}% of the clip are over", e * 100.0),
        });
    }
    if all.is_empty() {
        "at once".into()
    } else {
        all.join(" and ")
    }
}

/// Every part of the graph that names a value: `change` gets it.
fn each_value(graph: &mut Value, mut change: impl FnMut(&mut Value)) {
    let mut of_machine = |machine: &mut Value| {
        for state in list_mut(machine, "states") {
            for at in ["/blend1d/parameter", "/blend2d/x", "/blend2d/y", "/speed_by"] {
                if let Some(name) = state.pointer_mut(at) {
                    change(name);
                }
            }
        }
        for transition in list_mut(machine, "transitions") {
            for c in transition
                .get_mut("when")
                .and_then(Value::as_array_mut)
                .into_iter()
                .flatten()
            {
                for of in c.as_object_mut().into_iter().flat_map(Map::values_mut) {
                    match of {
                        Value::Array(pair) if !pair.is_empty() => change(&mut pair[0]),
                        name => change(name),
                    }
                }
            }
        }
    };
    of_machine(graph);
    for layer in graph
        .get_mut("layers")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        of_machine(layer);
    }
}

/// Gives a value another name, wherever it is asked for.
pub fn rename_value(graph: &mut Value, from: &str, to: &str) {
    for value in list_mut(graph, "parameters") {
        if value["name"] == from {
            value["name"] = to.into();
        }
    }
    each_value(graph, |name| {
        if *name == from {
            *name = to.into();
        }
    });
}

/// How often a value is asked for.
pub fn uses(graph: &Value, value: &str) -> usize {
    let mut count = 0;
    each_value(&mut graph.clone(), |name| count += usize::from(*name == value));
    count
}

/// Takes a value out with the conditions on it.
pub fn remove_value(graph: &mut Value, gone: &str) {
    list_mut(graph, "parameters").retain(|v| v["name"] != gone);
    let clean = |machine: &mut Value| {
        for transition in list_mut(machine, "transitions") {
            if let Some(when) = transition.get_mut("when").and_then(Value::as_array_mut) {
                when.retain(|c| condition(c).is_none_or(|(_, name, _)| name != gone));
            }
        }
        for state in list_mut(machine, "states") {
            if state["speed_by"] == gone {
                take(state, "speed_by");
            }
        }
    };
    clean(graph);
    graph
        .get_mut("layers")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .for_each(clean);
}

/// The value called `name`, made if there is none of the kind.
pub fn need_value(graph: &mut Value, name: &str, kind: &str) -> String {
    if list(graph, "parameters")
        .iter()
        .any(|v| v["name"] == name && self::kind(v) == kind)
    {
        return name.into();
    }
    let name = fresh(name, &names(&graph["parameters"]));
    let start = match kind {
        "float" => json!(0.0),
        _ => json!(false),
    };
    list_mut(graph, "parameters").push(json!({ "name": name, kind: start }));
    name
}

/// Has `state` mix `clip` with what it plays. A second one makes it a line
/// from 0 to 1 by the value `by`.
pub fn blend_in(graph: &mut Value, at: Option<usize>, state: &str, clip: &str) {
    let by = need_value(graph, "speed", "float");
    let machine = machine_mut(graph, at);
    let Some(state) = state_mut(machine, state) else { return };
    let clip = plain(clip);
    if state.get("blend2d").is_some() {
        list_mut(&mut state["blend2d"], "clips").push(json!([1.0, 0.0, clip]));
        return;
    }
    if state.get("blend1d").is_none() {
        let first = take(state, "clip");
        state["blend1d"] = json!({ "parameter": by, "clips": [] });
        if let Some(first) = first {
            list_mut(&mut state["blend1d"], "clips").push(json!([0.0, first]));
        }
        take(state, "loop");
    }
    let line = list_mut(&mut state["blend1d"], "clips");
    let last = line
        .iter()
        .filter_map(|c| c[0].as_f64())
        .fold(f64::NEG_INFINITY, f64::max);
    let gap = if line.len() > 1 {
        last - line[line.len() - 2][0].as_f64().unwrap_or(0.0)
    } else {
        1.0
    };
    let next = if last.is_finite() {
        last + gap.abs().max(0.5)
    } else {
        0.0
    };
    line.push(json!([next, clip]));
}

/// Takes clip `i` out of what `state` mixes. The last one is played alone.
pub fn take_out(state: &mut Value, i: usize) {
    let (key, name) = if state.get("blend2d").is_some() {
        ("blend2d", 2)
    } else {
        ("blend1d", 1)
    };
    let line = list_mut(&mut state[key], "clips");
    if i < line.len() {
        line.remove(i);
    }
    if line.len() > 1 {
        return;
    }
    let left = line.first().map(|clip| clip[name].clone());
    take(state, key);
    if let Some(left) = left {
        if !left.as_str().is_none_or(loops) {
            state["loop"] = false.into();
        }
        state["clip"] = left;
    }
}

/// Makes a field by two values of a line by one, or the other way round.
pub fn turn_blend(graph: &mut Value, at: Option<usize>, state: &str) {
    let is_field = self::state(machine(graph, at), state).is_some_and(|s| s.get("blend2d").is_some());
    let other = if is_field {
        String::new()
    } else {
        need_value(graph, "sideways", "float")
    };
    let Some(state) = state_mut(machine_mut(graph, at), state) else {
        return;
    };
    if is_field {
        let field = take(state, "blend2d").unwrap_or_default();
        let mut line: Vec<(f64, Value)> = Vec::new();
        for clip in list(&field, "clips") {
            // No two may be at one place of the line.
            let mut place = clip[1].as_f64().unwrap_or(0.0);
            while line.iter().any(|(at, _)| (at - place).abs() < 1e-6) {
                place += 0.5;
            }
            line.push((place, clip[2].clone()));
        }
        line.sort_by(|a, b| a.0.total_cmp(&b.0));
        state["blend1d"] = json!({ "parameter": field["y"], "clips": line });
    } else {
        let line = take(state, "blend1d").unwrap_or_default();
        let clips: Vec<Value> = list(&line, "clips").iter().map(|c| json!([0.0, c[0], c[1]])).collect();
        state["blend2d"] = json!({ "x": other, "y": line["parameter"], "clips": clips });
    }
}

/// Has every state that plays `from` play `to`.
pub fn rename_clip(graph: &mut Value, from: &str, to: &str) {
    let of_machine = |machine: &mut Value| {
        for state in list_mut(machine, "states") {
            let change = |clip: &mut Value| {
                if *clip == from {
                    *clip = to.into();
                }
            };
            if let Some(clip) = state.get_mut("clip") {
                change(clip);
            }
            for (key, name) in [("blend1d", 1), ("blend2d", 2)] {
                let clips = state.get_mut(key).and_then(|blend| blend.get_mut("clips"));
                for clip in clips.and_then(Value::as_array_mut).into_iter().flatten() {
                    change(&mut clip[name]);
                }
            }
        }
    };
    of_machine(graph);
    let layers = graph.get_mut("layers").and_then(Value::as_array_mut);
    layers.into_iter().flatten().for_each(of_machine);
}

/// The graph itself, or its layer `at`.
pub fn machine(graph: &Value, at: Option<usize>) -> &Value {
    at.map_or(graph, |i| &graph["layers"][i])
}

pub fn machine_mut(graph: &mut Value, at: Option<usize>) -> &mut Value {
    match at {
        Some(i) if list(graph, "layers").len() > i => &mut graph["layers"][i],
        _ => graph,
    }
}

/// `names` with what leads between them, to be put somewhere else.
pub fn copied(machine: &Value, names: &[String]) -> Value {
    let is = |v: &Value| v.as_str().is_some_and(|name| names.iter().any(|n| n == name));
    let states: Vec<&Value> = list(machine, "states").iter().filter(|s| is(&s["name"])).collect();
    let inner = |t: &&Value| is(&t["to"]) && (t.get("from").is_none() || is(&t["from"]));
    let transitions: Vec<&Value> = list(machine, "transitions").iter().filter(inner).collect();
    let layout: Map<String, Value> = names
        .iter()
        .filter_map(|n| Some((n.clone(), json!(placed(machine, n)?))))
        .collect();
    json!({ "states": states, "transitions": transitions, "layout": layout })
}

/// Puts what [`copied`] took into the machine, moved by `by`; the new names.
/// Values it asks for that the graph lacks are made.
pub fn paste(graph: &mut Value, at: Option<usize>, copy: &Value, values: &[Value], by: [f32; 2]) -> Vec<String> {
    let mut copy = copy.clone();
    let mut asked = Vec::new();
    each_value(&mut copy, |name| asked.extend(name.as_str().map(str::to_string)));
    for value in values.iter().filter(|v| asked.iter().any(|a| v["name"] == a.as_str())) {
        if !list(graph, "parameters").iter().any(|v| v["name"] == value["name"]) {
            list_mut(graph, "parameters").push(value.clone());
        }
    }
    let machine = machine_mut(graph, at);
    let mut taken = names(&machine["states"]);
    let old = names(&copy["states"]);
    let mut new = Vec::new();
    // First out of each other's way.
    for (i, name) in old.iter().enumerate() {
        rename_state(&mut copy, name, &format!("\u{1}{i}"));
    }
    for (i, name) in old.iter().enumerate() {
        let name = fresh(name, &taken);
        rename_state(&mut copy, &format!("\u{1}{i}"), &name);
        taken.push(name.clone());
        new.push(name);
    }
    let layout = copy["layout"].clone();
    for name in &new {
        let at = |i: usize| layout[name][i].as_f64().unwrap_or(0.0) as f32;
        place(machine, name, [at(0) + by[0], at(1) + by[1]]);
    }
    list_mut(machine, "states").extend(list(&copy, "states").iter().cloned());
    list_mut(machine, "transitions").extend(list(&copy, "transitions").iter().cloned());
    new
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walker() -> Value {
        let mut graph = json!({ "format": "ponko-graph" });
        add_state(&mut graph, Some("Armature|Idle"), [0.0, 0.0]);
        add_state(&mut graph, Some("Jump"), [200.0, 0.0]);
        need_value(&mut graph, "jump", "trigger");
        let i = add_transition(&mut graph, Some("idle"), "jump");
        graph["transitions"][i]["when"] = json!([new_condition("jump", "trigger")]);
        graph
    }

    #[test]
    fn a_clip_becomes_a_state_that_loops_by_its_name() {
        let graph = walker();
        assert_eq!(graph["states"][0], json!({ "name": "idle", "clip": "Idle" }));
        assert_eq!(
            graph["states"][1],
            json!({ "name": "jump", "clip": "Jump", "loop": false })
        );
        assert_eq!(initial(&graph), Some("idle"));
    }

    #[test]
    fn other_names_are_followed_everywhere() {
        let mut graph = walker();
        rename_state(&mut graph, "jump", "leap");
        rename_value(&mut graph, "jump", "hop");
        assert_eq!(graph["transitions"][0]["to"], "leap");
        assert_eq!(when(&graph["transitions"][0]), "hop happens and the clip is through");
        assert!(placed(&graph, "leap").is_some() && placed(&graph, "jump").is_none());
        assert_eq!(uses(&graph, "hop"), 1);
        remove_states(&mut graph, &["leap".into()]);
        assert!(list(&graph, "transitions").is_empty());
    }

    #[test]
    fn walk_and_run_dropped_on_one_state_are_mixed_by_speed() {
        let mut graph = walker();
        blend_in(&mut graph, None, "idle", "Walk");
        blend_in(&mut graph, None, "idle", "Run");
        let state = state(&graph, "idle").unwrap();
        assert_eq!(state["blend1d"]["parameter"], "speed");
        assert_eq!(
            state["blend1d"]["clips"],
            json!([[0.0, "Idle"], [1.0, "Walk"], [2.0, "Run"]])
        );
        assert_eq!(clips(state), ["Idle", "Walk", "Run"]);
        turn_blend(&mut graph, None, "idle");
        rename_clip(&mut graph, "Run", "Sprint");
        let field = json!({ "x": "sideways", "y": "speed", "clips": [[0.0, 0.0, "Idle"], [0.0, 1.0, "Walk"], [0.0, 2.0, "Sprint"]] });
        assert_eq!(graph["states"][0]["blend2d"], field);
        turn_blend(&mut graph, None, "idle");
        let state = state_mut(&mut graph, "idle").unwrap();
        take_out(state, 0);
        take_out(state, 0);
        assert_eq!(*state, json!({ "name": "idle", "clip": "Sprint" }));
    }

    #[test]
    fn copied_states_take_their_transitions_and_values_along() {
        let graph = walker();
        let copy = copied(&graph, &["idle".into(), "jump".into()]);
        let mut other = json!({ "states": [{ "name": "idle", "clip": "Rest" }] });
        let new = paste(&mut other, None, &copy, list(&graph, "parameters"), [20.0, 20.0]);
        assert_eq!(new, ["idle 2", "jump"]);
        assert_eq!(other["transitions"][0]["from"], "idle 2");
        assert_eq!(other["parameters"][0]["name"], "jump");
        assert_eq!(placed(&other, "jump"), Some([220.0, 20.0]));
    }
}
