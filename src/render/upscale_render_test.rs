//! Offscreen GPU tests of the temporal upscaler (`Upscaler::Temporal`):
//! it rebuilds detail closer to the native picture than the stretch, leaves
//! no trail behind what moves, and runs only with TAA and a render scale
//! below 1. Material textures are sampled at the window's mip level while
//! it runs (the mip bias), and only then. They skip without a GPU adapter.
//!
//! The same scenes drive the evaluation behind the guide's numbers (ignored
//! tests, run by hand): `upscaling_evaluation` compares the stretch and the
//! temporal upscaler at 50% and 67% with a supersampled native picture on
//! moving scenes and saves the images; `upscaling_gpu_time` measures the
//! frame's GPU time at 1440p and 4K.
//!
//! ```sh
//! PONKO_UPSCALE_EVAL_OUT=/some/dir cargo test --release -p ponko --features gpu-tests --lib \
//!     upscale_render_test -- --ignored --nocapture --test-threads 1
//! ```
use super::render_test_support::{self as support, Image};
use super::static_batch_render_test::{BatchRig, RigSetup, glow};
use crate::d3::Transform as Transform3D;
use crate::prelude::*;
use crate::render::{AntiAliasing, GpuFeature, MaterialDesc, Mesh, MeshData, Model, Upscaler};
use crate::three::Blend;

/// The moving scenes the upscalers are compared on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Scene {
    /// Nothing moves: how close the picture converges.
    Still,
    /// The camera slides sideways past striped walls, thin poles and a floor.
    Pan,
    /// Thin poles sweep across and a thin bar turns, in front of the stripes.
    ThinMotion,
    /// A box crosses the stripes fast: what it uncovers has no history.
    Disocclusion,
    /// Cut-out leaves (alpha tested in the shader) sway while the camera drifts.
    Foliage,
}

impl Scene {
    const ALL: [Scene; 5] = [
        Scene::Still,
        Scene::Pan,
        Scene::ThinMotion,
        Scene::Disocclusion,
        Scene::Foliage,
    ];

    fn name(self) -> &'static str {
        match self {
            Scene::Still => "still",
            Scene::Pan => "camera_pan",
            Scene::ThinMotion => "thin_motion",
            Scene::Disocclusion => "disocclusion",
            Scene::Foliage => "foliage",
        }
    }
}

/// How a rig brings its picture to the window.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Method {
    /// The truth: drawn at twice the window's size and averaged down.
    Reference,
    /// The window's size with TAA.
    NativeTaa,
    /// Today's render scale: drawn smaller (4x multisampling, no TAA),
    /// stretched and sharpened.
    Stretch(f32),
    /// The same with TAA at the render size before the stretch.
    TaaStretch(f32),
    /// The temporal upscaler.
    Temporal(f32),
    /// MetalFX's temporal scaler (the temporal upscaler where it can't run).
    MetalFxTemporal(f32),
    /// AMD FSR 3.1's temporal upscaler.
    Fsr(f32),
}

impl Method {
    fn name(self) -> String {
        match self {
            Method::Reference => "reference".into(),
            Method::NativeTaa => "native_taa".into(),
            Method::Stretch(s) => format!("stretch_{:.0}", s * 100.0),
            Method::TaaStretch(s) => format!("taa_stretch_{:.0}", s * 100.0),
            Method::Temporal(s) => format!("temporal_{:.0}", s * 100.0),
            Method::MetalFxTemporal(s) => format!("metalfx_temporal_{:.0}", s * 100.0),
            Method::Fsr(s) => format!("fsr_{:.0}", s * 100.0),
        }
    }

    /// Sets the rig's post settings for this method.
    fn apply(self, post: &mut crate::d3::Post) {
        post.bloom = 0.0;
        post.anti_aliasing = AntiAliasing::None;
        post.upscaler = Upscaler::Bilinear;
        post.sharpen = 0.0;
        match self {
            Method::Reference => post.render_scale = 2.0,
            Method::NativeTaa => {
                post.render_scale = 1.0;
                post.anti_aliasing = AntiAliasing::Taa;
            }
            Method::Stretch(s) => {
                post.render_scale = s;
                post.sharpen = SHARPEN;
            }
            Method::TaaStretch(s) => {
                post.render_scale = s;
                post.sharpen = SHARPEN;
                post.anti_aliasing = AntiAliasing::Taa;
            }
            Method::Temporal(s) => {
                post.render_scale = s;
                post.anti_aliasing = AntiAliasing::Taa;
                post.upscaler = Upscaler::Temporal;
            }
            // Whatever antialiasing is asked for: the scaler replaces it.
            Method::MetalFxTemporal(s) => {
                post.render_scale = s;
                post.anti_aliasing = AntiAliasing::Fxaa;
                post.upscaler = Upscaler::MetalFxTemporal;
            }
            Method::Fsr(s) => {
                post.render_scale = s;
                post.anti_aliasing = AntiAliasing::Fxaa;
                post.upscaler = Upscaler::Fsr;
            }
        }
    }
}

/// The stretch's sharpening in the comparison.
const SHARPEN: f32 = 0.5;

/// What a scene animates: the entities that move, by role.
#[derive(Default)]
struct Movers {
    poles: Vec<(Entity, Vec3)>,
    bar: Option<Entity>,
    blocker: Option<Entity>,
    leaves: Vec<(Entity, Vec3)>,
}

/// A mesh whose material's `surface` is `source` (unlit, so only the
/// pattern shows).
fn patterned(rig: &mut BatchRig, name: &str, source: &str, data: &MeshData, cutout: bool) -> Mesh {
    let shader = rig.ctx.gfx.create_shader(name, source);
    rig.renderer.create_shader(&rig.gpu.device, name, source).unwrap();
    rig.mesh(
        data,
        literal!(MaterialDesc {
            color: Color::BLACK,
            roughness: 1.0,
            blend: if cutout { Blend::Cutout } else { Blend::Opaque },
            shader: Some(shader),
            double_sided: true,
            ..Default::default()
        }),
    )
}

/// Fine stripes and rings, sharp-edged in the shader: detail smaller than
/// a drawn pixel that multisampling can't smooth.
const STRIPES: &str = "fn surface(s: Surface) -> Surface {
    var o = s;
    let a = step(0.5, fract(s.world.x * 3.1 + s.world.y * 1.3));
    let b = step(0.5, fract(length(s.world.xy - vec2<f32>(1.5, 1.2)) * 5.0));
    o.emissive = mix(vec3<f32>(0.08, 0.1, 0.15), vec3<f32>(0.95, 0.8, 0.55), a) * (0.55 + 0.45 * b);
    o.unlit = true;
    return o;
}";

/// A checkered floor: ever finer toward the horizon.
const CHECKER: &str = "fn surface(s: Surface) -> Surface {
    var o = s;
    let c = floor(s.world.xz * 2.0);
    let k = fract((c.x + c.y) * 0.5) * 2.0;
    o.emissive = mix(vec3<f32>(0.1, 0.12, 0.1), vec3<f32>(0.6, 0.7, 0.6), k);
    o.unlit = true;
    return o;
}";

/// Leaves: lobes cut out by alpha in the shader, with veins.
const LEAVES: &str = "fn surface(s: Surface) -> Surface {
    var o = s;
    let q = s.uv * 14.0;
    let cell = abs(fract(q + vec2<f32>(sin(q.y * 1.7), sin(q.x * 1.3)) * 0.35) - 0.5);
    o.alpha = 0.72 - (cell.x + cell.y);
    let vein = step(0.06, abs(cell.x - cell.y));
    o.emissive = vec3<f32>(0.12, 0.45, 0.1) * (0.5 + 0.5 * vein);
    o.unlit = true;
    return o;
}";

/// Builds `scene` in `rig`'s world (the same in every rig).
fn build(rig: &mut BatchRig, scene: Scene) -> Movers {
    let mut movers = Movers::default();
    let stripes = patterned(rig, "stripes", STRIPES, &MeshData::plane(1.0), false);
    let floor = patterned(rig, "checker", CHECKER, &MeshData::plane(1.0), false);
    rig.ctx.world.spawn((
        Transform3D {
            position: vec3(0.0, 2.0, -3.0),
            rotation: Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
            scale: vec3(14.0, 1.0, 6.0),
        },
        Model::new(stripes),
    ));
    rig.ctx.world.spawn((
        Transform3D {
            position: vec3(0.0, 0.0, -0.5),
            scale: vec3(14.0, 1.0, 9.0),
            ..Default::default()
        },
        Model::new(floor),
    ));
    let pole = rig.mesh(&MeshData::cube(1.0), glow(Color::rgb(0.9, 0.95, 1.0)));
    let dark = rig.mesh(&MeshData::cube(1.0), glow(Color::rgb(0.25, 0.05, 0.05)));
    let moving_poles = scene == Scene::ThinMotion;
    for i in 0..9 {
        let at = vec3(-2.4 + i as f32 * 0.6, 1.2, -1.2 + (i % 3) as f32 * 0.4);
        let e = rig.ctx.world.spawn((
            Transform3D {
                position: at,
                scale: vec3(0.025, 2.4, 0.025),
                ..Default::default()
            },
            Model::new(pole),
        ));
        if moving_poles {
            movers.poles.push((e, at));
        }
    }
    // A slab with a long diagonal edge.
    rig.ctx.world.spawn((
        Transform3D {
            position: vec3(1.6, 0.9, -1.8),
            rotation: Quat::from_rotation_z(0.37),
            scale: vec3(1.6, 0.5, 0.05),
        },
        Model::new(dark),
    ));
    match scene {
        Scene::ThinMotion => {
            movers.bar = Some(rig.ctx.world.spawn((
                Transform3D {
                    position: vec3(-0.8, 1.6, 0.2),
                    scale: vec3(2.2, 0.03, 0.03),
                    ..Default::default()
                },
                Model::new(pole),
            )));
        }
        Scene::Disocclusion => {
            movers.blocker = Some(rig.ctx.world.spawn((
                Transform3D {
                    position: vec3(-3.0, 1.2, 0.6),
                    scale: vec3(0.9, 1.4, 0.3),
                    ..Default::default()
                },
                Model::new(dark),
            )));
        }
        Scene::Foliage => {
            let leaves = patterned(rig, "leaves", LEAVES, &MeshData::plane(1.0), true);
            for i in 0..6 {
                let at = vec3(
                    -2.0 + i as f32 * 0.8,
                    1.3 + (i % 2) as f32 * 0.3,
                    0.3 - (i % 3) as f32 * 0.3,
                );
                let e = rig.ctx.world.spawn((
                    Transform3D {
                        position: at,
                        rotation: Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                        scale: Vec3::splat(1.1),
                    },
                    Model::new(leaves),
                ));
                movers.leaves.push((e, at));
            }
        }
        _ => {}
    }
    rig.ctx.scene3d.camera.far = 50.0;
    movers
}

/// Poses the camera and the movers for frame `n` (the same in every rig).
fn pose(rig: &mut BatchRig, scene: Scene, movers: &Movers, n: usize) {
    let t = n as f32;
    let drift = match scene {
        Scene::Pan => -0.6 + t * 0.012,
        Scene::Foliage => -0.2 + t * 0.003,
        _ => 0.0,
    };
    let camera = &mut rig.ctx.scene3d.camera;
    camera.position = vec3(drift, 1.5, 4.0);
    camera.look_at(vec3(drift, 1.2, 0.0));
    let world = &mut rig.ctx.world;
    for &(e, at) in &movers.poles {
        if let Some(tr) = world.get_mut::<Transform3D>(e) {
            tr.position = at + vec3((t * 0.04).sin() * 0.5, 0.0, 0.0);
        }
    }
    if let Some(e) = movers.bar
        && let Some(tr) = world.get_mut::<Transform3D>(e)
    {
        tr.rotation = Quat::from_rotation_z(t * 0.035);
    }
    if let Some(e) = movers.blocker
        && let Some(tr) = world.get_mut::<Transform3D>(e)
    {
        // Across and back, a sixteenth of the view a frame at most.
        tr.position.x = -3.0 + 6.0 * (0.5 - 0.5 * (t * 0.05).cos());
    }
    for (i, &(e, at)) in movers.leaves.iter().enumerate() {
        if let Some(tr) = world.get_mut::<Transform3D>(e) {
            let sway = (t * 0.08 + i as f32).sin() * 0.12;
            tr.position = at + vec3(sway * 0.3, 0.0, 0.0);
            tr.rotation = Quat::from_rotation_z(sway) * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        }
    }
}

/// A rig drawing `scene` at `size` with `method`. `None` without a GPU or
/// without TAA where the method needs it.
fn rig(scene: Scene, method: Method, size: (u32, u32), timestamps: bool) -> Option<(BatchRig, Movers)> {
    let mut rig = BatchRig::new(RigSetup {
        size,
        timestamps,
        ..Default::default()
    })?;
    if !matches!(method, Method::Reference | Method::Stretch(_))
        && !support::needs(&rig.gpu.device, GpuFeature::TemporalAntialiasing)
    {
        return None;
    }
    method.apply(&mut rig.ctx.scene3d.post);
    let movers = build(&mut rig, scene);
    Some((rig, movers))
}

/// Per pixel, the mean of the three channels' absolute difference in 0..1
/// (sRGB).
fn errors(image: &Image, reference: &Image) -> Vec<f32> {
    image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(reference.rgba.as_chunks::<4>().0)
        .map(|(a, b)| (0..3).map(|c| (f32::from(a[c]) - f32::from(b[c])).abs()).sum::<f32>() / (3.0 * 255.0))
        .collect()
}

/// The errors of a run: the mean over the measured frames of each frame's
/// mean error, and of the share of its pixels off by more than a fifth
/// (trails, lost thin things).
#[derive(Clone, Copy, Default, Debug)]
struct Score {
    mean: f32,
    large: f32,
}

/// How far each frame of a run is from the reference, summed.
#[derive(Default)]
struct Tally {
    mean: f64,
    large: f64,
    frames: u32,
}

impl Tally {
    fn add(&mut self, image: &Image, reference: &Image) {
        let e = errors(image, reference);
        let n = e.len() as f64;
        self.mean += e.iter().map(|&v| f64::from(v)).sum::<f64>() / n;
        self.large += e.iter().filter(|&&v| v > 0.2).count() as f64 / n;
        self.frames += 1;
    }

    fn score(&self) -> Score {
        let n = f64::from(self.frames.max(1));
        Score {
            mean: (self.mean / n) as f32,
            large: (self.large / n) as f32,
        }
    }
}

/// Runs `scene` with each of `methods` in lockstep for `frames` frames,
/// scoring frames from `measure` on against the first method's (the
/// reference). Returns the scores and each method's last image. `None`
/// without a GPU (or TAA).
fn compare(
    scene: Scene,
    methods: &[Method],
    size: (u32, u32),
    frames: usize,
    measure: usize,
) -> Option<(Vec<Score>, Vec<Image>)> {
    let mut rigs = Vec::new();
    for &m in methods {
        rigs.push(rig(scene, m, size, false)?);
    }
    let mut tallies: Vec<Tally> = methods.iter().map(|_| Tally::default()).collect();
    let mut last = Vec::new();
    for n in 0..frames {
        let mut images = Vec::new();
        for (rig, movers) in &mut rigs {
            pose(rig, scene, movers, n);
            if n >= measure || n + 1 == frames {
                images.push(rig.image());
            } else {
                rig.frame();
            }
        }
        if n >= measure {
            for (tally, image) in tallies.iter_mut().zip(&images) {
                tally.add(image, &images[0]);
            }
        }
        if n + 1 == frames {
            last = images;
        }
    }
    Some((tallies.iter().map(Tally::score).collect(), last))
}

const SIZE: (u32, u32) = (160, 96);

#[test]
fn a_still_scene_upscaled_over_time_comes_closer_to_native_than_the_stretch() {
    let methods = [
        Method::Reference,
        Method::Stretch(0.5),
        Method::TaaStretch(0.5),
        Method::Temporal(0.5),
    ];
    let Some((scores, images)) = compare(Scene::Still, &methods, SIZE, 40, 32) else {
        return;
    };
    for image in &images {
        support::keep_image(image);
    }
    let [_, stretch, taa_stretch, temporal] = scores[..] else {
        unreachable!()
    };
    assert!(
        temporal.mean < 0.8 * stretch.mean.min(taa_stretch.mean),
        "the converged picture has detail the stretch lacks: {temporal:?} against {stretch:?} and {taa_stretch:?}"
    );
}

#[test]
fn a_box_crossing_fine_stripes_leaves_no_trail_behind_it() {
    let methods = [Method::Reference, Method::TaaStretch(0.5), Method::Temporal(0.5)];
    let Some((scores, images)) = compare(Scene::Disocclusion, &methods, SIZE, 48, 24) else {
        return;
    };
    for image in &images {
        support::keep_image(image);
    }
    let [_, taa_stretch, temporal] = scores[..] else {
        unreachable!()
    };
    // A trail behind the box would be a band of pixels far off the truth.
    assert!(
        temporal.large <= taa_stretch.large * 1.1 + 0.002,
        "no more pixels far off than the stretch has: {temporal:?} against {taa_stretch:?}"
    );
    assert!(temporal.mean < taa_stretch.mean, "{temporal:?} against {taa_stretch:?}");
}

#[test]
fn fsr_converges_closer_to_native_than_the_stretch_and_runs_on_its_own() {
    let methods = [Method::Reference, Method::TaaStretch(0.5), Method::Fsr(0.5)];
    let Some((scores, images)) = compare(Scene::Still, &methods, SIZE, 40, 32) else {
        return;
    };
    for image in &images {
        support::keep_image(image);
    }
    let [_, taa_stretch, fsr] = scores[..] else {
        unreachable!()
    };
    assert!(
        fsr.mean < 0.8 * taa_stretch.mean,
        "FSR's converged picture has detail the stretch lacks: {fsr:?} against {taa_stretch:?}"
    );
    // The negative control: FSR itself drew it, not the engine's upscaler.
    let Some((mut rig, movers)) = rig(Scene::Still, Method::Fsr(0.5), SIZE, false) else {
        return;
    };
    pose(&mut rig, Scene::Still, &movers, 0);
    rig.frame();
    let three = &rig.renderer;
    assert!(three.upscales_with_fsr(), "FSR runs on a GPU with compute shaders");
    assert!(
        !three.upscales_temporally_with_the_engine(),
        "and the engine's upscaler doesn't"
    );
}

#[test]
fn fsr_leaves_no_trail_behind_a_box_crossing_fine_stripes() {
    let methods = [Method::Reference, Method::TaaStretch(0.5), Method::Fsr(0.5)];
    let Some((scores, images)) = compare(Scene::Disocclusion, &methods, SIZE, 48, 24) else {
        return;
    };
    for image in &images {
        support::keep_image(image);
    }
    let [_, taa_stretch, fsr] = scores[..] else {
        unreachable!()
    };
    assert!(
        fsr.large <= taa_stretch.large * 1.1 + 0.002,
        "no more pixels far off than the stretch has: {fsr:?} against {taa_stretch:?}"
    );
}

#[test]
fn the_temporal_upscaler_runs_only_with_taa_and_a_scale_below_one() {
    let draw = |method: Method, change: &dyn Fn(&mut crate::d3::Post)| {
        let (mut rig, movers) = rig(Scene::Pan, method, (96, 64), false)?;
        change(&mut rig.ctx.scene3d.post);
        let mut image = None;
        for n in 0..4 {
            pose(&mut rig, Scene::Pan, &movers, n);
            image = Some(rig.image());
        }
        Some((image.unwrap(), rig.renderer.upscales_temporally()))
    };
    // Without TAA the setting changes nothing: the stretch, byte for byte.
    let Some((stretch, false)) = draw(Method::Stretch(0.5), &|_| {}) else {
        return;
    };
    let Some((asked, upscaled)) = draw(Method::Stretch(0.5), &|p| p.upscaler = Upscaler::Temporal) else {
        return;
    };
    assert!(!upscaled);
    assert_eq!(asked.rgba, stretch.rgba, "without TAA it stays the stretch");
    // At the window's size it is plain TAA, byte for byte.
    let Some((taa, false)) = draw(Method::NativeTaa, &|_| {}) else {
        return;
    };
    let (native, upscaled) = draw(Method::NativeTaa, &|p| p.upscaler = Upscaler::Temporal).unwrap();
    assert!(!upscaled);
    assert_eq!(native.rgba, taa.rgba, "at scale 1 it is TAA's resolve");
    // With both it runs, and the picture differs from TAA's stretch.
    let (temporal, upscaled) = draw(Method::Temporal(0.5), &|_| {}).unwrap();
    assert!(upscaled, "TAA, a scale of 0.5 and the setting: it runs");
    let (taa_stretch, _) = draw(Method::TaaStretch(0.5), &|_| {}).unwrap();
    assert_ne!(temporal.rgba, taa_stretch.rgba);
}

#[test]
fn metalfx_temporal_rebuilds_detail_where_it_runs_and_hands_over_to_the_temporal_upscaler_elsewhere() {
    let Some((probe, _)) = rig(Scene::Still, Method::Stretch(0.5), SIZE, false) else {
        return;
    };
    // Both MetalFX's temporal scaler and the engine's, which stands in for
    // it, run on TAA's jitter and motion (`rig` gives no temporal method a
    // device without it, such as one on `PONKO_GPU_TIER=webgl2`'s limits).
    if !support::needs(&probe.gpu.device, GpuFeature::TemporalAntialiasing) {
        return;
    }
    let supported = crate::render::metalfx::temporal_support(&probe.gpu.device)
        .is_ok_and(|(low, high)| (low - 1e-3..=high + 1e-3).contains(&2.0));
    // What a game reads (`Graphics::metalfx_temporal_render_scale`) is the
    // device's answer, as render scales, and agrees with the feature entry.
    let range = crate::render::capabilities::metalfx_temporal_render_scale(&probe.gpu.device);
    let report = crate::render::capabilities::of_device(&probe.gpu.info, &probe.gpu.device, (1, 1));
    assert_eq!(
        range.is_some(),
        report.available(GpuFeature::MetalFxTemporalUpscaling),
        "{range:?}"
    );
    if let Some(range) = range {
        assert!(
            range.min > 0.0 && range.min <= range.max && range.max <= 1.0,
            "{range:?}"
        );
    }
    assert_eq!(supported, range.is_some_and(|r| r.contains(0.5)), "{range:?}");
    drop(probe);
    if !supported {
        // The engine's temporal upscaler stands in, byte for byte (FXAA,
        // asked for, doesn't run: the upscaler antialiases).
        let draw = |method: Method| {
            let (mut rig, movers) = rig(Scene::Pan, method, (96, 64), false)?;
            let mut image = None;
            for n in 0..4 {
                pose(&mut rig, Scene::Pan, &movers, n);
                image = Some(rig.image());
            }
            Some((
                image.unwrap(),
                rig.renderer.upscales_on_the_platform(),
                rig.renderer.upscales_temporally(),
            ))
        };
        let Some((fallback, false, true)) = draw(Method::MetalFxTemporal(0.5)) else {
            return;
        };
        let (temporal, _, _) = draw(Method::Temporal(0.5)).unwrap();
        assert_eq!(
            fallback.rgba, temporal.rgba,
            "unsupported: the engine's temporal upscaler"
        );
        return;
    }
    // A still scene converges on detail the stretch lacks, as the engine's
    // temporal upscaler's does; a camera pan keeps some of it (the motion
    // and the jitter are given in MetalFX's conventions, or the picture
    // would smear or shake and score worse than the stretch). Measured on
    // an Apple M4 Max (macOS 27.2), mean error against native: still 0.062
    // (the stretch 0.119); the pan 0.108 (the stretch 0.119), and with the
    // motion's sign flipped 0.173, scaled by 0, 0.5 or 2 0.148 to 0.157:
    // MetalFX keeps less history than the engine's upscaler (0.081) while
    // the stripes, at the render size's limit, slide by a tenth of a pixel
    // a frame.
    for (scene, bound) in [(Scene::Still, 0.8), (Scene::Pan, 0.95)] {
        let methods = [Method::Reference, Method::Stretch(0.5), Method::MetalFxTemporal(0.5)];
        let (scores, images) = compare(scene, &methods, SIZE, 40, 32).unwrap();
        for image in &images {
            support::keep_image(image);
        }
        let [_, stretch, metalfx] = scores[..] else {
            unreachable!()
        };
        assert!(
            metalfx.mean < bound * stretch.mean && metalfx.large < 0.9 * stretch.large,
            "{scene:?}: MetalFX rebuilds detail the stretch lacks: {metalfx:?} against {stretch:?}"
        );
    }
    let (mut rig, movers) = rig(Scene::Still, Method::MetalFxTemporal(0.5), SIZE, false).unwrap();
    pose(&mut rig, Scene::Still, &movers, 0);
    rig.frame();
    assert!(rig.renderer.upscales_on_the_platform() && !rig.renderer.upscales_temporally_with_the_engine());
}

#[test]
fn metalfx_spatial_scales_the_frame_where_it_runs_and_stretches_elsewhere() {
    let draw = |upscaler: Upscaler, scale: f32| {
        let (mut rig, movers) = rig(Scene::Still, Method::Stretch(scale), (192, 128), false)?;
        rig.ctx.scene3d.post.upscaler = upscaler;
        let mut image = None;
        for n in 0..3 {
            pose(&mut rig, Scene::Still, &movers, n);
            image = Some(rig.image());
        }
        let supported = crate::render::metalfx::spatial_support(&rig.gpu.device).is_ok();
        Some((image.unwrap(), rig.renderer.upscales_on_the_platform(), supported))
    };
    let Some((stretch, false, supported)) = draw(Upscaler::Bilinear, 0.5) else {
        return;
    };
    let (scaled, on, _) = draw(Upscaler::MetalFxSpatial, 0.5).unwrap();
    // At the window's size there is nothing to scale: the plain frame.
    let (native, native_on, _) = draw(Upscaler::Bilinear, 1.0).unwrap();
    let (asked_native, asked_native_on, _) = draw(Upscaler::MetalFxSpatial, 1.0).unwrap();
    assert!(!native_on && !asked_native_on, "nothing is scaled at a scale of 1");
    assert_eq!(
        asked_native.rgba, native.rgba,
        "at a scale of 1 the setting changes nothing"
    );
    if !supported {
        // Off macOS, or on a GPU MetalFX doesn't support: the stretch,
        // byte for byte.
        assert!(!on);
        assert_eq!(scaled.rgba, stretch.rgba, "unsupported: it stays the stretch");
        return;
    }
    assert!(
        on,
        "a supported GPU, a scale of 0.5 and the setting: MetalFX scales the frame"
    );
    for image in [&stretch, &scaled, &native] {
        support::keep_image(image);
    }
    // Another scaler drew it (the negative control: not the stretch's
    // bytes), and a sharper one: closer to the native picture than the
    // stretch. Pixel by pixel it differs from both: the wall's stripes are
    // at the render size's limit, where the stretch blurs them and MetalFX
    // keeps them sharp (measured on an Apple M4 Max, macOS 27.2: 0.059 from
    // the stretch, 0.105 from native, where the stretch is 0.118 from it).
    assert_ne!(scaled.rgba, stretch.rgba, "MetalFX, not the stretch, made the picture");
    let (to_native, stretch_to_native) = (mean_error(&scaled, &native), mean_error(&stretch, &native));
    assert!(
        to_native < stretch_to_native,
        "sharper than the stretch: {to_native} from native, the stretch {stretch_to_native}"
    );
    // Yet the same picture: in 16x16 blocks (about the objects' size,
    // coarser than the stripes) its colours are native's, so the colour
    // mode and the placement are right; native shifted by a block is not
    // (the negative control). Measured as above: 0.011, the stretch 0.033,
    // native shifted 0.040.
    let blocks = block_error(&scaled, &native, 16);
    let shifted = block_error(&shift(&native, 16), &native, 16);
    eprintln!("metalfx spatial: {to_native} from native (the stretch {stretch_to_native}), in blocks {blocks}");
    assert!(
        blocks < 0.02 && shifted > 0.02,
        "the same picture as native: {blocks} in blocks (native shifted by one: {shifted})"
    );
}

/// The mean error of `a` against `b` (as [`mean_error`]) after averaging
/// both over `n` x `n` blocks: how far their colours are apart, without the
/// detail finer than the blocks.
fn block_error(a: &Image, b: &Image, n: u32) -> f32 {
    let blocks = |image: &Image| {
        let (w, h) = (image.width / n, image.height / n);
        let mut means = vec![0.0f32; (w * h * 3) as usize];
        for by in 0..h {
            for bx in 0..w {
                for y in by * n..(by + 1) * n {
                    for x in bx * n..(bx + 1) * n {
                        let at = ((y * image.width + x) * 4) as usize;
                        for c in 0..3 {
                            means[((by * w + bx) * 3) as usize + c] += f32::from(image.rgba[at + c]);
                        }
                    }
                }
            }
        }
        means.iter().map(|m| m / (n * n) as f32 / 255.0).collect::<Vec<_>>()
    };
    let (a, b) = (blocks(a), blocks(b));
    a.iter().zip(&b).map(|(a, b)| (a - b).abs()).sum::<f32>() / a.len() as f32
}

/// `image` moved `by` pixels to the right (its left edge repeated).
fn shift(image: &Image, by: u32) -> Image {
    let mut moved = image.clone();
    for y in 0..image.height {
        for x in 0..image.width {
            let from = ((y * image.width + x.saturating_sub(by)) * 4) as usize;
            let to = ((y * image.width + x) * 4) as usize;
            moved.rgba[to..to + 4].copy_from_slice(&image.rgba[from..from + 4]);
        }
    }
    moved
}

#[test]
fn changing_the_scale_or_the_upscaler_at_runtime_remakes_its_images() {
    let Some((mut rig, movers)) = rig(Scene::Still, Method::Temporal(0.5), (96, 64), false) else {
        return;
    };
    let step = |rig: &mut BatchRig, n| {
        pose(rig, Scene::Still, &movers, n);
        rig.image()
    };
    step(&mut rig, 0);
    assert!(rig.renderer.upscales_temporally());
    assert_eq!(rig.renderer.scene_size(), Some((48, 32)));
    rig.ctx.scene3d.post.render_scale = 0.75;
    let image = step(&mut rig, 1);
    assert!(rig.renderer.upscales_temporally());
    assert_eq!(rig.renderer.scene_size(), Some((72, 48)));
    assert_eq!((image.width, image.height), (96, 64));
    rig.ctx.scene3d.post.upscaler = Upscaler::Bilinear;
    step(&mut rig, 2);
    assert!(!rig.renderer.upscales_temporally(), "back to TAA and the stretch");
    assert!(rig.renderer.scales_output());
    rig.ctx.scene3d.post.upscaler = Upscaler::Temporal;
    rig.ctx.scene3d.post.render_scale = 1.0;
    step(&mut rig, 3);
    assert!(!rig.renderer.upscales_temporally() && !rig.renderer.scales_output());

    rig.renderer.window_render_scale_cap = 0.75;
    let image = step(&mut rig, 4);
    assert!(rig.renderer.upscales_temporally());
    assert_eq!(rig.renderer.scene_size(), Some((72, 48)));
    assert_eq!((image.width, image.height), (96, 64));
    rig.ctx.scene3d.post.render_scale = 0.75;
    step(&mut rig, 5);
    assert_eq!(rig.renderer.scene_size(), Some((54, 36)));
}

/// Where the evaluation writes its images and table.
/// A checkered texture of 2-texel squares, 1024 texels square, with the mip
/// chain 3D materials get (its far levels average to grey), added to the
/// rig's textures.
pub(super) fn checker_texture(rig: &mut BatchRig) -> crate::texture::Texture {
    const SIDE: u32 = 1024;
    let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let v = if (x / 2 + y / 2) % 2 == 0 { 235 } else { 20 };
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    let device = &rig.gpu.device;
    let size = wgpu::Extent3d {
        width: SIDE,
        height: SIDE,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("checker"),
        size,
        mip_level_count: super::mips::levels(SIDE, SIDE),
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: super::render_test_support::image_view_formats(device),
    });
    rig.gpu.queue.write_texture(
        texture.as_image_copy(),
        &rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * SIDE),
            rows_per_image: None,
        },
        size,
    );
    let mut encoder = device.create_command_encoder(&Default::default());
    super::mips::MipMaker::new(device).generate(device, &mut encoder, &texture, false);
    rig.gpu.queue.submit([encoder.finish()]);
    let id = rig.textures.len() as u32;
    // 3D materials bind the texture itself; the sprite bind group is unused.
    let bind_group = rig.textures[0].bind_group.clone();
    rig.textures.push(super::gpu::GpuTexture {
        bind_group,
        texture,
        nearest: false,
        mips: Some(false),
    });
    crate::texture::Texture::new(id, SIDE, SIDE)
}

/// Shows the material's texture as it is, unlit.
pub(super) const TEXTURED: &str = "fn surface(s: Surface) -> Surface {
    var o = s;
    o.emissive = s.albedo;
    o.unlit = true;
    return o;
}";

/// A rig drawing a textured ground plane running off toward the horizon,
/// with `method`; `bias`: whether the upscaler's mip bias applies.
fn ground_rig(method: Method, bias: bool) -> Option<BatchRig> {
    let mut rig = BatchRig::new(RigSetup {
        size: GROUND_SIZE,
        ..Default::default()
    })?;
    if !support::needs(&rig.gpu.device, GpuFeature::TemporalAntialiasing) {
        return None;
    }
    method.apply(&mut rig.ctx.scene3d.post);
    rig.renderer.set_mip_bias_off(!bias);
    let texture = checker_texture(&mut rig);
    let shader = rig.ctx.gfx.create_shader("textured", TEXTURED);
    rig.renderer
        .create_shader(&rig.gpu.device, "textured", TEXTURED)
        .unwrap();
    let ground = rig.mesh(
        &MeshData::plane(1.0),
        literal!(MaterialDesc {
            color: Color::WHITE,
            texture: Some(texture),
            shader: Some(shader),
            ..Default::default()
        }),
    );
    rig.ctx.world.spawn((
        Transform3D {
            position: vec3(0.0, 0.0, -6.0),
            scale: vec3(16.0, 1.0, 16.0),
            ..Default::default()
        },
        Model::new(ground),
    ));
    let camera = &mut rig.ctx.scene3d.camera;
    camera.far = 50.0;
    camera.position = vec3(0.0, 1.2, 2.0);
    camera.look_at(vec3(0.0, 0.0, -6.0));
    Some(rig)
}

const GROUND_SIZE: (u32, u32) = (192, 128);

/// The mean absolute difference between neighbouring pixels (in 0..1, of
/// the green channel, sRGB): how much of the checker's detail shows.
fn detail(image: &Image) -> f32 {
    let (w, h) = (image.width as usize, image.height as usize);
    let at = |x: usize, y: usize| f32::from(image.rgba[(y * w + x) * 4 + 1]) / 255.0;
    let mut sum = 0.0;
    let mut n = 0;
    for y in 0..h {
        for x in 0..w - 1 {
            sum += (at(x, y) - at(x + 1, y)).abs()
                + if y + 1 < h {
                    (at(x, y) - at(x, y + 1)).abs()
                } else {
                    0.0
                };
            n += 1;
        }
    }
    sum / n as f32
}

/// The mean absolute difference of two images, per channel, in 0..1.
fn mean_error(a: &Image, b: &Image) -> f32 {
    let e = errors(a, b);
    e.iter().sum::<f32>() / e.len() as f32
}

/// Draws `rig` still for `frames` frames; returns the last image and the
/// mean change from frame to frame over the last eight (shimmer).
fn settle(rig: &mut BatchRig, frames: usize) -> (Image, f32) {
    let mut last: Option<Image> = None;
    let mut change = 0.0;
    for n in 0..frames {
        let image = rig.image();
        if n + 8 >= frames
            && let Some(before) = &last
        {
            change += mean_error(&image, before) / 8.0;
        }
        last = Some(image);
    }
    (last.unwrap(), change)
}

#[test]
fn textures_upscaled_with_the_mip_bias_keep_the_detail_of_native_resolution() {
    let Some(mut native) = ground_rig(Method::NativeTaa, true) else {
        return;
    };
    let mut biased = ground_rig(Method::Temporal(0.5), true).unwrap();
    let mut unbiased = ground_rig(Method::Temporal(0.5), false).unwrap();
    let (native, native_shimmer) = settle(&mut native, 48);
    let (with, with_shimmer) = settle(&mut biased, 48);
    let (without, _) = settle(&mut unbiased, 48);
    for image in [&native, &with, &without] {
        support::keep_image(image);
    }
    let (d_native, d_with, d_without) = (detail(&native), detail(&with), detail(&without));
    eprintln!(
        "detail: native {d_native}, with {d_with}, without {d_without}; error to native: with {}, without {}; shimmer: native {native_shimmer}, with {with_shimmer}",
        mean_error(&with, &native),
        mean_error(&without, &native)
    );
    // Without the bias the far ground reads a mip level too coarse: greyer.
    assert!(
        d_with > d_without * 1.1,
        "the bias keeps detail the coarser mip level loses: {d_with} against {d_without} (native {d_native})"
    );
    assert!(
        mean_error(&with, &native) < mean_error(&without, &native),
        "with the bias the picture is closer to native: {} against {}",
        mean_error(&with, &native),
        mean_error(&without, &native)
    );
    // No sharper than native, and it holds still as native does.
    assert!(
        d_with < d_native * 1.15,
        "not sharper than native: {d_with} against {d_native}"
    );
    assert!(
        with_shimmer < native_shimmer * 1.5 + 0.004,
        "a still picture stays still: it changes by {with_shimmer} a frame, native by {native_shimmer}"
    );
}

#[test]
fn the_mip_bias_applies_only_while_the_temporal_upscaler_runs() {
    // At a scale of 1 (and with the stretch) the bias is 0: the same picture.
    for method in [Method::NativeTaa, Method::TaaStretch(0.5)] {
        let Some(mut a) = ground_rig(method, true) else {
            return;
        };
        let mut b = ground_rig(method, false).unwrap();
        let (a, _) = settle(&mut a, 6);
        let (b, _) = settle(&mut b, 6);
        assert_eq!(a.rgba, b.rgba, "{method:?} draws the same with and without the bias");
    }
}

fn evaluation_dir() -> std::path::PathBuf {
    std::env::var_os("PONKO_UPSCALE_EVAL_OUT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| support::output_dir().join("upscale-eval"))
}

fn save(dir: &std::path::Path, name: &str, image: &Image) {
    image::save_buffer(
        dir.join(format!("{name}.png")),
        &image.rgba,
        image.width,
        image.height,
        image::ColorType::Rgba8,
    )
    .unwrap();
}

/// The difference from the reference, amplified four times, as an image.
fn difference(image: &Image, reference: &Image) -> Image {
    let rgba = errors(image, reference)
        .into_iter()
        .flat_map(|e| {
            let v = (e * 4.0 * 255.0).min(255.0) as u8;
            [v, v, v, 255]
        })
        .collect();
    Image {
        width: image.width,
        height: image.height,
        rgba,
    }
}

#[test]
#[ignore = "an evaluation: run by hand, in release, for the guide's numbers"]
fn upscaling_evaluation() {
    const EVAL: (u32, u32) = (480, 272);
    let methods = [
        Method::Reference,
        Method::NativeTaa,
        Method::Stretch(0.5),
        Method::TaaStretch(0.5),
        Method::Temporal(0.5),
        Method::Stretch(0.67),
        Method::TaaStretch(0.67),
        Method::Temporal(0.67),
        Method::Fsr(0.5),
        Method::Fsr(0.67),
    ];
    let dir = evaluation_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let mut table = String::from("| scene |");
    for m in &methods[1..] {
        table += &format!(" {} |", m.name());
    }
    table += "\n|---|";
    table += &"---:|".repeat(methods.len() - 1);
    table += "\n";
    for scene in Scene::ALL {
        // 60 frames, the last 30 scored (the still scene: the last 10).
        let measure = if scene == Scene::Still { 50 } else { 30 };
        let Some((scores, images)) = compare(scene, &methods, EVAL, 60, measure) else {
            return;
        };
        table += &format!("| {} |", scene.name());
        for (m, (score, image)) in methods.iter().zip(scores.iter().zip(&images)).skip(1) {
            table += &format!(" {:.2} / {:.2}% |", score.mean * 255.0, score.large * 100.0);
            save(&dir, &format!("{}.{}", scene.name(), m.name()), image);
            save(
                &dir,
                &format!("{}.{}.diff", scene.name(), m.name()),
                &difference(image, &images[0]),
            );
        }
        save(&dir, &format!("{}.reference", scene.name()), &images[0]);
        table += "\n";
        println!("{} done", scene.name());
    }
    let probe = BatchRig::new(RigSetup::default()).unwrap();
    let header = format!(
        "Upscaling evaluation, {}x{} window, adapter {}.\n\
         Each cell: mean error in 8-bit sRGB levels against a picture drawn at twice the size and averaged \
         down / share of pixels off by more than a fifth, over the scored frames. Stretch: 4x MSAA, \
         sharpen {SHARPEN}; taa_stretch: TAA at the render size, then the stretch; temporal: the temporal \
         upscaler (taa_sharpness 0.25).\n\n",
        EVAL.0,
        EVAL.1,
        support::describe_adapter(&probe.gpu.info),
    );
    let report = header + &table;
    println!("{report}");
    std::fs::write(dir.join("errors.md"), report).unwrap();
}

/// A heavy frame for timing: four thousand models with sun shadows, TAA,
/// ambient occlusion, reflections and bloom (about the High preset), and
/// the stripes over everything far.
fn timing_scene(rig: &mut BatchRig) {
    const MODELS: usize = 4000;
    let meshes: Vec<Mesh> = (0..20)
        .map(|i| {
            let data = if i % 2 == 0 {
                MeshData::cube(0.4)
            } else {
                MeshData::sphere(0.3, 16)
            };
            let shade = 0.3 + 0.035 * i as f32;
            rig.mesh(
                &data,
                literal!(MaterialDesc {
                    color: Color::rgb(shade, 1.0 - shade * 0.5, 0.6),
                    ..Default::default()
                }),
            )
        })
        .collect();
    let side = (MODELS as f32).sqrt().ceil() as usize;
    for i in 0..MODELS {
        let at = vec3(
            (i % side) as f32 * 1.5 - side as f32 * 0.75,
            ((i * 7) % 5) as f32 * 0.4,
            -((i / side) as f32) * 1.5,
        );
        rig.ctx
            .world
            .spawn((Transform3D::at(at), Model::new(meshes[i % meshes.len()])));
    }
    let stripes = patterned(rig, "stripes", STRIPES, &MeshData::plane(1.0), false);
    rig.ctx.world.spawn((
        Transform3D {
            position: vec3(0.0, -0.3, -(side as f32) * 0.75),
            scale: vec3(side as f32 * 2.0, 1.0, side as f32 * 2.0),
            ..Default::default()
        },
        Model::new(stripes),
    ));
    rig.ctx.scene3d.camera.far = side as f32 * 3.0;
    rig.ctx.scene3d.lighting.shadows = true;
    rig.ctx.scene3d.lighting.shadow_distance = side as f32 * 0.75;
    let post = &mut rig.ctx.scene3d.post;
    post.bloom = 0.05;
    post.ambient_occlusion.enabled = true;
    post.ssr = 1.0;
}

#[test]
#[ignore = "a benchmark: run by hand, in release, for the guide's numbers"]
fn upscaling_gpu_time() {
    const WARM_UP: usize = 30;
    const FRAMES: usize = 60;
    let methods = [
        Method::NativeTaa,
        Method::TaaStretch(0.67),
        Method::Temporal(0.67),
        Method::TaaStretch(0.5),
        Method::Temporal(0.5),
    ];
    let mut report = String::from(
        "| window | method | frame GPU ms (first pass start to last pass end) | TAA resolve ms | scaling ms |\n|---|---|---:|---:|---:|\n",
    );
    let mut adapter = String::new();
    for size in [(2560, 1440), (3840, 2160)] {
        for method in methods {
            let Some(mut rig) = BatchRig::new(RigSetup {
                size,
                timestamps: true,
                ..Default::default()
            }) else {
                return;
            };
            if rig.timer.is_none() || !support::needs(&rig.gpu.device, GpuFeature::TemporalAntialiasing) {
                support::skip("no timestamp queries or TAA");
                return;
            }
            adapter = support::describe_adapter(&rig.gpu.info);
            timing_scene(&mut rig);
            method.apply(&mut rig.ctx.scene3d.post);
            rig.ctx.scene3d.post.bloom = 0.05;
            rig.ctx.scene3d.post.ssr = 1.0;
            let start = vec3(-20.0, 6.0, 4.0);
            let ahead = vec3(0.4, -0.15, -1.0).normalize();
            let (mut total, mut resolve, mut scaling) = (Vec::new(), Vec::new(), Vec::new());
            let mut read = 0;
            for n in 0..WARM_UP + FRAMES {
                rig.ctx.scene3d.camera.position = start + vec3(n as f32 * 0.01, 0.0, 0.0);
                rig.ctx.scene3d.camera.look_at(rig.ctx.scene3d.camera.position + ahead);
                rig.frame();
                let timer = rig.timer.as_ref().unwrap();
                if n >= WARM_UP && timer.frames_read != read {
                    read = timer.frames_read;
                    let pass = |name: &str| {
                        timer
                            .last_frame
                            .iter()
                            .filter(|p| p.name == name)
                            .fold(0.0, |sum, p| sum + f64::from(p.ms))
                    };
                    // From the first pass's start to the last one's end:
                    // passes overlap on some GPUs, so their sum would
                    // count some time twice.
                    let spans = &timer.last_frame;
                    let end = spans.iter().map(|p| p.start_ms + p.ms).fold(0.0, f32::max);
                    let first = spans.iter().map(|p| p.start_ms).fold(f32::MAX, f32::min);
                    total.push(f64::from(end - first));
                    resolve.push(pass("taa"));
                    scaling.push(pass("upscale") + pass("temporal upscale"));
                }
            }
            let median = |v: &mut Vec<f64>| {
                v.sort_by(f64::total_cmp);
                v.get(v.len() / 2).copied().unwrap_or(f64::NAN)
            };
            report += &format!(
                "| {}x{} | {} | {:.2} | {:.2} | {:.2} |\n",
                size.0,
                size.1,
                method.name(),
                median(&mut total),
                median(&mut resolve),
                median(&mut scaling),
            );
        }
    }
    let report = format!(
        "Upscaling GPU time, adapter {adapter}; {WARM_UP} warm-up and {FRAMES} timed frames, medians. \
         4000 models, sun shadows, TAA, ambient occlusion, reflections, bloom.\n\n{report}"
    );
    println!("{report}");
    let dir = evaluation_dir();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("gpu-time.md"), report).unwrap();
}

/// A copy of `rig`'s last frame, as frame generation reads one.
fn kept_frame(rig: &BatchRig) -> wgpu::Texture {
    let (device, queue) = (&rig.gpu.device, &rig.gpu.queue);
    let output = rig.output();
    let copy = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("kept frame"),
        size: output.size(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: output.format(),
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_texture(output.as_image_copy(), copy.as_image_copy(), output.size());
    queue.submit([encoder.finish()]);
    copy
}

#[test]
fn frame_generation_makes_a_frame_between_two_drawn_ones_where_it_runs() {
    let Some((mut rig, movers)) = rig(Scene::Pan, Method::Stretch(1.0), SIZE, false) else {
        return;
    };
    let supported = crate::render::metalfx::interpolation_support(&rig.gpu.device).is_ok();
    rig.renderer.set_frame_generation(true);
    // An empty UI: transparent everywhere.
    let ui = kept_frame(&rig);
    {
        let mut encoder = rig.gpu.device.create_command_encoder(&Default::default());
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &ui.create_view(&Default::default()),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        rig.gpu.queue.submit([encoder.finish()]);
    }
    // MetalFX's interpolator where it runs (macOS), else AMD's generator,
    // which runs on every GPU with compute shaders.
    let fsr = !supported && crate::render::fsr_fg::support(&rig.gpu.device).is_ok();
    // AMD's output: linear half floats, written by a compute pass.
    let fsr_output = || {
        rig.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("generated"),
            size: wgpu::Extent3d {
                width: SIZE.0,
                height: SIZE.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
    };
    // As in a game: one frame generated between each two drawn ones of the
    // camera pan (about two pixels a frame). MetalFX's interpolator hands
    // back the drawn frame for its first two (measured on an Apple M4 Max,
    // macOS 27.2: it builds its own history first), so the last of eight is
    // checked.
    let mut last: Option<wgpu::Texture> = None;
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut output = fsr.then(fsr_output);
    let mut checked = None;
    for n in 0..8 {
        pose(&mut rig, Scene::Pan, &movers, n * 10);
        rig.frame();
        let current = kept_frame(&rig);
        #[cfg(target_os = "macos")]
        if output.is_none() && supported {
            use crate::render::metalfx as fx;
            output = fx::make_metal_texture(
                &rig.gpu.device,
                SIZE,
                current.format(),
                fx::pixel_format(&current).expect("a Metal texture"),
                fx::INTERPOLATION_OUTPUT_USAGE,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
                "generated",
            );
        }
        if let Some(previous) = &last {
            let made = rig.renderer.generate_frame(
                (&rig.gpu.device, &rig.gpu.queue),
                (previous, &current, &ui, output.as_ref().unwrap_or(&ui)),
                1.0 / 60.0,
                fsr,
            );
            match (&output, made) {
                (Some(_), Some(made)) => {
                    rig.gpu.queue.submit([made]);
                    rig.renderer.generation_submitted();
                    checked = Some((previous.clone(), current.clone()));
                }
                // Nowhere to generate into, and no generator: nothing is
                // generated.
                (None, made) => assert!(!supported && !fsr && made.is_none(), "no generator here"),
                (Some(_), None) => panic!("a supported GPU with motion this frame generates a frame ({n})"),
            }
        }
        last = Some(current);
    }
    let (Some(output), Some((before, after))) = (output, checked) else {
        return;
    };
    // The truth half way: the camera drawn at the pose between the last two.
    pose(&mut rig, Scene::Pan, &movers, 65);
    rig.frame();
    let middle = kept_frame(&rig);
    // AMD's output (linear half floats) in the drawn frames' format, to
    // compare.
    let output = if fsr {
        in_format_of(&rig, &output, &after)
    } else {
        output
    };
    let read = |t: &wgpu::Texture| support::Image::read(&rig.gpu.device, &rig.gpu.queue, t);
    let (before, after, generated, middle) = (read(&before), read(&after), read(&output), read(&middle));
    for image in [&before, &generated, &after, &middle] {
        support::keep_image(image);
    }
    // Neither drawn frame (the negative control), and between them: closer
    // to each than they are to each other.
    let apart = mean_error(&before, &after);
    assert!(apart > 0.005, "the camera moved between the two frames: {apart}");
    assert_ne!(generated.rgba, before.rgba);
    assert_ne!(generated.rgba, after.rgba);
    let (to_before, to_after) = (mean_error(&generated, &before), mean_error(&generated, &after));
    eprintln!("frame generation: {to_before} from the frame before, {to_after} from the one after, {apart} apart");
    assert!(
        to_before < apart && to_after < apart,
        "the generated frame lies between the drawn ones: {to_before} and {to_after} against {apart}"
    );
    // Moved, not faded: nearer the picture half way than a cross-fade of
    // the two drawn frames is (which shows everything twice).
    let faded = support::Image {
        width: before.width,
        height: before.height,
        rgba: before
            .rgba
            .iter()
            .zip(&after.rgba)
            .map(|(a, b)| ((u16::from(*a) + u16::from(*b)) / 2) as u8)
            .collect(),
    };
    let (to_middle, faded_to_middle) = (mean_error(&generated, &middle), mean_error(&faded, &middle));
    eprintln!("frame generation: {to_middle} from the picture half way, a cross-fade {faded_to_middle}");
    assert!(
        to_middle < faded_to_middle,
        "the generated frame follows the motion: {to_middle} from the picture half way, a cross-fade {faded_to_middle}"
    );
}

/// `source` (any float format) drawn into a new texture in `like`'s format.
fn in_format_of(rig: &BatchRig, source: &wgpu::Texture, like: &wgpu::Texture) -> wgpu::Texture {
    let device = &rig.gpu.device;
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("converted"),
        size: like.size(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: like.format(),
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("convert"),
        source: wgpu::ShaderSource::Wgsl(
            "@group(0) @binding(0) var source: texture_2d<f32>;
             @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
                 let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
                 return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
             }
             @fragment fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
                 return vec4<f32>(textureLoad(source, vec2<i32>(at.xy), 0).rgb, 1.0);
             }"
            .into(),
        ),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("convert"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(like.format().into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("convert"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&source.create_view(&Default::default())),
        }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("convert"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.create_view(&Default::default()),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
    rig.gpu.queue.submit([encoder.finish()]);
    target
}
