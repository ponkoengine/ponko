//! Builds without the `window` feature have no GPU: `Renderer` has no
//! values, so `Ctx::renderer` is always `None` and these are never called.

use glam::Mat4;

use super::batch::DrawList;
use super::{FrameStatus, RenderStats, Screenshot};
use crate::color::Color;

#[doc(hidden)]
pub enum Renderer {}

impl Renderer {
    pub fn stats(&self) -> RenderStats {
        match *self {}
    }
    pub fn pipeline_stats(&self) -> super::PipelineStats {
        match *self {}
    }
    pub fn gpu_lost(&self) -> Option<String> {
        match *self {}
    }
    pub fn take_screenshot(&mut self) -> Option<Screenshot> {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn warm_pipelines_until(&mut self, _deadline: Option<crate::perf::Instant>) -> (usize, usize) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn warm_pipelines_listed(
        &mut self,
        _listed: &[(u64, u8)],
        _deadline: Option<crate::perf::Instant>,
    ) -> (usize, usize) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn pipeline_variants(&self) -> Vec<(u64, u8)> {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn shader_rebuild_progress(&self) -> Option<(usize, usize)> {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn open_pipeline_cache(&mut self, _dir: &std::path::Path) -> super::PipelineDiskCache {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn save_pipeline_cache(&self) -> std::io::Result<usize> {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn visit_mesh_costs(&self, _visit: impl FnMut(u32, usize, usize, usize, usize)) {
        match *self {}
    }
    pub fn set_draw_hidden(&mut self, _on: bool, _always: bool) {
        match *self {}
    }
    pub fn detail(&self) -> super::RenderDetail {
        match *self {}
    }
    pub fn gpu_passes(&self) -> &[super::report::GpuPass] {
        match *self {}
    }
    pub fn gpu_passes_not_timed(&self) -> &[&'static str] {
        match *self {}
    }
    pub fn gpu_pass_room(&self) -> (u32, u32) {
        match *self {}
    }
    pub fn gpu_untimed(&self) -> Option<super::report::GpuUntimed> {
        match *self {}
    }
    #[doc(hidden)]
    pub fn set_gpu_timing_every(&mut self, _n: u32) {
        match *self {}
    }
    pub fn gpu_frame(&self) -> Option<(&[super::report::PassSpan], u64)> {
        match *self {}
    }
    pub fn capabilities(&self) -> &super::GpuCapabilities {
        match *self {}
    }
    pub fn metalfx_temporal_render_scale(&self) -> Option<super::RenderScaleRange> {
        match *self {}
    }
    pub fn display_wait_ms(&self) -> f32 {
        match *self {}
    }
    pub fn max_texture_size(&self) -> u32 {
        match *self {}
    }
    pub fn residency(&self) -> Option<super::report::GpuResidency> {
        match *self {}
    }
    pub fn gpu_memory(&self) -> Option<super::report::GpuMemory> {
        match *self {}
    }
    pub fn video_memory(&self) -> Option<super::report::VideoMemory> {
        match *self {}
    }
    pub fn texture_alpha_memory(&self) -> Option<super::report::TextureAlphaMemory> {
        match *self {}
    }
    pub fn create_texture(&mut self, _width: u32, _height: u32, _rgba: &[u8]) -> u32 {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn create_texture_with_mips(&mut self, _width: u32, _height: u32, _chain: &[u8]) -> u32 {
        match *self {}
    }
    #[cfg(feature = "compressed-textures")]
    pub fn compressed_formats(&self) -> super::block_format::GpuFormats {
        match *self {}
    }
    #[cfg(feature = "compressed-textures")]
    pub fn create_compressed_texture(&mut self, _image: &super::block_format::CompressedImage) -> u32 {
        match *self {}
    }
    #[cfg(feature = "compressed-textures")]
    pub fn replace_compressed_texture(&mut self, _id: u32, _image: &super::block_format::CompressedImage) {
        match *self {}
    }
    #[cfg(all(feature = "3d", feature = "compressed-textures"))]
    pub fn create_compressed_texture_array(&mut self, _id: u32, _layers: &[&super::block_format::CompressedImage]) {}
    pub fn ui_layer_texture(&mut self, _i: usize) -> u32 {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn create_render_target(&mut self, _width: u32, _height: u32, _mips: bool) -> u32 {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn write_render_target(&mut self, _id: u32, _width: u32, _height: u32, _texels: &[u8]) {
        match *self {}
    }
    #[cfg(all(feature = "video", not(target_arch = "wasm32")))]
    pub fn update_texture_yuv(&mut self, _id: u32, _planes: &crate::video::yuv::Planes<'_>) {
        match *self {}
    }
    pub fn update_texture(&mut self, _id: u32, _width: u32, _height: u32, _rgba: &[u8]) {
        match *self {}
    }
    pub fn set_sampling(&mut self, _id: u32, _nearest: bool, _repeat: bool) {
        match *self {}
    }
    pub fn update_texture_region(&mut self, _id: u32, _at: [u32; 2], _size: [u32; 2], _rgba: &[u8]) {
        match *self {}
    }
    pub fn replace_texture(&mut self, _id: u32, _width: u32, _height: u32, _rgba: &[u8]) {
        match *self {}
    }
    pub fn free_texture(&mut self, _id: u32) {
        match *self {}
    }
    pub fn set_sprite_shader(
        &mut self,
        _id: u32,
        _name: &str,
        _composed: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        match *self {}
    }
    pub fn set_effect2d(&mut self, _id: u32, _name: &str, _composed: &str) -> Result<(), Box<super::ShaderDiagnostic>> {
        match *self {}
    }

    pub fn free_effect2d(&mut self, _id: u32) {
        match *self {}
    }

    pub fn free_sprite_shader(&mut self, _id: u32) {
        match *self {}
    }
    pub fn set_sprite_material(
        &mut self,
        _id: u32,
        _shader: Option<u32>,
        _params: &[glam::Vec4; 4],
        _textures: [Option<u32>; 2],
    ) {
        match *self {}
    }
    pub fn free_sprite_material(&mut self, _id: u32) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn free_material(&mut self, _id: u32) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn free_shader(&mut self, _id: u32) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn free_effect(&mut self, _id: u32) {
        match *self {}
    }

    #[cfg(feature = "3d")]
    pub fn free_sky_shader(&mut self, _id: u32) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn free_compute(&mut self, _id: u32) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn free_texture_array(&mut self, _id: u32) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn set_baked_lighting(&mut self, _layers: Option<&crate::three::bake::GpuBaked>) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn create_terrain_height_map(
        &mut self,
        _desc: crate::three::TerrainHeightMapDesc,
    ) -> Result<(), crate::error::Error> {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn free_terrain_height_map(&mut self) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn write_terrain_heights(&mut self, _at: [u32; 2], _size: [u32; 2], _texels: &[f32]) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn check_material_inputs(&self, _desc: &crate::three::MaterialDesc) -> Result<(), crate::error::Error> {
        Ok(())
    }

    #[cfg(feature = "3d")]
    pub fn set_material_globals(&mut self, _values: [[f32; 4]; 16]) {}

    #[cfg(feature = "3d")]
    pub fn create_material(&mut self, _id: u32, _desc: &crate::three::GpuMaterialDesc) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn update_material(
        &mut self,
        _id: u32,
        _desc: &crate::three::GpuMaterialDesc,
        _batches: &[Option<crate::three::instances::Batch>],
    ) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn supports_decals(&self) -> bool {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn warm_pipelines(&mut self) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn supports_gi(&self) -> bool {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn computes_as_fragments(&self) -> bool {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn max_texture_array_size(&self) -> (u32, u32) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn create_texture_array(&mut self, _id: u32, _width: u32, _height: u32, _layers: &[&[u8]], _linear: bool) {
        match *self {}
    }

    #[cfg(feature = "3d")]
    pub fn update_texture_array(&mut self, _: u32, _: [u32; 2], _: [u32; 2], _: &[&[u8]]) {
        match *self {}
    }

    #[cfg(feature = "3d")]
    pub fn create_gpu_buffer(&mut self, _: u32, _: u32, _: &[glam::Vec4]) {}
    #[cfg(feature = "3d")]
    pub fn free_gpu_buffer(&mut self, _: u32) {}
    #[cfg(feature = "3d")]
    pub fn write_gpu_buffer(&mut self, _: u32, _: u32, _: &[glam::Vec4]) {}
    #[cfg(feature = "3d")]
    pub fn read_gpu_buffer(&mut self, _: u32, _: u32, _: u32, _: u32) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn read_render_target(&mut self, _: u32, _: u32, _: [u32; 2], _: [u32; 2]) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn submit_readbacks(&mut self) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn collect_readbacks(
        &mut self,
        _: impl FnMut(u32, Result<&[glam::Vec4], (crate::error::ErrorKind, &'static str)>),
    ) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn set_gpu_buffer_motion(&mut self, _: u32, _: bool) {}
    #[cfg(feature = "3d")]
    pub fn shift_origin(&mut self, _: glam::Vec3, _: &[Option<crate::three::instances::Batch>]) {}
    #[cfg(feature = "3d")]
    pub fn set_instance_batch(&mut self, _: u32, _: Option<&crate::three::instances::Batch>) {}
    #[cfg(feature = "3d")]
    pub fn write_instance_records(&mut self, _: u32, _: &crate::three::instances::Batch, _: &[u32]) {}
    #[cfg(feature = "3d")]
    pub fn move_instances(&mut self, moves: impl FnOnce(&mut dyn FnMut(u32, crate::three::instances::Moved<'_>))) {
        moves(&mut |_, _| {});
    }
    #[cfg(feature = "3d")]
    pub fn instance_paths_on_gpu(&self, _: u32) -> bool {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn advance_instance_paths(
        &mut self,
        _: u32,
        _: &crate::three::instances::Batch,
        _: &crate::three::paths::PathFrame<'_>,
    ) {
    }
    #[cfg(feature = "3d")]
    pub fn set_crowd(&mut self, _: u32, _: Option<&crate::three::crowd::CrowdData>) {}
    #[cfg(feature = "3d")]
    pub fn set_crowd_looks(&mut self, _: u32, _: u32, _: &[crate::three::crowd::CrowdLook]) {}
    pub fn set_mesh_gpu_buffer(&mut self, _: u32, _: u32, _: u32) {}
    #[cfg(feature = "3d")]
    pub fn create_compute(
        &mut self,
        _id: u32,
        _name: &str,
        _source: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn replace_compute(
        &mut self,
        _id: u32,
        _name: &str,
        _source: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn create_sky_shader(
        &mut self,
        _name: &str,
        _source: &str,
    ) -> Result<u32, Box<crate::render::ShaderDiagnostic>> {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn replace_sky_shader(
        &mut self,
        _id: u32,
        _name: &str,
        _source: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn create_effect(
        &mut self,
        _id: u32,
        _name: &str,
        _source: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn replace_effect(
        &mut self,
        _id: u32,
        _name: &str,
        _source: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn create_shader(
        &mut self,
        _id: u32,
        _name: &str,
        _source: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn replace_shader(
        &mut self,
        _id: u32,
        _name: &str,
        _source: &str,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn create_mesh(
        &mut self,
        _id: u32,
        _data: &crate::render::MeshData,
        _parts: &[(std::ops::Range<u32>, crate::render::Material)],
        _skinned: bool,
    ) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn update_mesh(
        &mut self,
        _id: u32,
        _data: &crate::render::MeshData,
        _parts: &[(std::ops::Range<u32>, crate::render::Material)],
    ) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn free_mesh(&mut self, _id: u32) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn replace_occlusion(&mut self, _slot: &mut Option<crate::three::occlusion::OcclusionGrid>) {
        match *self {}
    }
    #[cfg(feature = "3d")]
    #[doc(hidden)]
    pub fn quality_sample(&self) -> Option<crate::three::autotune::Sample> {
        None
    }
    #[cfg(feature = "3d")]
    pub fn prepare_3d(&mut self, _scene: &crate::three::Scene3D<'_>, _clear: Color, _collect_ms: f32) -> bool {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn prepare_3d_views<'a>(
        &mut self,
        _main: (
            &crate::three::Scene3D<'a>,
            super::viewport::Viewport,
            crate::color::Color,
        ),
        _views: impl ExactSizeIterator<
            Item = (
                crate::three::Scene3D<'a>,
                super::viewport::Viewport,
                crate::color::Color,
            ),
        >,
        _collect_ms: f32,
    ) -> bool {
        match *self {}
    }
    #[cfg(feature = "3d")]
    pub fn drop_3d_views(&mut self) {
        match *self {}
    }
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        _world: &mut DrawList,
        _ui: &mut DrawList,
        _panels: &mut [super::batch::PanelDraw],
        _clear: Color,
        _world_view: Mat4,
        _ui_view: Mat4,
        _capture: bool,
        _lights: &crate::light2d::Lighting2D,
        _cameras2d: &[super::viewport::Camera2DFrame],
        _post2d: (&crate::post2d::Post2D, f32),
        _masks: &super::masks::MaskTable,
    ) -> FrameStatus {
        match *self {}
    }
}
