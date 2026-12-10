//! Large terrain drawn offscreen. From a low camera looking along the
//! ground: tiles of different levels meet without a crack, and without
//! their skirts (the negative control) the cracks show. From above: tiles
//! show colours of their own at every level, and without them (the
//! negative control) the ground is one colour. A marker put where a ray
//! through the middle of the picture meets the ground sits on the drawn
//! ground from near and far, and one put where `f32` world coordinates
//! would have it (the negative control) does not. A terrain that took its
//! detail from the camera fading in over another (`update_for`) looks the
//! same when that camera takes over: no pop; one that took it from the
//! main camera (the negative control) changes. Skips without a GPU.
use super::gpu::GpuTexture;
use super::gpu3d::*;
use crate::prelude::*;
use crate::render::shader_code::ShaderDevice as _;
use crate::render::{Material, MaterialDesc, MeshData, Model};
use crate::terrain::{LargeTerrain, LargeTerrainDesc, TerrainRegion};
use crate::three::large_terrain::TestUpload;
use crate::three::{Frame3D, GpuMaterialDesc, Scene3D, SkinFrame, SkyLight};

const SIZE: u32 = 256;

/// An offscreen renderer with a 1x1 white texture, and a `Ctx` to fill.
struct Rig {
    device: wgpu::Device,
    layout: wgpu::BindGroupLayout,
    queue: wgpu::Queue,
    output: wgpu::Texture,
    target: wgpu::TextureView,
    textures: Vec<GpuTexture>,
    renderer: Renderer3D,
    ctx: Ctx,
}

impl Rig {
    /// `None` without a GPU.
    fn new() -> Option<Self> {
        let gpu = crate::render::render_test_support::gpu_with(|_| Ok(wgpu::DeviceDescriptor::default()))?;
        let (device, queue) = (gpu.device, gpu.queue);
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
        let textures = vec![GpuTexture {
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
        let renderer = Renderer3D::new(&device, &layout, output.format(), 0, &white, 4, true);
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(SIZE as f32, SIZE as f32));
        // No renderer of its own: this test hands the GPU work to `renderer`.
        ctx.set_headless(true);
        ctx.scene3d.sky.atmosphere = false;
        Some(Self {
            device,
            layout,
            queue,
            output,
            target,
            textures,
            renderer,
            ctx,
        })
    }

    /// A material of `desc`, on the CPU and the GPU.
    fn material(&mut self, desc: MaterialDesc) -> Material {
        let material = self.ctx.gfx.create_material(desc);
        self.material_at(material, &desc);
        material
    }

    /// The GPU half of a material the `Ctx` made.
    fn material_at(&mut self, material: Material, desc: &MaterialDesc) {
        self.renderer
            .create_material_at(&self.device, material.id, &GpuMaterialDesc::new(desc), &self.textures);
    }

    /// The GPU half of what a terrain made on the `Ctx`.
    fn upload(&mut self, made: TestUpload) {
        match made {
            TestUpload::Texture(texture, size, rgba) => {
                // The headless `Ctx` numbers textures as `textures` does,
                // past the white one, while none is freed.
                assert_eq!(texture.id as usize, self.textures.len());
                self.textures.push(self.texture(size, &rgba));
            }
            TestUpload::Material(material, desc) => self.material_at(material, &desc),
            TestUpload::Mesh(mesh, data, material) => self.renderer.create_mesh_at(
                &self.device,
                mesh.id,
                &data,
                &[(0..data.indices.len() as u32, material)],
                false,
            ),
        }
    }

    /// A `size` × `size` sRGB texture of `rgba` with its bind group.
    fn texture(&self, size: u32, rgba: &[u8]) -> GpuTexture {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: super::render_test_support::image_view_formats(&self.device),
        });
        self.queue.write_texture(
            texture.as_image_copy(),
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size * 4),
                rows_per_image: None,
            },
            texture.size(),
        );
        let view = texture.create_view(&Default::default());
        let sampler = self.device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        GpuTexture {
            bind_group: self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.layout,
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
            texture,
            nearest: false,
            mips: None,
        }
    }

    /// Updates `terrain` from `eye` until it has everything it wants,
    /// putting each mesh, image and material it makes on the GPU too.
    fn settle(&mut self, terrain: &mut LargeTerrain, eye: Vec3) {
        self.settle_freeing(terrain, eye, false);
    }

    /// [`settle`](Self::settle), letting tiles go when `frees`: for a
    /// terrain without colours, whose freed mesh slots the next meshes
    /// made on the `Ctx` (and here on the GPU) take over.
    fn settle_freeing(&mut self, terrain: &mut LargeTerrain, eye: Vec3, frees: bool) {
        self.settle_with(terrain, frees, |terrain, ctx| terrain.update_from(ctx, eye));
    }

    /// [`settle_freeing`](Self::settle_freeing) with `update` as each
    /// update.
    fn settle_with(
        &mut self,
        terrain: &mut LargeTerrain,
        frees: bool,
        mut update: impl FnMut(&mut LargeTerrain, &mut Ctx),
    ) {
        for _ in 0..60_000 {
            update(terrain, &mut self.ctx);
            let stats = terrain.stats();
            assert_eq!(
                (if frees { 0 } else { stats.frees }, stats.swaps),
                (0, 0),
                "a freed mesh would renumber the GPU's meshes"
            );
            for made in std::mem::take(&mut terrain.uploaded) {
                self.upload(made);
            }
            if terrain.is_settled() {
                return;
            }
            // Wait for the workers, at most a minute.
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the terrain didn't settle");
    }

    /// Draws the world and reads the pixels back (RGBA).
    fn draw(&mut self) -> Vec<u8> {
        let ctx = &mut self.ctx;
        let mut frame = Frame3D::default();
        frame.lod = ctx.scene3d.lod;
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
            // Sunlight only: the fog glows with nothing else.
            light: SkyLight {
                sun: Vec3::splat(ctx.scene3d.lighting.sun_intensity),
                sky: Vec3::ZERO,
                ground: Vec3::ZERO,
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
                size: (SIZE, SIZE),
            },
        );
        let buffers = self
            .renderer
            .draw(&self.device, &self.target, wgpu::Color::BLACK, &self.textures, None);
        self.queue.submit(buffers);
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(SIZE * SIZE * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.output.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(SIZE * 4),
                    rows_per_image: None,
                },
            },
            self.output.size(),
        );
        self.queue.submit([encoder.finish()]);
        readback.map_async(wgpu::MapMode::Read, .., |r| r.unwrap());
        self.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        readback.get_mapped_range(..).unwrap().to_vec()
    }
}

/// Ridges at two scales: tiles of a coarser level miss the small ones,
/// so the edges of neighbours at different levels don't line up.
/// A loose screen error, so neighbours of different levels differ a lot.
const ERROR: f32 = 12.0;

fn height(x: f32, z: f32) -> f32 {
    20.0 * (x / 37.0).sin() * (z / 29.0).cos() + 6.0 * (x / 9.1 + z / 7.3).sin()
}

/// Draws 2 km of terrain (levels down to 8 m apart) from just above the
/// highest ridge, looking level along it; returns the crack pixels (background
/// below ground in the same column), the ground pixels and the levels
/// drawn. `None` without a GPU.
fn cracks(skirts: bool) -> Option<(usize, usize, Vec<u32>)> {
    let mut rig = Rig::new()?;
    let ground = rig.material(MaterialDesc::color(Color::rgb(0.1, 0.85, 0.1)).with_roughness(1.0));
    let desc = LargeTerrainDesc::new(Vec2::ZERO, 2048.0, 6)
        .with_resolution(9)
        .with_max_screen_error(ERROR)
        .with_max_uploads(1000)
        .with_shadows(false);
    let mut terrain = LargeTerrain::new(desc, ground, |region: &TerrainRegion, out: &mut [f32]| {
        let n = region.count();
        for (k, h) in out.iter_mut().enumerate() {
            let p = region.point(k % n, k / n);
            *h = height(p.x, p.y);
        }
    });
    terrain.skirts = skirts;
    // Above the highest ridge, so the view reaches far along the ground.
    let eye = vec3(300.0, 30.0, 300.0);
    rig.settle(&mut terrain, eye);
    let mut levels: Vec<u32> = terrain.drawn_tiles().map(|t| t.level).collect();
    levels.sort_unstable();
    levels.dedup();
    let views = seams(&terrain);
    assert!(!views.is_empty(), "no tiles of different levels meet");

    let scene = &mut rig.ctx.scene3d;
    scene.lighting.shadows = false;
    scene.lighting.sun_direction = vec3(0.3, -1.0, 0.2);
    scene.sky.fog_density = 0.0;
    let (mut crack, mut solid) = (0, 0);
    for (k, &(middle, across)) in views.iter().enumerate() {
        // From each side in turn, low and close, looking across the seam:
        // where the far tile's edge is the higher, the gap faces this way.
        for side in [-1.0f32, 1.0] {
            let from = middle - across * side * 24.0;
            let ground = height(from.x, from.z).max(height(middle.x, middle.z));
            let camera = &mut rig.ctx.scene3d.camera;
            camera.position = vec3(from.x, ground + 5.0, from.z);
            camera.look_at(vec3(middle.x, height(middle.x, middle.z), middle.z) + across * side * 6.0);
            let pixels = rig.draw();
            if let Ok(dir) = std::env::var("PONKO_TEST_SHOTS") {
                let path = format!("{dir}/large_terrain_skirts_{skirts}_{k}_{side}.png");
                image::save_buffer(&path, &pixels, SIZE, SIZE, image::ExtendedColorType::Rgba8).unwrap();
            }
            let (c, g) = count_cracks(&pixels);
            crack += c;
            solid += g;
        }
    }
    Some((crack, solid, levels))
}

/// Up to 4 places where drawn tiles of different levels meet: the
/// middle of the finer tile's edge there (on the ground plane) and the
/// way across, from the finer tile into the coarser.
fn seams(terrain: &LargeTerrain) -> Vec<(Vec3, Vec3)> {
    let tiles: Vec<(u32, Vec3, f32)> = terrain.drawn_tiles().map(|t| (t.level, t.corner, t.size)).collect();
    let mut found = Vec::new();
    for &(fine_level, f, fs) in &tiles {
        for &(coarse_level, c, cs) in &tiles {
            if fine_level <= coarse_level {
                continue;
            }
            let along_z = f.z >= c.z && f.z + fs <= c.z + cs;
            let along_x = f.x >= c.x && f.x + fs <= c.x + cs;
            let half = fs * 0.5;
            let seam = if along_z && f.x + fs == c.x {
                Some((vec3(f.x + fs, 0.0, f.z + half), Vec3::X))
            } else if along_z && c.x + cs == f.x {
                Some((vec3(f.x, 0.0, f.z + half), Vec3::NEG_X))
            } else if along_x && f.z + fs == c.z {
                Some((vec3(f.x + half, 0.0, f.z + fs), Vec3::Z))
            } else if along_x && c.z + cs == f.z {
                Some((vec3(f.x + half, 0.0, f.z), Vec3::NEG_Z))
            } else {
                None
            };
            found.extend(seam);
        }
    }
    found.sort_by(|a, b| (a.0.x, a.0.z).partial_cmp(&(b.0.x, b.0.z)).unwrap());
    found.truncate(4);
    found
}

/// Pixels of background with ground just above and just below them in the
/// same column (a hole in the ground, not the sky), and the ground pixels.
fn count_cracks(pixels: &[u8]) -> (usize, usize) {
    let ground = |x: u32, y: u32| {
        let i = ((y * SIZE + x) * 4) as usize;
        let [r, g, b] = [0, 1, 2].map(|c| i32::from(pixels[i + c]));
        g > r + 30 && g > b + 30
    };
    let (mut crack, mut solid) = (0, 0);
    for x in 0..SIZE {
        for y in 0..SIZE {
            if ground(x, y) {
                solid += 1;
                continue;
            }
            let above = (y.saturating_sub(4)..y).any(|v| ground(x, v));
            let below = (y + 1..(y + 5).min(SIZE)).any(|v| ground(x, v));
            if above && below {
                crack += 1;
            }
        }
    }
    (crack, solid)
}

#[test]
fn tiles_of_different_levels_meet_without_cracks() {
    let Some((crack, solid, levels)) = cracks(true) else {
        return;
    };
    println!("with skirts: {crack} crack pixels, {solid} ground pixels, levels {levels:?}");
    assert!(levels.len() >= 3, "the view crosses several levels: {levels:?}");
    assert!(solid > 0);
    assert_eq!(crack, 0, "background shows through the ground");
    // The negative control: the same views without skirts have cracks.
    let Some((open, _, _)) = cracks(false) else { return };
    println!("without skirts: {open} crack pixels");
    assert!(open > 0, "without skirts the seams should open");
}

/// What the colour test saw from one eye: the finest level drawn, and the
/// share of the ground's pixels that are red, left and right of the
/// picture's middle, and that are blue.
#[derive(Debug)]
struct Painted {
    finest: u32,
    left_red: f32,
    left_blue: f32,
    right_red: f32,
    right_blue: f32,
}

/// Nearly flat ground 2 km wide, red west of x = 1024 and blue east of it when
/// `colors` (each tile's image is 16 pixels, whatever its level), seen
/// from straight above the line from high up (coarse tiles), then from low
/// down (finer ones). `None` without a GPU.
fn painted(colors: bool) -> Option<[Painted; 2]> {
    let mut rig = Rig::new()?;
    // Unlit, so a tile shows its colours as they are.
    let ground = rig.material(MaterialDesc::color(Color::WHITE).with_unlit(true));
    let desc = LargeTerrainDesc::new(Vec2::ZERO, 2048.0, 6)
        .with_resolution(9)
        .with_max_uploads(1000)
        .with_shadows(false);
    // Low bumps, so tiles near the eye split and far ones don't.
    let mut terrain = LargeTerrain::new(desc, ground, |region: &TerrainRegion, out: &mut [f32]| {
        let n = region.count();
        for (k, h) in out.iter_mut().enumerate() {
            let p = region.point(k % n, k / n);
            *h = 2.0 * (p.x / 13.0).sin() * (p.y / 11.0).cos();
        }
    });
    if colors {
        terrain = terrain.with_colors(16, |region: &TerrainRegion, out: &mut [u8]| {
            let n = region.count();
            for (k, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let p = region.point(k % n, k / n);
                let rgba = if p.x < 1024.0 {
                    [230, 20, 20, 255]
                } else {
                    [20, 20, 230, 255]
                };
                *pixel = rgba;
            }
        });
    }
    let scene = &mut rig.ctx.scene3d;
    scene.lighting.shadows = false;
    scene.sky.fog_density = 0.0;
    scene.camera.far = 20_000.0;
    let mut seen = Vec::new();
    // High first: going down only adds finer tiles, so none is freed.
    for (k, above) in [3000.0, 120.0].into_iter().enumerate() {
        // Looking down the line x = 1024, tipped a little towards -Z.
        let eye = vec3(1024.0, above, 1024.0 + above * 0.3);
        rig.ctx.scene3d.camera.position = eye;
        rig.ctx.scene3d.camera.look_at(vec3(1024.0, 0.0, 1024.0));
        rig.settle(&mut terrain, eye);
        let pixels = rig.draw();
        if let Ok(dir) = std::env::var("PONKO_TEST_SHOTS") {
            let path = format!("{dir}/large_terrain_colors_{colors}_{k}.png");
            image::save_buffer(&path, &pixels, SIZE, SIZE, image::ExtendedColorType::Rgba8).unwrap();
        }
        let share = |columns: std::ops::Range<u32>, pick: fn([i32; 3]) -> bool| {
            let (mut hits, mut all) = (0, 0);
            for y in 0..SIZE {
                for x in columns.clone() {
                    let i = ((y * SIZE + x) * 4) as usize;
                    let rgb = [0, 1, 2].map(|c| i32::from(pixels[i + c]));
                    // The background is black.
                    if rgb.iter().sum::<i32>() < 30 {
                        continue;
                    }
                    all += 1;
                    hits += i32::from(pick(rgb));
                }
            }
            hits as f32 / all.max(1) as f32
        };
        let red = |[r, g, b]: [i32; 3]| r > g + 80 && r > b + 80;
        let blue = |[r, g, b]: [i32; 3]| b > r + 80 && b > g + 80;
        // Clear of the line in the middle, where the colours blend.
        let (left, right) = (0..SIZE / 2 - 16, SIZE / 2 + 16..SIZE);
        seen.push(Painted {
            finest: terrain.stats().finest_level,
            left_red: share(left.clone(), red),
            left_blue: share(left, blue),
            right_red: share(right.clone(), red),
            right_blue: share(right, blue),
        });
    }
    let [high, low] = <[Painted; 2]>::try_from(seen).ok()?;
    Some([high, low])
}

#[test]
fn tiles_show_their_own_colours_at_every_level() {
    let Some([high, low]) = painted(true) else {
        return;
    };
    println!("with colours: high {high:?}, low {low:?}");
    assert!(low.finest > high.finest, "the levels change: {high:?} then {low:?}");
    for seen in [&high, &low] {
        assert!(
            seen.left_red > 0.95 && seen.left_blue < 0.01,
            "red to the west: {seen:?}"
        );
        assert!(
            seen.right_blue > 0.95 && seen.right_red < 0.01,
            "blue to the east: {seen:?}"
        );
    }
    // The negative control: without colours, the ground is the material's white.
    let Some([plain_high, plain_low]) = painted(false) else {
        return;
    };
    println!("without colours: high {plain_high:?}, low {plain_low:?}");
    for seen in [&plain_high, &plain_low] {
        assert!(
            seen.left_red + seen.left_blue + seen.right_red + seen.right_blue == 0.0,
            "one colour without them: {seen:?}"
        );
    }
}

/// What the marker test saw from one distance: the red pixels of a marker
/// at the picked point and their middle, and those of the same marker a
/// little further along the ray (behind the ground, if the point is on it).
#[derive(Debug)]
#[allow(dead_code)] // printed
struct Marked {
    distance: f32,
    level: u32,
    on: usize,
    middle: Vec2,
    behind: usize,
    /// The marker where `f32` world coordinates put it: its red pixels' middle.
    rounded: Option<Vec2>,
}

/// The red pixels of `pixels` and where their middle is.
fn red_pixels(pixels: &[u8]) -> (usize, Vec2) {
    let (mut count, mut sum) = (0, Vec2::ZERO);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let i = ((y * SIZE + x) * 4) as usize;
            let [r, g, b] = [0, 1, 2].map(|c| i32::from(pixels[i + c]));
            if r > g + 80 && r > b + 80 {
                count += 1;
                sum += vec2(x as f32 + 0.5, y as f32 + 0.5);
            }
        }
    }
    (count, sum / count.max(1) as f32)
}

/// Ridged ground 2 km wide placed 30,000 km out (where `f32` keeps only
/// every other metre) and drawn near the origin by the terrain's offset,
/// seen along one line of sight from 6 m to 3 km from the ground. At each
/// distance a ray through the middle of the picture is cast, and a red
/// marker 6 pixels across is drawn where it meets the ground: on the
/// point, then 4 radii (12 pixels' width) further along the ray. `None` without a GPU.
fn marked() -> Option<Vec<Marked>> {
    let mut rig = Rig::new()?;
    let ground = rig.material(MaterialDesc::color(Color::rgb(0.1, 0.85, 0.1)).with_roughness(1.0));
    let red = rig.material(MaterialDesc::color(Color::rgb(1.0, 0.0, 0.0)).with_unlit(true));
    let far = 30_000_000.0f32;
    let desc = LargeTerrainDesc::new(vec2(far, far), 2048.0, 6)
        .with_resolution(9)
        .with_max_uploads(1000)
        .with_shadows(false);
    let mut terrain = LargeTerrain::new(desc, ground, move |region: &TerrainRegion, out: &mut [f32]| {
        let (corner, spacing) = region.exact();
        let n = region.count();
        for (k, h) in out.iter_mut().enumerate() {
            let x = corner[0] + (k % n) as f64 * spacing - f64::from(far);
            let z = corner[1] + (k / n) as f64 * spacing - f64::from(far);
            *h = height(x as f32, z as f32);
        }
    });
    // The terrain's middle drawn at the origin.
    let offset = vec3(far + 1024.0, 0.0, far + 1024.0);
    terrain.set_offset(&mut rig.ctx, offset);
    let sphere = MeshData::sphere(1.0, 24);
    let marker_mesh = rig.ctx.gfx.create_mesh(&sphere, red);
    rig.renderer.create_mesh_at(
        &rig.device,
        marker_mesh.id,
        &sphere,
        &[(0..sphere.indices.len() as u32, red)],
        false,
    );
    let scene = &mut rig.ctx.scene3d;
    scene.lighting.shadows = false;
    scene.lighting.sun_direction = vec3(0.3, -1.0, 0.2);
    scene.sky.fog_density = 0.0;
    scene.camera.far = 20_000.0;
    let target = vec3(37.3, height(1061.3, 1005.9), -18.1);
    let along = vec3(0.45, -0.6, 0.35).normalize();
    let mut seen = Vec::new();
    // Far first: coming closer mostly adds finer tiles.
    for distance in [3000.0f32, 600.0, 60.0, 6.0] {
        let eye = target - along * distance;
        let camera = &mut rig.ctx.scene3d.camera;
        camera.position = eye;
        camera.look_at(target);
        rig.settle_freeing(&mut terrain, eye, true);
        let (from, dir) = rig.ctx.scene3d.camera.screen_ray(vec2(SIZE as f32, SIZE as f32) * 0.5);
        let hit = terrain
            .cast_ray(from, dir, f32::INFINITY)
            .expect("the ray meets the ground");
        // 6 pixels across at that distance.
        let pixel = 2.0 * hit.distance * (rig.ctx.scene3d.camera.fov_y * 0.5).tan() / SIZE as f32;
        let radius = 3.0 * pixel;
        let draw_at = |rig: &mut Rig, at: Vec3| {
            let marker = rig.ctx.world.spawn((
                crate::d3::Transform {
                    position: at,
                    scale: Vec3::splat(radius),
                    ..Default::default()
                },
                Model::new(marker_mesh),
                crate::render::ShadowMesh(None),
            ));
            let pixels = rig.draw();
            rig.ctx.world.despawn(marker);
            pixels
        };
        let pixels = draw_at(&mut rig, hit.point);
        if let Ok(dir) = std::env::var("PONKO_TEST_SHOTS") {
            let path = format!("{dir}/large_terrain_marker_{distance}.png");
            image::save_buffer(&path, &pixels, SIZE, SIZE, image::ExtendedColorType::Rgba8).unwrap();
        }
        let (on, middle) = red_pixels(&pixels);
        let (behind, _) = red_pixels(&draw_at(&mut rig, hit.point + dir * radius * 4.0));
        // Where it would be had the world position been kept in f32.
        let rounded_point = hit.world.as_vec3() - offset;
        let rounded = (rounded_point - hit.point).length() > pixel * 4.0;
        let rounded = rounded.then(|| red_pixels(&draw_at(&mut rig, rounded_point)).1);
        seen.push(Marked {
            distance,
            level: hit.level,
            on,
            middle,
            behind,
            rounded,
        });
    }
    Some(seen)
}

#[test]
fn a_marker_at_a_picked_point_sits_on_the_drawn_ground_from_near_and_far() {
    let Some(seen) = marked() else {
        return;
    };
    let centre = Vec2::splat(SIZE as f32 * 0.5);
    for m in &seen {
        println!("{m:?}");
        // Not buried: the marker shows, round the middle of the picture.
        assert!(m.on > 2, "the marker is hidden: {m:?}");
        assert!((m.middle - centre).length() < 2.0, "the marker is off the ray: {m:?}");
        // Not floating: a little further along the ray it is behind the ground.
        assert_eq!(m.behind, 0, "the marker floats in front of the ground: {m:?}");
    }
    assert_eq!(
        seen.last().map(|m| m.level),
        Some(5),
        "the finest level answers near the ground"
    );
    // The negative control: kept in f32, 30,000 km out, the point lands
    // metres off, many pixels from the ray when seen from close by.
    let near = seen.last().unwrap();
    let rounded = near.rounded.expect("f32 rounding moves the near point by pixels");
    assert!((rounded - centre).length() > 4.0, "{near:?}");
}

/// The flat side of a hand-over: a terrain seen from `fading` (a low
/// camera looking along the ground) while the main camera is `main`, high
/// above and far off, as a globe's camera is during a fade. Returns the
/// picture `fading` draws at the end of the fade, with the detail taken
/// from `fading` (`update_for`) or, for the negative control, from the
/// main camera (`update`), then the picture once `fading` is the main
/// camera and the terrain has settled for it. `None` without a GPU.
fn handed_over(detail_from_fading: bool) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut rig = Rig::new()?;
    rig.ctx.scene3d.lighting.sun_direction = vec3(0.3, -1.0, 0.2);
    rig.ctx.scene3d.lighting.shadows = false;
    rig.ctx.scene3d.sky.fog_density = 0.0;
    let ground = rig.material(MaterialDesc::color(Color::rgb(0.9, 0.85, 0.7)));
    let desc = LargeTerrainDesc::new(vec2(-4000.0, -4000.0), 8000.0, 9)
        .with_resolution(33)
        .with_max_screen_error(2.0)
        .with_shadows(false);
    let mut terrain = LargeTerrain::new(desc, ground, |region: &TerrainRegion, out: &mut [f32]| {
        let n = region.count();
        for j in 0..n {
            for i in 0..n {
                let p = region.point(i, j);
                out[j * n + i] = 40.0 * (p.x / 300.0).sin() * (p.y / 230.0).cos() + height(p.x, p.y);
            }
        }
    });
    let mut fading = rig.ctx.scene3d.camera;
    fading.position = vec3(30.0, 140.0, 200.0);
    fading.look_at(vec3(-200.0, 0.0, -400.0));
    fading.far = 20_000.0;
    let mut main = rig.ctx.scene3d.camera;
    main.position = vec3(30_000.0, 60_000.0, 0.0);
    main.look_at(Vec3::ZERO);
    main.far = 200_000.0;
    rig.ctx.scene3d.camera = main;
    if detail_from_fading {
        rig.settle_with(&mut terrain, false, |terrain, ctx| terrain.update_for(ctx, &fading));
    } else {
        rig.settle_with(&mut terrain, false, |terrain, ctx| terrain.update(ctx));
    }
    // The last frame of the fade, drawn by the fading camera (in a game,
    // into a target shown over the main camera's picture).
    rig.ctx.scene3d.camera = fading;
    let before = rig.draw();
    // It takes over: the terrain follows the main camera, now `fading`.
    rig.settle_with(&mut terrain, true, |terrain, ctx| terrain.update(ctx));
    let after = rig.draw();
    Some((before, after))
}

/// How many pixels differ by more than a few steps in any channel.
fn changed_pixels(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(p, q)| p.iter().zip(q.iter()).take(3).any(|(x, y)| x.abs_diff(*y) > 6))
        .count()
}

#[test]
fn a_terrain_detailed_for_the_fading_camera_does_not_pop_when_it_takes_over() {
    let Some((before, after)) = handed_over(true) else {
        return;
    };
    let ground = before
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] > 10 || p[1] > 10)
        .count();
    assert!(
        ground > (SIZE * SIZE / 3) as usize,
        "the ground fills the picture: {ground}"
    );
    let popped = changed_pixels(&before, &after);
    assert_eq!(popped, 0, "nothing changes when the fading camera takes over");
    // Negative control: detail chosen for the far main camera is coarse,
    // and the picture changes as the fine tiles come in.
    let (coarse, fine) = handed_over(false).expect("a GPU, as above");
    let popped = changed_pixels(&coarse, &fine);
    assert!(
        popped > (SIZE * SIZE / 20) as usize,
        "detail from the main camera pops at the hand-over: {popped} pixels"
    );
}
