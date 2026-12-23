#![cfg(feature = "3d")]

use ponko::prelude::*;
use ponko::render::{MeshData, SweepFrame, SweepOptions};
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
    let options = SweepOptions::default().with_uv_scale(2.0);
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
    let options = SweepOptions::default().with_miter_limit(1.5);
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
    let options = SweepOptions::default().with_closed_path(true).with_closed_profile(true);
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
    let options = SweepOptions::default().with_bank(std::f32::consts::FRAC_PI_2);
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
    let options = SweepOptions::default().with_closed_profile(true).with_cap_ends(true);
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
    assert_eq!(
        (built.miter_limit, built.up, built.bank, built.uv_scale),
        (2.0, Vec3::X, 0.25, 3.0)
    );
    assert!(built.second_uv && built.hard_edges && built.height.is_some());
    assert_eq!(built.height_offset, 0.5);
    let plain = SweepOptions::default().with_max_segment_length(None);
    assert_eq!(plain.max_segment_length, None);
    assert_eq!(plain.miter_limit, SweepOptions::default().miter_limit);
}

const ROAD: [Vec2; 4] = [
    Vec2::new(-3.0, 0.0),
    Vec2::new(-2.8, 0.0),
    Vec2::new(2.8, 0.0),
    Vec2::new(3.0, 0.0),
];

fn close(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-4
}

fn same_color(a: Color, b: Color) -> bool {
    (a.r - b.r).abs() < 1e-5 && (a.g - b.g).abs() < 1e-5 && (a.b - b.b).abs() < 1e-5 && (a.a - b.a).abs() < 1e-5
}

#[test]
fn profile_colors_paint_each_column_and_path_colors_multiply_along_the_path() {
    let grey = Color::rgb(0.3, 0.3, 0.3);
    let edges = [Color::WHITE, Color::WHITE, grey, grey];
    let path = [Vec3::ZERO, Vec3::Z * 4.0, Vec3::Z * 8.0];
    let plain = SweepOptions::default().with_colors(&edges);
    let mesh = MeshData::sweep(&path, &ROAD, &plain).unwrap();
    assert_eq!(mesh.colors.len(), mesh.positions.len());
    for (i, c) in mesh.colors.iter().enumerate() {
        assert_eq!(*c, edges[i % 4]);
    }
    // A red-to-blue tint along the path, subdivided to four rings a span.
    let tint = [Color::RED, Color::WHITE, Color::BLUE];
    let tinted = plain.with_path_colors(&tint).with_max_segment_length(1.0);
    let mesh = MeshData::sweep(&path, &ROAD, &tinted).unwrap();
    assert_eq!(mesh.positions.len(), 9 * 4);
    for row in 0..9 {
        let along = if row <= 4 {
            Color::RED.lerp(Color::WHITE, row as f32 / 4.0)
        } else {
            Color::WHITE.lerp(Color::BLUE, (row - 4) as f32 / 4.0)
        };
        for col in 0..4 {
            let want = Color::rgba(
                edges[col].r * along.r,
                edges[col].g * along.g,
                edges[col].b * along.b,
                edges[col].a * along.a,
            );
            assert!(same_color(mesh.colors[row * 4 + col], want), "row {row} col {col}");
        }
    }
    // Without colors the mesh keeps none (white).
    assert!(
        MeshData::sweep(&path, &ROAD, &SweepOptions::default())
            .unwrap()
            .colors
            .is_empty()
    );
}

#[test]
fn caps_take_the_profile_colors_and_a_closed_loop_blends_back_to_its_first_color() {
    let shades = [Color::RED, Color::GREEN, Color::BLUE, Color::WHITE];
    let capped = SweepOptions::default()
        .with_closed_profile(true)
        .with_cap_ends(true)
        .with_colors(&shades);
    let mesh = MeshData::sweep(&[Vec3::ZERO, Vec3::Z * 4.0], &SQUARE, &capped).unwrap();
    let caps = &mesh.colors[mesh.colors.len() - 8..];
    assert_eq!(caps, [shades, shades].concat());
    faces_agree_with_normals(&mesh);

    let path = [Vec3::ZERO, Vec3::Z * 4.0, vec3(4.0, 0.0, 4.0), Vec3::X * 4.0];
    let tint = [Color::RED, Color::WHITE, Color::WHITE, Color::BLUE];
    let looped = SweepOptions::default()
        .with_closed_path(true)
        .with_path_colors(&tint)
        .with_max_segment_length(2.0);
    let mesh = MeshData::sweep(&path, &STRIP, &looped).unwrap();
    let rows = mesh.colors.len() / 2;
    assert_eq!(mesh.colors[0], Color::RED);
    assert_eq!(mesh.colors[(rows - 1) * 2], Color::RED, "the seam is the first color");
    // Halfway along the closing span: blue blending back to red.
    let middle = mesh.colors[(rows - 2) * 2];
    assert!(same_color(middle, Color::BLUE.lerp(Color::RED, 0.5)), "{middle:?}");
}

#[test]
fn smooth_paths_reach_each_points_color_at_that_point() {
    let path = [Vec3::ZERO, Vec3::Z * 4.0, vec3(4., 0., 7.)];
    let tint = [Color::RED, Color::GREEN, Color::BLUE];
    let options = SweepOptions::default()
        .with_smooth_path(true)
        .with_max_segment_length(0.5)
        .with_path_colors(&tint);
    let mesh = MeshData::sweep(&path, &STRIP, &options).unwrap();
    for (point, color) in path.iter().zip(tint) {
        let row = (0..mesh.positions.len() / 2)
            .find(|r| close((mesh.positions[r * 2] + mesh.positions[r * 2 + 1]) * 0.5, *point))
            .unwrap();
        assert_eq!(mesh.colors[row * 2], color);
    }
}

#[test]
fn roll_per_path_point_banks_each_ring_on_top_of_the_bank() {
    let path = [Vec3::ZERO, Vec3::Z * 5.0, Vec3::Z * 10.0];
    let roll = [0.0, 0.3, 0.6];
    let options = SweepOptions::default().with_roll(&roll).with_bank(0.1);
    let mesh = MeshData::sweep(&path, &STRIP, &options).unwrap();
    for (row, r) in roll.iter().enumerate() {
        let angle = r + 0.1;
        let across = (mesh.positions[row * 2 + 1] - mesh.positions[row * 2]).normalize();
        // Positive roll turns profile X (here +X) toward Y.
        assert!(
            close(across, vec3(angle.cos(), angle.sin(), 0.0)),
            "row {row}: {across}"
        );
        assert!(close(
            mesh.positions[row * 2],
            Vec3::Z * 5.0 * row as f32 - across * 0.25
        ));
    }
    faces_agree_with_normals(&mesh);
    // The middle ring's normal leans as the bank there, between its neighbours'.
    let lean = |n: Vec3| n.x.atan2(n.y);
    assert!(lean(mesh.normals[0]) > lean(mesh.normals[2]) && lean(mesh.normals[2]) > lean(mesh.normals[4]));
}

#[test]
fn scale_per_path_point_tapers_width_and_height_and_interpolates_between_points() {
    let path = [Vec3::ZERO, Vec3::Z * 4.0];
    let wedge = [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0)];
    let scale = [vec2(1.0, 1.0), vec2(0.5, 2.0)];
    let options = SweepOptions::default()
        .with_closed_profile(true)
        .with_scale(&scale)
        .with_max_segment_length(2.0);
    let mesh = MeshData::sweep(&path, &wedge, &options).unwrap();
    // Four columns a ring (the seam repeats the first point), three rings.
    let ring = |row: usize| &mesh.positions[row * 4..row * 4 + 3];
    assert!(close(ring(0)[0], vec3(-1.0, 0.0, 0.0)) && close(ring(0)[2], vec3(0.0, 1.0, 0.0)));
    assert!(close(ring(1)[0], vec3(-0.75, 0.0, 2.0)) && close(ring(1)[2], vec3(0.0, 1.5, 2.0)));
    assert!(close(ring(2)[0], vec3(-0.5, 0.0, 4.0)) && close(ring(2)[2], vec3(0.0, 2.0, 4.0)));
    faces_agree_with_normals(&mesh);
}

#[test]
fn per_point_settings_must_have_one_value_a_point_and_be_usable() {
    let path = [Vec3::ZERO, Vec3::Z * 4.0, Vec3::Z * 8.0];
    let base = SweepOptions::default();
    for options in [
        base.with_colors(&[Color::WHITE; 3]),
        base.with_path_colors(&[Color::WHITE; 2]),
        base.with_roll(&[0.0; 4]),
        base.with_scale(&[Vec2::ONE]),
        base.with_roll(&[0.0, f32::NAN, 0.0]),
        base.with_scale(&[Vec2::ONE, vec2(0.0, 1.0), Vec2::ONE]),
        base.with_colors(&[Color::rgb(f32::INFINITY, 0.0, 0.0); 4]),
    ] {
        let err = MeshData::sweep(&path, &ROAD, &options).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Invalid, "{err}");
    }
}

/// Frames travelling +Z around a quarter circle of radius 20, banked by
/// `bank` into the bend.
fn arc(count: usize, bank: f32) -> Vec<SweepFrame> {
    (0..count)
        .map(|i| {
            let a = i as f32 / (count - 1) as f32 * std::f32::consts::FRAC_PI_2;
            let position = vec3(20.0 - 20.0 * a.cos(), 0.0, 20.0 * a.sin());
            let ahead = vec3(a.sin(), 0.0, a.cos());
            let up = Quat::from_axis_angle(ahead, -bank) * Vec3::Y;
            SweepFrame::new(position, up.cross(ahead), up)
        })
        .collect()
}

#[test]
fn sweep_along_places_each_profile_point_exactly_on_its_frame() {
    let frames = arc(9, 0.1);
    let mesh = MeshData::sweep_along(&frames, &ROAD, &SweepOptions::default()).unwrap();
    assert_eq!(mesh.positions.len(), 9 * 4, "no smoothing or extra rings");
    for (row, f) in frames.iter().enumerate() {
        for (col, p) in ROAD.iter().enumerate() {
            let want = f.position + f.right * p.x + f.up * p.y;
            assert_eq!(mesh.positions[row * 4 + col], want);
        }
        // Banked into the bend (toward +X, the curve's centre).
        assert!(mesh.normals[row * 4 + 1].dot(f.up) > 0.999);
        assert!(f.up.dot((vec3(20.0, 0.0, 0.0) - f.position).normalize()) > 0.09);
    }
    faces_agree_with_normals(&mesh);
    // Longer axes widen the profile: right twice as long, twice as wide.
    let wide: Vec<_> = frames
        .iter()
        .map(|f| SweepFrame::new(f.position, f.right * 2.0, f.up))
        .collect();
    let mesh = MeshData::sweep_along(&wide, &ROAD, &SweepOptions::default()).unwrap();
    assert!((mesh.positions[3].distance(mesh.positions[0]) - 12.0).abs() < 1e-4);
}

#[test]
fn sweep_along_subdivides_only_when_asked_and_ignores_the_path_shaping_settings() {
    let frames = arc(5, 0.0);
    let shaping = SweepOptions::default()
        .with_smooth_path(true)
        .with_bank(0.5)
        .with_roll(&[1.0; 2])
        .with_scale(&[Vec2::ONE; 2])
        .with_up(Vec3::X)
        .with_miter_limit(1.0);
    let plain = MeshData::sweep_along(&frames, &STRIP, &SweepOptions::default()).unwrap();
    assert_eq!(MeshData::sweep_along(&frames, &STRIP, &shaping).unwrap(), plain);
    let fine = MeshData::sweep_along(&frames, &STRIP, &SweepOptions::default().with_max_segment_length(1.0)).unwrap();
    assert!(fine.positions.len() > plain.positions.len() * 4);
    // The given frames are among the rings, untouched.
    for f in &frames {
        assert!(fine.positions.iter().any(|p| *p == f.position - f.right * 0.25));
    }
    faces_agree_with_normals(&fine);
}

#[test]
fn frames_from_along_sweep_to_the_same_mesh_as_the_path() {
    let field = Heightfield::new(&[1., 2., 3., 5., 2., 4., 5., 9., 7.], 8.);
    let ground = |x, z| field.height_at(x, z);
    let open = [Vec3::ZERO, Vec3::Z * 4.0, vec3(4., 1., 7.), vec3(6., 0., 12.)];
    let looped = [Vec3::ZERO, 4.0 * Vec3::Z, vec3(3.0, 3.0, 5.0), vec3(4.0, 1.0, 0.0)];
    let draped = [vec3(2., 8., 1.), vec3(3., -2., 4.), vec3(6., 0., 7.)];
    let roll = [0.0, 0.1, 0.2, 0.1];
    let scale = [Vec2::ONE, vec2(1.2, 1.0), Vec2::ONE, vec2(0.8, 1.5)];
    let cases: [(&[Vec3], SweepOptions<'_>, &[Vec2]); 5] = [
        (&open, SweepOptions::default(), &STRIP),
        (
            &open,
            SweepOptions::default()
                .with_max_segment_length(0.7)
                .with_roll(&roll)
                .with_scale(&scale),
            &ROAD,
        ),
        (
            &open,
            SweepOptions::default()
                .with_smooth_path(true)
                .with_closed_profile(true)
                .with_cap_ends(true),
            &SQUARE,
        ),
        (
            &looped,
            SweepOptions::default()
                .with_closed_path(true)
                .with_closed_profile(true)
                .with_smooth_path(true),
            &SQUARE,
        ),
        (
            &draped,
            SweepOptions::default()
                .with_max_segment_length(0.5)
                .with_height(&ground)
                .with_height_offset(0.04),
            &STRIP,
        ),
    ];
    for (i, (path, options, profile)) in cases.into_iter().enumerate() {
        let frames = SweepFrame::along(path, &options).unwrap();
        let by_path = MeshData::sweep(path, profile, &options).unwrap();
        let by_frames = MeshData::sweep_along(&frames, profile, &options).unwrap();
        assert_eq!(by_path, by_frames, "case {i}");
        let rings = by_path.positions.len()
            / if options.closed_profile {
                profile.len() + 1
            } else {
                profile.len()
            };
        let seam = usize::from(options.closed_path);
        assert!(
            frames.len() + seam <= rings && rings <= frames.len() + seam + 2,
            "case {i}"
        );
    }
}

#[test]
fn several_profiles_over_one_set_of_frames_line_up() {
    // A deck with two parapets: three sweeps, one sampling of the path.
    let path = [Vec3::ZERO, Vec3::Z * 10.0, vec3(6.0, 0.0, 16.0), vec3(14.0, 0.0, 18.0)];
    let options = SweepOptions::default()
        .with_smooth_path(true)
        .with_roll(&[0.0, 0.05, 0.1, 0.0]);
    let frames = SweepFrame::along(&path, &options).unwrap();
    let deck_profile = [vec2(-1.5, 0.0), vec2(-1.2, 0.2), vec2(1.2, 0.2), vec2(1.5, 0.0)];
    let mut deck = MeshData::sweep_along(&frames, &deck_profile, &options).unwrap();
    let parapet_options = options
        .with_closed_profile(true)
        .with_hard_edges(true)
        .with_cap_ends(true);
    for side in [-0.75f32, 0.75] {
        let parapet = [
            vec2(side - 0.04, 0.2),
            vec2(side + 0.04, 0.2),
            vec2(side + 0.04, 0.35),
            vec2(side - 0.04, 0.35),
        ];
        let piece = MeshData::sweep_along(&frames, &parapet, &parapet_options).unwrap();
        // Each parapet's first corner of a ring sits on the deck's frame.
        for (row, f) in frames.iter().enumerate() {
            let at = f.position + f.right * parapet[0].x + f.up * parapet[0].y;
            assert!(close(piece.positions[row * 8], at));
        }
        deck.append(&piece).unwrap();
    }
    deck.check().unwrap();
    faces_agree_with_normals(&deck);
}

#[test]
fn given_frames_must_be_usable() {
    let good = arc(4, 0.0);
    let opts = SweepOptions::default();
    let with = |change: &dyn Fn(&mut SweepFrame)| {
        let mut frames = good.clone();
        change(&mut frames[1]);
        MeshData::sweep_along(&frames, &STRIP, &opts)
    };
    assert!(with(&|_| {}).is_ok());
    for (what, change) in [
        (
            "parallel",
            &(|f: &mut SweepFrame| f.up = f.right) as &dyn Fn(&mut SweepFrame),
        ),
        ("zero", &|f: &mut SweepFrame| f.right = Vec3::ZERO),
        ("nan", &|f: &mut SweepFrame| f.up = Vec3::NAN),
        ("mirrored", &|f: &mut SweepFrame| f.right = -f.right),
        ("repeated", &|f: &mut SweepFrame| f.position = Vec3::ZERO),
    ] {
        let err = with(change).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Invalid, "{what}: {err}");
    }
    assert!(MeshData::sweep_along(&good[..1], &STRIP, &opts).is_err());
    assert!(MeshData::sweep_along(&good[..2], &STRIP, &opts.with_closed_path(true)).is_err());
    let colors = opts.with_path_colors(&[Color::WHITE; 3]);
    assert!(
        MeshData::sweep_along(&good, &STRIP, &colors).is_err(),
        "one color per frame"
    );
}

/// Consecutive chunks share their boundary ring exactly, and the chunks
/// together are the whole sweep's rings.
fn chunks_continue(chunks: &[MeshData], whole: &MeshData, columns: usize) {
    for pair in chunks.windows(2) {
        let [a, b] = [&pair[0], &pair[1]];
        let end = a.positions.len() - columns;
        assert_eq!(a.positions[end..], b.positions[..columns]);
        assert_eq!(a.normals[end..], b.normals[..columns]);
        assert_eq!(a.uvs[end..], b.uvs[..columns]);
        assert_eq!(a.colors[end..], b.colors[..columns]);
    }
    let mut rings: Vec<Vec3> = chunks[0].positions.clone();
    for chunk in &chunks[1..] {
        rings.extend_from_slice(&chunk.positions[columns..]);
    }
    assert_eq!(rings, whole.positions);
    for chunk in chunks {
        faces_agree_with_normals(chunk);
        assert_eq!(chunk.colors.len(), chunk.positions.len());
    }
}

#[test]
fn chunks_stay_continuous_with_colors_roll_scale_and_given_frames() {
    let path = [Vec3::ZERO, Vec3::Z * 6.0, vec3(5., 0., 11.), vec3(12., 0., 13.)];
    let edges = [Color::WHITE, Color::WHITE, Color::GRAY, Color::GRAY];
    let tint = [Color::WHITE, Color::RED, Color::WHITE, Color::BLUE];
    let scale = [Vec2::ONE, vec2(1.1, 1.0), vec2(0.9, 1.0), Vec2::ONE];
    let options = SweepOptions::default()
        .with_smooth_path(true)
        .with_max_segment_length(0.5)
        .with_colors(&edges)
        .with_path_colors(&tint)
        .with_roll(&[0.0, 0.1, -0.1, 0.0])
        .with_scale(&scale);
    let whole = MeshData::sweep(&path, &ROAD, &options).unwrap();
    let chunks = MeshData::sweep_chunks(&path, &ROAD, &options, 4.0).unwrap();
    assert!(chunks.len() >= 5);
    chunks_continue(&chunks, &whole, 4);

    let frames = arc(30, 0.08);
    let per_frame: Vec<Color> = (0..30)
        .map(|i| Color::WHITE.lerp(Color::RED, i as f32 / 29.0))
        .collect();
    let along = SweepOptions::default()
        .with_max_segment_length(1.0)
        .with_colors(&edges)
        .with_path_colors(&per_frame);
    let whole = MeshData::sweep_along(&frames, &ROAD, &along).unwrap();
    let chunks = MeshData::sweep_along_chunks(&frames, &ROAD, &along, 5.0).unwrap();
    assert!(chunks.len() >= 6);
    chunks_continue(&chunks, &whole, 4);
    // A kerb over the same frames is cut at the same rings.
    let kerb = [vec2(3.0, 0.0), vec2(3.2, 0.0), vec2(3.2, 0.15), vec2(3.0, 0.15)];
    let kerbs = MeshData::sweep_along_chunks(&frames, &kerb, &along.with_colors(&edges), 5.0).unwrap();
    assert_eq!(kerbs.len(), chunks.len());
    for (k, c) in kerbs.iter().zip(&chunks) {
        assert_eq!(k.positions.len() / 4, c.positions.len() / 4);
    }
}

#[test]
fn appending_fills_channels_only_one_side_has() {
    let mut road = MeshData::sweep(&[Vec3::ZERO, Vec3::Z], &STRIP, &SweepOptions::default()).unwrap();
    let mut kerb = MeshData::plane(1.0);
    kerb.normals.clear();
    kerb.colors = vec![Color::RED; 4];
    kerb.uvs.clear();
    road.append(&kerb).unwrap();
    road.check().unwrap();
    assert_eq!(road.positions.len(), 8);
    assert_eq!(road.colors, [[Color::WHITE; 4], [Color::RED; 4]].concat());
    assert!(
        road.normals[4..].iter().all(|n| close(*n, Vec3::Y)),
        "computed for the plane"
    );
    assert!(road.uvs[4..].iter().all(|uv| *uv == Vec2::ZERO));
    assert_eq!(road.indices[6..], [4, 5, 6, 4, 6, 7]);
    let mut posed = MeshData::cube(1.0);
    posed
        .morph_targets
        .push(ponko::anim::MorphTarget::new("lift", vec![Vec3::Y; 24]));
    assert_eq!(road.append(&posed).unwrap_err().kind(), ErrorKind::Invalid);
}

// ANCHOR: banked_road
/// A bend of radius 40 m, banked into the curve, with white edge lines
/// and a kerb along its inner edge, from frames the game laid out itself.
fn banked_road(ctx: &mut Ctx) -> Result<ponko::render::Mesh, ponko::error::Error> {
    // The game's own layout: a frame every 2 m along the arc, tilted 4 degrees.
    let bank = 4f32.to_radians();
    let frames: Vec<SweepFrame> = (0..=31)
        .map(|i| {
            let angle = i as f32 * 2.0 / 40.0;
            let ahead = vec3(angle.sin(), 0.0, angle.cos());
            let up = Quat::from_axis_angle(ahead, -bank) * Vec3::Y;
            let at = vec3(40.0 - 40.0 * angle.cos(), 0.0, 40.0 * angle.sin());
            SweepFrame::new(at, up.cross(ahead), up)
        })
        .collect();
    // Asphalt between two white lines: one colour per profile point.
    let (white, asphalt) = (Color::WHITE, Color::rgb(0.25, 0.25, 0.27));
    let surface = [-3.5, -3.3, -3.28, 3.28, 3.3, 3.5].map(|x| vec2(x, 0.0));
    let paint = [white, white, asphalt, asphalt, white, white];
    let road_options = SweepOptions::default().with_colors(&paint).with_uv_scale(0.25);
    let mut road = MeshData::sweep_along(&frames, &surface, &road_options)?;
    // The kerb: a closed, capped box on the inner edge (profile +X here).
    let kerb = [vec2(3.5, 0.0), vec2(3.75, 0.0), vec2(3.75, 0.15), vec2(3.5, 0.15)];
    let stone = [Color::rgb(0.7, 0.7, 0.68); 4];
    let kerb_options = SweepOptions::default()
        .with_closed_profile(true)
        .with_hard_edges(true)
        .with_cap_ends(true)
        .with_colors(&stone);
    road.append(&MeshData::sweep_along(&frames, &kerb, &kerb_options)?)?;
    let material = ctx.gfx.default_material();
    let mesh = ctx.gfx.create_mesh(&road, material);
    ctx.world
        .spawn((ponko::d3::Transform::default(), ponko::render::Model::new(mesh)));
    Ok(mesh)
}
// ANCHOR_END: banked_road

#[test]
fn the_guides_banked_road_is_coloured_banked_and_kerbed() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let mesh = banked_road(ctx).unwrap();
        assert!(ctx.is_live(mesh));
    });
    // The same geometry, checked: the surface's normals lean into the
    // bend by the bank, its edges are white and its middle grey, and the
    // kerb stands on the inner edge.
    let bank = 4f32.to_radians();
    let frames: Vec<SweepFrame> = (0..=31)
        .map(|i| {
            let angle = i as f32 * 2.0 / 40.0;
            let ahead = vec3(angle.sin(), 0.0, angle.cos());
            let up = Quat::from_axis_angle(ahead, -bank) * Vec3::Y;
            SweepFrame::new(
                vec3(40.0 - 40.0 * angle.cos(), 0.0, 40.0 * angle.sin()),
                up.cross(ahead),
                up,
            )
        })
        .collect();
    let surface = [-3.5, -3.3, -3.28, 3.28, 3.3, 3.5].map(|x| vec2(x, 0.0));
    let paint = [
        Color::WHITE,
        Color::WHITE,
        Color::GRAY,
        Color::GRAY,
        Color::WHITE,
        Color::WHITE,
    ];
    let road = MeshData::sweep_along(&frames, &surface, &SweepOptions::default().with_colors(&paint)).unwrap();
    for (row, f) in frames.iter().enumerate() {
        let toward_centre = (vec3(40.0, 0.0, 0.0) - f.position).normalize();
        let n = road.normals[row * 6 + 3];
        assert!((n.dot(toward_centre) - bank.sin()).abs() < 1e-3, "row {row}: {n}");
        assert_eq!(road.colors[row * 6], Color::WHITE);
        assert_eq!(road.colors[row * 6 + 3], Color::GRAY);
        // Profile +X is the inner edge: lower, and nearer the centre.
        let (inner, outer) = (road.positions[row * 6 + 5], road.positions[row * 6]);
        assert!(inner.y < outer.y && inner.distance(vec3(40.0, 0.0, 0.0)) < outer.distance(vec3(40.0, 0.0, 0.0)));
    }
    faces_agree_with_normals(&road);
}
