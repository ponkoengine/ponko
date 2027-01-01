//! Meshes for the tests, as the renderer's `MeshData` makes them.

use glam::Vec3;
use ponko_base::mesh::TriangleMesh;

pub(crate) struct MeshData {
    positions: Vec<Vec3>,
    indices: Vec<u32>,
}

impl MeshData {
    /// A floor around zero, `size` wide each way.
    pub(crate) fn plane(size: f32) -> Self {
        let h = size / 2.0;
        Self {
            positions: [(-h, h), (h, h), (h, -h), (-h, -h)]
                .map(|(x, z)| Vec3::new(x, 0.0, z))
                .to_vec(),
            indices: vec![0, 1, 2, 0, 2, 3],
        }
    }

    /// A box around zero, `size` wide each way.
    pub(crate) fn cube(size: f32) -> Self {
        let h = size / 2.0;
        // Each face: its normal and two axes along it (right, up).
        let faces = [
            (Vec3::X, Vec3::NEG_Z, Vec3::Y),
            (Vec3::NEG_X, Vec3::Z, Vec3::Y),
            (Vec3::Y, Vec3::X, Vec3::NEG_Z),
            (Vec3::NEG_Y, Vec3::X, Vec3::Z),
            (Vec3::Z, Vec3::X, Vec3::Y),
            (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y),
        ];
        let corners = |(normal, right, up): (Vec3, Vec3, Vec3)| {
            [(-h, -h), (h, -h), (h, h), (-h, h)].map(|(u, v)| normal * h + right * u + up * v)
        };
        Self {
            positions: faces.into_iter().flat_map(corners).collect(),
            indices: (0..6).flat_map(|i| [0, 1, 2, 0, 2, 3].map(|c| i * 4 + c)).collect(),
        }
    }
}

impl TriangleMesh for MeshData {
    fn positions(&self) -> &[Vec3] {
        &self.positions
    }
    fn indices(&self) -> &[u32] {
        &self.indices
    }
}
