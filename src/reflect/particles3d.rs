//! Reflects the 3D particle emitter as `"ParticleEmitter3D"`: its settings,
//! in the 2D emitter's JSON words with the 3D shapes, gravity and softness,
//! and the image saved by file name. Living particles aren't saved; a
//! loaded emitter starts empty, with its first burst.

use glam::Vec3;
use ponko_ecs::World;
use ponko_macros::Describe;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::particles::{SpaceJson, curve};
use super::{ByFile, MeshNames, TextureNames, add_by_file};
use crate::color::Color;
use crate::particles::{ParticleGradient, ParticleSpace};
use crate::three::particles::{
    ParticleBlend3D, ParticleDirection3D, ParticleEmitter3D, ParticleSettings3D, ParticleShape3D, ParticleTurbulence3D,
};
use ponko_base::floats::{self, from_json};

/// The reflected name.
pub(crate) const NAME: &str = "ParticleEmitter3D";

#[derive(Describe, Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum ShapeJson {
    /// All from the middle, moving up.
    Point,
    /// Anywhere in a ball, moving outward.
    Sphere {
        #[field(range = 0.0..=50.0, unit = "m", handle = "radius")]
        radius: f32,
    },
    /// From the middle, into a cone that points up.
    Cone {
        /// Half of how wide it opens.
        #[field(angle, range = 0.0..=std::f32::consts::PI)]
        angle: f32,
    },
    /// Anywhere in a box, moving up.
    Box {
        /// Its width, height and depth.
        #[field(range = 0.0..=50.0, unit = "m", handle = "box")]
        size: Vec3,
    },
}

#[derive(Describe, Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub(super) enum DirectionJson {
    /// As the shape says.
    Shape,
    /// All of them this way.
    Axis(Vec3),
    /// Every way.
    Random,
    /// Away from the middle.
    Outward,
}

#[derive(Describe, Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub(super) struct TurbulenceJson {
    /// How fast the swirls push particles; 0 is off.
    #[field(range = 0.0..=10.0, unit = "m/s")]
    pub strength: f32,
    /// How small the swirls are: 1 is about a meter, 0.1 about ten.
    #[field(range = 0.0..=5.0, unit = "1/m")]
    pub frequency: f32,
    /// How fast the swirls themselves move, like wind.
    #[field(unit = "m/s")]
    pub scroll: Vec3,
}

impl Default for TurbulenceJson {
    fn default() -> Self {
        let t = ParticleTurbulence3D::default();
        Self {
            strength: t.strength,
            frequency: t.frequency,
            scroll: t.scroll,
        }
    }
}

#[derive(Describe, Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum BlendJson {
    /// Covers what is behind.
    Alpha,
    /// Adds its light: fire, sparks, magic.
    Additive,
}

/// A [`ParticleEmitter3D`]'s settings as JSON.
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
    #[field(range = 0.0..=50.0, unit = "m/s")]
    pub speed: (f32, f32),
    /// Where particles start.
    pub shape: ShapeJson,
    /// Pulls particles; up is positive y.
    #[field(unit = "m/s²")]
    pub gravity: Vec3,
    /// How soon the air slows particles down; 0 never.
    #[field(range = 0.0..=10.0, unit = "1/s")]
    pub drag: f32,
    /// How big particles start, from and to.
    #[field(range = 0.0..=10.0, unit = "m")]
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
    /// Never more than this many at a time.
    #[field(range = 1.0..=10_000.0)]
    pub max_particles: u64,
    /// Whether living particles stay behind when the entity moves, or come along.
    pub space: SpaceJson,
    /// The same seed gives the same particles.
    pub seed: u64,
    /// Take the entity away once the last particle is gone.
    pub then_despawn: bool,
    /// Fades particles out this close to a wall or the ground, so there is no hard edge; 0 is off.
    #[field(range = 0.0..=5.0, unit = "m")]
    pub softness: f32,
    /// Which way particles start.
    pub direction: DirectionJson,
    /// Swirls that bend the paths of particles.
    pub turbulence: TurbulenceJson,
    /// Seconds before it begins.
    #[field(range = 0.0..=10.0, unit = "s")]
    pub delay: f32,
    /// Seconds after which the burst comes again; 0 for only once.
    #[field(range = 0.0..=10.0, unit = "s")]
    pub burst_every: f32,
    /// Begin as if it had run for a while, so smoke is there at once.
    pub prewarm: bool,
    /// How fast particles turn, from and to.
    #[field(angle, range = -12.0..=12.0)]
    pub spin: (f32, f32),
    /// Points of a curve that the speed is multiplied by: at which part of the life (0 to 1), by how much.
    pub speed_over_life: Vec<(f32, f32)>,
    /// Makes particles long in the way they fly, by how far they get in this time: sparks and rain. 0 is off.
    #[field(range = 0.0..=0.5, unit = "s")]
    pub stretch: f32,
    /// Each particle takes one of these colors by chance, like confetti; none is white.
    pub colors: Vec<Color>,
    /// Draws each particle as this model instead of an image: debris, leaves, shells.
    #[field(asset = "model")]
    pub mesh: Option<String>,
}

impl Default for EmitterJson {
    fn default() -> Self {
        to_json(&ParticleSettings3D::default(), None, None)
    }
}

fn to_json(s: &ParticleSettings3D, texture: Option<String>, mesh: Option<String>) -> EmitterJson {
    EmitterJson {
        rate: s.rate,
        burst: s.burst as u64,
        duration: s.duration,
        looping: s.looping,
        lifetime: s.lifetime,
        speed: s.speed,
        shape: match s.shape {
            ParticleShape3D::Sphere { radius } => ShapeJson::Sphere { radius },
            ParticleShape3D::Cone { angle } => ShapeJson::Cone { angle },
            ParticleShape3D::Box { size } => ShapeJson::Box { size },
            _ => ShapeJson::Point,
        },
        gravity: s.gravity,
        drag: s.drag,
        size: s.size,
        rotation: s.rotation,
        size_over_life: s.size_over_life.keys().to_vec(),
        color_over_life: s.color_over_life.keys().to_vec(),
        texture,
        sheet: s.sheet,
        blend: match s.blend {
            ParticleBlend3D::Additive => BlendJson::Additive,
            _ => BlendJson::Alpha,
        },
        max_particles: s.max_particles as u64,
        space: match s.space {
            ParticleSpace::World => SpaceJson::World,
            ParticleSpace::Local => SpaceJson::Local,
        },
        seed: s.seed,
        then_despawn: false,
        softness: s.softness,
        direction: match s.direction {
            ParticleDirection3D::Axis(axis) => DirectionJson::Axis(axis),
            ParticleDirection3D::Random => DirectionJson::Random,
            ParticleDirection3D::Outward => DirectionJson::Outward,
            _ => DirectionJson::Shape,
        },
        turbulence: TurbulenceJson {
            strength: s.turbulence.strength,
            frequency: s.turbulence.frequency,
            scroll: s.turbulence.scroll,
        },
        delay: s.delay,
        burst_every: s.burst_every,
        prewarm: s.prewarm,
        spin: s.spin,
        speed_over_life: s.speed_over_life.keys().to_vec(),
        stretch: s.stretch,
        colors: s.colors.to_vec(),
        mesh,
    }
}

/// `None` when the emitter isn't saved: an image or a model made in code has no name.
fn emitter_json(world: &World, e: &ParticleEmitter3D) -> Option<Result<Value, String>> {
    let s = e.settings();
    let texture = match s.texture {
        Some(t) => Some(world.get_resource::<TextureNames>()?.name(t.id)?),
        None => None,
    };
    let mesh = match s.mesh {
        Some(mesh) => Some(world.get_resource::<MeshNames>()?.name(mesh.id)?),
        None => None,
    };
    let json = EmitterJson {
        then_despawn: e.then_despawns(),
        ..to_json(s, texture, mesh)
    };
    Some(floats::to_json(&json))
}

/// The largest pool a scene may ask for.
const MAX_POOL: usize = 1 << 24;

pub(crate) fn settings_from_json(world: &World, value: Value) -> Result<ParticleSettings3D, String> {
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
    let mesh = match j.mesh {
        Some(name) => Some(super::lod::mesh_by_name(world, &name)?),
        None => None,
    };
    let count = |n: u64, what: &str| usize::try_from(n).map_err(|_| format!("particle {what} is too large"));
    let defaults = ParticleSettings3D::default();
    let s = literal!(ParticleSettings3D {
        rate: j.rate,
        burst: count(j.burst, "burst")?,
        duration: j.duration,
        looping: j.looping,
        lifetime: j.lifetime,
        speed: j.speed,
        shape: match j.shape {
            ShapeJson::Point => ParticleShape3D::Point,
            ShapeJson::Sphere { radius } => ParticleShape3D::Sphere { radius },
            ShapeJson::Cone { angle } => ParticleShape3D::Cone { angle },
            ShapeJson::Box { size } => ParticleShape3D::Box { size },
        },
        gravity: j.gravity,
        drag: j.drag,
        size: j.size,
        rotation: j.rotation,
        size_over_life: curve(j.size_over_life)?,
        color_over_life: if j.color_over_life.is_empty() {
            defaults.color_over_life
        } else {
            ParticleGradient::try_new(j.color_over_life)?
        },
        texture,
        sheet: j.sheet,
        blend: match j.blend {
            BlendJson::Alpha => ParticleBlend3D::Alpha,
            BlendJson::Additive => ParticleBlend3D::Additive,
        },
        max_particles: count(j.max_particles, "max_particles")?,
        space: match j.space {
            SpaceJson::World => ParticleSpace::World,
            SpaceJson::Local => ParticleSpace::Local,
        },
        seed: j.seed,
        softness: j.softness,
        direction: match j.direction {
            DirectionJson::Shape => ParticleDirection3D::Shape,
            DirectionJson::Axis(axis) => ParticleDirection3D::Axis(axis),
            DirectionJson::Random => ParticleDirection3D::Random,
            DirectionJson::Outward => ParticleDirection3D::Outward,
        },
        turbulence: ParticleTurbulence3D::new(j.turbulence.strength, j.turbulence.frequency)
            .with_scroll(j.turbulence.scroll),
        delay: j.delay,
        burst_every: j.burst_every,
        prewarm: j.prewarm,
        spin: j.spin,
        speed_over_life: curve(j.speed_over_life)?,
        stretch: j.stretch,
        colors: j.colors.into(),
        mesh,
        ..Default::default()
    });
    if s.max_particles > MAX_POOL {
        return Err(format!("particle max_particles is above {MAX_POOL}"));
    }
    ParticleEmitter3D::check(&s)?;
    Ok(s)
}

fn emitter_from_json(world: &World, value: Value) -> Result<ParticleEmitter3D, String> {
    let then_despawn = value["then_despawn"] == Value::Bool(true);
    let emitter = ParticleEmitter3D::new(settings_from_json(world, value)?);
    Ok(if then_despawn { emitter.then_despawn() } else { emitter })
}

/// Reflects [`ParticleEmitter3D`] as `"ParticleEmitter3D"`.
pub(crate) fn reflect_particle_emitter3d(world: &mut World) {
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
        reflect_particle_emitter3d(&mut world);
        world
    }

    #[test]
    fn emitters_3d_round_trip_through_json() {
        let mut world = world();
        let settings = ParticleSettings3D::default()
            .with_rate(25.0)
            .with_shape(ParticleShape3D::Box {
                size: Vec3::new(2.0, 4.0, 6.0),
            })
            .with_blend(ParticleBlend3D::Additive)
            .with_space(ParticleSpace::Local)
            .with_softness(0.5)
            .with_direction(ParticleDirection3D::Axis(Vec3::NEG_Y))
            .with_turbulence(ParticleTurbulence3D::new(0.5, 2.0).with_scroll(Vec3::X))
            .with_seed(7);
        let e = world.spawn((ParticleEmitter3D::new(settings),));
        let json = world.get_json(e, NAME).expect("reflected");
        assert_eq!(json["shape"], serde_json::json!({"box": {"size": [2.0, 4.0, 6.0]}}));
        assert_eq!(json["blend"], "additive");
        assert_eq!(json["direction"], serde_json::json!({"axis": [0.0, -1.0, 0.0]}));
        assert_eq!(
            json["turbulence"],
            serde_json::json!({"strength": 0.5, "frequency": 2.0, "scroll": [1.0, 0.0, 0.0]})
        );
        let copy = world
            .spawn_json(serde_json::json!({ NAME: json.clone() }))
            .expect("spawns");
        assert_eq!(world.get_json(copy, NAME).unwrap(), json);
    }

    #[test]
    fn bad_3d_emitter_json_is_an_error_not_a_panic() {
        let mut world = world();
        for bad in [
            serde_json::json!({"lifetime": [2.0, 1.0]}),
            serde_json::json!({"sheet": [0, 1]}),
            serde_json::json!({"shape": {"sphere": {"radius": f32::NAN}}}),
            serde_json::json!({"texture": "missing.png"}),
            serde_json::json!({"max_particles": u64::MAX}),
            serde_json::json!({"shape": "torus"}),
            serde_json::json!({"direction": {"axis": [0.0, 0.0, 0.0]}}),
            serde_json::json!({"direction": "sideways"}),
            serde_json::json!({"turbulence": {"strength": -1.0}}),
            serde_json::json!({"turbulence": {"wobble": 1.0}}),
        ] {
            assert!(
                world.spawn_json(serde_json::json!({ NAME: bad.clone() })).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_saved_emitter_without_direction_or_turbulence_loads_with_the_defaults() {
        let mut world = world();
        let e = world
            .spawn_json(serde_json::json!({ NAME: {"rate": 5.0} }))
            .expect("an older save has neither field");
        let json = world.get_json(e, NAME).unwrap();
        assert_eq!(json["direction"], "shape");
        assert_eq!(json["turbulence"]["strength"], 0.0);
    }

    #[test]
    fn the_3d_schema_matches_the_json() {
        super::super::asset_shapes::tests::validate(
            &shape_of::<EmitterJson>(),
            &serde_json::to_value(EmitterJson::default()).unwrap(),
        );
    }
}
