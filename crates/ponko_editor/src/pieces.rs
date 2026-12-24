//! What is in a model: its objects, materials, clips and joints. Each has a
//! name of its own, so that it can be dragged like a file. An object is
//! called what the engine calls it, `kit.glb#Wall`; the others are only
//! called so while they are dragged.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use serde_json::Value;

use crate::index;

/// Something in a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece<'a> {
    Object(&'a str),
    Material(&'a str),
    Clip(&'a str),
    Joint(&'a str),
}

/// The file `name` is of, and what in it it is.
pub fn split(name: &str) -> (&str, Option<Piece<'_>>) {
    let Some((at, _)) = name.match_indices('#').find(|(at, _)| index::is_gltf(&name[..*at])) else {
        return (name, None);
    };
    let (file, piece) = (&name[..at], &name[at + 1..]);
    let piece = match piece.split_once('=') {
        Some(("material", name)) => Piece::Material(name),
        Some(("clip", name)) => Piece::Clip(name),
        Some(("joint", name)) => Piece::Joint(name),
        _ => Piece::Object(piece),
    };
    (file, Some(piece))
}

/// The file `name` is of: itself, unless it names something in it.
pub fn file(name: &str) -> &str {
    split(name).0
}

impl Piece<'_> {
    /// The name of it in `file`.
    pub fn name(self, file: &str) -> String {
        match self {
            Self::Object(name) => format!("{file}#{name}"),
            Self::Material(name) => format!("{file}#material={name}"),
            Self::Clip(name) => format!("{file}#clip={name}"),
            Self::Joint(name) => format!("{file}#joint={name}"),
        }
    }
}

/// All that is in a model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Contents {
    pub objects: Vec<String>,
    pub materials: Vec<String>,
    /// With their lengths in seconds.
    pub clips: Vec<(String, f32)>,
    /// With how deep each is below the first.
    pub joints: Vec<(String, usize)>,
}

/// The JSON of a glTF file.
pub fn json(file: &Path) -> Option<Value> {
    let binary = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("glb"));
    let json = if binary {
        index::glb_json(file)
    } else {
        std::fs::read(file).ok()
    };
    serde_json::from_slice(&json?).ok()
}

impl Contents {
    pub fn read(file: &Path) -> Option<Self> {
        Some(Self::of(&json(file)?))
    }

    fn of(gltf: &Value) -> Self {
        let list = |key: &str| gltf[key].as_array().map_or(&[][..], Vec::as_slice);
        let name = |of: &Value| of["name"].as_str().unwrap_or("").to_string();
        let index = |v: &Value| v.as_u64().and_then(|i| usize::try_from(i).ok());
        let nodes = list("nodes");
        let children = |i: usize| nodes[i]["children"].as_array().into_iter().flatten().filter_map(index);
        let there = |i: &usize| *i < nodes.len();

        let of_skins = list("skins")
            .iter()
            .flat_map(|s| s["joints"].as_array().into_iter().flatten());
        let joints: HashSet<usize> = of_skins.filter_map(index).filter(there).collect();
        let below: HashSet<usize> = (0..nodes.len()).flat_map(|i| children(i).collect::<Vec<_>>()).collect();

        // What can be seen and has a name, also a group of such; figures
        // are whole.
        let mut seen = vec![false; nodes.len()];
        for (i, node) in nodes.iter().enumerate() {
            seen[i] = node["mesh"].is_u64() && !node["skin"].is_u64();
        }
        let mut objects = Vec::new();
        let mut known = BTreeSet::new();
        for (i, node) in nodes.iter().enumerate() {
            let mut open = vec![i];
            let mut all = HashSet::new();
            let mut shows = false;
            while let Some(at) = open.pop() {
                if all.insert(at) {
                    shows |= seen[at];
                    open.extend(children(at).filter(there));
                }
            }
            let group = !below.contains(&i) && all.len() > 1;
            let title = name(node);
            if shows && (seen[i] || group) && !joints.contains(&i) && !title.is_empty() && known.insert(title.clone()) {
                objects.push(title);
            }
        }

        let mut tree = Vec::new();
        let parents: HashSet<usize> = joints.iter().flat_map(|&i| children(i).collect::<Vec<_>>()).collect();
        let mut tops: Vec<usize> = joints.iter().copied().filter(|i| !parents.contains(i)).collect();
        tops.sort_unstable_by_key(|i| std::cmp::Reverse(*i));
        let mut open: Vec<(usize, usize)> = tops.into_iter().map(|i| (i, 0)).collect();
        let mut done = HashSet::new();
        while let Some((i, deep)) = open.pop() {
            if !done.insert(i) {
                continue;
            }
            tree.push((name(&nodes[i]), deep));
            let mut under: Vec<usize> = children(i).filter(|c| joints.contains(c)).collect();
            under.reverse();
            open.extend(under.into_iter().map(|c| (c, deep + 1)));
        }

        let length = |clip: &Value| {
            let samplers = clip["samplers"].as_array().into_iter().flatten();
            let ends = samplers.filter_map(|s| {
                let times = list("accessors").get(index(&s["input"])?)?;
                times["max"][0].as_f64()
            });
            ends.fold(0.0, f64::max) as f32
        };
        Self {
            objects,
            materials: list("materials").iter().map(name).filter(|n| !n.is_empty()).collect(),
            clips: list("animations")
                .iter()
                .map(|clip| (name(clip), length(clip)))
                .filter(|(name, _)| !name.is_empty())
                .collect(),
            joints: tree.into_iter().filter(|(name, _)| !name.is_empty()).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_model_says_what_is_in_it() {
        let gltf = json!({
            "nodes": [
                { "name": "Kit", "children": [1, 2] },
                { "name": "Wall", "mesh": 0 },
                { "name": "Lamp" },
                { "name": "Body", "mesh": 1, "skin": 0 },
                { "name": "hips", "children": [5] },
                { "name": "spine" },
            ],
            "skins": [{ "joints": [4, 5] }],
            "materials": [{ "name": "Wood" }, {}],
            "accessors": [{ "max": [1.5] }],
            "animations": [{ "name": "walk", "samplers": [{ "input": 0 }] }],
        });
        let all = Contents::of(&gltf);
        assert_eq!(all.objects, ["Kit", "Wall"]);
        assert_eq!(all.materials, ["Wood"]);
        assert_eq!(all.clips, [("walk".to_string(), 1.5)]);
        assert_eq!(all.joints, [("hips".to_string(), 0), ("spine".to_string(), 1)]);
        let wall = Piece::Object("Wall").name("a/kit.glb");
        assert_eq!(split(&wall), ("a/kit.glb", Some(Piece::Object("Wall"))));
        assert_eq!(split("art/a#b.png"), ("art/a#b.png", None));
    }
}
