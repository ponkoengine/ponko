//! [`WorldCapture`]: a world's saved state taken at one moment on the game
//! thread, quickly, and turned into a save, a hash or an arrangement later,
//! on any thread, while the game goes on.
//!
//! The capture is a column copy of the world ([`World::copy_into`]) with
//! the values of the reflected components only, plus what saving reads
//! besides the components: the reflection registry, the asset name tables
//! and the reflected resources (as JSON, made at the capture; resources are
//! few and small next to the entities). Making the save, the hash and the
//! arrangement from the copy runs the same code as from the world, so they
//! come out the same.

use std::sync::atomic::{AtomicBool, Ordering};

use ponko_ecs::{SnapshotError, World, WorldCopy};
use serde_json::Value;

use super::hash::{Parts, part_sums};
use super::{
    JsonValue, NotSaved, ReflectError, Registry, SaveOn, WorldHashParts, migrate, registry, resources_json, save_of,
};

/// A world's saved state at one moment, taken on the game thread in a
/// fraction of the time a save takes, to save, hash or send from another
/// thread while the game goes on.
///
/// [`capture`](Self::capture) copies the values of the reflected components
/// column by column, and makes the reflected resources' JSON. From then
/// on, on any thread, [`save`](Self::save) gives what
/// [`WorldReflect::save`](super::WorldReflect::save) gave at the capture,
/// [`hash_parts`](Self::hash_parts) what [`WorldHashParts::of`] gave and
/// [`save_arrangement`](Self::save_arrangement) what
/// [`World::save_arrangement`] gave, however the world changed since.
/// [`Ctx::save_world_in_background`](crate::ctx::Ctx::save_world_in_background)
/// and lockstep joins capture this way.
///
/// Keep one and capture into it again: it reuses its memory, which is
/// about the size of the reflected components' values.
///
/// Reflected components must be `Clone` to be copied (`#[derive(Component,
/// Clone)]`). If one isn't, the capture makes the save, the hash and the
/// arrangement on the game thread, as before, and
/// [`uncopied`](Self::uncopied) names the component.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::reflect::WorldCapture;
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Component, Clone, Serialize, Deserialize)]
/// struct Health(f32);
///
/// let mut world = World::new();
/// world.reflect::<Health>();
/// let e = world.spawn((Health(10.0),));
/// let then = world.save().unwrap();
///
/// let mut capture = WorldCapture::new();
/// capture.capture(&world);
/// world.get_mut::<Health>(e).unwrap().0 = 0.0; // the game goes on
/// let save = std::thread::spawn(move || capture.save()).join().unwrap();
/// assert_eq!(save.unwrap(), then);
/// ```
pub struct WorldCapture {
    copy: WorldCopy,
    /// The reflected resources' JSON (or the one that can't be saved) and
    /// hash sums, made at the capture.
    resources: Result<serde_json::Map<String, Value>, ReflectError>,
    resource_sums: Vec<(String, u64)>,
    game_version: Option<u32>,
    /// Whether the copy is reflected, component by component (reused).
    keep: Vec<bool>,
    /// When a reflected component can't be copied: everything, made at the
    /// capture on the game thread.
    whole: Option<Box<Whole>>,
}

impl Default for WorldCapture {
    fn default() -> Self {
        Self {
            copy: WorldCopy::default(),
            resources: Ok(serde_json::Map::new()),
            resource_sums: Vec::new(),
            game_version: None,
            keep: Vec::new(),
            whole: None,
        }
    }
}

/// A capture made the slow way ([`WorldCapture::uncopied`]).
struct Whole {
    component: String,
    save: Result<JsonValue, ReflectError>,
    hash: WorldHashParts,
    arrangement: Vec<u8>,
}

impl std::fmt::Debug for WorldCapture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorldCapture")
            .field("entities", &self.copy.world().len())
            .field("uncopied", &self.uncopied())
            .finish_non_exhaustive()
    }
}

/// Whether the warning about a component that isn't `Clone` was printed.
static WARNED: AtomicBool = AtomicBool::new(false);

impl WorldCapture {
    /// An empty capture, to capture worlds into.
    ///
    /// ```
    /// let capture = ponko::reflect::WorldCapture::new();
    /// assert_eq!(capture.save().unwrap()["entities"].as_array().unwrap().len(), 0);
    /// ```
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Captures `world` as it is now, replacing what this held. Quick: a
    /// copy of the reflected components' values (see the type's docs).
    pub fn capture(&mut self, world: &World) {
        crate::profile_scope!("reflect/capture");
        self.whole = None;
        // The reflected components are copied, and what saving and hashing
        // read besides.
        self.keep.clear();
        self.keep.resize(world.components().len(), false);
        if let Some(reg) = registry(world) {
            for c in &reg.list {
                if let Some(id) = world.raw_ref().component_by_name(&c.type_name) {
                    self.keep[id.index()] = true;
                }
            }
        }
        if let Some(id) = world.component_id::<NotSaved>() {
            self.keep[id.index()] = true;
        }
        let keep = &self.keep;
        match world.copy_into(&mut self.copy, |id| keep[id.index()]) {
            Ok(()) => {}
            Err(SnapshotError::NotCloneable { component }) => {
                self.capture_whole(world, component);
                return;
            }
            Err(e) => unreachable!("invariant: a copy only fails on a component it can't copy ({e})"),
        }
        copy_context(world, &mut self.copy);
        self.resources = resources_json(world);
        self.resource_sums.clear();
        part_sums(world, Parts::Resources, &mut self.resource_sums);
        self.game_version = migrate::game_version(world);
    }

    /// The slow way, when reflected component `component` can't be copied.
    #[cold]
    fn capture_whole(&mut self, world: &World, component: String) {
        if !WARNED.swap(true, Ordering::Relaxed) {
            ponko_base::log::error(&format!(
                "ponko: component `{component}` isn't Clone, so world captures (background saves, lockstep \
                 joins) make the whole save on the game thread; derive Clone for it to keep the game running"
            ));
        }
        let mut arrangement = Vec::new();
        world.save_arrangement(&mut arrangement);
        self.whole = Some(Box::new(Whole {
            component,
            save: super::WorldReflect::save(world),
            hash: WorldHashParts::of(world),
            arrangement,
        }));
    }

    /// The reflected component that isn't `Clone`, if the last capture had
    /// to make everything on the game thread because of it.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # #[derive(Component, serde::Serialize, serde::Deserialize)] struct Socket(u32);
    /// let mut world = World::new();
    /// world.reflect::<Socket>(); // not Clone
    /// world.spawn((Socket(1),));
    /// let mut capture = ponko::reflect::WorldCapture::new();
    /// capture.capture(&world);
    /// assert!(capture.uncopied().unwrap().ends_with("Socket"));
    /// assert_eq!(capture.save().unwrap(), world.save().unwrap()); // still right, only slower
    /// ```
    #[must_use]
    pub fn uncopied(&self) -> Option<&str> {
        self.whole.as_ref().map(|w| w.component.as_str())
    }

    /// The world save ([`WorldReflect::save`](super::WorldReflect::save))
    /// as it was at the capture. Made on this thread and, for a large
    /// world, on threads of its own (up to half the cores), not on the
    /// frame pool the game's parallel queries use.
    ///
    /// # Errors
    ///
    /// As [`WorldReflect::save`](super::WorldReflect::save).
    pub fn save(&self) -> Result<JsonValue, ReflectError> {
        if let Some(whole) = &self.whole {
            return whole.save.clone();
        }
        save_of(
            self.copy.world(),
            self.resources.clone()?,
            self.game_version,
            SaveOn::OwnThreads,
        )
    }

    /// The world's hash ([`WorldHashParts::of`]) as it was at the capture.
    #[must_use]
    pub fn hash_parts(&self) -> WorldHashParts {
        if let Some(whole) = &self.whole {
            return whole.hash.clone();
        }
        let mut sums = self.resource_sums.clone();
        part_sums(self.copy.world(), Parts::Components, &mut sums);
        WorldHashParts::from_sums(sums)
    }

    /// Appends the world's arrangement ([`World::save_arrangement`]) as it
    /// was at the capture to `out`.
    pub fn save_arrangement(&self, out: &mut Vec<u8>) {
        match &self.whole {
            Some(whole) => out.extend_from_slice(&whole.arrangement),
            None => self.copy.world().save_arrangement(out),
        }
    }
}

/// Puts into `copy` what saving reads from the world besides components:
/// the reflection registry and the asset name tables reflected getters
/// name assets by. The name tables are shared, not copied: an asset freed
/// between the capture and the save may be saved without its name.
pub(super) fn copy_context(world: &World, copy: &mut WorldCopy) {
    match registry(world) {
        Some(reg) => copy.insert_resource::<Registry>(reg.clone()),
        None => drop(copy.remove_resource::<Registry>()),
    }
    share::<super::TextureNames>(world, copy);
    share::<super::SpriteMaterialNames>(world, copy);
    share::<crate::import::ClipFiles>(world, copy);
    match world.get_resource::<crate::skeleton2d::SkeletonLibrary>() {
        Some(library) => copy.insert_resource(library.beside()),
        None => drop(copy.remove_resource::<crate::skeleton2d::SkeletonLibrary>()),
    }
    share::<crate::hierarchy::DrawnPoses<crate::d2::Transform>>(world, copy);
    #[cfg(feature = "3d")]
    share::<crate::hierarchy::DrawnPoses<crate::d3::Transform>>(world, copy);
    #[cfg(feature = "3d")]
    {
        share::<super::MeshNames>(world, copy);
        share::<super::MaterialNames>(world, copy);
        share::<super::SoundNames>(world, copy);
        share::<super::FontNames>(world, copy);
    }
    #[cfg(feature = "physics3d")]
    share::<super::ColliderFiles>(world, copy);
}

fn share<R: Clone + Send + Sync + 'static>(world: &World, copy: &mut WorldCopy) {
    match world.get_resource::<R>() {
        Some(r) => copy.insert_resource(r.clone()),
        None => drop(copy.remove_resource::<R>()),
    }
}

/// An empty world beside `world` that reads and writes its components the
/// same way (its registrations, and the names its assets have), to put
/// entities together in before the game's world changes.
pub(crate) fn scratch(world: &World) -> World {
    let mut copy = world.empty_copy();
    copy_context(world, &mut copy);
    copy.into_world()
}
