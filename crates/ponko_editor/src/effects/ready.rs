//! The effects one can start from: `ready.json` has them in meters, for 3D;
//! for 2D they are worked out from that.

use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::document::{Entity, Id};
use crate::fields::color;
use crate::icons;
use crate::json::num;

/// How many pixels of a 2D game a meter is.
pub const METER: f32 = 100.0;

#[derive(Deserialize)]
pub struct Ready {
    pub name: String,
    icon: String,
    pub about: String,
    /// What a picture of it shows: the middle, and half of the height, in
    /// meters.
    pub frame: [f32; 3],
    parts: Vec<Part>,
}

/// One of its emitters; those behind come first.
#[derive(Deserialize)]
struct Part {
    name: String,
    at: [f32; 3],
    emitter: Map<String, Value>,
}

pub fn all() -> &'static [Ready] {
    static ALL: OnceLock<Vec<Ready>> = OnceLock::new();
    ALL.get_or_init(|| serde_json::from_str(include_str!("ready.json")).expect("the editor's own file, tested below"))
}

/// The one called `name`.
#[cfg(test)]
pub fn named(name: &str) -> &'static Ready {
    let found = all().iter().find(|ready| ready.name == name);
    found.expect("one of those in ready.json")
}

impl Ready {
    pub fn icon(&self) -> &'static str {
        match self.icon.as_str() {
            "fire" => icons::FIRE,
            "cloud" => icons::CLOUD,
            "lightning" => icons::LIGHTNING,
            "rain" => icons::CLOUD_RAIN,
            "snow" => icons::SNOWFLAKE,
            "magic" => icons::MAGIC_WAND,
            "wind" => icons::WIND,
            "confetti" => icons::CONFETTI,
            _ => icons::SPARKLE,
        }
    }

    /// Its entities, the root first, with ids from 0 on; in 2D a meter is
    /// `meter` pixels.
    pub fn entities(&self, solid: bool, meter: f32) -> Vec<(Id, Entity)> {
        let place = if solid { "Transform3D" } else { "Transform2D" };
        let root = json!({ "EntityName": self.name, place: {} });
        let mut all = vec![(0, Entity::new(root))];
        for (i, part) in self.parts.iter().enumerate() {
            let mut emitter = with_colors(&part.emitter);
            let [x, y, z] = part.at;
            let components = if solid {
                let at = json!({ "position": [num(x), num(y), num(z)] });
                json!({
                    "EntityName": part.name,
                    "Transform3D": at,
                    "Attached3D": { "to": 0, "offset": at },
                    "ParticleEmitter3D": emitter,
                })
            } else {
                emitter = flat(&emitter, meter);
                emitter.insert("z".into(), num(i as f32 + 1.0));
                let at = [px(x * meter), px(-y * meter)];
                json!({
                    "EntityName": part.name,
                    "Transform2D": { "position": at },
                    "Attached": { "to": 0, "offset": at, "rotation": 0.0 },
                    "ParticleEmitter2D": emitter,
                })
            };
            all.push((i as Id + 1, Entity::new(components)));
        }
        all
    }
}

/// A length in pixels, without the dust of the division.
fn px(value: f32) -> Value {
    num((value * 100.0).round() / 100.0)
}

/// The colours, written `#rrggbbaa`, as the engine reads them.
fn with_colors(emitter: &Map<String, Value>) -> Map<String, Value> {
    fn go(value: &mut Value) {
        match value {
            Value::String(text) if text.starts_with('#') => {
                if let Some(read) = color::parse(text) {
                    color::write(value, read);
                }
            }
            Value::Array(items) => items.iter_mut().for_each(go),
            _ => {}
        }
    }
    let mut emitter = emitter.clone();
    emitter.values_mut().for_each(go);
    emitter
}

/// The same emitter for 2D: y points down there, and there is no depth.
fn flat(solid: &Map<String, Value>, meter: f32) -> Map<String, Value> {
    let float = |value: &Value| value.as_f64().unwrap_or(0.0) as f32;
    let pair = |value: &Value| json!([px(float(&value[0]) * meter), px(float(&value[1]) * meter)]);
    // The side and the height; the depth goes.
    let along = |value: &Value, by: f32| json!([px(float(&value[0]) * by), px(-float(&value[1]) * by)]);
    let mut out = Map::new();
    for (name, value) in solid {
        let value = match name.as_str() {
            "softness" | "mesh" => continue,
            "speed" | "size" => pair(value),
            "gravity" => along(value, meter),
            "direction" => match value.get("axis") {
                Some(axis) => json!({ "axis": along(axis, 1.0) }),
                None => value.clone(),
            },
            "shape" => {
                if let Some(ball) = value.get("sphere") {
                    json!({ "circle": { "radius": px(float(&ball["radius"]) * meter) } })
                } else if let Some(cuboid) = value.get("box") {
                    json!({ "rect": { "size": pair(&cuboid["size"]) } })
                } else {
                    value.clone()
                }
            }
            "turbulence" => json!({
                "strength": px(float(&value["strength"]) * meter),
                "size": px(meter / float(&value["frequency"]).max(0.01)),
                "scroll": along(&value["scroll"], meter),
            }),
            _ => value.clone(),
        };
        out.insert(name.clone(), value);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ponko::prelude::Game;
    use ponko::reflect::WorldReflect as _;

    #[test]
    fn the_engine_takes_every_ready_effect() {
        let mut world = Game::new("Test", 1, 1).run_headless(0);
        for ready in all() {
            for solid in [false, true] {
                for (_, entity) in ready.entities(solid, METER) {
                    for (name, value) in entity.components {
                        if !name.starts_with("ParticleEmitter") {
                            continue;
                        }
                        // The images and models come from a game that runs.
                        let mut value = value.clone();
                        for file in ["texture", "mesh"] {
                            let map = value.as_object_mut().expect("an emitter's settings");
                            map.remove(file);
                        }
                        let made = world.spawn_json(json!({ name: value }));
                        assert!(
                            made.is_ok(),
                            "{} in {}: {made:?}",
                            ready.name,
                            if solid { "3D" } else { "2D" }
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn up_stays_up_in_2d() {
        let fire = named("Fire").entities(false, METER);
        let sparks = fire[4].1.components["ParticleEmitter2D"].clone();
        assert_eq!(sparks["gravity"], json!([0.0, -35.0]));
        assert_eq!(fire[4].1.components["Attached"]["offset"], json!([0.0, -35.0]));
        assert!(sparks.get("softness").is_none());
    }
}
