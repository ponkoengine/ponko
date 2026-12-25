//! Small pictures of blocks, drawn by the interface: from the front, a
//! little from the right and above.

use std::collections::HashMap;

use eframe::egui::{Color32, Mesh, Painter, Rect, Stroke, pos2};
use ponko::prelude::*;
use ponko::render::MeshData;

/// The most triangles that are drawn here; more take the engine.
pub const MOST: usize = 3000;

/// Draws `mesh`, which stands in a cell of `size`, into `room`; `color` says
/// which a side has that faces along its normal.
pub fn draw(painter: &Painter, room: Rect, mesh: &MeshData, size: Vec3, color: impl Fn(Vec3) -> Color32) {
    let eye = vec3(0.55, 0.62, 0.78).normalize();
    let right = Vec3::Y.cross(eye).normalize();
    let up = eye.cross(right);
    // The whole cell fits, so that sizes can be compared.
    let around = vec2(
        (size * right.abs()).element_sum(),
        (size * up.abs()).element_sum() + 0.12 * size.y,
    );
    let scale = (room.width() / around.x).min(room.height() / around.y);
    let middle = Vec3::Y * size.y * 0.47;
    let flat = |p: Vec3| {
        let p = p - middle;
        pos2(
            room.center().x + p.dot(right) * scale,
            room.center().y - p.dot(up) * scale,
        )
    };
    let light = vec3(0.35, 0.85, 0.5).normalize();
    let mut faces: Vec<(f32, [Vec3; 3], [i32; 3])> = Vec::new();
    // Sides are smooth where two triangles of the same one meet.
    let mut met: HashMap<([IVec3; 2], [i32; 3]), usize> = HashMap::new();
    let exact = |p: Vec3| (p * 1000.0).round().as_ivec3();
    let edge = |a: Vec3, b: Vec3| {
        let (a, b) = (exact(a), exact(b));
        if a.to_array() < b.to_array() { [a, b] } else { [b, a] }
    };
    for face in mesh.indices.as_chunks::<3>().0 {
        let corners = face.map(|i| mesh.positions[i as usize]);
        let normal = (corners[1] - corners[0])
            .cross(corners[2] - corners[0])
            .normalize_or_zero();
        if normal.dot(eye) <= 0.0 {
            continue;
        }
        let normal = exact(normal).to_array();
        for i in 0..3 {
            *met.entry((edge(corners[i], corners[(i + 1) % 3]), normal)).or_default() += 1;
        }
        faces.push((corners.iter().map(|p| p.dot(eye)).sum(), corners, normal));
    }
    faces.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, corners, normal) in faces {
        let facing = IVec3::from_array(normal).as_vec3() / 1000.0;
        let [r, g, b, _] = color(facing).to_array();
        let bright = 0.42 + 0.58 * facing.dot(light).max(0.0);
        let of = |c: u8| (f32::from(c) * bright) as u8;
        let color = Color32::from_rgb(of(r), of(g), of(b));
        let mut side = Mesh::default();
        for p in corners {
            side.colored_vertex(flat(p), color);
        }
        side.add_triangle(0, 1, 2);
        painter.add(side);
        // A line has smooth edges, which a triangle hasn't.
        for i in 0..3 {
            let (a, b) = (corners[i], corners[(i + 1) % 3]);
            if met.get(&(edge(a, b), normal)) == Some(&1) {
                painter.line_segment([flat(a), flat(b)], Stroke::new(1.0, color));
            }
        }
    }
}
