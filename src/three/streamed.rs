//! Meshes streamed in without waiting ([`Graphics::stream_mesh`](crate::gfx::Graphics::stream_mesh)), and LOD
//! groups whose levels stream in as the camera needs them ([`StreamedLod`]).

use std::sync::Arc;

use ponko_ecs::Entity;

use super::{LodGroup, LodPick, Mesh, Transform3D, gltf};
use crate::assets::{self, Origin};
use crate::streaming::ResidencyKind;
use crate::streaming::{AssetState, Decoded, StreamedMesh};
use crate::{ctx::Ctx, streaming::Job};
use ponko_ecs::Component;
use ponko_ecs::World;

/// A decoded glTF file waiting for the game thread.
pub(crate) enum LoadedFile {
    /// Parsed on a worker.
    Parsed(Box<gltf::Loaded>),
    /// Its bytes only: it came from an added asset source, whose files
    /// (its buffers and images) can only be read on the game thread.
    Bytes(Vec<u8>),
}

/// Streams the levels of an entity's [`LodGroup`] in from files as the
/// camera needs them: file `i` gives the mesh of level `i`'s first
/// renderer. Each frame the engine asks for the level the camera shows
/// (with [`Graphics::stream_mesh`](crate::gfx::Graphics::stream_mesh)) and for the coarsest level; until a level
/// is in, the group shows the closest coarser level that is (or finer, if
/// none), so a model never pops out while it loads. Levels the camera
/// moved away from stop showing their meshes, so the
/// [mesh budget](crate::gfx::Graphics::set_residency_budget) can evict them.
///
/// Spawn the group with any meshes (such as [`Mesh::NONE`]) in the
/// levels the files fill in.
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// let levels = vec![
///     ponko::render::LodLevel::new(0.3, vec![ponko::render::LodRenderer::new(ponko::render::Mesh::NONE)]),
///     ponko::render::LodLevel::new(0.05, vec![ponko::render::LodRenderer::new(ponko::render::Mesh::NONE)]),
/// ];
/// ctx.world.spawn((
///     ponko::d3::Transform::default(),
///     ponko::render::LodGroup::new(10.0, levels),
///     ponko::render::StreamedLod::new(&["models/tower_lod0.glb", "models/tower_lod1.glb"]),
/// ));
/// # }
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Component)]
pub struct StreamedLod {
    files: Arc<[String]>,
}

impl StreamedLod {
    /// Levels from `files`, most detailed first, one per [`LodGroup`]
    /// level (extra files are ignored; levels without a file keep their
    /// meshes).
    #[must_use]
    pub fn new(files: &[&str]) -> Self {
        Self {
            files: files.iter().map(|f| (*f).to_string()).collect(),
        }
    }

    /// The files, most detailed level first.
    #[must_use]
    pub fn files(&self) -> &[String] {
        &self.files
    }
}

/// # Loading meshes in the background
impl crate::gfx::Graphics {
    /// Mesh file `path`, streamed in without waiting: `None` the first time
    /// (it starts reading and decoding on a worker thread) and until it is
    /// uploaded, within the [upload budget](crate::gfx::Graphics::set_upload_budget), at
    /// the start of a later frame; then the same [`Mesh`] as
    /// [`resident_mesh`](Self::resident_mesh) gives, under the same
    /// [mesh budget](Self::set_residency_budget). Ask for it each tick or
    /// frame you need it. An evicted mesh streams back in under the same
    /// handle. Like every residency call it never evicts by itself: the
    /// frame's streaming step does, when what is resident goes over the
    /// budget.
    ///
    /// Files that refer to other files (a `.gltf` with its `.bin` and
    /// images) from added [asset sources](crate::assets::Assets::add_source) are
    /// decoded on the game thread: those sources can only be read there. A
    /// failed load gives [`AssetState::Failed`] and isn't retried by
    /// asking again; `resident_mesh` loads it again.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.gfx.stream_mesh("models/missing.glb"), None);
    ///     ctx.finish_uploads();
    ///     assert_eq!(ctx.gfx.asset_state(ponko::streaming::ResidencyKind::Mesh, "models/missing.glb"), ponko::streaming::AssetState::Failed);
    /// });
    /// ```
    pub fn stream_mesh(&mut self, path: &str) -> Option<Mesh> {
        if let Some(mesh) = self.live_resident_mesh(path) {
            let now = self.residency_now();
            self.residency.set_mut(ResidencyKind::Mesh).touch(path, now);
            return Some(mesh);
        }
        if self.streaming.meshes.contains_key(path) {
            return None;
        }
        self.residency.set_mut(ResidencyKind::Mesh).forget(path);
        let lookup = self
            .asset_sources
            .lookup(path, |origin| self.assets3d.loaded.get(origin).copied());
        let lookup = lookup.and_then(|lookup| Ok((lookup, self.model_settings(path)?)));
        let job = match lookup {
            // The game loaded it already: it holds the handle.
            Ok((assets::Lookup::Cached(origin, mesh), _)) => {
                self.add_resident_mesh(path, mesh, origin, true);
                return Some(mesh);
            }
            Ok((assets::Lookup::Found(found), settings)) if self.streaming.sliced() => {
                let origin = found.origin.clone();
                match found.into_bytes() {
                    Ok(bytes) => Decoded::Slices(Box::new(
                        super::sliced_mesh::MeshSlices::read(path, self.model_formats(), origin, bytes)
                            .with_settings(settings),
                    )),
                    Err(e) => Decoded::Done(Err(e.with_path(path))),
                }
            }
            Ok((assets::Lookup::Found(found), settings)) => Decoded::Job({
                let origin = found.origin.clone();
                let name = path.to_string();
                match origin {
                    Origin::File(_) if self.asset_sources.is_empty() => {
                        let gpu = self.model_formats();
                        Job::spawn(move || {
                            let bytes = found.into_bytes().map_err(|e| e.with_path(&name))?;
                            let mut read = |file: &str| assets::Sources::default().read(file);
                            let loaded = gltf::load_for(&name, &bytes, &mut read, &|_| false, gpu, &settings)
                                .map_err(|e| crate::error::Error::decode(&name, e))?;
                            Ok((origin, LoadedFile::Parsed(Box::new(loaded))))
                        })
                    }
                    _ => {
                        let bytes = found.into_bytes().map_err(|e| e.with_path(path));
                        Job::spawn(move || Ok((origin, LoadedFile::Bytes(bytes?))))
                    }
                }
            }),
            Err(e) => Decoded::Job(Job::spawn(move || Err(e))),
        };
        self.streaming.meshes.insert(
            path.to_string(),
            StreamedMesh {
                job: Some(job),
                ready: None,
                state: AssetState::Loading,
            },
        );
        self.streaming.queue_mesh(path);
        None
    }

    /// Streams mesh `path` for an asset group, unless it is resident or
    /// streaming already: `read` gives its bytes on a worker, and with them
    /// a way to read the files it refers to there too (when every source
    /// may be read by workers), so it is parsed on the worker; without one
    /// it is parsed on the game thread when uploaded.
    pub(crate) fn stream_mesh_from(
        &mut self,
        path: &str,
        read: impl FnOnce() -> Result<(Origin, Vec<u8>, Option<assets::BackgroundRead>), crate::error::Error>
        + Send
        + 'static,
    ) {
        if self.live_resident_mesh(path).is_some() || self.streaming.meshes.contains_key(path) {
            self.stream_mesh(path);
            return;
        }
        self.residency.set_mut(ResidencyKind::Mesh).forget(path);
        let settings = self.model_settings(path);
        if self.streaming.sliced() {
            let (settings, wrong) = match settings {
                Ok(settings) => (settings, None),
                Err(e) => (Default::default(), Some(e)),
            };
            let read = move || match wrong {
                Some(e) => Err(e),
                None => read().map(|(origin, bytes, _)| (origin, bytes)),
            };
            let slices =
                super::sliced_mesh::MeshSlices::new(path, self.model_formats(), Box::new(read)).with_settings(settings);
            self.streaming.meshes.insert(
                path.to_string(),
                StreamedMesh {
                    job: Some(Decoded::Slices(Box::new(slices))),
                    ready: None,
                    state: AssetState::Loading,
                },
            );
            self.streaming.queue_mesh(path);
            return;
        }
        let name = path.to_string();
        // The worker finds the model's source only once it has read it: the
        // job carries every source's own image limits.
        let limits = self.asset_sources.image_limits();
        let job = Decoded::Job(Job::spawn(move || {
            let settings = settings?;
            let (origin, bytes, others) = read()?;
            Ok(match others {
                Some(others) => {
                    let mut read = |file: &str| others.read_other(file);
                    let loaded = limits
                        .scope(&origin, || {
                            let gpu = gltf::GpuFormats::default();
                            gltf::load_for(&name, &bytes, &mut read, &|_| false, gpu, &settings)
                        })
                        .map_err(|e| crate::error::Error::decode(&name, e))?;
                    (origin, LoadedFile::Parsed(Box::new(loaded)))
                }
                None => (origin, LoadedFile::Bytes(bytes)),
            })
        }));
        self.streaming.meshes.insert(
            path.to_string(),
            StreamedMesh {
                job: Some(job),
                ready: None,
                state: AssetState::Loading,
            },
        );
        self.streaming.queue_mesh(path);
    }

    /// Whether streamed mesh `path` is loaded: `None` while it loads or
    /// uploads, its error if it failed, `Ok` once resident (or gone).
    pub(crate) fn streamed_mesh_settled(&self, path: &str) -> Option<Result<(), crate::error::Error>> {
        match self.asset_state(ResidencyKind::Mesh, path) {
            AssetState::Failed => Some(Err(self
                .asset_error(ResidencyKind::Mesh, path)
                .cloned()
                .unwrap_or_else(|| {
                    crate::error::Error::new(crate::error::ErrorKind::Io, format!("could not stream \"{path}\""))
                        .with_path(path)
                }))),
            AssetState::Loading | AssetState::Uploading => None,
            _ => Some(Ok(())),
        }
    }

    /// Stops streaming mesh `path` if it isn't uploaded yet (a cancelled
    /// asset group).
    pub(crate) fn cancel_mesh_stream(&mut self, path: &str) {
        if self
            .streaming
            .meshes
            .get(path)
            .is_some_and(|m| m.state != AssetState::Failed)
        {
            self.streaming.meshes.remove(path);
        }
    }

    /// Whether mesh file `path` is loaded or on its way.
    pub(crate) fn knows_mesh(&self, path: &str) -> bool {
        !matches!(
            self.asset_state(ResidencyKind::Mesh, path),
            AssetState::Unknown | AssetState::Failed
        ) || self
            .asset_sources
            .locate(path)
            .is_some_and(|file| self.assets3d.loaded.contains_key(&file))
    }

    /// Frees the mesh a group streamed from `path`, evicted or not, with
    /// the file's materials and pictures too if `materials`.
    pub(crate) fn free_group_mesh(&mut self, path: &str, materials: bool) {
        self.streaming.meshes.remove(path);
        // Evicted: only its handle is left, kept for its next load.
        if let Some(&id) = self.residency.reserved_meshes.get(path) {
            self.free(super::Mesh { id });
        }
        if let Some(mesh) = self.live_resident_mesh(path) {
            self.free(mesh);
        }
        if materials {
            self.unload_mesh(path);
        }
    }

    /// One upload of streamed mesh `name`: making it on the GPU.
    pub(crate) fn mesh_step(
        &mut self,
        world: &mut World,
        name: &str,
        room: u64,
        first: bool,
    ) -> crate::streaming::Step {
        use crate::streaming::Step;
        let Some(m) = self.streaming.meshes.get_mut(name) else {
            return Step::Dropped;
        };
        if m.ready.is_none() {
            let mut job = m.job.take();
            let decoded = self.take_stream_decode(&mut job);
            let m = self.streaming.meshes.get_mut(name).expect("still there");
            m.job = job;
            match decoded {
                None => return Step::NotReady,
                Some(Err(e)) => {
                    m.state = AssetState::Failed;
                    self.streaming.fail(ResidencyKind::Mesh, name, e);
                    return Step::Dropped;
                }
                Some(Ok(ready)) => {
                    m.ready = Some(ready);
                    m.state = AssetState::Uploading;
                }
            }
        }
        let m = self.streaming.meshes.get(name).expect("still there");
        let bytes = match &m.ready {
            Some((_, LoadedFile::Parsed(loaded))) => {
                super::mesh_gpu_bytes(&loaded.data)
                    + loaded
                        .images
                        .iter()
                        .map(|(w, h, _)| crate::inventory::rgba8_bytes(*w, *h))
                        .sum::<u64>()
            }
            Some((_, LoadedFile::Bytes(b))) => b.len() as u64,
            None => 0,
        };
        if !first && bytes > room {
            return Step::NotReady;
        }
        let (origin, file) = self
            .streaming
            .meshes
            .remove(name)
            .and_then(|m| m.ready)
            .expect("decoded");
        // Loaded by the game meanwhile: it holds that one.
        if let Some(&mesh) = self.assets3d.loaded.get(&origin) {
            self.add_resident_mesh(name, mesh, origin, true);
            self.enforce_residency(world, ResidencyKind::Mesh);
            return Step::Uploaded { bytes: 0, again: false };
        }
        let made = self.load_reserved(name, |gfx| {
            let (loaded, image_keys) = match file {
                LoadedFile::Parsed(loaded) => {
                    let keys = gfx.image_keys(&loaded);
                    (*loaded, keys)
                }
                LoadedFile::Bytes(bytes) => gfx.decode_gltf(name, &bytes, false)?,
            };
            Ok(gfx.mesh_from_loaded(name, origin.clone(), loaded, image_keys))
        });
        match made {
            Ok(mesh) => {
                self.add_resident_mesh(name, mesh, origin, false);
                self.enforce_residency(world, ResidencyKind::Mesh);
                Step::Uploaded { bytes, again: false }
            }
            Err(e) => {
                self.streaming.meshes.insert(
                    name.to_string(),
                    StreamedMesh {
                        job: None,
                        ready: None,
                        state: AssetState::Failed,
                    },
                );
                self.streaming.fail(ResidencyKind::Mesh, name, e);
                Step::Dropped
            }
        }
    }
}

impl Ctx {
    /// Asks for the levels each [`StreamedLod`] group needs and shows what
    /// is in (`pump_streaming`).
    pub(crate) fn stream_lod_levels(&mut self) {
        let mut groups = std::mem::take(&mut self.gfx.streaming.lod_scratch);
        groups.clear();
        {
            let (camera, settings) = (&self.scene3d.camera, &self.scene3d.lod);
            self.world
                .query::<(Entity, &Transform3D, &LodGroup, &StreamedLod)>()
                .for_each(|(e, t, g, s)| {
                    let n = g.levels.len().min(s.files.len()).min(64);
                    if n == 0 {
                        return;
                    }
                    let mut wanted = 1u64 << (n - 1);
                    match g.pick_for(t, camera, settings) {
                        LodPick::Level(i) if i < n => wanted |= 1 << i,
                        LodPick::Fade { from, to, .. } => {
                            for i in [Some(from), to].into_iter().flatten() {
                                if i < n {
                                    wanted |= 1 << i;
                                }
                            }
                        }
                        _ => {}
                    }
                    groups.push((e, s.files.clone(), wanted));
                });
        }
        for (entity, files, wanted) in groups.drain(..) {
            let n = (u64::BITS - wanted.leading_zeros()) as usize;
            let mut meshes = [None; 64];
            for (i, mesh) in meshes.iter_mut().enumerate().take(n) {
                if wanted & (1 << i) != 0 {
                    *mesh = self.gfx.stream_mesh(&files[i]);
                }
            }
            // Each level shows its mesh if in, else the closest coarser
            // one, else the closest finer one.
            let shown = |i: usize| {
                meshes[i]
                    .or_else(|| meshes[i + 1..n].iter().find_map(|m| *m))
                    .or_else(|| meshes[..i].iter().rev().find_map(|m| *m))
                    .unwrap_or(Mesh::NONE)
            };
            let Some(group) = self.world.get::<LodGroup>(entity) else {
                continue;
            };
            let current = |i: usize| group.levels[i].renderers.first().map(|r| r.mesh);
            if (0..n).all(|i| current(i).is_none_or(|m| m == shown(i))) {
                continue;
            }
            let group = self.world.get_mut::<LodGroup>(entity).expect("just read");
            for (i, level) in group.levels.iter_mut().enumerate().take(n) {
                if let Some(r) = level.renderers.first_mut() {
                    r.mesh = shown(i);
                }
            }
        }
        self.gfx.streaming.lod_scratch = groups;
    }
}

impl crate::gfx::Graphics {
    /// Where mesh `name` is (`asset_state`).
    pub(crate) fn mesh_state(&self, name: &str) -> AssetState {
        if self.live_resident_mesh(name).is_some() {
            return AssetState::Resident;
        }
        if let Some(m) = self.streaming.meshes.get(name) {
            return m.state;
        }
        if self.residency.reserved_meshes.contains_key(name) {
            return AssetState::Evicted;
        }
        AssetState::Unknown
    }

    /// Visits the streamed and resident meshes in name order.
    pub(crate) fn visit_streamed_meshes(
        &self,
        mut visit: impl FnMut(ResidencyKind, &str, AssetState, Option<u32>, [u32; 2]),
    ) {
        // Ordered merge of three name sets, without a temporary collection.
        let mut streamed = self.streaming.meshes.keys().peekable();
        let mut reserved = self.residency.reserved_meshes.keys().peekable();
        let mut resident = self.residency.set(ResidencyKind::Mesh).names().peekable();
        loop {
            let name = [
                streamed.peek().copied(),
                reserved.peek().copied(),
                resident.peek().copied(),
            ]
            .into_iter()
            .flatten()
            .min();
            let Some(name) = name else { break };
            if streamed.peek().copied() == Some(name) {
                streamed.next();
            }
            if reserved.peek().copied() == Some(name) {
                reserved.next();
            }
            if resident.peek().copied() == Some(name) {
                resident.next();
            }
            let id = self
                .live_resident_mesh(name)
                .map(|m| m.id)
                .or_else(|| self.residency.reserved_meshes.get(name).copied());
            visit(ResidencyKind::Mesh, name, self.mesh_state(name), id, [0, 0]);
        }
    }
}
