//! Offscreen `ModelFade`: a model draws the share of its pixels its fade
//! says, and two models cross-faded with `incoming(t)` and `outgoing(t)`
//! cover every pixel of their shape once: neither a hole nor a pixel drawn
//! twice. The negative control fades both with the same pattern, which
//! leaves holes. A fade of 1 draws as no component does; 0 draws nothing.
use super::gpu3d::BatchPath;
use super::render_test_support as support;
use super::static_batch_render_test::{BatchRig, RigSetup};
use crate::d3::Transform as Transform3D;
use crate::prelude::*;
use crate::render::{MaterialDesc, MeshData, Model, ModelFade};

/// A material that glows `color` in the dark.
fn glow(color: Color) -> MaterialDesc {
    literal!(MaterialDesc {
        color: Color::BLACK,
        emissive: color,
        ..Default::default()
    })
}

/// The middle of the picture, well inside both squares.
const INSIDE: (std::ops::Range<u32>, std::ops::Range<u32>) = (40..88, 40..88);

fn red(p: [u8; 4]) -> bool {
    p[0] > 120 && p[1] < 40 && p[2] < 40
}
fn green(p: [u8; 4]) -> bool {
    p[1] > 120 && p[0] < 40 && p[2] < 40
}
fn background(p: [u8; 4]) -> bool {
    p[0] < 20 && p[1] < 20 && p[2] < 20
}

/// A dark rig with an old (red) square and a new (green) one just in front
/// of it, both filling the middle of the picture.
fn rig() -> Option<(BatchRig, Entity, Entity)> {
    let mut rig = BatchRig::new(RigSetup::default())?;
    rig.renderer.batching.path = BatchPath::Auto;
    rig.ctx.scene3d.lighting.sun_intensity = 0.0;
    rig.ctx.scene3d.lighting.ambient_intensity = 0.0;
    rig.ctx.scene3d.post.bloom = 0.0;
    rig.ctx.scene3d.camera.position = vec3(0.0, 0.0, 6.0);
    rig.ctx.scene3d.camera.look_at(Vec3::ZERO);
    let old = rig.mesh(&MeshData::cube(3.0), glow(Color::rgb(1.0, 0.0, 0.0)));
    let new = rig.mesh(&MeshData::cube(3.0), glow(Color::rgb(0.0, 1.0, 0.0)));
    let old = rig.ctx.world.spawn((Transform3D::at(Vec3::ZERO), Model::new(old)));
    // In front: a pixel both drew would show green.
    let new = rig
        .ctx
        .world
        .spawn((Transform3D::at(vec3(0.0, 0.0, 0.2)), Model::new(new)));
    Some((rig, old, new))
}

fn shares(image: &support::Image) -> [f32; 3] {
    let (x, y) = INSIDE;
    [
        image.fraction(x.clone(), y.clone(), red),
        image.fraction(x.clone(), y.clone(), green),
        image.fraction(x, y, background),
    ]
}

#[test]
fn cross_faded_models_cover_every_pixel_once() {
    let Some((mut rig, old, new)) = rig() else {
        return;
    };
    // Without the component, the new square hides the old one.
    let whole = rig.image();
    assert_eq!(shares(&whole), [0.0, 1.0, 0.0], "the new square in front");
    for t in [0.1, 0.25, 0.5, 0.75, 0.9] {
        rig.ctx.world.insert(old, ModelFade::outgoing(t));
        rig.ctx.world.insert(new, ModelFade::incoming(t));
        let image = rig.image();
        let [r, g, none] = shares(&image);
        assert!((g - t).abs() < 0.04, "at {t}, {g} of the pixels are the new square's");
        assert!((r - (1.0 - t)).abs() < 0.04, "at {t}, {r} are the old one's");
        assert_eq!(none, 0.0, "at {t}, no hole");
        assert!((r + g - 1.0).abs() < 1e-6, "at {t}, every pixel is one of them");
        // Negative control: the same pattern on both leaves holes where
        // neither draws (and shows the new one where both do).
        rig.ctx.world.insert(old, ModelFade::incoming(1.0 - t));
        let control = rig.image();
        let [_, _, none] = shares(&control);
        let holes = 1.0 - t.max(1.0 - t);
        assert!(
            (none - holes).abs() < 0.04,
            "at {t}, the same pattern on both leaves {holes} as holes: {none}"
        );
    }
    // 1 draws whole, as no component; 0 draws nothing.
    rig.ctx.world.insert(old, ModelFade(1.0));
    rig.ctx.world.insert(new, ModelFade(1.0));
    assert_eq!(rig.image(), whole, "a fade of 1 draws as without one");
    rig.ctx.world.insert(new, ModelFade(0.0));
    assert_eq!(shares(&rig.image()), [1.0, 0.0, 0.0], "a fade of 0 draws nothing");
    rig.ctx.world.insert(old, ModelFade::outgoing(1.0));
    assert_eq!(shares(&rig.image()), [0.0, 0.0, 1.0], "both gone at the end");
    let _ = rig.ctx.world.remove::<ModelFade>(old);
    let _ = rig.ctx.world.remove::<ModelFade>(new);
    assert_eq!(rig.image(), whole, "removed: whole again");
}
