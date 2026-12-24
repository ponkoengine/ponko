//! `Graphics::update_mesh`: geometry replaced under the same handle, in a
//! headless game (the drawing side is in `src/render/mesh_update_render_test.rs`).
#![cfg(feature = "3d")]

use ponko::inventory::AssetClass;
use ponko::prelude::*;
use ponko::render::{InstanceBatchOptions, MeshData, Model};

#[test]
fn the_handle_and_everything_showing_it_stay_while_the_geometry_changes() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        let model = ctx.world.spawn((ponko::d3::Transform::default(), Model::new(mesh)));
        let batch = ctx
            .gfx
            .create_instance_batch(mesh, &[Mat4::IDENTITY; 4], InstanceBatchOptions::default());
        let before = ctx.asset_inventory();

        ctx.gfx.update_mesh(mesh, &MeshData::sphere(3.0, 32));
        assert!(ctx.is_live(mesh) && ctx.is_live(batch));
        assert_eq!(ctx.world.get::<Model>(model).unwrap().mesh, mesh);
        assert_eq!(ctx.gfx.instance_batch_len(batch), Some(4));
        let after = ctx.asset_inventory();
        assert_eq!(
            after.get(AssetClass::Mesh).live,
            before.get(AssetClass::Mesh).live,
            "no new mesh"
        );
        assert!(
            after.get(AssetClass::Mesh).bytes > before.get(AssetClass::Mesh).bytes,
            "a sphere of 32 slices is more geometry than a cube"
        );
        // A mesh made next takes a new handle, not this one's.
        let other = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        assert_ne!(other, mesh);
    });
}

#[test]
fn updating_every_frame_keeps_the_handle_and_the_tables() {
    struct Preview(ponko::render::Mesh);
    let world = Game::new("t", 1, 1)
        .setup(|ctx| {
            let material = ctx.gfx.default_material();
            let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
            ctx.world.spawn((ponko::d3::Transform::default(), Model::new(mesh)));
            ctx.world.insert_resource(Preview(mesh));
        })
        .sim_system(|ctx: &mut Ctx| {
            let mesh = ctx.world.resource::<Preview>().0;
            let size = 1.0 + ctx.time.frame() as f32 * 0.1;
            ctx.gfx.update_mesh(mesh, &MeshData::cube(size));
            assert!(ctx.is_live(mesh));
            assert_eq!(ctx.asset_inventory().get(AssetClass::Mesh).live, 1);
        })
        .run_headless(30);
    assert!(world.get_resource::<Preview>().is_some());
}

#[test]
fn bad_data_and_meshes_that_cant_change_return_errors_and_keep_their_geometry() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        let bytes = ctx.asset_inventory().get(AssetClass::Mesh).bytes;

        let mut broken = MeshData::plane(1.0);
        broken.indices.pop();
        let err = ctx.gfx.try_update_mesh(mesh, &broken).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Invalid);
        assert!(err.message().contains("update_mesh"), "{err}");

        let mut jointed = MeshData::cube(1.0);
        jointed.joints = vec![[0; 4]; 24];
        jointed.weights = vec![[1.0, 0.0, 0.0, 0.0]; 24];
        assert_eq!(
            ctx.gfx.try_update_mesh(mesh, &jointed).unwrap_err().kind(),
            ErrorKind::Invalid
        );
        assert_eq!(
            ctx.asset_inventory().get(AssetClass::Mesh).bytes,
            bytes,
            "unchanged after errors"
        );

        let skeleton = ponko::anim::Skeleton::new(vec![ponko::anim::SkeletonJoint::new("root", None)]);
        let skinned = ctx.gfx.create_skinned_mesh(&jointed, material, &skeleton);
        let err = ctx.gfx.try_update_mesh(skinned, &MeshData::cube(2.0)).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Unsupported, "{err}");

        let mut lifting = MeshData::plane(1.0);
        lifting
            .morph_targets
            .push(ponko::anim::MorphTarget::new("lift", vec![Vec3::Y; 4]));
        let morphing = ctx.gfx.create_mesh(&lifting, material);
        let err = ctx.gfx.try_update_mesh(morphing, &MeshData::plane(2.0)).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Unsupported, "{err}");

        let resident = ctx.gfx.resident_mesh("models/house.glb");
        let err = ctx.gfx.try_update_mesh(resident, &MeshData::cube(1.0)).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Unsupported, "{err}");

        ctx.gfx.free(mesh);
        let err = ctx.gfx.try_update_mesh(mesh, &MeshData::cube(1.0)).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::BadHandle);
        // The freed slot's next mesh is a different handle: the old one
        // still can't update it.
        let next = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        assert_eq!(
            ctx.gfx.try_update_mesh(mesh, &MeshData::cube(2.0)).unwrap_err().kind(),
            ErrorKind::BadHandle
        );
        assert!(ctx.gfx.try_update_mesh(next, &MeshData::cube(2.0)).is_ok());
    });
}

#[test]
fn data_without_triangles_is_a_mesh_that_can_be_filled_later() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_mesh(&MeshData::default(), material);
        assert!(ctx.is_live(mesh));
        ctx.gfx.update_mesh(mesh, &MeshData::cube(2.0));
        let (_, full) = ctx.gfx.mesh_bounds(mesh).unwrap();
        assert!(full > 1.0);
        ctx.gfx.update_mesh(mesh, &MeshData::default());
        let (_, empty) = ctx.gfx.mesh_bounds(mesh).unwrap();
        assert_eq!(empty, 0.0, "nothing left of the cube");
    });
}

#[test]
#[should_panic(expected = "update_mesh: that mesh was freed")]
fn update_mesh_panics_with_the_reason() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        let material = ctx.gfx.default_material();
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
        ctx.gfx.free(mesh);
        ctx.gfx.update_mesh(mesh, &MeshData::cube(1.0));
    });
}

#[test]
fn a_loaded_mesh_of_several_materials_keeps_its_geometry() {
    Game::new("t", 1, 1).run_headless_with(0, |ctx| {
        // Its walls and roof have materials of their own.
        let house = ctx.gfx.load_mesh("models/house.glb");
        let err = ctx.gfx.try_update_mesh(house, &MeshData::cube(1.0)).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Unsupported);
        assert!(err.message().contains("several materials"), "{err}");
    });
}
