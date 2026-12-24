//! The meshes of block maps ([`crate::blocks`]): what a block of a model file
//! is made of, and meshes of many blocks at once.

use std::ops::Range;

use super::{Material, Mesh, MeshData};
use crate::error::Error;
use crate::gfx::Graphics;

/// A mesh, its triangles, and which of them have which material.
type Block = (Mesh, MeshData, Vec<(Range<u32>, Material)>);

impl Graphics {
    /// Loads the model `path` with the triangles and materials it has.
    pub(crate) fn load_block_mesh(&mut self, path: &str) -> Result<Block, Error> {
        let (mesh, origin) = self.load_mesh_from(path)?;
        let (loaded, _) = self.read_gltf(path)?;
        let materials = self.assets3d.file_materials.get(&origin);
        let materials = materials.map_or(&[][..], Vec::as_slice);
        let parts = loaded.parts.into_iter();
        let parts = parts
            .filter_map(|(range, m)| Some((range, *materials.get(m)?)))
            .collect();
        Ok((mesh, loaded.data, parts))
    }

    /// Puts `data` into `mesh`, a new one if there is none.
    pub(crate) fn put_block_mesh(
        &mut self,
        mesh: Option<Mesh>,
        data: &MeshData,
        parts: &[(Range<u32>, Material)],
    ) -> Mesh {
        match mesh {
            Some(mesh) => {
                self.replace_mesh(mesh, data, parts, None, Vec::new());
                mesh
            }
            None => self.mesh_from_parts(data, parts, None, Vec::new()),
        }
    }
}
