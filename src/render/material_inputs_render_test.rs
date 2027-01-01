//! Exercise the real material pipeline and read its offscreen pixels.

use super::{MaterialDesc, MaterialInputs, MeshData, Model, render_test_support as support};
use crate::prelude::*;
use crate::three::TextureKind;

const SIZE: (u32, u32) = (64, 64);
const UNIFORMS: &str = r#"
// ponko: material inputs
fn surface(s: Surface) -> Surface {
    var out = s;
    let good = all(custom_extra[11] == vec4f(1, 2, 3, 4))
        && all(custom_globals[15] == vec4f(5, 6, 7, 8));
    out.albedo = select(vec3f(1, 0, 0), vec3f(0, 1, 0), good);
    out.unlit = true;
    return out;
}
"#;

const FULL: &str = r#"
// ponko: material inputs + textures
fn surface(s: Surface) -> Surface {
    var out = s;
    var good = true;
    for (var i = 0u; i < 12u; i++) {
        good = good && all(custom_extra[i] == vec4f(f32(i), -2, 3, -4));
    }
    for (var i = 0u; i < 16u; i++) {
        good = good && all(custom_globals[i] == vec4f(-f32(i), 5, -6, 7));
    }
    good = good && all(material.custom[3] == vec4f(21, 22, 23, 24));
    let a = textureLoad(custom_texture2, vec2i(0), 0).rgb;
    let b = textureLoad(custom_texture3, vec2i(0), 0).rgb;
    let c = textureLoad(custom_array3, vec2i(0), 1, 0).rgb;
    good = good && all(abs(a - vec3f(1, 0, 0)) < vec3f(0.01))
        && all(abs(b - vec3f(0, 1, 0)) < vec3f(0.01))
        && all(abs(c - vec3f(0, 0, 1)) < vec3f(0.01));
    out.albedo = select(vec3f(1, 0, 0), vec3f(0, 1, 0), good);
    out.unlit = true;
    return out;
}
"#;

fn game(gpu: support::TestGpu) -> Ctx {
    let mut ctx = Ctx::new(1.0 / 60.0, vec2(SIZE.0 as f32, SIZE.1 as f32));
    ctx.audio.headless = true;
    ctx.gfx.renderer = Some(super::gpu::Renderer::offscreen(gpu, SIZE));
    ctx.gfx.clear_color = Color::BLACK;
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.post.tonemap = super::Tonemap::None;
    ctx.scene3d.post.bloom = 0.0;
    ctx.scene3d.lighting.shadows = false;
    let camera = &mut ctx.scene3d.camera;
    camera.position = vec3(0.0, 0.0, 5.0);
    camera.look_at(Vec3::ZERO);
    ctx
}

fn show_material(ctx: &mut Ctx, material: super::Material) {
    let mesh = ctx.gfx.create_mesh(&MeshData::sphere(1.0, 16), material);
    ctx.world.spawn((crate::d3::Transform::default(), Model::new(mesh)));
}

fn expect_pixel(ctx: &mut Ctx, good: bool) {
    assert!(ctx.render_frame().drew());
    let (format, bytes) = ctx.gfx.renderer.as_ref().unwrap().read_output().unwrap();
    assert_eq!(format, wgpu::TextureFormat::Rgba8UnormSrgb);
    let at = ((SIZE.1 / 2 * SIZE.0 + SIZE.0 / 2) * 4) as usize;
    let channels = &bytes[at..at + 4];
    let (high, low) = if good { (1, 0) } else { (0, 1) };
    assert!(
        channels[high] > 170 && channels[low] < 30 && channels[2] < 30,
        "expected {} from the material shader, got {channels:?}",
        if good { "green" } else { "red" }
    );
}

#[test]
fn material_inputs_read_all_extra_values_images_and_shared_vectors() {
    let Some(gpu) = support::gpu_with(|adapter| {
        if adapter.limits().max_sampled_textures_per_shader_stage < 22 {
            return Err("this adapter has fewer than 22 sampled textures per stage".into());
        }
        Ok(wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits {
                max_sampled_textures_per_shader_stage: 22,
                ..wgpu::Limits::default()
            },
            ..Default::default()
        })
    }) else {
        return;
    };
    if gpu.device.limits().max_sampled_textures_per_shader_stage < 22 {
        support::skip("this GPU tier has fewer than 22 sampled textures per stage");
        return;
    }
    let mut ctx = game(gpu);
    let shader = ctx.gfx.create_shader("all material inputs", FULL);
    let red = ctx.gfx.create_texture(1, 1, &[255, 0, 0, 255]);
    let green = ctx.gfx.create_texture(1, 1, &[0, 255, 0, 255]);
    let array = ctx
        .gfx
        .create_texture_array(1, 1, &[&[0, 0, 0, 255], &[0, 0, 255, 255]], TextureKind::Data);
    let inputs = literal!(MaterialInputs {
        values: std::array::from_fn(|i| vec4(i as f32, -2.0, 3.0, -4.0)),
        textures: [Some(red), Some(green)],
        array: Some(array),
        ..Default::default()
    });
    let globals = std::array::from_fn(|i| vec4(-(i as f32), 5.0, -6.0, 7.0));
    let mut desc = MaterialDesc::default()
        .with_shader(shader)
        .with_custom([Vec4::ZERO, Vec4::ZERO, Vec4::ZERO, vec4(21.0, 22.0, 23.0, 24.0)])
        .with_custom_inputs(Some(inputs));
    let material = ctx.gfx.try_create_material(desc).unwrap();
    show_material(&mut ctx, material);
    ctx.gfx.set_material_globals(globals);
    expect_pixel(&mut ctx, true);

    // Every kind of new input is necessary to turn the test pixel green.
    let mut wrong_globals = globals;
    wrong_globals[15] = Vec4::ZERO;
    ctx.gfx.set_material_globals(wrong_globals);
    expect_pixel(&mut ctx, false);
    ctx.gfx.set_material_globals(globals);
    let mut wrong_values = inputs;
    wrong_values.values[11] = Vec4::ZERO;
    for wrong in [
        wrong_values,
        literal!(MaterialInputs {
            textures: [None, Some(green)],
            ..inputs
        }),
        literal!(MaterialInputs {
            textures: [Some(red), None],
            ..inputs
        }),
        literal!(MaterialInputs { array: None, ..inputs }),
    ] {
        desc.custom_inputs = Some(wrong);
        ctx.gfx.try_update_material(material, desc).unwrap();
        expect_pixel(&mut ctx, false);
    }
    desc.custom_inputs = Some(inputs);
    ctx.gfx.try_update_material(material, desc).unwrap();
    expect_pixel(&mut ctx, true);
}

/// WebGL2 and wgpu's downlevel tier have 16 sampled textures per stage:
/// the texture opt-in is refused with a `Limit` naming it, and the
/// uniforms-only opt-in draws.
#[test]
fn material_inputs_report_the_texture_limit_but_uniforms_draw_on_downlevel_tiers() {
    let mut on_gl = false;
    for (tier, limits) in [
        ("webgl2", wgpu::Limits::downlevel_webgl2_defaults()),
        ("downlevel", wgpu::Limits::downlevel_defaults()),
    ] {
        // An OpenGL device is always opened at the WebGL2 tier.
        if tier == "downlevel" && on_gl {
            continue;
        }
        let Some(gpu) = support::gpu_adjusted(
            |_| Ok(wgpu::DeviceDescriptor::default()),
            |descriptor| descriptor.required_limits = limits.clone(),
        ) else {
            return;
        };
        on_gl = gpu.info.backend == wgpu::Backend::Gl;
        let limit = gpu.device.limits().max_sampled_textures_per_shader_stage;
        let mut ctx = game(gpu);
        let needs_textures = ctx.gfx.try_create_shader("extra image slots", FULL).unwrap();
        let error = ctx
            .gfx
            .try_create_material(MaterialDesc::default().with_shader(needs_textures))
            .unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Limit, "{tier}");
        let message = error.to_string();
        assert!(
            message.contains("max_sampled_textures_per_shader_stage >= ")
                && message.contains(&format!("device limit is {limit}")),
            "{tier}: {message}"
        );

        let uniforms = ctx.gfx.create_shader("extra uniform slots", UNIFORMS);
        let inputs = MaterialInputs::default().with_value(11, vec4(1.0, 2.0, 3.0, 4.0));
        let material = ctx
            .gfx
            .create_material(MaterialDesc::default().with_shader(uniforms).with_custom_inputs(inputs));
        show_material(&mut ctx, material);
        // Negative control: the shared vectors are still zero.
        expect_pixel(&mut ctx, false);
        let mut globals = [Vec4::ZERO; 16];
        globals[15] = vec4(5.0, 6.0, 7.0, 8.0);
        ctx.gfx.set_material_globals(globals);
        expect_pixel(&mut ctx, true);
    }
}

/// A material whose shader doesn't opt in uploads nothing more per frame:
/// setting the shared vectors with no opted-in material sends no bytes,
/// and an opted-in material's first frame does (the positive control).
#[test]
fn materials_without_the_directive_upload_nothing_for_the_inputs() {
    let Some(gpu) = support::gpu() else {
        return;
    };
    let mut ctx = game(gpu);
    let legacy = ctx.gfx.create_shader(
        "no directive",
        "fn surface(s: Surface) -> Surface { var out = s; out.albedo = material.custom[0].rgb; return out; }",
    );
    let material = ctx.gfx.create_material(MaterialDesc::default().with_shader(legacy));
    show_material(&mut ctx, material);
    let frame_bytes = |ctx: &mut Ctx| {
        assert!(ctx.render_frame().drew());
        let uploads = ctx.gfx.renderer.as_ref().unwrap().stats().uploads;
        uploads.uniforms + uploads.materials
    };
    frame_bytes(&mut ctx);
    let steady = frame_bytes(&mut ctx);
    ctx.gfx.set_material_globals([Vec4::ONE; 16]);
    assert_eq!(frame_bytes(&mut ctx), steady, "no material reads the shared vectors");

    let opted = ctx.gfx.create_shader("directive", UNIFORMS);
    let material = ctx.gfx.create_material(MaterialDesc::default().with_shader(opted));
    show_material(&mut ctx, material);
    frame_bytes(&mut ctx);
    let steady = frame_bytes(&mut ctx);
    ctx.gfx.set_material_globals([Vec4::ZERO; 16]);
    assert_eq!(
        frame_bytes(&mut ctx),
        steady + 256,
        "an opted-in material's shared vectors are uploaded when they change"
    );
}
