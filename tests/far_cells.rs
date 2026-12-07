//! Far representations of dense instanced content (feature `3d`): merged
//! far cells (`FarCellBuilder`) and simplified meshes (`MeshData::clustered`).
#![cfg(feature = "3d")]
use ponko::prelude::*;
use ponko::render::{FarCellBuilder, MeshData};

fn bounds(mesh: &MeshData) -> (Vec3, Vec3) {
    mesh.positions
        .iter()
        .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(lo, hi), &p| {
            (lo.min(p), hi.max(p))
        })
}

/// A street of `n` houses (10 m cubes) 15 m apart along +x from `start`.
fn street(n: usize, start: Vec3) -> Vec<Mat4> {
    (0..n)
        .map(|i| Mat4::from_translation(start + vec3(i as f32 * 15.0, 5.0, 0.0)))
        .collect()
}

#[test]
fn a_merged_cell_keeps_its_copies_outline_with_fewer_triangles() {
    let house = MeshData::sphere(5.0, 16);
    let mut cell = FarCellBuilder::new(vec3(100.0, 0.0, 0.0));
    cell.add(&house, Color::WHITE, &street(10, Vec3::ZERO), &[]);
    assert_eq!(cell.copies(), 10);
    assert_eq!(cell.triangles(), 10 * house.indices.len() / 3);
    let far = cell.build(3.0);
    assert!(
        far.indices.len() / 3 < cell.triangles() / 2,
        "{} triangles",
        far.indices.len() / 3
    );
    far.check().expect("a valid mesh");
    let (lo, hi) = bounds(&far);
    // Relative to the origin at x = 100: the street spans -105..+40.
    assert!((lo.x - -105.0).abs() < 3.0 && (hi.x - 40.0).abs() < 3.0, "{lo} {hi}");
    assert!((lo.y - 0.0).abs() < 3.0 && (hi.y - 10.0).abs() < 3.0, "{lo} {hi}");
}

#[test]
fn merged_corners_carry_material_tint_and_corner_colours_in_linear_light() {
    let mut plane = MeshData::plane(4.0);
    plane.colors = vec![Color::rgb(1.0, 1.0, 0.0); plane.positions.len()];
    let mut cell = FarCellBuilder::new(Vec3::ZERO);
    let at = [Mat4::IDENTITY];
    cell.add(&plane, Color::rgb(1.0, 0.5, 1.0), &at, &[Color::rgb(0.5, 1.0, 1.0)]);
    let far = cell.build(0.5);
    assert!(!far.colors.is_empty());
    for c in &far.colors {
        // Red: 1 x 1 x 0.5 (sRGB 0.5 stays 0.5 once back in sRGB),
        // green: 1 x 0.5 x 1, blue: 0 (the corner colour).
        assert!(
            (c.r - 0.5).abs() < 0.01 && (c.g - 0.5).abs() < 0.01 && c.b < 0.01,
            "{c:?}"
        );
    }
}

#[test]
fn copies_of_different_meshes_merge_into_one_mesh() {
    let mut cell = FarCellBuilder::new(Vec3::ZERO);
    cell.add(
        &MeshData::cube(10.0),
        Color::rgb(0.8, 0.2, 0.2),
        &street(3, Vec3::ZERO),
        &[],
    )
    .add(
        &MeshData::sphere(3.0, 8),
        Color::rgb(0.2, 0.6, 0.2),
        &street(3, vec3(0.0, 0.0, 40.0)),
        &[],
    );
    assert_eq!(cell.copies(), 6);
    let far = cell.build(1.0);
    let reds = far.colors.iter().filter(|c| c.r > c.g).count();
    let greens = far.colors.iter().filter(|c| c.g > c.r).count();
    assert!(reds > 0 && greens > 0);
}

#[test]
fn switch_distance_starts_the_cell_before_its_farthest_copy_stops() {
    let mut cell = FarCellBuilder::new(Vec3::ZERO);
    cell.add(
        &MeshData::cube(2.0),
        Color::WHITE,
        &[Mat4::from_translation(vec3(300.0, 0.0, 400.0))],
        &[],
    );
    // The farthest corner is just over 500 m from the origin.
    assert!(cell.radius() > 500.0 && cell.radius() < 502.0);
    assert!((cell.switch_distance(2_000.0) - (2_000.0 - cell.radius())).abs() < 1e-3);
    assert_eq!(cell.switch_distance(100.0), 0.0, "never negative");
}

#[test]
fn an_empty_cell_or_a_grid_wider_than_everything_builds_nothing() {
    let cell = FarCellBuilder::new(Vec3::ZERO);
    assert!(cell.build(1.0).indices.is_empty());
    // A small box well inside one grid cube collapses to a point.
    let mut small = FarCellBuilder::new(Vec3::ZERO);
    small.add(
        &MeshData::cube(0.1),
        Color::WHITE,
        &[Mat4::from_translation(Vec3::splat(50.0))],
        &[],
    );
    let tiny = small.build(100.0);
    assert!(tiny.indices.is_empty() && tiny.positions.is_empty());
}

#[test]
fn clustering_a_fine_grid_keeps_a_cube_whole() {
    let cube = MeshData::cube(2.0);
    let same = cube.clustered(0.01);
    assert_eq!(same.indices.len(), cube.indices.len());
    same.check().expect("a valid mesh");
    let (lo, hi) = bounds(&same);
    assert!((lo - Vec3::splat(-1.0)).abs().max_element() < 1e-4);
    assert!((hi - Vec3::splat(1.0)).abs().max_element() < 1e-4);
}

#[test]
fn clustered_levels_and_far_cells_draw_in_an_instance_batch_headless() {
    Game::new("t", 1, 1).run_headless(1, |ctx| {
        let white = ctx.gfx.default_material();
        let house = MeshData::sphere(5.0, 12);
        let near = ctx.gfx.create_mesh(&house, white);
        let far = ctx.gfx.create_mesh(&house.clustered(2.0), white);
        let copies = street(20, Vec3::ZERO);
        let level = |mesh, min_distance, max_distance| ponko::render::InstanceLevel {
            mesh,
            min_distance,
            max_distance,
            camera: true,
            shadows: false,
        };
        let batch = ctx.gfx.create_instance_batch_levels(
            &[level(near, 0.0, 500.0), level(far, 500.0, 2_000.0)],
            &copies,
            &[],
            ponko::render::InstanceBatchOptions::default(),
        );
        assert_eq!(ctx.gfx.instance_batch_len(batch), Some(20));
        let mut cell = FarCellBuilder::new(vec3(150.0, 0.0, 0.0));
        cell.add(&house, Color::WHITE, &copies, &[]);
        let merged = ctx.gfx.create_mesh(&cell.build(4.0), white);
        let start = cell.switch_distance(2_000.0);
        let cell_batch = ctx.gfx.create_instance_batch_levels(
            &[level(merged, start, f32::INFINITY)],
            &[Mat4::from_translation(cell.origin())],
            &[],
            ponko::render::InstanceBatchOptions {
                cast_shadows: false,
                ..Default::default()
            },
        );
        assert_eq!(ctx.gfx.instance_batch_len(cell_batch), Some(1));
    });
}

#[test]
#[should_panic(expected = "far cell: 1 colours for 2 transforms; give one per transform, or none")]
fn colours_must_be_one_per_transform_or_none() {
    let mut cell = FarCellBuilder::new(Vec3::ZERO);
    cell.add(
        &MeshData::cube(1.0),
        Color::WHITE,
        &[Mat4::IDENTITY; 2],
        &[Color::WHITE],
    );
}

#[test]
#[should_panic(expected = "far mesh: grid 0 must be finite and > 0")]
fn the_grid_must_be_positive() {
    let _ = MeshData::cube(1.0).clustered(0.0);
}
