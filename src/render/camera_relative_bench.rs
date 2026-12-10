//! What camera-relative rendering costs a frame of the effects it covers:
//! particles (moving), ribbons, trails, 3D text, debug lines and labels,
//! screen-space reflections and ambient occlusion, 200 km from zero, the
//! camera swinging sideways across a line of the render origin's grid. A full
//! game frame (`Ctx::render_frame`: collecting, preparing, recording and
//! submitting) is timed on the CPU, then the GPU is waited for. No window
//! is opened. Run explicitly, in release:
//! `cargo test --release --lib --features 3d camera_relative_frame_benchmark -- --ignored --nocapture`
use super::render_test_support as support;
use crate::d3::{Line as Line3D, ParticleEmitter, ParticleSettings, Text as Text3D, Trail, Transform as Transform3D};
use crate::prelude::*;
use crate::render::{MaterialDesc, MeshData};

const SIZE: (u32, u32) = (1280, 720);
const WARM_UP: usize = 60;
const FRAMES: usize = 600;
/// Each row is measured this many times; the best medians are kept.
const ROUNDS: usize = 3;
/// On a line of the render origin's grid (x = 195.5 × 1,024 m).
const FAR: Vec3 = Vec3::new(200_192.0, 0.0, -150_016.0);
const DT: f32 = 1.0 / 60.0;

/// Medians and 95th percentiles of a run, in milliseconds.
#[derive(Clone, Copy)]
struct Row {
    cpu: f64,
    cpu_p95: f64,
    frame: f64,
    frame_p95: f64,
}

fn percentile(values: &mut [f64], p: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    values[((values.len() - 1) as f64 * p).round() as usize]
}

fn run(relative: bool) -> Option<Row> {
    let gpu = support::gpu()?;
    let device = gpu.device.clone();
    let mut ctx = crate::ctx::Ctx::new(1.0 / 60.0, glam::Vec2::new(SIZE.0 as f32, SIZE.1 as f32));
    ctx.audio.headless = true;
    ctx.gfx.renderer = Some(super::gpu::Renderer::offscreen(gpu, SIZE));
    ctx.gfx.set_camera_relative(relative);
    ctx.scene3d.post.anti_aliasing = crate::render::AntiAliasing::Taa;
    ctx.scene3d.post.ssr = 0.5;
    ctx.scene3d.post.ambient_occlusion.enabled = true;
    ctx.scene3d.lighting.shadows = true;
    let floor = ctx.gfx.create_material(MaterialDesc {
        color: Color::rgb(0.6, 0.6, 0.65),
        roughness: 0.2,
        metallic: 0.5,
        ..Default::default()
    });
    let ground = ctx.gfx.create_mesh(&MeshData::plane(400.0), floor);
    ctx.world.spawn((Transform3D::at(FAR), Model::new(ground)));
    // 64 emitters of up to 512 moving particles.
    for i in 0..64 {
        let at = FAR + vec3((i % 8) as f32 * 6.0 - 21.0, 0.5, -((i / 8) as f32) * 6.0);
        let settings = ParticleSettings {
            rate: 256.0,
            lifetime: (1.5, 2.0),
            max_particles: 512,
            seed: i as u64 + 1,
            ..Default::default()
        };
        ctx.world.spawn((Transform3D::at(at), ParticleEmitter::new(settings)));
    }
    // 64 trails behind entities flying in circles, 64 ribbons, 64 texts.
    let trails: Vec<_> = (0..64)
        .map(|i| {
            let mut trail = Trail::new(1.0, 0.1);
            trail.max_points = 64;
            ctx.world.spawn((Transform3D::at(FAR), trail))
        })
        .collect();
    for i in 0..64 {
        let at = FAR + vec3((i % 8) as f32 * 6.0 - 21.0, 2.0, -((i / 8) as f32) * 6.0 - 3.0);
        let points: Vec<Vec3> = (0..16)
            .map(|k| vec3(k as f32 * 0.25, (k as f32 * 0.7).sin() * 0.5, 0.0))
            .collect();
        ctx.world.spawn((
            Transform3D::at(at),
            Line3D::new(points, 0.05, Color::rgb(0.3, 0.8, 1.0)),
        ));
        ctx.world.spawn((
            Transform3D::at(at + vec3(0.0, 1.0, 0.0)),
            Text3D {
                size: 0.4,
                billboard: true,
                ..Text3D::new(format!("label {i}"))
            },
        ));
    }
    let mut times = (Vec::new(), Vec::new());
    for frame in 0..WARM_UP + FRAMES {
        let t = frame as f32 * DT;
        ctx.world
            .query::<(&mut ParticleEmitter, &Transform3D)>()
            .for_each(|(e, at)| e.update(DT, at));
        for (k, &e) in trails.iter().enumerate() {
            let turn = t * 2.0 + k as f32;
            let at = FAR
                + vec3(
                    (k % 8) as f32 * 6.0 - 21.0 + turn.cos(),
                    1.0,
                    -((k / 8) as f32) * 6.0 + turn.sin(),
                );
            if let Some(mut tr) = ctx.world.get_mut::<Transform3D>(e) {
                tr.position = at;
            }
            if let Some(mut trail) = ctx.world.get_mut::<Trail>(e) {
                trail.update(DT, at);
            }
        }
        let debug = &mut ctx.debug;
        debug.set_enabled(true);
        for k in 0..256 {
            let a = FAR + vec3((k % 16) as f32 * 3.0 - 24.0, 0.1, -((k / 16) as f32) * 3.0);
            debug.line(a, a + vec3(2.0, 1.0, 0.0), Color::GREEN);
        }
        for k in 0..16 {
            debug.text(FAR + vec3(k as f32 * 3.0 - 24.0, 3.0, -6.0), "debug", Color::WHITE);
        }
        ctx.gfx.frame3d.debug_lines.clear();
        ctx.hand_over_debug_draw();
        // Swinging 20 m either side of the line: the render origin moves
        // twice every 6 s.
        let mut camera = ctx.scene3d.camera;
        camera.position = FAR + vec3((t * 1.05).sin() * 20.0, 6.0, 12.0);
        camera.look_at(camera.position + vec3(0.0, -4.0, -12.0));
        camera.far = 300.0;
        ctx.scene3d.camera = camera;
        let start = std::time::Instant::now();
        ctx.render_frame();
        let cpu = start.elapsed();
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        let all = start.elapsed();
        if frame >= WARM_UP {
            times.0.push(cpu.as_secs_f64() * 1e3);
            times.1.push(all.as_secs_f64() * 1e3);
        }
    }
    let (mut cpu, mut frame) = times;
    Some(Row {
        cpu: percentile(&mut cpu, 0.5),
        cpu_p95: percentile(&mut cpu, 0.95),
        frame: percentile(&mut frame, 0.5),
        frame_p95: percentile(&mut frame, 0.95),
    })
}

#[test]
#[ignore = "a benchmark: run it in release with --ignored --nocapture"]
fn camera_relative_frame_benchmark() {
    for relative in [false, true] {
        let mut best: Option<Row> = None;
        for _ in 0..ROUNDS {
            let Some(row) = run(relative) else {
                return;
            };
            if best.is_none_or(|b| row.frame < b.frame) {
                best = Some(row);
            }
        }
        let r = best.expect("measured above");
        eprintln!(
            "camera-relative {}: CPU {:.3} ms (p95 {:.3}), CPU + GPU {:.3} ms (p95 {:.3})",
            if relative { "on " } else { "off" },
            r.cpu,
            r.cpu_p95,
            r.frame,
            r.frame_p95
        );
    }
}
