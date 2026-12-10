//! A baked navmesh saved and loaded from C: `ponko_ctx_navmesh_to_bytes`,
//! `ponko_ctx_load_navmesh_bytes`, `ponko_ctx_load_navmesh`,
//! `ponko_nav_hash_inputs` and `ponko_ctx_navmesh_inputs_hash` (Rust
//! `NavMesh3D::to_bytes`, `from_bytes`, `load`, `hash_inputs`, `inputs_hash`).
#![allow(deprecated)] // also covers the fixed-layout forms ABI 3 removes (#390)
mod common;
use common::{last_error, run_ctx};
use ponko_ffi::*;
use std::ptr::{null, null_mut};

use PonkoStatus::*;

fn v3(x: f32, y: f32, z: f32) -> PonkoVec3 {
    PonkoVec3 { x, y, z }
}

/// A floor of `size` meters with a 4 m box on it, as sources.
unsafe fn sources(size: f32) -> *mut PonkoNavSources {
    unsafe {
        let sources = ponko_nav_sources_new();
        for (mesh, at) in [
            (ponko_mesh_data_plane(size), v3(0.0, 0.0, 0.0)),
            (ponko_mesh_data_cube(4.0), v3(0.0, 2.0, 0.0)),
        ] {
            assert_eq!(
                ponko_nav_sources_add_mesh(sources, mesh, ponko_transform3d_at(at)),
                PONKO_OK
            );
            ponko_mesh_data_free(mesh);
        }
        sources
    }
}

/// The path across the floor, around the box, as raw bits (empty: none).
unsafe fn path(ctx: *mut PonkoCtx) -> Vec<[u32; 3]> {
    unsafe {
        let (from, to) = (v3(-7.0, 0.0, 0.0), v3(7.0, 0.0, 0.0));
        let mut corners = [PonkoVec3::default(); 32];
        let mut len = 0;
        assert_eq!(
            ponko_ctx_navmesh_find_path(ctx, from, to, corners.as_mut_ptr(), corners.len(), &mut len),
            PONKO_OK
        );
        corners[..len]
            .iter()
            .map(|p| [p.x, p.y, p.z].map(f32::to_bits))
            .collect()
    }
}

unsafe fn saved(ctx: *mut PonkoCtx) -> Vec<u8> {
    unsafe {
        let mut len = 0;
        assert_eq!(ponko_ctx_navmesh_to_bytes(ctx, null_mut(), 0, &mut len), PONKO_OK);
        assert!(len > 100);
        let mut bytes = vec![0u8; len];
        // Too small a buffer: the length comes back, nothing is written.
        let mut small = vec![7u8; len - 1];
        let mut again = 0;
        assert_eq!(
            ponko_ctx_navmesh_to_bytes(ctx, small.as_mut_ptr(), small.len(), &mut again),
            PONKO_OK
        );
        assert_eq!(again, len);
        assert!(small.iter().all(|&b| b == 7));
        assert_eq!(
            ponko_ctx_navmesh_to_bytes(ctx, bytes.as_mut_ptr(), len, &mut again),
            PONKO_OK
        );
        bytes
    }
}

#[test]
fn a_navmesh_saved_from_c_loads_back_and_answers_the_same() {
    run_ctx(|ctx| unsafe {
        // Nothing baked: nothing to save or compare.
        let mut len = 0;
        assert_eq!(
            ponko_ctx_navmesh_to_bytes(ctx, null_mut(), 0, &mut len),
            PONKO_NOT_FOUND
        );
        let mut hash = 0;
        assert_eq!(ponko_ctx_navmesh_inputs_hash(ctx, &mut hash), PONKO_NOT_FOUND);

        let level = sources(20.0);
        assert_eq!(ponko_ctx_bake_navmesh(ctx, level, null()), PONKO_OK, "{}", last_error());
        let baked_path = path(ctx);
        assert!(baked_path.len() >= 3, "the path goes around the box");
        let bytes = saved(ctx);

        // The inputs hash is the one of the level's sources, now and loaded.
        let mut wanted = 0;
        assert_eq!(ponko_nav_hash_inputs(level, null(), &mut wanted), PONKO_OK);
        assert_eq!(ponko_ctx_navmesh_inputs_hash(ctx, &mut hash), PONKO_OK);
        assert_eq!(hash, wanted);
        let mut explicit = 0;
        let defaults = ponko_nav_bake_settings_default();
        assert_eq!(ponko_nav_hash_inputs(level, &defaults, &mut explicit), PONKO_OK);
        assert_eq!(explicit, wanted, "null settings are the defaults");
        let mut finer = defaults;
        finer.cell_size = 0.1;
        assert_eq!(ponko_nav_hash_inputs(level, &finer, &mut explicit), PONKO_OK);
        assert_ne!(explicit, wanted, "other settings, other hash");

        // Bake something else, then load the file over it.
        let other = sources(40.0);
        assert_eq!(ponko_ctx_bake_navmesh(ctx, other, null()), PONKO_OK);
        let mut other_hash = 0;
        assert_eq!(ponko_ctx_navmesh_inputs_hash(ctx, &mut other_hash), PONKO_OK);
        assert_ne!(other_hash, wanted, "the file would be stale for this level");
        assert_eq!(
            ponko_ctx_load_navmesh_bytes(ctx, bytes.as_ptr().cast(), bytes.len()),
            PONKO_OK,
            "{}",
            last_error()
        );
        assert_eq!(path(ctx), baked_path);
        assert_eq!(ponko_ctx_navmesh_inputs_hash(ctx, &mut hash), PONKO_OK);
        assert_eq!(hash, wanted);
        ponko_nav_sources_free(level);
        ponko_nav_sources_free(other);
    });
}

#[test]
fn a_file_that_cannot_be_used_is_refused_with_its_reason_and_leaves_the_navmesh() {
    run_ctx(|ctx| unsafe {
        let level = sources(20.0);
        assert_eq!(ponko_ctx_bake_navmesh(ctx, level, null()), PONKO_OK);
        ponko_nav_sources_free(level);
        let before = path(ctx);
        let bytes = saved(ctx);

        let load = |data: &[u8]| ponko_ctx_load_navmesh_bytes(ctx, data.as_ptr().cast(), data.len());
        assert_eq!(load(b"not a navmesh"), PONKO_INVALID_ARGUMENT);
        assert!(last_error().contains("not a navmesh file"), "{}", last_error());
        assert_eq!(load(&bytes[..bytes.len() / 2]), PONKO_INVALID_ARGUMENT);
        assert!(last_error().contains("checksum"), "{}", last_error());
        let mut damaged = bytes.clone();
        damaged[bytes.len() / 2] ^= 1;
        assert_eq!(load(&damaged), PONKO_INVALID_ARGUMENT);
        let mut old = bytes.clone();
        old[8..12].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(load(&old), PONKO_INVALID_ARGUMENT);
        assert!(
            last_error().contains("format version 0") && last_error().contains("reads version 1"),
            "{}",
            last_error()
        );
        assert_eq!(load(&[]), PONKO_INVALID_ARGUMENT);
        assert_eq!(ponko_ctx_load_navmesh_bytes(ctx, null(), 5), PONKO_INVALID_ARGUMENT);
        assert_eq!(
            ponko_ctx_load_navmesh_bytes(null_mut(), bytes.as_ptr().cast(), bytes.len()),
            PONKO_INVALID_ARGUMENT
        );
        assert_eq!(path(ctx), before, "the navmesh it had is still there");

        // Output arguments are checked.
        let mut len = 0;
        assert_eq!(
            ponko_ctx_navmesh_to_bytes(ctx, null_mut(), 5, &mut len),
            PONKO_INVALID_ARGUMENT
        );
        assert_eq!(
            ponko_ctx_navmesh_to_bytes(ctx, null_mut(), 0, null_mut()),
            PONKO_INVALID_ARGUMENT
        );
        assert_eq!(ponko_ctx_navmesh_inputs_hash(ctx, null_mut()), PONKO_INVALID_ARGUMENT);
        assert_eq!(ponko_nav_hash_inputs(null(), null(), &mut 0), PONKO_INVALID_ARGUMENT);
        let level = sources(5.0);
        assert_eq!(ponko_nav_hash_inputs(level, null(), null_mut()), PONKO_INVALID_ARGUMENT);
        ponko_nav_sources_free(level);
    });
}

#[test]
fn a_navmesh_loads_from_an_asset_source_by_path() {
    run_ctx(|ctx| unsafe {
        let level = sources(20.0);
        assert_eq!(ponko_ctx_bake_navmesh(ctx, level, null()), PONKO_OK);
        ponko_nav_sources_free(level);
        let expected = path(ctx);
        let bytes = saved(ctx);

        let source = ponko_memory_source_new(c"navmeshes".as_ptr());
        assert_eq!(
            ponko_memory_source_insert(source, c"village.nav".as_ptr(), bytes.as_ptr(), bytes.len()),
            PONKO_OK
        );
        assert_eq!(
            ponko_memory_source_insert(source, c"bad.nav".as_ptr(), bytes.as_ptr(), 40),
            PONKO_OK
        );
        assert_eq!(ponko_ctx_add_memory_source(ctx, source), PONKO_OK);
        ponko_memory_source_free(source);

        // Replace the navmesh with a different one, then load the file.
        let other = sources(40.0);
        assert_eq!(ponko_ctx_bake_navmesh(ctx, other, null()), PONKO_OK);
        ponko_nav_sources_free(other);
        assert_eq!(
            ponko_ctx_load_navmesh(ctx, c"village.nav".as_ptr()),
            PONKO_OK,
            "{}",
            last_error()
        );
        assert_eq!(path(ctx), expected);
        assert_eq!(ponko_ctx_load_navmesh(ctx, c"missing.nav".as_ptr()), PONKO_NOT_FOUND);
        assert_eq!(ponko_ctx_load_navmesh(ctx, c"bad.nav".as_ptr()), PONKO_INVALID_ARGUMENT);
        assert!(
            last_error().contains("bad.nav") || last_error().contains("navmesh file"),
            "{}",
            last_error()
        );
        assert_eq!(ponko_ctx_load_navmesh(ctx, null()), PONKO_INVALID_ARGUMENT);
        assert_eq!(
            ponko_ctx_load_navmesh(null_mut(), c"village.nav".as_ptr()),
            PONKO_INVALID_ARGUMENT
        );
        assert_eq!(path(ctx), expected, "failed loads leave it");
    });
}
