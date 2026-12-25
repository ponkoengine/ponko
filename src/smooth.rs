//! Drawing what a game moves itself between two ticks: [`SmoothMotion`].
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::smooth::SmoothMotion;
//!
//! fn spawn_ghost(ctx: &mut Ctx, picture: Texture) {
//!     // A system of the game moves it each tick; frames draw it in between.
//!     ctx.world.spawn((d2::Transform::default(), Sprite::new(picture), SmoothMotion));
//! }
//! ```
//!
//! Maturity: [experimental](https://ponko.dev/guide/maturity.html#modules).

#![deny(missing_docs)]

use glam::Vec2;
use ponko_ecs::{Component, Entity, With, World};

use crate::d2::Transform as T2;
use crate::hierarchy::{Blended, Drawn, DrawnPoses, draw_children_at};
#[cfg(feature = "3d")]
use crate::three::Transform3D as T3;

/// Drawn smoothly though a simulation system moves it: put it on what your
/// own [`sim_system`](crate::game::Game::sim_system)s move, turn or scale
/// without physics.
///
/// Simulation systems run 60 times a second. On a 144 Hz display something
/// moved by one stands still for two or three frames and then jumps. With
/// `SmoothMotion`, frames draw it between where the last two ticks left it, as
/// [physics bodies](crate::systems::interpolate_physics) are, in 2D and 3D.
/// What is attached to it goes with it, and so does a camera that a frame
/// system points at it.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::d2::Transform;
///
/// #[derive(Component)]
/// struct Player;
///
/// let game = Game::new("Walk", 800, 600)
///     .sim_system(|ctx: &mut Ctx| {
///         let step = 200.0 * ctx.time.dt();
///         ctx.world
///             .query::<(&mut Transform, &Player)>()
///             .for_each(|(t, _)| t.position.x += step);
///     })
///     .setup(|ctx| {
///         ctx.world.spawn((Player, Transform::default(), SmoothMotion));
///     });
/// # game.run_headless(2);
/// ```
///
/// Only frames see the pose in between: ticks, saves and the checks of
/// lockstep and rollback games have the exact one. A teleport is drawn at
/// once: a move that is more than four times as long as the entity moved in
/// a tick before counts as one. So is a transform that a frame system wrote.
/// A physics body needs no `SmoothMotion`: physics draws it smoothly.
///
/// Reflected as `SmoothMotion`, so scenes, prefabs and saves can have it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Component, serde::Serialize, serde::Deserialize)]
pub struct SmoothMotion;

/// A move this many times as long as the ones before is a teleport.
const TELEPORT: f32 = 4.0;

/// Where the last tick took one entity.
#[derive(Clone, Copy)]
struct Step<T> {
    entity: Entity,
    from: T,
    to: T,
    /// The longest moves lately, in units a tick; infinite until it moved.
    pace: f32,
    /// How far the last tick moved it.
    moved: f32,
    teleported: bool,
}

/// The steps of the smooth entities, by entity index: a resource.
struct Steps<T>(Vec<Option<Step<T>>>);

/// A transform that can be drawn between two ticks.
trait Between: Blended {
    fn distance(&self, other: &Self) -> f32;
    fn between(from: &Self, to: &Self, alpha: f32) -> Self;
}

/// A blend of two scales. A flip (`scale.x = -1.0` to face left) has nothing
/// in between: the sprite would be drawn thin.
macro_rules! scale_between {
    ($from:expr, $to:expr, $alpha:expr) => {
        if ($from * $to).min_element() > 0.0 {
            $from.lerp($to, $alpha)
        } else {
            $to
        }
    };
}

impl Between for T2 {
    fn distance(&self, other: &Self) -> f32 {
        self.position.distance(other.position)
    }
    fn between(from: &Self, to: &Self, alpha: f32) -> Self {
        // The short way round.
        let turn = Vec2::from_angle(from.rotation).angle_to(Vec2::from_angle(to.rotation));
        Self {
            position: from.position.lerp(to.position, alpha),
            rotation: to.rotation - turn * (1.0 - alpha),
            scale: scale_between!(from.scale, to.scale, alpha),
        }
    }
}

#[cfg(feature = "3d")]
impl Between for T3 {
    fn distance(&self, other: &Self) -> f32 {
        self.position.distance(other.position)
    }
    fn between(from: &Self, to: &Self, alpha: f32) -> Self {
        Self {
            position: from.position.lerp(to.position, alpha),
            rotation: from.rotation.slerp(to.rotation, alpha),
            scale: scale_between!(from.scale, to.scale, alpha),
        }
    }
}

/// Runs `$f::<T>($args)` for the 2D and the 3D transform.
macro_rules! each_kind {
    ($f:ident($($arg:expr),*)) => {
        $f::<T2>($($arg),*);
        #[cfg(feature = "3d")]
        $f::<T3>($($arg),*);
    };
}

/// Before the systems of a tick: puts back what the last frame drew between
/// two ticks, and notes where the smooth entities are.
pub(crate) fn begin_tick(world: &mut World) {
    each_kind!(undraw(world));
    each_kind!(begin(world));
}

/// After the systems of a tick: notes where they took the smooth entities.
pub(crate) fn end_tick(world: &mut World) {
    each_kind!(end(world));
}

/// Before the frame systems: draws the smooth entities `alpha` of the way
/// between the last two ticks.
pub(crate) fn draw(world: &mut World, alpha: f32) {
    each_kind!(undraw(world));
    if (0.0..1.0).contains(&alpha) {
        each_kind!(draw_between(world, alpha));
    }
}

/// Puts back what the last frame drew between two ticks.
pub(crate) fn take_back(world: &mut World) {
    each_kind!(undraw(world));
}

/// Moves the notes with the world, for [`origin::shift`](crate::origin::shift).
#[cfg(feature = "3d")]
pub(crate) fn shift_origin(world: &mut World, delta: glam::Vec3) {
    if let Some(Steps(steps)) = world.get_resource_mut::<Steps<T3>>() {
        for step in steps.iter_mut().flatten() {
            step.from.position -= delta;
            step.to.position -= delta;
        }
    }
}

/// The world went back in time: from here on nothing has moved yet.
pub(crate) fn rest(world: &mut World) {
    each_kind!(begin(world));
}

fn undraw<T: Blended>(world: &mut World) {
    DrawnPoses::<T>::undraw(world);
}

fn begin<T: Between>(world: &mut World) {
    if world.get_resource::<Steps<T>>().is_none() {
        if world
            .query::<&T>()
            .filter::<With<SmoothMotion>>()
            .iter()
            .next()
            .is_none()
        {
            return;
        }
        world.insert_resource(Steps::<T>(Vec::new()));
    }
    world.resource_scope::<Steps<T>, _>(|world, Steps(steps)| {
        world
            .query::<(Entity, &T)>()
            .filter::<With<SmoothMotion>>()
            .for_each(|(entity, &t)| {
                let i = entity.index() as usize;
                if steps.len() <= i {
                    steps.resize(i + 1, None);
                }
                let last = steps[i].filter(|s| s.entity == entity);
                steps[i] = Some(Step {
                    entity,
                    from: t,
                    to: t,
                    pace: last.map_or(f32::INFINITY, |s| s.pace),
                    moved: last.map_or(0.0, |s| s.moved),
                    teleported: false,
                });
            });
    });
}

fn end<T: Between>(world: &mut World) {
    if world.get_resource::<Steps<T>>().is_none() {
        return;
    }
    world.resource_scope::<Steps<T>, _>(|world, Steps(steps)| {
        world
            .query::<(Entity, &T)>()
            .filter::<With<SmoothMotion>>()
            .for_each(|(entity, &t)| {
                // One spawned in this tick is drawn from the next one on.
                let step = steps.get_mut(entity.index() as usize).and_then(Option::as_mut);
                let Some(step) = step.filter(|s| s.entity == entity) else {
                    return;
                };
                step.to = t;
                let moved = step.from.distance(&t);
                step.teleported = moved > TELEPORT * step.pace.max(step.moved);
                if !step.teleported && moved > 0.0 {
                    let pace = if step.pace.is_finite() { step.pace * 0.99 } else { 0.0 };
                    step.pace = pace.max(moved);
                }
                step.moved = moved;
            });
    });
}

fn draw_between<T: Between>(world: &mut World, alpha: f32) {
    if world.get_resource::<Steps<T>>().is_none() {
        return;
    }
    if world.get_resource::<DrawnPoses<T>>().is_none() {
        DrawnPoses::<T>::install(world);
    }
    world.resource_scope::<Steps<T>, _>(|world, Steps(steps)| {
        world.resource_scope::<DrawnPoses<T>, _>(|world, DrawnPoses(drawn)| {
            for step in steps.iter().flatten() {
                if step.teleported || step.from == step.to || !world.has::<SmoothMotion>(step.entity) {
                    continue;
                }
                let Some(t) = world.get_mut::<T>(step.entity) else {
                    continue;
                };
                if *t != step.to {
                    continue; // a frame system wrote it since: drawn as it is
                }
                let now = T::between(&step.from, &step.to, alpha);
                *t = now;
                drawn.push(Drawn {
                    entity: step.entity,
                    stepped: step.to,
                    drawn: now,
                });
                draw_children_at(world, step.entity, now, drawn);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hierarchy::WorldHierarchy;
    use glam::vec2;

    /// A tick that moves `e` by `by`.
    fn tick(world: &mut World, e: Entity, by: f32) {
        begin_tick(world);
        world.get_mut::<T2>(e).unwrap().position.x += by;
        world.update_hierarchy();
        end_tick(world);
    }

    fn x(world: &World, e: Entity) -> f32 {
        world.get::<T2>(e).unwrap().position.x
    }

    #[test]
    fn frames_draw_between_two_ticks_and_ticks_see_exact_positions() {
        let mut world = World::new();
        let e = world.spawn((T2::default(), SmoothMotion));
        let hat = crate::attach::Attached::to(e).offset(vec2(0.0, -8.0));
        let hat = world.spawn((T2::default(), hat));
        tick(&mut world, e, 10.0);
        for (alpha, at) in [(0.0, 0.0), (0.25, 2.5), (0.75, 7.5)] {
            draw(&mut world, alpha);
            assert_eq!((x(&world, e), x(&world, hat)), (at, at));
        }
        let stepped = DrawnPoses::<T2>::stepped(&world);
        assert_eq!(stepped[&e].position.x, 10.0, "what a save made in a frame has");
        tick(&mut world, e, 10.0);
        assert_eq!((x(&world, e), x(&world, hat)), (20.0, 20.0));
        draw(&mut world, 0.5);
        assert_eq!(x(&world, e), 15.0);
        // A frame without a tick in it, after a frame system moved it.
        world.get_mut::<T2>(e).unwrap().position.x = 99.0;
        draw(&mut world, 0.75);
        assert_eq!(x(&world, e), 99.0, "a frame's own write is kept");
    }

    #[test]
    fn a_teleport_is_drawn_at_once_and_a_new_speed_soon() {
        let mut world = World::new();
        let e = world.spawn((T2::default(), SmoothMotion));
        for _ in 0..3 {
            tick(&mut world, e, 2.0);
        }
        tick(&mut world, e, 500.0);
        draw(&mut world, 0.5);
        assert_eq!(x(&world, e), 506.0);
        // It stands, is respawned elsewhere, and walks on.
        tick(&mut world, e, 0.0);
        tick(&mut world, e, -500.0);
        draw(&mut world, 0.5);
        assert_eq!(x(&world, e), 6.0);
        tick(&mut world, e, 2.0);
        draw(&mut world, 0.5);
        assert_eq!(x(&world, e), 7.0);
        // Ten times as fast from now on.
        tick(&mut world, e, 20.0);
        tick(&mut world, e, 20.0);
        draw(&mut world, 0.5);
        assert_eq!(x(&world, e), 38.0);
    }

    #[test]
    fn a_turn_goes_the_short_way_and_a_flip_has_nothing_in_between() {
        let from = T2::default().rotated(3.0);
        let mut to = T2::default().rotated(-3.0);
        to.scale.x = -1.0;
        let half = T2::between(&from, &to, 0.5);
        let up = Vec2::from_angle(half.rotation);
        assert!(up.distance(Vec2::NEG_X) < 1e-3, "{up}");
        assert_eq!(half.scale, to.scale);
        assert_eq!(T2::between(&from, &to, 1.0).rotation, to.rotation);
    }
}
