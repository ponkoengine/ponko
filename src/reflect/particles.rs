//! Reflects the 2D particle emitter as `"ParticleEmitter2D"`: its settings,
//! with the image saved by file name like a sprite's. Living particles
//! aren't saved; a loaded emitter starts empty, with its first burst.

use glam::Vec2;
use ponko_ecs::World;
use ponko_macros::Describe;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::floats::{self, from_json};
use super::{ByFile, TextureNames, add_by_file};
use crate::color::Color;
use crate::particles2d::{
    ParticleCurve, ParticleEmitter2D, ParticleGradient, ParticleSettings2D, ParticleShape2D, ParticleSpace,
};
use crate::render::BlendMode;

/// The reflected name.
pub(crate) const NAME: &str = "ParticleEmitter2D";

#[derive(Describe, Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum ShapeJson {
    /// All from the middle.
    Point,
    /// Anywhere in a circle, moving outward.
    Circle {
        #[field(range = 0.0..=500.0, unit = "px", handle = "radius")]
        radius: f32,
    },
    /// From the middle, into a cone.
    Cone {
        /// Half of how wide it opens.
        #[field(angle, range = 0.0..=std::f32::consts::PI)]
        angle: f32,
    },
    /// Anywhere in a rectangle.
    Rect {
        /// From the middle to the sides.
        #[field(range = 0.0..=1000.0, unit = "px")]
        half_extents: Vec2,
    },
}

#[derive(Describe, Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum BlendJson {
    /// Covers what is behind.
    Alpha,
    /// Adds its light: fire, sparks, magic.
    Additive,
    /// Darkens what is behind: shadows, soot.
    Multiply,
    /// For images whose color is already multiplied by their alpha.
    Premultiplied,
}

#[derive(Describe, Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum SpaceJson {
    /// They stay where they are.
    World,
    /// They move with the entity.
    Local,
}

/// A [`ParticleEmitter2D`]'s settings as JSON.
#[derive(Describe, Serialize, Deserialize, Debug, Clone)]
#[serde(default, deny_unknown_fields)]
pub(super) struct EmitterJson {
    /// Particles a second. 0 is only the burst.
    #[field(range = 0.0..=500.0, unit = "1/s")]
    pub rate: f32,
    /// Particles at once, at the start.
    #[field(range = 0.0..=1000.0)]
    pub burst: u64,
    /// How long it gives off particles before it stops or loops.
    #[field(range = 0.0..=60.0, unit = "s")]
    pub duration: f32,
    /// Go on after the duration. The burst comes only once.
    pub looping: bool,
    /// How long a particle lives, from and to.
    #[field(range = 0.0..=10.0, unit = "s")]
    pub lifetime: (f32, f32),
    /// How fast particles start, from and to.
    #[field(range = 0.0..=1000.0, unit = "px/s")]
    pub speed: (f32, f32),
    /// Where particles start.
    pub shape: ShapeJson,
    /// Pulls particles; down is positive y.
    #[field(unit = "px/s²")]
    pub gravity: Vec2,
    /// How soon the air slows particles down; 0 never.
    #[field(range = 0.0..=10.0, unit = "1/s")]
    pub drag: f32,
    /// How big particles start, from and to.
    #[field(range = 0.0..=200.0, unit = "px")]
    pub size: (f32, f32),
    /// How far particles are turned at the start, from and to.
    #[field(angle, range = -std::f32::consts::PI..=std::f32::consts::PI)]
    pub rotation: (f32, f32),
    /// Points of a curve that the size is multiplied by: at which part of the life (0 to 1), by how much.
    pub size_over_life: Vec<(f32, f32)>,
    /// The color at each part of the life (0 to 1).
    pub color_over_life: Vec<(f32, Color)>,
    /// The image of a particle; white squares without one.
    #[field(asset = "image")]
    pub texture: Option<String>,
    /// Columns and rows of the image, if it holds frames that play over the life.
    #[field(range = 1.0..=16.0)]
    pub sheet: (u32, u32),
    /// How particles mix with what is behind them.
    pub blend: BlendJson,
    /// Draw order: higher is on top.
    pub z: f32,
    /// Never more than this many at a time.
    #[field(range = 1.0..=10_000.0)]
    pub max_particles: u64,
    /// Whether living particles stay behind when the entity moves, or come along.
    pub space: SpaceJson,
    /// The same seed gives the same particles.
    pub seed: u64,
    /// Take the entity away once the last particle is gone.
    pub then_despawn: bool,
}

impl Default for EmitterJson {
    fn default() -> Self {
        to_json(&ParticleSettings2D::default(), None).expect("default settings have a JSON form")
    }
}

/// `None` for settings with no JSON form: a material (made in code, it has
/// no name) or a shape added in a later release.
fn to_json(s: &ParticleSettings2D, texture: Option<String>) -> Option<EmitterJson> {
    if s.material.is_some() {
        return None;
    }
    let shape = match s.shape {
        ParticleShape2D::Point => ShapeJson::Point,
        ParticleShape2D::Circle { radius } => ShapeJson::Circle { radius },
        ParticleShape2D::Cone { angle } => ShapeJson::Cone { angle },
        ParticleShape2D::Rect { half_extents } => ShapeJson::Rect { half_extents },
    };
    let blend = match s.blend {
        BlendMode::Alpha => BlendJson::Alpha,
        BlendMode::Additive => BlendJson::Additive,
        BlendMode::Multiply => BlendJson::Multiply,
        BlendMode::Premultiplied => BlendJson::Premultiplied,
    };
    Some(EmitterJson {
        rate: s.rate,
        burst: s.burst as u64,
        duration: s.duration,
        looping: s.looping,
        lifetime: s.lifetime,
        speed: s.speed,
        shape,
        gravity: s.gravity,
        drag: s.drag,
        size: s.size,
        rotation: s.rotation,
        size_over_life: s.size_over_life.keys().to_vec(),
        color_over_life: s.color_over_life.keys().to_vec(),
        texture,
        sheet: s.sheet,
        blend,
        z: s.z,
        max_particles: s.max_particles as u64,
        space: match s.space {
            ParticleSpace::World => SpaceJson::World,
            ParticleSpace::Local => SpaceJson::Local,
        },
        seed: s.seed,
        then_despawn: false,
    })
}

/// `None` when the emitter isn't saved: an image made in code (no file to
/// name) or a sprite material.
fn emitter_json(world: &World, e: &ParticleEmitter2D) -> Option<Result<Value, String>> {
    let s = e.settings();
    let texture = match s.texture {
        Some(t) => Some(world.get_resource::<TextureNames>()?.name(t.id)?),
        None => None,
    };
    let mut json = to_json(s, texture)?;
    json.then_despawn = e.then_despawns();
    Some(floats::to_json(&json))
}

fn emitter_from_json(world: &World, value: Value) -> Result<ParticleEmitter2D, String> {
    let j: EmitterJson = from_json(value)?;
    let texture = match j.texture {
        Some(name) => Some(
            world
                .get_resource::<TextureNames>()
                .and_then(|t| t.get(&name))
                .ok_or_else(|| format!("texture \"{name}\" isn't loaded: ctx.gfx.load_texture(\"{name}\") first"))?,
        ),
        None => None,
    };
    let size_over_life = if j.size_over_life.is_empty() {
        ParticleCurve::default()
    } else {
        ParticleCurve::try_new(j.size_over_life)?
    };
    let color_over_life = if j.color_over_life.is_empty() {
        ParticleGradient::default()
    } else {
        ParticleGradient::try_new(j.color_over_life)?
    };
    let count = |n: u64, what: &str| usize::try_from(n).map_err(|_| format!("particle {what} is too large"));
    let settings = ParticleSettings2D {
        rate: j.rate,
        burst: count(j.burst, "burst")?,
        duration: j.duration,
        looping: j.looping,
        lifetime: j.lifetime,
        speed: j.speed,
        shape: match j.shape {
            ShapeJson::Point => ParticleShape2D::Point,
            ShapeJson::Circle { radius } => ParticleShape2D::Circle { radius },
            ShapeJson::Cone { angle } => ParticleShape2D::Cone { angle },
            ShapeJson::Rect { half_extents } => ParticleShape2D::Rect { half_extents },
        },
        gravity: j.gravity,
        drag: j.drag,
        size: j.size,
        rotation: j.rotation,
        size_over_life,
        color_over_life,
        texture,
        sheet: j.sheet,
        blend: match j.blend {
            BlendJson::Alpha => BlendMode::Alpha,
            BlendJson::Additive => BlendMode::Additive,
            BlendJson::Multiply => BlendMode::Multiply,
            BlendJson::Premultiplied => BlendMode::Premultiplied,
        },
        material: None,
        z: j.z,
        max_particles: count(j.max_particles, "max_particles")?,
        space: match j.space {
            SpaceJson::World => ParticleSpace::World,
            SpaceJson::Local => ParticleSpace::Local,
        },
        seed: j.seed,
    };
    // A pool is allocated up front: refuse sizes a scene file could use
    // to exhaust memory.
    if settings.max_particles > MAX_POOL {
        return Err(format!("particle max_particles is above {MAX_POOL}"));
    }
    ParticleEmitter2D::check(&settings)?;
    let emitter = ParticleEmitter2D::new(settings);
    Ok(if j.then_despawn {
        emitter.then_despawn()
    } else {
        emitter
    })
}

/// The largest pool a scene may ask for.
const MAX_POOL: usize = 1 << 24;

/// Reflects [`ParticleEmitter2D`] as `"ParticleEmitter2D"`.
pub(crate) fn reflect_particle_emitter2d(world: &mut World) {
    if world.get_resource::<TextureNames>().is_none() {
        world.insert_resource(TextureNames::default());
    }
    let how = ByFile::<_, EmitterJson>::new(emitter_json, emitter_from_json);
    add_by_file(world, NAME, &how);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reflect::WorldReflect;
    use crate::reflect::shape::shape_of;

    fn world() -> World {
        let mut world = World::new();
        reflect_particle_emitter2d(&mut world);
        world
    }

    #[test]
    fn emitters_round_trip_through_json() {
        let mut world = world();
        let settings = ParticleSettings2D::default()
            .with_rate(25.0)
            .with_shape(ParticleShape2D::Cone { angle: 0.5 })
            .with_blend(BlendMode::Additive)
            .with_space(ParticleSpace::Local)
            .with_size_over_life(ParticleCurve::new(vec![(0.0, 1.0), (1.0, 0.0)]))
            .with_z(3.0)
            .with_seed(7);
        let e = world.spawn((ParticleEmitter2D::new(settings.clone()),));
        let json = world.get_json(e, NAME).expect("reflected");
        assert_eq!(json["shape"], serde_json::json!({"cone": {"angle": 0.5}}));
        assert_eq!(json["blend"], "additive");
        let copy = world.spawn_json(serde_json::json!({ NAME: json })).expect("spawns");
        assert_eq!(world.get::<ParticleEmitter2D>(copy).unwrap().settings(), &settings);
    }

    #[test]
    fn bad_emitter_json_is_an_error_not_a_panic() {
        let mut world = world();
        for bad in [
            serde_json::json!({"lifetime": [2.0, 1.0]}),
            serde_json::json!({"sheet": [0, 1]}),
            serde_json::json!({"size_over_life": [[1.0, 1.0], [0.0, 0.0]]}),
            serde_json::json!({"texture": "missing.png"}),
            serde_json::json!({"max_particles": u64::MAX}),
            serde_json::json!({"shape": "hexagon"}),
        ] {
            assert!(
                world.spawn_json(serde_json::json!({ NAME: bad.clone() })).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn emitters_with_materials_or_unnamed_images_are_not_saved() {
        let mut world = world();
        let image = crate::texture::Texture::new(4, 8, 8);
        let e = world.spawn((ParticleEmitter2D::new(
            ParticleSettings2D::default().with_texture(image),
        ),));
        assert!(world.get_json(e, NAME).is_err(), "an image made in code has no name");
        let material = crate::render::SpriteMaterial { id: 0 };
        let e = world.spawn((ParticleEmitter2D::new(
            ParticleSettings2D::default().with_material(material),
        ),));
        assert!(world.get_json(e, NAME).is_err(), "a material has no name");
        let e = world.spawn((ParticleEmitter2D::default(),));
        assert!(world.get_json(e, NAME).is_ok());
    }

    #[test]
    fn the_schema_matches_the_json() {
        super::super::asset_shapes::tests::validate(
            &shape_of::<EmitterJson>(),
            &serde_json::to_value(EmitterJson::default()).unwrap(),
        );
        let filled = EmitterJson {
            texture: Some("spark.png".into()),
            shape: ShapeJson::Rect {
                half_extents: Vec2::ONE,
            },
            ..EmitterJson::default()
        };
        super::super::asset_shapes::tests::validate(&shape_of::<EmitterJson>(), &serde_json::to_value(filled).unwrap());
    }
}
