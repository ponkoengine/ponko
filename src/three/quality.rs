//! What `src/three/quality.rs` in `crates/ponko_render` leaves to the engine.

#[allow(unused_imports)]
pub use ponko_render::three::quality::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applying_a_preset_and_reading_it_back_round_trips() {
        crate::game::Game::new("quality", 64, 64).run_headless_with(0, |ctx| {
            assert_eq!(ctx.scene3d.quality(), Some(GraphicsQuality::High));
            for q in [
                GraphicsQuality::Ultra,
                GraphicsQuality::Low,
                GraphicsQuality::High,
                GraphicsQuality::Medium,
            ] {
                ctx.scene3d.set_quality(q);
                assert_eq!(ctx.scene3d.quality(), Some(q));
                let p = q.preset();
                let s = &ctx.scene3d;
                assert_eq!(s.post.render_scale, p.render_scale);
                assert_eq!(s.lighting.shadow_resolution, p.shadow_resolution);
                assert_eq!(s.post.ambient_occlusion.enabled, p.ambient_occlusion);
                assert_eq!(s.post.ao_half_resolution, p.ao_half_resolution);
                assert_eq!(s.post.ao_temporal, p.ao_temporal);
                assert_eq!(s.post.ssr, p.ssr);
                assert_eq!(s.post.ssr_thin_objects, p.ssr_thin_objects);
                assert_eq!(s.lighting.gi.enabled, p.gi);
            }
        });
    }

    #[test]
    fn tweaks_after_a_preset_stick_and_make_it_custom() {
        crate::game::Game::new("quality", 64, 64).run_headless_with(0, |ctx| {
            ctx.scene3d.post.ambient_occlusion.radius = 3.5;
            ctx.scene3d.set_quality(GraphicsQuality::High);
            assert_eq!(
                ctx.scene3d.post.ambient_occlusion.radius, 3.5,
                "settings outside the preset stay"
            );
            ctx.scene3d.lighting.shadow_cascades = 2;
            assert_eq!(ctx.scene3d.quality(), None);
        });
    }
}
