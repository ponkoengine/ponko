//! Screen effects: a game's WGSL run over the whole lit 3D frame, before
//! bloom and tone mapping (sun shafts, underwater, heat haze, outlines).

use super::Material;
use super::target::RenderTarget;

/// A screen effect shader, made with `Graphics::load_effect` or
/// `Graphics::create_effect`; a cheap handle. Run it by adding a
/// [`ScreenEffect`] to [`RenderPasses::effects`](crate::render::RenderPasses::effects).
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// let underwater = ctx.gfx.load_effect("effects/underwater.wgsl");
/// ctx.scene3d.passes.effects.push(ponko::d3::ScreenEffect::new(underwater));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(C)] // shared with C/C++ (`PonkoEffect`)
pub struct Effect {
    #[doc(hidden)]
    pub id: u32,
}

/// One effect in [`RenderPasses::effects`](crate::render::RenderPasses::effects): its shader, and a
/// material whose custom values and textures the shader reads
/// (`material.custom[0]` to `[3]`, `custom_texture0`, ...).
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx, tint: ponko::d3::Effect) {
/// let strength = ctx.gfx.create_material(ponko::render::MaterialDesc::default().with_custom([vec4(0.5, 0.0, 0.0, 0.0), Vec4::ZERO, Vec4::ZERO, Vec4::ZERO]));
/// ctx.scene3d.passes.effects.push(ponko::d3::ScreenEffect::new(tint).with_material(strength));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenEffect {
    /// The shader.
    pub effect: Effect,
    /// Where its values and textures come from. `None`: the default
    /// material (all custom values 0).
    pub material: Option<Material>,
}

impl ScreenEffect {
    /// Runs `effect` with no values of its own.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, e: ponko::d3::Effect) {
    /// ctx.scene3d.passes.effects.push(ponko::d3::ScreenEffect::new(e));
    /// # }
    /// ```
    #[must_use]
    pub fn new(effect: Effect) -> Self {
        Self { effect, material: None }
    }

    /// The same, reading its values and textures from `material`; change
    /// them with `Graphics::update_material` to animate the effect.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(e: ponko::d3::Effect, m: ponko::render::Material) {
    /// let fx = ponko::d3::ScreenEffect::new(e).with_material(m);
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

/// One entry of [`RenderPasses::target_effects`](crate::render::RenderPasses::target_effects): an
/// effect shader run over the lit 3D frame that writes its result into a
/// render target of its own, leaving the frame unchanged.
///
/// It reads the frame as a [`ScreenEffect`] does (`p.color`, `p.world`,
/// `p.distance`, `p.sky`, `scene_color`, `scene_position`) and writes `effect(p)`
/// into each texel of `target`. A target of another size reads the frame at
/// the matching point (the nearest pixel, no filtering): a small target is a
/// cheap, coarse copy.
///
/// **When it runs.** Once per frame, after the opaque and transparent
/// surfaces and temporal antialiasing, and before [`RenderPasses::effects`](crate::render::RenderPasses::effects),
/// bloom and tone mapping. Target effects run in list order. So in one frame:
/// - screen effects (and later target effects) that sample `target` see
///   this frame's result;
/// - materials, target cameras and compute passes of both stages
///   ([`RenderPasses::compute`](crate::render::RenderPasses::compute),
///   [`RenderPasses::scene_compute`](crate::render::RenderPasses::scene_compute)), which
///   run earlier, see the one from the frame before (all 0 at first).
///
/// **Resources.** `target` is a [`RenderTarget`](crate::render::RenderTarget), made by
/// `Graphics::create_render_target`. Its whole contents are replaced each frame. The
/// game owns it and keeps it until it stops using it; the engine only writes
/// it. These entries can't run, and are skipped with a warning naming the
/// entry and the render target: one whose material samples its own `target`
/// (one pass can't read and write the same texture), and one whose `target`
/// something else wrote earlier in the frame (a compute pass, a target
/// camera or an earlier target effect), whose result it would replace.
/// Without a 3D scene nothing runs.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// // A quarter-size map of how far each pixel is, for a later effect to blur.
/// let far = ctx.gfx.create_effect("far", "fn effect(p: Pixel) -> vec3<f32> { return vec3<f32>(p.distance); }");
/// let depth = ctx.gfx.create_render_target(320, 180);
/// ctx.scene3d.passes.target_effects.push(ponko::render::TargetEffect::new(far, depth));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetEffect {
    /// The shader, made like a screen effect's.
    pub effect: Effect,
    /// What it writes: made by `Graphics::create_render_target`.
    pub target: RenderTarget,
    /// Where its values and textures come from. `None`: the default
    /// material (all custom values 0).
    pub material: Option<Material>,
}

impl TargetEffect {
    /// Runs `effect` into `target` with no values of its own.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, e: ponko::d3::Effect, t: ponko::render::RenderTarget) {
    /// ctx.scene3d.passes.target_effects.push(ponko::render::TargetEffect::new(e, t));
    /// # }
    /// ```
    #[must_use]
    pub fn new(effect: Effect, target: RenderTarget) -> Self {
        Self {
            effect,
            target,
            material: None,
        }
    }

    /// The same, reading its values and textures from `material`.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(e: ponko::d3::Effect, t: ponko::render::RenderTarget, m: ponko::render::Material) {
    /// let pass = ponko::render::TargetEffect::new(e, t).with_material(m);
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
