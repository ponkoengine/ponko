//! Pipelines built ahead of the frame that first draws with them.
//!
//! A material shader's plain pipelines are built with it. The others (see
//! `variants.rs`), the pipelines that write the reflections' normals, the
//! view model's cut-outs and the stencil materials' own are built when they
//! are first needed, which costs that frame several milliseconds each.
//! [`Ahead`] notes what the loaded content can be drawn with (a level of
//! detail group in the world: every material may crossfade; an instance
//! batch or a mesh with a GPU buffer: its materials draw from it) and builds
//! what is missing on a thread of its own, from the end of the frame the
//! content came with. A frame that needs a pipeline before it is ready:
//!
//! - draws a level-of-detail crossfade without its dither until then
//!   ([`ShaderPipelines::drawable`](super::ShaderPipelines::drawable)),
//! - waits for any other (nothing else draws the same thing), which
//!   `RenderStats::pipelines_built` counts.
//!
//! On the web (one thread) and in the offscreen tests frames build what they
//! need themselves, unless a test asks for this.

use std::sync::Arc;

use super::super::stencil::StencilJob;
use super::super::{Instancing, Renderer3D, ShaderVariant, Sides};
use super::ShaderPipelines;
use crate::three::collect::DrawNeeds;

/// What the materials of one shader draw as, by [`Sides`].
#[derive(Default, Clone, Copy)]
struct Uses {
    /// Some material is solid, is cut out.
    solid: [bool; 2],
    cutout: [bool; 2],
    /// Some material is see-through.
    see_through: [bool; 2],
    /// Some mesh with a GPU buffer shows it.
    buffered: [bool; 2],
    /// The variants instance batches draw them with, one bit per index in
    /// [`ShaderVariant::ALL`].
    batched: u16,
}

impl Uses {
    /// Whether something in the world can be drawn as `variant`.
    fn want(&self, variant: ShaderVariant, needs: DrawNeeds) -> bool {
        let side = variant.sides.index();
        let model = (!variant.mirrored || needs.mirrored)
            && match variant.instancing {
                Instancing::Plain => self.solid[side] || self.cutout[side] || self.see_through[side],
                Instancing::Crossfade => {
                    (needs.crossfade || needs.model_fade)
                        && (self.solid[side] || self.cutout[side] || self.see_through[side])
                }
                Instancing::Shared => self.buffered[side],
                Instancing::Custom => false,
            };
        model || self.batched & bit(variant) != 0
    }

    /// Whether `variant` shows the backs of one-sided solid surfaces to
    /// global illumination's probes (see `Renderer3D::seen_variant`).
    fn backs(&self, variant: ShaderVariant, needs: DrawNeeds) -> bool {
        let one = ShaderVariant {
            sides: Sides::One,
            ..variant
        };
        variant.sides == Sides::Both
            && variant.instancing != Instancing::Crossfade
            && self.solid[Sides::One.index()]
            && self.want(one, needs)
    }
}

/// A pipeline (or a variant's set of them) to build.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the web has no thread that builds ahead
#[doc(hidden)]
pub enum Job {
    Variant(Arc<ShaderPipelines>, ShaderVariant),
    /// The depth prepass with the reflections' normals, solid or cut-out.
    Normals(Arc<ShaderPipelines>, ShaderVariant, bool),
    ViewModel(Arc<ShaderPipelines>, ShaderVariant),
    Stencil(StencilJob),
}

#[cfg(not(target_arch = "wasm32"))]
impl Job {
    fn run(&self) {
        match self {
            Job::Variant(set, variant) => {
                set.lookup(*variant, false);
            }
            Job::Normals(set, variant, cutout) => set.build_normals(*variant, *cutout),
            Job::ViewModel(set, variant) => {
                set.build_view_model_cutout(*variant);
            }
            Job::Stencil(job) => job.run(),
        }
    }
}

/// See the module's documentation.
#[derive(Default)]
pub(in crate::render::gpu3d) struct Ahead {
    /// By shader slot.
    uses: Vec<Uses>,
    needs: DrawNeeds,
    /// Whether the last frame had a view model.
    view_model: bool,
    /// Scratch: this frame's jobs.
    jobs: Vec<Job>,
    #[cfg(not(target_arch = "wasm32"))]
    worker: Option<Worker>,
}

#[cfg(not(target_arch = "wasm32"))]
struct Worker {
    cancel: Arc<std::sync::atomic::AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    /// Whether this thread builds ahead: its pipelines are then built on it,
    /// never on the frame pool, whose threads the frames need.
    static BUILDING_AHEAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether this thread builds pipelines ahead of the frames.
pub(super) fn on_ahead_thread() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    return BUILDING_AHEAD.get();
    #[cfg(target_arch = "wasm32")]
    false
}

impl Drop for Ahead {
    /// The renderer is gone: the build stops after the pipelines in hand.
    fn drop(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(worker) = &self.worker {
            worker.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

impl Ahead {
    fn uses(&mut self, shader: u32) -> &mut Uses {
        let at = shader as usize;
        if self.uses.len() <= at {
            self.uses.resize(at + 1, Uses::default());
        }
        &mut self.uses[at]
    }

    /// Whether the last build is done (its thread is then gone).
    fn idle(&mut self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.worker.as_ref().is_some_and(|w| !w.thread.is_finished()) {
                return false;
            }
            self.worker = None;
        }
        true
    }

    /// Builds `jobs` on a few threads of their own (a quarter of the
    /// processor's, at most three: the frames keep the rest).
    #[cfg(not(target_arch = "wasm32"))]
    fn start(&mut self) {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        let jobs = std::mem::take(&mut self.jobs);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let thread = std::thread::Builder::new()
            .name("ponko pipelines ahead".into())
            .spawn(move || {
                let next = AtomicUsize::new(0);
                let work = || {
                    BUILDING_AHEAD.set(true);
                    while !stop.load(Ordering::Relaxed) {
                        let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) else {
                            break;
                        };
                        job.run();
                    }
                };
                let threads = std::thread::available_parallelism()
                    .map_or(1, std::num::NonZero::get)
                    .div_ceil(4)
                    .clamp(1, 3)
                    .min(jobs.len());
                std::thread::scope(|scope| {
                    for _ in 1..threads {
                        scope.spawn(work);
                    }
                    work();
                });
            });
        // Without a thread the frames build what they need, as ever.
        self.worker = thread.ok().map(|thread| Worker { cancel, thread });
    }
}

fn bit(variant: ShaderVariant) -> u16 {
    1 << super::variant_index(variant)
}

impl Renderer3D {
    /// Notes what this frame's content can be drawn with, and decides which
    /// crossfades the frame can dither (see the module's documentation).
    /// After the frame's batches are prepared, before anything is recorded.
    pub(in crate::render::gpu3d) fn note_drawable(&mut self, needs: DrawNeeds, view_model: bool) {
        if !self.shaders.builds_ahead() {
            self.resources.noted.clear();
            self.batching.noted.clear();
            return;
        }
        self.shaders.ahead.needs.add(needs);
        self.shaders.ahead.view_model = view_model;
        let needs = self.shaders.ahead.needs;
        self.note_content();
        for set in &self.shaders.sets {
            // Something fading in by itself must not show at once: its
            // frame waits for the dither instead.
            set.settle_crossfades(!needs.model_fade);
        }
    }

    /// Starts building what the noted content can be drawn with and nothing
    /// has built yet. After a frame is drawn: it built what it needed itself,
    /// on all cores, and the next one begins with a head start.
    pub(crate) fn build_ahead(&mut self) {
        // A set the GPU may still reject isn't drawn with for long, nor is
        // one that is about to be composed again.
        if !self.shaders.builds_ahead()
            || !self.shaders.ahead.idle()
            || !self.shader_checks.is_empty()
            || !self.shaders.parts_settled()
        {
            return;
        }
        crate::profile_scope!("render/build_ahead");
        let (needs, view_model) = (self.shaders.ahead.needs, self.shaders.ahead.view_model);
        let (normals, probes) = (self.screen.ssr.is_some(), self.gi.is_some());
        let mut jobs = std::mem::take(&mut self.shaders.ahead.jobs);
        jobs.clear();
        for (slot, set) in self.shaders.sets.iter().enumerate() {
            let Some(&uses) = self.shaders.ahead.uses.get(slot) else {
                break;
            };
            for variant in ShaderVariant::ALL {
                let side = variant.sides.index();
                if !uses.want(variant, needs) && !set.asked(variant) && !(probes && uses.backs(variant, needs)) {
                    continue;
                }
                if set.has_own_set(variant) && !set.built(variant) {
                    jobs.push(Job::Variant(set.clone(), variant));
                }
                for (cutout, used) in [(false, uses.solid[side]), (true, uses.cutout[side])] {
                    if normals && used && !set.normals_built(variant, cutout) {
                        jobs.push(Job::Normals(set.clone(), variant, cutout));
                    }
                }
                let held = view_model && uses.cutout[side] && variant.instancing == Instancing::Plain;
                if held && !set.view_model_cutout_built(variant) {
                    jobs.push(Job::ViewModel(set.clone(), variant));
                }
            }
        }
        if self.stencil.any() {
            let (samples, uses) = (self.samples, &self.shaders.ahead.uses);
            let full_prepass = self.full_prepass();
            self.stencil.unbuilt(
                &mut jobs,
                |id| {
                    let m = self.resources.material(id);
                    (m.cutout, m.transparent)
                },
                |slot, variant| uses.get(slot as usize).is_some_and(|u| u.want(variant, needs)),
                (samples > 1, full_prepass),
            );
        }
        self.shaders.ahead.jobs = jobs;
        #[cfg(not(target_arch = "wasm32"))]
        if !self.shaders.ahead.jobs.is_empty() {
            self.shaders.ahead.start();
        }
    }

    /// Waits for what is being built, and for what is missing after it.
    #[cfg(all(any(test, feature = "test-support"), feature = "gpu-tests"))]
    pub(crate) fn finish_ahead(&mut self) {
        self.build_ahead();
        while let Some(worker) = self.shaders.ahead.worker.take() {
            worker.thread.join().expect("the pipelines build");
            self.build_ahead();
        }
    }

    /// Takes in the materials, meshes with a GPU buffer and instance batches
    /// made or changed since the last frame.
    fn note_content(&mut self) {
        for slot in self.resources.noted.drain(..) {
            let Some(m) = self.resources.materials.get(slot as usize) else {
                continue;
            };
            let side = Sides::of(m.double_sided).index();
            let uses = self.shaders.ahead.uses(m.shader);
            uses.see_through[side] |= m.transparent;
            uses.cutout[side] |= m.cutout;
            uses.solid[side] |= !m.transparent && !m.cutout;
        }
        let mut batches = std::mem::take(&mut self.batching.noted);
        for id in batches.drain(..) {
            self.note_batch(id);
        }
        self.batching.noted = batches;
        if self.resources.buffered_meshes {
            self.note_buffered_meshes();
        }
    }

    /// Notes the materials of the meshes with a GPU buffer, their own and
    /// those of the models that override them.
    fn note_buffered_meshes(&mut self) {
        let overrides = self.lists.override_base..self.lists.override_base + self.lists.material_overrides.len() as u32;
        for mesh in (0..self.resources.meshes.len() as u32).chain(overrides) {
            let base = self.base(mesh) as usize;
            let Some(m) = self.resources.meshes.get(base).filter(|m| m.gpu_buffer.is_some()) else {
                continue;
            };
            for (part, (_, own)) in m.parts.iter().enumerate() {
                let material = self.resources.material(self.part_material(mesh, part, *own));
                let side = Sides::of(material.double_sided).index();
                self.shaders.ahead.uses(material.shader).buffered[side] = true;
            }
        }
    }

    /// Notes the variants instance batch `id` draws its materials with (see
    /// `draw_static_level`).
    fn note_batch(&mut self, id: u32) {
        let Some(batch) = self.static_batches.get(id as usize).and_then(Option::as_ref) else {
            return;
        };
        for (level, l) in batch.levels.iter().enumerate() {
            let mesh = l.mesh.slot();
            let Some(m) = self.resources.meshes.get(mesh as usize) else {
                continue;
            };
            let shared = m.gpu_buffer.is_some() || batch.compute;
            for (part, (_, own)) in m.parts.iter().enumerate() {
                let material = self.resources.material(self.part_material(mesh, part, *own));
                let set = &self.shaders.sets[material.shader as usize];
                let instancing = if !shared && batch.has_custom_vertices() && set.builder.custom {
                    Instancing::Custom
                } else {
                    Instancing::of(false, shared)
                };
                let variant = ShaderVariant::new(Sides::of(material.double_sided), instancing)
                    .facing(batch.level_facing(level).0);
                self.shaders.ahead.uses(material.shader).batched |= bit(variant);
            }
        }
    }
}
