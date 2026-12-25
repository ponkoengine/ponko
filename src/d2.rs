//! Place and draw sprites, set up 2D cameras, and simulate bodies and
//! collisions with the `physics` feature. Import with `ponko::prelude::*`
//! to build a 2D game.
//!
//! See [2D tutorial](https://ponko.dev/guide/tutorial-2d.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `drawing.md`. Game: Coin Dash and Ember Hop,
//! packaged and played by the list of checks (recorded on macOS). Tests: the 2D render tests
//! (`draw_order_render_test.rs`, `views2d_render_test.rs`, `atlas_render_test.rs`, ...). Platforms:
//! Linux, macOS and Windows, headless (the workspace tests in the list of checks). Graphics: the
//! packaged games run in a window on Linux (software Vulkan under Xvfb), macOS and Windows (DirectX
//! 12, WARP when there is no GPU); Coin Dash also runs in headless Chromium and WebKit on WebGL2;
//! offscreen render tests, required on Windows (DirectX 12 on the WARP software adapter) and run on
//! Linux and macOS only where a GPU is found. Missing: a run on Linux and Windows recorded under
//! `check-results/` for this release (#500, #528); the level is tested until it lands (#474).
//!
//! `use ponko::d2::*;` brings in the types whose 3D twin has the same name
#![cfg_attr(
    feature = "3d",
    doc = " in [`d3`](crate::d3) or that would otherwise carry a `2D` in their name: the"
)]
#![cfg_attr(
    not(feature = "3d"),
    doc = " in `d3` or that would otherwise carry a `2D` in their name: the"
)]
//! transform, the camera, the physics (feature `physics`), the particle
//! emitter, the lights and occluders, and the sprite. This module is their
//! one path, under these names, so it is the name rustdoc and the guide
//! use. The rest of 2D lives in its topic module: [`tilemap`](crate::tilemap),
//! [`sheet`](crate::sheet) (sprite-sheet animation),
//! [`skeleton2d`](crate::skeleton2d) (bones, skinned sprites, blending, IK),
//! [`attach`](crate::attach),
//! [`spatial`](crate::spatial), [`flow`](crate::flow),
//! [`particles`](crate::particles) (curves and gradients shared with 3D),
//! `collision` (shared with 3D) and
//! [`render`](crate::render) (sprite materials).
//!
//! ## Physics
//!
//! 2D physics with rapier (feature `physics`): rigid bodies and colliders
//! as components, stepped inside the simulation clock. `Transform` stays
//! the source of truth: set it and the body teleports; dynamic bodies write
//! their new position back after every step. Physics is opt-in per entity,
//! so the million-entity paths (spatial grid, flow fields) stay as fast as
//! before. Turn it on with `Game::physics`;
//! the step is `systems::step_physics`.
//!
//! ## Lights
//!
//! [`PointLight`], [`SpotLight`] (a cone along the transform's rotation),
//! [`DirectionalLight`], an ambient light
//! ([`Graphics::set_ambient_light2d`](crate::gfx::Graphics::set_ambient_light2d)),
//! shadows cast by [`Occluder`] shapes and tile maps
//! ([`TileShadows`]), and normal maps
//! for sprites and tiles
//! ([`Graphics::set_normal_map`](crate::gfx::Graphics::set_normal_map)).
//!
//! Lighting is off until the game spawns a 2D light or sets an ambient
//! light: a game without either draws exactly as before, with no extra
//! passes and no extra GPU memory. Once on, the world's sprites, tiles and
//! particles are drawn as usual, then multiplied by a light map: the
//! ambient light plus every light in view, each cut by its shadows. The
//! screen-space UI is drawn after, unlit.
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::d2::{Occluder, PointLight};
//!
//! Game::new("Cave", 320, 240).run_headless_with(1, |ctx| {
//!     ctx.gfx.set_ambient_light2d(Some(Color::rgb(0.1, 0.1, 0.15)));
//!     ctx.world.spawn((
//!         ponko::d2::Transform::at(vec2(160.0, 120.0)),
//!         PointLight { color: Color::rgb(1.0, 0.8, 0.5), radius: 150.0, shadows: true, ..Default::default() },
//!     ));
//!     ctx.world.spawn((ponko::d2::Transform::at(vec2(200.0, 120.0)), Occluder::rect(vec2(16.0, 48.0))));
//! });
//! ```
//!
//! Every GPU tier draws it, WebGL2 included: the light map is a plain
//! render target, shadows are stencil volumes, and nothing needs compute
//! or storage buffers.

#![deny(missing_docs)]
#[doc(inline)]
pub use crate::audio::AudioSource2D as AudioSource;
#[doc(inline)]
pub use crate::backdrop::Backdrop;
#[doc(inline)]
pub use crate::camera::area2d::CameraArea2D as CameraArea;
#[doc(inline)]
pub use crate::camera::follow2d::{FollowCamera2D as FollowCamera, PixelPerfect2D as PixelPerfect};
pub use crate::camera::map::MapCamera2D as MapCamera;
/// Another 2D camera in the window: split screen, a minimap (see [`Ctx::views2d`](crate::ctx::Ctx::views2d)).
pub use crate::camera::views::View2D as View;
#[doc(inline)]
pub use crate::camera2d::Camera2D as Camera;
#[cfg(feature = "physics")]
pub use crate::collision::{JointDrive, JointMotion};
#[doc(inline)]
pub use crate::ecs::{Sprite, Transform2D as Transform};
#[doc(inline)]
pub use crate::light2d::{
    DirectionalLight2D as DirectionalLight, Occluder2D as Occluder, PointLight2D as PointLight,
    SpotLight2D as SpotLight, TileShadows,
};
#[doc(inline)]
pub use crate::nav2d::{
    NavAgent2D as NavAgent, NavAgent2DState as NavAgentState, NavCrossing2D as NavCrossing, NavLink2D as NavLink,
};
#[doc(inline)]
pub use crate::particles2d::{
    ParticleDirection2D as ParticleDirection, ParticleEmitter2D as ParticleEmitter,
    ParticleSettings2D as ParticleSettings, ParticleShape2D as ParticleShape,
    ParticleTurbulence2D as ParticleTurbulence,
};
#[cfg(feature = "physics")]
#[doc(inline)]
pub use crate::physics::{
    Character2D as Character, Collider, Ground2D as Ground, Joint2D as Joint, JointAxis2D as JointAxis, Penetration,
    Physics, PhysicsState, PointHit, QueryFilter, RayHit as Hit, RigidBody, Shape, Velocity,
};
pub use crate::post2d::{Crt, Effect2D as Effect, Post2D as Post, ScreenEffect2D as ScreenEffect};
pub use crate::sprite_mask::{MaskedBy, SpriteMask};
pub use crate::sprite_slice::SpriteSlice;
#[doc(inline)]
pub use crate::text2d::Text2D as Text;
