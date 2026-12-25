//! glTF files with Draco compressed geometry, headless. The two files of
//! `tests/fixtures/draco` are one Blender scene exported with and without
//! compression: a post with bones, a shape key and painted corners, and a
//! painted ball.
#![cfg(all(feature = "3d", feature = "gltf-draco"))]

use ponko::assets::MemorySource;
use ponko::prelude::*;
use ponko::render::MeshData;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/fixtures/draco/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// How far apart two corners of a mesh are, in everything they have.
fn apart(a: &MeshData, i: usize, b: &MeshData, j: usize) -> f32 {
    let mut off = a.positions[i].distance(b.positions[j]);
    off = off.max(a.normals[i].distance(b.normals[j]));
    off = off.max(a.uvs[i].distance(b.uvs[j]));
    let (c, d) = (a.colors[i], b.colors[j]);
    for (x, y) in [(c.r, d.r), (c.g, d.g), (c.b, d.b), (c.a, d.a)] {
        off = off.max((x - y).abs());
    }
    // A bone's share, wherever it stands among the four.
    let share = |m: &MeshData, i: usize, bone: u16| -> f32 {
        let pairs = m.joints[i].iter().zip(m.weights[i]);
        pairs.filter(|(j, _)| **j == bone).map(|(_, w)| w).sum()
    };
    for bone in 0..4 {
        off = off.max((share(a, i, bone) - share(b, j, bone)).abs());
    }
    for (s, t) in a.morph_targets.iter().zip(&b.morph_targets) {
        off = off.max(s.positions[i].distance(t.positions[j]));
    }
    off
}

#[test]
fn a_draco_model_is_the_uncompressed_one() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let files = MemorySource::new("mem")
            .with("plain.glb", fixture("plain.glb"))
            .with("draco.glb", fixture("draco.glb"));
        ctx.assets.add_source(files);
        let plain = ctx.gfx.try_load_mesh_data("plain.glb").unwrap();
        let draco = ctx.gfx.try_load_mesh_data("draco.glb").unwrap();
        assert_eq!(plain.indices.len(), 324 + 240);
        assert_eq!(draco.indices.len(), plain.indices.len());
        assert!(!plain.colors.is_empty() && !plain.joints.is_empty());
        assert_eq!(plain.morph_targets.len(), 1);
        assert_eq!(draco.morph_targets.len(), 1);
        // Draco puts triangles in its own order, and may start one at
        // another corner; each is somewhere, wound the same way.
        let mut left: Vec<[u32; 3]> = draco.indices.as_chunks().0.to_vec();
        let mut worst = 0.0f32;
        for triangle in plain.indices.as_chunks::<3>().0 {
            let fit = |other: &[u32; 3]| {
                let turned = |by: usize| {
                    let corners = (0..3).map(|k| {
                        let (i, j) = (triangle[k] as usize, other[(k + by) % 3] as usize);
                        apart(&plain, i, &draco, j)
                    });
                    corners.fold(0.0, f32::max)
                };
                turned(0).min(turned(1)).min(turned(2))
            };
            let fits = left.iter().map(fit).enumerate();
            let (at, off) = fits.min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            worst = worst.max(off);
            left.swap_remove(at);
        }
        // Blender rounds normals to 10 bits and texture coordinates to 12.
        assert!(worst < 0.01, "{worst}");
    });
}

#[test]
fn damaged_draco_data_is_an_error_naming_the_file() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let good = fixture("draco.glb");
        // Each stream starts with its name.
        let stream = good.windows(5).position(|w| w == b"DRACO").unwrap();
        let mut unnamed = good.clone();
        unnamed[stream] = b'X';
        let mut cut = good;
        cut[stream + 11..stream + 400].fill(0xFF);
        for (file, bytes) in [("unnamed.glb", unnamed), ("cut.glb", cut)] {
            ctx.assets.add_source(MemorySource::new(file).with(file, bytes));
            let error = ctx.gfx.try_load_mesh_data(file).unwrap_err().to_string();
            assert!(error.contains(file) && error.contains("Draco"), "{error}");
        }
    });
}
