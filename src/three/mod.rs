//! 3D: the renderer's types are in `crates/ponko_render`; what loads, spawns and simulates them is here.
// The engine's half of a file has the name of the renderer's half.
#![allow(hidden_glob_reexports)]

#[allow(unused_imports)]
pub use ponko_render::three::*;

mod animator;
pub(crate) mod api;
pub(crate) mod bake;
mod compute;
mod day_night;
mod effect;
pub use day_night::DayNight;
mod environment_map;
#[cfg(any(test, feature = "bench-internals"))]
mod extraction_bench;
mod files;
pub(crate) mod readback;
#[cfg(any(test, feature = "bench-internals"))]
pub use extraction_bench::{ExtractionBench, ExtractionSample};
pub(crate) mod gltf;
mod gltf_draco;
mod gltf_ext;
mod gltf_import;
pub(crate) mod gltf_levels;
pub(crate) mod gltf_motion;
mod gltf_parts;
pub(crate) mod gltf_props;
mod gltf_scene;
pub(crate) mod held_item;
mod ik;
pub(crate) mod joints;
pub use held_item::HeldItem;
pub(crate) mod crowd;
pub(crate) mod instance_cells;
pub(crate) mod instances;
pub(crate) mod paths;
mod retarget;
#[cfg(test)]
mod shadow_tent_test;
pub use ik::{look_at_joint, two_bone_ik};
pub use instance_cells::InstanceCellData;
pub use retarget::{HumanBone, HumanoidMap, RetargetError, Retargeter};
mod animated_material;
mod auto_quality;
pub(crate) mod autotune;
#[cfg(test)]
mod extraction_test;
#[cfg(test)]
mod gltf_scene_test;
pub(crate) mod material_extras;
pub(crate) mod material_file;
mod model_reload;
mod origin_shift;
pub(crate) mod particles;
pub(crate) mod planet;
mod post;
pub(crate) mod probe;
mod quality;
mod resident;
mod sliced_mesh;
mod streamed;
pub(crate) use streamed::LoadedFile;
pub use streamed::StreamedLod;
#[cfg(test)]
mod pose_test;
pub(crate) mod text3d;
pub use text3d::Text3D;
mod block_mesh;
mod far_cells;
mod far_terrain;
pub(crate) mod grass;
mod ground_entity;
pub use grass::{Grass, GrassField, GrassPoint, PushesGrass};
pub(crate) use ground_entity::{GroundVersions, Owned};
mod icon;
pub(crate) mod large_terrain;
mod settings;
mod shader_status;
mod sky_shader;
mod target;
pub(crate) use icon::PendingIcon;
pub use icon::{Icon, IconPart};
mod scatter;
mod scatter_map;
mod terrain;
pub(crate) mod terrain_file;
mod terrain_height;
mod terrain_map;
pub use far_terrain::FarTerrain;
#[cfg(feature = "physics3d")]
pub use large_terrain::LargeTerrainColliders;
pub use large_terrain::{
    LARGE_TERRAIN_MAX_LEVELS, LargeTerrain, LargeTerrainDesc, LargeTerrainStats, LargeTerrainTile, TerrainHit,
    TerrainRegion, TerrainSample,
};
mod texture_array;
pub(crate) use files::{Files3D, SharedImage};
pub use gltf_ext::{ModelCamera, ModelProjection};
pub use gltf_motion::GltfAnimation;
pub use gltf_props::{NodeBody, NodeCollider, NodeProperties, gltf_properties_schema};
pub use gltf_scene::{GltfNode, GltfOptions, GltfRoot, GltfScene, GltfSceneNode, SpawnPoint};
#[cfg(feature = "physics3d")]
pub(crate) use scatter::near_somebody as solid_scatters;
pub(crate) use scatter::{LineOfSight, draw_files as draw_scatters, follow_files as follow_scatters};
pub use scatter::{ScatterFile, ScatterPiece};
pub use scatter_map::{ScatterId, ScatterItem, ScatterMap, ScatterPlaced, ScatterRules};
pub use terrain_file::TerrainFile;
pub(crate) use terrain_file::{
    draw_files as draw_terrain_files, follow_files as follow_terrain_files, give_tiles as give_terrain_tiles,
    prepare_scene as prepare_scene_terrain, restore_tiles as restore_terrain_tiles,
};
pub use terrain_map::{GridRect, Parts, TerrainLayer, TerrainMap, TerrainPatch, TerrainRule};

/// What `test_alloc` counts in this crate's unit tests.
#[cfg(test)]
#[global_allocator]
static ALLOCATOR: test_alloc::Counting = test_alloc::Counting;
