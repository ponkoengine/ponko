//! [`Ctx`]: everything game code talks to each frame.
#![deny(missing_docs)]

use glam::Vec2;
use ponko_ecs::{Commands, Entity, World};

use crate::assets;
use crate::audio::Audio;
use crate::camera::{Rect, RenderLayers};
use crate::camera2d::{Camera2D, Seen2D, View2D};
use crate::color::Color;
use crate::ecs::{Sprite, Transform2D};
use crate::events::Events;
use crate::hot_reload::Asset;
use crate::input::Input;
use crate::later::Later;
use crate::render::batch::SpriteInstance;
use crate::render::batch::{FULL_UV, uv_region};
use crate::render::{FrameStatus, Renderer, Screenshot};
use crate::spatial::SpatialGrid;
use crate::stand_in::Missing;
use crate::text::Font;
use crate::texture::{Resized, Texture, inside};
use crate::time::{FrameTiming, Time};
use crate::ui::UiState;
use serde_json::Value;
use std::path::Path;

/// What every system gets: the world and the engine's services. Systems are
/// `fn(&mut Ctx)`.
///
/// `Ctx` is a set of public fields, one per area, so two areas can be used
/// at the same time: a sound plays while a `ctx.world` query is alive, UI
/// events are read while entities change.
///
/// | Field | What it is |
/// |---|---|
/// | [`world`](Self::world), [`commands`](Self::commands), [`later`](Self::later), [`events`](Self::events) | Entities, components and resources; changes to the world, and work for the whole game, once the system is done; messages between systems. |
/// | [`time`](Self::time) | [`Time`]: frame and simulation clocks, pause, speed. |
/// | [`input`](Self::input) | [`Input`]: keyboard, mouse, gamepads, named actions, typed text. |
/// | [`camera`](Self::camera), `scene3d` | Where the 2D world is looked at from; the 3D camera, light, sky and effects (feature `3d`). |
/// | [`gfx`](Self::gfx) | [`Graphics`](crate::gfx::Graphics): drawing, textures, fonts, screenshots and, with `3d`, everything on the GPU. |
/// | [`audio`](Self::audio) | [`Audio`](crate::audio::Audio): sounds, music, buses, the 3D listener. |
/// | [`ui`](Self::ui) | [`Ui`](crate::ui::Ui): the retained widget tree and the immediate debug widgets. |
/// | [`assets`](Self::assets) | [`Assets`](crate::assets::Assets): asset sources, data files, saving scenes and prefabs, hot reload. |
/// | `rewind` | [`Rewind`](crate::rewind::Rewind): the last seconds of the game, to go back to. |
/// | `clips` | [`Clips`](crate::clips::Clips): the last seconds as a GIF, and videos (feature `clips`). |
/// | [`perf`](Self::perf) | [`Perf`](crate::perf::Perf): timings, the HUD, traces, profiling reports. |
/// | [`settings`](Self::settings) | [`Settings`](crate::settings::Settings): the player's volume, language, text size, graphics and keys. |
/// | [`window`](Self::window) | [`WindowService`](crate::window::WindowService): title, size, fullscreen, the cursor. |
/// | [`storage`](Self::storage) | [`Storage`](crate::storage::Storage): the player's saves and settings, crash-safe, on the desktop and the web. |
#[cfg_attr(
    feature = "3d",
    doc = " | [`camera`](Self::camera), `scene3d` | What the renderer reads when the frame is drawn: the 2D camera, and with `3d` the [`SceneSettings`](crate::render::SceneSettings) (camera, lighting, sky, post-processing, levels of detail, GPU passes, quality). |"
)]
#[cfg_attr(
    not(feature = "3d"),
    doc = " | [`camera`](Self::camera), `scene3d` | What the renderer reads when the frame is drawn: the 2D camera, and with `3d` the `SceneSettings` (camera, lighting, sky, post-processing, levels of detail, GPU passes, quality). |"
)]
/// | [`spatial`](Self::spatial), `physics`, `physics3d`, [`net`](Self::net) | Neighbor queries, the physics worlds, [`Networking`](crate::net::Networking): lockstep, messages, snapshots. |
///
/// # Shortcuts
///
/// Four common calls are on `Ctx` itself: [`mouse_world`](Self::mouse_world)
/// (the mouse through the camera), [`window_size`](Self::window_size),
/// [`quit`](Self::quit) and [`random`](Self::random) (the seed and the running
/// system). Everything else is spelled on its service: `ctx.time.dt()`,
/// `ctx.input.key_pressed(key)`, `ctx.gfx.draw(texture, pos)`,
/// `ctx.audio.play(sound)`.
///
/// # Calls that span services
///
/// A method that needs several services at once can't live on one of them, so
/// it stays on `Ctx`:
/// - handles: [`free`](Self::free), [`is_live`](Self::is_live);
/// - scenes and prefabs (the world, textures and sounds together):
///   [`load_scene`](Self::load_scene),
///   [`save_scene`](Self::save_scene),
///   [`spawn_prefab`](Self::spawn_prefab),
///   [`save_prefab`](Self::save_prefab);
/// - ragdolls and skeleton debugging (the world with the 3D physics or the
///   drawing): `start_ragdoll`, `stop_ragdoll`, `draw_skeleton`;
/// - reports that look across services: [`live_counts`](Self::live_counts),
///   `asset_inventory`, `ecs_diagnostics`, `capabilities_json` and
///   [`control_addr`](Self::control_addr);
/// - save slots (the world, the player's storage and the assets):
///   [`save_world`](Self::save_world), [`load_world`](Self::load_world),
///   [`save_world_by_region`](Self::save_world_by_region).
///
/// Every other call is on its service: `ctx.input.mouse_down(..)`,
/// `ctx.gfx.create_mesh(..)`, `ctx.audio.play_at(..)`.
///
/// ```
/// use ponko::prelude::*;
/// fn spin(ctx: &mut Ctx) {
///     // `ctx.time` and `ctx.world` are separate fields: read the clock
///     // inside the query.
///     for t in ctx.world.query::<&mut ponko::d2::Transform>().iter() {
///         t.rotation += ctx.time.dt();
///     }
/// }
/// let mut world = Game::new("Spin", 800, 600)
///     .fixed_hz(10)
///     .sim_system(spin)
///     .run_headless_with(5, |ctx| {
///         ctx.world.spawn((ponko::d2::Transform::default(),));
///     });
/// let rotation = world.query::<&ponko::d2::Transform>().iter().next().unwrap().rotation;
/// assert!((rotation - 0.5).abs() < 1e-6);
/// ```
pub struct Ctx {
    #[cfg(all(feature = "bench-internals", feature = "window", not(target_arch = "wasm32")))]
    pub(crate) bench_minimize: Option<std::time::Duration>,
    /// All entities, components and resources.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// #[derive(Component)]
    /// struct Vel(Vec2);
    ///
    /// fn movement(ctx: &mut Ctx) {
    ///     let dt = ctx.time.dt();
    ///     ctx.world.query::<(&mut ponko::d2::Transform, &Vel)>().for_each(|(t, v)| {
    ///         t.position += v.0 * dt;
    ///     });
    /// }
    /// ```
    pub world: World,
    /// Changes to make once the current system finishes, for spawning or
    /// despawning while a query is running. Applied automatically after
    /// every system.
    ///
    /// When they apply (systems run one at a time, each with all of `Ctx`):
    ///
    /// - Right after the recording system returns, before the next system
    ///   starts. Every system is a barrier, within a [`Phase`](crate::game::Phase)
    ///   and across phases; the recording system itself never sees them.
    /// - In recorded order. A [`Commands::add`](ponko_ecs::Commands::add)
    ///   closure sees the commands before it; an `insert` after a `despawn`
    ///   of the same entity does nothing.
    /// - Commands from `setup` apply when it returns, before the first tick.
    /// - Engine steps are systems too: commands from
    ///   [`Phase::BeforePhysics`](crate::game::Phase::BeforePhysics) are in the
    ///   world when the physics step runs, and frame systems see the commands
    ///   of every tick in their frame.
    /// - A system skipped by its interval ([`IntoSystem::every`](crate::game::IntoSystem::every))
    ///   doesn't run, so it records nothing.
    ///
    /// [`spawn`](Commands::spawn) returns the new entity right away, so a
    /// later command of the same system can point at it; it is alive once
    /// the commands are applied. The id is reserved in `world`: if a system
    /// replaces `ctx.world` with another world, spawns it recorded before
    /// can't be applied (that panics), spawns recorded after the next apply
    /// go to the new world.
    ///
    /// Changes made directly through [`world`](Self::world) are immediate.
    /// C and C++ systems follow the same rules. The guide's "Systems and the
    /// frame" chapter has the full contract with events.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// #[derive(Component)]
    /// struct Health(i32);
    ///
    /// fn deaths(ctx: &mut Ctx) {
    ///     ctx.world.query::<(Entity, &Health)>().for_each(|(e, h)| {
    ///         if h.0 <= 0 {
    ///             ctx.commands.despawn(e);
    ///         }
    ///     });
    /// }
    /// ```
    pub commands: Commands,
    /// Work for all of `Ctx`, done once the current system finishes: play an
    /// effect, shake the camera or spawn a prefab from within a loop over
    /// entities or events. Right after the system's
    /// [`commands`](Self::commands), in the order asked for; see [`Later`].
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::d2::Transform;
    /// # #[derive(Component)]
    /// # struct Foe { health: f32 }
    /// # fn burn(ctx: &mut Ctx) {
    /// for (t, foe) in ctx.world.query::<(&Transform, &mut Foe)>().iter() {
    ///     foe.health -= 1.0;
    ///     ctx.later.shake_camera(0.3);
    /// }
    /// # }
    /// # Game::new("t", 1, 1).run_headless_with(0, burn);
    /// ```
    pub later: Later,
    /// Neighbor queries over every entity's [`d2::Transform`](crate::d2::Transform) position; filled
    /// at the start of each simulation tick once enabled with
    /// [`Game::spatial_grid`](crate::game::Game::spatial_grid) (empty otherwise).
    pub spatial: SpatialGrid,
    /// The physics world: ray casts, overlap queries, impulses, gravity.
    /// Simulated once enabled with [`Game::physics`](crate::game::Game::physics)
    /// (feature `physics`).
    #[cfg(feature = "physics")]
    pub physics: crate::d2::Physics,
    /// The 3D physics world: ray and shape casts, overlaps, impulses,
    /// collision meshes, gravity. Simulated once enabled with
    /// [`Game::physics3d`](crate::game::Game::physics3d) (feature `physics3d`).
    #[cfg(feature = "physics3d")]
    pub physics3d: crate::d3::Physics,
    /// The colliders models have by their settings.
    #[cfg(feature = "physics3d")]
    pub(crate) model_colliders: crate::physics3d_impl::of_models::ModelColliders,
    /// What keeps rain and snow off around each camera.
    #[cfg(feature = "physics3d")]
    pub(crate) roofs: Vec<crate::roofs::Roofs>,
    /// Networking: replication (`ctx.net.replication`), the lockstep session
    /// (`ctx.net.lockstep`), the message endpoint (`ctx.net.messages`), and
    /// where the connection is, whichever is used
    /// ([`ctx.net.status()`](crate::net::Networking::status)). Offline and
    /// empty unless the game was given a session with
    /// [`Game::replication`](crate::game::Game::replication),
    /// [`Game::lockstep`](crate::game::Game::lockstep) or
    /// [`Game::messages`](crate::game::Game::messages).
    pub net: crate::net::Networking,
    /// Messages between systems: [`Events::send`] and [`Events::read`].
    /// A separate field, so you can read events while changing the world.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// struct Scored(u32);
    /// struct Score(u32);
    ///
    /// fn count_score(ctx: &mut Ctx) {
    ///     for s in ctx.events.read::<Scored>() {
    ///         ctx.world.resource_mut::<Score>().0 += s.0;
    ///     }
    /// }
    /// ```
    pub events: Events,
    /// Lists for the loops over [`touches`](Self::touches).
    #[cfg(any(feature = "physics", feature = "physics3d"))]
    pub(crate) spare_touches: crate::collision::SpareTouches,
    /// Particle pools for `play_effect`, and lists for its systems.
    pub(crate) effects: crate::particles::Effects,
    /// Lists and prompts of what can be used (`interact`).
    pub(crate) interact: crate::interact::Interact,
    /// Who goes along a path, kept for its room.
    pub(crate) followers: Vec<ponko_ecs::Entity>,
    /// List for the entities whose `Lifetime` ends in a tick.
    pub(crate) spare_expired: Vec<ponko_ecs::Entity>,
    /// Steps that follow each other: cutscenes, boss phases, tutorials. See
    /// [`Sequence`](crate::sequence::Sequence).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, boss: Entity) {
    /// let roar = Sequence::new().sound("roar.ogg").wait(1.0).signal("fight");
    /// ctx.sequences.play("boss", &roar);
    /// # }
    /// ```
    pub sequences: crate::sequence::Sequences,
    /// Whether the player is there, for `Game::pause_when_away`.
    pub(crate) away: crate::away::Away,
    /// List for the entities with tweens and those with timelines.
    pub(crate) spare_tweening: Vec<ponko_ecs::Entity>,
    /// Seed for `random()`.
    pub(crate) seed: u64,
    /// What the running system's random numbers go by (`System::stream`).
    pub(crate) random_stream: u64,
    /// The device the game is played as (`crate::device`).
    pub(crate) played_as: Option<crate::device::PlayedAs>,
    /// No window or GPU (`Game::run_headless`): textures are size-only handles.
    pub(crate) headless: bool,
    /// A headless run whose frames come at a rate of their own
    /// (`Game::headless_frame_rate`), not one per tick.
    pub(crate) own_frame_rate: bool,
    /// Crash reports for this run, when they are on (`Game::crash_reports`).
    pub(crate) crash: Option<crate::crash::Running>,
    /// Going back in time: `ctx.rewind.keep_seconds(10.0)`, then
    /// `ctx.rewind.back(2)` or `ctx.rewind.to(tick)`.
    pub rewind: crate::rewind::Rewind,
    /// Clips of the game: the last seconds as a GIF, and videos.
    #[cfg(feature = "clips")]
    pub clips: crate::clips::Clips,
    /// The player's problem reports, when they are on (`Game::problem_reports`).
    pub(crate) problems: Option<Box<crate::problem_reports::Running>>,
    /// What level objects become, by class (`Game::level_class`).
    pub(crate) level_classes: crate::tilemap::classes::LevelClasses,
    /// The maps of the entities that name one.
    pub(crate) placed_maps: crate::tilemap::PlacedMaps,
    /// The pictures tilesets are shown with now.
    pub(crate) tileset_pictures: crate::tilemap::TilesetPictures,
    #[cfg(feature = "3d")]
    pub(crate) block_maps: crate::blocks::BlockMaps,
    /// What [`on_exit`](Self::on_exit) runs when the game leaves a state.
    pub(crate) exit_works: crate::state::ExitWorks,
    /// The fade or wipe between two screens that runs.
    pub(crate) wipes: crate::wipe::Wipes,
    /// The shake that is laid over the cameras until the next frame.
    pub(crate) shaken: Option<crate::camera::shake::Shaken>,
    /// The timeline that has the camera, and what it is laid over.
    pub(crate) shot: Option<crate::timeline::ShotNow>,
    pub(crate) laid: Option<crate::timeline::Laid>,
    /// The screens of [`Game::state_screen`](crate::game::Game::state_screen) that are up.
    pub(crate) screens_up: crate::state::ScreensUp,
    /// Where the control endpoint listens, if it's on.
    pub(crate) control_addr: Option<std::net::SocketAddr>,
    /// The control methods the game and its plugins added, and the
    /// plugins' names, from the builder.
    pub(crate) extensions: crate::control::GameExtensions,
    pub(crate) console_overlay: crate::console::Overlay,
    /// Where gamepads come from (`Game::gamepad_backend`, or gilrs in a
    /// window; the browser's gamepads on the web), polled in `begin_frame`.
    pub(crate) gamepad_driver: crate::input::backend::GamepadDriver,
    /// `true` while the game's setup (and plugins' setups) run.
    in_setup: bool,
    /// Scene loads so far, so tools holding entity ids (the inspector's
    /// selection) can tell the world was replaced.
    pub(crate) scene_loads: u64,
    /// The levels that have just begun, for `Game::on_level`.
    pub(crate) beginnings: crate::level_began::Beginnings,
    /// The scene file the world was last loaded from or saved to (by
    /// `load_scene`, the editor or the control endpoint), where the editor
    /// saves back to.
    pub(crate) scene_file: Option<String>,
    /// The level files the world has the entities of, for hot reload.
    pub(crate) open_levels: Vec<crate::scene::OpenLevel>,
    /// What was there right after that scene was loaded, in order: what else
    /// there is, the game made. For tools, and empty in shipped games.
    pub(crate) loaded: Vec<ponko_ecs::Entity>,
    /// What a tool asked of the window.
    pub(crate) live: crate::control::live::Live,
    /// The reflected resources right after that scene was loaded.
    pub(crate) scene_resources: serde_json::Map<String, serde_json::Value>,
    /// From `Game::from_project`.
    pub(crate) project: Option<Box<crate::project::RunningProject>>,
    /// From `Game::project_settings`.
    pub(crate) own_settings: Option<crate::game::OwnSettings>,
    /// The look of the level that is on the screen.
    pub(crate) look: crate::look::show::ShownLook,
    /// The editor's undo and redo history and Play snapshot, shared by the
    /// inspector and the control endpoint's `editor.*` methods so a person
    /// and an agent edit the same world the same way. Empty (no cost) until
    /// something edits.
    pub(crate) editor: crate::editor::Editor,
    /// Keyboard, mouse, gamepads and named actions: see [`Input`].
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// if ctx.input.mouse_pressed(MouseButton::Left) { /* ... */ }
    /// # }
    /// ```
    pub input: Input,
    /// What is under the mouse in the world, what was clicked and what was
    /// dragged: see [`pointer`](crate::pointer).
    pub pointer: crate::pointer::Pointer,
    /// The frame and simulation clocks: see [`Time`].
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let seconds = ctx.time.elapsed();
    /// ctx.time.set_speed(2.0);
    /// # }
    /// ```
    pub time: Time,
    window_size: Vec2,
    /// Window requests and observed OS state; inert in headless runs.
    pub window: crate::window::WindowService,
    quit_requested: bool,
    /// Which part of the world the window shows. Move it, zoom it, or make
    /// it follow something; see [`d2::Camera`](crate::d2::Camera).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.camera.zoom = 2.0;
    /// ctx.camera.look_at(vec2(1000.0, 1000.0));
    /// # }
    /// ```
    pub camera: crate::d2::Camera,
    /// More 2D cameras, each drawing the world into its part of the window
    /// after the main [`camera`](Self::camera), in order: split screen, a
    /// minimap, a picture in picture. Empty by default (it then costs
    /// nothing); see [`d2::View`](crate::d2::View). The engine keeps their
    /// cameras' sizes up to date, as the main one's.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.camera.rect = ponko::camera::Viewport::split(2, 0);
    /// let mut p2 = ctx.camera;
    /// p2.rect = ponko::camera::Viewport::split(2, 1);
    /// ctx.views2d.push(d2::View::new(p2));
    /// # }
    /// ```
    pub views2d: Vec<crate::d2::View>,
    /// How the 3D world is drawn (feature `3d`): the camera, lighting, sky
    /// and fog, post-processing, levels of detail, the game's own GPU passes,
    /// graphics quality presets and automatic quality. See
    /// [`SceneSettings`](crate::render::SceneSettings).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.scene3d.camera.position = vec3(0.0, 5.0, 10.0);
    /// ctx.scene3d.camera.look_at(Vec3::ZERO);
    /// ctx.scene3d.lighting.sun_intensity = 1.0; // overcast
    /// ctx.scene3d.set_quality(ponko::render::GraphicsQuality::High);
    /// # }
    /// ```
    #[cfg(feature = "3d")]
    pub scene3d: crate::render::SceneSettings,
    /// Engine-side UI scratch: the spare tree, typed text, world panels.
    pub(crate) ui_state: UiState,
    /// The screen's UI: the retained widget tree and its screen stack
    /// (processed before the frame's systems), who has the pointer and the
    /// keyboard, and the immediate widgets (`ctx.ui.immediate`). See
    /// [`Ui`](crate::ui::Ui).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// let root = ctx.ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
    /// ctx.ui.push_modeless(root);
    /// # }
    /// ```
    pub ui: crate::ui::Ui,
    /// Drawing and everything on the GPU: sprites, text, shapes, textures,
    /// fonts, and with the `3d` feature meshes, materials, shaders and the
    /// rest. See [`Graphics`](crate::gfx::Graphics).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, crab: Texture) {
    /// ctx.gfx.draw_circle(vec2(100.0, 100.0), 20.0, Color::WHITE);
    /// ctx.gfx.draw(crab, vec2(400.0, 300.0));
    /// # }
    /// ```
    pub gfx: crate::gfx::Graphics,
    /// Asset files: where they are read from, data files, saving scenes and
    /// prefabs, and what hot reload changed. See [`Assets`](crate::assets::Assets).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # #[derive(serde::Deserialize)]
    /// # struct Rules { speed: f32 }
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.assets.load_resource::<Rules>(&mut ctx.world, "rules.json");
    /// # }
    /// ```
    pub assets: crate::assets::Assets,
    /// Sounds, playing handles, buses and the listener: see
    /// [`Audio`](crate::audio::Audio).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let hit = ctx.audio.load_sound("hit.ogg");
    /// ctx.audio.play(hit);
    /// # }
    /// ```
    pub audio: Audio,
    /// Where the time goes: system timings, frame and render statistics,
    /// GPU passes, the HUD, traces and the report. See [`Perf`](crate::perf::Perf).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.perf.set_hud(true);
    /// let draw_calls = ctx.perf.render_stats().draw_calls;
    /// # }
    /// ```
    pub perf: crate::perf::Perf,
    /// Debug drawing: lines, shapes and text labels in the 2D world, the 3D
    /// world or on the screen, for a moment or for some seconds, and the
    /// engine's own views (colliders, navmesh, bounds, lights, hierarchy).
    /// On in debug builds, off in release builds unless
    /// [`Game::debug_draw`](crate::game::Game::debug_draw) says otherwise.
    /// See [`DebugDraw`](crate::debug::DebugDraw).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, from: Vec3, hit: Vec3) {
    /// ctx.debug.line(from, hit, Color::RED);
    /// ctx.debug.sphere(hit, 0.2, Color::RED).seconds(2.0);
    /// ctx.debug.show(ponko::debug::DebugView::Colliders, true);
    /// # }
    /// ```
    pub debug: crate::debug::DebugDraw,
    /// Registered developer commands and variables.
    pub console: crate::console::Console,
    /// The player's own files (saves, settings) in the per-user data folder,
    /// or the browser's storage on the web, with crash-safe writes. Needs an
    /// app id ([`Game::app_id`](crate::game::Game::app_id)). See
    /// [`Storage`](crate::storage::Storage).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.storage.write("settings.json", br#"{"volume":0.5}"#).expect("saved");
    /// ctx.save_world("slot1").expect("saved");
    /// # }
    /// ```
    pub storage: crate::storage::Storage,
    /// What the player chose: volume, language, text size, window, graphics
    /// and keys, kept from one start to the next with
    /// [`Game::player_settings`](crate::game::Game::player_settings).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.settings.set_volume("music", 0.6);
    /// ctx.settings.set_language("hr");
    /// # }
    /// ```
    pub settings: crate::settings::Settings,
    pub(crate) captions: crate::captions::Captions,
    /// The options page, while it is open.
    pub(crate) options: Option<Box<crate::options::Open>>,
}

/// # The game, its window and its chance
impl Ctx {
    /// [`Ctx::new`] on the heap, for the game loops: a `Ctx` is tens of
    /// kilobytes, and a debug build copies it from frame to frame while it
    /// is moved. Out of line, so its frame isn't added to the caller's.
    #[inline(never)]
    pub(crate) fn boxed(fixed_dt: f64, window_size: Vec2) -> Box<Self> {
        Box::new(Self::new(fixed_dt, window_size))
    }

    /// A world with the engine's components reflected, and the game's that
    /// derive serde's traits. Out of line: the
    /// registrations' temporaries stay out of [`Ctx::new`]'s frame.
    #[inline(never)]
    fn engine_world() -> World {
        let mut world = World::new();
        crate::reflect::WorldReflect::reflect::<crate::d2::Transform>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::attach::Attached>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::scene::PrefabParts>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::level_memory::BelongsToLevel>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::scene::SceneRoot>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::net::Shared>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::hierarchy::Children>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::hierarchy::EntityName>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::hierarchy::PrefabInstance>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::smooth::SmoothMotion>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::time::RealTime>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::tween::Tweens>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::timeline::Timelines>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::timeline::PlayingTimelines>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::timeline::CameraShot>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::moving_platform::MovingPlatform>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::path::Path>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::path::PathFollower>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::hierarchy::Hidden>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::hierarchy::Disabled>(&mut world);
        #[cfg(feature = "3d")]
        crate::reflect::WorldReflect::reflect::<crate::d3::Transform>(&mut world);
        #[cfg(feature = "3d")]
        crate::reflect::reflect_model(&mut world);
        #[cfg(feature = "3d")]
        crate::reflect::reflect_water(&mut world);
        #[cfg(feature = "3d")]
        {
            crate::reflect::WorldReflect::reflect::<crate::d3::PointLight>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::d3::SpotLight>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::d3::Decal>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::render::ReceivesDecals>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::render::LodHysteresis>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::render::LodFadeTime>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::render::ShadowOnly>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::render::Unbaked>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::anim::SkinOf>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::anim::AttachToJoint>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::attach::Attached3D>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::three::HeldItem>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::three::held_item::HeldLayers>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::three::TerrainFile>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::three::ScatterFile>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::three::Grass>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::three::PushesGrass>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::blocks::BlockMap>(&mut world);
            crate::reflect::WorldReflect::reflect_resource::<crate::roads::RoadNetwork>(&mut world);
        }
        #[cfg(feature = "3d")]
        {
            world.on_add::<crate::anim::CharacterAnimator>(crate::three::character::dress);
            crate::reflect::reflect_character(&mut world);
        }
        #[cfg(feature = "physics3d")]
        world.on_remove::<crate::d3::Ragdoll>(crate::physics3d_impl::ragdoll_leaving);
        crate::reflect::WorldReflect::reflect::<RenderLayers>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::camera::CameraTarget>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::d2::CameraArea>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::storage::SaveRegion>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::tilemap::FromLevel>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::interact::Usable>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::interact::Uses>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::bag::Bag>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::audio::SoundRoom>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::pointer::Clickable>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::pointer::Draggable>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::timers::Lifetime>(&mut world);
        crate::reflect::reflect_sprite(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::sprite_slice::SpriteSlice>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::backdrop::Backdrop>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::sprite_mask::SpriteMask>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::sprite_mask::MaskedBy>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::tilemap::Parallax>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::tilemap::TileMapFile>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::light2d::PointLight2D>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::light2d::SpotLight2D>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::light2d::DirectionalLight2D>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::light2d::Occluder2D>(&mut world);
        crate::reflect::reflect_particle_emitter2d(&mut world);
        #[cfg(feature = "3d")]
        crate::reflect::reflect_particle_emitter3d(&mut world);
        crate::reflect::reflect_animation(&mut world);
        world.on_add::<crate::sheet::SpriteAnimator>(crate::sheet::dress);
        crate::reflect::reflect_sprite_material(&mut world);
        crate::reflect::WorldReflect::reflect_resource::<crate::look::LevelLook>(&mut world);
        crate::reflect::WorldReflect::reflect_resource::<crate::day::DayClock>(&mut world);
        world.snapshot_resource::<crate::day::DayClock>();
        crate::reflect::WorldReflect::reflect_resource::<crate::tilemap::TilesetPictures>(&mut world);
        world.snapshot_resource::<crate::tilemap::TilesetPictures>();
        #[cfg(feature = "3d")]
        {
            use crate::camera::rigs3d::{FirstPersonCamera, OrbitCamera, ThirdPersonCamera};
            crate::reflect::WorldReflect::reflect_resource::<OrbitCamera>(&mut world);
            crate::reflect::WorldReflect::reflect_resource::<FirstPersonCamera>(&mut world);
            crate::reflect::WorldReflect::reflect_resource::<ThirdPersonCamera>(&mut world);
        }
        crate::reflect::WorldReflect::reflect::<crate::fog::Sight>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::fog::Team>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::fog::HiddenInFog>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::fog::RememberedInFog>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::fog::Remembered>(&mut world);
        crate::reflect::WorldReflect::reflect_resource::<crate::fog::FogOfWar>(&mut world);
        world.snapshot_resource::<crate::fog::FogOfWar>();
        crate::reflect::reflect_skeleton2d(&mut world);
        crate::reflect::reflect_audio_source2d(&mut world);
        crate::reflect::reflect_text2d(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::d2::NavAgent>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::d2::NavLink>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::ai::Brain>(&mut world);
        crate::reflect::WorldReflect::reflect::<crate::ai::Blackboard>(&mut world);
        #[cfg(feature = "3d")]
        {
            crate::reflect::reflect_audio_source3d(&mut world);
            crate::reflect::reflect_text3d(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::d3::ReflectionProbe>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::d3::ReflectionRefresh>(&mut world);
        }
        #[cfg(feature = "navmesh")]
        {
            crate::reflect::WorldReflect::reflect::<crate::d3::NavAgent>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::d3::NavObstacle>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::d3::NavLink>(&mut world);
            crate::reflect::WorldReflect::reflect::<crate::nav::NavArea>(&mut world);
            crate::nav3d::keep_in_snapshots(&mut world);
        }
        #[cfg(feature = "physics")]
        crate::physics::reflect(&mut world);
        #[cfg(feature = "physics3d")]
        crate::physics3d_impl::reflect(&mut world);
        crate::reflect::reflect_derived(&mut world);
        world.snapshot_resource::<crate::timers::TimerClock>();
        crate::hierarchy::keep_in_snapshots(&mut world);
        #[cfg(feature = "3d")]
        world.snapshot_resource::<crate::three::GroundVersions>();
        world
    }

    /// `fixed_dt` in seconds, as f64 so `sim_time()` stays exact over long runs.
    pub(crate) fn new(fixed_dt: f64, window_size: Vec2) -> Self {
        // Every service that loads files shares these two.
        let asset_sources = assets::SharedSources::default();
        let watcher = crate::hot_reload::SharedWatcher::default();
        let world = Self::engine_world();
        // The file names behind sprites and models: the world saves by them,
        // the graphics service fills them in as files load.
        let gfx = crate::gfx::Graphics::new(
            asset_sources.clone(),
            watcher.clone(),
            world.resource::<crate::reflect::TextureNames>().clone(),
            world.resource::<crate::reflect::SpriteMaterialNames>().clone(),
            world.resource::<crate::import::ClipFiles>().clone(),
            world.resource::<crate::reflect::FontNames>().clone(),
            #[cfg(feature = "3d")]
            (
                world.resource::<crate::reflect::MeshNames>().clone(),
                world.resource::<crate::reflect::MaterialNames>().clone(),
            ),
        );
        #[allow(unused_mut, clippy::let_and_return)]
        let mut ctx = Self {
            #[cfg(all(feature = "bench-internals", feature = "window", not(target_arch = "wasm32")))]
            bench_minimize: None,
            audio: Audio {
                imports: gfx.imports.clone(),
                asset_sources: asset_sources.clone(),
                watcher: watcher.clone(),
                names: world.resource::<crate::reflect::SoundNames>().clone(),
                ..Default::default()
            },
            gfx,
            assets: crate::assets::Assets {
                asset_sources,
                watcher,
                ..Default::default()
            },
            commands: world.commands(),
            later: Later::default(),
            world,
            spatial: SpatialGrid::default(),
            #[cfg(feature = "physics")]
            physics: crate::d2::Physics::default(),
            #[cfg(feature = "physics3d")]
            physics3d: crate::d3::Physics::default(),
            #[cfg(feature = "physics3d")]
            model_colliders: Default::default(),
            #[cfg(feature = "physics3d")]
            roofs: Vec::new(),
            net: crate::net::Networking::default(),
            events: Events::default(),
            #[cfg(any(feature = "physics", feature = "physics3d"))]
            spare_touches: Default::default(),
            effects: Default::default(),
            interact: Default::default(),
            followers: Vec::new(),
            spare_expired: Vec::new(),
            sequences: Default::default(),
            away: Default::default(),
            spare_tweening: Vec::new(),
            seed: crate::random::DEFAULT_SEED,
            random_stream: 0,
            played_as: None,
            headless: false,
            own_frame_rate: false,
            crash: None,
            rewind: Default::default(),
            #[cfg(feature = "clips")]
            clips: Default::default(),
            problems: None,
            level_classes: Default::default(),
            placed_maps: Default::default(),
            tileset_pictures: Default::default(),
            #[cfg(feature = "3d")]
            block_maps: Default::default(),
            exit_works: Default::default(),
            wipes: Default::default(),
            shaken: None,
            shot: None,
            laid: None,
            screens_up: Default::default(),
            control_addr: None,
            extensions: crate::control::GameExtensions::default(),
            console: crate::console::Console::default(),
            console_overlay: crate::console::Overlay::default(),
            in_setup: false,
            scene_loads: 0,
            beginnings: crate::level_began::Beginnings::default(),
            scene_file: None,
            open_levels: Vec::new(),
            loaded: Vec::new(),
            live: Default::default(),
            scene_resources: serde_json::Map::new(),
            project: None,
            own_settings: None,
            look: Default::default(),
            editor: crate::editor::Editor::default(),
            input: Input::new(),
            pointer: Default::default(),
            gamepad_driver: Default::default(),
            time: Time::new(fixed_dt),
            window_size,
            window: crate::window::WindowService::default(),
            quit_requested: false,
            camera: Camera2D::new(window_size),
            views2d: Vec::new(),
            #[cfg(feature = "3d")]
            scene3d: crate::render::SceneSettings::new(window_size),
            ui_state: UiState::default(),
            ui: crate::ui::Ui::default(),
            perf: crate::perf::Perf::new(),
            debug: crate::debug::DebugDraw::default(),
            storage: crate::storage::Storage::default(),
            settings: Default::default(),
            captions: Default::default(),
            options: None,
        };
        ctx.gfx.ui_files.lend(&mut ctx.ui);
        ctx.window.set_logical_size(window_size);
        // On-screen controls are placed for the window from the start.
        ctx.input.touch.view = (Rect::new(0.0, 0.0, window_size.x, window_size.y), 1.0);
        #[cfg(feature = "3d")]
        ctx.sync_audio_camera();
        ctx
    }

    /// Which frames' GPU passes are timed: every `n`th, 0 for none (see
    /// [`Perf::gpu_timing_every`](crate::perf::Perf::gpu_timing_every)).
    pub(crate) fn gpu_timing_every(&self) -> u32 {
        #[cfg(feature = "3d")]
        let autotune = self.scene3d.autotune.policy.is_some() || self.times_auto_quality();
        #[cfg(not(feature = "3d"))]
        let autotune = false;
        self.perf.gpu_timing_every(autotune)
    }

    /// Engine side, at the end of a frame: once the GPU is lost, sends the
    /// game its [`GpuLost`](crate::window::WindowEvent::GpuLost) event, which
    /// the next frame's systems see.
    pub(crate) fn notice_gpu_loss(&mut self) {
        if self.gfx.gpu_lost.is_none()
            && let Some(message) = self.gfx.renderer.as_ref().and_then(Renderer::gpu_lost)
        {
            self.gfx.gpu_lost = Some(message.clone());
            self.events.send(crate::window::WindowEvent::GpuLost(message));
        }
    }

    /// Engine side, after a frame's systems: the error the run ends with if
    /// the GPU is lost and these systems have been told.
    pub(crate) fn gpu_loss_error(&self) -> Option<crate::error::Error> {
        let why = self.gfx.gpu_lost.as_deref()?;
        Some(crate::error::Error::new(crate::error::ErrorKind::GpuLost, why))
    }

    /// Whether frames are drawn: in a window, or without one
    /// ([`Game::draw_offscreen`](crate::game::Game::draw_offscreen)).
    pub(crate) fn draws_frames(&self) -> bool {
        !self.headless || self.gfx.renderer.is_some()
    }

    /// Engine side: draw everything queued this frame, then reset the queue.
    pub(crate) fn render_frame(&mut self) -> FrameStatus {
        let fog = crate::fog::show(self);
        let status = crate::fog::without_hidden(self, Self::render_seen_frame);
        if fog {
            crate::fog::shown(self);
        }
        status
    }

    fn render_seen_frame(&mut self) -> FrameStatus {
        crate::crash::note_frame(self);
        crate::problem_reports::follow(self);
        crate::interact::show_prompts(self);
        crate::ui::follow_world(self, false);
        self.draw_retained_ui();
        self.cover_the_rest();
        self.draw_wipe();
        let capture = !self.gfx.screenshots.is_empty() || self.problems.as_ref().is_some_and(|p| p.wants_picture());
        #[cfg(feature = "window")]
        if let Some(renderer) = self.gfx.renderer.as_mut() {
            renderer.want_picture(self.storage.picture_wanted());
        }
        #[cfg(feature = "3d")]
        self.follow_auto_quality();
        #[cfg(feature = "3d")]
        if self.scene3d.autotune.policy.is_some() || self.gfx.autotune.is_some() {
            let sample = self.gfx.renderer.as_ref().and_then(Renderer::quality_sample);
            self.update_quality_autotune(sample, capture);
        }
        let every = self.gpu_timing_every();
        if let Some(renderer) = self.gfx.renderer.as_mut() {
            renderer.set_gpu_timing_every(every);
            #[cfg(all(feature = "3d", feature = "window"))]
            renderer.follow_window_render_scale(|backing| self.window.render_scale_cap(backing));
        }
        self.follow_msaa();
        #[cfg(feature = "3d")]
        self.draw_ui_panels();
        self.follow_window_size();
        self.collect_cameras2d();
        self.flush_debug_draw();
        #[cfg(feature = "3d")]
        {
            // Spawned or moved since the frame began: drawn in place.
            crate::three::follow_terrain_files(self);
            crate::three::follow_scatters(self);
            crate::three::draw_terrain_files(self);
            crate::three::grass::draw(self);
            crate::three::draw_scatters(self);
            #[cfg(feature = "3d")]
            crate::blocks::follow(self);
            self.prepare_3d();
        }
        if self.gfx.renderer.is_some() {
            self.collect_lights2d();
        }
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        crate::clips::before_drawing(self);
        #[cfg(feature = "3d")]
        let panels = self.ui_state.panels.frame_draws();
        #[cfg(not(feature = "3d"))]
        let panels: &mut [crate::render::batch::PanelDraw] = &mut [];
        let status = match self.gfx.renderer.as_mut() {
            Some(renderer) => renderer.render(
                &mut self.gfx.draw_list,
                &mut self.gfx.ui_list,
                panels,
                self.gfx.clear_color,
                self.camera.view_proj(),
                crate::render::screen_projection(self.window_size),
                capture,
                &self.gfx.lights2d,
                &self.gfx.cameras2d,
                (&self.gfx.post2d, self.time.elapsed() as f32),
                &self.gfx.masks,
            ),
            None => FrameStatus::Skipped,
        };
        // After the frame's passes, drawn or not: what this frame's reads
        // asked for (`Graphics::read_gpu_buffer`).
        #[cfg(feature = "3d")]
        self.gfx.submit_readbacks();
        #[cfg(feature = "3d")]
        // A frame that wasn't drawn hands its probe captures to the next one.
        self.gfx
            .assets3d
            .probes
            .settle(!matches!(status, FrameStatus::Occluded | FrameStatus::Skipped));
        #[cfg(feature = "3d")]
        self.gfx
            .settle_icons(!matches!(status, FrameStatus::Occluded | FrameStatus::Skipped));
        self.perf.last_render_stats = self.gfx.renderer.as_ref().map(Renderer::stats).unwrap_or_default();
        self.perf.last_render_detail = self.gfx.renderer.as_ref().map(Renderer::detail);
        #[cfg(all(feature = "3d", feature = "window"))]
        if status.drew()
            && let Some(renderer) = &mut self.gfx.renderer
        {
            renderer.log_window_render_sizes(
                self.window.render_monitor_native_size(),
                self.window.settings().cap_3d_to_native_pixels,
            );
        }
        if self.gfx.renderer.is_some() && status.drew() {
            self.perf.push_render_frame(self.time.frame());
        }
        if let Some(renderer) = &self.gfx.renderer {
            self.perf.gpu_passes.clear();
            self.perf.gpu_passes.extend_from_slice(renderer.gpu_passes());
            self.perf.gpu_passes_not_timed.clear();
            self.perf
                .gpu_passes_not_timed
                .extend_from_slice(renderer.gpu_passes_not_timed());
            (self.perf.gpu_passes_over_limit, self.perf.gpu_pass_limit) = renderer.gpu_pass_room();
            self.perf.gpu_untimed = renderer.gpu_untimed();
            self.perf.display_wait_ms = renderer.display_wait_ms();
        }
        self.gfx.draw_list.clear();
        self.gfx.ui_list.clear();
        self.gfx.masks.clear();
        #[cfg(feature = "window")]
        self.follow_picture(false);
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        crate::clips::after_drawing(self);
        if let Some(shot) = self.gfx.renderer.as_mut().and_then(Renderer::take_screenshot) {
            if let Some(problems) = &mut self.problems {
                problems.picture(&shot);
            }
            for req in self.gfx.screenshots.drain(..) {
                let result = match req.claimed {
                    Some(claimed) => save_claimed_png(claimed, &shot, req.max_size),
                    None => save_png(&req.path, &shot, req.max_size),
                };
                match req.reply {
                    Some(reply) => {
                        let _ = reply.send(result);
                    }
                    None => {
                        if let Err(e) = result {
                            ponko_base::say!(Warn, "{e}");
                        }
                    }
                }
            }
        }
        status
    }

    /// Hands the picture of a save from the GPU to the storage, once it is
    /// there; with `wait`, waits for it.
    #[cfg(feature = "window")]
    fn follow_picture(&mut self, wait: bool) {
        let Some(renderer) = self.gfx.renderer.as_mut() else {
            return;
        };
        if renderer.picture_recorded() {
            self.storage.picture_taken();
        }
        if let Some(shot) = renderer.take_picture(wait) {
            self.storage.keep_picture(shot);
        }
    }

    /// What must be on the disk before the program may end: the player's
    /// settings, the saves on their way, and the picture of one made in the last
    /// frame.
    pub(crate) fn before_leaving(&mut self) {
        self.save_settings();
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        crate::clips::before_leaving(self);
        #[cfg(feature = "window")]
        if self.gfx.renderer.is_some() && self.gpu_loss_error().is_none() {
            // "Save and quit": the frame that ends the game isn't drawn.
            if self.storage.picture_wanted() {
                self.render_frame();
            }
            self.follow_picture(true);
        }
        self.storage.finish_saves();
    }

    /// The version that saves get, for the list of slots.
    pub(crate) fn follow_save_version(&mut self) {
        self.storage.game_version = crate::reflect::game_version(&self.world).unwrap_or(0);
    }

    // ------------------------------------------------- engine steps of a frame
    //
    // The windowed loop (`window.rs`, then `Game::run_systems`) runs these
    // before the game's systems, in this order; the headless loop runs only
    // `frame_prepare_services`, because a headless run has ticks and no frames
    // to draw or hear. The other engine steps of a frame (animators,
    // particles, positional audio) are systems in `crate::systems`, pinned at
    // the end of their phase. ARCHITECTURE.md lists who owns each service.

    /// Engine side, start of a frame, after `begin_frame` (and, windowed, the
    /// gamepad poll; headless runs have none) and before any system:
    /// reloads changed asset files, runs the asset group step, then the
    /// streaming and residency step, and moves mixer snapshot fades along. Windowed and headless loops both run it.
    pub(crate) fn frame_prepare_services(&mut self, now: web_time::Instant) {
        self.follow_window_size();
        self.follow_save_version();
        self.reload_changed_assets(now);
        self.pump_asset_groups();
        self.pump_streaming();
        crate::problem_reports::open_wanted(self);
        #[cfg(all(feature = "clips", not(target_arch = "wasm32")))]
        crate::clips::begin_frame(self);
        self.hold_sounds();
        self.audio.advance_mixer(self.time.frame_dt());
        for ended in self.audio.backend.ended.drain(..) {
            self.events.send(ended);
        }
        crate::tilemap::follow_maps(self);
        crate::tilemap::follow_pictures(self);
        // Tiles for entities naming a terrain file, wherever they came from.
        #[cfg(feature = "3d")]
        {
            crate::three::follow_terrain_files(self);
            crate::three::follow_scatters(self);
        }
    }

    /// The 3D frame takes the sample count in `scene3d.post.msaa`, when the
    /// GPU can (see `Renderer::follow_msaa`), the anisotropic filtering there and
    /// the vsync the game set (in setup, before the window had a renderer). Runs after each setup callback,
    /// so a count set there applies before a later one builds 3D state and
    /// before the first frame, and at every frame.
    pub(crate) fn follow_msaa(&mut self) {
        #[cfg(all(feature = "3d", feature = "window"))]
        if let Some(renderer) = self.gfx.renderer.as_mut() {
            renderer.follow_msaa(self.scene3d.post.msaa);
            renderer.follow_anisotropy(self.scene3d.post.anisotropy_level() as u16);
        }
        #[cfg(feature = "window")]
        if let Some(renderer) = self.gfx.renderer.as_mut() {
            renderer.set_vsync(self.gfx.vsync, self.gfx.adaptive_vsync);
            renderer.set_present_rate(self.gfx.frame_limit);
        }
    }

    /// The 3D camera's view takes the window's size again, also after the
    /// game replaced `scene3d` (its `Default` has a 1×1 view).
    fn follow_window_size(&mut self) {
        self.place_cameras();
    }

    /// This frame's 2D lights and shadows, for every 2D camera's view:
    /// split screen lights each half.
    pub(crate) fn collect_lights2d(&mut self) {
        let dark = crate::day::dark(&self.world);
        let lights = &mut self.gfx.lights2d;
        let views =
            std::iter::once(self.camera.visible_rect()).chain(self.views2d.iter().map(|v| v.camera.visible_rect()));
        lights.frame.collect(
            &mut self.world,
            views,
            lights.ambient,
            dark,
            crate::light2d::map_shadows,
        );
    }

    /// This frame's 2D cameras for the renderer: none while the main camera
    /// alone draws the whole window on every layer (the frame is drawn as
    /// it always was), else the main one and every view.
    fn collect_cameras2d(&mut self) {
        let cameras = &mut self.gfx.cameras2d;
        cameras.clear();
        if self.views2d.is_empty() && self.camera.window_part().is_full() && self.camera.layers == RenderLayers::ALL {
            return;
        }
        cameras.push(self.camera.frame(None));
        cameras.extend(self.views2d.iter().map(|v| v.camera.frame(v.clear)));
    }

    /// Bars over what isn't the picture of a game that has them: over the world
    /// and under the UI.
    fn cover_the_rest(&mut self) {
        let (Some(color), Some(picture)) = (self.camera.bars, self.camera.picture()) else {
            return;
        };
        let (window, white) = (self.window_size, self.gfx.white_texture().id);
        let (min, max) = (picture.min, picture.max);
        let list = &mut self.gfx.ui_list;
        list.set_clip(None);
        for bar in [
            Rect::new(0.0, 0.0, window.x, min.y),
            Rect::new(0.0, max.y, window.x, window.y - max.y),
            Rect::new(0.0, min.y, min.x, max.y - min.y),
            Rect::new(max.x, min.y, window.x - max.x, max.y - min.y),
        ] {
            if bar.size().min_element() > 0.0 {
                let quad = crate::render::batch::SpriteInstance::new(
                    bar.min.into(),
                    bar.size().into(),
                    [0.0; 2],
                    0.0,
                    color.to_rgba8(),
                );
                list.push(white, f32::MIN, quad);
            }
        }
    }

    /// The 2D camera `index` (0 is the main one), and what to push sprites
    /// for it alone with ([`DrawList::set_views`]). A camera without others
    /// isn't told apart: its sprites are for every view.
    ///
    /// [`DrawList::set_views`]: crate::render::batch::DrawList::set_views
    pub(crate) fn view2d(&self, index: usize) -> Option<(u32, crate::camera2d::Camera2D)> {
        use crate::render::batch::{ALL_VIEWS, view_bit};
        match index {
            0 if self.views2d.is_empty() => Some((ALL_VIEWS, self.camera)),
            0 => Some((view_bit(0), self.camera)),
            _ => self.views2d.get(index - 1).map(|v| (view_bit(index), v.camera)),
        }
    }

    /// Tells every camera the window's size (each takes its part of it
    /// from its `rect`): the main 2D and 3D cameras, the 2D views' and the
    /// 3D views'. At the start of every frame and when the window changes
    /// size, so views added with a camera made elsewhere know it too.
    pub(crate) fn place_cameras(&mut self) {
        let window = self.window_size;
        let density = self.gfx.scale_factor;
        self.camera.place(window, density);
        for view in &mut self.views2d {
            view.camera.bars = self.camera.bars;
            view.camera.place(window, density);
        }
        #[cfg(feature = "3d")]
        {
            self.scene3d.camera.place(window);
            for view in &mut self.scene3d.views {
                view.camera.place(window);
            }
        }
    }

    /// Engine side, before the frame's first simulation tick or frame
    /// system: the retained UI processes this frame's input, so systems see
    /// its focus, events and screen changes. Frames only: headless runs
    /// never update the UI.
    #[inline]
    pub(crate) fn frame_begin_services(&mut self) {
        crate::camera::shake::take_off(self);
        crate::timeline::take_off(self);
        self.update_retained_ui();
        self.follow_menus();
        // What a system feeds from now on reaches the UI between systems.
        self.input.mark_ui_seen();
        self.update_touch_controls();
        self.check_device(self.time.frame_dt());
        // After the UI, which goes first.
        self.update_pointer();
    }

    /// Sounds stop with the game's pause. A headless run has no pause: its
    /// ticks go on.
    fn hold_sounds(&mut self) {
        let paused = self.time.paused_by_state() || (self.time.is_paused() && !self.headless);
        let world = &mut self.world;
        self.audio.follow_pause(paused, || {
            #[cfg(feature = "3d")]
            return world
                .query::<(&crate::d3::AudioSource, &crate::time::RealTime)>()
                .iter()
                .filter_map(|(source, _)| source.playing())
                .collect();
            #[cfg(not(feature = "3d"))]
            {
                let _ = world;
                Vec::new()
            }
        });
    }

    /// Engine side: the mouse is free while something on the screen is there
    /// for it.
    pub(crate) fn follow_menus(&mut self) {
        self.input.set_menu_open(self.ui.has_menu());
    }

    /// Engine side: start a new frame with fresh timing.
    pub(crate) fn begin_frame(&mut self, timing: FrameTiming) {
        crate::crash::carried_on(self);
        self.time.begin_frame(timing);
        self.poll_gamepads(timing.seconds as f32);
        self.input.begin_frame(self.time.elapsed());
        self.wipe_begin_frame();
        self.input.set_steps(self.time.frame_dt(), self.time.fixed_dt());
        // Each camera's part of the window, for this frame's conversions
        // (headless frames too).
        self.place_cameras();
        self.follow_hours();
        self.fade_look(self.time.game_dt());
        #[cfg(feature = "3d")]
        self.follow_bake();
        self.events.begin_frame(self.time.frame(), self.time.sim_tick());
        self.gfx.frame = self.time.frame();
        #[cfg(feature = "3d")]
        self.gfx.collect_readbacks();
        // Path batches' clocks: the frame's systems read their instances
        // where this frame draws them.
        #[cfg(feature = "3d")]
        self.gfx.advance_instance_paths(f64::from(self.time.game_dt()));
        self.gfx.asset_ledger.now = self.time.frame();
        self.audio.ledger.now = self.time.frame();
        self.audio.forget_started();
        self.gfx.begin_text_frame();
        self.ui.immediate.begin_frame();
        self.debug.begin_frame(self.time.elapsed());
        #[cfg(feature = "3d")]
        self.unlink_freed_gpu_buffers();
        // What a tool or the host of a game loaded between the frames.
        self.get_levels_ready();
    }

    pub(crate) fn set_scale_factor(&mut self, scale: f32) {
        self.gfx.scale_factor = scale.max(0.25);
    }

    pub(crate) fn set_window_size(&mut self, size: Vec2) {
        self.window_size = size;
        self.window.set_logical_size(size);
        self.place_cameras();
    }

    /// Whether [`quit`](Self::quit) was called: the game ends after this
    /// frame (a headless run, before its next tick). For a test that a
    /// system asked to quit, read it in a system after that one.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let world = Game::new("t", 1, 1)
    ///     .sim_system(|ctx: &mut Ctx| {
    ///         if ctx.time.sim_tick() == 3 {
    ///             ctx.quit();
    ///         }
    ///     })
    ///     .sim_system(|ctx: &mut Ctx| {
    ///         let quit = ctx.quit_requested();
    ///         ctx.world.resource_mut::<Vec<bool>>().push(quit);
    ///     })
    ///     .run_headless_with(10, |ctx| ctx.world.insert_resource(Vec::<bool>::new()));
    /// assert_eq!(*world.resource::<Vec<bool>>(), [false, false, false, true], "and no tick after it");
    /// ```
    #[must_use]
    pub fn quit_requested(&self) -> bool {
        self.quit_requested
    }

    /// A snapshot of the ECS for tools and tests: every archetype with its
    /// components, entity count and storage bytes; every component type
    /// with its size and how many entities have it; and every system in run
    /// order with its [`Phase`](crate::game::Phase), interval, last timings and
    /// declared access. Its `schedule` explains the order: the stages the
    /// systems run in, why each stage starts where it does, why a system
    /// runs alone, and which declared systems must stay in order (see
    /// [`diagnostics`](crate::diagnostics)).
    ///
    /// Built only when called, so it costs nothing in a game that never
    /// asks (the game itself only counts how each batch of the parallel
    /// scheduler was run). It allocates and works out the schedule plan,
    /// so don't call it every frame. The control endpoint serves it as
    /// `ecs.diagnostics`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// #[derive(Component)]
    /// struct Pos(f32);
    /// fn report(ctx: &mut Ctx) {
    ///     let d = ctx.ecs_diagnostics();
    ///     assert_eq!(d.entities, 2);
    ///     let me = d.systems.iter().find(|s| s.name.ends_with("report")).unwrap();
    ///     assert_eq!(me.phase, "AfterPhysics");
    ///     println!("{}", serde_json::to_string_pretty(&d).unwrap());
    /// }
    /// Game::new("t", 1, 1).sim_system(report).run_headless_with(1, |ctx| {
    ///     ctx.world.spawn_batch([(Pos(0.0),), (Pos(1.0),)]);
    /// });
    /// ```
    pub fn ecs_diagnostics(&self) -> crate::diagnostics::EcsDiagnostics {
        crate::diagnostics::snapshot(self)
    }

    /// The address of this game's control endpoint, or `None` if it's off.
    /// Tools find it in the instance registry; this is for tests and logs.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let mut addr = None;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| addr = ctx.control_addr());
    /// assert_eq!(addr, None); // off unless enabled
    /// ```
    pub fn control_addr(&self) -> Option<std::net::SocketAddr> {
        self.control_addr
    }

    /// What this running game can do, as JSON text: the control endpoint's
    /// `capabilities` answer (engine version, headless or windowed, compiled
    /// features, subsystems with why one is off, which control methods it
    /// accepts with why not, and the reflected components and resources with
    /// their schemas). Reading it changes nothing. Tools ask the endpoint;
    /// this is for tests, logs and native code.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let report: serde_json::Value = serde_json::from_str(&ctx.capabilities_json()).unwrap();
    ///     assert_eq!(report["mode"], "headless");
    /// });
    /// ```
    pub fn capabilities_json(&self) -> String {
        crate::control::capabilities_json(self)
    }

    /// Engine side: speed to feed the clock this frame (0 while paused).
    pub(crate) fn effective_sim_speed(&self) -> f64 {
        self.time.effective_sim_speed()
    }

    /// Engine side: uses up one requested single step; `false` if none was pending.
    pub(crate) fn take_one_step(&mut self) -> bool {
        self.time.take_one_step()
    }

    pub(crate) fn take_pending_steps(&mut self) -> u32 {
        self.time.take_pending_steps()
    }

    /// Puts the simulation clock at `tick`, for every service that counts
    /// ticks.
    pub(crate) fn set_sim_tick(&mut self, tick: u64) {
        self.time.set_sim_tick(tick);
        self.time.set_held_ticks(crate::timers::held_ticks(&self.world));
        self.events.set_tick(tick);
        // Residency tells ticks apart by this (it is also set before each
        // system), so loads between ticks see the new one.
        self.gfx.sim_tick = tick;
        self.storage.beside.sim_tick = Some(tick);
    }

    /// The clock goes on from a loaded save's `tick`. What the game was
    /// doing meanwhile goes on too: unread events keep their age, and an
    /// input scenario or a recording its place. A session keeps its clock.
    pub(crate) fn resume_sim_tick(&mut self, tick: u64) {
        if self.net.replication.is_active() || self.net.rollback.is_some() || self.net.advancing {
            return;
        }
        let now = self.time.sim_tick();
        self.events.clock_moved(now, tick);
        self.input.clock_moved(now, tick);
        self.set_sim_tick(tick);
    }

    pub(crate) fn advance_tick(&mut self) {
        self.time.advance_tick();
        crate::timers::tick_ran(&mut self.world);
        // Without a window a paused game's ticks come here, too.
        let stands = self.timers_held() || self.headless && self.time.paused_by_state();
        if !stands {
            crate::day::tick_ran(&mut self.world, f64::from(self.time.fixed_dt()));
        }
        self.set_sim_tick(self.time.sim_tick());
        self.debug.end_tick();
        self.audio.forget_started();
    }

    pub(crate) fn set_sim_steps(&mut self, steps: u32) {
        self.time.set_sim_steps(steps);
    }

    /// Tick `tick`'s systems have run: what input comes now is the next one's.
    pub(crate) fn end_tick_input(&mut self, tick: u64) {
        self.input.recording_tick_ends(tick);
        if self.input.end_paused_tick() {
            return;
        }
        self.input.end_tick();
        self.pointer.end_tick();
    }

    pub(crate) fn set_in_sim(&mut self, in_sim: bool) {
        self.time.set_in_sim(in_sim);
        self.debug.set_in_sim(in_sim);
        let reader = match in_sim {
            false => crate::input::since::Reader::Frame,
            true if self.net.is_resimulating() => crate::input::since::Reader::Again,
            true => crate::input::since::Reader::Tick,
        };
        self.input.set_reader(reader);
        self.pointer.set_reader(reader);
    }

    /// Random numbers for this system and tick: `ctx.random().of(entity)`
    /// for an entity's own stream (safe in `par_for_each`), or
    /// `.stream(n)` for anything else. A simulation run twice with the same
    /// [seed](crate::game::Game::seed) gives the same results.
    ///
    /// A system's numbers go by its name, so systems added before it or after
    /// it don't change them. Systems of one name, such as the closures of one
    /// function, are told apart by their order:
    /// [`named`](crate::game::IntoSystem::named) gives each its own.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// #[derive(Component)]
    /// struct Pos(f32);
    ///
    /// fn jitter(ctx: &mut Ctx) {
    ///     let random = ctx.random();
    ///     ctx.world.query::<(Entity, &mut Pos)>().par_for_each(|(e, p)| p.0 += random.of(e).range(-1.0, 1.0));
    /// }
    ///
    /// let run = || {
    ///     let mut w = Game::new("t", 1, 1).sim_system(jitter).run_headless_with(100, |ctx| {
    ///         ctx.world.spawn_batch((0..1000).map(|_| (Pos(0.0),)));
    ///     });
    ///     w.query::<&Pos>().iter().map(|p| p.0).sum::<f32>()
    /// };
    /// assert_eq!(run(), run()); // same seed, same result
    /// ```
    pub fn random(&self) -> crate::random::Random {
        crate::random::Random::new(self.seed, self.time.sim_tick(), self.random_stream)
    }

    /// Whether a simulation system is running now.
    pub(crate) fn in_sim(&self) -> bool {
        self.time.in_sim()
    }

    pub(crate) fn set_in_setup(&mut self, in_setup: bool) {
        if self.in_setup && !in_setup {
            // Setup may still have renamed one (`reflect_as`).
            crate::reflect::report_clashes(&self.world);
        }
        self.in_setup = in_setup;
    }

    /// Whether the game's setup is running now (before the first tick).
    pub(crate) fn in_setup(&self) -> bool {
        self.in_setup
    }

    /// Engine side: what the system that just ran left to be done after it.
    pub(crate) fn apply_commands(&mut self) {
        self.apply_world_commands();
        self.get_levels_ready();
        if !self.later.is_empty() {
            crate::later::work_off(self);
            self.perf.entities = self.world.len();
        }
    }

    /// Applies the recorded commands.
    pub(crate) fn apply_world_commands(&mut self) {
        if self.commands.is_empty() {
            // A system may have replaced the world: spawn into the new one.
            self.commands.bind(&self.world);
        } else {
            self.world.apply(&mut self.commands);
        }
        self.perf.entities = self.world.len();
    }

    /// Notes what the 2D cameras see now: the drawing systems leave out what
    /// is outside all of it.
    pub(crate) fn note_seen2d(&mut self) {
        // A view the game added this frame doesn't know the window yet.
        self.place_cameras();
        let cameras = std::iter::once(&self.camera).chain(self.views2d.iter().map(|v| &v.camera));
        self.gfx.seen2d.note(cameras);
    }

    /// The layers of sprites without any of their own: the default one, or
    /// what the game left set ([`Graphics::set_layers`]).
    fn plain_layers(&self) -> u32 {
        self.gfx.draw_list.layers() | RenderLayers::DEFAULT.0
    }

    /// Queues every `(Transform2D, Sprite)` entity that a camera sees.
    pub(crate) fn draw_world_sprites(&mut self) {
        self.follow_masks();
        self.note_seen2d();
        let seen = (&self.gfx.seen2d, self.plain_layers());
        let (draw_list, resized) = (&mut self.gfx.draw_list, &self.gfx.resized);
        // Plain sprites first, on the same path as before blend modes and
        // materials existed; then the (usually few) sprites with either.
        let mut query = self
            .world
            .query::<(Entity, &Transform2D, &Sprite)>()
            .filter::<PlainSprite>();
        let n = query.count();
        // The order in memory changes as others despawn, as the spatial grid
        // sorts and as components come and go; what covers what doesn't.
        draw_list.start_group();
        let first = draw_list.len();
        if n < SPRITES_PARALLEL_MIN {
            query.for_each(|(e, t, s)| {
                if let Some(sprite) = seen_instance(resized, seen, t, s) {
                    draw_list.push(s.texture.id, s.z, sprite);
                    draw_list.one_each(&[e]);
                }
            });
        } else {
            query.entity_runs(|run| draw_list.one_each(run));
            // SAFETY: `par_for_each_indexed` visits each of the query's `n`
            // entities exactly once, with indices `0..n`.
            unsafe {
                draw_list.extend(n, |slots| {
                    query.par_for_each_indexed(|i, (_, t, s)| match seen_instance(resized, seen, t, s) {
                        Some(sprite) => slots.write(i, s.texture.id, s.z, sprite),
                        None => slots.leave_out(i),
                    });
                });
            }
        }
        drop(query);
        self.stand_with_roots::<PlainSprite>(first);
        self.draw_styled_sprites();
        self.draw_layered_sprites();
        self.draw_parallax_sprites();
        self.draw_sliced_sprites();
        self.gfx.draw_list.end_group();
        crate::skeleton2d::draw_skeletons(self);
    }

    /// Has those of the sprites that `F` finds, pushed from `first` on, that
    /// hang from another entity stand where that one stands: at depths sorted
    /// by y, a hat goes with its head.
    fn stand_with_roots<F: ponko_ecs::QueryFilter>(&mut self, first: usize) {
        use crate::hierarchy::WorldHierarchy as _;
        if !self.gfx.draw_list.sorts_any_y() {
            return;
        }
        let seen = (&self.gfx.seen2d, self.plain_layers());
        let (world, resized) = (&self.world, &self.gfx.resized);
        let list = &mut self.gfx.draw_list;
        let mut at = first;
        let sprites = world.query_ref::<(Entity, &Transform2D, &Sprite)>().filter::<F>();
        sprites.for_each(|(e, t, s)| {
            if seen_instance(resized, seen, t, s).is_none() {
                return;
            }
            if world.parent(e).is_some() {
                list.stand_at(at, 1, stands_at(world, resized, e));
            }
            at += 1;
        });
    }

    /// The sprites with [`RenderLayers`](crate::camera::RenderLayers), each
    /// on its layers; most games have none, so it stays out of line.
    #[inline(never)]
    fn draw_layered_sprites(&mut self) {
        use crate::sprite_material::{BlendMode, SpriteMaterial, style_key};
        let (draw_list, resized, seen) = (&mut self.gfx.draw_list, &self.gfx.resized, &self.gfx.seen2d);
        let mut layered = self
            .world
            .query::<(
                Entity,
                &Transform2D,
                &Sprite,
                &RenderLayers,
                Option<&BlendMode>,
                Option<&SpriteMaterial>,
            )>()
            .filter::<(
                ponko_ecs::Without<crate::tilemap::Parallax>,
                OneQuad,
                ponko_ecs::Without<crate::sprite_mask::Masked>,
                ponko_ecs::Without<crate::sprite_mask::SpriteMask>,
                ponko_ecs::Without<crate::hierarchy::Hidden>,
            )>();
        if layered.count() == 0 {
            return;
        }
        let before = draw_list.layers();
        draw_list.start_tags();
        layered.for_each(|(e, t, s, l, b, m)| {
            let placed = placed(resized, t, s);
            if !seen.sees_sprite(l.0, t.position, placed.size, placed.pivot) {
                return;
            }
            draw_list.tag(e);
            draw_list.set_layers(l.0);
            let style = style_key(b.copied().unwrap_or_default(), m.copied());
            draw_list.push_styled(s.texture.id, style, s.z, placed.instance(t, s));
        });
        drop(layered);
        draw_list.end_tags(|e| Some(stands_at(&self.world, resized, e)));
        draw_list.set_layers(before);
    }

    /// The sprites with [`Parallax`](crate::tilemap::Parallax), for each
    /// camera at their place for it; most games have none.
    #[inline(never)]
    fn draw_parallax_sprites(&mut self) {
        use crate::sprite_material::{BlendMode, SpriteMaterial, style_key};
        use crate::tilemap::Parallax;
        let before = self.gfx.draw_list.layers();
        let mut index = 0;
        while let Some((views, camera)) = self.view2d(index) {
            index += 1;
            let center = camera.visible_rect().center();
            let view = View2D::of(&camera);
            let (draw_list, resized) = (&mut self.gfx.draw_list, &self.gfx.resized);
            let mut query = self
                .world
                .query::<(
                    Entity,
                    &Transform2D,
                    &Sprite,
                    &Parallax,
                    Option<&RenderLayers>,
                    Option<&BlendMode>,
                    Option<&SpriteMaterial>,
                )>()
                .filter::<(
                    OneQuad,
                    ponko_ecs::Without<crate::sprite_mask::Masked>,
                    ponko_ecs::Without<crate::sprite_mask::SpriteMask>,
                    ponko_ecs::Without<crate::hierarchy::Hidden>,
                )>();
            if query.count() == 0 {
                return;
            }
            draw_list.set_views(views);
            draw_list.start_tags();
            query.for_each(|(e, t, s, parallax, layers, blend, material)| {
                let shown = Transform2D {
                    position: t.position + parallax.shift(center),
                    ..*t
                };
                let layers = layers.map_or(before, |l| l.0);
                let placed = placed(resized, &shown, s);
                if !view.sees_sprite(layers, shown.position, placed.size, placed.pivot) {
                    return;
                }
                draw_list.tag(e);
                draw_list.set_layers(layers);
                let style = style_key(blend.copied().unwrap_or_default(), material.copied());
                draw_list.push_styled(s.texture.id, style, s.z, placed.instance(&shown, s));
            });
            drop(query);
            draw_list.end_tags(|e| Some(stands_at(&self.world, resized, e)));
            draw_list.set_layers(before);
        }
        self.gfx.draw_list.set_views(crate::render::batch::ALL_VIEWS);
    }

    /// The sprites with a [`SpriteSlice`](crate::sprite_slice::SpriteSlice), backdrops,
    /// those of masks and the masked ones, with any look: for each camera at
    /// their place for it, of slices the parts it sees. Most games have few.
    #[inline(never)]
    fn draw_sliced_sprites(&mut self) {
        use crate::backdrop::{self, Backdrop, Seen};
        use crate::sprite_mask::{Masked, SpriteMask};
        use crate::sprite_material::{BlendMode, SpriteMaterial, style_key};
        use crate::sprite_slice::SpriteSlice;
        use crate::tilemap::Parallax;
        use ponko_ecs::{Or, With, Without};
        type Ours = (
            Or<(With<SpriteSlice>, With<Backdrop>, With<Masked>, With<SpriteMask>)>,
            Without<crate::hierarchy::Hidden>,
        );
        let before = self.gfx.draw_list.layers();
        let mut index = 0;
        while let Some((views, camera)) = self.view2d(index) {
            index += 1;
            let seen = camera.visible_rect();
            let view = Seen {
                rect: seen,
                grid: camera.pixel(),
                time: self.time.game_time(),
            };
            let camera = View2D::of(&camera);
            let (hide, in_place) = (self.gfx.backdrops.hidden, &self.gfx.backdrops.in_place);
            let (draw_list, resized) = (&mut self.gfx.draw_list, &self.gfx.resized);
            let mut query = self
                .world
                .query::<(
                    Entity,
                    &Transform2D,
                    &Sprite,
                    (
                        Option<&SpriteSlice>,
                        Option<&Backdrop>,
                        Option<&Masked>,
                        Option<&SpriteMask>,
                    ),
                    Option<&Parallax>,
                    Option<&RenderLayers>,
                    Option<&BlendMode>,
                    Option<&SpriteMaterial>,
                )>()
                .filter::<Ours>();
            if query.count() == 0 {
                return;
            }
            draw_list.set_views(views);
            draw_list.start_tags();
            query.for_each(
                |(e, t, s, (slice, scenery, masked, mask), parallax, layers, blend, material)| {
                    draw_list.tag(e);
                    if mask.is_some_and(|mask| !mask.shown) || (hide && scenery.is_some()) {
                        return;
                    }
                    let layers = layers.map_or(before, |l| l.0);
                    draw_list.set_layers(layers);
                    draw_list.set_mask(masked.map_or(0, |m| m.chain));
                    let style = style_key(blend.copied().unwrap_or_default(), material.copied());
                    if let Some(b) = scenery {
                        let mut b = *b;
                        if in_place.contains(&e) {
                            b.parallax = Vec2::ONE;
                        }
                        return backdrop::push(draw_list, resized, (t, s, &b), style, &view);
                    }
                    let shown = Transform2D {
                        position: t.position + parallax.map_or(Vec2::ZERO, |p| p.shift(seen.center())),
                        ..*t
                    };
                    match slice {
                        Some(slice) => crate::sprite_slice::push(draw_list, resized, (&shown, s, slice), style, seen),
                        None => {
                            let placed = placed(resized, &shown, s);
                            if camera.sees_sprite(layers, shown.position, placed.size, placed.pivot) {
                                draw_list.push_styled(s.texture.id, style, s.z, placed.instance(&shown, s));
                            }
                        }
                    }
                },
            );
            drop(query);
            draw_list.end_tags(|e| Some(stands_at(&self.world, resized, e)));
            draw_list.set_layers(before);
            draw_list.set_mask(0);
        }
        self.gfx.draw_list.set_views(crate::render::batch::ALL_VIEWS);
    }

    /// The sprites with a [`BlendMode`](crate::render::BlendMode) or a
    /// [`SpriteMaterial`](crate::render::SpriteMaterial); most frames have
    /// none, so it stays out of line.
    #[inline(never)]
    fn draw_styled_sprites(&mut self) {
        use crate::sprite_material::{BlendMode, SpriteMaterial, style_key};
        let seen = (&self.gfx.seen2d, self.plain_layers());
        let (draw_list, resized) = (&mut self.gfx.draw_list, &self.gfx.resized);
        let mut styled = self
            .world
            .query::<(
                Entity,
                &Transform2D,
                &Sprite,
                Option<&BlendMode>,
                Option<&SpriteMaterial>,
            )>()
            .filter::<StyledSprite>();
        let n = styled.count();
        if n == 0 {
            // Visiting an `Or` query checks every sprite even when none
            // match; counting checks whole archetypes.
            return;
        }
        let first = draw_list.len();
        let style =
            |b: Option<&BlendMode>, m: Option<&SpriteMaterial>| style_key(b.copied().unwrap_or_default(), m.copied());
        if n < SPRITES_PARALLEL_MIN {
            styled.for_each(|(e, t, s, b, m)| {
                if let Some(sprite) = seen_instance(resized, seen, t, s) {
                    draw_list.push_styled(s.texture.id, style(b, m), s.z, sprite);
                    draw_list.one_each(&[e]);
                }
            });
        } else {
            styled.entity_runs(|run| draw_list.one_each(run));
            // SAFETY: as in `draw_world_sprites`.
            unsafe {
                draw_list.extend(n, |slots| {
                    styled.par_for_each_indexed(|i, (_, t, s, b, m)| match seen_instance(resized, seen, t, s) {
                        Some(sprite) => slots.write_styled(i, s.texture.id, style(b, m), s.z, sprite),
                        None => slots.leave_out(i),
                    });
                });
            }
        }
        drop(styled);
        self.stand_with_roots::<StyledSprite>(first);
    }

    /// The GPU a [`Game::draw_offscreen`](crate::game::Game::draw_offscreen) run
    /// draws on (name and backend), or `None` without a renderer. Unstable
    /// (`bench-internals`).
    #[doc(hidden)]
    #[cfg(all(
        feature = "bench-internals",
        feature = "window",
        feature = "3d",
        not(target_arch = "wasm32")
    ))]
    pub fn bench_adapter(&self) -> Option<String> {
        self.gfx.renderer.as_ref().map(crate::render::Renderer::bench_adapter)
    }

    /// Read the renderer's memory inventory on demand. Unstable
    /// (`bench-internals`).
    #[doc(hidden)]
    #[cfg(all(feature = "bench-internals", not(target_arch = "wasm32")))]
    pub fn bench_gpu_memory(&self) -> Option<crate::perf::GpuMemory> {
        self.gfx.renderer.as_ref().and_then(Renderer::gpu_memory)
    }

    /// Ask the desktop event loop to minimize, then restore after a delay.
    /// The window manager must support both requests. Unstable tooling hook.
    #[doc(hidden)]
    #[cfg(all(feature = "bench-internals", feature = "window", not(target_arch = "wasm32")))]
    pub fn bench_minimize_for(&mut self, duration: std::time::Duration) {
        self.bench_minimize = Some(duration);
    }

    /// Exercise the offscreen renderer's resize and surface lifecycle paths;
    /// `None` simulates zero drawable size and suspension. Unstable
    /// (`bench-internals`).
    #[doc(hidden)]
    #[cfg(all(feature = "bench-internals", feature = "window", not(target_arch = "wasm32")))]
    pub fn bench_surface(&mut self, size: Option<(u32, u32)>) {
        use crate::render::surface_lifecycle::SurfaceEvent;
        use crate::window::WindowEvent;

        if let Some(renderer) = &mut self.gfx.renderer {
            let (w, h) = size.unwrap_or((0, 0));
            renderer.surface_event(SurfaceEvent::Suspended(size.is_none()));
            renderer.resize(w, h);
        }
        if let Some((w, h)) = size {
            self.set_window_size(Vec2::new(w as f32, h as f32));
        }
        let suspended = size.is_none();
        for event in [
            WindowEvent::Minimized(suspended),
            if suspended {
                WindowEvent::Suspended
            } else {
                WindowEvent::Resumed
            },
        ] {
            if self.window.feed_event(&event) {
                self.events.send(event);
            }
        }
    }

    /// One frame of the built-in sprite drawing without a GPU, for
    /// `ponko_bench`: collects every `Sprite` entity as `draw_sprites` does,
    /// orders and batches them as the renderer does, and forgets them.
    /// Returns the sprites and batches. Unstable (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_sprite_frame(&mut self) -> (usize, usize) {
        self.draw_world_sprites();
        let (sprites, batches) = self.gfx.draw_list.finish();
        let counts = (sprites.len(), batches.len());
        self.gfx.draw_list.clear();
        counts
    }

    /// One frame of positional sound for `ponko_bench`: moves every
    /// `AudioSource3D` to the listener as the built-in system does, then
    /// the mixer's frame work (fades, voice limits, music). Unstable
    /// (`bench-internals`).
    #[doc(hidden)]
    #[cfg(all(feature = "bench-internals", feature = "3d"))]
    pub fn bench_audio_frame(&mut self, dt: f32) {
        crate::audio::update_audio3d(self);
        self.audio.advance_mixer(dt);
    }

    // ---------------------------------------------------------------- drawing

    /// Loads the textures of sprites and meshes of models that `json` (a
    /// scene, a prefab, or components) names, so they can be spawned.
    ///
    /// Loading them is what makes a component that names one readable from
    /// JSON; [`Ctx::load_scene`] does it by itself. A file that is missing is
    /// an error that names it, while a scene shows something else in its
    /// place; a missing [material file](crate::assets::MaterialFile) is
    /// logged and drawn as squares.
    ///
    /// ```no_run
    /// # fn f(ctx: &mut ponko::prelude::Ctx) -> Result<(), ponko::error::Error> {
    /// let crab = ponko::prelude::json!({ "Sprite": { "texture": "crab.png" } });
    /// ctx.load_scene_assets(&crab)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn load_scene_assets(&mut self, json: &serde_json::Value) -> Result<(), crate::error::Error> {
        self.load_assets_named(json, Missing::Fails)
    }

    /// Reloads textures, fonts, sounds and data files that changed (checked a few times a second).
    pub(crate) fn reload_changed_assets(&mut self, now: web_time::Instant) {
        self.assets.reloaded_textures.clear();
        self.assets.reloaded_files.clear();
        if !self.assets.watcher.on() {
            return;
        }
        self.assets.reload_began = Some(web_time::Instant::now());
        let mut changed = std::mem::take(&mut self.assets.reload_pending);
        self.assets.watcher.changed(now, &mut changed);
        if !changed.is_empty() {
            crate::slow_frames::reloaded();
        }
        self.reload_imports(&mut changed);
        #[cfg(feature = "3d")]
        {
            self.reload_models(&mut changed);
            self.reload_materials(&mut changed);
        }
        // Images first: a level or a prefab saved with one is cut by its new size.
        // Levels last: one saved with a prefab changes parts the prefab has only now.
        changed.sort_by_key(|(asset, ..)| match asset {
            Asset::Texture(_) | Asset::PackedTileset(..) => 0,
            Asset::SceneFile => 2,
            _ => 1,
        });
        let mut resized = Vec::new();
        for (asset, file, name) in changed.drain(..) {
            let texture = match asset {
                Asset::Texture(t) => t,
                Asset::PackedTileset(texture, packing) => {
                    let applied = assets::load_image_at(&file, &name).map(|image| {
                        crate::tilemap::repack(&mut self.gfx, texture, packing, &image);
                        self.assets.reloaded_textures.push(texture);
                    });
                    self.assets.report_reload(name, applied);
                    continue;
                }
                Asset::Font(id) => {
                    let applied = assets::read(&file)
                        .map_err(|e| e.to_string())
                        .and_then(|bytes| Ok(self.gfx.text.replace_font(Font::new(id), &bytes)?));
                    self.assets.report_reload(name, applied);
                    continue;
                }
                Asset::Sound(id) => {
                    let applied = self.audio.reload_sound(id, &file, &name);
                    self.assets.report_reload(name, applied);
                    continue;
                }
                Asset::Stream(id) => {
                    let applied = self.audio.tune(id, &name);
                    self.assets.report_reload(name, applied.map_err(String::from));
                    continue;
                }
                Asset::Data(i) => {
                    let applied = assets::read(&file)
                        .map_err(|e| format!("could not read {}: {e}", file.display()))
                        .and_then(|bytes| (self.assets.data_loaders[i])(&mut self.world, &bytes).map_err(String::from));
                    self.assets.report_reload(name, applied);
                    continue;
                }
                Asset::SpriteShader(id) => {
                    let applied =
                        assets::read_to_string(&file).and_then(|text| self.gfx.reload_sprite_shader(id, &name, &text));
                    self.assets.report_reload(name, applied);
                    continue;
                }
                Asset::Effect2D(id) => {
                    let applied =
                        assets::read_to_string(&file).and_then(|text| self.gfx.reload_effect2d(id, &name, &text));
                    self.assets.report_reload(name, applied);
                    continue;
                }
                Asset::SpriteMaterial => {
                    let applied = self.gfx.reload_sprite_material(&name);
                    self.assets.report_reload(name, applied);
                    continue;
                }
                Asset::Look => {
                    self.reload_look();
                    self.assets.report_reload(name, Ok(()));
                    continue;
                }
                Asset::UiFile => {
                    let applied = self.reload_ui_file(&name);
                    self.assets.report_reload(name, applied);
                    continue;
                }
                Asset::Project => {
                    let applied = self.reload_project(&name, &file);
                    self.assets.report_reload(name, applied);
                    continue;
                }
                Asset::Mixer => {
                    let applied = assets::read_to_string(&file)
                        .and_then(|text| self.audio.apply_mixer_json(&text).map_err(|e| e.message().to_string()));
                    self.assets.report_reload(name, applied);
                    continue;
                }
                Asset::Aseprite(split_layers) => {
                    let applied = self.gfx.reload_aseprite(&name, split_layers).map(|texture| {
                        self.assets.reloaded_textures.extend(texture);
                    });
                    self.assets.report_reload(name, applied.map_err(String::from));
                    continue;
                }
                // Taken out by `reload_imports`.
                Asset::Import => continue,
                Asset::Clips => {
                    let applied = self.gfx.reload_sprite_clips(|path| path == name);
                    self.assets.report_reload(name, applied.map_err(String::from));
                    continue;
                }
                Asset::Prefab => {
                    let applied = self.reload_prefab(&name);
                    self.assets.report_reload(name, applied);
                    continue;
                }
                Asset::SceneFile => {
                    let applied = self.reload_scene(&name, &file);
                    self.assets.report_reload(name, applied);
                    continue;
                }
                Asset::Level => {
                    let applied = self.reload_level(&name);
                    if applied.is_ok() {
                        self.entered_reloaded(&name);
                    }
                    self.assets.report_reload(name, applied);
                    continue;
                }
                // Taken out and applied together by `reload_models`.
                #[cfg(feature = "3d")]
                Asset::Model | Asset::ModelImage | Asset::GltfScene | Asset::Material => continue,
                #[cfg(feature = "physics3d")]
                Asset::CollisionMesh => continue,
                #[cfg(feature = "3d")]
                Asset::Graph => {
                    let applied = self.reload_graph(&name).map_err(|e| e.message().to_string());
                    self.assets.report_reload(name, applied);
                    continue;
                }
                #[cfg(feature = "3d")]
                Asset::Shader(id) => {
                    let applied =
                        assets::read_to_string(&file).and_then(|text| self.gfx.reload_shader(id, &name, &text));
                    self.assets.report_reload(name, applied);
                    continue;
                }
                #[cfg(feature = "3d")]
                Asset::Effect(id) => {
                    let applied =
                        assets::read_to_string(&file).and_then(|text| self.gfx.reload_effect(id, &name, &text));
                    self.assets.report_reload(name, applied);
                    continue;
                }
                #[cfg(feature = "3d")]
                Asset::Compute(id) => {
                    let applied =
                        assets::read_to_string(&file).and_then(|text| self.gfx.reload_compute(id, &name, &text));
                    self.assets.report_reload(name, applied);
                    continue;
                }
                #[cfg(feature = "3d")]
                Asset::SkyShader(id) => {
                    let applied =
                        assets::read_to_string(&file).and_then(|text| self.gfx.reload_sky_shader(id, &name, &text));
                    self.assets.report_reload(name, applied);
                    continue;
                }
            };
            let was = self.gfx.resized.now(texture);
            match self.gfx.reload_texture(texture, &file, &name) {
                Ok(now) => {
                    self.assets.settle(&name);
                    if now.size() == was.size() {
                        ponko_base::say!(Done in &name, "reloaded {name}");
                    } else {
                        ponko_base::say!(Done in &name,
                            "reloaded {name}, now {} x {} (was {} x {})",
                            now.width(),
                            now.height(),
                            was.width(),
                            was.height()
                        );
                        self.image_resized(&name, was, now);
                        // Cut again; what no longer fits is said where it is played.
                        if let Err(e) = self.gfx.reload_sprite_clips(|path| path == name) {
                            ponko_base::say!(Warn, "{e}");
                        }
                        resized.push(now);
                        self.each_ui(|ui| ui.picture_resized(now));
                    }
                    self.assets.reloaded_textures.push(now);
                    self.assets.reloaded_files.push(name);
                }
                // Often a file caught halfway through saving; the next save reloads it.
                Err(e) => ponko_base::say!(Error in &name, "{e}"),
            }
        }
        self.check_normal_map_sizes(&resized);
        self.assets.reload_pending = changed;
        self.get_levels_ready();
    }

    /// Hands one frame's timings to the profiler. `true` when a benchmark
    /// run is done and the game should quit.
    pub(crate) fn record_frame(&mut self, sample: crate::profiler::FrameSample) -> bool {
        if self.perf.state.on && !self.perf.headless && self.perf.state.gpu_memory_due(self.perf.gpu_memory.is_some()) {
            let before = crate::perf::alloc_counts();
            self.perf.gpu_memory = self.gfx.renderer.as_ref().and_then(Renderer::gpu_memory);
            // Counting isn't the game's allocation.
            self.perf.state.forgive_allocs(before);
        }
        let gpu_frame = self.gfx.renderer.as_ref().and_then(Renderer::gpu_frame);
        self.perf.entities = self.world.len();
        self.perf.record_frame(sample, gpu_frame, self.time.fixed_steps())
    }

    /// Starts or stops the deeper profiling to match what's wanted.
    pub(crate) fn sync_profiling(&mut self) {
        self.perf.sync_profiling();
    }

    /// Ends a frame (or headless tick) that took `ms` for the report.
    pub(crate) fn end_perf_frame(&mut self, ms: f32) {
        self.perf.entities = self.world.len();
        self.perf.end_frame(ms);
    }

    /// Engine side: hands the 3D camera to the audio service, whose default
    /// listener it is. Runs before every system and before the frame's
    /// positional sound update.
    /// Engine side, before each system: gives the services the state of
    /// their neighbours they answer from (the camera for the 3D listener,
    /// the mouse or finger for the UI's pointer), so they need no borrow
    /// of `Ctx`.
    #[inline]
    pub(crate) fn sync_services(&mut self) {
        #[cfg(feature = "3d")]
        self.sync_audio_camera();
        // The pointer the UI takes its input from: the mouse, or the first
        // finger, or none once that finger is lifted.
        self.ui.set_pointer(self.input.ui_pointer_shown().unwrap_or(Vec2::NAN));
        self.gfx.sim_tick = self.time.sim_tick();
        self.storage.beside.sim_tick = Some(self.time.sim_tick());
    }

    #[cfg(feature = "3d")]
    #[inline]
    pub(crate) fn sync_audio_camera(&mut self) {
        self.audio.spatial.camera = crate::d3::AudioListener {
            position: self.scene3d.camera.position,
            rotation: self.scene3d.camera.rotation,
        };
    }

    /// Engine side: this context has no window or GPU.
    pub(crate) fn set_headless(&mut self, headless: bool) {
        self.headless = headless;
        self.perf.headless = headless;
        self.gfx.headless = headless;
        self.audio.set_headless(headless);
    }

    /// Whether frames fall between ticks, so what ticks move is drawn on its
    /// way: always in a window, headless only with a frame rate of its own.
    pub(crate) fn draws_between_ticks(&self) -> bool {
        (!self.headless || self.own_frame_rate) && !self.rewind.still
    }

    /// Queues the HUD's drawing for this frame (the game loop calls it
    /// before rendering).
    pub(crate) fn draw_perf_hud(&mut self) {
        if !self.perf.profiler.hud || self.perf.profiler.hud_text().is_empty() {
            return;
        }
        if self.perf.state.on && self.perf.state.hud_due() {
            let before = crate::perf::alloc_counts();
            self.perf.entities = self.world.len();
            let report = self.perf.report();
            crate::perf_report::hud_lines(&mut self.perf.state.hud_extra, &report);
            // Building the overlay isn't the game's allocation.
            self.perf.state.forgive_allocs(before);
        }
        let mut text = std::mem::take(self.perf.profiler.hud_text_mut());
        let base = text.len();
        // The last slow frame is the first thing to read.
        let slow = self.perf.slow.last_text();
        text.insert_str(0, slow);
        let base = base + slow.len();
        #[cfg(all(feature = "3d", feature = "window"))]
        if let Some(sizes) = self
            .gfx
            .renderer
            .as_ref()
            .and_then(|r| r.window_render_sizes(self.window.render_monitor_native_size()))
        {
            use std::fmt::Write as _;
            let _ = write!(text, "\n{sizes}");
        }
        text.push_str(&self.perf.state.hud_extra);
        let lines = text.lines().count() as f32;
        let (size, pad) = (14.0, 8.0);
        let panel = crate::camera::Rect::new(4.0, 4.0, 420.0, lines * size * 1.25 + pad * 2.0);
        self.gfx.ui_fill(panel, Color::rgba(0.0, 0.0, 0.0, 0.6), 100.0);
        self.gfx.draw_text_ex(
            &text,
            panel.min + pad,
            crate::text::TextParams {
                size,
                color: Color::WHITE,
                z: 101.0,
                ..Default::default()
            },
        );
        text.truncate(base);
        text.drain(..self.perf.slow.last_text().len());
        *self.perf.profiler.hud_text_mut() = text;
    }

    // ---------------------------------------------------------------- mouse

    /// The world point under the mouse: [`ctx.input.mouse_pos()`](crate::input::Input::mouse_pos)
    /// through the 2D camera there ([`d2::View::camera_at`](crate::d2::View::camera_at):
    /// the [`camera`](Self::camera) unless there are [`views2d`](Self::views2d)).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// if ctx.input.mouse_pressed(MouseButton::Left) {
    ///     println!("clicked the world at {}", ctx.mouse_world());
    /// }
    /// # }
    /// ```
    ///
    /// ```
    /// use ponko::{actions::InputEvent, prelude::*};
    ///
    /// Game::new("Aim", 800, 600).run_headless_with(0, |ctx| {
    ///     ctx.camera.position = vec2(1000.0, 0.0); // scrolled right
    ///     ctx.camera.zoom = 2.0;
    ///     ctx.input.feed(InputEvent::MouseMove(vec2(100.0, 50.0)));
    ///     assert_eq!(ctx.mouse_world(), vec2(1050.0, 25.0));
    /// });
    /// ```
    pub fn mouse_world(&self) -> Vec2 {
        let mouse = self.input.mouse_pos();
        crate::d2::View::camera_at(&self.camera, &self.views2d, mouse).screen_to_world(mouse)
    }

    // ---------------------------------------------------------------- gamepads

    // ---------------------------------------------------------------- window

    /// Window size in pixels (logical pixels, so it matches [`ctx.input.mouse_pos()`](crate::input::Input::mouse_pos)
    /// on high-DPI screens).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("Layout", 800, 600).run_headless_with(0, |ctx| {
    ///     let center = ctx.window_size() / 2.0;
    ///     assert_eq!(center, vec2(400.0, 300.0));
    /// });
    /// ```
    pub fn window_size(&self) -> Vec2 {
        self.window_size
    }

    /// Closes the window and ends the game after this frame.
    ///
    /// A web page can't close itself: there the game and its sound stop, and
    /// the page says that the game ended and starts it again on a click
    /// ([The game ends](https://ponko.dev/guide/web.html#the-game-ends)).
    /// Browser players leave by closing the tab, and Escape is how they
    /// leave fullscreen, so a game for the web is better off without a quit
    /// key there.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("Quit", 1, 1).run_headless_with(0, |ctx| {
    ///     ctx.quit();
    ///     assert!(ctx.quit_requested());
    /// });
    /// ```
    pub fn quit(&mut self) {
        self.quit_requested = true;
    }
}

fn save_png(path: &Path, shot: &Screenshot, max_size: u32) -> Result<Value, String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    }
    let image = fitted(shot, max_size)?;
    image
        .save(path)
        .map_err(|e| format!("could not save the screenshot to {}: {e}", path.display()))?;
    Ok(serde_json::json!({ "path": path, "width": image.width(), "height": image.height() }))
}

/// `shot` as a PNG, its longer side at most `max_size` pixels.
#[cfg(feature = "window")]
pub(crate) fn small_png(shot: Screenshot, max_size: u32) -> Result<Vec<u8>, String> {
    png_of(&shot, max_size)
}

/// `shot` as a PNG no one looks through, its longer side at most `max_size` pixels.
pub(crate) fn png_of(shot: &Screenshot, max_size: u32) -> Result<Vec<u8>, String> {
    let image = image::DynamicImage::ImageRgba8(fitted(shot, max_size)?).into_rgb8();
    let mut png = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(png.into_inner())
}

/// [`save_png`] into a file the control endpoint claimed, through its
/// handle; the file is removed if it can't be written.
pub(crate) fn save_claimed_png(
    mut claimed: crate::control::ClaimedFile,
    shot: &Screenshot,
    max_size: u32,
) -> Result<Value, String> {
    let path = claimed.path.clone();
    let written = fitted(shot, max_size).and_then(|image| {
        let mut out = std::io::BufWriter::new(claimed.file());
        image
            .write_to(&mut out, image::ImageFormat::Png)
            .and_then(|()| std::io::Write::flush(&mut out).map_err(image::ImageError::IoError))
            .map_err(|e| format!("could not save the screenshot to {}: {e}", path.display()))?;
        Ok((image.width(), image.height()))
    });
    match written {
        Ok((width, height)) => {
            let reply = serde_json::json!({ "path": claimed.path, "width": width, "height": height });
            claimed.keep();
            Ok(reply)
        }
        // The drop removes it.
        Err(e) => Err(e),
    }
}

/// The captured frame, scaled down so neither side exceeds `max_size`
/// (0: full size).
fn fitted(shot: &Screenshot, max_size: u32) -> Result<image::RgbaImage, String> {
    let image = image::RgbaImage::from_raw(shot.width, shot.height, shot.rgba.clone())
        .ok_or("the captured frame has the wrong size")?;
    let longest = shot.width.max(shot.height);
    let image = if max_size > 0 && longest > max_size {
        let (w, h) = (
            (u64::from(shot.width) * u64::from(max_size) / u64::from(longest)).max(1) as u32,
            (u64::from(shot.height) * u64::from(max_size) / u64::from(longest)).max(1) as u32,
        );
        image::imageops::resize(&image, w, h, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    Ok(image)
}

/// Below this many sprites, one thread is faster than many. Under Miri a
/// few dozen, so its test of the parallel path finishes.
const SPRITES_PARALLEL_MIN: usize = if cfg!(miri) { 48 } else { 20_000 };

/// Sprites that are drawn as one quad, at their place.
type OneQuad = (
    ponko_ecs::Without<crate::sprite_slice::SpriteSlice>,
    ponko_ecs::Without<crate::backdrop::Backdrop>,
);

/// The sprites that are pushed as they are.
type PlainSprite = (
    ponko_ecs::Without<crate::sprite_material::BlendMode>,
    ponko_ecs::Without<crate::sprite_material::SpriteMaterial>,
    ponko_ecs::Without<RenderLayers>,
    ponko_ecs::Without<crate::tilemap::Parallax>,
    OneQuad,
    ponko_ecs::Without<crate::sprite_mask::Masked>,
    ponko_ecs::Without<crate::sprite_mask::SpriteMask>,
    ponko_ecs::Without<crate::hierarchy::Hidden>,
);

/// The sprites with a blend mode or a material, and nothing else special.
type StyledSprite = (
    ponko_ecs::Or<(
        ponko_ecs::With<crate::sprite_material::BlendMode>,
        ponko_ecs::With<crate::sprite_material::SpriteMaterial>,
    )>,
    ponko_ecs::Without<RenderLayers>,
    ponko_ecs::Without<crate::tilemap::Parallax>,
    OneQuad,
    ponko_ecs::Without<crate::sprite_mask::Masked>,
    ponko_ecs::Without<crate::sprite_mask::SpriteMask>,
    ponko_ecs::Without<crate::hierarchy::Hidden>,
);

/// The y at which `e` stands on the ground: that of what it hangs from, the
/// lower edge of its picture, or its pivot if that isn't in the middle.
pub(crate) fn stands_at(world: &World, resized: &Resized, e: Entity) -> f32 {
    use crate::hierarchy::WorldHierarchy as _;
    let root = world.ancestors(e).filter(|&up| world.has::<Transform2D>(up)).last();
    let e = root.unwrap_or(e);
    let Some(t) = world.get::<Transform2D>(e) else {
        return 0.0;
    };
    let Some(s) = world.get::<Sprite>(e) else {
        return t.position.y;
    };
    let mut instance = sprite_instance(resized, t, s);
    if let Some(slice) = world.get::<crate::sprite_slice::SpriteSlice>(e) {
        instance.size = (slice.size * t.scale).into();
    }
    crate::render::batch::base_of(&instance)
}

/// How large a sprite entity is drawn, and what of its texture.
struct Placed {
    size: Vec2,
    pivot: Vec2,
    uv: [u16; 4],
}

#[inline]
fn placed(resized: &Resized, t: &Transform2D, s: &Sprite) -> Placed {
    let (size, uv) = region(resized, s.texture, s.region);
    let size = size * resized.look(s.texture).scale;
    let pivot = resized.pivot(s.texture, s.pivot);
    let (size, pivot) = flipped(size * t.scale, pivot, s.flip_x, s.flip_y);
    Placed { size, pivot, uv }
}

impl Placed {
    /// What the renderer draws for the sprite `s` at `t` that this is of.
    #[inline]
    fn instance(self, t: &Transform2D, s: &Sprite) -> SpriteInstance {
        SpriteInstance::new(
            t.position.into(),
            self.size.into(),
            self.pivot.into(),
            t.rotation,
            s.color.to_rgba8(),
        )
        .with_uv(self.uv)
    }
}

/// What the renderer draws for a sprite entity.
#[inline]
pub(crate) fn sprite_instance(resized: &Resized, t: &Transform2D, s: &Sprite) -> SpriteInstance {
    placed(resized, t, s).instance(t, s)
}

/// [`sprite_instance`], or nothing if no camera that draws one of the layers
/// sees the sprite.
#[inline]
fn seen_instance(
    resized: &Resized,
    (seen, layers): (&Seen2D, u32),
    t: &Transform2D,
    s: &Sprite,
) -> Option<SpriteInstance> {
    let placed = placed(resized, t, s);
    seen.sees_sprite(layers, t.position, placed.size, placed.pivot)
        .then(|| placed.instance(t, s))
}

/// `size` and `pivot` of a sprite mirrored in place along x and/or y.
///
/// The instance's UV rectangle is unsigned, so a flipped region is drawn as
/// a quad of negated size around the mirrored pivot (`1 - pivot`): every
/// corner lands where the opposite corner was, so the quad covers the same
/// pixels and its texture coordinates run backwards, exactly as if the
/// region's UVs were swapped. 2D lights read the negated size, so normal
/// maps of flipped sprites shade the right way too.
#[inline]
fn flipped(mut size: Vec2, mut pivot: Vec2, flip_x: bool, flip_y: bool) -> (Vec2, Vec2) {
    if flip_x {
        size.x = -size.x;
        pivot.x = 1.0 - pivot.x;
    }
    if flip_y {
        size.y = -size.y;
        pivot.y = 1.0 - pivot.y;
    }
    (size, pivot)
}

/// The drawn size (texture pixels) and UV of `region` of `texture`. What a
/// texture that got smaller no longer has is cut off.
#[inline]
pub(crate) fn region(resized: &Resized, texture: Texture, region: Option<Rect>) -> (Vec2, [u16; 4]) {
    let now = resized.get(texture);
    let (texture, region) = match now {
        None => (texture, region),
        Some(now) => (now, region.map(|r| inside(r, now))),
    };
    match region {
        None => (texture.size(), FULL_UV),
        Some(r) => {
            let t = texture.size().max(Vec2::ONE);
            (r.size(), uv_region((r.min / t).into(), (r.size() / t).into()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_cache::AssetKind;
    use crate::texture::DrawParams;

    fn timing(dt: f32) -> FrameTiming {
        FrameTiming {
            dt,
            seconds: f64::from(dt),
            fixed_steps: 1,
            alpha: 0.25,
            game: f64::from(dt),
        }
    }

    fn png(size: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(size, size, image::Rgba([0, 0, 255, 255]))
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn source_assets_are_cached_by_source_and_never_watched() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::ZERO);
        ctx.set_headless(true);
        ctx.assets.watcher.set_on(true);
        // An absolute name resolves as itself in the default source.
        let dir = std::env::temp_dir().join(format!("ponko-source-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("crab.png");
        std::fs::write(&file, png(2)).unwrap();
        let name = file.to_str().unwrap().to_string();
        let from_folder = ctx.gfx.load_texture(&name);
        assert_eq!(ctx.assets.watcher.watched(), 1, "default-source files are watched");
        ctx.assets
            .add_source(crate::assets::MemorySource::new("mem").with(name.clone(), png(3)));
        let from_source = ctx.gfx.load_texture(&name);
        assert_ne!(from_source, from_folder, "same name, other source: another asset");
        assert_eq!(from_source.width(), 3);
        assert_eq!(ctx.assets.watcher.watched(), 1, "source assets are not watched");
        let keys = ctx.gfx.loaded_textures.origins();
        assert!(keys.contains(&assets::Origin::Source {
            source: "mem".into(),
            name: name.clone()
        }));
        assert!(keys.iter().any(|o| matches!(o, assets::Origin::File(_))));
        assert_eq!(
            ctx.gfx.load_texture(&name),
            from_source,
            "the source's copy stays cached"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A WAV file of silence, so sounds load with and without the `audio` feature.
    fn wav() -> Vec<u8> {
        let samples = [0i16; 800];
        let data_len = (samples.len() * 2) as u32;
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&8000u32.to_le_bytes());
        out.extend_from_slice(&16_000u32.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        out.resize(out.len() + data_len as usize, 0);
        out
    }

    #[test]
    fn sounds_from_sources_are_cached_by_source_and_never_watched() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::ZERO);
        ctx.set_headless(true);
        ctx.assets.watcher.set_on(true);
        let dir = std::env::temp_dir().join(format!("ponko-source-sound-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("tone.wav");
        std::fs::write(&file, wav()).unwrap();
        let name = file.to_str().unwrap().to_string();
        let from_folder = ctx.audio.load_sound(&name);
        assert_eq!(ctx.assets.watcher.watched(), 1, "default-source sounds are watched");
        ctx.assets
            .add_source(crate::assets::MemorySource::new("mem").with(name.clone(), wav()));
        let from_source = ctx.audio.load_sound(&name);
        assert_ne!(from_source, from_folder, "same name, other source: another sound");
        assert_eq!(ctx.assets.watcher.watched(), 1, "source sounds are not watched");
        assert_eq!(
            ctx.audio.load_sound(&name),
            from_source,
            "the source's copy stays cached"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn streams_are_never_watched_and_cached_apart_from_sounds() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::ZERO);
        ctx.set_headless(true);
        ctx.assets.watcher.set_on(true);
        ctx.assets
            .add_source(crate::assets::MemorySource::new("mem").with("theme.wav", wav()));
        let stream = ctx.audio.load_stream("theme.wav");
        assert_eq!(ctx.assets.watcher.watched(), 0, "streams are not watched");
        let sound = ctx.audio.load_sound("theme.wav");
        assert_ne!(stream, sound);
        let origin = assets::Origin::Source {
            source: "mem".into(),
            name: "theme.wav".into(),
        };
        assert!(ctx.audio.loaded.contains(&origin, AssetKind::Stream));
        assert!(ctx.audio.loaded.contains(&origin, AssetKind::Sound));
        // Freeing the stream forgets it: loading again makes a new one.
        ctx.free(stream);
        assert_ne!(ctx.audio.load_stream("theme.wav"), stream);
        assert_eq!(ctx.audio.load_sound("theme.wav"), sound);
    }

    #[cfg(feature = "3d")]
    #[test]
    fn shaders_from_sources_are_cached_by_source_and_never_watched() {
        let wgsl = "fn surface(s: Surface) -> Surface { return s; }";
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::ZERO);
        ctx.set_headless(true);
        ctx.assets.watcher.set_on(true);
        let dir = std::env::temp_dir().join(format!("ponko-source-shader-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("plain.wgsl");
        std::fs::write(&file, wgsl).unwrap();
        let name = file.to_str().unwrap().to_string();
        let from_folder = ctx.gfx.load_shader(&name);
        assert_eq!(ctx.assets.watcher.watched(), 1, "default-source shaders are watched");
        ctx.assets
            .add_source(crate::assets::MemorySource::new("mem").with(name.clone(), wgsl));
        let from_source = ctx.gfx.load_shader(&name);
        assert_ne!(from_source, from_folder, "same name, other source: another shader");
        assert_eq!(ctx.assets.watcher.watched(), 1, "source shaders are not watched");
        assert_eq!(
            ctx.gfx.load_shader(&name),
            from_source,
            "the source's copy stays cached"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn begin_frame_updates_timing() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(800.0, 600.0));
        ctx.begin_frame(timing(0.5));
        ctx.begin_frame(timing(0.25));
        assert_eq!(ctx.time.frame(), 2);
        assert_eq!(ctx.time.dt(), 0.25);
        assert!((ctx.time.elapsed() - 0.75).abs() < 1e-9);
        assert_eq!(ctx.time.fixed_steps(), 1);
        assert_eq!(ctx.time.fixed_alpha(), 0.25);
    }

    #[test]
    fn fps_is_seeded_then_smoothed() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::ZERO);
        ctx.begin_frame(timing(1.0 / 60.0));
        assert!((ctx.time.fps() - 60.0).abs() < 0.01);
        ctx.begin_frame(timing(1.0 / 30.0));
        assert!(ctx.time.fps() > 30.0 && ctx.time.fps() < 60.0);
    }

    #[test]
    fn draw_without_gpu_queues_sprites() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(800.0, 600.0));
        let tex = Texture::new(0, 16, 8);
        ctx.gfx.draw(tex, Vec2::new(10.0, 20.0));
        ctx.gfx.draw_ex(
            tex,
            Vec2::ZERO,
            DrawParams {
                scale: Vec2::splat(2.0),
                ..Default::default()
            },
        );
        assert_eq!(ctx.gfx.sprite_count(), 2);
        assert_eq!(ctx.render_frame(), FrameStatus::Skipped);
        assert_eq!(ctx.gfx.sprite_count(), 0, "queue is cleared after each frame");
    }

    /// What `render_frame` keeps for the render inspector's history: only
    /// frames the renderer drew. The real coverage is the
    /// `FrameStatus::drew()` mapping that `render_frame` decides with: a
    /// drawn frame needs a renderer, and the renderer needs a window, which
    /// tests don't open (the offscreen GPU tests drive the 3D renderer
    /// directly, without a `Ctx`). The `render_frame()` half below has no
    /// renderer, so its push is skipped before `drew()` is even asked.
    #[test]
    fn only_drawn_frames_enter_the_render_history() {
        for (status, drew) in [
            (FrameStatus::Presented, true),
            (FrameStatus::Offscreen, true),
            (FrameStatus::Occluded, false),
            (FrameStatus::Skipped, false),
        ] {
            assert_eq!(status.drew(), drew, "{status:?}");
        }
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(800.0, 600.0));
        for _ in 0..3 {
            assert_eq!(ctx.render_frame(), FrameStatus::Skipped);
        }
        assert!(ctx.perf.render_history.is_empty(), "no renderer: nothing was drawn");
    }

    /// From `SPRITES_PARALLEL_MIN` sprites on, plain and styled sprites are
    /// written into the draw list from many threads (the `unsafe` extends
    /// of `draw_world_sprites` and `draw_styled_sprites`): every sprite
    /// lands exactly once, in the order of the entities. Runs under Miri.
    #[test]
    fn many_sprites_are_queued_once_each_from_many_threads() {
        use crate::sprite_material::BlendMode;
        let n = SPRITES_PARALLEL_MIN;
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(800.0, 600.0));
        let sprite = Sprite::new(Texture::new(0, 4, 4));
        for i in 0..n {
            let at = Transform2D::at(Vec2::new(i as f32, 0.0));
            ctx.world.spawn((at, sprite));
            let styled = Transform2D::at(Vec2::new(i as f32, 1.0));
            ctx.world.spawn((styled, sprite, BlendMode::Additive));
        }
        // A camera that sees them all.
        ctx.camera.zoom = 800.0 / n as f32;
        ctx.draw_world_sprites();
        let (instances, _) = ctx.gfx.draw_list.finish();
        assert_eq!(instances.len(), 2 * n);
        let at = |i: usize| [(i / 2) as f32, (i % 2) as f32];
        let wrong = (0..2 * n).find(|&i| instances[i].pos != at(i));
        assert_eq!(wrong, None, "each sprite once");
        // One that sees the first few: the others leave no gap.
        ctx.gfx.draw_list.clear();
        ctx.camera.zoom = 80.0;
        ctx.draw_world_sprites();
        let (instances, _) = ctx.gfx.draw_list.finish();
        assert!((20..40).contains(&instances.len()), "{} sprites", instances.len());
        assert!((0..instances.len()).all(|i| instances[i].pos == at(i)));
    }

    #[test]
    fn quit_sets_flag() {
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::ZERO);
        assert!(!ctx.quit_requested());
        ctx.quit();
        assert!(ctx.quit_requested());
    }

    /// Where each corner of a sprite instance lands (unrotated), with the
    /// texture coordinate it shows: what the sprite shader computes.
    fn corners(i: &SpriteInstance) -> Vec<([f32; 2], [f32; 2])> {
        let pivot = [
            crate::render::batch::f16_value(i.pivot[0]),
            crate::render::batch::f16_value(i.pivot[1]),
        ];
        let uv = i.uv.map(|q| f32::from(q) / 65535.0);
        [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]]
            .iter()
            .map(|c: &[f32; 2]| {
                let at = [0, 1].map(|k| i.pos[k] + (c[k] - pivot[k]) * i.size[k]);
                let tex = [0, 1].map(|k| uv[k] + c[k] * uv[k + 2]);
                (at, tex)
            })
            .collect()
    }

    /// The texture coordinate shown at world point `at` (a corner).
    fn shown_at(i: &SpriteInstance, at: [f32; 2]) -> [f32; 2] {
        corners(i)
            .into_iter()
            .find(|(p, _)| (p[0] - at[0]).abs() < 1e-3 && (p[1] - at[1]).abs() < 1e-3)
            .unwrap_or_else(|| panic!("no corner at {at:?}: {:?}", corners(i)))
            .1
    }

    #[test]
    fn flipped_sprites_cover_the_same_quad_with_mirrored_texture_coordinates() {
        let texture = Texture::new(1, 64, 32);
        // Frame (16, 0)..(32, 16) of the sheet, with an off-center pivot.
        let base = Sprite::new(texture)
            .with_region(Rect::new(16.0, 0.0, 16.0, 16.0))
            .with_pivot(glam::vec2(0.25, 1.0));
        let t = Transform2D::at(glam::vec2(100.0, 50.0)).stretched(glam::vec2(2.0, 3.0));
        let plain = sprite_instance(&Resized::default(), &t, &base);
        let (u0, u1, v0, v1) = (0.25, 0.5, 0.0, 0.5);
        // The quad: x from 100 - 0.25 * 32 = 92 to 124, y from 50 - 48 = 2 to 50.
        let (left, right, top, bottom) = (92.0, 124.0, 2.0, 50.0);
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4;
        let check = |s: &Sprite, want: [[f32; 2]; 2]| {
            let i = sprite_instance(&Resized::default(), &t, s);
            let tl = shown_at(&i, [left, top]);
            let br = shown_at(&i, [right, bottom]);
            assert!(
                near(tl, want[0]) && near(br, want[1]),
                "{s:?}: top-left {tl:?}, bottom-right {br:?}"
            );
        };
        // Control: unflipped, the region's top-left shows at the top-left.
        check(&base, [[u0, v0], [u1, v1]]);
        check(&base.with_flip_x(true), [[u1, v0], [u0, v1]]);
        check(&base.with_flip_y(true), [[u0, v1], [u1, v0]]);
        check(&base.with_flip_x(true).with_flip_y(true), [[u1, v1], [u0, v0]]);
        // The region's UV rectangle itself is unchanged: only its direction.
        let flipped = sprite_instance(&Resized::default(), &t, &base.with_flip_x(true));
        assert_eq!(flipped.uv, plain.uv);
        assert_ne!(flipped, plain, "the flip changes the instance");
    }
}
