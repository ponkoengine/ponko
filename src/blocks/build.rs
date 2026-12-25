//! What a part of a block map looks like and what is solid of it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use glam::{IVec3, Mat4, Vec2, Vec3, vec2};

use super::pieces::{Face, Piece, SIDES};
use super::{Cells, SIDE, cell_of, turn};
use crate::d3::Transform as Transform3D;
use crate::three::{Material, Mesh, MeshData};

/// Corners from which on a block isn't put into the mesh of its part: it is
/// drawn as a model of its own then, so the mesh stays small.
const HEAVY: usize = 1500;

/// A part of a map, around the corner of its first cell.
#[derive(Default)]
pub(super) struct Built {
    pub mesh: MeshData,
    pub parts: Vec<(Range<u32>, Material)>,
    /// Blocks that are models of their own.
    pub models: Vec<(Mesh, Transform3D)>,
    pub solid: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
}

/// A place, in quarters of a millimetre: corners that should meet do.
fn key(p: Vec3) -> [i32; 3] {
    (p * 4096.0).round().as_ivec3().to_array()
}

/// The solid triangles so far, with corners at the same place joined.
#[derive(Default)]
struct Solid {
    points: Vec<Vec3>,
    at: HashMap<[i32; 3], u32>,
    triangles: Vec<[u32; 3]>,
}

impl Solid {
    fn add(&mut self, face: &[Vec3]) {
        let corners: Vec<u32> = face
            .iter()
            .map(|p| {
                let next = self.points.len() as u32;
                let i = *self.at.entry(key(*p)).or_insert(next);
                if i == next {
                    self.points.push(*p);
                }
                i
            })
            .collect();
        for pair in corners[1..].windows(2) {
            let t = [corners[0], pair[0], pair[1]];
            if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
                self.triangles.push(t);
            }
        }
    }
}

/// The corners of a face in an order of their own, to find it again.
fn name_of(face: &[Vec3], by: Vec3) -> Vec<[i32; 3]> {
    let mut name: Vec<[i32; 3]> = face.iter().map(|p| key(*p + by)).collect();
    name.sort_unstable();
    name
}

/// Whether `face` stands straight up.
fn is_upright(face: &Face) -> bool {
    let normal = (face[1] - face[0]).cross(face[2] - face[0]).normalize_or_zero();
    normal.y.abs() < 0.01
}

/// Adds a face of a grey block, with a picture that goes on from one block to
/// the next.
fn paint(mesh: &mut MeshData, face: &Face, at: Vec3, corner: Vec3) {
    let normal = (face[1] - face[0]).cross(face[2] - face[0]).normalize_or_zero();
    let first = mesh.positions.len() as u32;
    let flat = |p: Vec3| -> Vec2 {
        // Two metres of the picture's squares.
        let p = (p + corner) / 2.0;
        let n = normal.abs();
        if n.y > 0.3 {
            vec2(p.x, p.z)
        } else if n.x > n.z {
            vec2(p.z, -p.y)
        } else {
            vec2(p.x, -p.y)
        }
    };
    for p in face {
        mesh.positions.push(*p + at);
        mesh.normals.push(normal);
        mesh.uvs.push(flat(*p + at));
    }
    for i in 1..face.len() as u32 - 1 {
        mesh.indices.extend([first, first + i, first + i + 1]);
    }
}

impl Piece {
    /// How it looks, around the middle of its lower side.
    pub fn shape(&self) -> MeshData {
        if let Some(look) = &self.look {
            return look.data.clone();
        }
        let mut mesh = MeshData::default();
        let faces = self.inner.iter().chain(self.at_side.iter().flatten());
        let faces: Vec<&Face> = if self.drawn.is_empty() {
            faces.collect()
        } else {
            self.drawn.iter().collect()
        };
        for face in faces {
            paint(&mut mesh, face, Vec3::ZERO, Vec3::ZERO);
        }
        mesh
    }
}

/// Adds the triangles `range` of `data`, moved by `by`.
fn copy(mesh: &mut MeshData, data: &MeshData, range: &Range<u32>, by: Mat4) {
    let mut to: HashMap<u32, u32> = HashMap::new();
    let or = |list: &mut Vec<Vec2>, from: &[Vec2], i: usize| list.push(from.get(i).copied().unwrap_or_default());
    let colored = !data.colors.is_empty();
    if colored && mesh.colors.is_empty() {
        mesh.colors = vec![crate::color::Color::WHITE; mesh.positions.len()];
    }
    for &i in &data.indices[range.start as usize..range.end as usize] {
        let next = mesh.positions.len() as u32;
        let new = *to.entry(i).or_insert(next);
        if new == next {
            let i = i as usize;
            mesh.positions.push(by.transform_point3(data.positions[i]));
            let normal = data.normals.get(i).copied().unwrap_or(Vec3::Y);
            mesh.normals.push(by.transform_vector3(normal).normalize_or_zero());
            or(&mut mesh.uvs, &data.uvs, i);
            or(&mut mesh.uvs1, &data.uvs1, i);
            if !mesh.colors.is_empty() {
                mesh.colors
                    .push(data.colors.get(i).copied().unwrap_or(crate::color::Color::WHITE));
            }
        }
        mesh.indices.push(new);
    }
}

/// Builds the part `chunk` of `cells`, each `size` large, whose blocks
/// `pieces` has by their numbers there.
pub(super) fn build(
    cells: &Cells,
    chunk: IVec3,
    size: Vec3,
    pieces: &HashMap<u32, Arc<Piece>>,
    [upright, sloped]: [Material; 2],
) -> Built {
    let mut built = Built::default();
    let Some(there) = cells.chunks.get(&chunk.to_array()) else {
        return built;
    };
    let corner = (chunk * SIDE).as_vec3() * size;
    let mut looks: BTreeMap<u32, MeshData> = BTreeMap::new();
    let mut materials = vec![upright];
    if sloped != upright {
        materials.push(sloped);
    }
    let mut solid = Solid::default();
    // Whole sides, by their direction and how far along it: they are joined.
    let mut whole: BTreeMap<(usize, i32), HashSet<(i32, i32)>> = BTreeMap::new();
    for (slot, value) in there.cells.iter().enumerate().filter(|(_, v)| **v != 0) {
        let Some(piece) = pieces.get(value) else { continue };
        let cell = cell_of(chunk, slot);
        let at = (cell - chunk * SIDE).as_vec3() * size + Vec3::new(size.x, 0.0, size.z) / 2.0;
        let plain = piece.look.is_none() && piece.drawn.is_empty();
        // Which material a face of a grey block has.
        let number = |face: &Face| u32::from(piece.slope && sloped != upright && !is_upright(face));
        for face in &piece.drawn {
            paint(looks.entry(number(face)).or_default(), face, at, corner);
        }
        // A side that nobody sees: the next block covers it, or has the same.
        let mut open: Vec<&Face> = piece.inner.iter().collect();
        for (side, faces) in piece.at_side.iter().enumerate().filter(|(_, faces)| !faces.is_empty()) {
            let n = SIDES[side].as_ivec3();
            let next = pieces.get(&cells.raw(cell + n));
            let other = side ^ 1;
            if next.is_some_and(|next| next.full[other]) {
                continue;
            }
            if piece.full[side] {
                let (u, v) = across(side);
                let place = (cell.dot(u), cell.dot(v));
                whole.entry((side, cell.dot(n.abs()))).or_default().insert(place);
                if plain {
                    for face in faces {
                        paint(looks.entry(number(face)).or_default(), face, at, corner);
                    }
                }
                continue;
            }
            // Where the next block's own middle is, seen from this one.
            let step = n.as_vec3() * size;
            let touching: HashSet<Vec<[i32; 3]>> = next
                .iter()
                .flat_map(|next| next.at_side[other].iter().map(|face| name_of(face, step)))
                .collect();
            open.extend(
                faces
                    .iter()
                    .filter(|face| !touching.contains(&name_of(face, Vec3::ZERO))),
            );
        }
        for face in open {
            let moved: Face = face.iter().map(|p| *p + at).collect();
            solid.add(&moved);
            if plain {
                paint(looks.entry(number(face)).or_default(), face, at, corner);
            }
        }
        if let Some(look) = &piece.look {
            let by = Transform3D::at(at).rotated(turn(((value - 1) % 4) as u8));
            if look.data.positions.len() > HEAVY {
                built.models.push((look.mesh, by));
                continue;
            }
            for (range, material) in &look.parts {
                let number = materials.iter().position(|m| m == material).unwrap_or_else(|| {
                    materials.push(*material);
                    materials.len() - 1
                });
                copy(looks.entry(number as u32).or_default(), &look.data, range, by.matrix());
            }
        }
    }
    for ((side, along), places) in whole {
        join(side, along, places, chunk, size, &mut solid);
    }
    for (number, look) in looks {
        let first = built.mesh.indices.len() as u32;
        let all = 0..look.indices.len() as u32;
        copy(&mut built.mesh, &look, &all, Mat4::IDENTITY);
        let material = materials[number as usize];
        built.parts.push((first..built.mesh.indices.len() as u32, material));
    }
    if built.mesh.uvs1.iter().all(|uv| *uv == Vec2::ZERO) {
        built.mesh.uvs1 = Vec::new();
    }
    (built.solid, built.triangles) = (solid.points, solid.triangles);
    built
}

/// Two directions along a side, right-handed with where it faces.
fn across(side: usize) -> (IVec3, IVec3) {
    let n = SIDES[side].as_ivec3().abs();
    let (u, v) = (IVec3::new(n.z, n.x, n.y), IVec3::new(n.y, n.z, n.x));
    if side.is_multiple_of(2) { (u, v) } else { (v, u) }
}

/// Makes as few rectangles as are quickly found of the whole sides `places`.
fn join(side: usize, along: i32, mut places: HashSet<(i32, i32)>, chunk: IVec3, size: Vec3, solid: &mut Solid) {
    let (u, v) = across(side);
    let n = SIDES[side].as_ivec3().abs();
    let mut order: Vec<(i32, i32)> = places.iter().copied().collect();
    order.sort_unstable_by_key(|&(a, b)| (b, a));
    for (a, b) in order {
        if !places.contains(&(a, b)) {
            continue;
        }
        let mut wide = 1;
        while places.contains(&(a + wide, b)) {
            wide += 1;
        }
        let mut high = 1;
        while (a..a + wide).all(|x| places.contains(&(x, b + high))) {
            high += 1;
        }
        for y in b..b + high {
            for x in a..a + wide {
                places.remove(&(x, y));
            }
        }
        let base = n * (along + i32::from(side.is_multiple_of(2))) + u * a + v * b - chunk * SIDE;
        let corners = [IVec3::ZERO, u * wide, u * wide + v * high, v * high];
        solid.add(&corners.map(|c| (base + c).as_vec3() * size));
    }
}

#[cfg(test)]
mod tests {
    use super::super::pieces::Set;
    use super::*;
    use crate::prelude::*;

    #[test]
    fn a_roof_has_its_material_and_the_wall_under_it_another() {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let of = |ctx: &mut Ctx| {
                ctx.gfx
                    .create_material(crate::render::MaterialDesc::color(Color::WHITE))
            };
            let (walls, slopes) = (of(ctx), of(ctx));
            let mut cells = Cells::default();
            cells.fill(IVec3::ZERO, IVec3::ZERO, Some(Block::new("ramp")));
            let value = cells.raw(IVec3::ZERO);
            let (mut set, _) = Set::new(ctx, "", Vec3::splat(2.0));
            let pieces = HashMap::from([(value, set.piece(ctx, "ramp", 0))]);
            let built = build(&cells, IVec3::ZERO, Vec3::splat(2.0), &pieces, [walls, slopes]);
            assert_eq!(built.parts.len(), 2);
            for (range, material) in built.parts {
                for i in &built.mesh.indices[range.start as usize..range.end as usize] {
                    let upright = built.mesh.normals[*i as usize].y.abs() < 0.01;
                    assert_eq!(material == walls, upright, "its sides are walls");
                }
            }
        });
    }
}
