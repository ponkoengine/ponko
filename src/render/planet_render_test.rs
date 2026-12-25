//! Planets drawn offscreen. From orbit: the sphere's silhouette is a
//! circle to within a pixel and the terminator runs down its middle with
//! the sun to one side, while a planet of one coarse level (the negative
//! control) has a cube's corners. Low over rough ground, looking along it:
//! patches of different levels meet without a crack, and without their
//! skirts (the negative control) the cracks show. Through the hand-over: a
//! marked place lands on the same pixel on the globe and on the flat map,
//! and a flat camera moved over without the projection's turn (the
//! negative control) misses it. A refreshed region shows its new colours
//! while every pixel outside it stays as it was, the old patches drawing
//! until the new ones swap in; without the refresh (the negative control)
//! the new colours never show. A planet with shadows on shades its ground
//! behind a ridge with a low sun, and without them (the negative control)
//! the ground there is lit like the other side. Skips without a GPU.
use super::gpu::GpuTexture;
use super::gpu3d::*;
use crate::math::DVec3;
use crate::planet::{GlobeCamera, Handover, LatLon, MapProjection, PatchSamples, Planet, PlanetDesc, PlanetPatch};
use crate::prelude::*;
use crate::render::{Material, MaterialDesc, MeshData};
use crate::three::{Frame3D, GpuMaterialDesc, Scene3D, SkinFrame, SkyLight};

const SIZE: u32 = 256;

/// An offscreen renderer with a 1x1 white texture, and a `Ctx` to fill.
struct Rig {
    device: wgpu::Device,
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
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
        ctx.scene3d.sky.fog_density = 0.0;
        ctx.scene3d.lighting.shadows = false;
        Some(Self {
            device,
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
        self.renderer
            .create_material_at(&self.device, material.id, &GpuMaterialDesc::new(&desc), &self.textures);
        material
    }

    /// A model of `data` in `material`, on the CPU and the GPU.
    fn model(&mut self, data: &MeshData, material: Material, at: Vec3) {
        let mesh = self.ctx.gfx.create_mesh(data, material);
        self.renderer.create_mesh_at(
            &self.device,
            mesh.id,
            data,
            &[(0..data.indices.len() as u32, material)],
            false,
        );
        self.ctx.world.spawn((
            crate::d3::Transform::at(at),
            Model::new(mesh),
            crate::render::ShadowMesh(None),
        ));
    }

    /// Updates `planet` until it has everything it wants, putting each
    /// mesh it makes on the GPU too.
    fn settle(&mut self, planet: &mut Planet) {
        for _ in 0..60_000 {
            planet.update(&mut self.ctx);
            assert_eq!(planet.stats().frees, 0, "a freed mesh would renumber the GPU's meshes");
            for (mesh, data, material) in std::mem::take(&mut planet.uploaded) {
                self.renderer.create_mesh_at(
                    &self.device,
                    mesh.id,
                    &data,
                    &[(0..data.indices.len() as u32, material)],
                    false,
                );
            }
            if planet.is_settled() {
                return;
            }
            // Wait for the workers, at most a minute.
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the planet didn't settle");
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
            // Sunlight only: the night side is black.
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

fn save(name: &str, pixels: &[u8]) {
    if let Ok(dir) = std::env::var("PONKO_TEST_SHOTS") {
        let path = format!("{dir}/planet_{name}.png");
        image::save_buffer(&path, pixels, SIZE, SIZE, image::ExtendedColorType::Rgba8).unwrap();
    }
}

fn rgb(pixels: &[u8], x: u32, y: u32) -> [i32; 3] {
    let i = ((y * SIZE + x) * 4) as usize;
    [0, 1, 2].map(|c| i32::from(pixels[i + c]))
}

// ---- Silhouette and terminator ----------------------------------------------

const ORBIT_RADIUS: f64 = 1_000_000.0;

/// What the orbit view saw: how far the silhouette's edge strays from a
/// circle (pixels, the worst of 64 directions), and the brightness of the
/// disc's left and right thirds.
#[derive(Debug)]
struct Orbit {
    roundness: f32,
    left: f32,
    right: f32,
    /// Where along the middle row the lit side starts.
    terminator: u32,
}

/// A smooth white planet seen from 3 radii away, lit from +X (the right
/// of the picture). `levels`: 1 for the negative control's coarse cube.
fn orbit(levels: u32, resolution: u32) -> Option<Orbit> {
    let mut rig = Rig::new()?;
    let white = rig.material(MaterialDesc::color(Color::WHITE).with_roughness(1.0));
    let desc = PlanetDesc::new(ORBIT_RADIUS)
        .with_resolution(resolution)
        .with_levels(levels)
        .with_max_uploads(1000)
        .with_max_loading(32)
        .with_max_screen_error(0.5);
    let mut planet = Planet::new(desc, white, |_: &PlanetPatch, _: &mut PatchSamples| {});
    // Looking at the planet from +Z (latitude 0, longitude -90), north up:
    // east (+X) is to the right.
    let distance = ORBIT_RADIUS * 3.0;
    let mut camera = GlobeCamera::new(LatLon::new(0.0, -90.0), distance - ORBIT_RADIUS);
    camera.update(&mut rig.ctx.scene3d.camera, &desc, rig.ctx.gfx.world_origin(), 0.0);
    rig.ctx.scene3d.lighting.sun_direction = Vec3::NEG_X;
    rig.settle(&mut planet);
    let pixels = rig.draw();
    save(&format!("orbit_{levels}"), &pixels);
    let lit = |x: u32, y: u32| rgb(&pixels, x, y).iter().sum::<i32>() > 6;
    // The disc's expected radius in pixels.
    let fov = f64::from(rig.ctx.scene3d.camera.fov_y);
    let angle = (ORBIT_RADIUS / distance).asin();
    let expected = (angle.tan() / (fov * 0.5).tan() * f64::from(SIZE) * 0.5) as f32;
    let middle = SIZE as f32 * 0.5;
    // Lit only on the right: measure the edge along rays into the right
    // half (from straight up to straight down, through +X).
    let mut roundness = 0.0f32;
    for k in 1..64 {
        let a = std::f32::consts::PI * (k as f32 / 64.0 - 0.5);
        let (dy, dx) = a.sin_cos();
        let mut edge = 0.0;
        let mut r = 0.0;
        while r < middle - 1.0 {
            let (x, y) = (middle + dx * r, middle + dy * r);
            if lit(x as u32, y as u32) {
                edge = r;
            }
            r += 0.25;
        }
        // Only where the edge is well lit (away from the terminator).
        if dx > 0.3 {
            roundness = roundness.max((edge - expected).abs());
        }
    }
    let brightness = |x0: u32, x1: u32| {
        let mut sum = 0;
        for y in SIZE / 2 - 8..SIZE / 2 + 8 {
            for x in x0..x1 {
                sum += rgb(&pixels, x, y)[0];
            }
        }
        sum as f32 / ((x1 - x0) * 16) as f32
    };
    let row = SIZE / 2;
    let terminator = (0..SIZE).find(|&x| rgb(&pixels, x, row)[0] > 20).unwrap_or(SIZE);
    let third = (expected * 0.6) as u32;
    Some(Orbit {
        roundness,
        left: brightness(SIZE / 2 - third, SIZE / 2 - third / 2),
        right: brightness(SIZE / 2 + third / 2, SIZE / 2 + third),
        terminator,
    })
}

#[test]
fn from_orbit_the_planet_is_round_and_lit_on_the_sun_side() {
    let Some(round) = orbit(6, 17) else { return };
    println!("levels: {round:?}");
    assert!(
        round.roundness <= 1.5,
        "the silhouette strays {} px from a circle",
        round.roundness
    );
    assert!(round.right > 60.0 && round.left < 2.0, "{round:?}");
    // The terminator crosses the middle row at the disc's middle.
    assert!((round.terminator as i32 - SIZE as i32 / 2).abs() <= 3, "{round:?}");
    // The negative control: one level of 3 x 3 points per face is a
    // rounded cube, its edge far off the circle.
    let Some(cube) = orbit(1, 3) else { return };
    println!("cube: {cube:?}");
    assert!(cube.roundness > 4.0, "the coarse cube should not look round: {cube:?}");
}

// ---- Cracks -----------------------------------------------------------------

const SMALL: f64 = 100_000.0;

fn rough(d: DVec3) -> f32 {
    let mut h = 0.0;
    let (mut freq, mut amp) = (9.0, 2500.0);
    for k in 0..7 {
        let a = f64::from(k) * 2.3;
        h += (d.x * freq + a).sin() * (d.y * freq * 1.21 + a).sin() * (d.z * freq * 0.83 - a).cos() * amp;
        freq *= 2.2;
        amp *= 0.55;
    }
    h as f32
}

/// Pixels of background with ground just above and just below them in
/// the same column (a hole in the ground, not the sky), and the ground's.
fn count_cracks(pixels: &[u8]) -> (usize, usize) {
    let ground = |x: u32, y: u32| {
        let [r, g, b] = rgb(pixels, x, y);
        g > r + 20 && g > b + 20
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

/// A small rough planet seen from low over its ground, looking along it
/// toward the horizon four ways, with a loose screen error so neighbours
/// differ by levels. Returns the crack and ground pixels and the levels
/// drawn.
fn cracks(skirts: bool) -> Option<(usize, usize, Vec<u32>)> {
    let desc = PlanetDesc::new(SMALL)
        .with_resolution(9)
        .with_levels(9)
        .with_max_screen_error(10.0)
        .with_max_uploads(1000)
        .with_max_loading(32);
    let place = LatLon::new(20.0, 35.0);
    let (mut crack, mut solid, mut levels) = (0, 0, Vec::new());
    for heading in [0.0, 90.0, 180.0, 270.0] {
        // A rig of its own for each view: a freed mesh would renumber the
        // GPU's meshes.
        let mut rig = Rig::new()?;
        let green = rig.material(MaterialDesc::color(Color::rgb(0.1, 0.85, 0.1)).with_roughness(1.0));
        let mut planet = Planet::new(desc, green, |patch: &PlanetPatch, out: &mut PatchSamples| {
            let n = patch.count();
            for (k, h) in out.heights.iter_mut().enumerate() {
                *h = rough(patch.direction(k % n, k / n));
            }
        });
        planet.skirts = skirts;
        rig.ctx.scene3d.lighting.sun_direction = -place.direction().as_vec3();
        let mut camera = GlobeCamera::new(place, 9_000.0);
        camera.target_height = f64::from(rough(place.direction()));
        camera.heading = heading;
        camera.tilt = 72.0;
        camera.update(&mut rig.ctx.scene3d.camera, &desc, rig.ctx.gfx.world_origin(), 0.0);
        rig.settle(&mut planet);
        levels.extend(planet.drawn_patches().map(|p| p.level()));
        let pixels = rig.draw();
        save(&format!("cracks_{skirts}_{heading}"), &pixels);
        let (c, g) = count_cracks(&pixels);
        crack += c;
        solid += g;
    }
    levels.sort_unstable();
    levels.dedup();
    Some((crack, solid, levels))
}

#[test]
fn patches_of_different_levels_meet_without_cracks() {
    let Some((crack, solid, levels)) = cracks(true) else {
        return;
    };
    println!("with skirts: {crack} crack pixels, {solid} ground pixels, levels {levels:?}");
    assert!(levels.len() >= 4, "the views cross several levels: {levels:?}");
    assert!(solid > 10_000, "{solid}");
    assert_eq!(crack, 0, "background shows through the ground");
    // The negative control: the same views without skirts have cracks.
    let Some((open, _, _)) = cracks(false) else { return };
    println!("without skirts: {open} crack pixels");
    assert!(open > 0, "without skirts the seams should open");
}

// ---- The hand-over -----------------------------------------------------------

const EARTH: f64 = 6_371_000.0;
/// How wide the marked spot is.
const SPOT: f64 = 1_500.0;

/// The red spot's centroid (pixels), or `None` if none shows.
fn centroid(pixels: &[u8]) -> Option<(f64, f64)> {
    let (mut sx, mut sy, mut n) = (0.0, 0.0, 0.0);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let [r, g, b] = rgb(pixels, x, y);
            if r > 150 && g < 100 && b < 100 {
                sx += f64::from(x) + 0.5;
                sy += f64::from(y) + 0.5;
                n += 1.0;
            }
        }
    }
    (n > 4.0).then(|| (sx / n, sy / n))
}

/// The marked place's centroid on the globe and on the flat map, from a
/// camera 30 km over a target 6 km from the place, the flat camera from
/// the hand-over or, with `naive`, moved over without the map's turn.
fn handover(naive: bool) -> Option<((f64, f64), (f64, f64))> {
    let earth = PlanetDesc::new(EARTH)
        .with_resolution(33)
        .with_levels(14)
        .with_max_point_spacing(2.0)
        .with_max_uploads(1000)
        .with_max_loading(32);
    let map = MapProjection::lambert_conformal_conic(EARTH, LatLon::new(52.0, 10.0), 35.0, 65.0);
    let handover = Handover::new(&earth, map);
    // Far from the central meridian: the meridians lean by about 16°.
    let target = LatLon::new(41.0, 31.0);
    let [east, north, _] = target.east_north_up();
    let place = LatLon::from_direction(target.direction() * EARTH + east * 7_000.0 + north * 2_500.0);
    let mut camera = GlobeCamera::new(target, 30_000.0);
    camera.heading = 25.0;
    camera.tilt = 20.0;
    let views = handover.views(&camera);
    let marked = move |p: LatLon| p.distance_to(place, EARTH) < SPOT;

    // The globe, its origin moved next to the camera for precision.
    let mut rig = Rig::new()?;
    let unlit = rig.material(MaterialDesc::color(Color::WHITE).with_unlit(true));
    let mut planet = Planet::new(earth, unlit, move |patch: &PlanetPatch, out: &mut PatchSamples| {
        let n = patch.count();
        for (k, c) in out.colors.iter_mut().enumerate() {
            *c = if marked(patch.lat_lon(k % n, k / n)) {
                Color::rgb(1.0, 0.0, 0.0)
            } else {
                Color::rgb(0.2, 0.6, 0.2)
            };
        }
    });
    crate::origin::shift(&mut rig.ctx, (views.globe.position / 1024.0).round().as_vec3() * 1024.0);
    let origin = rig.ctx.gfx.world_origin();
    views.globe.apply(&mut rig.ctx.scene3d.camera, origin);
    let (near, far) = camera.planes(&earth);
    rig.ctx.scene3d.camera.near = near as f32;
    rig.ctx.scene3d.camera.far = far as f32;
    rig.settle(&mut planet);
    let globe = rig.draw();
    save("handover_globe", &globe);

    // The flat map: a grid of 40 m squares round the place.
    let flat_pose = if naive {
        let [e, n, u] = target.east_north_up();
        let turn = crate::math::DMat3::from_cols(DVec3::X, DVec3::NEG_Z, DVec3::Y)
            * crate::math::DMat3::from_cols(e, n, u).transpose();
        crate::planet::GlobePose {
            position: handover.flat_point(target, 0.0) + turn * (views.globe.position - earth.point(target, 0.0)),
            rotation: crate::math::DQuat::from_mat3(&turn) * views.globe.rotation,
        }
    } else {
        views.flat
    };
    let mut rig = Rig::new()?;
    let unlit = rig.material(MaterialDesc::color(Color::WHITE).with_unlit(true));
    let middle = handover.flat_point(place, 0.0);
    let (cells, cell) = (100usize, 40.0);
    let mut grid = MeshData::default();
    for j in 0..=cells {
        for i in 0..=cells {
            let local = DVec3::new((i as f64 - 50.0) * cell, 0.0, (j as f64 - 50.0) * cell);
            let (p, _) = handover.flat_place(middle + local);
            grid.positions.push(local.as_vec3());
            grid.normals.push(Vec3::Y);
            grid.colors.push(if marked(p) {
                Color::rgb(1.0, 0.0, 0.0)
            } else {
                Color::rgb(0.2, 0.6, 0.2)
            });
        }
    }
    let row = (cells + 1) as u32;
    for j in 0..cells as u32 {
        for i in 0..cells as u32 {
            let (a, b, c, d) = (j * row + i, j * row + i + 1, (j + 1) * row + i + 1, (j + 1) * row + i);
            // Counter-clockwise seen from above (+Y).
            grid.indices.extend_from_slice(&[a, c, b, a, d, c]);
        }
    }
    crate::origin::shift(&mut rig.ctx, (middle / 1024.0).round().as_vec3() * 1024.0);
    let origin = rig.ctx.gfx.world_origin();
    let at = origin.to_local(middle);
    rig.model(&grid, unlit, at);
    flat_pose.apply(&mut rig.ctx.scene3d.camera, origin);
    rig.ctx.scene3d.camera.near = near as f32;
    rig.ctx.scene3d.camera.far = far as f32;
    let flat = rig.draw();
    save(&format!("handover_flat_{naive}"), &flat);
    Some((centroid(&globe)?, centroid(&flat)?))
}

#[test]
fn the_handover_keeps_a_marked_place_on_the_same_pixel() {
    let Some((globe, flat)) = handover(false) else { return };
    let off = (globe.0 - flat.0).hypot(globe.1 - flat.1);
    println!("globe {globe:?}, flat {flat:?}: {off:.2} px apart");
    assert!(off < 1.5, "the place moved {off:.2} px across the hand-over");
    // The negative control: without the map's convergence it moves.
    let Some((globe, naive)) = handover(true) else { return };
    let off = (globe.0 - naive.0).hypot(globe.1 - naive.1);
    println!("naive: {off:.2} px apart");
    assert!(
        off > 6.0,
        "a flat camera without the map's turn should miss: {off:.2} px"
    );
}

// ---- Refreshing a region ----------------------------------------------------

/// Whether `place` is in the painted box.
fn painted(place: LatLon) -> bool {
    (-8.0..=8.0).contains(&place.lat) && (-98.0..=-82.0).contains(&place.lon)
}

#[test]
fn a_refreshed_region_shows_its_new_colours_and_nothing_else_changes() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let Some(mut rig) = Rig::new() else { return };
    let white = rig.material(MaterialDesc::color(Color::WHITE).with_roughness(1.0));
    let desc = PlanetDesc::new(ORBIT_RADIUS)
        .with_resolution(17)
        .with_levels(6)
        .with_max_uploads(1000)
        .with_max_loading(32);
    let paint = Arc::new(AtomicBool::new(false));
    let on = Arc::clone(&paint);
    let mut planet = Planet::new(desc, white, move |patch: &PlanetPatch, out: &mut PatchSamples| {
        let n = patch.count();
        let red = on.load(Ordering::Relaxed);
        for j in 0..n {
            for i in 0..n {
                if red && painted(patch.lat_lon(i, j)) {
                    out.colors[j * n + i] = Color::rgb(1.0, 0.1, 0.1);
                }
            }
        }
    });
    // From +Z, lit from behind the camera: the whole disc is lit.
    let mut camera = GlobeCamera::new(LatLon::new(0.0, -90.0), ORBIT_RADIUS * 2.0);
    camera.update(&mut rig.ctx.scene3d.camera, &desc, rig.ctx.gfx.world_origin(), 0.0);
    rig.ctx.scene3d.lighting.sun_direction = Vec3::NEG_Z;
    rig.settle(&mut planet);
    let before = rig.draw();
    save("refresh_before", &before);
    let reddish = |p: [i32; 3]| p[0] > p[1] + 30;
    let count = |pixels: &[u8], test: &dyn Fn([i32; 3]) -> bool| {
        (0..SIZE * SIZE)
            .filter(|&k| test(rgb(pixels, k % SIZE, k / SIZE)))
            .count()
    };
    assert_eq!(count(&before, &reddish), 0, "white to begin with");
    let lit = count(&before, &|p| p[0] > 40);
    assert!(lit > (SIZE * SIZE / 5) as usize, "the disc is lit: {lit}");

    // Negative control: the game's colours change, but without a refresh
    // the loaded patches keep what they were built with.
    paint.store(true, Ordering::Relaxed);
    for _ in 0..10 {
        planet.update(&mut rig.ctx);
    }
    assert!(planet.is_settled());
    assert_eq!(rig.draw(), before, "nothing changes without a refresh");

    planet.refresh_region(LatLon::new(-8.0, -98.0), LatLon::new(8.0, -82.0));
    let mut swapped = false;
    for _ in 0..60_000 {
        planet.update(&mut rig.ctx);
        for (mesh, data, material) in std::mem::take(&mut planet.uploaded) {
            rig.renderer.create_mesh_at(
                &rig.device,
                mesh.id,
                &data,
                &[(0..data.indices.len() as u32, material)],
                false,
            );
        }
        if planet.stats().swaps > 0 {
            swapped = true;
        } else if !swapped {
            // No frame shows part of the refresh: the old patches draw.
            assert_eq!(rig.draw(), before, "the old picture until the swap");
        }
        if planet.is_settled() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(swapped && planet.is_settled());
    let after = rig.draw();
    save("refresh_after", &after);
    let red = count(&after, &reddish);
    assert!(red > 400, "the region shows red: {red} pixels");
    // Every pixel that changed by more than rounding is red or within a few
    // pixels of red (the colour blends over one grid cell at the box's
    // edge); the rest is untouched.
    let (mut x0, mut y0, mut x1, mut y1) = (SIZE, SIZE, 0, 0);
    for k in 0..SIZE * SIZE {
        let (x, y) = (k % SIZE, k / SIZE);
        if reddish(rgb(&after, x, y)) {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
    }
    let (mut changed, mut far) = (0, 0);
    for k in 0..SIZE * SIZE {
        let (x, y) = (k % SIZE, k / SIZE);
        let (a, b) = (rgb(&after, x, y), rgb(&before, x, y));
        if (0..3).any(|c| (a[c] - b[c]).abs() > 2) {
            changed += 1;
            let near = x + 4 >= x0 && x <= x1 + 4 && y + 4 >= y0 && y <= y1 + 4;
            far += usize::from(!near);
        }
    }
    assert_eq!(far, 0, "{far} changed pixels lie away from the region");
    assert!(changed >= red, "{changed} changed, {red} red");
    // The red patch lies where the box is: round the disc's middle.
    let (mut sx, mut sy) = (0.0, 0.0);
    for k in 0..SIZE * SIZE {
        if reddish(rgb(&after, k % SIZE, k / SIZE)) {
            sx += f64::from(k % SIZE);
            sy += f64::from(k / SIZE);
        }
    }
    let middle = f64::from(SIZE) / 2.0;
    let (cx, cy) = (sx / red as f64, sy / red as f64);
    assert!((cx - middle).abs() < 3.0 && (cy - middle).abs() < 3.0, "({cx}, {cy})");
}

// ---- Shadows -----------------------------------------------------------------

/// A small planet with a ridge along a meridian straight below the camera
/// (up the middle of the picture), the sun low in the east: the mean
/// brightness of the ground west of the ridge (left) and east of it
/// (right). `None` without a GPU.
fn ridge(shadows: bool) -> Option<(f32, f32)> {
    let mut rig = Rig::new()?;
    let white = rig.material(MaterialDesc::color(Color::WHITE).with_roughness(1.0));
    let radius = 20_000.0;
    let desc = PlanetDesc::new(radius)
        .with_resolution(33)
        .with_levels(8)
        .with_max_uploads(1000)
        .with_max_loading(32)
        .with_shadows(shadows);
    let mut planet = Planet::new(desc, white, |patch: &PlanetPatch, out: &mut PatchSamples| {
        let n = patch.count();
        for j in 0..n {
            for i in 0..n {
                let place = patch.lat_lon(i, j);
                if (place.lon + 90.0).abs() < 0.15 && place.lat.abs() < 3.0 {
                    out.heights[j * n + i] = 600.0;
                }
            }
        }
    });
    // Straight down on latitude 0, longitude -90 (+Z): east (+X) is right.
    let mut camera = GlobeCamera::new(LatLon::new(0.0, -90.0), 5_000.0);
    camera.update(&mut rig.ctx.scene3d.camera, &desc, rig.ctx.gfx.world_origin(), 0.0);
    let lighting = &mut rig.ctx.scene3d.lighting;
    lighting.shadows = true;
    lighting.shadow_distance = 12_000.0;
    // From the east, 20° above the ground: shadows 1.6 km long.
    lighting.sun_direction = vec3(-1.0, 0.0, -0.36).normalize();
    rig.settle(&mut planet);
    let pixels = rig.draw();
    save(&format!("ridge_shadows_{shadows}"), &pixels);
    let mean = |x0: u32, x1: u32| {
        let mut sum = 0;
        for y in SIZE / 4..SIZE * 3 / 4 {
            for x in x0..x1 {
                sum += rgb(&pixels, x, y).iter().sum::<i32>();
            }
        }
        sum as f32 / ((x1 - x0) * (SIZE / 2) * 3) as f32
    };
    let middle = SIZE / 2;
    Some((mean(middle - 60, middle - 20), mean(middle + 20, middle + 60)))
}

#[test]
fn a_planet_with_shadows_casts_them_on_its_own_ground() {
    let Some((left, right)) = ridge(true) else { return };
    let Some((plain_left, plain_right)) = ridge(false) else {
        return;
    };
    // Without shadows (the negative control) both sides are lit alike.
    assert!(plain_right > 40.0, "the ground is lit: {plain_right}");
    assert!(
        (plain_left - plain_right).abs() < plain_right * 0.1,
        "{plain_left} vs {plain_right}"
    );
    // With them the ridge shades the ground west of it, not east.
    assert!(
        (right - plain_right).abs() < plain_right * 0.1,
        "{right} vs {plain_right}"
    );
    assert!(left < right * 0.6, "the shadow side: {left} vs {right}");
}

// ---- Air --------------------------------------------------------------------

/// A dark ball of radius 1000 lit from +X, with its air or without, seen
/// from `height` over the ground, `pitch` degrees from level: the mean
/// colour in the middle. `side`: 1 is over the middle of the day, -1 of the
/// night.
fn through_the_air(with_air: bool, height: f32, side: f32, pitch: f32) -> Option<[f32; 3]> {
    use super::regression_stage::{Stage, mean_color};
    const GROUND: f32 = 1000.0;
    let mut stage = Stage::new()?;
    let ball = stage.mesh(
        &MeshData::sphere(GROUND, 256),
        MaterialDesc::color(Color::rgb(0.2, 0.2, 0.2)).with_roughness(1.0),
    );
    stage
        .ctx
        .world
        .spawn((crate::d3::Transform::default(), Model::new(ball)));
    if with_air {
        let (shader, _) = stage.shader("air", crate::three::planet::AIR_SHADER);
        let air = crate::planet::PlanetAtmosphere::default();
        let top = GROUND * (1.0 + air.height);
        let desc = crate::three::planet::atmosphere_desc(shader, &air, (GROUND, top));
        let shell = stage.mesh(&MeshData::sphere(top, 160), desc);
        stage
            .ctx
            .world
            .spawn((crate::d3::Transform::default(), Model::new(shell)));
    }
    let scene = &mut stage.ctx.scene3d;
    scene.lighting.sun_direction = Vec3::NEG_X;
    scene.lighting.shadows = false;
    let camera = &mut scene.camera;
    camera.position = Vec3::X * side * (GROUND + height);
    (camera.near, camera.far) = (1.0, 5000.0);
    let p = pitch.to_radians();
    camera.look_at(camera.position + Vec3::Y * p.cos() + Vec3::X * side * p.sin());
    let image = stage.image();
    let color = mean_color(&image, stage.size.0 / 2, stage.size.1 / 2, 2);
    stage.finish();
    Some(color)
}

#[test]
fn a_planets_air_shows_from_outside_and_from_within() {
    // The air reaches 20 up. From 100 up the ground ends 24.6 degrees below
    // level and the air 22 degrees; from 5 up the camera is in it.
    for (what, height, side, pitch) in [
        ("over the limb", 100.0, 1.0, -24.0),
        ("the sky from within", 5.0, 1.0, 8.0),
        ("the ground's haze", 100.0, 1.0, -35.0),
        ("just over the air", 20.5, 1.0, -9.0),
        ("the night's limb", 100.0, -1.0, -24.0),
    ] {
        let (Some(air), Some(none)) = (
            through_the_air(true, height, side, pitch),
            through_the_air(false, height, side, pitch),
        ) else {
            return;
        };
        println!("{what}: {air:.0?}, without the air {none:.0?}");
        if side < 0.0 {
            assert!(air.iter().all(|&c| c < 4.0), "no sun, no glow: {air:?}");
            continue;
        }
        assert!(air[2] > none[2] + 20.0, "{what} glows: {air:?} vs {none:?}");
        assert!(air[2] > air[0], "{what} is blue: {air:?}");
    }
}
