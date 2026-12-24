//! What a 3D frame of ordinary materials costs, for the custom material
//! inputs (issue #729): materials whose shaders don't opt in must cost
//! nothing more per draw. The scene has 40 materials (half of them with a
//! custom shader without the directive) over 4000 models with shadows; it
//! reports CPU time, GPU time, model draws, bind-group sets and the bytes
//! and calls uploaded per frame. The same file runs before the change.
//! Run explicitly, in release:
//! `cargo test --release --lib --features gpu-tests material_inputs_frame_cost -- --ignored --nocapture`
use super::render_test_support as support;
use super::static_batch_render_test::{BatchRig, RigSetup};
use super::traffic;
use crate::d3::Transform as Transform3D;
use crate::prelude::*;
use crate::render::{MaterialDesc, MeshData, Model};

const SIZE: (u32, u32) = (1280, 720);
const WARM_UP: usize = 30;
const FRAMES: usize = 200;
const ROUNDS: usize = 5;
const MODELS: usize = 4000;
const MESHES: usize = 40;

const SHADER: &str = "
fn surface(s: Surface) -> Surface {
    var out = s;
    out.albedo *= material.custom[0].rgb;
    return out;
}
";

#[derive(Clone, Copy, Default)]
struct Row {
    cpu: f64,
    gpu: Option<f64>,
    draws: u32,
    bind_groups: u32,
    upload_bytes: u64,
    material_bytes: u64,
    writes: u32,
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn run() -> Option<Row> {
    let mut rig = BatchRig::new(RigSetup {
        size: SIZE,
        timestamps: true,
        ..Default::default()
    })?;
    let shader = rig.ctx.gfx.create_shader("tinted", SHADER);
    rig.renderer.create_shader(&rig.gpu.device, "tinted", SHADER).unwrap();
    let meshes: Vec<_> = (0..MESHES)
        .map(|i| {
            let data = if i % 2 == 0 {
                MeshData::cube(0.4)
            } else {
                MeshData::sphere(0.3, 12)
            };
            let shade = 0.3 + 0.7 * (i as f32 / MESHES as f32);
            let mut desc = MaterialDesc::color(Color::rgb(shade, 1.0 - shade * 0.5, 0.6));
            if i % 2 == 1 {
                desc.shader = Some(shader);
                desc.custom[0] = vec4(1.0, 0.9, 0.8, 1.0);
            }
            rig.mesh(&data, desc)
        })
        .collect();
    let side = (MODELS as f32).sqrt().ceil() as usize;
    let extent = side as f32 * 1.5;
    for i in 0..MODELS {
        let at = vec3(
            (i % side) as f32 * 1.5 - extent / 2.0,
            ((i * 7) % 5) as f32 * 0.4,
            -((i / side) as f32) * 1.5,
        );
        rig.ctx
            .world
            .spawn((Transform3D::at(at), Model::new(meshes[i % MESHES])));
    }
    rig.ctx.scene3d.camera.far = extent * 2.0;
    rig.ctx.scene3d.lighting.shadows = true;
    rig.ctx.scene3d.lighting.shadow_distance = extent * 0.5;
    let start = vec3(-extent / 2.0 - 2.0, 6.0, 2.0);
    let ahead = (vec3(0.0, 0.0, -extent / 2.0) - start).normalize();
    let step = |rig: &mut BatchRig, frame: usize| {
        rig.ctx.scene3d.camera.position = start + ahead * (frame as f32 * 0.02);
        rig.ctx.scene3d.camera.look_at(rig.ctx.scene3d.camera.position + ahead);
        rig.frame()
    };
    for frame in 0..WARM_UP {
        step(&mut rig, frame);
    }
    traffic::take();
    traffic::take_writes();
    let (mut cpu, mut gpu) = (Vec::new(), Vec::new());
    let mut row = Row::default();
    let mut read = rig.timer.as_ref().map_or(0, |t| t.frames_read);
    for i in 0..FRAMES {
        let cost = step(&mut rig, WARM_UP + i);
        cpu.push(cost.prepare_ms + cost.record_ms + cost.submit_ms);
        row.draws = cost.changes.draws;
        row.bind_groups = cost.changes.bind_groups;
        if let Some(timer) = rig.timer.as_ref().filter(|t| t.frames_read != read) {
            read = timer.frames_read;
            gpu.push(timer.last_frame.iter().map(|p| f64::from(p.ms)).sum::<f64>());
        }
    }
    let uploads = traffic::take();
    let writes: u32 = traffic::take_writes().iter().sum();
    let frames = FRAMES as u64;
    row.upload_bytes = (uploads.instances
        + uploads.sprites
        + uploads.static_batches
        + uploads.uniforms
        + uploads.lights
        + uploads.materials
        + uploads.skins
        + uploads.meshes
        + uploads.textures
        + uploads.other)
        / frames;
    row.material_bytes = uploads.materials / frames;
    row.writes = writes / FRAMES as u32;
    row.cpu = median(&mut cpu);
    row.gpu = (!gpu.is_empty()).then(|| median(&mut gpu));
    Some(row)
}

#[test]
#[ignore = "requires a GPU; run explicitly in release for numbers"]
fn material_inputs_frame_cost() {
    let Some(probe) = BatchRig::new(RigSetup::default()) else {
        return;
    };
    println!(
        "adapter: {}; {}x{}; {MODELS} models of {MESHES} meshes and materials (half with a custom shader without the inputs directive); {WARM_UP} warm-up + {FRAMES} frames, best of {ROUNDS} runs' medians",
        support::describe_adapter(&probe.gpu.info),
        SIZE.0,
        SIZE.1,
    );
    drop(probe);
    let mut best: Option<Row> = None;
    for _ in 0..ROUNDS {
        let Some(row) = run() else {
            return;
        };
        best = Some(match best {
            None => row,
            Some(b) => Row {
                cpu: b.cpu.min(row.cpu),
                gpu: b.gpu.zip(row.gpu).map(|(a, b)| a.min(b)),
                ..row
            },
        });
    }
    let row = best.unwrap();
    println!(
        "| CPU ms | GPU ms | model draws | bind-group sets | upload bytes/frame | material bytes/frame | upload calls/frame |"
    );
    println!("|---:|---:|---:|---:|---:|---:|---:|");
    println!(
        "| {:.3} | {} | {} | {} | {} | {} | {} |",
        row.cpu,
        row.gpu.map_or("n/a".to_owned(), |g| format!("{g:.3}")),
        row.draws,
        row.bind_groups,
        row.upload_bytes,
        row.material_bytes,
        row.writes,
    );
}
