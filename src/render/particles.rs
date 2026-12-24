//! What `src/render/particles.rs` in `crates/ponko_render` leaves to the engine.

#[allow(unused_imports)]
pub use ponko_render::render::particles::*;

#[cfg(test)]
mod tests {
    use super::super::gpu::GpuTexture;
    use super::super::gpu3d::*;
    #[allow(unused_imports)]
    use crate::d3::{
        Line as Line3D, ParticleBlend as ParticleBlend3D, ParticleEmitter as ParticleEmitter3D,
        ParticleSettings as ParticleSettings3D, Transform as Transform3D,
    };
    use crate::prelude::*;
    #[allow(unused_imports)]
    use crate::render::Blend;
    use crate::render::shader_code::ShaderDevice as _;
    #[allow(unused_imports)]
    use crate::render::{MaterialDesc, MeshData, Model};
    use crate::three::{Frame3D, GpuMaterialDesc, Scene3D, SkinFrame, SkyLight};
    const SIZE: u32 = 64;

    #[test]
    fn particles_additive_brightens_pixels_offscreen() {
        let Some(crate::render::render_test_support::TestGpu { device, queue, .. }) =
            crate::render::render_test_support::gpu()
        else {
            return;
        };
        let layout = device.cached_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let white = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: crate::render::render_test_support::image_view_formats(&device),
        });
        queue.write_texture(
            white.as_image_copy(),
            &[255; 4],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: None,
            },
            white.size(),
        );
        let sampler = device.create_sampler(&Default::default());
        let view = white.create_view(&Default::default());
        let textures = [GpuTexture {
            texture: white.clone(),
            nearest: false,
            mips: None,
            bind_group: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            }),
        }];
        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target = output.create_view(&Default::default());

        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(SIZE as f32, SIZE as f32));
        ctx.scene3d.camera.position = vec3(0.0, 0.0, 4.0);
        ctx.scene3d.camera.look_at(Vec3::ZERO);
        ctx.scene3d.lighting.shadows = false;
        ctx.scene3d.sky.atmosphere = false;
        ctx.scene3d.post.bloom = 0.0;
        let mut renderer = Renderer3D::new(&device, &layout, output.format(), 0, &white, 4, true);
        let draw = |ctx: &mut Ctx, renderer: &mut Renderer3D| -> Vec<u8> {
            let mut skins = SkinFrame::default();
            crate::three::joints::pose_skeletons(&mut ctx.world, &mut skins, &ctx.gfx.assets3d);
            skins.collect(&mut ctx.world, &ctx.gfx.assets3d);
            let mut frame = Frame3D::default();
            frame.collect(
                &mut ctx.world,
                &ctx.gfx.assets3d,
                &skins,
                &ctx.scene3d.camera,
                &ctx.scene3d.lighting,
            );
            frame.skins = skins;
            let scene = Scene3D {
                frame: &frame,
                lighting: &ctx.scene3d.lighting,
                sky: &ctx.scene3d.sky,
                light: SkyLight {
                    sun: Vec3::ZERO,
                    sky: Vec3::ZERO,
                    ground: Vec3::ZERO,
                },
                camera: ctx.scene3d.camera.position,
                post: &ctx.scene3d.post,
                time: (0.0, 1.0 / 60.0),
                occlusion: false,
            };
            renderer.prepare(
                &device,
                &queue,
                &Prepare3D {
                    scene: &scene,
                    lut: None,
                    size: (SIZE, SIZE),
                },
            );
            let buffers = renderer.draw(&device, &target, wgpu::Color::BLACK, &textures, None);
            queue.submit(buffers);
            let readback = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(SIZE * SIZE * 4),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            encoder.copy_texture_to_buffer(
                output.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(SIZE * 4),
                        rows_per_image: None,
                    },
                },
                output.size(),
            );
            queue.submit([encoder.finish()]);
            readback.map_async(wgpu::MapMode::Read, .., |r| r.unwrap());
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            readback.get_mapped_range(..).unwrap().to_vec()
        };

        let before = draw(&mut ctx, &mut renderer);
        let center = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;

        // A glowing line across the middle lights it; the corner stays dark.
        let mut line = Line3D::new(
            vec![vec3(-2.0, 0.0, 0.0), vec3(2.0, 0.0, 0.0)],
            0.3,
            Color::rgb(1.0, 0.2, 0.0),
        );
        line.blend = ParticleBlend3D::Additive;
        let beam = ctx.world.spawn((Transform3D::default(), line));
        let lit = draw(&mut ctx, &mut renderer);
        assert!(lit[center] > before[center] + 40, "the line must brighten its pixels");
        assert_eq!(&lit[0..3], &before[0..3]);
        ctx.world.despawn(beam);
        assert_eq!(draw(&mut ctx, &mut renderer)[center], before[center]);
        let e = ctx.world.spawn((
            Transform3D::default(),
            ParticleEmitter3D::new(literal!(ParticleSettings3D {
                rate: 0.0,
                burst: 1,
                speed: (0.0, 0.0),
                gravity: Vec3::ZERO,
                size: (1.0, 1.0),
                blend: ParticleBlend3D::Additive,
                color_over_life: crate::particles::ParticleGradient::new(vec![(0.0, Color::rgba(1.0, 0.2, 0.0, 0.5))]),
                ..Default::default()
            })),
        ));
        ctx.update_particles();
        let after = draw(&mut ctx, &mut renderer);
        assert!(
            after[center] > before[center] + 40,
            "additive particles must brighten their location"
        );
        assert_eq!(
            &after[0..3],
            &before[0..3],
            "background outside particles stays unchanged"
        );

        // A second overlapping particle contributes light: particles do not write depth.
        ctx.world.get_mut::<ParticleEmitter3D>(e).unwrap().burst(1);
        ctx.update_particles();
        let twice = draw(&mut ctx, &mut renderer);
        assert!(twice[center] > after[center] + 10);

        // Removing the last emitter clears cached GPU draws; a later emitter can reuse storage.
        let saved = ctx.world.get::<ParticleEmitter3D>(e).unwrap().clone();
        ctx.world.despawn(e);
        assert_eq!(draw(&mut ctx, &mut renderer)[center], before[center]);
        assert!(!renderer.has_draws());
        let e = ctx.world.spawn((Transform3D::default(), saved));

        // A scene-reading transparent model exercises the separate transparent pass.
        let source = "fn surface(s: Surface) -> Surface { var o = s; o.emissive = scene_color(s.screen); o.alpha = 0.0; return o; }";
        let shader = ctx.gfx.create_shader("particle test glass", source);
        renderer.create_shader(&device, "particle test glass", source).unwrap();
        let desc = literal!(MaterialDesc {
            shader: Some(shader),
            blend: Blend::Transparent,
            ..Default::default()
        });
        let mat = ctx.gfx.create_material(desc);
        renderer.create_material(&device, &GpuMaterialDesc::new(&desc), &textures);
        let cube = MeshData::cube(0.5);
        let mesh = ctx.gfx.create_mesh(&cube, mat);
        renderer.create_mesh(&device, &cube, &[(0..cube.indices.len() as u32, mat)], false);
        ctx.world
            .spawn((Transform3D::at(vec3(1.2, 0.0, 0.0)), Model::new(mesh)));
        assert_eq!(draw(&mut ctx, &mut renderer)[center], twice[center]);

        // Moving the emitter does not move existing world-space particles.
        ctx.world.get_mut::<Transform3D>(e).unwrap().position = vec3(0.0, 0.0, 6.0);
        // World-space particles stay at the original position.
        assert_eq!(draw(&mut ctx, &mut renderer)[center], twice[center]);

        // Opaque geometry in front occludes the particles in the split pass too.
        let desc = literal!(MaterialDesc {
            color: Color::BLACK,
            ..Default::default()
        });
        let mat = ctx.gfx.create_material(desc);
        renderer.create_material(&device, &GpuMaterialDesc::new(&desc), &textures);
        let cube = MeshData::cube(1.0);
        let mesh = ctx.gfx.create_mesh(&cube, mat);
        renderer.create_mesh(&device, &cube, &[(0..cube.indices.len() as u32, mat)], false);
        ctx.world
            .spawn((Transform3D::at(vec3(0.0, 0.0, 1.0)), Model::new(mesh)));
        assert!(draw(&mut ctx, &mut renderer)[center] < twice[center] - 40);
    }
}
