//! What `src/three/animator/character.rs` in `crates/ponko_render` leaves to the engine.

#[allow(unused_imports)]
pub use ponko_render::three::animator::character::*;
use std::sync::Arc;

use ponko_ecs::Entity;

use crate::assets::named::by_data;
use crate::error::{Error, ErrorKind, OrPanic};
use crate::gfx::Graphics;
use crate::three::{Model, Skeleton};

impl Graphics {
    /// A character from one glTF file, ready to spawn: its mesh, its
    /// skeleton and every clip of the file, played by name. The entity
    /// needs a [`Transform`](crate::d3::Transform) beside it; the
    /// [`Model`] and the [`Skeleton`] come with the
    /// [`CharacterAnimator`]. Load it once per character; the file is read
    /// the first time.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let guard = ctx.gfx.load_character("models/guard.glb");
    /// ctx.world.spawn((d3::Transform::at(vec3(2.0, 0.0, 0.0)), guard));
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If the file can't be loaded, or has no skeleton or no clips; the
    /// message says which and what to do in the 3D editor. See
    /// [`try_load_character`](Self::try_load_character).
    #[track_caller]
    pub fn load_character(&mut self, path: &str) -> CharacterAnimator {
        self.try_load_character(path).or_panic()
    }

    /// [`load_character`](Self::load_character) with errors as values.
    ///
    /// # Errors
    ///
    /// Those of [`try_load_mesh`](Self::try_load_mesh), and
    /// [`ErrorKind::NotFound`] for a file without a skeleton or without
    /// clips.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_load_character("models/missing.glb").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::NotFound);
    /// });
    /// ```
    pub fn try_load_character(&mut self, path: &str) -> Result<CharacterAnimator, Error> {
        let _loading = crate::slow_frames::loading("load_character", path);
        let mut character = CharacterAnimator::new(path);
        character.attach(self.character_library(&character.files, &character.events, None)?);
        Ok(character)
    }

    /// Reads the clips and the skeleton of the `CharacterAnimator` that
    /// `json` is, for the level that has it. What is wrong is said when that
    /// is loaded.
    pub(crate) fn load_character_named(&mut self, json: &serde_json::Value) {
        if let Ok(a) = ponko_base::floats::read::<CharacterAnimator>(json) {
            let _ = self.character_library(&a.files, &a.events, a.graph.as_ref());
        }
    }

    /// The clips of `files` with `events` on them; the same for every
    /// character of them.
    fn character_library(
        &mut self,
        files: &[Arc<str>],
        events: &[ClipEvent],
        graph: Option<&Arc<str>>,
    ) -> Result<Arc<Library>, Error> {
        let known = |l: &&Arc<Library>| l.files == files && l.events == events && l.graph.0.as_ref() == graph;
        if let Some(library) = self.files3d.characters.iter().find(known).cloned() {
            if self.is_live(library.mesh) {
                return Ok(library);
            }
            // The game freed the mesh.
            self.files3d.characters.retain(|l| !Arc::ptr_eq(l, &library));
        }
        let missing = |path: &str, message: String| Error::new(ErrorKind::NotFound, message).with_path(path);
        let model = &*files[0];
        let mesh = self.try_load_mesh(model)?;
        let skeleton = self.try_load_skeleton(model).map_err(|_| {
            missing(
                model,
                format!(
                    "{model} has no skeleton, so its model can't be animated. In Blender: give the mesh an \
                     Armature modifier and export with \"Skinning\" (under Data) on; for a model that stands \
                     still, `load_mesh` is enough"
                ),
            )
        })?;
        let mut clips = Vec::new();
        for file in files {
            clips.extend(self.try_load_clips(file)?);
        }
        if clips.is_empty() {
            return Err(missing(
                model,
                format!(
                    "{model} has a skeleton but no animation clips. In Blender: export with \"Animation\" on, and \
                     give each clip its own action (or a track in the NLA editor). If the clips are in another \
                     file: CharacterAnimator::new(\"{model}\").with_clips(\"that file\")"
                ),
            ));
        }
        let text = graph.and_then(|file| self.graph_text(file));
        let library = Library::new(files, events, mesh, skeleton, clips, (graph, text.as_deref()))
            .map_err(|e| Error::new(ErrorKind::Invalid, format!("{model}: {e}")).with_path(model))?;
        let library = Arc::new(library);
        self.files3d.characters.push(library.clone());
        Ok(library)
    }
}

impl Graphics {
    /// The text of a graph's file: the last that could be read.
    fn graph_text(&mut self, file: &Arc<str>) -> Option<String> {
        if let Some(text) = self.files3d.graphs.get(&**file) {
            return Some(text.clone());
        }
        // Also one that is wrong or isn't there yet: it is put right while
        // the game runs.
        if let Some(place) = self.place_of(file) {
            self.watcher.watch(file, place, crate::hot_reload::Asset::Graph);
        }
        match self.read_graph(file) {
            Ok(text) => {
                self.files3d.graphs.insert(file.to_string(), text.clone());
                Some(text)
            }
            Err(e) => {
                ponko_base::say!(Error in file, "{e}");
                None
            }
        }
    }

    /// Reads a graph's file and whether it is one.
    fn read_graph(&self, file: &str) -> Result<String, Error> {
        let text = self.asset_sources.find(file)?.into_text(file)?;
        let wrong = |e: String| Error::new(ErrorKind::Invalid, format!("{file}: {e}")).with_path(file);
        ponko_anim::graph::file::GraphFile::from_json(&text)
            .and_then(|graph| graph.read())
            .map_err(wrong)?;
        Ok(text)
    }
}

/// # Animation graphs
impl crate::ctx::Ctx {
    /// Reads the animation graph in `path` again and has every character with
    /// it go on from the state it is in. Hot reload does it for files that
    /// change; a tool calls it for what it made of one.
    ///
    /// # Errors
    ///
    /// Says what is wrong with the file; the characters go on with the graph
    /// they had.
    pub fn reload_graph(&mut self, path: &str) -> Result<(), Error> {
        let text = self.gfx.read_graph(path)?;
        self.gfx.files3d.graphs.insert(path.to_string(), text);
        self.gfx
            .files3d
            .characters
            .retain(|l| l.graph.0.as_deref() != Some(path));
        self.world.query::<&mut CharacterAnimator>().for_each(|a| {
            if a.graph() == Some(path) {
                a.reload();
            }
        });
        Ok(())
    }
}

impl crate::ctx::Ctx {
    /// Tells the characters whose graph follows it how they move: what their
    /// [`Character`](crate::d3::Character) does, theirs or the one they are
    /// attached to, and without one how their place changes.
    pub(crate) fn follow_characters(&mut self, passed: crate::time::Passed) {
        #[cfg(feature = "physics3d")]
        use crate::attach::Attached3D;
        use crate::three::Transform3D;
        let mut all = std::mem::take(&mut self.gfx.files3d.followers);
        self.world
            .query::<(Entity, &CharacterAnimator)>()
            .for_each(|(e, a)| all.extend(a.follows().then_some(e)));
        for e in all.drain(..) {
            let world = &mut self.world;
            let dt = passed.of(world.get::<crate::time::RealTime>(e));
            let Some(place) = world.get::<Transform3D>(e).copied().filter(|_| dt > 0.0) else {
                continue;
            };
            #[allow(unused_mut)]
            let mut walk = None;
            #[cfg(feature = "physics3d")]
            {
                // The body often hangs from who walks.
                let mut at = Some(e);
                for _ in 0..4 {
                    let Some(now) = at.filter(|_| walk.is_none()) else {
                        break;
                    };
                    walk = (world.get::<crate::d3::Character>(now)).map(|c| (c.velocity, c.grounded));
                    at = world.get::<Attached3D>(now).map(|a| a.to);
                }
            }
            let Some(animator) = world.get_mut::<CharacterAnimator>(e) else {
                continue;
            };
            let was = animator.was_at(place.position);
            let (velocity, on_floor) =
                walk.unwrap_or_else(|| ((place.position - was.unwrap_or(place.position)) / dt, true));
            let walk = super::graph_file::Walk {
                velocity,
                facing: place.rotation,
                on_floor,
            };
            animator.moved(walk, dt);
        }
        self.gfx.files3d.followers = all;
    }

    /// Loads the files of the characters that came from a prefab or a save,
    /// or whose files changed.
    pub(crate) fn load_characters(&mut self) {
        let gfx = &mut self.gfx;
        let mut loaded = Vec::new();
        self.world
            .query::<(Entity, &mut CharacterAnimator)>()
            .for_each(|(e, a)| {
                if !a.waits() {
                    return;
                }
                let library = by_data(|| gfx.character_library(&a.files, &a.events, a.graph.as_ref()));
                match library {
                    Ok(library) => {
                        a.attach(library);
                        loaded.push(e);
                    }
                    Err(e) => {
                        a.failed = true;
                        ponko_base::say!(Warn, "{e}");
                    }
                }
            });
        for e in loaded {
            let Some(live) = self.world.get::<CharacterAnimator>(e).and_then(|a| a.live.as_ref()) else {
                continue;
            };
            let library = live.library.clone();
            if !self.world.has::<Model>(e) {
                self.world.insert(e, Model::new(library.mesh));
            }
            if !self.world.has::<Skeleton>(e) {
                self.world.insert(e, library.skeleton.clone());
            }
        }
    }
}
