//! A GPU that stops while a game runs: what the game is told, that nothing
//! panics on the way, and how the run ends. The device is lost for real
//! (`Device::destroy`), under a game drawn offscreen by the loop's own steps.
use std::sync::Arc;

use super::gpu_loss::Loss;
use super::render_test_support as support;
use super::traffic::{Counted as _, Upload};

/// What the driver reports when an allocation fails, worded by wgpu.
#[derive(Debug)]
struct Refused;

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("In Device::create_texture, label = 'sun shadow map'")
    }
}

impl std::error::Error for Refused {}

fn out_of_memory() -> wgpu::Error {
    wgpu::Error::OutOfMemory {
        source: Box::new(Refused),
    }
}

fn lose(device: &wgpu::Device) {
    device.destroy();
    // The device's callback runs in the next poll.
    let _ = device.poll(wgpu::PollType::wait_indefinitely());
}

#[test]
fn a_destroyed_device_is_lost_with_its_reason_and_one_that_is_dropped_is_not() {
    let Some(gpu) = support::gpu() else {
        return;
    };
    let kept = Arc::new(Loss::default());
    kept.watch(&gpu.device);
    assert_eq!(kept.why(), None);
    lose(&gpu.device);
    let why = kept.why().expect("the callback ran");
    assert!(why.contains("the GPU device was destroyed"), "{why}");

    let Some(gpu) = support::gpu() else {
        return;
    };
    let quiet = Arc::new(Loss::default());
    quiet.watch(&gpu.device);
    drop(gpu);
    assert!(!quiet.is_lost(), "a game that ends drops its device: no news");
}

#[test]
fn a_refused_call_names_the_resource() {
    let Some(gpu) = support::gpu() else {
        return;
    };
    let loss = Arc::new(Loss::default());
    loss.watch(&gpu.device);
    let make = || {
        gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("grass blades"),
            size: gpu.device.limits().max_buffer_size + 4,
            usage: wgpu::BufferUsages::VERTEX,
            mapped_at_creation: false,
        })
    };
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(make)).expect_err("a bug stops the game");
    let message = panic.downcast_ref::<String>().expect("a message");
    assert!(
        message.starts_with("ponko: the GPU refused Device::create_buffer, label = 'grass blades'"),
        "{message}"
    );
    assert!(!loss.is_lost(), "the device is fine");
}

#[test]
fn buffers_can_be_made_on_a_lost_device_without_a_panic() {
    let Some(gpu) = support::gpu() else {
        return;
    };
    let loss = Arc::new(Loss::default());
    loss.watch(&gpu.device);
    let make = |contents: &[u8]| {
        gpu.device
            .uploading(Upload::Meshes)
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mesh"),
                contents,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_SRC,
            })
    };
    let live = make(&[1, 2, 3, 4, 5]);
    assert_eq!(live.size(), 8, "whole words");
    lose(&gpu.device);
    make(&[1, 2, 3, 4, 5]);
    make(&[]);
}

/// Games drawn offscreen on the engine's own device.
#[cfg(feature = "bench-internals")]
mod in_a_game {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;
    use crate::d3::Transform as Transform3D;
    use crate::error::{Error, ErrorKind};
    use crate::prelude::*;
    use crate::render::{MeshData, Model};
    use crate::window::WindowEvent;

    /// What one frame's systems saw: the messages of the losses.
    type Seen = Rc<RefCell<Vec<Vec<String>>>>;

    fn losses(events: &[WindowEvent]) -> Vec<String> {
        let reason = |event: &WindowEvent| match event {
            WindowEvent::GpuLost(why) => Some(why.clone()),
            _ => None,
        };
        events.iter().filter_map(reason).collect()
    }

    /// Runs up to ten frames; `during` runs in each, after the reader, with
    /// its number (from 1). `None`: no GPU here.
    fn play(mut during: impl FnMut(&mut Ctx, usize) + 'static) -> Option<(Vec<Vec<String>>, Result<(), Error>)> {
        let seen = Seen::default();
        let log = seen.clone();
        let ended = Game::new("gpu loss", 64, 64)
            .headless_frames(true)
            .draw_offscreen(true)
            .system(move |ctx: &mut Ctx| {
                let lost = losses(ctx.events.read::<WindowEvent>());
                log.borrow_mut().push(lost);
                let frame = log.borrow().len();
                during(ctx, frame);
            })
            .try_run_headless_with(10, |ctx| {
                let mesh = ctx.gfx.create_plain_mesh(&MeshData::cube(1.0));
                ctx.world.spawn((Transform3D::default(), Model::new(mesh)));
                ctx.scene3d.camera.position = vec3(0.0, 1.0, 3.0);
                ctx.scene3d.camera.look_at(Vec3::ZERO);
            })
            .map(|_| ());
        if let Err(error) = &ended
            && error.kind() == ErrorKind::Unsupported
        {
            support::skip(error);
            return None;
        }
        let seen = seen.borrow().clone();
        Some((seen, ended))
    }

    fn renderer(ctx: &Ctx) -> &crate::render::Renderer {
        ctx.gfx.renderer.as_ref().expect("an offscreen renderer")
    }

    /// Makes a texture, a mesh and a draw, as a game that doesn't know yet.
    fn use_the_gpu(ctx: &mut Ctx) {
        let texture = ctx.gfx.create_texture(2, 2, &[255; 16]);
        ctx.gfx.draw(texture, vec2(1.0, 1.0));
        let mesh = ctx.gfx.create_plain_mesh(&MeshData::cube(2.0));
        ctx.world.spawn((Transform3D::default(), Model::new(mesh)));
    }

    #[test]
    fn a_lost_device_gives_the_game_one_more_frame_then_ends_the_run_with_the_reason() {
        let Some((seen, ended)) = play(|ctx, frame| {
            if frame == 3 {
                lose(renderer(ctx).device());
            }
            if frame >= 3 {
                use_the_gpu(ctx);
            }
        }) else {
            return;
        };
        assert_eq!(seen.len(), 4, "the frame that lost it, and one to act on it: {seen:?}");
        assert!(seen[..3].iter().all(Vec::is_empty), "{seen:?}");
        assert_eq!(seen[3].len(), 1, "told once: {seen:?}");
        let error = ended.expect_err("the run ends with an error");
        assert_eq!(error.kind(), ErrorKind::GpuLost);
        assert_eq!(error.message(), seen[3][0], "the event and the error say the same");
        assert!(error.message().contains("the GPU device was destroyed"), "{error}");
    }

    #[test]
    fn a_game_that_quits_when_the_gpu_is_lost_ends_without_an_error() {
        let Some((seen, ended)) = play(|ctx, frame| {
            if frame == 2 {
                lose(renderer(ctx).device());
            }
            if !losses(ctx.events.peek::<WindowEvent>()).is_empty() {
                ctx.quit();
            }
        }) else {
            return;
        };
        assert_eq!(seen.len(), 3, "{seen:?}");
        assert_eq!(ended, Ok(()));
    }

    #[test]
    fn running_out_of_gpu_memory_ends_the_run_naming_the_resource() {
        let Some((seen, ended)) = play(|ctx, frame| {
            if frame == 2 {
                renderer(ctx).loss().uncaptured(&out_of_memory());
                use_the_gpu(ctx);
            }
        }) else {
            return;
        };
        assert_eq!(seen.len(), 3, "{seen:?}");
        let error = ended.expect_err("the run ends with an error");
        assert_eq!(error.kind(), ErrorKind::GpuLost);
        assert!(
            error
                .message()
                .contains("the GPU ran out of memory in Device::create_texture, label = 'sun shadow map'"),
            "{error}"
        );
    }

    #[test]
    fn a_game_whose_gpu_works_hears_of_no_loss() {
        let Some((seen, ended)) = play(|ctx, _| use_the_gpu(ctx)) else {
            return;
        };
        assert_eq!(seen.len(), 10);
        assert!(seen.iter().all(Vec::is_empty), "{seen:?}");
        assert_eq!(ended, Ok(()));
    }
}

#[test]
fn a_lack_of_memory_is_the_reason_given_even_when_the_driver_drops_the_device_for_it() {
    let loss = Loss::default();
    loss.lose("the GPU device was lost (Out of memory)".to_owned());
    loss.uncaptured(&out_of_memory());
    let why = loss.why().expect("lost");
    assert!(why.contains("'sun shadow map'"), "{why}");
    loss.lose("later news".to_owned());
    assert_eq!(loss.why().as_deref(), Some(why.as_str()), "the first cause is kept");
}

#[test]
fn errors_that_follow_a_loss_do_not_panic() {
    let loss = Loss::default();
    loss.lose("gone".to_owned());
    loss.uncaptured(&wgpu::Error::Validation {
        source: Box::new(Refused),
        description: "made of a dead buffer".to_owned(),
    });
    assert_eq!(loss.why().as_deref(), Some("gone"));
}
