//! Pipelines built ahead of the frames that draw with them (see
//! `gpu3d/shaders/ahead.rs`): a scene with one of everything that needs
//! pipelines of its own is loaded while the camera looks away, and turning
//! to it builds nothing inside a frame, while the picture is the one frames
//! that build what they need draw. A crossfade that comes before its
//! pipelines draws without the dither, not late. Skips without a GPU.
use super::camera_relative_views_render_test::capture;
use super::render_test_support::{Image, diff, offscreen_ctx};
use crate::prelude::*;
use crate::render::{
    BatchCulling, InstanceBatchOptions, LodGroup, LodLevel, LodRenderer, MaterialDesc, Mesh, MeshData, Model, Stencil,
};

const SIDE: u32 = 160;

/// Unlit in each instance's custom value.
const PAINT: &str = "
fn surface(s: Surface) -> Surface {
    var o = s;
    o.unlit = true;
    o.albedo = vec3<f32>(0.0);
    o.emissive = ponko_instance_custom().rgb;
    return o;
}
";

/// Placed by a GPU buffer.
const SPREAD: &str = "
fn vertex(v: Vertex) -> Vertex {
    var o = v;
    o.position += items[v.instance_index].xyz;
    return o;
}
";

fn cube(ctx: &mut Ctx, size: f32, desc: MaterialDesc) -> Mesh {
    let material = ctx.gfx.create_material(desc);
    ctx.gfx.create_mesh(&MeshData::cube(size), material)
}

fn glowing(r: f32, g: f32, b: f32) -> MaterialDesc {
    literal!(MaterialDesc {
        emissive: Color::rgb(r, g, b),
        roughness: 0.2,
        ..MaterialDesc::color(Color::BLACK)
    })
}

/// Two levels that fade into each other between 30% and 65% of the screen.
fn group(ctx: &mut Ctx) -> LodGroup {
    let red = cube(ctx, 1.0, glowing(1.0, 0.0, 0.0));
    let blue = cube(ctx, 1.25, glowing(0.0, 0.0, 1.0));
    LodGroup::new(
        2.0,
        vec![
            LodLevel::new(0.30, vec![LodRenderer::new(red)]).with_fade(0.5),
            LodLevel::new(0.01, vec![LodRenderer::new(blue)]),
        ],
    )
}

/// One of everything drawn with pipelines of its own, in a row at z = 0.
fn everything() -> Option<Ctx> {
    let mut ctx = offscreen_ctx((SIDE, SIDE))?;
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.post.ssr = 1.0;
    let lod = group(&mut ctx);
    ctx.world.spawn((crate::d3::Transform::default(), lod));
    let green = cube(&mut ctx, 0.8, glowing(0.0, 0.7, 0.0));
    let mut mirrored = crate::d3::Transform::at(vec3(-1.5, 0.0, 0.0));
    mirrored.scale.x = -1.0;
    ctx.world.spawn((mirrored, Model::new(green)));
    let marked = cube(&mut ctx, 0.8, glowing(0.7, 0.7, 0.0).with_stencil(Stencil::mark(1)));
    ctx.world
        .spawn((crate::d3::Transform::at(vec3(1.5, 0.0, 0.0)), Model::new(marked)));
    let glass = literal!(MaterialDesc {
        double_sided: true,
        blend: crate::render::Blend::Transparent,
        ..MaterialDesc::color(Color::rgba(0.2, 0.6, 0.9, 0.5))
    });
    let glass = cube(&mut ctx, 0.8, glass);
    ctx.world
        .spawn((crate::d3::Transform::at(vec3(0.0, 1.2, 0.0)), Model::new(glass)));
    let shader = ctx.gfx.create_shader("paint", PAINT);
    let paint = literal!(MaterialDesc {
        shader: Some(shader),
        ..MaterialDesc::color(Color::WHITE)
    });
    for (culling, y) in [(BatchCulling::PreferGpu, -1.1), (BatchCulling::PreferCpu, -1.6)] {
        let block = cube(&mut ctx, 0.4, paint);
        let row = [-1.0, 0.0, 1.0].map(|x| Mat4::from_translation(vec3(x, y, 0.0)));
        let options = literal!(InstanceBatchOptions {
            culling,
            ..Default::default()
        });
        let batch = ctx.gfx.create_instance_batch(block, &row, options);
        assert!(ctx.gfx.set_instance_custom(batch, 0, &[Vec4::X, Vec4::Y, Vec4::ONE]));
    }
    let can = ctx.gfx.gpu_capabilities().expect("it has a renderer");
    if can.available(crate::render::GpuFeature::StorageBuffers) {
        let shader = ctx.gfx.create_shader("spread", SPREAD);
        let spread = cube(
            &mut ctx,
            0.3,
            literal!(MaterialDesc {
                shader: Some(shader),
                ..glowing(0.6, 0.0, 0.6)
            }),
        );
        let places = ctx
            .gfx
            .create_gpu_buffer(2, &[vec4(-0.7, 1.7, 0.0, 0.0), vec4(0.7, 1.7, 0.0, 0.0)]);
        ctx.gfx.set_mesh_gpu_buffer(spread, places, 2);
        ctx.gfx.set_mesh_gpu_bounds(spread, Vec3::ZERO, 3.0);
        ctx.world.spawn((crate::d3::Transform::default(), Model::new(spread)));
    }
    ctx.scene3d.camera.position = vec3(0.0, 0.0, 6.0);
    ctx.scene3d.camera.look_at(vec3(0.0, 0.0, 20.0));
    Some(ctx)
}

/// `d` in front of the row, looking at it.
fn face(ctx: &mut Ctx, d: f32) {
    ctx.scene3d.camera.position = vec3(0.0, 0.0, d);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
}

/// Turns to the row and walks away from it, through the crossfade: the
/// pipelines the frames built, and a picture from the crossfade.
fn play(ctx: &mut Ctx) -> (usize, Image) {
    let mut built = 0;
    let mut image = None;
    let mut slowest = 0f32;
    for step in 0..8 {
        face(ctx, 2.6 + step as f32 * 0.35);
        let start = std::time::Instant::now();
        ctx.render_frame();
        slowest = slowest.max(start.elapsed().as_secs_f32() * 1000.0);
        // Counts what was built since the frame before told.
        built += ctx.perf.render_stats().pipelines_built;
        if step == 3 {
            image = Some(capture(ctx));
            built += ctx.perf.render_stats().pipelines_built;
        }
    }
    ctx.render_frame();
    built += ctx.perf.render_stats().pipelines_built;
    eprintln!("{built} pipelines built in frames, the slowest frame took {slowest:.1} ms");
    (built, image.expect("the fourth frame's"))
}

#[test]
fn turning_to_a_loaded_scene_builds_no_pipeline_in_a_frame() {
    let Some(mut ctx) = everything() else { return };
    ctx.gfx.renderer.as_mut().unwrap().build_pipelines_ahead();
    // Loading: nothing of it is in sight.
    ctx.render_frame();
    ctx.gfx.renderer.as_mut().unwrap().finish_pipelines_ahead();
    ctx.render_frame();
    let (built, ahead) = play(&mut ctx);
    assert_eq!(built, 0, "frames after loading build nothing");

    // Without: the frames build them, and draw the same.
    let mut ctx = everything().expect("a GPU, as above");
    ctx.render_frame();
    ctx.render_frame();
    let (built, itself) = play(&mut ctx);
    assert!(built > 2, "the scene needs pipelines of its own: {built}");
    let differ = diff(&ahead, &itself, 2);
    assert_eq!(differ.max_channel, 0, "the same picture either way");
}

#[test]
fn a_crossfade_before_its_pipelines_are_built_draws_plain_and_builds_nothing() {
    let draw = |ahead: bool| {
        let mut ctx = offscreen_ctx((SIDE, SIDE))?;
        // One sample, asked for: a device that can't multisample smooths
        // the edges of a frame asking for more, and with them the dither.
        ctx.scene3d.post.msaa = 1;
        ctx.scene3d.sky.atmosphere = false;
        // Another model first: what every scene with glossy materials needs
        // is built.
        let grey = cube(&mut ctx, 0.1, glowing(0.5, 0.5, 0.5));
        ctx.world
            .spawn((crate::d3::Transform::at(vec3(0.0, 1.0, 0.0)), Model::new(grey)));
        face(&mut ctx, 3.65);
        ctx.render_frame();
        ctx.render_frame();
        if ahead {
            ctx.gfx.renderer.as_mut().unwrap().build_pipelines_ahead();
        }
        let lod = group(&mut ctx);
        ctx.world.spawn((crate::d3::Transform::default(), lod));
        // One frame: what it built is told by it and the one after.
        let first = capture(&mut ctx);
        let mut built = ctx.perf.render_stats().pipelines_built;
        if ahead {
            ctx.gfx.renderer.as_mut().unwrap().finish_pipelines_ahead();
        }
        let later = capture(&mut ctx);
        built += ctx.perf.render_stats().pipelines_built;
        Some((built, first, later))
    };
    let Some((built, _, dithered)) = draw(false) else {
        return;
    };
    assert!(built > 0, "on their own, frames build the crossfade's pipelines");
    let both = |image: &Image| {
        let share = |on: usize, off: usize| image.fraction(0..SIDE, 0..SIDE, |p| p[on] > 120 && p[off] < 60);
        share(0, 2).min(share(2, 0))
    };
    assert!(both(&dithered) > 0.01, "both cubes show through the dither");
    let (built, first, later) = draw(true).expect("a GPU, as above");
    assert_eq!(built, 0, "neither the first frame nor the next builds one");
    assert_eq!(both(&first), 0.0, "until then one of them shows alone");
    assert!(diff(&later, &dithered, 2).max_channel <= 2, "once built, it dithers");
}
