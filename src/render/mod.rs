//! Rendering: GPU capabilities and frame statistics, and with the `3d`
//! feature the home of the 3D rendering types: meshes, materials, models,
//! shaders and effects, levels of detail, instancing and render settings.
//!
//! See [3D rendering](https://ponko.dev/guide/3d.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `3d.md`. Game: Shard Grove, played headless by
//! `tests/shard_grove.rs`; its package is played headless in the list of checks. Tests:
//! `tests/three.rs`, `tests/lights.rs`, `tests/morph3d.rs` and the 3D render tests. Platforms:
//! Linux, macOS and Windows, headless (the workspace tests in the list of checks). Graphics:
//! offscreen render tests, required on Windows (DirectX 12 on the WARP software adapter) and run on
//! Linux and macOS only where a GPU is found. Missing: Shard Grove's frame-time baseline for the
//! `baseline` and `webgl2` tiers (`desktop` is recorded on Windows and macOS), and its web build
//! and window played by a person on a real GPU of each OS (#454).
#![cfg_attr(feature = "3d", doc = " [`d3`](crate::d3) re-exports them for `use ponko::d3::*;`.")]
#![cfg_attr(not(feature = "3d"), doc = " `d3` re-exports them for `use ponko::d3::*;`.")]
#![deny(missing_docs)]

pub(crate) use ponko_render::render::*;
pub use ponko_render::render::{FrameGenerationStats, GpuUploads, InstanceBatchStats, RenderStats};
#[cfg(all(feature = "window", feature = "3d"))]
mod gpu3d;
pub(crate) mod hdr;
#[cfg(all(
    feature = "window",
    not(target_arch = "wasm32"),
    any(test, feature = "bench-internals")
))]
mod lights2d_bench;
#[cfg(all(feature = "window", feature = "3d"))]
mod particles;
pub(crate) mod pipeline_stats;
mod shader_status;

pub use crate::shader_api::{DeclaresValues, HasShaderValues};
pub use crate::sprite_material::{BlendMode, SpriteMaterial, SpriteMaterialDesc, SpriteShader};
#[cfg(feature = "3d")]
pub use crate::three::{QualityAutotune, QualityAutotuneReason, QualityAutotuneStatus, QualityChange};
pub use capabilities::{GpuAdapter, GpuBatchLimits, GpuCapabilities, GpuFeature, GpuFeatureStatus, GpuLimits, GpuTier};
/// Unstable benchmark drivers for `ponko_bench` (feature `bench-internals`).
#[doc(hidden)]
#[cfg(all(
    feature = "window",
    feature = "3d",
    not(target_arch = "wasm32"),
    any(all(test, feature = "gpu-tests"), feature = "bench-internals")
))]
pub use gpu3d::{
    LodBench, LodFrame, LodMemory, LodPath, LodScene, RecordBench, RecordScene, SceneBench, SceneFrame, SceneKind,
    SceneSetup,
};
pub use hdr::{HdrEncoding, HdrMetadata, HdrOffReason, HdrOutput, HdrStatus};
/// Unstable 2D lighting benchmark driver for `ponko_bench` (feature `bench-internals`).
#[doc(hidden)]
#[cfg(all(
    feature = "window",
    not(target_arch = "wasm32"),
    any(test, feature = "bench-internals")
))]
pub use lights2d_bench::{Lights2DBench, Lights2DFrame, Lights2DScene};
pub use pipeline_stats::{PipelineDiskCache, PipelineManifest, PipelineStats, PipelineWarmup};
#[cfg(feature = "window")]
#[doc(hidden)]
pub use ponko_render::render::ShownValue;
pub use ponko_render::render::{ParamValue, ShaderImage, ShaderValue, ShaderValues, ValueKind};
pub use shader_status::{ShaderDiagnostic, ShaderKind, ShaderOutcome, ShaderStatus};
#[cfg(all(feature = "embed", not(target_arch = "wasm32")))]
pub use shared_gpu::Gpu;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod animation_pointer_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod area_lights_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod atlas_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod auto_exposure_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod baked_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod bloom_halo_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod buffer_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests", feature = "compressed-textures"))]
mod compressed_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests", feature = "compressed-textures"))]
mod compressed_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod compute_fragment_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod contact_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod coverage_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod crash_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod crowd_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod crowd_look_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod crowd_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod debug_lines_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod draw_order_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod drawn_position_render_test;
#[cfg(all(test, windows, feature = "window", feature = "gpu-tests"))]
mod dx12_shaders_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod effect_shadow_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod far_terrain_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod first_frame_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod fog_limit_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod frame_alloc_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod frame_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod gi_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod gpu_loss_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod gpu_memory_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod grass_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod handle_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod icon_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod in_front_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod large_terrain_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod legions_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod light_shadow_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod lights2d_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod lights_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod lod_motion_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod lod_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod material_inputs_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mesh_shader_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mesh_shader_proto;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mesh_shader_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mip_refresh_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod model_material_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests", feature = "compressed-textures"))]
mod model_textures_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod occlusion_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod offscreen_perf_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod oit_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests", feature = "compressed-textures"))]
mod packaged_normals_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod particle_kinds_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod pass_timing_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod planet_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod precipitation_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod readback_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod regression_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod regression_sequence_render_test;
#[cfg(all(test, feature = "window", feature = "3d"))]
mod regression_stage;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod removed_pass_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod render_target_frame_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod reverse_z_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod stereo_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod target_camera_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod translucency_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod vertex_color_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests", feature = "video"))]
mod video_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod view_model_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod views2d_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod views_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod camera_relative_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod camera_relative_features_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod camera_relative_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod camera_relative_views_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod far_cells_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod gltf_extensions_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod gltf_sharing_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod hdr_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod hud_root_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod instance_cells_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod instance_cells_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod instance_custom_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod instance_emissive_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod instance_moves_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod instance_paths_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod instance_paths_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod known_content_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod material_layers_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mesh_levels_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mirrored_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod model_fade_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod normal_map_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod path_levels_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod pipelines_ahead_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod prompt_row_render_test;
#[cfg(all(test, feature = "window", feature = "3d"))]
pub(crate) mod render_test_support;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod rich_text_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod scene_levels_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod see_through_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod shadow_cache_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod shadow_filter_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod shafts_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod single_sample_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod skeleton2d_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod skin_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod sprite_material_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod srgb_output_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ssr_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod static_batch_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod static_batch_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod sun_penumbra_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod target_effect_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod text3d_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests", feature = "text-shaping"))]
mod text_shaping_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod tile_seams_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod touch_controls_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod transparency_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod transparency_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ui_animation_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ui_data_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ui_group_fade_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ui_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ui_widgets_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ui_windows_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod upload_bench;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod upload_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod upscale_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod variant_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod water_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod write_batch_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod aa_edge_grading_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ao_aa_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod taa_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod environment_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod sky_kit_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod terrain_example_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod water_kit_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod water_look_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod decal_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod shader_namespace_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod shader_noise_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod terrain_height_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod terrain_layers_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod material_inputs_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod quality_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod render_options_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod residency_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod asset_lifetime_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod asset_group_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod long_run_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mesh_arena_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod mesh_update_render_test;

#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ray_query_prototype_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod ray_tracing_probe_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod style_render_test;
#[cfg(all(test, feature = "window", feature = "gpu-tests"))]
mod texture_resize_render_test;

#[cfg(feature = "3d")]
pub use crate::three::Upscaler;
#[cfg(all(feature = "3d", feature = "window", not(target_arch = "wasm32")))]
pub use crate::three::bake_lighting_gpu;
// Layers over a material's surface (glTF's material extensions).
#[cfg(feature = "3d")]
pub use crate::three::{
    AmbientOcclusion, AntiAliasing, AutoExposure, AutoExposureResponse, BatchCulling, Blend, Compute, ComputePass,
    Crowd, CrowdAnimation, CrowdClip, CrowdInstance, CrowdLevel, CrowdOptions, DepthOfField, EnvironmentMap,
    FarCellBuilder, GlobalIllumination, GpuBuffer, GraphicsQuality, Icon, IconPart, InFront, InstanceBatch,
    InstanceBatchOptions, InstanceLevel, InstancePath, LightShaftMode, Lighting, LodFadeTime, LodGroup, LodHysteresis,
    LodLevel, LodPick, LodRenderer, LodSettings, LodShadow, MAX_CROWD_INSTANCES, MAX_CROWD_LEVELS, MAX_INSTANCE_PATHS,
    Material, MaterialDesc, MaterialInputs, Mesh, MeshCost, MeshData, MeshLevel, MeshLevels, Model, ModelCamera,
    ModelEmissive, ModelFade, ModelLight, ModelLightKind, ModelMaterial, ModelMaterials, ModelPart, ModelProjection,
    PathMotion, PostVolume, Readback, ReceivesDecals, RenderPasses, RenderTarget, SceneSettings, Shader, ShadowFilter,
    ShadowMesh, ShadowOnly, Sky, SkyShader, SplitToning, Stencil, StencilCompare, StencilFace, StencilOp, StreamedLod,
    SweepFrame, SweepOptions, TargetCamera, TargetEffect, TextureMap, TextureTransform, TextureTransformOverrides,
    Tonemap,
};
#[cfg(feature = "3d")]
pub use crate::three::{
    BakeModel, BakeStats, BakeTexture, BakedLighting, GltfBake, LightBakeScene, LightBakeSettings, LightmapRect,
    Lightmapped, MAX_LIGHTMAP_PAGES, Unbaked, WorldBake, bake_lighting,
};
#[cfg(feature = "3d")]
pub use crate::three::{CloudQuality, Clouds, DayNight, KitSun, Moon, SkyKit};
/// Unstable extraction benchmark driver for `ponko_bench` (feature `bench-internals`).
#[doc(hidden)]
#[cfg(all(feature = "3d", any(test, feature = "bench-internals")))]
pub use crate::three::{ExtractionBench, ExtractionSample};
#[cfg(feature = "3d")]
pub use crate::three::{InstanceCell, InstanceCellData};
#[cfg(feature = "3d")]
pub use crate::three::{
    MAX_PRECIPITATION_COUNT, Precipitation, PrecipitationCover, PrecipitationKind, PrecipitationMap, Weather, Wind,
};
#[cfg(feature = "3d")]
pub use crate::three::{MaterialLayers, Transmission};
#[cfg(feature = "3d")]
pub use crate::three::{Outline, Retro, Toon};
#[cfg(all(feature = "mesh-simplify", not(target_arch = "wasm32")))]
pub use crate::three::{SimplifiedMesh, SimplifyOptions};

/// What `cargo test render_test` finds without the `gpu-tests` feature, so
/// that a run without the GPU tests says why.
#[cfg(all(test, not(feature = "gpu-tests")))]
mod render_test {
    #[test]
    #[ignore = "the GPU tests are not in this build: add `--features gpu-tests`"]
    fn gpu_tests_need_their_feature() {}
}
