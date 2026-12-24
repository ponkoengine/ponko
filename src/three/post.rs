//! What `src/three/post.rs` in `crates/ponko_render` leaves to the engine.

#[allow(unused_imports)]
pub use ponko_render::three::post::*;

#[cfg(test)]
mod tests {

    #[test]
    fn msaa_is_a_post_setting_that_headless_runs_keep() {
        crate::game::Game::new("samples", 32, 32).run_headless_with(2, |ctx| {
            assert_eq!(ctx.scene3d.post.msaa, 4, "the default");
            // Without a GPU nothing is switched; any count, even one no GPU
            // takes, is kept as the setting and ignored.
            for samples in [0, 1, 2, 8] {
                ctx.scene3d.post.msaa = samples;
                assert_eq!(ctx.scene3d.post.msaa, samples);
            }
        });
    }
}
