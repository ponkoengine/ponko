//! Loading skeleton files through the asset system, with hot reload.

use crate::error::OrPanic as _;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::{Skeleton, SkeletonData, SpineAtlas};
use crate::ctx::Ctx;
use crate::reflect::parts::Part;
use crate::stand_in::{Missing, Named};
use crate::time::{Passed, RealTime};

/// A skeleton with nothing to show.
const BONE: &str = r#"{ "format": "ponko-skeleton2d", "version": 1, "bones": [{ "name": "root" }] }"#;

/// The skeleton files loaded so far, by asset name, and the ones parsed
/// (on first load or a hot reload) whose images still need loading.
#[derive(Default)]
pub(crate) struct SkeletonLibrary {
    pub(crate) loaded: HashMap<String, Arc<SkeletonData>>,
    pending: Vec<(String, SkeletonData)>,
    /// Each file's text and the atlas it reads (Spine exports), to parse
    /// it again when its atlas changes.
    sources: HashMap<String, (String, Option<String>)>,
    /// Spine atlases read so far, by asset name.
    atlases: HashMap<String, Arc<SpineAtlas>>,
    /// The text of each graph file that a skeleton file names.
    graphs: HashMap<String, String>,
    /// Those of `loaded` whose file or images aren't there.
    stand_ins: HashSet<String>,
}

/// Says `message` where a developer sees it: stderr, or the browser's
/// console on the web.
fn warn(message: &str) {
    #[cfg(target_arch = "wasm32")]
    web_sys::console::warn_1(&wasm_bindgen::JsValue::from_str(&format!("ponko: {message}")));
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("ponko: {message}");
}

/// Parses skeleton file `name` from `text` (with its atlas, if it has
/// one) and queues it for its images.
fn parse(world: &mut ponko_ecs::World, name: &str, text: &str, atlas: Option<&str>) -> Result<(), crate::error::Error> {
    let library = library(world);
    let atlas_data = atlas.and_then(|a| library.atlases.get(a).cloned());
    let whole = graph_name(text).and_then(|graph| with_graph(text, library.graphs.get(&graph)?));
    let data = SkeletonData::from_json_with(whole.as_deref().unwrap_or(text), name, atlas_data.as_deref())?;
    library
        .sources
        .insert(name.to_string(), (text.to_string(), atlas.map(String::from)));
    library.pending.push((name.to_string(), data));
    Ok(())
}

/// The graph file that the skeleton in `text` names instead of having one.
fn graph_name(text: &str) -> Option<String> {
    if !text.contains("\"graph\"") {
        return None;
    }
    let file: serde_json::Value = serde_json::from_str(text).ok()?;
    Some(file.get("graph")?.as_str()?.to_string())
}

/// The skeleton in `text` with the graph in it that it names.
fn with_graph(text: &str, graph: &str) -> Option<String> {
    let mut file: serde_json::Value = serde_json::from_str(text).ok()?;
    file["graph"] = serde_json::from_str(graph).ok()?;
    Some(file.to_string())
}

/// The atlas a Spine export at `path` reads: the same name with `.atlas`.
fn atlas_name(path: &str) -> String {
    let stem = path.strip_suffix(".json").unwrap_or(path);
    format!("{stem}.atlas")
}

::inventory::submit! {
    Part::Shared(|world, copy| match world.get_resource::<SkeletonLibrary>() {
        Some(library) => copy.insert_resource(library.beside()),
        None => drop(copy.remove_resource::<SkeletonLibrary>()),
    })
}

impl SkeletonLibrary {
    /// What a world beside the game's needs to read skeletons: those loaded.
    pub(crate) fn beside(&self) -> Self {
        Self {
            loaded: self.loaded.clone(),
            ..Self::default()
        }
    }

    /// The loaded skeleton file `name`.
    pub(crate) fn get(&self, name: &str) -> Option<&Arc<SkeletonData>> {
        self.loaded.get(name)
    }
}

/// # 2D skeletons
impl Ctx {
    /// Loads a skeleton file (Ponko's format or a Spine JSON export, see
    /// [`SkeletonData::from_json`]) and the images it names, found next to
    /// it, once: later loads of the same name return the same data. A
    /// Spine export reads the texture atlas beside it (`hero.json` reads
    /// `hero.atlas`, see [`SpineAtlas`](super::SpineAtlas)) and its page
    /// images, or loose images without one; the Spine features it can't
    /// read are printed as [warnings](SkeletonData::warnings). With
    /// [hot reload](crate::game::Game::hot_reload) on, editing the file
    /// (or its atlas) reloads it, and every [`Skeleton`] playing it switches to the new
    /// data at the next update, keeping its clip or state, clock and
    /// parameters by name. A file that doesn't parse keeps the old data
    /// and prints why.
    ///
    /// ```
    /// use ponko::assets::MemorySource;
    /// use ponko::prelude::*;
    /// use ponko::skeleton2d::Skeleton;
    /// Game::new("bones", 64, 64).run_headless_with(0, |ctx| {
    ///     ctx.assets.add_source(MemorySource::new("built-in").with(
    ///         "crab.json",
    ///         r#"{ "format": "ponko-skeleton2d", "version": 1, "bones": [{ "name": "root" }] }"#,
    ///     ));
    ///     let data = ctx.load_skeleton2d("crab.json");
    ///     ctx.world.spawn((ponko::d2::Transform::at(vec2(32.0, 32.0)), Skeleton::new(data)));
    /// });
    /// ```
    ///
    /// # Panics
    /// If the file or an image is missing or the file isn't a skeleton,
    /// with what is wrong. [`try_load_skeleton2d`](Self::try_load_skeleton2d)
    /// returns the error instead.
    #[track_caller]
    pub fn load_skeleton2d(&mut self, path: &str) -> Arc<SkeletonData> {
        self.try_load_skeleton2d(path).or_panic()
    }

    /// [`load_skeleton2d`](Self::load_skeleton2d) that returns what went wrong.
    ///
    /// # Errors
    /// [`NotFound`](crate::error::ErrorKind::NotFound) for a missing file or
    /// image, [`Decode`](crate::error::ErrorKind::Decode) for a file that
    /// isn't a skeleton or an image that doesn't decode.
    pub fn try_load_skeleton2d(&mut self, path: &str) -> Result<Arc<SkeletonData>, crate::error::Error> {
        let known = library(&mut self.world);
        if let Some(data) = known.get(path).filter(|_| !known.stand_ins.contains(path)) {
            return Ok(data.clone());
        }
        // A Spine export reads the atlas next to it, if there is one.
        let (_, text) = self.assets.read_text(path)?;
        let spine = serde_json::from_str::<serde_json::Value>(&text).is_ok_and(|v| ponko_anim::internal::is_spine(&v));
        let mut atlas = None;
        if spine {
            let name = atlas_name(path);
            if library(&mut self.world).atlases.contains_key(&name) {
                atlas = Some(name);
            } else {
                let key = name.clone();
                let read = self.assets.load_data(
                    &mut self.world,
                    &name,
                    Box::new(move |world, text| {
                        let parsed = Arc::new(SpineAtlas::parse(text, &key)?);
                        let library = library(world);
                        library.atlases.insert(key.clone(), parsed);
                        // An edited atlas: parse the files that read it again.
                        let readers: Vec<(String, String)> = library
                            .sources
                            .iter()
                            .filter(|(_, (_, a))| a.as_deref() == Some(key.as_str()))
                            .map(|(n, (t, _))| (n.clone(), t.clone()))
                            .collect();
                        for (n, t) in readers {
                            parse(world, &n, &t, Some(&key))?;
                        }
                        Ok(())
                    }),
                );
                match read {
                    Ok(()) => atlas = Some(name),
                    Err(e) if e.kind() == crate::error::ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
            }
        }
        if let Some(graph) = graph_name(&text)
            && !library(&mut self.world).graphs.contains_key(&graph)
        {
            let key = graph.clone();
            let read = move |world: &mut ponko_ecs::World, text: &str| {
                let wrong =
                    |e: String| crate::error::Error::new(crate::error::ErrorKind::Decode, format!("{key}: {e}"));
                ponko_anim::graph::file::GraphFile::from_json(text).map_err(wrong)?;
                let library = library(world);
                library.graphs.insert(key.clone(), text.to_string());
                // An edited graph: the files that name it are read again.
                let readers = library.sources.iter();
                let readers: Vec<_> = readers
                    .filter(|(_, (text, _))| graph_name(text).as_deref() == Some(key.as_str()))
                    .map(|(name, (text, atlas))| (name.clone(), text.clone(), atlas.clone()))
                    .collect();
                for (name, text, atlas) in readers {
                    parse(world, &name, &text, atlas.as_deref())?;
                }
                Ok(())
            };
            self.assets.load_data(&mut self.world, &graph, Box::new(read))?;
        }
        let name = path.to_string();
        self.assets.load_data(
            &mut self.world,
            path,
            Box::new(move |world, text| parse(world, &name, text, atlas.as_deref())),
        )?;
        self.finish_skeleton_loads(Missing::Fails)?;
        library(&mut self.world).stand_ins.remove(path);
        Ok(library(&mut self.world).get(path).expect("just loaded").clone())
    }

    /// Has something stand for skeleton file `path`: itself with squares for
    /// the images that are missing, or a single bone. Whether it is new.
    pub(crate) fn stand_in_skeleton2d(&mut self, path: &str) -> bool {
        let library = library(&mut self.world);
        if !library.stand_ins.insert(path.to_string()) {
            return false;
        }
        library.pending.retain(|(name, _)| name != path);
        if let Some((text, atlas)) = library.sources.get(path).cloned() {
            // It was read, so only its images can be missing.
            let parsed = parse(&mut self.world, path, &text, atlas.as_deref());
            if parsed
                .and_then(|()| self.finish_skeleton_loads(Missing::StandsIn))
                .is_ok()
            {
                return true;
            }
        }
        let mut data = SkeletonData::from_json(BONE, path).expect("invariant: one bone is a skeleton");
        data.name = Some(path.into());
        crate::skeleton2d::library::library(&mut self.world)
            .loaded
            .insert(path.to_string(), Arc::new(data));
        if let Some(place) = self.gfx.place_of(path) {
            let name = path.to_string();
            let read = move |world: &mut ponko_ecs::World, text: &str| parse(world, &name, text, None);
            self.assets.data_loaders.push(Box::new(read));
            let asset = crate::hot_reload::Asset::Data(self.assets.data_loaders.len() - 1);
            self.assets.watcher.watch(path, place, asset);
        }
        true
    }

    /// Loads the images of parsed skeleton files and makes them the loaded
    /// data; returns the names that replaced older data (hot reloads).
    fn finish_skeleton_loads(&mut self, missing: Missing) -> Result<Vec<String>, crate::error::Error> {
        let pending = std::mem::take(&mut library(&mut self.world).pending);
        let mut replaced = Vec::new();
        for (name, mut data) in pending {
            for a in &mut data.attachments {
                if let Some((image, texture)) = a.attachment.texture_mut()
                    && !image.is_empty()
                {
                    self.load_named(Named::Texture, image, &serde_json::Value::Null, missing)?;
                    *texture = self.gfx.texture_names.get(image).expect("just loaded");
                }
            }
            for image in &data.nearest {
                if let Some(a) = data.attachments.iter().find(|a| a.attachment.image() == &**image) {
                    self.gfx
                        .set_texture_filter(a.attachment.texture(), crate::texture::TextureFilter::Nearest);
                }
            }
            for w in &data.warnings {
                warn(w);
            }
            data.name = Some(name.as_str().into());
            if library(&mut self.world)
                .loaded
                .insert(name.clone(), Arc::new(data))
                .is_some()
            {
                replaced.push(name);
            }
        }
        Ok(replaced)
    }

    /// The built-in update: applies hot reloads, then advances every
    /// skeleton that isn't manual.
    pub(crate) fn update_skeletons2d(&mut self) {
        let reloads = self
            .world
            .get_resource::<SkeletonLibrary>()
            .is_some_and(|l| !l.pending.is_empty());
        if reloads {
            match self.finish_skeleton_loads(Missing::Fails) {
                Ok(names) if !names.is_empty() => {
                    let library = self.world.resource::<SkeletonLibrary>();
                    let fresh: Vec<Arc<SkeletonData>> = names.iter().map(|n| library.loaded[n].clone()).collect();
                    self.world.query::<&mut Skeleton>().include_disabled().for_each(|s| {
                        let name = s.data().name.clone();
                        if let Some(new) = fresh.iter().find(|d| d.name.is_some() && d.name == name)
                            && !Arc::ptr_eq(new, s.data())
                        {
                            s.rebind(new.clone());
                        }
                    });
                }
                Ok(_) => {}
                Err(e) => eprintln!("ponko: reloading a skeleton failed: {e}"),
            }
        }
        self.advance_skeletons2d(self.time.passed());
    }

    /// Plays every 2D skeleton that isn't manual for the time that passed.
    pub(crate) fn advance_skeletons2d(&mut self, passed: Passed) {
        self.world
            .query::<(
                ponko_ecs::Entity,
                &mut Skeleton,
                Option<&crate::d2::Transform>,
                Option<&RealTime>,
            )>()
            .par_for_each(|(e, s, at, real)| s.follow(e, at, passed.of(real)));
    }

    /// Advances every skeleton by `dt` on all cores, as the built-in
    /// update does, for `ponko_bench`. Unstable (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_skeleton2d_update(&mut self, dt: f32) {
        self.world.query::<&mut Skeleton>().par_for_each(|s| s.update(dt));
    }

    /// Draws every skeleton into the sprite draw list as the sprite pass
    /// does (the vertex building only), for `ponko_bench`; then
    /// [`bench_skeleton2d_finish`](Self::bench_skeleton2d_finish) orders,
    /// batches and forgets it. Unstable (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_skeleton2d_draw(&mut self) {
        super::draw_skeletons(self);
    }

    /// Orders and batches the draw list as the renderer does, forgets it,
    /// and returns its vertices and batches. Unstable (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_skeleton2d_finish(&mut self) -> (usize, usize) {
        let (vertices, batches) = self.gfx.draw_list.finish();
        let counts = (vertices.len(), batches.len());
        self.gfx.draw_list.clear();
        counts
    }

    /// Orders and batches the draw list as
    /// [`bench_skeleton2d_finish`](Self::bench_skeleton2d_finish) does, and
    /// returns an FNV-1a hash of its vertices' bytes and batches: the same
    /// whether the skeletons were drawn on one thread or shared out.
    /// Unstable (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_skeleton2d_hash(&mut self) -> u64 {
        let (vertices, batches) = self.gfx.draw_list.finish();
        let fnv = |h: u64, b: u8| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        let mut hash = bytemuck::cast_slice::<_, u8>(vertices)
            .iter()
            .fold(0xcbf2_9ce4_8422_2325u64, |h, &b| fnv(h, b));
        hash = (batches.len() as u64).to_le_bytes().into_iter().fold(hash, fnv);
        self.gfx.draw_list.clear();
        hash
    }

    /// One frame of 2D skeletons without a GPU, for `ponko_bench`: advances
    /// every skeleton by `dt` (on all cores), draws them as the sprite pass
    /// does, orders and batches the draw list as the renderer does, and
    /// forgets it. Returns the vertices and batches. Unstable
    /// (`bench-internals`).
    #[doc(hidden)]
    #[cfg(feature = "bench-internals")]
    pub fn bench_skeleton2d_frame(&mut self, dt: f32) -> (usize, usize) {
        self.world.query::<&mut Skeleton>().par_for_each(|s| s.update(dt));
        super::draw_skeletons(self);
        let (vertices, batches) = self.gfx.draw_list.finish();
        let counts = (vertices.len(), batches.len());
        self.gfx.draw_list.clear();
        counts
    }
}

/// The world's skeleton library, made if it has none.
pub(crate) fn library(world: &mut ponko_ecs::World) -> &mut SkeletonLibrary {
    if world.get_resource::<SkeletonLibrary>().is_none() {
        world.insert_resource(SkeletonLibrary::default());
    }
    world.resource_mut::<SkeletonLibrary>()
}
