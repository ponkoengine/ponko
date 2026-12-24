//! What `src/three/settings.rs` in `crates/ponko_render` leaves to the engine.

#[cfg(test)]
use glam::Vec2;
#[allow(unused_imports)]
pub use ponko_render::three::settings::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaced_settings_get_the_windows_view_at_the_next_frame() {
        let mut ctx = crate::ctx::Ctx::new(1.0 / 60.0, Vec2::new(800.0, 600.0));
        ctx.scene3d = SceneSettings::default();
        let center = Vec2::new(400.0, 300.0);
        let off = ctx.scene3d.camera.screen_ray(center).1;
        assert!(
            off.dot(ctx.scene3d.camera.forward()) < 0.99,
            "a 1x1 view: the center is far off"
        );
        ctx.frame_prepare_services(web_time::Instant::now());
        let (_, ray) = ctx.scene3d.camera.screen_ray(center);
        assert!(ray.dot(ctx.scene3d.camera.forward()) > 0.9999, "{ray}");
    }
}
