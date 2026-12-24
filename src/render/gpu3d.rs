//! What `src/render/gpu3d.rs` in `crates/ponko_render` leaves to the engine.

#[cfg(test)]
use crate::render::shader_code::ShaderDevice as _;
#[allow(unused_imports)]
pub use ponko_render::render::gpu3d::*;
mod frame_checks;
#[cfg(test)]
pub(crate) use frame_checks::{depth_after_opaque, last_features};
#[cfg(all(
    not(target_arch = "wasm32"),
    any(all(test, feature = "gpu-tests"), feature = "bench-internals")
))]
mod record_bench;
#[cfg(all(
    not(target_arch = "wasm32"),
    any(all(test, feature = "gpu-tests"), feature = "bench-internals")
))]
pub use record_bench::{RecordBench, RecordScene};
#[cfg(all(
    not(target_arch = "wasm32"),
    any(all(test, feature = "gpu-tests"), feature = "bench-internals")
))]
mod lod_bench;
#[cfg(all(
    not(target_arch = "wasm32"),
    any(all(test, feature = "gpu-tests"), feature = "bench-internals")
))]
pub use lod_bench::{LodBench, LodFrame, LodMemory, LodPath, LodScene};
#[cfg(all(
    not(target_arch = "wasm32"),
    any(all(test, feature = "gpu-tests"), feature = "bench-internals")
))]
mod scene_bench;
#[cfg(all(
    not(target_arch = "wasm32"),
    any(all(test, feature = "gpu-tests"), feature = "bench-internals")
))]
pub use scene_bench::{SceneBench, SceneFrame, SceneKind, SceneSetup};
#[cfg(all(test, feature = "gpu-tests"))]
pub(in crate::render) mod sky_render_test;
#[cfg(all(test, feature = "gpu-tests"))]
mod stencil_render_test;
#[cfg(test)]
pub(crate) use draw_order::SeeThrough;
#[cfg(test)]
pub(crate) use draw_order::StateChanges;
#[cfg(test)]
pub(super) use draw_order::place_particles;
#[cfg(test)]
pub(crate) use history::HistoryReset;
#[cfg(test)]
pub(crate) use instances::{BatchPath, Route};
#[cfg(test)]
pub(crate) use shader_checks::LateShaderError;
#[cfg(test)]
pub(crate) use variants::{Instancing, PipelineRole, ShaderVariant, Sides};

#[cfg(test)]
use glam::{Mat4, Vec3};

#[cfg(test)]
use super::gpu::GpuTexture;

#[cfg(test)]
use crate::three::ShaderKind;
#[cfg(test)]
use crate::three::{GpuMaterialDesc, MeshData};

#[cfg(all(test, feature = "gpu-tests"))]
#[path = "material_render_test.rs"]
mod material_render_test;

#[cfg(test)]
#[path = "gpu3d/water_shaders_test.rs"]
mod water_shaders_test;

#[cfg(all(test, feature = "gpu-tests"))]
#[path = "capabilities_render_test.rs"]
mod capabilities_render_test;
#[cfg(all(test, feature = "gpu-tests"))]
#[path = "post_effects_render_test.rs"]
mod post_effects_render_test;
#[cfg(all(test, feature = "gpu-tests"))]
#[path = "post_links_render_test.rs"]
mod post_links_render_test;
#[cfg(all(test, feature = "gpu-tests"))]
#[path = "shader_reload_render_test.rs"]
mod shader_reload_render_test;
#[cfg(all(test, feature = "gpu-tests"))]
#[path = "skin_motion_render_test.rs"]
mod skin_motion_render_test;
#[cfg(all(test, feature = "gpu-tests"))]
#[path = "vertex_motion_render_test.rs"]
mod vertex_motion_render_test;

#[cfg(all(test, feature = "gpu-tests"))]
#[path = "transmission_render_test.rs"]
mod transmission_render_test;
