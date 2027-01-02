//! The C ABI of Ponko; `include/ponko.h` is generated from it and
//! `include/ponko.hpp` wraps it for C++.
//!
//! Handles are confined to the thread that made them, except inside
//! `ponko_query_par` callbacks, which run on many threads and may only touch
//! their chunk, read-only context values and spatial queries. Callers supply
//! valid, suitably aligned memory; null pointers are diagnosed, but dangling,
//! forged, overlapping, or undersized memory is a caller error. Components
//! made from C must be memcpy-safe. Callbacks must return normally: neither
//! C++ exceptions nor Rust panics may cross the C ABI. Chunk memory is
//! borrowed only until its callback returns.
//!
//! The guide's [C and C++ chapter](https://ponko.dev/guide/c-cpp.html) shows
//! how to build and link the library and how to use the C++ wrapper; this
//! reference documents each C function, its ownership rules and its errors.
//! Functions return a [`PonkoStatus`]; after a failure,
//! [`ponko_last_error`] gives the message.
//!
//! ```
//! use ponko_ffi::{ponko_world_new, ponko_world_free, PonkoStatus};
//! let world = ponko_world_new();
//! assert!(!world.is_null());
//! unsafe { assert_eq!(ponko_world_free(world), PonkoStatus::PONKO_OK); }
//! ```

#![warn(missing_docs)]
// docs.rs: "Available on crate feature X only" on feature-gated items.
#![cfg_attr(docsrs, feature(doc_cfg))]
// A default and then the fields that differ: what reads best here.
#![allow(clippy::field_reassign_with_default)]

mod access;
mod actions;
mod ai;
mod ai_columns;
mod ai_world;
mod animator;
mod asset_groups;
mod asset_sources;
mod attach;
mod attach3d;
mod audio2d;
mod audio3d;
mod audio_mixer;
mod audio_music;
mod away;
mod changes;
mod class_objects;
mod console;
mod contacts3d;
mod controllers;
mod ctx;
mod dimensions;
mod filters;
mod flow;
mod fog;
mod game;
mod gltf_scenes;
mod grid;
mod handles;
mod hdr_output;
mod timers;
mod toasts;
pub use class_objects::*;
pub use hdr_output::*;
mod day;
mod headless_ui;
mod hierarchy;
mod joints;
mod joysticks;
mod keys;
mod level_began;
mod levels;
mod lights2d;
mod loaders;
mod lobby;
mod media;
mod messages;
mod mod_code;
mod mods;
mod morph;
mod nav3d;
mod net;
mod particles;
mod particles2d;
mod perf;
mod physics;
mod physics3d;
mod physics3d_stream;
mod physics_pause;
mod queries2d;
mod queries3d;
mod rtc;
mod states;
mod surfaces;
mod wipe;
// After `physics3d`: it uses the collision mesh struct, which the header defines there.
mod collision_files;
mod hit_zones;
mod players;
mod prefab;
mod pressed;
mod query_cache;
mod ragdoll;
mod reflect;
mod replicate;
mod replication;
mod required;
mod residency;
mod resources;
mod rewind;
mod save_migrations;
mod saves;
pub use dimensions::*;
pub use surfaces::*;
mod interact;
mod large_terrain;
mod origin;
mod pointer;
mod post2d;
mod scenario;
mod scene;
mod shader_status;
mod skeleton2d;
mod skin;
mod sounds_ended;
mod sounds_started;
mod sprite_mask;
mod sprite_material;
mod sprite_slice;
mod steam;
mod steam_leaderboards;
mod steam_lobby;
mod steam_services;
mod stencil;
mod storage;
mod stream;
mod strips;
mod terrain_files;
mod text2d;
mod text3d;
mod three;
// After `three`: it uses the quality struct, which the header defines there.
mod gpu;
// After `three`: it uses the instance batch handle, which the header defines there.
mod instance_cells;
// After `three` and `skin`: it uses the mesh, vector and clip types they define.
mod crowd;
// After `three`: it uses the mesh data and vector types it defines.
mod far_cells;
mod sequences;
mod tiles;
mod timelines;
mod tweens;
mod types;
mod ui_access;
mod ui_animation;
pub use ui_animation::*;
mod ui_cards;
pub use ui_cards::*;
mod ui_files;
pub use ui_files::*;
mod ui_focus_hud;
mod ui_navigation;
mod ui_panel3d;
mod ui_pins;
mod ui_retained;
mod ui_rich;
mod ui_widgets;
pub use ui_widgets::*;
mod car;
mod vehicle3d;
// Bindings of 0.2 (#387).
mod action_lookup;
mod audio_curves;
mod builtins;
mod diagnostics;
mod lists;
mod lod;
mod scene_passes;
mod storage_slots;
mod ui_immediate;
// Text shaping, font fallback and system fonts (#409).
mod text_shaping;
// Bindings of 0.3.
mod buffer_motion;
mod motion;
mod quality;
// Reading GPU buffers and render targets back (#699).
mod readback;
// IME composition (#410).
mod image_limits;
mod ime;
// Key labels on the player's keyboard layout (gl#237).
mod key_labels;
// Localization (#411).
mod locale;
// Debug drawing (#29).
mod debug;
// Versioned descriptors, retargeting and prediction (gl#18). Last: they use
// structs the header defines in the modules above.
mod collision_ex;
mod collision_layers;
mod descriptors;
mod descriptors_render;
mod effect_files;
mod prediction;
mod retarget;
// Camera rigs and screen/world conversion (gl#30); versioned descriptors.
mod aseprite;
mod camera_rigs;
mod viewports;
// Touch input, gestures and on-screen controls (gl#61).
mod touch;
mod touch_layout;
// The water kit: lakes, rivers, seas and buoyancy (gl#51).
mod water;
// Native API parity, round 4 (gl#122): hooks, sky kit, video, baking,
// replication inputs and events, crowd clips, touch scenarios, nav views.
mod component_hooks;
mod crowd_clips;
mod lightmap_bake;
mod nav_view;
mod replication_raw;
mod scenario_touch;
mod scene_lighting;
mod sky_kit;
// Where the light shafts are marched (#736).
mod light_shafts;
mod video;
// Native API parity, round 5 (gl#157): crash reports and sliced loaders.
mod crash;
mod rollback;
mod slice_loaders;
pub use access::*;
pub use actions::*;
pub use ai::*;
pub use ai_columns::*;
pub use ai_world::*;
pub use animator::*;
pub use component_hooks::*;
pub use controllers::*;
pub use crash::*;
pub use crowd_clips::*;
pub use debug::*;
pub use image_limits::*;
pub use ime::*;
pub use joysticks::*;
pub use key_labels::*;
pub use light_shafts::*;
pub use lightmap_bake::*;
pub use locale::*;
pub use nav_view::*;
pub use replication_raw::*;
pub use rewind::*;
pub use rollback::*;
pub use scenario_touch::*;
pub use scene_lighting::*;
pub use skeleton2d::*;
pub use sky_kit::*;
pub use slice_loaders::*;
pub use states::*;
pub use video::*;
pub use wipe::*;
/// Counts the library's heap allocations while profiling is on (one atomic
/// load per allocation otherwise), so a C or C++ game's reports show how many
/// the engine makes. A Rust program that links this crate as a library and
/// wants its own allocator should depend on the engine instead.
#[global_allocator]
static ALLOCATOR: ponko::perf::CountingAllocator = ponko::perf::CountingAllocator;

pub use action_lookup::*;
pub use aseprite::*;
pub use asset_groups::*;
pub use asset_sources::*;
pub use attach::*;
pub use attach3d::*;
pub use audio_curves::*;
pub use audio_mixer::*;
pub use audio_music::*;
pub use audio2d::*;
pub use audio3d::*;
pub use away::*;
pub use buffer_motion::*;
pub use builtins::*;
pub use camera_rigs::*;
pub use car::*;
pub use changes::*;
pub use collision_ex::*;
pub use collision_files::*;
pub use collision_layers::*;
pub use console::*;
pub use contacts3d::*;
pub use crowd::*;
pub use ctx::*;
pub use day::*;
pub use descriptors::*;
pub use descriptors_render::*;
pub use diagnostics::*;
pub use effect_files::*;
pub use far_cells::*;
pub use filters::*;
pub use flow::*;
pub use fog::*;
pub use game::*;
pub use gltf_scenes::*;
pub use gpu::*;
pub use grid::*;
pub use handles::*;
pub use headless_ui::*;
pub use hierarchy::*;
pub use hit_zones::*;
pub use instance_cells::*;
pub use interact::*;
pub use joints::*;
pub use keys::*;
pub use large_terrain::*;
pub use level_began::*;
pub use levels::*;
pub use lights2d::*;
pub use lists::*;
pub use loaders::*;
pub use lobby::*;
pub use lod::*;
pub use media::*;
pub use messages::*;
pub use mod_code::*;
pub use mods::*;
pub use morph::*;
pub use motion::*;
pub use nav3d::*;
pub use net::*;
pub use origin::*;
pub use particles::*;
pub use particles2d::*;
pub use perf::*;
pub use physics::*;
pub use physics_pause::*;
pub use physics3d::*;
pub use physics3d_stream::*;
pub use players::*;
pub use pointer::*;
pub use post2d::*;
pub use prediction::*;
pub use prefab::*;
pub use pressed::*;
pub use quality::*;
pub use queries2d::*;
pub use queries3d::*;
pub use query_cache::*;
pub use ragdoll::*;
pub use readback::*;
pub use reflect::*;
pub use replicate::*;
pub use replication::*;
pub use required::*;
pub use residency::*;
pub use resources::*;
pub use retarget::*;
pub use rtc::*;
pub use save_migrations::*;
pub use saves::*;
pub use scenario::*;
pub use scene::*;
pub use scene_passes::*;
pub use sequences::*;
pub use shader_status::*;
pub use skin::*;
pub use sounds_ended::*;
pub use sounds_started::*;
pub use sprite_mask::*;
pub use sprite_material::*;
pub use sprite_slice::*;
pub use steam::*;
pub use steam_leaderboards::*;
pub use steam_lobby::*;
pub use steam_services::*;
pub use stencil::*;
pub use storage::*;
pub use storage_slots::*;
pub use stream::*;
pub use strips::*;
pub use terrain_files::*;
pub use text_shaping::*;
pub use text2d::*;
pub use text3d::*;
pub use three::*;
pub use tiles::*;
pub use timelines::*;
pub use timers::*;
pub use toasts::*;
pub use touch::*;
pub use touch_layout::*;
pub use tweens::*;
pub use types::*;
pub use ui_access::*;
pub use ui_focus_hud::*;
pub use ui_immediate::*;
pub use ui_navigation::*;
pub use ui_panel3d::*;
pub use ui_pins::*;
pub use ui_retained::*;
pub use ui_rich::*;
pub use vehicle3d::*;
pub use viewports::*;
pub use water::*;

use ponko::d2::Sprite;
use ponko::d2::Transform as Transform2D;
use ponko::spatial::spatial_key;
use ponko_ecs::{ComponentId, Entity, World};
use std::alloc::Layout;
use std::any::TypeId;
use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::LocalKey;

/// Result of an ABI operation. Inspect `ponko_last_error` on failure.
/// ```
/// assert_eq!(ponko_ffi::PonkoStatus::PONKO_OK as u32, 0);
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoStatus {
    /// Operation succeeded.
    PONKO_OK = 0,
    /// An argument, component id, or layout was invalid.
    PONKO_INVALID_ARGUMENT = 1,
    /// The entity or its requested component does not exist.
    PONKO_NOT_FOUND = 2,
    /// A callback currently borrows this world, or free targeted a borrowed handle.
    PONKO_BUSY = 3,
    /// Rust caught a panic. No unwind crossed the ABI.
    PONKO_PANIC = 4,
    /// This machine or build can't do it: no usable GPU or graphics
    /// device, no window or event loop, or a feature this build lacks.
    /// `ponko_game_run` returns it when the game can't start here (Rust's
    /// `Game::try_run` failing with `ErrorKind::Unsupported`), so a
    /// launcher can show its own message or fall back.
    PONKO_UNSUPPORTED = 5,
}
use PonkoStatus::*;

/// Opaque world handle. Never copy, dereference, or free it yourself.
/// ```
/// let handle = ponko_ffi::ponko_world_new();
/// unsafe { ponko_ffi::ponko_world_free(handle); }
/// ```
pub struct PonkoWorld {
    world: *mut World,
    /// Set while an operation (or a query callback) uses the world.
    busy: AtomicBool,
    /// Set while a parallel query runs: commands are off then (one queue, many threads).
    parallel: AtomicBool,
    owned: bool,
}

/// A component value copied into the world; `size` must match registration.
/// A non-null readable pointer is required even for a zero-sized value.
/// ```
/// let byte = 1u8;
/// let value = ponko_ffi::PonkoValue { component: 0, data: (&byte as *const u8).cast(), size: 1 };
/// assert_eq!(value.size, 1);
/// ```
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PonkoValue {
    /// World-local registered component id.
    pub component: u32,
    /// Readable component bytes, not overlapping world storage.
    pub data: *const c_void,
    /// Exact registered component size (`sizeof(PonkoSprite)` for sprites).
    pub size: usize,
}

/// Borrowed archetype columns in query order. Valid only during the callback.
/// Column elements are tightly packed with the registered size as their stride.
/// ```
/// assert!(std::mem::size_of::<ponko_ffi::PonkoChunk>() >= 4 * std::mem::size_of::<usize>());
/// ```
#[repr(C)]
pub struct PonkoChunk {
    /// Number of rows.
    pub count: usize,
    /// Number of columns, in the requested component order.
    pub column_count: usize,
    /// Array of mutable column pointers; never retain it after the callback.
    pub columns: *const *mut c_void,
    /// The entity of each row.
    pub entities: *const PonkoEntity,
    /// Where row 0 is in the whole query: rows are numbered `0..total` in
    /// the same order every time, so a parallel query can fill row
    /// `first + i` of a buffer sized to the query's count.
    pub first: usize,
}

/// Callback invoked for each nonempty matching archetype (or slice of one,
/// for `ponko_query_par`). Must return normally.
/// ```
/// let callback: ponko_ffi::PonkoQueryFn = None;
/// assert!(callback.is_none());
/// ```
pub type PonkoQueryFn = Option<unsafe extern "C" fn(*const PonkoChunk, *mut c_void)>;

/// What kind of failure the last failed call on this thread was
/// ([`ponko_last_error_kind`]), the C side of Rust's `ponko::prelude::ErrorKind`. A
/// failing call still returns its [`PonkoStatus`] as before; this says more
/// about why. New kinds can be added in a minor release, so a `switch` on it
/// needs a `default:` case.
/// ```
/// assert_eq!(ponko_ffi::PonkoErrorKind::PONKO_ERROR_NOT_FOUND as u32, 1);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(non_camel_case_types)]
pub enum PonkoErrorKind {
    /// No call on this thread has failed yet.
    PONKO_ERROR_NONE = 0,
    /// No such file in `assets/`, or no such named thing.
    PONKO_ERROR_NOT_FOUND = 1,
    /// The file exists but couldn't be read or written.
    PONKO_ERROR_IO = 2,
    /// The bytes aren't an image, font, sound, model or text this engine reads.
    PONKO_ERROR_DECODE = 3,
    /// A shader didn't compile; `ponko_last_error()` has the compiler's log.
    PONKO_ERROR_SHADER = 4,
    /// The GPU or the build lacks something this needs.
    PONKO_ERROR_UNSUPPORTED = 5,
    /// A handle this game didn't make, or that was freed.
    PONKO_ERROR_BAD_HANDLE = 6,
    /// JSON that doesn't parse or doesn't fit the type.
    PONKO_ERROR_JSON = 7,
    /// More than the engine allows.
    PONKO_ERROR_LIMIT = 8,
    /// An argument outside what the call accepts.
    PONKO_ERROR_INVALID = 9,
    /// Anything else: a borrowed world, a caught panic, a kind newer than
    /// this header.
    PONKO_ERROR_OTHER = 10,
    /// The GPU stopped while the game ran (`PONKO_WINDOW_EVENT_GPU_LOST`);
    /// `ponko_last_error()` says why.
    PONKO_ERROR_GPU_LOST = 11,
    /// A connection failed or isn't there: the port is taken, the address is
    /// unknown or refuses, or the peer isn't connected.
    PONKO_ERROR_NETWORK = 12,
}
impl From<ponko::prelude::ErrorKind> for PonkoErrorKind {
    fn from(kind: ponko::prelude::ErrorKind) -> Self {
        use ponko::prelude::ErrorKind as K;
        match kind {
            K::NotFound => PonkoErrorKind::PONKO_ERROR_NOT_FOUND,
            K::Io => PonkoErrorKind::PONKO_ERROR_IO,
            K::Decode => PonkoErrorKind::PONKO_ERROR_DECODE,
            K::Shader => PonkoErrorKind::PONKO_ERROR_SHADER,
            K::Unsupported => PonkoErrorKind::PONKO_ERROR_UNSUPPORTED,
            K::BadHandle => PonkoErrorKind::PONKO_ERROR_BAD_HANDLE,
            K::Json => PonkoErrorKind::PONKO_ERROR_JSON,
            K::Limit => PonkoErrorKind::PONKO_ERROR_LIMIT,
            K::Invalid => PonkoErrorKind::PONKO_ERROR_INVALID,
            K::GpuLost => PonkoErrorKind::PONKO_ERROR_GPU_LOST,
            K::Network => PonkoErrorKind::PONKO_ERROR_NETWORK,
            _ => PonkoErrorKind::PONKO_ERROR_OTHER,
        }
    }
}

/// The kind a failure with `status` and no `ponko::prelude::Error` behind it gets.
pub(crate) fn kind_of_status(status: PonkoStatus) -> PonkoErrorKind {
    match status {
        PONKO_OK => PonkoErrorKind::PONKO_ERROR_NONE,
        PONKO_INVALID_ARGUMENT => PonkoErrorKind::PONKO_ERROR_INVALID,
        PONKO_NOT_FOUND => PonkoErrorKind::PONKO_ERROR_NOT_FOUND,
        PONKO_BUSY | PONKO_PANIC => PonkoErrorKind::PONKO_ERROR_OTHER,
        PONKO_UNSUPPORTED => PonkoErrorKind::PONKO_ERROR_UNSUPPORTED,
    }
}

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::default();
    static LAST_ERROR_KIND: std::cell::Cell<PonkoErrorKind> = const { std::cell::Cell::new(PonkoErrorKind::PONKO_ERROR_NONE) };
    static LAST_ERROR_PATH: RefCell<CString> = RefCell::default();
}

/// A failed call: its status, message, kind and (for a `ponko::prelude::Error` about
/// an asset) the asset's path.
pub(crate) struct Failure(
    PonkoStatus,
    std::borrow::Cow<'static, str>,
    PonkoErrorKind,
    Option<String>,
);
pub(crate) fn error(status: PonkoStatus, message: &'static str) -> Failure {
    Failure(status, message.into(), kind_of_status(status), None)
}
pub(crate) fn invalid(message: &'static str) -> Failure {
    error(PONKO_INVALID_ARGUMENT, message)
}

/// What [`invalid_owned`] takes: a message, or a `ponko::prelude::Error` (its
/// message, without the `ponko:` prefix, and its kind).
pub(crate) trait FailureMessage {
    fn into_parts(self) -> (String, PonkoErrorKind, Option<String>);
}
impl FailureMessage for String {
    fn into_parts(self) -> (String, PonkoErrorKind, Option<String>) {
        (self, PonkoErrorKind::PONKO_ERROR_INVALID, None)
    }
}
impl FailureMessage for ponko::prelude::Error {
    fn into_parts(self) -> (String, PonkoErrorKind, Option<String>) {
        let kind = self.kind().into();
        let path = self.path().map(str::to_owned);
        (String::from(self), kind, path)
    }
}

/// An invalid-argument failure (`PONKO_INVALID_ARGUMENT`, as these calls
/// always returned) with `message`; a `ponko::prelude::Error` also sets
/// [`ponko_last_error_kind`] to its kind.
pub(crate) fn invalid_owned(message: impl FailureMessage) -> Failure {
    let (message, kind, path) = message.into_parts();
    Failure(PONKO_INVALID_ARGUMENT, message.into(), kind, path)
}
/// A `ponko::prelude::Error` as a failure whose status follows its kind:
/// `PONKO_NOT_FOUND` for a missing asset, `PONKO_INVALID_ARGUMENT` otherwise.
/// For calls added with the `try_` loaders; older calls keep their status.
pub(crate) fn engine_error(e: ponko::prelude::Error) -> Failure {
    let status = if e.kind() == ponko::prelude::ErrorKind::NotFound {
        PONKO_NOT_FOUND
    } else {
        PONKO_INVALID_ARGUMENT
    };
    let mut failure = invalid_owned(e);
    failure.0 = status;
    failure
}
/// A startup failure of `ponko_game_run`: `PONKO_UNSUPPORTED` when the
/// engine says this machine or build can't run the game
/// (`ErrorKind::Unsupported`: no GPU, device, window or event loop) or its
/// GPU stopped while the game ran (`ErrorKind::GpuLost`), else as
/// [`engine_error`].
pub(crate) fn startup_error(e: ponko::prelude::Error) -> Failure {
    use ponko::prelude::ErrorKind;
    let unsupported = matches!(e.kind(), ErrorKind::Unsupported | ErrorKind::GpuLost);
    let mut failure = engine_error(e);
    if unsupported {
        failure.0 = PONKO_UNSUPPORTED;
    }
    failure
}
type ErrorText = LocalKey<RefCell<CString>>;

/// Keeps `message` as this thread's text in `slot`, whole. A NUL inside it,
/// which would end the C string early, becomes a space. Does nothing while
/// the thread is ending and its texts are gone.
fn save_text(slot: &'static ErrorText, message: &str) {
    let text = CString::new(message).or_else(|_| CString::new(message.replace('\0', " ")));
    let _ = slot.try_with(|cell| cell.replace(text.unwrap_or_default()));
}
/// This thread's text in `slot`; an empty one while the thread is ending.
fn saved_text(slot: &'static ErrorText) -> *const c_char {
    slot.try_with(|cell| cell.borrow().as_ptr()).unwrap_or(c"".as_ptr())
}
/// Writes `text` for a `(buffer, capacity, out_len)` output: the length
/// (without the NUL) always, the text only when it fits, an empty string
/// otherwise (if `capacity > 0`), so the caller can grow the buffer and call
/// again.
///
/// # Safety
/// `buffer` holds `capacity` writable bytes (or is null with capacity 0);
/// `out_len` is null or writable.
pub(crate) unsafe fn write_text(
    buffer: *mut c_char,
    capacity: usize,
    out_len: *mut usize,
    text: &str,
) -> Result<(), Failure> {
    if out_len.is_null() || (buffer.is_null() && capacity != 0) {
        return Err(invalid("output is null"));
    }
    // SAFETY: validated pointers; the caller supplies the stated capacity.
    unsafe {
        out_len.write(text.len());
        if text.len() < capacity {
            std::ptr::copy_nonoverlapping(text.as_ptr(), buffer.cast::<u8>(), text.len());
            buffer.add(text.len()).write(0);
        } else if capacity != 0 {
            buffer.write(0);
        }
    }
    Ok(())
}
pub(crate) fn save_error(message: &str) {
    save_text(&LAST_ERROR, message);
    save_text(&LAST_ERROR_PATH, "");
}
pub(crate) fn boundary(f: impl FnOnce() -> Result<(), Failure>) -> PonkoStatus {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(())) => PONKO_OK,
        Ok(Err(Failure(status, message, kind, path))) => {
            save_error(&message);
            save_text(&LAST_ERROR_PATH, path.as_deref().unwrap_or(""));
            LAST_ERROR_KIND.with(|cell| cell.set(kind));
            status
        }
        Err(payload) => {
            let text = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("unknown panic payload");
            save_error(&format!("Rust panic caught at C ABI boundary: {text}"));
            LAST_ERROR_KIND.with(|cell| cell.set(PonkoErrorKind::PONKO_ERROR_OTHER));
            // Drop ordinary payloads, but contain a payload destructor that panics.
            // A second payload is intentionally retained: its destructor could
            // panic recursively, and no unwind may escape this ABI boundary.
            if let Err(secondary) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
                std::mem::forget(secondary);
            }
            PONKO_PANIC
        }
    }
}

pub(crate) fn owned_world(world: World) -> *mut PonkoWorld {
    Box::into_raw(Box::new(PonkoWorld::new(Box::into_raw(Box::new(world)), true)))
}

impl PonkoWorld {
    pub(crate) fn new(world: *mut World, owned: bool) -> Self {
        Self {
            world,
            busy: AtomicBool::new(false),
            parallel: AtomicBool::new(false),
            owned,
        }
    }
    /// Takes the busy flag; `None` if something else holds it.
    pub(crate) fn lock(&self) -> Option<BusyGuard<'_>> {
        (!self.busy.swap(true, Ordering::Acquire)).then(|| BusyGuard(&self.busy))
    }
}

pub(crate) struct BusyGuard<'a>(&'a AtomicBool);
impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
pub(crate) unsafe fn access<R>(
    handle: *mut PonkoWorld,
    f: impl FnOnce(&mut World, &PonkoWorld) -> Result<R, Failure>,
) -> Result<R, Failure> {
    if handle.is_null() {
        return Err(invalid("world is null"));
    }
    // SAFETY: caller supplies a live handle. Shared access only touches the
    // atomic guard before creating any unique world reference.
    let handle = unsafe { &*handle };
    let Some(_guard) = handle.lock() else {
        return Err(error(PONKO_BUSY, "world is borrowed by another operation"));
    };
    // SAFETY: the guard grants exclusive world access until it drops.
    f(unsafe { &mut *handle.world }, handle)
}

/// How the C side sees a component's bytes.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Kind {
    /// Same bytes in C and in the world: C-registered components, Transform2D.
    Plain,
    /// A Rust type seen in C as a mirror struct (`PonkoSprite`, ...),
    /// converted on every spawn/get/set.
    Mirror(&'static Mirror),
}
impl Kind {
    pub(crate) fn is_plain(self) -> bool {
        matches!(self, Kind::Plain)
    }
}
const _: () = assert!(!std::mem::needs_drop::<ponko::sheet::Animation>());

/// A Rust component and the C struct that stands for it.
pub(crate) trait CMirror: Sized + 'static {
    type C: Copy;
    /// Checks a value from C; bad fields are `PONKO_INVALID_ARGUMENT`.
    fn from_c(c: &Self::C) -> Result<Self, Failure>;
    fn to_c(&self) -> Self::C;
}

/// Type-erased conversions of a [`CMirror`].
#[derive(Debug)]
pub(crate) struct Mirror {
    c_size: usize,
    /// Reads a C value (maybe unaligned) and writes the Rust value to a [`Slot`].
    from_c: unsafe fn(*const c_void, *mut Slot) -> Result<(), Failure>,
    /// Reads a stored Rust value and writes the C value (maybe unaligned).
    to_c: unsafe fn(*const u8, *mut c_void),
}

/// Room for one converted Rust value, without a heap allocation per value
/// (the largest is `Joint3D`, about 320 bytes).
#[repr(C, align(16))]
pub(crate) struct Slot(std::mem::MaybeUninit<[u8; 512]>);
impl Slot {
    pub(crate) const fn new() -> Self {
        Self(std::mem::MaybeUninit::uninit())
    }
}

pub(crate) const fn mirror<T: CMirror>() -> Mirror {
    // Values are moved as raw bytes and never dropped.
    assert!(!std::mem::needs_drop::<T>());
    assert!(size_of::<T>() <= size_of::<Slot>() && align_of::<T>() <= align_of::<Slot>());
    unsafe fn from_c<T: CMirror>(src: *const c_void, dst: *mut Slot) -> Result<(), Failure> {
        // SAFETY: the caller checked `src` holds `size_of::<T::C>()` readable
        // bytes; `dst` fits `T` (asserted above).
        unsafe {
            let value = T::from_c(&src.cast::<T::C>().read_unaligned())?;
            dst.cast::<T>().write(value);
        }
        Ok(())
    }
    unsafe fn to_c<T: CMirror>(src: *const u8, dst: *mut c_void) {
        // SAFETY: `src` is a stored `T`; the caller checked `dst` holds
        // `size_of::<T::C>()` writable bytes.
        unsafe { dst.cast::<T::C>().write_unaligned((*src.cast::<T>()).to_c()) }
    }
    Mirror {
        c_size: size_of::<T::C>(),
        from_c: from_c::<T>,
        to_c: to_c::<T>,
    }
}
impl Mirror {
    /// Converts the C value at `src` into `slot`; returns the Rust value's address.
    /// # Safety
    /// `src` readable for `c_size` bytes.
    pub(crate) unsafe fn convert(&self, src: *const c_void, slot: &mut Slot) -> Result<*const u8, Failure> {
        let slot: *mut Slot = slot;
        // SAFETY: forwarded caller contract.
        unsafe { (self.from_c)(src, slot)? };
        Ok(slot.cast_const().cast())
    }
}

static SPRITE: Mirror = mirror::<Sprite>();

pub(crate) fn component(world: &World, id: u32) -> Result<(ComponentId, Kind), Failure> {
    let id = world
        .component_at(id as usize)
        .ok_or_else(|| invalid("component id is not registered in this world"))?;
    let info = world.component_info(id);
    let kind = match info.type_id() {
        // Raw byte copies into a value with a destructor would corrupt memory.
        None if !info.needs_drop() => Kind::Plain,
        Some(t) if t == TypeId::of::<Transform2D>() => Kind::Plain,
        // repr(C), layout checked against PonkoAttached; any bits are a valid value.
        Some(t) if t == TypeId::of::<ponko::attach::Attached>() => Kind::Plain,
        Some(t) if t == TypeId::of::<ponko::timers::Lifetime>() => Kind::Plain,
        // repr(C), layout checked against PonkoAttached3D; any bits are a valid value.
        Some(t) if t == TypeId::of::<ponko::attach::Attached3D>() => Kind::Plain,
        // repr(C), layout checked against PonkoAnimation; `looping` must be 0 or 1.
        Some(t) if t == TypeId::of::<ponko::sheet::Animation>() => Kind::Plain,
        // repr(C), layouts checked against PonkoSpriteSlice (`tiled` must be 0
        // or 1) and PonkoParallax.
        Some(t) if t == TypeId::of::<ponko::d2::SpriteSlice>() => Kind::Plain,
        Some(t) if t == TypeId::of::<ponko::tilemap::Parallax>() => Kind::Plain,
        // repr(C), layout checked against PonkoBackdrop; its switches must be 0 or 1.
        Some(t) if t == TypeId::of::<ponko::d2::Backdrop>() => Kind::Plain,
        // repr(C), layouts checked against PonkoSpriteMask and PonkoMaskedBy
        // (`shown` and `outside` must be 0 or 1).
        Some(t) if t == TypeId::of::<ponko::d2::SpriteMask>() => Kind::Plain,
        Some(t) if t == TypeId::of::<ponko::d2::MaskedBy>() => Kind::Plain,
        Some(t) if t == TypeId::of::<Sprite>() => Kind::Mirror(&SPRITE),
        // repr(C), layout checked against PonkoTransform3D / PonkoModel;
        // any bits are a valid value (unknown meshes draw nothing).
        Some(t) if t == TypeId::of::<ponko::d3::Transform>() => Kind::Plain,
        Some(t) if t == TypeId::of::<ponko::render::Model>() => Kind::Plain,
        Some(t) if t == TypeId::of::<ponko::d3::PointLight>() => Kind::Plain,
        Some(t) if t == TypeId::of::<ponko::d3::SpotLight>() => Kind::Plain,
        // repr(C), layout checked against PonkoReflectionProbe3D; `content`
        // is checked when a bake or the renderer uses it, and non-finite
        // sizes or intensities give the probe no influence.
        Some(t) if t == TypeId::of::<ponko::d3::ReflectionProbe>() => Kind::Plain,
        // repr(C), layouts checked against PonkoDecal3D / PonkoReceivesDecals;
        // any bits are valid (non-finite or empty values draw no decal, and
        // images outside the decal textures draw as flat color).
        Some(t) if t == TypeId::of::<ponko::d3::Decal>() => Kind::Plain,
        Some(t) if t == TypeId::of::<ponko::render::ReceivesDecals>() => Kind::Plain,
        // repr(transparent) over an f32, layout checked against
        // PonkoModelEmissive; any bits are valid (a negative or not finite
        // strength draws as 0).
        Some(t) if t == TypeId::of::<ponko::render::ModelEmissive>() => Kind::Plain,
        // repr(C), layout checked against PonkoTerrainTile; unknown meshes
        // draw nothing and every level index is clamped.
        Some(t) if t == TypeId::of::<ponko::terrain::TerrainTile>() => Kind::Plain,
        Some(t) if t == TypeId::of::<ponko::collision::Surface>() => Kind::Mirror(&crate::surfaces::SURFACE),
        #[cfg(feature = "physics3d")]
        Some(t) if t == TypeId::of::<ponko::d3::Car>() => Kind::Mirror(&crate::car::imp::CAR),
        #[cfg(feature = "physics3d")]
        Some(t) if t == TypeId::of::<ponko::d3::WheelModel>() => Kind::Mirror(&crate::car::imp::WHEEL_MODEL),
        Some(t) => match crate::physics::kind(t)
            .or_else(|| crate::physics3d::kind3d(t))
            .or_else(|| crate::physics3d_stream::stream_kind(t))
            .or_else(|| crate::contacts3d::contact_kind(t))
            .or_else(|| crate::sprite_material::sprite_kind(t))
            .or_else(|| crate::lights2d::light_kind(t))
            .or_else(|| crate::lightmap_bake::bake_kind(t))
        {
            Some(kind) => kind,
            None => {
                return Err(invalid(
                    "component has no C layout (a Rust type or one with a destructor)",
                ));
            }
        },
        None => {
            return Err(invalid(
                "component has no C layout (a Rust type or one with a destructor)",
            ));
        }
    };
    Ok((id, kind))
}
pub(crate) fn c_size(world: &World, id: ComponentId, kind: Kind) -> usize {
    match kind {
        Kind::Plain => world.component_info(id).layout().size(),
        Kind::Mirror(m) => m.c_size,
    }
}
pub(crate) fn value_layout(
    world: &World,
    id: u32,
    data: *const c_void,
    size: usize,
) -> Result<(ComponentId, Kind), Failure> {
    let (id, kind) = component(world, id)?;
    if data.is_null() {
        return Err(invalid("component data is null"));
    }
    if size != c_size(world, id, kind) {
        return Err(invalid("component copy size does not match registration"));
    }
    Ok((id, kind))
}
fn present(found: bool) -> Result<(), Failure> {
    if found {
        Ok(())
    } else {
        Err(error(PONKO_NOT_FOUND, "entity or component not found"))
    }
}

/// Creates an owned empty world; returns null if Rust panics.
///
/// Ownership: the returned world is the caller's (null on failure); free it
/// with ponko_world_free.
///
/// ```
/// let world = ponko_ffi::ponko_world_new();
/// unsafe { ponko_ffi::ponko_world_free(world); }
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_world_new() -> *mut PonkoWorld {
    let mut result = std::ptr::null_mut();
    boundary(|| {
        result = owned_world(World::new());
        Ok(())
    });
    result
}

/// Frees an owned handle. A busy or borrowed handle returns `PONKO_BUSY`.
/// # Safety
/// `world` must be null or a live handle, used at most once after success.
/// ```
/// let w = ponko_ffi::ponko_world_new();
/// unsafe { assert_eq!(ponko_ffi::ponko_world_free(w), ponko_ffi::PonkoStatus::PONKO_OK); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_free(world: *mut PonkoWorld) -> PonkoStatus {
    boundary(|| {
        if world.is_null() {
            return Err(invalid("world is null"));
        }
        // SAFETY: live handle guaranteed by caller; inspect before taking ownership.
        let h = unsafe { &*world };
        if !h.owned {
            return Err(error(PONKO_BUSY, "world is borrowed"));
        }
        let Some(guard) = h.lock() else {
            return Err(error(PONKO_BUSY, "world is borrowed"));
        };
        std::mem::forget(guard);
        // SAFETY: owned, locked handle and its World each came from Box::into_raw.
        unsafe {
            drop(Box::from_raw(h.world));
            drop(Box::from_raw(world));
        }
        Ok(())
    })
}

/// The last error on this thread, whole, however long; valid until the next
/// failed ABI call on this thread.
/// Successful calls leave it unchanged. Never free the returned pointer.
///
/// Ownership: the returned string is borrowed (thread-local) until the next
/// failed call on this thread; never free it.
///
/// ```
/// assert!(!ponko_ffi::ponko_last_error().is_null());
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_last_error() -> *const c_char {
    saved_text(&LAST_ERROR)
}

/// The kind of the last failure on this thread ([`PonkoErrorKind`]), set
/// with [`ponko_last_error`]'s message; `PonkoErrorKind::PONKO_ERROR_NONE` before any.
/// Successful calls leave it unchanged.
/// ```
/// let _ = ponko_ffi::ponko_last_error_kind();
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_last_error_kind() -> PonkoErrorKind {
    LAST_ERROR_KIND.with(std::cell::Cell::get)
}

/// The asset path the last failure on this thread was about (as passed to
/// the call), or an empty string: the C side of Rust's `ponko::prelude::Error::path`.
/// Set with [`ponko_last_error`]'s message, valid until the next failed call
/// on this thread. Never free the returned pointer.
///
/// Ownership: the returned string is borrowed (thread-local) until the next
/// failed call on this thread; never free it.
///
/// ```
/// assert!(!ponko_ffi::ponko_last_error_path().is_null());
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_last_error_path() -> *const c_char {
    saved_text(&LAST_ERROR_PATH)
}

/// A short English name for a [`PonkoErrorKind`] value (`"not found"`,
/// `"shader"`, ...), for logs; `"other"` for a value this library doesn't
/// know. A static string: never free it.
///
/// Ownership: the returned string is static (valid for the whole run); never
/// free it.
///
/// ```
/// let name = unsafe { std::ffi::CStr::from_ptr(ponko_ffi::ponko_error_kind_name(1)) };
/// assert_eq!(name.to_str(), Ok("not found"));
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_error_kind_name(kind: u32) -> *const c_char {
    use PonkoErrorKind::*;
    const KINDS: [(PonkoErrorKind, &std::ffi::CStr); 13] = [
        (PONKO_ERROR_NONE, c"none"),
        (PONKO_ERROR_NOT_FOUND, c"not found"),
        (PONKO_ERROR_IO, c"io"),
        (PONKO_ERROR_DECODE, c"decode"),
        (PONKO_ERROR_SHADER, c"shader"),
        (PONKO_ERROR_UNSUPPORTED, c"unsupported"),
        (PONKO_ERROR_BAD_HANDLE, c"bad handle"),
        (PONKO_ERROR_JSON, c"json"),
        (PONKO_ERROR_LIMIT, c"limit"),
        (PONKO_ERROR_INVALID, c"invalid"),
        (PONKO_ERROR_OTHER, c"other"),
        (PONKO_ERROR_GPU_LOST, c"gpu lost"),
        (PONKO_ERROR_NETWORK, c"network"),
    ];
    KINDS
        .iter()
        .find(|(k, _)| *k as u32 == kind)
        .map_or(c"other".as_ptr(), |(_, name)| name.as_ptr())
}

/// The C ABI version this crate implements: `PONKO_ABI_VERSION` in `ponko.h`.
/// The header a program compiles against and the library it loads must report
/// the same number; `ponko.hpp` checks it once, when the first `ponko::game`
/// is made. It stays 3 until an incompatible change to a released ABI.
pub const PONKO_ABI_VERSION: u32 = 3;

/// ABI version of the loaded library, the same number as `PONKO_ABI_VERSION`
/// in the header the program was compiled against, currently 3.
/// ```
/// assert_eq!(ponko_ffi::ponko_abi_version(), ponko_ffi::PONKO_ABI_VERSION);
/// assert_eq!(ponko_ffi::ponko_abi_version(), 3);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_abi_version() -> u32 {
    PONKO_ABI_VERSION
}

/// Registers a POD component. Repeating a name and layout returns the same id.
/// Size must be a multiple of nonzero power-of-two alignment, including size zero.
/// Names are nonempty UTF-8, NUL-terminated strings, copied by this call.
/// # Safety
/// Live handle; valid readable name and writable output pointer.
/// Component values must be memcpy-safe, thread-safe bytes without destructors.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe {
/// let mut id = 0;
/// assert_eq!(ponko_component_register(w, c"value".as_ptr(), 4, 4, &mut id), PonkoStatus::PONKO_OK);
/// ponko_world_free(w);
/// }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_component_register(
    world: *mut PonkoWorld,
    name: *const c_char,
    size: usize,
    alignment: usize,
    out_id: *mut u32,
) -> PonkoStatus {
    boundary(|| {
        if name.is_null() || out_id.is_null() {
            return Err(invalid("name or output is null"));
        }
        let layout = Layout::from_size_align(size, alignment).map_err(|_| invalid("invalid component layout"))?;
        if !size.is_multiple_of(alignment) {
            return Err(invalid("component size must be a multiple of alignment"));
        }
        // SAFETY: caller guarantees NUL-terminated readable name.
        let name = unsafe { CStr::from_ptr(name) }
            .to_str()
            .map_err(|_| invalid("name is not UTF-8"))?;
        if name.is_empty() {
            return Err(invalid("name is empty"));
        }
        // SAFETY: access validates null and guards the live caller-provided handle.
        unsafe {
            access(world, |w, _| {
                if let Some(id) = w.raw_ref().component_by_name(name) {
                    let info = w.component_info(id);
                    if info.layout() != layout || info.type_id().is_some() || info.needs_drop() {
                        return Err(invalid("name is already registered with another layout or type"));
                    }
                }
                // Caller promises POD values. Layout and collision are checked above.
                let id = w.raw().register_component(name, size, alignment, None);
                *out_id = id.index() as u32;
                Ok(())
            })
        }
    })
}

/// The id of the built-in `Transform2D` component (`PonkoTransform2D` in C),
/// registering it if needed. It can be a query column.
/// # Safety
/// Live handle and writable output.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 99; assert_eq!(ponko_transform_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_transform_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: caller supplies a live handle and writable output (checked non-null).
    unsafe { builtin::<Transform2D>(world, out_id) }
}

/// The id of the built-in `Sprite` component, registering it if needed. Values
/// are `PonkoSprite` in spawn/get/set; sprites can't be query columns.
/// # Safety
/// Live handle and writable output.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut id = 99; assert_eq!(ponko_sprite_component(w, &mut id), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_sprite_component(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    // SAFETY: as above.
    unsafe { builtin::<Sprite>(world, out_id) }
}

/// Mirrors (`flip_x`) and/or flips (`flip_y`) the sprite of `entity` in
/// place, like the Rust fields `Sprite::flip_x` and `Sprite::flip_y`: the
/// sprite covers the same rectangle and shows its region mirrored left to
/// right and/or top to bottom. `PonkoSprite` has a fixed layout and carries no
/// flips, so this and `ponko_sprite_flip` are how C reads and sets them.
/// Setting a `PonkoSprite` with `ponko_set` keeps the flips of the sprite
/// already on the entity (a new sprite starts unflipped); scenes and prefabs
/// loaded from C keep theirs.
/// `PONKO_NOT_FOUND`: no such entity, or it has no sprite.
/// Ownership: nothing is returned or retained.
/// # Safety
/// `world` null or a live handle.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_sprite_set_flip(std::ptr::null_mut(), 0, true, false) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_sprite_set_flip(
    world: *mut PonkoWorld,
    entity: u64,
    flip_x: bool,
    flip_y: bool,
) -> PonkoStatus {
    // SAFETY: caller supplies null or a live handle.
    boundary(|| unsafe {
        access(world, |w, _| {
            let sprite = w
                .get_mut::<Sprite>(Entity::from_bits(entity))
                .ok_or_else(|| error(PONKO_NOT_FOUND, "entity has no sprite"))?;
            sprite.flip_x = flip_x;
            sprite.flip_y = flip_y;
            Ok(())
        })
    })
}

/// Reads whether the sprite of `entity` is mirrored left to right
/// (`out_flip_x`) and top to bottom (`out_flip_y`); see `ponko_sprite_set_flip`.
/// Either output may be null when you don't need it.
/// `PONKO_NOT_FOUND`: no such entity, or it has no sprite; the outputs are
/// then untouched.
/// Ownership: nothing is returned or retained.
/// # Safety
/// `world` null or a live handle; each non-null output writable.
/// ```
/// let (mut x, mut y) = (false, false);
/// assert_eq!(unsafe { ponko_ffi::ponko_sprite_flip(std::ptr::null_mut(), 0, &mut x, &mut y) } as u32, 1);
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_sprite_flip(
    world: *mut PonkoWorld,
    entity: u64,
    out_flip_x: *mut bool,
    out_flip_y: *mut bool,
) -> PonkoStatus {
    // SAFETY: caller supplies null or a live handle and writable outputs.
    boundary(|| unsafe {
        access(world, |w, _| {
            let sprite = w
                .get::<Sprite>(Entity::from_bits(entity))
                .ok_or_else(|| error(PONKO_NOT_FOUND, "entity has no sprite"))?;
            if !out_flip_x.is_null() {
                out_flip_x.write(sprite.flip_x);
            }
            if !out_flip_y.is_null() {
                out_flip_y.write(sprite.flip_y);
            }
            Ok(())
        })
    })
}

pub(crate) unsafe fn builtin<T: ponko_ecs::Component>(world: *mut PonkoWorld, out_id: *mut u32) -> PonkoStatus {
    boundary(|| {
        if out_id.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: caller supplies a live handle and writable output.
        unsafe {
            access(world, |w, _| {
                *out_id = w.register::<T>().index() as u32;
                Ok(())
            })
        }
    })
}

/// Copies values into a new entity. Null values are allowed only when count is zero.
/// Duplicate component ids are rejected. Output is written only on success.
/// # Safety
/// Live handle, readable array of `count` values and their bytes, writable output.
/// Inputs and output must not overlap world storage or one another.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut e = 0; assert_eq!(ponko_spawn(w, std::ptr::null(), 0, &mut e), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_spawn(
    world: *mut PonkoWorld,
    values: *const PonkoValue,
    count: usize,
    out_entity: *mut u64,
) -> PonkoStatus {
    boundary(|| {
        if out_entity.is_null()
            || (values.is_null() && count != 0)
            || count > isize::MAX as usize / std::mem::size_of::<PonkoValue>()
        {
            return Err(invalid("invalid values array, count or output"));
        }
        // SAFETY: caller promises valid input memory. Empty null arrays are not dereferenced.
        unsafe {
            access(world, |w, _| {
                let values = if count == 0 {
                    &[]
                } else {
                    std::slice::from_raw_parts(values, count)
                };
                *out_entity = spawn_values(w, values)?.to_bits();
                Ok(())
            })
        }
    })
}

/// Validates and spawns; shared by `ponko_spawn` and `ponko_ctx_spawn_later`.
pub(crate) unsafe fn spawn_values(w: &mut World, values: &[PonkoValue]) -> Result<Entity, Failure> {
    // SAFETY: forwarded caller contract.
    unsafe { spawn_values_as(w, values, None) }
}

/// [`spawn_values`] at `at`, an id `ctx.commands` reserved, when given.
/// Nothing is spawned when this fails.
pub(crate) unsafe fn spawn_values_as(
    w: &mut World,
    values: &[PonkoValue],
    at: Option<Entity>,
) -> Result<Entity, Failure> {
    if values.len() > w.components().len() {
        return Err(invalid("more values than registered components"));
    }
    // Mirrored values are converted to their Rust form here. Never grown
    // past its capacity, so the pointers into it stay valid.
    let mut slots: Vec<Slot> = Vec::with_capacity(values.len());
    let mut components = Vec::with_capacity(values.len());
    for v in values {
        let (id, kind) = value_layout(w, v.component, v.data, v.size)?;
        if components.iter().any(|(previous, _)| *previous == id) {
            return Err(invalid("duplicate component id"));
        }
        let ptr: *const u8 = match kind {
            Kind::Plain => v.data.cast(),
            Kind::Mirror(m) => {
                slots.push(Slot::new());
                let slot = slots.last_mut().expect("just pushed");
                // SAFETY: size checked; the caller promises readable bytes (maybe unaligned).
                unsafe { m.convert(v.data, slot)? }
            }
        };
        components.push((id, ptr));
    }
    // SAFETY: every pointer refers to a value of the registered layout.
    Ok(match at {
        None => unsafe { w.raw().spawn_dynamic(&components) },
        Some(e) => {
            unsafe { w.raw().spawn_reserved_dynamic(e, &components) };
            e
        }
    })
}

/// Despawns an entity; stale or missing entities return `PONKO_NOT_FOUND`.
/// # Safety
/// `world` must be null or a live handle.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { assert_eq!(ponko_despawn(w, 42), PonkoStatus::PONKO_NOT_FOUND); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_despawn(world: *mut PonkoWorld, entity: u64) -> PonkoStatus {
    // SAFETY: caller guarantees live handle, access enforces exclusive use.
    boundary(|| unsafe { access(world, |w, _| present(w.despawn(Entity::from_bits(entity)))) })
}

/// Despawns every entity (Rust `World::clear`); resources stay. Component
/// hooks run as they do for `ponko_despawn`. Not allowed while the world is
/// busy (inside a query).
/// # Safety
/// `world` must be null or a live handle.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe {
///     let mut len = 1;
///     assert_eq!(ponko_world_clear(w), PonkoStatus::PONKO_OK);
///     ponko_world_len(w, &mut len);
///     assert_eq!(len, 0);
///     ponko_world_free(w);
/// }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_clear(world: *mut PonkoWorld) -> PonkoStatus {
    // SAFETY: caller guarantees live handle, access enforces exclusive use.
    boundary(|| unsafe {
        access(world, |w, _| {
            w.clear();
            Ok(())
        })
    })
}

/// Tests whether a generational entity handle is alive.
/// # Safety
/// Live world and valid writable output, or null pointers.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut alive = true; ponko_is_alive(w, 42, &mut alive); assert!(!alive); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_is_alive(world: *mut PonkoWorld, entity: u64, out_alive: *mut bool) -> PonkoStatus {
    boundary(|| {
        if out_alive.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: caller provides writable output and a live handle.
        unsafe {
            access(world, |w, _| {
                *out_alive = w.is_alive(Entity::from_bits(entity));
                Ok(())
            })
        }
    })
}

/// Returns the number of live entities.
/// # Safety
/// Live world and valid writable output, or null pointers.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { let mut len = 1; ponko_world_len(w, &mut len); assert_eq!(len, 0); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_len(world: *mut PonkoWorld, out_len: *mut usize) -> PonkoStatus {
    boundary(|| {
        if out_len.is_null() {
            return Err(invalid("output is null"));
        }
        // SAFETY: caller provides writable output and a live handle.
        unsafe {
            access(world, |w, _| {
                *out_len = w.len();
                Ok(())
            })
        }
    })
}

/// Copies one component into caller storage of the exact registered size.
/// # Safety
/// Live handle and valid writable, non-overlapping output bytes.
/// ```
/// use ponko_ffi::*;
/// unsafe { assert_eq!(ponko_get(std::ptr::null_mut(), 0, 0, std::ptr::null_mut(), 0), PonkoStatus::PONKO_INVALID_ARGUMENT); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_get(
    world: *mut PonkoWorld,
    entity: u64,
    id: u32,
    out_data: *mut c_void,
    size: usize,
) -> PonkoStatus {
    // SAFETY: caller provides live handle and writable output; size/id checked before copy.
    boundary(|| unsafe {
        access(world, |w, _| {
            let (id, kind) = value_layout(w, id, out_data, size)?;
            let src = w
                .raw_ref()
                .get_dynamic(Entity::from_bits(entity), id)
                .ok_or_else(|| error(PONKO_NOT_FOUND, "entity or component not found"))?;
            match kind {
                Kind::Plain => std::ptr::copy_nonoverlapping(src, out_data.cast(), size),
                Kind::Mirror(m) => (m.to_c)(src, out_data),
            }
            Ok(())
        })
    })
}

/// Adds or replaces a component by copying its exact registered size.
/// # Safety
/// Live handle and readable POD bytes, not overlapping world storage.
/// ```
/// use ponko_ffi::*;
/// unsafe { assert_eq!(ponko_set(std::ptr::null_mut(), 0, 0, std::ptr::null(), 0), PonkoStatus::PONKO_INVALID_ARGUMENT); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_set(
    world: *mut PonkoWorld,
    entity: u64,
    id: u32,
    data: *const c_void,
    size: usize,
) -> PonkoStatus {
    // SAFETY: caller provides POD memory and live handle; validate layout before copying.
    boundary(|| unsafe {
        access(world, |w, _| {
            let (id, kind) = value_layout(w, id, data, size)?;
            present(insert_value(w, Entity::from_bits(entity), id, kind, data)?)
        })
    })
}

/// Inserts a validated value; shared by `ponko_set` and `ponko_ctx_set_later`.
/// `Ok(false)`: no such entity.
pub(crate) unsafe fn insert_value(
    w: &mut World,
    e: Entity,
    id: ComponentId,
    kind: Kind,
    data: *const c_void,
) -> Result<bool, Failure> {
    // SAFETY: the caller validated the layout of `data`.
    unsafe {
        Ok(match kind {
            Kind::Plain => w.raw().insert_dynamic(e, id, data.cast()),
            Kind::Mirror(m) => {
                let mut slot = Slot::new();
                let value = m.convert(data, &mut slot)?;
                if std::ptr::eq(m, &SPRITE)
                    && let Some(old) = w.get::<Sprite>(e).map(|s| (s.flip_x, s.flip_y))
                {
                    // `PonkoSprite` has no flips: writing one back keeps the
                    // flips set with `ponko_sprite_set_flip`.
                    let sprite = &mut *slot.0.as_mut_ptr().cast::<Sprite>();
                    (sprite.flip_x, sprite.flip_y) = old;
                }
                w.raw().insert_dynamic(e, id, value)
            }
        })
    }
}

/// Removes a component, returning `PONKO_NOT_FOUND` if entity/component is absent.
/// # Safety
/// `world` must be null or a live handle.
/// ```
/// use ponko_ffi::*;
/// unsafe { assert_eq!(ponko_remove(std::ptr::null_mut(), 0, 0), PonkoStatus::PONKO_INVALID_ARGUMENT); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_remove(world: *mut PonkoWorld, entity: u64, id: u32) -> PonkoStatus {
    // SAFETY: caller supplies a live handle; component id is checked before ECS access.
    boundary(|| unsafe {
        access(world, |w, _| {
            let (id, _) = component(w, id)?;
            present(w.raw().remove_dynamic(Entity::from_bits(entity), id))
        })
    })
}

/// Reorders entities that have a `Transform2D` so that entities close in
/// space are close in memory (Morton order of `cell_size` cells). Entity ids
/// stay valid. Neighbor queries get much faster on big worlds; doing it
/// every 32 ticks or so is plenty.
/// # Safety
/// `world` must be null or a live handle.
/// ```
/// use ponko_ffi::*;
/// let w = ponko_world_new();
/// unsafe { assert_eq!(ponko_world_sort_spatial(w, 32.0), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_world_sort_spatial(world: *mut PonkoWorld, cell_size: f32) -> PonkoStatus {
    boundary(|| {
        if !(cell_size > 0.0 && cell_size.is_finite()) {
            return Err(invalid("cell size must be positive"));
        }
        // SAFETY: caller supplies a live handle.
        unsafe {
            access(world, |w, _| {
                w.sort_by::<Transform2D>(|t| spatial_key(t.position, cell_size));
                Ok(())
            })
        }
    })
}

/// Checks query ids and resolves them; also returns each column's stride.
pub(crate) fn resolve(w: &World, input: &[u32]) -> Result<([ComponentId; 32], [usize; 32]), Failure> {
    let mut resolved = [ComponentId::default(); 32];
    let mut sizes = [0; 32];
    for (i, &raw) in input.iter().enumerate() {
        if input[..i].contains(&raw) {
            return Err(invalid("duplicate query component id"));
        }
        // Brains and blackboards are columns C reads only through the
        // `ponko_ai_brain_*` and `ponko_ai_blackboard_*` calls.
        let id = match w.component_at(raw as usize) {
            Some(id) if ai_columns::is_ai_column(w, id) => id,
            _ => {
                let (id, kind) = component(w, raw)?;
                if !kind.is_plain() {
                    return Err(invalid(
                        "sprites and physics bodies/colliders can't be query columns: use ponko_get/ponko_set",
                    ));
                }
                id
            }
        };
        resolved[i] = id;
        sizes[i] = w.component_info(id).layout().size();
    }
    Ok((resolved, sizes))
}

pub(crate) fn query_input<'a>(components: *const u32, count: usize) -> Result<&'a [u32], Failure> {
    if count > 32 || (components.is_null() && count != 0) {
        return Err(invalid("query requires at most 32 component ids and a valid array"));
    }
    // SAFETY: caller supplies `count` readable ids (checked non-null when count > 0).
    Ok(if count == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(components, count) }
    })
}

/// Visits each nonempty matching archetype, with columns in requested order.
/// At most 32 distinct ids; zero ids visit all entities. Successful traversal
/// allocates no memory. World operations (including reads/free) during a callback
/// return `PONKO_BUSY`; edit only the provided columns, and use the context's
/// `*_later` commands to spawn or despawn.
///
/// The columns are writable, so every row of a column whose changes are
/// tracked (`ponko_component_track_changes`) counts as changed. To read
/// without that, or to visit only changed rows, use `ponko_query_with`.
///
/// Ownership: `user` stays the caller's and is only passed to `callback` during
/// this call; the engine keeps no pointer to it after returning.
///
/// # Safety
/// Live handle; readable ids; callback and user pointer remain valid.
/// Callbacks must return normally and preserve valid POD values in all columns.
/// ```
/// use ponko_ffi::*;
/// unsafe extern "C" fn visit(_: *const PonkoChunk, _: *mut std::ffi::c_void) {}
/// let w = ponko_world_new();
/// unsafe { assert_eq!(ponko_query(w, std::ptr::null(), 0, Some(visit), std::ptr::null_mut()), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_query(
    world: *mut PonkoWorld,
    components: *const u32,
    count: usize,
    callback: PonkoQueryFn,
    user: *mut c_void,
) -> PonkoStatus {
    boundary(|| {
        let input = query_input(components, count)?;
        let callback = callback.ok_or_else(|| invalid("query callback is null"))?;
        // SAFETY: caller supplies live handle, input ids and a callable callback.
        unsafe {
            access(world, |w, _| {
                let (resolved, _) = resolve(w, input)?;
                let mut first = 0;
                w.raw().for_each_chunk(&resolved[..count], |chunk| {
                    let view = PonkoChunk {
                        count: chunk.entities.len(),
                        column_count: count,
                        columns: chunk.columns.as_ptr().cast(),
                        entities: chunk.entities.as_ptr().cast(),
                        first,
                    };
                    first += view.count;
                    callback(&view, user);
                });
                Ok(())
            })
        }
    })
}

/// Like `ponko_query`, but splits archetypes into slices and calls
/// `callback` for them **on all CPU cores at once**. The callback must be
/// thread-safe: touch only its own chunk's rows, read-only data, the context's
/// read-only values (dt, tick, random bits) and spatial queries. World calls
/// return `PONKO_BUSY` and commands are off until it returns.
///
/// Ownership: `user` stays the caller's and is only passed to `callback` during
/// this call; the engine keeps no pointer to it after returning. It must be
/// safe to use from several threads at once.
///
/// # Safety
/// As `ponko_query`, plus: `callback` and `user` must be safe to use from
/// several threads at the same time.
/// ```
/// use ponko_ffi::*;
/// unsafe extern "C" fn visit(_: *const PonkoChunk, _: *mut std::ffi::c_void) {}
/// let w = ponko_world_new();
/// unsafe { assert_eq!(ponko_query_par(w, std::ptr::null(), 0, Some(visit), std::ptr::null_mut()), PonkoStatus::PONKO_OK); ponko_world_free(w); }
/// ```
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_query_par(
    world: *mut PonkoWorld,
    components: *const u32,
    count: usize,
    callback: PonkoQueryFn,
    user: *mut c_void,
) -> PonkoStatus {
    boundary(|| {
        let input = query_input(components, count)?;
        let callback = callback.ok_or_else(|| invalid("query callback is null"))?;
        // SAFETY: caller supplies live handle, input ids and a thread-safe callback.
        unsafe {
            access(world, |w, handle| {
                let (resolved, sizes) = resolve(w, input)?;
                let _commands_off = ParallelQuery::begin(handle);
                let threads = rayon::current_num_threads().max(1);
                let mut first = 0;
                w.raw().for_each_chunk(&resolved[..count], |chunk| {
                    chunk_in_parallel(&chunk, &sizes, first, threads, callback, user);
                    first += chunk.entities.len();
                });
                Ok(())
            })
        }
    })
}

/// Marks a world as running a parallel query until dropped: commands are
/// off meanwhile (one queue, many threads).
pub(crate) struct ParallelQuery<'a>(&'a AtomicBool);

impl<'a> ParallelQuery<'a> {
    pub(crate) fn begin(handle: &'a PonkoWorld) -> Self {
        handle.parallel.store(true, Ordering::Release);
        ParallelQuery(&handle.parallel)
    }
}

impl Drop for ParallelQuery<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Splits one chunk into slices of rows and calls `callback` for them on all
/// CPU cores. `first` is the chunk's position in the whole query, `sizes`
/// the stride of each column, and `threads` the size of the thread pool.
///
/// # Safety
/// `callback` and `user` must be safe to use from several threads at once,
/// and `sizes` must hold the stride of every column of `chunk`.
pub(crate) unsafe fn chunk_in_parallel(
    chunk: &ponko_ecs::Chunk<'_>,
    sizes: &[usize; 32],
    first: usize,
    threads: usize,
    callback: unsafe extern "C" fn(*const PonkoChunk, *mut c_void),
    user: *mut c_void,
) {
    use rayon::prelude::*;
    /// Raw pointers handed to worker threads. Each task gets a disjoint row range.
    #[derive(Clone, Copy)]
    struct Shared {
        columns: [*mut u8; 32],
        entities: *const Entity,
        user: *mut c_void,
    }
    // SAFETY: the caller promises the callback and `user` are thread-safe;
    // columns are only touched in disjoint row ranges.
    unsafe impl Send for Shared {}
    unsafe impl Sync for Shared {}
    const MIN_ROWS: usize = if cfg!(miri) { 16 } else { 512 };
    const MAX_ROWS: usize = if cfg!(miri) { 16 } else { 8192 };

    let count = chunk.columns.len();
    let len = chunk.entities.len();
    let mut columns = [std::ptr::null_mut(); 32];
    columns[..count].copy_from_slice(chunk.columns);
    let shared = Shared {
        columns,
        entities: chunk.entities.as_ptr(),
        user,
    };
    let sizes = *sizes;
    let rows = (len / (threads * 4)).clamp(MIN_ROWS, MAX_ROWS);
    let task = move |t: usize| {
        let s = shared;
        let start = t * rows;
        let mut ptrs = [std::ptr::null_mut::<c_void>(); 32];
        for i in 0..count {
            // SAFETY: start < len, so the offset stays inside the column.
            ptrs[i] = unsafe { s.columns[i].add(start * sizes[i]) }.cast();
        }
        let view = PonkoChunk {
            count: rows.min(len - start),
            column_count: count,
            columns: ptrs.as_ptr(),
            // SAFETY: start < len.
            entities: unsafe { s.entities.add(start) }.cast(),
            first: first + start,
        };
        // SAFETY: the caller's contract for `callback`; the view outlives the call.
        unsafe { callback(&view, s.user) };
    };
    if len <= rows {
        task(0);
    } else {
        // What the workers allocate for the query counts on the thread
        // that started it (`perf::thread_alloc_counts`).
        let tally = ponko_ecs::LoopTally::start();
        (0..len.div_ceil(rows))
            .into_par_iter()
            .for_each(|t| tally.count(|| task(t)));
        tally.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_failures_this_machine_cannot_run_report_unsupported() {
        use ponko::prelude::{Error, ErrorKind};
        let status = boundary(|| {
            Err(startup_error(Error::new(
                ErrorKind::Unsupported,
                "no compatible GPU found",
            )))
        });
        assert_eq!(status, PONKO_UNSUPPORTED);
        assert_eq!(ponko_last_error_kind(), PonkoErrorKind::PONKO_ERROR_UNSUPPORTED);
        let message = unsafe { CStr::from_ptr(ponko_last_error()) }.to_str().unwrap();
        assert!(message.contains("no compatible GPU found"), "{message}");
        // Other startup failures keep the statuses they always had.
        let status = boundary(|| Err(startup_error(Error::new(ErrorKind::NotFound, "no such font"))));
        assert_eq!(status, PONKO_NOT_FOUND);
        let status = boundary(|| Err(startup_error(Error::new(ErrorKind::Invalid, "bad setup"))));
        assert_eq!(status, PONKO_INVALID_ARGUMENT);
    }
    #[test]
    fn panics_are_contained_and_release_the_borrow_guard() {
        let world = ponko_world_new();
        let result =
            boundary(|| unsafe { access(world, |_, _| -> Result<(), Failure> { panic!("injected ABI panic") }) });
        assert_eq!(result, PONKO_PANIC);
        let message = unsafe { CStr::from_ptr(ponko_last_error()) }.to_str().unwrap();
        assert!(message.ends_with("injected ABI panic"), "{message}");
        unsafe {
            assert_eq!(ponko_world_len(world, &mut 0), PONKO_OK);
            assert_eq!(ponko_world_free(world), PONKO_OK);
        }
    }
    #[test]
    fn caught_panic_payloads_are_dropped() {
        struct Payload(std::sync::Arc<std::sync::atomic::AtomicBool>);
        impl Drop for Payload {
            fn drop(&mut self) {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let dropped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let payload = Payload(dropped.clone());
        assert_eq!(boundary(|| std::panic::panic_any(payload)), PONKO_PANIC);
        assert!(dropped.load(std::sync::atomic::Ordering::SeqCst));
    }

    fn lend<R>(world: &mut World, f: impl FnOnce(*mut PonkoWorld) -> R) -> R {
        let mut handle = PonkoWorld::new(world, false);
        f(&mut handle)
    }

    #[test]
    fn lent_handles_access_the_original_world_and_cannot_be_freed() {
        let mut world = World::new();
        lend(&mut world, |handle| unsafe {
            assert_eq!(ponko_world_free(handle), PONKO_BUSY);
            assert_eq!(ponko_spawn(handle, std::ptr::null(), 0, &mut 0), PONKO_OK);
        });
        assert_eq!(world.len(), 1);
    }

    #[test]
    fn rust_components_without_a_c_layout_are_rejected() {
        // A Rust type with a destructor, and a plain one: neither has a C layout.
        #[derive(ponko::prelude::Component)]
        struct Name(String);
        #[derive(ponko::prelude::Component)]
        struct Count(#[allow(dead_code)] u64);
        let mut world = World::new();
        let e = world.spawn((Name(String::from("rust owned")), Count(5)));
        for id in [
            world.component_id::<Name>().unwrap(),
            world.component_id::<Count>().unwrap(),
        ] {
            let size = world.component_info(id).layout().size();
            let id = id.index() as u32;
            let bytes = [0u8; std::mem::size_of::<String>()];
            lend(&mut world, |handle| unsafe {
                let mut out = [0u8; std::mem::size_of::<String>()];
                let get = ponko_get(handle, e.to_bits(), id, out.as_mut_ptr().cast(), size);
                assert_eq!(get, PONKO_INVALID_ARGUMENT);
                let set = ponko_set(handle, e.to_bits(), id, bytes.as_ptr().cast(), size);
                assert_eq!(set, PONKO_INVALID_ARGUMENT);
                assert_eq!(ponko_remove(handle, e.to_bits(), id), PONKO_INVALID_ARGUMENT);
                let value = PonkoValue {
                    component: id,
                    data: bytes.as_ptr().cast(),
                    size,
                };
                assert_eq!(ponko_spawn(handle, &value, 1, &mut 0), PONKO_INVALID_ARGUMENT);
                unsafe extern "C" fn never(_: *const PonkoChunk, _: *mut c_void) {
                    panic!("query must be rejected before visiting");
                }
                let query = ponko_query(handle, &id, 1, Some(never), std::ptr::null_mut());
                assert_eq!(query, PONKO_INVALID_ARGUMENT);
            });
        }
        assert_eq!(world.get::<Name>(e).unwrap().0, "rust owned");
    }
}

mod window;
pub use window::*;

// C and C++ games in a browser (web/build-cpp.sh). Its JavaScript imports
// aren't part of the C API.
/// cbindgen:ignore
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[doc(hidden)]
pub mod web;
