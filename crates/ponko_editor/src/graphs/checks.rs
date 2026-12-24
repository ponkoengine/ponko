//! What is wrong with a graph: clips the character lacks, states nothing
//! leads to, transitions that never come.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::file::{self, ANY};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Flaws {
    states: BTreeMap<String, String>,
    transitions: BTreeMap<usize, String>,
    /// Clips that the character lacks, each with the one that is likely meant.
    pub lost: Vec<(String, Option<String>)>,
}

impl Flaws {
    pub fn of_state(&self, name: &str) -> Option<&str> {
        self.states.get(name).map(String::as_str)
    }

    pub fn of_transition(&self, i: usize) -> Option<&str> {
        self.transitions.get(&i).map(String::as_str)
    }

    pub fn count(&self) -> usize {
        self.states.len() + self.transitions.len()
    }

    /// The first state or transition with one.
    pub fn first(&self) -> Option<super::Picked> {
        let state = self.states.keys().next().map(|name| super::Picked::States(vec![name.clone()]));
        state.or_else(|| self.transitions.keys().next().map(|i| super::Picked::Transition(*i)))
    }
}

/// Looks through `machine`. `clips` are those of the character, if one is
/// chosen; `base` is whether it is the graph itself and not a layer.
pub fn of(machine: &Value, clips: Option<&[String]>, base: bool) -> Flaws {
    let mut flaws = Flaws::default();
    let states = file::list(machine, "states");
    let all = file::list(machine, "transitions");
    let mut reached = BTreeSet::new();
    let mut next: Vec<&str> = file::initial(machine).into_iter().collect();
    while let Some(at) = next.pop() {
        if reached.insert(at) {
            let on = all.iter().filter(|t| t["from"].as_str().is_none_or(|from| from == at));
            next.extend(on.filter_map(|t| t["to"].as_str()));
        }
    }
    for state in states {
        let Some(name) = state["name"].as_str() else { continue };
        let played = file::clips(state);
        let mut why = None;
        if let Some(clips) = clips {
            let lost: Vec<&String> = played.iter().filter(|c| !has(clips, c)).collect();
            for clip in &lost {
                if !flaws.lost.iter().any(|(known, _)| known == *clip) {
                    flaws.lost.push(((*clip).clone(), meant(clips, clip)));
                }
            }
            if let [one, ..] = lost[..] {
                why = Some(format!("The character has no clip \"{one}\""));
            }
        }
        if played.is_empty() && base {
            why = Some("It plays nothing yet: drop a clip on it".into());
        }
        if !reached.contains(name) {
            why = why.or_else(|| Some("Nothing leads here: pull an arrow to it".into()));
        }
        if let Some(why) = why {
            flaws.states.insert(name.into(), why);
        }
    }
    for (i, t) in all.iter().enumerate() {
        if let Some(why) = never(machine, all, i, t) {
            flaws.transitions.insert(i, why);
        }
    }
    flaws
}

/// Why transition `i` can't happen.
fn never(machine: &Value, all: &[Value], i: usize, t: &Value) -> Option<String> {
    let when = file::list(t, "when");
    // Over and under that leave nothing between them.
    for a in when {
        let Some(("greater", name, low)) = file::condition(a) else { continue };
        for b in when {
            if let Some(("less", other, high)) = file::condition(b)
                && other == name
                && high.as_f64() <= low.as_f64()
            {
                return Some(format!("It never happens: {name} can't be over {low} and under {high}"));
            }
        }
    }
    let on = |c: &Value| matches!(file::condition(c), Some(("bool", ..)));
    for a in when.iter().filter(|c| on(c)) {
        let of = |c: &Value| file::condition(c).map(|(kind, name, v)| (kind.to_string(), name.to_string(), v));
        let (kind, name, wanted) = of(a)?;
        if when.iter().filter_map(of).any(|(k, n, v)| k == kind && n == name && v != wanted) {
            return Some(format!("It never happens: {name} can't be on and off"));
        }
    }
    let from = t["from"].as_str();
    let first = all[..i].iter().any(|before| {
        let same = before["from"].as_str().is_none_or(|f| Some(f) == from);
        same && file::list(before, "when").is_empty() && before["exit_time"].is_null()
    });
    if first {
        return Some("It never happens: one before it goes at once".into());
    }
    if let Some(state) = from.and_then(|name| file::state(machine, name))
        && state["loop"] == false
        && t["exit_time"].as_f64().is_some_and(|exit| exit > 1.0)
    {
        return Some("It never happens: the clip ends before".into());
    }
    None
}

/// Whether one of `clips` goes by the name `clip`, as the engine finds it.
pub fn has(clips: &[String], clip: &str) -> bool {
    clips
        .iter()
        .any(|c| c.eq_ignore_ascii_case(clip) || file::plain(c).eq_ignore_ascii_case(file::plain(clip)))
}

/// The clip that is likely meant by a name that is gone.
fn meant(clips: &[String], clip: &str) -> Option<String> {
    let of = |name: &str| file::plain(name).to_lowercase().replace(['_', '-', ' '], "");
    let gone = of(clip);
    let close = clips.iter().filter(|c| of(c).contains(&gone) || gone.contains(&of(c)));
    let found = close.min_by_key(|c| c.len());
    found.map(|c| file::plain(c).to_string())
}

/// What a state is called in a list.
pub fn title(name: Option<&str>) -> &str {
    name.unwrap_or(ANY)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_cannot_happen_is_marked() {
        let graph = json!({
            "states": [{ "name": "idle", "clip": "Idle" }, { "name": "run", "clip": "Runing" }, { "name": "sit", "clip": "Sit" }],
            "transitions": [
                { "from": "idle", "to": "run", "when": [{ "greater": ["speed", 2] }, { "less": ["speed", 1] }] },
                { "from": "run", "to": "idle" },
                { "from": "run", "to": "idle", "when": [{ "trigger": "stop" }] },
            ],
        });
        let clips = ["Armature|Idle", "Run", "Sit"].map(str::to_string);
        let flaws = of(&graph, Some(&clips), true);
        assert!(flaws.of_state("idle").is_none());
        assert!(flaws.of_state("sit").unwrap().starts_with("Nothing leads here"));
        assert_eq!(flaws.lost, [("Runing".to_string(), Some("Run".to_string()))]);
        assert!(flaws.of_transition(0).unwrap().contains("over 2 and under 1"));
        assert!(flaws.of_transition(1).is_none());
        assert!(flaws.of_transition(2).unwrap().contains("one before it"));
        assert_eq!(flaws.count(), 4);
    }

    #[test]
    fn a_ready_arrangement_has_no_flaws() {
        let clip = |key: &str| Some(key.to_string());
        for ready in &super::super::ready::ALL[..4] {
            let graph = ready.graph("hero.glb", &clip);
            assert_eq!(of(&graph, None, true), Flaws::default(), "{}", ready.title);
        }
    }
}
