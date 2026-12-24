//! Headless GPU regression tests for contact AO and post AA.
use super::gpu::GpuTexture;
use super::gpu3d::*;
#[allow(unused_imports)]
use crate::d3::Transform as Transform3D;
use crate::prelude::*;
use crate::render::shader_code::ShaderDevice as _;
#[allow(unused_imports)]
use crate::render::{AmbientOcclusion, AntiAliasing, GpuFeature, MaterialDesc, MeshData, Model};
use crate::three::{Frame3D, GpuMaterialDesc, Scene3D, SkinFrame, SkyLight};

const SIZE: u32 = 64;

#[test]
fn gtao_darkens_contact_more_than_open_ground_and_aa_smooths_edges() {
    render(false, false);
}
#[test]
fn downlevel_devices_skip_ao_and_keep_post_aa() {
    render(true, false);
}
#[test]
#[ignore = "offscreen 1080p GPU timestamps; run in release with --ignored --nocapture"]
fn ao_gpu_timings_1080p() {
    render(false, true);
}
/// White matte ground (a square plane `extent` metres wide at `origin`),
/// and optionally a 4 cm box on it, lit only by the sky, drawn into a
/// square of `side` pixels: what the open-ground GTAO tests look at.
struct Ground {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer3D,
    textures: [GpuTexture; 1],
    output: wgpu::Texture,
    target: wgpu::TextureView,
    ctx: Ctx,
    side: u32,
}

impl Ground {
    /// `None` without a GPU or without ambient occlusion.
    fn new(side: u32, origin: Vec3, extent: f32, cube_at: Option<Vec3>) -> Option<Self> {
        let gpu = crate::render::render_test_support::gpu_with(|_| Ok(wgpu::DeviceDescriptor::default()))?;
        let (device, queue) = (gpu.device, gpu.queue);
        if !crate::render::render_test_support::needs(&device, crate::render::GpuFeature::AmbientOcclusion) {
            return None;
        }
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
        let one_texel = wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        };
        let white = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: one_texel,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
        });
        queue.write_texture(
            white.as_image_copy(),
            &[255; 4],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: None,
            },
            one_texel,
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
                width: side,
                height: side,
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
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(side as f32, side as f32));
        let matte = literal!(MaterialDesc {
            color: Color::WHITE,
            roughness: 1.0,
            ..Default::default()
        });
        let material = ctx.gfx.create_material(matte);
        let ground = MeshData::plane(extent);
        let cube = MeshData::cube(0.04);
        let ground_mesh = ctx.gfx.create_mesh(&ground, material);
        let cube_mesh = ctx.gfx.create_mesh(&cube, material);
        ctx.world.spawn((Transform3D::at(origin), Model::new(ground_mesh)));
        if let Some(at) = cube_at {
            ctx.world.spawn((Transform3D::at(at), Model::new(cube_mesh)));
        }
        ctx.scene3d.lighting.shadows = false;
        ctx.scene3d.lighting.sun_intensity = 0.0;
        ctx.scene3d.sky.atmosphere = false;
        ctx.scene3d.post.bloom = 0.0;
        let mut renderer = Renderer3D::new(&device, &layout, output.format(), 0, &white, 1, true);
        renderer.create_material(&device, &GpuMaterialDesc::new(&matte), &textures);
        renderer.create_mesh(&device, &ground, &[(0..ground.indices.len() as u32, material)], true);
        renderer.create_mesh(&device, &cube, &[(0..cube.indices.len() as u32, material)], true);
        Some(Self {
            device,
            queue,
            renderer,
            textures,
            output,
            target,
            ctx,
            side,
        })
    }

    /// One frame, as RGBA bytes.
    fn draw(&mut self) -> Vec<u8> {
        let ctx = &mut self.ctx;
        let mut frame = Frame3D::default();
        frame.collect(
            &mut ctx.world,
            &ctx.gfx.assets3d,
            &SkinFrame::default(),
            &ctx.scene3d.camera,
            &ctx.scene3d.lighting,
        );
        let scene = Scene3D {
            frame: &frame,
            lighting: &ctx.scene3d.lighting,
            sky: &ctx.scene3d.sky,
            light: SkyLight {
                sun: Vec3::ZERO,
                sky: Vec3::ONE,
                ground: Vec3::ONE,
            },
            camera: ctx.scene3d.camera.position,
            post: &ctx.scene3d.post,
            time: (0.0, 1.0 / 60.0),
            occlusion: false,
        };
        self.renderer.prepare(
            &self.device,
            &self.queue,
            &Prepare3D {
                scene: &scene,
                lut: None,
                size: (self.side, self.side),
            },
        );
        self.queue.submit(
            self.renderer
                .draw(&self.device, &self.target, wgpu::Color::BLACK, &self.textures, None),
        );
        crate::render::render_test_support::read_texture(&self.device, &self.queue, &self.output)
    }

    /// The pixel `p` is drawn at.
    fn pixel(&self, p: Vec3) -> (u32, u32) {
        let ndc = self.ctx.scene3d.camera.view_proj().project_point3(p);
        (
            ((ndc.x * 0.5 + 0.5) * self.side as f32) as u32,
            ((0.5 - ndc.y * 0.5) * self.side as f32) as u32,
        )
    }

    /// The sum of the three channels of pixel (`x`, `y`) of `pixels`.
    fn luma(&self, pixels: &[u8], (x, y): (u32, u32)) -> i32 {
        let i = ((y * self.side + x) * 4) as usize;
        i32::from(pixels[i]) + i32::from(pixels[i + 1]) + i32::from(pixels[i + 2])
    }
}

/// The radius and strength of a typical game's setting.
const GAME_AO: AmbientOcclusion = AmbientOcclusion {
    enabled: true,
    radius: 0.16,
    intensity: 1.0,
    slices: 4,
    steps: 8,
};

/// Open ground right next to the camera at full resolution, where
/// neighbouring pixels lie about a millimetre apart, ten kilometres from the
/// origin: GTAO reads it as open. The normal rebuilt from the depth
/// once fell back to facing the camera there (the cross product of two
/// millimetre steps was under the floor meant for degenerate ones), and
/// world-space positions so far out kept too little precision for steps that
/// short (here a speckle of up to 15 levels); both darkened surfaces within
/// some metres of the camera. A box on the same ground still darkens its
/// contact (the negative control).
#[test]
fn gtao_reads_open_ground_next_to_the_camera_as_open_far_from_the_origin() {
    const NEAR: u32 = 256;
    // The camera 25 cm up looking down at 45 degrees: about 1.5 mm between
    // pixels.
    let far = vec3(10_000.0, 600.0, -10_000.0);
    let box_at = far + vec3(0.06, 0.02, -0.25);
    let Some(mut ground) = Ground::new(NEAR, far, 4.0, Some(box_at)) else {
        return;
    };
    ground.ctx.scene3d.camera.position = far + vec3(0.0, 0.25, 0.0);
    ground.ctx.scene3d.camera.look_at(far + vec3(0.0, 0.0, -0.25));
    ground.ctx.scene3d.post.ambient_occlusion.enabled = false;
    let baseline = ground.draw();
    ground.ctx.scene3d.post.ambient_occlusion = GAME_AO;
    for half in [false, true] {
        ground.ctx.scene3d.post.ao_half_resolution = half;
        let occluded = ground.draw();
        // Open ground: the left third of the view, away from the box.
        let (mut worst, mut sum, mut count) = (0, 0, 0);
        for y in NEAR / 4..NEAR * 3 / 4 {
            for x in NEAR / 16..NEAR / 3 {
                let loss = ground.luma(&baseline, (x, y)) - ground.luma(&occluded, (x, y));
                worst = worst.max(loss);
                sum += loss;
                count += 1;
            }
        }
        let mean = sum as f32 / count as f32;
        // Against the box's side, on the ground in front of it.
        let contact = ground.pixel(box_at + vec3(-0.03, -0.019, 0.0));
        let contact_loss = ground.luma(&baseline, contact) - ground.luma(&occluded, contact);
        eprintln!("half {half}: open ground loss mean {mean:.2}, worst {worst}; contact loss {contact_loss}");
        assert!(
            mean < 1.0 && worst <= 4,
            "half {half}: open ground darkened: mean {mean:.2}, worst {worst}"
        );
        assert!(
            contact_loss > 15,
            "half {half}: the box's contact darkens: {contact_loss}"
        );
    }
}

/// Flat open ground filling the screen reads as open on the screen's
/// first and last rows and columns as in the middle, at full and half
/// resolution, seen from close by (millimetres between pixels), from
/// further up, and face on (as a wall would be). On the edge one
/// neighbour of each pixel lies off the screen: its clamped step was empty,
/// the normal fell back to facing the camera and the edge pixels read as
/// occluded (a band two pixels wide). The negative control: a box at the
/// left edge darkens the edge where it stands.
#[test]
fn gtao_reads_open_ground_at_the_screen_edges_as_in_the_middle() {
    const SIDE: u32 = 128;
    const BORDER: u32 = 2;
    // Where the camera is (up from the ground's centre) and what it looks
    // at, both relative to the ground's centre.
    let poses = [
        ("25 cm up, 45 degrees down", vec3(0.0, 0.25, 0.0), vec3(0.0, 0.0, -0.25)),
        ("2 m up, 50 degrees down", vec3(0.0, 2.0, 0.0), vec3(0.0, 0.0, -1.68)),
        ("1 m up, face on", vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, -0.001)),
    ];
    let origin = vec3(0.0, 0.0, 0.0);
    let Some(mut ground) = Ground::new(SIDE, origin, 40.0, None) else {
        return;
    };
    let edge = |x: u32, y: u32| x < BORDER || y < BORDER || x >= SIDE - BORDER || y >= SIDE - BORDER;
    for (name, eye, at) in poses {
        ground.ctx.scene3d.camera.position = origin + eye;
        ground.ctx.scene3d.camera.look_at(origin + at);
        ground.ctx.scene3d.post.ambient_occlusion.enabled = false;
        let baseline = ground.draw();
        ground.ctx.scene3d.post.ambient_occlusion = GAME_AO;
        for half in [false, true] {
            ground.ctx.scene3d.post.ao_half_resolution = half;
            let occluded = ground.draw();
            // (worst, sum, count) on the edge and inside.
            let mut stats = [(0, 0, 0); 2];
            for y in 0..SIDE {
                for x in 0..SIDE {
                    let loss = ground.luma(&baseline, (x, y)) - ground.luma(&occluded, (x, y));
                    let s = &mut stats[usize::from(edge(x, y))];
                    s.0 = s.0.max(loss);
                    s.1 += loss;
                    s.2 += 1;
                }
            }
            let [
                (inner_worst, inner_sum, inner_count),
                (edge_worst, edge_sum, edge_count),
            ] = stats;
            let (inner_mean, edge_mean) = (
                inner_sum as f32 / inner_count as f32,
                edge_sum as f32 / edge_count as f32,
            );
            eprintln!(
                "{name}, half {half}: loss inside mean {inner_mean:.2}, worst {inner_worst}; on the edge mean \
                 {edge_mean:.2}, worst {edge_worst}"
            );
            // GTAO's own estimate on a plane is not quite zero (its
            // samples sit on whole pixels, a little off each slice), and
            // the edge must read as the middle does.
            assert!(
                inner_mean < 3.0 && inner_worst <= 9,
                "{name}, half {half}: open ground darkened inside: mean {inner_mean:.2}, worst {inner_worst}"
            );
            assert!(
                edge_mean <= inner_mean + 1.0 && edge_worst <= inner_worst + 3,
                "{name}, half {half}: the edge reads otherwise than the middle: mean {edge_mean:.2}, worst \
                 {edge_worst} (inside {inner_mean:.2}, {inner_worst})"
            );
        }
    }
    // Negative control: a box standing on the left edge of the close view
    // darkens the edge pixels at its foot.
    let box_at = origin + vec3(-0.19, 0.02, -0.25);
    let Some(mut control) = Ground::new(SIDE, origin, 40.0, Some(box_at)) else {
        return;
    };
    control.ctx.scene3d.camera.position = origin + poses[0].1;
    control.ctx.scene3d.camera.look_at(origin + poses[0].2);
    let baseline = control.draw();
    control.ctx.scene3d.post.ambient_occlusion = GAME_AO;
    let occluded = control.draw();
    let edge_loss = (0..SIDE)
        .flat_map(|y| (0..BORDER).map(move |x| (x, y)))
        .map(|p| control.luma(&baseline, p) - control.luma(&occluded, p))
        .max()
        .unwrap_or(0);
    eprintln!("a box at the left edge: worst loss on the left edge {edge_loss}");
    assert!(edge_loss > 4, "a box at the edge darkens the edge: {edge_loss}");
}

/// Temporal AO through a world origin shift: the frame after
/// `origin::shift` (with the renderer's part) is the frame the unshifted
/// scene draws, because the pass's last camera moves with the world and its
/// accumulated history stays valid. The negative control: a shift the
/// renderer missed drops the history, and that frame differs.
#[test]
fn temporal_gtao_carries_on_through_an_origin_shift() {
    const SIDE: u32 = 128;
    let box_at = vec3(0.06, 0.02, -0.25);
    let scene = || {
        let mut ground = Ground::new(SIDE, Vec3::ZERO, 4.0, Some(box_at))?;
        ground.ctx.scene3d.camera.position = vec3(0.0, 0.25, 0.0);
        ground.ctx.scene3d.camera.look_at(vec3(0.0, 0.0, -0.25));
        // The cheapest temporal setting: each frame alone is noisy, so
        // the accumulated history shows.
        ground.ctx.scene3d.post.ambient_occlusion = AmbientOcclusion {
            slices: 2,
            steps: 4,
            ..GAME_AO
        };
        ground.ctx.scene3d.post.ao_half_resolution = true;
        ground.ctx.scene3d.post.ao_temporal = true;
        Some(ground)
    };
    // A whole step that keeps the scene's precision (64 m out, f32 steps
    // are micrometres; the AO here looks at millimetres).
    let delta = vec3(64.0, 0.0, -32.0);
    let mut worst = [0; 2];
    for (told, worst) in [true, false].into_iter().zip(&mut worst) {
        let (Some(mut still), Some(mut moved)) = (scene(), scene()) else {
            return;
        };
        for _ in 0..6 {
            still.draw();
            moved.draw();
        }
        crate::origin::shift(&mut moved.ctx, delta);
        if told {
            moved.renderer.shift_origin(
                &moved.device,
                &moved.queue,
                delta,
                &moved.ctx.gfx.assets3d.instance_batches,
            );
        }
        let (expected, after) = (still.draw(), moved.draw());
        *worst = (0..SIDE)
            .flat_map(|y| (0..SIDE).map(move |x| (x, y)))
            .map(|p| (still.luma(&expected, p) - moved.luma(&after, p)).abs())
            .max()
            .unwrap_or(0);
    }
    let [shifted, missed] = worst;
    eprintln!("after the shift: worst difference {shifted}; with the renderer not told: {missed}");
    assert!(
        shifted <= 3,
        "the shift changed the occlusion: worst difference {shifted}"
    );
    assert!(
        missed > 6,
        "a shift the renderer missed drops the accumulated occlusion, and the comparison sees it: {missed}"
    );
}

fn render(downlevel: bool, benchmark: bool) {
    let (width, height) = if benchmark { (1920, 1080) } else { (SIZE, SIZE) };
    let Some(gpu) = crate::render::render_test_support::gpu_with(|adapter| {
        let mut descriptor = wgpu::DeviceDescriptor::default();
        if benchmark {
            descriptor.required_features = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
        }
        if downlevel {
            descriptor.required_limits.max_compute_workgroups_per_dimension = 0;
            descriptor.required_limits.max_storage_textures_per_shader_stage = 0;
        }
        Ok(descriptor)
    }) else {
        return;
    };
    let (device, queue) = (gpu.device, gpu.queue);
    if !downlevel && !crate::render::render_test_support::needs(&device, crate::render::GpuFeature::AmbientOcclusion) {
        return;
    }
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
        view_formats: super::render_test_support::image_view_formats(&device),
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
            width,
            height,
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

    // A white ground, a box 3 up, and a spot light 6 up pointing down.
    let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(width as f32, height as f32));
    let matte = literal!(MaterialDesc {
        color: Color::WHITE,
        roughness: 1.0,
        ..Default::default()
    });
    let material = ctx.gfx.create_material(matte);
    let ground = MeshData::plane(20.0);
    let cube = MeshData::cube(1.0);
    let ground_mesh = ctx.gfx.create_mesh(&ground, material);
    let cube_mesh = ctx.gfx.create_mesh(&cube, material);
    ctx.world.spawn((Transform3D::default(), Model::new(ground_mesh)));
    ctx.world
        .spawn((Transform3D::at(vec3(0.0, 0.5, 0.0)), Model::new(cube_mesh)));
    ctx.scene3d.camera.position = vec3(0.0, 6.0, 6.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
    ctx.scene3d.lighting.shadows = false;
    ctx.scene3d.lighting.sun_intensity = 0.0;
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.post.bloom = 0.0;

    let mut renderer = Renderer3D::new(&device, &layout, output.format(), 0, &white, 4, true);
    renderer.create_material(&device, &GpuMaterialDesc::new(&matte), &textures);
    renderer.create_mesh(&device, &ground, &[(0..ground.indices.len() as u32, material)], true);
    renderer.create_mesh(&device, &cube, &[(0..cube.indices.len() as u32, material)], true);

    if benchmark {
        for z in -25..25 {
            for x in -25..25 {
                ctx.world.spawn((
                    Transform3D {
                        position: vec3(x as f32 * 0.35, 0.15, z as f32 * 0.35),
                        scale: Vec3::splat(0.3),
                        ..Default::default()
                    },
                    Model::new(cube_mesh),
                ));
            }
        }
    }
    let mut timer = super::timer::GpuTimer::new(&device, &queue);
    let mut draw = |ctx: &mut Ctx, clear: wgpu::Color| -> Vec<u8> {
        let mut frame = Frame3D::default();
        frame.collect(
            &mut ctx.world,
            &ctx.gfx.assets3d,
            &SkinFrame::default(),
            &ctx.scene3d.camera,
            &ctx.scene3d.lighting,
        );
        let scene = Scene3D {
            frame: &frame,
            lighting: &ctx.scene3d.lighting,
            sky: &ctx.scene3d.sky,
            light: SkyLight {
                sun: Vec3::splat(ctx.scene3d.lighting.sun_intensity),
                sky: Vec3::ONE,
                ground: Vec3::ONE,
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
                size: (width, height),
            },
        );
        if let Some(timer) = &mut timer {
            timer.collect(&device);
            timer.begin_frame();
        }
        let buffers = renderer.draw(&device, &target, clear, &textures, timer.as_ref());
        queue.submit(buffers);
        if let Some(timer) = &mut timer {
            let mut encoder = device.create_command_encoder(&Default::default());
            timer.resolve(&mut encoder);
            queue.submit([encoder.finish()]);
            timer.submitted();
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            timer.collect(&device);
        }
        if benchmark {
            if let Some(timer) = &timer {
                eprintln!(
                    "AO half={} temporal={} slices={} steps={} {:.4} ms",
                    ctx.scene3d.post.ao_half_resolution,
                    ctx.scene3d.post.ao_temporal,
                    ctx.scene3d.post.ambient_occlusion.slices,
                    ctx.scene3d.post.ambient_occlusion.steps,
                    timer
                        .last_frame
                        .iter()
                        .filter(|p| p.name.starts_with("GTAO"))
                        .map(|p| p.ms)
                        .sum::<f32>()
                );
            }
            return Vec::new();
        }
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
    if benchmark {
        for (label, half, temporal, slices, steps) in [
            ("full 4x8", false, false, 4, 8),
            ("half 4x8", true, false, 4, 8),
            ("half temporal 2x4", true, true, 2, 4),
        ] {
            ctx.scene3d.post.ambient_occlusion.enabled = true;
            ctx.scene3d.post.ambient_occlusion.slices = slices;
            ctx.scene3d.post.ambient_occlusion.steps = steps;
            ctx.scene3d.post.ao_half_resolution = half;
            ctx.scene3d.post.ao_temporal = temporal;
            for _ in 0..80 {
                draw(&mut ctx, wgpu::Color::BLACK);
            }
            eprintln!("mode completed: {label}");
        }
        return;
    }
    // Where a ground point lands on screen, and how bright it is there.
    let view_proj = ctx.scene3d.camera.view_proj();
    let brightness = |pixels: &[u8], p: Vec3| -> u32 {
        let ndc = view_proj.project_point3(p);
        let x = ((ndc.x * 0.5 + 0.5) * SIZE as f32) as u32;
        let y = ((0.5 - ndc.y * 0.5) * SIZE as f32) as u32;
        let i = ((y * SIZE + x) * 4) as usize;
        u32::from(pixels[i]) + u32::from(pixels[i + 1]) + u32::from(pixels[i + 2])
    };

    let (under, open) = (vec3(0.0, 0.0, 0.7), vec3(0.0, 0.0, 2.5));
    let baseline = draw(&mut ctx, wgpu::Color::BLACK);
    ctx.scene3d.post.ambient_occlusion = AmbientOcclusion {
        enabled: true,
        radius: 2.0,
        intensity: 2.0,
        slices: 6,
        steps: 12,
    };
    let occluded = draw(&mut ctx, wgpu::Color::BLACK);
    let contact_loss = brightness(&baseline, under) as i32 - brightness(&occluded, under) as i32;
    let open_loss = brightness(&baseline, open) as i32 - brightness(&occluded, open) as i32;
    eprintln!("AO contact loss {contact_loss}, open loss {open_loss} (summed RGB bytes)");
    if downlevel {
        assert_eq!(baseline, occluded, "unsupported AO preserves lighting");
    } else {
        assert!(contact_loss > 15, "contact AO darkens: {contact_loss}");
        assert!(
            contact_loss > open_loss + 10,
            "contact {contact_loss}, open {open_loss}"
        );
    }
    if !downlevel {
        ctx.scene3d.post.ao_half_resolution = true;
        let half = draw(&mut ctx, wgpu::Color::BLACK);
        let half_loss = brightness(&baseline, under) as i32 - brightness(&half, under) as i32;
        eprintln!("half loss {half_loss}, full loss {contact_loss}");
        assert!(half_loss > 15 && (half_loss - contact_loss).abs() < 30);
        ctx.scene3d.post.ao_temporal = true;
        for _ in 0..8 {
            let _ = draw(&mut ctx, wgpu::Color::BLACK);
        }
        let temporal = draw(&mut ctx, wgpu::Color::BLACK);
        assert!((brightness(&temporal, under) as i32 - brightness(&half, under) as i32).abs() < 40);
        // A camera cut exposes the sky: history cannot darken sky pixels.
        ctx.scene3d.camera.look_at(vec3(0.0, 30.0, 0.0));
        let sky_ao = draw(&mut ctx, wgpu::Color::BLACK);
        ctx.scene3d.post.ambient_occlusion.enabled = false;
        let sky_clear = draw(&mut ctx, wgpu::Color::BLACK);
        assert_eq!(sky_ao, sky_clear, "sky has no AO halo after a camera cut");
        ctx.scene3d.camera.look_at(Vec3::ZERO);
        ctx.scene3d.post.ao_half_resolution = false;
        ctx.scene3d.post.ao_temporal = false;
    }
    ctx.scene3d.post.ambient_occlusion.enabled = false;
    ctx.scene3d.lighting.ambient_intensity = 0.0;
    ctx.scene3d.lighting.sun_intensity = 3.0;
    let direct = draw(&mut ctx, wgpu::Color::BLACK);
    ctx.scene3d.post.ambient_occlusion.enabled = true;
    let direct_ao = draw(&mut ctx, wgpu::Color::BLACK);
    assert_eq!(direct, direct_ao, "AO leaves direct sunlight unchanged");
    ctx.scene3d.post.ambient_occlusion.enabled = false;
    ctx.scene3d.lighting.ambient_intensity = 1.0;
    ctx.scene3d.lighting.sun_intensity = 0.0;
    // A white emissive, rotated thin box against black supplies a diagonal edge.
    ctx.world.clear();
    ctx.world.spawn((
        Transform3D {
            rotation: Quat::from_rotation_z(0.37),
            scale: vec3(3.0, 0.05, 0.05),
            ..Default::default()
        },
        Model::new(cube_mesh),
    ));
    ctx.scene3d.camera.position = vec3(0.0, 0.0, 5.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
    let count = |px: &[u8]| px.as_chunks::<4>().0.iter().filter(|p| p[0] > 10 && p[0] < 200).count();
    if !downlevel {
        let silhouette = draw(&mut ctx, wgpu::Color::WHITE);
        ctx.scene3d.post.ambient_occlusion.enabled = true;
        ctx.scene3d.post.ao_half_resolution = true;
        ctx.scene3d.post.ao_temporal = true;
        let silhouette_ao = draw(&mut ctx, wgpu::Color::WHITE);
        for (clear, ao) in silhouette
            .as_chunks::<4>()
            .0
            .iter()
            .zip(silhouette_ao.as_chunks::<4>().0)
        {
            if clear[..3] == [255; 3] {
                assert_eq!(&ao[..3], &[255; 3], "sky silhouette halo");
            }
        }
        ctx.scene3d.post.ambient_occlusion.enabled = false;
    }
    let no_aa = draw(&mut ctx, wgpu::Color::BLACK);
    for mode in [AntiAliasing::Fxaa, AntiAliasing::Smaa] {
        ctx.scene3d.post.anti_aliasing = mode;
        let aa = draw(&mut ctx, wgpu::Color::BLACK);
        eprintln!("{mode:?}: {} intermediate pixels vs {}", count(&aa), count(&no_aa));
        assert!(
            count(&aa) > count(&no_aa),
            "{mode:?}: {} intermediate pixels vs {}",
            count(&aa),
            count(&no_aa)
        );
    }
}
