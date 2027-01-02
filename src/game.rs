//! Configure a game, register systems, and run it in a window or
//! headlessly for tests and servers.
//!
//! ```
//! use ponko::prelude::*;
//!
//! #[derive(Component)]
//! struct Crab;
//!
//! fn walk(ctx: &mut Ctx) {
//!     ctx.world.query::<&mut d2::Transform>().filter::<With<Crab>>().for_each(|t| t.position.x += 1.0);
//! }
//!
//! let game = Game::new("Crab Quest", 1280, 720)
//!     .setup(|ctx| {
//!         ctx.world.spawn((Crab, d2::Transform::default()));
//!     })
//!     .sim_system(walk);
//! // `game.run()` opens the window; a test runs without one:
//! let mut world = game.run_headless(60);
//! assert_eq!(world.query::<&d2::Transform>().iter().next().unwrap().position.x, 60.0);
//! ```
//!
//! See [Systems and phases](https://ponko.dev/guide/systems.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
#![deny(missing_docs)]

use crate::error::OrPanic as _;
use std::time::Duration;
use web_time::Instant;

use glam::Vec2;

use ponko_ecs::World;

mod batch;
#[cfg(all(feature = "embed", not(target_arch = "wasm32")))]
mod embed;
mod moments;
mod own_settings;
mod plugin;
mod project;
pub(crate) use own_settings::OwnSettings;
mod server;
#[cfg(test)]
mod startup_stack_tests;
mod system;
#[cfg(feature = "window")]
mod window;
#[cfg(feature = "window")]
mod window_service;

pub use system::{IntoSystem, SystemConfig};

use crate::control::{self, Control};
use crate::ctx::Ctx;
use crate::perf::SystemTiming;
use crate::rewind::GameState;
use crate::systems::{animate_sprites, draw_particles, draw_sprites, draw_tilemaps, rebuild_spatial_grid};
use crate::time::{Clock, DEFAULT_FIXED_HZ, FrameTiming, Passed, run_due};

/// Trackpads report scrolling in pixels; this many logical pixels count as one
/// wheel "notch" so `mouse_wheel()` means roughly the same on every device.
pub(crate) const PIXELS_PER_SCROLL_LINE: f32 = 20.0;

/// How often to check whether a hidden/minimized window is visible again.
const OCCLUDED_POLL: Duration = Duration::from_millis(100);
/// Time a frame spends at most running the ticks a lockstep joiner missed.
const CATCH_UP_PER_FRAME: Duration = Duration::from_millis(8);

/// How long a frame runs steps that a tool asked for: the window goes on
/// drawing and answering between the parts of a long request.
const ASKED_PER_FRAME: Duration = Duration::from_millis(50);

/// Execution buckets, ordered independently of builder call order.
///
/// `Input` through `SimLast` run once per fixed tick (also headlessly).
/// `Frame` through `Draw` run once per rendered frame. Systems in the same
/// phase run in registration order, applying deferred commands after each
/// one. With [`Game::parallel_systems`] on, view systems of a phase that
/// don't conflict share a batch and may run at the same time; see
/// [`SchedulePlan`](crate::schedule::SchedulePlan). A
/// phase always ends before the next one starts.
///
/// ```
/// use ponko::prelude::*;
/// // Phases run in this order; the fixed-tick ones come before the frame ones.
/// assert!(Phase::Input < Phase::BeforePhysics);
/// assert!(Phase::Physics < Phase::AfterPhysics);
/// assert!(Phase::SimLast < Phase::Frame);
/// assert!(Phase::Frame < Phase::Draw);
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    /// Fixed-tick input preparation, before all other simulation work.
    Input,
    /// Fixed-tick gameplay that feeds the physics step.
    BeforePhysics,
    /// Fixed-tick physics integration.
    Physics,
    /// Fixed-tick gameplay observing the current physics result.
    AfterPhysics,
    /// Final fixed-tick work, before advancing the tick counter.
    SimLast,
    /// Per-frame gameplay, after the due simulation ticks.
    Frame,
    /// Per-frame pose work after frame gameplay. The built-in particle
    /// update ([`Systems::UPDATE_PARTICLES`]) runs at the end of this phase,
    /// after your systems in it; the 2D skeletons
    /// ([`Systems::UPDATE_SKELETONS2D`]) run just before it, and with the
    /// `3d` feature the animators ([`Systems::UPDATE_ANIMATORS`]) before those.
    /// Last of all, the camera rigs follow their target
    /// ([`Systems::UPDATE_CAMERA_RIGS`]).
    Animate,
    /// Per-frame work after animation and before drawing.
    Late,
    /// Per-frame drawing after final positions are available. Sounds with a
    /// place ([`Systems::UPDATE_AUDIO2D`] and, with the `3d` feature,
    /// [`Systems::UPDATE_AUDIO3D`]) are moved at the end of this phase, after
    /// the drawing systems, so they follow where everything ended up this
    /// frame.
    Draw,
}

/// A reusable module of systems and startup work: the extension point for
/// a game's own modules and for other people's crates.
///
/// `build` runs immediately during registration; `setup` runs once after runtime
/// initialization, interleaved with explicit setup callbacks in registration order.
/// Each system names its [`Phase`], so the order in which plugins are added
/// only matters between systems of the same phase.
///
/// What a plugin can add, and where:
///
/// | What | Where |
/// |---|---|
/// | Systems, in phases, with ids for [`Game::order`] | `build`: [`Game::add`], [`Game::add_system`] |
/// | Components, resources and their reflection | `setup`: `ctx.world.register`, [`WorldReflect`](crate::reflect::WorldReflect) |
/// | Asset sources and decoders | `setup`: [`Assets::add_source`](crate::assets::Assets::add_source); a decoder function over [`Assets::load_with`](crate::assets::Assets::load_with) |
/// | UI widgets | a function that builds them with `ctx.ui`, and a system that reads their [events](crate::ui::Ui::events) |
/// | Debug toggles | `build`: [`Game::debug_toggle`] |
/// | Control endpoint methods (tools) | `build`: [`Game::control_method`] |
///
/// A plugin is known by its [`name`](Self::name), its type's path unless it
/// says otherwise. Adding a second plugin of the same name is an error, and
/// so is adding one before the plugins its
/// [`dependencies`](Self::dependencies) name: the game then fails to start
/// ([`Game::try_run`] and [`Game::try_run_headless`] return the error,
/// [`Game::run`] and [`Game::run_headless`] panic with it) and the plugin's
/// `build` never runs. A dependency's systems run before the dependent's in
/// every phase they share, and its setup runs first, because it was added
/// first.
///
/// ```
/// use ponko::prelude::{Ctx, Game, Phase, Plugin};
///
/// struct Score;
/// impl Plugin for Score {
///     fn build(&self, game: Game) -> Game {
///         game.add(Phase::AfterPhysics, |ctx: &mut Ctx| *ctx.world.resource_mut::<u32>() += 1)
///     }
///     fn setup(&self, ctx: &mut Ctx) {
///         ctx.world.insert_resource(0u32);
///     }
/// }
///
/// let world = Game::new("score", 1, 1).plugin(Score).setup(|_| {}).run_headless(3);
/// assert_eq!(*world.resource::<u32>(), 3);
/// ```
pub trait Plugin {
    /// Registers systems and options on the existing builder.
    fn build(&self, game: Game) -> Game;
    /// Initializes this module before systems start. Commands apply afterward.
    fn setup(&self, _ctx: &mut Ctx) {}

    /// Fallible startup hook. Existing plugins delegate to `setup` by default.
    ///
    /// # Errors
    /// Whatever the plugin's startup fails with. The first error stops
    /// startup, and the fallible runners ([`Game::try_run`],
    /// [`Game::try_run_headless`]) return it.
    fn try_setup(&self, ctx: &mut Ctx) -> Result<(), crate::error::Error> {
        self.setup(ctx);
        Ok(())
    }

    /// What this plugin is called: the path of its type
    /// (`acme_weather::Weather`) unless it says otherwise. A game adds each
    /// name once, and [`dependencies`](Self::dependencies) and
    /// [`Game::has_plugin`] refer to plugins by it. A plugin type that a game
    /// may add several times, configured differently, gives each instance
    /// its own name.
    ///
    /// ```
    /// use ponko::prelude::{Game, Plugin};
    /// struct Level(&'static str);
    /// impl Plugin for Level {
    ///     fn build(&self, game: Game) -> Game {
    ///         game
    ///     }
    ///     fn name(&self) -> &str {
    ///         self.0
    ///     }
    /// }
    /// let game = Game::new("levels", 1, 1).plugin(Level("cave")).plugin(Level("tower"));
    /// assert!(game.has_plugin("cave") && game.has_plugin("tower"));
    /// ```
    fn name(&self) -> &str {
        std::any::type_name::<Self>()
    }

    /// The names of the plugins that must be added before this one (none by
    /// default). A plugin whose dependency is missing doesn't build, and the
    /// game fails to start with an error naming both. The default name of a
    /// plugin type `P` is `std::any::type_name::<P>()`.
    ///
    /// ```
    /// use ponko::prelude::{Ctx, ErrorKind, Game, Phase, Plugin};
    /// struct Physics;
    /// impl Plugin for Physics {
    ///     fn build(&self, game: Game) -> Game {
    ///         game
    ///     }
    /// }
    /// struct Vehicles;
    /// impl Plugin for Vehicles {
    ///     fn build(&self, game: Game) -> Game {
    ///         game
    ///     }
    ///     fn dependencies(&self) -> Vec<&str> {
    ///         vec![std::any::type_name::<Physics>()]
    ///     }
    /// }
    /// // In order: starts.
    /// Game::new("ok", 1, 1).plugin(Physics).plugin(Vehicles).try_run_headless(0).unwrap();
    /// // Vehicles first: an error that names what to add.
    /// let error = Game::new("bad", 1, 1).plugin(Vehicles).try_run_headless(0).err().unwrap();
    /// assert_eq!(error.kind(), ErrorKind::Invalid);
    /// assert!(error.message().contains("Physics"));
    /// ```
    fn dependencies(&self) -> Vec<&str> {
        Vec::new()
    }
}

/// An opaque registration handle, from [`Game::add_system`], for
/// [`Game::remove`] and [`Game::order`]. Registration IDs are unique across
/// game builders and never reused. Constants in [`Systems`] identify all
/// registrations of a built-in function. IDs are not persistence identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SystemId(u32);

/// Stable IDs for built-in systems. Feature-gated systems are only installed
/// when enabled/configured; removing an absent ID is a no-op.
pub struct Systems;

impl Systems {
    /// Fixed-tick 2D physics step.
    pub const PHYSICS: SystemId = SystemId(1);
    /// Fixed-tick 3D physics step.
    pub const PHYSICS3D: SystemId = SystemId(2);
    /// Per-frame interpolated 3D physics transforms.
    pub const INTERPOLATE_PHYSICS3D: SystemId = SystemId(3);
    /// Spatial grid rebuild.
    pub const REBUILD_SPATIAL_GRID: SystemId = SystemId(4);
    /// Sprite animation in the drawing bucket.
    pub const ANIMATE_SPRITES: SystemId = SystemId(5);
    /// Tilemap drawing.
    pub const DRAW_TILEMAPS: SystemId = SystemId(6);
    /// Sprite drawing.
    pub const DRAW_SPRITES: SystemId = SystemId(7);
    /// Places what is attached to something, at the end of every tick
    /// ([`systems::follow_attachments`](crate::systems::follow_attachments)).
    pub const FOLLOW_ATTACHMENTS: SystemId = SystemId(8);
    /// Moves the navigation agents, after physics
    /// (`systems::step_navmesh3d`, with the `navmesh` feature).
    pub const STEP_NAVMESH3D: SystemId = SystemId(9);
    /// Moves the [`d2::NavAgent`](crate::d2::NavAgent)s, after physics
    /// ([`systems::step_nav2d`](crate::systems::step_nav2d)).
    pub const STEP_NAV2D: SystemId = SystemId(22);
    /// Works out who sees what in a [`FogOfWar`](crate::fog::FogOfWar), at the
    /// end of every tick ([`systems::step_fog`](crate::systems::step_fog)).
    pub const STEP_FOG: SystemId = SystemId(23);
    /// Keeps every water body up to date and makes what draws it (feature
    /// `3d`). Stays at the end of [`Phase::Late`].
    pub const UPDATE_WATER: SystemId = SystemId(24);
    /// Aims the mirrors of planar reflections on water from where the camera
    /// is at last (feature `3d`). Stays at the end of [`Phase::Draw`].
    pub const AIM_WATER_MIRRORS: SystemId = SystemId(25);
    /// Floats the bodies with buoyancy on the water under them (feature
    /// `physics3d`). Stays at the end of [`Phase::BeforePhysics`].
    pub const FLOAT_BODIES: SystemId = SystemId(26);
    #[cfg_attr(
        feature = "3d",
        doc = " Advances every [`Animator`](crate::anim::Animator) and poses its skeleton"
    )]
    #[cfg_attr(not(feature = "3d"), doc = " Advances every `Animator` and poses its skeleton")]
    /// (feature `3d`). Stays at the end of [`Phase::Animate`].
    pub const UPDATE_ANIMATORS: SystemId = SystemId(10);
    /// Advances particle emitters (2D, and with feature `3d` the 3D ones
    /// and trails). Stays at the end of [`Phase::Animate`], after the
    /// animators.
    pub const UPDATE_PARTICLES: SystemId = SystemId(11);
    /// Moves positional sounds to this frame's listener and emitters
    /// (feature `3d`). Stays at the end of [`Phase::Draw`], after the
    /// drawing systems.
    pub const UPDATE_AUDIO3D: SystemId = SystemId(12);
    /// 2D particle drawing, after the sprites.
    pub const DRAW_PARTICLES: SystemId = SystemId(13);
    /// Advances every 2D [`Skeleton`](crate::skeleton2d::Skeleton). Stays at
    /// the end of [`Phase::Animate`], after the 3D animators and before the
    /// particles.
    pub const UPDATE_SKELETONS2D: SystemId = SystemId(14);
    /// Updates the camera rigs kept as resources with the entity that has a
    /// [`CameraTarget`](crate::camera::CameraTarget). Stays at the end of
    /// [`Phase::Animate`], after the particles.
    pub const UPDATE_CAMERA_RIGS: SystemId = SystemId(15);
    /// Per-frame blending of 2D physics transforms between steps. Remove it
    /// to draw bodies where the last step left them.
    pub const INTERPOLATE_PHYSICS: SystemId = SystemId(16);
    /// Despawns entities whose [`Lifetime`](crate::timers::Lifetime) is over.
    /// Stays at the end of [`Phase::SimLast`].
    pub const EXPIRE_LIFETIMES: SystemId = SystemId(17);
    /// Moves the sounds with a place in the 2D world to this frame's camera.
    /// Stays at the end of [`Phase::Draw`], after the drawing systems.
    pub const UPDATE_AUDIO2D: SystemId = SystemId(21);
    /// Moves on the [tweens](crate::tween). Stays at the end of
    /// [`Phase::BeforePhysics`].
    pub const PLAY_TWEENS: SystemId = SystemId(18);
    /// The same for the tweens of entities with a
    /// [`RealTime`](crate::time::RealTime). Stays at the end of
    /// [`Phase::Animate`], before the animators.
    pub const PLAY_REAL_TIME_TWEENS: SystemId = SystemId(19);
    /// Moves on the [sequences](crate::sequence). Stays at the end of
    /// [`Phase::BeforePhysics`], before the tweens.
    pub const PLAY_SEQUENCES: SystemId = SystemId(20);
    /// Moves on the [timelines](crate::timeline). Stays at the end of
    /// [`Phase::BeforePhysics`], between the sequences and the tweens.
    pub const PLAY_TIMELINES: SystemId = SystemId(27);
    /// The same for the timelines of entities with a
    /// [`RealTime`](crate::time::RealTime). Stays at the end of
    /// [`Phase::Animate`], before the animators.
    pub const PLAY_REAL_TIME_TIMELINES: SystemId = SystemId(28);
}

impl SystemId {
    /// The id as a plain number, for C/C++ and tools. The [`Systems`]
    /// constants keep their numbers; other ids are only valid in this run.
    #[must_use]
    pub fn to_bits(self) -> u32 {
        self.0
    }

    /// An id from its number, as returned by [`to_bits`](Self::to_bits).
    #[must_use]
    pub fn from_bits(bits: u32) -> Self {
        SystemId(bits)
    }
}

/// The id of built-in system function `name` (a type name), with the name
/// it is listed under.
fn builtin_id(name: &str) -> Option<(SystemId, &'static str)> {
    /// The function in `ponko::systems`, listed once under its own name.
    macro_rules! builtin {
        ($name:ident) => {{
            let path = std::any::type_name_of_val(&crate::systems::$name);
            [path, path]
        }};
        // Public in `systems`, defined in its topic module: listed under the
        // topic module's path, the name it had before `systems` was its
        // only public path, so names in plans and `remove_system` stay.
        ($module:ident :: $name:ident) => {
            [
                std::any::type_name_of_val(&crate::$module::$name),
                std::any::type_name_of_val(&crate::systems::$name),
            ]
        };
    }
    let one = |name: &'static str| [name, name];
    let entries = [
        (builtin!(sheet::animate_sprites), Systems::ANIMATE_SPRITES),
        (builtin!(tilemap::draw_tilemaps), Systems::DRAW_TILEMAPS),
        (builtin!(draw_sprites), Systems::DRAW_SPRITES),
        (builtin!(draw_particles), Systems::DRAW_PARTICLES),
        (builtin!(update_particles), Systems::UPDATE_PARTICLES),
        (builtin!(expire_lifetimes), Systems::EXPIRE_LIFETIMES),
        (builtin!(play_tweens), Systems::PLAY_TWEENS),
        (builtin!(play_sequences), Systems::PLAY_SEQUENCES),
        (builtin!(play_timelines), Systems::PLAY_TIMELINES),
        (builtin!(play_real_time_timelines), Systems::PLAY_REAL_TIME_TIMELINES),
        (builtin!(play_real_time_tweens), Systems::PLAY_REAL_TIME_TWEENS),
        (builtin!(update_skeletons2d), Systems::UPDATE_SKELETONS2D),
        (builtin!(step_nav2d), Systems::STEP_NAV2D),
        (builtin!(step_fog), Systems::STEP_FOG),
        (builtin!(update_camera_rigs), Systems::UPDATE_CAMERA_RIGS),
        (builtin!(spatial::rebuild_spatial_grid), Systems::REBUILD_SPATIAL_GRID),
        (builtin!(attach::follow_attachments), Systems::FOLLOW_ATTACHMENTS),
        #[cfg(feature = "physics")]
        (builtin!(step_physics), Systems::PHYSICS),
        #[cfg(feature = "physics")]
        (builtin!(interpolate_physics), Systems::INTERPOLATE_PHYSICS),
        // Listed under their 0.1 paths, which the module that defines them
        // no longer spells: names in plans and `remove_system` stay.
        #[cfg(feature = "physics3d")]
        (
            [
                "ponko::physics3d::step_physics3d",
                std::any::type_name_of_val(&crate::systems::step_physics3d),
            ],
            Systems::PHYSICS3D,
        ),
        #[cfg(feature = "physics3d")]
        (
            [
                "ponko::physics3d::interpolate_physics3d",
                std::any::type_name_of_val(&crate::systems::interpolate_physics3d),
            ],
            Systems::INTERPOLATE_PHYSICS3D,
        ),
        #[cfg(feature = "navmesh")]
        (builtin!(step_navmesh3d), Systems::STEP_NAVMESH3D),
        #[cfg(feature = "3d")]
        (
            one(std::any::type_name_of_val(&crate::systems::update_animators)),
            Systems::UPDATE_ANIMATORS,
        ),
        (
            one(std::any::type_name_of_val(&crate::systems::update_audio2d)),
            Systems::UPDATE_AUDIO2D,
        ),
        #[cfg(feature = "3d")]
        (
            one(std::any::type_name_of_val(&crate::systems::update_audio3d)),
            Systems::UPDATE_AUDIO3D,
        ),
        #[cfg(feature = "3d")]
        (
            one(std::any::type_name_of_val(&crate::water::update_water)),
            Systems::UPDATE_WATER,
        ),
        #[cfg(feature = "3d")]
        (
            one(std::any::type_name_of_val(&crate::water::aim_mirrors)),
            Systems::AIM_WATER_MIRRORS,
        ),
        #[cfg(feature = "physics3d")]
        (
            one(std::any::type_name_of_val(&crate::water::float_bodies)),
            Systems::FLOAT_BODIES,
        ),
    ];
    entries
        .into_iter()
        .find_map(|(names, id)| names.contains(&name).then_some((id, names[0])))
}

/// Configures a game and runs its startup code and systems.
///
/// ```
/// use ponko::prelude::*;
///
/// let world = Game::new("Counter", 320, 240)
///     .setup(|ctx| { ctx.world.insert_resource(0_u32); })
///     .sim_system(|ctx: &mut Ctx| *ctx.world.resource_mut::<u32>() += 1)
///     .run_headless(3);
/// assert_eq!(*world.resource::<u32>(), 3);
/// ```
///
/// ```no_run
/// use ponko::prelude::*;
///
/// Game::new("My Game", 800, 600)
///     .setup(|ctx| {
///         // Setup: runs once, after the window exists.
///         let crab = ctx.gfx.load_texture("crab.png");
///         let mut pos = vec2(400.0, 300.0);
///
///         // Returned closure: runs every frame.
///         move |ctx: &mut Ctx| {
///             if ctx.input.key_down(Key::Right) { pos.x += 200.0 * ctx.time.dt(); }
///             if ctx.input.key_pressed(Key::Escape) { ctx.quit(); }
///             ctx.gfx.draw(crab, pos);
///         }
///     })
///     .run();
/// ```
///
/// With the ECS, the game is entities plus systems:
///
/// ```no_run
/// use ponko::prelude::*;
///
/// #[derive(Component)]
/// struct Vel(Vec2);
///
/// fn movement(ctx: &mut Ctx) {
///     let dt = ctx.time.dt();
///     ctx.world.query::<(&mut ponko::d2::Transform, &Vel)>().for_each(|(t, v)| t.position += v.0 * dt);
/// }
///
/// fn setup(ctx: &mut Ctx) {
///     let crab = ctx.gfx.load_texture("crab.png");
///     ctx.world.spawn((ponko::d2::Transform::at(vec2(100.0, 100.0)), ponko::d2::Sprite::new(crab), Vel(vec2(50.0, 0.0))));
/// }
///
/// Game::new("Crabs", 800, 600).setup(setup).sim_system(movement).run();
/// ```
#[must_use = "a Game does nothing until `.run()` or `.run_headless()`"]
pub struct Game {
    setups: Vec<SetupFn>,
    title: String,
    width: u32,
    height: u32,
    fixed_hz: u32,
    max_sim_time: Duration,
    /// `fixed_hz` was called: `physics3d` keeps that rate.
    fixed_hz_set: bool,
    seed: u64,
    vsync: bool,
    /// Say which frames were slow, and why.
    report_slow_frames: bool,
    /// From `hdr_output`: the window opens for HDR output with these.
    hdr_output: crate::render::HdrOutput,
    /// From `graphics_quality`.
    #[cfg(feature = "3d")]
    graphics_quality: Option<crate::render::GraphicsQuality>,
    fullscreen: bool,
    /// The device it is played as.
    device: Option<crate::device::Device>,
    /// From `player_settings`: the game's own part, until it starts.
    player_part: Option<crate::settings::OwnPart>,
    /// From `restore_window_settings`: open the first window with `window.json`.
    restore_window: bool,
    /// From `first_window`: the game's last word on the first window's
    /// settings, once the displays are known.
    first_window: Option<Box<FirstWindowFn>>,
    sim_systems: Vec<System>,
    systems: Vec<System>,
    late_systems: Vec<System>,
    /// Built-in drawing; runs after every other system so it sees final positions.
    draw_systems: Vec<System>,
    /// Cell size from `spatial_grid`, applied to `ctx.spatial` when the game starts.
    spatial_cell: Option<f32>,
    /// Gravity from `physics`, applied to `ctx.physics` when the game starts.
    #[cfg(feature = "physics")]
    gravity: Option<Vec2>,
    /// Gravity from `physics3d`, applied to `ctx.physics3d` when the game starts.
    #[cfg(feature = "physics3d")]
    gravity3d: Option<glam::Vec3>,
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    collision_layers: crate::collision::CollisionLayers,
    /// The lockstep session from `lockstep`, moved into `ctx.net` at start.
    net: Option<crate::net::Lockstep>,
    /// The message endpoint from `messages`, moved into `ctx.net` at start.
    messages: Option<crate::net::NetMessages>,
    lobby: Option<String>,
    replication: Option<crate::net::Replication>,
    /// Open the control endpoint (also on with `PONKO_CONTROL=1` where the
    /// build honors it, see `control_endpoint`).
    control: bool,
    /// Reload asset and data files when they change (`PONKO_HOT_RELOAD` overrides).
    hot_reload: bool,
    pixel_art: Option<crate::d2::PixelPerfect>,
    bars: Option<crate::color::Color>,
    window_fit: crate::window::WindowFit,
    resizable: bool,
    default_filter: crate::texture::TextureFilter,
    level_classes: crate::tilemap::classes::LevelClasses,
    /// From `image_limits`: `None` leaves the process's limits as they are.
    image_limits: Option<crate::assets::ImageLimits>,
    inspector: bool,
    /// From `debug_draw`: `None` keeps the build's default.
    debug_draw: Option<bool>,
    /// From `on_screen_messages`.
    on_screen_messages: bool,
    /// Scheduled input from `input_scenario`, fed at the start of sim ticks.
    input_scenario: Option<crate::scenario::InputScenario>,
    /// Whether tools may start input scenarios through the control endpoint.
    input_injection: bool,
    /// From `headless_frames`: headless runs also run frames and the UI.
    headless_frames: bool,
    headless_frame_duration: Option<Duration>,
    /// Frames a second of a headless run whose ticks come when they are due.
    headless_frame_rate: Option<f64>,
    /// From `draw_offscreen`: headless frames are drawn, without a window.
    #[cfg(all(feature = "window", not(target_arch = "wasm32")))]
    draw_offscreen: bool,
    #[cfg(all(feature = "bench-internals", not(target_arch = "wasm32")))]
    bench_after_frame: Option<BenchAfterFrame>,
    /// From `parallel_systems`: batches of view systems may use other threads.
    parallel: bool,
    /// From `parallel_threshold`.
    parallel_threshold: Option<Duration>,
    /// `PONKO_PARALLEL_SYSTEMS` may override the two above.
    parallel_env: bool,
    /// From `web_threads`: the frame threads a web build with threads starts.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    web_threads: Option<usize>,
    /// Phases where `barrier` was called and no system was added since.
    pending_barriers: Vec<Phase>,
    /// From `order`: the second system must see the first's work.
    order: Vec<(SystemId, SystemId)>,
    /// The stages the systems run in, built when the game starts.
    exec: batch::Exec,
    /// From `app_id`: names the game's folder in the player's data folder.
    app_id: Option<String>,
    /// From `data_dir`: the exact folder for `ctx.storage`.
    data_dir: Option<std::path::PathBuf>,
    /// From `state`: each state type's on-enter and on-exit work (a
    /// `state::Shared<S>`), in registration order.
    states: Vec<(std::any::TypeId, Box<dyn std::any::Any>)>,
    /// Applies the change each of them waits for, in a pause.
    state_changes: Vec<SystemFn>,
    /// The plugins added, their debug toggles and control methods.
    ext: plugin::Extensions,
    console_registry: crate::console::Console,
    console_key: crate::input::Key,
    /// From `gamepad_backend`: where pads come from instead of the default.
    gamepad_backend: Option<Box<dyn crate::input::GamepadBackend>>,
    /// From `crash_reports`.
    crash: crate::crash::CrashReports,
    /// From `problem_reports`.
    /// The key that saves the last seconds.
    #[cfg(feature = "clips")]
    clip_key: Option<crate::input::Key>,
    /// This run is for a clip.
    #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
    clip_run: Option<crate::clips::ClipRun>,
    problems: Option<crate::problem_reports::ProblemReports>,
    /// From `from_project`, with what the builder held then.
    project: Option<Box<project::Made>>,
    own_settings: Option<OwnSettings>,
}

#[cfg(all(feature = "bench-internals", not(target_arch = "wasm32")))]
type BenchAfterFrame = Box<dyn FnMut(&mut Ctx, Duration)>;

/// A stored setup callback: startup work, and the frame closure it returned.
type SetupFn = Box<dyn FnOnce(&mut Ctx) -> Result<Option<SystemFn>, crate::error::Error>>;
/// The closure of a `_with` runner, which may borrow. Behind a pointer, so the
/// headless loop is compiled once and not for every closure.
type LastSetup<'s> = Box<dyn FnOnce(&mut Ctx) -> Option<SystemFn> + 's>;
/// See [`Game::first_window`].
type FirstWindowFn = dyn Fn(&[crate::window::Monitor], crate::window::WindowSettings) -> crate::window::WindowSettings;

/// Runs the stored setup callbacks in order, and what the project file asks
/// for around them; the frame closures they returned.
fn run_setups(setups: Vec<SetupFn>, ctx: &mut Ctx) -> Result<Vec<SystemFn>, crate::error::Error> {
    let mut frame_fns = Vec::new();
    project::before_setups(ctx);
    let there = ctx.world.len();
    for setup in setups {
        ctx.follow_save_version();
        frame_fns.extend(setup(ctx)?);
        ctx.apply_commands();
        ctx.follow_settings();
        ctx.follow_msaa();
    }
    project::after_setups(ctx, there)?;
    ctx.settings_after_setup();
    Ok(frame_fns)
}

type SystemFn = Box<dyn FnMut(&mut Ctx)>;

/// What a system runs.
enum Run {
    /// A function of the whole `Ctx`: always alone.
    Ctx(SystemFn),
    /// A view system. `None` only while a batch has it.
    View(Option<Box<crate::system_view::ViewRunner>>),
}

/// A system: a named function that runs over the world.
struct System {
    key: SystemId,
    builtin: Option<SystemId>,
    name: &'static str,
    stage: Phase,
    run: Run,
    /// Simulation systems only: run on ticks where `tick % every == phase`.
    every: u32,
    phase: u32,
    /// Unique per system: its read position for events.
    id: u32,
    /// What its random numbers go by (`Game::name_streams`).
    stream: u64,
    /// Declared access (`IntoSystem::access`); `None` is exclusive.
    access: Option<crate::access::SystemAccess>,
    /// Stays at the end of its phase: systems added later go before it.
    /// Set for the built-ins that must see what the phase's other systems did.
    last: bool,
    /// Where this system last finished: its `Added` and `Changed` filters
    /// and `removed` report what happened after it.
    changes_seen: ChangesSeen,
    /// A view system: it can't reach anything undeclared.
    enforced: bool,
    /// `Game::barrier` was called before it was added: it starts a stage.
    barrier: bool,
    /// From `run_if`: it runs only when all of them hold. Empty for most.
    conditions: Vec<crate::state::Condition>,
}

/// A system's place in the world's change history: the change tick at which
/// it last finished, and the world that tick belongs to.
#[derive(Clone, Copy, Default)]
struct ChangesSeen {
    /// [`World::id`] of the world the system last ran in; 0 before its first run.
    world: u64,
    tick: ponko_ecs::Tick,
}

impl ChangesSeen {
    /// The tick to compare `world`'s changes against. A system that last
    /// ran in another world (the game replaced `ctx.world`) has seen
    /// nothing of this one: the new world's ticks start over, so the old
    /// tick would hide whatever was stamped before the new world reached it.
    fn in_world(self, world: &ponko_ecs::World) -> ponko_ecs::Tick {
        if self.world == world.id() {
            self.tick
        } else {
            ponko_ecs::Tick::default()
        }
    }
}

/// The game loop as the game of a rollback session
/// ([`GameRollback`](crate::net::GameRollback)): saves and loads what a
/// tick changes, and runs the simulation systems.
struct RollbackRunner<'a> {
    exec: &'a mut batch::Exec,
    systems: &'a mut Vec<System>,
    ctx: &'a mut Ctx,
    /// The tick this frame runs: earlier ones run again.
    present: u64,
    /// What the frames play.
    played: Played,
}

/// Which built-in systems that play something by the frames' time the game
/// has (it can take each one out).
#[derive(Clone, Copy)]
struct Played {
    sprites: bool,
    #[cfg(feature = "3d")]
    animators: bool,
    skeletons2d: bool,
    particles: bool,
}

impl Played {
    /// Plays `dt` seconds of it all, in the order of the frame's systems.
    fn advance(self, ctx: &mut Ctx, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        #[cfg(feature = "3d")]
        if self.animators {
            ctx.advance_animators(Passed::all(dt));
        }
        if self.skeletons2d {
            ctx.advance_skeletons2d(Passed::all(dt));
        }
        if self.particles {
            ctx.update_particles2d(Passed::all(dt));
            #[cfg(feature = "3d")]
            ctx.advance_particles3d(Passed::all(dt));
        }
        if self.sprites {
            crate::sheet::advance_sprites(ctx, Passed::all(dt));
        }
    }
}

impl crate::net::Runner for RollbackRunner<'_> {
    fn tick(&self) -> u64 {
        self.ctx.time.sim_tick()
    }

    fn save(&mut self, into: &mut GameState) {
        {
            // The world, the events and the systems' change positions; the
            // physics have their own scope, so profiling shows the cost and
            // the allocations of each apart.
            crate::profile_scope!("rollback/save");
            if let Err(e) = moments::save_world(self.ctx, self.systems, into) {
                panic!("rollback: {e}");
            }
        }
        #[cfg(any(feature = "physics", feature = "physics3d"))]
        {
            crate::profile_scope!("rollback/save physics");
            moments::save_physics(self.ctx, into);
        }
    }

    fn load(&mut self, from: &GameState) {
        {
            crate::profile_scope!("rollback/load");
            if let Err(e) = moments::load_world(self.ctx, self.systems, from, true) {
                panic!("rollback: {e}; keep the same `ctx.world` while a rollback session runs");
            }
        }
        #[cfg(any(feature = "physics", feature = "physics3d"))]
        {
            crate::profile_scope!("rollback/load physics");
            moments::load_physics(self.ctx, from);
        }
    }

    fn hash(&self) -> u64 {
        crate::reflect::world_hash(&self.ctx.world)
    }

    fn inputs(&mut self) -> &mut (dyn std::any::Any + Send + Sync) {
        self.ctx.net.rollback_inputs_mut()
    }

    fn run_tick(&mut self) {
        let ctx = &mut *self.ctx;
        let tick = ctx.time.sim_tick();
        let again = tick < self.present;
        ctx.net.resimulating = again;
        ctx.audio.replaying = again;
        ctx.ui.mute_toasts(again);
        // The presses since the last tick are the present tick's.
        ctx.set_in_sim(true);
        before_tick(ctx, tick);
        #[cfg(feature = "3d")]
        crate::three::gltf_motion::before_tick(ctx);
        #[cfg(feature = "physics3d")]
        {
            crate::physics3d_impl::of_models::solid_models(ctx);
            crate::three::solid_scatters(ctx);
        }
        crate::interact::choose(ctx);
        self.exec.run_list(self.systems, 0, ctx, 0, Some(tick));
        #[cfg(feature = "3d")]
        crate::three::gltf_motion::after_tick(ctx);
        ctx.set_sim_steps(1);
        ctx.world.return_idle_ids();
        if again {
            // The load took back what the frames since played too.
            let dt = ctx.net.frame_times.after(tick);
            self.played.advance(ctx, dt);
        }
        ctx.net.resimulating = false;
        ctx.audio.replaying = false;
        ctx.ui.mute_toasts(false);
        ctx.advance_tick();
        if again {
            ctx.time.ran_again();
        }
    }
}

/// Ids for [`System::id`]; 0 means "outside any system".
fn next_system_id() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(1024);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    assert!(
        id >= 1024,
        "system ID space exhausted; create fewer systems in one process"
    );
    id
}

/// Reads what came over the network, once before the systems of a frame.
fn poll_network(ctx: &mut Ctx) {
    let now = ctx.time.elapsed();
    ctx.net
        .begin_frame(now, &mut ctx.world, &mut ctx.events, &mut ctx.storage);
    ctx.enter_shared_level();
    ctx.dress_replicas();
}

/// This frame's timing: the clock at the current sim speed (0 while
/// paused), plus any single steps requested with `ctx.time.step()`.
///
/// While an input scenario runs, a frame runs one tick at most: a scenario
/// feeds by tick, and frame systems and the UI see one frame's input at a
/// time. A headless run has one tick per frame, and a windowed run of the
/// same scenario has to see the same input.
///
/// - Steps that were asked for (a tool stepping a paused game) are never
///   lost: the ones that don't fit this frame stay queued for the next.
/// - The clock's own extra ticks are dropped, as the clock drops what it
///   can't catch up on: a window that draws slower than the simulation
///   ticks runs the scenario slower than real time, with no backlog during
///   it and no burst after it.
fn frame_timing(clock: &mut Clock, ctx: &mut Ctx, frame_dt: f64) -> FrameTiming {
    let speed = ctx.effective_sim_speed();
    frame_timing_at(speed, clock, ctx, frame_dt)
}

/// [`frame_timing`] with the clock at `speed`.
fn frame_timing_at(speed: f64, clock: &mut Clock, ctx: &mut Ctx, frame_dt: f64) -> FrameTiming {
    let mut timing = clock.advance(frame_dt, speed);
    let asked = ctx.take_pending_steps();
    if ctx.input.scenarios.run.is_none() {
        timing.fixed_steps += asked;
        timing.game += f64::from(asked) * ctx.time.fixed_step();
        ctx.time.set_asked_steps(asked);
        return timing;
    }
    // One step at most: it always runs.
    ctx.time.set_asked_steps(0);
    if timing.fixed_steps > 0 {
        // The clock's tick is this frame's; everything asked for waits.
        timing.fixed_steps = 1;
        ctx.time.queue_steps(u64::from(asked));
    } else if asked > 0 {
        timing.fixed_steps = 1;
        ctx.time.set_asked_steps(1);
        ctx.time.queue_steps(u64::from(asked - 1));
    }
    timing.game = f64::from(timing.fixed_steps) * ctx.time.fixed_step();
    timing
}

/// Before the systems of tick `tick`: platforms go on along their way.
fn before_tick(ctx: &mut Ctx, tick: u64) {
    ctx.get_levels_ready();
    ctx.wipe_before_tick();
    let dt = ctx.time.dt();
    let time = ctx.net.replication.level_time();
    let time = time.unwrap_or_else(|| tick as f64 * f64::from(dt));
    crate::moving_platform::before_tick(&mut ctx.world, time, dt);
    crate::path::before_tick(ctx, dt);
    #[cfg(feature = "3d")]
    crate::blocks::follow(ctx);
}

/// Predicted steps are about to run: the level they ask is what the last
/// physics step had.
fn show_level(ctx: &mut Ctx) {
    let Some(_grounds) = ctx.net.replication.grounds() else {
        return;
    };
    #[cfg(feature = "physics")]
    _grounds.follow(&ctx.physics, &mut ctx.world);
    #[cfg(feature = "physics3d")]
    _grounds.follow3d(&ctx.physics3d, &mut ctx.world);
}

fn end_timings(ctx: &mut Ctx) {
    for t in &mut ctx.perf.timings {
        t.avg_ms += (t.last_ms - t.avg_ms) * 0.05;
    }
}

/// Whether a rollback session ran no new tick after `before`: it waits for
/// the other players.
fn session_waited(ctx: &Ctx, before: u64) -> bool {
    ctx.net.rollback.is_some() && ctx.time.sim_tick() == before
}

fn in_lockstep(ctx: &Ctx) -> bool {
    ctx.net.lockstep.state() != crate::net::LockstepState::Offline
}

/// Drops the removals of tracked components that every one of `systems` has
/// already been shown (those logged before the oldest of their last runs),
/// and replication's server has read, so the logs don't grow. A system that hasn't run in this world yet keeps
/// everything: while one never runs (the simulation is paused, say), the
/// removal logs of tracked components grow with every removal.
fn forget_seen_removals<'a>(ctx: &mut Ctx, systems: impl Iterator<Item = &'a System>) {
    // Also once per frame or tick: slots set aside for deferred spawns
    // that no buffer took go back to the world. A lockstep or rollback
    // session does it after every tick it runs instead, so the ids commands
    // get don't depend on how many ticks a frame ran.
    if ctx.net.rollback.is_none() && !in_lockstep(ctx) {
        ctx.world.return_idle_ids();
    }
    let systems = systems.map(|s| s.changes_seen.in_world(&ctx.world).at()).min();
    // Replication's server reads removals too, once a tick.
    let replication = ctx.net.replication.changes_seen(&ctx.world);
    // So does the main view's model collection, after the frame's systems
    // (asked every time, so one that stopped collecting lets go). It only
    // holds the logs back further, never lets more go.
    #[cfg(feature = "3d")]
    let renderer = ctx.gfx.frame3d.changes_seen(&ctx.world);
    #[cfg(not(feature = "3d"))]
    let renderer: Option<ponko_ecs::Tick> = None;
    // And the 3D physics step, whose own run ends after it has read them.
    #[cfg(feature = "physics3d")]
    let physics = ctx.physics3d.changes_seen();
    #[cfg(not(feature = "physics3d"))]
    let physics: Option<ponko_ecs::Tick> = None;
    if let Some(oldest) = systems.into_iter().chain(replication).chain(physics).min() {
        ctx.world
            .forget_removed(renderer.map_or(oldest, |seen| seen.min(oldest)));
    }
}

/// Runs one system, applies its commands, and records how long both took.
#[inline]
fn run_one(s: &mut System, ctx: &mut Ctx, timing_index: usize) {
    // Input the system before fed reaches the retained UI first.
    ctx.feed_ui_same_frame();
    // And so do the settings it changed.
    ctx.follow_settings();
    #[cfg(feature = "profiling")]
    puffin::profile_scope!("system", s.name);
    // This thread's count (with the workers of its parallel loops): what
    // other threads do meanwhile isn't the system's.
    let allocs_before = ctx.perf.state.on.then(crate::perf::thread_alloc_counts);
    let start = Instant::now();
    ctx.random_stream = s.stream;
    crate::slow_frames::in_system(Some((timing_index, s.name)));
    ctx.events.enter(s.id);
    // Change filters in this system report what happened since it last ran.
    ctx.world.set_changes_since(s.changes_seen.in_world(&ctx.world));
    ctx.sync_services();
    // View systems can't reach anything undeclared; only `Ctx` systems
    // with a declaration need the recorder.
    #[cfg(debug_assertions)]
    let check = s.access.as_ref().filter(|_| !s.enforced);
    #[cfg(debug_assertions)]
    if check.is_some() {
        crate::access::begin_check(ctx);
    }
    match &mut s.run {
        Run::Ctx(f) => f(ctx),
        Run::View(runner) => runner.as_mut().expect("a batch gives its systems back").run_alone(ctx),
    }
    #[cfg(debug_assertions)]
    if let Some(access) = check {
        crate::access::end_check(ctx, s.name, access);
    }
    // As the system: what it left for later reads events where it stopped.
    ctx.apply_commands();
    ctx.events.enter(0);
    // The system's own changes (and its commands, just applied) belong to
    // the tick that ends here, so it won't be shown them next time; every
    // other system will. Code outside systems sees everything.
    // If the system replaced the world, this is the new world's tick.
    s.changes_seen = ChangesSeen {
        world: ctx.world.id(),
        tick: ctx.world.advance_change_tick(),
    };
    ctx.world.set_changes_since(ponko_ecs::Tick::default());
    crate::slow_frames::in_system(None);
    ctx.perf.timings[timing_index].last_ms += start.elapsed().as_secs_f32() * 1000.0;
    if let Some(before) = allocs_before {
        let made = crate::perf::thread_alloc_counts().count.saturating_sub(before.count);
        ctx.perf.state.add_system_allocs(timing_index, made);
    }
}

impl System {
    /// A `Ctx` system with no options set.
    fn new<F: FnMut(&mut Ctx) + 'static>(f: F) -> Self {
        Self::from_config(f.into_system())
    }

    /// The system `config` describes, not yet in a phase.
    ///
    /// # Panics
    /// If it is a view system whose declaration a view can't have.
    #[track_caller]
    fn from_config(config: SystemConfig) -> Self {
        let SystemConfig {
            run,
            name,
            builtin,
            every,
            access,
            conditions,
        } = config;
        let id = next_system_id();
        // State conditions read the state: declared, so the scheduler sees it.
        let with_conditions = |access| conditions.iter().fold(access, |a, c| c.declare(a));
        let (run, access, enforced) = match run {
            system::ConfigRun::Ctx(f) => (Run::Ctx(f), access.map(with_conditions), false),
            system::ConfigRun::View(f) => {
                // A view system that declares nothing can reach nothing.
                let access = with_conditions(access.unwrap_or_default());
                if let Some(problem) = access.view_problem() {
                    panic!("Game::add: view system `{name}` {problem}");
                }
                let runner = crate::system_view::ViewRunner::new(name, access.clone(), f);
                (Run::View(Some(Box::new(runner))), Some(access), true)
            }
        };
        System {
            key: SystemId(id),
            builtin,
            name,
            stage: Phase::AfterPhysics,
            run,
            every,
            phase: 0,
            id,
            stream: 0,
            access,
            last: false,
            changes_seen: ChangesSeen::default(),
            enforced,
            barrier: false,
            conditions,
        }
    }

    /// Whether its run conditions hold now (always, without any).
    #[inline]
    fn conditions_hold(&mut self, ctx: &mut Ctx) -> bool {
        self.conditions.is_empty() || self.conditions.iter_mut().all(|c| c.holds(ctx))
    }

    /// [`conditions_hold`](Self::conditions_hold) for a system in a batch,
    /// whose conditions only read the world.
    #[inline]
    fn batch_conditions_hold(&self, world: &ponko_ecs::World) -> bool {
        self.conditions.iter().all(|c| c.holds_in_batch(world))
    }

    /// A built-in that stays at the end of its phase.
    fn last<F: FnMut(&mut Ctx) + 'static>(f: F) -> Self {
        let mut s = System::new(f);
        s.last = true;
        s
    }
}

/// Boxes system `f`. With the `hotpatch` feature, each call goes through
/// subsecond's jump table, so a patched version of the system (and of what
/// it calls) runs from the next call on.
#[cfg(not(feature = "hotpatch"))]
fn hot<F: FnMut(&mut Ctx) + 'static>(f: F) -> SystemFn {
    Box::new(f)
}

#[cfg(feature = "hotpatch")]
fn hot<F: FnMut(&mut Ctx) + 'static>(mut f: F) -> SystemFn {
    /// Calls the system. A zero-sized function item, instantiated in the
    /// game's crate, so subsecond finds its patched version in the jump
    /// table (a pointer-sized `&mut F` would be taken for a fn pointer).
    fn call<F: FnMut(&mut Ctx)>(f: &mut F, ctx: &mut Ctx) {
        f(ctx);
    }
    Box::new(move |ctx: &mut Ctx| {
        // A patch that changed code "above" this system (in its caller)
        // can't run in place; skip this call, the next one is current.
        let _ = subsecond::HotFn::current(call::<F>).try_call((&mut f, ctx));
    })
}

/// Boxes view system `f`, like [`hot`] does for `Ctx` systems.
#[cfg(not(feature = "hotpatch"))]
fn hot_view<F>(f: F) -> crate::system_view::ViewFn
where
    F: FnMut(&mut crate::system_view::SystemView<'_>) + Send + 'static,
{
    Box::new(f)
}

#[cfg(feature = "hotpatch")]
fn hot_view<F>(mut f: F) -> crate::system_view::ViewFn
where
    F: FnMut(&mut crate::system_view::SystemView<'_>) + Send + 'static,
{
    /// As in `hot`: a zero-sized function item for subsecond's jump table.
    fn call<F: FnMut(&mut crate::system_view::SystemView<'_>)>(
        f: &mut F,
        view: &mut crate::system_view::SystemView<'_>,
    ) {
        f(view);
    }
    Box::new(move |view: &mut crate::system_view::SystemView<'_>| {
        let _ = subsecond::HotFn::current(call::<F>).try_call((&mut f, view));
    })
}

/// With the `hotpatch` feature: takes patches from `ponko run --hot` or the
/// editor, whichever started the game.
fn connect_hotpatch() {
    #[cfg(all(feature = "hotpatch", not(target_arch = "wasm32")))]
    crate::hot::connect();
}

/// What a [`Game::setup`] closure may return: nothing, or a closure to run every frame.
///
/// Implemented for `()` and for every `FnMut(&mut Ctx)`.
#[doc(hidden)]
pub trait SetupResult {
    #[doc(hidden)]
    fn into_frame_fn(self) -> Option<SystemFn>;
}

impl SetupResult for () {
    fn into_frame_fn(self) -> Option<SystemFn> {
        None
    }
}

impl<F: FnMut(&mut Ctx) + 'static> SetupResult for F {
    fn into_frame_fn(self) -> Option<SystemFn> {
        Some(Box::new(self))
    }
}

impl Game {
    /// Describes a game window with a title and size in (logical) pixels.
    ///
    /// Nothing opens until you call [`run`](Self::run).
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// Game::new("Layout", 1280, 720).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.window_size(), vec2(1280.0, 720.0));
    /// });
    /// ```
    pub fn new(title: impl Into<String>, width: u32, height: u32) -> Self {
        let mut game = Self {
            setups: Vec::new(),
            title: title.into(),
            width,
            height,
            fixed_hz: DEFAULT_FIXED_HZ,
            max_sim_time: crate::time::MAX_SIM_TIME_PER_FRAME,
            fixed_hz_set: false,
            seed: crate::random::DEFAULT_SEED,
            vsync: true,
            report_slow_frames: cfg!(debug_assertions),
            hdr_output: crate::render::HdrOutput::default(),
            #[cfg(feature = "3d")]
            graphics_quality: None,
            fullscreen: false,
            device: None,
            player_part: None,
            restore_window: false,
            first_window: None,
            sim_systems: Vec::new(),
            systems: Vec::new(),
            late_systems: Vec::new(),
            draw_systems: vec![
                System::new(animate_sprites),
                System::new(draw_tilemaps),
                System::new(draw_sprites),
                System::new(draw_particles),
            ],
            spatial_cell: None,
            #[cfg(feature = "physics")]
            gravity: None,
            #[cfg(feature = "physics3d")]
            gravity3d: None,
            #[cfg(any(feature = "physics", feature = "physics3d"))]
            collision_layers: Default::default(),
            net: None,
            messages: None,
            lobby: None,
            replication: None,
            control: control::env_control(),
            hot_reload: cfg!(debug_assertions),
            pixel_art: None,
            bars: None,
            window_fit: Default::default(),
            resizable: true,
            default_filter: Default::default(),
            level_classes: Default::default(),
            image_limits: None,
            inspector: cfg!(debug_assertions),
            on_screen_messages: cfg!(debug_assertions),
            debug_draw: None,
            input_scenario: None,
            input_injection: false,
            headless_frames: false,
            headless_frame_duration: None,
            headless_frame_rate: None,
            #[cfg(all(feature = "window", not(target_arch = "wasm32")))]
            draw_offscreen: false,
            #[cfg(all(feature = "bench-internals", not(target_arch = "wasm32")))]
            bench_after_frame: None,
            parallel: false,
            parallel_threshold: None,
            parallel_env: true,
            web_threads: None,
            pending_barriers: Vec::new(),
            order: Vec::new(),
            exec: batch::Exec::default(),
            app_id: None,
            data_dir: None,
            states: Vec::new(),
            state_changes: Vec::new(),
            ext: plugin::Extensions::default(),
            console_registry: crate::console::Console::default(),
            console_key: crate::console::DEFAULT_KEY,
            gamepad_backend: None,
            crash: crate::crash::CrashReports::default(),
            #[cfg(feature = "clips")]
            clip_key: None,
            #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
            clip_run: None,
            problems: None,
            project: None,
            own_settings: None,
        };
        game.insert_system(Phase::BeforePhysics, System::last(crate::systems::play_sequences));
        game.insert_system(Phase::BeforePhysics, System::last(crate::systems::play_timelines));
        game.insert_system(Phase::BeforePhysics, System::last(crate::systems::play_tweens));
        #[cfg(feature = "physics3d")]
        game.insert_system(Phase::BeforePhysics, System::last(crate::water::float_bodies));
        game.insert_system(Phase::AfterPhysics, System::last(crate::systems::step_nav2d));
        #[cfg(feature = "navmesh")]
        game.insert_system(Phase::AfterPhysics, {
            let mut step = System::last(crate::nav3d::step_unless_the_game_did);
            let (id, name) = builtin_id(std::any::type_name_of_val(&crate::systems::step_navmesh3d)).unzip();
            step.builtin = id;
            step.name = name.unwrap_or(step.name);
            step
        });
        game.insert_system(Phase::SimLast, System::last(crate::systems::follow_attachments));
        game.insert_system(Phase::SimLast, System::last(crate::systems::expire_lifetimes));
        game.insert_system(Phase::SimLast, System::last(crate::systems::step_fog));
        game.insert_system(Phase::Animate, System::last(crate::systems::play_real_time_timelines));
        game.insert_system(Phase::Animate, System::last(crate::systems::play_real_time_tweens));
        #[cfg(feature = "3d")]
        game.insert_system(Phase::Animate, System::last(crate::systems::update_animators));
        game.insert_system(Phase::Animate, System::last(crate::systems::update_skeletons2d));
        game.insert_system(Phase::Animate, System::last(crate::systems::update_particles));
        game.insert_system(Phase::Animate, System::last(crate::systems::update_camera_rigs));
        #[cfg(feature = "3d")]
        game.insert_system(Phase::Late, System::last(crate::water::update_water));
        // After every system that may still turn the camera (a shake).
        #[cfg(feature = "3d")]
        game.insert_system(Phase::Draw, System::last(crate::water::aim_mirrors));
        game.insert_system(Phase::Draw, System::last(crate::systems::update_audio2d));
        #[cfg(feature = "3d")]
        game.insert_system(Phase::Draw, System::last(crate::systems::update_audio3d));
        game
    }

    /// Adds a system to `phase` and returns the game, to chain more builder
    /// calls; [`add_system`](Self::add_system) returns the system's id
    /// instead. The general form of [`sim_system`](Self::sim_system)
    /// (`Phase::AfterPhysics`) and [`system`](Self::system) (`Phase::Frame`).
    ///
    /// `system` is anything that is [`IntoSystem`]:
    ///
    /// - a function or closure that takes `&mut Ctx`. It may use the whole
    ///   engine and always runs alone, in order;
    /// - a **view system**: a `Send` function or closure that takes
    ///   `&mut SystemView` and gets exactly what its declaration lists, so
    ///   the declaration is enforced by the view, not trusted. View systems
    ///   run one at a time, in order, unless
    ///   [`parallel_systems`](Self::parallel_systems) is on: then the ones
    ///   of a phase that don't conflict share a batch and may run at the
    ///   same time;
    /// - either of them with options: [`named`](IntoSystem::named),
    ///   [`every`](IntoSystem::every) (an interval in ticks) and
    ///   [`access`](IntoSystem::access) (what it reads and writes).
    ///
    /// A closure names its parameter type (`|ctx: &mut Ctx| ...`): that is
    /// how Rust tells the two kinds of system apart.
    ///
    /// Built-in physics always uses `Phase::Physics`; use `BeforePhysics` for
    /// logic that must affect the current physics step. See
    /// [`SystemAccess`](crate::access::SystemAccess), the
    /// [`schedule`](crate::schedule) module and the guide's "Systems",
    /// "Declared system access" and "Parallel systems" chapters.
    ///
    /// ```
    /// use ponko::access::{Service, SystemAccess};
    /// use ponko::prelude::*;
    /// use ponko::system_view::SystemView;
    ///
    /// #[derive(Component)]
    /// struct Pos(f32);
    /// #[derive(Component)]
    /// struct Vel(f32);
    ///
    /// fn steer(ctx: &mut Ctx) {
    ///     ctx.world.query::<&mut Vel>().for_each(|v| v.0 = 1.0);
    /// }
    /// fn movement(sys: &mut SystemView) {
    ///     let dt = sys.dt();
    ///     sys.world.query::<(&mut Pos, &Vel)>().for_each(|(p, v)| p.0 += v.0 * dt);
    /// }
    ///
    /// let mut world = Game::new("add", 1, 1)
    ///     .add(Phase::BeforePhysics, steer)
    ///     .add(
    ///         Phase::AfterPhysics,
    ///         movement.access(SystemAccess::new().write::<Pos>().read::<Vel>().read_service(Service::Time)),
    ///     )
    ///     .add(Phase::SimLast, (|_: &mut Ctx| {}).named("bookkeeping").every(30))
    ///     .run_headless_with(60, |ctx| {
    ///         ctx.world.spawn((Pos(0.0), Vel(0.0)));
    ///     });
    /// let x = world.query::<&Pos>().iter().next().unwrap().0;
    /// assert!((x - 1.0).abs() < 1e-4);
    /// ```
    ///
    /// # Panics
    /// - If the system has an interval ([`every`](IntoSystem::every)) above 1
    ///   and `phase` is a per-frame phase (`Frame` through `Draw`).
    /// - If it is a view system and its declaration can't be a view's:
    ///   exclusive, items without a Rust type (the C/C++ path), or a service
    ///   the view doesn't offer (`gfx`, `ui`, `assets`, `perf`, or writing
    ///   `input`, `time` or `spatial`). Those systems take `&mut Ctx`.
    #[track_caller]
    pub fn add<T>(mut self, phase: Phase, system: impl IntoSystem<T>) -> Self {
        self.add_config(phase, system.into_system());
        self
    }

    /// Adds one that stays at the end of its phase, after those added later.
    pub(crate) fn add_last(&mut self, phase: Phase, system: impl FnMut(&mut Ctx) + 'static) {
        self.insert_system(phase, System::last(system));
    }

    /// Adds a system to `phase` and returns its id, for
    /// [`remove`](Self::remove) and [`order`](Self::order), instead of the
    /// game: [`add`](Self::add) for when the id is needed. It is the one
    /// builder method that borrows the game instead of taking and
    /// returning it, so it doesn't chain.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut game = Game::new("ids", 1, 1);
    /// let id = game.add_system(Phase::AfterPhysics, |_: &mut Ctx| {});
    /// assert_eq!(game.system_count(id), 1);
    /// assert_eq!(game.remove(id).system_count(id), 0);
    /// ```
    ///
    /// # Panics
    /// As [`add`](Self::add).
    #[track_caller]
    pub fn add_system<T>(&mut self, phase: Phase, system: impl IntoSystem<T>) -> SystemId {
        self.add_config(phase, system.into_system())
    }

    #[track_caller]
    fn add_config(&mut self, phase: Phase, config: SystemConfig) -> SystemId {
        assert!(
            config.every == 1 || phase <= Phase::SimLast,
            "Game::add: system `{}` has an interval, and only fixed-tick phases take one",
            config.name
        );
        let mut s = System::from_config(config);
        if s.every > 1 {
            // Spread systems of one interval over its ticks.
            let same = self.sim_systems.iter().filter(|x| x.every == s.every).count() as u32;
            s.phase = same % s.every;
        }
        self.insert_system(phase, s)
    }

    /// Lets view systems (see [`add`](Self::add)) that don't conflict
    /// run at the same time, on several threads. Off by default: then every
    /// system runs alone, in order, as always.
    ///
    /// On, the systems of each phase are put into stages
    /// ([`schedule_plan`](Self::schedule_plan) shows them): view systems
    /// whose declarations don't conflict share a **batch**; every other
    /// system (all `&mut Ctx` systems, and view systems that hold sound, a
    /// camera, a physics world or networking) is a stage of its own, which
    /// no system moves across. Between those, a view system goes to the
    /// earliest stage after every system whose work it must see, so it may
    /// run ahead of systems registered before it that it doesn't interact
    /// with. Systems that conflict keep their registration order. Commands recorded in a
    /// batch are applied, and events sent in it become visible, when the
    /// batch ends, in registration order; the conflict rules make sure no
    /// system could have seen them earlier anyway.
    ///
    /// The simulation comes out the same as with it off, whatever the
    /// threads do, down to the world's change ticks: a game in lockstep can
    /// turn it on for some players only. Off, the scheduler never touches
    /// the thread pool (rayon's global pool): a game that doesn't turn it
    /// on gets no threads from here and can still configure the pool.
    ///
    /// If a system of a batch panics, the batch's other systems still run
    /// (as they may already be running on other threads), then the panic
    /// is passed on. That batch has no barrier: the commands its systems
    /// recorded and the events they sent are dropped.
    /// A batch whose systems are too cheap to be worth another thread runs
    /// in order on the game's thread ([`parallel_threshold`](Self::parallel_threshold)),
    /// and so do all batches while the profiler is on, on the web, and on a
    /// machine with one core. Many tiny systems don't get faster: see the
    /// guide's "Parallel systems" chapter for measurements.
    ///
    /// The environment variable `PONKO_PARALLEL_SYSTEMS` overrides this:
    /// `1` on, `0` off, `always` on with a threshold of zero (every batch
    /// goes to the thread pool, for tests).
    ///
    /// ```
    /// use ponko::access::SystemAccess;
    /// use ponko::prelude::*;
    /// use ponko::system_view::SystemView;
    ///
    /// #[derive(Component)]
    /// struct Pos(f32);
    /// #[derive(Component)]
    /// struct Health(i32);
    ///
    /// fn drift(sys: &mut SystemView) {
    ///     sys.world.query::<&mut Pos>().for_each(|p| p.0 += 1.0);
    /// }
    /// fn decay(sys: &mut SystemView) {
    ///     sys.world.query::<&mut Health>().for_each(|h| h.0 -= 1);
    /// }
    ///
    /// let mut world = Game::new("parallel", 1, 1)
    ///     .parallel_systems(true)
    ///     .add(Phase::AfterPhysics, drift.access(SystemAccess::new().write::<Pos>()))
    ///     .add(Phase::AfterPhysics, decay.access(SystemAccess::new().write::<Health>()))
    ///     .run_headless_with(10, |ctx| {
    ///         ctx.world.spawn((Pos(0.0), Health(100)));
    ///     });
    /// let mut rows = world.query::<(&Pos, &Health)>();
    /// let (p, h) = rows.iter().next().unwrap();
    /// assert_eq!((p.0, h.0), (10.0, 90));
    /// ```
    pub fn parallel_systems(mut self, on: bool) -> Self {
        self.parallel = on;
        self.exec.invalidate();
        self
    }

    /// How much work a batch must have before it goes to other threads,
    /// with [`parallel_systems`](Self::parallel_systems) on: the usual run
    /// time of its systems, without the slowest one (the batch takes at
    /// least that long on any number of threads). Below it, the batch runs in order on the game's
    /// thread, where waking other threads would cost more than it saves.
    /// The default is
    /// [`DEFAULT_PARALLEL_THRESHOLD`](crate::schedule::DEFAULT_PARALLEL_THRESHOLD),
    /// from the benchmarks in the guide; `Duration::ZERO` sends every batch
    /// to the pool. It only changes speed, never results.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use std::time::Duration;
    /// let game = Game::new("t", 1, 1).parallel_systems(true).parallel_threshold(Duration::from_micros(200));
    /// # let _ = game;
    /// ```
    pub fn parallel_threshold(mut self, work: Duration) -> Self {
        self.parallel_threshold = Some(work);
        self.exec.invalidate();
        self
    }

    /// Whether the environment variable `PONKO_PARALLEL_SYSTEMS` may
    /// override [`parallel_systems`](Self::parallel_systems) and
    /// [`parallel_threshold`](Self::parallel_threshold) (it may, by
    /// default). For tests that compare a game with the scheduler off, on
    /// in order, and on threads: their settings must hold whatever the
    /// test run's environment says.
    #[doc(hidden)]
    pub fn parallel_systems_env(mut self, obeyed: bool) -> Self {
        self.parallel_env = obeyed;
        self.exec.invalidate();
        self
    }

    /// How many worker threads a web build with threads starts for the
    /// frame's parallel work: parallel queries and the batches of
    /// [`parallel_systems`](Self::parallel_systems) (jobs get half as many
    /// of their own). By default one fewer than the browser's logical cores
    /// (the page's own thread waits while they work), at most 16; `1` keeps
    /// the game on the page's thread, as a build without threads runs.
    ///
    /// Only a web build compiled with threads, on a cross-origin isolated
    /// page, starts workers (the guide's "Threads on the web"); anywhere
    /// else this does nothing. Desktop builds use every core, through
    /// rayon (`RAYON_NUM_THREADS` limits them).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let game = Game::new("t", 1, 1).web_threads(4);
    /// # let _ = game;
    /// ```
    pub fn web_threads(mut self, threads: usize) -> Self {
        self.web_threads = Some(threads);
        self
    }

    /// Puts a barrier into `phase`, after the systems added to it so far:
    /// the next system added to the phase starts a new stage, so it and
    /// everything after it see the applied commands and the events of
    /// everything before. Only matters with
    /// [`parallel_systems`](Self::parallel_systems) on, where it splits
    /// what would be one batch; without it, every system is already a
    /// stage. A barrier with no system after it does nothing.
    ///
    /// ```
    /// use ponko::access::SystemAccess;
    /// use ponko::prelude::*;
    /// use ponko::system_view::SystemView;
    /// #[derive(Component)]
    /// struct A;
    /// #[derive(Component)]
    /// struct B;
    /// let plan = Game::new("barrier", 1, 1)
    ///     .add(Phase::Frame, (|_: &mut SystemView| {}).access(SystemAccess::new().write::<A>()))
    ///     .barrier(Phase::Frame)
    ///     .add(Phase::Frame, (|_: &mut SystemView| {}).access(SystemAccess::new().write::<B>()))
    ///     .schedule_plan();
    /// assert_eq!(plan.stages_in(Phase::Frame).len(), 2);
    /// ```
    pub fn barrier(mut self, phase: Phase) -> Self {
        if !self.pending_barriers.contains(&phase) {
            self.pending_barriers.push(phase);
        }
        self
    }

    /// Says that `second` must see `first`'s work: `second` runs in a later
    /// stage than `first`, never in the same batch or ahead of it, even if
    /// their declarations don't conflict (for an order that the
    /// declarations can't show, such as two systems that talk through a
    /// file or a channel). With the scheduler on, a view system that
    /// doesn't interact with the systems registered before it may run
    /// ahead of them; this is how to stop that for a pair. `first` must already run before `second`: an
    /// earlier phase, or registered first in the same phase. Ids come from
    /// [`add_system`](Self::add_system); a removed system's pair is ignored.
    ///
    /// # Panics
    /// When the game starts (or its [`schedule_plan`](Self::schedule_plan)
    /// is made), if `second` runs before `first`. That is checked with the
    /// scheduler on or off, so turning it on can't be what makes a game
    /// panic.
    ///
    /// ```
    /// use ponko::access::SystemAccess;
    /// use ponko::prelude::*;
    /// use ponko::system_view::SystemView;
    /// #[derive(Component)]
    /// struct A;
    /// #[derive(Component)]
    /// struct B;
    /// let mut game = Game::new("order", 1, 1);
    /// let first = game.add_system(Phase::Frame, (|_: &mut SystemView| {}).access(SystemAccess::new().write::<A>()));
    /// let second = game.add_system(Phase::Frame, (|_: &mut SystemView| {}).access(SystemAccess::new().write::<B>()));
    /// assert_eq!(game.schedule_plan().stages_in(Phase::Frame).len(), 1);
    /// let game = game.order(first, second);
    /// assert_eq!(game.schedule_plan().stages_in(Phase::Frame).len(), 2);
    /// ```
    pub fn order(mut self, first: SystemId, second: SystemId) -> Self {
        self.order.push((first, second));
        self.exec.invalidate();
        self
    }

    /// The stages the systems run in with
    /// [`parallel_systems`](Self::parallel_systems) on: which systems share
    /// a batch, which run alone, and why each stage starts where it does.
    /// The plan doesn't depend on whether it is on. Print it to see why two
    /// systems don't run together.
    ///
    /// # Panics
    /// If an [`order`](Self::order) pair contradicts the run order.
    ///
    /// ```
    /// use ponko::access::SystemAccess;
    /// use ponko::prelude::*;
    /// use ponko::system_view::SystemView;
    /// #[derive(Component)]
    /// struct A;
    /// #[derive(Component)]
    /// struct B;
    /// let game = Game::new("plan", 1, 1)
    ///     .add(Phase::AfterPhysics, (|_: &mut SystemView| {}).access(SystemAccess::new().write::<A>()).named("a"))
    ///     .add(Phase::AfterPhysics, (|_: &mut SystemView| {}).access(SystemAccess::new().write::<B>()).named("b"));
    /// let plan = game.schedule_plan();
    /// assert_eq!(plan.batches().count(), 1, "they touch different data: one batch");
    /// println!("{plan}");
    /// ```
    #[must_use]
    #[track_caller]
    pub fn schedule_plan(&self) -> crate::schedule::SchedulePlan {
        crate::schedule::plan(&self.plan_inputs(), &self.order)
    }

    /// Every system in run order, as the planner takes them.
    fn plan_inputs(&self) -> Vec<crate::schedule::PlanInput<'_>> {
        let lists = [&self.sim_systems, &self.systems, &self.late_systems, &self.draw_systems];
        (lists.into_iter().enumerate())
            .flat_map(|(list, systems)| {
                systems.iter().map(move |s| crate::schedule::PlanInput {
                    name: s.name,
                    // Late and draw systems report their list's phase
                    // (built-ins are added without setting `stage`).
                    phase: match list {
                        2 => Phase::Late,
                        3 => Phase::Draw,
                        _ => s.stage,
                    },
                    list: list as u8,
                    id: s.key,
                    access: s.access.as_ref(),
                    view: s.enforced,
                    // A batch runs every tick: an interval system stays alone.
                    interval: s.every > 1,
                    condition: s.conditions.iter().any(crate::state::Condition::reads_ctx),
                    barrier: s.barrier,
                })
            })
            .collect()
    }

    /// Every system in run order with its declared access, and which
    /// declared systems in the same phase could run together.
    ///
    /// ```
    /// use ponko::access::SystemAccess;
    /// use ponko::prelude::*;
    /// use ponko::system_view::SystemView;
    /// #[derive(Component)]
    /// struct A;
    /// #[derive(Component)]
    /// struct B;
    /// let report = Game::new("report", 1, 1)
    ///     .add(Phase::AfterPhysics, (|_: &mut SystemView| {}).access(SystemAccess::new().write::<A>()).named("a"))
    ///     .add(Phase::AfterPhysics, (|_: &mut SystemView| {}).access(SystemAccess::new().write::<B>()).named("b"))
    ///     .access_report();
    /// assert!(report.parallel_pairs().any(|pair| pair == ("a", "b")));
    /// ```
    #[must_use]
    pub fn access_report(&self) -> crate::access::AccessReport {
        let systems = (self.sim_systems.iter())
            .chain(&self.systems)
            .chain(&self.late_systems)
            .chain(&self.draw_systems)
            .map(|s| crate::access::ReportedSystem {
                id: s.key,
                name: s.name,
                phase: s.stage,
                access: s.access.clone(),
                enforced: s.enforced,
            })
            .collect();
        crate::access::AccessReport::new(systems)
    }

    fn insert_system(&mut self, phase: Phase, mut s: System) -> SystemId {
        let id = s.key;
        s.stage = phase;
        // The engine's own copy of a built-in makes room for the game's.
        if !s.last
            && let Some(own) = s.builtin
        {
            for list in [
                &mut self.sim_systems,
                &mut self.systems,
                &mut self.late_systems,
                &mut self.draw_systems,
            ] {
                list.retain(|x| !x.last || x.builtin != Some(own));
            }
        }
        // A pending barrier belongs to the next system the game adds, not
        // to a built-in that stays at the end of the phase.
        if !s.last
            && let Some(i) = self.pending_barriers.iter().position(|&p| p == phase)
        {
            self.pending_barriers.swap_remove(i);
            s.barrier = true;
        }
        self.exec.invalidate();
        let systems = match phase {
            Phase::Input | Phase::BeforePhysics | Phase::Physics | Phase::AfterPhysics | Phase::SimLast => {
                &mut self.sim_systems
            }
            Phase::Frame | Phase::Animate => &mut self.systems,
            Phase::Late => &mut self.late_systems,
            Phase::Draw => &mut self.draw_systems,
        };
        // At the end of the phase; before the built-ins that stay last in it.
        let last = s.last;
        let index = systems.partition_point(|x| x.stage < phase || (x.stage == phase && (last || !x.last)));
        systems.insert(index, s);
        id
    }

    /// Adds startup work: `setup` runs once, after the window and the GPU are
    /// there and before any system. It can spawn entities into `ctx.world`,
    /// and it can return a closure that runs every frame, after the frame
    /// systems. Variables made in `setup` and moved into that closure are
    /// your game state; no structs or traits required.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// fn setup(ctx: &mut Ctx) {
    ///     ctx.world.insert_resource(1_u32);
    /// }
    /// let world = Game::new("t", 1, 1)
    ///     .setup(setup)
    ///     .setup(|ctx| *ctx.world.resource_mut::<u32>() += 1) // runs after the first
    ///     .sim_system(|ctx: &mut Ctx| *ctx.world.resource_mut::<u32>() *= 10)
    ///     .run_headless(1);
    /// assert_eq!(*world.resource::<u32>(), 20);
    /// ```
    ///
    /// Call it as often as you like, before or after adding systems: the
    /// callbacks run in the order they were added, together with the setups
    /// of [plugins](Self::plugin), and deferred commands are applied after
    /// each. [`try_setup`](Self::try_setup) takes work that can fail.
    ///
    /// A whole small game in one closure:
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// Game::new("Counter", 800, 600)
    ///     .setup(|_ctx| {
    ///         let mut clicks = 0;
    ///         move |ctx: &mut Ctx| {
    ///             if ctx.input.mouse_pressed(MouseButton::Left) {
    ///                 clicks += 1;
    ///                 println!("clicks: {clicks}");
    ///             }
    ///         }
    ///     })
    ///     .run();
    /// ```
    pub fn setup<S, U>(mut self, setup: S) -> Self
    where
        S: FnOnce(&mut Ctx) -> U + 'static,
        U: SetupResult,
    {
        self.setups
            .push(Box::new(move |ctx: &mut Ctx| Ok(setup(ctx).into_frame_fn())));
        self
    }

    /// [`setup`](Self::setup) for work that can fail, so `?` works in it.
    /// The first error stops the startup: [`try_run`](Self::try_run) and
    /// [`try_run_headless`](Self::try_run_headless) return it, the other
    /// runners panic with it, and no system runs.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let error = Game::new("t", 1, 1)
    ///     .try_setup(|ctx| {
    ///         let _hero = ctx.gfx.try_load_texture("no/such/hero.png")?;
    ///         Ok(())
    ///     })
    ///     .try_run_headless(1)
    ///     .err()
    ///     .unwrap();
    /// assert_eq!(error.kind(), ErrorKind::NotFound);
    /// ```
    pub fn try_setup<S, U>(mut self, setup: S) -> Self
    where
        S: FnOnce(&mut Ctx) -> Result<U, crate::error::Error> + 'static,
        U: SetupResult,
    {
        self.setups
            .push(Box::new(move |ctx: &mut Ctx| Ok(setup(ctx)?.into_frame_fn())));
        self
    }

    /// Composes an optional module. Its build runs now; its setup runs in
    /// registration order with the [`setup`](Self::setup) callbacks.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// struct Counter;
    /// impl Plugin for Counter {
    ///     fn build(&self, game: Game) -> Game {
    ///         game.sim_system(|ctx: &mut Ctx| *ctx.world.resource_mut::<u32>() += 1)
    ///     }
    ///     fn setup(&self, ctx: &mut Ctx) {
    ///         ctx.world.insert_resource(0u32);
    ///     }
    /// }
    /// let world = Game::new("t", 1, 1).plugin(Counter).run_headless(5);
    /// assert_eq!(*world.resource::<u32>(), 5);
    /// ```
    ///
    /// # Errors at startup
    /// A plugin whose [`name`](Plugin::name) was added already, or whose
    /// [`dependencies`](Plugin::dependencies) weren't all added before it,
    /// isn't built, and the game fails to start with an
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) error that
    /// says which: [`try_run`](Self::try_run) and
    /// [`try_run_headless`](Self::try_run_headless) return it, the other
    /// runners panic with it.
    pub fn plugin(mut self, plugin: impl Plugin + 'static) -> Self {
        if let Err(error) = self.ext.check_plugin(plugin.name()) {
            return self.fail_startup(error);
        }
        if let Some(missing) = self.ext.missing_dependency(&plugin.dependencies()) {
            // Whether the dependency came later is known once every plugin
            // is in: when the game starts.
            let (name, missing) = (plugin.name().to_string(), missing.to_string());
            self.setups.insert(
                self.ext.errors,
                Box::new(move |ctx| {
                    let added_later = ctx.extensions.plugins.contains(&missing);
                    Err(plugin::missing_dependency_error(&name, &missing, added_later))
                }),
            );
            self.ext.errors += 1;
            return self;
        }
        self.ext.added.plugins.push(plugin.name().to_string());
        let mut game = plugin.build(self);
        game.setups
            .push(Box::new(move |ctx| plugin.try_setup(ctx).map(|()| None)));
        game
    }

    /// Whether a plugin of this [`name`](Plugin::name) was added, for a
    /// plugin that adds another only when the game hasn't (adding it twice
    /// is an error) or works with it when it is there.
    ///
    /// ```
    /// use ponko::prelude::{Game, Plugin};
    /// struct Ui;
    /// impl Plugin for Ui {
    ///     fn build(&self, game: Game) -> Game {
    ///         game
    ///     }
    /// }
    /// struct Hud;
    /// impl Plugin for Hud {
    ///     fn build(&self, game: Game) -> Game {
    ///         // Brings its dependency along unless the game added it.
    ///         if game.has_plugin(std::any::type_name::<Ui>()) { game } else { game.plugin(Ui) }
    ///     }
    /// }
    /// let game = Game::new("t", 1, 1).plugin(Ui).plugin(Hud);
    /// assert!(game.has_plugin(std::any::type_name::<Hud>()));
    /// game.try_run_headless(0).unwrap();
    /// ```
    #[must_use]
    pub fn has_plugin(&self, name: &str) -> bool {
        self.ext.has_plugin(name)
    }

    /// Adds a named switch for the game's or a plugin's own debug drawing,
    /// on or off at the start. Systems ask
    /// [`ctx.debug.toggled(name)`](crate::debug::DebugDraw::toggled) before
    /// drawing; tools turn it on and off with the control endpoint's
    /// `debug.draw` method (`{"toggles": {"ai.paths": true}}`), which also
    /// lists every toggle, and code with
    /// [`DebugDraw::set_toggle`](crate::debug::DebugDraw::set_toggle).
    /// Name a plugin's toggles after the plugin (`ai.paths`).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).debug_draw(true).debug_toggle("ai.paths", true).run_headless_with(0, |ctx| {
    ///     assert!(ctx.debug.toggled("ai.paths"));
    /// });
    /// ```
    ///
    /// # Errors at startup
    /// An empty name, a name added already ([`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid))
    /// or more than 64 toggles ([`ErrorKind::Limit`](crate::error::ErrorKind::Limit)):
    /// the game fails to start, as for a duplicate [`plugin`](Self::plugin).
    pub fn debug_toggle(mut self, name: impl Into<String>, on: bool) -> Self {
        let name = name.into();
        if let Err(error) = self.ext.check_toggle(&name) {
            return self.fail_startup(error);
        }
        self.ext.toggles.push((name, on));
        self
    }

    /// Enables or disables the developer console. The default is on in
    /// debug builds that register an entry and off in release builds.
    /// This switch gates both the overlay and command execution through
    /// [`Console::run`](crate::console::Console::run) and control tools. It does not open the endpoint.
    pub fn developer_console(mut self, on: bool) -> Self {
        self.console_registry.enabled = Some(on);
        self
    }

    /// Sets the physical key that opens and closes the console. Defaults to F8.
    /// Backquote opens the [inspector](Self::inspector) while that is on, so
    /// the console can have it only in a game that turns the inspector off.
    pub fn console_key(mut self, key: crate::input::Key) -> Self {
        self.console_key = key;
        self
    }

    /// Registers a developer command and its required positional arguments.
    /// The handler receives validated values and runs on the game thread.
    /// Invalid or duplicate entry or argument names fail at startup.
    pub fn console_command(
        mut self,
        name: impl Into<String>,
        help: impl Into<String>,
        args: &[crate::console::ConsoleArg],
        run: impl FnMut(&mut Ctx, &[crate::console::ConsoleValue]) -> Result<String, crate::error::Error> + 'static,
    ) -> Self {
        match self.console_registry.command(name.into(), help.into(), args, run) {
            Ok(()) => self,
            Err(error) => self.fail_startup(error),
        }
    }

    /// Registers a developer variable. Its initial value fixes its type.
    /// An invalid or duplicate name or a non-finite float fails at startup.
    /// Read the current value in a system with [`ctx.console.value()`](crate::console::Console::value).
    pub fn console_variable(
        mut self,
        name: impl Into<String>,
        help: impl Into<String>,
        initial: crate::console::ConsoleValue,
    ) -> Self {
        match self.console_registry.variable(name.into(), help.into(), initial) {
            Ok(()) => self,
            Err(error) => self.fail_startup(error),
        }
    }

    /// Adds method `name` to the game's control endpoint, as a tool for
    /// agents and scripts: `run` gets the game's [`Ctx`] and the request's
    /// `params`, between frames (or ticks), and returns the answer, or an
    /// error that becomes the reply's error. The endpoint's `methods` and
    /// `capabilities` list it with `about`, marked `"added": true`; ponko-mcp
    /// calls it with its `call_game_method` tool. It costs nothing while
    /// the endpoint is off.
    ///
    /// The name is `namespace.method` in lowercase letters, digits and `_`,
    /// with a namespace of the game's or plugin's own (`weather.set_rain`):
    /// the engine's namespaces (`entity`, `debug`, `perf`, ...) are taken.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::reflect::{JsonValue, json};
    /// struct Rain(f64);
    /// let game = Game::new("t", 1, 1).control_method(
    ///     "weather.set_rain",
    ///     "sets the rain, 0 to 1: params {\"amount\": number}",
    ///     |ctx: &mut Ctx, params: &JsonValue| {
    ///         let amount = params["amount"]
    ///             .as_f64()
    ///             .ok_or_else(|| Error::new(ErrorKind::Invalid, "`amount` must be a number"))?;
    ///         ctx.world.insert_resource(Rain(amount));
    ///         Ok(json!({ "rain": amount }))
    ///     },
    /// );
    /// ```
    ///
    /// # Errors at startup
    /// A name of the wrong shape, in one of the engine's namespaces, or
    /// added already: the game fails to start with an
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) error, as
    /// for a duplicate [`plugin`](Self::plugin).
    pub fn control_method(
        mut self,
        name: impl Into<String>,
        about: impl Into<String>,
        run: impl FnMut(&mut Ctx, &crate::reflect::JsonValue) -> Result<crate::reflect::JsonValue, crate::error::Error>
        + 'static,
    ) -> Self {
        let name = name.into();
        if let Err(error) = self.ext.added.check_name(&name) {
            return self.fail_startup(error);
        }
        self.ext.added.add(name, about.into(), Box::new(run));
        self
    }

    /// Makes the game fail to start with `error`, before any setup runs
    /// (after the errors queued earlier, so the first one is reported).
    fn fail_startup(mut self, error: crate::error::Error) -> Self {
        self.setups.insert(self.ext.errors, Box::new(move |_| Err(error)));
        self.ext.errors += 1;
        self
    }

    /// Removes all registrations with this ID, including built-ins. An absent
    /// or already removed ID is a no-op. Runtime event readers remain distinct
    /// even when multiple registrations share a built-in ID.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut game = Game::new("remove", 1, 1);
    /// let id = game.add_system(Phase::AfterPhysics, |_: &mut Ctx| {});
    /// let game = game.remove(id);
    /// assert_eq!(game.system_count(id), 0);
    /// // Removing it again does nothing.
    /// assert_eq!(game.remove(id).system_count(id), 0);
    /// ```
    pub fn remove(mut self, id: SystemId) -> Self {
        self.remove_id(id);
        self
    }

    /// The first system named `name`, in phase order, without building an
    /// [`AccessReport`](crate::access::AccessReport): for the C API, which
    /// removes systems by name (through `__ffi`).
    pub(crate) fn system_named(&self, name: &str) -> Option<SystemId> {
        (self.sim_systems.iter())
            .chain(&self.systems)
            .chain(&self.late_systems)
            .chain(&self.draw_systems)
            .find(|s| s.name == name)
            .map(|s| s.key)
    }

    fn remove_id(&mut self, id: SystemId) {
        self.exec.invalidate();
        self.sim_systems.retain(|s| s.key != id && s.builtin != Some(id));
        self.systems.retain(|s| s.key != id && s.builtin != Some(id));
        self.late_systems.retain(|s| s.key != id && s.builtin != Some(id));
        self.draw_systems.retain(|s| s.key != id && s.builtin != Some(id));
    }

    /// Plays over the network in deterministic lockstep: `net` from
    /// [`Lockstep::host`](crate::net::Lockstep::host), [`Lockstep::join`](crate::net::Lockstep::join) or
    /// [`Lockstep::loopback`](crate::net::Lockstep::loopback). Ticks then run only once
    /// every player's input for them is in, and the setup and simulation
    /// systems must be deterministic (same seed, no wall clock, no frame
    /// systems changing the world). Without it, `ctx.net.lockstep` is offline.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use std::thread;
    ///
    /// // Two players in one process; over the network it's ponko::net::Lockstep::host / ponko::net::Lockstep::join.
    /// let games: Vec<_> = ponko::net::Lockstep::loopback(2)
    ///     .into_iter()
    ///     .map(|net| thread::spawn(move || {
    ///         let world = Game::new("t", 1, 1).lockstep(net).run_headless(30);
    ///         world.len()
    ///     }))
    ///     .collect();
    /// for g in games {
    ///     assert_eq!(g.join().unwrap(), 0);
    /// }
    /// ```
    pub fn lockstep(mut self, net: crate::net::Lockstep) -> Self {
        self.net = Some(net);
        self
    }

    /// The session given to [`lockstep`](Self::lockstep), for the C API,
    /// which sets one up in several calls.
    #[doc(hidden)]
    pub fn lockstep_mut(&mut self) -> Option<&mut crate::net::Lockstep> {
        self.net.as_mut()
    }

    /// The lobby server that gives games a code to join with
    /// ([`HostOptions::code`](crate::net::HostOptions::code),
    /// [`ctx.net.join`](crate::net::Networking::join)): its address. A browser
    /// can't use that port, so there the same game asks the one after it
    /// (`ws://play.example.com:7701`), and from a page on `https`
    /// `wss://play.example.com`, where a proxy stands in front of the server.
    /// Give a `ws://` or `wss://` URL if yours is somewhere else. The
    /// environment variable `PONKO_LOBBY` names another server, for a test on
    /// your own machine. Needs the `lobby` feature.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let game = Game::new("Crab Co-op", 1280, 720).lobby("play.example.com:7700");
    /// # let _ = game;
    /// ```
    pub fn lobby(mut self, addr: impl Into<String>) -> Self {
        self.lobby = Some(addr.into());
        self
    }

    /// Gives the game a byte-message endpoint: `net` from
    /// [`NetMessages::host`](crate::net::NetMessages::host),
    /// [`NetMessages::join`](crate::net::NetMessages::join) or
    /// [`NetMessages::loopback`](crate::net::NetMessages::loopback). It becomes
    /// [`ctx.net.messages`](crate::net::Networking::messages), and the engine
    /// polls it once per frame before any system runs (once per tick in
    /// headless runs), also while the simulation is paused. Systems send
    /// and read its events; they never call `poll`. See
    /// [`Networking`](crate::net::Networking) for a complete session.
    ///
    /// Independent of [`lockstep`](Self::lockstep): messages don't hold
    /// ticks back and the worlds aren't compared.
    ///
    /// ```
    /// use ponko::net::NetMessages;
    /// use ponko::prelude::*;
    ///
    /// let host = NetMessages::loopback(2).remove(0);
    /// let world = Game::new("t", 1, 1)
    ///     .messages(host)
    ///     .sim_system(|ctx: &mut Ctx| {
    ///         let messages = ctx.net.messages.as_mut().expect("the endpoint");
    ///         for event in messages.events() {
    ///             println!("{event:?}");
    ///         }
    ///     })
    ///     .run_headless(3);
    /// # let _ = world;
    /// ```
    pub fn messages(mut self, net: crate::net::NetMessages) -> Self {
        self.messages = Some(net);
        self
    }

    /// Gives the game declared replication: it becomes
    /// [`ctx.net.replication`](crate::net::Networking::replication). With a
    /// hosting [`messages`](Self::messages) endpoint (or none: offline) the
    /// game is the server and sends its [`Replicated`](crate::net::Replicated)
    /// entities; with a joining one it is a client and receives them as
    /// [`Replica`](crate::net::Replica)s. The engine drives it every
    /// simulation tick: what arrived is taken before the systems run, and
    /// state, inputs and events are sent after them. See
    /// [`Replication`](crate::net::Replication).
    ///
    /// ```
    /// use ponko::net::{Replicate, Replicated, Replication};
    /// use ponko::prelude::*;
    ///
    /// #[derive(Component, Replicate, Clone, Default)]
    /// struct Score(#[replicate(bits = 16)] u32);
    ///
    /// let mut world = Game::new("t", 1, 1)
    ///     .replication(Replication::new().component::<Score>())
    ///     .run_headless_with(2, |ctx| {
    ///         ctx.world.spawn((Score(3), Replicated::new()));
    ///     });
    /// let ids: Vec<_> = world.query::<&Replicated>().iter().map(|r| r.net_id()).collect();
    /// assert_eq!(ids, [Some(ponko::net::NetId::from_index(0))]);
    /// ```
    pub fn replication(mut self, replication: crate::net::Replication) -> Self {
        self.replication = Some(replication);
        self
    }

    /// Gives the game a state machine of type `S` (usually an `enum` of the
    /// game's: title, playing, paused), starting in `initial`. See the
    /// [`state`](crate::state) module for how states change and when.
    ///
    /// It adds the [`State<S>`](crate::state::State) resource (reflected, so
    /// saves, tools and lockstep checksums carry it) before every setup
    /// callback, and the two systems that apply its changes between ticks:
    /// the first of the tick (in [`Phase::Input`], for changes asked for
    /// between ticks) and the last (in [`Phase::SimLast`], for changes the
    /// tick asked for). `initial`'s [`on_enter`](Self::on_enter) work runs
    /// at the start of the first tick.
    /// Systems run only in some states with
    /// [`run_if`](IntoSystem::run_if)`(`[`in_state`](crate::state::in_state)`(..))`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use serde::{Deserialize, Serialize};
    ///
    /// #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
    /// enum Screen { Title, Playing }
    ///
    /// let world = Game::new("t", 1, 1)
    ///     .state(Screen::Title)
    ///     .setup(|ctx| ctx.set_state(Screen::Playing))
    ///     .run_headless(1);
    /// assert_eq!(world.resource::<ponko::state::State<Screen>>().get(), &Screen::Playing);
    /// ```
    ///
    /// # Panics
    /// If the game already has a state of type `S`.
    #[track_caller]
    pub fn state<S: crate::state::States>(mut self, initial: S) -> Self {
        let id = std::any::TypeId::of::<S>();
        assert!(
            !self.states.iter().any(|(t, _)| *t == id),
            "Game::state: the game already has a state of type `{}`; register each state type once",
            std::any::type_name::<S>()
        );
        let index = self.states.len();
        let shared = crate::state::transitions::<S>(index);
        self.states.push((id, Box::new(shared.clone())));
        let (paused, begun) = (shared.clone(), shared.clone());
        self.state_changes.push(Box::new(move |ctx: &mut Ctx| {
            crate::state::apply_state(ctx, &paused, false)
        }));
        // The resource exists before any setup callback, which may read it.
        self.setups.insert(
            index,
            Box::new(move |ctx: &mut Ctx| {
                use crate::reflect::WorldReflect;
                ctx.world.reflect_resource::<crate::state::State<S>>();
                ctx.world.reflect::<crate::state::DespawnOnExit<S>>();
                // A rollback brings it back.
                ctx.world.snapshot_resource::<crate::state::State<S>>();
                let begins = begun.borrow_mut().begins.take();
                ctx.world
                    .insert_resource(crate::state::State::new(begins.unwrap_or(initial)));
                Ok(None)
            }),
        );
        // Where the state changes: first in the tick (after the state types
        // before it) and last, staying after the tick's other systems.
        let name = std::any::type_name_of_val(&crate::state::apply_state::<S>);
        let apply = |start: bool| {
            let shared = shared.clone();
            System::from_config((move |ctx: &mut Ctx| crate::state::apply_state(ctx, &shared, start)).named(name))
        };
        let mut first = apply(true);
        first.stage = Phase::Input;
        self.sim_systems.insert(index, first);
        let mut last = apply(false);
        last.last = true;
        self.insert_system(Phase::SimLast, last);
        self.exec.invalidate();
        self
    }

    /// Runs `work` each time state machine `S` enters `state`, between
    /// ticks (see [`state`](Self::state)). Work for one state runs in
    /// registration order, with its commands applied after each.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    /// # enum Screen { Title, Playing }
    /// #[derive(Component)]
    /// struct Player;
    ///
    /// let mut world = Game::new("t", 1, 1)
    ///     .state(Screen::Playing)
    ///     .on_enter(Screen::Playing, |ctx: &mut Ctx| { ctx.world.spawn((Player,)); })
    ///     .run_headless(3);
    /// assert_eq!(world.query::<&Player>().iter().count(), 1);
    /// ```
    ///
    /// # Panics
    /// If the game has no state of type `S` yet: call [`state`](Self::state) first.
    #[track_caller]
    pub fn on_enter<S: crate::state::States>(self, state: S, work: impl FnMut(&mut Ctx) + 'static) -> Self {
        self.transitions::<S>("on_enter")
            .borrow_mut()
            .enter
            .push((state, hot(work)));
        self
    }

    /// Runs `work` each time state machine `S` leaves `state` (entities that
    /// belong to it go by themselves with a
    /// [`DespawnOnExit`](crate::state::DespawnOnExit)): before the
    /// state changes, so `ctx.state()` is still `state` inside it. Popping a
    /// state pushed over it leaves only the pushed one; setting a new state
    /// leaves every state on the stack, top first. As
    /// [`on_enter`](Self::on_enter) otherwise.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    /// # enum Screen { Playing, Paused }
    /// let world = Game::new("t", 1, 1)
    ///     .state(Screen::Playing)
    ///     .on_exit(Screen::Paused, |ctx: &mut Ctx| {
    ///         assert_eq!(ctx.state::<Screen>(), &Screen::Paused);
    ///         *ctx.world.resource_mut::<u32>() += 1;
    ///     })
    ///     .sim_system(|ctx: &mut Ctx| match ctx.time.sim_tick() {
    ///         0 => ctx.push_state(Screen::Paused),
    ///         1 => ctx.pop_state::<Screen>(),
    ///         _ => {}
    ///     })
    ///     .run_headless_with(3, |ctx| ctx.world.insert_resource(0u32));
    /// assert_eq!(*world.resource::<u32>(), 1);
    /// ```
    ///
    /// # Panics
    /// If the game has no state of type `S` yet: call [`state`](Self::state) first.
    #[track_caller]
    pub fn on_exit<S: crate::state::States>(self, state: S, work: impl FnMut(&mut Ctx) + 'static) -> Self {
        self.transitions::<S>("on_exit")
            .borrow_mut()
            .exit
            .push((state, hot(work)));
        self
    }

    /// Stops the game's clock as long as `state` is on the state stack, as
    /// [`ctx.time.pause()`](crate::time::Time::pause) does: simulation
    /// systems, physics, timers, tweens, animations, particles and the
    /// sounds of the world wait, while frame systems, menus and music go on.
    /// It is all a pause menu needs, and a game over screen over the frozen
    /// world. The guide's
    /// [What a pause stops](https://ponko.dev/guide/sim-clock.html#what-a-pause-stops)
    /// has the whole list.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    /// # enum Screen { Playing, Paused }
    /// let world = Game::new("t", 1, 1)
    ///     .state(Screen::Playing)
    ///     .pause_in(Screen::Paused)
    ///     .sim_system(|ctx: &mut Ctx| {
    ///         *ctx.world.resource_mut::<u32>() += 1;
    ///         if ctx.time.sim_tick() == 2 {
    ///             ctx.push_state(Screen::Paused);
    ///         }
    ///     })
    ///     .run_headless_with(10, |ctx| ctx.world.insert_resource(0u32));
    /// assert_eq!(*world.resource::<u32>(), 3);
    /// ```
    ///
    /// Leave the state from a frame system or a button of its screen: no
    /// simulation system runs that could. In a headless run the ticks are
    /// counted on, so a test's input still comes at its time; nothing else
    /// happens in them. In a network session, where the others play on, the
    /// clock goes on too.
    ///
    /// # Panics
    /// If the game has no state of type `S` yet: call [`state`](Self::state) first.
    #[track_caller]
    pub fn pause_in<S: crate::state::States>(self, state: S) -> Self {
        self.transitions::<S>("pause_in").borrow_mut().pauses.push(state);
        self
    }

    /// Begins in `state` when the editor's Play starts the game with the level
    /// that is open there: a game with a title menu then goes straight to
    /// that level. For players, who start it any other way, nothing changes,
    /// and **Play > From the Beginning** in the editor shows the title too.
    ///
    /// `state` is the one whose [`on_enter`](Self::on_enter) work loads a
    /// level. Whatever level it names, the open one is loaded in its place
    /// ([`Ctx::load_scene`]). To know which that is, ask
    /// [`Ctx::level_to_play`].
    ///
    /// ```no_run
    /// use ponko::prelude::*;
    /// # #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    /// # enum Screen { Title, Playing }
    /// Game::from_project(ponko::project!("assets/coin_dash/project.json"))
    ///     .state(Screen::Title)
    ///     .play_from(Screen::Playing)
    ///     .on_enter(Screen::Playing, |ctx: &mut Ctx| {
    ///         ctx.load_scene("levels/one.json").expect("the first level");
    ///     })
    ///     .run();
    /// ```
    ///
    /// # Panics
    /// If the game has no state of type `S` yet: call [`state`](Self::state) first.
    #[track_caller]
    pub fn play_from<S: crate::state::States>(self, state: S) -> Self {
        let transitions = self.transitions::<S>("play_from");
        if crate::played::asked(crate::played::LEVEL).is_some() {
            transitions.borrow_mut().begins = Some(state);
        }
        self
    }

    /// Shows a UI screen while state machine `S` is in `state`: each time
    /// the game enters `state`, `build` makes the screen's tree and returns
    /// its root, which is pushed with `mode` ([`Ui::push_screen_with_mode`](crate::ui::Ui::push_screen_with_mode));
    /// each time it leaves, the screen is taken down and its nodes removed.
    /// A pause menu, an options page, a game over screen, in one call.
    ///
    /// When the player closes the screen (Escape, a gamepad's East button,
    /// or a button that [closes its screen](crate::ui::UiBuilder::closes_screen)),
    /// the state is left too: popped, if it was pushed over another one
    /// ([`Ctx::push_state`]). A state that was set has nothing to go back
    /// to, so its screen comes straight back up: it lasts as long as the
    /// state. A state pushed over `state` leaves the screen up below its
    /// own (`state` was not left). This is `on_enter`, `on_exit` and a frame
    /// system; without frames (a plain headless run) the screen is pushed
    /// and taken down all the same.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::ScreenMode;
    /// # #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    /// # enum Screen { Playing, Paused }
    /// let world = Game::new("t", 800, 600)
    ///     .state(Screen::Playing)
    ///     .state_screen(Screen::Paused, ScreenMode::Modal, |ctx| {
    ///         let menu = ctx.ui.root().name("pause.menu").id();
    ///         ctx.ui.button(menu, "Resume").closes_screen();
    ///         menu
    ///     })
    ///     .sim_system(|ctx: &mut Ctx| {
    ///         let menu = ctx.ui.find("pause.menu");
    ///         match ctx.time.sim_tick() {
    ///             0 => ctx.push_state(Screen::Paused),
    ///             1 => assert!(menu.is_some_and(|m| ctx.ui.is_screen(m)), "up while paused"),
    ///             2 => ctx.pop_state::<Screen>(),
    ///             3 => assert_eq!(menu, None, "taken down and removed"),
    ///             _ => {}
    ///         }
    ///     })
    ///     .run_headless(4);
    /// ```
    ///
    /// # Panics
    /// If the game has no state of type `S` yet: call [`state`](Self::state)
    /// first. When entered, as [`push_screen_with_mode`](crate::ui::Ui::push_screen_with_mode)
    /// does, if `build` returns a node that has a parent or is already up.
    #[track_caller]
    pub fn state_screen<S: crate::state::States>(
        self,
        state: S,
        mode: crate::ui::ScreenMode,
        build: impl FnMut(&mut Ctx) -> crate::ui::UiId + 'static,
    ) -> Self {
        let work = crate::state::state_screen(state.clone(), Some(mode), build);
        self.on_enter(state.clone(), work.enter)
            .on_exit(state, work.exit)
            .system(work.frame)
    }

    /// [`state_screen`](Self::state_screen) with a screen from a UI file
    /// ([`Ui::open`](crate::ui::Ui::open)): up as long as the game is in
    /// `state`. [`Ui::file_screen`](crate::ui::Ui::file_screen) gives it to
    /// the systems that drive it.
    ///
    /// ```no_run
    /// use ponko::prelude::*;
    /// use ponko::ui::ScreenMode;
    /// # #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    /// # enum Screen { Playing, Paused }
    /// Game::new("t", 800, 600)
    ///     .state(Screen::Playing)
    ///     .state_screen_file(Screen::Paused, "ui/pause.json", ScreenMode::Modal)
    ///     .run();
    /// ```
    ///
    /// # Panics
    /// If the game has no state of type `S` yet: call [`state`](Self::state)
    /// first.
    #[track_caller]
    pub fn state_screen_file<S: crate::state::States>(self, state: S, path: &str, mode: crate::ui::ScreenMode) -> Self {
        let path = path.to_string();
        self.state_screen(state, mode, move |ctx| ctx.ui.load(&path))
    }

    /// A HUD from a UI file ([`Ui::open_hud`](crate::ui::Ui::open_hud)): up
    /// as long as the game is in `state`, also under a pause menu that was
    /// pushed over it. It takes no input, so Escape and the arrow keys are the
    /// game's. [`Ui::file_screen`](crate::ui::Ui::file_screen) gives it to the
    /// system that puts its values in.
    ///
    /// ```no_run
    /// use ponko::prelude::*;
    /// # #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    /// # enum Screen { Title, Playing }
    /// Game::new("t", 800, 600)
    ///     .state(Screen::Title)
    ///     .state_hud(Screen::Playing, "ui/hud.json")
    ///     .run();
    /// ```
    ///
    /// # Panics
    /// If the game has no state of type `S` yet: call [`state`](Self::state)
    /// first.
    #[track_caller]
    pub fn state_hud<S: crate::state::States>(self, state: S, path: &str) -> Self {
        let path = path.to_string();
        let work = crate::state::state_screen(state.clone(), None, move |ctx| ctx.ui.load(&path));
        self.on_enter(state.clone(), work.enter)
            .on_exit(state, work.exit)
            .system(work.frame)
    }

    /// Whether [`state`](Self::state) gave the game a state of type `S`:
    /// for a plugin that adds one only if the game hasn't.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let game = Game::new("t", 1, 1).state(0u8);
    /// assert!(game.has_state::<u8>() && !game.has_state::<u32>());
    /// ```
    #[must_use]
    pub fn has_state<S: crate::state::States>(&self) -> bool {
        let id = std::any::TypeId::of::<S>();
        self.states.iter().any(|(t, _)| *t == id)
    }

    #[track_caller]
    fn transitions<S: crate::state::States>(&self, method: &str) -> crate::state::Shared<S> {
        let id = std::any::TypeId::of::<S>();
        let found = self.states.iter().find(|(t, _)| *t == id);
        match found.and_then(|(_, t)| t.downcast_ref::<crate::state::Shared<S>>()) {
            Some(t) => t.clone(),
            None => panic!(
                "Game::{method}: the game has no state of type `{}`; call `Game::state` first",
                std::any::type_name::<S>()
            ),
        }
    }

    /// Moves the sessions from the builder into `ctx.net`, before setup.
    fn start_networking(&mut self, ctx: &mut Ctx) {
        if let Some(net) = self.net.take() {
            ctx.net.lockstep = net;
        }
        if let Some(messages) = self.messages.take() {
            ctx.net.messages = Some(messages);
        }
        ctx.net.nearby.name(self.app_id.as_deref().unwrap_or(&self.title));
        ctx.net.session.lobby_addr = std::env::var("PONKO_LOBBY").ok().or_else(|| self.lobby.take());
        // A tool for whoever makes the game: a released one ignores it.
        #[cfg(debug_assertions)]
        if let Some(link) = std::env::var("PONKO_NET_LINK").ok().filter(|l| !l.is_empty()) {
            match link.parse() {
                Ok(quality) => ctx.net.simulate_link(Some(quality)),
                Err(why) => ponko_base::say!(Warn, "PONKO_NET_LINK: {why}"),
            }
        }
        if let Some(replication) = self.replication.take() {
            ctx.net.replication = replication;
            ctx.net.replication.prepare(&mut ctx.world);
        }
        #[cfg(feature = "physics")]
        let bodies = self.gravity.is_some();
        #[cfg(not(feature = "physics"))]
        let bodies = false;
        #[cfg(feature = "physics3d")]
        let bodies = bodies || self.gravity3d.is_some();
        ctx.net.lockstep.start_over_for_joins(bodies);
        ctx.net.lockstep.begin(ctx.seed, &crate::net::EngineWorld);
        ctx.net.lockstep.pace(self.fixed_hz);
    }

    /// Adds a simulation system: it runs at the fixed rate
    /// ([`fixed_hz`](Self::fixed_hz), default 60 per second), zero or more
    /// times per frame, and `ctx.time.dt()` inside it is the fixed step.
    /// Put game logic here so it behaves the same at any frame rate.
    ///
    /// Systems run in `Phase::AfterPhysics`, in registration order: this is
    /// [`add`](Self::add)`(Phase::AfterPhysics, system)` and takes the same,
    /// options included: `.sim_system(grow.every(30))`. Use `add` for
    /// another phase.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// let world = Game::new("Sim", 800, 600)
    ///     .sim_system(|ctx: &mut Ctx| *ctx.world.resource_mut::<u32>() += 1)
    ///     .sim_system(|ctx: &mut Ctx| *ctx.world.resource_mut::<u32>() *= 2)
    ///     .run_headless_with(1, |ctx| { ctx.world.insert_resource(0_u32); });
    /// assert_eq!(*world.resource::<u32>(), 2);
    /// ```
    #[track_caller]
    pub fn sim_system<T>(self, system: impl IntoSystem<T>) -> Self {
        self.add(Phase::AfterPhysics, system)
    }

    /// How many registrations `id` names: 1 for an id from
    /// [`add_system`](Self::add_system) that is still registered, the number
    /// of instances for a [`Systems`] constant, 0 if there is none.
    ///
    /// ```
    /// use ponko::prelude::{Game, Systems};
    /// let game = Game::new("t", 1, 1);
    /// assert_eq!(game.system_count(Systems::DRAW_SPRITES), 1);
    /// assert_eq!(game.remove(Systems::DRAW_SPRITES).system_count(Systems::DRAW_SPRITES), 0);
    /// ```
    #[must_use]
    pub fn system_count(&self, id: SystemId) -> usize {
        (self.sim_systems.iter())
            .chain(&self.systems)
            .chain(&self.late_systems)
            .chain(&self.draw_systems)
            .filter(|s| s.key == id || s.builtin == Some(id))
            .count()
    }

    /// Turns on 2D physics (feature `physics`): every entity with a
    /// [`RigidBody`](crate::d2::RigidBody), a [`Collider`](crate::d2::Collider) and a
    /// [`d2::Transform`](crate::d2::Transform) is simulated each tick, pulled by
    /// `gravity` (pixels/s²; y is down). Collisions arrive as
    /// [`CollisionStarted`](crate::collision::CollisionStarted) events; `ctx.physics`
    /// casts rays and finds overlaps.
    ///
    /// In a window, moving bodies are drawn blended between ticks
    /// ([`interpolate_physics`](crate::systems::interpolate_physics), a
    /// `Frame` system).
    /// The step is the built-in [`step_physics`](crate::systems::step_physics) sim
    /// system in [`Phase::Physics`], independent of builder call order.
    /// Use [`Phase::BeforePhysics`] for work that must run before the step.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut world = Game::new("Drop", 800, 600)
    ///     .physics(vec2(0.0, 980.0))
    ///     .run_headless_with(60, |ctx| {
    ///         ctx.world.spawn((ponko::d2::Transform::at(vec2(0.0, 0.0)), ponko::d2::RigidBody::dynamic(), ponko::d2::Collider::circle(8.0)));
    ///     });
    /// // One second of free fall: about 490 pixels down.
    /// let y = world.query::<&ponko::d2::Transform>().iter().next().unwrap().position.y;
    /// assert!((y - 490.0).abs() < 10.0, "{y}");
    /// ```
    #[cfg(feature = "physics")]
    pub fn physics(mut self, gravity: Vec2) -> Self {
        self.gravity = Some(gravity);
        if !self.sim_systems.iter().any(|s| s.builtin == Some(Systems::PHYSICS)) {
            self = self.add(
                Phase::Physics,
                crate::systems::step_physics.access(crate::systems::step_physics_access()),
            );
        }
        if self.system_count(Systems::INTERPOLATE_PHYSICS) == 0 {
            self.add_first_in_frame(
                crate::systems::interpolate_physics.access(crate::systems::interpolate_physics_access()),
            );
        }
        self
    }

    /// Turns on 3D physics (feature `physics3d`): every entity with a
    /// [`RigidBody3D`](crate::d3::RigidBody), a [`Collider3D`](crate::d3::Collider)
    /// and a [`d3::Transform`](crate::d3::Transform) is simulated each tick, and
    /// every [`Character3D`](crate::d3::Character) walks, pulled by `gravity`
    /// (m/s²; +Y is up, so `vec3(0.0, -9.81, 0.0)`). Collisions arrive as
    /// [`CollisionStarted`](crate::collision::CollisionStarted) events; `ctx.physics3d`
    /// casts rays and shapes and finds overlaps.
    ///
    /// The simulation runs at [`Physics::HZ`](crate::d3::Physics::HZ) (50)
    /// ticks per second unless [`fixed_hz`](Self::fixed_hz) chose a rate;
    /// in a window, moving bodies are drawn blended between ticks
    /// ([`interpolate_physics3d`](crate::systems::interpolate_physics3d), a
    /// `Frame` system). The step is the built-in
    /// [`step_physics3d`](crate::systems::step_physics3d) sim system, removable and
    /// registered in [`Phase::Physics`], independent of builder call order.
    /// Use [`Phase::BeforePhysics`] for work that must run before the step.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut world = Game::new("Drop", 800, 600)
    ///     .physics3d(vec3(0.0, -9.81, 0.0))
    ///     .run_headless_with(50, |ctx| {
    ///         ctx.world.spawn((ponko::d3::Transform::at(vec3(0.0, 10.0, 0.0)), ponko::d3::RigidBody::dynamic(), ponko::d3::Collider::sphere(0.5)));
    ///     });
    /// // One second of free fall: about 4.9 m down.
    /// let y = world.query::<&ponko::d3::Transform>().iter().next().unwrap().position.y;
    /// assert!((y - 5.1).abs() < 0.2, "{y}");
    /// ```
    #[cfg(feature = "physics3d")]
    pub fn physics3d(mut self, gravity: glam::Vec3) -> Self {
        self.gravity3d = Some(gravity);
        if !self.fixed_hz_set {
            self.fixed_hz = crate::d3::Physics::HZ;
        }
        if !self.sim_systems.iter().any(|s| s.builtin == Some(Systems::PHYSICS3D)) {
            self = self.add(
                Phase::Physics,
                crate::systems::step_physics3d.access(crate::systems::step_physics3d_access()),
            );
        }
        if self.system_count(Systems::INTERPOLATE_PHYSICS3D) == 0 {
            self.add_first_in_frame(
                crate::systems::interpolate_physics3d.access(crate::systems::interpolate_physics3d_access()),
            );
        }
        self
    }

    /// Names the kinds of things that collide, and says which of them pass
    /// through each other, for 2D and 3D physics:
    ///
    /// ```
    /// use ponko::collision::CollisionLayers;
    /// use ponko::prelude::*;
    /// let game = Game::new("Crab Quest", 1280, 720).collision_layers(
    ///     CollisionLayers::new(["player", "enemy", "bullet", "wall", "pickup"])
    ///         .ignore("bullet", "bullet")
    ///         .ignore("enemy", "pickup"),
    /// );
    /// # let _ = game;
    /// ```
    ///
    /// A collider says what it is with `layer("bullet")` (`"layer": "bullet"`
    /// in a prefab), a query what it looks for with `layers(["wall"])`. See
    /// [`CollisionLayers`](crate::collision::CollisionLayers).
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    pub fn collision_layers(mut self, layers: crate::collision::CollisionLayers) -> Self {
        self.collision_layers = layers;
        self
    }

    /// Adds the physics blend before every other frame system, wherever the
    /// game turns physics on: they all see where bodies are drawn.
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    fn add_first_in_frame(&mut self, blend: SystemConfig) {
        let mut s = System::from_config(blend);
        s.stage = Phase::Frame;
        self.exec.invalidate();
        let first = self.systems.partition_point(|x| x.stage < Phase::Frame);
        self.systems.insert(first, s);
    }

    /// Turns on the built-in [`SpatialGrid`](crate::spatial::SpatialGrid) with square
    /// cells of `cell_size` world units: at the start of every simulation
    /// tick, all entities with a [`d2::Transform`](crate::d2::Transform) are
    /// indexed into `ctx.spatial` for radius, rectangle and nearest queries.
    ///
    /// Choose a cell size near your usual query radius. The rebuild is the
    /// built-in [`rebuild_spatial_grid`] system, removable like any other.
    ///
    /// # Panics
    /// If `cell_size` isn't a positive, finite number.
    #[track_caller]
    pub fn spatial_grid(mut self, cell_size: f32) -> Self {
        self.spatial_cell = Some(crate::spatial::SpatialGrid::new(cell_size).cell_size());
        if !self
            .sim_systems
            .iter()
            .any(|s| s.builtin == Some(Systems::REBUILD_SPATIAL_GRID))
        {
            self = self.add(Phase::Input, rebuild_spatial_grid);
        }
        self
    }

    /// Adds a frame system: it runs once per rendered frame, after the
    /// simulation systems. Use it for input, camera and drawing. This is
    /// [`add`](Self::add)`(Phase::Frame, system)` and takes the same,
    /// options included: `.system(menu.run_if(..))`. In headless runs, enable
    /// [`headless_frames`](Self::headless_frames) to run frame systems too.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// let world = Game::new("Frames", 800, 600)
    ///     .headless_frames(true)
    ///     .system(|ctx: &mut Ctx| *ctx.world.resource_mut::<u32>() += 1)
    ///     .run_headless_with(2, |ctx| { ctx.world.insert_resource(0_u32); });
    /// assert_eq!(*world.resource::<u32>(), 2);
    /// ```
    #[track_caller]
    pub fn system<T>(self, system: impl IntoSystem<T>) -> Self {
        self.add(Phase::Frame, system)
    }

    /// Feeds scheduled input into the game by simulation tick, for
    /// reproducible tests (off unless called). Before the simulation systems
    /// of each tick run, the scenario's steps for that tick go through
    /// [`Input::feed`](crate::input::Input::feed), so [named actions](crate::actions::ActionMap) and raw input
    /// queries see them exactly like live input. Calling it again replaces
    /// the previous scenario.
    ///
    /// Check steps run after the tick's systems, and the outcome is the
    /// [`ScenarioReport`](crate::scenario::ScenarioReport) resource; see
    /// [`run_headless_scenario`](Self::run_headless_scenario) for a runner.
    ///
    /// Edges last until the end of the frame. Headless runs have one tick per
    /// frame, so a press is visible to exactly one tick. A windowed frame that
    /// runs several ticks shows it to the rest of that frame's ticks, as with
    /// live input. Live input is still read alongside the scenario.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// #[derive(Component)]
    /// struct Jumps(u32);
    ///
    /// fn jump(ctx: &mut Ctx) {
    ///     if ctx.input.action_pressed("jump") {
    ///         ctx.world.query::<&mut Jumps>().for_each(|j| j.0 += 1);
    ///     }
    /// }
    ///
    /// let scenario = ponko::scenario::InputScenario::new()
    ///     .at(3, ponko::actions::InputEvent::Key(Key::Space, true))
    ///     .at(6, ponko::actions::InputEvent::Key(Key::Space, false));
    /// let mut world = Game::new("test", 1, 1)
    ///     .sim_system(jump)
    ///     .input_scenario(scenario)
    ///     .run_headless_with(10, |ctx| {
    ///         let mut actions = ActionMap::default();
    ///         actions.set("jump", Action::Button(vec![ButtonBinding::Key(Key::Space)]));
    ///         ctx.input.set_actions(actions);
    ///         ctx.world.spawn((Jumps(0),));
    ///     });
    /// assert_eq!(world.query::<&Jumps>().iter().next().unwrap().0, 1);
    /// ```
    pub fn input_scenario(mut self, scenario: crate::scenario::InputScenario) -> Self {
        self.input_scenario = Some(scenario);
        self
    }

    /// Makes headless runs ([`run_headless`](Self::run_headless),
    /// [`run_headless_scenario`](Self::run_headless_scenario),
    /// [`profile_headless`](Self::profile_headless) and
    /// [`Game`]'s) run whole frames instead of simulation ticks
    /// alone (off by default). Each frame is one tick, in the windowed
    /// order: the retained UI takes the frame's input, the simulation tick
    /// runs, then the frame, `Animate`, `Late` and `Draw` systems and the
    /// closure `setup` returned. The window is virtual: `ctx.window_size()`
    /// is the size given to [`Game::new`], and nothing is drawn (draw calls
    /// are dropped) or played. No GPU or window is opened.
    ///
    /// With it, a test can drive a game's menus: an
    /// [`InputScenario`](crate::scenario::InputScenario) feeds each tick's
    /// input before the UI takes it, clicks and types into the UI by node
    /// name ([`click`](crate::scenario::InputScenario::click),
    /// [`type_text`](crate::scenario::InputScenario::type_text)), and checks
    /// the UI tree ([`ScenarioCheck::ui`](crate::scenario::ScenarioCheck::ui))
    /// after each frame's systems ran. Off, a headless run costs what it did
    /// before: no UI, no frame systems.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::scenario::{InputScenario, ScenarioCheck};
    ///
    /// struct Menu { play: ponko::ui::UiId }
    /// #[derive(Default)]
    /// struct Started(bool);
    ///
    /// fn menu(ctx: &mut Ctx) {
    ///     let play = ctx.world.resource::<Menu>().play;
    ///     if ctx.ui.events().any(|e| e.clicked() == Some(play)) {
    ///         ctx.world.resource_mut::<Started>().0 = true;
    ///         ctx.ui.pop_screen();
    ///     }
    /// }
    ///
    /// let scenario = InputScenario::new()
    ///     .expect(0, ScenarioCheck::ui("menu.play").shown(true).text("Play"))
    ///     .click(2, "menu.play")
    ///     .expect(2, ScenarioCheck::ui("menu.play").shown(false));
    /// let (world, report) = Game::new("menu", 640, 480)
    ///     .headless_frames(true)
    ///     .system(menu)
    ///     .run_headless_scenario_with(scenario, |ctx| {
    ///         let root = ctx.ui.root().layout(ponko::ui::UiLayout::fill()).id();
    ///         let play = ctx.ui.button(root, "Play").name("menu.play").id();
    ///         ctx.ui.push_modeless(root);
    ///         ctx.world.insert_resource(Menu { play });
    ///         ctx.world.insert_resource(Started::default());
    ///     });
    /// report.assert_passed();
    /// assert!(world.resource::<Started>().0);
    /// ```
    pub fn headless_frames(mut self, on: bool) -> Self {
        self.headless_frames = on;
        self
    }

    /// Run whole local headless frames with this frame-clock delta. The default
    /// is one fixed-step interval per frame. With an explicit duration,
    /// frame time advances by that duration and the simulation still runs
    /// one tick per frame at the rate set by [`Game::fixed_hz`].
    /// Asset hot-reload checks also use this frame clock during the run.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use std::time::Duration;
    /// Game::new("frame clock", 1, 1)
    ///     .headless_frame_duration(Duration::from_millis(125))
    ///     .system(|ctx: &mut Ctx| assert_eq!(ctx.time.frame_dt(), 0.125))
    ///     .run_headless(1);
    /// ```
    pub fn headless_frame_duration(mut self, duration: Duration) -> Self {
        self.headless_frames = true;
        self.headless_frame_duration = Some(duration);
        self
    }

    /// A headless run with the frames a screen of `fps` pictures a second
    /// shows: 144 frames a second between 60 ticks, or 30 with two ticks
    /// each. Ticks come when they are due, as in a window, and what a window
    /// draws between two ticks (physics bodies,
    /// [`SmoothMotion`](crate::smooth::SmoothMotion)) is drawn between them
    /// here too. So a test finds what stutters on a screen nobody at hand
    /// has. Turns on [`headless_frames`](Self::headless_frames).
    ///
    /// The run still ends after its ticks, and they give the same result at
    /// every rate. While an input scenario runs, a frame has one tick at
    /// most, as in a window.
    ///
    /// The environment variable `PONKO_OFFSCREEN_FPS=144` does the same to
    /// any game without a change to its code, and draws it as
    /// `PONKO_OFFSCREEN=1` does ([`draw_offscreen`](Self::draw_offscreen)).
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// struct Frames(u32);
    /// let world = Game::new("Run", 1280, 720)
    ///     .headless_frame_rate(120.0)
    ///     .system(|ctx: &mut Ctx| ctx.world.resource_mut::<Frames>().0 += 1)
    ///     .run_headless_with(60, |ctx| ctx.world.insert_resource(Frames(0)));
    /// assert_eq!(world.resource::<Frames>().0, 120);
    /// ```
    ///
    /// # Panics
    /// If `fps` is below 4 or not finite: a frame counts for a quarter of a
    /// second at most.
    #[track_caller]
    pub fn headless_frame_rate(mut self, fps: f64) -> Self {
        assert!(
            usable_frame_rate(fps),
            "headless_frame_rate({fps}): give the frames a second of a screen, at least 4"
        );
        self.headless_frames = true;
        self.headless_frame_rate = Some(fps);
        self
    }

    /// A headless run that also draws: whole frames
    /// ([`headless_frames`](Self::headless_frames)) go through the window's
    /// renderer into a picture of the game's size that is never shown, so
    /// [`Graphics::save_screenshot`](crate::gfx::Graphics::save_screenshot) and the
    /// tools' `screenshot` work without a window. Each frame waits for the
    /// GPU, unless `PONKO_BENCH` measures the run. Without a GPU the run
    /// fails: `run_headless` panics with the reason, `try_run_headless`
    /// returns it.
    ///
    /// The environment variable `PONKO_OFFSCREEN=1` does the same to any game
    /// without a change to its code: headless runs draw, and
    /// [`run`](Self::run) opens no window and goes on until the game quits, or
    /// for the ticks in `PONKO_SMOKE`.
    ///
    /// ```no_run
    /// use ponko::prelude::*;
    ///
    /// // A picture of the game after two seconds, in a test or a script.
    /// Game::new("Yard", 1280, 720)
    ///     .draw_offscreen(true)
    ///     .sim_system(|ctx: &mut Ctx| {
    ///         if ctx.time.sim_tick() == 120 {
    ///             ctx.gfx.save_screenshot("yard.png");
    ///         }
    ///     })
    ///     .run_headless(121);
    /// ```
    #[cfg(all(feature = "window", not(target_arch = "wasm32")))]
    pub fn draw_offscreen(mut self, on: bool) -> Self {
        self.headless_frames |= on;
        self.draw_offscreen = on;
        self
    }

    /// Observe a completed frame, including drawing, before starting the next
    /// one. The elapsed work includes any blocking GPU wait or presentation.
    /// Unstable tooling hook (`bench-internals`).
    #[doc(hidden)]
    #[cfg(all(feature = "bench-internals", not(target_arch = "wasm32")))]
    pub fn bench_after_frame(mut self, observer: impl FnMut(&mut Ctx, Duration) + 'static) -> Self {
        self.bench_after_frame = Some(Box::new(observer));
        self
    }

    /// Runs `scenario` headlessly for its [`ticks`](crate::scenario::InputScenario::ticks)
    /// and returns the world with the scenario's report: the bounded runner
    /// for tests and CI. A failed check ends the run at that tick and the
    /// report names its step and tick; [`ScenarioReport::assert_passed`](crate::scenario::ScenarioReport::assert_passed)
    /// turns that into a panic.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// let scenario = ponko::scenario::InputScenario::new()
    ///     .at(2, ponko::actions::InputEvent::Key(Key::Space, true))
    ///     .expect(2, ponko::scenario::ScenarioCheck::action("jump").pressed(true))
    ///     .expect(3, ponko::scenario::ScenarioCheck::action("jump").pressed(true)); // deliberately wrong
    /// let (_world, report) = Game::new("test", 1, 1).run_headless_scenario_with(scenario, |ctx| {
    ///     let mut actions = ActionMap::default();
    ///     actions.set("jump", Action::Button(vec![ButtonBinding::Key(Key::Space)]));
    ///     ctx.input.set_actions(actions);
    /// });
    /// let failure = report.failure.unwrap();
    /// assert_eq!((failure.step, failure.tick), (2, 3));
    /// ```
    #[track_caller]
    pub fn run_headless_scenario_with<S, U>(
        self,
        scenario: crate::scenario::InputScenario,
        setup: S,
    ) -> (World, crate::scenario::ScenarioReport)
    where
        S: FnOnce(&mut Ctx) -> U,
        U: SetupResult,
    {
        let ticks = scenario.ticks();
        let pending = crate::scenario::ScenarioReport::new(&scenario, 0);
        let world = self.input_scenario(scenario).run_headless_with(ticks, setup);
        let report = world.get_resource::<crate::scenario::ScenarioReport>().cloned();
        (world, report.unwrap_or(pending))
    }

    /// Runs `scenario` headlessly and returns the world with the scenario's
    /// report, for the `game()` of a project made with `ponko new`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::scenario::{InputScenario, ScenarioCheck};
    ///
    /// // In a project: `src/lib.rs`.
    /// fn game() -> Game {
    ///     Game::new("Menu", 640, 480).setup(|ctx| {
    ///         let root = ctx.ui.root().layout(ponko::ui::UiLayout::fill()).id();
    ///         ctx.ui.button(root, "Play").name("menu.play").focused();
    ///         ctx.ui.push_modeless(root);
    ///     })
    /// }
    ///
    /// // In its tests: frames, a scenario and a storage folder of the test's own.
    /// let scenario = InputScenario::new().expect(0, ScenarioCheck::ui("menu.play").shown(true));
    /// let (_world, report) = game()
    ///     .headless_frames(true)
    ///     .data_dir(std::env::temp_dir().join("menu-test-saves"))
    ///     .run_headless_scenario(scenario);
    /// report.assert_passed();
    /// ```
    ///
    /// # Panics
    /// As [`run_headless`](Self::run_headless).
    #[track_caller]
    pub fn run_headless_scenario(
        self,
        scenario: crate::scenario::InputScenario,
    ) -> (World, crate::scenario::ScenarioReport) {
        self.run_headless_scenario_with(scenario, |_| {})
    }

    /// Lets tools start input scenarios through the [control endpoint](Self::control_endpoint)
    /// (the `input.scenario.*` methods and MCP's `run_input_scenario`). Off
    /// by default, so a game with the endpoint open for inspection still
    /// refuses injected input; setting `PONKO_INPUT_INJECTION=1` has the same
    /// effect without code changes (the MCP `launch` tool sets it). Scenarios
    /// installed with [`input_scenario`](Self::input_scenario) don't need it.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// Game::new("Dev build", 800, 600).control_endpoint(true).input_injection(true).run();
    /// ```
    pub fn input_injection(mut self, on: bool) -> Self {
        self.input_injection = on;
        self
    }

    /// Opens the native control endpoint, so tools such as the `ponko-mcp` agent
    /// bridge can inspect and drive this game while it runs: list and edit
    /// entities (through [reflection](crate::reflect::WorldReflect)), pause, step,
    /// change speed, read system timings.
    ///
    /// It listens on `127.0.0.1` only, and every request must carry a random
    /// token written to the instance registry (`~/.ponko/instances`),
    /// which only your user can read. Off by default; setting the
    /// environment variable `PONKO_CONTROL=1` turns it on without code
    /// changes in a debug build, or in a release build with the
    /// `control-env` feature (a shipped release build without it ignores
    /// the variable). `PONKO_START_PAUSED=1` starts the simulation paused.
    /// A browser build can instead opt in with the `web-control` feature and
    /// the URL fragment printed by `ponko-mcp --web-bridge`.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// Game::new("Colony", 1280, 720).control_endpoint(true).run();
    /// ```
    pub fn control_endpoint(mut self, on: bool) -> Self {
        self.control = on;
        self
    }

    /// Reload textures, fonts, sounds and data files ([`Assets::load_resource`](crate::assets::Assets::load_resource))
    /// from `assets/` when their files change, under the same handles: save an
    /// image or a JSON file in your editor and the running game shows it
    /// within a quarter of a second. On by default in debug builds, off in
    /// release builds; `PONKO_HOT_RELOAD=1` or `0` overrides both.
    ///
    /// A file is checked a few times a second (one `stat` per loaded
    /// texture). An image saved at another size shows at that size
    /// ([`Graphics::texture_size`](crate::gfx::Graphics::texture_size)).
    /// [`Assets::reloaded_textures`](crate::assets::Assets::reloaded_textures) lists what was reloaded this frame.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// Game::new("Art test", 1280, 720).hot_reload(true)
    ///     .setup(|ctx| {
    ///         let crab = ctx.gfx.load_texture("crab.png"); // edit crab.png while it runs
    ///         ctx.world.spawn((ponko::d2::Transform::at(vec2(640.0, 360.0)), ponko::d2::Sprite::new(crab)));
    ///     })
    ///     .run();
    /// ```
    pub fn hot_reload(mut self, on: bool) -> Self {
        self.hot_reload = on;
        self
    }

    /// Pixel art in one line, for a game drawn for `width` x `height` art
    /// pixels: the world is that big on screen whatever the window.
    ///
    /// - Textures are sharp: files, sprite sheets, tilesets, video and the
    ///   ones made in code ([`default_texture_filter`](Self::default_texture_filter)).
    /// - The main 2D camera shows every art pixel as a whole number of the
    ///   display's pixels, the most that fit, so all are the same size, on
    ///   scaled displays and in browsers too. A world unit is an art pixel.
    /// - It is drawn from whole pixels of the display, so the art stays even
    ///   while it moves, and the player it follows
    ///   ([`d2::FollowCamera`](crate::d2::FollowCamera)) stands still on the
    ///   screen. `ctx.camera.position` keeps where the game put it.
    ///
    /// A window that isn't an exact multiple shows more of the world around
    /// the edges, up to twice as much; [`with_bars`](Self::with_bars) shows
    /// exactly the picture instead. The engine keeps `ctx.camera.zoom` right when
    /// the window changes; multiply it by a whole number to look closer.
    ///
    /// UI and text are drawn at the display's own density and stay smooth.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("Crab Quest", 1280, 720)
    ///     .pixel_art(320, 180)
    ///     .run_headless_with(0, |ctx| {
    ///         assert_eq!(ctx.camera.zoom, 4.0);
    ///         assert_eq!(ctx.camera.visible_rect().size(), vec2(320.0, 180.0));
    ///     });
    /// ```
    pub fn pixel_art(mut self, width: u32, height: u32) -> Self {
        let mut pixels = crate::d2::PixelPerfect::new(width as f32, height as f32);
        pixels.snap = false;
        self.pixel_art = Some(pixels);
        self.default_filter = crate::texture::TextureFilter::Nearest;
        self
    }

    /// Never shows more of the 2D world than the game's picture, with bars of
    /// `color` around it in a window of another shape. For a game whose rooms
    /// are one picture each, or that hides something just outside it.
    ///
    /// The picture is what [`pixel_art`](Self::pixel_art) says, or else as
    /// large as the game's own size and grows with the window
    /// ([`WindowFit::Scale`](crate::window::WindowFit::Scale)). The bars cover
    /// everything but the UI. Screens and HUDs are laid out in the picture,
    /// [`ctx.camera.screen_rect()`](crate::d2::Camera::screen_rect) says where
    /// it is, and split screen divides it.
    /// [`ctx.camera.bars`](crate::d2::Camera::bars) changes them while the
    /// game runs.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("Crab Quest", 1000, 700)
    ///     .pixel_art(320, 180)
    ///     .with_bars(Color::BLACK)
    ///     .run_headless_with(0, |ctx| {
    ///         assert_eq!(ctx.camera.visible_rect().size(), vec2(320.0, 180.0));
    ///         assert_eq!(ctx.camera.screen_rect(), Rect::new(20.0, 80.0, 960.0, 540.0));
    ///     });
    /// ```
    pub fn with_bars(mut self, color: crate::color::Color) -> Self {
        self.bars = Some(color);
        self
    }

    /// How the 2D world fills a window that isn't as big as the game was made
    /// for: a larger one shows more of the world (as it is by default) or shows
    /// it larger. [`pixel_art`](Self::pixel_art) has a way of its own, by whole
    /// steps. In 3D the picture always grows with the window, and what is drawn
    /// on the screen keeps its size
    /// ([`Ui::set_scale`](crate::ui::Ui::set_scale) changes that).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::window::WindowFit;
    /// Game::new("Crabs", 800, 600).window_fit(WindowFit::Scale).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.camera.visible_rect().size(), vec2(800.0, 600.0));
    /// });
    /// ```
    pub fn window_fit(mut self, fit: crate::window::WindowFit) -> Self {
        self.window_fit = fit;
        self
    }

    /// Whether the player can change the window's size by its edges; on by
    /// default. The web page and a phone size it themselves.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let game = Game::new("Cards", 800, 600).resizable(false);
    /// # game.run_headless(1);
    /// ```
    pub fn resizable(mut self, on: bool) -> Self {
        self.resizable = on;
        self
    }

    /// How textures are sampled in 2D unless
    /// [`set_texture_filter`](crate::gfx::Graphics::set_texture_filter)
    /// says otherwise: smooth by default.
    /// [`pixel_art`](Self::pixel_art) sets it and the camera; this is the
    /// filter alone. 3D materials have their own sampling.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let game = Game::new("Retro", 640, 480).default_texture_filter(TextureFilter::Nearest);
    /// # let _ = game;
    /// ```
    pub fn default_texture_filter(mut self, filter: crate::texture::TextureFilter) -> Self {
        self.default_filter = filter;
        self
    }

    /// Says what the objects of a class in Tiled and LDtk levels become: `make`
    /// runs on the entity of each of them, whichever level it is in, when the
    /// level spawns and again when its file changes and it reloads.
    ///
    /// The entity already has its transform and its
    /// [`LevelObject`](crate::tilemap::LevelObject); an object that spawns a prefab
    /// has the prefab's components too, and `make` can replace them.
    /// `object` reads the properties set in the level editor. One that is
    /// missing or has another type is an error of
    /// [`spawn_level`](crate::ctx::Ctx::spawn_level) that names the level,
    /// the object and the property.
    ///
    /// Registering a class again adds to it, so plugins and the game can
    /// both have a say. In debug builds, a class in a level that nothing
    /// was registered for is printed once, with the name it is close to.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// #[derive(Component)]
    /// struct Coin;
    /// #[derive(Component)]
    /// struct Door {
    ///     to: String,
    /// }
    ///
    /// let game = Game::new("Crab Quest", 1280, 720)
    ///     .level_class("Coin", |e, _| {
    ///         e.insert(Coin);
    ///     })
    ///     .level_class("Door", |e, object| {
    ///         e.insert(Door { to: object.text("to") });
    ///     });
    /// # let _ = game;
    /// ```
    pub fn level_class(
        mut self,
        class: impl Into<String>,
        make: impl Fn(&mut crate::tilemap::LevelEntity, &crate::tilemap::ClassObject) + Send + Sync + 'static,
    ) -> Self {
        self.level_classes.add(class.into(), make);
        self
    }

    /// Sets the absolute caps on what an asset pack may unpack to: the size
    /// of one file, the sum of the sizes a pack declares, and its number of
    /// files (defaults 1 GiB, 16 GiB and 1,000,000; see [`PackLimits`](crate::assets::PackLimits)).
    /// They apply to the `assets.pack` the game reads by itself, to mod
    /// packs and to every [`PackSource`](crate::assets::PackSource) opened
    /// with `open` or `from_bytes` afterwards.
    ///
    /// A game that loads packs from players or the network sets them low; a
    /// game shipping a very large pack of its own raises them. The limits
    /// are one setting for the whole process, applied as soon as this is
    /// called, so call it first in `main`, before packs are opened (a web
    /// build fetches its pack right after start-up). For one pack, use
    /// [`PackSource::open_with_limits`](crate::assets::PackSource::open_with_limits).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::assets::PackLimits;
    /// // Players share packs: at most 8 MiB a file, 32 MiB and 500 files a pack.
    /// let limits = PackLimits::default()
    ///     .with_max_entry_size(8 << 20)
    ///     .with_max_pack_size(32 << 20)
    ///     .with_max_entries(500);
    /// let _ = Game::new("Sharing", 1280, 720).pack_limits(limits);
    /// ```
    pub fn pack_limits(self, limits: crate::assets::PackLimits) -> Self {
        limits.set_current();
        self
    }

    /// Sets how big a picture the image decoders accept: the longest side
    /// and the decoded bytes ([`ImageLimits`](crate::assets::ImageLimits);
    /// the defaults are 16 384 pixels and 512 MiB). Every decoder reads
    /// them, so a picture past them is refused with
    /// [`ErrorKind::Limit`](crate::error::ErrorKind::Limit) whichever format
    /// it is in.
    ///
    /// Lower them for a game that loads pictures from players or the
    /// network; raise them for a tool that reads large source art. The
    /// setting is for the whole process, applied when the game starts (the
    /// same as [`Assets::set_image_limits`](crate::assets::Assets::set_image_limits)).
    /// A game that never calls this leaves them as they are.
    ///
    /// ```
    /// use ponko::assets::ImageLimits;
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).image_limits(ImageLimits::new(4_096, 64 << 20)).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.assets.image_limits().max_side, 4_096);
    ///     # ctx.assets.set_image_limits(ImageLimits::default());
    /// });
    /// ```
    pub fn image_limits(mut self, limits: crate::assets::ImageLimits) -> Self {
        self.image_limits = Some(limits);
        self
    }

    /// Turns the runtime inspector on or off: an overlay that the backquote
    /// key (`` ` ``, left of 1) opens and closes,
    /// showing every entity and its components (reflected ones editable),
    /// reflected resources, system times, and pause / step / speed controls.
    /// Its "Pick" button selects the unit you click next.
    ///
    /// On by default in debug builds, off in release builds. The
    /// environment variable `PONKO_INSPECTOR=1` (or `0`) overrides this, and
    /// `PONKO_INSPECTOR=open` also starts the game with it open.
    /// Needs the `inspector` cargo feature (on by default); without it, this
    /// does nothing. While closed it costs nothing.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// // Ship a release build with the inspector, for playtesters.
    /// Game::new("Playtest", 1280, 720).inspector(true)
    ///     .setup(|ctx| {
    ///         let _ = ctx;
    ///     })
    ///     .run();
    /// ```
    pub fn inspector(mut self, on: bool) -> Self {
        self.inspector = on;
        self
    }

    /// Whether what the engine and [`warn!`](crate::warn) have to say is
    /// also shown at the bottom left of the window ([`crate::messages`]).
    /// On by default in debug builds, off in release builds. The environment
    /// variable `PONKO_MESSAGES=0` (or `1`) overrides this.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// // For a trailer, recorded from a debug build.
    /// Game::new("Crabs", 1280, 720).on_screen_messages(false).run();
    /// ```
    pub fn on_screen_messages(mut self, on: bool) -> Self {
        self.on_screen_messages = on;
        self
    }

    /// Whether debug drawing ([`ctx.debug`](crate::ctx::Ctx::debug)) draws
    /// when the game starts. On by default in debug builds, off in release
    /// builds, where every debug drawing call is then one branch that
    /// returns. Systems turn it on and off with
    /// [`DebugDraw::set_enabled`](crate::debug::DebugDraw::set_enabled),
    /// tools with the control endpoint's `debug.draw` method.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut on = false;
    /// Game::new("t", 64, 64).debug_draw(true).run_headless_with(0, |ctx| on = ctx.debug.enabled());
    /// assert!(on);
    /// ```
    pub fn debug_draw(mut self, on: bool) -> Self {
        self.debug_draw = Some(on);
        self
    }

    /// Constructs the context both loops run: the services from the game's
    /// configuration (seed, hot reload, spatial grid, physics worlds, the
    /// lockstep session and message endpoint), before setup and before the control endpoint
    /// starts. `headless` is a run without a window or GPU.
    ///
    /// Window and headless runs differ only in what `ctx.gfx` and
    /// `ctx.audio` do with a missing device; every other service is built
    /// the same way in both.
    fn build_ctx(&mut self, headless: bool) -> Box<Ctx> {
        let fixed_dt = Clock::new(self.fixed_hz).fixed_dt();
        self.device = crate::device::asked().or(self.device);
        let device = self.device;
        if let Some(device) = device {
            (self.width, self.height) = (device.width as u32, device.height as u32);
            self.fullscreen = false;
            self.restore_window = false;
        }
        let mut ctx = Ctx::boxed(fixed_dt, Vec2::new(self.width as f32, self.height as f32));
        ctx.seed = self.seed;
        if let Some(device) = device {
            ctx.play_as(device);
        }
        ctx.gfx.hdr_output = self.hdr_output;
        #[cfg(feature = "3d")]
        if let Some(quality) = self.graphics_quality {
            ctx.scene3d.set_quality(quality);
        }
        ctx.gfx.vsync = self.vsync;
        ctx.gfx.default_filter = self.default_filter;
        ctx.camera.bars = self.bars;
        if let Some(pixels) = self.pixel_art {
            ctx.camera.set_pixel_art(pixels);
        } else if self.window_fit == crate::window::WindowFit::Scale || self.bars.is_some() {
            ctx.camera
                .set_drawn_for(Vec2::new(self.width as f32, self.height as f32));
        }
        if headless {
            ctx.set_headless(true);
        }
        ctx.assets.watcher.set_on(crate::hot_reload::enabled(self.hot_reload));
        ctx.level_classes = self.level_classes.clone();
        ctx.wipes.timed = !headless || self.headless_frames;
        if let Some(limits) = self.image_limits {
            ctx.assets.set_image_limits(limits);
        }
        if let Some(on) = self.debug_draw {
            ctx.debug.set_enabled(on);
        }
        if let Some(cell) = self.spatial_cell {
            ctx.spatial = crate::spatial::SpatialGrid::new(cell);
        }
        #[cfg(any(feature = "physics", feature = "physics3d"))]
        ctx.world.insert_resource(std::mem::take(&mut self.collision_layers));
        #[cfg(feature = "physics")]
        if let Some(gravity) = self.gravity {
            crate::physics::start(&mut ctx, gravity);
        }
        #[cfg(feature = "physics3d")]
        if let Some(gravity) = self.gravity3d {
            crate::physics3d_impl::start(&mut ctx, gravity);
        }
        self.start_networking(&mut ctx);
        ctx.storage = crate::storage::Storage::for_game(self.app_id.as_deref(), self.data_dir.clone());
        ctx.crash = crate::crash::start(&self.crash, headless, &ctx.storage, &self.title, self.vsync);
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        {
            // While the game is made: a shipped one keeps nothing unasked.
            if let Some(key) = self.clip_key.filter(|_| cfg!(debug_assertions)) {
                ctx.clips.use_key(key, &self.title);
            }
            if let Some(file) = crate::clips::input_file() {
                ctx.clips.record_input(file);
            }
        }
        #[cfg(all(feature = "clips", target_arch = "wasm32"))]
        let _ = self.clip_key;
        ctx.problems = crate::problem_reports::start(self.problems.as_ref(), self.crash.version(), &self.title);
        self.start_project(&mut ctx);
        self.ext.install(&mut ctx);
        ctx.console = std::mem::take(&mut self.console_registry);
        ctx.console_overlay.key = self.console_key;
        if let Some(backend) = self.gamepad_backend.take() {
            ctx.gamepad_driver.install(&mut ctx.input, backend);
        }
        ctx
    }

    /// Starts the control endpoint if it's enabled, and applies `PONKO_START_PAUSED`.
    fn start_control(&self, ctx: &mut Ctx, headless: bool) -> Option<Control> {
        if control::env_flag(control::ENV_START_PAUSED) {
            ctx.time.pause();
        }
        ctx.input.scenarios.injection = self.input_injection || control::env_flag(control::ENV_INPUT_INJECTION);
        if !self.control {
            return None;
        }
        if cfg!(target_arch = "wasm32") {
            ponko_base::say!(
                Warn,
                "the native control endpoint is unavailable in web builds; use the web-control feature with ponko-mcp --web-bridge"
            );
            return None;
        }
        match Control::start(&self.title, headless) {
            Ok(c) => {
                ctx.control_addr = Some(c.addr());
                Some(c)
            }
            Err(e) => {
                ponko_base::say!(Warn, "could not open the control endpoint: {e}");
                None
            }
        }
    }

    /// Names the game for [`ctx.storage`](crate::ctx::Ctx::storage): its files
    /// go in the folder `app_id` inside the player's data folder (Windows
    /// `%APPDATA%`, macOS `~/Library/Application Support`, iOS the same
    /// in the app's container, Linux
    /// `$XDG_DATA_HOME` or `~/.local/share`), or in the browser database
    /// `ponko:<app_id>` on the web. Without one, the game keeps no files.
    ///
    /// Pick it once and keep it: a new id is a new folder, and the player's
    /// old saves stay in the old one. A reverse domain (`"com.example.crabs"`)
    /// or a plain name (`"space-crab"`) both work.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let game = Game::new("Space Crab", 1280, 720).app_id("space-crab");
    /// ```
    ///
    /// # Panics
    ///
    /// If `app_id` is empty, starts with a `.`, or has characters other
    /// than letters, digits, `-`, `_` and `.`.
    pub fn app_id(mut self, app_id: impl Into<String>) -> Self {
        let app_id = app_id.into();
        assert!(
            crate::storage::is_app_id(&app_id),
            "ponko: app id {app_id:?} must be 1 to 128 letters, digits, '-', '_' or '.', not starting with '.'"
        );
        self.app_id = Some(app_id);
        self
    }

    /// Keeps [`ctx.storage`](crate::ctx::Ctx::storage)'s files in `dir`
    /// itself instead of the player's data folder: for tests, and for
    /// portable installs that keep saves beside the game. Wins over
    /// [`app_id`](Self::app_id)'s folder and `PONKO_DATA_DIR`; the web build
    /// has no folders and ignores it.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let dir = std::env::temp_dir().join("crab-test-saves");
    /// Game::new("Space Crab", 1280, 720).data_dir(&dir).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.storage.dir(), Some(dir.as_path()));
    /// });
    /// ```
    pub fn data_dir(mut self, dir: impl Into<std::path::PathBuf>) -> Self {
        self.data_dir = Some(dir.into());
        self
    }

    /// While the game is made, `key` saves its last ten seconds as a GIF in
    /// the folder `clips/` of the project: to show somebody a jump, or a bug
    /// that only just happened. The picture is 360 pixels high, and up to 540
    /// for [pixel art](Self::pixel_art), whose pixels stay whole.
    ///
    /// Only in debug builds; for one's players there is
    /// [`ctx.clips`](crate::clips::Clips::keep_last). In a browser it does
    /// nothing. See the guide's [Clips](https://ponko.dev/guide/clips.html).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let game = Game::new("Crab Quest", 1280, 720).clip_key(Key::F10);
    /// ```
    #[cfg(feature = "clips")]
    pub fn clip_key(mut self, key: crate::input::Key) -> Self {
        self.clip_key = Some(key);
        self
    }

    /// Lets the player report a problem from inside the game: a key, a
    /// question ("What went wrong?") and one file with a picture, the world,
    /// the last input and what the game printed, in the folder
    /// `problem-reports` of [`ctx.storage`](crate::ctx::Ctx::storage) (so the
    /// game needs an [app id](Self::app_id)) or as a browser's download. The
    /// player sees what is in it. The engine sends nothing. Off without this
    /// setting; see [`ponko::problem_reports`](crate::problem_reports) and the
    /// guide's [Problem reports](https://ponko.dev/guide/problem-reports.html).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::problem_reports::ProblemReports;
    /// let game = Game::new("Crab Quest", 1280, 720)
    ///     .app_id("crab-quest")
    ///     .problem_reports(ProblemReports::on_key(Key::F8));
    /// ```
    pub fn problem_reports(mut self, reports: crate::problem_reports::ProblemReports) -> Self {
        self.problems = Some(reports);
        self
    }

    /// Whether a panic or a fatal engine error writes a crash report into
    /// the player's data folder ([`ctx.storage`](crate::ctx::Ctx::storage),
    /// so the game needs an [`app_id`](Self::app_id)), and what runs with
    /// each: `true`, `false` or a [`CrashReports`](crate::crash::CrashReports)
    /// with the game's version and its own hook. By default reports are on
    /// in release builds of a game with a window and off in development
    /// builds and headless runs. See [`ponko::crash`](crate::crash) and the
    /// guide's "Crash reports".
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let game = Game::new("Space Crab", 1280, 720)
    ///     .app_id("space-crab")
    ///     .crash_reports(ponko::crash::CrashReports::default().game_version(env!("CARGO_PKG_VERSION")));
    /// ```
    pub fn crash_reports(mut self, reports: impl Into<crate::crash::CrashReports>) -> Self {
        self.crash = reports.into();
        self
    }

    /// Reads gamepads from `backend` instead of the default: in a window the
    /// engine reads them with gilrs (feature `gamepad`; on the web, from the
    /// browser itself), and a headless run
    /// has none. The backend is polled once before setup, so its pads are
    /// connected there. [`FakeGamepads`](crate::input::FakeGamepads) is a
    /// scripted one for tests.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::input::{FakeGamepads, GamepadInfo};
    /// let fake = FakeGamepads::new();
    /// fake.connect(GamepadInfo::new("Pad"));
    /// Game::new("t", 1, 1).gamepad_backend(fake.clone()).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.input.gamepads().len(), 1);
    /// });
    /// ```
    pub fn gamepad_backend(mut self, backend: impl crate::input::GamepadBackend) -> Self {
        self.gamepad_backend = Some(Box::new(backend));
        self
    }

    /// Sets the seed for [`Ctx::random`]. Same seed, same simulation: runs
    /// are reproducible by default ([`DEFAULT_SEED`](crate::random::DEFAULT_SEED)).
    /// For a different world each run, seed from the clock.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    /// Game::new("Roguelike", 800, 600).seed(seed).run();
    /// ```
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// fn roll(seed: u64) -> f32 {
    ///     let world = Game::new("Dice", 1, 1)
    ///         .seed(seed)
    ///         .sim_system(|ctx: &mut Ctx| {
    ///             let roll = ctx.random().stream(0).f32();
    ///             ctx.world.insert_resource(roll);
    ///         })
    ///         .run_headless(1);
    ///     *world.resource::<f32>()
    /// }
    /// assert_eq!(roll(7), roll(7)); // same seed, same roll
    /// ```
    pub fn seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    /// Sets how many fixed updates run per second (default 60).
    /// See [`Time::fixed_steps`](crate::time::Time::fixed_steps).
    ///
    /// # Panics
    /// If `hz` is 0.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// Game::new("Physics", 800, 600).fixed_hz(120).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.time.fixed_dt(), 1.0 / 120.0);
    /// });
    /// ```
    pub fn fixed_hz(mut self, hz: u32) -> Self {
        assert!(hz > 0, "Game::fixed_hz: the rate must be at least 1 Hz");
        self.fixed_hz = hz;
        self.fixed_hz_set = true;
        self
    }

    /// How long the simulation ticks of one frame may take, in a window (default:
    /// 1/60 s). Once they took this long, the frame starts no further tick
    /// and drops those still due: a simulation too slow for real time runs
    /// in slow motion, at a playable frame rate, instead of running ever more
    /// ticks between two frames. A frame always runs at least one tick that
    /// is due, and one tick is never cut short.
    ///
    /// A longer time keeps the game closer to real time at a lower frame
    /// rate; `Duration::ZERO` runs one tick a frame at most, `Duration::MAX`
    /// drops only what the clock does (64 ticks a frame, 0.25 s of frame
    /// time). At a [speed](crate::time::Time::set_speed) above 1 the ticks
    /// may take that many times as long, up to four times.
    ///
    /// Ticks asked for with [`ctx.time.step`](crate::time::Time::step) all
    /// run, and headless runs and servers never drop one.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use std::time::Duration;
    /// // A strategy game that would rather draw 20 frames a second than slow down.
    /// let game = Game::new("Colony", 1280, 720).max_sim_time_per_frame(Duration::from_millis(50));
    /// # game.run_headless(1);
    /// ```
    pub fn max_sim_time_per_frame(mut self, time: Duration) -> Self {
        self.max_sim_time = time;
        self
    }

    /// Plays the game as on another device: its screen, its safe area and its
    /// input, whatever this machine has. The game says what a player there
    /// would stumble over: letters too small to read, buttons that a
    /// controller doesn't reach, things under a phone's camera. For a test,
    /// or a game for one device; `PONKO_DEVICE=steam-deck` does it to any
    /// game without a change (`phone`, `phone-upright`, `tablet`,
    /// `television`), and wins over this.
    ///
    /// ```
    /// use ponko::device::Device;
    /// use ponko::prelude::*;
    /// Game::new("Shop", 1920, 1080)
    ///     .device(Device::PHONE)
    ///     .run_headless_with(1, |ctx| assert_eq!(ctx.window.safe_area().min.x, 47.0));
    /// ```
    pub fn device(mut self, device: crate::device::Device) -> Self {
        self.device = Some(device);
        self
    }

    /// Whether the game says it when a frame took more than twice as long as
    /// the ones before it, and what it was: "31 ms loading
    /// "models/boss.glb" (load_mesh, called in `spawn_boss`)". On in debug
    /// builds, off in release builds; turn it on there for a playtest. The
    /// last ones are in [`Perf::slow_frames`](crate::perf::Perf::slow_frames).
    /// Benchmarks and headless runs never say it, except a game that draws
    /// without a window for a tool (`PONKO_CONTROL`).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// Game::new("Playtest", 800, 600).report_slow_frames(true).run();
    /// ```
    pub fn report_slow_frames(mut self, on: bool) -> Self {
        self.report_slow_frames = on;
        self
    }

    /// Turns vsync on (default) or off. With vsync the game runs at the
    /// display's refresh rate with no tearing; turn it off to measure how fast
    /// the game *could* run.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// Game::new("Benchmark", 800, 600).vsync(false).run();
    /// ```
    pub fn vsync(mut self, on: bool) -> Self {
        self.vsync = on;
        self
    }

    /// Starts the 3D picture with this [graphics quality
    /// preset](crate::render::GraphicsQuality) on every machine. Without it
    /// the engine chooses one the player's graphics card can draw, and
    /// corrects it once if the first frames take too long
    /// ([`SceneSettings::set_auto_quality`](crate::render::SceneSettings::set_auto_quality)).
    ///
    /// Here rather than in a setup the preset's multisampling applies from
    /// the first frame, whatever the setup loads first.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::render::GraphicsQuality;
    /// Game::new("Crabs", 1280, 720)
    ///     .graphics_quality(GraphicsQuality::Medium)
    ///     .run_headless_with(0, |ctx| {
    ///         assert_eq!(ctx.scene3d.quality(), Some(GraphicsQuality::Medium));
    ///     });
    /// ```
    #[cfg(feature = "3d")]
    pub fn graphics_quality(mut self, quality: crate::render::GraphicsQuality) -> Self {
        self.graphics_quality = Some(quality);
        self
    }

    /// HDR display output (off by default): with `settings.enabled`, the
    /// window opens in an HDR format and color space where the display
    /// system offers one, and the 3D frame's highlights reach the display's
    /// peak while UI and sprites stay at paper white. Where none is offered
    /// it opens in SDR as usual. Off, nothing changes and nothing extra is
    /// drawn. While the game runs, `ctx.gfx.set_hdr_output` changes paper
    /// white, peak and HDR10 metadata and switches between HDR and SDR
    /// output either way (no restart), and `ctx.gfx.hdr_status()` says what
    /// the window does. See [`HdrOutput`](crate::render::HdrOutput).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// Game::new("Bright", 1280, 720)
    ///     .hdr_output(ponko::render::HdrOutput::on())
    ///     .run();
    /// ```
    pub fn hdr_output(mut self, settings: crate::render::HdrOutput) -> Self {
        self.hdr_output = settings;
        self
    }

    /// Fills the screen with the game instead of opening a window (off by
    /// default). On macOS, windowed games are shown at most once per display
    /// refresh even with vsync off; fullscreen ones aren't. Web builds
    /// ignore it.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// Game::new("Benchmark", 1280, 720).fullscreen(true).vsync(false).run();
    /// ```
    pub fn fullscreen(mut self, on: bool) -> Self {
        self.fullscreen = on;
        self
    }

    /// Keeps what the player chooses: [`ctx.settings`](crate::ctx::Ctx::settings),
    /// with volume, language, text size, window, graphics and keys, and the
    /// game's own of type `T` beside them (`()` for none). They are applied
    /// before the first frame and saved a moment after each change and when
    /// the game ends, in [`ctx.storage`](crate::ctx::Ctx::storage), so the
    /// game needs an [`app_id`](Self::app_id).
    ///
    /// Each field of `T` that the saved file doesn't have, or that can't be
    /// read, is as [`Default`] says: fields can be added in an update, and a
    /// damaged file never stops the game from starting. `settings.json` is
    /// the player's and may go to their other computers; `device.json` has
    /// the window and the graphics, and should stay.
    ///
    /// The window opens as the player left it (this takes the place of
    /// [`restore_window_settings`](Self::restore_window_settings)). A headless
    /// run neither reads nor writes the files, unless it has a
    /// [`data_dir`](Self::data_dir) of its own. What the game's makers set,
    /// not its players, is in [`project_settings`](Self::project_settings).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use serde::{Deserialize, Serialize};
    ///
    /// #[derive(Serialize, Deserialize)]
    /// struct MySettings { screen_shake: bool }
    /// impl Default for MySettings {
    ///     fn default() -> Self { Self { screen_shake: true } }
    /// }
    ///
    /// Game::new("Crab Quest", 1280, 720)
    ///     .app_id("crab-quest")
    ///     .player_settings::<MySettings>()
    ///     .run_headless_with(0, |ctx| {
    ///         assert!(ctx.settings.get::<MySettings>().screen_shake);
    ///     });
    /// ```
    pub fn player_settings<T>(mut self) -> Self
    where
        T: Default + serde::Serialize + serde::de::DeserializeOwned + Send + Sync + 'static,
    {
        self.player_part = Some(crate::settings::OwnPart::new::<T>());
        self
    }

    /// Whether its files are in a folder made for it, not in the player's own.
    fn own_folder(&self) -> bool {
        self.data_dir.is_some() || std::env::var_os("PONKO_DATA_DIR").is_some()
    }

    /// Opens the first window with the settings the player saved last time
    /// ([`WindowService::save_settings`](crate::window::WindowService::save_settings),
    /// `window.json` in [`ctx.storage`](crate::ctx::Ctx::storage)), off by
    /// default. The window is created with the saved size, position, mode,
    /// limits and flags, so the player never sees it at the default size
    /// first, as they would with
    /// [`restore_settings`](crate::window::WindowService::restore_settings)
    /// in setup.
    ///
    /// The saved choice wins over [`fullscreen`](Self::fullscreen) and the
    /// size given to [`Game::new`]; the title stays the game's. With no saved
    /// file, no [`app_id`](Self::app_id), or a file that can't be used, the
    /// window opens with the defaults (the reason is printed for a broken
    /// file). A saved monitor or exclusive mode that is gone opens windowed at
    /// the saved size. A headless run applies the same settings to
    /// `ctx.window` and the window size before setup. Web builds restore once
    /// the browser storage is read, before setup.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # let dir = std::env::temp_dir().join(format!("ponko-doc-restore-window-{}", std::process::id()));
    /// // A first run saves the player's choice...
    /// Game::new("Crabs", 800, 600).data_dir(&dir).run_headless_with(0, |ctx| {
    ///     ctx.window.set_size(vec2(1024.0, 768.0)).unwrap();
    ///     ctx.window.save_settings(&mut ctx.storage).unwrap();
    /// });
    /// // ...and the next one starts with it.
    /// Game::new("Crabs", 800, 600).data_dir(&dir).restore_window_settings(true).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.window.settings().size, vec2(1024.0, 768.0));
    /// });
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    pub fn restore_window_settings(mut self, on: bool) -> Self {
        self.restore_window = on;
        self
    }

    /// Decides the first window's settings once the connected displays are
    /// known, before the window is created: `decide` gets the monitors and
    /// the settings the window would open with (the game's defaults, or the
    /// saved ones with [`restore_window_settings`](Self::restore_window_settings))
    /// and returns the ones to use. The window opens with them, so a game
    /// that keeps its own record of the player's window (a mode, a size and
    /// refresh rate, a position on a display that may be gone) restores it
    /// without first showing a default window. Headless runs call it with no
    /// monitors and apply the result to `ctx.window` before setup; web
    /// builds don't call it (the page sizes the canvas). The title stays the
    /// game's.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("Crabs", 800, 600)
    ///     .first_window(|monitors, mut settings| {
    ///         // Maximized on a display that's there, else as it was.
    ///         settings.maximized = !monitors.is_empty();
    ///         settings
    ///     })
    ///     .run_headless_with(0, |ctx| assert!(!ctx.window.settings().maximized));
    /// ```
    pub fn first_window(
        mut self,
        decide: impl Fn(&[crate::window::Monitor], crate::window::WindowSettings) -> crate::window::WindowSettings + 'static,
    ) -> Self {
        self.first_window = Some(Box::new(decide));
        self
    }

    /// The game's own window settings: its title, size and fullscreen choice.
    pub(crate) fn default_window_settings(&self) -> crate::window::WindowSettings {
        crate::window::WindowSettings {
            title: self.title.clone(),
            size: Vec2::new(self.width as f32, self.height as f32),
            mode: if self.fullscreen {
                crate::window::WindowMode::Borderless(None)
            } else {
                crate::window::WindowMode::Windowed
            },
            resizable: self.resizable,
            ..Default::default()
        }
    }

    /// The settings the first window opens with: the defaults, or the saved
    /// ones with `restore_window_settings`. `monitors` are the connected
    /// displays (none headless).
    pub(crate) fn first_window_settings(
        &self,
        storage: &crate::storage::Storage,
        monitors: &[crate::window::Monitor],
        headless: bool,
    ) -> crate::window::WindowSettings {
        let defaults = self.default_window_settings();
        // Neither the player nor the game decides the size of another device.
        if self.device.is_some() {
            return defaults;
        }
        let title = defaults.title.clone();
        let settings = if self.player_part.is_some() && (!headless || self.own_folder()) {
            let saved = crate::settings::Settings::window_over(storage, &defaults);
            crate::window::startup_settings(defaults, saved, monitors)
        } else if self.restore_window {
            crate::window::startup_settings(defaults, storage.read_json(crate::window::SETTINGS_FILE), monitors)
        } else {
            defaults
        };
        match &self.first_window {
            Some(decide) => {
                let mut decided = decide(monitors, settings.clone());
                decided.title = title;
                if crate::window::valid_settings(&decided) {
                    decided
                } else {
                    ponko_base::say!(
                        Warn,
                        "first_window gave unusable settings (a size that isn't positive and finite); using the others"
                    );
                    settings
                }
            }
            None => settings,
        }
    }

    /// [`run_systems_within`](Self::run_systems_within) any time: every step runs.
    #[cfg(test)]
    fn run_systems(&mut self, ctx: &mut Ctx, fixed_steps: u32) {
        self.run_systems_within(ctx, fixed_steps, Duration::MAX);
    }

    /// One frame of game logic: simulation systems `fixed_steps` times, then
    /// frame, late and draw systems. The retained UI updates first
    /// (`Ctx::frame_begin_services`); every other engine step of a frame is
    /// a system: animators and particles end `Animate`, positional audio ends
    /// `Draw`. Commands are applied after every system (after every batch
    /// with `parallel_systems`).
    ///
    /// The steps that were asked for ([`Time::asked_steps`]) all run, a part
    /// of them in the next frames if they take long
    /// ([`ASKED_PER_FRAME`]); the clock's run while they take less than
    /// `max_sim_time`, which without an end lets everything run at once.
    fn run_systems_within(&mut self, ctx: &mut Ctx, fixed_steps: u32, max_sim_time: Duration) {
        self.ensure_schedule();
        poll_network(ctx);
        ctx.frame_begin_services();
        self.begin_timings(ctx);
        // A tool or a frame system took the game back: the frame shows that.
        let went_back = self.go_back(ctx, false);
        let (first_tick, speed) = (ctx.time.sim_tick(), ctx.effective_sim_speed());
        ctx.set_in_sim(true);
        let mut tick = |ctx: &mut Ctx| {
            // Lockstep: a tick waits for everyone's input; the frame goes on.
            let ready = self.lockstep_ready(ctx);
            let before = ctx.time.sim_tick();
            if ready {
                self.run_sim_tick(ctx);
            }
            (ready, ready && !session_waited(ctx, before))
        };
        let asked = ctx.time.asked_steps().min(fixed_steps);
        let due = if went_back { 0 } else { fixed_steps - asked };
        let started = Instant::now();
        let mut ran = run_due(due, max_sim_time, speed, || started.elapsed(), || tick(ctx).0);
        let at_once = if max_sim_time == Duration::MAX {
            max_sim_time
        } else {
            ASKED_PER_FRAME
        };
        let started = Instant::now();
        // One that was asked for stays until a tick has run.
        let done = run_due(asked, at_once, 1.0, || started.elapsed(), || tick(ctx).1);
        ctx.time.queue_steps(u64::from(asked - done));
        ran += done;
        ctx.time.set_fixed_steps(ran);
        // A player who joined a running session runs the ticks the others
        // ran since, for up to half of a 60 Hz frame each frame.
        if ctx.net.lockstep.catching_up() {
            let until = Instant::now() + CATCH_UP_PER_FRAME;
            while ctx.net.lockstep.catching_up() && Instant::now() < until && self.lockstep_ready(ctx) {
                self.run_sim_tick(ctx);
            }
        }
        ctx.set_in_sim(false);
        if ctx.time.is_paused() {
            self.change_states(ctx);
        }
        ctx.net.frame_times.frame(ctx.time.dt());
        ctx.net
            .replication_frame(&mut ctx.world, f64::from(ctx.time.fixed_alpha()));
        if ctx.draws_between_ticks() {
            crate::smooth::draw(&mut ctx.world, ctx.time.fixed_alpha());
        }
        let n_sim = self.sim_systems.len();
        let n_frame = self.systems.len();
        let n_late = self.late_systems.len();
        self.exec.run_list(&mut self.systems, 1, ctx, n_sim, None);
        self.exec
            .run_list(&mut self.late_systems, 2, ctx, n_sim + n_frame, None);
        self.exec
            .run_list(&mut self.draw_systems, 3, ctx, n_sim + n_frame + n_late, None);
        // Input the last system fed reaches the UI in this frame too.
        ctx.feed_ui_same_frame();
        ctx.drive_options();
        ctx.drive_captions();
        ctx.settings_frame();
        if ctx.time.sim_tick() == first_tick {
            ctx.input
                .tick_skipped(speed == 0.0, fixed_steps > 0, ctx.time.frame_dt());
        }
        end_timings(ctx);
        let frame = self.systems.iter().chain(&self.late_systems).chain(&self.draw_systems);
        forget_seen_removals(ctx, self.sim_systems.iter().chain(frame));
    }

    /// The changes of state that were asked for, between two ticks: a paused
    /// game has none that would apply them.
    fn change_states(&mut self, ctx: &mut Ctx) {
        for change in &mut self.state_changes {
            change(ctx);
            ctx.apply_commands();
        }
    }

    /// One simulation tick: every sim system once, then the tick counter.
    fn run_sim_tick(&mut self, ctx: &mut Ctx) {
        crate::crash::carried_on(ctx);
        self.ensure_schedule();
        crate::smooth::begin_tick(&mut ctx.world);
        #[cfg(feature = "physics3d")]
        crate::physics3d_impl::find_wheels(ctx);
        self.keep_moment(ctx);
        let tick = ctx.time.sim_tick();
        self.install_input_scenario(ctx);
        ctx.scenario_begin_tick();
        let hz = f64::from(self.fixed_hz);
        ctx.net
            .replication_begin_tick(&mut ctx.world, &mut ctx.events, tick, hz);
        ctx.dress_replicas();
        let ticked = self.run_sim_list(ctx, tick);
        // The tick a system went on from, if it loaded a save.
        let tick = if ticked { tick } else { ctx.time.sim_tick() };
        // A rollback session that waits for the others ran no new tick: its
        // input stays for the one that comes.
        if !ticked || ctx.time.sim_tick() > tick {
            let checked = ctx.scenario_check_tick(tick);
            ctx.end_tick_input(tick);
            ctx.scenario_end_tick(checked);
        }
        show_level(ctx);
        ctx.net.replication_end_tick(&mut ctx.world);
        ctx.dress_replicas();
        // Also what replication moved: a predicted player.
        crate::smooth::end_tick(&mut ctx.world);
        if ctx.net.lockstep.starts_over() {
            ctx.start_physics_over();
        }
        ctx.net.lockstep.end_tick(&ctx.world, tick);
        if !ticked {
            ctx.advance_tick();
        }
        self.go_back(ctx, true);
    }

    /// Lockstep: loads the state a player joining a running session
    /// downloaded, then says whether the next tick can run.
    fn lockstep_ready(&mut self, ctx: &mut Ctx) -> bool {
        if let Some((arrival, mut join_state)) = ctx.net.lockstep.take_arrival() {
            let started = Instant::now();
            let result = crate::net::load_join(ctx, &arrival, join_state.as_deref_mut());
            // The session goes on from the captured tick.
            ctx.set_sim_tick(arrival.tick);
            // What the load changed isn't news to simulation systems: on the
            // host they saw none of it as changed.
            let seen = ChangesSeen {
                world: ctx.world.id(),
                tick: ctx.world.advance_change_tick(),
            };
            for s in &mut self.sim_systems {
                s.changes_seen = seen;
            }
            let load = started.elapsed();
            ctx.net.lockstep.arrived(&ctx.world, &arrival, join_state, result, load);
        }
        ctx.net.lockstep.ready(ctx.time.sim_tick())
    }

    /// The simulation systems for tick `tick`, or, with a rollback session,
    /// the session's tick: a rollback first if one is due, then the tick
    /// unless the session stalls. True if the clock already moved on (the
    /// session ticks it).
    fn run_sim_list(&mut self, ctx: &mut Ctx, tick: u64) -> bool {
        let Some(mut session) = ctx.net.rollback.take() else {
            ctx.events.hold_ticks = ctx.rewind.reach(tick);
            if ctx.headless && ctx.time.paused_by_state() {
                // Headless runs count ticks, not frames.
                ctx.wipe_before_tick();
                self.change_states(ctx);
                crate::timers::tick_paused(&mut ctx.world);
                ctx.set_sim_steps(1);
                // As a frame of a window without a tick.
                ctx.input.tick_skipped(true, false, 0.0);
                return false;
            }
            before_tick(ctx, tick);
            #[cfg(feature = "3d")]
            crate::three::gltf_motion::before_tick(ctx);
            #[cfg(feature = "physics3d")]
            {
                crate::physics3d_impl::of_models::solid_models(ctx);
                crate::three::solid_scatters(ctx);
            }
            crate::interact::choose(ctx);
            self.exec.run_list(&mut self.sim_systems, 0, ctx, 0, Some(tick));
            #[cfg(feature = "3d")]
            crate::three::gltf_motion::after_tick(ctx);
            ctx.set_sim_steps(1);
            if in_lockstep(ctx) {
                ctx.world.return_idle_ids();
            }
            return false;
        };
        ctx.events.hold_ticks = session.hold_ticks();
        ctx.net.frame_times.tick(tick, session.hold_ticks());
        ctx.net.advancing = true;
        let has = |id| {
            let frame = self.systems.iter().chain(&self.late_systems).chain(&self.draw_systems);
            frame.into_iter().any(|s| s.key == id || s.builtin == Some(id))
        };
        let played = Played {
            sprites: has(Systems::ANIMATE_SPRITES),
            #[cfg(feature = "3d")]
            animators: has(Systems::UPDATE_ANIMATORS),
            skeletons2d: has(Systems::UPDATE_SKELETONS2D),
            particles: has(Systems::UPDATE_PARTICLES),
        };
        let mut runner = RollbackRunner {
            exec: &mut self.exec,
            systems: &mut self.sim_systems,
            ctx,
            present: tick,
            played,
        };
        let _ = session.advance(&mut runner);
        ctx.net.advancing = false;
        ctx.net.rollback = Some(session);
        ctx.set_in_sim(true);
        true
    }

    /// The scenario from [`input_scenario`](Self::input_scenario), started
    /// on the first tick of the run.
    fn install_input_scenario(&mut self, ctx: &mut Ctx) {
        if let Some(scenario) = self.input_scenario.take() {
            ctx.input.install_scenario(
                &mut ctx.world,
                &mut crate::scenario::GameClock(&mut ctx.time),
                scenario,
                0,
                crate::scenario::RunOrigin::default(),
            );
        }
    }

    /// One frame of a [`headless_frames`](Self::headless_frames) run: the
    /// windowed frame of `run_systems` with one tick. The scenario's input
    /// for the tick comes first, as a window's input arrives before its
    /// frame, so the UI takes it too; its checks run after the whole frame.
    ///
    /// Hand the result to `Ctx::scenario_end_tick` once the frame's input
    /// ended: what a scenario lets go at its end is the next frame's.
    #[must_use]
    fn run_headless_frame(&mut self, ctx: &mut Ctx) -> Option<crate::scenario::CheckedTick> {
        self.ensure_schedule();
        if self.go_back(ctx, false) {
            // A frame system took the game back: the frame shows that.
            ctx.frame_begin_services();
            self.begin_timings(ctx);
            self.run_headless_frame_systems(ctx);
            return None;
        }
        self.keep_moment(ctx);
        let tick = ctx.time.sim_tick();
        self.install_input_scenario(ctx);
        ctx.scenario_begin_tick();
        ctx.frame_begin_services();
        self.begin_timings(ctx);
        ctx.set_in_sim(true);
        let hz = f64::from(self.fixed_hz);
        ctx.net
            .replication_begin_tick(&mut ctx.world, &mut ctx.events, tick, hz);
        ctx.dress_replicas();
        let ticked = self.run_sim_list(ctx, tick);
        let mut tick = if ticked { tick } else { ctx.time.sim_tick() };
        let ran = !ticked || ctx.time.sim_tick() > tick;
        if ran {
            // What the frame systems feed is the next tick's.
            ctx.end_tick_input(tick);
        }
        show_level(ctx);
        ctx.net.replication_end_tick(&mut ctx.world);
        ctx.dress_replicas();
        if ctx.net.lockstep.starts_over() {
            ctx.start_physics_over();
        }
        ctx.net.lockstep.end_tick(&ctx.world, tick);
        if !ticked {
            ctx.advance_tick();
        }
        let went_back = self.go_back(ctx, true);
        ctx.set_in_sim(false);
        self.run_headless_frame_systems(ctx);
        if ran {
            // A frame system may have loaded a save too.
            if !ticked && !went_back {
                tick = ctx.time.sim_tick().wrapping_sub(1);
            }
            return ctx.scenario_check_tick(tick);
        }
        None
    }

    /// The part of a headless frame after its tick: the frame, late and draw
    /// systems.
    fn run_headless_frame_systems(&mut self, ctx: &mut Ctx) {
        ctx.net.frame_times.frame(ctx.time.dt());
        let n_sim = self.sim_systems.len();
        let n_frame = self.systems.len();
        let n_late = self.late_systems.len();
        self.exec.run_list(&mut self.systems, 1, ctx, n_sim, None);
        self.exec
            .run_list(&mut self.late_systems, 2, ctx, n_sim + n_frame, None);
        self.exec
            .run_list(&mut self.draw_systems, 3, ctx, n_sim + n_frame + n_late, None);
        // Input the last system fed reaches the UI in this frame too.
        ctx.feed_ui_same_frame();
        ctx.drive_options();
        ctx.drive_captions();
        ctx.settings_frame();
        end_timings(ctx);
        let frame = self.systems.iter().chain(&self.late_systems).chain(&self.draw_systems);
        forget_seen_removals(ctx, self.sim_systems.iter().chain(frame));
        // A window's frame localizes keyed UI text before drawing it; with no
        // drawing, do it here, so the scenario's checks see the drawn text.
        ctx.localize_ui();
    }

    /// Adds the closure a `setup` returned as the last frame system.
    fn add_setup_closure(&mut self, f: SystemFn) {
        let index = self.systems.partition_point(|s| s.stage <= Phase::Frame);
        let id = next_system_id();
        self.systems.insert(
            index,
            System {
                key: SystemId(id),
                builtin: None,
                name: "setup closure",
                stage: Phase::Frame,
                run: Run::Ctx(f),
                every: 1,
                phase: 0,
                id,
                stream: 0,
                access: None,
                last: false,
                changes_seen: Default::default(),
                enforced: false,
                barrier: false,
                conditions: Vec::new(),
            },
        );
    }

    /// Checks the [`order`](Self::order) pairs against the run order: the
    /// error names the first pair whose second system already runs before
    /// its first. The game panics with that error when it starts (and
    /// [`schedule_plan`](Self::schedule_plan) when it is made); call this to
    /// refuse earlier, as language bindings do.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut game = Game::new("order", 1, 1);
    /// let first = game.add_system(Phase::AfterPhysics, (|_: &mut Ctx| {}).named("first"));
    /// let second = game.add_system(Phase::AfterPhysics, (|_: &mut Ctx| {}).named("second"));
    /// let game = game.order(second, first);
    /// let error = game.check_order().unwrap_err();
    /// assert_eq!((error.first, error.second), ("second", "first"));
    /// ```
    ///
    /// # Errors
    /// An [`OrderError`](crate::schedule::OrderError) for the first such pair.
    pub fn check_order(&self) -> Result<(), crate::schedule::OrderError> {
        let lists = [&self.sim_systems, &self.systems, &self.late_systems, &self.draw_systems];
        let systems = lists.into_iter().flat_map(|l| l.iter().map(|s| (s.key, s.name)));
        crate::schedule::check_order(systems, &self.order)
    }

    /// Builds the stages the systems run in, if the systems or the settings
    /// changed since they were built.
    fn ensure_schedule(&mut self) {
        let lens = [
            self.sim_systems.len(),
            self.systems.len(),
            self.late_systems.len(),
            self.draw_systems.len(),
        ];
        if self.exec.is_current(lens) {
            return;
        }
        let settings = batch::Settings::new(self.parallel, self.parallel_threshold, self.parallel_env);
        // Checked on or off: a wrong `order` must not wait for the day the
        // scheduler is turned on (which the environment can do).
        if let Err(problem) = self.check_order() {
            panic!("{problem}");
        }
        self.name_streams();
        let plan = settings.on.then(|| self.schedule_plan());
        let lists = [
            &self.sim_systems[..],
            &self.systems[..],
            &self.late_systems[..],
            &self.draw_systems[..],
        ];
        self.exec.build(settings, plan.as_ref(), lists);
    }

    /// Gives every system the stream of random numbers of its name. Its place
    /// in the list won't do: the engine has more systems of its own with some
    /// features, and a bot or a debug view adds one, while a recorded game or
    /// another player's machine has to draw the same numbers. The simulation's
    /// systems are counted first, so the frame's can't change them either.
    fn name_streams(&mut self) {
        let mut same = std::collections::HashMap::<&str, u64>::new();
        let lists = [
            &mut self.sim_systems,
            &mut self.systems,
            &mut self.late_systems,
            &mut self.draw_systems,
        ];
        for s in lists.into_iter().flatten() {
            let nth = same.entry(s.name).or_default();
            // FNV-1a: the same on every platform and in every build.
            let name = (s.name.bytes()).fold(0xcbf2_9ce4_8422_2325, |h: u64, b| {
                (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
            });
            s.stream = name.wrapping_add(*nth);
            *nth += 1;
        }
    }

    /// Each system's phase and interval, in timing order, for diagnostics.
    /// Late and draw systems report their list's phase (bindings add them
    /// without setting `stage`).
    fn schedule_slots(&self) -> Vec<crate::diagnostics::ScheduleSlot> {
        let slot = |s: &System, phase| crate::diagnostics::ScheduleSlot {
            phase,
            every: s.every,
            offset: s.phase,
        };
        (self.sim_systems.iter().map(|s| slot(s, s.stage)))
            .chain(self.systems.iter().map(|s| slot(s, s.stage)))
            .chain(self.late_systems.iter().map(|s| slot(s, Phase::Late)))
            .chain(self.draw_systems.iter().map(|s| slot(s, Phase::Draw)))
            .collect()
    }

    /// What `Ctx::ecs_diagnostics` builds the schedule plan from: the
    /// planner's inputs, owned. Made when the systems are listed, not per
    /// frame; the plan itself is only built when diagnostics are asked for.
    fn plan_source(&self) -> crate::diagnostics::PlanSource {
        let settings = batch::Settings::new(self.parallel, self.parallel_threshold, self.parallel_env);
        crate::diagnostics::PlanSource {
            systems: (self.plan_inputs().into_iter())
                .map(|s| crate::diagnostics::PlanSystem {
                    name: s.name,
                    phase: s.phase,
                    list: s.list,
                    id: s.id,
                    access: s.access.cloned(),
                    view: s.view,
                    interval: s.interval,
                    condition: s.condition,
                    barrier: s.barrier,
                })
                .collect(),
            order: self.order.clone(),
            parallel: settings.on,
            threads: settings.threads(),
            threshold_us: settings.threshold_us(),
        }
    }

    /// Makes sure there's one timing slot per system, and zeroes this frame's times.
    fn begin_timings(&self, ctx: &mut Ctx) {
        if ctx.perf.timings.len()
            != self.sim_systems.len() + self.systems.len() + self.late_systems.len() + self.draw_systems.len()
        {
            ctx.perf.timings = (self.sim_systems.iter().map(|s| (s, true)))
                .chain(
                    self.systems
                        .iter()
                        .chain(&self.late_systems)
                        .chain(&self.draw_systems)
                        .map(|s| (s, false)),
                )
                .map(|(s, sim)| SystemTiming {
                    name: s.name,
                    sim,
                    last_ms: 0.0,
                    avg_ms: 0.0,
                })
                .collect();
            ctx.perf.schedule = self.schedule_slots();
            ctx.perf.plan_source = self.plan_source();
            ctx.perf.dispatch.clear();
            ctx.perf
                .dispatch
                .resize(ctx.perf.timings.len(), crate::diagnostics::Dispatch::default());
        }
        for t in &mut ctx.perf.timings {
            t.last_ms = 0.0;
        }
        ctx.sync_profiling();
        ctx.perf.state.begin_frame(ctx.perf.timings.len());
        ctx.events.keep_ticks = self.sim_systems.iter().map(|s| s.every).max().unwrap_or(1);
    }

    /// Runs the simulation without a window or GPU, as fast as possible, and
    /// returns the world when done. For dedicated servers, batch runs,
    /// benchmarks, and testing game logic in plain `cargo test`.
    ///
    /// `setup` runs once, then `ticks` simulation ticks run (fewer if a
    /// system calls `ctx.quit()`). Only **simulation systems** run: frame
    /// systems, the closure returned by `setup`, and drawing need frames, and
    /// there are none. Sim speed is ignored, and so is
    /// [`ctx.time.pause()`](crate::time::Time::pause) unless the
    /// [control endpoint](Self::control_endpoint) is on: then a paused game
    /// waits for tools to step or resume it. Without it every tick runs, so
    /// a game that pauses behind a menu still sees the scenario input that
    /// closes it. To hold only physics (a pause screen whose sim systems keep
    /// running, in a window and headless alike), use
    #[cfg_attr(feature = "physics", doc = " [`Physics::pause`](crate::d2::Physics::pause) (2D) or")]
    #[cfg_attr(not(feature = "physics"), doc = " `Physics::pause` (2D) or")]
    /// `ctx.physics3d.pause` (3D, feature `physics3d`). Textures
    /// still load (for their sizes), but nothing is uploaded to a GPU.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// #[derive(Component)]
    /// struct Pos(f32);
    ///
    /// fn fall(ctx: &mut Ctx) {
    ///     let dt = ctx.time.dt();
    ///     ctx.world.query::<&mut Pos>().for_each(|p| p.0 -= 10.0 * dt);
    /// }
    ///
    /// let mut world = Game::new("test", 800, 600)
    ///     .sim_system(fall)
    ///     .run_headless_with(60, |ctx| {
    ///         ctx.world.spawn((Pos(100.0),));
    ///     });
    ///
    /// // One simulated second at 10 units/s.
    /// let y = world.query::<&Pos>().iter().next().unwrap().0;
    /// assert!((y - 90.0).abs() < 1e-3);
    /// ```
    ///
    /// The closure borrows what it likes, which a stored
    /// [`setup`](Self::setup) can't: it is for short tests. Otherwise put
    /// the startup code in `setup` and call
    /// [`run_headless`](Self::run_headless).
    ///
    /// # Panics
    /// As [`run_headless`](Self::run_headless).
    #[track_caller]
    pub fn run_headless_with<S, U>(self, ticks: u64, setup: S) -> World
    where
        S: FnOnce(&mut Ctx) -> U,
        U: SetupResult,
    {
        self.try_run_headless_with(ticks, setup).or_panic()
    }

    /// Runs `ticks` fixed ticks of the game without a window or GPU and
    /// returns the world, to look at in a test. Only simulation systems run,
    /// unless [`headless_frames`](Self::headless_frames) is on.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let world = Game::new("t", 1, 1)
    ///     .setup(|ctx| ctx.world.insert_resource(0_u64))
    ///     .sim_system(|ctx: &mut Ctx| *ctx.world.resource_mut::<u64>() += 1)
    ///     .run_headless(10);
    /// assert_eq!(*world.resource::<u64>(), 10);
    /// ```
    ///
    /// # Panics
    /// If a setup callback or plugin fails
    /// ([`try_run_headless`](Self::try_run_headless) returns the error
    /// instead), or if a system panics.
    #[track_caller]
    pub fn run_headless(self, ticks: u64) -> World {
        self.try_run_headless(ticks).or_panic()
    }

    /// [`run_headless`](Self::run_headless) with startup errors as values.
    ///
    /// # Errors
    /// The first error of a [`try_setup`](Self::try_setup) callback or a
    /// plugin's [`try_setup`](Plugin::try_setup); no tick runs after it.
    pub fn try_run_headless(self, ticks: u64) -> Result<World, crate::error::Error> {
        self.try_run_headless_with(ticks, |_| {})
    }

    /// [`run_headless_with`](Self::run_headless_with) with startup errors as
    /// values. The closure itself can't fail; use
    /// [`try_setup`](Self::try_setup) for work that can.
    ///
    /// # Errors
    /// As [`try_run_headless`](Self::try_run_headless).
    pub fn try_run_headless_with<S, U>(self, ticks: u64, setup: S) -> Result<World, crate::error::Error>
    where
        S: FnOnce(&mut Ctx) -> U,
        U: SetupResult,
    {
        self.run_headless_inner(ticks, None, Box::new(|ctx: &mut Ctx| setup(ctx).into_frame_fn()))
            .map(|result| result.0)
    }

    /// Like [`run_headless`](Self::run_headless), but times everything and
    /// returns a [`PerfReport`](crate::perf::PerfReport) next to the world: where
    /// the time goes (systems, [`profile_scope!`](crate::profile_scope)
    /// scopes), allocations, the slowest ticks, and warnings with advice.
    /// The first `warmup` ticks run but aren't measured (caches fill, buffers
    /// grow); the report covers the next `ticks` ticks (at most the last
    /// 50,000). Call it from a test or a CI job; see [`PerfReport::assert_within`](crate::perf::PerfReport::assert_within).
    ///
    /// Counting allocations needs [`CountingAllocator`](crate::perf::CountingAllocator)
    /// as the global allocator.
    ///
    /// # Panics
    /// If a stored setup callback or plugin fails, or a system panics.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// fn movement(ctx: &mut Ctx) {
    ///     profile_scope!("movement/integrate");
    ///     ctx.world.query::<&mut ponko::d2::Transform>().for_each(|t| t.position.x += 1.0);
    /// }
    ///
    /// let (_world, report) = Game::new("bench", 1, 1)
    ///     .sim_system(movement)
    ///     .profile_headless_with(10, 100, |ctx| {
    ///         for _ in 0..1000 {
    ///             ctx.world.spawn((ponko::d2::Transform::default(),));
    ///         }
    ///     });
    /// assert_eq!((report.frames, report.entities), (100, 1000));
    /// // Timings vary between machines: keep limits generous.
    /// report.assert_within(&ponko::perf::Budget::new().frame_p99_ms(100.0));
    /// ```
    #[track_caller]
    pub fn profile_headless_with<S, U>(self, warmup: u64, ticks: u64, setup: S) -> (World, crate::perf::PerfReport)
    where
        S: FnOnce(&mut Ctx) -> U,
        U: SetupResult,
    {
        let (world, report) = self
            .run_headless_inner(
                ticks,
                Some(warmup),
                Box::new(|ctx: &mut Ctx| setup(ctx).into_frame_fn()),
            )
            .or_panic();
        (world, report.unwrap_or_default())
    }

    /// [`profile_headless_with`](Self::profile_headless_with) without a
    /// closure: the game is set up by its [`setup`](Self::setup) callbacks.
    ///
    /// # Panics
    /// If a setup callback or plugin fails, or a system panics.
    #[track_caller]
    pub fn profile_headless(self, warmup: u64, ticks: u64) -> (World, crate::perf::PerfReport) {
        self.profile_headless_with(warmup, ticks, |_| {})
    }

    /// Plays without a window for a clip, as `ponko clip` asked.
    #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
    fn play_clip_run(mut self, mut run: crate::clips::ClipRun) -> Result<(), crate::error::Error> {
        let ticks = run.ticks(self.fixed_hz);
        self.headless_frame_rate = Some(run.frame_rate(self.fixed_hz));
        self.headless_frames = true;
        // The window of the clip, not the player's last one.
        self.restore_window = false;
        self.first_window = None;
        if let Some(input) = run.input.take() {
            self.input_scenario = Some(input);
        }
        self.clip_run = Some(run);
        self.draw_offscreen(true).try_run_headless(ticks).map(drop)
    }

    /// Whether a headless run draws ([`draw_offscreen`](Self::draw_offscreen)).
    fn draws_offscreen(&self) -> bool {
        #[cfg(all(feature = "window", not(target_arch = "wasm32")))]
        return self.draw_offscreen;
        #[cfg(not(all(feature = "window", not(target_arch = "wasm32"))))]
        false
    }

    fn run_headless_inner(
        mut self,
        ticks: u64,
        warmup: Option<u64>,
        setup: LastSetup<'_>,
    ) -> Result<(World, Option<crate::perf::PerfReport>), crate::error::Error> {
        #[cfg(windows)]
        crate::logs::attach_console();
        connect_hotpatch();
        let fixed_dt = Clock::new(self.fixed_hz).fixed_dt();
        #[cfg(all(feature = "window", not(target_arch = "wasm32")))]
        if offscreen_asked() {
            self = self.draw_offscreen(true);
            self.headless_frame_rate = offscreen_rate().or(self.headless_frame_rate);
        }
        let mut ctx = self.build_ctx(true);
        // Set by hand after it, `headless_frames(false)` wins.
        let frame_rate = self.headless_frame_rate.filter(|_| self.headless_frames);
        ctx.own_frame_rate = frame_rate.is_some();
        #[cfg(not(target_arch = "wasm32"))]
        if bench_asked() && !self.draws_offscreen() {
            let help = if cfg!(feature = "window") {
                "set PONKO_OFFSCREEN=1 too"
            } else {
                "build it with the engine's `window` feature and set PONKO_OFFSCREEN=1 too"
            };
            ponko_base::say!(
                Warn,
                "PONKO_BENCH measures drawn frames, and this run draws none: {help}"
            );
        }
        #[cfg(all(feature = "window", not(target_arch = "wasm32")))]
        if self.draw_offscreen {
            let size = (self.width.max(1), self.height.max(1));
            match crate::render::Renderer::without_window(size) {
                Ok(renderer) => {
                    ctx.gfx.renderer = Some(renderer);
                    #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
                    if let Some(run) = &self.clip_run {
                        ctx.play_for_clip(run, [self.width, self.height]);
                    }
                    // Only the window and audio device are absent. Setup
                    // must create real GPU assets for offscreen drawing.
                    ctx.gfx.headless = false;
                    // Its frames are measured as a window's are.
                    ctx.perf.headless = false;
                    ctx.perf.profiler = crate::profiler::Profiler::from_env().without_window();
                    if let Some(step) = ctx.perf.profiler.bench_step() {
                        self.headless_frame_duration = Some(Duration::from_secs_f64(step));
                    }
                    ctx.sync_profiling();
                }
                Err(why) => {
                    return Err(crate::error::Error::new(
                        crate::error::ErrorKind::Unsupported,
                        format!("can't draw without a window: {why}"),
                    ));
                }
            }
        }
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        let for_clip = self.clip_run.is_some(); // it has its window already
        #[cfg(not(all(feature = "clips", not(target_arch = "wasm32"))))]
        let for_clip = false;
        let keeps_window = self.player_part.is_some() && self.own_folder() && !for_clip;
        if self.restore_window || self.first_window.is_some() || keeps_window {
            let settings = self.first_window_settings(&ctx.storage, &ctx.window.monitors(), true);
            ctx.set_window_size(settings.size);
            if let Err(e) = ctx.window.request(crate::window::WindowRequest::Settings(settings)) {
                ponko_base::say!(Warn, "opening the window with its default settings: {e}");
            }
        } else {
            ctx.window.expect(self.default_window_settings());
        }
        let control = self.start_control(&mut ctx, true);
        ctx.start_settings(self.player_part.take(), self.own_folder());
        ctx.set_in_setup(true);
        let mut frame_fns =
            run_setups(std::mem::take(&mut self.setups), &mut ctx).inspect_err(crate::crash::report_error)?;
        frame_fns.extend(setup(&mut ctx));
        if self.headless_frames {
            frame_fns.into_iter().for_each(|f| self.add_setup_closure(f));
        }
        ctx.set_in_setup(false);
        ctx.apply_commands();
        ctx.gfx.discard_draws();
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        if let Some(run) = self.clip_run.take() {
            ctx.clips.start(run.clip);
        }

        let frame_duration = match frame_rate {
            Some(fps) => Some(Duration::from_secs_f64(1.0 / fps)),
            None => self.headless_frame_duration.filter(|_| self.headless_frames),
        };
        let mut clock = Clock::new(self.fixed_hz);
        let frame_seconds = frame_duration.map_or(fixed_dt, |duration| duration.as_secs_f64());
        let mut frame_clock = frame_duration.map(|_| Instant::now());
        let timing = FrameTiming {
            dt: frame_seconds as f32,
            seconds: frame_seconds,
            fixed_steps: 1,
            alpha: 0.0,
            game: frame_seconds,
        };
        if warmup.is_some() {
            ctx.perf.state.collector = crate::perf_report::Collector::new(crate::perf_report::HEADLESS_HISTORY);
            ctx.perf.set_profiling(true);
        }
        let total = ticks + warmup.unwrap_or(0);
        let mut warming = warmup.filter(|w| *w > 0);
        let mut ran = 0;
        // Tests say nothing about their speed; a game a tool plays does.
        #[cfg(all(feature = "window", not(target_arch = "wasm32")))]
        let watched = self.draw_offscreen && self.report_slow_frames && control.is_some();
        #[cfg(all(feature = "window", not(target_arch = "wasm32")))]
        ctx.perf.slow.watch(watched);
        #[cfg(all(feature = "window", not(target_arch = "wasm32")))]
        let mut frame_ms = 0.0;
        // Lists the systems before the first tick, for tools asking a paused game.
        self.begin_timings(&mut ctx);
        while ran < total && !ctx.quit_requested() {
            // Whether this pass is a tick a tool asked a paused game for.
            let mut stepped = false;
            let mut checked = None;
            // Messages are polled every pass: while paused, and while
            // lockstep waits for inputs.
            if frame_rate.is_none() {
                poll_network(&mut ctx);
            }
            if let Some(control) = &control {
                control.poll(&mut ctx);
                if ctx.quit_requested() {
                    break;
                }
                self.go_back(&mut ctx, false);
                // A paused game runs only the ticks tools ask for.
                stepped = ctx.time.paused_by_hand() && ctx.take_one_step();
                if ctx.time.paused_by_hand() && !stepped {
                    ctx.input.end_paused_frame();
                    if frame_rate.is_some() {
                        poll_network(&mut ctx);
                    }
                    #[cfg(all(feature = "window", not(target_arch = "wasm32")))]
                    if self.draw_offscreen && ctx.gfx.screenshot_waits() {
                        // A picture of the world as it stands: a frame without a tick.
                        ctx.begin_frame(FrameTiming {
                            fixed_steps: 0,
                            alpha: ctx.time.fixed_alpha(),
                            game: 0.0,
                            ..timing
                        });
                        ctx.frame_prepare_services(frame_clock.unwrap_or_else(Instant::now));
                        ctx.frame_begin_services();
                        self.begin_timings(&mut ctx);
                        self.run_headless_frame_systems(&mut ctx);
                        crate::interact::show_prompts(&mut ctx);
                        ctx.render_frame();
                        ctx.input.end_frame();
                    }
                    control.wait(&mut ctx, Duration::from_millis(50));
                    continue;
                }
            }
            if frame_rate.is_none() && !self.lockstep_ready(&mut ctx) {
                ctx.time.queue_steps(u64::from(stepped));
                if !ctx.net.lockstep.wait() {
                    break;
                }
                continue;
            }
            let tick_start = Instant::now();
            let before = ctx.time.sim_tick();
            #[cfg(all(feature = "window", not(target_arch = "wasm32")))]
            let start_ns = crate::scope::now_ns();
            let mut timing = match frame_rate {
                Some(fps) => {
                    let stepped = control.is_some() && ctx.time.paused_by_hand();
                    if stepped {
                        ctx.time.queue_steps(1); // the one taken above
                    }
                    // Nobody is there to end a pause: its ticks count too.
                    let speed = match ctx.effective_sim_speed() {
                        0.0 if !stepped => 1.0,
                        speed => speed,
                    };
                    let mut timing = frame_timing_at(speed, &mut clock, &mut ctx, 1.0 / fps);
                    let left = u32::try_from(total - ran).unwrap_or(u32::MAX);
                    timing.fixed_steps = timing.fixed_steps.min(left);
                    timing
                }
                None => {
                    ran += 1;
                    timing
                }
            };
            if ctx.time.paused_by_state() {
                timing.game = 0.0;
            }
            ctx.begin_frame(timing);
            ctx.frame_prepare_services(frame_clock.unwrap_or_else(Instant::now));
            if let (Some(now), Some(duration)) = (frame_clock, frame_duration) {
                frame_clock = now.checked_add(duration);
            }
            if self.headless_frames {
                if frame_rate.is_some() {
                    // The frame of a window, with the ticks that are due.
                    self.run_systems_within(&mut ctx, timing.fixed_steps, Duration::MAX);
                    ctx.localize_ui();
                    ran += u64::from(ctx.time.fixed_steps());
                } else {
                    checked = self.run_headless_frame(&mut ctx);
                }
                // As before a drawn frame, so a test finds them in the UI; one
                // that is drawn does it itself.
                if !self.draws_offscreen() {
                    crate::problem_reports::follow(&mut ctx);
                    crate::interact::show_prompts(&mut ctx);
                    crate::ui::follow_world(&mut ctx, true);
                }
            } else {
                self.begin_timings(&mut ctx);
                ctx.set_in_sim(true);
                self.run_sim_tick(&mut ctx);
                ctx.set_in_sim(false);
                #[cfg(feature = "physics3d")]
                ctx.play_for_hit_zones();
                ctx.settings_frame();
                end_timings(&mut ctx);
                // Only simulation systems run here, so only they hold removals back.
                forget_seen_removals(&mut ctx, self.sim_systems.iter());
            }
            #[cfg(all(feature = "window", not(target_arch = "wasm32")))]
            if self.draw_offscreen {
                if !ctx.quit_requested()
                    && let Some(error) = ctx.gpu_loss_error()
                {
                    crate::crash::report_error(&error);
                    return Err(error);
                }
                // Saving a picture takes time that isn't the game's.
                if ctx.gfx.screenshot_waits() {
                    ctx.perf.slow.rest();
                }
                ctx.draw_perf_hud();
                let systems_ms = tick_start.elapsed().as_secs_f32() * 1000.0;
                let render_start = Instant::now();
                let status = ctx.render_frame();
                ctx.notice_gpu_loss();
                let render_ms = render_start.elapsed().as_secs_f32() * 1000.0;
                // A benchmark lets two frames wait on the GPU, as a window
                // does; anything else sees each frame finished.
                if !ctx.perf.profiler.benchmarking()
                    && let Some(renderer) = &ctx.gfx.renderer
                {
                    renderer.wait_for_gpu();
                }
                // As in a window: how long the frame before took, with what
                // this one did.
                let sample = crate::profiler::FrameSample {
                    frame_ms,
                    systems_start_ms: 0.0,
                    systems_ms,
                    render_start_ms: systems_ms,
                    render_ms,
                    wait_ms: ctx.perf.display_wait_ms(),
                    gpu_ms: ctx.perf.last_render_stats.gpu_ms,
                    presented: status.drew(),
                    start_ns,
                };
                if ctx.record_frame(sample) {
                    #[cfg(feature = "3d")]
                    window::print_mesh_costs(&ctx);
                    ctx.quit();
                }
                frame_ms = tick_start.elapsed().as_secs_f32() * 1000.0;
            }
            ctx.gfx.discard_draws();
            ctx.input.end_frame();
            ctx.scenario_end_tick(checked);
            if stepped && frame_rate.is_none() && session_waited(&ctx, before) {
                ctx.time.queue_steps(1); // it stays until a tick has run
            }
            if ctx.perf.state.on {
                // A drawn frame was recorded with its drawing above.
                if !self.draws_offscreen() {
                    ctx.end_perf_frame(tick_start.elapsed().as_secs_f32() * 1000.0);
                }
                if warming.is_some_and(|w| ran >= w) {
                    warming = None;
                    ctx.perf.state.collector.clear();
                }
            }
            #[cfg(all(feature = "bench-internals", not(target_arch = "wasm32")))]
            if let Some(observe) = &mut self.bench_after_frame {
                observe(&mut ctx, tick_start.elapsed());
            }
            // Lockstep: the due tick waits for the others' input.
            if frame_rate.is_some() && timing.fixed_steps > 0 && ctx.time.fixed_steps() == 0 && !ctx.net.lockstep.wait()
            {
                break;
            }
        }
        // The world as the last tick left it, at every rate.
        crate::smooth::take_back(&mut ctx.world);
        ctx.before_leaving();
        let report = warmup.map(|_| ctx.perf.report());
        Ok((std::mem::take(&mut ctx.world), report))
    }

    /// Opens the window and runs the game until it is closed.
    ///
    /// The [`setup`](Self::setup) callbacks run once, after the window
    /// exists. Then each frame runs: simulation systems
    /// (`ctx.time.fixed_steps()` times), frame systems, the closures the
    /// setups returned, then the [`Phase::Animate`], [`Phase::Late`] and
    /// [`Phase::Draw`] systems (the built-in [`draw_sprites`] is one of the
    /// last), then rendering.
    ///
    /// ```no_run
    /// use ponko::prelude::*;
    ///
    /// fn setup(ctx: &mut Ctx) {
    ///     let crab = ctx.gfx.load_texture("crab.png");
    ///     ctx.world.spawn((ponko::d2::Transform::default(), ponko::d2::Sprite::new(crab)));
    /// }
    ///
    /// fn quit_on_escape(ctx: &mut Ctx) {
    ///     if ctx.input.key_pressed(Key::Escape) {
    ///         ctx.quit();
    ///     }
    /// }
    ///
    /// Game::new("Crabs", 800, 600)
    ///     .setup(setup)
    ///     .system(quit_on_escape)
    ///     .run();
    /// ```
    ///
    /// # Smoke runs
    /// With the environment variable `PONKO_SMOKE=<ticks>` (a number above
    /// zero), `run` opens no window: it runs the setup and `ticks` ticks
    /// headless, frame systems included (as with
    /// [`headless_frames`](Self::headless_frames)), prints
    /// `ponko: smoke run passed: <ticks> ticks` to stderr and returns. This
    /// is how `ponko package` checks a packaged game starts, finds its
    /// assets and runs, on machines without a display or GPU. Not read in
    /// browsers.
    ///
    /// # Schema runs
    /// With `PONKO_COMPONENTS=<file>`, `run` opens no window either: it runs
    /// the setup headless, writes the components, resources and events the
    /// game reflects to `file` ([`Ctx::write_schema`]) and returns. This is
    /// what `ponko schema` and the editor do.
    ///
    /// # Bake runs
    /// With `PONKO_BAKE=levels/house.json`, `run` runs the setup headless,
    /// bakes the light of that level ([`Ctx::bake_level`]), writes it beside
    /// the level (`levels/house.lit`) and returns. This is what `ponko bake`
    /// does.
    ///
    /// # Panics
    /// If the operating system refuses to create the event loop or window,
    /// or no usable GPU is found, if the GPU is lost or runs out of memory
    /// while the game runs (after a
    /// [`WindowEvent::GpuLost`](crate::window::WindowEvent::GpuLost)), and
    /// always when the `window` feature is off (except in a smoke run).
    #[track_caller]
    pub fn run(self) {
        self.try_run().or_panic();
    }

    /// Runs with recoverable startup failures. Native builds return event-loop,
    /// window, surface, adapter and device initialization errors, plus errors
    /// from stored setup callbacks/plugins. Startup failures return directly
    /// without invoking the panic hook, including in `panic = "abort"` builds.
    /// A GPU lost while the game runs ends the run with an error of kind
    /// [`GpuLost`](crate::error::ErrorKind::GpuLost), after the game saw
    /// [`WindowEvent::GpuLost`](crate::window::WindowEvent::GpuLost) in its
    /// last frame. User panics are not recovered.
    ///
    /// In browsers, only event-loop construction errors can return here. Once
    /// submitted, winit transfers control to the browser using a JavaScript
    /// control-flow exception: this call does not return, even on normal exit.
    /// Window/GPU initialization and setup complete asynchronously. A failure
    /// stops startup and is logged to the browser console without invoking the
    /// panic hook. Use `ponko::web::on_startup` in Rust or `onPonkoStartup` in the
    /// generated JavaScript to receive the result.
    ///
    /// # Errors
    /// Event-loop, window, surface, adapter or device initialization fails
    /// (or the `window` feature is off and this is not a smoke run), a
    /// stored setup callback or plugin fails, or the GPU is lost or runs out
    /// of memory while the game runs.
    pub fn try_run(self) -> Result<(), crate::error::Error> {
        #[cfg(windows)]
        crate::logs::attach_console();
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(out) = std::env::var_os(ENV_COMPONENTS).filter(|v| !v.is_empty()) {
            return self.write_components(std::path::Path::new(&out));
        }
        #[cfg(all(feature = "3d", not(target_arch = "wasm32")))]
        if let Ok(level) = std::env::var(ENV_BAKE)
            && !level.is_empty()
        {
            return self.write_bake(&level);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(ticks) = smoke_ticks(std::env::var(ENV_SMOKE).ok().as_deref()) {
            let world = self.headless_frames(true).try_run_headless(ticks)?;
            ponko_base::say!(Info, "smoke run passed: {ticks} ticks, {} entities", world.len());
            return Ok(());
        }
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        if let Some(run) = crate::clips::asked()? {
            return self.play_clip_run(run);
        }
        #[cfg(all(feature = "window", not(target_arch = "wasm32")))]
        if offscreen_asked() {
            return self.try_run_headless(u64::MAX).map(drop);
        }
        #[cfg(all(feature = "window", not(target_arch = "wasm32")))]
        if let Some(by) = crate::played::asked(crate::shown::BY) {
            return window::shown::run(self, &by);
        }
        #[cfg(feature = "window")]
        {
            window::run(self)
        }
        #[cfg(not(feature = "window"))]
        {
            drop(self);
            Err(crate::error::Error::new(
                crate::error::ErrorKind::Unsupported,
                "Game::run needs a window, and this build has none (the `window` feature is off); use Game::run_headless",
            ))
        }
    }
}

/// `PONKO_BENCH=<frames>`: the run is a benchmark.
#[cfg(not(target_arch = "wasm32"))]
fn bench_asked() -> bool {
    std::env::var("PONKO_BENCH").is_ok_and(|v| v.trim().parse::<u64>().is_ok_and(|n| n > 0))
}

/// `PONKO_OFFSCREEN=1`: draw without a window ([`Game::draw_offscreen`]).
#[cfg(all(feature = "window", not(target_arch = "wasm32")))]
fn offscreen_asked() -> bool {
    std::env::var("PONKO_OFFSCREEN").is_ok_and(|v| !v.is_empty() && v != "0") || offscreen_rate().is_some()
}

/// `PONKO_OFFSCREEN_FPS=144`: [`Game::headless_frame_rate`] and offscreen drawing.
#[cfg(all(feature = "window", not(target_arch = "wasm32")))]
fn offscreen_rate() -> Option<f64> {
    let asked = std::env::var("PONKO_OFFSCREEN_FPS").ok().filter(|v| !v.is_empty())?;
    let fps = asked.parse().ok().filter(|fps| usable_frame_rate(*fps));
    if fps.is_none() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            ponko_base::say!(
                Warn,
                "PONKO_OFFSCREEN_FPS={asked:?} isn't a number of 4 or more; ignored"
            )
        });
    }
    fps
}

/// A frame counts for a quarter of a second at most (`MAX_FRAME_DT`).
fn usable_frame_rate(fps: f64) -> bool {
    fps.is_finite() && fps >= 4.0
}

/// `PONKO_COMPONENTS=<file>`: [`Game::run`] runs the setup headless, writes
/// what the game reflects there ([`Ctx::write_schema`]) and returns, so an
/// editor knows the game's own components.
#[cfg(not(target_arch = "wasm32"))]
const ENV_COMPONENTS: &str = "PONKO_COMPONENTS";

#[cfg(not(target_arch = "wasm32"))]
impl Game {
    /// The run of `PONKO_COMPONENTS`: setup only, no window. A setup that
    /// fails, as with a level that names a component that is gone, leaves
    /// the components that reflect themselves: nearly all of a game's.
    fn write_components(self, out: &std::path::Path) -> Result<(), crate::error::Error> {
        let mut written = Ok(());
        let run = ponko_base::panics::caught(|| self.try_run_headless_with(0, |ctx| written = ctx.write_schema(out)));
        if !matches!(run, Ok(Ok(_))) {
            ponko_base::say!(
                Warn,
                "the game's setup failed, so the schema misses what it registers itself (events, and \
                 components without a derive)"
            );
            Game::new("Schema", 1, 1).try_run_headless_with(0, |ctx| written = ctx.write_schema(out))?;
        }
        written?;
        ponko_base::say!(Info, "wrote the schema to {}", out.display());
        Ok(())
    }
}

/// `PONKO_BAKE=<level>`: [`Game::run`] bakes the light of that level
/// headless, writes it beside the level and returns.
#[cfg(all(feature = "3d", not(target_arch = "wasm32")))]
const ENV_BAKE: &str = "PONKO_BAKE";

#[cfg(all(feature = "3d", not(target_arch = "wasm32")))]
impl Game {
    fn write_bake(mut self, level: &str) -> Result<(), crate::error::Error> {
        // First of all: what the setup loads may be in the level too.
        let keep: SetupFn = Box::new(|ctx| {
            ctx.gfx.keep_bake_sources(true);
            Ok(None)
        });
        self.setups.insert(0, keep);
        let mut baked = Ok(());
        self.try_run_headless_with(0, |ctx| {
            baked = ctx.bake_level(level).and_then(|light| {
                let file = crate::look::bake_file(level);
                let bytes = light.to_bytes();
                crate::assets::write_asset(&file, &bytes)?;
                ponko_base::say!(
                    Info,
                    "baked the light of {level} in {:.1} s: {file}, {} KB",
                    light.stats().seconds,
                    bytes.len().div_ceil(1024)
                );
                if ctx.look_bake() != Some(file.as_str()) {
                    ponko_base::say!(Info, "to show it, the level's LevelLook says \"baked\": \"{file}\"");
                }
                Ok(())
            });
        })?;
        baked
    }
}

/// Leaves what the game reflects ([`Ctx::schema`]) in `project`'s
/// `target/ponko-schema.json`, where the Blender add-on looks for it, when it
/// isn't there yet or changed. A help for development: what goes wrong is
/// said and stops nothing.
#[cfg(all(feature = "3d", feature = "window", not(target_arch = "wasm32")))]
fn leave_schema(ctx: &Ctx, project: &std::path::Path) {
    let folder = project.join("target");
    let file = folder.join("ponko-schema.json");
    let schema = crate::scene::file_text(&ctx.schema());
    let write = || {
        if std::fs::read_to_string(&file).is_ok_and(|there| there == schema) {
            return Ok(());
        }
        if !folder.is_dir() {
            std::fs::create_dir(&folder)?;
            // A C++ game's version control may not leave out `target/`.
            std::fs::write(folder.join(".gitignore"), "*\n")?;
        }
        std::fs::write(&file, &schema)
    };
    if let Err(e) = write() {
        ponko_base::say!(Warn, "can't write {} for the Blender add-on: {e}", file.display());
    }
}

/// `PONKO_SMOKE=<ticks>`: [`Game::run`] runs that many ticks headless and returns.
#[cfg(not(target_arch = "wasm32"))]
const ENV_SMOKE: &str = "PONKO_SMOKE";

/// The ticks of a smoke run from the value of `PONKO_SMOKE`: a number above
/// zero, else no smoke run (unset, empty, `0`, or not a number, which is
/// also reported, so a typo doesn't open a window unnoticed).
#[cfg(not(target_arch = "wasm32"))]
fn smoke_ticks(value: Option<&str>) -> Option<u64> {
    let value = value?.trim();
    match value.parse::<u64>() {
        Ok(0) => None,
        Ok(ticks) => Some(ticks),
        Err(_) if value.is_empty() => None,
        Err(_) => {
            ponko_base::say!(Warn, "ignoring {ENV_SMOKE}={value:?}: it takes a number of ticks");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ponko_ecs::Component;

    #[cfg(all(feature = "3d", feature = "window", not(target_arch = "wasm32")))]
    #[test]
    fn a_run_leaves_its_schema_for_blender_when_it_changed() {
        use crate::reflect::WorldReflect;
        #[derive(serde::Serialize, serde::Deserialize, Component)]
        struct Lever;
        let project = std::env::temp_dir().join(format!("ponko-schema-{}", std::process::id()));
        std::fs::create_dir_all(&project).unwrap();
        let file = project.join("target/ponko-schema.json");
        let read = || std::fs::read_to_string(&file).unwrap();
        let mut ctx = ctx();
        leave_schema(&ctx, &project);
        assert!(read().contains("\"collider\"") && !read().contains("\"Lever\""));
        assert_eq!(
            std::fs::read_to_string(project.join("target/.gitignore")).unwrap(),
            "*\n"
        );
        let written = std::fs::metadata(&file).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        leave_schema(&ctx, &project);
        let again = std::fs::metadata(&file).unwrap().modified().unwrap();
        assert_eq!(written, again, "the same schema isn't written again");
        ctx.world.reflect::<Lever>();
        leave_schema(&ctx, &project);
        assert!(read().contains("\"Lever\""));
        std::fs::remove_dir_all(&project).unwrap();
    }

    #[cfg(feature = "3d")]
    #[test]
    fn the_main_views_models_keep_the_removals_they_have_not_read() {
        use crate::three::{Camera3D, Lighting, Mesh, Model, SERIAL, SkinFrame, Transform3D};
        SERIAL.set(Some(false));
        let mut ctx = ctx();
        ctx.gfx.assets3d.bounds = vec![(glam::Vec3::ZERO, 1.0)];
        let models: Vec<ponko_ecs::Entity> = (0..50)
            .map(|i| {
                let at = glam::Vec3::new(i as f32 - 25.0, 0.0, 0.0);
                ctx.world.spawn((Transform3D::at(at), Model::new(Mesh { id: 0 })))
            })
            .collect();
        let mut camera = Camera3D::new(Vec2::new(800.0, 600.0));
        camera.position = glam::Vec3::new(0.0, 10.0, 40.0);
        camera.look_at(glam::Vec3::ZERO);
        // What the window's frame does after the systems and the forgetting.
        let collect = |ctx: &mut Ctx| {
            let (skins, lighting) = (SkinFrame::default(), Lighting::default());
            let frame = &mut ctx.gfx.frame3d;
            frame.collect(&mut ctx.world, &ctx.gfx.assets3d, &skins, &camera, &lighting);
            (frame.visible, frame.model_stats().incremental)
        };
        let (seen, _) = collect(&mut ctx);
        assert_eq!(collect(&mut ctx), (seen, true), "the main view follows changes");
        // A system despawns a model in view, and has seen everything since.
        let mut system = System::new(|_: &mut Ctx| {});
        let mut frame = |ctx: &mut Ctx, despawn: Option<ponko_ecs::Entity>, asks: usize| {
            if let Some(e) = despawn {
                ctx.world.despawn(e);
            }
            system.changes_seen = ChangesSeen {
                world: ctx.world.id(),
                tick: ctx.world.advance_change_tick(),
            };
            for _ in 0..asks {
                forget_seen_removals(ctx, std::iter::once(&system));
            }
        };
        frame(&mut ctx, Some(models[25]), 1);
        assert!(
            !ctx.world.removed_since::<Model>(ponko_ecs::Tick::default()).is_empty(),
            "kept for the main view's models"
        );
        assert_eq!(collect(&mut ctx), (seen - 1, true), "which read it");
        // Negative control: a frame without collecting lets the logs go,
        // and the next collection looks at every model.
        frame(&mut ctx, Some(models[24]), 2);
        assert!(ctx.world.removed_since::<Model>(ponko_ecs::Tick::default()).is_empty());
        assert_eq!(collect(&mut ctx), (seen - 2, false));
        assert_eq!(collect(&mut ctx), (seen - 2, true));
        assert_eq!(ctx.gfx.frame3d.model_stats().mismatches, 0);
    }

    #[cfg(feature = "3d")]
    #[test]
    fn target_views_follow_changes_across_skipped_frames_and_collect_only_ones_are_not_drawn() {
        use crate::three::{Camera3D, Mesh, Model, SERIAL, SkinFrame, TargetCamera, Transform3D};
        SERIAL.set(Some(false));
        let mut ctx = ctx();
        ctx.gfx.assets3d.bounds = vec![(glam::Vec3::ZERO, 1.0)];
        let models: Vec<ponko_ecs::Entity> = (0..50)
            .map(|i| {
                let at = glam::Vec3::new(i as f32 - 25.0, 0.0, 0.0);
                ctx.world.spawn((Transform3D::at(at), Model::new(Mesh { id: 0 })))
            })
            .collect();
        let mut camera = Camera3D::new(Vec2::new(800.0, 600.0));
        camera.position = glam::Vec3::new(0.0, 10.0, 40.0);
        camera.look_at(glam::Vec3::ZERO);
        // No GPU: the target is a headless one.
        ctx.gfx.headless = true;
        let target = ctx.gfx.create_render_target(64, 64);
        // The frame's collection: the target camera drawn, collected only,
        // or not pushed; then its view's (visible, incremental) and whether
        // it is among the views drawn.
        let collect = |ctx: &mut Ctx, push: Option<bool>| {
            ctx.scene3d.passes.target_cameras.clear();
            if let Some(collect_only) = push {
                let mut view = TargetCamera::new(camera, target);
                view.collect_only = collect_only;
                ctx.scene3d.passes.target_cameras.push(view);
            }
            ctx.collect_views(&SkinFrame::default(), None);
            let frame3d = &ctx.gfx.frame3d;
            let drawn = frame3d.views.iter().any(|v| v.target == target.texture.id);
            let view = (frame3d.views.iter().chain(&frame3d.spare_views))
                .find(|v| v.target == target.texture.id)
                .expect("the target's view is kept");
            (view.frame.visible, view.frame.model_stats().incremental, drawn)
        };
        let mut system = System::new(|_: &mut Ctx| {});
        let mut frame = |ctx: &mut Ctx, despawn: Option<ponko_ecs::Entity>, asks: usize| {
            if let Some(e) = despawn {
                ctx.world.despawn(e);
            }
            system.changes_seen = ChangesSeen {
                world: ctx.world.id(),
                tick: ctx.world.advance_change_tick(),
            };
            for _ in 0..asks {
                forget_seen_removals(ctx, std::iter::once(&system));
            }
        };
        let (seen, first, drawn) = collect(&mut ctx, Some(false));
        assert!(seen > 0 && !first && drawn, "the first frame compares every model");
        frame(&mut ctx, None, 1);
        assert_eq!(
            collect(&mut ctx, Some(false)),
            (seen, true, true),
            "a target view follows changes"
        );
        // A model in view goes while the camera skips two frames (a cadence):
        // its view holds the removal logs back and reads them when it draws.
        frame(&mut ctx, Some(models[25]), 1);
        ctx.scene3d.passes.target_cameras.clear();
        ctx.collect_views(&SkinFrame::default(), None);
        frame(&mut ctx, None, 1);
        assert!(
            !ctx.world.removed_since::<Model>(ponko_ecs::Tick::default()).is_empty(),
            "kept for the target view"
        );
        assert_eq!(collect(&mut ctx, Some(false)), (seen - 1, true, true));
        // Collected only: kept up to date (another model goes), not drawn.
        frame(&mut ctx, Some(models[24]), 1);
        assert_eq!(collect(&mut ctx, Some(true)), (seen - 2, true, false));
        frame(&mut ctx, None, 1);
        assert_eq!(
            collect(&mut ctx, Some(false)),
            (seen - 2, true, true),
            "and draws from there"
        );
        // Negative control: a view not collected for longer than it holds
        // lets the logs go, and compares every model when it draws again.
        frame(&mut ctx, Some(models[23]), 20);
        assert!(ctx.world.removed_since::<Model>(ponko_ecs::Tick::default()).is_empty());
        assert_eq!(collect(&mut ctx, Some(false)), (seen - 3, false, true));
    }

    #[test]
    fn smoke_ticks_take_a_positive_number_only() {
        assert_eq!(smoke_ticks(Some("120")), Some(120));
        assert_eq!(smoke_ticks(Some(" 5 ")), Some(5));
        for off in [None, Some(""), Some("0"), Some("yes"), Some("-3")] {
            assert_eq!(smoke_ticks(off), None, "{off:?}");
        }
    }

    struct Log(Vec<String>);
    #[derive(Component)]
    struct Marker;

    fn ctx() -> Ctx {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(800.0, 600.0));
        ctx.world.insert_resource(Log(Vec::new()));
        ctx
    }

    fn log(ctx: &mut Ctx, s: &str) {
        let line = format!("{s} dt={:.4}", ctx.time.dt());
        ctx.world.resource_mut::<Log>().0.push(line);
    }

    fn sim_a(ctx: &mut Ctx) {
        log(ctx, "sim_a");
    }

    /// A game without the systems `Game::new` adds by itself.
    fn bare(game: Game) -> Game {
        game.remove(Systems::ANIMATE_SPRITES)
            .remove(Systems::DRAW_TILEMAPS)
            .remove(Systems::DRAW_SPRITES)
            .remove(Systems::DRAW_PARTICLES)
            .remove(Systems::UPDATE_ANIMATORS)
            .remove(Systems::UPDATE_PARTICLES)
            .remove(Systems::UPDATE_SKELETONS2D)
            .remove(Systems::UPDATE_CAMERA_RIGS)
            .remove(Systems::UPDATE_AUDIO2D)
            .remove(Systems::UPDATE_AUDIO3D)
            .remove(Systems::EXPIRE_LIFETIMES)
            .remove(Systems::PLAY_TWEENS)
            .remove(Systems::FOLLOW_ATTACHMENTS)
            .remove(Systems::STEP_NAVMESH3D)
            .remove(Systems::PLAY_SEQUENCES)
            .remove(Systems::PLAY_TIMELINES)
            .remove(Systems::PLAY_REAL_TIME_TWEENS)
            .remove(Systems::PLAY_REAL_TIME_TIMELINES)
            .remove(Systems::STEP_NAV2D)
            .remove(Systems::STEP_FOG)
            .remove(Systems::UPDATE_WATER)
            .remove(Systems::AIM_WATER_MIRRORS)
            .remove(Systems::FLOAT_BODIES)
    }
    fn frame_b(ctx: &mut Ctx) {
        log(ctx, "frame_b");
    }

    #[cfg(feature = "3d")]
    #[test]
    fn late_system_sees_automatic_animation_pose() {
        use crate::anim::AnimationClip;
        use crate::anim::AnimationGraph;
        use crate::anim::AnimationState;
        use crate::anim::Animator;
        use crate::anim::Motion;
        use crate::anim::Skeleton;
        use crate::anim::SkeletonJoint;
        let skeleton = Skeleton::new(vec![SkeletonJoint::new("root", None)]);
        let clip = AnimationClip::new("rest", &skeleton, vec![]);
        let animator = Animator::new(
            AnimationGraph::new(
                vec![],
                vec![AnimationState::new(Motion::Clip(clip))],
                vec![],
                crate::anim::StateId(0),
            )
            .expect("a valid graph"),
        );
        let mut ctx = ctx();
        let entity = ctx.world.spawn((skeleton, animator));
        // Keeps the built-in animator system; it has nothing to draw.
        let mut game = Game::new("t", 1, 1)
            .system(move |ctx: &mut Ctx| ctx.world.get_mut::<Skeleton>(entity).unwrap().pose[0].position.x = 7.0)
            .add(Phase::Animate, move |ctx: &mut Ctx| {
                // Before the built-in animators, although it was added after them.
                assert_eq!(ctx.world.get::<Skeleton>(entity).unwrap().pose[0].position.x, 7.0);
            })
            .add(Phase::Late, move |ctx: &mut Ctx| {
                let s = ctx.world.get_mut::<Skeleton>(entity).unwrap();
                assert_eq!(s.pose[0].position.x, 0.0);
                s.pose[0].position.x = 2.0;
            });
        game.run_systems(&mut ctx, 0);
        assert_eq!(ctx.world.get::<Skeleton>(entity).unwrap().pose[0].position.x, 2.0);
    }

    #[test]
    fn late_system_runs_after_frame_before_draw_and_is_timed() {
        fn late(ctx: &mut Ctx) {
            log(ctx, "late");
        }
        fn draw(ctx: &mut Ctx) {
            log(ctx, "draw");
        }
        let mut game = bare(Game::new("t", 1, 1)).system(frame_b);
        let late = game.add_system(Phase::Late, late);
        game.draw_systems.push(System::new(draw));
        let mut ctx = ctx();
        game.run_systems(&mut ctx, 0);
        assert_eq!(
            ctx.world.resource::<Log>().0,
            ["frame_b dt=0.0000", "late dt=0.0000", "draw dt=0.0000"]
        );
        assert_eq!(ctx.perf.system_timings().len(), 3);
        assert!(ctx.perf.system_timings()[1].name.ends_with("::late"));
        let game = game.remove(late);
        assert!(game.late_systems.is_empty());
    }

    #[test]
    fn ids_remove_from_every_phase_and_builtin_aliases_remove_all_instances() {
        let mut game = Game::new("ids", 1, 1);
        for phase in [
            Phase::Input,
            Phase::BeforePhysics,
            Phase::Physics,
            Phase::AfterPhysics,
            Phase::SimLast,
            Phase::Frame,
            Phase::Animate,
            Phase::Late,
            Phase::Draw,
        ] {
            let id = game.add_system(phase, |_: &mut Ctx| panic!("removed system ran"));
            game = game.remove(id);
            assert!(
                !game
                    .sim_systems
                    .iter()
                    .chain(&game.systems)
                    .chain(&game.late_systems)
                    .chain(&game.draw_systems)
                    .any(|s| s.key == id)
            );
        }
        game.add_system(Phase::Draw, draw_sprites);
        assert_eq!(game.system_count(Systems::DRAW_SPRITES), 2);
        game = game.remove(Systems::DRAW_SPRITES);
        assert_eq!(game.system_count(Systems::DRAW_SPRITES), 0);
        assert_eq!(game.system_count(Systems::ANIMATE_SPRITES), 1);
        assert_eq!(game.system_count(Systems::DRAW_TILEMAPS), 1);
        let game = game
            .spatial_grid(32.0)
            .remove(Systems::REBUILD_SPATIAL_GRID)
            .spatial_grid(64.0);
        assert_eq!(game.system_count(Systems::REBUILD_SPATIAL_GRID), 1);
    }

    #[test]
    fn explicit_phases_sort_without_changing_order_within_a_phase() {
        let mut game = bare(Game::new("t", 1, 1))
            .add(Phase::Draw, |ctx: &mut Ctx| log(ctx, "draw"))
            .add(Phase::Late, |ctx: &mut Ctx| log(ctx, "late"))
            .add(Phase::Animate, |ctx: &mut Ctx| log(ctx, "animate"))
            .add(Phase::Frame, |ctx: &mut Ctx| log(ctx, "frame1"))
            .system(|ctx: &mut Ctx| log(ctx, "frame2"))
            .add(Phase::SimLast, |ctx: &mut Ctx| log(ctx, "sim_last"))
            .add(Phase::AfterPhysics, |ctx: &mut Ctx| log(ctx, "after"))
            .add(Phase::Physics, |ctx: &mut Ctx| log(ctx, "physics"))
            .add(Phase::BeforePhysics, |ctx: &mut Ctx| log(ctx, "before"))
            .add(Phase::Input, |ctx: &mut Ctx| log(ctx, "input"));
        let mut ctx = ctx();
        game.run_systems(&mut ctx, 1);
        let names: Vec<_> = ctx
            .world
            .resource::<Log>()
            .0
            .iter()
            .map(|s| s.split(' ').next().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "input", "before", "physics", "after", "sim_last", "frame1", "frame2", "animate", "late", "draw"
            ]
        );
    }

    #[test]
    fn order_and_dt() {
        let mut game = Game::new("t", 1, 1)
            .sim_system(sim_a)
            .system(frame_b)
            .remove(Systems::DRAW_SPRITES);
        let mut ctx = ctx();
        game.run_systems(&mut ctx, 2);
        assert_eq!(
            ctx.world.resource::<Log>().0,
            ["sim_a dt=0.0167", "sim_a dt=0.0167", "frame_b dt=0.0000"]
        );
    }

    #[test]
    fn commands_apply_between_systems() {
        fn spawner(ctx: &mut Ctx) {
            ctx.commands.spawn((Marker,));
        }
        fn counter(ctx: &mut Ctx) {
            let n = ctx.world.query::<&Marker>().count();
            ctx.world.resource_mut::<Log>().0.push(n.to_string());
        }
        let mut game = Game::new("t", 1, 1).system(spawner).system(counter);
        let mut ctx = ctx();
        game.run_systems(&mut ctx, 0);
        game.run_systems(&mut ctx, 0);
        assert_eq!(ctx.world.resource::<Log>().0, ["1", "2"]);
    }

    #[test]
    fn remove_takes_user_ids_and_builtin_constants() {
        let mut game = Game::new("t", 1, 1);
        let user = game.add_system(Phase::AfterPhysics, sim_a);
        let game = game
            .remove(user)
            .remove(Systems::ANIMATE_SPRITES)
            .remove(Systems::DRAW_TILEMAPS)
            .remove(Systems::DRAW_SPRITES)
            .remove(Systems::DRAW_PARTICLES)
            .remove(Systems::PLAY_SEQUENCES)
            .remove(Systems::PLAY_TIMELINES)
            .remove(Systems::PLAY_TWEENS)
            .remove(Systems::FLOAT_BODIES)
            .remove(Systems::STEP_NAV2D)
            .remove(Systems::STEP_FOG)
            .remove(Systems::STEP_NAVMESH3D)
            .remove(Systems::FOLLOW_ATTACHMENTS)
            .remove(Systems::EXPIRE_LIFETIMES);
        assert!(game.sim_systems.is_empty());
        // Only what ends the phase is left in `Draw`.
        assert!(game.draw_systems.iter().all(|s| {
            [
                Systems::AIM_WATER_MIRRORS,
                Systems::UPDATE_AUDIO2D,
                Systems::UPDATE_AUDIO3D,
            ]
            .map(Some)
            .contains(&s.builtin)
        }));
    }

    #[test]
    fn removing_an_absent_system_does_nothing() {
        let mut game = Game::new("t", 1, 1);
        let before = game.sim_systems.len();
        let id = game.add_system(Phase::AfterPhysics, sim_a);
        let game = game.remove(id).remove(id);
        assert_eq!(game.sim_systems.len(), before);
        assert_eq!(game.system_count(id), 0);
    }

    #[test]
    fn a_builtin_added_by_its_old_root_name_is_the_same_system() {
        let game = Game::new("t", 1, 1)
            .remove(Systems::DRAW_SPRITES)
            .add(Phase::Draw, crate::systems::draw_sprites);
        assert_eq!(game.system_count(Systems::DRAW_SPRITES), 1);
        let listed = game
            .draw_systems
            .iter()
            .find(|s| s.builtin == Some(Systems::DRAW_SPRITES));
        assert_eq!(
            listed.unwrap().name,
            std::any::type_name_of_val(&crate::systems::draw_sprites)
        );
    }

    /// The built-in frame steps are systems: listed, timed and removable.
    #[cfg(feature = "3d")]
    #[test]
    fn animators_particles_and_positional_audio_are_listed_as_systems() {
        fn user_draw(ctx: &mut Ctx) {
            log(ctx, "draw");
        }
        fn late(ctx: &mut Ctx) {
            log(ctx, "late");
        }
        // Added after the built-ins: they still end their phase.
        let mut game = Game::new("t", 1, 1)
            .add(Phase::Late, late)
            .add(Phase::Animate, |ctx: &mut Ctx| log(ctx, "animate"))
            .add(Phase::Draw, user_draw);
        let mut ctx = ctx();
        game.run_systems(&mut ctx, 0);
        let listed: Vec<&str> = ctx
            .perf
            .system_timings()
            .iter()
            .map(|t| t.name.rsplit("::").next().unwrap())
            .collect();
        // User systems of a phase run before the built-ins that end it.
        let at = |name: &str| {
            listed
                .iter()
                .position(|n| *n == name)
                .unwrap_or_else(|| panic!("{name}: {listed:?}"))
        };
        let user_animate = listed.iter().position(|n| n.contains("closure")).unwrap();
        assert!(user_animate < at("play_real_time_tweens"));
        assert!(at("play_real_time_tweens") < at("update_animators"));
        assert!(at("update_animators") < at("update_skeletons2d"));
        assert!(at("update_skeletons2d") < at("update_particles"));
        assert!(at("update_particles") < at("update_camera_rigs"));
        assert!(at("update_camera_rigs") < at("late"), "{listed:?}");
        // Positional audio follows the late and the drawing systems.
        assert!(at("late") < at("update_water"), "{listed:?}");
        assert!(at("late") < at("update_audio3d"), "{listed:?}");
        assert!(at("draw_sprites") < at("update_audio3d"), "{listed:?}");
        assert!(at("user_draw") < at("update_audio3d"), "{listed:?}");
        assert_eq!(listed.last(), Some(&"update_audio3d"), "{listed:?}");
        let phases: Vec<_> = (game.systems.iter().chain(&game.late_systems))
            .map(|s| (s.stage, s.last))
            .collect();
        assert_eq!(
            phases,
            [
                (Phase::Animate, false),
                (Phase::Animate, true),
                (Phase::Animate, true),
                (Phase::Animate, true),
                (Phase::Animate, true),
                (Phase::Animate, true),
                (Phase::Animate, true),
                (Phase::Late, false),
                (Phase::Late, true),
            ]
        );
        let last_draw = game.draw_systems.last().unwrap();
        assert_eq!((last_draw.stage, last_draw.last), (Phase::Draw, true));
        assert_eq!(last_draw.builtin, Some(Systems::UPDATE_AUDIO3D));
        assert_eq!(
            ctx.world.resource::<Log>().0,
            ["animate dt=0.0000", "late dt=0.0000", "draw dt=0.0000"]
        );

        // Removed like any other system, and placed again where the game wants it.
        let game = game
            .remove(Systems::UPDATE_PARTICLES)
            .remove(Systems::UPDATE_AUDIO3D)
            .add(Phase::Late, crate::systems::update_audio3d);
        assert_eq!(game.system_count(Systems::UPDATE_PARTICLES), 0);
        assert_eq!(game.system_count(Systems::UPDATE_ANIMATORS), 1);
        assert_eq!(game.system_count(Systems::UPDATE_AUDIO3D), 1);
        let late: Vec<_> = game.late_systems.iter().map(|s| s.builtin).collect();
        assert_eq!(late, [None, Some(Systems::UPDATE_AUDIO3D), Some(Systems::UPDATE_WATER)]);
        assert_ne!(game.draw_systems.last().unwrap().builtin, Some(Systems::UPDATE_AUDIO3D));
    }

    #[test]
    fn pause_step_and_speed_shape_frame_timing() {
        let mut clock = Clock::new(60);
        let mut ctx = ctx();
        let frame = 1.0 / 60.0;
        ctx.time.pause();
        assert_eq!(frame_timing(&mut clock, &mut ctx, frame).fixed_steps, 0);
        ctx.time.step();
        ctx.time.step();
        assert_eq!(
            frame_timing(&mut clock, &mut ctx, frame).fixed_steps,
            2,
            "two single steps while paused"
        );
        assert_eq!(
            frame_timing(&mut clock, &mut ctx, frame).fixed_steps,
            0,
            "steps are used up"
        );
        ctx.time.resume();
        ctx.time.set_speed(4.0);
        let steps: u32 = (0..60)
            .map(|_| frame_timing(&mut clock, &mut ctx, frame).fixed_steps)
            .sum();
        assert!((239..=240).contains(&steps), "4x speed for one second, got {steps}");
    }

    #[test]
    fn a_long_request_for_ticks_runs_in_parts() {
        let mut game = Game::new("t", 1, 1).sim_system(|_: &mut Ctx| std::thread::sleep(Duration::from_millis(20)));
        let mut ctx = ctx();
        let mut clock = Clock::new(60);
        ctx.time.pause();
        ctx.time.step_by(10);
        let mut frame = |ctx: &mut Ctx, limit| {
            let timing = frame_timing(&mut clock, ctx, 1.0 / 60.0);
            ctx.begin_frame(timing);
            game.run_systems_within(ctx, timing.fixed_steps, limit);
            ctx.time.sim_tick()
        };
        let limit = crate::time::MAX_SIM_TIME_PER_FRAME;
        let first = frame(&mut ctx, limit);
        assert!((1..=3).contains(&first), "{first} ticks of 20 ms in one frame");
        assert_eq!(ctx.time.queued_steps(), 10 - first);
        let second = frame(&mut ctx, limit);
        assert!(second > first, "it goes on");
        // Without a limit, as in a benchmark, all at once.
        assert_eq!(frame(&mut ctx, Duration::MAX), 10);
        assert_eq!(ctx.time.queued_steps(), 0);
        assert_eq!(frame(&mut ctx, limit), 10);
    }

    #[test]
    fn records_system_timings() {
        fn slow(_: &mut Ctx) {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut game = bare(Game::new("t", 1, 1).sim_system(slow)).system(frame_b);
        let mut ctx = ctx();
        game.run_systems(&mut ctx, 3);
        let t = ctx.perf.system_timings();
        assert_eq!(t.len(), 2, "{t:?}");
        assert!(t[0].sim && !t[1].sim);
        assert!(t[0].name.ends_with("slow"), "{}", t[0].name);
        assert!(t[0].last_ms >= 6.0, "3 steps of 2 ms, got {}", t[0].last_ms);
        assert!(t[0].avg_ms > 0.0 && t[0].avg_ms < t[0].last_ms);
    }

    #[test]
    fn drawing_sees_positions_from_frame_systems() {
        fn move_right(ctx: &mut Ctx) {
            ctx.world
                .query::<&mut crate::d2::Transform>()
                .for_each(|t| t.position.x += 1.0);
        }
        let mut game = Game::new("t", 1, 1).system(move_right);
        let mut ctx = ctx();
        game.run_systems(&mut ctx, 0);
        let order: Vec<_> = ctx.perf.system_timings().iter().map(|t| t.name).collect();
        let at = |name: &str| order.iter().position(|n| n.ends_with(name)).unwrap();
        assert!(at("move_right") < at("draw_sprites"), "{order:?}");
    }

    #[test]
    fn draw_sprites_queues_world_sprites() {
        let mut game = Game::new("t", 1, 1);
        let mut ctx = ctx();
        let tex = crate::texture::Texture::new(0, 16, 16);
        for i in 0..10 {
            ctx.world.spawn((
                crate::d2::Transform::at(Vec2::splat(i as f32)),
                crate::d2::Sprite::new(tex),
            ));
        }
        ctx.world.spawn((crate::d2::Transform::default(),)); // no sprite: not drawn
        game.run_systems(&mut ctx, 0);
        assert_eq!(ctx.gfx.sprite_count(), 10);
    }
}

#[cfg(test)]
mod barrier_tests;
#[cfg(test)]
mod batch_tests;
#[cfg(test)]
mod input_edge_tests;
#[cfg(test)]
mod pause_tests;
#[cfg(test)]
mod phase_order_tests;
#[cfg(test)]
mod scenario_tests;
