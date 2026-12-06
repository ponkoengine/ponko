#![cfg(feature = "3d")]

use ponko::prelude::*;
use ponko::render::{MeshData, SweepOptions};
use ponko::terrain::Heightfield;
use std::collections::HashMap;

const STRIP: [Vec2; 2] = [Vec2::new(-0.25, 0.0), Vec2::new(0.25, 0.0)];
const SQUARE: [Vec2; 4] = [
    Vec2::new(-0.2, -0.2),
    Vec2::new(0.2, -0.2),
    Vec2::new(0.2, 0.2),
    Vec2::new(-0.2, 0.2),
];

fn faces_agree_with_normals(mesh: &MeshData) {
    mesh.check().unwrap();
    for &[a, b, c] in mesh.triangles() {
        let p = |i| mesh.positions[i as usize];
        let n = |i| mesh.normals[i as usize];
        let face = (p(b) - p(a)).cross(p(c) - p(a));
        assert!(face.length_squared() > 0.0, "degenerate triangle at {:?}", p(a));
        assert!(face.dot(n(a) + n(b) + n(c)) > 0.0, "inconsistent winding at {:?}", p(a));
        for i in [a, b, c] {
            assert!(n(i).is_normalized());
        }
    }
}

fn watertight_after_welding(mesh: &MeshData) {
    let point = |i: u32| mesh.positions[i as usize].to_array().map(|x| (x + 0.0).to_bits());
    let mut edges = HashMap::new();
    for &[a, b, c] in mesh.triangles() {
        for (a, b) in [(point(a), point(b)), (point(b), point(c)), (point(c), point(a))] {
            let (key, direction) = if a < b { ((a, b), 1) } else { ((b, a), -1) };
            let (count, sum) = edges.entry(key).or_insert((0, 0));
            *count += 1;
            *sum += direction;
        }
    }
    assert!(edges.values().all(|&(count, sum)| count == 2 && sum == 0));
}

#[test]
fn straight_strip_counts_and_uv_derivatives_match_profile_and_path_distance() {
    let path = [Vec3::ZERO, Vec3::Z, Vec3::Z * 4.0];
    let options = SweepOptions::default()
        .with_uv_scale(2.0);
    let mesh = MeshData::sweep(&path, &STRIP, &options).unwrap();
    assert_eq!(mesh.positions.len(), 6);
    assert_eq!(mesh.indices.len(), 12);
    assert_eq!(
        mesh.uvs,
        [
            vec2(0., 0.),
            vec2(1., 0.),
            vec2(0., 2.),
            vec2(1., 2.),
            vec2(0., 8.),
            vec2(1., 8.)
        ]
    );
    assert!(mesh.normals.iter().all(|n| *n == Vec3::Y));
    // The renderer derives tangent space from these position and UV gradients.
    for &[a, b, c] in mesh.triangles() {
        let [a, b, c] = [a, b, c].map(|i| i as usize);
        let [e, f] = [
            mesh.positions[b] - mesh.positions[a],
            mesh.positions[c] - mesh.positions[a],
        ];
        let [u, v] = [mesh.uvs[b] - mesh.uvs[a], mesh.uvs[c] - mesh.uvs[a]];
        let inv = 1.0 / u.perp_dot(v);
        assert_eq!(((e * v.y - f * u.y) * inv).normalize(), Vec3::X);
        assert_eq!(((f * u.x - e * v.x) * inv).normalize(), Vec3::Z);
    }
    faces_agree_with_normals(&mesh);
}

#[test]
fn tight_mitres_keep_the_profile_open_and_the_strip_facing_up() {
    let path = [Vec3::ZERO, Vec3::Z * 4.0, vec3(1., 0., 0.)];
    let options = SweepOptions::default()
        .with_miter_limit(1.5);
    let mesh = MeshData::sweep(&path, &STRIP, &options).unwrap();
    let width = mesh.positions[2].distance(mesh.positions[3]);
    assert!((width - 0.75).abs() < 1e-5);
    assert!(mesh.normals.iter().all(|n| n.dot(Vec3::Y) > 0.99));
    faces_agree_with_normals(&mesh);
}

#[test]
fn spline_passes_through_controls_with_bounded_steps_and_distance_uvs() {
    let path = [Vec3::ZERO, Vec3::Z * 4.0, vec3(4., 0., 7.)];
    let options = SweepOptions::default()
        .with_smooth_path(true)
        .with_max_segment_length(Some(0.5));
    let mesh = MeshData::sweep(&path, &STRIP, &options).unwrap();
    let centers: Vec<_> = mesh
        .positions
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| (p[0] + p[1]) * 0.5)
        .collect();
    for p in path {
        assert!(centers.iter().any(|c| c.distance(p) < 1e-5));
    }
    assert!(centers.iter().skip(1).take_while(|c| c.z < 4.).any(|c| c.x < -0.01));
    let mut distance = 0.0;
    for (i, pair) in centers.windows(2).enumerate() {
        let step = pair[0].distance(pair[1]);
        assert!(step <= 0.50001);
        distance += step;
        assert!((mesh.uvs[(i + 1) * 2].y - distance).abs() < 1e-4);
    }
    faces_agree_with_normals(&mesh);
}

#[test]
fn frames_transport_through_vertical_turns_and_close_a_spatial_loop() {
    let path = [
        Vec3::ZERO,
        Vec3::Z * 3.,
        vec3(0., 5., 3.),
        vec3(3., 6., 0.),
        vec3(2., 2., -2.),
    ];
    let options = SweepOptions::default()
        .with_closed_path(true)
        .with_closed_profile(true);
    let mesh = MeshData::sweep(&path, &SQUARE, &options).unwrap();
    assert_eq!(mesh.positions.len(), 30);
    assert_eq!(mesh.indices.len(), 120);
    assert_eq!(&mesh.positions[..5], &mesh.positions[25..]);
    assert_eq!(&mesh.normals[..5], &mesh.normals[25..]);
    for rows in mesh.positions.as_chunks::<5>().0.windows(2) {
        let width = |row: &[Vec3]| (row[1] - row[0]).normalize();
        assert!(width(&rows[0]).dot(width(&rows[1])) > -0.1);
    }
    watertight_after_welding(&mesh);
    faces_agree_with_normals(&mesh);
}

#[test]
fn concave_caps_seal_an_open_path_and_hard_edges_keep_separate_normals() {
    let profile = [vec2(0., 0.), vec2(2., 0.), vec2(2., 2.), vec2(1., 1.), vec2(0., 2.)];
    let path = [Vec3::ZERO, Vec3::Z * 4.];
    let options = SweepOptions::default()
        .with_closed_profile(true)
        .with_cap_ends(true)
        .with_hard_edges(true);
    let mesh = MeshData::sweep(&path, &profile, &options).unwrap();
    assert_eq!(mesh.positions.len(), 30);
    assert_eq!(mesh.indices.len(), 48);
    assert_eq!(mesh.positions[1], mesh.positions[2]);
    assert!(mesh.normals[1].dot(mesh.normals[2]).abs() < 1e-5);
    assert!(mesh.normals[20..25].iter().all(|n| *n == Vec3::NEG_Z));
    assert!(mesh.normals[25..].iter().all(|n| *n == Vec3::Z));
    watertight_after_welding(&mesh);
    faces_agree_with_normals(&mesh);
}

#[test]
fn draping_samples_both_edges_of_each_ring_on_the_heightfield() {
    let field = Heightfield::new(&[1., 2., 3., 5., 2., 4., 5., 9., 7.], 8.);
    let path = [vec3(2., 8., 1.), vec3(3., -2., 4.), vec3(6., 0., 7.)];
    let ground = |x, z| field.height_at(x, z);
    let options = SweepOptions::default()
        .with_max_segment_length(0.5)
        .with_height(&ground)
        .with_height_offset(0.04);
    let mesh = MeshData::sweep(&path, &STRIP, &options).unwrap();
    for p in &mesh.positions {
        assert!((p.y - field.height_at(p.x, p.z).unwrap() - 0.04).abs() < 1e-5);
    }
    faces_agree_with_normals(&mesh);
}

#[test]
fn chunks_share_positions_normals_and_global_texture_coordinates() {
    let options = SweepOptions::default()
        .with_max_segment_length(Some(1.0))
        .with_second_uv(true);
    let path = [Vec3::ZERO, 10. * Vec3::Z];
    let chunks = MeshData::sweep_chunks(&path, &STRIP, &options, 3.0).unwrap();
    assert_eq!(chunks.len(), 4);
    assert_eq!(chunks.iter().map(|m| m.indices.len()).sum::<usize>(), 60);
    for pair in chunks.windows(2) {
        let [a, b] = [&pair[0], &pair[1]];
        assert_eq!(a.positions[a.positions.len() - 2..], b.positions[..2]);
        assert_eq!(a.normals[a.normals.len() - 2..], b.normals[..2]);
        assert_eq!(a.uvs[a.uvs.len() - 2..], b.uvs[..2]);
        assert_eq!(a.uvs1[a.uvs1.len() - 2..], b.uvs1[..2]);
    }
    for chunk in &chunks {
        faces_agree_with_normals(chunk);
    }
}

#[test]
fn invalid_inputs_return_errors() {
    let opts = SweepOptions::default();
    for path in [
        &[][..],
        &[Vec3::ZERO],
        &[Vec3::X, Vec3::X],
        &[Vec3::ZERO, Vec3::X, Vec3::ZERO, Vec3::Z],
        &[Vec3::ZERO, Vec3::NAN],
        &[Vec3::ZERO, Vec3::X * 2., Vec3::X],
    ] {
        assert!(MeshData::sweep(path, &STRIP, &opts).is_err());
    }
    let path = [Vec3::ZERO, Vec3::Z];
    for profile in [&[][..], &[Vec2::ZERO], &[Vec2::X, Vec2::X]] {
        assert!(MeshData::sweep(&path, profile, &opts).is_err());
    }
    let nowhere = |_, _| None;
    let missing = opts.with_height(&nowhere);
    assert!(MeshData::sweep(&path, &STRIP, &missing).is_err());
}

#[test]
fn banking_a_vertical_sweep_rotates_the_profile_without_flipping_it() {
    let path = [Vec3::ZERO, Vec3::Y * 3.0, Vec3::Y * 6.0];
    let plain = MeshData::sweep(&path, &STRIP, &SweepOptions::default()).unwrap();
    let options = SweepOptions::default()
        .with_bank(std::f32::consts::FRAC_PI_2);
    let banked = MeshData::sweep(&path, &STRIP, &options).unwrap();
    let across = |mesh: &MeshData| (mesh.positions[1] - mesh.positions[0]).normalize();
    assert!(across(&plain).dot(across(&banked)).abs() < 1e-6);
    assert!(Vec3::Y.dot(across(&plain).cross(across(&banked))) > 0.999);
    assert!(banked.normals.iter().all(|n| n.dot(banked.normals[0]) > 0.999));
    faces_agree_with_normals(&banked);
}

#[test]
fn a_profile_wider_than_the_inner_bend_returns_an_error_before_it_folds() {
    let path = [Vec3::ZERO, Vec3::Z, Vec3::Z + Vec3::X];
    let profile = [vec2(-2.0, 0.0), vec2(2.0, 0.0)];
    assert!(MeshData::sweep(&path, &profile, &SweepOptions::default()).is_err());
}

#[test]
fn clockwise_and_counterclockwise_profiles_both_face_out() {
    let path = [Vec3::ZERO, Vec3::Z * 4.0];
    let options = SweepOptions::default()
        .with_closed_profile(true)
        .with_cap_ends(true);
    let mut reversed = SQUARE;
    reversed.reverse();
    for profile in [SQUARE, reversed] {
        let mesh = MeshData::sweep(&path, &profile, &options).unwrap();
        faces_agree_with_normals(&mesh);
        watertight_after_welding(&mesh);
        for (&p, &n) in mesh.positions[..10].iter().zip(&mesh.normals) {
            assert!(n.dot(vec3(p.x, p.y, 0.0)) > 0.0);
        }
    }
}

#[test]
fn a_closed_spline_keeps_the_seam_and_texture_distance_through_a_loop() {
    let path = [Vec3::ZERO, 4.0 * Vec3::Z, vec3(3.0, 3.0, 5.0), vec3(4.0, 1.0, 0.0)];
    let options = SweepOptions::default()
        .with_closed_path(true)
        .with_closed_profile(true)
        .with_smooth_path(true);
    let mesh = MeshData::sweep(&path, &SQUARE, &options).unwrap();
    faces_agree_with_normals(&mesh);
    watertight_after_welding(&mesh);
    let seam = mesh.positions.len() - 5;
    assert_eq!(&mesh.positions[..5], &mesh.positions[seam..]);
    assert_eq!(&mesh.normals[..5], &mesh.normals[seam..]);
    for column in 0..5 {
        assert_eq!(mesh.uvs[column].x, mesh.uvs[seam + column].x);
        assert!(mesh.uvs[seam + column].y > 12.0);
    }
}

#[test]
fn builders_set_exactly_the_field_they_name() {
    let ground = |_, _| Some(0.0);
    let built = SweepOptions::default()
        .with_closed_path(true)
        .with_closed_profile(true)
        .with_cap_ends(true)
        .with_smooth_path(true)
        .with_max_segment_length(0.5)
        .with_miter_limit(2.0)
        .with_up(Vec3::X)
        .with_bank(0.25)
        .with_uv_scale(3.0)
        .with_second_uv(true)
        .with_hard_edges(true)
        .with_height(&ground)
        .with_height_offset(0.5);
    assert!(built.closed_path && built.closed_profile && built.cap_ends && built.smooth_path);
    assert_eq!(built.max_segment_length, Some(0.5));
    assert_eq!((built.miter_limit, built.up, built.bank, built.uv_scale), (2.0, Vec3::X, 0.25, 3.0));
    assert!(built.second_uv && built.hard_edges && built.height.is_some());
    assert_eq!(built.height_offset, 0.5);
    let plain = SweepOptions::default().with_max_segment_length(None);
    assert_eq!(plain.max_segment_length, None);
    assert_eq!(plain.miter_limit, SweepOptions::default().miter_limit);
}
