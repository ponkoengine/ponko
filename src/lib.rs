//! # Ponko
//!
//! Build 2D and 3D games with drawing, input, audio, and an entity system.
//! Follow [Getting started](https://ponko.dev/guide/getting-started.html)
//! to make a game and run it on your machine.
//!
//! ```no_run
//! use ponko::prelude::*;
//!
//! fn main() {
//!     Game::new("My Game", 800, 600)
//!         .setup(|ctx| {
//!             let crab = ctx.gfx.load_texture("crab.png");
//!             let mut pos = vec2(400.0, 300.0);
//!
//!             move |ctx: &mut Ctx| {
//!                 if ctx.input.key_down(Key::Right) { pos.x += 200.0 * ctx.time.dt(); }
//!                 if ctx.input.key_down(Key::Left)  { pos.x -= 200.0 * ctx.time.dt(); }
//!                 if ctx.input.key_pressed(Key::Escape) { ctx.quit(); }
//!                 ctx.gfx.draw(crab, pos);
//!             }
//!         })
//!         .run();
//! }
//! ```
//!
//! Start with `use ponko::prelude::*;`, then add dimension and service modules as needed.
//!
//! ## Where things are
//!
//! - [`prelude`]: what a typical game needs, in one import.
//! - [`game`]: [`Game`](game::Game), the builder that sets up and runs a
//!   game, its systems and phases; `Ctx`, the per-frame context, is in the prelude.
//! - [`d2`] and `d3` (feature `3d`): 2D and 3D drawing, cameras, scenes and
//!   models; `terrain` and `roads` (feature `3d`) and [`tilemap`] for worlds.
//! - The ECS: entities, components, queries and resources live on the
//!   game's world (`ctx.world`), with systems added on [`Game`](game::Game);
//!   [`events`] carries messages between systems, [`systems`] holds the
//!   engine's built-in systems and [`schedule`] explains which run together.
//! - [`math`]: vectors, quaternions and matrices (glam's types).
//! - [`input`] and [`actions`]: keys, mouse, gamepads and rebindable actions.
//! - [`ui`] and [`text`]: the retained UI, fonts and text layout.
//! - [`audio`]: sound effects and music.
//! - [`d2`] and `d3`: the types of each dimension, physics among them
//!   (features `physics` and `physics3d`); [`nav`] and [`flow`] for
//!   pathfinding and navigation meshes.
//! - [`assets`] and [`streaming`]: asset files, GPU asset loading with
//!   budgets, background jobs and streaming big worlds.
//! - [`net`]: networking: lockstep, messages and snapshot replication.
//! - [`perf`], [`diagnostics`] and [`render`]: frame profiling, ECS
//!   diagnostics and renderer statistics.
//! - [`reflect`] and [`scenario`]: components by name as JSON, and scripted
//!   input for gameplay tests, for tools and AI agents.
//!
//! ## Features
//!
//! - `window` (default): a window and GPU rendering (winit + wgpu). Without
//!   it the engine is simulation only: `Game::run_headless` works, drawing
//!   calls do nothing, `Game::run` panics. For simulation servers and CI,
//!   with a much smaller build.
//! - `audio` (default): sound through kira; without it sounds are silent.
//! - `inspector` (default): the in-game inspector overlay (egui), opened
//!   with the backquote key. On in debug builds; see `Game::inspector`.
//! - `gamepad` (default): gamepads through gilrs (the browser's own on the web); without it
//!   `Input::gamepads` is always empty. On Linux it needs libudev headers.
//! - `profiling`: per-system scopes for `puffin_viewer`. (Not needed for
//!   [`profile_scope!`], [`Perf::report`](perf::Perf::report) or [`CountingAllocator`](ponko::perf::CountingAllocator), which
//!   are always built in and cost one atomic load while profiling is off.)
//! - `hotpatch`: change system code while the game runs. `ponko run --hot`
//!   and the editor turn it on by themselves.
//! - `3d`: meshes, materials, glTF models, a perspective camera, lights and
//!   shadows, drawn under the 2D layer (`ponko::d3`, `ctx.scene3d`).
//! - `navmesh`: navigation meshes for 3D (Recast baking and Detour path and
//!   crowd queries, in pure Rust). Turns on `3d`.
//! - `physics`: 2D physics with rapier (`Game::physics`).
//! - `physics3d`: 3D physics with rapier (`Game::physics3d`): bodies,
//!   colliders (heightfield terrain too), queries, a character controller and
//!   raycast-wheel vehicles. Turns on `3d`.
//! - `physics-determinism`: physics with bit-identical results on every
//!   platform (for lockstep and replays), a little slower. Turns on `physics`.
//! - `control-env`: a release build honors `PONKO_CONTROL=1` and opens the
//!   control endpoint for tools (debug builds always do). Off, a release build
//!   opens it only when the game calls `Game::control_endpoint(true)`.
//! - `accessibility`: screen readers read and operate the retained UI of the
//!   game's window (`ui::UiAccessAdapter`), through AccessKit: macOS
//!   (VoiceOver), Windows (UI Automation: Narrator, NVDA) and Linux (AT-SPI:
//!   Orca). On the web it builds and does nothing. Needs `window`.
//! - `steam`: lockstep and byte messages over Steam's relays and lobbies
//!   (`Lockstep::steam_host`, `net::SteamClient`), and the store's services:
//!   achievements, stats, cloud saves, rich presence, the overlay and the
//!   Deck's text input (`steam::Steam`); the raw `steamworks` crate is
//!   `ponko::net::unstable_steamworks`, outside the versions.
//! - `bench-internals`: **unstable** benchmark drivers for the engine's own
//!   benchmark crate. Not part of the API; they change in any release.
//!
//! What a 0.x release may change, and what it keeps, is in
//! [STABILITY.md](https://github.com/ponkoengine/ponko/blob/main/STABILITY.md).

#![warn(missing_docs)]
// docs.rs: "Available on crate feature X only" on feature-gated items.
#![cfg_attr(docsrs, feature(doc_cfg))]
// Without a window, the code that only the window loop calls is unused.
#![cfg_attr(not(feature = "window"), allow(dead_code))]
// Hooks and helpers of the GPU tests, in a test build without them.
#![cfg_attr(all(test, not(feature = "gpu-tests")), allow(dead_code, unused_imports))]
// Whether the renderer's texture tables are `Send + Sync` is proven through
// wgpu's internals, deeper than the default limit of 128 (newer compilers
// warn about it: `recursion_depth_exceeding_limit`).
#![recursion_limit = "256"]

// `#[derive(Component)]` names the trait `::ponko::prelude::Component`, in
// this crate too; tests also include example files as they are.
extern crate self as ponko;
pub(crate) use ponko_reflect::schema;
#[cfg(feature = "3d")]
#[macro_use(with_fields)]
extern crate ponko_render;

/// `literal!(MaterialDesc { color, ..Default::default() })`: a struct literal
/// of a `#[non_exhaustive]` type of `ponko_render`, which only that crate can
/// write as one: the fields are set one by one on what follows the `..`.
#[allow(unused_macros)]
macro_rules! literal {
    ($($ty:ident)::+ { $($field:ident $(: $value:expr)?,)* ..$base:expr }) => {{
        #[allow(unused_mut, clippy::needless_update)]
        let mut it: $($ty)::+ = $base;
        $(literal!(@set it $field $(: $value)?);)*
        it
    }};
    (@set $it:ident $field:ident) => { $it.$field = $field; };
    (@set $it:ident $field:ident : $value:expr) => { $it.$field = $value; };
}

// First, so the page of `Graphics` starts with everyday drawing and loading:
// rustdoc lists `impl` blocks in the order of the modules.
pub mod gfx;
#[cfg(feature = "3d")]
mod three;

/// For the editor.
#[doc(hidden)]
pub use ponko_base::csv;
#[doc(hidden)]
pub use ponko_base::profile_scope;
pub(crate) use ponko_base::{alloc_count, frame_pool, scope};

pub mod anim;
#[cfg(feature = "3d")]
pub mod blocks;
pub mod d2;
#[cfg(feature = "3d")]
pub mod d3;
pub mod nav;
#[cfg(feature = "3d")]
pub mod origin;
#[cfg(feature = "3d")]
pub mod planet;
pub mod prelude;
#[cfg(feature = "3d")]
pub mod roads;
#[cfg(feature = "3d")]
pub mod terrain;
#[cfg(feature = "3d")]
pub mod water;

pub mod access;
pub mod actions;
pub mod ai;
pub mod aseprite;
mod asset_cache;
pub mod assets;
pub mod attach;
pub mod audio;
mod away;
pub mod camera;
mod camera2d;
#[cfg(feature = "clips")]
pub mod clips;
#[cfg(any(feature = "physics", feature = "physics3d"))]
pub mod collision;
pub mod color;
#[cfg(feature = "compressed-textures")]
pub(crate) mod compressed;
pub mod console;
mod control;
pub mod rewind;
pub use control::{endpoint, features};
pub mod crash;
mod ctx;
pub mod day;
pub mod debug;
pub mod device;
pub mod diagnostics;
mod draw_space;
mod ecs;
mod edit2d;
#[cfg(feature = "3d")]
mod edit3d;
#[cfg_attr(not(feature = "inspector"), allow(dead_code))] // the tools' ways in are the inspector's
mod editor;
#[cfg(all(feature = "embed", not(target_arch = "wasm32")))]
pub mod embed;
pub mod error;
pub mod events;
pub mod flow;
pub mod fog;
mod formation;
/// Forces the engine's passes with a size threshold to share their work out
/// or not, for threshold sweeps. Unstable (`bench-internals`).
#[doc(hidden)]
#[cfg(feature = "bench-internals")]
pub mod bench_sharing {
    pub use crate::frame_pool::{Sharing, set_sharing, shared_runs};

    /// The time a hierarchy level must project to on the calling thread to
    /// be shared out, in nanoseconds.
    pub fn hierarchy_budget_ns() -> u64 {
        crate::hierarchy::SERIAL_BUDGET_NS as u64
    }

    /// The fewest 2D skeletons whose drawing is shared out.
    pub fn skeletons_from() -> usize {
        crate::skeleton2d::draw::PARALLEL_MIN
    }

    /// Whether this build allocates from one heap per thread (a web build
    /// with threads and `--cfg ponko_web_thread_heaps`).
    pub fn per_thread_allocator() -> bool {
        cfg!(all(
            target_arch = "wasm32",
            target_feature = "atomics",
            ponko_web_thread_heaps
        ))
    }

    /// The fewest 3D characters whose moves are shared out.
    #[cfg(feature = "physics3d")]
    pub fn characters_from() -> usize {
        crate::physics3d_impl::CHARACTERS_PARALLEL_FROM
    }
}
pub mod game;
// The built-in controllers on the desktop: gilrs.
#[cfg(all(feature = "gamepad", not(target_arch = "wasm32")))]
mod gamepad;
// The second desktop backend: SDL 3's gamepads (feature `gamepad-sdl`), and
// its tests with a scripted device layer in every test build.
#[cfg(any(test, all(feature = "gamepad-sdl", not(target_arch = "wasm32"))))]
mod gamepad_sdl;
// The calls into SDL for it.
#[cfg(all(feature = "gamepad-sdl", not(target_arch = "wasm32")))]
mod gamepad_sdl_sys;
// The built-in controllers of every web build (and its tests, natively): the
// browser's gamepads, read by the engine itself.
mod frame_times;
#[cfg(all(feature = "gamepad", any(test, target_arch = "wasm32")))]
mod gamepad_web;
pub mod handle;
pub mod hierarchy;
pub mod moving_platform;
pub mod path;
#[cfg(feature = "physics3d")]
mod roofs;
pub mod smooth;
// Rumble through the browser's `vibrationActuator`, for `gamepad_web`.
#[cfg(all(feature = "gamepad", any(test, target_arch = "wasm32")))]
mod web_rumble;

/// Raw handle ids, for the engine's own language bindings (`ponko_ffi`),
/// whose C handles are plain ids. **Not part of the API**: hidden, unstable,
/// and changed or removed in any release without notice. Games never need
/// it: handles come from the engine, and a made-up id names nothing, or
/// something else.
#[doc(hidden)]
pub mod __ffi {
    use crate::handle::raw::RawHandle;

    /// The id inside a handle of one id. Unstable (see the [module](self)).
    #[must_use]
    pub fn id<H: RawHandle>(handle: H) -> u32 {
        handle.raw_id()
    }

    /// A handle from an id from [`id`]. Sizes and lengths read 0; check it
    /// with `Ctx::is_live` before trusting it. Unstable (see the
    /// [module](self)).
    #[must_use]
    pub fn from_id<H: RawHandle>(id: u32) -> H {
        H::from_raw_id(id)
    }

    /// The first system named `name` (in phase order), for removal by
    /// name. Unstable (see the [module](self)).
    #[must_use]
    pub fn system_named(game: &crate::game::Game, name: &str) -> Option<crate::game::SystemId> {
        game.system_named(name)
    }

    /// The render target that `texture` (a C `PonkoTexture`) is. The caller
    /// checks it is one first (`Graphics::is_render_target`). Unstable.
    #[cfg(feature = "3d")]
    #[must_use]
    pub fn render_target(texture: crate::texture::Texture) -> crate::render::RenderTarget {
        crate::render::RenderTarget::from_texture(texture)
    }

    /// The id inside a [`Readback`](crate::render::Readback). Unstable.
    #[cfg(feature = "3d")]
    #[must_use]
    pub fn readback_id(read: crate::render::Readback) -> u32 {
        read.id
    }

    /// A [`Readback`](crate::render::Readback) from an id from
    /// [`readback_id`]; one the game didn't make reads as used up.
    /// Unstable.
    #[cfg(feature = "3d")]
    #[must_use]
    pub fn readback(id: u32) -> crate::render::Readback {
        crate::render::Readback { id }
    }

    /// The slot bits of a mesh's, GPU buffer's or collision mesh's id: the
    /// bits above count how often the slot was given out. Unstable.
    #[cfg(feature = "3d")]
    pub const SLOT_MASK: u32 = ponko_base::slots::INDEX_MASK;
}
pub mod captions;
#[cfg(all(feature = "hotpatch", not(target_arch = "wasm32")))]
mod hot;
mod hot_reload;
pub mod input;
pub mod interact;
pub mod inventory;
pub mod locale;
pub mod look;
pub mod math;
pub mod messages;
#[cfg_attr(not(feature = "3d"), allow(dead_code))] // the game's limit is for 3D textures
mod mip_limit;
pub mod mods;
pub mod options;
pub mod pointer;

pub mod import;
#[cfg(feature = "inspector")]
mod inspector;
pub mod level_memory;
mod light2d;
mod logs;
mod material_file;
mod material_load;
mod nav2d;
#[cfg(feature = "navmesh")]
mod nav3d;
pub mod net;
mod shader_api;
/// Entry points for the fuzz targets in `fuzz/` that reach internals (built
/// with `--cfg fuzzing`, as `cargo fuzz` does). Not part of the API.
#[cfg(fuzzing)]
#[doc(hidden)]
pub mod __fuzz {
    pub use crate::assets::fuzz_texture as texture;
    #[cfg(feature = "audio")]
    pub use crate::audio::fuzz_sound as sound;
    #[cfg(all(feature = "audio", feature = "video"))]
    pub use crate::audio::fuzz_webm_audio as webm_audio;
    pub use crate::control::fuzz_requests as control_requests;
    #[cfg(feature = "navmesh")]
    pub use crate::nav3d::fuzz_navmesh as navmesh;
    pub use crate::net::fuzz::{lockstep_packets, message_packets, replication_packets};
}
mod orders;
pub mod particles;
mod particles2d;

mod jobs;
pub mod perf;
mod perf_report;
#[cfg(feature = "physics")]
mod physics;
// The 3D physics itself; its public names are in `d3`.
#[cfg(feature = "physics3d")]
#[path = "physics3d/mod.rs"]
mod physics3d_impl;
#[cfg(any(feature = "physics", feature = "physics3d"))]
mod physics_links;
#[cfg(any(feature = "physics", feature = "physics3d"))]
mod physics_walls;
mod platform;
// Windows beside each other and a folder of edits: not in a browser.
mod backdrop;
pub mod bag;
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
mod played;
mod post2d;
pub mod problem_reports;
mod profiler;
pub mod project;
#[cfg(any(all(target_arch = "wasm32", feature = "window"), test))]
mod query;
pub mod random;
pub mod reflect;
pub mod render;
mod residency;
pub mod scenario;
mod scene;
pub mod schedule;
pub mod sequence;
pub mod server;
pub mod settings;
pub mod sheet;
#[cfg(all(feature = "embed", not(target_arch = "wasm32")))]
pub mod shown;
#[cfg(all(feature = "window", not(feature = "embed"), not(target_arch = "wasm32")))]
mod shown;
pub mod skeleton2d;
mod slow_frames;
pub mod spatial;
mod sprite_mask;
mod sprite_material;
mod sprite_slice;
mod stand_in;
pub mod state;
#[cfg(feature = "steam")]
pub mod steam;
pub mod storage;
pub mod streaming;
mod suggest;
/// For the editor.
#[doc(hidden)]
pub use suggest::suggestions;
pub mod system_view;
pub mod systems;
pub mod table;
pub mod text;
mod text2d;
pub mod texture;
pub mod tilemap;
mod time;
pub mod timeline;
pub mod timers;
pub mod tween;
pub mod ui;
#[cfg(feature = "video")]
pub mod video;
pub mod visibility;
#[cfg(all(target_arch = "wasm32", feature = "window"))]
pub mod web;
// Worker threads for web builds compiled with atomics (the guide's
// "Threads on the web").
#[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
mod web_threads;
// One heap per thread for web builds with threads that ask for it with
// `--cfg ponko_web_thread_heaps` (see the module).
#[cfg(all(target_arch = "wasm32", target_feature = "atomics", ponko_web_thread_heaps))]
mod web_alloc;

/// The whole ECS crate ([`ponko_ecs`]), for advanced use: component ids,
/// read-only world views, the dynamic and C path ([`World::raw`](ponko_ecs::World::raw)), chunks
/// and archetypes. Games normally need only the ECS types in the prelude.
/// See the [ECS guide](https://ponko.dev/guide/ecs.html) for examples.
///
/// **Maturity: tested**, from the guide chapter `ecs.md`. Game: Coin Dash and Ember Hop, packaged
/// and played by the list of checks (recorded on macOS). Tests: `crates/ponko_ecs/tests`, and its
/// unsafe code under Miri. Platforms: Linux, macOS and Windows, headless (the workspace tests in
/// the list of checks). Graphics: not involved. Missing: a run on Linux and Windows recorded under
/// `check-results/` for this release (#500, #528); the level is tested until it lands (#474).
pub mod ecs_core {
    #[doc(no_inline)]
    pub use ponko_ecs::*;
}

pub mod window;
pub mod wipe;
