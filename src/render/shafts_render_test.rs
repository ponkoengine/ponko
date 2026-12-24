//! Light shafts: the fog's sun glow stops where the fog is in shadow.
//! Skips without a GPU (see `render_test_support`).
use super::gpu::GpuTexture;
use super::gpu3d::*;
use super::render_test_support::*;
#[allow(unused_imports)]
use crate::d3::Transform as Transform3D;
use crate::prelude::*;
#[allow(unused_imports)]
use crate::render::{MaterialDesc, Mesh, MeshData, Model};
use crate::three::{Frame3D, GpuMaterialDesc, Scene3D, SkinFrame, SkyLight};

const SIZE: u32 = 128;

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
        let TestGpu { device, queue, .. } = gpu()?;
        let (layout, white, textures) = white_textures(&device, &queue);
        let output = target(&device, (SIZE, SIZE), wgpu::TextureFormat::Rgba8UnormSrgb);
        let target = output.create_view(&Default::default());
        let renderer = Renderer3D::new(&device, &layout, output.format(), 0, &white, 4, true);
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(SIZE as f32, SIZE as f32));
        ctx.scene3d.sky.atmosphere = false;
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

    /// A mesh of `data` with `desc`, on the CPU and the GPU.
    fn mesh(&mut self, data: &MeshData, desc: MaterialDesc) -> Mesh {
        let material = self.ctx.gfx.create_material(desc);
        let mesh = self.ctx.gfx.create_mesh(data, material);
        self.renderer
            .create_material(&self.device, &GpuMaterialDesc::new(&desc), &self.textures);
        self.renderer
            .create_mesh(&self.device, data, &[(0..data.indices.len() as u32, material)], true);
        mesh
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
        read_texture(&self.device, &self.queue, &self.output)
    }
}

#[test]
fn shadows_cut_the_fogs_sun_glow_into_shafts() {
    let Some(mut rig) = Rig::new() else { return };
    let black = rig.mesh(&MeshData::cube(1.0), MaterialDesc::color(Color::BLACK));
    // A roof over everything left of the camera, and a black wall ahead.
    rig.ctx.world.spawn((
        Transform3D {
            position: vec3(-20.0, 10.0, -20.0),
            scale: vec3(40.0, 1.0, 60.0),
            ..Default::default()
        },
        Model::new(black),
    ));
    rig.ctx.world.spawn((
        Transform3D {
            position: vec3(0.0, 0.0, -30.0),
            scale: vec3(100.0, 40.0, 1.0),
            ..Default::default()
        },
        Model::new(black),
    ));
    rig.ctx.scene3d.lighting.shadows = true;
    rig.ctx.scene3d.lighting.sun_direction = vec3(0.1, -1.0, 0.05);
    rig.ctx.scene3d.camera.position = vec3(0.0, 2.0, 0.0);
    rig.ctx.scene3d.camera.look_at(vec3(0.0, 2.0, -1.0));
    // Black fog, so all its light is the sun's glow, the same all around.
    rig.ctx.scene3d.sky.fog_density = 0.05;
    rig.ctx.scene3d.sky.fog_height = 50.0;
    rig.ctx.scene3d.sky.fog_color = Color::BLACK;
    rig.ctx.scene3d.sky.fog_sun_glow = 1.0;
    rig.ctx.scene3d.sky.fog_sun_focus = 0.0;
    let (left, right) = ((SIZE / 4, SIZE / 2), (SIZE * 3 / 4, SIZE / 2));
    let red = |pixels: &[u8], (x, y): (u32, u32)| i32::from(pixels[((y * SIZE + x) * 4) as usize]);

    let pixels = rig.draw();
    let (shade, sun) = (red(&pixels, left), red(&pixels, right));
    assert!(
        shade > 100 && (shade - sun).abs() < 20,
        "without shafts, all glows: {shade} {sun}"
    );

    rig.ctx.scene3d.sky.light_shafts = 1.0;
    let pixels = rig.draw();
    let (shade, sun) = (red(&pixels, left), red(&pixels, right));
    assert!(shade < 30, "the fog under the roof is dark: {shade}");
    assert!(sun > 100, "the fog in the sun glows: {sun}");
}

// ---- The light shafts' own pass (`LightShaftMode::Half`, `Quarter`) ----
//
// The reference scene, drawn through a whole game frame (`Ctx::render_frame`
// on the offscreen renderer): the roof and the wall above, a thin black pole
// in the sun right of the camera, and two panes of glass over the lower half.
// Every surface is black and there is no ambient light, so all the light is
// the fog's sun glow. The pass must give the picture the materials' own march
// gives, and a clearly different one from no shafts (the negative control).
//
// The tolerance is the march's own noise: it offsets its steps by a dither
// that changes every second of the clock, so the same frame a second later
// is a few steps off where a shadow's edge crosses the mist. The pass may
// be up to one and a half times as far from the march as the march is from
// itself over the next three seconds, and never more than 8 of 255 on
// average or 48 at the 99th percentile (on the reference scene the march's
// own spread is about 2 to 5 on average, 27 to 41 at the 99th percentile).

use super::render_test_support::{Image, gpu_with, keep_image, skip};
use crate::render::{AntiAliasing, Blend, LightShaftMode, TargetCamera, Tonemap, Upscaler};

/// The side of the window.
const SHOT: u32 = 128;
/// The thin pole's x and distance from the camera.
const POLE: (f32, f32) = (0.9, 4.0);

/// Differences of two pictures, in 8-bit steps of the largest channel.
#[derive(Debug)]
struct Gap {
    mean: f32,
    p99: u8,
}

fn gap(a: &Image, b: &Image, x: std::ops::Range<u32>, y: std::ops::Range<u32>) -> Gap {
    let mut all: Vec<u8> = Vec::new();
    for py in y.start..y.end.min(a.height) {
        for px in x.start..x.end.min(a.width) {
            let (p, q) = (a.pixel(px, py), b.pixel(px, py));
            all.push((0..3).map(|c| p[c].abs_diff(q[c])).max().unwrap());
        }
    }
    all.sort_unstable();
    Gap {
        mean: all.iter().map(|&d| f32::from(d)).sum::<f32>() / all.len() as f32,
        p99: all[(all.len() - 1) * 99 / 100],
    }
}

fn whole(a: &Image, b: &Image) -> Gap {
    gap(a, b, 0..a.width, 0..a.height)
}

/// The largest absolute gap the tolerance allows (see the top).
const MOST: Gap = Gap { mean: 8.0, p99: 48 };

/// A part of the picture: columns, rows.
type Region = (std::ops::Range<u32>, std::ops::Range<u32>);

fn everywhere() -> Region {
    (0..u32::MAX, 0..u32::MAX)
}

/// Moves the game's clock on by `seconds`, which moves the dithers.
fn later(ctx: &mut crate::ctx::Ctx, seconds: f64) {
    ctx.begin_frame(crate::time::FrameTiming {
        dt: seconds as f32,
        seconds,
        fixed_steps: 0,
        alpha: 0.0,
        game: seconds,
    });
}

/// A second later: the march's dither is another.
fn a_second_later(ctx: &mut crate::ctx::Ctx) {
    later(ctx, 1.0);
}

/// The march's own noise over `region`: the most its picture after
/// `frames` frames moves over the next three seconds of the clock.
fn march_noise(ctx: &mut crate::ctx::Ctx, frames: usize, region: &Region) -> Gap {
    let first = drawn(ctx, LightShaftMode::InMaterial, 1.0, frames);
    let mut most = Gap { mean: 0.0, p99: 0 };
    for _ in 0..3 {
        a_second_later(ctx);
        let later = drawn(ctx, LightShaftMode::InMaterial, 1.0, frames);
        let moved = gap(&later, &first, region.0.clone(), region.1.clone());
        most.mean = most.mean.max(moved.mean);
        most.p99 = most.p99.max(moved.p99);
    }
    most
}

/// What the blocks of `mode` can't resolve where a shadow's edge crosses
/// the mist, measured on the reference scene with a temporal history,
/// where the march's own noise averages away (see the top): blocks of
/// 2 x 2 pixels 2 of 255 on average and 12 at the 99th percentile, blocks
/// of 4 x 4 3 and 24.
fn blocks(mode: LightShaftMode) -> Gap {
    match mode {
        LightShaftMode::Quarter => Gap { mean: 3.0, p99: 24 },
        _ => Gap { mean: 2.0, p99: 12 },
    }
}

/// Whether `near`, the gap of `mode`'s picture to the march, is within
/// one and a half times the march's own `noise`, or what the blocks can't
/// resolve.
fn within(near: &Gap, noise: &Gap, mode: LightShaftMode) -> bool {
    let blocks = blocks(mode);
    near.mean <= (1.5 * noise.mean).max(blocks.mean)
        && f32::from(near.p99) <= (1.5 * f32::from(noise.p99)).max(f32::from(blocks.p99))
}

/// [`within`], and within the absolute bound: for whole pictures.
fn within_most(near: &Gap, noise: &Gap, mode: LightShaftMode) -> bool {
    within(near, noise, mode) && near.mean <= MOST.mean && near.p99 <= MOST.p99
}

/// The reference scene in a game with the offscreen renderer; `None`
/// without a GPU.
fn shaft_game() -> Option<crate::ctx::Ctx> {
    shaft_game_at(SHOT, 1)
}

/// [`shaft_game`] in a window of `side` x `side` pixels, with `msaa`
/// samples per pixel.
fn shaft_game_at(side: u32, msaa: u32) -> Option<crate::ctx::Ctx> {
    // The texture slots a game asks for (`gpu.rs`): the pass's image needs
    // more than the default 16.
    let gpu = gpu_with(|adapter| {
        Ok(wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits {
                max_sampled_textures_per_shader_stage: adapter
                    .limits()
                    .max_sampled_textures_per_shader_stage
                    .clamp(16, 24),
                ..wgpu::Limits::default()
            },
            ..Default::default()
        })
    })?;
    if !crate::render::capabilities::GpuLimits::of(&gpu.device).light_shaft_pass() {
        skip("too few texture slots for the light shafts' pass");
        return None;
    }
    let mut ctx = crate::ctx::Ctx::new(1.0 / 60.0, glam::Vec2::new(side as f32, side as f32));
    ctx.audio.headless = true;
    ctx.gfx.renderer = Some(super::gpu::Renderer::offscreen(gpu, (side, side)));
    // Multisampling is set before anything 3D is made.
    ctx.scene3d.post.msaa = msaa;
    ctx.follow_msaa();
    ctx.gfx.clear_color = Color::BLACK;
    let s = &mut ctx.scene3d;
    s.sky.atmosphere = false;
    s.post.tonemap = Tonemap::None;
    s.post.bloom = 0.0;
    s.post.anti_aliasing = AntiAliasing::None;
    s.lighting.ambient_intensity = 0.0;
    s.lighting.shadows = true;
    s.lighting.sun_direction = vec3(0.1, -1.0, 0.05);
    s.camera.position = vec3(0.0, 2.0, 0.0);
    s.camera.look_at(vec3(0.0, 2.0, -1.0));
    s.sky.fog_density = 0.05;
    s.sky.fog_height = 50.0;
    s.sky.fog_color = Color::BLACK;
    s.sky.fog_sun_glow = 0.25;
    s.sky.fog_sun_focus = 0.0;
    s.sky.light_shafts = 1.0;
    let black = ctx.gfx.create_material(MaterialDesc::color(Color::BLACK));
    let cube = ctx.gfx.create_mesh(&MeshData::cube(1.0), black);
    let glass = ctx.gfx.create_material(
        MaterialDesc::color(Color::rgba(1.0, 1.0, 1.0, 0.25))
            .with_blend(Blend::Transparent)
            .with_roughness(1.0),
    );
    let pane = ctx.gfx.create_mesh(&MeshData::cube(1.0), glass);
    for (position, scale, mesh) in [
        // A roof over everything left of the camera, a wall ahead.
        (vec3(-20.0, 10.0, -20.0), vec3(40.0, 1.0, 60.0), cube),
        (vec3(0.0, 0.0, -30.0), vec3(100.0, 40.0, 1.0), cube),
        // The thin pole, about 3 pixels wide, in the sunlit mist.
        (vec3(POLE.0, 2.0, -POLE.1), vec3(0.1, 20.0, 0.1), cube),
        // Two panes of glass over the lower half of the view.
        (vec3(0.0, 0.5, -2.5), vec3(20.0, 2.0, 0.02), pane),
        (vec3(0.0, 0.5, -6.0), vec3(30.0, 2.0, 0.02), pane),
    ] {
        ctx.world.spawn((
            Transform3D {
                position,
                scale,
                ..Default::default()
            },
            Model::new(mesh),
        ));
    }
    // The meshes reach the GPU with the first frame drawn.
    ctx.render_frame();
    Some(ctx)
}

/// Draws a frame of `ctx` and reads the window back.
fn shot(ctx: &mut crate::ctx::Ctx) -> Image {
    let path = std::env::temp_dir().join(format!(
        "ponko-shafts-{}-{:?}.png",
        std::process::id(),
        std::thread::current().id()
    ));
    ctx.gfx.queue_screenshot(path.clone(), 0, None);
    assert_eq!(ctx.render_frame(), crate::render::FrameStatus::Offscreen);
    let png = image::open(&path).expect("the frame was captured").to_rgba8();
    let _ = std::fs::remove_file(&path);
    let image = Image {
        width: png.width(),
        height: png.height(),
        rgba: png.into_raw(),
    };
    keep_image(&image);
    image
}

/// `frames` frames in `mode` with the shafts at `shafts`, the last one read.
fn drawn(ctx: &mut crate::ctx::Ctx, mode: LightShaftMode, shafts: f32, frames: usize) -> Image {
    ctx.scene3d.sky.light_shaft_mode = mode;
    ctx.scene3d.sky.light_shafts = shafts;
    for _ in 1..frames {
        later(ctx, 1.0 / 60.0);
        ctx.render_frame();
    }
    later(ctx, 1.0 / 60.0);
    shot(ctx)
}

/// Whether the renderer runs the shafts' pass this frame and holds its image.
fn pass_made(ctx: &crate::ctx::Ctx) -> bool {
    ctx.gfx.renderer.as_ref().is_some_and(|r| r.light_shaft_pass_on())
}

/// The pass's picture against the materials' march, and both against no
/// shafts: what every test below checks, with `what` in the messages.
fn assert_matches_march(ctx: &mut crate::ctx::Ctx, frames: usize, what: &str) {
    let noise = march_noise(ctx, frames, &everywhere());
    let march = drawn(ctx, LightShaftMode::InMaterial, 1.0, frames);
    assert!(!pass_made(ctx), "{what}: the default marches in the materials");
    let off = drawn(ctx, LightShaftMode::InMaterial, 0.0, frames);
    for mode in [LightShaftMode::Half, LightShaftMode::Quarter] {
        let pass = drawn(ctx, mode, 1.0, frames);
        assert!(pass_made(ctx), "{what}: {mode:?} runs the pass");
        let near = whole(&pass, &march);
        let control = whole(&off, &march);
        eprintln!(
            "{what} {mode:?}: against the march {near:?}, the march's own noise {noise:?}, \
             no shafts against it {control:?}"
        );
        // Within the march's own noise (see the top); no shafts is more
        // than ten times further off.
        assert!(
            within_most(&near, &noise, mode),
            "{what}: {mode:?} is the materials' picture within their noise: {near:?}, noise {noise:?}"
        );
        assert!(
            control.mean > 10.0 * near.mean.max(1.0),
            "{what}: the negative control (no shafts) is far off: {control:?} against {near:?}"
        );
    }
}

#[test]
fn the_pass_matches_the_materials_march_and_not_no_shafts() {
    let Some(mut ctx) = shaft_game() else { return };
    assert_matches_march(&mut ctx, 2, "the reference scene");
    // The shafts are there: dark under the roof, bright in the sun.
    let pass = drawn(&mut ctx, LightShaftMode::Half, 1.0, 2);
    let (shade, sun) = (pass.pixel(SHOT / 4, SHOT / 3)[0], pass.pixel(SHOT * 3 / 4, SHOT / 3)[0]);
    assert!(shade < 30 && sun > 100, "shade {shade}, sun {sun}");
}

#[test]
fn a_thin_pole_over_a_bright_shaft_has_no_halo_and_lets_no_shaft_through() {
    let Some(mut ctx) = shaft_game() else { return };
    let camera = ctx.scene3d.camera;
    let at = camera
        .world_to_screen(vec3(POLE.0, 2.5, -POLE.1))
        .expect("the pole is in view");
    let (x, y) = (at.x as u32, at.y as u32);
    // The pole and five pixels each side of it, the whole height.
    let edges = (x.saturating_sub(6)..(x + 7).min(SHOT), 0..SHOT * 2 / 3);
    let noise = march_noise(&mut ctx, 2, &edges);
    let march = drawn(&mut ctx, LightShaftMode::InMaterial, 1.0, 2);
    // The pole is much darker than the bright mist beside it: a shaft
    // leaking onto it, or the pole's darkness bleeding into the mist,
    // would show.
    let (pole, mist) = (march.pixel(x, y)[0], march.pixel(x + 6, y)[0]);
    assert!(
        i32::from(mist) - i32::from(pole) > 60,
        "the pole stands out: pole {pole}, mist {mist}"
    );
    for mode in [LightShaftMode::Half, LightShaftMode::Quarter] {
        let pass = drawn(&mut ctx, mode, 1.0, 2);
        let edge = gap(&pass, &march, edges.0.clone(), edges.1.clone());
        eprintln!("pole {mode:?}: {edge:?}, the march's own noise {noise:?}");
        assert!(
            within(&edge, &noise, mode),
            "{mode:?}: no halo at the pole's edges: {edge:?}, noise {noise:?}"
        );
        // A shaft through it would take it toward the mist: it stays
        // within a quarter of the way.
        let got = pass.pixel(x, y)[0];
        assert!(
            u32::from(got.abs_diff(pole)) * 4 < u32::from(mist - pole),
            "{mode:?}: the pole keeps its own fog: {got}, marched {pole}, the mist {mist}"
        );
    }
}

#[test]
fn see_through_layers_read_the_pass_at_their_own_distance() {
    let Some(mut ctx) = shaft_game() else { return };
    // Below the horizon both panes cover the view.
    let low = (0..SHOT, SHOT * 3 / 4..SHOT);
    let noise = march_noise(&mut ctx, 2, &low);
    let march = drawn(&mut ctx, LightShaftMode::InMaterial, 1.0, 2);
    let pass = drawn(&mut ctx, LightShaftMode::Half, 1.0, 2);
    let near = gap(&pass, &march, low.0.clone(), low.1.clone());
    // Negative control: without the glass, those pixels are different.
    let glass = ctx
        .world
        .query::<(Entity, &Transform3D)>()
        .iter()
        .filter(|(_, t)| t.scale.z < 0.05)
        .map(|(e, _)| e)
        .collect::<Vec<_>>();
    assert_eq!(glass.len(), 2, "the two panes");
    for e in glass {
        ctx.world.despawn(e);
    }
    let bare = drawn(&mut ctx, LightShaftMode::Half, 1.0, 2);
    let control = gap(&bare, &pass, low.0, low.1);
    eprintln!("glass: {near:?}, the march's own noise {noise:?}, without the glass {control:?}");
    assert!(
        within(&near, &noise, LightShaftMode::Half),
        "under the glass: {near:?}, noise {noise:?}"
    );
    assert!(control.mean > 2.0 * near.mean.max(1.0), "the glass shows: {control:?}");
}

#[test]
fn the_split_transparent_pass_reads_the_pass_too() {
    let Some(mut ctx) = shaft_game() else { return };
    // Screen-space reflections on see-through surfaces draw them in the
    // transparent pass of their own, after a copy of the scene.
    // Drawn only in a game that has something smooth.
    let _ = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::WHITE).with_roughness(0.1));
    ctx.scene3d.post.ssr = 1.0;
    ctx.scene3d.post.ssr_transparent = true;
    assert_matches_march(&mut ctx, 2, "the split transparent pass");
    let split = ctx.gfx.renderer.as_ref().is_some_and(|r| r.transparent_split());
    assert!(split, "the see-through surfaces were drawn in a pass of their own");
}

#[test]
fn one_sample_and_multisampling_both_match() {
    for msaa in [1, 4] {
        let Some(mut ctx) = shaft_game_at(SHOT, msaa) else {
            return;
        };
        let used = ctx.gfx.renderer.as_ref().map(|r| r.msaa_in_use());
        assert_eq!(used, Some(msaa), "{msaa}x in use");
        assert_matches_march(&mut ctx, 2, &format!("{msaa}x"));
    }
}

#[test]
fn temporal_antialiasing_settles_on_the_materials_picture_and_a_still_picture_holds_without_it() {
    let Some(mut ctx) = shaft_game() else { return };
    // Without TAA, the same frame twice: the pass's noise doesn't flicker.
    let one = drawn(&mut ctx, LightShaftMode::Half, 1.0, 2);
    let two = drawn(&mut ctx, LightShaftMode::Half, 1.0, 1);
    assert_eq!(whole(&one, &two).p99, 0, "a still picture holds without TAA");
    ctx.scene3d.post.anti_aliasing = AntiAliasing::Taa;
    assert_matches_march(&mut ctx, 24, "TAA");
}

#[test]
fn a_moving_camera_matches_the_march_frame_by_frame() {
    for taa in [false, true] {
        let Some(mut ctx) = shaft_game() else { return };
        if taa {
            ctx.scene3d.post.anti_aliasing = AntiAliasing::Taa;
        }
        let path = |ctx: &mut crate::ctx::Ctx, mode, frames: usize| {
            ctx.scene3d.sky.light_shaft_mode = mode;
            let mut out = Vec::new();
            for i in 0..frames {
                let x = i as f32 * 0.05;
                ctx.scene3d.camera.position = vec3(x, 2.0, -x);
                ctx.scene3d.camera.look_at(vec3(x * 0.5, 2.0, -1.0 - x));
                later(ctx, 1.0 / 60.0);
                out.push(shot(ctx));
            }
            out
        };
        let march = path(&mut ctx, LightShaftMode::InMaterial, 12);
        // The march's own noise: the same path a second later.
        a_second_later(&mut ctx);
        let again = path(&mut ctx, LightShaftMode::InMaterial, 12);
        let pass = path(&mut ctx, LightShaftMode::Half, 12);
        // TAA's history needs a few frames from a standing start.
        let start = if taa { 6 } else { 0 };
        for i in start..march.len() {
            let near = whole(&pass[i], &march[i]);
            let noise = whole(&again[i], &march[i]);
            assert!(
                within_most(&near, &noise, LightShaftMode::Half),
                "frame {i} (TAA {taa}) while the camera moves: {near:?}, noise {noise:?}"
            );
        }
    }
}

#[test]
fn the_temporal_upscalers_match_the_march() {
    for upscaler in [Upscaler::Fsr, Upscaler::MetalFxTemporal, Upscaler::Temporal] {
        // Twice the side: the frame is drawn at half of it, and a quarter
        // of that leaves the pass blocks of 4 x 4 of 128 x 128 pixels.
        let Some(mut ctx) = shaft_game_at(2 * SHOT, 1) else {
            return;
        };
        ctx.scene3d.post.upscaler = upscaler;
        ctx.scene3d.post.render_scale = 0.5;
        if upscaler == Upscaler::Temporal {
            ctx.scene3d.post.anti_aliasing = AntiAliasing::Taa;
        }
        let feature = match upscaler {
            Upscaler::Fsr => crate::render::GpuFeature::FsrUpscaling,
            Upscaler::MetalFxTemporal => crate::render::GpuFeature::MetalFxTemporalUpscaling,
            _ => crate::render::GpuFeature::TemporalAntialiasing,
        };
        if !ctx.gfx.gpu_capabilities().is_some_and(|c| c.available(feature)) {
            eprintln!("skipped {upscaler:?}: not on this GPU");
            continue;
        }
        assert_matches_march(&mut ctx, 24, &format!("{upscaler:?}"));
    }
}

#[test]
fn a_target_camera_marches_in_its_materials_and_the_window_view_reads_the_pass() {
    let Some(mut ctx) = shaft_game() else { return };
    let noise = march_noise(&mut ctx, 2, &everywhere());
    let target = ctx.gfx.create_render_target(SHOT, SHOT);
    let camera = ctx.scene3d.camera;
    ctx.scene3d
        .passes
        .target_cameras
        .push(TargetCamera::new(camera, target));
    let read = |ctx: &crate::ctx::Ctx| {
        let (bytes, _, _) = ctx
            .gfx
            .renderer
            .as_ref()
            .unwrap()
            .read_texture_level(target.texture().id, 0)
            .expect("the render target");
        bytes
    };
    // At one time of the clock: the same dither in every picture.
    let still = |ctx: &mut crate::ctx::Ctx, mode, shafts| {
        ctx.scene3d.sky.light_shaft_mode = mode;
        ctx.scene3d.sky.light_shafts = shafts;
        ctx.render_frame();
        shot(ctx)
    };
    let marched = still(&mut ctx, LightShaftMode::InMaterial, 1.0);
    let march = read(&ctx);
    let window = still(&mut ctx, LightShaftMode::Half, 1.0);
    assert!(pass_made(&ctx), "the window's view runs the pass");
    assert_eq!(read(&ctx), march, "the target camera marches, the same picture");
    still(&mut ctx, LightShaftMode::InMaterial, 0.0);
    assert_ne!(read(&ctx), march, "the negative control: no shafts");
    let near = whole(&window, &marched);
    assert!(
        within_most(&near, &noise, LightShaftMode::Half),
        "the window's view: {near:?}, noise {noise:?}"
    );
}

#[test]
fn each_view_of_a_split_screen_runs_its_own_pass() {
    let Some(mut ctx) = shaft_game() else { return };
    let mut left = ctx.scene3d.camera;
    left.rect = crate::camera::Viewport::split(2, 0);
    let mut right = left;
    right.rect = crate::camera::Viewport::split(2, 1);
    // The second player looks the other way along the wall's shadow line.
    right.look_at(vec3(0.5, 2.0, -1.0));
    ctx.scene3d.camera = left;
    ctx.scene3d.views.push(crate::d3::View::new(right));
    ctx.render_frame();
    assert_matches_march(&mut ctx, 2, "split screen");
}

#[test]
fn nothing_is_made_while_the_shafts_are_off_or_in_the_materials() {
    let Some(mut ctx) = shaft_game() else { return };
    let targets = |ctx: &mut crate::ctx::Ctx, mode, shafts| {
        drawn(ctx, mode, shafts, 2);
        (pass_made(ctx), ctx.gfx.gpu_memory().expect("a GPU").frame_targets)
    };
    let (made, marched) = targets(&mut ctx, LightShaftMode::InMaterial, 1.0);
    assert!(!made);
    let (made, off) = targets(&mut ctx, LightShaftMode::Half, 0.0);
    assert!(!made, "Half with the shafts off makes nothing");
    assert_eq!(off, marched, "and holds no image");
    let (made, half) = targets(&mut ctx, LightShaftMode::Half, 1.0);
    assert!(made);
    // 16 bytes a block of 2 x 2 pixels.
    assert_eq!(
        half - marched,
        u64::from(SHOT / 2 * SHOT / 2 * 16),
        "the image, and nothing else"
    );
    let (_, quarter) = targets(&mut ctx, LightShaftMode::Quarter, 1.0);
    assert_eq!(quarter - marched, u64::from(SHOT / 4 * SHOT / 4 * 16));
    let (made, back) = targets(&mut ctx, LightShaftMode::InMaterial, 1.0);
    assert!(!made && back == marched, "switching back lets the image go");
}

/// On WebGL2's and the baseline tier's texture slots the materials have no
/// slot for the pass's image: the mode is ignored and they march, the same
/// picture as `InMaterial`, with no GPU error.
#[test]
fn without_a_texture_slot_the_materials_march_as_before() {
    use super::regression_stage::{Setup, Stage};
    for tier in [crate::render::GpuTier::WebGl2, crate::render::GpuTier::Baseline] {
        assert!(!tier.minimum_limits().light_shaft_pass(), "{tier:?} has no slot");
        let Some(mut stage) = Stage::with(Setup {
            tier: Some(tier),
            ..Default::default()
        }) else {
            return;
        };
        let black = stage.cube(Color::BLACK);
        stage.block(black, vec3(-40.0, 9.5, -50.0), vec3(0.0, 10.5, 10.0));
        stage.block(black, vec3(-50.0, -20.0, -30.5), vec3(50.0, 20.0, -29.5));
        let s = &mut stage.ctx.scene3d;
        s.lighting.shadows = true;
        s.lighting.sun_direction = vec3(0.1, -1.0, 0.05);
        s.camera.position = vec3(0.0, 2.0, 0.0);
        s.camera.look_at(vec3(0.0, 2.0, -1.0));
        s.sky.fog_density = 0.05;
        s.sky.fog_height = 50.0;
        s.sky.fog_color = Color::BLACK;
        s.sky.fog_sun_glow = 0.25;
        s.sky.fog_sun_focus = 0.0;
        s.sky.light_shafts = 1.0;
        let march = stage.settled(2);
        stage.ctx.scene3d.sky.light_shaft_mode = LightShaftMode::Half;
        let half = stage.settled(2);
        assert!(!stage.renderer.light_shaft_pass_on(), "{tier:?}: no pass");
        assert_eq!(whole(&half, &march).p99, 0, "{tier:?}: the same picture");
        stage.ctx.scene3d.sky.light_shafts = 0.0;
        let off = stage.settled(2);
        assert!(whole(&off, &march).mean > 5.0, "{tier:?}: the shafts show");
        stage.finish();
    }
}
