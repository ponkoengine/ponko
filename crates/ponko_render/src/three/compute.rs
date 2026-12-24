//! Compute passes: a game's WGSL run on the GPU once per texel of a render
//! target each frame, for simulations kept in textures (snow and mud
//! trails, wet ground, ripples, heat, fog of war).

use super::Material;
use super::target::RenderTarget;

/// A compute pass shader, made with `Graphics::load_compute` or
/// `Graphics::create_compute`; a cheap handle. Run it by adding a
/// [`ComputePass`] to [`RenderPasses::compute`](crate::render::RenderPasses::compute).
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// let melt = ctx.gfx.load_compute("compute/melt.wgsl");
/// let snow = ctx.gfx.create_render_target(512, 512);
/// ctx.scene3d.passes.compute.push(ponko::render::ComputePass::new(melt, snow));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(C)] // shared with C/C++ (`PonkoCompute`)
pub struct Compute {
    #[doc(hidden)]
    pub id: u32,
}

/// One entry of [`RenderPasses::compute`](crate::render::RenderPasses::compute) or
/// [`RenderPasses::scene_compute`](crate::render::RenderPasses::scene_compute): a
/// shader, the render target (or [`GpuBuffer`]) it updates, and a material
/// whose custom values and textures it reads.
///
/// **Stages.** The list it is in decides when it runs, once per frame, in
/// list order:
/// - `compute_passes`: before anything is drawn. This frame's materials,
///   target cameras, target effects and screen effects see its result; its
///   shader sees no scene (`scene_color` is black).
/// - `scene_compute_passes`: after the opaque and transparent surfaces and
///   temporal antialiasing, before target effects, screen effects, bloom
///   and tone mapping. Its shader reads this frame's lit image and depth
///   (`scene_color`, `scene_position`, `scene_distance`, at a pixel of the
///   frame: `frame.screen.xy` is its size). Target effects and screen
///   effects see its result this frame; materials, target cameras and
///   `compute_passes` see last frame's.
///
/// **Resources.** A pass declares what it writes (its `target` or `buffer`)
/// and reads (its material's textures, its own target through `c.value` and
/// `cell_at`, and the scene at the scene stage). It updates its target in
/// place: a later pass writing the same target (a compute pass of either
/// stage) reads what it left. A [`TargetCamera`](crate::render::TargetCamera)
/// or [`TargetEffect`](crate::render::TargetEffect) instead replaces all of
/// its target, so it can't come after another writer of that target in the
/// frame: one result would be lost. Such a pair never runs: the target
/// effect is skipped, or, under a target camera, the compute pass, with a
/// warning naming the pass and the render target. A scene compute pass
/// after a target camera reads the camera's picture, which is allowed. GPU
/// buffers are always updated in place, in stage and list order.
///
/// **GPUs without compute shaders** (WebGL2,
/// [`GpuFeature::Compute`](crate::render::GpuFeature::Compute) not
/// [available](crate::render::GpuCapabilities::available)): a texture
/// pass runs as a fragment pass, at both stages, with the same results
/// (within 16-bit float rounding). The engine draws the same `compute`
/// function over a scratch texture the size of the target, one fragment
/// per texel, reading the target as it was, then draws the scratch
/// texture back into the target: the game's code and `cfg`s don't change,
/// but the shader must be portable (see
/// `Graphics::create_compute`), or
/// making it there returns an error naming what isn't. Mipmapped targets
/// get their levels, and `Graphics::read_render_target`
/// reads the result, as on the compute path. It costs one more full-screen
/// draw per pass. Buffer passes need storage buffers, which WebGL2 lacks:
/// making one succeeds (so the same game runs), warns once that it is
/// skipped there, and it does nothing; the rest of the frame draws as
/// without it.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, trails: ponko::render::Compute, snow: ponko::render::RenderTarget, player: Vec3) {
/// let feet = ctx.gfx.create_material(
///     ponko::render::MaterialDesc::default().with_custom([player.extend(0.5), Vec4::ZERO, Vec4::ZERO, Vec4::ZERO]),
/// );
/// ctx.scene3d.passes.compute.push(ponko::render::ComputePass::new(trails, snow).with_material(feet));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComputePass {
    /// The shader.
    pub compute: Compute,
    /// What it updates: made by `Graphics::create_render_target`.
    /// Unused (and `RenderTarget::NONE`) when `buffer` is set.
    pub target: RenderTarget,
    /// Storage buffer target, instead of `target`, when present.
    pub buffer: Option<GpuBuffer>,
    /// Where its values and textures come from. `None`: the default
    /// material (all custom values 0).
    pub material: Option<Material>,
}

impl ComputePass {
    /// Runs `fn update(i: u32)` once per buffer element, in groups of 64.
    /// The shader can read and write `items[i]` and read `frame` and `material`.
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, c: ponko::render::Compute) {
    /// let b = ctx.gfx.create_gpu_buffer(64, &[]);
    /// ctx.scene3d.passes.compute.push(ponko::render::ComputePass::for_buffer(c, b));
    /// # }
    pub fn for_buffer(compute: Compute, buffer: GpuBuffer) -> Self {
        Self {
            compute,
            target: RenderTarget::from_texture(crate::texture::Texture::new(u32::MAX, 0, 0)),
            buffer: Some(buffer),
            material: None,
        }
    }

    /// Runs `compute` on `target` with no values of its own.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, c: ponko::render::Compute, t: ponko::render::RenderTarget) {
    /// ctx.scene3d.passes.compute.push(ponko::render::ComputePass::new(c, t));
    /// # }
    /// ```
    #[must_use]
    pub fn new(compute: Compute, target: RenderTarget) -> Self {
        Self {
            compute,
            target,
            buffer: None,
            material: None,
        }
    }

    /// The same, reading its values and textures from `material`; change
    /// them with `Graphics::update_material` to steer the simulation.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(c: ponko::render::Compute, t: ponko::render::RenderTarget, m: ponko::render::Material) {
    /// let pass = ponko::render::ComputePass::new(c, t).with_material(m);
    /// # }
    /// ```
    #[must_use]
    pub fn with_material(self, material: Material) -> Self {
        Self {
            material: Some(material),
            ..self
        }
    }
}

/// A GPU array of `vec4<f32>`. Empty initial data creates zeroed elements.
///
/// **WebGL2** has no storage buffers: the handle works, but no GPU copy is
/// made, compute passes using buffers do nothing, and
/// `Graphics::set_mesh_gpu_buffer` panics with a fix (see
/// [`GpuFeature::StorageBuffers`](crate::render::GpuFeature::StorageBuffers)).
/// ```
/// # use ponko::prelude::*;
/// Game::new("buffers", 1, 1).run_headless_with(0, |ctx| {
///     let b = ctx.gfx.create_gpu_buffer(128, &[]);
///     ctx.gfx.write_gpu_buffer(b, 0, &[Vec4::ONE]);
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(C)]
pub struct GpuBuffer {
    #[doc(hidden)]
    pub id: u32,
}
impl GpuBuffer {
    /// Its slot in the engine's buffer table and the renderer: the id
    /// without its generation.
    #[inline]
    #[doc(hidden)]
    pub fn slot(self) -> u32 {
        self.id & super::SLOT_MASK
    }
}
