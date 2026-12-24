//! Simplified copies of a mesh for its levels of detail
//! (`MeshData::simplified`, feature `mesh-simplify`), and the
//! `MeshLevels` they make.
#![cfg(all(feature = "mesh-simplify", not(target_arch = "wasm32")))]

use std::collections::{HashMap, HashSet};

use ponko::prelude::*;
use ponko::render::{MeshData, SimplifyOptions};

/// A position as a key: corners at the same place are one.
fn key(p: Vec3) -> [u32; 3] {
    (p + Vec3::ZERO).to_array().map(f32::to_bits)
}

/// Edges (by position) that only one triangle has: a hole's rim, or an
/// open border. Degenerate triangles (two corners at one place) are left
/// out.
fn open_edges(mesh: &MeshData) -> usize {
    let mut count: HashMap<([u32; 3], [u32; 3]), i32> = HashMap::new();
    for t in mesh.triangles() {
        let [a, b, c] = t.map(|i| key(mesh.positions[i as usize]));
        if a == b || b == c || a == c {
            continue;
        }
        for (u, v) in [(a, b), (b, c), (c, a)] {
            *count.entry(if u < v { (u, v) } else { (v, u) }).or_default() += 1;
        }
    }
    count.values().filter(|&&n| n == 1).count()
}

fn bounds(mesh: &MeshData) -> (Vec3, Vec3) {
    mesh.positions
        .iter()
        .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(lo, hi), &p| {
            (lo.min(p), hi.max(p))
        })
}

/// The distance from `p` to triangle `abc`.
fn to_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> f32 {
    let n = (b - a).cross(c - a);
    if n.length_squared() > 1e-20 {
        let n = n.normalize();
        let q = p - n * (p - a).dot(n);
        let inside = [(a, b), (b, c), (c, a)]
            .iter()
            .all(|(u, v)| (*v - *u).cross(q - *u).dot(n) >= 0.0);
        if inside {
            return (p - q).length();
        }
    }
    let segment = |u: Vec3, v: Vec3| {
        let d = v - u;
        let t = if d.length_squared() > 0.0 {
            ((p - u).dot(d) / d.length_squared()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (p - (u + d * t)).length()
    };
    segment(a, b).min(segment(b, c)).min(segment(c, a))
}

/// How far the source's corners are from the copy's surface, at most.
fn farthest(source: &MeshData, copy: &MeshData) -> f32 {
    source
        .positions
        .iter()
        .map(|&p| {
            copy.triangles()
                .iter()
                .map(|t| {
                    let [a, b, c] = t.map(|i| copy.positions[i as usize]);
                    to_triangle(p, a, b, c)
                })
                .fold(f32::MAX, f32::min)
        })
        .fold(0.0, f32::max)
}

/// A bumpy ball: a sphere whose radius changes with direction, so there's
/// shape to keep.
fn bumpy(segments: u32) -> MeshData {
    let mut ball = MeshData::sphere(1.0, segments);
    for p in &mut ball.positions {
        let d = p.normalize();
        let p2 = d * (1.0 + 0.15 * (3.0 * d.x).sin() * (2.0 * d.y).cos());
        // Snapped to a grid, so corners split along the texture seam and
        // at the poles are at exactly one place.
        *p = (p2 * 1e4).round() / 1e4;
    }
    ball.normals.clear(); // computed from the bumpy shape
    ball
}

#[test]
fn triangle_counts_fall_as_asked() {
    let ball = bumpy(96);
    let full = ball.triangles().len();
    let mut last = full;
    for ratio in [0.5, 0.25, 0.1, 0.02] {
        let options = SimplifyOptions::default().with_ratio(ratio).with_max_error(1.0);
        let copy = ball.simplified(&options).expect("a valid mesh");
        copy.data.check().expect("a valid copy");
        let triangles = copy.data.triangles().len();
        let target = (full as f32 * ratio).round() as usize;
        // Down to a tenth the target is met; below that the ball's seams
        // and poles (which must not tear) hold some triangles back.
        if ratio >= 0.1 {
            assert!(
                triangles <= target,
                "ratio {ratio}: {triangles} triangles for a target of {target}"
            );
            assert!(
                triangles * 10 >= target * 8,
                "ratio {ratio}: {triangles} triangles, far under {target}"
            );
        }
        assert!(triangles < last, "ratio {ratio}: {triangles}, not fewer than {last}");
        assert_eq!(copy.parts, vec![0..copy.data.indices.len() as u32]);
        last = triangles;
    }
}

#[test]
fn the_surface_stays_within_the_error() {
    let ball = bumpy(64);
    let size = ball.extent();
    for max_error in [0.002, 0.01, 0.05] {
        let options = SimplifyOptions::default().with_ratio(0.0).with_max_error(max_error);
        let copy = ball.simplified(&options).unwrap();
        assert!(
            copy.data.triangles().len() < ball.triangles().len(),
            "{max_error}: nothing removed"
        );
        assert!(
            copy.error <= max_error * size * 1.0001,
            "{max_error}: error {} past {}",
            copy.error,
            max_error * size
        );
        // The box around it shrinks by no more than the error.
        let ((lo, hi), (clo, chi)) = (bounds(&ball), bounds(&copy.data));
        assert!(
            (clo - lo).max_element() <= copy.error + 1e-5,
            "{lo} -> {clo}, error {}",
            copy.error
        );
        assert!(
            (hi - chi).max_element() <= copy.error + 1e-5,
            "{hi} -> {chi}, error {}",
            copy.error
        );
        // Every corner of the source is near the copy's surface. The error
        // is the simplifier's estimate from its error metric, not an exact
        // bound: corners were up to 1.6 times as far here.
        let far = farthest(&ball, &copy.data);
        println!(
            "max error {max_error}: error {:.5}, farthest corner {far:.5}",
            copy.error
        );
        assert!(
            far <= copy.error * 2.0 + 1e-5,
            "{max_error}: a corner {far} away, error {}",
            copy.error
        );
    }
    // A tighter bound keeps more triangles.
    let tight = ball
        .simplified(&SimplifyOptions::default().with_ratio(0.0).with_max_error(0.002))
        .unwrap();
    let loose = ball
        .simplified(&SimplifyOptions::default().with_ratio(0.0).with_max_error(0.05))
        .unwrap();
    assert!(tight.data.triangles().len() > loose.data.triangles().len());
}

#[test]
fn every_corner_keeps_its_attributes() {
    let mut ball = MeshData::sphere(1.0, 48);
    let n = ball.positions.len();
    ball.colors = (0..n)
        .map(|i| Color::rgba(i as f32 / n as f32, 0.5, 2.0, 1.0))
        .collect();
    ball.uvs1 = (0..n).map(|i| vec2(i as f32, 1.0)).collect();
    ball.joints = (0..n).map(|i| [i as u16 % 3, 1, 0, 0]).collect();
    ball.weights = (0..n).map(|i| [0.75, 0.25 * (i % 2) as f32, 0.0, 0.0]).collect();
    ball.morph_targets.push(ponko::anim::MorphTarget::new(
        "grow",
        ball.positions.iter().map(|p| *p * 0.1).collect(),
    ));
    let copy = ball
        .simplified(&SimplifyOptions::default().with_ratio(0.25))
        .unwrap()
        .data;
    copy.check().expect("a valid copy");
    assert!(copy.triangles().len() < ball.triangles().len() / 2);
    // Each corner of the copy is a corner of the source, with everything it had.
    let corner = |m: &MeshData, i: usize| {
        format!(
            "{:?}",
            (
                m.positions[i],
                m.normals[i],
                m.uvs[i],
                m.colors[i],
                m.uvs1[i],
                m.joints[i],
                m.weights[i],
                m.morph_targets[0].positions[i]
            )
        )
    };
    let source: HashSet<String> = (0..n).map(|i| corner(&ball, i)).collect();
    for i in 0..copy.positions.len() {
        assert!(
            source.contains(&corner(&copy, i)),
            "corner {i} isn't one of the source's"
        );
    }
    // No corner is left unused.
    let used: HashSet<u32> = copy.indices.iter().copied().collect();
    assert_eq!(used.len(), copy.positions.len());
    assert_eq!(copy.morph_targets[0].name, "grow");
}

#[test]
fn texture_seams_and_the_poles_dont_tear() {
    // The sphere's corners are split along its texture seam and at its
    // poles: by position it is closed, and must stay closed.
    let ball = bumpy(64);
    assert_eq!(open_edges(&ball), 0);
    for ratio in [0.5, 0.1] {
        let copy = ball
            .simplified(&SimplifyOptions::default().with_ratio(ratio).with_max_error(1.0))
            .unwrap();
        assert_eq!(open_edges(&copy.data), 0, "ratio {ratio}: a hole opened");
    }
}

#[test]
fn the_seam_between_two_materials_stays_closed() {
    let ball = bumpy(64);
    // The top half of the triangles one material, the rest another: their
    // corners are shared, as within one primitive.
    let half = (ball.indices.len() / 6 * 3) as u32;
    let parts = [0..half, half..ball.indices.len() as u32];
    let options = SimplifyOptions::default().with_ratio(0.2).with_max_error(1.0);
    let copy = ball.simplified_parts(&parts, &options).unwrap();
    assert_eq!(copy.parts.len(), 2);
    assert_eq!(copy.parts[0].start, 0);
    assert_eq!(copy.parts[0].end, copy.parts[1].start);
    assert_eq!(copy.parts[1].end as usize, copy.data.indices.len());
    assert!(copy.parts.iter().all(|p| p.start < p.end && p.start % 3 == 0));
    assert_eq!(open_edges(&copy.data), 0, "a gap opened between the parts");
    // Negative control: each half simplified on its own moves its side of
    // the seam its own way, and a gap opens.
    let halves: Vec<MeshData> = parts
        .iter()
        .map(|p| {
            let mut half = ball.clone();
            half.indices = ball.indices[p.start as usize..p.end as usize].to_vec();
            half.simplified(&options).unwrap().data
        })
        .collect();
    let mut joined = halves[0].clone();
    let base = joined.positions.len() as u32;
    joined.positions.extend(&halves[1].positions);
    joined.indices.extend(halves[1].indices.iter().map(|i| i + base));
    assert!(open_edges(&joined) > 0, "the control should open a gap");
}

#[test]
fn locked_borders_keep_every_border_corner() {
    // A bumpy square of terrain, 32 m wide: open on all four sides.
    let n = 33u32;
    let mut ground = MeshData::default();
    for z in 0..n {
        for x in 0..n {
            let y = (x as f32 * 0.4).sin() * (z as f32 * 0.3).cos();
            ground.positions.push(vec3(x as f32, y, z as f32));
        }
    }
    for z in 0..n - 1 {
        for x in 0..n - 1 {
            let a = z * n + x;
            ground.indices.extend([a, a + n, a + 1, a + 1, a + n, a + n + 1]);
        }
    }
    let rim = |m: &MeshData| -> HashSet<[u32; 3]> {
        m.indices
            .iter()
            .map(|&i| m.positions[i as usize])
            .filter(|p| p.x <= 0.0 || p.z <= 0.0 || p.x >= 32.0 || p.z >= 32.0)
            .map(key)
            .collect()
    };
    let options = SimplifyOptions::default().with_ratio(0.1).with_max_error(1.0);
    let locked = ground.simplified(&options.with_lock_border(true)).unwrap().data;
    assert!(locked.triangles().len() < ground.triangles().len() / 2);
    assert_eq!(rim(&locked), rim(&ground), "a border corner moved");
    // Unlocked, the border may lose corners (but its outline stays).
    let free = ground.simplified(&options).unwrap().data;
    assert!(rim(&free).len() < rim(&ground).len());
    assert_eq!(bounds(&free).0.x, 0.0);
    assert_eq!(bounds(&free).1.z, 32.0);
}

#[test]
fn tiny_and_degenerate_meshes_are_handled() {
    // No triangles: as it is.
    let empty = MeshData::default().simplified(&SimplifyOptions::default()).unwrap();
    assert!(empty.data.indices.is_empty());
    assert_eq!(empty.error, 0.0);
    // One triangle: kept (there's nothing to collapse it into).
    let one = MeshData {
        positions: vec![Vec3::ZERO, Vec3::X, Vec3::Y],
        indices: vec![0, 1, 2],
        ..Default::default()
    };
    let copy = one.simplified(&SimplifyOptions::default().with_ratio(0.0)).unwrap();
    copy.data.check().unwrap();
    assert!(copy.data.indices.len() <= 3);
    // Normals that were left to be computed come back computed.
    assert_eq!(copy.data.normals.len(), copy.data.positions.len());
    // A cube's 12 triangles at half: fewer, never more, and still valid.
    let cube = MeshData::cube(1.0).simplified(&SimplifyOptions::default()).unwrap();
    cube.data.check().unwrap();
    assert!(cube.data.triangles().len() <= 12);
    // Every corner in one place: nothing to see, nothing breaks.
    let flat = MeshData {
        positions: vec![Vec3::ONE; 6],
        indices: vec![0, 1, 2, 3, 4, 5],
        ..Default::default()
    };
    let copy = flat.simplified(&SimplifyOptions::default()).unwrap();
    assert!(copy.data.indices.len() <= 6);
    assert!(copy.error.is_finite());
    // A ratio of 1 (or more, or NaN) keeps every triangle.
    let ball = MeshData::sphere(1.0, 16);
    for ratio in [1.0, 2.0, f32::NAN] {
        let copy = ball.simplified(&SimplifyOptions::default().with_ratio(ratio)).unwrap();
        assert_eq!(copy.data.triangles().len(), ball.triangles().len(), "ratio {ratio}");
        assert_eq!(copy.error, 0.0);
    }
}

#[test]
fn broken_meshes_and_parts_are_errors() {
    let broken = MeshData {
        positions: vec![Vec3::ZERO; 3],
        indices: vec![0, 1, 7],
        ..Default::default()
    };
    let err = broken.simplified(&SimplifyOptions::default()).unwrap_err();
    assert_eq!(err.kind(), ErrorKind::Invalid);
    let ball = MeshData::sphere(1.0, 8);
    let len = ball.indices.len() as u32;
    for part in [0..len + 3, 1..len, 0..len - 1] {
        let err = ball
            .simplified_parts(std::slice::from_ref(&part), &SimplifyOptions::default())
            .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Invalid, "{part:?}");
        assert!(err.message().contains("whole triangles"), "{}", err.message());
    }
}

#[test]
fn simplified_levels_make_a_lod_group_that_switches_by_their_error() {
    let ball = bumpy(64);
    let size = ball.extent();
    let options = SimplifyOptions::default().with_max_error(1.0);
    let half = ball.simplified(&options.with_ratio(0.5)).unwrap();
    let tenth = ball.simplified(&options.with_ratio(0.1)).unwrap();
    assert!(half.error < tenth.error);
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let white = ctx.gfx.default_material();
        let meshes = [&ball, &half.data, &tenth.data].map(|d| ctx.gfx.create_mesh(d, white));
        let levels = ponko::render::MeshLevels::new(
            size,
            vec![
                ponko::render::MeshLevel::new(meshes[0], 0.0),
                ponko::render::MeshLevel::new(meshes[1], half.error),
                ponko::render::MeshLevel::new(meshes[2], tenth.error),
            ],
        );
        let group = levels.lod_group();
        assert_eq!(group.size, size);
        let heights: Vec<f32> = group.levels.iter().map(|l| l.screen_height).collect();
        assert!((heights[0] - size / (half.error * 1080.0)).abs() < 1e-4, "{heights:?}");
        assert!((heights[1] - size / (tenth.error * 1080.0)).abs() < 1e-4, "{heights:?}");
        assert_eq!(heights[2], 0.0, "the last level is never culled");
        // As instance levels: bands end to end, the last one unbounded.
        let fov = 60f32.to_radians();
        let bands = group
            .instance_levels(1.0, fov, &Default::default())
            .expect("a batch can draw it");
        assert_eq!(bands.len(), 3);
        assert_eq!(bands[0].min_distance, 0.0);
        assert_eq!(bands[0].max_distance, bands[1].min_distance);
        assert_eq!(bands[1].max_distance, bands[2].min_distance);
        assert_eq!(bands[2].max_distance, f32::INFINITY);
        // The far level's surface moved under a line of 1080 where it starts.
        let start = bands[2].min_distance;
        let line = 2.0 * start * (fov / 2.0).tan() / 1080.0;
        assert!(tenth.error <= line * 1.001, "{} vs a line of {line}", tenth.error);
    });
}

/// `cargo test --release --features mesh-simplify --test mesh_simplify -- --ignored --nocapture`
#[test]
#[ignore = "a measurement: run it in a release build"]
fn measure_simplifying_a_100k_triangle_mesh() {
    // 318 around, 159 rings: 100,488 triangles. Its normals worked out
    // once, so only simplifying is timed.
    let mut ball = bumpy(318);
    let mut normals = vec![Vec3::ZERO; ball.positions.len()];
    for t in ball.triangles() {
        let [a, b, c] = t.map(|i| ball.positions[i as usize]);
        for &i in t {
            normals[i as usize] += (b - a).cross(c - a);
        }
    }
    ball.normals = normals.into_iter().map(|n| n.normalize_or(Vec3::Y)).collect();
    println!(
        "source: {} triangles, {} corners",
        ball.triangles().len(),
        ball.positions.len()
    );
    for ratio in [0.5, 0.25, 0.1, 0.01] {
        let options = SimplifyOptions::default().with_ratio(ratio).with_max_error(1.0);
        let mut times = Vec::new();
        let mut copy = None;
        for _ in 0..5 {
            let start = std::time::Instant::now();
            copy = Some(ball.simplified(&options).unwrap());
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(f64::total_cmp);
        let copy = copy.unwrap();
        println!(
            "ratio {ratio}: {} triangles, error {:.5} of the size, median {:.1} ms (fastest {:.1}, slowest {:.1})",
            copy.data.triangles().len(),
            copy.error / ball.extent(),
            times[2],
            times[0],
            times[4]
        );
    }
}
