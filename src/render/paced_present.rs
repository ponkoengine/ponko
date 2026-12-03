//! Paced presentation of frame generation's two images per drawn frame on
//! macOS: both are taken straight from the window's `CAMetalLayer` (through
//! wgpu's Metal surface) and presented with Metal's
//! `presentDrawable:afterMinimumDuration:`, so each stays on screen at
//! least about half a drawn frame, and the display shows them evenly
//! instead of in bunches of two. Each drawable also reports when it really
//! reached the screen (`addPresentedHandler:`), which is how the presented
//! rate and pacing are measured (`Graphics::frame_generation_stats`).
//!
//! On a display with a fixed refresh rate the duration is half the drawn
//! frame's interval less half a refresh, so that at half the display's rate
//! each image gets exactly one refresh. With variable refresh, the full half
//! interval could be passed (`min_duration`'s `variable` argument): the seam
//! for presenting at exact times.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use objc2_06::msg_send;
use objc2_06::rc::Retained;
use objc2_06::runtime::{AnyObject, ProtocolObject};
use objc2_metal::MTLTexture;
use objc2_quartz_core::CAMetalDrawable;

type Metal = wgpu::hal::api::Metal;

/// How long the last image stays on screen at least before the next one
/// is shown: half the drawn frames' `interval` (seconds), less half a
/// `refresh` period on a fixed-rate display (not with `variable` refresh).
pub(crate) fn min_duration(interval: f64, refresh: f64, variable: bool) -> f64 {
    let half = interval * 0.5;
    if variable {
        half
    } else {
        (half - refresh * 0.5).max(0.0)
    }
}

/// One drawable taken from the layer, wrapped as a wgpu texture to draw
/// into.
pub(crate) struct Drawable {
    drawable: Retained<ProtocolObject<dyn CAMetalDrawable>>,
    pub texture: wgpu::Texture,
}

/// The pacer: when images reached the screen, for the statistics.
#[derive(Default)]
pub(crate) struct PacedPresent {
    /// Times (host seconds) images reached the screen, oldest first; filled
    /// by Metal's presented handlers on its own thread.
    presented: Arc<Mutex<VecDeque<f64>>>,
}

/// How many presented times are kept.
const KEPT: usize = 512;

impl PacedPresent {
    /// The window layer's next drawable as a texture of `format` and
    /// `size`. `None` where the surface isn't Metal's or no drawable came
    /// (the window is hidden).
    pub(crate) fn acquire(
        &self,
        device: &wgpu::Device,
        surface: &wgpu::Surface<'_>,
        format: wgpu::TextureFormat,
        size: (u32, u32),
    ) -> Option<Drawable> {
        // SAFETY: the layer is wgpu's Metal surface's own, locked for this
        // call; `nextDrawable` hands out a drawable wgpu doesn't track, which
        // is presented (or dropped) by this module only. The texture is
        // wrapped with the layer's format and size (the surface's
        // configuration) and lives no longer than the drawable.
        unsafe {
            let hal = surface.as_hal::<Metal>()?;
            let drawable = objc2_06::rc::autoreleasepool(|_| hal.render_layer().lock().nextDrawable())?;
            let raw: Retained<ProtocolObject<dyn MTLTexture>> = drawable.texture();
            let hal_texture = wgpu::hal::metal::Device::texture_from_raw(
                raw,
                format,
                objc2_metal::MTLTextureType::Type2D,
                1,
                1,
                wgpu::hal::CopyExtent {
                    width: size.0,
                    height: size.1,
                    depth: 1,
                },
                None,
            );
            let texture = device.create_texture_from_hal::<Metal>(
                hal_texture,
                &wgpu::TextureDescriptor {
                    label: Some("frame generation drawable"),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                },
                wgpu::TextureUses::COLOR_TARGET,
            );
            Some(Drawable { drawable, texture })
        }
    }

    /// Presents `drawable` once it is drawn (after everything submitted
    /// before), at least `min_duration` seconds after the image before it
    /// reached the screen.
    pub(crate) fn present(&self, device: &wgpu::Device, queue: &wgpu::Queue, drawable: Drawable, min_duration: f64) {
        let presented = self.presented.clone();
        let handler = block2::RcBlock::new(move |shown: std::ptr::NonNull<AnyObject>| {
            // SAFETY: Metal calls this with the drawable that was shown;
            // `presentedTime` is a CFTimeInterval property of MTLDrawable.
            let time: f64 = unsafe { msg_send![shown.as_ref(), presentedTime] };
            // 0 means it was never shown (dropped by the system).
            if time > 0.0
                && let Ok(mut times) = presented.lock()
            {
                if times.len() >= KEPT {
                    times.pop_front();
                }
                times.push_back(time);
            }
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("frame generation present"),
        });
        // SAFETY: a raw-only encoder (wgpu records nothing else into it);
        // `addPresentedHandler:` (MTLDrawable, macOS 10.15.4) takes a block
        // Metal copies; `presentDrawable:afterMinimumDuration:`
        // (MTLCommandBuffer, macOS 10.15.4) schedules the drawable, which is
        // retained by the command buffer, after this buffer completes.
        unsafe {
            let raw: &ProtocolObject<dyn CAMetalDrawable> = &drawable.drawable;
            let _: () = msg_send![raw, addPresentedHandler: &*handler];
            encoder.as_hal_mut::<Metal, _, _>(|hal| {
                if let Some(buffer) = hal.and_then(|h| h.raw_command_buffer()) {
                    let _: () = msg_send![buffer, presentDrawable: raw, afterMinimumDuration: min_duration];
                }
            });
        }
        queue.submit([encoder.finish()]);
        drop(drawable.texture);
    }

    /// The times (host seconds) images reached the screen since the last
    /// call, oldest first.
    pub(crate) fn take_presented(&self, into: &mut Vec<f64>) {
        if let Ok(mut times) = self.presented.lock() {
            into.extend(times.drain(..));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::min_duration;

    #[test]
    fn each_image_gets_one_refresh_at_half_the_displays_rate() {
        let refresh = 1.0 / 120.0;
        // Drawn at 60 on a 120 Hz display: well under one refresh, so each
        // image is shown on the next one.
        let d = min_duration(1.0 / 60.0, refresh, false);
        assert!(d > 0.0 && d < refresh * 0.75, "{d}");
        // Drawn at 35: more than one refresh, fewer than two.
        let d = min_duration(1.0 / 35.0, refresh, false);
        assert!(d > refresh && d < 2.0 * refresh, "{d}");
        // Faster than half the rate: no wait beyond vsync's.
        assert_eq!(min_duration(1.0 / 120.0, refresh, false), 0.0);
        // Variable refresh: exactly half the interval.
        assert_eq!(min_duration(0.02, refresh, true), 0.01);
    }
}
