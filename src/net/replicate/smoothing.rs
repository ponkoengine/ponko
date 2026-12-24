//! What is drawn beside what is simulated: components shown between two
//! values without code of their own, and the corrections of a predicted one
//! fading instead of jumping ([`Replication::smooth_corrections`]).
//!
//! [`Replication::smooth_corrections`]: super::Replication::smooth_corrections

use ponko_ecs::{Component, Entity, World};

use super::fields::{Fields, Replicate};
use crate::net::Interpolate;

/// The most floats a component shown smoothly may have.
pub(crate) const FLOATS: usize = 32;
/// The floats of a component, in the order of its fields.
pub(crate) type Floats = [f32; FLOATS];

/// How many floats a `T` has: positions, speeds, angles, rotations.
pub(crate) fn floats_in<T: Replicate>() -> usize {
    let mut n = 0;
    T::default().fields(&mut Fields::floats(&mut [0.0; FLOATS], &mut n));
    n
}

fn floats_of<T: Replicate>(value: &T) -> Floats {
    let mut out = [0.0; FLOATS];
    value.clone().fields(&mut Fields::floats(&mut out, &mut 0));
    out
}

/// What to add to the floats of `from` to get those of `to`, angles the
/// short way round.
fn way<T: Replicate>(from: &T, to: &T) -> Floats {
    let to = floats_of(to);
    let mut out = [0.0; FLOATS];
    from.clone().fields(&mut Fields::way(&to, &mut out));
    out
}

/// Sets the floats of `value`: `t` of the way from `a` to its own, angles
/// the short way round, and `offset` on top.
fn blend<T: Replicate>(value: &mut T, a: &Floats, t: f32, offset: &Floats) {
    value.fields(&mut Fields::blend(a, t, offset));
}

/// Shows a component between the values received, every float of it. What
/// isn't a float changes when its time has come.
#[derive(Clone, Copy)]
pub(crate) struct Between<T>(pub(crate) T);

impl<T: Replicate + Copy> Interpolate for Between<T> {
    fn interpolate(a: &Self, b: &Self, _span: f32, t: f32) -> Self {
        // `b`'s floats, and `a`'s everything else.
        let from = floats_of(&a.0);
        let to = floats_of(&b.0);
        let mut mixed = a.0;
        mixed.fields(&mut Fields::blend_to(&from, &to, t));
        Self(mixed)
    }
    fn extrapolate(prev: &Self, last: &Self, span: f32, ahead: f32) -> Self {
        let mut on = last.0;
        if span > 0.0 {
            let (from, to) = (floats_of(&prev.0), floats_of(&last.0));
            on.fields(&mut Fields::blend_to(&from, &to, 1.0 + ahead / span));
        }
        Self(on)
    }
}

/// Event, on the client: the server put something of this player's elsewhere
/// than it was predicted (a push, a teleport, a door that closed). Told for
/// every [`predicted`](super::Replication::predicted) component, smoothed or
/// not.
///
/// ```
/// use ponko::net::Corrected;
/// use ponko::prelude::*;
/// fn feel_the_push(ctx: &mut Ctx) {
///     for hit in ctx.events.read::<Corrected>() {
///         if hit.distance > 1.0 {
///             ctx.camera.shake(0.2);
///         }
///     }
/// }
/// # let _ = Game::new("t", 1, 1).sim_system(feel_the_push);
/// ```
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[non_exhaustive]
pub struct Corrected {
    /// Whose component it was.
    #[serde(skip)]
    pub entity: Entity,
    /// The component's name.
    pub component: String,
    /// How far it was off, as [`position`](super::Replication::position)
    /// measures; 0 if only something else differed (a speed, a flag).
    pub distance: f32,
}

/// How corrections fade.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fade {
    pub(crate) seconds: f32,
    pub(crate) farthest: f32,
}

/// Component on what is predicted here: the simulated value, while the
/// component itself has the drawn one.
#[derive(Component)]
#[component(no_reflect)]
pub(crate) struct Drawn<S: Send + Sync + 'static> {
    /// Since the last tick, and what the world held after the last frame.
    now: S,
    drawn: Option<S>,
    /// The floats one tick earlier.
    before: Floats,
    /// What is left of the corrections.
    offset: Floats,
}

impl<S: Replicate + Component + PartialEq> Drawn<S> {
    fn new(now: S) -> Self {
        Self {
            before: floats_of(&now),
            offset: [0.0; FLOATS],
            drawn: None,
            now,
        }
    }
}

/// Before anything reads the simulation: every `S` has its simulated value
/// again, unless the game wrote another one since the last frame.
pub(crate) fn undraw<S: Replicate + Component + PartialEq>(world: &mut World) {
    world.query::<(&mut S, &mut Drawn<S>)>().for_each(|(s, d)| {
        if d.drawn.take().is_some_and(|drawn| *s == drawn) {
            *s = d.now.clone();
        }
    });
}

/// After a tick: what was simulated now, and what one tick earlier.
pub(crate) fn ticked<S: Replicate + Component + PartialEq>(world: &mut World, e: Entity) {
    let Some(now) = world.get::<S>(e).cloned() else { return };
    if let Some(d) = world.get_mut::<Drawn<S>>(e) {
        d.before = floats_of(&d.now);
        d.now = now;
    } else {
        world.insert(e, Drawn::new(now));
        // It would draw the same transform between the same ticks.
        if is_transform::<S>() {
            world.remove::<crate::smooth::SmoothMotion>(e);
        }
    }
}

pub(super) fn is_transform<S: 'static>() -> bool {
    let s = std::any::TypeId::of::<S>();
    #[cfg(feature = "3d")]
    if s == std::any::TypeId::of::<crate::d3::Transform>() {
        return true;
    }
    s == std::any::TypeId::of::<crate::d2::Transform>()
}

/// The server moved `e` by `distance`, from `was` to `is`: what is drawn
/// stays where it was and catches up, unless that is too far.
pub(crate) fn corrected<S: Replicate + Component + PartialEq>(
    world: &mut World,
    e: Entity,
    was: &S,
    is: &S,
    distance: f32,
    fade: Fade,
) {
    let Some(d) = world.get_mut::<Drawn<S>>(e) else { return };
    d.now = is.clone();
    if distance > fade.farthest || fade.seconds <= 0.0 {
        d.offset = [0.0; FLOATS];
        d.before = floats_of(is);
        return;
    }
    let away = way(is, was);
    for i in 0..FLOATS {
        d.offset[i] += away[i];
        d.before[i] -= away[i];
    }
}

/// Every frame, `alpha` of the way through the running tick and `dt`
/// seconds after the last frame: every `S` gets the value to draw.
pub(crate) fn draw<S: Replicate + Component + PartialEq>(world: &mut World, alpha: f32, dt: f32, fade: Fade) {
    // After `seconds`, a twentieth is left.
    let keep = (-3.0 * dt / fade.seconds.max(f32::EPSILON)).exp();
    world.query::<(&mut S, &mut Drawn<S>)>().for_each(|(s, d)| {
        if d.drawn.as_ref().is_some_and(|drawn| drawn != s) {
            // The game wrote another one meanwhile.
            *d = Drawn::new(s.clone());
        }
        for left in &mut d.offset {
            *left *= keep;
            if left.abs() < 1e-5 {
                *left = 0.0;
            }
        }
        let mut value = d.now.clone();
        blend(&mut value, &d.before, alpha, &d.offset);
        d.drawn = Some(value.clone());
        *s = value;
    });
}

/// How far `was` is from `is` where the game named no position: the
/// biggest difference of a float.
pub(crate) fn farthest_float<S: Replicate>(was: &S, is: &S) -> f32 {
    way(is, was).into_iter().map(f32::abs).fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::Quantize;
    use glam::{Quat, Vec2, Vec3, vec2};
    use std::f32::consts::{PI, TAU};

    #[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
    struct Crab {
        at: Vec2,
        angle: f32,
        facing: Quat,
        claws: u8,
    }
    impl Replicate for Crab {
        fn fields(&mut self, f: &mut Fields<'_>) {
            f.vec2("at", &mut self.at, Quantize::Exact);
            f.f32("angle", &mut self.angle, Quantize::Angle { bits: 12 });
            f.quat("facing", &mut self.facing, Quantize::Bits(10));
            f.u8("claws", &mut self.claws, Quantize::Exact);
        }
    }
    fn crab(x: f32) -> Crab {
        Crab {
            at: vec2(x, 0.0),
            claws: x as u8,
            ..Crab::default()
        }
    }
    const FADE: Fade = Fade {
        seconds: 0.1,
        farthest: 5.0,
    };

    #[test]
    fn a_component_is_shown_between_two_values_without_code_of_its_own() {
        assert_eq!(floats_in::<Crab>(), 7);
        let (mut a, mut b) = (crab(1.0), crab(3.0));
        (a.angle, b.angle) = (TAU - 0.2, 0.2);
        b.facing = Quat::from_rotation_y(PI / 2.0);
        let half = Between::interpolate(&Between(a), &Between(b), 0.1, 0.5).0;
        assert_eq!((half.at, half.claws), (vec2(2.0, 0.0), 1));
        assert!(
            (half.angle.rem_euclid(TAU) - 0.0).abs().min((half.angle - TAU).abs()) < 1e-3,
            "the short way"
        );
        assert!((half.facing * Vec3::Z).distance(Quat::from_rotation_y(PI / 4.0) * Vec3::Z) < 1e-3);
    }

    #[test]
    fn a_push_fades_while_the_simulation_is_right_at_once() {
        let mut world = World::new();
        let e = world.spawn((crab(0.0),));
        ticked::<Crab>(&mut world, e);
        world.get_mut::<Crab>(e).unwrap().at.x = 1.0;
        ticked::<Crab>(&mut world, e);
        draw::<Crab>(&mut world, 0.5, 0.0, FADE);
        assert_eq!(world.get::<Crab>(e).unwrap().at.x, 0.5, "between two ticks");
        undraw::<Crab>(&mut world);
        assert_eq!(world.get::<Crab>(e).unwrap().at.x, 1.0, "the simulation's own value");

        // The server says 3 where 1 was predicted.
        *world.get_mut::<Crab>(e).unwrap() = crab(3.0);
        corrected(&mut world, e, &crab(1.0), &crab(3.0), 2.0, FADE);
        draw::<Crab>(&mut world, 1.0, 0.0, FADE);
        assert_eq!(world.get::<Crab>(e).unwrap().at.x, 1.0, "drawn where it was");
        undraw::<Crab>(&mut world);
        assert_eq!(world.get::<Crab>(e).unwrap().at.x, 3.0, "simulated where it is");
        let mut last = 1.0;
        for frame in 1..=60 {
            draw::<Crab>(&mut world, 1.0, 1.0 / 144.0, FADE);
            let x = world.get::<Crab>(e).unwrap().at.x;
            assert!(x >= last && x - last < 0.4, "frame {frame}: {last} to {x}");
            last = x;
            undraw::<Crab>(&mut world);
        }
        assert_eq!(last, 3.0);

        // A teleport is one.
        *world.get_mut::<Crab>(e).unwrap() = crab(100.0);
        corrected(&mut world, e, &crab(3.0), &crab(100.0), 97.0, FADE);
        draw::<Crab>(&mut world, 0.5, 0.0, FADE);
        assert_eq!(world.get::<Crab>(e).unwrap().at.x, 100.0);
    }

    #[test]
    fn what_a_game_writes_between_ticks_stays() {
        let mut world = World::new();
        let e = world.spawn((crab(0.0),));
        ticked::<Crab>(&mut world, e);
        draw::<Crab>(&mut world, 0.5, 0.0, FADE);
        world.get_mut::<Crab>(e).unwrap().at.x = 40.0;
        undraw::<Crab>(&mut world);
        assert_eq!(world.get::<Crab>(e).unwrap().at.x, 40.0);
    }
}
