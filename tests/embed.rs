//! A game drawn inside another program: its frames land in a texture of
//! the host's device. Skipped where there is no GPU.
#![cfg(all(feature = "embed", feature = "3d"))]

use ponko::actions::InputEvent;
use ponko::embed::{self, Embedded, Gpu, wgpu};
use ponko::prelude::*;
use ponko::ui::{UiLayout, UiWindowOptions};

/// The host's device; `None`, after saying so, on a machine without a GPU
/// (a failure where `PONKO_REQUIRE_GPU` is set).
fn gpu() -> Option<(wgpu::Device, wgpu::Queue, Gpu)> {
    let gpu = open();
    if gpu.is_none() {
        let required = std::env::var("PONKO_REQUIRE_GPU").is_ok_and(|v| !v.is_empty() && v != "0");
        assert!(!required, "no GPU, and PONKO_REQUIRE_GPU is set");
        eprintln!("render test SKIPPED [embed]: no GPU");
    }
    gpu
}

fn open() -> Option<(wgpu::Device, wgpu::Queue, Gpu)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    let (device, queue) = pollster::block_on(adapter.request_device(&embed::device_descriptor(&adapter))).ok()?;
    Some((device.clone(), queue.clone(), Gpu::new(adapter, device, queue)))
}

/// The last frame, row by row from the top.
struct Picture {
    size: UVec2,
    pixels: Vec<[u8; 4]>,
}

impl Picture {
    fn at(&self, x: u32, y: u32) -> [u8; 4] {
        self.pixels[(y * self.size.x + x) as usize]
    }

    fn middle(&self) -> [u8; 4] {
        self.at(self.size.x / 2, self.size.y / 2)
    }
}

fn picture(game: &Embedded, device: &wgpu::Device, queue: &wgpu::Queue) -> Picture {
    let texture = game.texture().expect("a frame was drawn");
    let size = uvec2(texture.width(), texture.height());
    let row = (size.x * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * size.y),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    let to = wgpu::TexelCopyBufferInfo {
        buffer: &buffer,
        layout: wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(row),
            rows_per_image: None,
        },
    };
    encoder.copy_texture_to_buffer(texture.as_image_copy(), to, texture.size());
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = buffer.slice(..).get_mapped_range().unwrap();
    let pixels = bytes
        .chunks_exact(row as usize)
        .flat_map(|r| r[..size.x as usize * 4].chunks_exact(4))
        .map(|p| [p[0], p[1], p[2], p[3]])
        .collect();
    Picture { size, pixels }
}

#[test]
fn an_embedded_game_draws_into_the_hosts_texture_and_follows_its_size() {
    let Some((device, queue, gpu)) = gpu() else {
        return;
    };
    let mut game = Game::new("Embedded", 1, 1).embed(&gpu, 128, 96).unwrap();
    assert!(game.texture().is_none(), "nothing drawn yet");
    let ctx = game.ctx();
    ctx.gfx.clear(Color::BLUE);
    let square = ctx.gfx.load_texture("shape:square");
    game.frame(0.0);
    let [r, _, b, _] = picture(&game, &device, &queue).middle();
    assert!(b > 200 && r < 50, "only the background: red {r}, blue {b}");

    let sprite = ponko::d2::Sprite::new(square).with_color(Color::RED);
    game.resize(300, 200, 2.0);
    let middle_of_view = ponko::d2::Transform::at(game.ctx().window_size() / 2.0);
    game.ctx().world.spawn((middle_of_view, sprite));
    game.frame(0.0);
    let texture = game.texture().unwrap();
    assert_eq!((texture.width(), texture.height()), (300, 200));
    assert_eq!(game.ctx().window_size(), vec2(150.0, 100.0), "in points");
    assert!(game.view().is_some());
    let center = picture(&game, &device, &queue).middle();
    assert!(center[0] > 200 && center[2] < 50, "the sprite: {center:?}");
}

#[test]
fn only_a_step_ticks_the_simulation() {
    let Some((_, _, gpu)) = gpu() else {
        return;
    };
    let mut game = Game::new("Embedded", 1, 1).embed(&gpu, 64, 64).unwrap();
    game.frame(0.5);
    assert_eq!(game.ctx().time.sim_tick(), 0);
    game.step(0.05, 3);
    assert_eq!(game.ctx().time.sim_tick(), 3);
}

#[test]
fn an_embedded_game_plays_in_silence_until_its_host_opens_the_audio() {
    let Some((_, _, gpu)) = gpu() else {
        return;
    };
    let mut game = Game::new("Embedded", 1, 1).embed(&gpu, 16, 16).unwrap();
    let audio = &mut game.ctx().audio;
    let silence = audio.create(8_000, &[0.0; 8_000]);
    let unheard = audio.play(silence);
    assert!(audio.is_playing(unheard));
    game.frame(1.0);
    game.frame(1.0);
    assert!(!game.ctx().audio.is_playing(unheard), "over after its second");
    if cfg!(feature = "audio") {
        // Not opened here: tests leave the sound device alone.
        return;
    }
    game.open_audio();
    let audio = &mut game.ctx().audio;
    let heard = audio.play(silence);
    assert!(audio.is_playing(heard));
}

#[test]
fn debug_shapes_the_host_draws_between_two_frames_show_in_the_next_one_only() {
    let Some((device, queue, gpu)) = gpu() else {
        return;
    };
    let game = Game::new("Embedded", 1, 1).debug_draw(true);
    let mut game = game.embed(&gpu, 64, 64).unwrap();
    game.ctx().gfx.clear(Color::BLUE);
    let camera = &game.ctx().scene3d.camera;
    let (across, side) = (
        camera.position + camera.forward() * 5.0,
        camera.rotation * Vec3::X * 5.0,
    );
    game.ctx()
        .debug
        .line(across - side, across + side, Color::RED)
        .width(9.0)
        .on_top();
    game.frame(0.0);
    let [r, _, b, _] = picture(&game, &device, &queue).middle();
    assert!(r > 200 && b < 50, "the line: red {r}, blue {b}");
    game.frame(0.0);
    let [r, _, b, _] = picture(&game, &device, &queue).middle();
    assert!(b > 200 && r < 50, "only the background: red {r}, blue {b}");
}

#[test]
fn a_ui_panel_in_the_world_is_drawn_and_takes_the_mouse_the_host_hands_on() {
    let Some((device, queue, gpu)) = gpu() else {
        return;
    };
    let mut game = Game::new("Embedded", 1, 1).embed(&gpu, 200, 100).unwrap();
    game.resize(200, 100, 2.0);
    let ctx = game.ctx();
    ctx.scene3d.sky.atmosphere = false;
    ctx.gfx.clear(Color::BLACK);
    ctx.scene3d.camera.position = Vec3::ZERO;
    ctx.scene3d.camera.look_at(Vec3::NEG_Z);
    let (mut panel, model) = ctx.gfx.create_ui_panel(300, 200, vec2(1.5, 1.0));
    let root = panel.ui.root().layout(UiLayout::fill()).id();
    let button = panel.ui.button(root, "").layout(UiLayout::fill()).id();
    panel.ui.push_modeless(root);
    let at = ponko::d3::Transform::at(vec3(0.0, 0.0, -1.5));
    let screen = ctx.world.spawn((at, model, panel));
    game.frame(0.1);
    game.frame(0.1);
    let shown = picture(&game, &device, &queue).middle();
    assert!(shown[..3].iter().any(|&c| c > 20), "the button: {shown:?}");

    // Pressed right as the mouse arrives, then resting on it for a frame, as
    // a hand does it.
    for rests in [false, true] {
        game.ctx().input.feed(InputEvent::MouseMove(vec2(1.0, 1.0)));
        game.frame(0.1);
        game.ctx().input.feed(InputEvent::MouseMove(vec2(50.0, 25.0)));
        if rests {
            game.frame(0.1);
        }
        let mut clicked = false;
        for down in [true, false] {
            game.ctx().input.feed(InputEvent::Mouse(MouseButton::Left, down));
            game.frame(0.1);
            assert!(game.ctx().ui.wants_pointer(), "the game keeps off, held: {down}");
            let panel = game.ctx().world.get_mut::<ponko::d3::UiPanel>(screen).unwrap();
            clicked |= panel.ui.events().any(|e| e.clicked() == Some(button));
        }
        assert!(clicked, "the click reached the panel, rested on it first: {rests}");
    }
}

#[test]
fn a_scene_of_only_particles_is_not_empty() {
    use ponko::d3::{ParticleEmitter, ParticleSettings};
    use ponko::particles::ParticleGradient;
    let Some((device, queue, gpu)) = gpu() else {
        return;
    };
    let mut game = Game::new("Embedded", 1, 1).embed(&gpu, 128, 128).unwrap();
    let ctx = game.ctx();
    ctx.scene3d.sky.atmosphere = false;
    ctx.gfx.clear(Color::BLACK);
    ctx.scene3d.camera.position = vec3(0.0, 0.0, 3.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
    let sparks = ParticleSettings::default()
        .with_rate(200.0)
        .with_burst(100)
        .with_lifetime(5.0, 5.0)
        .with_speed(0.1, 0.5)
        .with_size(0.3, 0.3)
        .with_color_over_life(ParticleGradient::new(vec![(0.0, Color::RED), (1.0, Color::RED)]))
        .with_seed(1);
    ctx.world
        .spawn((ponko::d3::Transform::default(), ParticleEmitter::new(sparks)));
    for _ in 0..5 {
        game.frame(0.1);
    }
    let lit = picture(&game, &device, &queue);
    let lit = lit.pixels.iter().filter(|p| p[0] > 60).count();
    assert!(lit > 100, "{lit} pixels of sparks");
}

#[test]
fn the_whole_ui_shows_at_any_scale_of_the_hosts_screen() {
    let Some((device, queue, gpu)) = gpu() else {
        return;
    };
    let mut game = Game::new("Embedded", 1, 1).embed(&gpu, 400, 300).unwrap();
    game.ctx().gfx.clear(Color::BLUE);
    let ui = &mut game.ctx().ui;
    let desk = ui.desk();
    let window = UiWindowOptions::default().with_size(vec2(120.0, 80.0));
    let window = ui.window(desk, "Corner", window).id();
    let content = game.ctx().ui.window_content(window).unwrap();
    for i in 0..20 {
        game.ctx().ui.label(content, format!("Row {i}"));
    }
    // From one screen to the next, and back.
    for scale in [2.0, 1.5, 1.0, 2.0] {
        game.resize(400, 300, scale);
        let corner = game.ctx().window_size() - vec2(120.0, 80.0);
        let ui = &mut game.ctx().ui;
        let layout = ui.window_layout(window).unwrap().with_position(corner);
        ui.set_window_layout(window, layout);
        game.frame(0.1);
        game.frame(0.1);
        let shown = picture(&game, &device, &queue);
        let last = shown.at(390, 290);
        assert!(last[2] < 200, "the window's lower right corner at {scale}: {last:?}");
        let [_, _, b, _] = shown.at(10, 10);
        assert!(b > 200, "only the background in the other corner");
    }
}
