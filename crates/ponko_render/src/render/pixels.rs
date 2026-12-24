//! The window's pixels, for the GPU.

use glam::{Mat4, Vec2};

/// Maps window pixels ((0, 0) top-left, y down) to wgpu clip space
/// (x right, y up, both -1..1).
#[doc(hidden)]
pub fn screen_projection(size: Vec2) -> Mat4 {
    let size = size.max(Vec2::ONE);
    Mat4::from_cols(
        glam::vec4(2.0 / size.x, 0.0, 0.0, 0.0),
        glam::vec4(0.0, -2.0 / size.y, 0.0, 0.0),
        glam::vec4(0.0, 0.0, 1.0, 0.0),
        glam::vec4(-1.0, 1.0, 0.0, 1.0),
    )
}

/// The size of the window's drawable area in physical pixels: the whole
/// window. winit's `inner_size` is that everywhere but iOS, where it is the
/// safe area's (the outer size is the screen's, which the view fills).
#[cfg(feature = "window")]
#[doc(hidden)]
pub fn surface_size(window: &winit::window::Window) -> winit::dpi::PhysicalSize<u32> {
    #[cfg(target_os = "ios")]
    return window.outer_size();
    #[cfg(not(target_os = "ios"))]
    window.inner_size()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_projection_maps_corners() {
        let p = screen_projection(Vec2::new(800.0, 600.0));
        let clip = |x: f32, y: f32| p.project_point3(glam::vec3(x, y, 0.0)).truncate();
        assert!(clip(0.0, 0.0).abs_diff_eq(Vec2::new(-1.0, 1.0), 1e-6));
        assert!(clip(800.0, 600.0).abs_diff_eq(Vec2::new(1.0, -1.0), 1e-6));
        assert!(clip(400.0, 300.0).abs_diff_eq(Vec2::ZERO, 1e-6));
    }
}

/// `color` as a render pass clears to it: in linear light, which is what an
/// sRGB render target expects.
#[cfg(feature = "window")]
pub(crate) fn linear_wgpu(color: crate::color::Color) -> wgpu::Color {
    let [r, g, b, a] = color.to_linear();
    wgpu::Color { r, g, b, a }
}
