//! Render targets: textures a [`TargetCamera`] draws the 3D world into,
//! read by materials (mirrors, water reflections, security cameras,
//! portals). A [`RenderTarget`] is its own handle type, so a plain texture
//! can't be handed to what writes one.

use crate::error::OrPanic as _;
use glam::{Mat4, Quat, Vec2, Vec3, Vec4};

use super::{Camera3D, Mesh, ScreenEffect};
use crate::camera::RenderLayers;
use crate::color::Color;
use crate::gfx::Graphics;
use crate::texture::Texture;

/// A texture the GPU draws into (feature `3d`): made by
/// [`Graphics::create_render_target`](crate::gfx::Graphics::create_render_target),
/// written by [`TargetCamera`]s, [`ComputePass`](crate::render::ComputePass)es,
/// [`TargetEffect`](crate::render::TargetEffect)s and 3D UI panels, and read
/// like any texture through [`texture`](Self::texture).
///
/// It is its own handle type: what writes a render target takes a
/// `RenderTarget`, so handing it a texture loaded from a file is a compile
/// error, not a pass skipped at run time. It is the [`Texture`] it wraps
/// and nothing more: the same size and layout, and
/// [`texture`](Self::texture) costs nothing. Check it with
/// [`Ctx::is_live`](crate::ctx::Ctx::is_live) and release it with
/// [`Ctx::free`](crate::ctx::Ctx::free), like every handle.
///
/// ```
/// # use ponko::prelude::*;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let mirror = ctx.gfx.create_render_target(256, 128);
///     ctx.scene3d.passes.target_cameras.push(ponko::render::TargetCamera::new(ctx.scene3d.camera, mirror));
///     // A material shows it as a texture.
///     let glass = ctx.gfx.create_material(ponko::render::MaterialDesc::default().with_texture(mirror.texture()));
///     assert_eq!(mirror.texture().size(), mirror.size());
///     assert!(ctx.is_live(mirror) && ctx.is_live(glass));
///     ctx.free(mirror);
///     assert!(!ctx.is_live(mirror));
/// });
/// ```
///
/// A texture is not a render target:
///
/// ```compile_fail,E0308
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// let crab = ctx.gfx.load_texture("crab.png");
/// let camera = ponko::render::TargetCamera::new(ctx.scene3d.camera, crab);
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct RenderTarget {
    pub(crate) texture: Texture,
}

impl RenderTarget {
    /// The engine's own targets and the C API's: `texture` must be a render
    /// target (or the engine's placeholder for a buffer pass).
    pub(crate) const fn from_texture(texture: Texture) -> Self {
        Self { texture }
    }

    /// The target as a texture, for whatever reads it: a material, a
    /// sprite, `ctx.gfx.draw`. Free: it is the same handle.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let screen = ctx.gfx.create_render_target(64, 32);
    ///     let monitor = ponko::render::MaterialDesc::color(Color::BLACK).with_emissive_map(screen.texture());
    ///     assert_eq!(monitor.emissive_map, Some(screen.texture()));
    /// });
    /// ```
    #[must_use]
    #[inline]
    pub const fn texture(self) -> Texture {
        self.texture
    }

    /// Width in pixels.
    #[must_use]
    #[inline]
    pub fn width(&self) -> u32 {
        self.texture.width()
    }

    /// Height in pixels.
    #[must_use]
    #[inline]
    pub fn height(&self) -> u32 {
        self.texture.height()
    }

    /// Size in pixels as a vector.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let target = ctx.gfx.create_render_target(64, 32);
    ///     assert_eq!(target.size(), vec2(64.0, 32.0));
    /// });
    /// ```
    #[must_use]
    #[inline]
    pub fn size(&self) -> glam::Vec2 {
        self.texture.size()
    }
}

/// A camera drawing the 3D world into a render target each frame, before
/// the main view: one entry of [`RenderPasses::target_cameras`](crate::render::RenderPasses::target_cameras).
///
/// The target holds the lit scene with its sky and fog, as linear HDR
/// light, before screen effects, bloom and tone mapping. It uses the main
/// view's shadows. Transparent models aren't drawn into it; particles,
/// trails and lines are (sorted and facing this camera), unless its
/// camera's [`particles`](crate::d3::Camera::particles) is off, but
/// without [`softness`](crate::d3::ParticleSettings::softness). So is
/// `ctx.debug`'s 3D drawing, while it draws particles or its camera's
/// [`debug_draw`](crate::d3::Camera::debug_draw) says so
/// ([`with_debug_draw`](Self::with_debug_draw)).
///
/// What else is its own:
/// - [`cull_box`](Self::cull_box): only what reaches into a box in the
///   world is drawn (a room seen in a mirror, a reflection of one shore);
/// - [`clear`](Self::clear): a background colour instead of the main view's
///   clear colour and sky (transparent for an item icon);
/// - [`effects`](Self::effects): [`ScreenEffect`]s run over its picture
///   after it is drawn, in order, each reading what the one before left
///   (night vision on a security camera). The main view's
///   [`RenderPasses::effects`](crate::render::RenderPasses::effects) are
///   never applied to it.
///
/// The engine's own screen-space and display effects are the main view's:
/// target cameras have no jitter, TAA, ambient occlusion or screen-space
/// reflections, and their pictures get bloom, exposure and tone mapping
/// when the main view shows them, not before. Game screen effects keep no
/// history from one frame to the next, so a target camera needs none for
/// them. Each draw clears and replaces the target's color and depth.
/// Changing MSAA recreates their attachments before the next draw.
///
/// ```no_run
/// # use ponko::prelude::*;
/// # fn f(ctx: &mut Ctx) {
/// let screen = ctx.gfx.create_render_target(512, 512);
/// let mut camera = ctx.scene3d.camera;
/// camera.position = vec3(0.0, 10.0, 0.0);
/// camera.look_at(Vec3::ZERO);
/// ctx.scene3d.passes.target_cameras.push(ponko::render::TargetCamera::new(camera, screen));
/// // A monitor showing it: a material with the target as its texture.
/// let monitor = ctx.gfx.create_material(
///     ponko::render::MaterialDesc::color(Color::BLACK).with_emissive_map(screen.texture()).with_emissive(Color::WHITE),
/// );
/// # }
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TargetCamera {
    /// Where it looks from. Its aspect ratio follows the target's size.
    pub camera: Camera3D,
    /// Made by [`Graphics::create_render_target`](crate::gfx::Graphics::create_render_target).
    pub target: RenderTarget,
    /// Only what lies on the front of this plane is drawn: `(normal, d)`,
    /// keeping points where `normal.dot(p) + d >= 0`. For reflections,
    /// which mustn't show what's below the mirror. It costs nothing: the
    /// camera's near plane is tilted onto it.
    pub clip_plane: Option<Vec4>,
    /// Only models whose bounds reach into this box in the world, `(min,
    /// max)`, are drawn: a model is kept when its bounding sphere touches
    /// the box. Models, LOD groups and terrain tiles are tested one by one;
    /// instance batches by their box (and their cells on the CPU path);
    /// crowds whole. Particles, trails, lines and the sky aren't culled by
    /// it. `None`: everything in view.
    pub cull_box: Option<(Vec3, Vec3)>,
    /// Only models seen in this part of its view are drawn: `(min, max)`
    /// in its normalized view, from `(-1, -1)` at the bottom left to
    /// `(1, 1)` at the top right. For a planar reflection, whose picture is
    /// read only where the mirror is on the screen: the culling frustum is
    /// cropped to that rectangle, the picture keeps its size. Models, LOD
    /// groups and terrain tiles are tested against it; instance batches,
    /// crowds, particles and the sky aren't. `None`: the whole view.
    pub cull_rect: Option<(Vec2, Vec2)>,
    /// The background where nothing is drawn: this colour (its alpha too)
    /// instead of the main view's clear colour and sky. `None`: the main
    /// view's.
    pub clear: Option<Color>,
    /// Screen effects over its picture, after it is drawn and before
    /// anything reads it, in order. Each reads the target camera's picture
    /// and depth (`p.color`, `p.world`, `p.distance`, `scene_color`, ...)
    /// as a main-view effect reads the frame. Empty: none, at no cost.
    pub effects: Vec<ScreenEffect>,
    /// Meshes it draws in place of others, for a cheaper picture than the
    /// main view's: where a [`Model`](crate::render::Model) shows `from`,
    /// this camera draws `to`, or leaves the model out for `None` (a
    /// mirror showing a coarser level of each plant, or no small plants at
    /// all). Each `from` once. Models only: LOD groups, terrain, instance
    /// batches and crowds draw as they are. Empty: every model as it is,
    /// at no cost.
    pub mesh_swaps: Vec<(Mesh, Option<Mesh>)>,
    /// Models on any of these [`RenderLayers`] whose bounds lie wholly
    /// further than this distance from the camera aren't drawn by it (as
    /// Unity's per-layer cull distances): a mirror can show the trees
    /// near it and leave the far ones to the sky and the fog. Models only,
    /// as `mesh_swaps`. `None`: the far plane alone.
    pub layer_reach: Option<(RenderLayers, f32)>,
    /// Collected but not drawn: the camera's view keeps what it sees up to
    /// date with the world (as a drawn camera's does from frame to frame),
    /// without a GPU pass. The first frame a camera draws collects its view
    /// from scratch, which in a world of tens of thousands of models takes
    /// several times a normal frame's collection, and so does a camera that
    /// draws again after the world changed a lot meanwhile. A game whose
    /// camera switches on later (a planar reflection whose surface comes
    /// into view) pushes it with this set while it is hidden, from loading
    /// on, and the frame it shows costs no more than the next. Costs only
    /// what changed in the world's plain models since the last frame (and a
    /// cull of what is kept when the camera moved): what any drawn frame
    /// works out from scratch (level of detail picks, terrain tiles,
    /// skinned models, lights, particles, decals) waits until the camera
    /// draws. `false` by default.
    pub collect_only: bool,
}

impl TargetCamera {
    /// Its camera, as wide as its target.
    pub(crate) fn eye(&self) -> Camera3D {
        let mut eye = self.camera;
        eye.set_viewport(glam::Vec2::new(self.target.width() as f32, self.target.height() as f32));
        eye
    }

    /// `camera` drawing into `target`, with no clip plane.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let target = ctx.gfx.create_render_target(256, 256);
    /// ctx.scene3d.passes.target_cameras.push(ponko::render::TargetCamera::new(ctx.scene3d.camera, target));
    /// # }
    /// ```
    #[must_use]
    pub fn new(camera: Camera3D, target: RenderTarget) -> Self {
        Self {
            camera,
            target,
            clip_plane: None,
            cull_box: None,
            cull_rect: None,
            clear: None,
            effects: Vec::new(),
            mesh_swaps: Vec::new(),
            layer_reach: None,
            collect_only: false,
        }
    }

    /// The same camera, drawing `to` where a model shows `from` (`None`:
    /// leaving it out), see [`mesh_swaps`](Self::mesh_swaps).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("Lake", 640, 360).run_headless_with(0, |ctx| {
    ///     let reflection = ctx.gfx.create_render_target(320, 180);
    ///     let material = ctx.gfx.default_material();
    ///     let fine = ctx.gfx.create_mesh(&ponko::render::MeshData::cube(1.0), material);
    ///     let coarse = ctx.gfx.create_mesh(&ponko::render::MeshData::cube(1.0), material);
    ///     // The mirror shows the coarse level where the view shows the fine one.
    ///     let camera = ponko::render::TargetCamera::new(ctx.scene3d.camera, reflection)
    ///         .with_mesh_swaps([(fine, Some(coarse))]);
    ///     assert_eq!(camera.mesh_swaps, vec![(fine, Some(coarse))]);
    /// });
    /// ```
    #[must_use]
    pub fn with_mesh_swaps(mut self, swaps: impl IntoIterator<Item = (Mesh, Option<Mesh>)>) -> Self {
        self.mesh_swaps = swaps.into_iter().collect();
        self
    }

    /// The same camera, leaving out models on `layers` past `distance`
    /// (see [`layer_reach`](Self::layer_reach)).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// use ponko::camera::RenderLayers;
    /// Game::new("Lake", 640, 360).run_headless_with(0, |ctx| {
    ///     let reflection = ctx.gfx.create_render_target(320, 180);
    ///     // Plants on layer 3 show in the mirror out to 500 units.
    ///     let camera = ponko::render::TargetCamera::new(ctx.scene3d.camera, reflection)
    ///         .with_layer_reach(RenderLayers::layer(3), 500.0);
    ///     assert_eq!(camera.layer_reach, Some((RenderLayers::layer(3), 500.0)));
    /// });
    /// ```
    #[must_use]
    pub fn with_layer_reach(mut self, layers: RenderLayers, distance: f32) -> Self {
        self.layer_reach = Some((layers, distance));
        self
    }

    /// The same camera, collected but not drawn while `on` (see
    /// [`collect_only`](Self::collect_only)): pushed every few frames while
    /// it is hidden, its first frame on screen costs no more than the next.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("Lake", 640, 360).run_headless_with(0, |ctx| {
    ///     let reflection = ctx.gfx.create_render_target(320, 180);
    ///     let surface_in_view = false;
    ///     let camera = ponko::render::TargetCamera::new(ctx.scene3d.camera, reflection)
    ///         .with_collect_only(!surface_in_view);
    ///     assert!(camera.collect_only);
    ///     ctx.scene3d.passes.target_cameras.push(camera);
    /// });
    /// ```
    #[must_use]
    pub fn with_collect_only(mut self, on: bool) -> Self {
        self.collect_only = on;
        self
    }

    /// The same camera, drawing only models that reach into the world box
    /// from `min` to `max` (see [`cull_box`](Self::cull_box)).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("Mirror", 640, 360).run_headless_with(0, |ctx| {
    ///     let mirror = ctx.gfx.create_render_target(256, 256);
    ///     // Only the bathroom shows in its mirror, not the rooms behind the wall.
    ///     let camera = ponko::render::TargetCamera::new(ctx.scene3d.camera, mirror)
    ///         .with_cull_box(vec3(-2.0, 0.0, -3.0), vec3(2.0, 3.0, 0.0));
    ///     assert_eq!(camera.cull_box, Some((vec3(-2.0, 0.0, -3.0), vec3(2.0, 3.0, 0.0))));
    ///     ctx.scene3d.passes.target_cameras.push(camera);
    /// });
    /// ```
    #[must_use]
    pub fn with_cull_box(mut self, min: Vec3, max: Vec3) -> Self {
        self.cull_box = Some((min.min(max), min.max(max)));
        self
    }

    /// The same camera, drawing only models seen in the part of its view
    /// from `min` to `max` (see [`cull_rect`](Self::cull_rect)). The corners
    /// are put in order and clamped to the view.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("Lake", 640, 360).run_headless_with(0, |ctx| {
    ///     let reflection = ctx.gfx.create_render_target(320, 180);
    ///     // The water fills the lower third of the screen.
    ///     let camera = ponko::render::TargetCamera::new(ctx.scene3d.camera, reflection)
    ///         .with_cull_rect(vec2(-1.0, -1.0), vec2(1.0, -0.33));
    ///     assert_eq!(camera.cull_rect, Some((vec2(-1.0, -1.0), vec2(1.0, -0.33))));
    ///     ctx.scene3d.passes.target_cameras.push(camera);
    /// });
    /// ```
    #[must_use]
    pub fn with_cull_rect(mut self, min: Vec2, max: Vec2) -> Self {
        let (lo, hi) = (min.min(max), min.max(max));
        self.cull_rect = Some((lo.clamp(Vec2::NEG_ONE, Vec2::ONE), hi.clamp(Vec2::NEG_ONE, Vec2::ONE)));
        self
    }

    /// The same camera, clearing its target to `color` instead of the main
    /// view's background (see [`clear`](Self::clear)).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("Icons", 640, 360).run_headless_with(0, |ctx| {
    ///     let icon = ctx.gfx.create_render_target(64, 64);
    ///     // An item icon: the model on a see-through background.
    ///     let camera = ponko::render::TargetCamera::new(ctx.scene3d.camera, icon).with_clear(Color::TRANSPARENT);
    ///     assert_eq!(camera.clear, Some(Color::TRANSPARENT));
    /// });
    /// ```
    #[must_use]
    pub fn with_clear(mut self, color: Color) -> Self {
        self.clear = Some(color);
        self
    }

    /// The same camera, running `effect` over its picture after the
    /// effects it already has (see [`effects`](Self::effects)).
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let screen = ctx.gfx.create_render_target(320, 240);
    /// let green = ctx.gfx.create_effect("night vision", "
    ///     fn effect(p: Pixel) -> vec3<f32> {
    ///         return vec3<f32>(0.0, dot(p.color, vec3<f32>(0.3, 0.6, 0.1)) * 4.0, 0.0);
    ///     }");
    /// let camera = ponko::render::TargetCamera::new(ctx.scene3d.camera, screen)
    ///     .with_effect(ponko::d3::ScreenEffect::new(green));
    /// ctx.scene3d.passes.target_cameras.push(camera);
    /// # }
    /// ```
    #[must_use]
    pub fn with_effect(mut self, effect: ScreenEffect) -> Self {
        self.effects.push(effect);
        self
    }

    /// The same camera, drawing particles, trails, lines and the rain and
    /// snow round it ([`Precipitation`](crate::render::Precipitation)) or
    /// not (its camera's [`particles`](crate::d3::Camera::particles)). A
    /// camera copied from the main one draws them as the main one does.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let target = ctx.gfx.create_render_target(256, 256);
    /// // A security camera that shows the room but not the smoke.
    /// let camera = ponko::render::TargetCamera::new(ctx.scene3d.camera, target).with_particles(false);
    /// assert!(!camera.camera.particles);
    /// # }
    /// ```
    #[must_use]
    pub fn with_particles(mut self, particles: bool) -> Self {
        self.camera.particles = particles;
        self
    }

    /// The same camera, drawing `ctx.debug`'s 3D lines and labels or not,
    /// whether it draws particles or not (its camera's
    /// [`debug_draw`](crate::d3::Camera::debug_draw)). Without it, a target
    /// camera draws them while it draws particles.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("Monitor", 640, 360).run_headless_with(0, |ctx| {
    ///     let target = ctx.gfx.create_render_target(256, 256);
    ///     // A security camera that shows the room and the debug drawing, not the smoke.
    ///     let camera = ponko::render::TargetCamera::new(ctx.scene3d.camera, target)
    ///         .with_particles(false)
    ///         .with_debug_draw(true);
    ///     assert_eq!(camera.camera.debug_draw, Some(true));
    ///     ctx.scene3d.passes.target_cameras.push(camera);
    /// });
    /// ```
    #[must_use]
    pub fn with_debug_draw(mut self, debug_draw: bool) -> Self {
        self.camera.debug_draw = Some(debug_draw);
        self
    }

    /// The camera seeing `camera`'s view mirrored in the level plane at
    /// height `level` (a lake, a polished floor), clipped to what's above
    /// it. Read its target at the screen position flipped upside down:
    /// `vec2(uv.x, 1.0 - uv.y)`.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("lake", 640, 360).run_headless_with(0, |ctx| {
    ///     let reflection = ctx.gfx.create_render_target(640, 360);
    ///     ctx.scene3d.camera.position = vec3(0.0, 5.0, 0.0);
    ///     let mirrored = ponko::render::TargetCamera::reflection(ctx.scene3d.camera, reflection, 1.0);
    ///     assert_eq!(mirrored.camera.position, vec3(0.0, -3.0, 0.0));
    ///     ctx.scene3d.passes.target_cameras.push(mirrored);
    /// });
    /// ```
    #[must_use]
    pub fn reflection(camera: Camera3D, target: RenderTarget, level: f32) -> Self {
        let mut mirrored = camera;
        mirrored.position.y = 2.0 * level - camera.position.y;
        // The camera's axes mirrored in y, with its up turned round (a
        // rotation can't mirror): the image comes out upside down, which
        // the flipped lookup undoes. Holds for any roll.
        let q = camera.rotation;
        mirrored.rotation = Quat::from_xyzw(-q.x, q.y, -q.z, q.w);
        Self {
            clip_plane: Some(Vec4::new(0.0, 1.0, 0.0, -level)),
            ..Self::new(mirrored, target)
        }
    }
}

/// `view_proj` with its near plane tilted onto world plane `plane` (Eric
/// Lengyel's oblique frustum), for a camera at `camera`. Unchanged when
/// the camera is on the plane's kept side (the plane is then in front).
pub(crate) fn oblique(view_proj: Mat4, view: Mat4, plane: Vec4) -> Mat4 {
    // The plane in view space: transforming planes takes the inverse
    // transpose, and `view.inverse()` is the camera's own matrix.
    let c = view.inverse().transpose() * plane;
    let c = c.normalize_or_zero();
    if c.w >= 0.0 || c == Vec4::ZERO {
        return view_proj;
    }
    let projection = view_proj * view.inverse();
    // The far corner of the frustum on the plane's side, in view space
    // (reverse-Z: the far plane is at depth 0).
    let clip_plane = projection.inverse().transpose() * c;
    let q = projection.inverse() * Vec4::new(clip_plane.x.signum(), clip_plane.y.signum(), 0.0, 1.0);
    // Reverse-Z depth 1..0: the near plane is `w - z >= 0` and the far
    // plane `z >= 0`. The near plane becomes the clip plane (w - z = c,
    // scaled), and the far plane still passes through that corner (where
    // w is 1).
    let mut rows = projection.transpose().to_cols_array_2d();
    let z = Vec4::from_array(rows[3]) - c / c.dot(q);
    rows[2] = z.to_array();
    Mat4::from_cols_array_2d(&rows).transpose() * view
}

/// `plane` (`n · p + d >= 0` kept) measured from `origin`: the same plane
/// for points `p - origin`, its distance worked out in `f64`.
pub(crate) fn plane_from(plane: Vec4, origin: Vec3) -> Vec4 {
    let d = f64::from(plane.w) + plane.truncate().as_dvec3().dot(origin.as_dvec3());
    plane.truncate().extend(d as f32)
}

/// Whether `p` is on the kept side of `plane`.
#[cfg(test)]
fn kept(plane: Vec4, p: Vec3) -> bool {
    use glam::Vec4Swizzles;
    plane.xyz().dot(p) + plane.w >= 0.0
}

/// # Making render targets
impl Graphics {
    /// A [`RenderTarget`] of `width` x `height` pixels that a [`TargetCamera`] in
    /// [`RenderPasses::target_cameras`](crate::render::RenderPasses::target_cameras) draws the 3D world into (feature `3d`).
    /// Use it in a material like any texture ([`RenderTarget::texture`]); it holds linear HDR light.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let mirror = ctx.gfx.create_render_target(512, 512);
    /// assert_eq!(mirror.width(), 512);
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If the size is zero or larger than the GPU takes.
    #[track_caller]
    pub fn create_render_target(&mut self, width: u32, height: u32) -> RenderTarget {
        self.try_create_render_target(width, height).or_panic()
    }

    /// [`create_render_target`](Self::create_render_target) with errors as
    /// values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Invalid`](crate::error::ErrorKind::Invalid) for a zero
    /// size, [`Limit`](crate::error::ErrorKind::Limit) for one larger than the
    /// GPU takes.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_create_render_target(0, 64).unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::Invalid);
    /// });
    /// ```
    pub fn try_create_render_target(&mut self, width: u32, height: u32) -> Result<RenderTarget, crate::error::Error> {
        self.new_render_target(width, height, false)
    }

    /// A [`RenderTarget`] like [`create_render_target`](Self::create_render_target)'s, with a full
    /// chain of mip levels (down to 1 x 1) that the engine makes again from
    /// the first level each frame something wrote it: a target camera (after
    /// its screen effects), a compute pass, a target effect or a UI panel.
    /// A material sampling it from afar, or at a slant, reads the smaller
    /// levels instead of aliasing: a mirror down a corridor, a monitor across
    /// a room, a reflection on rippled water.
    ///
    /// It costs a third more memory than one without levels, and each frame
    /// it is written, one small pass per level (each a quarter of the one
    /// above). Levels written by a target camera, a compute pass or a
    /// texture the CPU wrote are ready for the main view of the same frame;
    /// after a target effect or a UI panel, for the next frame's.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("Mirror", 640, 360).run_headless_with(0, |ctx| {
    ///     let mirror = ctx.gfx.create_mipmapped_render_target(512, 512);
    ///     ctx.scene3d.passes.target_cameras.push(ponko::render::TargetCamera::new(ctx.scene3d.camera, mirror));
    ///     let glass = ctx.gfx.create_material(ponko::render::MaterialDesc::default().with_texture(mirror.texture()));
    ///     assert_eq!(mirror.size(), vec2(512.0, 512.0));
    ///     assert!(ctx.is_live(glass));
    /// });
    /// ```
    ///
    /// # Panics
    ///
    /// If the size is zero or larger than the GPU takes.
    #[track_caller]
    pub fn create_mipmapped_render_target(&mut self, width: u32, height: u32) -> RenderTarget {
        self.try_create_mipmapped_render_target(width, height).or_panic()
    }

    /// [`create_mipmapped_render_target`](Self::create_mipmapped_render_target)
    /// with errors as values.
    ///
    /// # Errors
    ///
    /// As [`try_create_render_target`](Self::try_create_render_target)'s.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_create_mipmapped_render_target(64, 0).unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::Invalid);
    /// });
    /// ```
    pub fn try_create_mipmapped_render_target(
        &mut self,
        width: u32,
        height: u32,
    ) -> Result<RenderTarget, crate::error::Error> {
        self.new_render_target(width, height, true)
    }

    /// A render target the game owns, with mip levels or not.
    fn new_render_target(&mut self, width: u32, height: u32, mips: bool) -> Result<RenderTarget, crate::error::Error> {
        let target = self.make_render_target_with(width, height, mips)?;
        self.textures_live.insert(target.texture.id);
        self.asset_ledger
            .made(crate::inventory::AssetClass::RenderTarget, target.texture.id);
        Ok(target)
    }

    /// [`Graphics::try_create_render_target`](crate::gfx::Graphics::try_create_render_target) for the engine's own targets
    /// (reflection probe faces): not the game's to free or count.
    pub(crate) fn make_render_target(&mut self, width: u32, height: u32) -> Result<RenderTarget, crate::error::Error> {
        self.make_render_target_with(width, height, false)
    }

    /// [`make_render_target`](Self::make_render_target), with mip levels or not.
    fn make_render_target_with(
        &mut self,
        width: u32,
        height: u32,
        mips: bool,
    ) -> Result<RenderTarget, crate::error::Error> {
        if width == 0 || height == 0 {
            return Err(crate::error::Error::new(
                crate::error::ErrorKind::Invalid,
                format!("render target size must not be zero (got {width} x {height})"),
            ));
        }
        let texture = if self.headless {
            Texture::new(self.headless_textures.make("texture"), width, height)
        } else {
            let renderer = self.renderer();
            let max = renderer.max_texture_size();
            if width > max || height > max {
                return Err(crate::error::Error::new(
                    crate::error::ErrorKind::Limit,
                    format!("{width} x {height} is larger than this GPU's maximum texture size ({max})"),
                ));
            }
            Texture::new(renderer.create_render_target(width, height, mips), width, height)
        };
        self.assets3d.render_targets.push(texture);
        Ok(RenderTarget::from_texture(texture))
    }

    /// Whether `texture` is a render target made by this game and not freed
    /// (a [`RenderTarget`]'s [`texture`](RenderTarget::texture)). Only its id is compared.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let target = ctx.gfx.create_render_target(64, 64);
    ///     assert!(ctx.gfx.is_render_target(target.texture()));
    ///     let image = ctx.gfx.create_texture(1, 1, &[255; 4]);
    ///     assert!(!ctx.gfx.is_render_target(image));
    /// });
    /// ```
    #[must_use]
    pub fn is_render_target(&self, texture: Texture) -> bool {
        self.assets3d.render_targets.iter().any(|t| t.id == texture.id)
    }

    /// Engine side: replaces every texel of `target` with `texels`, RGBA
    /// half floats (8 bytes a texel), for fields the CPU works out where
    /// the GPU can't (the water kit's ripples and spectrum on WebGL2).
    /// Does nothing headless, for a freed target or a wrong length.
    pub(crate) fn write_render_target(&mut self, target: RenderTarget, texels: &[u8]) {
        let (w, h) = (target.width(), target.height());
        if self.headless
            || texels.len() != w as usize * h as usize * 8
            || !self.textures_live.contains(target.texture.id)
        {
            return;
        }
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.write_render_target(target.texture.id, w, h, texels);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::EulerRot;

    fn camera() -> Camera3D {
        let mut c = Camera3D::new(Vec2::new(800.0, 600.0));
        c.position = Vec3::new(0.0, -4.0, 10.0);
        c.rotation = super::super::look_rotation(Vec3::new(0.0, 0.5, -1.0));
        c
    }

    fn view(c: &Camera3D) -> Mat4 {
        Mat4::from_rotation_translation(c.rotation, c.position).inverse()
    }

    #[test]
    fn the_oblique_near_plane_is_the_clip_plane() {
        let c = camera();
        let plane = Vec4::new(0.0, 1.0, 0.0, -1.0); // keep y >= 1
        let m = oblique(c.view_proj(), view(&c), plane);
        let depth = |p: Vec3| {
            let clip = m * p.extend(1.0);
            clip.z / clip.w
        };
        // In front of the camera: above the plane drawn, below cut.
        for p in [
            Vec3::new(0.0, 1.5, 0.0),
            Vec3::new(3.0, 4.0, -20.0),
            Vec3::new(-2.0, 2.0, 5.0),
        ] {
            assert!(kept(plane, p));
            let d = depth(p);
            assert!((0.0..=1.0).contains(&d), "{p} kept, depth {d}");
        }
        for p in [Vec3::new(0.0, 0.5, 0.0), Vec3::new(2.0, -1.0, -10.0)] {
            assert!(depth(p) > 1.0, "{p} is below the plane");
        }
        // On the plane: depth 1, the (reverse-Z) near plane.
        assert!((depth(Vec3::new(0.0, 1.0, -3.0)) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn a_plane_behind_the_camera_changes_nothing() {
        let c = camera();
        let plane = Vec4::new(0.0, 1.0, 0.0, 10.0); // the camera is on the kept side
        assert_eq!(oblique(c.view_proj(), view(&c), plane), c.view_proj());
    }

    #[test]
    fn reflections_mirror_the_camera_in_the_level() {
        let mut c = Camera3D::new(Vec2::new(800.0, 600.0));
        c.position = Vec3::new(1.0, 6.0, 2.0);
        c.rotation = Quat::from_rotation_y(0.7) * Quat::from_rotation_x(-0.4);
        let target = RenderTarget::from_texture(Texture::new(1, 8, 8));
        let r = TargetCamera::reflection(c, target, 2.0);
        assert_eq!(r.camera.position, Vec3::new(1.0, -2.0, 2.0));
        let (f, g) = (c.forward(), r.camera.forward());
        assert!((g - Vec3::new(f.x, -f.y, f.z)).length() < 1e-5);
        assert_eq!(r.clip_plane, Some(Vec4::new(0.0, 1.0, 0.0, -2.0)));
        // For a level camera, up stays up.
        let level = super::super::look_rotation(g);
        assert!(r.camera.rotation.dot(level).abs() > 1.0 - 1e-6);
    }

    #[test]
    fn reflections_line_up_however_the_camera_is_turned() {
        let down = -std::f32::consts::FRAC_PI_2;
        let mut turns = vec![Quat::IDENTITY];
        for i in 0..12 {
            let a = i as f32 * 0.55;
            // Rolled; straight down at any heading; shaken about every axis.
            turns.push(Quat::from_rotation_x(-0.3) * Quat::from_rotation_z(a));
            turns.push(Quat::from_rotation_y(a) * Quat::from_rotation_x(down));
            turns.push(Quat::from_euler(EulerRot::YXZ, a, -0.2 * a, 0.7 * a));
        }
        let target = RenderTarget::from_texture(Texture::new(1, 8, 8));
        for rotation in turns {
            let mut c = Camera3D::new(Vec2::new(800.0, 600.0));
            c.position = Vec3::new(1.0, 6.0, 2.0);
            c.rotation = rotation;
            let r = TargetCamera::reflection(c, target, 2.0).camera;
            for at in [Vec3::new(0.4, 0.3, 5.0), Vec3::new(-1.0, 0.8, 9.0)] {
                // A point the camera sees, and what the mirror shows there.
                let p = c.position + c.forward() * at.z + c.rotation * Vec3::new(at.x, at.y, 0.0);
                let behind = Vec3::new(p.x, 4.0 - p.y, p.z);
                let seen = c.view_proj().project_point3(p);
                let mirrored = r.view_proj().project_point3(behind);
                let flipped = Vec2::new(mirrored.x, -mirrored.y);
                assert!(
                    (seen.truncate() - flipped).length() < 1e-3,
                    "{rotation}: {seen} against {mirrored}"
                );
            }
        }
    }
}
