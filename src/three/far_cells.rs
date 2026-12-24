//! What `src/three/far_cells.rs` in `crates/ponko_render` leaves to the engine.

#[allow(unused_imports)]
pub use ponko_render::three::far_cells::*;

#[cfg(test)]
use glam::Mat4;

#[cfg(test)]
use super::MeshData;
#[cfg(test)]
use crate::color::Color;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::*;

    #[test]
    fn a_far_cell_batch_follows_an_origin_shift_without_being_rebuilt() {
        Game::new("t", 1, 1).run_headless_with(0, |ctx| {
            let mut cell = FarCellBuilder::new(vec3(9000.0, 0.0, -4000.0));
            cell.add(
                &MeshData::cube(10.0),
                Color::WHITE,
                &[Mat4::from_translation(vec3(9010.0, 5.0, -4000.0))],
                &[],
            );
            let white = ctx.gfx.default_material();
            let mesh = ctx.gfx.create_mesh(&cell.build(1.0), white);
            let batch = ctx.gfx.create_instance_batch(
                mesh,
                &[Mat4::from_translation(cell.center())],
                crate::render::InstanceBatchOptions::default(),
            );
            let before = ctx.gfx.assets3d.mesh_ids.slot(mesh.id);
            crate::origin::shift(ctx, vec3(8192.0, 0.0, -4096.0));
            let b = ctx.gfx.assets3d.instance_batches[batch.id as usize]
                .as_ref()
                .expect("the batch is live");
            let at = Mat4::from_cols_array_2d(&b.instances[0].model).w_axis.truncate();
            assert_eq!(at, vec3(808.0, 0.0, 96.0));
            assert_eq!(ctx.gfx.assets3d.mesh_ids.slot(mesh.id), before, "same mesh");
            assert_eq!(b.levels[0].mesh, mesh);
        });
    }
}
