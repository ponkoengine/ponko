//! What a thing is made of where a shot or a step finds it.

use super::SurfaceId;
use crate::ctx::Ctx;

/// What [`Ctx::surface`] tells the surface of: the hits of the 2D and 3D
/// queries.
pub trait SurfaceAt {
    #[doc(hidden)]
    fn surface_in(&self, ctx: &Ctx) -> SurfaceId;
}

/// # What things are made of
impl Ctx {
    /// What the thing that was `hit` is made of there: `"wood"`, `"metal"`,
    /// for the sound, the dust and the hole. Empty if nobody said.
    ///
    /// The first of these that says it:
    /// 1. the [`Surface`](super::Surface) of the entity;
    /// 2. the name of the material of the triangle that was hit, if the
    ///    collider is the mesh of a model (its triangles, not a hull);
    /// 3. on a terrain, the layer painted strongest there: its `"surface"`,
    ///    or else the name of its texture;
    /// 4. the `Surface` of the nearest entity it is attached to that has one.
    ///
    /// The solid tiles of a level have their class as their `Surface`.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// /// What a shot sounds like where it lands.
    /// fn impact(ctx: &Ctx, eye: Vec3, ahead: Vec3) -> Option<&'static str> {
    ///     let hit = ctx.physics3d.cast_ray(eye, ahead, 100.0, d3::QueryFilter::default())?;
    ///     Some(match ctx.surface(&hit).as_str() {
    ///         "wood" => "sounds/knock.ogg",
    ///         "metal" => "sounds/clang.ogg",
    ///         _ => "sounds/thud.ogg",
    ///     })
    /// }
    /// # let _ = impact;
    /// ```
    #[must_use]
    pub fn surface(&self, hit: &impl SurfaceAt) -> SurfaceId {
        hit.surface_in(self)
    }
}
