//! Paced presentation of frame generation's two images per drawn frame on
//! macOS: both are taken straight from the window's `CAMetalLayer` (through
//! wgpu's Metal surface) and presented with Metal's
//! `presentDrawable:afterMinimumDuration:`, so each stays on screen at
//! least about half a drawn frame, and the display shows them evenly
//! instead of in bunches of two. Each drawable also reports when it really
//! reached the screen (`addPresentedHandler:`), which is how the presented
//! rate and pacing are measured (`Graphics::frame_generation_stats`).
//!
//! On a display with a fixed refresh rate the generated image is shown as
//! soon as it is drawn, and the drawn one at least half a drawn frame less
//! half a refresh later (`drawn_wait`), so below half the display's rate
//! the two are spread over the frame instead of landing on consecutive
//! refreshes. A longer wait only slows the game down. (A first version
//! waited half a drawn frame less half a refresh: measured on a 120 Hz
//! panel, that wait fed back into the drawn interval it was taken from and
//! settled at 20 to 30 drawn frames a second.) With variable refresh the
//! display can show each image when asked, and half the *drawing* time (not
//! the measured interval, which includes this wait) is the duration to ask
//! for: `min_duration`'s `variable` argument, the seam for that.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use objc2_06::msg_send;
use objc2_06::rc::Retained;
use objc2_06::runtime::{AnyObject, ProtocolObject};
use objc2_metal::MTLTexture;
use objc2_quartz_core::CAMetalDrawable;

type Metal = wgpu::hal::api::Metal;

/// How long the last image stays on screen at least before the next one
/// is shown: nothing on a fixed-rate display (vsync paces it), half of
/// `draw_time` (seconds a drawn frame takes to make, without waits) with
/// `variable` refresh.
pub(crate) fn min_duration(draw_time: f64, variable: bool) -> f64 {
    if variable { draw_time * 0.5 } else { 0.0 }
}

/// How long the generated image stays on screen at least before the drawn
/// one follows it: half the drawn frames' `interval` less half a `refresh`
/// period (seconds), so that below half the display's rate the two don't
/// land on consecutive refreshes followed by a long gap. Only the drawn
/// image waits, and less than half the interval, so the wait can't hold
/// up the next frame's images and feed back into the interval.
pub(crate) fn drawn_wait(interval: f64, refresh: f64) -> f64 {
    (interval * 0.5 - refresh * 0.5).clamp(0.0, 0.1)
}

/// Adaptive vsync on a variable refresh display (in fullscreen): how long
/// each frame stays on screen at least, so frames reach the screen at an
/// even pace: the game's present `rate` (`Graphics::set_frame_limit`), held
/// to the display's `bounds` (its shortest and longest frame time, seconds;
/// the shortest a little over its top refresh rate). Without a rate, the
/// shortest: frames are shown as they come.
///
/// Measured on a 120 Hz panel in fullscreen: a request rounds up to the
/// panel's 4.17 ms steps, so frames held to 20 ms reach the screen every
/// 20.83 ms exactly, where the same frames presented as they come land
/// 12.5 to 29.2 ms apart in no order; held to 22.2 ms they show every 25
/// ms. A hold shorter than the frames take changes nothing.
pub(crate) fn adaptive_hold(rate: Option<f32>, bounds: (f64, f64)) -> f64 {
    let (shortest, longest) = bounds;
    rate.map_or(shortest, |hz| {
        (1.0 / f64::from(hz)).clamp(shortest, longest.max(shortest))
    })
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
        // is presented (or dropped) by this module only. The surface's guard
        // ends with this block, before wgpu is called again (as in
        // `metalfx::macos`: no hal guard is held across a wgpu call).
        let drawable = unsafe {
            let hal = surface.as_hal::<Metal>()?;
            objc2_06::rc::autoreleasepool(|_| hal.render_layer().lock().nextDrawable())?
        };
        let raw: Retained<ProtocolObject<dyn MTLTexture>> = drawable.texture();
        // SAFETY: the drawable's texture is wrapped with the layer's format
        // and size (the surface's configuration) and lives no longer than
        // the drawable.
        unsafe {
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
    #[doc(hidden)]
    pub fn present(&self, device: &wgpu::Device, queue: &wgpu::Queue, drawable: Drawable, min_duration: f64) {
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

    /// On a real `CAMetalLayer` (no window): a drawable is taken from the
    /// layer, drawn into through wgpu, and presented after a duration.
    #[cfg(feature = "3d")]
    #[test]
    fn a_drawable_from_the_layer_is_drawn_into_and_presented() {
        use crate::render::render_test_support::{SurfaceGpu, TestGpu, gpu_with_surface};
        use objc2_quartz_core::CAMetalLayer;
        // Declared first, so it is dropped after the surface made on it.
        let layer = CAMetalLayer::new();
        let Some(SurfaceGpu {
            surface,
            adapter,
            gpu: TestGpu { device, queue, .. },
        }) = gpu_with_surface(|instance| {
            // SAFETY: the layer outlives the surface (see above).
            unsafe {
                instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
                    std::ptr::from_ref::<CAMetalLayer>(&layer).cast_mut().cast(),
                ))
            }
            .map_err(|e| format!("no surface on a CAMetalLayer ({e}): the Metal backend is needed"))
        })
        else {
            return;
        };
        let config = surface
            .get_default_config(&adapter, 16, 16)
            .expect("the layer takes a configuration");
        surface.configure(&device, &config);
        let paced = super::PacedPresent::default();
        let drawable = paced
            .acquire(&device, &surface, config.format, (16, 16))
            .expect("the layer hands out a drawable");
        let view = drawable.texture.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::RED),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }));
        queue.submit([encoder.finish()]);
        paced.present(&device, &queue, drawable, 0.0);
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        // A layer in no window is never shown: no presented time comes back,
        // and nothing failed.
        let mut times = Vec::new();
        paced.take_presented(&mut times);
        assert!(times.iter().all(|t| *t > 0.0));
    }

    #[test]
    fn a_fixed_rate_display_waits_for_vsync_only() {
        // No extra wait, whatever the frames cost: it would feed back into
        // the drawn interval and slow the game down.
        assert_eq!(min_duration(1.0 / 60.0, false), 0.0);
        assert_eq!(min_duration(1.0 / 25.0, false), 0.0);
        // Variable refresh: half the drawing time.
        assert_eq!(min_duration(0.02, true), 0.01);
    }

    #[test]
    fn adaptive_vsync_holds_frames_to_the_rate_inside_the_range() {
        let bounds = (1.0 / 116.0, 1.0 / 24.0);
        // The game's rate.
        assert_eq!(super::adaptive_hold(Some(50.0), bounds), 0.02);
        // Faster than the display: its top rate (a little under).
        assert_eq!(super::adaptive_hold(Some(500.0), bounds), bounds.0);
        // Slower than its range: the longest it can wait.
        assert_eq!(super::adaptive_hold(Some(10.0), bounds), bounds.1);
        // No rate: as frames come, never over the top rate.
        assert_eq!(super::adaptive_hold(None, bounds), bounds.0);
    }

    #[test]
    fn the_drawn_image_waits_half_a_frame_less_half_a_refresh() {
        let refresh = 1.0 / 120.0;
        // At half the display's rate or faster: no wait beyond vsync's (less
        // than a refresh, so the next one shows it anyway).
        assert!((super::drawn_wait(1.0 / 60.0, refresh) - refresh * 0.5).abs() < 1e-9);
        assert!(super::drawn_wait(1.0 / 90.0, refresh) < refresh);
        assert_eq!(super::drawn_wait(1.0 / 120.0, refresh), 0.0);
        // At 30: a refresh and a half, so it lands two refreshes after the
        // generated one, evenly between the drawn frames.
        let w = super::drawn_wait(1.0 / 30.0, refresh);
        assert!(w > refresh && w < 2.0 * refresh, "{w}");
        assert!(w < 0.5 / 30.0, "less than half the interval: it can't feed back");
    }
}
