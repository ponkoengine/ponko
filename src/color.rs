//! Colors for sprites, shapes, text, and materials.
//!
//! See [Drawing](https://ponko.dev/guide/drawing.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `drawing.md`. Game: Coin Dash and Ember Hop,
//! packaged and played by the list of checks (recorded on macOS). Tests: the 2D render tests
//! (`draw_order_render_test.rs`, `views2d_render_test.rs`, `atlas_render_test.rs`, ...). Platforms:
//! Linux, macOS and Windows, headless (the workspace tests in the list of checks). Graphics: the
//! packaged games run in a window on Linux (software Vulkan under Xvfb), macOS and Windows (DirectX
//! 12, WARP when there is no GPU); Coin Dash also runs in headless Chromium and WebKit on WebGL2;
//! offscreen render tests, required on Windows (DirectX 12 on the WARP software adapter) and run on
//! Linux and macOS only where a GPU is found. Missing: a run on Linux and Windows recorded under
//! `check-results/` for this release (#500, #528); the level is tested until it lands (#474).

pub use ponko_base::color::*;

/// `color` as a render pass clears to it: in linear light, which is what an
/// sRGB render target expects.
#[cfg(feature = "window")]
pub(crate) fn linear_wgpu(color: Color) -> wgpu::Color {
    let [r, g, b, a] = color.to_linear();
    wgpu::Color { r, g, b, a }
}
