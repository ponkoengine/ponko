//! Texture compute passes on GPUs without compute shaders (WebGL2), where
//! the engine runs them as fragment passes (`gpu3d/compute_fragment.rs`),
//! through a game's own frames on the offscreen renderer:
//!
//! - a diffusion simulation gives the same texels on a device with
//!   WebGL2's limits (the fragment path) as a CPU reference that rounds to
//!   16-bit floats each step, and as the compute path where the adapter has
//!   compute shaders. Tolerance: [`TOLERANCE`] per channel, four 16-bit
//!   steps at 1.0. Negative controls: the reference one step further, and
//!   the reference upside down, are both far outside it.
//! - a pass reading what it writes (`cell_at` of its own target) sees the
//!   old values, and a later pass on the same target sees the new ones.
//! - mipmapped targets get their levels, and the readback reads the result.
//! - what can't run as a fragment pass is an error naming it there.
//!
//! Under `PONKO_GPU_TIER=webgl2` every device is a WebGL2 one, so the
//! compute path comparison is skipped and the rest runs as here. Skips
//! without a GPU.
use super::render_test_support::{TestGpu, available, gpu, gpu_with};
use crate::prelude::*;
use crate::render::{ComputePass, GpuFeature, MaterialDesc, RenderTarget};
use crate::time::FrameTiming;

/// The most a texel may differ between two paths or from the reference:
/// four 16-bit float steps at 1.0 (the GPU's arithmetic may fuse and order
/// operations differently from the CPU's before each rounding). One step of
/// the simulation more moves texels by about 0.03.
const TOLERANCE: f32 = 4e-3;

/// The target: wider than tall, so a transposed or flipped result shows.
const WIDTH: usize = 40;
const HEIGHT: usize = 24;
/// Where the hot square starts, off center in both directions.
const SEED: (i32, i32) = (9, 5);
/// Diffusion steps after the seeding frame.
const STEPS: usize = 12;

/// Heat spreading on a grid. While `material.custom[0].x` is set it seeds a
/// 5 x 5 square at `SEED` (a different value per channel); then each frame
/// moves every texel a fifth of the way toward its neighbours' sum, the
/// edges clamped (`cell_at`). While `material.custom[0].y` is set it holds.
const DIFFUSE: &str = "
fn compute(c: Cell) -> vec4<f32> {
    if material.custom[0].y > 0.0 {
        return c.value;
    }
    if material.custom[0].x > 0.0 {
        let d = c.pixel - vec2<i32>(9, 5);
        let inside = d.x >= 0 && d.y >= 0 && d.x < 5 && d.y < 5;
        return select(vec4<f32>(0.0), vec4<f32>(1.0, 0.5, 0.25, 1.0), inside);
    }
    let around = cell_at(c.pixel + vec2<i32>(1, 0)) + cell_at(c.pixel - vec2<i32>(1, 0))
        + cell_at(c.pixel + vec2<i32>(0, 1)) + cell_at(c.pixel - vec2<i32>(0, 1));
    return c.value + 0.2 * (around - 4.0 * c.value);
}";

/// A device with WebGL2's limits: no compute shaders, no storage.
pub(super) fn webgl2() -> Option<TestGpu> {
    gpu_with(|_| {
        Ok(wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_webgl2_defaults(),
            ..Default::default()
        })
    })
}

/// A game on `gpu`'s offscreen renderer (as `readback_render_test`).
pub(super) fn game_on(gpu: TestGpu) -> Ctx {
    let mut ctx = Ctx::new(1.0 / 60.0, vec2(32.0, 32.0));
    ctx.audio.headless = true;
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;
    ctx.gfx.renderer = Some(super::gpu::Renderer::offscreen(gpu, (32, 32)));
    ctx
}

/// One frame.
pub(super) fn frame(ctx: &mut Ctx) {
    ctx.begin_frame(FrameTiming {
        dt: 1.0 / 60.0,
        seconds: 1.0 / 60.0,
        fixed_steps: 0,
        alpha: 0.0,
        game: 1.0 / 60.0,
    });
    ctx.render_frame();
}

/// Reads all of `target` back (asked while its passes hold it, so it is the
/// state they left).
pub(super) fn read_all(ctx: &mut Ctx, target: RenderTarget) -> Vec<Vec4> {
    let size = uvec2(target.width(), target.height());
    let read = ctx.gfx.read_render_target(target, UVec2::ZERO, size);
    ctx.render_frame();
    for _ in 0..30 {
        ctx.begin_frame(FrameTiming {
            dt: 1.0 / 60.0,
            seconds: 1.0 / 60.0,
            fixed_steps: 0,
            alpha: 0.0,
            game: 1.0 / 60.0,
        });
        if let Some(answer) = ctx.gfx.readback(read) {
            return answer.expect("a render target read works on every GPU").to_vec();
        }
        ctx.render_frame();
    }
    panic!("no answer in 30 frames");
}

#[test]
fn a_fragment_compute_reload_reports_an_unsupported_buffer_replacement() {
    let Some(gpu) = webgl2() else { return };
    let mut ctx = game_on(gpu);
    let target = ctx.gfx.create_render_target(2, 2);
    let source = "fn compute(c: Cell) -> vec4<f32> { return vec4<f32>(0.5); }";
    let compute = ctx.gfx.try_create_compute("reload test", source).unwrap();
    ctx.scene3d.passes.compute.push(ComputePass::new(compute, target));
    assert!(
        read_all(&mut ctx, target)
            .iter()
            .all(|&pixel| pixel == Vec4::splat(0.5))
    );

    let replacement = "fn update(i: u32) { items[i] = vec4<f32>(1.0); }";
    let result = ctx.gfx.reload_compute(compute.id, "reload test", replacement);
    let err = result.expect_err("the GPU cannot run the replacement");
    assert!(err.contains("storage buffers"), "{err}");
}

/// Runs the diffusion on `gpu`: the seeding frame, `STEPS` more, then the
/// target's texels.
fn simulate(gpu: TestGpu) -> Vec<Vec4> {
    let mut ctx = game_on(gpu);
    let heat = ctx.gfx.create_render_target(WIDTH as u32, HEIGHT as u32);
    let diffuse = ctx.gfx.try_create_compute("diffuse", DIFFUSE).expect("portable");
    let seed =
        ctx.gfx
            .create_material(MaterialDesc::default().with_custom([Vec4::X, Vec4::ZERO, Vec4::ZERO, Vec4::ZERO]));
    ctx.scene3d
        .passes
        .compute
        .push(ComputePass::new(diffuse, heat).with_material(seed));
    frame(&mut ctx);
    ctx.gfx.update_material(seed, MaterialDesc::default());
    for _ in 0..STEPS {
        frame(&mut ctx);
    }
    ctx.gfx.update_material(
        seed,
        MaterialDesc::default().with_custom([Vec4::Y, Vec4::ZERO, Vec4::ZERO, Vec4::ZERO]),
    );
    read_all(&mut ctx, heat)
}

/// The diffusion on the CPU, rounding to 16-bit floats after each step as
/// the target does: `steps` steps after seeding.
fn reference(steps: usize) -> Vec<Vec4> {
    let round = |v: Vec4| Vec4::from_array(v.to_array().map(|x| half::f16::from_f32(x).to_f32()));
    let mut grid: Vec<Vec4> = (0..WIDTH * HEIGHT)
        .map(|i| {
            let (x, y) = ((i % WIDTH) as i32 - SEED.0, (i / WIDTH) as i32 - SEED.1);
            let inside = (0..5).contains(&x) && (0..5).contains(&y);
            if inside {
                Vec4::new(1.0, 0.5, 0.25, 1.0)
            } else {
                Vec4::ZERO
            }
        })
        .collect();
    for _ in 0..steps {
        let at = |g: &[Vec4], x: i32, y: i32| {
            g[y.clamp(0, HEIGHT as i32 - 1) as usize * WIDTH + x.clamp(0, WIDTH as i32 - 1) as usize]
        };
        grid = (0..WIDTH * HEIGHT)
            .map(|i| {
                let (x, y) = ((i % WIDTH) as i32, (i / WIDTH) as i32);
                let value = grid[i];
                let around = at(&grid, x + 1, y) + at(&grid, x - 1, y) + at(&grid, x, y + 1) + at(&grid, x, y - 1);
                round(value + 0.2 * (around - 4.0 * value))
            })
            .collect();
    }
    grid
}

/// The largest per-channel difference between two grids.
fn largest_difference(a: &[Vec4], b: &[Vec4]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(a, b)| (*a - *b).abs().max_element())
        .fold(0.0, f32::max)
}

#[test]
fn a_diffusion_gives_the_same_texels_as_fragments_as_with_compute_shaders() {
    let expected = reference(STEPS);
    // The negative controls: one step further, and upside down, are far
    // outside the tolerance, so the comparisons below can fail.
    let further = largest_difference(&reference(STEPS + 1), &expected);
    let flipped: Vec<Vec4> = (0..WIDTH * HEIGHT)
        .map(|i| expected[(HEIGHT - 1 - i / WIDTH) * WIDTH + i % WIDTH])
        .collect();
    let flipped = largest_difference(&flipped, &expected);
    eprintln!("reference: one step further differs by {further}, upside down by {flipped}");
    assert!(further > 5.0 * TOLERANCE && flipped > 5.0 * TOLERANCE);
    // The heat spread: texels well outside the seeded square are warm.
    assert!(expected[(SEED.1 as usize + 2) * WIDTH + SEED.0 as usize + 9].x > 0.01);

    let Some(downlevel) = webgl2() else { return };
    assert!(
        !available(&downlevel.device, GpuFeature::Compute),
        "WebGL2's limits have no compute shaders"
    );
    let fragments = simulate(downlevel);
    let off = largest_difference(&fragments, &expected);
    eprintln!("as fragments: differs from the reference by at most {off} (tolerance {TOLERANCE})");
    assert!(off <= TOLERANCE, "as fragments, {off} off the reference");

    let Some(device) = gpu() else { return };
    if !available(&device.device, GpuFeature::Compute) {
        eprintln!("no compute shaders on this device (forced tier): compared with the reference only");
        return;
    }
    let computed = simulate(device);
    let off_compute = largest_difference(&computed, &expected);
    let between = largest_difference(&computed, &fragments);
    eprintln!("with compute shaders: {off_compute} off the reference, {between} off the fragment path");
    assert!(
        off_compute <= TOLERANCE,
        "with compute shaders, {off_compute} off the reference"
    );
    assert!(between <= TOLERANCE, "the two paths differ by {between}");
}

#[test]
fn as_fragments_a_pass_reads_the_old_values_and_the_next_pass_the_new() {
    let Some(gpu) = webgl2() else { return };
    let mut ctx = game_on(gpu);
    let target = ctx.gfx.create_render_target(8, 4);
    // Each texel becomes its left neighbour plus one: reading values this
    // pass already wrote would add more than one per pass.
    // It holds while `material.custom[0].x` is set.
    let shift = ctx.gfx.create_compute(
        "shift",
        "fn compute(c: Cell) -> vec4<f32> {
            if material.custom[0].x > 0.0 { return c.value; }
            return cell_at(c.pixel - vec2<i32>(1, 0)) + vec4<f32>(1.0, 0.0, 0.0, 0.0);
        }",
    );
    let hold = ctx.gfx.create_material(MaterialDesc::default());
    ctx.scene3d
        .passes
        .compute
        .push(ComputePass::new(shift, target).with_material(hold));
    ctx.scene3d
        .passes
        .compute
        .push(ComputePass::new(shift, target).with_material(hold));
    frame(&mut ctx);
    ctx.gfx.update_material(
        hold,
        MaterialDesc::default().with_custom([Vec4::X, Vec4::ZERO, Vec4::ZERO, Vec4::ZERO]),
    );
    let texels = read_all(&mut ctx, target);
    // Two passes: 2 everywhere (the left edge clamps to itself).
    let reds: Vec<f32> = texels.iter().map(|t| t.x).collect();
    eprintln!("after two shifting passes: {reds:?}");
    assert!(reds.iter().all(|&r| (r - 2.0).abs() < 1e-3), "{reds:?}");
}

#[test]
fn as_fragments_a_mipmapped_target_gets_its_levels() {
    let Some(gpu) = webgl2() else { return };
    let mut ctx = game_on(gpu);
    let target = ctx.gfx.create_mipmapped_render_target(16, 16);
    let fill = ctx.gfx.create_compute(
        "fill",
        "fn compute(c: Cell) -> vec4<f32> { return vec4<f32>(0.0, 0.75, 0.0, 1.0); }",
    );
    ctx.scene3d.passes.compute.push(ComputePass::new(fill, target));
    frame(&mut ctx);
    frame(&mut ctx);
    let renderer = ctx.gfx.renderer.as_ref().expect("an offscreen renderer");
    let green = |level: u32| {
        let (bytes, _, _) = renderer
            .read_texture_level(target.texture().id, level)
            .expect("a level of the target");
        half::f16::from_le_bytes([bytes[2], bytes[3]]).to_f32()
    };
    let (top, smallest) = (green(0), green(4));
    eprintln!("green at level 0: {top}, at level 4 (1 x 1): {smallest}");
    assert!((top - 0.75).abs() < 1e-3 && (smallest - 0.75).abs() < 1e-3);
    // The negative control: a mipmapped target nothing writes stays black.
    let untouched = ctx.gfx.create_mipmapped_render_target(16, 16);
    frame(&mut ctx);
    let renderer = ctx.gfx.renderer.as_ref().expect("an offscreen renderer");
    let (bytes, _, _) = renderer.read_texture_level(untouched.texture().id, 4).unwrap();
    assert_eq!(half::f16::from_le_bytes([bytes[2], bytes[3]]).to_f32(), 0.0);
}

#[test]
fn what_cant_run_as_fragments_is_an_error_naming_it() {
    let Some(gpu) = webgl2() else { return };
    let mut ctx = game_on(gpu);
    for (construct, body) in [
        ("workgroupBarrier", "workgroupBarrier(); return c.value;"),
        (
            "textureSample",
            "return textureSample(base_texture, material_sampler, c.uv);",
        ),
        ("discard", "if c.value.x > 0.5 { discard; } return c.value;"),
        ("dpdx", "return vec4<f32>(dpdx(c.uv.x));"),
    ] {
        let source = format!("fn compute(c: Cell) -> vec4<f32> {{ {body} }}");
        let err = ctx.gfx.try_create_compute(construct, &source).unwrap_err();
        let message = err.to_string();
        eprintln!("{construct}: {message}");
        assert_eq!(err.kind(), ErrorKind::Shader);
        assert!(message.contains(&format!("`{construct}`")), "{message}");
        assert!(message.contains("WebGL2"), "{message}");
    }
    // The negative control: the portable ways of doing the same compile.
    ctx.gfx
        .try_create_compute(
            "portable",
            "fn compute(c: Cell) -> vec4<f32> { return textureSampleLevel(base_texture, material_sampler, c.uv, 0.0) + cell_at(c.pixel + vec2<i32>(1, 0)) - c.value; }",
        )
        .expect("portable code runs as a fragment pass");
}

#[test]
fn without_storage_a_buffer_pass_is_made_and_skipped() {
    let Some(gpu) = webgl2() else { return };
    let mut ctx = game_on(gpu);
    let buffer = ctx.gfx.create_gpu_buffer(4, &[]);
    let fill = ctx
        .gfx
        .try_create_compute("fill", "fn update(i: u32) { items[i] = vec4<f32>(1.0); }")
        .expect("made, so the same game runs");
    ctx.scene3d.passes.compute.push(ComputePass::for_buffer(fill, buffer));
    // A texture pass next to it still runs.
    let target = ctx.gfx.create_render_target(2, 2);
    let one = ctx
        .gfx
        .create_compute("one", "fn compute(c: Cell) -> vec4<f32> { return vec4<f32>(1.0); }");
    ctx.scene3d.passes.compute.push(ComputePass::new(one, target));
    frame(&mut ctx);
    ctx.scene3d.passes.compute.clear();
    assert_eq!(read_all(&mut ctx, target), [Vec4::ONE; 4]);
}
