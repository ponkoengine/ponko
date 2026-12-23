//! A game drawn inside another program: its frames land in a texture of
//! the host's device. Skipped where there is no GPU.
#![cfg(all(feature = "embed", feature = "3d"))]

use ponko::embed::{self, Embedded, Gpu, wgpu};
use ponko::prelude::*;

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

/// The pixel at the middle of the last frame.
fn middle(game: &Embedded, device: &wgpu::Device, queue: &wgpu::Queue) -> [u8; 4] {
    let texture = game.texture().expect("a frame was drawn");
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    let mut from = texture.as_image_copy();
    from.origin = wgpu::Origin3d {
        x: texture.width() / 2,
        y: texture.height() / 2,
        z: 0,
    };
    let to = wgpu::TexelCopyBufferInfo {
        buffer: &buffer,
        layout: wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(256),
            rows_per_image: None,
        },
    };
    let one = wgpu::Extent3d {
        width: 1,
        height: 1,
        depth_or_array_layers: 1,
    };
    encoder.copy_texture_to_buffer(from, to, one);
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = buffer.slice(..).get_mapped_range().unwrap();
    [bytes[0], bytes[1], bytes[2], bytes[3]]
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
    let [r, _, b, _] = middle(&game, &device, &queue);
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
    let center = middle(&game, &device, &queue);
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
fn an_embedded_game_is_heard_only_once_its_host_opens_the_audio() {
    let Some((_, _, gpu)) = gpu() else {
        eprintln!("no GPU: skipped");
        return;
    };
    let mut game = Game::new("Embedded", 1, 1).embed(&gpu, 16, 16).unwrap();
    let audio = &mut game.ctx().audio;
    let silence = audio.create(8_000, &[0.0; 8_000]);
    let dropped = audio.play(silence);
    if cfg!(feature = "audio") {
        // Not opened here: tests leave the sound device alone.
        assert!(!audio.is_playing(dropped));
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
    let [r, _, b, _] = middle(&game, &device, &queue);
    assert!(r > 200 && b < 50, "the line: red {r}, blue {b}");
    game.frame(0.0);
    let [r, _, b, _] = middle(&game, &device, &queue);
    assert!(b > 200 && r < 50, "only the background: red {r}, blue {b}");
}
