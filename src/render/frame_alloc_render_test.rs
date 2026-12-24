//! Heap allocations of whole drawn frames, on the game's thread: a 2D frame
//! (sprites, a tile map, text, particles and a retained UI screen) and a 3D
//! frame (lit cubes and animated skinned characters), drawn by the
//! production renderer into a texture with GPU timing off. The counts
//! include the graphics library's own (command encoders, passes, bind
//! group lookups), which the engine can't remove; the bounds hold the
//! engine's part where it is now so it cannot creep back. The headless
//! frames of the same subsystems are in `tests/frame_allocs.rs`.
//! Skips without a GPU (a skip is not a pass).
use super::render_test_support::*;
use crate::d2::{ParticleEmitter, ParticleSettings, ParticleShape, Sprite, Transform as Transform2D};
use crate::d3::Transform as Transform3D;
use crate::perf::GpuTiming;
use crate::prelude::*;
use crate::render::{FrameStatus, MaterialDesc, MeshData, Model};
use crate::time::FrameTiming;

const SIZE: Vec2 = Vec2::new(256.0, 256.0);
const WARMUP: u64 = 60;
const FRAMES: u64 = 120;

/// A game context drawing offscreen, and the backend it draws with.
fn ctx() -> Option<(Box<Ctx>, wgpu::Backend)> {
    let gpu = gpu()?;
    let backend = gpu.info.backend;
    let mut ctx = Box::new(Ctx::new(1.0 / 60.0, SIZE));
    ctx.audio.headless = true;
    let mut renderer = super::gpu::Renderer::offscreen(gpu, (SIZE.x as u32, SIZE.y as u32));
    renderer.gpu_timing_pinned = false;
    ctx.gfx.renderer = Some(renderer);
    ctx.gfx.headless = false;
    ctx.perf.set_gpu_timing(GpuTiming::Off);
    ctx.gfx.clear(Color::rgb(0.1, 0.1, 0.12));
    Some((ctx, backend))
}

/// One frame as a game runs it: the built-in drawing systems, `draw`, then
/// the renderer, waiting for the GPU.
fn frame(ctx: &mut Ctx, draw: fn(&mut Ctx)) {
    ctx.begin_frame(FrameTiming {
        dt: 1.0 / 60.0,
        seconds: 1.0 / 60.0,
        fixed_steps: 0,
        alpha: 0.0,
        game: 1.0 / 60.0,
    });
    crate::systems::update_particles(ctx);
    crate::systems::update_animators(ctx);
    crate::systems::draw_tilemaps(ctx);
    crate::systems::draw_sprites(ctx);
    crate::systems::draw_particles(ctx);
    draw(ctx);
    assert_eq!(ctx.render_frame(), FrameStatus::Offscreen, "the frame was drawn");
    let renderer = ctx.gfx.renderer.as_ref().expect("an offscreen renderer");
    let _ = renderer.texture_for_test(0).0.poll(wgpu::PollType::wait_indefinitely());
    ctx.gfx.discard_draws();
    ctx.input.end_frame();
}

/// Allocations per frame after the warm-up.
fn per_frame(ctx: &mut Ctx, draw: fn(&mut Ctx)) -> f64 {
    for _ in 0..WARMUP {
        frame(ctx, draw);
    }
    let ((), allocations) = crate::three::lights::tests::count_allocations(|| {
        for _ in 0..FRAMES {
            frame(ctx, draw);
        }
    });
    allocations as f64 / FRAMES as f64
}

fn white(ctx: &mut Ctx, size: u32) -> Texture {
    ctx.gfx
        .create_texture(size, size, &vec![255; (size * size * 4) as usize])
}

fn scene_2d(ctx: &mut Ctx) {
    let tex = white(ctx, 8);
    let mut rng = Rng::new(3);
    for _ in 0..2_000 {
        let at = vec2(rng.range(0.0, SIZE.x), rng.range(0.0, SIZE.y));
        ctx.world.spawn((Transform2D::at(at), Sprite::new(tex)));
    }
    let tiles = crate::sheet::SpriteSheet::new(white(ctx, 64), 16, 16);
    let mut map = crate::tilemap::TileMap::new(tiles, 32, 32);
    for y in 0..32 {
        for x in 0..32 {
            map.set(x, y, Some(((x + y) % 4) as u16));
        }
    }
    ctx.world.spawn((Transform2D::default(), map));
    let settings = ParticleSettings::default()
        .with_rate(200.0)
        .with_lifetime(1.0, 2.0)
        .with_speed(20.0, 60.0)
        .with_shape(ParticleShape::Circle { radius: 10.0 })
        .with_texture(tex);
    ctx.world
        .spawn((Transform2D::at(SIZE * 0.5), ParticleEmitter::new(settings)));
    let root = ctx.ui.root().layout(crate::ui::UiLayout::fill()).id();
    ctx.ui.label(root, "Main menu");
    for i in 0..6 {
        ctx.ui.button(root, format!("Option {i}"));
    }
    ctx.ui.push_modeless(root);
}

fn draw_2d(ctx: &mut Ctx) {
    ctx.gfx.draw_text("Score 1200", vec2(8.0, 8.0), 20.0, Color::WHITE);
}

fn scene_3d(ctx: &mut Ctx) {
    let material = ctx.gfx.create_material(MaterialDesc::default());
    let cube = ctx.gfx.create_mesh(&MeshData::cube(1.0), material);
    for i in 0..64 {
        let at = vec3((i % 8) as f32 * 1.5 - 6.0, 0.0, (i / 8) as f32 * -1.5);
        ctx.world.spawn((Transform3D::at(at), Model::new(cube)));
    }
    let warden = "shard_grove/warden.glb";
    let skeleton = ctx.gfx.load_skeleton(warden);
    let clip = ctx.gfx.load_clip(warden, "walk");
    let walk = crate::anim::AnimationState::new(crate::anim::Motion::Clip(clip));
    let graph = crate::anim::AnimationGraph::new(vec![], vec![walk], vec![], crate::anim::StateId(0))
        .expect("a graph of one state");
    let mesh = ctx.gfx.load_mesh(warden);
    for i in 0..6 {
        ctx.world.spawn((
            Transform3D::at(vec3(i as f32 * 1.2 - 3.0, 0.0, 2.0)),
            Model::new(mesh),
            skeleton.clone(),
            crate::anim::Animator::new(graph.clone()),
        ));
    }
    ctx.scene3d.camera.position = vec3(0.0, 4.0, 10.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
}

/// The most allocations per drawn frame on Metal, where they were
/// measured: all of them wgpu's and Metal's (command encoders, resource
/// trackers, render pass state; in builds with debug assertions also
/// objc2's method signature checks, about a third), none the engine's own.
/// One more allocation per frame in the engine's drawing fails here. Other
/// backends' graphics libraries allocate differently: there the counts are
/// printed, not checked.
const METAL_2D: f64 = 106.5;
const METAL_3D: f64 = 64.5;

#[test]
fn drawn_frames_stay_within_their_allocation_bounds() {
    let Some((mut ctx, backend)) = ctx() else {
        return;
    };
    scene_2d(&mut ctx);
    let two_d = per_frame(&mut ctx, draw_2d);
    drop(ctx);
    let Some((mut ctx, _)) = self::ctx() else {
        return;
    };
    scene_3d(&mut ctx);
    let three_d = per_frame(&mut ctx, |_| {});
    eprintln!("game-thread allocations per drawn frame on {backend:?}: 2D {two_d:.2}, 3D {three_d:.2}");
    if backend == wgpu::Backend::Metal {
        assert!(two_d <= METAL_2D, "2D: {two_d:.2} per frame, at most {METAL_2D}");
        assert!(three_d <= METAL_3D, "3D: {three_d:.2} per frame, at most {METAL_3D}");
    }
}
