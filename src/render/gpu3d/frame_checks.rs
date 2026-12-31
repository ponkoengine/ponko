//! What `src/render/gpu3d/frame_checks.rs` in `crates/ponko_render` leaves to the engine.

#[cfg(test)]
use super::HDR_FORMAT;
#[cfg(test)]
use super::passes::Features;
#[allow(unused_imports)]
pub use ponko_render::render::gpu3d::frame_checks::*;

/// Offscreen frames, checked against the frame's description as they are
/// drawn (`draw` does, in debug builds).
#[cfg(all(test, feature = "gpu-tests"))]
mod render_tests {
    use super::*;
    use crate::d3::Transform as Transform3D;
    use crate::prelude::*;
    use crate::render::buffer_render_test::Rig;
    use crate::render::{MaterialDesc, MeshData, Model, TargetCamera};

    /// A rig with a lit cube in front of the camera.
    fn cube() -> Option<Rig> {
        let mut rig = Rig::new()?;
        let mesh = rig.mesh(
            &MeshData::cube(0.5),
            literal!(MaterialDesc {
                color: Color::WHITE,
                ..Default::default()
            }),
        );
        rig.ctx.world.spawn((Transform3D::default(), Model::new(mesh)));
        rig.ctx.scene3d.camera.position = vec3(0.0, 1.0, 4.0);
        rig.ctx.scene3d.camera.look_at(Vec3::ZERO);
        Some(rig)
    }

    #[test]
    fn the_depth_survives_the_opaque_pass_for_the_occlusion_grid() {
        // Without a solid prepass the occlusion grid is reduced after the
        // opaque pass; ambient occlusion alone must not let that pass
        // discard the depth it reads.
        let Some(mut rig) = cube() else { return };
        // Both need compute passes.
        if rig.device.limits().max_storage_buffers_per_shader_stage == 0 {
            return;
        }
        rig.renderer.solid_prepass = false;
        rig.ctx.scene3d.post.ambient_occlusion.enabled = true;
        rig.ctx.scene3d.camera.occlusion_culling = true;
        for _ in 0..3 {
            rig.draw();
        }
        let features = last_features().unwrap();
        assert!(features.contains(Features::OCCLUSION.with(Features::AO)), "{features}");
        assert!(!features.contains(Features::SOLID_PREPASS));
        assert_eq!(depth_after_opaque(&rig.renderer), Some(wgpu::StoreOp::Store));
    }

    #[test]
    fn the_depth_is_still_discarded_when_nothing_reads_it_after_the_opaque_pass() {
        // The same frame without the occlusion readback: nothing reads the
        // depth after the opaque pass, so a GPU that draws in tiles doesn't
        // write it back to memory.
        let Some(mut rig) = cube() else { return };
        if rig.device.limits().max_storage_buffers_per_shader_stage == 0 {
            return;
        }
        rig.renderer.solid_prepass = false;
        rig.ctx.scene3d.post.ambient_occlusion.enabled = true;
        rig.ctx.scene3d.camera.occlusion_culling = false;
        for _ in 0..3 {
            rig.draw();
        }
        let features = last_features().unwrap();
        assert!(features.contains(Features::AO), "{features}");
        assert!(
            !features.intersects(Features::OCCLUSION.with(Features::SOLID_PREPASS)),
            "{features}"
        );
        assert_eq!(depth_after_opaque(&rig.renderer), Some(wgpu::StoreOp::Discard));
        // With a solid prepass too, with or without the readback.
        let Some(mut rig) = cube() else { return };
        rig.ctx.scene3d.camera.occlusion_culling = true;
        for _ in 0..3 {
            rig.draw();
        }
        assert!(last_features().unwrap().contains(Features::SOLID_PREPASS));
        assert_eq!(depth_after_opaque(&rig.renderer), Some(wgpu::StoreOp::Discard));
    }

    #[test]
    fn a_probe_bake_with_a_face_that_is_not_a_render_target_records_nothing() {
        // The bake's part is in the frame (the frame asks for the bake), but
        // without all six faces nothing is captured: the part records no
        // probe step, and none is expected of it.
        let Some(mut rig) = cube() else { return };
        rig.probe_bakes.push((1, [900, 901, 902, 903, 904, 905]));
        rig.draw();
        let features = last_features().unwrap();
        assert!(features.contains(Features::VIEWS), "{features}");
        assert!(
            !features.intersects(Features::PROBES.with(Features::TARGET_CAMERAS)),
            "{features}"
        );
        // Five of six faces: still nothing.
        let texture = rig.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("probe face test"),
            size: wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        for id in 900..905 {
            rig.renderer.add_render_target(id, &texture);
        }
        rig.draw();
        assert!(!last_features().unwrap().intersects(Features::PROBES));
        // All six: the bake is recorded.
        rig.renderer.add_render_target(905, &texture);
        rig.draw();
        assert!(last_features().unwrap().contains(Features::PROBES));
    }

    #[test]
    fn cut_outs_get_their_coverage_pass_in_the_main_view_and_in_target_cameras() {
        let Some(mut rig) = cube() else { return };
        if !crate::render::render_test_support::needs(&rig.device, crate::render::GpuFeature::Multisampling) {
            return;
        }
        rig.draw();
        let plain = last_features().unwrap();
        assert!(plain.contains(Features::MSAA.with(Features::SUN_SHADOWS)), "{plain}");
        assert!(!plain.intersects(Features::CUTOUTS.with(Features::VIEWS)), "{plain}");
        let cutout = rig.mesh(
            &MeshData::cube(0.5),
            literal!(MaterialDesc {
                blend: crate::three::Blend::Cutout,
                emissive: Color::WHITE,
                ..Default::default()
            }),
        );
        rig.ctx
            .world
            .spawn((Transform3D::at(vec3(1.5, 0.0, 0.0)), Model::new(cutout)));
        rig.draw();
        let main = last_features().unwrap();
        assert!(main.contains(Features::CUTOUTS), "{main}");
        assert!(!main.intersects(Features::TARGET_CUTOUTS), "{main}");
        // A target camera that sees it draws its own coverage pass.
        let texture = rig.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("target camera test"),
            size: wgpu::Extent3d {
                width: 64,
                height: 64,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        rig.ctx.set_headless(true);
        let handle = rig.ctx.gfx.create_render_target(64, 64);
        rig.renderer.add_render_target(handle.texture.id, &texture);
        let camera = rig.ctx.scene3d.camera;
        rig.ctx
            .scene3d
            .passes
            .target_cameras
            .push(TargetCamera::new(camera, handle));
        rig.draw();
        let both = last_features().unwrap();
        let expected = Features::CUTOUTS
            .with(Features::TARGET_CUTOUTS)
            .with(Features::TARGET_CAMERAS)
            .with(Features::VIEWS);
        assert!(both.contains(expected), "{both}");
    }
}
