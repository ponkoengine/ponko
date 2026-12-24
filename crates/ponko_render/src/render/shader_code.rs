//! Shader modules, layouts and pipelines made so that Direct3D 12 can
//! build the pipelines from cached bytecode (see `dx12_shaders`).
//!
//! The engine makes its WGSL modules with [`ShaderCode::new`], its bind
//! group and pipeline layouts with [`bind_group_layout`] and
//! [`pipeline_layout`], and its pipelines with [`render_pipeline`] and
//! [`compute_pipeline`]. On every backend but Direct3D 12 (and there
//! without the cache) they are exactly wgpu's calls. With the cache they
//! also remember what it needs: each module's WGSL (while its
//! [`ShaderCode`] lives) and each layout's entries.

use std::borrow::Cow;
use std::sync::Arc;

/// A WGSL shader module, with its code where the device has the
/// Direct3D 12 shader cache. Derefs to the [`wgpu::ShaderModule`] for
/// descriptors; keep it (not a clone of the module) for as long as
/// pipelines are made of it, or they are compiled by wgpu.
#[derive(Clone)]
#[doc(hidden)]
pub struct ShaderCode(Arc<Inner>);

struct Inner {
    module: wgpu::ShaderModule,
    #[cfg(windows)]
    source: Option<Arc<super::dx12_shaders::ModuleSource>>,
}

#[cfg(windows)]
impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(source) = &self.source {
            source.shaders.module_dropped(&self.module);
        }
    }
}

impl std::ops::Deref for ShaderCode {
    type Target = wgpu::ShaderModule;
    fn deref(&self) -> &wgpu::ShaderModule {
        &self.0.module
    }
}

// A browser's shader module belongs to the page's thread.
#[cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
impl ShaderCode {
    /// `device.create_shader_module` of `wgsl`, keeping the code for the cache.
    pub fn new(device: &wgpu::Device, label: Option<&str>, wgsl: impl Into<Cow<'static, str>>) -> Self {
        let wgsl: Cow<'static, str> = wgsl.into();
        #[cfg(windows)]
        if let Some(shaders) = super::dx12_shaders::Dx12Shaders::of(device) {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label,
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(&wgsl)),
            });
            let source = Arc::new(super::dx12_shaders::ModuleSource::new(shaders.clone(), label, wgsl));
            shaders.module_made(&module, &source);
            return Self(Arc::new(Inner {
                module,
                source: Some(source),
            }));
        }
        Self(Arc::new(Inner {
            module: device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label,
                source: wgpu::ShaderSource::Wgsl(wgsl),
            }),
            #[cfg(windows)]
            source: None,
        }))
    }
}

/// `device.create_bind_group_layout`, remembered for the Direct3D 12 cache.
pub(crate) fn bind_group_layout(
    device: &wgpu::Device,
    desc: &wgpu::BindGroupLayoutDescriptor<'_>,
) -> wgpu::BindGroupLayout {
    let layout = device.create_bind_group_layout(desc);
    #[cfg(windows)]
    if let Some(shaders) = super::dx12_shaders::Dx12Shaders::of(device) {
        shaders.bind_group_layout_made(&layout, desc.entries);
    }
    layout
}

/// `device.create_pipeline_layout`, remembered for the Direct3D 12 cache
/// when its bind group layouts were made with [`bind_group_layout`].
#[doc(hidden)]
pub fn pipeline_layout(device: &wgpu::Device, desc: &wgpu::PipelineLayoutDescriptor<'_>) -> wgpu::PipelineLayout {
    let layout = device.create_pipeline_layout(desc);
    #[cfg(windows)]
    if let Some(shaders) = super::dx12_shaders::Dx12Shaders::of(device) {
        shaders.pipeline_layout_made(&layout, desc);
    }
    layout
}

thread_local! {
    /// How deep this thread is in a frame's own work, and the pipelines it
    /// made there since they were last taken.
    static IN_FRAME: std::cell::Cell<(u32, usize)> = const { std::cell::Cell::new((0, 0)) };
}

/// While it lives, this thread prepares or draws a frame: a pipeline made
/// meanwhile makes that frame longer, and is counted (see [`take_in_frame`]).
pub(crate) struct InFrame(());

impl InFrame {
    pub fn enter() -> Self {
        let (depth, made) = IN_FRAME.get();
        IN_FRAME.set((depth + 1, made));
        Self(())
    }
}

impl Drop for InFrame {
    fn drop(&mut self) {
        let (depth, made) = IN_FRAME.get();
        IN_FRAME.set((depth.saturating_sub(1), made));
    }
}

/// Runs `build`, whose pipelines the caller counts itself.
#[doc(hidden)]
pub fn apart<R>(build: impl FnOnce() -> R) -> R {
    let (_, before) = IN_FRAME.get();
    let built = build();
    let (depth, _) = IN_FRAME.get();
    IN_FRAME.set((depth, before));
    built
}

/// The pipelines this thread's frames made themselves since the last call
/// (those of the material shaders are counted by `pipeline_cache.rs`).
#[cfg(feature = "3d")]
pub(crate) fn take_in_frame() -> usize {
    let (depth, made) = IN_FRAME.get();
    IN_FRAME.set((depth, 0));
    made
}

fn made() {
    let (depth, made) = IN_FRAME.get();
    IN_FRAME.set((depth, made + usize::from(depth > 0)));
}

/// `device.create_render_pipeline(desc)`: from cached bytecode on
/// Direct3D 12 where it can be (modules made with [`ShaderCode::new`],
/// layout with [`pipeline_layout`]).
pub(crate) fn render_pipeline(
    device: &wgpu::Device,
    desc: &wgpu::RenderPipelineDescriptor<'_>,
) -> wgpu::RenderPipeline {
    made();
    #[cfg(windows)]
    if let Some(shaders) = super::dx12_shaders::Dx12Shaders::of(device)
        && let Some(pipeline) = shaders.render_pipeline(desc)
    {
        return pipeline;
    }
    device.create_render_pipeline(desc)
}

/// `device.create_compute_pipeline(desc)`: from cached bytecode on
/// Direct3D 12 where it can be.
pub(crate) fn compute_pipeline(
    device: &wgpu::Device,
    desc: &wgpu::ComputePipelineDescriptor<'_>,
) -> wgpu::ComputePipeline {
    made();
    #[cfg(windows)]
    if let Some(shaders) = super::dx12_shaders::Dx12Shaders::of(device)
        && let Some(pipeline) = shaders.compute_pipeline(desc)
    {
        return pipeline;
    }
    device.create_compute_pipeline(desc)
}

/// The wrappers above as methods of the device, named like wgpu's own:
/// `device.cached_render_pipeline(&desc)` is [`render_pipeline`].
#[doc(hidden)]
pub trait ShaderDevice {
    fn cached_bind_group_layout(&self, desc: &wgpu::BindGroupLayoutDescriptor<'_>) -> wgpu::BindGroupLayout;
    fn cached_pipeline_layout(&self, desc: &wgpu::PipelineLayoutDescriptor<'_>) -> wgpu::PipelineLayout;
    fn cached_render_pipeline(&self, desc: &wgpu::RenderPipelineDescriptor<'_>) -> wgpu::RenderPipeline;
    fn cached_compute_pipeline(&self, desc: &wgpu::ComputePipelineDescriptor<'_>) -> wgpu::ComputePipeline;
}

impl ShaderDevice for wgpu::Device {
    fn cached_bind_group_layout(&self, desc: &wgpu::BindGroupLayoutDescriptor<'_>) -> wgpu::BindGroupLayout {
        bind_group_layout(self, desc)
    }
    fn cached_pipeline_layout(&self, desc: &wgpu::PipelineLayoutDescriptor<'_>) -> wgpu::PipelineLayout {
        pipeline_layout(self, desc)
    }
    fn cached_render_pipeline(&self, desc: &wgpu::RenderPipelineDescriptor<'_>) -> wgpu::RenderPipeline {
        render_pipeline(self, desc)
    }
    fn cached_compute_pipeline(&self, desc: &wgpu::ComputePipelineDescriptor<'_>) -> wgpu::ComputePipeline {
        compute_pipeline(self, desc)
    }
}
