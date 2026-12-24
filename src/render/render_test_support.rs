//! What `src/render/render_test_support.rs` in `crates/ponko_render` leaves to the engine.

#[allow(unused_imports)]
pub use ponko_render::render::render_test_support::*;

/// Game context with the production renderer drawing to a texture, no window.
#[cfg(feature = "3d")]
pub(super) fn offscreen_ctx(size: (u32, u32)) -> Option<crate::ctx::Ctx> {
    let gpu = gpu()?;
    let mut ctx = crate::ctx::Ctx::new(1.0 / 60.0, glam::Vec2::new(size.0 as f32, size.1 as f32));
    ctx.audio.headless = true;
    ctx.gfx.renderer = Some(super::gpu::Renderer::offscreen(gpu, size));
    Some(ctx)
}

/// [`offscreen_ctx`] on a device that asks for as many sampled textures per
/// shader stage as the engine's windows do (up to 24), where the adapter has
/// them: the 3D features that take a slot past the 16 every device has (decals,
/// global illumination, the terrain height map). `None` (the test skips,
/// logging why) without a GPU, or when the adapter or the forced tier has
/// fewer than `slots`.
#[cfg(feature = "3d")]
pub(super) fn offscreen_ctx_with_slots(size: (u32, u32), slots: u32) -> Option<crate::ctx::Ctx> {
    let gpu = gpu_with(|adapter| {
        Ok(wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits {
                max_sampled_textures_per_shader_stage: adapter
                    .limits()
                    .max_sampled_textures_per_shader_stage
                    .clamp(16, 24),
                ..wgpu::Limits::default()
            },
            ..Default::default()
        })
    })?;
    let have = gpu.device.limits().max_sampled_textures_per_shader_stage;
    if have < slots {
        skip(format_args!(
            "needs {slots} sampled textures per shader stage; this device (or the forced tier) has {have}"
        ));
        return None;
    }
    let mut ctx = crate::ctx::Ctx::new(1.0 / 60.0, glam::Vec2::new(size.0 as f32, size.1 as f32));
    ctx.audio.headless = true;
    ctx.gfx.renderer = Some(super::gpu::Renderer::offscreen(gpu, size));
    Some(ctx)
}

pub(super) use ponko_image_diff::{Diff, Tolerance};
