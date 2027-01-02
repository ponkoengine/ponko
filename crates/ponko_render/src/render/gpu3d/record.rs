//! Pass encoding: turning a prepared frame into GPU commands.
//!
//! `Renderer3D::draw` lists the frame's parts ([`Part`], in the order
//! `passes.rs` declares valid) and records each into a command buffer of
//! its own, on several cores. Recording takes `&self`: everything it reads
//! was decided by `prepare` (`prepare.rs`), and nothing here changes what a
//! later frame draws. The few counters it bumps are atomics.
//!
//! One part is one arm of `Renderer3D::record`. The model passes share
//! `draw_model_runs`, which looks each mesh part's pipeline up by shader,
//! variant and role ([`Kind`] says which pass is drawing). The post part's
//! passes are recorded by the post chain (`post.rs`).

use super::*;
use crate::three::chunks::Drawn;
use crate::three::{InFront, MIRRORED};

// Native command recording uses rayon; browser GPU handles stay on one thread.
#[cfg(not(target_arch = "wasm32"))]
pub(super) type PassTimer<'a, 't> = dyn Fn(&'static str) -> Option<wgpu::RenderPassTimestampWrites<'t>> + Sync + 'a;
#[cfg(target_arch = "wasm32")]
pub(super) type PassTimer<'a, 't> = dyn Fn(&'static str) -> Option<wgpu::RenderPassTimestampWrites<'t>> + 'a;

/// The names a stage of compute passes records under: its steps in
/// `passes.rs` (for GPU buffers, for textures) and its GPU timer.
#[derive(Clone, Copy)]
pub(super) struct ComputeSteps {
    #[doc(hidden)]
    pub buffer: &'static str,
    #[doc(hidden)]
    pub texture: &'static str,
    #[doc(hidden)]
    pub timer: &'static str,
}

/// `RenderPasses::compute`, in the prelude.
pub(super) const COMPUTE_STEPS: ComputeSteps = ComputeSteps {
    buffer: "buffer compute",
    texture: "texture compute",
    timer: "compute",
};

/// `RenderPasses::scene_compute`, in the post part.
pub(super) const SCENE_COMPUTE_STEPS: ComputeSteps = ComputeSteps {
    buffer: "scene buffer compute",
    texture: "scene texture compute",
    timer: "scene compute",
};

/// A part of a frame, recorded into a command buffer of its own (see
/// `Renderer3D::draw`).
#[derive(Clone, Copy, Debug)]
#[doc(hidden)]
pub enum Part {
    /// Compute passes and the sky texture.
    Prelude,
    /// A shadow cascade's runs `first..end`: big cascades are drawn in
    /// several passes (the first clears the map), recorded on several cores.
    Shadow {
        cascade: usize,
        first: u32,
        end: u32,
    },
    /// Light views `first..=last` (shadow view indices), each drawn whole
    /// into its tile of the atlas, in one pass: small views share a pass
    /// instead of starting one each. Views whose tiles are kept are skipped.
    LightViews {
        first: usize,
        last: usize,
    },
    /// Target camera `index`'s depth prepass and cut-out coverage
    /// (`color: false`), or its lit models, sky, particles and screen
    /// effects (`color: true`). Each half is a part of its own, so a frame
    /// with several busy target cameras (two planar reflections) records
    /// them on several cores rather than one.
    TargetView {
        index: usize,
        color: bool,
    },
    /// The target cameras' mipmaps and the reflection probes, after every
    /// target camera.
    Views,
    /// Global illumination's probe views and their update.
    Gi,
    Prepass,
    /// The opaque pass, with the transparent surfaces when none reads the scene.
    Opaque,
    /// A copy of the opaque scene, then the transparent surfaces.
    Transparent,
    /// Screen effects, bloom and tone mapping.
    Post,
}

impl Part {
    /// Its pass in [`passes::FRAME_PASSES`]: what it reads and writes.
    #[doc(hidden)]
    pub fn pass(self) -> usize {
        match self {
            Part::Prelude => passes::PRELUDE,
            Part::Shadow { .. } | Part::LightViews { .. } => passes::SHADOW,
            Part::TargetView { .. } | Part::Views => passes::VIEWS,
            Part::Gi => passes::GI,
            Part::Prepass => passes::PREPASS,
            Part::Opaque => passes::OPAQUE,
            Part::Transparent => passes::TRANSPARENT,
            Part::Post => passes::POST,
        }
    }

    #[doc(hidden)]
    pub fn label(self) -> &'static str {
        passes::FRAME_PASSES[self.pass()].name
    }
}

/// What every part of a frame is recorded with.
#[doc(hidden)]
pub struct FrameParts<'a, 't> {
    #[doc(hidden)]
    pub view: &'a wgpu::TextureView,
    #[doc(hidden)]
    pub clear: wgpu::Color,
    #[doc(hidden)]
    pub textures: &'a dyn TextureTable,
    #[doc(hidden)]
    pub targets: &'a Targets,
    #[doc(hidden)]
    pub split: bool,
    #[doc(hidden)]
    pub time: &'a PassTimer<'a, 't>,
    /// What the parts are checked against in debug builds (see `passes`).
    #[doc(hidden)]
    pub checks: frame_checks::FrameChecks,
}

/// Draws per shadow pass before a cascade is split into more passes, each
/// recorded on its own core. A pass costs little GPU time on a depth-only
/// map; recording a few hundred draws costs a fraction of a millisecond.
pub(super) const SHADOW_DRAWS_PER_PASS: usize = 300;

/// What starting a pass costs to record, in draws (see `Renderer3D::part_work`).
const PASS_WORK: usize = 8;

/// The recording work, in draws, worth a command encoder of its own (see
/// [`encoder_groups`]). An encoder costs wgpu a command buffer and resource
/// trackers sized to every resource the device holds (a few dozen heap
/// allocations each); below this much work, recording on another core
/// doesn't pay for it.
pub(super) const ENCODER_WORK: usize = 250;

/// The most encoders a frame records into, on as many cores.
pub(super) const MAX_ENCODERS: usize = 8;

/// A frame's command buffers (see `Renderer3D::draw`): never more than
/// [`MAX_ENCODERS`], so kept inline.
pub(crate) type FrameBuffers = smallvec::SmallVec<[wgpu::CommandBuffer; MAX_ENCODERS]>;

/// Splits `parts` (recorded in this order) into consecutive groups, each
/// recorded into one encoder: as many groups as the frame has
/// [`ENCODER_WORK`] (at least one, at most [`MAX_ENCODERS`] and `cores`),
/// each with about the same work (`work` estimates a part's). Gives each
/// group's end in `parts` and the number of groups. A small frame (a
/// minimap's, a simple scene's) is one encoder.
pub(super) fn encoder_groups(
    parts: &[Part],
    work: impl Fn(&Part) -> usize,
    cores: usize,
) -> ([usize; MAX_ENCODERS], usize) {
    let mut ends = [parts.len(); MAX_ENCODERS];
    let total: usize = parts.iter().map(&work).sum();
    let groups = total
        .div_ceil(ENCODER_WORK)
        .clamp(1, MAX_ENCODERS.min(cores.max(1)).min(parts.len().max(1)));
    // Close a group once it holds its share of what is left.
    let (mut group, mut done, mut held) = (0, 0, 0);
    for (i, part) in parts.iter().enumerate() {
        let w = work(part);
        let left = groups - group;
        if left > 1 && held > 0 && held + w / 2 > (total - done).div_ceil(left) {
            ends[group] = i;
            group += 1;
            done += held;
            held = 0;
        }
        held += w;
    }
    ends[group] = parts.len();
    (ends, group + 1)
}

/// GPU timer names of the shadow cascades' passes.
pub(super) const SHADOW_PASSES: [&str; 8] = [
    "shadows 0",
    "shadows 1",
    "shadows 2",
    "shadows 3",
    "shadows 4",
    "shadows 5",
    "shadows 6",
    "shadows 7",
];

#[derive(Clone, Copy, PartialEq, Eq)]
#[doc(hidden)]
pub enum Kind {
    Shadow(usize),
    Prepass,
    /// Cut-out materials' prepass with alpha to coverage (multisampling).
    PrepassCoverage,
    Opaque,
    Transparent,
    /// Motion vectors of the models that moved (temporal antialiasing).
    Velocity,
    /// Motion vectors of the models a shader's `vertex` moves while their
    /// matrix holds still, from the frame's own instances (drawn first;
    /// `Velocity` draws the ones that also moved over them).
    VelocityStill,
    /// Global illumination's probe views: lit, solid surfaces writing
    /// their own depth (cut-outs went through `PrepassCoverage`).
    Capture,
    /// The view model's held items (`view_model.rs`): lit, solid and
    /// cut-out surfaces writing their own depth at the end of the opaque
    /// pass.
    ViewModel,
    /// The view model's see-through held items: as `Transparent`, but
    /// always writing the stencil, for they draw where it can be written.
    ViewModelBlended,
    /// What something hides of the materials with [`InFront::Faint`]
    /// (see [`Renderer3D::draw_in_front`]).
    Covered,
    /// The materials that show through what is before them: the part in
    /// the open for `Faint` (after `Covered`), all of it for `Always`.
    InFront,
    /// The main view's depth prepass with screen-space reflections: as
    /// `Prepass`, also writing each pixel's normal and roughness (see
    /// `fs_normals`) into a color target. GPU-path crowds write none, and
    /// solid stencil materials have no prepass: their pixels keep the
    /// depth's normal.
    PrepassNormals,
    /// `PrepassCoverage` in the same pass as `PrepassNormals`, writing the
    /// cut-outs' normals.
    PrepassCoverageNormals,
}

impl Kind {
    #[doc(hidden)]
    pub fn pass(self) -> Pass {
        match self {
            Kind::Shadow(_) => Pass::Shadow,
            Kind::Prepass | Kind::PrepassNormals => Pass::Prepass,
            Kind::PrepassCoverage | Kind::PrepassCoverageNormals => Pass::PrepassCoverage,
            Kind::Opaque => Pass::Opaque,
            Kind::Transparent => Pass::Transparent,
            Kind::Velocity | Kind::VelocityStill => Pass::Velocity,
            Kind::Capture => Pass::Capture,
            Kind::ViewModel => Pass::Opaque,
            Kind::ViewModelBlended | Kind::Covered | Kind::InFront => Pass::Transparent,
        }
    }

    /// Whether it draws see-through surfaces of the scene, far to near.
    #[doc(hidden)]
    pub fn see_through(self) -> bool {
        matches!(self, Kind::Transparent | Kind::Covered | Kind::InFront)
    }

    /// Whether this kind's pass also writes the reflections' normals.
    pub(super) fn writes_normals(self) -> bool {
        matches!(self, Kind::PrepassNormals | Kind::PrepassCoverageNormals)
    }
}

impl Renderer3D {
    /// The stencil operations of a pass on the scene depth: `None` while it
    /// has no stencil bits or for a read-only pass, else cleared to 0
    /// (`Some(true)`) or kept (`Some(false)`), and stored.
    #[doc(hidden)]
    pub fn stencil_ops(&self, clear: Option<bool>) -> Option<wgpu::Operations<u32>> {
        let depth = clear.map(|clear| wgpu::Operations {
            load: if clear {
                wgpu::LoadOp::Clear(super::SCENE_DEPTH_CLEAR)
            } else {
                wgpu::LoadOp::Load
            },
            store: wgpu::StoreOp::Store,
        });
        super::stencil::ops(self.shaders.depth_format() == super::stencil::STENCIL_FORMAT, depth)
    }

    /// The role material `id` (`m`) draws with in `kind`'s pass, or `None`
    /// when it isn't drawn there (see [`PipelineRole::for_pass`]). Solid
    /// stencil materials skip the depth prepass and the motion vectors and
    /// write their own depth in the opaque pass (see `stencil.rs`).
    pub(super) fn draw_role(&self, kind: Kind, id: u32, m: &GpuMaterial) -> Option<PipelineRole> {
        // Drawn after everything else (`draw_in_front`), not among it.
        let shown = match kind {
            Kind::Transparent => m.in_front == InFront::No,
            Kind::Covered => matches!(m.in_front, InFront::Faint(_)),
            Kind::InFront => m.in_front != InFront::No,
            _ => true,
        };
        if !shown {
            return None;
        }
        let stencil_solid = !m.cutout && !m.transparent && self.stencil.has(id);
        if kind == Kind::ViewModel {
            // In no prepass: solid surfaces write their own depth, and so
            // do cut-outs, through a pipeline of their own that cuts their
            // holes (see `draw_pipeline`).
            return (!m.transparent).then_some(PipelineRole::OpaqueSolid);
        }
        if stencil_solid && matches!(kind, Kind::Velocity | Kind::VelocityStill) {
            return None;
        }
        PipelineRole::for_pass(
            kind.pass(),
            m.cutout,
            m.transparent,
            self.samples > 1,
            self.full_prepass() && !stencil_solid,
        )
    }

    /// The variant `kind`'s pass draws a `variant` material with in `role`:
    /// itself, but in global illumination's probe views solid one-sided
    /// surfaces show their backs too, once those pipelines are built (see
    /// `shaders/ahead.rs`): that tells a probe that it is inside something.
    pub(super) fn seen_variant(
        shader: &super::shaders::ShaderPipelines,
        kind: Kind,
        role: PipelineRole,
        variant: ShaderVariant,
    ) -> ShaderVariant {
        let both = ShaderVariant {
            sides: Sides::Both,
            ..variant
        };
        if kind == Kind::Capture && role == PipelineRole::OpaqueSolid && shader.built(both) {
            both
        } else {
            variant
        }
    }

    /// The pipeline material `id` draws with: its stencil pipeline in the
    /// color passes and the view model's when it has a stencil, its
    /// shader's otherwise.
    pub(super) fn draw_pipeline<'a>(
        &'a self,
        shader: &'a super::shaders::ShaderPipelines,
        id: u32,
        variant: ShaderVariant,
        kind: Kind,
        role: PipelineRole,
    ) -> Option<&'a wgpu::RenderPipeline> {
        if kind.writes_normals() {
            return shader.prepass_normals(variant, role);
        }
        if kind == Kind::Covered {
            return Some(shader.in_front(variant, false));
        }
        if kind == Kind::InFront && self.resources.material(id).in_front == InFront::Always {
            return Some(shader.in_front(variant, true));
        }
        if kind == Kind::ViewModel && self.resources.material(id).cutout {
            return Some(match self.stencil.view_model_cutout(id, variant) {
                Some(pipeline) => pipeline,
                None => shader.view_model_cutout(variant),
            });
        }
        if matches!(
            kind,
            Kind::Opaque | Kind::Transparent | Kind::ViewModel | Kind::ViewModelBlended
        ) && let Some(pipeline) =
            self.stencil
                .pipeline(id, variant, role, kind == Kind::Transparent && self.stencil_read_only)
        {
            return Some(pipeline);
        }
        shader.variant(variant).for_kind(kind, role)
    }
}

/// Whether a still model drawn with `shader` moves on its own, for the
/// motion pass: its `vertex` reads the time, or a GPU buffer that keeps its
/// last frame (`kept`).
pub(super) fn still_moves(shader: &super::shaders::ShaderPipelines, kept: bool) -> bool {
    let past = shader.past();
    past.time || (past.items && kept)
}

/// A render pass over all of `view`, for a texture compute pass run as
/// fragments: every texel is written, so nothing is loaded.
fn texel_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    label: &str,
    view: &wgpu::TextureView,
    timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: timestamps,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

impl Renderer3D {
    /// Where the lit frame's color pass draws, and what it resolves into:
    /// the multisampled color target resolving into the lit image, or with
    /// one sample the lit image itself.
    pub(super) fn frame_color<'a>(
        &self,
        targets: &'a Targets,
    ) -> (&'a wgpu::TextureView, Option<&'a wgpu::TextureView>) {
        let lit = targets.lit_view(self.screen.taa_on);
        if self.samples > 1 {
            (&targets.color, Some(lit))
        } else {
            (lit, None)
        }
    }

    /// Records the compute passes of `list` (see `FrameLists::computes`)
    /// in order, with `scene` as what their shaders see of the scene, under
    /// `steps`' names (buffer, texture) and timer.
    pub(super) fn record_computes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        list: &[(u32, usize, u32)],
        scene: &wgpu::BindGroup,
        time: &PassTimer<'_, '_>,
        steps: ComputeSteps,
    ) {
        use super::compute_fragment::PassPipeline;
        for &(compute, state, material) in list {
            let pipeline = self.compute_pipelines[compute as usize]
                .as_ref()
                .expect("invariant: list_computes lists only passes with a pipeline");
            if state & (1 << 31) != 0 {
                let PassPipeline::Compute(pipeline) = pipeline else {
                    continue; // buffer passes never run as fragments
                };
                passes::mark(steps.buffer);
                let buffer = self.resources.storage_buffers[state & !(1 << 31)].as_ref().unwrap();
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("GPU buffer update"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &self.frame_bind_group, &[]);
                pass.set_bind_group(1, self.resources.material(material).base_bind_group(), &[]);
                pass.set_bind_group(2, scene, &[]);
                pass.set_bind_group(3, &buffer.write, &[]);
                pass.dispatch_workgroups(buffer.len.div_ceil(64), 1, 1);
                continue;
            }
            let state = &self.render_targets.computes[state].1;
            match (pipeline, &state.fragment, &self.fragment_compute) {
                (PassPipeline::Compute(pipeline), None, _) => {
                    passes::mark(steps.texture);
                    {
                        let timestamps = time(steps.timer).map(|t| wgpu::ComputePassTimestampWrites {
                            query_set: t.query_set,
                            beginning_of_pass_write_index: t.beginning_of_pass_write_index,
                            end_of_pass_write_index: t.end_of_pass_write_index,
                        });
                        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                            label: Some("3d compute"),
                            timestamp_writes: timestamps,
                        });
                        pass.set_pipeline(pipeline);
                        pass.set_bind_group(0, &self.frame_bind_group, &[]);
                        pass.set_bind_group(1, self.resources.material(material).base_bind_group(), &[]);
                        pass.set_bind_group(2, scene, &[]);
                        pass.set_bind_group(3, &state.group, &[]);
                        let size = state.target.size();
                        pass.dispatch_workgroups(size.width.div_ceil(8), size.height.div_ceil(8), 1);
                    }
                    encoder.copy_texture_to_texture(
                        state.scratch.as_image_copy(),
                        state.target.as_image_copy(),
                        state.target.size(),
                    );
                }
                (PassPipeline::Fragment(pipeline), Some(views), Some(fragment)) => {
                    passes::mark(steps.texture);
                    // The pass draws the new values into the scratch
                    // texture, reading the target as it was...
                    {
                        let mut pass = texel_pass(
                            encoder,
                            "3d compute as fragments",
                            &views.scratch_view,
                            time(steps.timer),
                        );
                        pass.set_pipeline(pipeline);
                        pass.set_bind_group(0, &fragment.frame_group, &[]);
                        pass.set_bind_group(1, self.resources.material(material).base_bind_group(), &[]);
                        pass.set_bind_group(2, scene, &[]);
                        pass.set_bind_group(3, &state.group, &[]);
                        pass.draw(0..3, 0..1);
                    }
                    // ...then draws them back into the target's first level.
                    let mut pass = texel_pass(encoder, "3d compute copy back", &views.target_view, None);
                    pass.set_pipeline(&fragment.copy);
                    pass.set_bind_group(0, &views.copy_group, &[]);
                    pass.draw(0..3, 0..1);
                }
                // A pipeline and a target made for different paths: never
                // on one device.
                _ => {}
            }
        }
    }

    /// Records the occlusion depth grid's reduction, timed as a compute pass.
    pub(super) fn record_occlusion(&self, encoder: &mut wgpu::CommandEncoder, frame: &FrameParts<'_, '_>) {
        if self.extra {
            return; // the grid is the main camera's
        }
        let timestamps = (frame.time)("occlusion depth").map(|t| wgpu::ComputePassTimestampWrites {
            query_set: t.query_set,
            beginning_of_pass_write_index: t.beginning_of_pass_write_index,
            end_of_pass_write_index: t.end_of_pass_write_index,
        });
        self.occlusion.record(encoder, timestamps);
    }

    /// Whether solid surfaces go through the depth prepass too: on GPUs
    /// that need it, and for the passes that read the complete depth
    /// before the opaque pass (GTAO, screen-space reflections, the light
    /// shafts' own pass).
    pub(super) fn full_prepass(&self) -> bool {
        self.solid_prepass
            || self.screen.ao_enabled
            || self.screen.ssr_on
            || self.screen.velocity_on
            || self.screen.shafts.is_some()
    }

    /// Draws the frame's passes (see the module docs) and leaves the tone
    /// mapped result in `view`. `clear` is the background, in linear color.
    ///
    /// Each part of the frame (each shadow cascade, the depth prepass, the
    /// opaque and transparent passes, ...) is recorded into its own command
    /// buffer, all on different cores: turning draw calls into GPU commands
    /// (wgpu's `finish`) is most of a busy frame's CPU time. The buffers come
    /// back in the order they must be submitted.
    pub fn draw(
        &self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
        clear: wgpu::Color,
        textures: &dyn TextureTable,
        timer: Option<&GpuTimer>,
    ) -> FrameBuffers {
        let _frame = crate::render::shader_code::InFrame::enter();
        self.state_counters.take();
        self.see_through_counters.take();
        let Some(targets) = self.targets.as_ref().filter(|_| !self.too_many) else {
            return FrameBuffers::new();
        };
        let time = |name| timer.and_then(|t| t.pass(name));
        let split = self.splits_transparent();
        if !self.extra {
            self.shadow_cache.recorded();
        }
        // The list is kept between frames (see `frame_parts_into`).
        let mut parts = std::mem::take(&mut *self.parts.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        self.frame_parts_into(split, &mut parts);
        // The frame must keep what its passes declare (see `passes`):
        // checked in debug builds, so in every render test.
        let checks = self.check_frame(&parts, targets, view);
        let frame = FrameParts {
            view,
            clear,
            textures,
            targets,
            split,
            time: &time,
            checks,
        };
        // Consecutive parts share an encoder: each one costs wgpu a command
        // buffer, its resource trackers and their allocations. A busy
        // frame still records on several cores, in a few encoders of about
        // equal work (see `encoder_groups`).
        let weights = |part: &Part| self.part_work(*part);
        #[cfg(not(target_arch = "wasm32"))]
        let most = rayon::current_num_threads();
        #[cfg(target_arch = "wasm32")]
        let most = 1;
        let (ends, groups) = encoder_groups(&parts, weights, most);
        let record = |group: usize| {
            crate::profile_scope!("render/record/encoder");
            let start = if group == 0 { 0 } else { ends[group - 1] };
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some(parts[start].label()),
            });
            // The prepared frame's buffer writes land first, then the
            // clears of new images only ever resolved into.
            if group == 0 {
                self.record_pending_writes(&mut encoder);
                self.record_resolve_target_clears(&mut encoder);
            }
            for part in &parts[start..ends[group]] {
                let outer = checks.begin(part.pass());
                self.record(*part, &mut encoder, &frame);
                checks.end(*part, outer, self);
            }
            encoder.finish()
        };
        let mut slots: [Option<wgpu::CommandBuffer>; MAX_ENCODERS] = Default::default();
        #[cfg(not(target_arch = "wasm32"))]
        if groups > 1 {
            use rayon::prelude::*;
            slots[..groups]
                .par_iter_mut()
                .enumerate()
                .for_each(|(group, slot)| *slot = Some(record(group)));
        } else {
            slots[0] = Some(record(0));
        }
        #[cfg(target_arch = "wasm32")]
        for (group, slot) in slots[..groups].iter_mut().enumerate() {
            *slot = Some(record(group));
        }
        *self.parts.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = parts;
        let mut buffers: FrameBuffers = slots.into_iter().flatten().collect();
        // The motion and depth MetalFX's frame interpolator reads.
        if self.platform_frame_gen.motion_on() && !self.extra {
            let mut motion = Vec::new();
            self.platform_frame_gen.record(device, &mut motion);
            buffers.extend(motion);
        }
        buffers
    }

    /// Clears `view` once, first in the next drawn frame. For an image whose
    /// first write is a multisample resolve: Direct3D 12 places textures in
    /// shared heaps, and a placed render target must be cleared, copied
    /// into or discarded before anything else uses it. wgpu counts a resolve
    /// as writing the whole image and issues none of those, so without the
    /// clear the GPU can keep the heap's earlier compression metadata, and
    /// the resolved image shows blocks of old memory (NaN and infinity
    /// among them, which bloom then spreads over the whole picture).
    pub(super) fn clear_before_resolving(&self, view: &wgpu::TextureView) {
        self.unresolved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(view.clone());
    }

    /// Records the clears asked for by
    /// [`clear_before_resolving`](Self::clear_before_resolving).
    fn record_resolve_target_clears(&self, encoder: &mut wgpu::CommandEncoder) {
        let mut views = self
            .unresolved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for view in views.drain(..) {
            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("3d clear before first resolve"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
    }

    /// [`frame_parts_into`](Self::frame_parts_into) a new list (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn frame_parts(&self, split: bool) -> Vec<Part> {
        let mut parts = Vec::new();
        self.frame_parts_into(split, &mut parts);
        parts
    }

    /// The parts of this frame, in the order they are recorded and
    /// submitted (see [`draw`](Self::draw)), into `parts` (emptied first).
    pub(super) fn frame_parts_into(&self, split: bool, parts: &mut Vec<Part>) {
        parts.clear();
        parts.reserve(8 + self.lists.cascades + self.lists.light_views);
        parts.push(Part::Prelude);
        // Small light views drawn this frame, waiting to share a pass:
        // (first, last, draws).
        let mut lights: Option<(usize, usize, usize)> = None;
        for cascade in shadow_views(self.lists.cascades, self.lists.light_views) {
            if cascade < MAX_CASCADES && self.lists.redrawn & (1 << cascade) == 0 {
                continue; // kept from an earlier frame: not even cleared
            }
            if cascade >= MAX_CASCADES && self.shadow_cache.light_kept & (1 << (cascade - MAX_CASCADES)) != 0 {
                continue; // its tile already holds this
            }
            let runs = &self.lists.shadow_parts[cascade];
            if cascade >= MAX_CASCADES && runs.len() < SHADOW_DRAWS_PER_PASS {
                match &mut lights {
                    Some((_, last, draws)) if *draws + runs.len() < SHADOW_DRAWS_PER_PASS => {
                        (*last, *draws) = (cascade, *draws + runs.len());
                    }
                    _ => {
                        if let Some((first, last, _)) = lights {
                            parts.push(Part::LightViews { first, last });
                        }
                        lights = Some((cascade, cascade, runs.len()));
                    }
                }
                continue;
            }
            // Views keep their order: the first one may clear the atlas.
            if let Some((first, last, _)) = lights.take() {
                parts.push(Part::LightViews { first, last });
            }
            let mut first = 0;
            let mut draws = 0;
            for i in 0..runs.len() {
                draws += 1;
                if draws >= SHADOW_DRAWS_PER_PASS {
                    parts.push(Part::Shadow {
                        cascade,
                        first,
                        end: i as u32 + 1,
                    });
                    (first, draws) = (i as u32 + 1, 0);
                }
            }
            if first == 0 || (first as usize) < runs.len() {
                parts.push(Part::Shadow {
                    cascade,
                    first,
                    end: runs.len() as u32,
                });
            }
        }
        if let Some((first, last, _)) = lights {
            parts.push(Part::LightViews { first, last });
        }
        // A window view (see `views.rs`) draws only its own camera's passes.
        if !self.extra {
            for index in 0..self.lists.views.len() {
                parts.push(Part::TargetView { index, color: false });
                parts.push(Part::TargetView { index, color: true });
            }
            if self.environment.has_probes() || !self.render_targets.mips_due.is_empty() {
                parts.push(Part::Views);
            }
        }
        if !self.extra && self.gi.as_ref().is_some_and(|g| g.update_count() > 0) {
            parts.push(Part::Gi);
        }
        parts.extend([Part::Prepass, Part::Opaque]);
        if split {
            parts.push(Part::Transparent);
        }
        parts.push(Part::Post);
    }

    /// How many passes draw into the light shadow atlas this frame (test hook).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn light_shadow_passes(&self) -> usize {
        self.frame_parts(self.splits_transparent())
            .iter()
            .filter(|p| match p {
                Part::Shadow { cascade, .. } => *cascade >= MAX_CASCADES,
                Part::LightViews { .. } => true,
                _ => false,
            })
            .count()
    }

    /// Records one part of the frame (see [`draw`](Self::draw)).
    #[doc(hidden)]
    pub fn record(&self, part: Part, encoder: &mut wgpu::CommandEncoder, frame: &FrameParts<'_, '_>) {
        let FrameParts {
            clear,
            textures,
            targets,
            split,
            time,
            checks,
            ..
        } = *frame;
        match part {
            Part::Prelude => {
                self.cull_static(encoder, time);
                self.cull_crowds(encoder, time);
                if self.extra {
                    return; // the main frame posed, computed and drew the sky
                }
                // Skinned models first: every pass draws them posed.
                if self.skinning.has_work() {
                    passes::mark("skinning");
                    let timestamps = time("skinning").map(|t| wgpu::ComputePassTimestampWrites {
                        query_set: t.query_set,
                        beginning_of_pass_write_index: t.beginning_of_pass_write_index,
                        end_of_pass_write_index: t.end_of_pass_write_index,
                    });
                    self.skinning.record(encoder, timestamps);
                }
                // Compute passes first, so this frame's materials see their results.
                self.record_computes(encoder, &self.lists.computes, &self.no_scene, time, COMPUTE_STEPS);
                let redraw_sky = self.atmosphere && self.environment.needs_sky();
                if redraw_sky {
                    passes::mark("sky texture");
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("3d sky texture"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.sky_view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: time("sky texture"),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_pipeline(self.sky_pipelines().0);
                    pass.set_bind_group(0, &self.shadows.bind_group, &[0]);
                    pass.draw(0..3, 0..1);
                }
                self.environment.sky(encoder, &self.sky_texture);
                // The sky kit's air alone, for its background: into the sky
                // texture (copied into the atlas just above), then beside
                // the cloud shadow map.
                if let Some(air) = self.kit_air().filter(|_| redraw_sky) {
                    passes::mark("sky kit lookup");
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("3d sky kit lookup"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &self.sky_view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: time("sky kit lookup"),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_pipeline(air);
                    pass.set_bind_group(0, &self.shadows.bind_group, &[0]);
                    pass.draw(0..3, 0..1);
                    drop(pass);
                    let [x, y] = super::super::clouds::AIR_ORIGIN;
                    encoder.copy_texture_to_texture(
                        self.sky_texture.as_image_copy(),
                        wgpu::TexelCopyTextureInfo {
                            texture: &self.environment.atlas,
                            mip_level: 0,
                            origin: wgpu::Origin3d { x, y, z: 0 },
                            aspect: wgpu::TextureAspect::All,
                        },
                        self.sky_texture.size(),
                    );
                }
                // The sky kit's cloud shadows and clouds (see `clouds.rs`).
                if let Some(clouds) = self.clouds.as_deref() {
                    let (shadows, volumetric) = self.kit_passes();
                    if shadows {
                        passes::mark("cloud shadows");
                        clouds.record_shadows(encoder, &self.environment.atlas, time("cloud shadows"));
                    }
                    if volumetric {
                        clouds.record_volume(encoder, &self.frame_bind_group, time);
                    }
                }
            }
            Part::Shadow { cascade, first, end } => {
                // Light views share the atlas: the first one clears all of
                // it, unless some keep their tiles; then each drawn view
                // clears its own.
                let whole = self.shadow_cache.light_kept == 0;
                let (view, clear) = if cascade < MAX_CASCADES {
                    (&self.shadows.layers[cascade], first == 0)
                } else if let Some(atlas) = &self.shadows.light_atlas {
                    (atlas, whole && cascade == MAX_CASCADES && first == 0)
                } else {
                    return;
                };
                let mut pass = self.begin_shadow_pass(encoder, view, clear, cascade < MAX_CASCADES, cascade, time);
                self.draw_shadow_view(&mut pass, cascade, first, end, whole);
            }
            Part::LightViews { first, last } => {
                let Some(atlas) = &self.shadows.light_atlas else {
                    return;
                };
                let whole = self.shadow_cache.light_kept == 0;
                let clear = whole && first == MAX_CASCADES;
                let mut pass = self.begin_shadow_pass(encoder, atlas, clear, false, first, time);
                for cascade in first..=last {
                    if self.shadow_cache.light_kept & (1 << (cascade - MAX_CASCADES)) != 0 {
                        continue; // its tile already holds this
                    }
                    let end = self.lists.shadow_parts[cascade].len() as u32;
                    self.draw_shadow_view(&mut pass, cascade, 0, end, whole);
                }
            }
            Part::TargetView { index, color } => {
                // Target cameras, before the main view, whose materials may read them.
                let Some((target, runs, batch_view)) = self.lists.views.get(index) else {
                    return;
                };
                let (id, target) = &self.render_targets.views[*target];
                if !color {
                    self.draw_view_depth(encoder, target, runs, *batch_view, time);
                    return;
                }
                // Probe captures start empty (alpha 0): the sky fills in behind them.
                let capture = self.environment.is_capture(*id);
                // A camera's own background replaces the clear colour and the sky.
                let background = match target.clear {
                    Some(own) => (own, false),
                    None if capture => (wgpu::Color::TRANSPARENT, true),
                    None => (clear, true),
                };
                let particles = self.particles.target(*id).map(|p| (p, textures));
                self.draw_view_color(encoder, (*id, target), runs, *batch_view, background, time, particles);
                self.record_view_effects(encoder, target, time);
            }
            Part::Views => {
                if !self.render_targets.mips_due.is_empty() {
                    passes::mark("mipmaps");
                    self.render_targets.record_mips(encoder, time);
                }
                self.environment.probes(encoder, time);
            }
            Part::Gi => self.record_gi(encoder, time),
            Part::Prepass => {
                passes::mark("depth");
                // With reflections, the prepass also writes each pixel's
                // normal (see `fs_normals`), which the trace's rays leave
                // by: a color target more, and with multisampling the
                // cut-outs in the same pass (their coverage target first).
                let normals = self
                    .screen
                    .ssr
                    .as_ref()
                    .and(targets.ssr.as_ref())
                    .map(|images| images.normals());
                let normal_target = normals.map(|(view, resolve)| wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: resolve,
                    ops: wgpu::Operations {
                        // A zero normal: no surface (the sky, GPU-path
                        // crowds, solid stencil materials).
                        load: wgpu::LoadOp::Clear(crate::render::ssr::NO_NORMAL),
                        store: if resolve.is_some() {
                            wgpu::StoreOp::Discard
                        } else {
                            wgpu::StoreOp::Store
                        },
                    },
                });
                let multisampled = self.samples > 1;
                let coverage_target =
                    (multisampled && normal_target.is_some()).then_some(wgpu::RenderPassColorAttachment {
                        view: &targets.color,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Discard,
                        },
                    });
                let attachments = [coverage_target, normal_target];
                let color_attachments = if multisampled {
                    &attachments[..]
                } else {
                    &attachments[1..]
                };
                let color_attachments = if normals.is_some() { color_attachments } else { &[] };
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("3d depth prepass"),
                    color_attachments,
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &targets.depth,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(super::SCENE_DEPTH_CLEAR),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: self.stencil_ops(Some(true)),
                    }),
                    timestamp_writes: time("depth prepass"),
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_bind_group(0, &self.frame_bind_group, &[]);
                pass.set_bind_group(2, &self.no_scene, &[]);
                if normals.is_some() {
                    self.draw_solid(&mut pass, Kind::PrepassNormals);
                    if multisampled && self.has_cutouts(&self.lists.solid_runs, true) {
                        self.draw_models_view(
                            &mut pass,
                            &self.lists.solid_runs,
                            Kind::PrepassCoverageNormals,
                            &self.instances,
                            0,
                        );
                    }
                    drop(pass);
                } else {
                    self.draw_solid(&mut pass, Kind::Prepass);
                    drop(pass);
                    self.coverage_prepass(
                        encoder,
                        &targets.color,
                        &targets.depth,
                        &self.frame_bind_group,
                        &self.lists.solid_runs,
                        Some(0),
                    );
                }
                // With every solid surface in it, the depth is complete here.
                if self.solid_prepass {
                    self.record_occlusion(encoder, frame);
                }
                if self.screen.velocity_on
                    && !self.screen.motion_kept
                    && let Some(taa) = &targets.velocity
                {
                    // What the image holds after this pass (and the held
                    // items' motion, drawn over it later): the next frame
                    // skips the pass if nothing moves and it is all zeros.
                    self.screen
                        .motion_clear
                        .store(!self.motion_draws(), std::sync::atomic::Ordering::Relaxed);
                    // Motion of the models that moved, over the final depth
                    // (read-only); everything else moves with the camera.
                    passes::mark("motion vectors");
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("3d motion vectors"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &taa.velocity_color,
                            depth_slice: None,
                            resolve_target: taa.resolve(),
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                // Kept for the held items' motion, drawn
                                // over it after the color pass, and with one
                                // sample, where this is the image the later
                                // passes read (nothing resolves into it).
                                store: if self.view_model_motion() || taa.resolve().is_none() {
                                    wgpu::StoreOp::Store
                                } else {
                                    wgpu::StoreOp::Discard
                                },
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &targets.depth,
                            depth_ops: None,
                            stencil_ops: None,
                        }),
                        timestamp_writes: time("motion vectors"),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_bind_group(0, &self.frame_bind_group, &[]);
                    pass.set_bind_group(2, &self.no_scene, &[]);
                    if self.screen.still_motion {
                        self.draw_solid(&mut pass, Kind::VelocityStill);
                    }
                    self.draw_models(&mut pass, &self.lists.moved_runs, Kind::Velocity, self.moved.buffer());
                }
                // The trace first: GTAO's denoise copies its cone's spread.
                if let (Some(ssr), Some(images)) = (&self.screen.ssr, &targets.ssr) {
                    ssr.trace(encoder, images, &time);
                }
                if self.screen.ao_enabled {
                    self.screen
                        .ao
                        .as_ref()
                        .unwrap()
                        .draw(encoder, targets.ao.as_ref().unwrap(), time);
                }
                // The light shafts, once per block of pixels, for every
                // surface drawn from here on to read (see `shafts.rs`).
                if self.screen.shafts_run
                    && let (Some(pass), Some(image)) = (&self.shaft_pass, &targets.shafts)
                {
                    passes::mark("light shafts");
                    pass.record(encoder, image, &self.frame_bind_group, time("light shafts"));
                }
            }
            Part::Opaque => {
                {
                    passes::mark("color");
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("3d opaque"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: self.frame_color(targets).0,
                            depth_slice: None,
                            resolve_target: self.frame_color(targets).1,
                            ops: wgpu::Operations {
                                // Alpha 0 marks the background for the post pass.
                                load: wgpu::LoadOp::Clear(wgpu::Color { a: 0.0, ..clear }),
                                // Without multisampling this is the lit frame itself.
                                store: checks.store(
                                    passes::OPAQUE,
                                    "color",
                                    frame_checks::Kept::Color,
                                    if split || self.samples <= 1 {
                                        wgpu::StoreOp::Store
                                    } else {
                                        wgpu::StoreOp::Discard
                                    },
                                ),
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &targets.depth,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                // Later passes read it (the motion pass,
                                // scene compute passes, screen effects and
                                // depth of field too); without a solid
                                // prepass, it's only complete here.
                                store: checks.store(
                                    passes::OPAQUE,
                                    "color",
                                    frame_checks::Kept::Depth,
                                    if split
                                        // Solid stencil materials write theirs here.
                                        || self.stencil.any()
                                        || self.screen.taa_on
                                        // The motion pass reads it after the frame.
                                        || self.platform_frame_gen.motion_on()
                                        // AMD's frame generator reads it after the frame.
                                        || self.frame_generation
                                        || !self.effects.frame.is_empty()
                                        || !self.effects.target_frame.is_empty()
                                        || !self.lists.scene_computes.is_empty()
                                        || self.post.reads_scene_depth()
                                        || !self.full_prepass()
                                        // The occlusion grid is reduced from it below.
                                        || (!self.solid_prepass && self.occlusion.recording())
                                    {
                                        wgpu::StoreOp::Store
                                    } else {
                                        wgpu::StoreOp::Discard
                                    },
                                ),
                            }),
                            stencil_ops: self.stencil_ops(Some(false)),
                        }),
                        timestamp_writes: time("opaque"),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    let opaque_scene = targets.opaque_scene.as_ref().unwrap_or(&self.no_scene);
                    pass.set_bind_group(0, &self.frame_bind_group, &[]);
                    pass.set_bind_group(2, opaque_scene, &[]);
                    self.draw_solid(&mut pass, Kind::Opaque);
                    if self.atmosphere {
                        pass.set_pipeline(self.sky_pipelines().1);
                        pass.set_bind_group(0, &self.frame_bind_group, &[]);
                        pass.draw(0..3, 0..1);
                        // The sky kit's clouds over the sky.
                        // From above they come later, over what they hide.
                        let behind = self.kit_passes().1 && self.clouds_below.is_none();
                        if let Some(clouds) = self.clouds.as_deref().filter(|_| behind) {
                            clouds.composite(&mut pass);
                        }
                        pass.set_bind_group(2, opaque_scene, &[]);
                    }
                    if !split {
                        self.draw_see_through(&mut pass, textures, opaque_scene);
                        self.draw_debug_lines(&mut pass);
                    }
                    // Last: the held items, over everything (see `view_model.rs`).
                    self.draw_view_model(&mut pass, targets.size, textures, (true, !split));
                }
                // The held items' motion, now that they are in the depth.
                self.record_view_model_motion(encoder, targets, time);
                if let (Some(ssr), Some(images)) = (&self.screen.ssr, &targets.ssr) {
                    ssr.keep(encoder, images);
                }
                if !self.solid_prepass {
                    self.record_occlusion(encoder, frame);
                }
            }
            Part::Transparent => {
                if split {
                    let held_own_pass = self.view_model_see_through_pass();
                    let lit = targets.lit_texture(self.screen.taa_on);
                    passes::mark("scene copy");
                    let refraction = targets.refraction();
                    let copy = refraction.map_or(&targets.scene_texture, |r| &r.texture);
                    encoder.copy_texture_to_texture(lit.as_image_copy(), copy.as_image_copy(), lit.size());
                    if let Some(copy) = &targets.depth_copy {
                        passes::mark("depth copy");
                        copy.record(encoder);
                    }
                    if self.outlines_on() {
                        self.record_outlines(encoder, targets, time("outlines"));
                        if self.copies_outlines() {
                            passes::mark("outlined scene copy");
                            encoder.copy_texture_to_texture(lit.as_image_copy(), copy.as_image_copy(), lit.size());
                        }
                    }
                    if let (Some(image), Some(maker)) = (refraction, &self.render_targets.mip_maker) {
                        passes::mark("refraction mips");
                        maker.record_named(encoder, &image.mips, time, "refraction mips");
                    }
                    passes::mark("color");
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("3d transparent"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: self.frame_color(targets).0,
                            depth_slice: None,
                            resolve_target: self.frame_color(targets).1,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: checks.store(
                                    passes::TRANSPARENT,
                                    "color",
                                    frame_checks::Kept::Color,
                                    if self.samples <= 1 || held_own_pass {
                                        wgpu::StoreOp::Store
                                    } else {
                                        wgpu::StoreOp::Discard
                                    },
                                ),
                            },
                        })],
                        // Read-only depth: the shaders sample it at the same
                        // time. With a see-through stencil writer they sample
                        // its copy, and the stencil is written here.
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &targets.depth,
                            depth_ops: None,
                            stencil_ops: if self.stencil_read_only {
                                None
                            } else {
                                self.stencil_ops(Some(false))
                            },
                        }),
                        timestamp_writes: time("transparent"),
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    pass.set_bind_group(0, &self.frame_bind_group, &[]);
                    let scene = refraction.map_or(&targets.scene, |r| &r.scene);
                    pass.set_bind_group(2, scene, &[]);
                    self.draw_see_through(&mut pass, textures, scene);
                    self.draw_debug_lines(&mut pass);
                    // Held see-through items that use the stencil draw in a
                    // pass of their own, which can write it.
                    self.draw_view_model(&mut pass, targets.size, textures, (false, !held_own_pass));
                    drop(pass);
                    if held_own_pass {
                        self.record_view_model_see_through(encoder, targets, time, textures);
                    }
                    if let Some(mask) = targets.reactive.as_ref().filter(|_| self.masks_reactive()) {
                        passes::mark("reactive mask");
                        mask.record(encoder, time("reactive mask"));
                    }
                }
            }
            Part::Post => self.record_post(encoder, frame),
        }
    }

    /// Starts a depth-only pass into a shadow map: `view` is a sun cascade's
    /// layer (`sun`, timed under that cascade's name) or the light atlas,
    /// cleared first or kept.
    fn begin_shadow_pass<'e>(
        &self,
        encoder: &'e mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        clear: bool,
        sun: bool,
        cascade: usize,
        time: &PassTimer<'_, '_>,
    ) -> wgpu::RenderPass<'e> {
        passes::mark(if sun { "sun shadows" } else { "light shadows" });
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("3d shadows"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations {
                    load: if clear {
                        wgpu::LoadOp::Clear(1.0)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: time(if sun {
                SHADOW_PASSES[cascade.min(SHADOW_PASSES.len() - 1)]
            } else {
                "light shadows"
            }),
            occlusion_query_set: None,
            multiview_mask: None,
        })
    }

    /// Draws shadow view `cascade`'s runs `first..end` into `pass`: a light
    /// view into its tile of the atlas (cleared first when the atlas isn't
    /// cleared whole), and with the first runs the view's instance batches.
    fn draw_shadow_view(&self, pass: &mut wgpu::RenderPass<'_>, cascade: usize, first: u32, end: u32, whole: bool) {
        if cascade >= MAX_CASCADES
            && let Some(&[x, y, side]) = self.lists.light_tiles.get(cascade - MAX_CASCADES)
        {
            pass.set_viewport(x as f32, y as f32, side as f32, side as f32, 0.0, 1.0);
            pass.set_scissor_rect(x, y, side, side);
            if !whole
                && first == 0
                && let Some(tile_clear) = &self.shadows.tile_clear
            {
                pass.set_pipeline(tile_clear);
                pass.draw(0..3, 0..1);
            }
        }
        let offset = (self.shadows.stride * cascade as u64) as u32;
        pass.set_bind_group(0, &self.shadows.bind_group, &[offset]);
        pass.set_bind_group(2, &self.no_scene, &[]);
        let runs = &self.lists.shadow_parts[cascade][first as usize..end as usize];
        self.record_model_parts(
            pass,
            runs.iter().map(|p| (p.run, Drawn::Part(p.part))),
            Kind::Shadow(cascade),
            &self.instances,
        );
        if first == 0 {
            self.draw_models(pass, &[], Kind::Shadow(cascade), &self.instances);
        }
    }

    /// About how much recording `part` costs, in draws: its draws, and a
    /// share for each pass it starts (see [`encoder_groups`]).
    fn part_work(&self, part: Part) -> usize {
        let l = &self.lists;
        match part {
            Part::Prelude => PASS_WORK * (1 + l.computes.len()),
            Part::Shadow { first, end, .. } => PASS_WORK + (end - first) as usize,
            Part::LightViews { first, last } => {
                PASS_WORK + (first..=last).map(|v| l.shadow_parts[v].len()).sum::<usize>()
            }
            // The prepass (and cut-outs' coverage) and the lit pass each draw
            // the view's runs.
            Part::TargetView { index, .. } => l.views.get(index).map_or(0, |(_, runs, _)| PASS_WORK + runs.len()),
            Part::Views => PASS_WORK,
            Part::Gi => 3 * PASS_WORK + l.gi_runs.len() + 2 * l.gi_face_runs.len(),
            // The depth prepass, and the screen-space passes after it.
            Part::Prepass => 3 * PASS_WORK + l.solid_runs.len(),
            Part::Opaque => PASS_WORK + l.solid_runs.len() + l.blended_runs.len(),
            Part::Transparent => PASS_WORK + l.blended_runs.len(),
            // Bloom's chain, the effects and tone mapping: many short passes.
            Part::Post => 12 * PASS_WORK + l.scene_computes.len() * PASS_WORK,
        }
    }

    /// Global illumination's part of the frame (see `gi.rs`): the probe
    /// views' sun shadow map, the views (cut-outs' coverage first, then
    /// lit), and the probes' update from them.
    pub(super) fn record_gi<'t>(&self, encoder: &mut wgpu::CommandEncoder, time: &PassTimer<'_, 't>) {
        let Some(gi) = &self.gi else {
            return;
        };
        if gi.draw_shadow {
            passes::mark("shadows");
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("3d gi shadows"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &gi.shadow().target,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: time("gi shadows"),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let offset = (self.shadows.stride * MAX_SHADOW_VIEWS as u64) as u32;
            pass.set_bind_group(0, &self.shadows.bind_group, &[offset]);
            pass.set_bind_group(2, &self.no_scene, &[]);
            self.draw_model_runs(&mut pass, &self.lists.gi_runs, Kind::Shadow(0), &self.instances);
            if let Some(slot) = self.lists.gi_batch_slot {
                self.draw_static(&mut pass, Kind::Shadow(0), slot);
                self.draw_crowds(&mut pass, Kind::Shadow(0), slot);
            }
        }
        // Each view in its own square of the views image.
        let views = |pass: &mut wgpu::RenderPass<'_>, kind| {
            let size = crate::render::gi::VIEW_SIZE;
            pass.set_bind_group(2, &self.no_scene, &[]);
            for (i, &(start, end)) in self.lists.gi_faces.iter().enumerate() {
                let (x, y) = ((i % 6) as u32 * size, (i / 6) as u32 * size);
                pass.set_viewport(x as f32, y as f32, size as f32, size as f32, 0.0, 1.0);
                pass.set_scissor_rect(x, y, size, size);
                pass.set_bind_group(0, &gi.shadow().face_groups[i], &[]);
                let runs = &self.lists.gi_face_runs[start as usize..end as usize];
                self.record_model_parts(pass, runs.iter().copied(), kind, &self.instances);
                // The batches this view sees: those culled on the GPU in
                // its face direction's slot, the others in its own.
                if let Some(slot) = self.lists.gi_batch_slot {
                    self.draw_static(pass, kind, slot + 1 + i % 6);
                    self.draw_static(pass, kind, slot + crate::three::gi::GI_BATCH_FACES + i);
                    // Crowds in their face direction's view.
                    self.draw_crowds(pass, kind, slot + 1 + i % 6);
                }
            }
        };
        let pass = |encoder: &mut wgpu::CommandEncoder, label, first: bool, timestamps, kind| {
            passes::mark(if first { "cut-out views" } else { "views" });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &gi.views,
                    depth_slice: None,
                    // With one sample the views are the resolved image.
                    resolve_target: (!first && self.samples > 1).then_some(&gi.resolve),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: if !first && self.samples <= 1 {
                            wgpu::StoreOp::Store
                        } else {
                            wgpu::StoreOp::Discard
                        },
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &gi.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: if first {
                            wgpu::LoadOp::Clear(super::SCENE_DEPTH_CLEAR)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: self.stencil_ops(Some(first)),
                }),
                timestamp_writes: timestamps,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            views(&mut pass, kind);
        };
        pass(encoder, "3d gi cut-out views", true, None, Kind::PrepassCoverage);
        pass(encoder, "3d gi views", false, time("gi views"), Kind::Capture);
        let timestamps = time("gi update").map(|t| wgpu::ComputePassTimestampWrites {
            query_set: t.query_set,
            beginning_of_pass_write_index: t.beginning_of_pass_write_index,
            end_of_pass_write_index: t.end_of_pass_write_index,
        });
        gi.update(encoder, timestamps);
    }

    /// A target camera's view is drawn into its render target by two parts
    /// of the frame ([`Part::TargetView`]), submitted in this order: the
    /// depth half, a depth prepass then its cut-outs' coverage (this), and
    /// the color half ([`draw_view_color`](Self::draw_view_color)).
    pub(super) fn draw_view_depth<'t>(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &ViewTarget,
        runs: &[(u32, u32, u32)],
        batch_view: usize,
        time: &PassTimer<'_, 't>,
    ) {
        passes::mark("prepass");
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("3d target camera prepass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &target.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(super::SCENE_DEPTH_CLEAR),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: self.stencil_ops(Some(true)),
                }),
                timestamp_writes: time("target cameras"),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, &target.frame_bind_group, &[]);
            pass.set_bind_group(2, &self.no_scene, &[]);
            self.draw_models_view(&mut pass, runs, Kind::Prepass, &self.instances, batch_view);
        }
        self.coverage_prepass(
            encoder,
            &target.color,
            &target.depth,
            &target.frame_bind_group,
            runs,
            Some(batch_view),
        );
    }

    /// A target camera's lit models and sky over its depth (see
    /// [`draw_view_depth`](Self::draw_view_depth)), then `particles` (its
    /// particles, ribbons and lines, with the textures they read), if any,
    /// and `ctx.debug`'s lines if it draws them.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_view_color<'t>(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        (id, target): (u32, &ViewTarget),
        runs: &[(u32, u32, u32)],
        batch_view: usize,
        (clear, sky): (wgpu::Color, bool),
        time: &PassTimer<'_, 't>,
        particles: Option<(&super::super::particles::ParticleView, &dyn TextureTable)>,
    ) {
        passes::mark("color");
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("3d target camera"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: if self.samples > 1 {
                    &target.color
                } else {
                    &target.resolve
                },
                depth_slice: None,
                resolve_target: (self.samples > 1).then_some(&target.resolve),
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: if self.samples > 1 {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    // Its screen effects read it.
                    store: if target.effects.is_empty() {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
                }),
                stencil_ops: self.stencil_ops(Some(false)),
            }),
            timestamp_writes: time("target cameras"),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &target.frame_bind_group, &[]);
        pass.set_bind_group(2, &self.no_scene, &[]);
        self.draw_models_view(&mut pass, runs, Kind::Opaque, &self.instances, batch_view);
        if self.atmosphere && sky {
            pass.set_pipeline(self.sky_pipelines().1);
            pass.set_bind_group(0, &target.frame_bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        if let Some((view, textures)) = particles {
            // No scene to read: these particles are drawn without softness.
            pass.set_bind_group(2, &self.no_scene, &[]);
            self.particles
                .draw_view(view, &mut pass, textures, self.resources.white);
        }
        // Rain and snow round the target camera, over what it sees (as in
        // the main view): with its own frame, which the particles unbound.
        if let Some(rain) = self.precipitation.as_deref().filter(|p| p.target_has_draws(id)) {
            pass.set_bind_group(0, &target.frame_bind_group, &[]);
            rain.draw_target(&mut pass, id);
        }
        if let Some(lines) = &self.debug_lines {
            lines.draw_target(&mut pass, id);
        }
        // Debug labels on top last, over everything, as on screen.
        if let Some((view, textures)) = particles {
            self.particles.draw_on_top(view, &mut pass, textures);
        }
    }

    /// A target camera's screen effects over its picture, in order, swapping
    /// between its texture and the scratch as the main view's swap between
    /// the lit frame and its scratch. An odd number ends in the scratch,
    /// which is copied back.
    fn record_view_effects(&self, encoder: &mut wgpu::CommandEncoder, target: &ViewTarget, time: &PassTimer<'_, '_>) {
        let Some(images) = target.effect_targets.as_ref().filter(|_| !target.effects.is_empty()) else {
            return;
        };
        let mut in_image = true;
        for &(effect, material) in &target.effects {
            let Some(pipeline) = self
                .effects
                .view_pipelines
                .get(effect as usize)
                .and_then(Option::as_ref)
            else {
                continue;
            };
            let (source, into) = if in_image {
                (&images.of_image, &images.scratch_view)
            } else {
                (&images.of_scratch, &target.resolve)
            };
            passes::mark(if in_image { "effect" } else { "effect back" });
            in_image = !in_image;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("3d target camera effect"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: into,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: time("target camera effects"),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &target.frame_bind_group, &[]);
            pass.set_bind_group(1, self.resources.material(material).base_bind_group(), &[]);
            pass.set_bind_group(2, source, &[]);
            if let Some(dummy) = self.resources.storage_dummy.as_ref() {
                pass.set_bind_group(3, dummy, &[]);
            }
            pass.draw(0..3, 0..1);
        }
        if !in_image {
            passes::mark("effect copy");
            encoder.copy_texture_to_texture(
                images.scratch.as_image_copy(),
                target.image.as_image_copy(),
                images.scratch.size(),
            );
        }
    }

    /// Whether see-through surfaces and particles get a pass of their own
    /// after the opaque one, which binds the scene's color and depth: when
    /// a transparent surface reads the scene behind it, or a soft particle
    /// its depth. With the temporal upscaler always, for its reactive mask.
    #[doc(hidden)]
    pub fn splits_transparent(&self) -> bool {
        self.reads_scene_copy() || self.outlines_on() || self.particles.soft() || self.masks_reactive()
    }

    /// Whether this frame makes the temporal upscaler's reactive mask: it
    /// draws something see-through (`reactive.rs`).
    pub(super) fn masks_reactive(&self) -> bool {
        self.screen.upscale_on && !self.lists.see_through.is_empty()
    }

    /// Whether the scene copy is made again with the outlines on it: for
    /// see-through surfaces that show it, and so that the reactive mask
    /// doesn't take the lines for one.
    pub(super) fn copies_outlines(&self) -> bool {
        self.reads_scene_copy() || self.masks_reactive()
    }

    /// Whether a see-through surface shows what is behind it.
    pub(super) fn reads_scene_copy(&self) -> bool {
        self.targets.as_ref().is_some_and(|t| t.refraction_active) || self.needs_scene()
    }

    /// Whether any camera-visible run, batch level or crowd needs the opaque
    /// image. GPU-culled batches and crowds count before their culling.
    pub(super) fn needs_refraction(&self) -> bool {
        if self.resources.refractors == 0 {
            return false;
        }
        let refracts = |mesh| {
            self.resources.meshes.get(self.base(mesh) as usize).is_some_and(|m| {
                m.parts
                    .iter()
                    .enumerate()
                    .any(|(part, &(_, own))| self.resources.material(self.part_material(mesh, part, own)).refracts)
            })
        };
        self.lists
            .blended_runs
            .iter()
            .any(|&(mesh, _, count)| count > 0 && refracts(mesh))
            || self.static_batches.iter().flatten().any(|batch| {
                batch
                    .levels
                    .iter()
                    .enumerate()
                    .any(|(level, l)| batch.draws(0, level) && refracts(l.mesh.slot()))
            })
            || self.crowds.camera_meshes().any(refracts)
    }

    /// Whether a transparent surface this frame reads the scene behind it.
    pub(super) fn needs_scene(&self) -> bool {
        self.lists
            .runs
            .iter()
            .map(|&(mesh, _, _)| mesh)
            .chain(
                self.static_batches
                    .iter()
                    .flatten()
                    .flat_map(|b| b.levels.iter().map(|l| l.mesh.slot())),
            )
            .chain(self.crowds.camera_meshes())
            .any(|mesh| {
                self.resources.meshes[self.base(mesh) as usize]
                    .parts
                    .iter()
                    .enumerate()
                    .any(|(part, &(_, m))| {
                        let m = self.resources.material(self.part_material(mesh, part, m));
                        m.transparent
                            && (self.screen.ssr_transparent || self.shaders.sets[m.shader as usize].reads_scene)
                    })
            })
    }

    /// The mesh parts of `runs` that `kind` draws, each with its material
    /// and all its models at once.
    /// With multisampling, the cut-out materials' prepass, with alpha to
    /// coverage: a pass of its own, as coverage needs a color target (`color`,
    /// attached but not written; the opaque pass clears it).
    pub(super) fn coverage_prepass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        frame_bind_group: &wgpu::BindGroup,
        runs: &[(u32, u32, u32)],
        batches: Option<usize>,
    ) {
        if !self.has_cutouts(runs, batches.is_some()) {
            return;
        }
        passes::mark("cut-outs");
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("3d cut-out prepass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Discard,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: self.stencil_ops(Some(false)),
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, frame_bind_group, &[]);
        pass.set_bind_group(2, &self.no_scene, &[]);
        if let Some(view) = batches {
            self.draw_models_view(&mut pass, runs, Kind::PrepassCoverage, &self.instances, view);
        } else {
            self.draw_model_runs(&mut pass, runs, Kind::PrepassCoverage, &self.instances);
        }
    }

    pub(super) fn draw_models(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        runs: &[(u32, u32, u32)],
        kind: Kind,
        instances: &wgpu::Buffer,
    ) {
        let view = match kind {
            Kind::Shadow(v) => v + 1,
            _ => 0,
        };
        self.draw_models_view(pass, runs, kind, instances, view);
    }

    pub(super) fn draw_models_view(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        runs: &[(u32, u32, u32)],
        kind: Kind,
        instances: &wgpu::Buffer,
        view: usize,
    ) {
        if runs.as_ptr() == self.lists.solid_runs.as_ptr() && runs.len() == self.lists.solid_runs.len() {
            self.record_model_parts(
                pass,
                self.lists.solid_parts.iter().map(|d| (d.run, Drawn::Part(d.part))),
                kind,
                instances,
            );
        } else if let Some(i) = self
            .lists
            .views
            .iter()
            .position(|(_, r, _)| r.as_ptr() == runs.as_ptr() && r.len() == runs.len())
        {
            self.record_model_parts(
                pass,
                self.lists.view_parts[i].iter().map(|p| (p.run, Drawn::Part(p.part))),
                kind,
                instances,
            );
        } else {
            self.draw_model_runs(pass, runs, kind, instances);
        }
        if kind != Kind::Velocity {
            self.draw_static(pass, kind, view);
        }
        self.draw_crowds(pass, kind, view);
    }

    pub(super) fn draw_model_runs(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        runs: &[(u32, u32, u32)],
        kind: Kind,
        instances: &wgpu::Buffer,
    ) {
        self.record_model_parts(pass, runs.iter().copied().map(|r| (r, Drawn::Whole)), kind, instances);
    }

    fn draw_solid(&self, pass: &mut wgpu::RenderPass<'_>, kind: Kind) {
        self.record_model_parts(
            pass,
            self.lists.solid_parts.iter().map(|d| (d.run, Drawn::Part(d.part))),
            kind,
            &self.instances,
        );
        self.draw_static(pass, kind, 0);
        self.draw_crowds(pass, kind, 0);
    }

    pub(super) fn record_model_parts(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        runs: impl Iterator<Item = (Run, Drawn)>,
        kind: Kind,
        instances: &wgpu::Buffer,
    ) {
        let mut binds = ModelBinds::default();
        let n = self.record_model_parts_bound(pass, runs, kind, instances, &mut binds);
        self.state_counters.add(&n);
    }

    /// [`Self::record_model_parts`] with what the pass has bound so far
    /// (`binds`, kept up to date): only what changes is set. Returns what
    /// it recorded, uncounted.
    pub(super) fn record_model_parts_bound<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'_>,
        runs: impl Iterator<Item = (Run, Drawn)>,
        kind: Kind,
        instances: &'a wgpu::Buffer,
        binds: &mut ModelBinds<'a>,
    ) -> StateChanges {
        let mut n = StateChanges::default();
        // Pipeline lookups, added to the cache's counters once at the end.
        let mut lookups = 0;
        if !binds.started {
            pass.set_vertex_buffer(1, instances.slice(..));
            n.vertex_buffers += 1;
            if let Some(dummy) = &self.resources.storage_dummy {
                pass.set_bind_group(3, dummy, &[]);
                n.bind_groups += 1;
            }
            binds.started = true;
            (binds.dummy_bound, binds.instances_bound) = (true, true);
        }
        let ModelBinds {
            dummy_bound,
            instances_bound,
            pipeline: bound,
            material: bound_material,
            buffers: bound_buffers,
            reference: bound_reference,
            ..
        } = binds;
        for ((mesh, start, models), drawn) in runs {
            let fading = mesh & FADED != 0;
            let mirrored = mesh & MIRRORED != 0;
            let mesh = mesh & !RUN_FLAGS;
            let run_mesh = mesh;
            let posed = (mesh as usize)
                .checked_sub(self.resources.meshes.len())
                .filter(|_| self.material_override(mesh).is_none());
            let mesh = &self.resources.meshes[self.base(mesh) as usize];
            let storage = if let Some((id, count)) = mesh.gpu_buffer {
                let Some(buffer) = self.resources.storage_buffers.get(id as usize).and_then(Option::as_ref) else {
                    continue;
                };
                Some((buffer, count.min(buffer.len)))
            } else {
                None
            };
            let Some((rest, indices)) = mesh.buffers(&self.resources.mesh_arena) else {
                continue;
            };
            // A posed model's corners start at `base` in a buffer shared
            // with other models of its mesh (see `skinning.rs`).
            let (vertices, base) = match posed {
                None => (rest, 0),
                Some(k) => match self.skinning.vertices(k) {
                    Some(v) => v,
                    None => continue,
                },
            };
            // The motion pass also reads where each corner was: a posed
            // model whose pose changed has its last pose posed apart (laid
            // out as this frame's, from the same `base`).
            let previous = match (kind, posed) {
                (Kind::Velocity, Some(k)) => self.skinning.previous_vertices(k).map_or(vertices, |(b, _)| b),
                _ => vertices,
            };
            let mut buffers_set = false;
            let (first_part, parts) = match drawn {
                Drawn::Whole => (0, mesh.parts.as_slice()),
                Drawn::Part(part) => (part, &mesh.parts[part..part + 1]),
                Drawn::Piece { part, .. } => (part as usize, &mesh.parts[part as usize..part as usize + 1]),
            };
            for (index, (range, material)) in parts.iter().enumerate() {
                let part = first_part + index;
                let range = match drawn {
                    Drawn::Piece { first, end, .. } => range.start + first..range.end.min(range.start + end),
                    _ => range.clone(),
                };
                let material = &self.part_material(run_mesh, part, *material);
                let m = self.resources.material(*material);
                // The role for the material's blend in this pass (see
                // `PipelineRole::for_pass`): transparent surfaces are drawn
                // last and cast no shadows.
                let Some(role) = self.draw_role(kind, *material, m) else {
                    continue;
                };
                let shader = &self.shaders.sets[m.shader as usize];
                if kind == Kind::VelocityStill && !still_moves(shader, storage.is_some_and(|(b, _)| b.keeps_past())) {
                    continue;
                }
                // Crossfading instances dither in every pass, once their
                // pipelines are built (see `shaders/ahead.rs`).
                let variant = shader.drawable(
                    ShaderVariant::new(Sides::of(m.double_sided), Instancing::of(fading, storage.is_some()))
                        .facing(mirrored),
                );
                let variant = Self::seen_variant(shader, kind, role, variant);
                lookups += 1;
                let Some(pipeline) = self.draw_pipeline(shader, *material, variant, kind, role) else {
                    continue;
                };
                if *bound != Some(pipeline as *const _) {
                    pass.set_pipeline(pipeline);
                    n.pipelines += 1;
                    *bound = Some(pipeline as *const _);
                }
                if let Some(reference) = self.stencil.reference(*material)
                    && *bound_reference != reference
                {
                    pass.set_stencil_reference(reference);
                    *bound_reference = reference;
                }
                if !buffers_set && *bound_buffers != Some((vertices, indices, previous)) {
                    pass.set_vertex_buffer(0, vertices.slice(..));
                    pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                    n.vertex_buffers += 1;
                    n.index_buffers += 1;
                    if kind == Kind::Velocity {
                        pass.set_vertex_buffer(2, previous.slice(..));
                        n.vertex_buffers += 1;
                    }
                    buffers_set = true;
                    *bound_buffers = Some((vertices, indices, previous));
                }
                if *bound_material != *material {
                    pass.set_bind_group(1, m.bind_group_for(shader.height_slot), &[]);
                    n.bind_groups += 1;
                    *bound_material = *material;
                }
                if let Some((b, count)) = storage {
                    // Each model gets its own draw: its one instance record
                    // (transform and tint) is shared by all `count` instances.
                    if count > 0 {
                        pass.set_bind_group(3, &b.read, &[]);
                        n.bind_groups += 1;
                        (*dummy_bound, *instances_bound) = (false, false);
                        let record = if kind == Kind::Velocity {
                            size_of::<MovedInstance>()
                        } else {
                            size_of::<Instance3D>()
                        } as u64;
                        for model in start..start + models {
                            pass.set_vertex_buffer(
                                1,
                                instances.slice(model as u64 * record..(model as u64 + 1) * record),
                            );
                            pass.draw_indexed(range.clone(), base, 0..count);
                            n.vertex_buffers += 1;
                            n.draws += 1;
                        }
                    }
                } else {
                    if let Some(dummy) = self.resources.storage_dummy.as_ref().filter(|_| !*dummy_bound) {
                        pass.set_bind_group(3, dummy, &[]);
                        n.bind_groups += 1;
                        *dummy_bound = true;
                    }
                    if !*instances_bound {
                        pass.set_vertex_buffer(1, instances.slice(..));
                        n.vertex_buffers += 1;
                        *instances_bound = true;
                    }
                    pass.draw_indexed(range.clone(), base, start..start + models);
                    n.draws += 1;
                }
            }
        }
        self.shaders.cache.counters.looked_up(lookups);
        n
    }
}

/// What the model draws of one pass have bound, so a draw sets only what
/// changed (see [`Renderer3D::record_model_parts_bound`]). The default
/// knows nothing bound yet.
pub(super) struct ModelBinds<'a> {
    /// Whether slot 1 and group 3 were set at least once.
    started: bool,
    /// Whether group 3 holds the dummy and slot 1 the whole instances
    /// (storage meshes and batches change them).
    dummy_bound: bool,
    instances_bound: bool,
    pipeline: Option<*const wgpu::RenderPipeline>,
    material: u32,
    buffers: Option<(&'a wgpu::Buffer, &'a wgpu::Buffer, &'a wgpu::Buffer)>,
    /// The stencil reference (`u32::MAX`: unknown).
    reference: u32,
}

impl Default for ModelBinds<'_> {
    fn default() -> Self {
        Self {
            started: false,
            dummy_bound: false,
            instances_bound: false,
            pipeline: None,
            material: u32::MAX,
            buffers: None,
            reference: u32::MAX,
        }
    }
}

impl ModelBinds<'_> {
    fn new() -> Self {
        Self::default()
    }

    /// Particles, ribbons, lines or text were drawn: they set the
    /// pipeline, group 1 and vertex slot 0, and leave slot 1, group 3 and
    /// the stencil reference as they were.
    fn after_effects(&mut self) {
        (self.pipeline, self.material, self.buffers) = (None, u32::MAX, None);
    }
}

impl Renderer3D {
    /// The main view's see-through draws, far to near together (with the
    /// frame bound at group 0 and the scene at group 2): `see_through`
    /// in order (see `draw_order.rs`), then the 3D text. What one entry
    /// leaves bound, the next one does not set again.
    fn draw_see_through(&self, pass: &mut wgpu::RenderPass<'_>, textures: &dyn TextureTable, scene: &wgpu::BindGroup) {
        use super::draw_order::SeeThrough;
        let (runs, white) = (&self.lists.blended_runs, self.resources.white);
        let (mut n, mut effects) = (StateChanges::default(), StateChanges::default());
        let mut models = ModelBinds::new();
        let mut batches = super::instances::BatchBinds::default();
        let mut bound = crate::render::particles::EffectBinds::default();
        // Whether group 0 holds the frame (the effects bind their camera there).
        let mut frame = true;
        let rebind_frame = |pass: &mut wgpu::RenderPass<'_>, n: &mut StateChanges, frame: &mut bool| {
            if !*frame {
                pass.set_bind_group(0, &self.frame_bind_group, &[]);
                n.bind_groups += 1;
                *frame = true;
            }
        };
        for &entry in &self.lists.see_through {
            match entry {
                SeeThrough::Models(first, end) => {
                    rebind_frame(pass, &mut n, &mut frame);
                    let drawn = runs[first as usize..end as usize].iter().map(|&r| (r, Drawn::Whole));
                    n += self.record_model_parts_bound(pass, drawn, Kind::Transparent, &self.instances, &mut models);
                    bound = Default::default();
                    batches.after_models();
                }
                SeeThrough::Batch {
                    batch,
                    level,
                    start,
                    count,
                } => {
                    rebind_frame(pass, &mut n, &mut frame);
                    n += self.draw_see_through_stretch(
                        pass,
                        &mut batches,
                        Kind::Transparent,
                        batch as usize,
                        level as usize,
                        (start, count),
                    );
                    bound = Default::default();
                    models = ModelBinds::new();
                }
                SeeThrough::Unsorted => {
                    rebind_frame(pass, &mut n, &mut frame);
                    n += self.draw_static_counted(pass, Kind::Transparent, 0, false);
                    n += self.draw_crowds_counted(pass, Kind::Transparent, 0);
                    bound = Default::default();
                    models = ModelBinds::new();
                    batches = super::instances::BatchBinds::default();
                }
                SeeThrough::Strips(first, end) => {
                    let e = self
                        .particles
                        .draw_strips(pass, textures, white, first..end, &mut bound);
                    (n, effects) = (n + e, effects + e);
                    frame = false;
                    models.after_effects();
                    batches.after_effects();
                }
                SeeThrough::Particles(first, end) => {
                    let e = self
                        .particles
                        .draw_particles(pass, textures, white, first..end, &mut bound);
                    (n, effects) = (n + e, effects + e);
                    frame = false;
                    models.after_effects();
                    batches.after_effects();
                }
                SeeThrough::Clouds => {
                    let Some(clouds) = self.clouds.as_deref().filter(|_| self.kit_passes().1) else {
                        continue;
                    };
                    rebind_frame(pass, &mut n, &mut frame);
                    clouds.composite_above(pass);
                    // Their pipeline has no scene group.
                    pass.set_bind_group(2, scene, &[]);
                    n.pipelines += 1;
                    n.bind_groups += 2;
                    bound = Default::default();
                    models = ModelBinds::new();
                    batches = super::instances::BatchBinds::default();
                }
            }
        }
        // Rain and snow round the camera, nearest of all: over the
        // see-through surfaces (see `precipitation.rs`).
        if let Some(rain) = self.precipitation.as_deref().filter(|p| p.has_draws()) {
            rebind_frame(pass, &mut n, &mut frame);
            rain.draw(pass);
            n.pipelines += 1;
            n.bind_groups += 1;
            bound = Default::default();
        }
        let e = self.particles.draw_text(pass, textures, &mut bound);
        (n, effects) = (n + e, effects + e);
        if self.resources.in_front > 0 {
            n += self.draw_in_front(pass);
        }
        self.state_counters.add(&n);
        self.see_through_counters.add(&n);
        self.particle_counters.add(&effects);
    }

    /// What shows through the rest of the scene ([`crate::three::InFront`]):
    /// the see-through list's models and batches with such a material, once
    /// more in its order (far to near), over everything drawn so far. Of
    /// each entry first what is hidden, then what is in the open.
    fn draw_in_front(&self, pass: &mut wgpu::RenderPass<'_>) -> StateChanges {
        use super::draw_order::SeeThrough;
        let mut n = StateChanges::default();
        pass.set_bind_group(0, &self.frame_bind_group, &[]);
        n.bind_groups += 1;
        for &entry in &self.lists.see_through {
            match entry {
                SeeThrough::Models(first, end) => {
                    for &run in &self.lists.blended_runs[first as usize..end as usize] {
                        if !self.shows_through(run.0) {
                            continue;
                        }
                        let mut models = ModelBinds::new();
                        for kind in [Kind::Covered, Kind::InFront] {
                            let run = std::iter::once((run, Drawn::Whole));
                            n += self.record_model_parts_bound(pass, run, kind, &self.instances, &mut models);
                        }
                    }
                }
                SeeThrough::Batch {
                    batch,
                    level,
                    start,
                    count,
                } => {
                    let mut batches = super::instances::BatchBinds::default();
                    for kind in [Kind::Covered, Kind::InFront] {
                        n += self.draw_see_through_stretch(
                            pass,
                            &mut batches,
                            kind,
                            batch as usize,
                            level as usize,
                            (start, count),
                        );
                    }
                }
                SeeThrough::Unsorted => {
                    for kind in [Kind::Covered, Kind::InFront] {
                        n += self.draw_static_counted(pass, kind, 0, false);
                    }
                    n += self.draw_crowds_counted(pass, Kind::InFront, 0);
                }
                SeeThrough::Strips(..) | SeeThrough::Particles(..) | SeeThrough::Clouds => {}
            }
        }
        n
    }

    /// Whether a run draws any part with a material that shows through
    /// what is before it.
    fn shows_through(&self, mesh: u32) -> bool {
        self.resources.meshes[self.base(mesh) as usize]
            .parts
            .iter()
            .enumerate()
            .any(|(part, &(_, m))| self.resources.material(self.part_material(mesh, part, m)).in_front != InFront::No)
    }

    /// `ctx.debug`'s 3D lines, last in the pass that draws the particles.
    fn draw_debug_lines(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(lines) = &self.debug_lines {
            lines.draw(pass);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ENCODER_WORK, MAX_ENCODERS, Part, encoder_groups};

    fn shadows(n: usize) -> Vec<Part> {
        (0..n)
            .map(|cascade| Part::Shadow {
                cascade,
                first: 0,
                end: 0,
            })
            .collect()
    }

    /// Each group's parts, as ranges of `parts`.
    fn groups(parts: &[Part], work: &[usize], cores: usize) -> Vec<std::ops::Range<usize>> {
        let index = |p: &Part| match p {
            Part::Shadow { cascade, .. } => *cascade,
            _ => unreachable!(),
        };
        let (ends, n) = encoder_groups(parts, |p| work[index(p)], cores);
        (0..n).map(|g| if g == 0 { 0 } else { ends[g - 1] }..ends[g]).collect()
    }

    #[test]
    fn a_small_frame_is_recorded_into_one_encoder() {
        let parts = shadows(6);
        assert_eq!(groups(&parts, &[10; 6], 8), vec![0..6]);
        assert_eq!(groups(&parts, &[ENCODER_WORK / 6; 6], 8), vec![0..6]);
    }

    #[test]
    fn a_busy_frame_is_split_into_groups_of_about_equal_work_in_order() {
        let parts = shadows(2 * MAX_ENCODERS);
        let work = [ENCODER_WORK; 2 * MAX_ENCODERS];
        let g = groups(&parts, &work, 2 * MAX_ENCODERS);
        assert_eq!(g.len(), MAX_ENCODERS);
        // Consecutive and covering every part once, in order.
        assert_eq!(g[0].start, 0);
        assert_eq!(g[g.len() - 1].end, parts.len());
        assert!(g.windows(2).all(|w| w[0].end == w[1].start && !w[0].is_empty()));
        assert!(g.iter().all(|r| r.len() == 2), "{g:?}");
        // One big part with small ones around it: the big one is a group
        // of its own, the small ones share.
        let parts = shadows(8);
        let work = [20, 20, 3 * ENCODER_WORK, 20, 20, 20, 20, 20];
        let g = groups(&parts, &work, 16);
        assert!(
            g.contains(&(2..3)) || g.iter().any(|r| r.contains(&2) && r.len() <= 2),
            "{g:?}"
        );
        assert!(g.len() <= MAX_ENCODERS);
    }

    #[test]
    fn no_more_encoders_than_cores() {
        let parts = shadows(8);
        assert_eq!(groups(&parts, &[ENCODER_WORK; 8], 2).len(), 2);
        assert_eq!(groups(&parts, &[ENCODER_WORK; 8], 1), vec![0..8]);
        assert_eq!(groups(&parts, &[ENCODER_WORK; 8], 0), vec![0..8]);
    }
}
