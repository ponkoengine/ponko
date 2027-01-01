//! Material shaders: the game's WGSL composed with the engine's prelude and
//! entry points, and the pipelines built from it.
//!
//! [`Shaders`] owns every material shader's pipeline sets, their two
//! pipeline layouts and the cache that shares one set between shaders with
//! the same code (`pipeline_cache.rs`). A set ([`ShaderPipelines`]) lives
//! as long as a shader slot or a pending GPU check holds its `Arc`; the
//! variants a frame first needs are built inside the set, lazily
//! (`variants.rs` lists them). Nothing here knows about a frame: passes
//! look a pipeline up by shader, variant and role while recording.
//!
//! The effect and compute pass builders live here too, because they are
//! built from the same prelude and layouts; who keeps the built pipelines
//! is the renderer's business.

use crate::render::shader_code::{self, ShaderDevice as _};
use std::sync::Arc;

use super::pipeline_cache::{self, Features, MaterialCache, ModuleKey, TargetKey};
use super::shader_checks::{self, end_scope, rejected};
use super::{
    CUSTOM_LAYOUT, DEPTH_FORMAT, HDR_FORMAT, INSTANCE_ATTRIBUTES, MOVED_ATTRIBUTES, PREVIOUS_POSITION_ATTRIBUTES,
    VERTEX_ATTRIBUTES, Vertex,
};
use super::{Instancing, PipelineRole, ShaderVariant, Sides};
use crate::render::capabilities::GpuLimits;
use crate::render::gpu3d::material_input_rules::{MATERIAL_USER_MARKER, MaterialInputMode};
use crate::render::taa;
use crate::three::motion::MovedInstance;
use crate::three::{Instance3D, ShaderDiagnostic, ShaderKind};

#[doc(hidden)]
pub use super::vertex_motion::VertexPast;

mod ahead;
mod parts;
pub(super) use ahead::Job as AheadJob;
#[doc(hidden)]
pub use parts::{Companions, OffFrame, Wait};

/// The most shader sets the first frame's parts are composed for inside
/// that frame (see [`Shaders::set_parts`]); with more they are built off
/// the frame like any later change.
const FIRST_FRAME_SETS: usize = 8;

/// Every material shader's pipelines, and what they are built with.
#[doc(hidden)]
pub struct Shaders {
    /// Pipeline layouts of the material shaders: lit passes, and the
    /// shadow pass (which can't read the shadow map it draws into).
    #[doc(hidden)]
    pub layout: wgpu::PipelineLayout,
    pub(super) shadow_layout: wgpu::PipelineLayout,
    pub(super) input_layouts: [Option<super::material_inputs::InputLayouts>; 2],
    /// The layouts of shaders that read the terrain height map in
    /// `custom_array0`'s slot ([`height_in_material`]), by
    /// [`MaterialInputMode`] (legacy, uniforms, textures): only on a device
    /// without the map's frame slot, and where that mode fits.
    pub(super) height_layouts: [Option<super::material_inputs::InputLayouts>; 3],
    pub(super) requested_inputs: std::collections::HashMap<u32, MaterialInputMode>,
    /// Each shader's pipelines; 0 is the built-in shader. Shaders with the
    /// same code share one set (see `pipeline_cache.rs`).
    #[doc(hidden)]
    pub sets: Vec<Arc<ShaderPipelines>>,
    /// The sets by key, and the counters behind `PipelineStats`.
    #[doc(hidden)]
    pub cache: MaterialCache,
    /// Whether every shader builds all its variants up front (after
    /// [`Shaders::warm_step`]), instead of when first drawn.
    warm_variants: bool,
    /// The optional shader parts this device has room for.
    features: Features,
    /// Samples per pixel of the targets the pipelines draw into.
    samples: u32,
    /// The driver's pipeline cache the material pipelines are built with,
    /// once opened (see `Renderer3D::open_pipeline_cache`).
    pub(super) disk_cache: Option<wgpu::PipelineCache>,
    /// Where it is saved.
    #[cfg(not(target_arch = "wasm32"))]
    disk_file: Option<pipeline_cache::DiskCache>,
    /// Whether the scene depth is read as a float texture (see
    /// [`reads_depth_as_float`]).
    float_depth: bool,
    /// The composition the frames ask for, built off the frame (see
    /// [`Shaders::set_parts`]).
    parts: parts::Parts,
    /// Whether a change of parts after the first frame is built off the
    /// frame. The engine's own tests build it inside the frame unless they
    /// ask (`Renderer3D::build_parts_off_frame`), so what a frame draws
    /// doesn't depend on how fast a thread was.
    off_frame_parts: bool,
    /// Builds what frames will draw with before they do.
    ahead: ahead::Ahead,
}

impl Shaders {
    /// The layouts' owner, with the built-in shader (slot 0) built.
    #[doc(hidden)]
    pub fn new(
        device: &wgpu::Device,
        layout: wgpu::PipelineLayout,
        shadow_layout: wgpu::PipelineLayout,
        features: Features,
        samples: u32,
        float_depth: bool,
    ) -> Self {
        let mut cache = MaterialCache::new(TargetKey {
            color: HDR_FORMAT,
            depth: DEPTH_FORMAT,
            velocity: taa::VELOCITY_FORMAT,
            samples,
        });
        let mut builtin = build_pipelines(
            device,
            &layout,
            &shadow_layout,
            "built-in",
            &for_samples(
                &with_device_parts(
                    compose_shader_storage("", features.decals, features.gi, features.storage),
                    features,
                ),
                samples,
                float_depth,
            ),
            samples,
            DEPTH_FORMAT,
            &cache.counters,
            Default::default(),
            None,
        );
        builtin.in_use = true;
        // wgpu objects aren't `Send` on wasm (one thread): the `Arc` only shares them.
        #[allow(clippy::arc_with_non_send_sync)]
        let builtin = Arc::new(builtin);
        cache.insert(
            cache.key(ModuleKey {
                source: "".into(),
                features,
            }),
            &builtin,
        );
        Self {
            layout,
            shadow_layout,
            input_layouts: Default::default(),
            height_layouts: Default::default(),
            requested_inputs: Default::default(),
            sets: vec![builtin],
            cache,
            warm_variants: false,
            features,
            samples,
            disk_cache: None,
            #[cfg(not(target_arch = "wasm32"))]
            disk_file: None,
            float_depth,
            parts: Default::default(),
            off_frame_parts: !cfg!(any(test, feature = "test-support")),
            ahead: Default::default(),
        }
    }

    /// Changes between supported multisampled counts. Both use the same
    /// WGSL and layouts; every pipeline (including lazy variants) must change.
    #[doc(hidden)]
    pub fn set_samples(&mut self, samples: u32) {
        self.retarget(samples, self.cache.targets.depth);
    }

    /// The scene depth's format the pipelines draw into: plain depth, or
    /// depth with stencil once a material has a stencil (see `stencil.rs`).
    #[doc(hidden)]
    pub fn depth_format(&self) -> wgpu::TextureFormat {
        self.cache.targets.depth
    }

    /// Changes the scene depth's format: every pipeline drawing into it
    /// (including lazy variants) is rebuilt, as for a new sample count.
    pub(super) fn set_depth_format(&mut self, depth: wgpu::TextureFormat) {
        if depth != self.cache.targets.depth {
            self.retarget(self.samples, depth);
        }
    }

    fn retarget(&mut self, samples: u32, depth: wgpu::TextureFormat) {
        self.rebuild(samples, depth, self.features);
    }

    /// Composes material shaders with the sun shadows' tent filters
    /// (`tents`) and the read of the light shafts' own pass (`shaft_read`)
    /// or without them, as this frame draws: each costs every pixel that
    /// has it, used or not (see [`with_tent_filters`], [`with_light_shafts`]).
    /// When either changes, every material shader is composed again and its
    /// pipelines built again, on threads of their own while the frames keep
    /// drawing with the sets they have; the new sets are put in place in
    /// the frame after all are built, and the old ones are kept for a
    /// switch back (see `shaders/parts.rs`). Until then a frame that wants
    /// a part draws without it: the tents as the fixed 3x3 filter, the
    /// shafts marched in the material. Returns whether the sets frames draw
    /// with changed. `adopt`: no shader verdict is pending that could bring
    /// back a set composed the old way.
    ///
    /// The first frame's parts are composed at once, inside it, while there
    /// are few shader sets (a scene set up before its first frame, a game's
    /// menu before its world loads): nothing was drawn before that could
    /// keep drawing. Shaders made while a composition is built off the
    /// frame are composed for the parts it builds (see
    /// [`Shaders::compose_features`]).
    pub(super) fn set_parts(
        &mut self,
        tents: bool,
        shaft_read: bool,
        adopt: bool,
        with: impl FnOnce() -> parts::Companions,
    ) -> bool {
        let first = !self.parts_asked();
        let wanted = Features {
            tents,
            // Only a device with the image's slot ever reads it.
            shaft_read: shaft_read && self.features.shafts,
            ..self.features
        };
        self.want_parts(wanted);
        let at_once = (first && self.cache.live().count() <= FIRST_FRAME_SETS) || !self.off_frame_parts;
        if at_once && adopt && wanted != self.features {
            self.rebuild(self.samples, self.cache.targets.depth, wanted);
            return true;
        }
        self.settle_parts(Wait::No, adopt, with)
    }

    /// Builds a change of parts after the first frame off the frame
    /// (`true`), or inside it (see `off_frame_parts`).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn build_parts_off_frame(&mut self, off_frame: bool) {
        self.off_frame_parts = off_frame;
    }

    /// Whether pipelines are built ahead of the frames that draw with them
    /// (see `shaders/ahead.rs`): where there are threads.
    pub(super) fn builds_ahead(&self) -> bool {
        self.off_frame_parts && !cfg!(target_arch = "wasm32")
    }

    /// Every set's pipelines built again for `samples` and `depth`, at once.
    fn rebuild(&mut self, samples: u32, depth: wgpu::TextureFormat, features: Features) {
        // What was being built or kept for other parts is for the old targets.
        self.parts.reset();
        let mut cache = MaterialCache::new(TargetKey {
            samples,
            depth,
            ..self.cache.targets
        });
        cache.counters = self.cache.counters.clone();
        let reuse = features == self.features;
        for (key, old) in self.cache.live() {
            let new = if reuse {
                let builder = SideBuilder {
                    samples,
                    depth,
                    ..old.builder.clone()
                };
                old.rebuilt_with(builder, &cache.counters)
            } else {
                let at = Composition {
                    features,
                    samples,
                    depth,
                    float_depth: self.float_depth,
                };
                recomposed(&key.module.source, &old, at, &cache.counters, None)
            };
            // Keep warmed variants warm, and retain sharing between shader ids.
            for variant in ShaderVariant::ALL {
                if old.built(variant) {
                    new.lookup(variant, false);
                }
            }
            #[allow(clippy::arc_with_non_send_sync)]
            let new = Arc::new(new);
            for slot in &mut self.sets {
                if Arc::ptr_eq(slot, &old) {
                    *slot = new.clone();
                }
            }
            cache.insert(
                cache.key(ModuleKey {
                    source: key.module.source.clone(),
                    features,
                }),
                &new,
            );
        }
        self.cache = cache;
        self.samples = samples;
        self.features = features;
    }

    /// Opens the driver's pipeline cache in `dir`: shaders made from now
    /// on build their pipelines with it (see `Renderer3D::open_pipeline_cache`).
    pub(super) fn open_disk_cache(
        &mut self,
        device: &wgpu::Device,
        dir: &std::path::Path,
    ) -> crate::render::PipelineDiskCache {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (file, state) = pipeline_cache::DiskCache::open(device, dir);
            self.disk_cache = file.as_ref().map(|f| f.cache.clone());
            self.disk_file = file;
            state
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = (device, dir);
            crate::render::PipelineDiskCache::Unsupported
        }
    }

    /// Saves the driver's pipeline cache; the bytes written (0 without one).
    pub(super) fn save_disk_cache(&self) -> std::io::Result<usize> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(file) = &self.disk_file {
            return file.save();
        }
        Ok(0)
    }

    /// The variants frames drew beyond each shader's plain ones
    /// (crossfading, buffer-driven and mirrored instances), as (hash of the shader's
    /// code, index in [`ShaderVariant::ALL`]): what play needed so far,
    /// whether a frame or warming built it, for a
    /// [`PipelineManifest`](crate::render::PipelineManifest).
    pub(super) fn built_variants(&self) -> Vec<(u64, u8)> {
        let mut out = Vec::new();
        for (key, set) in self.cache.live() {
            let hash = crate::render::PipelineManifest::hash_code(&key.module.source);
            for (at, &variant) in ShaderVariant::ALL.iter().enumerate() {
                if set.lazy(variant).is_some() && set.drawn(variant) {
                    out.push((hash, at as u8));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Builds the listed variants of the shaders made so far (see
    /// [`Shaders::built_variants`]) until `deadline`; how many of those
    /// are built and how many there are. Entries for shaders not made yet
    /// are left for a later call.
    pub(super) fn warm_listed(&self, listed: &[(u64, u8)], deadline: Option<crate::perf::Instant>) -> (usize, usize) {
        let mut owned: Vec<(Arc<ShaderPipelines>, ShaderVariant)> = Vec::new();
        let mut total = 0;
        for (key, set) in self.cache.live() {
            let hash = crate::render::PipelineManifest::hash_code(&key.module.source);
            for &(_, at) in listed.iter().filter(|(h, _)| *h == hash) {
                let Some(&variant) = ShaderVariant::ALL.get(usize::from(at)) else {
                    continue;
                };
                total += 1;
                if !set.built(variant) {
                    owned.push((set.clone(), variant));
                }
            }
        }
        let todo: Vec<(&ShaderPipelines, ShaderVariant)> = owned.iter().map(|(set, v)| (&**set, *v)).collect();
        build_variants(&todo, deadline);
        let left = todo.iter().filter(|(set, variant)| !set.built(*variant)).count();
        (total - left, total)
    }

    /// Builds the variants not built yet, on several threads where the
    /// platform has them, until `deadline` (all of them without one), and
    /// from now on every new shader's with it. Returns how many variant
    /// sets are built and how many there are (see
    /// `Renderer3D::warm_pipelines_until`).
    /// A composition being built for new parts (see [`Shaders::set_parts`])
    /// is waited for first, as far as `deadline` allows, and counted: the
    /// sets it replaces aren't warmed. `adopt` as for `set_parts`.
    pub(super) fn warm_step(
        &mut self,
        deadline: Option<crate::perf::Instant>,
        adopt: bool,
        with: impl FnOnce() -> parts::Companions,
    ) -> (usize, usize) {
        self.warm_variants = true;
        if !self.parts_settled() {
            self.settle_parts(deadline.map_or(Wait::Done, Wait::Until), adopt, with);
            if !self.parts_settled() {
                let per_set = ShaderVariant::warmed().count();
                let (built, total) = self.parts_progress().unwrap_or((0, 1));
                return (built * per_set, total.max(built + 1) * per_set);
            }
        }
        let mut sets: Vec<&Arc<ShaderPipelines>> = Vec::with_capacity(self.sets.len());
        for set in &self.sets {
            if !sets.iter().any(|other| Arc::ptr_eq(other, set)) {
                sets.push(set);
            }
        }
        let todo: Vec<(&ShaderPipelines, ShaderVariant)> = sets
            .iter()
            .flat_map(|set| {
                ShaderVariant::warmed()
                    .filter(|&v| set.has_own_set(v) && !set.built(v))
                    .map(move |v| (&***set, v))
            })
            .collect();
        build_variants(&todo, deadline);
        let total = sets
            .iter()
            .map(|set| ShaderVariant::warmed().filter(|&v| set.has_own_set(v)).count())
            .sum();
        let built = sets
            .iter()
            .map(|set| ShaderVariant::warmed().filter(|&v| set.built(v)).count())
            .sum();
        (built, total)
    }

    /// Shader `id` was freed: its slot draws with the built-in shader, and
    /// its pipelines go unless another shader shares them.
    #[doc(hidden)]
    pub fn free(&mut self, id: u32) {
        let builtin = self.sets[0].clone();
        if let Some(slot) = self.sets.get_mut(id as usize) {
            *slot = builtin;
        }
    }

    /// Checks and builds a material shader's pipelines for this device's
    /// variant, or shares the ones a shader with the same code already
    /// built (see `pipeline_cache.rs`). Pipeline errors (a binding the
    /// layout doesn't have) come back as an error instead of breaking the
    /// device.
    pub(super) fn material_pipelines(
        &mut self,
        device: &wgpu::Device,
        name: &str,
        user: &str,
        replacing: Option<u32>,
        defer: bool,
    ) -> Result<(Arc<ShaderPipelines>, shader_checks::LaterVerdict), Box<ShaderDiagnostic>> {
        let key = self.cache.key(ModuleKey {
            source: user.into(),
            features: self.compose_features(),
        });
        if let Some(shared) = self.cache.get(&key) {
            // A reload with unchanged code finds its own set: nothing shared.
            let own = replacing
                .and_then(|id| self.sets.get(id as usize))
                .is_some_and(|current| Arc::ptr_eq(current, &shared));
            if !own {
                self.cache.counters.shared();
            }
            if self.warm_variants {
                shared.warm();
            }
            return Ok((shared, None));
        }
        let start = crate::perf::Instant::now();
        let built = self.compile_material(device, name, user, defer);
        self.cache.counters.compiled(start.elapsed());
        let (mut built, verdict) = built?;
        // Its builds count once the GPU accepted it; rejected code's don't.
        self.cache.counters.add_builds(&built.counters);
        built.counters = self.cache.counters.clone();
        built.in_use = true;
        // wgpu objects aren't `Send` on wasm (one thread): the `Arc` only shares them.
        #[allow(clippy::arc_with_non_send_sync)]
        let built = Arc::new(built);
        self.cache.insert(key, &built);
        Ok((built, verdict))
    }

    /// The source of `set`'s module composed by `compose` (from the game's
    /// code as drawn, with decals and global illumination as this device
    /// has them) instead of [`compose_material`], ready for the targets:
    /// what crowds build their own pipelines from (see `crowds.rs`). `None`
    /// for a set the cache no longer holds.
    pub(super) fn compose_like(
        &self,
        set: &Arc<ShaderPipelines>,
        compose: impl Fn(&str, bool, bool) -> String,
    ) -> Option<String> {
        let (key, _) = self.cache.live().find(|(_, s)| Arc::ptr_eq(s, set))?;
        Some(composed_like(
            &key.module.source,
            self.features,
            self.samples,
            self.float_depth,
            compose,
        ))
    }

    /// Compiles a material shader that no other shader shares.
    pub(super) fn compile_material(
        &self,
        device: &wgpu::Device,
        name: &str,
        user: &str,
        defer: bool,
    ) -> Result<(ShaderPipelines, shader_checks::LaterVerdict), Box<ShaderDiagnostic>> {
        let features = self.compose_features();
        let storage = features.storage;
        let (decals, gi) = (features.decals, features.gi);
        let variant = material_variant(decals, gi, storage);
        if !storage {
            crate::render::shader_diagnostics::require_material_storage(name, &variant, user)?;
        }
        // Checked as the game wrote it, so messages quote its own code;
        // drawn with its reads of the last frame (see `vertex_motion.rs`).
        let drawn = super::vertex_motion::with_past(user);
        let source = with_device_parts(compose_storage(user, decals, gi, storage), features);
        crate::render::diagnose(name, ShaderKind::Material, &variant, &source)?;
        let source = match drawn {
            std::borrow::Cow::Borrowed(_) => source,
            std::borrow::Cow::Owned(ref code) => {
                with_device_parts(compose_storage(code, decals, gi, storage), features)
            }
        };
        let past = super::vertex_motion::vertex_past(&drawn, &source);
        let inputs = MaterialInputMode::of(user);
        let height_slot = height_in_material(user, features);
        let layouts = if height_slot {
            self.height_layouts[inputs.layout_index()].as_ref()
        } else {
            inputs.index().and_then(|i| self.input_layouts[i].as_ref())
        };
        let (layout, shadow_layout) = layouts.map_or((&self.layout, &self.shadow_layout), |l| (&l.main, &l.shadow));
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut pipelines = build_pipelines(
            device,
            layout,
            shadow_layout,
            name,
            &for_samples(&source, self.samples, self.float_depth),
            self.samples,
            self.cache.targets.depth,
            // Its own until the GPU accepts it (see `material_pipelines`).
            &Arc::default(),
            past,
            self.disk_cache.clone(),
        );
        pipelines.inputs = inputs;
        pipelines.height_slot = height_slot;
        pipelines.reads_scene = reads_scene(user);
        pipelines.sets_roughness = sets_roughness(user);
        pipelines.moves_vertices = defines(user, "vertex") || defines(user, "ponko_drawn_position");
        if self.warm_variants {
            pipelines.warm();
        }
        match end_scope(scope, defer) {
            Ok(None) => Ok((pipelines, None)),
            Ok(Some(error)) => Err(rejected(name, ShaderKind::Material, &variant, &error)),
            Err(verdict) => Ok((pipelines, Some((variant, verdict)))),
        }
    }
}

/// What a set is composed and built for.
#[derive(Clone, Copy)]
pub(super) struct Composition {
    #[doc(hidden)]
    pub features: Features,
    #[doc(hidden)]
    pub samples: u32,
    #[doc(hidden)]
    pub depth: wgpu::TextureFormat,
    #[doc(hidden)]
    pub float_depth: bool,
}

/// The game's code `source` composed by `compose` (from the code as drawn,
/// with decals and global illumination as `features` have them) and the
/// device parts `features` name, for `samples` per pixel.
fn composed_like(
    source: &str,
    features: Features,
    samples: u32,
    float_depth: bool,
    compose: impl Fn(&str, bool, bool) -> String,
) -> String {
    let drawn = super::vertex_motion::with_past(source);
    let composed = with_device_parts(compose(&drawn, features.decals, features.gi), features);
    for_samples(&composed, samples, float_depth).into_owned()
}

/// `old`'s set (made from the game's code `source`) composed again with
/// `features` and built for `samples` and `depth`: its plain variants only,
/// built on the calling thread while `off_frame` is active.
fn recomposed(
    source: &str,
    old: &ShaderPipelines,
    at: Composition,
    counters: &Arc<pipeline_cache::Counters>,
    off_frame: Option<Arc<OffFrame>>,
) -> ShaderPipelines {
    let start = crate::perf::Instant::now();
    let storage = at.features.storage;
    let composed = composed_like(source, at.features, at.samples, at.float_depth, |user, decals, gi| {
        compose_storage(user, decals, gi, storage)
    });
    let module = crate::render::shader_code::ShaderCode::new(&old.builder.device, Some("material"), composed);
    counters.compiled(start.elapsed());
    let builder = SideBuilder {
        samples: at.samples,
        depth: at.depth,
        module,
        off_frame,
        ..old.builder.clone()
    };
    old.rebuilt_with(builder, counters)
}

/// The shader source for a frame of `samples` per pixel. Sources are written
/// for the multisampled frame; with one sample the scene depth the mesh
/// prelude declares is an ordinary depth texture (`textureLoad` takes a mip
/// level there instead of a sample index, and the engine's shaders pass 0 for
/// both). A game's own shader must read the scene depth at index 0 (or through
/// `scene_position`), the only value that means the same in both: the book's
/// shader section says so.
///
/// With `float_depth` (the GL backend, see [`reads_depth_as_float`]) the
/// scene depth is declared as a float texture instead (see [`depth_as_float`]).
#[doc(hidden)]
pub fn for_samples(source: &str, samples: u32, float_depth: bool) -> std::borrow::Cow<'_, str> {
    if float_depth {
        // OpenGL ES 3.0 has no textureQueryLevels, and its refraction
        // image has only the base level (see prepare_refraction_copy).
        let source = without_contact_shadows(source).replace("textureNumLevels(scene_color_texture)", "1u");
        std::borrow::Cow::Owned(depth_as_float(&source, samples))
    } else if samples > 1 {
        std::borrow::Cow::Borrowed(source)
    } else {
        std::borrow::Cow::Owned(source.replace("texture_depth_multisampled_2d", "texture_depth_2d"))
    }
}

/// `source`, which reads multisampled depth (`texture_depth_multisampled_2d`,
/// `textureNumSamples`), for depth of `samples` per pixel: as it is with
/// more than one, else with plain depth textures and a sample count of 1.
/// For the passes that never read the depth as a float texture (temporal
/// antialiasing, ambient occlusion, reflections, global illumination's
/// update: they need compute-class devices).
pub(in crate::render) fn depth_samples(source: &str, samples: u32) -> std::borrow::Cow<'_, str> {
    if samples > 1 {
        return std::borrow::Cow::Borrowed(source);
    }
    let mut out = String::with_capacity(source.len());
    let mut rest = source.replace("texture_depth_multisampled_2d", "texture_depth_2d");
    while let Some(at) = rest.find("textureNumSamples(") {
        out.push_str(&rest[..at]);
        let after = &rest[at + "textureNumSamples(".len()..];
        let close = after.find(')').map_or(after.len(), |c| c + 1);
        out.push_str("1u");
        rest = after[close..].to_string();
    }
    out.push_str(&rest);
    std::borrow::Cow::Owned(out)
}

/// Whether `device` reads the scene depth as an unfilterable float texture:
/// on the GL backend (WebGL2 and native OpenGL ES), which can't read a
/// depth texture the way the other backends do. Its shading language has no
/// way to load a texel of a depth texture (naga rejects WGSL's `textureLoad`
/// on one), and OpenGL ES 3.0 counts a depth texture read without a
/// comparison as incomplete unless its filter is `NEAREST` (wgpu leaves it
/// linear), so even a plain `texelFetch` would read 0. The scene depth is
/// then bound as a float texture and sampled through a non-filtering
/// sampler (see [`depth_as_float`]). WebGPU allows binding a depth format as
/// an unfilterable float texture on every backend; the other backends keep
/// the depth binding, so their shaders stay as they were.
pub(super) fn reads_depth_as_float(device: &wgpu::Device) -> bool {
    #[cfg(any(test, feature = "test-support"))]
    if FORCE_FLOAT_DEPTH.get() {
        return true;
    }
    device.adapter_info().backend == wgpu::Backend::Gl
}

/// The first and last lines of the mesh prelude's contact-hardening sun
/// shadows (`ShadowFilter::ContactHardening`).
const CONTACT_BEGIN: &str = "// ---- contact-hardening sun shadows: begin ----";
const CONTACT_END: &str = "// ---- contact-hardening sun shadows: end ----";

/// What the GL backend draws instead of contact-hardening shadows: the
/// fixed 3x3 filter (`Softest`).
const CONTACT_FALLBACK: &str =
    "fn contact_light(i: i32, c: vec4<f32>, n: vec3<f32>, turn: f32) -> f32 { return cascade_light(i, c); }";

/// `source` with the mesh prelude's contact-hardening sun shadows replaced
/// by [`CONTACT_FALLBACK`], for the GL backend (WebGL2): they load texels
/// of the shadow map, and its shading language has no way to load a texel
/// of a depth texture (see [`reads_depth_as_float`]). The lines don't
/// move, so error messages point at the same lines. A source without them
/// is returned as it is.
#[doc(hidden)]
pub fn without_contact_shadows(source: &str) -> std::borrow::Cow<'_, str> {
    let (Some(begin), Some(end)) = (source.find(CONTACT_BEGIN), source.find(CONTACT_END)) else {
        return std::borrow::Cow::Borrowed(source);
    };
    let end = end + CONTACT_END.len();
    let lines = source[begin..end].matches('\n').count();
    let mut out = String::with_capacity(source.len());
    out.push_str(&source[..begin]);
    out.push_str(CONTACT_FALLBACK);
    out.extend(std::iter::repeat_n('\n', lines));
    out.push_str(&source[end..]);
    std::borrow::Cow::Owned(out)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Tests: renderers made on this thread read the scene depth as a float
    /// texture on any backend, so the GL path runs on the test machine's GPU.
    #[doc(hidden)]
    pub static FORCE_FLOAT_DEPTH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a renderer with `float_depth` and `samples` per pixel samples the
/// scene depth through a non-filtering sampler (binding 2 of the scene
/// group): with one sample. A multisampled texture has no filter to make it
/// incomplete, so it is loaded per sample (`texelFetch`), and has no sampler.
pub(super) fn samples_scene_depth(float_depth: bool, samples: u32) -> bool {
    float_depth && samples <= 1
}

/// The sample type the scene depth binding (`scene_depth_texture`) is
/// declared with: see [`reads_depth_as_float`].
pub(super) fn scene_depth_sample_type(float_depth: bool) -> wgpu::TextureSampleType {
    if float_depth {
        wgpu::TextureSampleType::Float { filterable: false }
    } else {
        wgpu::TextureSampleType::Depth
    }
}

/// What [`depth_as_float`] adds at the end of a single-sampled shader: the
/// sampler and the texel read through it (at the texel's center, with
/// `NEAREST` filtering: the stored value).
pub(super) const SAMPLED_DEPTH: &str = "
// ---- the scene depth, sampled (the GL backend) ----
@group(2) @binding(2) var scene_depth_sampler: sampler;
fn scene_depth_texel(at: vec2<i32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(scene_depth_texture));
    return textureSampleLevel(scene_depth_texture, scene_depth_sampler, (vec2<f32>(at) + 0.5) / size, 0.0);
}
";

/// `source` with the scene depth (`scene_depth_texture`, declared
/// `texture_depth_multisampled_2d` by the mesh prelude) read as a float
/// texture of `samples` per pixel, the same values:
///
/// - With one sample the declaration becomes `texture_2d<f32>`, and each
///   `textureLoad(scene_depth_texture, at, i)` becomes
///   `scene_depth_texel(vec2<i32>(at)).x`, which samples it through a
///   non-filtering sampler (see [`reads_depth_as_float`] for why a load
///   won't do); the sampler and that function are added at the end.
/// - Multisampled, the declaration becomes `texture_multisampled_2d<f32>`,
///   and each load takes the red channel (`.x`) of the `vec4<f32>` it now
///   returns.
///
/// A game's shader that loads the scene depth itself keeps working: its
/// calls are rewritten the same way. Calls in `//` comments are left alone;
/// lines don't move, so error messages point at the same lines.
pub(super) fn depth_as_float(source: &str, samples: u32) -> String {
    let sampled = samples <= 1;
    let declared = if sampled {
        "texture_2d<f32>"
    } else {
        "texture_multisampled_2d<f32>"
    };
    let source = source.replace("texture_depth_multisampled_2d", declared);
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::with_capacity(source.len() + SAMPLED_DEPTH.len() + 64);
    let mut rest = source.as_str();
    while let Some(at) = rest.find("textureLoad") {
        let after = at + "textureLoad".len();
        let line_start = rest[..at].rfind('\n').map_or(0, |n| n + 1);
        let in_comment = rest[line_start..at].contains("//");
        let standalone = !rest[..at].ends_with(ident);
        let reads_depth = rest[after..]
            .trim_start()
            .strip_prefix('(')
            .map(str::trim_start)
            .and_then(|a| a.strip_prefix("scene_depth_texture"))
            .is_some_and(|tail| !tail.starts_with(ident));
        let call = (standalone && !in_comment && reads_depth)
            .then(|| load_arguments(rest, after))
            .flatten();
        match call {
            Some(call) => {
                out.push_str(&rest[..at]);
                if sampled {
                    out.push_str("scene_depth_texel(vec2<i32>(");
                    out.push_str(rest[call.coordinate.clone()].trim());
                    out.push_str(")).x");
                } else {
                    out.push_str(&rest[at..call.end]);
                    out.push_str(".x");
                }
                rest = &rest[call.end..];
            }
            // Not a scene depth load (or unbalanced: the compiler reports it).
            None => {
                out.push_str(&rest[..after]);
                rest = &rest[after..];
            }
        }
    }
    out.push_str(rest);
    if sampled {
        out.push_str(SAMPLED_DEPTH);
    }
    out
}

/// Where a `textureLoad(scene_depth_texture, coordinate, ..)` call's parts
/// are in `source`, the call's name ending at `after`.
struct LoadCall {
    /// The coordinate argument (the second).
    coordinate: std::ops::Range<usize>,
    /// Just past the closing parenthesis.
    end: usize,
}

/// The parts of the call whose name ends at `after`: `None` if its
/// parentheses don't close or it has fewer than two arguments.
fn load_arguments(source: &str, after: usize) -> Option<LoadCall> {
    let open = after + source[after..].find('(')?;
    let mut depth = 0usize;
    let mut commas = Vec::new();
    for (i, c) in source[open..].char_indices() {
        let i = open + i;
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth == 0 {
                    let start = *commas.first()? + 1;
                    let stop = commas.get(1).copied().unwrap_or(i);
                    return Some(LoadCall {
                        coordinate: start..stop,
                        end: i + 1,
                    });
                }
            }
            ',' if depth == 1 => commas.push(i),
            _ => {}
        }
    }
    None
}

/// One material shader's pipelines: a [`Pipelines`] set per
/// [`ShaderVariant`] (see `variants.rs` for the whole list).
#[doc(hidden)]
pub struct ShaderPipelines {
    /// [`Instancing::Plain`], one-sided and double-sided: built with the shader.
    #[doc(hidden)]
    pub sides: [Pipelines; 2],
    /// [`Instancing::Crossfade`], built ahead of time (`ahead.rs`; or all at once by
    /// [`Renderer3D::warm_pipelines`]).
    #[doc(hidden)]
    pub fade: [std::sync::OnceLock<Pipelines>; 2],
    /// [`Instancing::Shared`]: buffer-driven instances, which all share
    /// their entity's one instance record (a zero-stride instance buffer);
    /// built ahead of time (or by [`Renderer3D::warm_pipelines`]).
    #[doc(hidden)]
    pub shared: [std::sync::OnceLock<Pipelines>; 2],
    /// [`Instancing::Custom`]: CPU-path instances with custom values, for
    /// a shader that reads them; built ahead of time. A shader that
    /// doesn't read them draws such instances with its plain set.
    #[doc(hidden)]
    pub custom: [std::sync::OnceLock<Pipelines>; 2],
    /// Draws whose transforms mirror the mesh, by [`Instancing`], one-sided
    /// and double-sided: built ahead of time (the plain ones also by
    /// [`Renderer3D::warm_pipelines`]).
    #[doc(hidden)]
    pub mirrored: [[std::sync::OnceLock<Pipelines>; 2]; 4],
    /// The view model's cut-out held items (see `view_model.rs`), one per
    /// [`ShaderVariant::ALL`]: lit, cutting their own holes and writing
    /// their own depth. Built the first time one is drawn; never without
    /// a view model.
    pub(super) view_model_cutout: [std::sync::OnceLock<wgpu::RenderPipeline>; ShaderVariant::ALL.len()],
    /// The depth prepass that also writes the reflections' normals (see
    /// [`SideBuilder::build_prepass_normals`]), one per
    /// [`ShaderVariant::ALL`], solid and cut-out (`[0]`, `[1]`). Built the
    /// first time one is drawn; never without screen-space reflections.
    pub(super) prepass_normals: [[std::sync::OnceLock<wgpu::RenderPipeline>; 2]; ShaderVariant::ALL.len()],
    /// The pipelines of materials that show through what is before them
    /// ([`ShaderPipelines::in_front`]), one pair (the hidden part, always)
    /// per [`ShaderVariant::ALL`], built when first drawn.
    #[doc(hidden)]
    pub in_front: [[std::sync::OnceLock<wgpu::RenderPipeline>; 2]; ShaderVariant::ALL.len()],
    #[doc(hidden)]
    pub builder: SideBuilder,
    /// The non-plain variants a frame drew, one bit per index in
    /// [`ShaderVariant::ALL`] (for the run's `PipelineManifest`).
    #[doc(hidden)]
    pub drawn: std::sync::atomic::AtomicU16,
    /// The variants frames asked for and did without (see
    /// [`drawable`](Self::drawable)), one bit each as in `drawn`.
    asked: std::sync::atomic::AtomicU16,
    /// The crossfade variants this frame draws plain, one bit each: decided
    /// before anything is recorded, so all of its passes agree.
    undithered: std::sync::atomic::AtomicU16,
    /// The cache's counters: builds, misses, and the sets this one drops.
    #[doc(hidden)]
    pub counters: Arc<pipeline_cache::Counters>,
    /// Whether shaders draw with it: sets built for code the GPU then
    /// rejected were never used, so dropping them invalidates nothing.
    #[doc(hidden)]
    pub in_use: bool,
    /// Whether it reads the scene behind it (`scene_color`, `scene_position`,
    /// `scene_distance`): its transparent surfaces then need a copy of it.
    pub(super) reads_scene: bool,
    /// Whether the game's code names a surface's roughness: its materials may
    /// be smooth whatever their own values say.
    pub(super) sets_roughness: bool,
    #[doc(hidden)]
    pub inputs: MaterialInputMode,
    /// Whether it reads the terrain height map in `custom_array0`'s slot
    /// (see [`height_in_material`]): its pipelines use the material layouts
    /// of `Shaders::height_layouts`, and its materials draw with their
    /// `height_group`.
    pub(super) height_slot: bool,
    /// Whether the game's code has a `vertex` function, which can move a
    /// model's corners anywhere: its see-through models are never moved
    /// in the draw order (see `draw_order.rs`).
    pub(super) moves_vertices: bool,
}

impl ShaderPipelines {
    /// The pipelines of `variant`. One not built yet is built now, and
    /// counted in `built`.
    #[doc(hidden)]
    pub fn variant(&self, variant: ShaderVariant) -> &Pipelines {
        self.lookup(variant, true)
    }

    /// The pipelines of `variant`, built now if needed; `drawing`: a
    /// frame needs them (a miss), not warming.
    #[doc(hidden)]
    pub fn lookup(&self, variant: ShaderVariant, drawing: bool) -> &Pipelines {
        let variant = self.own(variant);
        let Some(lazy) = self.lazy(variant) else {
            return &self.sides[variant.sides.index()];
        };
        if drawing {
            let bit = 1u16 << variant_index(variant);
            if self.drawn.load(std::sync::atomic::Ordering::Relaxed) & bit == 0 {
                self.drawn.fetch_or(bit, std::sync::atomic::Ordering::Relaxed);
            }
        }
        if let Some(built) = lazy.get() {
            return built;
        }
        // Built here, or waited for while another thread builds it.
        if drawing {
            self.counters.missed();
        }
        lazy.get_or_init(|| self.builder.timed_build(variant, &self.counters))
    }

    /// What this frame draws `variant` as: itself, or for a crossfade whose
    /// pipelines are still being built, the same draw without the dither
    /// (both levels then show whole for the few frames that takes).
    pub(super) fn drawable(&self, variant: ShaderVariant) -> ShaderVariant {
        use std::sync::atomic::Ordering::Relaxed;
        if variant.instancing != Instancing::Crossfade {
            return variant;
        }
        let bit = 1u16 << variant_index(variant);
        if self.undithered.load(Relaxed) & bit == 0 {
            return variant;
        }
        self.asked.fetch_or(bit, Relaxed);
        ShaderVariant {
            instancing: Instancing::Plain,
            ..variant
        }
    }

    /// Whether a frame asked for `variant` and did without.
    fn asked(&self, variant: ShaderVariant) -> bool {
        self.asked.load(std::sync::atomic::Ordering::Relaxed) & (1u16 << variant_index(variant)) != 0
    }

    /// Before a frame is recorded: the crossfade variants not built yet are
    /// drawn plain in it (`plain`), or built when it draws them.
    fn settle_crossfades(&self, plain: bool) {
        let unbuilt = |v: &&ShaderVariant| {
            // Its unmirrored or mirrored plain set stands in for it.
            let stands_in = ShaderVariant {
                instancing: Instancing::Plain,
                ..**v
            };
            v.instancing == Instancing::Crossfade && !self.built(**v) && self.built(stands_in)
        };
        let bits = if plain {
            (ShaderVariant::ALL.iter().filter(unbuilt)).fold(0, |bits, &v| bits | 1u16 << variant_index(v))
        } else {
            0
        };
        self.undithered.store(bits, std::sync::atomic::Ordering::Relaxed);
    }

    /// The variant whose set draws `variant`: itself, or for custom values
    /// a shader doesn't read, the plain one.
    fn own(&self, variant: ShaderVariant) -> ShaderVariant {
        if self.has_own_set(variant) {
            variant
        } else {
            ShaderVariant {
                instancing: Instancing::Plain,
                ..variant
            }
        }
    }

    /// Where `variant`'s set is built when first needed; `None` for the
    /// plain unmirrored ones, built with the shader.
    fn lazy(&self, variant: ShaderVariant) -> Option<&std::sync::OnceLock<Pipelines>> {
        let side = variant.sides.index();
        if variant.mirrored {
            return Some(&self.mirrored[variant.instancing as usize][side]);
        }
        match variant.instancing {
            Instancing::Plain => None,
            Instancing::Crossfade => Some(&self.fade[side]),
            Instancing::Shared => Some(&self.shared[side]),
            Instancing::Custom => Some(&self.custom[side]),
        }
    }

    /// A set like this one, built by `builder`: its plain variants now,
    /// the others when first drawn.
    fn rebuilt_with(&self, builder: SideBuilder, counters: &Arc<pipeline_cache::Counters>) -> ShaderPipelines {
        ShaderPipelines {
            sides: Sides::ALL.map(|sides| builder.timed_build(ShaderVariant::new(sides, Instancing::Plain), counters)),
            fade: Default::default(),
            shared: Default::default(),
            custom: Default::default(),
            mirrored: Default::default(),
            view_model_cutout: Default::default(),
            prepass_normals: Default::default(),
            in_front: Default::default(),
            drawn: std::sync::atomic::AtomicU16::new(self.drawn.load(std::sync::atomic::Ordering::Relaxed)),
            asked: std::sync::atomic::AtomicU16::new(self.asked.load(std::sync::atomic::Ordering::Relaxed)),
            undithered: Default::default(),
            builder,
            counters: counters.clone(),
            in_use: true,
            inputs: self.inputs,
            height_slot: self.height_slot,
            reads_scene: self.reads_scene,
            sets_roughness: self.sets_roughness,
            moves_vertices: self.moves_vertices,
        }
    }

    /// Whether a frame drew `variant` (not only warming built it).
    #[doc(hidden)]
    pub fn drawn(&self, variant: ShaderVariant) -> bool {
        self.drawn.load(std::sync::atomic::Ordering::Relaxed) & (1u16 << variant_index(variant)) != 0
    }

    /// The view model's cut-out pipeline of `variant`, built now the
    /// first time (counted as a build).
    pub(super) fn view_model_cutout(&self, variant: ShaderVariant) -> &wgpu::RenderPipeline {
        if !self.view_model_cutout_built(variant) {
            self.counters.missed();
        }
        self.build_view_model_cutout(variant)
    }

    /// [`view_model_cutout`](Self::view_model_cutout), not for a frame.
    fn build_view_model_cutout(&self, variant: ShaderVariant) -> &wgpu::RenderPipeline {
        self.view_model_cutout[variant_index(variant)].get_or_init(|| {
            let start = crate::perf::Instant::now();
            let pipeline = shader_code::apart(|| self.builder.build_view_model_cutout(variant, Default::default()));
            self.counters.built(start.elapsed());
            pipeline
        })
    }

    fn view_model_cutout_built(&self, variant: ShaderVariant) -> bool {
        self.view_model_cutout[variant_index(variant)].get().is_some()
    }

    fn normals_built(&self, variant: ShaderVariant, cutout: bool) -> bool {
        self.prepass_normals[variant_index(variant)][usize::from(cutout)]
            .get()
            .is_some()
    }

    /// Builds what [`prepass_normals`](Self::prepass_normals) gives a frame.
    #[cfg(not(target_arch = "wasm32"))]
    fn build_normals(&self, variant: ShaderVariant, cutout: bool) {
        let role = if cutout {
            PipelineRole::PrepassCutout
        } else {
            PipelineRole::Prepass
        };
        let slots = &self.prepass_normals[variant_index(variant)];
        prepass_normals(slots, &self.builder, variant, role, (Some(&self.counters), false));
    }

    /// The prepass pipeline of `variant` and prepass `role` that also
    /// writes the reflections' normals, built now the first time (counted
    /// as a build); `None` for a role that isn't the prepass's.
    pub(super) fn prepass_normals(&self, variant: ShaderVariant, role: PipelineRole) -> Option<&wgpu::RenderPipeline> {
        let at = ShaderVariant::ALL.iter().position(|&v| v == variant).unwrap_or(0);
        prepass_normals(
            &self.prepass_normals[at],
            &self.builder,
            variant,
            role,
            (Some(&self.counters), true),
        )
    }

    /// The pipeline of `variant` that draws a see-through surface where
    /// something hides it (`always` false, at the material's share) or
    /// everywhere (`always` true), built now the first time (counted as a
    /// build). See [`crate::three::InFront`].
    #[doc(hidden)]
    pub fn in_front(&self, variant: ShaderVariant, always: bool) -> &wgpu::RenderPipeline {
        let variant = self.own(variant);
        self.in_front[variant_index(variant)][usize::from(always)].get_or_init(|| {
            self.counters.missed();
            let start = crate::perf::Instant::now();
            let pipeline = self.builder.build_in_front(variant, always);
            self.counters.built(start.elapsed());
            pipeline
        })
    }

    /// Whether `variant` is built.
    #[doc(hidden)]
    pub fn built(&self, variant: ShaderVariant) -> bool {
        // A shader that doesn't read the custom value draws it with its
        // plain set: it has no set of its own.
        self.has_own_set(variant) && self.lazy(variant).is_none_or(|lazy| lazy.get().is_some())
    }

    /// Whether `variant` draws with a set of its own: all but the Custom
    /// variants of a shader that doesn't read `ponko_instance_custom`.
    pub(super) fn has_own_set(&self, variant: ShaderVariant) -> bool {
        variant.instancing != Instancing::Custom || self.builder.custom
    }

    /// Builds every variant warming builds (see [`ShaderVariant::warmed`])
    /// that isn't built yet.
    #[doc(hidden)]
    pub fn warm(&self) {
        for variant in ShaderVariant::warmed() {
            self.lookup(variant, false);
        }
    }

    /// How many of its variant sets are built.
    pub(super) fn built_count(&self) -> usize {
        ShaderVariant::ALL.iter().filter(|&&v| self.built(v)).count()
    }

    /// Render pipelines in each of its sets: one per [`PipelineRole`] some
    /// pass draws with at its sample count.
    pub(super) fn pipelines_per_set(&self) -> usize {
        PipelineRole::per_set(self.builder.samples > 1) + usize::from(self.builder.past.any())
    }

    /// What its `vertex` reads of the last frame.
    #[doc(hidden)]
    pub fn past(&self) -> VertexPast {
        self.builder.past
    }
}

impl Drop for ShaderPipelines {
    /// The last shader using these let go (a reload or a replaced shader):
    /// its built sets are invalidated, no other shader's.
    fn drop(&mut self) {
        if self.in_use {
            self.counters.invalidated(self.built_count() as u64);
        }
    }
}

#[doc(hidden)]
pub struct Pipelines {
    #[doc(hidden)]
    pub prepass: wgpu::RenderPipeline,
    #[doc(hidden)]
    pub opaque: wgpu::RenderPipeline,
    #[doc(hidden)]
    pub transparent: wgpu::RenderPipeline,
    #[doc(hidden)]
    pub shadow: wgpu::RenderPipeline,
    /// The depth passes of cut-out materials, which run the material's
    /// shader for its alpha. Solid ones write depth without any.
    pub(super) prepass_cutout: wgpu::RenderPipeline,
    pub(super) shadow_cutout: wgpu::RenderPipeline,
    /// Cut-out materials with multisampling: alpha to coverage in the
    /// prepass (with a color target it doesn't write) and the opaque pass.
    /// `None` without multisampling.
    #[doc(hidden)]
    pub coverage: Option<[wgpu::RenderPipeline; 2]>,
    /// Solid surfaces lit without a prepass: they write their own depth.
    pub(super) opaque_solid: wgpu::RenderPipeline,
    /// Motion vectors of moved models, over the opaque pass's depth.
    #[doc(hidden)]
    pub velocity: wgpu::RenderPipeline,
    /// Motion vectors of the models a shader's `vertex` moves while their
    /// matrix holds still: only for shaders whose `vertex` reads the last
    /// frame ([`SideBuilder::past`]), `None` for every other.
    #[doc(hidden)]
    pub velocity_still: Option<wgpu::RenderPipeline>,
}

impl Pipelines {
    /// The pipeline a `kind` draw takes for `role`: the still motion draw
    /// takes [`Pipelines::velocity_still`] (`None` without one), every other
    /// the role's.
    pub(super) fn for_kind(&self, kind: super::record::Kind, role: PipelineRole) -> Option<&wgpu::RenderPipeline> {
        if kind == super::record::Kind::VelocityStill {
            self.velocity_still.as_ref()
        } else if kind.writes_normals() {
            // Only a shader's own lazily built set has them (see
            // `ShaderPipelines::prepass_normals`), and a crowd's.
            None
        } else {
            self.role(role)
        }
    }

    /// The pipeline of `role`; `None` for the coverage roles without
    /// multisampling.
    #[doc(hidden)]
    pub fn role(&self, role: PipelineRole) -> Option<&wgpu::RenderPipeline> {
        Some(match role {
            PipelineRole::Prepass => &self.prepass,
            PipelineRole::PrepassCutout => &self.prepass_cutout,
            PipelineRole::PrepassCoverage => &self.coverage.as_ref()?[0],
            PipelineRole::Opaque => &self.opaque,
            PipelineRole::OpaqueCoverage => &self.coverage.as_ref()?[1],
            PipelineRole::OpaqueSolid => &self.opaque_solid,
            PipelineRole::Transparent => &self.transparent,
            PipelineRole::Shadow => &self.shadow,
            PipelineRole::ShadowCutout => &self.shadow_cutout,
            PipelineRole::Velocity => &self.velocity,
        })
    }
}

/// The prepass pipeline of `role` with the reflections' normals from
/// `slots` (solid, cut-out), built by `builder` the first time; counted in
/// `counters` when given. `None` for a role that isn't the prepass's.
pub(super) fn prepass_normals<'a>(
    slots: &'a [std::sync::OnceLock<wgpu::RenderPipeline>; 2],
    builder: &SideBuilder,
    variant: ShaderVariant,
    role: PipelineRole,
    (counters, drawing): (Option<&pipeline_cache::Counters>, bool),
) -> Option<&'a wgpu::RenderPipeline> {
    let cutout = match role {
        PipelineRole::Prepass => false,
        PipelineRole::PrepassCutout | PipelineRole::PrepassCoverage => true,
        _ => return None,
    };
    let slot = &slots[usize::from(cutout)];
    if let Some(counters) = counters.filter(|_| drawing && slot.get().is_none()) {
        counters.missed();
    }
    Some(slot.get_or_init(|| {
        let start = crate::perf::Instant::now();
        let pipeline = shader_code::apart(|| builder.build_prepass_normals(variant, cutout));
        if let Some(counters) = counters {
            counters.built(start.elapsed());
        }
        pipeline
    }))
}

/// The built-in parts of every material shader.
#[doc(hidden)]
pub const MESH_PRELUDE: &str = concat!(
    include_str!("../sky_sampling.wgsl"),
    "\n",
    include_str!("../mesh.wgsl"),
    "\n",
    include_str!("../material_layers.wgsl"),
    "\n",
    include_str!("../transmission.wgsl")
);

/// The line of [`MESH_PRELUDE`] that turns the material layers' code off,
/// and what the layered build of the built-in shader has instead.
const LAYERS_OFF: &str = "const MATERIAL_LAYERS: bool = false;";
const LAYERS_ON: &str = "const MATERIAL_LAYERS: bool = true;";

pub(super) const MESH_MAIN: &str = include_str!("../mesh_main.wgsl");

/// The vertex entry points of instances with custom values on the CPU
/// path, added to the shaders that read them (see [`with_instance_custom`]).
const MESH_CUSTOM: &str = include_str!("../mesh_custom.wgsl");

/// What stands for `instance_vertex.wgsl` without instance storage
/// (WebGL2): every instance's record is its own vertex's, and its custom
/// value what the entry point set.
pub(super) const NO_STATIC_INSTANCE: &str = "fn static_instance(v: VertexIn) -> VertexIn { return v; }\nfn ponko_static_instance_custom(v: VertexIn) -> vec4<f32> { return ponko_instance_custom_value; }";

/// Whether the game's shader reads its instance's custom value
/// (`ponko_instance_custom`): its pipelines then have a variant for
/// instances with custom values on the CPU path ([`Instancing::Custom`]).
pub(super) fn reads_instance_custom(user: &str) -> bool {
    crate::render::shader_diagnostics::contract_tokens(user)
        .iter()
        .any(|t| t.0 == "ponko_instance_custom")
}

/// A composed material shader whose game code reads its instance's custom
/// value: the value carried from the vertex to the fragment stage, each
/// entry point reading it where its instance keeps it, and the entry
/// points with it in a vertex buffer of its own. A shader that doesn't
/// read it is composed without any of this, as before there were custom
/// values.
fn with_instance_custom(source: String) -> String {
    let mut source = source
        .replacen(
            "    // INSTANCE_CUSTOM_VARYING\n",
            "    @location(11) @interpolate(flat) custom: vec4<f32>,\n",
            1,
        )
        .replace(
            "    // INSTANCE_CUSTOM_READ\n",
            "    ponko_instance_custom_value = ponko_static_instance_custom(in);\n",
        )
        .replace(
            "    // INSTANCE_CUSTOM_OUT\n",
            "    out.custom = ponko_instance_custom_value;\n",
        )
        .replacen(
            "    // INSTANCE_CUSTOM_IN\n",
            "    ponko_instance_custom_value = in.custom;\n",
            1,
        );
    source.push_str(MESH_CUSTOM);
    source
}

/// The layered build of the built-in shader: the direction the texture runs
/// in at each corner, carried to the pixels (see `tangents.rs`). No other
/// shader pays for it.
fn with_layer_direction(source: String) -> String {
    source
        .replacen(
            "    // LAYER_DIRECTION_VARYING\n",
            "    @location(11) along_u: vec3<f32>,\n",
            1,
        )
        .replacen(
            "    // LAYER_DIRECTION_OUT\n",
            "    if !ponko_tiled() {\n        let at = static_instance(in);\n        out.along_u = mat3x3<f32>(at.m0.xyz, at.m1.xyz, at.m2.xyz) * (ponko_corner_pose * ponko_corner_direction(in.normal));\n    }\n",
            1,
        )
        .replacen(
            "        // LAYER_DIRECTION_IN\n",
            "        ponko_layer_along_u = in.along_u;\n",
            1,
        )
}

/// Projected decals in the mesh shader (see `Decal3D`), or the stand-in
/// where the GPU has no texture slot for them.
pub(super) const DECALS: &str = include_str!("../decal.wgsl");

pub(super) const NO_DECALS: &str = include_str!("../decal_off.wgsl");

/// The first and last lines of the material shader's read of the
/// reflections' spread image (`mesh_main.wgsl`).
const SPREAD_BEGIN: &str = "// ---- reflection spread image: begin ----";
const SPREAD_END: &str = "// ---- reflection spread image: end ----";

/// What a device without a texture slot for the reflections' spread image
/// reads instead: the copy in the screen image's first level.
const SPREAD_FALLBACK: &str =
    "fn reflection_spread(pixel: vec2<f32>) -> f32 { return textureLoad(scene_color_texture, vec2<i32>(pixel), 0).a; }";

/// A material shader `source` for a device with (`spread`) or without a
/// texture slot for the reflections' half-size spread image (see
/// `GpuLimits::reflection_spread`): without one, its binding and read are
/// replaced by [`SPREAD_FALLBACK`]. The lines don't move, so error messages
/// point at the same lines.
pub(super) fn with_reflection_spread(source: String, spread: bool) -> String {
    if spread {
        return source;
    }
    let (Some(begin), Some(end)) = (source.find(SPREAD_BEGIN), source.find(SPREAD_END)) else {
        return source;
    };
    let end = end + SPREAD_END.len();
    let lines = source[begin..end].matches('\n').count();
    let mut out = String::with_capacity(source.len());
    out.push_str(&source[..begin]);
    out.push_str(SPREAD_FALLBACK);
    out.extend(std::iter::repeat_n('\n', lines));
    out.push_str(&source[end..]);
    out
}

/// The first and last lines of the material shader's read of the light
/// shafts' own pass (`mesh_main.wgsl`).
const SHAFTS_BEGIN: &str = "// ---- light shaft image: begin ----";
const SHAFTS_END: &str = "// ---- light shaft image: end ----";

/// What a device without a texture slot for the light shafts' image reads
/// instead: nothing, so the fog marches the shafts itself.
const SHAFTS_FALLBACK: &str = "fn ponko_light_shaft_read(world: vec3<f32>, solid: bool) -> f32 { return -1.0; }";

/// A material shader `source` for a device with (`shafts`) or without a
/// texture slot for the light shafts' image (see
/// `GpuLimits::light_shaft_pass`): without one, its binding and read are
/// replaced by [`SHAFTS_FALLBACK`], and the materials march the shafts as
/// with `LightShaftMode::InMaterial`. The lines don't move.
pub(super) fn with_light_shafts(source: String, shafts: bool) -> String {
    if shafts {
        return source;
    }
    let (Some(begin), Some(end)) = (source.find(SHAFTS_BEGIN), source.find(SHAFTS_END)) else {
        return source;
    };
    let end = end + SHAFTS_END.len();
    let lines = source[begin..end].matches('\n').count();
    let mut out = String::with_capacity(source.len());
    out.push_str(&source[..begin]);
    out.push_str(SHAFTS_FALLBACK);
    out.extend(std::iter::repeat_n('\n', lines));
    out.push_str(&source[end..]);
    out
}

/// The first and last lines of the terrain height map's helpers
/// (`mesh.wgsl`).
const HEIGHT_BEGIN: &str = "// ---- terrain height map: begin ----";
const HEIGHT_END: &str = "// ---- terrain height map: end ----";

/// What a device without a texture slot for the terrain height map has
/// instead: no ground, so every height is the one outside the map (0), and no
/// point is covered.
const HEIGHT_FALLBACK: &str = "fn ponko_terrain_height_covers(xz: vec2<f32>) -> bool { return false; } \
fn ponko_terrain_height(xz: vec2<f32>) -> f32 { return 0.0; } \
fn ponko_terrain_normal(xz: vec2<f32>) -> vec3<f32> { return vec3<f32>(0.0, 1.0, 0.0); }";

/// A material shader `source` for a device with (`height`) or without a
/// texture slot for the terrain height map (see `GpuLimits::terrain_height`):
/// without one, its binding and helpers are replaced by [`HEIGHT_FALLBACK`],
/// which reads nothing. The lines don't move, so error messages point at the
/// same lines.
pub(super) fn with_terrain_height(source: String, height: bool) -> String {
    if height {
        return source;
    }
    let (Some(begin), Some(end)) = (source.find(HEIGHT_BEGIN), source.find(HEIGHT_END)) else {
        return source;
    };
    let end = end + HEIGHT_END.len();
    let lines = source[begin..end].matches('\n').count();
    let mut out = String::with_capacity(source.len());
    out.push_str(&source[..begin]);
    out.push_str(HEIGHT_FALLBACK);
    out.extend(std::iter::repeat_n('\n', lines));
    out.push_str(&source[end..]);
    out
}

/// The first and last lines of the sun shadows' tent filters in the cascade
/// lookup (`mesh.wgsl`).
const TENTS_BEGIN: &str = "// ---- tent filters: begin ----";
const TENTS_END: &str = "// ---- tent filters: end ----";

/// A material shader `source` with (`tents`) or without the sun shadows'
/// tent filters (`ShadowFilter::Tent5`, `Tent7`): without, the cascade
/// lookup's branch to them is left out, and the shader has only the fixed
/// filters' code. Only while a tent is chosen does a material have it (see
/// `Shaders::set_parts`): its mere presence costs every pixel that looks
/// up the sun's shadow, and the depth passes of materials whose `surface`
/// calls `sunlight`. The lines don't move.
pub(super) fn with_tent_filters(source: String, tents: bool) -> String {
    if tents {
        return source;
    }
    let (Some(begin), Some(end)) = (source.find(TENTS_BEGIN), source.find(TENTS_END)) else {
        return source;
    };
    let end = end + TENTS_END.len();
    let lines = source[begin..end].matches('\n').count();
    let mut out = String::with_capacity(source.len());
    out.push_str(&source[..begin]);
    out.extend(std::iter::repeat_n('\n', lines));
    out.push_str(&source[end..]);
    out
}

/// Whether `device` has a texture slot for the light shafts' image in the
/// material shaders, and so can run their own pass.
pub(crate) fn supports_light_shaft_pass(device: &wgpu::Device) -> bool {
    GpuLimits::of(device).light_shaft_pass()
}

/// The light shafts' own pass (see `shafts.wgsl`).
pub(super) const SHAFTS: &str = include_str!("../shafts.wgsl");

/// The light shafts' pass for blocks of `scale` x `scale` pixels, reading a
/// depth of `samples` per pixel: the mesh prelude, then the pass.
pub(super) fn compose_shaft_pass(scale: u32, samples: u32) -> String {
    let pass = SHAFTS.replacen(
        "const SHAFT_SCALE: i32 = 2;",
        &format!("const SHAFT_SCALE: i32 = {scale};"),
        1,
    );
    let pass = if samples > 1 {
        pass
    } else {
        pass.replacen(
            "var shaft_depth: texture_depth_multisampled_2d;",
            "var shaft_depth: texture_depth_2d;",
            1,
        )
    };
    format!("{MESH_PRELUDE}\n{pass}")
}

/// A material shader `source` with the parts this device has no slot for
/// replaced by what reads nothing.
pub(super) fn with_device_parts(source: String, features: Features) -> String {
    let source = with_reflection_spread(source, features.spread);
    let source = if height_in_material(game_part(&source), features) {
        with_terrain_height_in_material(source)
    } else {
        with_terrain_height(source, features.height)
    };
    let source = with_light_shafts(source, features.shafts && features.shaft_read);
    with_tent_filters(source, features.tents)
}

/// The game's code in a composed material shader: between
/// [`MATERIAL_USER_MARKER`] and the engine's entry points (nothing in other
/// shaders).
fn game_part(source: &str) -> &str {
    let Some((_, after)) = source.split_once(MATERIAL_USER_MARKER) else {
        return "";
    };
    after.split_once(ENGINE_ENTRY_POINTS).map_or(after, |(user, _)| user)
}

/// Where the engine's entry points start in a composed material shader.
const ENGINE_ENTRY_POINTS: &str = "\n// ---- the engine's entry points ----\n";

/// Whether a game's material code `user` reads the terrain height map
/// (`ponko_terrain_height`, `ponko_terrain_height_covers`,
/// `ponko_terrain_normal`).
pub(super) fn reads_terrain_height(user: &str) -> bool {
    crate::render::shader_diagnostics::contract_tokens(user)
        .iter()
        .any(|t| t.0.starts_with("ponko_terrain_height") || t.0 == "ponko_terrain_normal")
}

/// Whether a game's material code `user` reads the terrain height map in its
/// first texture array's slot (`custom_array0`, group 1, binding 8) on a
/// device with `features`: where the frame group has no slot for the map
/// (see `GpuLimits::terrain_height`), the code reads it, and doesn't read
/// `custom_array0` itself. The engine never reads that slot, so it is the
/// one a material gives up; the layouts then count as many textures as
/// the material's usual ones. A shader that reads `custom_array0` keeps
/// the fallback (no ground), as on such a device before.
pub(super) fn height_in_material(user: &str, features: Features) -> bool {
    !features.height
        && reads_terrain_height(user)
        && !crate::render::shader_diagnostics::contract_tokens(user)
            .iter()
            .any(|t| t.0 == "custom_array0")
}

/// The terrain height map's binding as the frame group has it (`mesh.wgsl`).
const HEIGHT_FRAME_BINDING: &str = "@group(0) @binding(11) var ponko_terrain_height_texture: texture_2d<f32>;";
/// The first texture array's declaration (`mesh.wgsl`).
const FIRST_ARRAY_BINDING: &str = "@group(1) @binding(8) var custom_array0: texture_2d_array<f32>;";

/// A material shader `source` that reads the terrain height map in its first
/// texture array's slot (see [`height_in_material`]): the map is declared
/// there, and `custom_array0` isn't. The lines don't move.
pub(super) fn with_terrain_height_in_material(source: String) -> String {
    debug_assert!(source.contains(HEIGHT_FRAME_BINDING) && source.contains(FIRST_ARRAY_BINDING));
    source.replacen(FIRST_ARRAY_BINDING, "", 1).replacen(
        HEIGHT_FRAME_BINDING,
        "@group(1) @binding(8) var ponko_terrain_height_texture: texture_2d<f32>;",
        1,
    )
}

/// Whether `device` has a texture slot for the reflections' spread image
/// in the opaque pass.
pub(crate) fn supports_reflection_spread(device: &wgpu::Device) -> bool {
    GpuLimits::of(device).reflection_spread()
}

/// Whether `device` has a texture slot to spare for projected decals.
/// Native devices ask for more than the default when the adapter has it;
/// WebGL2 doesn't, and skips decals.
#[doc(hidden)]
pub fn supports_decals(device: &wgpu::Device) -> bool {
    GpuLimits::of(device).decals()
}

/// Global illumination's probes in the mesh shader (see `gi.rs`), or the
/// stand-in where the GPU can't have them.
pub(super) const GI: &str = include_str!("../gi.wgsl");

pub(super) const NO_GI: &str = include_str!("../gi_off.wgsl");

/// Baked lighting in the mesh shader (see `three::bake`), read from the
/// material's third texture array slot, or the stand-in for a game shader
/// that uses that slot itself.
pub(super) const BAKED: &str = include_str!("../baked.wgsl");

pub(super) const NO_BAKED: &str = include_str!("../baked_off.wgsl");

/// Whether a game's material code `user` reads its own third texture array
/// (which then can't carry the baked lighting).
pub(super) fn uses_third_array(user: &str) -> bool {
    crate::render::shader_diagnostics::contract_tokens(user)
        .iter()
        .any(|t| t.0 == "custom_array2")
}

/// Global illumination's probe update pass (see `gi.rs`).
pub(super) const GI_UPDATE: &str = include_str!("../gi_update.wgsl");

/// The probe update shader: the mesh prelude (the frame, the sky's light)
/// and the update.
pub(in crate::render) fn gi_update_source() -> String {
    format!("{MESH_PRELUDE}\n{GI_UPDATE}")
}

/// Whether `device` can draw global illumination: compute shaders, and a
/// texture slot past the decals' for the probes (the 18th).
#[doc(hidden)]
pub fn supports_gi(device: &wgpu::Device) -> bool {
    GpuLimits::of(device).gi()
}

pub(super) const EFFECT_PRELUDE: &str = include_str!("../effect.wgsl");

pub(super) const EFFECT_MAIN: &str = include_str!("../effect_main.wgsl");

pub(super) const COMPUTE_PRELUDE: &str = include_str!("../compute.wgsl");

pub(super) const COMPUTE_MAIN: &str = include_str!("../compute_main.wgsl");

/// A texture compute pass's entry points where the GPU has no compute
/// shaders (see `compute_fragment.rs`).
pub(super) const COMPUTE_FRAGMENT_MAIN: &str = include_str!("../compute_fragment_main.wgsl");

/// Whether WGSL `source` defines a function called `name`.
pub(super) fn defines(source: &str, name: &str) -> bool {
    crate::render::shader_diagnostics::contract_tokens(source)
        .windows(3)
        .any(|t| t[0].0 == "fn" && t[1].0 == name && t[2].0 == "(")
}

/// Whether a shader's code can make a surface smoother than its material
/// says. A line that ends in `// rough while dry` promises that it only does
/// so in the rain, which turns the reflections on by itself (see
/// `Renderer3D::anything_glossy`): the engine's grass and terrain.
fn sets_roughness(user: &str) -> bool {
    user.lines().any(|line| {
        let (code, comment) = line.split_once("//").unwrap_or((line, ""));
        code.contains("roughness") && comment.trim() != "rough while dry"
    })
}

/// Whether a shader reads the scene behind it.
pub(super) fn reads_scene(user: &str) -> bool {
    ["scene_color", "scene_position", "scene_distance"]
        .iter()
        .any(|f| user.contains(f))
}

/// A whole material shader: the engine's prelude, the game's code (with
/// pass-through `vertex` and `surface` functions when it has none) and the
/// engine's entry points.
#[doc(hidden)]
pub fn compose_shader(user: &str) -> String {
    compose_material(&super::vertex_motion::with_past(user), true, true)
}

/// [`compose_shader`] for a device with (`decals`) or without a texture
/// slot for projected decals (and none for global illumination either).
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn compose_shader_with(user: &str, decals: bool) -> String {
    compose_material(&super::vertex_motion::with_past(user), decals, decals)
}

/// [`compose_shader`] for a device with or without the texture slots for
/// projected decals and global illumination, with the game's code `user` as
/// it is (see [`super::vertex_motion::with_past`] for the code it draws with).
pub(super) fn compose_material(user: &str, decals: bool, gi: bool) -> String {
    let decal_code = if decals { DECALS } else { NO_DECALS };
    let gi_code = if gi { GI } else { NO_GI };
    let baked_code = if uses_third_array(user) { NO_BAKED } else { BAKED };
    let mut source = String::with_capacity(
        MESH_PRELUDE.len() + decal_code.len() + gi_code.len() + baked_code.len() + user.len() + MESH_MAIN.len() + 200,
    );
    let layered = user == crate::three::LAYERED_SHADER || user == crate::three::gpu_material::LAYERED_MULTI_UV_SHADER;
    let multi_uv = user == crate::three::gpu_material::MULTI_UV_SHADER
        || user == crate::three::gpu_material::LAYERED_MULTI_UV_SHADER;
    let prelude = if layered {
        std::borrow::Cow::Owned(MESH_PRELUDE.replacen(LAYERS_OFF, LAYERS_ON, 1))
    } else {
        std::borrow::Cow::Borrowed(MESH_PRELUDE)
    };
    if multi_uv {
        let (head, tail) = prelude.split_once("// MULTI_UV_IMPLEMENTATION").unwrap_or_default();
        let (_, tail) = tail.split_once("// END_MULTI_UV_IMPLEMENTATION").unwrap_or_default();
        source.push_str(&head.replace(
            "// EXTRA_UV_UNIFORM",
            "uv_additional: array<vec4<f32>, 6>, uv_indices: vec4<u32>,",
        ));
        source.push_str(include_str!("../material_uv.wgsl"));
        source.push_str(tail);
    } else {
        source.push_str(&prelude);
    }
    source.push_str("@group(3) @binding(0) var<storage, read> items: array<vec4<f32>>;\n@group(3) @binding(1) var<storage, read> static_indices: array<u32>;\n");
    source.push_str(super::vertex_motion::ITEM_HELPER);
    source.push_str(decal_code);
    source.push_str(gi_code);
    source.push_str(baked_code);
    let inputs = MaterialInputMode::of(user);
    source.push_str(inputs.uniforms());
    source.push_str(inputs.textures());
    source.push_str(MATERIAL_USER_MARKER);
    source.push_str(user);
    source.push_str(ENGINE_ENTRY_POINTS);
    if !defines(user, "vertex") {
        source.push_str("fn vertex(v: Vertex) -> Vertex { return v; }\n");
    }
    if !defines(user, "surface") {
        source.push_str("fn surface(s: Surface) -> Surface { return s; }\n");
    }
    if !defines(user, "ponko_drawn_position") {
        source.push_str("fn ponko_drawn_position(v: Vertex) -> vec3<f32> { return v.position; }\n");
    }
    source.push_str(&MESH_MAIN.replace("// STATIC_INSTANCE_HELPER", include_str!("instance_vertex.wgsl")));
    if reads_instance_custom(user) {
        source = with_instance_custom(source);
    }
    if layered {
        source = with_layer_direction(source);
    }
    crate::render::with_image_names(source)
}

/// The material shader a device with or without instance storage draws
/// with: the game's code `user` reading the last frame where the motion
/// pass asks it to (see `vertex_motion.rs`).
#[doc(hidden)]
pub fn compose_shader_storage(user: &str, decals: bool, gi: bool, storage: bool) -> String {
    compose_storage(&super::vertex_motion::with_past(user), decals, gi, storage)
}

/// [`compose_shader_storage`] with the game's code as it is.
fn compose_storage(user: &str, decals: bool, gi: bool, storage: bool) -> String {
    let source = compose_material(user, decals, gi);
    if storage {
        source
    } else {
        source.replace(include_str!("instance_vertex.wgsl"), NO_STATIC_INSTANCE)
    }
}

/// A whole screen effect shader from the game's part: the mesh prelude
/// (bindings and helpers), `Pixel`, the game's `effect`, the entry points.
#[doc(hidden)]
pub fn compose_effect(user: &str) -> String {
    let mut source =
        String::with_capacity(MESH_PRELUDE.len() + EFFECT_PRELUDE.len() + user.len() + EFFECT_MAIN.len() + 100);
    source.push_str(MESH_PRELUDE);
    source.push_str(EFFECT_PRELUDE);
    source.push_str("\n// ---- the game's effect ----\n");
    source.push_str(user);
    source.push_str("\n// ---- the engine's entry points ----\n");
    source.push_str(EFFECT_MAIN);
    crate::render::with_image_names(source)
}

/// A whole compute pass shader from the game's part: the mesh prelude
/// (bindings and helpers), `Cell`, the game's `compute`, the entry point.
#[doc(hidden)]
pub fn compose_compute(user: &str) -> String {
    let mut source =
        String::with_capacity(MESH_PRELUDE.len() + COMPUTE_PRELUDE.len() + user.len() + COMPUTE_MAIN.len() + 100);
    source.push_str(MESH_PRELUDE);
    if defines(user, "update") {
        source.push_str("@group(3) @binding(0) var<storage, read_write> items: array<vec4<f32>>;\n");
    } else {
        source.push_str(COMPUTE_PRELUDE);
    }
    source.push_str("\n// ---- the game's compute pass ----\n");
    source.push_str(user);
    source.push_str("\n// ---- the engine's entry point ----\n");
    if defines(user, "update") {
        source.push_str("@compute @workgroup_size(64) fn cs_compute(@builtin(global_invocation_id) id: vec3<u32>) { if id.x < arrayLength(&items) { update(id.x); } }");
    } else {
        source.push_str(COMPUTE_MAIN);
    }
    source
}

/// A whole texture compute pass shader as a fragment shader (GPUs without
/// compute shaders, see `compute_fragment.rs`): the same prelude and game
/// code as [`compose_compute`], with fragment entry points.
pub(crate) fn compose_compute_fragment(user: &str) -> String {
    let mut source = String::with_capacity(
        MESH_PRELUDE.len() + COMPUTE_PRELUDE.len() + user.len() + COMPUTE_FRAGMENT_MAIN.len() + 100,
    );
    source.push_str(MESH_PRELUDE);
    source.push_str(COMPUTE_PRELUDE);
    source.push_str("\n// ---- the game's compute pass ----\n");
    source.push_str(user);
    source.push_str("\n// ---- the engine's entry points ----\n");
    source.push_str(COMPUTE_FRAGMENT_MAIN);
    source
}

/// Checks a composed shader, with an error message that points at the
/// line, as WGSL compilers print them.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn check_shader(name: &str, source: &str) -> Result<(), String> {
    use wgpu::naga;
    let module = naga::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string_with_path(source, name))?;
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .map_err(|e| e.emit_to_string_with_path(source, name))?;
    Ok(())
}

/// The variant the engine checks every material shader against first:
/// every optional part on.
#[doc(hidden)]
pub const FULL_MATERIAL_VARIANT: &str = "material shader with decals, global illumination and instance storage";

#[doc(hidden)]
pub const EFFECT_VARIANT: &str = "screen effect";

#[doc(hidden)]
pub const COMPUTE_VARIANT: &str = "compute pass";

/// The material shader variant this device compiles.
pub(super) fn material_variant(decals: bool, gi: bool, storage: bool) -> String {
    let on = |b: bool| if b { "on" } else { "off" };
    format!(
        "material shader on this GPU: decals {}, global illumination {}, instance storage {}",
        on(decals),
        on(gi),
        on(storage)
    )
}

/// A material shader's pipelines: depth prepass, opaque, transparent and
/// shadow, each for one-sided and double-sided surfaces.
/// `variant`'s index in [`ShaderVariant::ALL`].
fn variant_index(variant: ShaderVariant) -> usize {
    ShaderVariant::ALL.iter().position(|&v| v == variant).unwrap_or(0)
}

/// Builds `todo`'s variants (not counted as misses) until `deadline`:
/// on up to eight threads where there are threads (drivers compile
/// pipelines in parallel), else one after another. Each thread checks the
/// deadline before taking the next, so one may run past it by a build.
fn build_variants(todo: &[(&ShaderPipelines, ShaderVariant)], deadline: Option<crate::perf::Instant>) {
    let due = || deadline.is_some_and(|d| crate::perf::Instant::now() >= d);
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let threads = std::thread::available_parallelism()
            .map_or(1, std::num::NonZero::get)
            .clamp(1, 8)
            .min(todo.len());
        if threads > 1 {
            let next = AtomicUsize::new(0);
            std::thread::scope(|scope| {
                for _ in 0..threads {
                    scope.spawn(|| {
                        while !due() {
                            let Some(&(set, variant)) = todo.get(next.fetch_add(1, Ordering::Relaxed)) else {
                                break;
                            };
                            set.lookup(variant, false);
                        }
                    });
                }
            });
            return;
        }
    }
    for &(set, variant) in todo {
        if due() {
            break;
        }
        set.lookup(variant, false);
    }
}

/// The pipeline of a compute pass.
pub(super) fn build_compute(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    name: &str,
    source: &str,
) -> wgpu::ComputePipeline {
    let module = crate::render::shader_code::ShaderCode::new(device, Some(name), source.to_owned());
    device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(name),
        layout: Some(layout),
        module: &module,
        entry_point: Some("cs_compute"),
        compilation_options: Default::default(),
        cache: None,
    })
}

/// The pipeline of a screen effect: a full-screen triangle into the HDR
/// frame, with the material pipelines' bindings.
pub(super) fn build_effect(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    name: &str,
    source: &str,
) -> (crate::render::shader_code::ShaderCode, wgpu::RenderPipeline) {
    let module = crate::render::shader_code::ShaderCode::new(device, Some(name), source.to_owned());
    let pipeline = effect_pipeline(device, layout, name, &module, "vs_effect", "fs_effect");
    (module, pipeline)
}

/// A full-screen pipeline of an effect shader's entry points, writing `HDR_FORMAT`.
pub(super) fn effect_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    name: &str,
    module: &crate::render::shader_code::ShaderCode,
    vertex: &str,
    fragment: &str,
) -> wgpu::RenderPipeline {
    device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(name),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(vertex),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &[Some(HDR_FORMAT.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// `source` is ready for the targets: through [`for_samples`].
#[allow(clippy::too_many_arguments)]
pub(super) fn build_pipelines(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shadow_layout: &wgpu::PipelineLayout,
    name: &str,
    source: &str,
    samples: u32,
    depth: wgpu::TextureFormat,
    counters: &Arc<pipeline_cache::Counters>,
    past: VertexPast,
    cache: Option<wgpu::PipelineCache>,
) -> ShaderPipelines {
    let module = crate::render::shader_code::ShaderCode::new(device, Some(name), source.to_owned());
    let builder = SideBuilder {
        device: device.clone(),
        module,
        layout: layout.clone(),
        shadow_layout: shadow_layout.clone(),
        samples,
        depth,
        past,
        crowd: false,
        custom: source.contains("fn vs_main_custom("),
        cache,
        off_frame: None,
        name: name.into(),
    };
    ShaderPipelines {
        sides: Sides::ALL.map(|sides| builder.timed_build(ShaderVariant::new(sides, Instancing::Plain), counters)),
        fade: Default::default(),
        shared: Default::default(),
        custom: Default::default(),
        mirrored: Default::default(),
        view_model_cutout: Default::default(),
        prepass_normals: Default::default(),
        in_front: Default::default(),
        drawn: Default::default(),
        asked: Default::default(),
        undithered: Default::default(),
        builder,
        counters: counters.clone(),
        in_use: false,
        reads_scene: false,
        sets_roughness: false,
        inputs: MaterialInputMode::Legacy,
        height_slot: false,
        moves_vertices: false,
    }
}

/// What it takes to build a material shader's pipelines, kept to build the
/// crossfade variants when a frame first needs them.
#[derive(Clone)]
#[doc(hidden)]
pub struct SideBuilder {
    #[doc(hidden)]
    pub device: wgpu::Device,
    #[doc(hidden)]
    pub module: crate::render::shader_code::ShaderCode,
    #[doc(hidden)]
    pub layout: wgpu::PipelineLayout,
    pub(super) shadow_layout: wgpu::PipelineLayout,
    #[doc(hidden)]
    pub samples: u32,
    /// The scene depth's format (shadow maps keep plain depth).
    #[doc(hidden)]
    pub depth: wgpu::TextureFormat,
    /// What its `vertex` reads of the last frame: with anything, each set
    /// also has a still motion pipeline ([`Pipelines::velocity_still`]).
    #[doc(hidden)]
    pub past: VertexPast,
    /// A crowd's set (see `crowds.rs`): a third vertex buffer brings each
    /// corner's joints and weights, the instance buffer is a zero-stride
    /// marker, and the motion vectors come from `vs_velocity_still` (the
    /// crowd's records as of the last frame), with no still variant.
    #[doc(hidden)]
    pub crowd: bool,
    /// Whether the module has the vertex entry points of instances with
    /// custom values (its game code reads them, see
    /// [`reads_instance_custom`]): only then is [`Instancing::Custom`]
    /// built as its own variant.
    #[doc(hidden)]
    pub custom: bool,
    /// The driver's pipeline cache, where the backend has one (see
    /// `Renderer3D::open_pipeline_cache`).
    #[doc(hidden)]
    pub cache: Option<wgpu::PipelineCache>,
    /// Set while it builds off the frame (see `shaders/parts.rs`): its
    /// pipelines are then built on the calling thread, never on the frame
    /// pool, whose threads the frames need meanwhile.
    pub(super) off_frame: Option<Arc<OffFrame>>,
    /// The shader's name, for who asks what a frame built.
    #[doc(hidden)]
    pub name: Arc<str>,
}

impl SideBuilder {
    /// Whether it builds off the frame now.
    fn off_frame(&self) -> bool {
        self.off_frame.as_ref().is_some_and(|o| o.active()) || ahead::on_ahead_thread()
    }

    /// The vertex buffers `variant` draws from: the mesh's vertices, the
    /// instance records (zero-stride for a shared record and a crowd's
    /// marker), and a crowd's corners' joints and weights, or each
    /// instance's custom value ([`Instancing::Custom`]).
    fn buffers(&self, variant: ShaderVariant) -> Vec<Option<wgpu::VertexBufferLayout<'static>>> {
        let shared = variant.instancing.shared() || self.crowd;
        let mut buffers = vec![
            Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &VERTEX_ATTRIBUTES,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: if shared { 0 } else { size_of::<Instance3D>() as u64 },
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &INSTANCE_ATTRIBUTES,
            }),
        ];
        if self.crowd {
            buffers.push(Some(super::crowds::INFLUENCE_LAYOUT));
        } else if self.custom(variant) {
            buffers.push(Some(CUSTOM_LAYOUT));
        }
        buffers
    }

    /// Whether `variant` draws instances' custom values from a buffer of
    /// their own: its instancing says so and the module has the entry
    /// points for it (its game code reads them). Without, such a variant
    /// is built as a plain one.
    fn custom(&self, variant: ShaderVariant) -> bool {
        variant.instancing.custom() && self.custom && !self.crowd
    }

    /// `entry`, a vertex entry point of the plain variants, as `variant`
    /// has it: the `_custom` one where it draws custom values.
    fn vertex_entry(&self, entry: &'static str, variant: ShaderVariant) -> &'static str {
        if !self.custom(variant) {
            return entry;
        }
        match entry {
            "vs_main" => "vs_main_custom",
            "vs_shadow" => "vs_shadow_custom",
            "vs_velocity_still" => "vs_velocity_still_custom",
            other => other,
        }
    }

    /// The pipeline of `role` in `variant` with a material's stencil state
    /// (see `stencil.rs`): the same as [`SideBuilder::build`]'s but for
    /// the stencil. Only the color roles have one (`None` for the others).
    pub(super) fn build_stencil(
        &self,
        variant: ShaderVariant,
        role: PipelineRole,
        stencil: wgpu::StencilState,
    ) -> Option<wgpu::RenderPipeline> {
        let (write, compare) = match role {
            PipelineRole::Opaque | PipelineRole::OpaqueCoverage => (false, wgpu::CompareFunction::Equal),
            PipelineRole::OpaqueSolid => (true, super::SCENE_DEPTH_NEARER),
            PipelineRole::Transparent => (false, super::SCENE_DEPTH_NEARER),
            _ => return None,
        };
        if role == PipelineRole::OpaqueCoverage && self.samples <= 1 {
            return None;
        }
        let buffers = self.buffers(variant);
        let buffers = &buffers[..];
        let blend = (role == PipelineRole::Transparent).then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let targets = [Some(wgpu::ColorTargetState {
            format: HDR_FORMAT,
            blend,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        Some(self.device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("3d stencil material"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.module,
                entry_point: Some(self.vertex_entry(role.vertex_entry(), variant)),
                compilation_options: Default::default(),
                buffers,
            },
            primitive: variant.primitive(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: self.depth,
                depth_write_enabled: Some(write),
                depth_compare: Some(compare),
                stencil,
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: self.samples,
                alpha_to_coverage_enabled: role == PipelineRole::OpaqueCoverage,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: role.fragment_entry(variant.instancing),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: self.cache.as_ref(),
        }))
    }

    /// [`PipelineRole::Transparent`]'s pipeline in `variant` for a material
    /// that shows through what is before it: drawn everywhere (`always`),
    /// or only what is hidden, at the material's share of its strength.
    pub(super) fn build_in_front(&self, variant: ShaderVariant, always: bool) -> wgpu::RenderPipeline {
        let role = PipelineRole::Transparent;
        let (compare, fragment) = match (always, variant.instancing.fades()) {
            (true, _) => (wgpu::CompareFunction::Always, role.fragment_entry(variant.instancing)),
            (false, false) => (super::SCENE_DEPTH_HIDDEN, Some("ponko_fs_covered")),
            (false, true) => (super::SCENE_DEPTH_HIDDEN, Some("ponko_fs_covered_fade")),
        };
        let buffers = self.buffers(variant);
        let targets = [Some(wgpu::ColorTargetState {
            format: HDR_FORMAT,
            blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        self.device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("3d material shown through"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.module,
                entry_point: Some(self.vertex_entry(role.vertex_entry(), variant)),
                compilation_options: Default::default(),
                buffers: &buffers,
            },
            primitive: variant.primitive(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: self.depth,
                depth_write_enabled: Some(false),
                depth_compare: Some(compare),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: self.samples,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: fragment,
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: self.cache.as_ref(),
        })
    }

    /// The view model's pipeline for cut-out held items in `variant`:
    /// drawn after the world with no prepass of their own, so they write
    /// their own depth (nearer, like [`PipelineRole::OpaqueSolid`]) minus
    /// the pixels their alpha cuts away: with multisampling through alpha
    /// to coverage (`fs_main_coverage`), else by discarding them
    /// (`fs_main_cutout`). `stencil`: a stencil material's state (the
    /// default for none).
    pub(super) fn build_view_model_cutout(
        &self,
        variant: ShaderVariant,
        stencil: wgpu::StencilState,
    ) -> wgpu::RenderPipeline {
        let coverage = self.samples > 1;
        let fade = variant.instancing.fades();
        let fragment = match (coverage, fade) {
            (true, _) => PipelineRole::OpaqueCoverage.fragment_entry(variant.instancing),
            (false, false) => Some("fs_main_cutout"),
            (false, true) => Some("fs_main_cutout_fade"),
        };
        let buffers = self.buffers(variant);
        let buffers = &buffers[..];
        let targets = [Some(wgpu::ColorTargetState {
            format: HDR_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        self.device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("3d view model cut-out"),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.module,
                entry_point: Some(self.vertex_entry(PipelineRole::OpaqueSolid.vertex_entry(), variant)),
                compilation_options: Default::default(),
                buffers,
            },
            primitive: variant.primitive(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: self.depth,
                depth_write_enabled: Some(true),
                depth_compare: Some(super::SCENE_DEPTH_NEARER),
                stencil,
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: self.samples,
                alpha_to_coverage_enabled: coverage,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: fragment,
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: self.cache.as_ref(),
        })
    }

    /// The depth prepass of `variant` with the reflections' normals (see
    /// `fs_normals` in `mesh_main.wgsl`), for solid or `cutout` surfaces:
    /// the prepass's pipeline with a color target more, so the prepass writes each
    /// pixel's normal and roughness as it draws it, and no surface is drawn
    /// again for them. With multisampling the normals are the second
    /// target, after the coverage target cut-outs need (written by none);
    /// without, the only one. Nearer or equal: of surfaces at the same
    /// depth the last drawn leaves its normal, as the opaque pass (equal
    /// depths) leaves its color. A crowd's set writes no normal there.
    pub(super) fn build_prepass_normals(&self, variant: ShaderVariant, cutout: bool) -> wgpu::RenderPipeline {
        let fade = variant.instancing.fades();
        let msaa = self.samples > 1;
        let buffers = self.buffers(variant);
        let buffers = &buffers[..];
        let normals = Some(wgpu::ColorTargetState {
            format: crate::render::ssr::NORMALS_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        });
        let coverage = Some(wgpu::ColorTargetState {
            format: HDR_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::empty(),
        });
        let targets_ms = [coverage, normals.clone()];
        let targets_one = [normals];
        let targets: &[Option<wgpu::ColorTargetState>] = if msaa { &targets_ms } else { &targets_one };
        let pick = |plain: &'static str, faded: &'static str| if fade { faded } else { plain };
        let (solid, cut) = match (self.crowd, msaa) {
            (false, false) => (
                pick("fs_normals", "fs_normals_fade"),
                pick("fs_depth_normals", "fs_depth_normals_fade"),
            ),
            (false, true) => (
                pick("fs_normals_ms", "fs_normals_ms_fade"),
                pick("fs_depth_coverage_normals", "fs_depth_coverage_normals_fade"),
            ),
            (true, false) => (
                pick("fs_no_normal", "fs_no_normal_fade"),
                pick("fs_depth_no_normal", "fs_depth_no_normal_fade"),
            ),
            (true, true) => (
                pick("fs_no_normal_ms", "fs_no_normal_ms_fade"),
                pick("fs_depth_coverage_no_normal", "fs_depth_coverage_no_normal_fade"),
            ),
        };
        self.device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(if cutout {
                "3d depth prepass with normals, cut-out"
            } else {
                "3d depth prepass with normals"
            }),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: &self.module,
                entry_point: Some(self.vertex_entry(PipelineRole::Prepass.vertex_entry(), variant)),
                compilation_options: Default::default(),
                buffers,
            },
            primitive: variant.primitive(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: self.depth,
                depth_write_enabled: Some(true),
                depth_compare: Some(super::SCENE_DEPTH_NEARER_OR_EQUAL),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: self.samples,
                // Cut-outs with multisampling: alpha to coverage, as
                // `PipelineRole::PrepassCoverage`.
                alpha_to_coverage_enabled: cutout && msaa,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.module,
                entry_point: Some(if cutout { cut } else { solid }),
                compilation_options: Default::default(),
                targets,
            }),
            multiview_mask: None,
            cache: self.cache.as_ref(),
        })
    }

    /// [`SideBuilder::build`], timed into `counters`.
    pub(super) fn timed_build(&self, variant: ShaderVariant, counters: &pipeline_cache::Counters) -> Pipelines {
        crate::profile_scope!("render/pipeline_build");
        let start = crate::perf::Instant::now();
        let pipelines = shader_code::apart(|| self.build(variant));
        counters.built(start.elapsed());
        crate::render::pipeline_stats::shader_built(&self.name);
        pipelines
    }

    /// The pipeline set of `variant`: its sides pick the culling, its
    /// instancing the instance buffer's stride and (crossfading) the
    /// dithering fragment entry points; each role's entry points come from
    /// [`PipelineRole`].
    #[doc(hidden)]
    pub fn build(&self, variant: ShaderVariant) -> Pipelines {
        let culled = variant.primitive();
        // Both faces cast shadows; `front_facing` still tells them apart.
        let unculled = wgpu::PrimitiveState {
            cull_mode: None,
            ..culled
        };
        let shared = variant.instancing.shared() || self.crowd;
        let vs = |role: PipelineRole| self.vertex_entry(role.vertex_entry(), variant);
        let fs = |role: PipelineRole| role.fragment_entry(variant.instancing);
        let (device, module, layout, shadow_layout, samples) = (
            &self.device,
            &self.module,
            &self.layout,
            &self.shadow_layout,
            self.samples,
        );
        let buffers = self.buffers(variant);
        let buffers = &buffers[..];
        let depth_format = self.depth;
        let depth = |write, compare, bias| {
            Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: Some(write),
                depth_compare: Some(compare),
                stencil: Default::default(),
                bias,
            })
        };
        let msaa = wgpu::MultisampleState {
            count: samples,
            ..Default::default()
        };
        let color = |blend| {
            [Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })]
        };
        let opaque_target = color(None);
        let transparent_target = color(Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING));
        let pipeline = |label: &str,
                        layout: &wgpu::PipelineLayout,
                        vertex: &str,
                        fragment: Option<&str>,
                        primitive: wgpu::PrimitiveState,
                        depth_stencil,
                        multisample,
                        targets: &[Option<wgpu::ColorTargetState>]| {
            device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive,
                depth_stencil,
                multisample,
                fragment: fragment.map(|fragment| wgpu::FragmentState {
                    module,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets,
                }),
                multiview_mask: None,
                cache: self.cache.as_ref(),
            })
        };
        // Moved models: only the motion, wherever the opaque pass drew them.
        let moved_buffers = [
            buffers[0].clone(),
            Some(wgpu::VertexBufferLayout {
                array_stride: if shared { 0 } else { size_of::<MovedInstance>() as u64 },
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &MOVED_ATTRIBUTES,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &PREVIOUS_POSITION_ATTRIBUTES,
            }),
        ];
        let velocity_target = [Some(wgpu::ColorTargetState {
            format: super::taa::VELOCITY_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let velocity = || {
            if self.crowd {
                pipeline(
                    "3d crowd motion vectors",
                    layout,
                    "vs_velocity_still",
                    fs(PipelineRole::Velocity),
                    culled,
                    depth(false, wgpu::CompareFunction::Equal, Default::default()),
                    msaa,
                    &velocity_target,
                )
            } else {
                device.cached_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("3d motion vectors"),
                    layout: Some(layout),
                    vertex: wgpu::VertexState {
                        module,
                        entry_point: Some(vs(PipelineRole::Velocity)),
                        compilation_options: Default::default(),
                        buffers: &moved_buffers,
                    },
                    primitive: culled,
                    depth_stencil: depth(false, wgpu::CompareFunction::Equal, Default::default()),
                    multisample: msaa,
                    fragment: Some(wgpu::FragmentState {
                        module,
                        entry_point: fs(PipelineRole::Velocity),
                        compilation_options: Default::default(),
                        targets: &velocity_target,
                    }),
                    multiview_mask: None,
                    cache: self.cache.as_ref(),
                })
            }
        };
        let shadow_bias = wgpu::DepthBiasState {
            constant: 2,
            slope_scale: 2.0,
            clamp: 0.0,
        };
        // Solid surfaces write depth with no fragment shader at all, so the
        // GPU can reject hidden ones early; cut-out ones run it for the alpha.
        let prepass = |role: PipelineRole| {
            pipeline(
                "3d depth prepass",
                layout,
                vs(role),
                fs(role),
                culled,
                depth(true, super::SCENE_DEPTH_NEARER, Default::default()),
                msaa,
                &[],
            )
        };
        // Both faces cast: thin things (leaves, planes) too. The stored depth
        // is pushed back a little, against shadow acne.
        let shadow = |role: PipelineRole| {
            pipeline(
                "3d shadow",
                shadow_layout,
                vs(role),
                fs(role),
                unculled,
                Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: shadow_bias,
                }),
                wgpu::MultisampleState::default(),
                &[],
            )
        };
        let coverage_msaa = wgpu::MultisampleState {
            alpha_to_coverage_enabled: true,
            ..msaa
        };
        let unwritten = [Some(wgpu::ColorTargetState {
            format: HDR_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::empty(),
        })];
        let prepass_coverage = || {
            pipeline(
                "3d depth prepass coverage",
                layout,
                vs(PipelineRole::PrepassCoverage),
                fs(PipelineRole::PrepassCoverage),
                culled,
                depth(true, super::SCENE_DEPTH_NEARER, Default::default()),
                coverage_msaa,
                &unwritten,
            )
        };
        let opaque_coverage = || {
            pipeline(
                "3d opaque coverage",
                layout,
                vs(PipelineRole::OpaqueCoverage),
                fs(PipelineRole::OpaqueCoverage),
                culled,
                depth(false, wgpu::CompareFunction::Equal, Default::default()),
                coverage_msaa,
                &opaque_target,
            )
        };
        // Only the fragments the prepass found nearest: each pixel is lit once.
        let opaque = || {
            pipeline(
                "3d opaque",
                layout,
                vs(PipelineRole::Opaque),
                fs(PipelineRole::Opaque),
                culled,
                depth(false, wgpu::CompareFunction::Equal, Default::default()),
                msaa,
                &opaque_target,
            )
        };
        let opaque_solid = || {
            pipeline(
                "3d opaque solid",
                layout,
                vs(PipelineRole::OpaqueSolid),
                fs(PipelineRole::OpaqueSolid),
                culled,
                depth(true, super::SCENE_DEPTH_NEARER, Default::default()),
                msaa,
                &opaque_target,
            )
        };
        // Over the opaque frame, without hiding what's behind it.
        let transparent = || {
            pipeline(
                "3d transparent",
                layout,
                vs(PipelineRole::Transparent),
                fs(PipelineRole::Transparent),
                culled,
                depth(false, super::SCENE_DEPTH_NEARER, Default::default()),
                msaa,
                &transparent_target,
            )
        };
        // Models that hold still but whose `vertex` moves them: drawn
        // from the frame's own instances, `vertex` run as of this frame
        // and the last (see `vertex_motion.rs`).
        let velocity_still = || {
            pipeline(
                "3d still motion vectors",
                layout,
                self.vertex_entry("vs_velocity_still", variant),
                fs(PipelineRole::Velocity),
                culled,
                depth(false, wgpu::CompareFunction::Equal, Default::default()),
                msaa,
                &velocity_target,
            )
        };
        let (prepass_plain, prepass_cutout) = (
            || prepass(PipelineRole::Prepass),
            || prepass(PipelineRole::PrepassCutout),
        );
        let (shadow_plain, shadow_cutout) = (|| shadow(PipelineRole::Shadow), || shadow(PipelineRole::ShadowCutout));
        let mut fixed = [
            &prepass_plain as Job,
            &prepass_cutout,
            &opaque,
            &opaque_solid,
            &transparent,
            &shadow_plain,
            &shadow_cutout,
            &velocity,
        ]
        .map(AtOnce::new);
        let mut coverage = (samples > 1).then(|| [&prepass_coverage as Job, &opaque_coverage].map(AtOnce::new));
        // GPU-driven batches (shared instancing) draw path batches, whose
        // records keep the last frame's transform: their still motion draw
        // reads it (see `instance_vertex.wgsl`), whatever `vertex` does.
        let still_moves = self.past.any() || variant.instancing.shared();
        let mut still = (still_moves && !self.crowd).then(|| AtOnce::new(&velocity_still));
        // Off the frame they are built one after another on this thread
        // (`AtOnce::take`): the frame pool's threads are the frames'.
        if !self.off_frame() {
            build_at_once(
                device,
                fixed
                    .iter_mut()
                    .chain(coverage.iter_mut().flatten())
                    .chain(still.as_mut())
                    .collect(),
            );
        }
        let [
            prepass,
            prepass_cutout,
            opaque,
            opaque_solid,
            transparent,
            shadow,
            shadow_cutout,
            velocity,
        ] = fixed.map(AtOnce::take);
        Pipelines {
            coverage: coverage.map(|pair| pair.map(AtOnce::take)),
            prepass,
            prepass_cutout,
            opaque,
            opaque_solid,
            transparent,
            shadow,
            shadow_cutout,
            velocity,
            velocity_still: still.map(AtOnce::take),
        }
    }
}

/// One pipeline to build together with others ([`build_at_once`]).
#[cfg(not(target_arch = "wasm32"))]
type Job<'a> = &'a (dyn Fn() -> wgpu::RenderPipeline + Sync + 'a);
#[cfg(target_arch = "wasm32")]
type Job<'a> = &'a (dyn Fn() -> wgpu::RenderPipeline + 'a);

/// A pipeline's job, and the pipeline once [`build_at_once`] built it.
struct AtOnce<'a> {
    job: Job<'a>,
    built: Option<wgpu::RenderPipeline>,
}

impl<'a> AtOnce<'a> {
    fn new(job: Job<'a>) -> Self {
        Self { job, built: None }
    }

    /// The pipeline: as built at once, or else built now on this thread,
    /// where the caller's error scope sees what the GPU says about it.
    fn take(self) -> wgpu::RenderPipeline {
        self.built.unwrap_or_else(|| (self.job)())
    }
}

/// Builds a set's pipelines at once on the frame pool. Each pipeline's
/// shaders are compiled on the CPU when it is created, and a set has about
/// ten: on Direct3D 12 the built-in shader's three plain sets took 4 s one
/// after the other with FXC (9 s with a release build's optimizing flags)
/// on a 6-core desktop. Built at once they take about half as long with
/// DXC or on Vulkan; FXC gains less, as it mostly compiles one shader at a
/// time. GL and the browser build them on this thread (`AtOnce::take`
/// builds whatever wasn't built here).
///
/// wgpu's error scopes are per thread, so each pipeline is built in its
/// own: one the GPU rejects is dropped and built again by `take` on the
/// calling thread, where the caller's scope (a game shader's check) or the
/// device's handler sees the error as before.
#[cfg(not(target_arch = "wasm32"))]
fn build_at_once(device: &wgpu::Device, mut builds: Vec<&mut AtOnce<'_>>) {
    use rayon::prelude::*;
    if builds.len() < 2 || matches!(device.adapter_info().backend, wgpu::Backend::Gl) {
        return;
    }
    crate::frame_pool::run(|| {
        builds.par_iter_mut().for_each(|build| {
            let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let pipeline = (build.job)();
            if matches!(end_scope(scope, false), Ok(None)) {
                build.built = Some(pipeline);
            }
        });
    });
}

#[cfg(target_arch = "wasm32")]
fn build_at_once(_device: &wgpu::Device, _builds: Vec<&mut AtOnce<'_>>) {}

#[cfg(test)]
mod derivative_tests {
    use super::{MESH_PRELUDE, compose_compute, sets_roughness};

    #[test]
    fn only_code_that_smooths_a_dry_surface_sets_its_roughness() {
        assert!(sets_roughness("s.roughness = 0.1; // a mirror"));
        assert!(!sets_roughness("s.albedo = red; // the roughness stays"));
        // The engine's terrain turns glossy in the rain alone.
        assert!(!sets_roughness(include_str!("../../three/terrain.wgsl")));
    }

    /// The lines of `code` that take a screen derivative, directly or
    /// through an implicit-derivative sample.
    fn implicit_derivatives(code: &str) -> Vec<String> {
        const OPS: [&str; 9] = [
            "dpdx",
            "dpdy",
            "fwidth",
            "dpdxCoarse",
            "dpdxFine",
            "textureSample(",
            "textureSampleBias(",
            "textureSampleCompare(",
            "fwidthFine",
        ];
        code.lines()
            .enumerate()
            .filter(|(_, line)| {
                let code = line.split("//").next().unwrap();
                OPS.iter().any(|op| code.contains(op))
            })
            .map(|(n, line)| format!("{}: {}", n + 1, line.trim()))
            .collect()
    }

    /// Every compute pass and material includes the mesh prelude, and runs
    /// most of it nowhere: in a compute shader nothing calls it, and in a
    /// material without layers the layer code sits behind a `false`
    /// constant. Safari's WebGPU still rejects an implicit derivative in such
    /// code ("requires uniform control flow"), which fails every pipeline of
    /// the module: the whole 3D scene draws black. So the prelude takes none:
    /// derivatives come from the fragment code in `mesh_main.wgsl`.
    #[test]
    fn the_shared_prelude_takes_no_screen_derivatives() {
        let found = implicit_derivatives(MESH_PRELUDE);
        assert!(
            found.is_empty(),
            "take the derivative in mesh_main.wgsl and pass it in (see `ScreenSteps`): {found:#?}"
        );
        // So a compute pass has none either, unless the game's code does.
        let compute = compose_compute("fn compute(c: Cell) -> vec4<f32> { return vec4<f32>(0.0); }");
        assert!(
            implicit_derivatives(&compute).is_empty(),
            "{:#?}",
            implicit_derivatives(&compute)
        );
        // The check sees what Safari rejected.
        let rejected = "fn fill(uv: vec2<f32>) {\n    texel = textureSampleBias(custom_texture0, material_sampler, uv, 0.0);\n    let d = dpdx(uv); // a comment: dpdy\n}\n";
        assert_eq!(implicit_derivatives(rejected).len(), 2);
        assert!(implicit_derivatives("// dpdx in a comment\nlet g = textureSampleGrad(t, s, uv, a, b);\n").is_empty());
    }
}
