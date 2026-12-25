//! The baked light that a level's look names: put on when the level is
//! loaded and when the graphics quality changes, and what tells that a bake
//! is older than its level.

use std::collections::HashSet;

use serde_json::Value;

use super::{LevelLook, whole};
use crate::ctx::Ctx;
use crate::error::Error;
use crate::project::QualityLevel;
use crate::three::BakedLighting;

/// The bake the look on the screen asks for.
#[derive(Default)]
pub(crate) struct ShownBake {
    wanted: Option<String>,
    up_to: Option<QualityLevel>,
    /// The world or the look is another one since.
    due: bool,
    /// What was last found: whether this quality shows it.
    shown: Option<bool>,
    /// The bake on the screen is this one.
    mine: bool,
    /// What the file says the level was, once it was read.
    mark: Option<u64>,
    /// The level is there to be baked.
    pub(crate) baking: bool,
}

impl ShownBake {
    pub(super) fn want(&mut self, baked: Option<String>, up_to: Option<QualityLevel>) {
        (self.wanted, self.up_to, self.due, self.mark) = (baked, up_to, true, None);
    }
}

/// The file of the bake of `level`: `levels/house.lit` for
/// `levels/house.json`.
#[doc(hidden)]
#[must_use]
pub fn bake_file(level: &str) -> String {
    format!("{}.lit", level.strip_suffix(".json").unwrap_or(level))
}

impl Ctx {
    /// The file of baked light the level's look names.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn look_bake(&self) -> Option<&str> {
        self.look.bake.wanted.as_deref()
    }

    /// Shows the baked light the look names, or takes it away, when the
    /// look, the world or the graphics quality is another one.
    pub(crate) fn follow_bake(&mut self) {
        let bake = &self.look.bake;
        if !bake.due && bake.wanted.is_none() {
            return;
        }
        let quality = self.scene3d.quality_begun_with();
        let on = bake.wanted.is_some() && !bake.baking && bake.up_to.is_none_or(|best| quality <= best.into());
        if !bake.due && bake.shown == Some(on) {
            return;
        }
        let name = bake.wanted.clone().filter(|_| on);
        (self.look.bake.due, self.look.bake.shown) = (false, Some(on));
        let put = name.map(|name| {
            let put = self.gfx.try_load_baked_lighting(&name).and_then(|baked| {
                self.gfx.set_baked_lighting(Some(&baked))?;
                Ok(baked)
            });
            put.map_err(|e| format!("\"baked\": {e}"))
        });
        match put {
            Some(Ok(baked)) => {
                self.look.bake.mine = true;
                self.look.bake.mark = baked.level.as_ref().map(|level| level.mark);
                self.put_lightmaps(&baked);
                return;
            }
            Some(Err(problem)) => self.look_problem(problem),
            None => {}
        }
        // One that the game's code set stays.
        if std::mem::take(&mut self.look.bake.mine) {
            // Taking it away can't fail.
            let _ = self.gfx.set_baked_lighting(None);
        }
    }

    fn look_problem(&mut self, problem: String) {
        ponko_base::say!(Warn, "the level's look: {problem}");
        self.look.problems.push(problem);
    }

    /// Says so if the level `path`, just loaded from `json`, changed since
    /// its light was baked. Only in development.
    pub(crate) fn check_bake(&mut self, path: &str, json: &Value) {
        if !cfg!(debug_assertions) || self.look.bake.baking {
            return;
        }
        let Some(name) = self.look.bake.wanted.clone() else {
            return;
        };
        let baked = self.look.bake.mark.or_else(|| {
            let baked = self.gfx.try_load_baked_lighting(&name).ok()?;
            Some(baked.level?.mark)
        });
        if baked.is_some_and(|mark| mark != self.level_mark(json)) {
            self.look_problem(format!(
                "\"baked\": {path} changed since {name} was made from it; bake it again (`ponko bake {path}`)"
            ));
        }
    }

    /// [`light_mark`] of a level of this game.
    pub(crate) fn level_mark(&self, level: &Value) -> u64 {
        let sources = &self.gfx.asset_sources;
        let read = |name: &str| sources.find(name).ok()?.into_text(name).ok();
        let size = |name: &str| sources.size(name);
        light_mark(level, &read, &size)
    }

    fn put_lightmaps(&mut self, baked: &BakedLighting) {
        if let Some(level) = baked.level.as_ref().filter(|level| !level.models.is_empty()) {
            crate::three::bake::put_level_lightmaps(&mut self.world, &self.gfx.assets3d, level);
        }
    }
}

/// What can be seen or gives light.
const SHINES: [&str; 6] = [
    "Model",
    "LodGroup",
    "PointLight3D",
    "SpotLight3D",
    "BlockMap",
    "TerrainFile",
];
/// What else changes the light of those.
const PLACES: [&str; 7] = [
    "Transform3D",
    "Attached3D",
    "Hidden",
    "Unbaked",
    "ModelMaterial",
    "ModelMaterials",
    "ModelEmissive",
];
/// Prefabs in prefabs deeper than this are a loop.
const DEEP: usize = 16;

/// A number for everything in a level's file that its baked light depends
/// on: what stands where, the lamps, the sun and the sky, also in its
/// prefabs and its look, and how large the files of its models are. Names,
/// what moves and the game's own components don't count.
///
/// `read` gives the text of an asset file, `size` its size.
#[doc(hidden)]
#[must_use]
pub fn light_mark(level: &Value, read: &dyn Fn(&str) -> Option<String>, size: &dyn Fn(&str) -> Option<u64>) -> u64 {
    let mark = Marker { read, size };
    let mut hash = mark.entities(level, 0);
    let look = serde_json::from_value::<LevelLook>(level["resources"]["LevelLook"].clone()).unwrap_or_default();
    let text = |name: &str| read(name).ok_or_else(|| Error::new(crate::error::ErrorKind::NotFound, name));
    let look = whole(look, &text).look;
    for part in [serde_json::to_value(look.sun), serde_json::to_value(look.sky)] {
        mark.value(&mut hash, &part.unwrap_or_default());
    }
    hash
}

struct Marker<'a> {
    read: &'a dyn Fn(&str) -> Option<String>,
    size: &'a dyn Fn(&str) -> Option<u64>,
}

impl Marker<'_> {
    /// The entities of a level or prefab file, in any order.
    fn entities(&self, file: &Value, depth: usize) -> u64 {
        let one = std::slice::from_ref(file);
        let list = file["entities"].as_array().map_or(one, Vec::as_slice);
        let carries: HashSet<u64> = list
            .iter()
            .filter_map(|item| item["components"]["Attached3D"]["to"].as_u64())
            .collect();
        list.iter()
            .filter(|item| {
                let has = |name: &str| !item["components"][name].is_null();
                let moves = item["components"]["RigidBody3D"]["kind"]
                    .as_str()
                    .is_some_and(|kind| kind != "Fixed");
                let carries = item["entity"].as_u64().is_some_and(|id| carries.contains(&id));
                !moves && (item["prefab"].is_string() || carries || SHINES.iter().any(|name| has(name)))
            })
            .map(|item| self.entity(item, depth))
            .fold(0, u64::wrapping_add)
    }

    fn entity(&self, item: &Value, depth: usize) -> u64 {
        let mut hash = START;
        self.components(&mut hash, &item["components"]);
        if let Some(prefab) = item["prefab"].as_str() {
            if prefab.ends_with(".json") {
                // What is in it counts, below, and not how large it is.
                bytes(&mut hash, prefab.as_bytes());
            } else {
                self.value(&mut hash, &item["prefab"]);
            }
            self.value(&mut hash, &item["remove"]);
            for (part, change) in item["parts"].as_object().into_iter().flatten() {
                let before = hash;
                self.components(&mut hash, &change["components"]);
                self.value(&mut hash, &change["remove"]);
                self.value(&mut hash, &change["gone"]);
                if hash != before {
                    bytes(&mut hash, part.as_bytes());
                }
            }
            let inner = (depth < DEEP && prefab.ends_with(".json"))
                .then(|| serde_json::from_str::<Value>(&(self.read)(prefab)?).ok())
                .flatten();
            if let Some(inner) = inner {
                let inner = self.entities(&inner, depth + 1);
                bytes(&mut hash, &inner.to_le_bytes());
            }
        }
        hash
    }

    fn components(&self, hash: &mut u64, components: &Value) {
        for name in SHINES.iter().chain(&PLACES) {
            // One without fields is `null` when it is there.
            if let Some(value) = components.get(name) {
                bytes(hash, name.as_bytes());
                self.value(hash, value);
            }
        }
    }

    /// The same for the same value, however it is written.
    fn value(&self, hash: &mut u64, value: &Value) {
        match value {
            Value::Null => {}
            Value::Bool(on) => bytes(hash, &[1, u8::from(*on)]),
            Value::Number(n) => {
                let thousandths = (n.as_f64().unwrap_or(0.0) * 1000.0).round() as i64;
                bytes(hash, &thousandths.to_le_bytes());
            }
            Value::String(text) => {
                bytes(hash, text.as_bytes());
                // `models/yard.glb#Fence` is in `models/yard.glb`.
                let file = text.split('#').next().unwrap_or(text);
                if file.contains('.')
                    && let Some(size) = (self.size)(file)
                {
                    bytes(hash, &size.to_le_bytes());
                }
            }
            Value::Array(list) => {
                bytes(hash, &[2]);
                list.iter().for_each(|value| self.value(hash, value));
            }
            Value::Object(map) => {
                bytes(hash, &[3]);
                let mut keys: Vec<_> = map.iter().collect();
                keys.sort_unstable_by_key(|(key, _)| *key);
                for (key, value) in keys {
                    bytes(hash, key.as_bytes());
                    self.value(hash, value);
                }
            }
        }
    }
}

const START: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a: the same in every build, as it is kept in files.
pub(crate) fn bytes(hash: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *hash = (*hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
}
