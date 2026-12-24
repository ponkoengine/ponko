//! The lights of a model file ([`ModelLight`]), to place in a scene.

use glam::Mat4;

use super::{PointLight3D, SpotLight3D, Transform3D};
use crate::color::Color;

/// The light a file's punctual light gives at a distance where ponko's
/// lights stop when the file says no range: its range is where its
/// intensity over distance squared falls to this.
pub(super) const UNLIMITED_RANGE_CUTOFF: f32 = 0.01;

/// Where a local light of `intensity` with no range in its file stops.
pub(super) fn unlimited_range(intensity: f32) -> f32 {
    (intensity / UNLIMITED_RANGE_CUTOFF).sqrt()
}

/// The range of a local light of `intensity` (engine units) placed with
/// [`ModelLight::place_exposed`]'s `scale`. A range the file gave stays.
/// One the loader derived (the file gave none) grows to where the exposed
/// light falls to the same cutoff, never below the loaded one.
fn exposed_range(range: f32, intensity: f32, scale: f32) -> f32 {
    if range.to_bits() == unlimited_range(intensity).to_bits() {
        range.max(unlimited_range(intensity * scale))
    } else {
        range
    }
}

/// What a glTF file's light is.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum ModelLightKind {
    /// A point light (`KHR_lights_punctual`'s `point`).
    Point(PointLight3D),
    /// A spot light (`spot`), shining along the light's -Z.
    Spot(SpotLight3D),
    /// A directional light (`directional`), shining along the light's -Z:
    /// the scene's sun, set on [`Lighting`](crate::render::Lighting).
    Sun {
        /// sRGB color.
        color: Color,
        /// Illuminance in lux, before exposure.
        intensity: f32,
    },
}

/// A light placed in a glTF file (`KHR_lights_punctual`), from
/// [`Graphics::load_lights`](crate::gfx::Graphics::load_lights).
///
/// Point and spot intensities are the file's candela divided by
/// [`CANDELA_PER_UNIT`](Self::CANDELA_PER_UNIT), as Blender converts its
/// watts; a light the file gives no range reaches where it has faded to
/// almost nothing. Lights don't cast shadows unless you turn that on.
///
/// ```
/// # use ponko::prelude::*;
/// use ponko::render::{ModelLight, ModelLightKind};
/// let lamp = ModelLight {
///     name: "lamp".into(),
///     transform: ponko::d3::Transform::at(vec3(0.0, 2.0, 0.0)),
///     kind: ModelLightKind::Point(ponko::d3::PointLight::default()),
///     joint: None,
/// };
/// let mut world = World::new();
/// let house = ponko::d3::Transform::at(vec3(10.0, 0.0, 0.0));
/// let light = lamp.spawn(&mut world, &house).unwrap();
/// let placed = world.get::<ponko::d3::Transform>(light).unwrap();
/// assert_eq!(placed.position, vec3(10.0, 2.0, 0.0));
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct ModelLight {
    /// Its name in the file (its node's, or the light's), or empty.
    pub name: String,
    /// Where it is relative to the model; it points along its -Z.
    pub transform: Transform3D,
    /// What kind of light it is, with its color, intensity and reach.
    pub kind: ModelLightKind,
    /// The joint of the file's [`Skeleton`](crate::anim::Skeleton) its node
    /// is, in a file with skins or animations; `None` otherwise. Attach the
    /// light's entity there with
    /// [`AttachToJoint`](crate::anim::AttachToJoint) (at no offset) and it
    /// follows its node's animation, and goes out while its node is hidden
    /// (glTF's `KHR_node_visibility`, maybe animated).
    pub joint: Option<usize>,
}

impl ModelLight {
    /// The luminous efficacy Blender's glTF exporter uses (683 lm/W): a
    /// point or spot light of `I` candela in a file is `I / 683` in ponko's
    /// units on the legacy [`spawn`](Self::spawn) path. The directional
    /// light's intensity is stored in lux.
    pub const CANDELA_PER_UNIT: f32 = 683.0;

    /// Places this light at `model` with a camera exposure (EV100).
    ///
    /// Multiplies lux and candela by `1 / (1.2 * 2^ev100)` before shading.
    /// One stop higher halves the light. The model uses metres, so one
    /// candela at one metre gives the same incident light as one lux.
    /// Local lights use inverse-square falloff (softened inside 1 cm)
    /// and fade toward their loaded range. A light the file gives no
    /// range reaches at least until its exposed light has faded to the
    /// same small cutoff [`load_lights`](crate::gfx::Graphics::load_lights)
    /// uses, so a low EV100 doesn't cut it short. The directional light
    /// replaces the scene sun and returns `None`. Point and spot lights
    /// spawn entities and return their handles.
    ///
    /// Exposure is baked into the light's intensity when placed. Use the
    /// same EV100 for all imported lights in a scene. For a camera-wide
    /// brightness adjustment after placement, use [`Post::exposure`](crate::d3::Post::exposure).
    /// A non-finite EV100 uses 0, and finite values are limited to ±32.
    pub fn place_exposed(
        &self,
        world: &mut ponko_ecs::World,
        lighting: &mut super::Lighting,
        model: &Transform3D,
        ev100: f32,
    ) -> Option<ponko_ecs::Entity> {
        let ev100 = if ev100.is_finite() {
            ev100.clamp(-32.0, 32.0)
        } else {
            0.0
        };
        let exposure = (-ev100).exp2() / 1.2;
        let at = self.placed(model);
        let local_scale = Self::CANDELA_PER_UNIT * exposure;
        use super::lights::PhotometricLight;
        match self.kind {
            ModelLightKind::Sun { color, intensity } => {
                lighting.sun_direction = at.forward();
                lighting.sun_color = color;
                lighting.sun_intensity = intensity * exposure;
                None
            }
            ModelLightKind::Point(mut light) => {
                light.range = exposed_range(light.range, light.intensity, local_scale);
                light.intensity *= local_scale;
                Some(world.spawn((at, light, PhotometricLight)))
            }
            ModelLightKind::Spot(mut light) => {
                light.range = exposed_range(light.range, light.intensity, local_scale);
                light.intensity *= local_scale;
                Some(world.spawn((at, light, PhotometricLight)))
            }
        }
    }

    /// Where it is in the world, for a model at `model`.
    #[must_use]
    pub fn placed(&self, model: &Transform3D) -> Transform3D {
        compose(model, &self.transform)
    }

    /// Spawns a point or spot light where it is in the world for a model at
    /// `model`, and returns it; a sun isn't an entity (set it on
    /// [`Lighting`](crate::render::Lighting)), so that returns `None`.
    pub fn spawn(&self, world: &mut ponko_ecs::World, model: &Transform3D) -> Option<ponko_ecs::Entity> {
        let at = self.placed(model);
        match self.kind {
            ModelLightKind::Point(light) => Some(world.spawn((at, light))),
            ModelLightKind::Spot(light) => Some(world.spawn((at, light))),
            ModelLightKind::Sun { .. } => None,
        }
    }
}

/// `child` placed in `parent`'s space.
pub(super) fn compose(parent: &Transform3D, child: &Transform3D) -> Transform3D {
    transform_of(parent.matrix() * child.matrix())
}

pub(super) fn transform_of(matrix: Mat4) -> Transform3D {
    let (scale, rotation, position) = matrix.to_scale_rotation_translation();
    Transform3D {
        position,
        rotation: rotation.normalize(),
        scale,
    }
}
