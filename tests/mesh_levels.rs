//! Levels of detail `ponko cook` made of a model (its `"lods"` setting),
//! loaded with `Graphics::load_mesh_levels`.
//!
//! `tests/fixtures/cook-lods/` holds a bumpy ball of two materials (2.1 m
//! across) and what `ponko cook` made of it with `"lods": 3` (the CLI's
//! test `the_lod_fixture_is_what_cook_makes_of_its_source` checks it still
//! is). The offscreen `mesh_levels_render_test` draws them.
#![cfg(feature = "3d")]

use ponko::assets::MemorySource;
use ponko::prelude::*;

fn sources() -> MemorySource {
    let mut memory = MemorySource::new("lod fixture");
    for folder in ["source", "cooked"] {
        let path = format!(
            "{}/tests/fixtures/cook-lods/{folder}/ball.glb",
            env!("CARGO_MANIFEST_DIR")
        );
        memory.insert(format!("{folder}/ball.glb"), std::fs::read(path).unwrap());
    }
    memory
}

fn game() -> Game {
    Game::new("mesh levels", 1, 1).hot_reload(false)
}

#[test]
fn cooked_levels_load_as_the_full_mesh_and_cheaper_ones() {
    game().run_headless_with(0, |ctx| {
        ctx.assets.add_source(sources());
        let levels = ctx.gfx.load_mesh_levels("cooked/ball.glb");
        assert_eq!(levels.levels.len(), 4, "the full mesh and three levels");
        // The full mesh is the one load_mesh gives.
        assert_eq!(levels.levels[0].mesh, ctx.gfx.load_mesh("cooked/ball.glb"));
        assert_eq!(levels.levels[0].error, 0.0);
        let meshes: std::collections::HashSet<_> = levels.levels.iter().map(|l| l.mesh).collect();
        assert_eq!(meshes.len(), 4, "a mesh per level");
        assert!(levels.levels.iter().all(|l| ctx.gfx.is_live(l.mesh)));
        // Errors grow, within the cook's bound (5% of the ball's size).
        let errors: Vec<f32> = levels.levels.iter().map(|l| l.error).collect();
        assert!(errors.windows(2).all(|w| w[0] < w[1]), "{errors:?}");
        assert!(
            errors[3] < 0.05 * levels.size * 1.01,
            "{errors:?} for a size of {}",
            levels.size
        );
        // The size is the box around the full mesh.
        let data = ctx.gfx.load_mesh_data("cooked/ball.glb");
        assert!(
            (levels.size - data.extent()).abs() < 1e-5,
            "{} vs {}",
            levels.size,
            data.extent()
        );
        assert!(levels.size > 2.0 && levels.size < 2.4, "{}", levels.size);
        // Loading again gives the same meshes.
        assert_eq!(ctx.gfx.load_mesh_levels("cooked/ball.glb"), levels);
        // The group switches down the levels, never culling the last.
        let group = levels.lod_group();
        assert_eq!(group.levels.len(), 4);
        let heights: Vec<f32> = group.levels.iter().map(|l| l.screen_height).collect();
        assert!(heights.windows(2).all(|w| w[0] > w[1]), "{heights:?}");
        assert_eq!(heights[3], 0.0);
        for (level, l) in group.levels.iter().zip(&levels.levels) {
            assert_eq!(level.renderers[0].mesh, l.mesh);
        }
    });
}

#[test]
fn a_model_without_levels_loads_as_the_full_mesh_alone() {
    game().run_headless_with(0, |ctx| {
        ctx.assets.add_source(sources());
        let levels = ctx.gfx.load_mesh_levels("source/ball.glb");
        assert_eq!(levels.levels.len(), 1);
        assert_eq!(levels.levels[0].mesh, ctx.gfx.load_mesh("source/ball.glb"));
        let group = levels.lod_group();
        assert_eq!(group.levels.len(), 1);
        assert_eq!(group.levels[0].screen_height, 0.0, "drawn at every distance");
    });
}

#[test]
fn a_model_loaded_with_load_mesh_first_keeps_its_mesh_as_the_first_level() {
    game().run_headless_with(0, |ctx| {
        ctx.assets.add_source(sources());
        let full = ctx.gfx.load_mesh("cooked/ball.glb");
        let levels = ctx.gfx.load_mesh_levels("cooked/ball.glb");
        assert_eq!(levels.levels[0].mesh, full);
        assert_eq!(levels.levels.len(), 4);
    });
}

#[test]
fn unloading_the_model_frees_its_levels() {
    game().run_headless_with(0, |ctx| {
        ctx.assets.add_source(sources());
        let levels = ctx.gfx.load_mesh_levels("cooked/ball.glb");
        assert!(ctx.gfx.unload_mesh("cooked/ball.glb"));
        assert!(
            levels.levels.iter().all(|l| !ctx.gfx.is_live(l.mesh)),
            "every level freed"
        );
        // Loading again makes them again.
        let again = ctx.gfx.load_mesh_levels("cooked/ball.glb");
        assert_eq!(again.levels.len(), 4);
        assert!(again.levels.iter().all(|l| ctx.gfx.is_live(l.mesh)));
    });
}

#[test]
fn a_freed_level_is_made_again_on_the_next_load() {
    game().run_headless_with(0, |ctx| {
        ctx.assets.add_source(sources());
        let levels = ctx.gfx.load_mesh_levels("cooked/ball.glb");
        ctx.gfx.free(levels.levels[2].mesh);
        let again = ctx.gfx.load_mesh_levels("cooked/ball.glb");
        assert_eq!(again.levels[0].mesh, levels.levels[0].mesh, "the full mesh is kept");
        assert!(again.levels.iter().all(|l| ctx.gfx.is_live(l.mesh)));
        // The old levels that were still live were freed, not leaked.
        assert!(!ctx.gfx.is_live(levels.levels[1].mesh));
    });
}

#[test]
fn a_missing_model_is_an_error() {
    game().run_headless_with(0, |ctx| {
        let err = ctx.gfx.try_load_mesh_levels("models/missing.glb").unwrap_err();
        assert_eq!(err.kind(), ErrorKind::NotFound);
    });
}
