//! The direction a mesh's surface runs in where its texture coordinates'
//! `u` grows, one per corner: what stretched highlights (anisotropy) follow
//! smoothly from triangle to triangle.
//!
//! A corner keeps it in the normal's fourth byte ([`Vertex::normal`]): 0 for
//! none, else one of 254 angles around the normal, measured in [`frame`].
//! The shaders read it with `ponko_corner_direction` (`material_layers.wgsl`)
//! and `skin.wgsl` turns it with the pose, both in the same frame.

use std::f32::consts::{PI, TAU};

use glam::Vec3;

use super::resources::{Vertex, packed_normal};
use crate::three::MeshData;

/// How many angles a byte holds next to "none".
const ANGLES: f32 = 254.0;

/// Two directions across the normal `n`, as a vertex holds it. Without
/// branches (Duff and others, "Building an Orthonormal Basis, Revisited").
fn frame(n: Vec3) -> (Vec3, Vec3) {
    let sign = if n.z >= 0.0 { 1.0 } else { -1.0 };
    let a = -1.0 / (sign + n.z);
    let b = n.x * n.y * a;
    (
        Vec3::new(1.0 + sign * n.x * n.x * a, sign * b, -sign * n.x),
        Vec3::new(b, sign + n.y * n.y * a, -n.y),
    )
}

/// `y.atan2(x)` within a tenth of a degree, a few times as fast: a mesh
/// takes one a corner whenever it is uploaded.
fn angle(y: f32, x: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    let t = ax.min(ay) / ax.max(ay).max(f32::MIN_POSITIVE);
    let s = t * t;
    let near = t * (0.999_866 + s * (-0.330_299_5 + s * (0.180_141 + s * (-0.085_133 + s * 0.020_835_1))));
    let quarter = if ay > ax { PI / 2.0 - near } else { near };
    let half = if x < 0.0 { PI - quarter } else { quarter };
    if y < 0.0 { -half } else { half }
}

/// The byte for `direction` around the packed normal `n`; 0 when it has no
/// part across it.
fn packed_direction(n: Vec3, direction: Vec3) -> i8 {
    let (x, y) = frame(n);
    let (along, across) = (direction.dot(x), direction.dot(y));
    let squared = along * along + across * across;
    if squared.is_nan() || squared <= 1e-30 {
        return 0;
    }
    let step = ((angle(across, along) + PI) / TAU * ANGLES).clamp(0.0, ANGLES - 1.0) as i32;
    // -127 to -1, then 1 to 127.
    (step - if step < 127 { 127 } else { 126 }) as i8
}

/// What [`packed_direction`] packed, as a unit vector; zero for none.
fn direction(n: Vec3, packed: i8) -> Vec3 {
    if packed == 0 {
        return Vec3::ZERO;
    }
    let step = f32::from(packed) + if packed < 0 { 127.0 } else { 126.0 };
    let (sin, cos) = ((step + 0.5) / ANGLES * TAU - PI).sin_cos();
    let (x, y) = frame(n);
    (x * cos + y * sin).normalize_or_zero()
}

/// Fills in the corners' directions from `data`'s triangles: each corner's
/// is the mean of its triangles', those with more of the texture counting
/// for more. Corners
/// without texture coordinates that change keep none.
pub(super) fn fill(vertices: &mut [Vertex], data: &MeshData) {
    if data.uvs.len() < vertices.len() {
        return;
    }
    let mut sums = vec![Vec3::ZERO; vertices.len()];
    for triangle in data.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|i| i as usize);
        let (e1, e2) = (
            data.positions[b] - data.positions[a],
            data.positions[c] - data.positions[a],
        );
        let (d1, d2) = (data.uvs[b] - data.uvs[a], data.uvs[c] - data.uvs[a]);
        let turn = d1.perp_dot(d2);
        if turn == 0.0 || !turn.is_finite() {
            continue;
        }
        // Where v stays the same, toward growing u; longer for a triangle
        // that takes up more of the texture.
        let along = (e1 * d2.y - e2 * d1.y) * turn.signum();
        for i in [a, b, c] {
            sums[i] += along;
        }
    }
    for (vertex, sum) in vertices.iter_mut().zip(&sums) {
        vertex.normal[3] = packed_direction(vertex.normal(), *sum);
    }
}

/// The packed normal `n` of `rest` once posed by `pose`, its direction
/// turned along with it (`posed_normal` in `skin.wgsl`).
pub(super) fn posed_normal(rest: &Vertex, pose: &glam::Mat4, n: Vec3) -> [i8; 4] {
    let mut packed = packed_normal(n);
    if rest.normal[3] != 0 {
        let turned = pose.transform_vector3(direction(rest.normal(), rest.normal[3]));
        packed[3] = packed_direction(unpacked(packed), turned);
    }
    packed
}

/// A packed normal as the shaders read it.
fn unpacked([x, y, z, _]: [i8; 4]) -> Vec3 {
    Vec3::new(f32::from(x), f32::from(y), f32::from(z)) / 127.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unit vectors all around, with the axes.
    fn around() -> Vec<Vec3> {
        let mut all = vec![Vec3::X, Vec3::Y, Vec3::Z, -Vec3::X, -Vec3::Y, -Vec3::Z];
        all.extend((0..200).map(|i| {
            let z = 1.0 - 2.0 * (i as f32 + 0.5) / 200.0;
            let (sin, cos) = (i as f32 * 2.4).sin_cos();
            Vec3::new(cos * (1.0 - z * z).sqrt(), sin * (1.0 - z * z).sqrt(), z)
        }));
        all
    }

    #[test]
    fn a_direction_comes_back_from_its_byte_within_a_degree_or_so() {
        for n in around() {
            let n = unpacked(packed_normal(n));
            for d in around() {
                let flat = d - n * n.dot(d) / n.length_squared();
                if flat.length() < 0.05 {
                    continue;
                }
                let packed = packed_direction(n, flat);
                assert_ne!(packed, 0, "{d} around {n} has a direction");
                let back = direction(n, packed);
                let angle = back.angle_between(flat).to_degrees();
                assert!(angle < 1.5, "{d} around {n} came back {angle} degrees off");
            }
        }
        assert_eq!(packed_direction(Vec3::Y, Vec3::ZERO), 0, "no direction");
        assert_eq!(packed_direction(Vec3::Y, Vec3::NAN), 0, "not a number");
        assert_eq!(direction(Vec3::Y, 0), Vec3::ZERO);
    }

    #[test]
    fn the_quick_angle_is_right_all_the_way_around() {
        for i in -1800..=1800 {
            let (y, x) = (i as f32 * 0.1).to_radians().sin_cos();
            let off = (angle(y, x) - y.atan2(x)).abs();
            assert!(off < 2e-3, "{} degrees are {off} radians off", i as f32 * 0.1);
        }
    }

    #[test]
    fn a_balls_corners_run_along_its_rows() {
        let data = MeshData::sphere(1.0, 48);
        let mut vertices: Vec<Vertex> = data
            .normals_or_computed()
            .iter()
            .zip(&data.positions)
            .map(|(n, p)| Vertex {
                position: p.to_array(),
                normal: packed_normal(*n),
                uv: [0.0; 2],
                color: [0; 4],
                uv1: [0; 2],
            })
            .collect();
        fill(&mut vertices, &data);
        let mut seen = 0;
        for (v, n) in vertices.iter().zip(&data.normals) {
            // Near the poles a row is a few corners around a point.
            if n.y.abs() > 0.9 {
                continue;
            }
            let along = direction(v.normal(), v.normal[3]);
            let row = Vec3::Y.cross(*n).normalize();
            let off = along.dot(row).abs().clamp(0.0, 1.0).acos().to_degrees();
            assert!(off < 5.0, "the corner at {n} runs {off} degrees off its row");
            seen += 1;
        }
        assert!(seen > 500, "{seen} corners looked at");
    }

    #[test]
    fn a_pose_turns_the_direction_with_the_normal() {
        let rest = Vertex {
            position: [0.0; 3],
            normal: {
                let mut n = packed_normal(Vec3::Y);
                n[3] = packed_direction(Vec3::Y, Vec3::X);
                n
            },
            uv: [0.0; 2],
            color: [0; 4],
            uv1: [0; 2],
        };
        let pose = glam::Mat4::from_rotation_z(1.0) * glam::Mat4::from_rotation_y(0.5);
        let posed = posed_normal(&rest, &pose, pose.transform_vector3(Vec3::Y));
        let along = direction(unpacked(posed), posed[3]);
        let off = along.angle_between(pose.transform_vector3(Vec3::X)).to_degrees();
        assert!(off < 2.0, "{off} degrees off");
        let none = Vertex {
            normal: packed_normal(Vec3::Y),
            ..rest
        };
        assert_eq!(posed_normal(&none, &pose, Vec3::X)[3], 0, "none stays none");
    }
}
