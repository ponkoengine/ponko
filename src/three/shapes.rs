//! Simple solids as [`MeshData`]: what the colliders of the same names cover,
//! with the same measures.

use std::f32::consts::{FRAC_PI_2, TAU};

use glam::{Vec2, Vec3};

use super::mesh::MeshData;

/// Slices around the round shapes.
const AROUND: u32 = 32;

/// # Simple solids
///
/// Each stands around the origin, as a collider does around its entity, and
/// takes the measures the collider takes.
impl MeshData {
    /// A box `size` wide, high and deep (full sizes, as
    /// `Collider::cuboid` takes them), with the whole image on each face.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let table_top = ponko::render::MeshData::cuboid(vec3(1.6, 0.05, 0.8));
    /// assert!(table_top.positions.iter().all(|p| p.x.abs() == 0.8 && p.z.abs() == 0.4));
    /// ```
    #[must_use]
    pub fn cuboid(size: Vec3) -> Self {
        let mut mesh = Self::cube(1.0);
        for at in &mut mesh.positions {
            *at *= size;
        }
        mesh
    }

    /// An upright capsule, `height` tall from end to end: the measures of
    /// `Collider::capsule` and `Character::new`. A height less than twice
    /// the radius gives a ball, as with the collider.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let body = ponko::render::MeshData::capsule(1.8, 0.35);
    /// let top = body.positions.iter().map(|p| p.y).fold(0.0, f32::max);
    /// assert!((top - 0.9).abs() < 1e-5);
    /// ```
    #[must_use]
    pub fn capsule(height: f32, radius: f32) -> Self {
        let center = (height / 2.0 - radius).max(0.0);
        let steps = AROUND / 4;
        let arc = |from: f32, center: f32| {
            (0..=steps).map(move |i| {
                let (y, x) = (from - i as f32 / steps as f32 * FRAC_PI_2).sin_cos();
                (Vec2::new(x, y) * radius + Vec2::Y * center, Vec2::new(x, y))
            })
        };
        let profile: Vec<_> = arc(FRAC_PI_2, center).chain(arc(0.0, -center)).collect();
        turned(&profile)
    }

    /// An upright cylinder, `height` tall.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let pillar = ponko::render::MeshData::cylinder(3.0, 0.25);
    /// assert!(pillar.positions.iter().all(|p| p.y.abs() == 1.5));
    /// ```
    #[must_use]
    pub fn cylinder(height: f32, radius: f32) -> Self {
        let half = height / 2.0;
        let (top, bottom) = (Vec2::new(radius, half), Vec2::new(radius, -half));
        turned(&[
            (Vec2::new(0.0, half), Vec2::Y),
            (top, Vec2::Y),
            (top, Vec2::X),
            (bottom, Vec2::X),
            (bottom, Vec2::NEG_Y),
            (Vec2::new(0.0, -half), Vec2::NEG_Y),
        ])
    }

    /// A cone standing on its round base of `radius`, `height` tall; the
    /// origin is halfway up.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let hat = ponko::render::MeshData::cone(1.0, 0.4);
    /// assert!(hat.positions.contains(&vec3(0.0, 0.5, 0.0)), "the tip");
    /// ```
    #[must_use]
    pub fn cone(height: f32, radius: f32) -> Self {
        let half = height / 2.0;
        let slope = Vec2::new(height, radius).normalize_or(Vec2::Y);
        let edge = Vec2::new(radius, -half);
        turned(&[
            (Vec2::new(0.0, half), slope),
            (edge, slope),
            (edge, Vec2::NEG_Y),
            (Vec2::new(0.0, -half), Vec2::NEG_Y),
        ])
    }

    /// What [`Graphics::shape`](crate::gfx::Graphics::shape) knows these
    /// triangles in `paint` by.
    pub(super) fn shape_key(&self, paint: [u32; 4]) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut key = std::hash::DefaultHasher::new();
        let mut floats = |values: &[f32]| values.iter().for_each(|v| v.to_bits().hash(&mut key));
        for list in [&self.positions, &self.normals] {
            floats(&[list.len() as f32]);
            list.iter().for_each(|v| floats(&v.to_array()));
        }
        for list in [&self.uvs, &self.uvs1] {
            floats(&[list.len() as f32]);
            list.iter().for_each(|v| floats(&v.to_array()));
        }
        self.colors.iter().for_each(|c| floats(&[c.r, c.g, c.b, c.a]));
        self.weights.iter().for_each(|w| floats(w));
        (&self.indices, &self.joints, paint).hash(&mut key);
        // Moving shapes are rare here: written out, they compare as they are.
        if !self.morph_targets.is_empty() {
            format!("{:?} {:?}", self.morph_targets, self.morph_frames).hash(&mut key);
        }
        key.finish()
    }

    /// A ring lying flat: `radius` from its center to the middle of the
    /// tube, which is `tube` thick from its own middle to the outside.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let ring = ponko::render::MeshData::torus(1.0, 0.2);
    /// let widest = ring.positions.iter().map(|p| p.x).fold(0.0, f32::max);
    /// assert!((widest - 1.2).abs() < 1e-5);
    /// ```
    #[must_use]
    pub fn torus(radius: f32, tube: f32) -> Self {
        let steps = AROUND / 2;
        // Around the tube from its inside, over the top.
        let profile: Vec<_> = (0..=steps)
            .map(|i| {
                let (y, x) = (i as f32 / steps as f32 * TAU).sin_cos();
                let normal = Vec2::new(-x, y);
                (Vec2::X * radius + normal * tube, normal)
            })
            .collect();
        turned(&profile)
    }
}

/// The surface `profile` sweeps turning around the Y axis: points
/// (distance from the axis, height) with their normals, top to bottom.
fn turned(profile: &[(Vec2, Vec2)]) -> MeshData {
    let mut mesh = MeshData::default();
    let last = (profile.len() - 1) as f32;
    for (row, (at, normal)) in profile.iter().enumerate() {
        for step in 0..=AROUND {
            let u = step as f32 / AROUND as f32;
            let (sin, cos) = (u * std::f32::consts::TAU).sin_cos();
            mesh.positions.push(Vec3::new(at.x * cos, at.y, -at.x * sin));
            mesh.normals.push(Vec3::new(normal.x * cos, normal.y, -normal.x * sin));
            mesh.uvs.push(Vec2::new(u, row as f32 / last));
        }
    }
    let row = AROUND + 1;
    for (ring, pair) in (0..).zip(profile.windows(2)) {
        if pair[0].0 == pair[1].0 {
            continue; // One edge with two normals.
        }
        for step in 0..AROUND {
            let a = ring * row + step;
            let b = a + row;
            if pair[0].0.x > 1e-6 {
                mesh.indices.extend([a, b, a + 1]);
            }
            if pair[1].0.x > 1e-6 {
                mesh.indices.extend([a + 1, b, b + 1]);
            }
        }
    }
    mesh
}
