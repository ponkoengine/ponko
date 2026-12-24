//! A GPU device whose frames another program or another part of this one
//! shows: an embedded game's (`embed.rs`), and that of a game which another
//! process shows (`shown.rs`).

use std::sync::Arc;

/// The host's GPU device, as embedded games share it. Cheap to clone; make
/// one per device and give it to every
/// `Game::embed`.
#[derive(Clone)]
pub struct Gpu {
    #[doc(hidden)]
    pub adapter: wgpu::Adapter,
    #[doc(hidden)]
    pub device: wgpu::Device,
    #[doc(hidden)]
    pub queue: wgpu::Queue,
    #[doc(hidden)]
    pub loss: Arc<super::gpu_loss::Loss>,
    #[cfg(windows)]
    #[doc(hidden)]
    pub dx12_shaders: Option<Arc<super::dx12_shaders::Dx12Shaders>>,
}

impl std::fmt::Debug for Gpu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gpu")
            .field("adapter", &self.adapter.get_info().name)
            .finish_non_exhaustive()
    }
}

impl Gpu {
    /// Wraps a device opened with `device_descriptor`. Sets the device's
    /// lost-device callback.
    #[must_use]
    pub fn new(adapter: wgpu::Adapter, device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let loss = Arc::new(super::gpu_loss::Loss::default());
        loss.watch(&device);
        #[cfg(windows)]
        let dx12_shaders = super::dx12_shaders::Dx12Shaders::open(&adapter, &device);
        Self {
            adapter,
            device,
            queue,
            loss,
            #[cfg(windows)]
            dx12_shaders,
        }
    }

    /// Whether the device was lost: nothing can be drawn on it any more.
    #[cfg(feature = "embed")]
    #[must_use]
    pub fn is_lost(&self) -> bool {
        self.loss.is_lost()
    }
}

impl Gpu {
    /// Opens the GPU a window would get, without one.
    #[doc(hidden)]
    pub fn open() -> Result<Self, String> {
        #[cfg(all(any(test, feature = "test-support"), feature = "window", feature = "3d"))]
        super::render_test_support::take_gpu_place();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backend_options: super::dx12_compiler::backend_options(),
            ..wgpu::InstanceDescriptor::new_without_display_handle_from_env()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter ({e})"))?;
        let descriptor = super::gpu::device_descriptor(&adapter, super::GpuTier::forced());
        let (device, queue) = pollster::block_on(adapter.request_device(&descriptor))
            .map_err(|e| format!("no GPU device on {} ({e})", adapter.get_info().name))?;
        Ok(Self::new(adapter, device, queue))
    }
}
