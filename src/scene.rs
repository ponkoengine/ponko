//! Scenes and prefabs: worlds and entities kept in files under `assets/`.
//!
//! A scene is a whole world (the [`WorldReflect::save`] format, with links to
//! the prefabs in it): a level, a menu, a test setup. A prefab is an entity or a tree of them, spawned as
//! many times as you like: a tree, an enemy, a cart with its wheels. Both are JSON, so they
//! diff well, and agents and the editor write them like any other file.
#![deny(missing_docs)]

use serde_json::{Value, json};

use crate::error::{Error, ErrorKind};
use crate::hierarchy::PrefabInstance;
use crate::level_began::LevelWhy;
use crate::look::show::Show;
use crate::look::{LevelLook, LookChange};
use crate::stand_in::Missing;
use crate::{ctx::Ctx, reflect::WorldReflect};
use glam::Vec2;
use ponko_ecs::{Component, Entity};

mod beside;
pub use beside::SceneRoot;
mod follow;
pub(crate) use follow::{FileChange, OpenLevel};
mod level;
pub(crate) use level::{came_back, changes, leave_out_placed, placed_by_parent};
mod needs;
pub(crate) use needs::{Found, Need, Prepared};
mod prefab;
mod text;
pub(crate) use prefab::{PrefabEntry, PrefabFile, PrefabFiles};
use prefab::{Spawner, Spawning};
pub use text::write as file_text;

/// Loads one asset a scene names (`Assets::scene_asset_field`).
type SceneAssetLoader = std::rc::Rc<dyn Fn(&mut Ctx, &str) -> Result<(), crate::error::Error>>;

/// A field of a reflected component that names an asset, and how to load
/// it (`Assets::scene_asset_field`).
pub(crate) struct SceneAssetField {
    component: String,
    field: String,
    load: SceneAssetLoader,
}

pub(crate) use crate::reflect::PREFAB_FORMAT;
/// The prefab version of files of one entity.
pub(crate) const PREFAB_VERSION: u64 = 1;
/// The prefab version of files of several entities (a tree).
pub(crate) const PREFAB_TREE_VERSION: u64 = 2;

/// # Scenes and prefabs
impl Ctx {
    /// Replaces the world with the scene in `assets/<path>` (written by
    /// [`save_scene`](crate::ctx::Ctx::save_scene), the editor, or
    /// [`WorldReflect::save`]). Entities keep their ids, so references
    /// between them hold. Components must be [reflected](WorldReflect::reflect).
    /// Its prefab instances are links: each is spawned from the prefab's file
    /// as it is now, with what the level changes on it (see "Levels link to
    /// prefabs" in the guide).
    /// The scene and the textures it names may also come from an
    /// [asset source](crate::assets::Assets::add_source).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// Game::new("Crabs", 800, 600)
    ///     .setup(|ctx| {
    ///         ctx.load_scene("levels/beach.json").expect("level");
    ///     })
    ///     .run();
    /// ```
    ///
    /// The editor's Play (`ponko editor`) starts a game in the level that is
    /// open there: the first call loads that one instead of `path`.
    ///
    /// # What a load replaces and what it keeps
    ///
    /// A scene is a world snapshot, not a whole application save: it holds
    /// entities with reflected components and reflected resources. The
    /// game's services live outside the world; a load treats them like this:
    ///
    /// | State | After `load_scene` |
    /// |---|---|
    /// | Entities | Replaced by the scene's, with the scene's ids. An old [`Entity`] handle may now name a different entity of the new scene. |
    /// | Reflected resources | Those in the scene are written; reflected ones it doesn't name stay. |
    /// | Other resources | Kept as they were (scores you didn't reflect, tuning loaded with [`load_resource`](crate::assets::Assets::load_resource), a baked navigation mesh). |
    /// | Components that aren't reflected | Gone with their entities; [`save_scene`](crate::ctx::Ctx::save_scene) reports them under `"not_saved"`. |
    /// | [`commands`](Self::commands) | Commands queued earlier in the running system are dropped: they were meant for the old entities. Commands queued after the load apply as usual. |
    #[cfg_attr(
        any(feature = "physics", feature = "physics3d"),
        doc = " | [`events`](Self::events) | Kept: events sent before the load can still be read for their usual lifetime. Entity ids inside them (such as [`CollisionStarted`](crate::collision::CollisionStarted)) refer to the old world. |"
    )]
    #[cfg_attr(
        not(any(feature = "physics", feature = "physics3d")),
        doc = " | [`events`](Self::events) | Kept: events sent before the load can still be read for their usual lifetime. Entity ids inside them (such as `CollisionStarted`) refer to the old world. |"
    )]
    /// | 2D and 3D physics | Bodies, characters and joints are removed at once (queries find nothing), then built from the new components at the next physics step, from rest unless the scene has a velocity component. Gravity, collision meshes, contact hooks and settings are kept. |
    /// | [`spatial`](Self::spatial) neighbor grid | Refilled at the start of the next simulation tick. |
    /// | 3D navigation (`NavMesh3D`, with the `navmesh` feature) | The baked mesh, a resource, is kept. Crowd agents are components, so they go with their entities; `step_navmesh3d` frees the old agents' crowd slots at its next step, and agents added to the new scene's entities (even with the same ids) start from where they are. |
    /// | [`Attached`](crate::attach::Attached), `Attached3D` (with the `3d` feature) | Reflected: the scene's attachments, to the scene's entities. [`follow_attachments`](crate::systems::follow_attachments) places them at its next run and despawns those whose entity isn't in the scene. |
    /// | 2D skeletons ([`Skeleton`](crate::skeleton2d::Skeleton)) | Reflected as `Skeleton2D`: the file each plays (loaded with the scene's assets), its clip or state, clock, parameters and skin. Skeletons built in code, with no file, aren't saved. |
    /// | 3D skeletons and morph weights | Components that aren't saved: gone with their entities unless the game adds them again. The engine's skinning scratch is rebuilt every frame from the world as it is. |
    #[cfg_attr(
        feature = "3d",
        doc = " | [`SkinOf`](crate::anim::SkinOf), [`AttachToJoint`](crate::anim::AttachToJoint), 3D joints | Reflected: the scene's, to the scene's entities. Skeletons aren't saved, so skins and joint attachments show once the game gives their entity a skeleton again. |"
    )]
    #[cfg_attr(
        not(feature = "3d"),
        doc = " | `SkinOf`, `AttachToJoint`, 3D joints | Reflected: the scene's, to the scene's entities. Skeletons aren't saved, so skins and joint attachments show once the game gives their entity a skeleton again. |"
    )]
    /// | [`PrefabParts`] | Reflected: the scene's prefab trees keep their parts, for [`despawn_prefab`](Self::despawn_prefab). |
    /// | Ground from files (`TerrainFile`, with the `3d` feature) | Saved as the file and the transform's position: loading makes the ground from its file, or keeps what is live of the same file. What the game changed with `Ctx::edit_terrain` isn't saved. A tile made in code, with no file, isn't saved. |
    /// | Forests, rocks and grass (`ScatterFile`, with the `3d` feature) | Saved as the file, the transform's position and the pieces the game took away with `Ctx::remove_scatter`: loading makes the pieces from the file. What the game changed with `Ctx::edit_scatter` isn't saved. |
    /// | Streamed ground (`LargeTerrain`, `Planet`, `FarTerrain`, with the `3d` feature) | The game keeps these, not the world: their tiles, patches, atmosphere and colliders are [derived](ponko_ecs::World::spawn_derived) and aren't saved. The load takes those in the world away; the ground's next `update` puts them back from what it had built, and never touches an entity of the scene. |
    /// | Water (`Water`, with the `3d` feature) | Reflected: the scene's, with the look, waves and current it was saved with. The game makes its surface and its passes (the underwater effect, the mirror camera, the ripples) at its next update, and takes those of the old scene's water out and frees them. |
    /// | glTF scenes (`GltfRoot`, with the `3d` feature) | Their roots and nodes aren't saved: gone, and the meshes, materials and textures made for them freed. Their prefab instances are saved, with a record of each scene: spawning the file again adopts them (see `GltfRoot::spawn`). |
    /// | [`Children`](crate::hierarchy::Children) | Reflected: the scene's children lists, in their saved order. |
    /// | Assets | Textures, meshes and collision files the scene names are loaded first and stay cached. Loaded assets are never unloaded by a load. |
    /// | Prefabs | Kept: files [`spawn_prefab`](Self::spawn_prefab) read stay cached, so spawning one after a load doesn't read it again. |
    /// | Positional sounds | A sound playing from an entity stops at the next audio update unless that entity still has the same playing source; other sounds and music keep playing. |
    /// | Light, sky, fog, weather, picture | The level's [`LevelLook`], if it has one; the look of the level before goes. What neither says is kept. |
    /// | Camera | Goes to the start the level's look gives, else kept. |
    /// | Retained UI, input, time, random seed | Kept: they belong to the game, not the scene. What is [pinned](crate::ui::UiBuilder::pin_to) to an entity goes with it; [`pin_each`](crate::ui::Ui::pin_each) makes tags for the new ones. |
    /// | 3D UI panels (`UiPanel3D`, with the `3d` feature) | Components: gone with their entities. Which panel had the keyboard is forgotten, so a new panel with the old one's id doesn't get it without a click. |
    /// | Temporal history (TAA, temporal AO, reflections) | Reset, as by `reset_temporal_history` (`3d` feature): the new scene's models have no motion from the old one's. |
    /// | Lockstep networking ([`net`](Self::net)) | Not synchronized: a load changes only this peer. In a session, load from a simulation system (every peer runs it at the same tick) or in setup (every peer runs it before the first tick). Loads from frame, late and draw systems, and tools' loads (the editor's Stop, the control endpoint), are refused while a session is connecting or running. After a session is lost, loads are local again. |
    /// | Replication ([`net`](Self::net)) | Client: the server's things aren't part of the scene; their copies are put back at once, as new entities with the state last received, and your own player is predicted on ([`Replication::entity`](crate::net::Replication::entity) finds them). Server: what replicates is what the new world marks [`Replicated`](crate::net::Replicated); the old copies leave the clients. The load itself isn't sent. |
    /// | Tools (the inspector) | Its selection is cleared: the id may name another entity now. |
    ///
    /// The physics rule also holds for [`WorldReflect::load`] called
    /// directly on `ctx.world`, except that bodies are removed at the next
    /// physics step instead of at once.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if the file is
    /// missing or names a component or resource that isn't reflected,
    /// [`Json`](crate::error::ErrorKind::Json) if it isn't a scene, and
    /// [`Unsupported`](crate::error::ErrorKind::Unsupported) when a lockstep session
    /// runs and the load would change only this peer (see above). The world,
    /// commands, physics and every other service are unchanged then; assets
    /// the scene named that did load before the failure stay cached.
    ///
    /// An image, model or sound the scene names that can't be loaded is no
    /// error: it is logged once, and pink squares, a pink cube or silence
    /// stand in for it. The name is kept, so saving the scene loses nothing,
    /// and the file takes its place when it appears (hot reload).
    pub fn load_scene(&mut self, path: &str) -> Result<(), crate::error::Error> {
        self.load_scene_with(path, LevelLook::fade(0.0))
    }

    /// [`load_scene`](Self::load_scene) that says what happens to the look:
    /// it goes over to that of the new level in some time
    /// ([`LevelLook::fade`]), or stays as it is ([`LevelLook::keep`]).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) -> Result<(), ponko::error::Error> {
    /// ctx.load_scene_with("levels/cave.json", LevelLook::fade(1.5))?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Those of [`load_scene`](Self::load_scene).
    pub fn load_scene_with(&mut self, path: &str, look: LookChange) -> Result<(), crate::error::Error> {
        let path = self.load_scene_file(path, look)?;
        self.level_began(&path, None, LevelWhy::Loaded);
        Ok(())
    }

    /// Makes the world what the level `path` is, and gives the path of the
    /// file it was: the editor's Play has its own first level.
    pub(crate) fn load_scene_file(&mut self, path: &str, look: LookChange) -> Result<String, crate::error::Error> {
        let _loading = crate::slow_frames::loading("load_scene", path);
        let starting = self.scene_file.is_none() || self.time.sim_tick() == 0;
        let path = &*crate::played::level(starting, path);
        self.check_session_load().map_err(|e| {
            crate::error::Error::new(crate::error::ErrorKind::Unsupported, e)
                .context(path)
                .with_path(path)
        })?;
        self.read_and_replace(path, look)?;
        #[cfg(feature = "physics")]
        crate::physics::warn_if_off(self, path);
        #[cfg(feature = "physics3d")]
        crate::physics3d_impl::warn_if_off(self, path);
        self.scene_file = Some(path.to_string());
        Ok(path.to_string())
    }

    /// Saves the world (its reflected components and resources) as a scene
    /// in `assets/<path>`, over the file if it exists. Web builds save only
    /// with the `editor` feature, into the browser's storage.
    ///
    /// An entity [`spawn_prefab`](Self::spawn_prefab) made is written as a
    /// link to its prefab's file with what is different here, so changing the
    /// prefab changes the level. The file keeps the order and the ids of its
    /// entities, what you typed where the world has the same, and keys the
    /// engine doesn't know: a level that is loaded and saved is the same,
    /// byte for byte. For a snapshot of a running game, with every entity as
    /// it is, use [`save_world`](Self::save_world) or [`WorldReflect::save`].
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.save_scene("levels/beach.json").expect("saved");
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Io`](crate::error::ErrorKind::Io) if the file can't be written
    /// ([`Unsupported`](crate::error::ErrorKind::Unsupported) in web builds
    /// without the `editor` feature), and
    /// [`Json`](crate::error::ErrorKind::Json), naming the component and its
    /// entity (or the resource), if a value can't be saved. The old file
    /// stays then.
    pub fn save_scene(&mut self, path: &str) -> Result<(), crate::error::Error> {
        let level = self.level_json(path)?;
        self.assets.prepared.forget(path);
        crate::assets::write_asset(path, text::write(&level).as_bytes())?;
        self.followed_level_saved(path, &level);
        Ok(())
    }

    /// Saves entity `e` (its reflected components) as a prefab in
    /// `assets/<path>`, for [`spawn_prefab`](Self::spawn_prefab). Its
    /// position isn't kept: each spawn says where. Web builds save only
    /// with the `editor` feature, into the browser's storage.
    ///
    /// The prefab holds `e`'s children too: its [`PrefabParts`](crate::prelude::PrefabParts)
    /// (if a prefab spawned it) and every entity attached to one of them,
    /// by [`Attached`](crate::attach::Attached) or its 3D form, a skin or joint attachment, or a 3D
    /// joint between two of them. Their transforms are saved relative to
    /// `e`'s, and their references to each other are kept. What `e` itself
    /// is attached to isn't in the prefab, so it spawns free.
    ///
    /// Instances of other prefabs among them stay links to their files, with
    /// what is different; if `e` itself is one, the new prefab is a variant
    /// of it. If `e` is an instance of `path`, its entities keep their ids in
    /// the file, and the file's other instances in the world get the changes,
    /// without what they changed themselves.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, palm: Entity) {
    /// ctx.save_prefab(palm, "prefabs/palm.json").expect("saved");
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::BadHandle`](crate::error::ErrorKind::BadHandle) if `e` is dead,
    /// [`Io`](crate::error::ErrorKind::Io) if the file can't be written
    /// ([`Unsupported`](crate::error::ErrorKind::Unsupported) in web builds
    /// without the `editor` feature), and
    /// [`Json`](crate::error::ErrorKind::Json), naming the component and its
    /// entity, if a value can't be saved. The old file stays then.
    pub fn save_prefab(&mut self, e: Entity, path: &str) -> Result<(), crate::error::Error> {
        self.write_prefab(e, path)
    }

    fn read_and_replace(&mut self, path: &str, look: LookChange) -> Result<(), crate::error::Error> {
        let scene = self.read_scene_json(path)?;
        let in_scene = |e: Error| e.context(path).with_path(path);
        let level = self.expand_level(&scene).map_err(in_scene)?;
        self.replace_world_and_look(&level.world, look, Show::LookAndCamera)
            .map_err(in_scene)?;
        // Attached entities have no place of their own in a level.
        crate::hierarchy::settle(&mut self.world);
        #[cfg(feature = "3d")]
        {
            self.follow_bake();
            self.check_bake(path, &scene);
        }
        if crate::control::ENV_CONTROL_HONORED {
            self.loaded = crate::control::live::all(&self.world);
        }
        self.scene_resources = crate::reflect::resources_json(&self.world)?;
        self.report_missing(path, level.missing);
        self.follow_loaded_level(path, scene, level.names);
        Ok(())
    }

    /// Says, once each, that `file` changes parts its prefabs don't have.
    fn report_missing(&mut self, file: &str, missing: Vec<String>) {
        for what in missing {
            let what = format!("{file}: {what}");
            if !self.assets.reported_parts.contains(&what) {
                ponko_base::say!(Error in file, "{what}");
                self.assets.reported_parts.insert(what);
            }
        }
    }

    /// Refuses a game's load that would change only this peer: outside a
    /// simulation system and outside setup while a lockstep session is
    /// connecting or running. Every peer runs its setup before the first
    /// tick and its simulation systems at the same ticks; frame, late and
    /// draw systems run on each peer's own clock.
    fn check_session_load(&self) -> Result<(), String> {
        if !self.session_active() || self.in_sim() || self.in_setup() {
            return Ok(());
        }
        Err(
            "a lockstep session is running and a load outside a simulation system or setup \
             would change only this peer: load from a simulation system, which every peer runs at the same tick"
                .into(),
        )
    }

    pub(crate) fn session_active(&self) -> bool {
        matches!(
            self.net.lockstep.state(),
            crate::net::LockstepState::Connecting | crate::net::LockstepState::Running
        )
    }

    /// Replaces the world with `save` (a scene or world save) for tools (the
    /// editor's Stop, the control endpoint): refused while a lockstep
    /// session is connecting or running, since a tool acts on this peer only.
    pub(crate) fn replace_world(&mut self, save: &Value) -> Result<(), crate::error::Error> {
        if self.session_active() {
            return Err(crate::error::Error::new(
                crate::error::ErrorKind::Unsupported,
                "a lockstep session is running and a tool's load would change only this peer",
            ));
        }
        self.replace_world_now(save)
    }

    /// Makes the bodies again from the components, as a load does: what a
    /// player who joins a lockstep game does with the world they get, so
    /// everybody does it in that tick.
    pub(crate) fn start_physics_over(&mut self) {
        #[cfg(feature = "physics")]
        self.physics.start_over();
        #[cfg(feature = "physics3d")]
        {
            self.physics3d.start_over();
            self.physics3d.rebuild_terrain(&mut self.world);
        }
    }

    /// Replaces the world with `save`, as [`load_scene`](Self::load_scene)
    /// describes: its assets first, then the entities, then the services
    /// that follow entity ids.
    pub(crate) fn replace_world_now(&mut self, save: &Value) -> Result<(), crate::error::Error> {
        // A save has the look of its level, but its camera is the game's.
        self.replace_world_and_look(save, LevelLook::fade(0.0), Show::Look)
    }

    fn replace_world_and_look(
        &mut self,
        save: &Value,
        change: LookChange,
        show: Show,
    ) -> Result<(), crate::error::Error> {
        #[cfg(feature = "3d")]
        self.gltf_before_world_load(save);
        crate::timers::before_world_load(&mut self.world, save);
        self.levels_before_world_load(save);
        // Migrated first, so the assets are found under the current names.
        #[allow(unused_mut)]
        let mut save = crate::reflect::migrate_save(&self.world, save)?;
        // Played together, every player looks where they look.
        #[cfg(feature = "3d")]
        if self.session_active() {
            crate::camera::rigs3d::leave_out(save.to_mut());
        }
        self.load_assets_named(&save, Missing::StandsIn)?;
        #[cfg(feature = "3d")]
        let terrain = crate::three::prepare_scene_terrain(self, &save)?;
        // Out of the way: a load changes only what the scene says of it.
        let look = self.world.remove_resource::<LevelLook>();
        if let Err(e) = self.world.load(&save) {
            let e = crate::reflect::locate_load_error(&self.world, &save, e);
            self.world.remove_resource::<LevelLook>();
            if let Some(look) = look {
                self.world.insert_resource(look);
            }
            return Err(e);
        }
        self.commands = self.world.commands();
        self.later.clear();
        self.scene_loads += 1;
        self.open_levels.clear();
        self.ui.forget_pins();
        // The camera rigs cut to the hero of the new world, who may have the
        // id of the old one.
        self.world.remove_resource::<crate::camera::feed::FedTarget>();
        #[cfg(feature = "3d")]
        crate::camera::rigs3d::after_load(&mut self.world, &save);
        #[cfg(feature = "3d")]
        self.gltf_after_world_load(&save);
        // Characters are whole when this returns: the game hangs a sword in
        // a hand right after.
        #[cfg(feature = "3d")]
        self.load_characters();
        crate::tilemap::forget_maps(self);
        crate::tilemap::follow_maps(self);
        #[cfg(feature = "3d")]
        {
            crate::blocks::forget(self);
            crate::blocks::follow(self);
        }
        // Terrain tiles, from the files their entities name.
        #[cfg(feature = "3d")]
        crate::three::restore_terrain_tiles(self, terrain)?;
        #[cfg(feature = "physics")]
        self.physics.forget_bodies();
        #[cfg(feature = "physics3d")]
        {
            self.physics3d.forget_bodies();
            self.physics3d.rebuild_terrain(&mut self.world);
        }
        #[cfg(feature = "3d")]
        {
            // Keyboard focus named an entity of the old world: the same id
            // may be another panel now, which nobody clicked.
            self.ui_state.panels.forget_focus();
            // Motion history is keyed by entity id: a same-id model of the
            // new scene has no past in the old one.
            self.gfx.reset_temporal_history();
            self.scene3d.set_quality_autotune(None);
            self.gfx.autotune = None;
        }
        #[cfg(feature = "mods-wasm")]
        if let Some(mut code) = self.world.remove_resource::<crate::mods::ModCode>() {
            code.follow(&self.world);
            self.world.insert_resource(code);
        }
        self.open_saved_levels(&save);
        self.net.replication.world_replaced(&mut self.world);
        self.dress_replicas();
        match change.seconds {
            Some(seconds) => self.change_look(seconds, show),
            None => {
                self.world.remove_resource::<LevelLook>();
                if let Some(look) = look {
                    self.world.insert_resource(look);
                }
            }
        }
        Ok(())
    }

    /// Spawns the prefab in `assets/<path>` with its position at `at` (its
    /// rotation and scale as saved) and returns its root. The file is read
    /// once, then kept.
    ///
    /// A prefab is one entity or a tree of them (a cart with its wheels, a
    /// character with what it carries): the parts are placed relative to the
    /// root, components that name another entity of the prefab
    /// ([`Attached`](crate::attach::Attached), joints, skin targets, your own
    /// components holding an [`Entity`]) name the new copy, and the root gets
    /// [`PrefabParts`] listing the others, for
    /// [`despawn_prefab`](Self::despawn_prefab). A prefab may include another
    /// one, with its root's components changed for this use (see the guide's
    /// "Prefabs with children").
    ///
    /// A `.glb` or `.gltf` file spawns as a 3D scene, an entity for every
    /// node with what its custom properties ask for (with the `3d` feature;
    /// see `GltfRoot::spawn`, which takes
    /// options, and the guide's "From Blender to the game"). `at` is then a
    /// `Vec3` or a `d3::Transform`, and the root has a
    /// `GltfRoot` instead of [`PrefabParts`].
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// for x in 0..10 {
    ///     ctx.spawn_prefab("prefabs/palm.json", vec2(x as f32 * 64.0, 400.0)).expect("palm");
    /// }
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if the file (or one
    /// it includes) is missing or a component isn't reflected,
    /// [`Json`](crate::error::ErrorKind::Json) if it isn't a prefab, a component
    /// doesn't fit, or prefabs include each other in a loop. An image, model or
    /// sound it names that can't be loaded is logged and stood in for, as in
    /// [`load_scene`](Self::load_scene). A glTF file's errors are
    /// `GltfRoot::spawn`'s, and
    /// [`Unsupported`](crate::error::ErrorKind::Unsupported) for a 2D `at`
    /// or without the `3d` feature. The error's path is `path`; nothing is
    /// spawned then.
    pub fn spawn_prefab(&mut self, path: &str, at: impl Into<Placement>) -> Result<Entity, crate::error::Error> {
        let _loading = crate::slow_frames::loading("spawn_prefab", path);
        if is_gltf(path) {
            return self.spawn_gltf_prefab(path, at.into());
        }
        self.spawn_prefab_file(path, Some(at.into()))
    }

    /// Spawns prefab file `path` at the origin of whatever space its root
    /// is in: unlike [`spawn_prefab`](Self::spawn_prefab), which places the
    /// root, this gives it no transform its file doesn't have. For the
    /// editor, which writes what it opened back.
    pub(crate) fn spawn_prefab_document(&mut self, path: &str) -> Result<Entity, crate::error::Error> {
        self.spawn_prefab_file(path, None)
    }

    /// Spawns prefab `path` where its file has it, a glTF scene at the
    /// origin.
    pub(crate) fn spawn_prefab_as_saved(&mut self, path: &str) -> Result<Entity, crate::error::Error> {
        if is_gltf(path) {
            #[cfg(feature = "3d")]
            let origin = Placement::Position3(glam::Vec3::ZERO);
            // Refused: glTF needs the `3d` feature.
            #[cfg(not(feature = "3d"))]
            let origin = Placement::Position2(Vec2::ZERO);
            return self.spawn_gltf_prefab(path, origin);
        }
        self.spawn_prefab_file(path, None)
    }

    /// Reads prefab `path` and its assets, for a later
    /// [`spawn_prefab`](Self::spawn_prefab). A glTF file is only looked for.
    pub(crate) fn load_prefab(&mut self, path: &str) -> Result<(), crate::error::Error> {
        if is_gltf(path) {
            return self
                .assets
                .asset_sources
                .read(path)
                .map(drop)
                .map_err(|e| crate::error::Error::new(crate::error::ErrorKind::NotFound, e));
        }
        self.read_prefab_files(path)
            .map_err(|e| e.context(path).with_path(path))
    }

    fn spawn_prefab_file(&mut self, path: &str, at: Option<Placement>) -> Result<Entity, crate::error::Error> {
        let in_prefab = |e: Error| e.context(path).with_path(path);
        self.read_prefab_files(path).map_err(in_prefab)?;
        if let Some(only) = self.assets.prefabs[path].single() {
            // One entity: spawned whole.
            let components = Value::Object(only.components.clone());
            let e = spawn_at(&mut self.world, components, at).map_err(in_prefab)?;
            self.world.insert(e, PrefabInstance::of(path, Vec::new(), Vec::new()));
            return self.prefab_terrain(e).map_err(in_prefab);
        }
        let mut new = |world: &mut ponko_ecs::World| world.spawn((Spawning,));
        let mut spawner = Spawner::new(&self.assets.prefabs, &mut new);
        let members = match spawner.file(&mut self.world, path) {
            Ok(members) => members,
            Err(e) => {
                for &e in &spawner.spawned {
                    self.world.despawn(e);
                }
                return Err(in_prefab(e));
            }
        };
        let root = members[0].1;
        place_root(&mut self.world, root, at);
        spawner.compose(&mut self.world);
        let missing = std::mem::take(&mut spawner.missing);
        let parts = members.into_iter().skip(1).map(|(name, _)| name).collect();
        self.world.insert(root, PrefabInstance::of(path, parts, Vec::new()));
        self.report_missing(path, missing);
        self.prefab_terrain(root).map_err(in_prefab)
    }

    /// Prefab `path` put together in a world of its own, its parts placed
    /// relative to its root, and that root.
    pub(crate) fn prefab_apart(&mut self, path: &str) -> Result<(ponko_ecs::World, Entity), crate::error::Error> {
        self.load_prefab(path)?;
        let mut world = crate::reflect::scratch(&self.world);
        let mut new = |world: &mut ponko_ecs::World| world.spawn((Spawning,));
        let mut spawner = Spawner::new(&self.assets.prefabs, &mut new);
        let members = spawner
            .file(&mut world, path)
            .map_err(|e| e.context(path).with_path(path))?;
        // Relative to the root only when nothing else moves them: the root
        // is composed last.
        let root = members[0].1;
        spawner.relative.retain(|&(_, parent)| parent != root);
        spawner.compose(&mut world);
        Ok((world, root))
    }

    /// Gives the entities of the prefab just spawned at `root` that name a
    /// terrain file their tiles, placed where the prefab put them; if a file
    /// doesn't load, the prefab goes again and the error names the file.
    fn prefab_terrain(&mut self, root: Entity) -> Result<Entity, crate::error::Error> {
        #[cfg(feature = "3d")]
        {
            let mut members = vec![root];
            if let Some(parts) = self.world.get::<PrefabParts>(root) {
                members.extend(parts.0.iter().copied());
            }
            if let Err(e) = crate::three::give_terrain_tiles(self, &members) {
                for e in members {
                    self.world.despawn(e);
                }
                return Err(e);
            }
        }
        Ok(root)
    }

    /// Despawns `root` and the [`PrefabParts`] that
    /// [`spawn_prefab`](Self::spawn_prefab) gave it, and returns how many
    /// entities that was. An entity without parts is despawned alone, so this
    /// also suits entities that didn't come from a prefab. The root of a glTF
    /// scene goes with every node's entity, and with the meshes and collision
    /// shapes made for it once no other scene of the file uses them.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let cart = ctx.spawn_prefab("prefabs/cart.json", vec2(100.0, 200.0)).expect("cart");
    /// ctx.despawn_prefab(cart); // the cart and its wheels
    /// # }
    /// ```
    pub fn despawn_prefab(&mut self, root: Entity) -> usize {
        #[cfg(feature = "3d")]
        if let Some(n) = self.despawn_gltf(root) {
            return n;
        }
        let parts = self
            .world
            .get::<PrefabParts>(root)
            .map(|p| p.0.clone())
            .unwrap_or_default();
        let mut n = usize::from(self.world.despawn(root));
        for part in parts {
            n += usize::from(self.world.despawn(part));
        }
        n
    }

    /// Despawns `root` with all that came with it or hangs off it: its
    /// children, and what the levels, prefabs and glTF scenes in there spawned.
    pub(crate) fn despawn_with_all(&mut self, root: Entity) {
        use crate::hierarchy::WorldHierarchy;
        let mut todo = vec![root];
        while let Some(e) = todo.pop() {
            todo.extend(self.world.children(e));
            if self.is_level(e) {
                let belong = self.world.query_ref::<(Entity, &crate::level_memory::BelongsToLevel)>();
                todo.extend(belong.iter().filter(|(_, of)| of.0 == e).map(|(e, _)| e));
            }
            if let Some(level) = self.world.get::<crate::tilemap::LevelRoot>(e) {
                todo.extend(&level.entities);
            }
            if let Some(parts) = self.world.get::<PrefabParts>(e) {
                todo.extend(&parts.0);
            }
            #[cfg(feature = "3d")]
            if let Some(scene) = self.world.get::<crate::d3::GltfRoot>(e) {
                // The nodes go with the scene; what the game hung on them is
                // looked up while they are there.
                let nodes: Vec<Entity> = scene.entities().map(|(_, node)| node).collect();
                for node in nodes {
                    todo.extend(self.world.children(node));
                }
                self.despawn_gltf(e);
                continue;
            }
            self.world.despawn(e);
        }
    }

    /// Whether `root` is the root of a level spawned into the world.
    pub(crate) fn is_level(&self, root: Entity) -> bool {
        self.world.has::<crate::tilemap::LevelRoot>(root)
            || self.world.has::<SceneRoot>(root)
            || self.world.has::<crate::level_memory::Entered>(root)
    }

    /// A glTF file spawned as a prefab: a scene with default options.
    fn spawn_gltf_prefab(&mut self, path: &str, at: Placement) -> Result<Entity, crate::error::Error> {
        #[cfg(feature = "3d")]
        {
            let at = match at {
                Placement::Position3(at) => crate::d3::Transform::at(at),
                Placement::D3(at) => at,
                Placement::Position2(_) | Placement::D2(_) => {
                    return Err(crate::error::Error::new(
                        crate::error::ErrorKind::Unsupported,
                        "a glTF file is a 3D scene: place it with a Vec3 or a d3::Transform",
                    )
                    .with_path(path));
                }
            };
            self.spawn_gltf(path, at, crate::d3::GltfOptions::default())
        }
        #[cfg(not(feature = "3d"))]
        {
            let _ = at;
            Err(crate::error::Error::new(
                crate::error::ErrorKind::Unsupported,
                "glTF files spawn as scenes with the `3d` feature",
            )
            .with_path(path))
        }
    }

    /// Reads prefab file `path` and those it includes, with their assets,
    /// unless they were read before.
    fn read_prefab_files(&mut self, path: &str) -> Result<(), Error> {
        let mut seen = vec![path.to_string()];
        let mut next = 0;
        while let Some(at) = seen.get(next).cloned() {
            next += 1;
            let file = match self.assets.prefabs.get(&at) {
                Some(file) => file.clone(),
                None => {
                    let named = |e: Error| if at == path { e } else { e.context(at.as_str()) };
                    let file = if at == path {
                        self.read_prefab(&at)
                    } else {
                        crate::assets::named::by_data(|| self.read_prefab(&at))
                    };
                    let file = file.map_err(named)?;
                    self.assets.prefabs.insert(at, file.clone());
                    file
                }
            };
            for inner in file.includes() {
                if !seen.iter().any(|p| p == inner) {
                    seen.push(inner.to_string());
                }
            }
        }
        Ok(())
    }

    /// Prefab file `path` as it is now, checked and its assets loaded.
    fn read_prefab(&mut self, path: &str) -> Result<std::rc::Rc<PrefabFile>, Error> {
        if is_gltf(path) {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "a level or prefab can't link to a glTF file: spawn the scene with `ctx.spawn_prefab` or \
                 `GltfRoot::spawn`, or give an entity its mesh with `Model`",
            ));
        }
        let (origin, text) = self.assets.read_text(path)?;
        if let crate::assets::Origin::File(file) = origin {
            // Also when it doesn't parse: the next save of it might.
            self.assets.watcher.watch(path, file, crate::hot_reload::Asset::Prefab);
        }
        // The caller names the file.
        let json: Value = serde_json::from_str(&text).map_err(|e| crate::error::json_syntax(&text, &e))?;
        let file = PrefabFile::parse(&json).map_err(|e| Error::new(ErrorKind::Json, e))?;
        for entry in &file.entries {
            self.load_assets_named(&Value::Object(entry.components.clone()), Missing::StandsIn)?;
            for part in &entry.parts {
                self.load_assets_named(&Value::Object(part.components.clone()), Missing::StandsIn)?;
            }
        }
        Ok(std::rc::Rc::new(file))
    }
}

/// The other entities [`Ctx::spawn_prefab`] spawned with a prefab's root: its
/// parts, and the entities of the prefabs it includes.
///
/// Reflected, so saved worlds and scenes keep it; [`Ctx::despawn_prefab`]
/// removes them with the root, and
/// [`save_prefab`](crate::ctx::Ctx::save_prefab) on the root saves them with
/// it. A prefab of one entity has none.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// let cart = ctx.spawn_prefab("prefabs/cart.json", vec2(0.0, 0.0)).expect("cart");
/// let parts = ctx.world.get::<PrefabParts>(cart).map_or(0, |p| p.0.len());
/// println!("a cart and {parts} parts");
/// # }
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, Component)]
pub struct PrefabParts(pub Vec<Entity>);

/// Puts a prefab tree's root at `at`, as [`spawn_at`] does for one entity.
fn place_root(world: &mut ponko_ecs::World, root: Entity, at: Option<Placement>) {
    use crate::d2::Transform as T2;
    let Some(at) = at else {
        if let Some(t) = world.get_mut::<T2>(root) {
            t.position = Vec2::ZERO;
        }
        #[cfg(feature = "3d")]
        if let Some(t) = world.get_mut::<crate::d3::Transform>(root) {
            t.position = glam::Vec3::ZERO;
        }
        return;
    };
    match at {
        Placement::Position2(at) => match world.get_mut::<T2>(root) {
            Some(t) => t.position = at,
            None => drop(world.insert(root, T2::at(at))),
        },
        Placement::D2(at) => drop(world.insert(root, at)),
        #[cfg(feature = "3d")]
        Placement::Position3(at) => match world.get_mut::<crate::d3::Transform>(root) {
            Some(t) => t.position = at,
            None => drop(world.insert(root, crate::d3::Transform::at(at))),
        },
        #[cfg(feature = "3d")]
        Placement::D3(at) => drop(world.insert(root, at)),
    }
}

/// Turns `part`'s transforms, relative to `parent`'s, into world ones.
fn compose(world: &mut ponko_ecs::World, part: Entity, parent: Entity) {
    use crate::d2::Transform as T2;
    if let Some(&p) = world.get::<T2>(parent)
        && let Some(t) = world.get_mut::<T2>(part)
    {
        *t = p.to_world(t);
    }
    #[cfg(feature = "3d")]
    if let Some(&p) = world.get::<crate::d3::Transform>(parent)
        && let Some(t) = world.get_mut::<crate::d3::Transform>(part)
    {
        *t = crate::attach::compose3d(&p, t);
    }
}

/// What `e` hangs off by its transform.
fn attached_to(world: &ponko_ecs::World, e: Entity) -> impl Iterator<Item = Entity> + use<> {
    let d2 = world.get::<crate::attach::Attached>(e).map(|on| on.to);
    #[cfg(feature = "3d")]
    let d3 = world.get::<crate::attach::Attached3D>(e).map(|on| on.to);
    #[cfg(not(feature = "3d"))]
    let d3 = None;
    d2.into_iter().chain(d3)
}

/// Puts `e` where what it hangs off puts it, as the next tick would.
fn hang(world: &mut ponko_ecs::World, e: Entity) {
    use crate::d2::Transform as T2;
    if let Some(&on) = world.get::<crate::attach::Attached>(e)
        && let (Some(to), Some(&t)) = (world.get::<T2>(on.to), world.get::<T2>(e))
    {
        let at = on.place(to, t.scale);
        // Only what moves counts as changed.
        if at != t {
            world.insert(e, at);
        }
    }
    #[cfg(feature = "3d")]
    if let Some(&on) = world.get::<crate::attach::Attached3D>(e)
        && let (Some(to), Some(&t)) = (world.get(on.to), world.get::<crate::d3::Transform>(e))
    {
        let at = crate::attach::compose3d(to, &on.offset);
        if at != t {
            world.insert(e, at);
        }
    }
}

/// `t` relative to `r`: the inverse of [`compose`], exact unless a scale is
/// zero, or non-uniform and rotated.
fn relative2d(r: &crate::d2::Transform, t: &crate::d2::Transform) -> crate::d2::Transform {
    r.to_local(t)
}

/// [`relative2d`] in 3D.
#[cfg(feature = "3d")]
use crate::attach::relative3d;

/// The components that hang an entity off another one.
pub(crate) const PARENT_LINKS: [&str; 4] = ["Attached", "Attached3D", "AttachToJoint", "SkinOf"];

/// The entity that component `name` of `e` hangs it off, if it's one of
/// [`PARENT_LINKS`].
pub(crate) fn link_target(world: &ponko_ecs::World, e: Entity, name: &str) -> Option<Entity> {
    match name {
        "Attached" => world.get::<crate::attach::Attached>(e).map(|a| a.to),
        #[cfg(feature = "3d")]
        "Attached3D" => world.get::<crate::attach::Attached3D>(e).map(|a| a.to),
        #[cfg(feature = "3d")]
        "AttachToJoint" => world.get::<crate::anim::AttachToJoint>(e).map(|a| a.skeleton),
        #[cfg(feature = "3d")]
        "SkinOf" => world.get::<crate::anim::SkinOf>(e).map(|s| s.0),
        _ => None,
    }
}

/// `root` and what [`save_prefab`](crate::ctx::Ctx::save_prefab) saves
/// with it, root first: its [`PrefabParts`], then whatever is attached to
/// those (by [`Attached`](crate::attach::Attached) or its 3D form, a skin or joint attachment,
/// or a 3D joint between two of them), until nothing more is.
pub(crate) fn prefab_members(world: &ponko_ecs::World, root: Entity) -> Vec<Entity> {
    let mut members = vec![root];
    if let Some(parts) = world.get::<PrefabParts>(root) {
        members.extend(parts.0.iter().copied().filter(|&p| p != root));
    }
    members.retain(|&e| world.is_alive(e));
    let mut set: std::collections::HashSet<Entity> = members.iter().copied().collect();
    let everyone: Vec<Entity> = world
        .raw_ref()
        .archetypes()
        .iter()
        .flat_map(|a| a.entities().iter().copied())
        .collect();
    // Whether `e` hangs off an entity of `set`.
    let attached = |e: Entity, set: &std::collections::HashSet<Entity>| {
        let mut to = Vec::new();
        to.extend(world.get::<crate::attach::Attached>(e).map(|a| a.to));
        #[cfg(feature = "3d")]
        {
            to.extend(world.get::<crate::attach::Attached3D>(e).map(|a| a.to));
            to.extend(world.get::<crate::anim::SkinOf>(e).map(|s| s.0));
            to.extend(world.get::<crate::anim::AttachToJoint>(e).map(|a| a.skeleton));
        }
        #[cfg(feature = "physics")]
        if let Some(j) = world.get::<crate::d2::Joint>(e)
            && set.contains(&j.body_a)
            && set.contains(&j.body_b)
        {
            return true;
        }
        #[cfg(feature = "physics3d")]
        if let Some(j) = world.get::<crate::d3::Joint>(e)
            && set.contains(&j.body_a)
            && set.contains(&j.body_b)
        {
            return true;
        }
        to.iter().any(|t| set.contains(t))
    };
    loop {
        let found: Vec<Entity> = everyone
            .iter()
            .copied()
            .filter(|e| !set.contains(e) && attached(*e, &set))
            .collect();
        if found.is_empty() {
            break;
        }
        set.extend(found.iter().copied());
        members.extend(found);
    }
    members[1..].sort_unstable();
    members
}

impl crate::assets::Assets {
    /// Says that field `field` of reflected component `T` names an asset,
    /// and how to load it: before a scene or prefab is spawned
    /// ([`load_scene`](Ctx::load_scene), [`spawn_prefab`](Ctx::spawn_prefab),
    /// the editor and the control endpoint), `load` is called with every
    /// name found there, the way the textures of `Sprite`s and meshes of
    /// `Model`s are loaded first.
    ///
    /// The component keeps the asset's name (a `String`, or a list of
    /// them), not a handle: scenes save it as written, and a system gets
    /// the handle by loading the name again, which returns the cached one.
    /// `load` decides what the name means, so it covers your own asset
    /// types too ([`load_with`](Self::load_with) into a
    /// resource). Names are found through the [asset
    /// sources](Self::add_source) like any other load.
    ///
    /// `load` returns a [`crate::error::Error`], so the engine's `try_` loaders
    /// can be returned as they are; [`Error::new`](crate::error::Error::new) makes
    /// one for your own asset types.
    ///
    /// The field may hold a name or a list of names; other values are
    /// skipped (the component's own deserialization reports them). A
    /// failing `load` fails the scene load before any entity changes, with
    /// the component, field and name in the message. Calling this again
    /// for the same component and field replaces its loader.
    ///
    /// ```
    /// use ponko::assets::MemorySource;
    /// # use ponko::prelude::*;
    /// /// A shop item: its icon is an image, saved by name.
    /// #[derive(Clone, serde::Serialize, serde::Deserialize, Component)]
    /// struct ShopItem {
    ///     icon: String,
    /// }
    ///
    /// # let mut red = Vec::new();
    /// # image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255]))
    /// #     .write_to(&mut std::io::Cursor::new(&mut red), image::ImageFormat::Png)
    /// #     .unwrap();
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    /// #   ctx.world.reflect::<ShopItem>(); // by itself in a game
    ///     ctx.assets.scene_asset_field::<ShopItem>("icon", |ctx, name| ctx.gfx.try_load_texture(name).map(|_| ()));
    ///     // A scene with one shop item, kept in memory with its icon.
    ///     ctx.world.spawn((ShopItem { icon: "icons/apple.png".into() },));
    ///     let shop = serde_json::to_string(&ctx.world.save().unwrap()).unwrap();
    ///     ctx.assets.add_source(MemorySource::new("shop").with("shop.json", shop).with("icons/apple.png", red));
    ///
    ///     ctx.load_scene("shop.json").unwrap(); // loads "icons/apple.png" first
    ///     let item = ctx.world.query::<&ShopItem>().iter().next().unwrap().clone();
    ///     let icon = ctx.gfx.load_texture(&item.icon); // the cached texture
    ///     assert_eq!(icon.width(), 1);
    /// });
    /// ```
    pub fn scene_asset_field<T: Component>(
        &mut self,
        field: &str,
        load: impl Fn(&mut Ctx, &str) -> Result<(), crate::error::Error> + 'static,
    ) {
        let component = crate::reflect::default_name::<T>();
        let entry = SceneAssetField {
            component,
            field: field.to_string(),
            load: std::rc::Rc::new(load),
        };
        match self
            .scene_asset_fields
            .iter_mut()
            .find(|f| f.component == entry.component && f.field == entry.field)
        {
            Some(existing) => *existing = entry,
            None => self.scene_asset_fields.push(entry),
        }
    }
}

impl Ctx {
    /// The names in `json` under asset field number `i` of those registered
    /// with [`scene_asset_field`](crate::assets::Assets::scene_asset_field).
    fn scene_asset_names(&self, i: usize, json: &Value) -> Vec<String> {
        let f = &self.assets.scene_asset_fields[i];
        let mut names = Vec::new();
        field_names(json, &f.component, &f.field, &mut names);
        names
    }

    /// Loads `name`, which asset field number `i` has.
    fn load_scene_asset_field(&mut self, i: usize, name: &str, missing: Missing) -> Result<(), crate::error::Error> {
        let load = self.assets.scene_asset_fields[i].load.clone();
        let Err(e) = load(self, name) else { return Ok(()) };
        let f = &self.assets.scene_asset_fields[i];
        let e = e.context(format!("{}.{} \"{name}\"", f.component, f.field));
        if missing == Missing::Fails || !self.stand_in_for(name, &e) {
            return Err(e);
        }
        Ok(())
    }
}

/// The names under every registered asset field
/// ([`Assets::scene_asset_field`](crate::assets::Assets::scene_asset_field))
/// anywhere in `json`, for checking that they exist.
pub(crate) fn scene_asset_field_names(fields: &[SceneAssetField], json: &Value, out: &mut Vec<String>) {
    for f in fields {
        field_names(json, &f.component, &f.field, out);
    }
}

/// The names (a string, or the strings of a list) under `component`
/// objects' `field` anywhere in `json`.
fn field_names(json: &Value, component: &str, field: &str, out: &mut Vec<String>) {
    match json {
        Value::Object(map) => {
            for (k, value) in map {
                if k == component && value.is_object() {
                    match value.get(field) {
                        Some(Value::String(name)) => out.push(name.clone()),
                        Some(Value::Array(list)) => out.extend(list.iter().filter_map(Value::as_str).map(String::from)),
                        _ => {}
                    }
                } else {
                    field_names(value, component, field, out);
                }
            }
        }
        Value::Array(list) => list.iter().for_each(|v| field_names(v, component, field, out)),
        _ => {}
    }
}

/// Spawns `components` with the position set to `at` (adding a transform if
/// there's none).
/// Whether `path` names a glTF file (`.gltf` or `.glb`), which
/// [`Ctx::spawn_prefab`](crate::ctx::Ctx::spawn_prefab) spawns as a scene.
pub(crate) fn is_gltf(path: &str) -> bool {
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str());
    ext.is_some_and(|e| e.eq_ignore_ascii_case("gltf") || e.eq_ignore_ascii_case("glb"))
}

/// Spawns `components` at `at`; `None`: at the origin, with only the
/// transforms they have.
fn spawn_at(
    world: &mut ponko_ecs::World,
    mut components: Value,
    at: Option<Placement>,
) -> Result<Entity, crate::error::Error> {
    let Some(at) = at else {
        let e = world
            .spawn_json(components)
            .map_err(|e| crate::reflect::explain_error(world, e))?;
        place_root(world, e, None);
        return Ok(e);
    };
    match at {
        Placement::Position2(at) => match components.get_mut("Transform2D") {
            Some(t) => t["position"] = json!([at.x, at.y]),
            None => components["Transform2D"] = serde_json::to_value(crate::d2::Transform::at(at))?,
        },
        Placement::D2(at) => {
            components["Transform2D"] = serde_json::to_value(at)?;
        }
        #[cfg(feature = "3d")]
        Placement::Position3(at) => match components.get_mut("Transform3D") {
            Some(t) => t["position"] = json!([at.x, at.y, at.z]),
            None => components["Transform3D"] = serde_json::to_value(crate::d3::Transform::at(at))?,
        },
        #[cfg(feature = "3d")]
        Placement::D3(at) => {
            components["Transform3D"] = serde_json::to_value(at)?;
        }
    }
    world
        .spawn_json(components)
        .map_err(|e| crate::reflect::explain_error(world, e))
}

/// Where [`Ctx::spawn_prefab`](crate::ctx::Ctx::spawn_prefab) puts a prefab: a
/// `Vec2` or `Vec3` moves it and keeps its saved rotation and scale; a
/// `d2::Transform` or `d3::Transform` sets all three. Serialized component
/// names stay stable. Variants depend on features (`3d`), so the enum is
/// `#[non_exhaustive]`: build one with `.into()` or `Placement::from`.
///
/// `spawn_prefab` takes `impl Into<Placement>`, so an argument whose type the
/// compiler used to infer as `Vec2` (`Default::default()`, `(x, y).into()`)
/// now needs its type written out: `Vec2::ZERO`, `vec2(x, y)`.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum Placement {
    /// Repositions a 2D prefab, preserving saved rotation and scale.
    Position2(glam::Vec2),
    /// Repositions a 3D prefab, preserving saved rotation and scale.
    #[cfg(feature = "3d")]
    Position3(glam::Vec3),
    /// A 2D position/transform.
    D2(crate::d2::Transform),
    /// A 3D position/transform.
    #[cfg(feature = "3d")]
    D3(crate::d3::Transform),
}
impl From<Vec2> for Placement {
    fn from(at: Vec2) -> Self {
        Self::Position2(at)
    }
}
impl From<crate::d2::Transform> for Placement {
    fn from(at: crate::d2::Transform) -> Self {
        Self::D2(at)
    }
}
#[cfg(feature = "3d")]
impl From<glam::Vec3> for Placement {
    fn from(at: glam::Vec3) -> Self {
        Self::Position3(at)
    }
}
#[cfg(feature = "3d")]
impl From<crate::d3::Transform> for Placement {
    fn from(at: crate::d3::Transform) -> Self {
        Self::D3(at)
    }
}

/// Loads during a lockstep session: refused where only one peer would load,
/// taken where every peer does (setup, simulation systems).
#[cfg(test)]
mod lockstep_tests {
    use serde::{Deserialize, Serialize};
    use serde_json::json;

    use crate::net::Desync;
    use crate::net::Lockstep;
    use crate::net::LockstepState;
    use crate::{ctx::Ctx, game::Game, reflect::WorldReflect};
    use ponko_ecs::{Component, World};

    #[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Component)]
    struct Tag(u32);

    /// A scene in `assets/` (for `load_scene`) and the same world in a plain
    /// file in the working folder (for the control endpoint's `world.load`,
    /// which takes paths relative to it), deleted afterwards.
    struct Files {
        asset: &'static str,
        plain: String,
    }
    impl Files {
        fn new(asset: &'static str) -> Self {
            let mut world = World::new();
            world.reflect::<Tag>();
            world.spawn((Tag(7),));
            let text = serde_json::to_string(&world.save().unwrap()).unwrap();
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
            std::fs::write(root.join("assets").join(asset), &text).unwrap();
            let plain = format!("ponko-test-{}-{asset}", std::process::id());
            std::fs::write(&plain, &text).unwrap();
            Self { asset, plain }
        }
    }
    impl Drop for Files {
        fn drop(&mut self) {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
            let _ = std::fs::remove_file(root.join("assets").join(self.asset));
            let _ = std::fs::remove_file(&self.plain);
        }
    }

    fn tags(ctx: &mut Ctx) -> Vec<u32> {
        let mut t: Vec<u32> = ctx.world.query::<&Tag>().iter().map(|t| t.0).collect();
        t.sort_unstable();
        t
    }

    /// Every way to load that only this peer would make: each must fail and
    /// leave the world as it was.
    fn assert_every_local_load_is_refused(ctx: &mut Ctx, files: &Files) {
        let before = WorldReflect::save(&ctx.world).unwrap();
        let plain = files.plain.as_str();
        let errors: [String; 4] = [
            ctx.load_scene(files.asset).unwrap_err().into(),
            ctx.load_scene(files.asset).unwrap_err().into(),
            crate::control::handle(ctx, "scene.load", &json!({ "path": files.asset })).unwrap_err(),
            crate::control::handle(ctx, "world.load", &json!({ "path": plain })).unwrap_err(),
        ];
        for e in &errors {
            assert!(e.contains("lockstep session"), "{e}");
        }
        assert_eq!(WorldReflect::save(&ctx.world).unwrap(), before, "nothing changed");
    }

    /// Runs two loopback peers for `ticks`; returns each one's tags and desync.
    fn two_peers(
        ticks: u64,
        setup: fn(&mut Ctx, &Files),
        tick: fn(&mut Ctx, &Files),
        files: &std::sync::Arc<Files>,
    ) -> Vec<(Vec<u32>, Option<Desync>)> {
        let runs: Vec<_> = Lockstep::loopback(2)
            .into_iter()
            .map(|net| {
                let (f1, f2) = (files.clone(), files.clone());
                std::thread::spawn(move || {
                    let mut world = Game::new("t", 1, 1)
                        .lockstep(net.checksum_every(5))
                        .sim_system(move |ctx: &mut Ctx| {
                            ctx.net.lockstep.set_input(&(ctx.time.sim_tick() as u32));
                            tick(ctx, &f1);
                            if ctx.time.sim_tick() + 1 == ticks {
                                let desync = ctx.net.lockstep.desync().cloned();
                                ctx.world.insert_resource(Some(desync));
                            }
                        })
                        .run_headless_with(ticks, move |ctx| {
                            ctx.world.reflect::<Tag>();
                            ctx.world.spawn((Tag(1),));
                            setup(ctx, &f2);
                        });
                    let desync = world
                        .remove_resource::<Option<Option<Desync>>>()
                        .expect("every tick ran");
                    let mut t: Vec<u32> = world.query::<&Tag>().iter().map(|t| t.0).collect();
                    t.sort_unstable();
                    (t, desync.flatten())
                })
            })
            .collect();
        runs.into_iter().map(|r| r.join().unwrap()).collect()
    }

    #[test]
    fn loads_outside_simulation_systems_are_refused_while_a_session_runs() {
        let files = std::sync::Arc::new(Files::new("test-scene-lockstep-running.json"));
        let runs = two_peers(
            20,
            |_, _| {},
            |ctx, files| {
                if ctx.time.sim_tick() == 8 {
                    assert_eq!(ctx.net.lockstep.state(), LockstepState::Running);
                    // As in a frame, late or draw system, or a tool between ticks.
                    ctx.set_in_sim(false);
                    assert_every_local_load_is_refused(ctx, files);
                    ctx.set_in_sim(true);
                    assert_eq!(tags(ctx), [1]);
                    ctx.load_scene(files.asset).unwrap();
                }
            },
            &files,
        );
        for (tags, desync) in runs {
            assert_eq!(desync, None);
            assert_eq!(tags, [7], "the scene, on both peers");
        }
    }

    #[test]
    fn a_frame_systems_load_while_connecting_is_refused() {
        let files = std::sync::Arc::new(Files::new("test-scene-lockstep-connecting.json"));
        let runs = two_peers(
            10,
            |ctx, files| {
                assert_eq!(ctx.net.lockstep.state(), LockstepState::Connecting);
                // As in a frame system while the peers are still connecting.
                ctx.set_in_setup(false);
                assert_every_local_load_is_refused(ctx, files);
                ctx.set_in_setup(true);
            },
            |_, _| {},
            &files,
        );
        for (tags, desync) in runs {
            assert_eq!(desync, None);
            assert_eq!(tags, [1], "nothing loaded");
        }
    }

    #[test]
    fn setup_and_simulation_loads_still_work_on_every_peer() {
        let files = std::sync::Arc::new(Files::new("test-scene-lockstep-works.json"));
        let runs = two_peers(
            20,
            |ctx, files| {
                assert_eq!(ctx.net.lockstep.state(), LockstepState::Connecting);
                ctx.load_scene(files.asset).unwrap();
                assert_eq!(tags(ctx), [7]);
                ctx.world.query::<&mut Tag>().for_each(|t| t.0 = 2);
            },
            |ctx, files| {
                if ctx.time.sim_tick() == 8 {
                    assert_eq!(tags(ctx), [2]);
                    ctx.load_scene(files.asset).unwrap();
                }
            },
            &files,
        );
        for (tags, desync) in runs {
            assert_eq!(desync, None, "both peers loaded at the same tick");
            assert_eq!(tags, [7]);
        }
    }
}
