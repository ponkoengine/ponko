//! Why two colliders don't touch, in words ([`Ctx::why_no_contact`]).

use ponko_ecs::{Entity, World};

use super::{BodyKind, CollisionGroups, CollisionLayer, CollisionLayers};
use crate::ctx::Ctx;
use crate::hierarchy::Disabled;

/// One of the two, as the physics world has it.
pub(crate) struct Side {
    pub kind: BodyKind,
    pub character: bool,
    pub sensor: bool,
    pub one_way: bool,
    pub ccd: bool,
    pub layer: CollisionLayer,
    pub groups: CollisionGroups,
    /// Its shape has no size, or its mesh is gone.
    pub empty: bool,
    /// Switched off: far from every collider focus.
    pub streamed_out: bool,
    /// How far it moves in one step.
    pub step: f32,
    /// How thick its collider is where it is thinnest.
    pub thickness: f32,
    /// How far its collider is from its transform.
    pub offset: f32,
}

/// The two, and where they are to each other.
pub(crate) struct Pair {
    pub sides: [Side; 2],
    /// Between the colliders; 0 when they overlap.
    pub distance: f32,
    pub touching: bool,
}

/// One of the two physics worlds.
struct Dimension {
    name: &'static str,
    unit: &'static str,
    turned_on_by: &'static str,
    steps: u64,
    paused: bool,
}

/// # What touches what
impl Ctx {
    /// Why `a` and `b` don't touch, in words, one sentence for each thing
    /// that keeps them apart: layers that pass through each other, two bodies
    /// that never move, a missing component, how far apart their colliders
    /// are. Never empty: when they do touch, it says so.
    ///
    /// A look for when a bullet flies through an enemy: print it, or ask for
    /// it in the inspector with both selected. It is about the last physics
    /// step, in 2D and 3D.
    ///
    /// ```
    /// use ponko::d2::{Collider, RigidBody, Transform};
    /// use ponko::prelude::*;
    ///
    /// fn main_scene(ctx: &mut Ctx) {
    ///     ctx.world.spawn((Transform::default(), RigidBody::dynamic(), Collider::circle(4.0).layer("bullet")));
    ///     ctx.world.spawn((Transform::default(), Collider::circle(9.0).layer("enemy")));
    /// }
    ///
    /// fn debug_shots(ctx: &mut Ctx) {
    ///     let found: Vec<Entity> = ctx.world.query::<(Entity, &Collider)>().iter().map(|(e, _)| e).collect();
    ///     for reason in ctx.why_no_contact(found[0], found[1]) {
    ///         println!("{reason}"); // the layers "bullet" and "enemy" pass through each other
    /// #       assert!(reason.contains("pass through each other"), "{reason}");
    ///     }
    /// }
    /// # Game::new("t", 1, 1)
    /// #     .physics(Vec2::ZERO)
    /// #     .collision_layers(CollisionLayers::new(["bullet", "enemy"]).ignore("bullet", "enemy"))
    /// #     .setup(main_scene)
    /// #     .sim_system_in(Phase::SimLast, debug_shots)
    /// #     .run_headless(2);
    /// ```
    #[must_use]
    pub fn why_no_contact(&self, a: Entity, b: Entity) -> Vec<String> {
        let world = &self.world;
        if a == b {
            return vec!["it is one entity: a collider doesn't touch itself".into()];
        }
        let gone: Vec<String> = [a, b]
            .into_iter()
            .filter(|&e| !world.is_alive(e))
            .map(|e| format!("{e:?} is despawned"))
            .collect();
        if !gone.is_empty() {
            return gone;
        }
        let (flat, deep) = ([a, b].map(|e| has_2d(world, e)), [a, b].map(|e| has_3d(world, e)));
        #[cfg(feature = "physics3d")]
        if deep == [true, true] {
            let physics = &self.physics3d;
            let dimension = Dimension {
                name: "3D",
                unit: "m",
                turned_on_by: "Game::physics3d",
                steps: physics.steps(),
                paused: physics.is_paused(),
            };
            return explain(world, &dimension, [a, b], physics.pair(a, b));
        }
        #[cfg(feature = "physics")]
        if flat == [true, true] {
            let physics = &self.physics;
            let dimension = Dimension {
                name: "2D",
                unit: "px",
                turned_on_by: "Game::physics",
                steps: physics.steps(),
                paused: physics.is_paused(),
            };
            return explain(world, &dimension, [a, b], physics.pair(a, b));
        }
        let mut reasons = Vec::new();
        for (i, e) in [a, b].into_iter().enumerate() {
            if !flat[i] && !deep[i] {
                reasons.push(format!("{e:?} has no Collider"));
            }
        }
        if reasons.is_empty() {
            let (flat, deep) = if flat[0] { (a, b) } else { (b, a) };
            reasons.push(format!(
                "{flat:?} has a 2D collider and {deep:?} a 3D one: the two physics worlds don't meet"
            ));
        }
        reasons
    }
}

fn has_2d(world: &World, e: Entity) -> bool {
    #[cfg(feature = "physics")]
    return world.has::<crate::physics::Collider>(e);
    #[cfg(not(feature = "physics"))]
    {
        let _ = (world, e);
        false
    }
}

fn has_3d(world: &World, e: Entity) -> bool {
    #[cfg(feature = "physics3d")]
    {
        use crate::d3::{Character, Collider, TerrainCollider};
        world.has::<Collider>(e) || world.has::<Character>(e) || world.has::<TerrainCollider>(e)
    }
    #[cfg(not(feature = "physics3d"))]
    {
        let _ = (world, e);
        false
    }
}

fn has_transform(world: &World, dimension: &Dimension, e: Entity) -> bool {
    #[cfg(feature = "3d")]
    if dimension.name == "3D" {
        return world.has::<crate::d3::Transform>(e);
    }
    let _ = dimension;
    world.has::<crate::d2::Transform>(e)
}

fn explain(world: &World, dimension: &Dimension, entities: [Entity; 2], pair: Option<Pair>) -> Vec<String> {
    let mut reasons = Vec::new();
    for e in entities {
        if !has_transform(world, dimension, e) {
            reasons.push(format!("{e:?} has no {} Transform", dimension.name));
        }
        if world.has::<Disabled>(e) {
            reasons.push(format!("{e:?} is Disabled"));
        }
    }
    if dimension.steps == 0 {
        reasons.push(format!(
            "the {} physics hasn't run yet: {} turns it on, and it steps with each simulation tick",
            dimension.name, dimension.turned_on_by
        ));
        return reasons;
    }
    if dimension.paused {
        reasons.push(format!("the {} physics is paused (pause)", dimension.name));
    }
    let Some(Pair {
        sides: [a, b],
        distance,
        touching,
    }) = pair
    else {
        if reasons.is_empty() {
            reasons.push("one of them came after the last physics step: ask again after the next".into());
        }
        return reasons;
    };
    let [ea, eb] = entities;
    let sensor = match (a.sensor, b.sensor) {
        (false, false) => None,
        (true, true) => Some("both are sensors: they report the touch and block nothing".to_string()),
        (one, _) => {
            let which = if one { ea } else { eb };
            Some(format!(
                "{which:?} is a sensor: it reports the touch and blocks nothing"
            ))
        }
    };
    if touching && reasons.is_empty() {
        reasons.push("they touch now".into());
        reasons.extend(sensor);
        return reasons;
    }

    let layers = world.get_resource::<CollisionLayers>();
    for (e, side) in [(ea, &a), (eb, &b)] {
        if let (Some(name), Some(layers)) = (side.layer.name(), layers)
            && let Err(why) = layers.declared(name)
        {
            reasons.push(format!("{e:?} is on \"default\": {why}"));
        }
        if side.empty {
            reasons.push(format!(
                "{e:?} has a collider without a size, or its collision mesh was freed"
            ));
        }
        if side.streamed_out {
            reasons.push(format!("{e:?} is switched off: no ColliderFocus is near it"));
        }
    }
    if !a.empty && !b.empty && !a.groups.touches(b.groups) {
        reasons.push(match (a.layer.name(), b.layer.name()) {
            (Some(a), Some(b)) if a == b => format!("colliders on the layer {a:?} pass through each other"),
            (Some(a), Some(b)) => format!("the layers {a:?} and {b:?} pass through each other"),
            _ => {
                let deaf = |from: &Side, to: &Side| from.groups.filter & to.groups.memberships == 0;
                let mut sides = Vec::new();
                for (e, side, other, to) in [(ea, &a, &b, eb), (eb, &b, &a, ea)] {
                    if deaf(side, other) {
                        sides.push(format!("the filter of {e:?} has none of the groups {to:?} is in"));
                    }
                }
                sides.join(", and ")
            }
        });
    }
    if !a.sensor && !b.sensor {
        match (a.kind, b.kind) {
            (BodyKind::Dynamic, _) | (_, BodyKind::Dynamic) => {}
            (BodyKind::Fixed, BodyKind::Fixed) => {
                reasons.push("both are fixed bodies, which never move: one has to be dynamic".into());
            }
            _ if a.character || b.character => {
                let e = if a.character { ea } else { eb };
                reasons.push(format!(
                    "{e:?} is a character: it stops just short of what doesn't give way, so there is no collision; `grounded` says that it stands"
                ));
            }
            _ => reasons.push(
                "neither is moved by collisions: a kinematic body meets a fixed or kinematic one only if one of them is a sensor"
                    .into(),
            ),
        }
    }
    if a.one_way || b.one_way {
        let e = if a.one_way { ea } else { eb };
        reasons.push(format!(
            "{e:?} is one-way: bodies pass unless they come from its solid side"
        ));
    }
    let far = distance > 0.0;
    if far {
        let mut text = format!("their colliders are {} {} apart", short(distance), dimension.unit);
        for (e, side) in [(ea, &a), (eb, &b)] {
            if side.offset > 0.0 {
                let offset = short(side.offset);
                text += &format!("; that of {e:?} is {offset} {} off its transform", dimension.unit);
            }
        }
        reasons.push(text);
    }
    for (e, side, other, to) in [(ea, &a, &b, eb), (eb, &b, &a, ea)] {
        // Fixed colliders are never jumped over: every body is swept against them.
        if side.kind == BodyKind::Dynamic
            && !side.ccd
            && other.kind != BodyKind::Fixed
            && side.step > other.thickness + side.thickness
        {
            reasons.push(format!(
                "{e:?} moves {} {} in a step and may jump over {to:?}: set `ccd` on its RigidBody",
                short(side.step),
                dimension.unit
            ));
        }
    }
    if reasons.is_empty() {
        reasons.push("nothing keeps them apart: they touch in the next step".into());
    }
    reasons.extend(sensor);
    reasons
}

/// `x` with as many digits as say something.
fn short(x: f32) -> String {
    let digits = if x >= 100.0 {
        0
    } else if x >= 1.0 {
        1
    } else {
        3
    };
    format!("{x:.digits$}")
}
