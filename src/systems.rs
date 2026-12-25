//! The engine's built-in systems, as plain functions.
//!
//! See [Systems](https://ponko.dev/guide/systems.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `systems.md`. Game: Coin Dash and Ember Hop,
//! packaged and played by the list of checks (recorded on macOS). Tests:
//! `tests/system_registration.rs`, `tests/phases.rs`, `tests/schedule_barriers.rs`. Platforms:
//! Linux, macOS and Windows, headless (the workspace tests in the list of checks). Graphics: not
//! involved. Missing: a run on Linux and Windows recorded under `check-results/` for this release
//! (#500, #528); the level is tested until it lands (#474).
//!
//! What lives here: every step the engine runs by itself, or adds when you
//! turn a feature on (`Game::physics`, `Game::spatial_grid`), is an ordinary
//! system `fn(&mut Ctx)`. A game doesn't normally call these: [`Game`] adds
//! them in the right [`Phase`]. They are here for the cases where you place
//! one yourself: take it out with [`Game::remove`] and its
//! [`Systems`](crate::game::Systems) id, then add the function again where you
//! want it, or add one of the opt-in systems. Those that run at the end of a
//! phase needn't be taken out: the engine's own copy goes when you add one.
//!
//! | Function | Id in [`Systems`](crate::game::Systems) | Added by | Phase |
//! |---|---|---|---|
//! | [`rebuild_spatial_grid`] | `REBUILD_SPATIAL_GRID` | `Game::spatial_grid` | `Input` |
//! | `step_physics` (feature `physics`) | `PHYSICS` | `Game::physics` | `Physics` |
//! | `step_physics3d` (feature `physics3d`) | `PHYSICS3D` | `Game::physics3d` | `Physics` |
//! | `interpolate_physics` (feature `physics`) | `INTERPOLATE_PHYSICS` | `Game::physics` | `Frame` |
//! | `interpolate_physics3d` (feature `physics3d`) | `INTERPOLATE_PHYSICS3D` | `Game::physics3d` | `Frame` |
//! | [`play_sequences`] | `PLAY_SEQUENCES` | always | end of `BeforePhysics` |
//! | [`play_timelines`] | `PLAY_TIMELINES` | always | end of `BeforePhysics` |
//! | [`play_tweens`] | `PLAY_TWEENS` | always | end of `BeforePhysics` |
//! | [`float_bodies`](crate::water::float_bodies) (feature `physics3d`) | `FLOAT_BODIES` | always | end of `BeforePhysics` |
//! | [`step_nav2d`] | `STEP_NAV2D` | always | end of `AfterPhysics` |
//! | `step_navmesh3d` (feature `navmesh`) | `STEP_NAVMESH3D` | always | end of `AfterPhysics` |
//! | [`follow_attachments`] | `FOLLOW_ATTACHMENTS` | always | end of `SimLast` |
//! | [`step_fog`] | `STEP_FOG` | always | end of `SimLast` |
//! | [`expire_lifetimes`] | `EXPIRE_LIFETIMES` | always | end of `SimLast` |
//! | [`play_real_time_timelines`] | `PLAY_REAL_TIME_TIMELINES` | always | end of `Animate` |
//! | [`play_real_time_tweens`] | `PLAY_REAL_TIME_TWEENS` | always | end of `Animate` |
//! | `update_animators` | `UPDATE_ANIMATORS` | always (`3d`) | end of `Animate` |
//! | [`update_skeletons2d`] | `UPDATE_SKELETONS2D` | always | end of `Animate` |
//! | [`update_particles`] | `UPDATE_PARTICLES` | always | end of `Animate` |
//! | [`update_camera_rigs`] | `UPDATE_CAMERA_RIGS` | always | end of `Animate` |
//! | [`update_water`](crate::water::update_water) | `UPDATE_WATER` | always (`3d`) | end of `Late` |
//! | [`aim_mirrors`](crate::water::aim_mirrors) | `AIM_WATER_MIRRORS` | always (`3d`) | end of `Draw` |
//! | [`update_audio2d`] | `UPDATE_AUDIO2D` | always | end of `Draw` |
//! | `update_audio3d` | `UPDATE_AUDIO3D` | always (`3d`) | end of `Draw` |
//! | [`animate_sprites`] | `ANIMATE_SPRITES` | always | `Draw` |
//! | [`draw_tilemaps`] | `DRAW_TILEMAPS` | always | `Draw` |
//! | [`draw_sprites`] | `DRAW_SPRITES` | always | `Draw` |
//! | [`draw_particles`] | `DRAW_PARTICLES` | always | `Draw` |
//! | `apply_net_poses` (feature `3d`) | | you | your choice |
//!
//! ```
//! use ponko::{systems, prelude::{Game, Phase, Systems}};
//!
//! // Draw sprites before the tilemaps instead of after them.
//! let game = Game::new("Order", 800, 600)
//!     .remove(Systems::DRAW_TILEMAPS)
//!     .add(Phase::Draw, systems::draw_tilemaps);
//! # let _ = game;
//! ```
//!
//! [`Game`]: crate::game::Game
//! [`Game::remove`]: crate::game::Game::remove
//! [`Phase`]: crate::game::Phase

use crate::ctx::Ctx;

pub use crate::ecs::draw_sprites;
pub use crate::fog::step_fog;
pub use crate::nav2d::step_nav2d;
#[cfg(feature = "navmesh")]
pub use crate::nav3d::{step_navmesh3d, step_navmesh3d_access};
#[cfg(feature = "3d")]
pub use crate::net::poses::apply_net_poses;
#[cfg(feature = "physics")]
pub use crate::physics::{interpolate_physics, interpolate_physics_access, step_physics, step_physics_access};
#[cfg(feature = "physics3d")]
pub use crate::physics3d_impl::{
    interpolate_physics3d, interpolate_physics3d_access, step_physics3d, step_physics3d_access,
};

/// Advances every [`CharacterAnimator`](crate::anim::CharacterAnimator) and
/// every [`Animator`](crate::anim::Animator) that isn't in manual mode
/// by the game's clock ([`Time::game_dt`](crate::time::Time::game_dt)) and poses its [`Skeleton`](crate::anim::Skeleton); with
/// `physics3d`, ragdolls pose theirs first. The game runs it at the end of
/// [`Phase::Animate`](crate::game::Phase::Animate)
/// ([`Systems::UPDATE_ANIMATORS`](crate::game::Systems::UPDATE_ANIMATORS)), so late
/// systems, draw systems and the renderer see this frame's pose.
#[cfg(feature = "3d")]
pub fn update_animators(ctx: &mut Ctx) {
    ctx.update_animators();
}

/// Advances every 2D [`Skeleton`](crate::skeleton2d::Skeleton) that isn't
/// manual by the game's clock ([`Time::game_dt`](crate::time::Time::game_dt)) (after applying hot reloads of skeleton
/// files) and poses it. The game runs it at the end of
/// [`Phase::Animate`](crate::game::Phase::Animate)
/// ([`Systems::UPDATE_SKELETONS2D`](crate::game::Systems::UPDATE_SKELETONS2D)),
/// after the 3D animators and before the particles; with no skeleton it
/// does nothing.
pub fn update_skeletons2d(ctx: &mut Ctx) {
    ctx.update_skeletons2d();
}

/// Despawns every entity whose [`Lifetime`](crate::timers::Lifetime) is
/// over, with what is attached to it, and fades the sprites of those that
/// asked for it; also the particle effects that are over
/// ([`Ctx::play_effect`](crate::ctx::Ctx::play_effect)). The game runs it at the end of every tick
/// ([`Systems::EXPIRE_LIFETIMES`](crate::game::Systems::EXPIRE_LIFETIMES)).
pub fn expire_lifetimes(ctx: &mut Ctx) {
    crate::timers::expire_lifetimes(ctx);
    crate::particles::end_effects(ctx);
    #[cfg(feature = "3d")]
    ctx.world
        .query::<&mut crate::anim::CharacterAnimator>()
        .for_each(|a| a.tick_ran());
}

/// Moves on the [sequences](crate::sequence). The game runs it before the
/// tweens and the physics step, after your systems there
/// ([`Systems::PLAY_SEQUENCES`](crate::game::Systems::PLAY_SEQUENCES)): a
/// sequence that walks somebody wins over the player's controls.
pub fn play_sequences(ctx: &mut Ctx) {
    crate::sequence::advance(ctx);
}

/// Starts the [timelines](crate::timeline) that something set off and moves
/// on those that play. The game runs it before the tweens and the physics
/// step, after the sequences
/// ([`Systems::PLAY_TIMELINES`](crate::game::Systems::PLAY_TIMELINES)).
pub fn play_timelines(ctx: &mut Ctx) {
    crate::timeline::advance_tick(ctx);
}

/// Moves on the [timelines](crate::timeline) of the entities with a
/// [`RealTime`](crate::time::RealTime), by the frame's time. The game runs it
/// at the end of [`Phase::Animate`](crate::game::Phase::Animate)
/// ([`Systems::PLAY_REAL_TIME_TIMELINES`](crate::game::Systems::PLAY_REAL_TIME_TIMELINES)).
pub fn play_real_time_timelines(ctx: &mut Ctx) {
    crate::timeline::advance_frame(ctx);
}

/// Moves on the [tweens](crate::tween) of a tick. The game runs it before
/// the physics step, after your systems there
/// ([`Systems::PLAY_TWEENS`](crate::game::Systems::PLAY_TWEENS)), so what
/// stands on a tweened platform is carried in the same tick.
pub fn play_tweens(ctx: &mut Ctx) {
    crate::tween::advance_tick(ctx);
}

/// Moves on the [tweens](crate::tween) of the entities with a
/// [`RealTime`](crate::time::RealTime), by the frame's time. The game runs it
/// at the end of [`Phase::Animate`](crate::game::Phase::Animate)
/// ([`Systems::PLAY_REAL_TIME_TWEENS`](crate::game::Systems::PLAY_REAL_TIME_TWEENS)).
pub fn play_real_time_tweens(ctx: &mut Ctx) {
    crate::tween::advance_frame(ctx);
}

/// Advances every 2D [`ParticleEmitter`](crate::d2::ParticleEmitter) and,
/// with `3d`, every 3D particle emitter and trail by the game's clock ([`Time::game_dt`](crate::time::Time::game_dt)).
/// The game runs it at the end of [`Phase::Animate`](crate::game::Phase::Animate),
/// after the animators
/// ([`Systems::UPDATE_PARTICLES`](crate::game::Systems::UPDATE_PARTICLES)).
pub fn update_particles(ctx: &mut Ctx) {
    let passed = ctx.time.passed();
    crate::particles::move_effects(ctx);
    // What the fog of war hides leaves no smoke in it.
    crate::fog::without_hidden(ctx, |ctx| {
        ctx.update_particles2d(passed);
        #[cfg(feature = "3d")]
        ctx.update_particles();
    });
}

/// Updates the camera rigs kept as resources
/// ([`d2::FollowCamera`](crate::d2::FollowCamera), and with `3d` the
/// third-person, first-person and orbit cameras) with the entity that has a
/// [`CameraTarget`](crate::camera::CameraTarget), and places the camera.
/// The game runs it last in [`Phase::Animate`](crate::game::Phase::Animate),
/// after the particles
/// ([`Systems::UPDATE_CAMERA_RIGS`](crate::game::Systems::UPDATE_CAMERA_RIGS)),
/// so the rigs see where everything ended up this frame and
/// [`Phase::Late`](crate::game::Phase::Late) systems see the placed camera.
/// Then it lays the [camera's shake](crate::ctx::Ctx::shake_camera) over it
/// and, with `3d`, puts every `d3::HeldItem` in front of the camera.
/// Without a rig resource, a shake or a held item it does nothing.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::camera::CameraTarget;
/// use ponko::d2::FollowCamera;
///
/// let mut game = Game::new("Follow", 640, 360).headless_frames(true);
/// game.run_headless_with(2, |ctx| {
///     ctx.world.insert_resource(FollowCamera::default().with_smoothing(0.0));
///     ctx.world.spawn((d2::Transform::at(vec2(900.0, 40.0)), CameraTarget));
/// });
/// ```
pub fn update_camera_rigs(ctx: &mut Ctx) {
    crate::camera::feed::update_camera_rigs(ctx);
}

/// Draws every 2D [`ParticleEmitter`](crate::d2::ParticleEmitter)'s
/// particles as sprites, at the emitter's `z` with its blend mode and
/// material. [`Game`](crate::game::Game) runs it every frame after
/// [`draw_sprites`] ([`Systems::DRAW_PARTICLES`](crate::game::Systems::DRAW_PARTICLES)),
/// and leaves out what no camera sees, as that does.
pub fn draw_particles(ctx: &mut Ctx) {
    crate::fog::without_hidden(ctx, Ctx::draw_particles2d);
}

/// Moves every sound with a place in the 2D world
/// ([`d2::AudioSource`](crate::d2::AudioSource)) to this frame's camera. The
/// game runs it at the end of [`Phase::Draw`](crate::game::Phase::Draw), after
/// the drawing systems.
pub fn update_audio2d(ctx: &mut Ctx) {
    crate::fog::without_hidden(ctx, crate::audio::update_audio2d);
}

/// Moves every positional sound ([`AudioSource3D`](crate::d3::AudioSource))
/// to this frame's listener and emitters. The game runs it at the end of
/// [`Phase::Draw`](crate::game::Phase::Draw), after the drawing systems
/// ([`Systems::UPDATE_AUDIO3D`](crate::game::Systems::UPDATE_AUDIO3D)), so sound
/// follows where everything ended up this frame.
#[cfg(feature = "3d")]
pub fn update_audio3d(ctx: &mut Ctx) {
    crate::fog::without_hidden(ctx, crate::audio::update_audio3d);
}

/// Built-in system added by [`Game::spatial_grid`](crate::game::Game::spatial_grid):
/// re-indexes every [`d2::Transform`](crate::d2::Transform) entity into `ctx.spatial`. It runs first
/// in every simulation tick, and every [`SpatialGrid::SORT_EVERY`](crate::spatial::SpatialGrid::SORT_EVERY) ticks it also
/// sorts entities by cell so neighbor queries stay cache-friendly.
pub fn rebuild_spatial_grid(ctx: &mut Ctx) {
    crate::spatial::rebuild_spatial_grid(ctx);
}

/// Built-in system: advances every [`Animation`](crate::sheet::Animation) and
/// [`SpriteAnimator`](crate::sheet::SpriteAnimator) and shows its frame on the
/// entity's [`Sprite`](crate::d2::Sprite). [`Game`](crate::game::Game) runs it every frame, before
/// [`draw_sprites`].
pub fn animate_sprites(ctx: &mut Ctx) {
    crate::sheet::animate_sprites(ctx);
}

/// Plays the sprites' animations for `dt` seconds, for a game that has them
/// follow its own clock instead of [`animate_sprites`]:
///
/// ```no_run
/// # use ponko::prelude::*;
/// Game::new("t", 800, 600)
///     .remove(Systems::ANIMATE_SPRITES)
///     .add(Phase::Animate, |ctx: &mut Ctx| {
///         let dt = ctx.time.game_dt() * 0.5;
///         ponko::systems::advance_sprites(ctx, dt);
///     })
///     .run();
/// ```
pub fn advance_sprites(ctx: &mut Ctx, dt: f32) {
    crate::sheet::advance_sprites(ctx, crate::time::Passed::all(dt));
}

/// Built-in system: draws the visible tiles of every [`TileMap`](crate::tilemap::TileMap).
/// [`Game`](crate::game::Game) runs it every frame, before
/// [`draw_sprites`].
///
/// ```no_run
/// # use ponko::prelude::*;
/// Game::new("No maps here", 800, 600).remove(Systems::DRAW_TILEMAPS).run();
/// ```
pub fn draw_tilemaps(ctx: &mut Ctx) {
    crate::fog::without_hidden(ctx, crate::tilemap::draw_tilemaps);
}

/// Moves every entity with [`Attached`](crate::attach::Attached) (and, with the `3d` feature,
/// `Attached3D`) to its place next to the entity it follows, on all cores,
/// and despawns those whose entity is gone. The game runs it at the end of
/// every tick, before the lifetimes
/// ([`Systems::FOLLOW_ATTACHMENTS`](crate::game::Systems::FOLLOW_ATTACHMENTS)).
/// Without attachments it does next to nothing. Add it yourself to have it
/// earlier in the tick; the game then doesn't run its own.
///
/// ```
/// use ponko::prelude::*;
/// # fn aim(_: &mut Ctx) {}
/// let game = Game::new("Tanks", 800, 600)
///     .add(Phase::AfterPhysics, systems::follow_attachments)
///     .add(Phase::AfterPhysics, aim); // sees the turrets where they are now
/// assert_eq!(game.system_count(Systems::FOLLOW_ATTACHMENTS), 1);
/// ```
pub fn follow_attachments(ctx: &mut Ctx) {
    crate::attach::follow_attachments(ctx);
}
