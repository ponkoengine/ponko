//! [`TriangleMesh`]: what navigation and physics need of a mesh.

use glam::Vec3;

/// Corners and the triangles between them: the renderer's `MeshData`.
pub trait TriangleMesh {
    /// Where the corners are.
    fn positions(&self) -> &[Vec3];
    /// Three corners for each triangle.
    fn indices(&self) -> &[u32];
}
