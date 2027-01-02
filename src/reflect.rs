//! Reflection: read and write components and resources by name, as JSON.
//!
//! ```
//! use ponko::prelude::*;
//!
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Component, Serialize, Deserialize)]
//! struct Health { current: f32, max: f32 }
//!
//! Game::new("Arena", 1280, 720).run_headless_with(0, |ctx| {
//!     let crab = ctx.world.spawn((Health { current: 10.0, max: 10.0 },));
//!     ctx.world.set_json(crab, "Health", json!({ "current": 3.0 })).unwrap();
//!     assert_eq!(ctx.world.get_json(crab, "Health").unwrap()["max"], 10.0);
//! });
//! ```
//!
//! See [Reflection](https://ponko.dev/guide/reflection.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! Reflection uses serde: a component that derives `Component`, `Serialize`
//! and `Deserialize` is reflected in every game by itself. Generic types and
//! types whose derive ran in a crate that doesn't use the engine need
//! [`WorldReflect::reflect`], and so does a world made with `World::new()`.
//! Reflection is what tools use to look inside a running game: the agent
//! (MCP) bridge, the inspector, and save/load.
#![deny(missing_docs)]

mod animation;
mod asset_shapes;
mod audio2d;
#[cfg(feature = "3d")]
mod audio3d;
#[cfg(feature = "physics3d")]
mod collider3d;
mod file;
#[cfg(feature = "3d")]
mod lod;
#[cfg(feature = "3d")]
mod material;
#[cfg(feature = "3d")]
mod model;
mod old_saves;
mod particles;
#[cfg(feature = "3d")]
mod particles3d;
mod skeleton2d;
mod sprite;
#[cfg(feature = "3d")]
mod text3d;
mod texts;
#[cfg(feature = "3d")]
mod water;
#[cfg(feature = "3d")]
pub(crate) use animation::reflect_character;
pub(crate) use animation::{ANIMATOR, reflect_animation};
pub(crate) use audio2d::{SoundNames, reflect_audio_source2d};
#[cfg(feature = "3d")]
pub(crate) use audio3d::reflect_audio_source3d;
#[cfg(feature = "physics3d")]
pub(crate) use collider3d::{ColliderFiles, collider_file, collider_file_key, collider_file_parts, reflect_collider};
#[cfg(feature = "3d")]
pub(crate) use material::{MATERIALS, MaterialNames};
#[cfg(feature = "3d")]
pub(crate) use model::{MeshNames, mesh_names_within, reflect_model};
pub(crate) use particles::reflect_particle_emitter2d;
#[cfg(feature = "3d")]
pub(crate) use particles3d::reflect_particle_emitter3d;
pub(crate) use skeleton2d::reflect_skeleton2d;
pub(crate) use sprite::{SpriteMaterialNames, TextureNames, reflect_sprite, reflect_sprite_material};
#[cfg(feature = "3d")]
pub(crate) use text3d::reflect_text3d;
pub(crate) use texts::{FontNames, reflect_text2d};
#[cfg(feature = "3d")]
pub(crate) use water::reflect_water;

#[doc(hidden)]
pub use crate::scene::file_text;
pub use ponko_macros::{Describe, Resource};
pub(crate) use ponko_reflect::*;
#[doc(hidden)]
pub use ponko_reflect::{__derive_reflect, read_entry};
pub use ponko_reflect::{
    Field, FieldNotes, FieldType, JsonMap, JsonValue, Migration, NotSaved, ReflectError, SaveFormat, SaveMigrations,
    ValueSchema, WorldCapture, WorldHashParts, WorldReflect, component_list, feature_of, json, world_hash,
};
