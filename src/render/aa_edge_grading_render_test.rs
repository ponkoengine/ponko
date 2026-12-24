//! Offscreen: a model's antialiased edges against the flat background are
//! graded like the rest of the picture (issue #972). An edge pixel covered
//! a share `a` by the model is, tone mapped and graded as the model's own
//! pixels are, `a * graded model + (1 - a) * clear color`: a mix of the
//! graded inside and the background, never brighter than either, nor of
//! another hue. Checked for a bright model on a dark background and a dark
//! one on a bright background, under multisampling, FXAA, SMAA, temporal
//! antialiasing and the temporal upscaler.
use super::render_test_support as support;
use crate::prelude::*;
use crate::render::{AntiAliasing, MaterialDesc, MeshData, Model, Upscaler};

const SIZE: (u32, u32) = (96, 96);

/// One antialiasing setup of the 3D frame.
#[derive(Clone, Copy, Debug)]
enum Mode {
    /// 4x multisampling (the default), no post antialiasing.
    Msaa,
    Fxaa,
    Smaa,
    Taa,
    /// The temporal upscaler at 67%.
    Upscaled,
}

const MODES: [Mode; 5] = [Mode::Msaa, Mode::Fxaa, Mode::Smaa, Mode::Taa, Mode::Upscaled];

/// A model and the background it stands on.
#[derive(Clone, Copy, Debug)]
struct Look {
    /// The model's glow (linear light, above 1 for a highlight).
    glow: Color,
    /// The game's clear color.
    clear: Color,
}

/// A bright orange model on a dark blue background.
const BRIGHT_ON_DARK: Look = Look {
    glow: Color::rgb(2.0, 0.8, 0.2),
    clear: Color::rgb(0.05, 0.08, 0.2),
};

/// A dark blue model on a pale background.
const DARK_ON_BRIGHT: Look = Look {
    glow: Color::rgb(0.01, 0.025, 0.06),
    clear: Color::rgb(0.9, 0.85, 0.7),
};

/// The frame of a tilted glowing cube (no sun, no ambient light, no sky;
/// exposure one stop up, so grading shows) drawn with `mode` and `bloom`,
/// after enough frames for temporal antialiasing to settle. `None` without
/// a GPU (a logged skip).
fn picture(look: Look, mode: Mode, bloom: f32) -> Option<support::Image> {
    let mut ctx = support::offscreen_ctx(SIZE)?;
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;
    ctx.scene3d.lighting.sun_intensity = 0.0;
    ctx.scene3d.lighting.ambient_intensity = 0.0;
    ctx.scene3d.post.bloom = bloom;
    ctx.scene3d.post.bloom_threshold = 0.2;
    ctx.scene3d.post.exposure = 1.0;
    ctx.gfx.clear_color = look.clear;
    let post = &mut ctx.scene3d.post;
    match mode {
        Mode::Msaa => {}
        Mode::Fxaa => post.anti_aliasing = AntiAliasing::Fxaa,
        Mode::Smaa => post.anti_aliasing = AntiAliasing::Smaa,
        Mode::Taa => post.anti_aliasing = AntiAliasing::Taa,
        Mode::Upscaled => {
            post.anti_aliasing = AntiAliasing::Taa;
            post.upscaler = Upscaler::Temporal;
            post.render_scale = 0.67;
        }
    }
    let material = ctx
        .gfx
        .create_material(MaterialDesc::color(Color::BLACK).with_emissive(look.glow));
    let cube = ctx.gfx.create_mesh(&MeshData::cube(1.2), material);
    let tilt = Quat::from_rotation_z(0.5) * Quat::from_rotation_y(0.6);
    ctx.world
        .spawn((crate::d3::Transform::default().rotated(tilt), Model::new(cube)));
    ctx.scene3d.camera.position = vec3(0.0, 0.0, 3.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
    let frames = match mode {
        Mode::Taa | Mode::Upscaled => 32,
        _ => 3,
    };
    for _ in 0..frames {
        assert_eq!(ctx.render_frame(), crate::render::FrameStatus::Offscreen);
    }
    let (format, rgba) = ctx.gfx.renderer.as_ref().unwrap().read_output().expect("a frame");
    assert_eq!(format, wgpu::TextureFormat::Rgba8UnormSrgb, "the SDR frame");
    let image = support::Image {
        width: SIZE.0,
        height: SIZE.1,
        rgba,
    };
    support::keep_image(&image);
    Some(image)
}

fn linear(level: u8) -> f32 {
    let c = f32::from(level) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn level(linear: f32) -> f32 {
    let c = linear.clamp(0.0, 1.0);
    255.0
        * if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        }
}

fn rgb(pixel: [u8; 4]) -> Vec3 {
    vec3(linear(pixel[0]), linear(pixel[1]), linear(pixel[2]))
}

/// What the edges of `image` hold against what they should: the graded
/// inside (the middle pixel) and the background (a corner), every pixel
/// that is neither, and how far the worst of them is from the closest mix
/// of the two in linear light (8-bit levels), with the share of the
/// background that mix had.
struct Edges {
    inside: [u8; 4],
    background: [u8; 4],
    count: usize,
    worst: f32,
    at: (u32, u32),
    pixel: [u8; 4],
    share: f32,
}

fn edges(image: &support::Image) -> Edges {
    let inside = image.pixel(SIZE.0 / 2, SIZE.1 / 2);
    let background = image.pixel(0, 0);
    let (g, b) = (rgb(inside), rgb(background));
    let span = g - b;
    let mut result = Edges {
        inside,
        background,
        count: 0,
        worst: 0.0,
        at: (0, 0),
        pixel: inside,
        share: 1.0,
    };
    for y in 0..image.height {
        for x in 0..image.width {
            let pixel = image.pixel(x, y);
            let near = |other: [u8; 4]| (0..3).all(|i| pixel[i].abs_diff(other[i]) <= 2);
            if near(inside) || near(background) {
                continue;
            }
            result.count += 1;
            // The model's share of the pixel that best explains it.
            let a = ((rgb(pixel) - b).dot(span) / span.length_squared()).clamp(0.0, 1.0);
            let want = b + span * a;
            let off = (0..3)
                .map(|i| (f32::from(pixel[i]) - level(want[i])).abs())
                .fold(0.0, f32::max);
            if off > result.worst {
                result.worst = off;
                result.at = (x, y);
                result.pixel = pixel;
                result.share = 1.0 - a;
            }
        }
    }
    result
}

/// Whether every edge pixel of `look` drawn with `mode` is a mix of the
/// graded inside and the background, within `slack` 8-bit levels: `Ok`
/// with the worst, or what is wrong. `None` without a GPU.
fn graded_edges(look: Look, mode: Mode, slack: f32) -> Option<Result<f32, String>> {
    let image = picture(look, mode, 0.0)?;
    let e = edges(&image);
    let what = format!("{look:?}, {mode:?}");
    eprintln!(
        "{what}: inside {:?}, background {:?}, {} edge pixels, worst {:.1} levels off at {:?} ({:?}, background share {:.2})",
        e.inside, e.background, e.count, e.worst, e.at, e.pixel, e.share
    );
    // Positive controls: the cube stands out, and has edges to check.
    assert!(
        (0..3).any(|i| e.inside[i].abs_diff(e.background[i]) > 60),
        "{what}: the cube stands out from the background: {:?} on {:?}",
        e.inside,
        e.background
    );
    assert!(
        e.count >= 16,
        "{what}: the tilted cube has antialiased edges: {}",
        e.count
    );
    Some(if e.worst <= slack {
        Ok(e.worst)
    } else {
        Err(format!(
            "{what}: edge pixel {:?} at {:?} is {:.1} levels off the closest mix of the graded inside {:?} and the background {:?}",
            e.pixel, e.at, e.worst, e.inside, e.background
        ))
    })
}

/// Asserts the edges of `look` are graded under every mode.
fn assert_graded_edges(look: Look) {
    let mut failed = Vec::new();
    for mode in MODES {
        match graded_edges(look, mode, SLACK) {
            None => return,
            Some(Ok(_)) => {}
            Some(Err(e)) => failed.push(e),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// 8-bit levels an edge pixel may be off the mix: rounding, the
/// multisample resolve's own, and what temporal antialiasing's history
/// clipping does to color and coverage apart.
const SLACK: f32 = 4.0;

#[test]
fn a_bright_models_edges_on_a_dark_background_are_graded_like_its_inside() {
    assert_graded_edges(BRIGHT_ON_DARK);
}

#[test]
fn a_dark_models_edges_on_a_bright_background_are_graded_like_its_inside() {
    assert_graded_edges(DARK_ON_BRIGHT);
}

#[test]
fn a_halo_over_the_background_is_no_mix_of_model_and_background() {
    // Negative control for the check above: bloom spreads the cube's glow
    // over the background around it, so those pixels are no mix of the
    // inside and the background, and the check finds them.
    let Some(image) = picture(BRIGHT_ON_DARK, Mode::Msaa, 1.0) else {
        return;
    };
    let e = edges(&image);
    eprintln!(
        "with bloom: {} pixels neither inside nor background, worst {:.1} levels off at {:?} ({:?})",
        e.count, e.worst, e.at, e.pixel
    );
    assert!(
        e.worst > 4.0 * SLACK,
        "the check sees the halo: worst {:.1} levels",
        e.worst
    );
}

/// `post.wgsl`'s tone mapping pass on edge texels of a known coverage: a
/// texel covered `a` by a model of light `light` on the background `clear`
/// holds `a * light + (1 - a) * clear` (the multisample resolve's average),
/// and comes out as `a * graded light + (1 - a) * clear`. With `told`
/// false the pass isn't given the frame's clear color (it takes black):
/// the negative control.
/// A texel's coverage, what the pass made of it and what it should have.
type ToneMappedEdge = (f32, [f32; 4], [f32; 3]);

fn tone_mapped_edges(told: bool) -> Option<Vec<ToneMappedEdge>> {
    let gpu = support::gpu()?;
    let post = literal!(crate::d3::Post {
        exposure: 1.0,
        saturation: 1.2,
        ..Default::default()
    });
    let light = [4.0_f32, 1.5, 0.3];
    let shares = [0.0_f32, 0.125, 0.25, 0.5, 0.75, 0.875, 1.0];
    let width = shares.len() as u32;
    let base = crate::three::PostUniform::new(&post, None).scaled(&post, (width, 1), (width, 1));
    let told_uniform = base.background([0.6, 0.45, 0.2]);
    let clear = told_uniform.background;
    let uniform = if told { told_uniform } else { base };
    let texels: Vec<[f32; 4]> = shares
        .iter()
        .map(|&a| {
            let mix = |i: usize| a * light[i] + (1.0 - a) * clear[i];
            [mix(0), mix(1), mix(2), a]
        })
        .collect();
    let out = super::hdr_render_test::tonemap_texels(&gpu, &texels, uniform);
    let inside = out[shares.len() - 1];
    Some(
        shares
            .iter()
            .zip(out)
            .map(|(&a, got)| {
                let want = [0, 1, 2].map(|i| a * inside[i] + (1.0 - a) * clear[i]);
                (a, got, want)
            })
            .collect(),
    )
}

#[test]
fn the_tone_mapping_pass_grades_an_edges_model_share_and_keeps_its_background() {
    let Some(edges) = tone_mapped_edges(true) else {
        return;
    };
    for (a, got, want) in &edges {
        eprintln!("coverage {a}: {got:?}, want {want:?}");
        for i in 0..3 {
            assert!(
                (got[i] - want[i]).abs() <= 2e-3 + 2e-3 * want[i],
                "coverage {a}: {got:?} is not the mix of the graded model and the background {want:?}"
            );
        }
    }
    // Negative control: told the wrong background, the pass grades some of
    // the clear color with the model's light, and the same check fails.
    let Some(wrong) = tone_mapped_edges(false) else {
        return;
    };
    let worst = wrong
        .iter()
        .flat_map(|(_, got, want)| (0..3).map(move |i| (got[i] - want[i]).abs()))
        .fold(0.0, f32::max);
    eprintln!("told the wrong background: off by up to {worst}");
    assert!(worst > 0.05, "a wrong background shows in the edges: {worst}");
}
