//! "Press E": things that can be used, who uses them, and the prompt over
//! the one that is meant: [`Usable`], [`Uses`] and [`Used`].
//!
//! **Maturity: tested**, no guide chapter. Game: none. Tests: `tests/interact.rs`. Platforms:
//! Linux, macOS and Windows, headless (the workspace tests in the list of checks). Graphics: not
//! covered by an image test. Missing: a reference game that uses it.
//!
//! See [Doors, chests and people](https://ponko.dev/guide/cookbook/gameplay.html#doors-chests-and-people) in the guide.
//!
//! ```
//! use ponko::prelude::*;
//!
//! #[derive(Component)]
//! struct Chest;
//!
//! fn setup(ctx: &mut Ctx) {
//!     ctx.world.spawn((d2::Transform::at(vec2(30.0, 0.0)), Chest, Usable::new("Open")));
//!     ctx.world.spawn((d2::Transform::default(), Uses::on("interact")));
//! }
//!
//! fn open_chests(ctx: &mut Ctx) {
//!     for used in ctx.events.read::<Used>() {
//!         if ctx.world.has::<Chest>(used.thing) {
//!             ctx.commands.despawn(used.thing);
//!         }
//!     }
//! }
//! # Game::new("t", 1, 1).setup(setup).sim_system(open_chests).run_headless(2);
//! ```
//!
//! At the start of every tick the engine looks, for each entity with
//! [`Uses`], at the [`Usable`]s within reach and picks one: the nearest to
//! where the user looks, weighted by the distance, and never one behind
//! something solid. The one picked last is kept until another is clearly
//! better, so the prompt doesn't jump. It works in 2D and in 3D, with the
//! `Transform` the user has.
#![deny(missing_docs)]

use glam::{Vec2, Vec3};
use ponko_ecs::{Component, Entity, World};
use serde::{Deserialize, Serialize};

use crate::ctx::Ctx;
use crate::spatial::SpatialGrid;
use crate::ui::{UiId, UiLayout, UiLive, UiTween};

/// How far a thing can be used from without [`Usable::within`], in 3D.
#[cfg(feature = "3d")]
const REACH_3D: f32 = 2.0;
/// The same in 2D, in world pixels.
const REACH_2D: f32 = 48.0;
/// What the last choice's score is multiplied with: others must be a fifth
/// better.
const KEEP: f32 = 0.8;
/// How much worse a thing gets with its angle from where the user looks.
const ASIDE: f32 = 4.0;
/// With a view (first person) things farther than this from its middle
/// aren't meant: the cosine of 60 degrees.
const IN_VIEW: f32 = 0.5;

/// Something that can be used: a door, a chest, a lever, a person to talk
/// to. Someone with [`Uses`] near it sees "`[E]` Open" over it, and pressing
/// the button sends [`Used`].
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, chest: Entity, empty: bool) {
/// ctx.world.insert(chest, Usable::new("Open").within(60.0));
/// // Later: an empty chest offers nothing.
/// if let Some(usable) = ctx.world.get_mut::<Usable>(chest) {
///     usable.enabled = !empty;
/// }
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Component)]
#[serde(default)]
pub struct Usable {
    /// What the prompt says: "Open". Also a key of the string tables
    /// ([`Strings`](crate::locale::Strings)).
    pub text: String,
    /// How far away its user may be, from one `Transform`'s position to the
    /// other's; 0 (the default) is 2 units in 3D and 48 pixels in 2D.
    #[field(range = 0.0..=1000.0, handle = "radius")]
    pub within: f32,
    /// Seconds the button must be held; 0 (the default) uses it at once.
    #[field(range = 0.0..=10.0, unit = "s")]
    pub hold: f32,
    /// How high above its position the prompt stands, in world units; `None`
    /// (the default) is just above its collider, or a usual height without
    /// one. In first person somebody without a collider is also as high as
    /// this: looking at the face is enough.
    pub height: Option<f32>,
    /// Offered through walls as well: a switch behind glass.
    pub through_walls: bool,
    /// `false`: nothing to do here now.
    pub enabled: bool,
}

impl Default for Usable {
    fn default() -> Self {
        Self {
            text: String::new(),
            within: 0.0,
            hold: 0.0,
            height: None,
            through_walls: false,
            enabled: true,
        }
    }
}

impl Usable {
    /// Can be used, with `text` in the prompt: "Open", "Talk", or a key of
    /// the string tables.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            ..Self::default()
        }
    }

    /// Usable from this far away.
    #[must_use]
    pub fn within(self, distance: f32) -> Self {
        Self {
            within: distance,
            ..self
        }
    }

    /// The button must be held for `seconds`; the prompt fills up meanwhile.
    #[must_use]
    pub fn hold(self, seconds: f32) -> Self {
        Self { hold: seconds, ..self }
    }

    /// Puts the prompt this high above its position.
    #[must_use]
    pub fn height(self, height: f32) -> Self {
        Self {
            height: Some(height),
            ..self
        }
    }

    /// Also usable with a wall in between.
    #[must_use]
    pub fn through_walls(self) -> Self {
        Self {
            through_walls: true,
            ..self
        }
    }

    /// Whether it can be used now.
    #[must_use]
    pub fn enabled(self, enabled: bool) -> Self {
        Self { enabled, ..self }
    }

    fn reach(&self, usual: f32) -> f32 {
        if self.within > 0.0 { self.within } else { usual }
    }
}

/// Uses things: put it on the player's character. The engine keeps
/// [`target`](Self::target), the [`Usable`] that is meant right now, shows
/// the prompt over it, and sends [`Used`] when the button is pressed.
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, hero: Entity) {
/// ctx.world.insert(hero, Uses::on("interact")); // the action's name
/// # }
/// ```
///
/// Where the user looks decides between things that are near each other:
///
/// - in 3D with a [`FirstPersonCamera`](https://ponko.dev/guide/3d-camera.html#camera-rigs) that follows this entity
///   ([`CameraTarget`](crate::camera::CameraTarget)): where the camera
///   looks, and only what is in front of it counts;
/// - otherwise in 3D: the front of its model (+Z);
/// - in 2D: the way it moved last;
/// - or what you set in [`looking`](Self::looking).
///
/// Online the server picks and sends [`Used`]: set [`down`](Self::down), and
/// in first person [`looking`](Self::looking), from the player's input there.
/// On the player's own machine give the character a `Uses` too: it shows the
/// prompt. With rollback every machine sets both from the inputs they share.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Component)]
#[serde(default)]
#[non_exhaustive]
pub struct Uses {
    /// The action that uses things. Its key or button is in the prompt.
    pub action: String,
    /// Which player this is on a shared screen, from 0.
    ///
    /// The prompt shows the button of [their device](crate::input::Input::player_device) and
    /// stands in their view, the main camera for 0 and `views[player - 1]`
    /// for the others. Its nodes in `ctx.ui` are named `interact.0.keys` and
    /// `interact.0.text`, with the player's number.
    pub player: usize,
    /// Where it looks, if the engine shouldn't work that out: only what lies
    /// that way counts. In 2D the x and y.
    #[field(read_only)]
    pub looking: Option<Vec3>,
    /// Whether the button is down, for someone whose input isn't this
    /// machine's: a player on the server, a bot. Set it every tick; `None`
    /// (the default) asks the action.
    #[field(read_only)]
    pub down: Option<bool>,
    /// No prompt: you draw your own over [`target`](Self::target).
    pub no_prompt: bool,
    /// What would be used now.
    #[field(read_only)]
    target: Option<Entity>,
    /// Seconds the button was held for the target.
    #[field(read_only, unit = "s")]
    held: f32,
    /// Whether the button was down in the last tick; `None` before the first
    /// and while a wipe covers the screen.
    #[field(read_only)]
    was_down: Option<bool>,
    /// Where it stood in the last tick (2D).
    #[field(read_only)]
    stood: Option<Vec2>,
    /// Which way it went last (2D).
    #[field(read_only)]
    went: Vec2,
}

impl Uses {
    /// Uses things with this action.
    #[must_use]
    pub fn on(action: impl Into<String>) -> Self {
        Self {
            action: action.into(),
            ..Self::default()
        }
    }

    /// The prompt is for this player on a shared screen, from 0
    /// ([`player`](Self::player)).
    #[must_use]
    pub fn player(self, player: usize) -> Self {
        Self { player, ..self }
    }

    /// It looks this way ([`looking`](Self::looking)).
    #[must_use]
    pub fn looking(self, direction: Vec3) -> Self {
        Self {
            looking: Some(direction),
            ..self
        }
    }

    /// Shows no prompt: for one you draw yourself.
    #[must_use]
    pub fn without_prompt(self) -> Self {
        Self {
            no_prompt: true,
            ..self
        }
    }

    /// What would be used now, if anything.
    #[must_use]
    pub fn target(&self) -> Option<Entity> {
        self.target
    }

    /// How many seconds the button has been held for the target, for a
    /// prompt of your own over a thing with [`Usable::hold`].
    #[must_use]
    pub fn held(&self) -> f32 {
        self.held
    }
}

/// Someone used something: read it in a simulation system. It is sent in the
/// tick of the press, before the game's systems.
///
/// ```
/// # use ponko::prelude::*;
/// # #[derive(Component)] struct Door { open: bool }
/// fn doors(ctx: &mut Ctx) {
///     for used in ctx.events.read::<Used>() {
///         if let Some(door) = ctx.world.get_mut::<Door>(used.thing) {
///             door.open = !door.open;
///         }
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Used {
    /// Who: the entity with [`Uses`].
    pub by: Entity,
    /// What: the entity with [`Usable`].
    pub thing: Entity,
}

/// One thing in a [`Things`].
#[derive(Clone, Copy)]
struct Thing {
    at: Vec3,
    reach: f32,
    /// How high it is, if it says so: [`Usable::height`].
    height: f32,
    through_walls: bool,
}

/// The things of one world of `Transform`s, by where they are.
struct Things {
    grid: SpatialGrid<Thing>,
    farthest: f32,
}

impl Default for Things {
    fn default() -> Self {
        Self {
            grid: SpatialGrid::with_data(1.0),
            farthest: 0.0,
        }
    }
}

impl Things {
    fn fill<T: Component>(&mut self, world: &mut World, usual: f32, place: impl Fn(&T) -> (Vec2, Vec3)) {
        let mut farthest: f32 = 0.0;
        let mut query = world.query::<(Entity, &T, &Usable)>();
        query.for_each(|(_, _, usable)| {
            if usable.enabled {
                farthest = farthest.max(usable.reach(usual));
            }
        });
        self.farthest = if farthest.is_finite() { farthest } else { f32::MAX };
        // A cell about as wide as the reach, so a look takes few of them.
        let cell = self.grid.cell_size();
        if farthest.is_finite() && farthest > 0.0 && !(farthest..farthest * 4.0).contains(&cell) {
            self.grid = SpatialGrid::with_data(farthest * 1.5);
        }
        self.grid.rebuild_with_data(
            query
                .iter()
                .filter(|(_, _, usable)| usable.enabled)
                .map(|(e, t, usable)| {
                    let (on_grid, at) = place(t);
                    let thing = Thing {
                        at,
                        reach: usable.reach(usual),
                        height: usable.height.unwrap_or(0.0),
                        through_walls: usable.through_walls,
                    };
                    (e, on_grid, thing)
                }),
        );
    }
}

/// A thing within reach: the best has the lowest score.
#[derive(Clone, Copy)]
struct Candidate {
    entity: Entity,
    score: f32,
    thing: Thing,
    /// The part of it that is looked at, if it is known how high it is.
    #[cfg_attr(not(feature = "physics3d"), allow(dead_code))]
    aim: Option<Vec3>,
}

/// Lists that are reused, and the prompts on the screen.
#[derive(Default)]
pub(crate) struct Interact {
    users: Vec<Entity>,
    near: Vec<Candidate>,
    flat: Things,
    #[cfg(feature = "3d")]
    deep: Things,
    #[cfg(feature = "physics")]
    hits2d: Vec<crate::d2::Hit>,
    #[cfg(feature = "physics3d")]
    hits3d: Vec<crate::d3::Hit>,
    prompts: Vec<Prompt>,
}

/// How a user stands and looks.
struct Stance {
    /// Its `Transform`'s position: distances count from here.
    at: Vec3,
    /// Where a line of sight starts.
    eye: Vec3,
    /// The way it looks; zero if that isn't known.
    look: Vec3,
    /// Only what lies that way counts.
    view: bool,
    #[cfg_attr(not(feature = "3d"), allow(dead_code))]
    deep: bool,
}

/// The start of a tick, before its systems: chooses for everyone with
/// [`Uses`], and sends [`Used`].
pub(crate) fn choose(ctx: &mut Ctx) {
    let mut lists = std::mem::take(&mut ctx.interact.users);
    lists.clear();
    lists.extend(ctx.world.query::<(Entity, &Uses)>().iter().map(|(e, _)| e));
    // In the same order on every machine, however the world stores them.
    lists.sort_unstable();
    if !lists.is_empty() {
        let mut state = std::mem::take(&mut ctx.interact);
        state
            .flat
            .fill::<crate::d2::Transform>(&mut ctx.world, REACH_2D, |t| (t.position, t.position.extend(0.0)));
        #[cfg(feature = "3d")]
        state.deep.fill::<crate::d3::Transform>(&mut ctx.world, REACH_3D, |t| {
            (Vec2::new(t.position.x, t.position.z), t.position)
        });
        for &user in &lists {
            choose_for(ctx, &mut state, user);
        }
        ctx.interact = state;
    }
    ctx.interact.users = lists;
}

fn choose_for(ctx: &mut Ctx, state: &mut Interact, user: Entity) {
    let stance = stance_of(ctx, user);
    let Some(uses) = ctx.world.get::<Uses>(user) else {
        return;
    };
    // Alone everybody's devices count, on a shared screen their own.
    let input = ctx.input.player(uses.player);
    let (tapped, held) = if ctx.input.any_players() {
        (input.action_pressed(&uses.action), input.action_down(&uses.action))
    } else {
        (
            ctx.input.action_pressed(&uses.action),
            ctx.input.action_down(&uses.action),
        )
    };
    let tapped = uses.down.is_none() && tapped;
    let is_down = uses.down.unwrap_or(held) || tapped;
    // Also a press the last tick's systems made themselves (a script, a bot).
    let pressed = tapped || is_down && uses.was_down == Some(false);
    // The keys belong to a menu while one is up.
    let ours = uses.down.is_some() || !ctx.ui.wants_keyboard();
    let (down, pressed) = (is_down && ours, pressed && ours);
    let (last, holding) = (uses.target, uses.held > 0.0 && down);

    let target = stance.and_then(|stance| {
        candidates(ctx, state, user, &stance, last);
        // While the button is held nothing else is meant.
        let kept = |c: &&Candidate| !holding || Some(c.entity) == last;
        let near = std::mem::take(&mut state.near);
        let target = near.iter().filter(kept).find(|c| sees(ctx, state, user, &stance, c));
        let target = target.map(|c| c.entity);
        state.near = near;
        target
    });

    let hold = target
        .and_then(|t| ctx.world.get::<Usable>(t))
        .map_or(0.0, |usable| usable.hold);
    let dt = ctx.time.fixed_dt();
    let Some(uses) = ctx.world.get_mut::<Uses>(user) else {
        return;
    };
    // Under a wipe the keys read as up; one held through it isn't pressed after it.
    let hidden = uses.down.is_none() && ctx.input.is_muted();
    uses.was_down = (!hidden).then_some(is_down);
    if pressed || !down || target != uses.target {
        uses.held = 0.0;
    }
    let mut used = false;
    if target.is_some() && (pressed || holding && target == uses.target) {
        uses.held += dt;
        // Within rounding of the last tick.
        used = uses.held > hold - dt * 0.01;
        if used {
            uses.held = 0.0;
        }
    }
    uses.target = target;
    // Online the server's choice counts.
    if used
        && let Some(thing) = target
        && !ctx.world.has::<crate::net::Replica>(user)
    {
        ctx.events.send(Used { by: user, thing });
    }
}

/// How `user` stands, if it is anywhere; also notes which way it goes.
fn stance_of(ctx: &mut Ctx, user: Entity) -> Option<Stance> {
    let looking = ctx.world.get::<Uses>(user)?.looking;
    let looking = looking.filter(|l| l.is_finite() && *l != Vec3::ZERO);
    #[cfg(feature = "3d")]
    if let Some(t) = ctx.world.get::<crate::d3::Transform>(user).copied() {
        if looking.is_none()
            && ctx.world.has::<crate::camera::CameraTarget>(user)
            && let Some(rig) = ctx.world.get_resource::<crate::d3::FirstPersonCamera>()
        {
            let turned = glam::Quat::from_rotation_y(rig.yaw) * glam::Quat::from_rotation_x(rig.pitch);
            return Some(Stance {
                at: t.position,
                eye: t.position + Vec3::Y * rig.height,
                look: turned * Vec3::NEG_Z,
                view: true,
                deep: true,
            });
        }
        return Some(Stance {
            at: t.position,
            eye: middle_of(ctx, user, t.position),
            look: looking.unwrap_or_else(|| t.model_forward()).normalize_or_zero(),
            view: looking.is_some(),
            deep: true,
        });
    }
    let at = ctx.world.get::<crate::d2::Transform>(user)?.position;
    let uses = ctx.world.get_mut::<Uses>(user)?;
    let went = uses.stood.map_or(Vec2::ZERO, |stood| at - stood).normalize_or_zero();
    if went != Vec2::ZERO {
        uses.went = went;
    }
    uses.stood = Some(at);
    let look = looking.map_or(uses.went, |l| l.truncate().normalize_or_zero());
    Some(Stance {
        at: at.extend(0.0),
        eye: at.extend(0.0),
        look: look.extend(0.0),
        view: looking.is_some(),
        deep: false,
    })
}

/// Fills `state.near` with what is within reach, the best first.
fn candidates(ctx: &Ctx, state: &mut Interact, user: Entity, stance: &Stance, last: Option<Entity>) {
    let near = &mut state.near;
    near.clear();
    #[cfg(feature = "3d")]
    let (things, center) = if stance.deep {
        (&state.deep, Vec2::new(stance.at.x, stance.at.z))
    } else {
        (&state.flat, stance.at.truncate())
    };
    #[cfg(not(feature = "3d"))]
    let (things, center) = (&state.flat, stance.at.truncate());
    things.grid.for_each_in_radius(center, things.farthest, |entry| {
        let thing = entry.data;
        let distance = thing.at.distance(stance.at);
        if entry.entity == user || distance.is_nan() || distance > thing.reach {
            return;
        }
        let aim = aim_at(ctx, entry.entity, &thing, stance);
        let mut way = aim.unwrap_or(thing.at) - stance.eye;
        if stance.deep && !stance.view {
            // A model looks level, whatever the height of the thing.
            way.y = 0.0;
        }
        let way = way.normalize_or_zero();
        let straight = if way == Vec3::ZERO || stance.look == Vec3::ZERO {
            1.0
        } else {
            way.dot(stance.look)
        };
        if stance.view && straight < IN_VIEW {
            return;
        }
        // Next to the feet the angle still counts a little.
        let mut score = (distance + thing.reach * 0.25) * (1.0 + ASIDE * (1.0 - straight));
        if Some(entry.entity) == last {
            score *= KEEP;
        }
        near.push(Candidate {
            entity: entry.entity,
            score,
            thing,
            aim,
        });
    });
    near.sort_unstable_by(|a, b| a.score.total_cmp(&b.score).then(a.entity.cmp(&b.entity)));
}

/// The place on a line up the middle of `e` that is nearest to where the user
/// looks: who looks somebody in the face means them, though they stand at
/// their feet. `None` if nothing says how high it is.
fn aim_at(ctx: &Ctx, e: Entity, thing: &Thing, stance: &Stance) -> Option<Vec3> {
    if !stance.view || !stance.deep {
        return None;
    }
    #[cfg_attr(not(feature = "physics3d"), allow(unused_mut))]
    let (mut foot, mut top) = (thing.at, thing.at.y + thing.height);
    #[cfg(feature = "physics3d")]
    if let Some((min, max)) = ctx.physics3d.box_of(e) {
        foot = ((min + max) * 0.5).with_y(min.y);
        top = max.y;
    }
    let _ = (ctx, e);
    if top <= foot.y {
        return None;
    }
    let level = |v: Vec3| Vec2::new(v.x, v.z).length();
    // How high the look is where the thing stands; straight up or down it
    // goes past every height.
    let rise = stance.look.y / level(stance.look).max(1e-6);
    let y = stance.eye.y + rise * level(foot - stance.eye);
    // Not `clamp`, which panics on a height that isn't a number.
    Some(foot.with_y(y.max(foot.y).min(top)))
}

/// The middle of `e`'s collider, or of a body of usual size at `at`.
#[cfg(feature = "3d")]
fn middle_of(ctx: &Ctx, e: Entity, at: Vec3) -> Vec3 {
    #[cfg(feature = "physics3d")]
    if let Some((min, max)) = ctx.physics3d.box_of(e) {
        return (min + max) * 0.5;
    }
    let _ = (ctx, e);
    at + Vec3::Y * 0.5
}

/// Whether nothing solid is between the user and `to`.
#[cfg_attr(not(any(feature = "physics", feature = "physics3d")), allow(unused_variables))]
fn sees(ctx: &Ctx, state: &mut Interact, user: Entity, stance: &Stance, to: &Candidate) -> bool {
    if to.thing.through_walls {
        return true;
    }
    // Lines end a little before the thing: it may hang on a wall.
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    const SHORT: f32 = 0.95;
    #[cfg(feature = "physics3d")]
    if stance.deep {
        let hits = &mut state.hits3d;
        let middle = middle_of(ctx, to.entity, to.thing.at);
        // Half hidden is still seen: a head over a counter.
        return [Some(middle), to.aim].into_iter().flatten().any(|part| {
            let line = part - stance.eye;
            ctx.physics3d
                .cast_ray_all(stance.eye, line, line.length() * SHORT, Default::default(), hits);
            // Up to its own collider; a line that starts inside something
            // (feet in the ground) isn't stopped by it.
            hits.iter()
                .filter(|h| h.normal != Vec3::ZERO && !crate::hierarchy::hangs_off(&ctx.world, h.entity, user))
                .map(|h| h.entity)
                .next()
                .is_none_or(|first| crate::hierarchy::hangs_off(&ctx.world, first, to.entity))
        });
    }
    #[cfg(feature = "physics")]
    if !stance.deep {
        let (eye, at) = (stance.eye.truncate(), to.thing.at.truncate());
        let line = at - eye;
        let hits = &mut state.hits2d;
        ctx.physics
            .cast_ray_all(eye, line, line.length() * SHORT, Default::default(), hits);
        return hits
            .iter()
            .filter(|h| h.normal != Vec2::ZERO && !crate::hierarchy::hangs_off(&ctx.world, h.entity, user))
            .map(|h| h.entity)
            .next()
            .is_none_or(|first| crate::hierarchy::hangs_off(&ctx.world, first, to.entity));
    }
    true
}

/// The prompt of one user.
struct Prompt {
    user: Entity,
    root: UiId,
    /// Stands with the middle of its lower edge at the thing.
    stand: UiId,
    keys: UiId,
    text: UiId,
    bar: UiId,
    /// What it shows, so nothing is done again while that stays.
    thing: Option<Entity>,
    action: String,
    said: String,
    at: Vec2,
    held: f32,
}

/// Before the UI is drawn: a prompt over what each user would use.
pub(crate) fn show_prompts(ctx: &mut Ctx) {
    if ctx.interact.prompts.is_empty() && ctx.world.query::<&Uses>().iter().all(|u| u.target.is_none()) {
        return;
    }
    let mut state = std::mem::take(&mut ctx.interact);
    state.users.clear();
    if !ctx.ui.wants_keyboard() {
        state.users.extend(
            ctx.world
                .query::<(Entity, &Uses)>()
                .iter()
                .filter(|(_, u)| u.target.is_some() && !u.no_prompt)
                .map(|(e, _)| e),
        );
    }
    state.users.sort_unstable();
    // Prompts whose user is gone for good, or who uses nothing now.
    let Interact { prompts, users, .. } = &mut state;
    prompts.retain_mut(|p| {
        let there = ctx.world.is_alive(p.user) && ctx.world.has::<Uses>(p.user) && ctx.ui.node_layout(p.root).is_some();
        if !there {
            if ctx.ui.node_layout(p.root).is_some() {
                ctx.ui.remove(p.root);
            }
        } else if p.thing.is_some() && users.binary_search(&p.user).is_err() {
            p.thing = None;
            ctx.ui.hide_hud(p.root);
        }
        there
    });
    let users = std::mem::take(&mut state.users);
    for &user in &users {
        show_prompt(ctx, &mut state, user);
    }
    state.users = users;
    ctx.interact = state;
}

fn show_prompt(ctx: &mut Ctx, state: &mut Interact, user: Entity) {
    let Some(uses) = ctx.world.get::<Uses>(user) else {
        return;
    };
    let Some(thing) = uses.target else { return };
    let (player, held) = (uses.player, uses.held);
    let Some(usable) = ctx.world.get::<Usable>(thing) else {
        return;
    };
    let hold = usable.hold;
    let place = place_of(ctx, thing, usable.height, player);

    let at = match state.prompts.iter().position(|p| p.user == user) {
        Some(at) => at,
        None => {
            let prompt = new_prompt(&mut ctx.ui, user, player);
            state.prompts.push(prompt);
            state.prompts.len() - 1
        }
    };
    let prompt = &mut state.prompts[at];
    let Some(place) = place else {
        // Behind the camera, or not in the view.
        if prompt.thing.take().is_some() {
            ctx.ui.hide_hud(prompt.root);
        }
        return;
    };

    let Some(uses) = ctx.world.get::<Uses>(user) else {
        return;
    };
    if uses.action != prompt.action {
        ctx.ui.set_text(prompt.keys, format!("[action=\"{}\"]", uses.action));
        prompt.action.clone_from(&uses.action);
    }
    let Some(usable) = ctx.world.get::<Usable>(thing) else {
        return;
    };
    let strings = ctx.world.get_resource::<crate::locale::Strings>();
    let text = match strings.filter(|s| s.contains(&usable.text)) {
        Some(strings) => strings.get(&usable.text),
        None => usable.text.as_str().into(),
    };
    if text != prompt.said {
        ctx.ui.set_text(prompt.text, &text);
        prompt.said = text.into_owned();
    }
    if held != prompt.held || prompt.thing != Some(thing) {
        prompt.held = held;
        let filled = if hold > 0.0 { (held / hold).clamp(0.0, 1.0) } else { 0.0 };
        ctx.ui.set_value(prompt.bar, filled);
        let bar = UiLayout::row(4.0);
        ctx.ui
            .set_layout(prompt.bar, if hold > 0.0 { bar } else { bar.hidden() });
    }
    let place = place.round();
    if place != prompt.at {
        prompt.at = place;
        ctx.ui.set_layout(prompt.stand, stand_at(place));
    }
    if prompt.thing.is_none() {
        ctx.ui.show_hud(prompt.root);
        ctx.ui
            .animate(prompt.stand, UiTween::opacity(1.0).from(0.0).seconds(0.1));
    }
    prompt.thing = Some(thing);
}

/// How wide the box is that a prompt is centered in.
const WIDE: f32 = 480.0;

fn stand_at(place: Vec2) -> UiLayout {
    use taffy::style::{AlignItems, JustifyContent, LengthPercentageAuto, Position};
    let mut layout = UiLayout::fixed(WIDE, 0.0);
    let style = layout.unstable_style_mut();
    style.position = Position::Absolute;
    style.inset.left = LengthPercentageAuto::length(place.x - WIDE * 0.5);
    style.inset.top = LengthPercentageAuto::length(place.y);
    // It grows upwards from the place.
    style.justify_content = JustifyContent::FLEX_END;
    style.align_items = AlignItems::CENTER;
    layout
}

fn new_prompt(ui: &mut crate::ui::Ui, user: Entity, player: usize) -> Prompt {
    use taffy::style::AlignItems;
    let theme = *ui.theme();
    let fixed = |mut layout: UiLayout| {
        layout.unstable_style_mut().flex_shrink = 0.0;
        layout
    };
    let root = ui.root().layout(UiLayout::fill()).pointer_events(false).id();
    let stand = ui
        .panel(root)
        .layout(stand_at(Vec2::ZERO))
        .background(crate::color::Color::rgba(0.0, 0.0, 0.0, 0.0))
        .border_width(0.0)
        .pointer_events(false)
        .id();
    let card = ui
        .panel(stand)
        .layout(fixed(UiLayout::auto().gap(theme.spacing * 0.5).padding(theme.spacing)))
        .pointer_events(false)
        .id();
    let mut row = UiLayout::auto().horizontal().gap(theme.spacing);
    row.unstable_style_mut().align_items = AlignItems::CENTER;
    let row = ui
        .panel(card)
        .layout(fixed(row))
        .background(crate::color::Color::rgba(0.0, 0.0, 0.0, 0.0))
        .border_width(0.0)
        .pointer_events(false)
        .id();
    let keys = ui
        .label(row, "")
        .name(format!("interact.{player}.keys"))
        .rich()
        .size(theme.text_size * 1.5)
        .layout(fixed(UiLayout::auto()))
        .id();
    let text = ui
        .label(row, "")
        .name(format!("interact.{player}.text"))
        .layout(fixed(UiLayout::auto()))
        .live_region(UiLive::Polite)
        .id();
    let bar = ui.progress_bar(card).layout(UiLayout::row(4.0).hidden()).id();
    ui.set_screen_player(root, player);
    Prompt {
        user,
        root,
        stand,
        keys,
        text,
        bar,
        thing: None,
        action: String::new(),
        said: String::new(),
        at: Vec2::ZERO,
        held: 0.0,
    }
}

/// Where the prompt over `thing` stands in the UI, for the player with this
/// view; `None` outside it.
fn place_of(ctx: &Ctx, thing: Entity, height: Option<f32>, player: usize) -> Option<Vec2> {
    let view = player.checked_sub(1);
    #[cfg(feature = "3d")]
    if let Some(t) = ctx.world.get::<crate::d3::Transform>(thing) {
        let views = &ctx.scene3d.views;
        let camera = view
            .and_then(|v| views.get(v))
            .map_or(&ctx.scene3d.camera, |v| &v.camera);
        let top = height.map(|h| t.position + Vec3::Y * h);
        #[cfg(feature = "physics3d")]
        let top = top.or_else(|| {
            let (min, max) = ctx.physics3d.box_of(thing)?;
            Some(((min + max) * 0.5).with_y(max.y + 0.15))
        });
        let top = top.unwrap_or(t.position + Vec3::Y);
        let at = camera.world_to_screen(top)?;
        return inside(at, camera.screen_rect(), ctx.ui.scale());
    }
    let t = ctx.world.get::<crate::d2::Transform>(thing)?;
    let camera = view.and_then(|v| ctx.views2d.get(v)).map_or(&ctx.camera, |v| &v.camera);
    let top = height.map(|h| t.position - Vec2::new(0.0, h));
    #[cfg(feature = "physics")]
    let top = top.or_else(|| {
        let (min, max) = ctx.physics.box_of(thing)?;
        Some(Vec2::new((min.x + max.x) * 0.5, min.y - 6.0))
    });
    let top = top.unwrap_or(t.position - Vec2::new(0.0, 24.0));
    inside(camera.world_to_screen(top), camera.screen_rect(), ctx.ui.scale())
}

/// A place in the window in the UI's units, moved into `view` if it is just
/// outside; `None` if it is far out.
fn inside(at: Vec2, view: crate::camera::Rect, scale: f32) -> Option<Vec2> {
    let far = view.size() * 0.25;
    if !at.is_finite() || at.cmplt(view.min - far).any() || at.cmpgt(view.max + far).any() {
        return None;
    }
    // Room for the prompt, which stands above its place.
    let margin = (Vec2::new(60.0, 48.0) * scale).min(view.size() * 0.5);
    let low = view.min + margin;
    let high = Vec2::new(view.max.x - margin.x, view.max.y - 4.0 * scale);
    Some(at.max(low).min(high.max(low)) / scale)
}
