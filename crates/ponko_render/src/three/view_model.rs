//! The first-person view model ([`ViewModel`], `ctx.scene3d.view_model`):
//! what draws the held items (`HeldItem`).
//!
//! The pass is a small addition at the end of the frame's color pass (see
//! `render/gpu3d/view_model.rs`): the held items' models, collected for a
//! camera of their own, drawn into the scene's depth range nearest the eye
//! so nothing in the world can cover them. Without a `ViewModel` nothing of
//! it exists: no collection, no buffer, no draw.

use ponko_ecs::World;

use super::Camera3D;
use crate::camera::RenderLayers;

/// The layer [`ViewModel::default`] draws: the last one, out of the way of
/// the layers games number from 0.
pub const VIEW_MODEL_LAYER: u32 = 31;

/// The first-person view model: held items (a weapon, a torch, hands)
/// drawn with a camera of their own, over the world, so they never clip
/// into a wall the player stands against. Set
/// [`SceneSettings::view_model`](crate::render::SceneSettings::view_model)
/// and give each held item a `HeldItem`.
///
/// The view-model camera stands where the main camera stands and looks the
/// same way, with its own [`fov_y`](Self::fov_y), [`near`](Self::near) and
/// [`far`](Self::far): a held item keeps its size and shape whatever field
/// of view the player picks. Its models are drawn after the world, into
/// the sliver of the depth range nearest the eye (the world is pushed
/// behind it by less than a hundredth of the near plane's distance, and
/// whatever of the world is nearer than that is pushed back first), so
/// they cover the world and still hide each other's back faces. Cut-out
/// ([`Blend::Cutout`](crate::three::Blend::Cutout)) materials cut their
/// holes there as in the world; see-through ones are blended over. They are lit
/// by the world's sun, lights and shadows where they are, and cast their
/// shadows into the world.
///
/// With temporal antialiasing on they write motion vectors of their own:
/// an item held still stays put on screen while the eye turns and walks,
/// and one that sways or recoils moves as far as it does.
///
/// # Cost and limits
///
/// `None` (the default) costs nothing. On, it costs one more collection
/// of the held items (only the models on its layers), their draws at the
/// end of the main view's color pass and one full-screen depth-tested
/// triangle before them: no extra render target or copy. With temporal
/// antialiasing, one small render pass draws their motion. A cut-out held
/// item's pipeline is built the first time one is drawn. The held items
/// are drawn by the main camera only (not window views or target cameras,
/// which never show them). Screen effects that read the depth (ambient
/// occlusion, reflections, depth of field, fog reconstructed from depth)
/// treat them as being at the near plane: ambient occlusion and
/// screen-space reflections leave them out, depth of field focused far
/// away blurs them. See-through held items write no motion vectors, like
/// every see-through surface.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::d3::{HeldItem, ViewModel};
/// use ponko::render::{MaterialDesc, MeshData};
///
/// Game::new("Cellar", 800, 600).run_headless_with(1, |ctx| {
///     ctx.scene3d.view_model = Some(ViewModel::default());
///     let wood = ctx.gfx.create_material(MaterialDesc::color(Color::hex(0x8a5a2b)));
///     let torch = ctx.gfx.create_mesh(&MeshData::cube(0.1), wood);
///     // Down and to the right of the eye, half a metre ahead.
///     ctx.world.spawn((Model::new(torch), HeldItem::at(vec3(0.25, -0.2, -0.5))));
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewModel {
    /// How tall its view is, in radians. Default 55°.
    pub fov_y: f32,
    /// Near clipping distance from the view-model camera, in world units.
    /// Default 0.02.
    pub near: f32,
    /// Far clipping distance from the view-model camera, in world units.
    /// Default 10.
    pub far: f32,
    /// The [`RenderLayers`] the held items are on: the main camera and the
    /// window views leave them out while the view model is on. Each
    /// `HeldItem` is put on them, with what is attached to it. Default layer [`VIEW_MODEL_LAYER`].
    pub layers: RenderLayers,
}

impl Default for ViewModel {
    fn default() -> Self {
        Self {
            fov_y: 55f32.to_radians(),
            near: 0.02,
            far: 10.0,
            layers: RenderLayers::layer(VIEW_MODEL_LAYER),
        }
    }
}

impl ViewModel {
    /// The same, with this field of view (radians).
    ///
    /// ```
    /// let vm = ponko::d3::ViewModel::default().with_fov(50f32.to_radians());
    /// # let _ = vm;
    /// ```
    #[must_use]
    pub fn with_fov(self, fov_y: f32) -> Self {
        Self { fov_y, ..self }
    }

    /// The camera the held items are drawn with: `main`'s place, turn and
    /// window, with this view model's lens and layers.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("Cellar", 800, 600).run_headless_with(1, |ctx| {
    ///     let vm = ponko::d3::ViewModel::default();
    ///     let eye = vm.camera(&ctx.scene3d.camera);
    ///     assert_eq!(eye.position, ctx.scene3d.camera.position);
    ///     assert_eq!(eye.fov_y, vm.fov_y);
    /// });
    /// ```
    #[must_use]
    pub fn camera(&self, main: &Camera3D) -> Camera3D {
        let mut eye = *main;
        eye.fov_y = self.fov_y.clamp(0.01, 3.1);
        eye.near = self.near.max(1e-4);
        eye.far = self.far.max(eye.near * 2.0);
        eye.layers = self.layers;
        eye.particles = false;
        eye.occlusion_culling = false;
        eye
    }
}

/// `camera` without the view model's layers: what the main camera and the
/// window views draw while a view model is on.
#[doc(hidden)]
pub fn without_view_model(camera: &Camera3D, view_model: Option<&ViewModel>) -> Camera3D {
    let mut camera = *camera;
    if let Some(vm) = view_model {
        camera.layers = RenderLayers(camera.layers.0 & !vm.layers.0);
    }
    camera
}

/// What the view-model camera draws this frame, collected into
/// `main.view_model` (kept between frames); dropped without a view model.
#[doc(hidden)]
pub fn collect_view_model(
    world: &mut World,
    assets: &super::Assets3D,
    main: &mut super::Frame3D,
    settings: &super::SceneSettings,
    skins: &super::SkinFrame,
) {
    let Some(vm) = settings.view_model.as_ref() else {
        main.view_model = None;
        return;
    };
    let eye = vm.camera(&settings.camera);
    let lighting = super::Lighting {
        shadows: false,
        gi: super::GlobalIllumination {
            enabled: false,
            ..settings.lighting.gi
        },
        ..settings.lighting
    };
    let (enabled, reset) = (main.motion.enabled, main.motion.reset);
    let forgotten = main.motion.forgotten();
    let frame = main.view_model.get_or_insert_with(Default::default);
    frame.size_limit = main.size_limit;
    frame.lod = settings.lod;
    frame.occlusion = None;
    // The same past as the main frame's: every held item gets a motion
    // vector of its own (see `gpu3d/view_model.rs`), over the world's.
    frame.motion.enabled = enabled;
    frame.motion.reset = reset;
    frame.motion.every = true;
    frame.model_particles = settings.camera.particles;
    frame.motion.forget.extend_from_slice(forgotten);
    frame.collect(world, assets, skins, &eye, &lighting);
    // Particles, ribbons and lines on what is held, measured from where the
    // main view's are: the renderer draws both from there.
    frame.particles.origin = main.particles.origin;
    if settings.camera.particles {
        frame.particles.collect(world, &eye);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_other_cameras_leave_out_the_view_models_layers() {
        let camera = Camera3D::new(glam::Vec2::new(800.0, 600.0));
        let vm = ViewModel::default();
        let main = without_view_model(&camera, Some(&vm));
        assert!(!main.layers.intersects(vm.layers) && main.layers.intersects(RenderLayers::DEFAULT));
        assert_eq!(without_view_model(&camera, None).layers, RenderLayers::ALL);
    }
}
