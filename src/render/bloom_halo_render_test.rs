//! Offscreen bloom halo across a neighbour's silhouette (issue #823): a
//! glowing cube's halo falls off smoothly with distance, over the flat
//! sky's background as over a dark cube beside it, so the dark cube's
//! silhouette edge never lights up brighter than the pixels just outside
//! it; with or without multisampling and temporal antialiasing. Pixels
//! the halo doesn't reach keep the exact clear color.
use super::render_test_support as support;
use super::static_batch_render_test::{BatchRig, RigSetup};
use crate::d3::Transform as Transform3D;
use crate::prelude::*;
use crate::render::{AntiAliasing, MaterialDesc, MeshData, Model};

/// Where the glowing cube and its dark neighbour stand, 2 apart.
const LIT: Vec3 = Vec3::new(-1.5, 0.0, 0.0);
const DARK: Vec3 = Vec3::new(1.5, 0.0, 0.0);

/// The glowing cube's material: grey, glowing orange.
fn lamp() -> MaterialDesc {
    literal!(MaterialDesc {
        color: Color::rgb(0.3, 0.3, 0.3),
        emissive: Color::rgb(1.0, 0.5, 0.1),
        roughness: 1.0,
        ..Default::default()
    })
}

/// The scene of #823 in the dark (no sun, no ambient light, the flat sky
/// on black), with a glowing and a dark cube (`lit`: or two dark ones), and
/// optionally a dark wall behind them, so every pixel is drawn. Returns the
/// rig and its pictures with bloom off and on.
fn pictures(samples: u32, taa: bool, lit: bool, wall: bool) -> Option<(BatchRig, support::Image, support::Image)> {
    let mut rig = BatchRig::new(RigSetup {
        samples,
        ..Default::default()
    })?;
    rig.ctx.scene3d.lighting.sun_intensity = 0.0;
    rig.ctx.scene3d.lighting.ambient_intensity = 0.0;
    rig.ctx.scene3d.post.bloom = 0.0;
    rig.ctx.scene3d.post.anti_aliasing = if taa { AntiAliasing::Taa } else { AntiAliasing::None };
    rig.ctx.scene3d.camera.position = vec3(0.0, 0.5, 6.0);
    rig.ctx.scene3d.camera.look_at(Vec3::ZERO);
    let dark = literal!(MaterialDesc {
        emissive: Color::BLACK,
        ..lamp()
    });
    let glowing = rig.mesh(&MeshData::cube(1.0), if lit { lamp() } else { dark });
    let unlit = rig.mesh(&MeshData::cube(1.0), dark);
    rig.ctx.world.spawn((Transform3D::at(LIT), Model::new(glowing)));
    rig.ctx.world.spawn((Transform3D::at(DARK), Model::new(unlit)));
    if wall {
        let wall = rig.mesh(&MeshData::cube(1.0), dark);
        let mut at = Transform3D::at(vec3(0.0, 0.0, -2.0));
        at.scale = vec3(40.0, 40.0, 0.1);
        rig.ctx.world.spawn((at, Model::new(wall)));
    }
    // Temporal antialiasing converges over frames; the rest settles in one.
    let frames = if taa { 24 } else { 2 };
    let shoot = |rig: &mut BatchRig| {
        for _ in 1..frames {
            rig.frame();
        }
        rig.image()
    };
    let off = shoot(&mut rig);
    // Stronger than the issue's 1.0, so the halo is many 8-bit steps
    // high; the threshold is the issue's.
    rig.ctx.scene3d.post.bloom = 4.0;
    rig.ctx.scene3d.post.bloom_threshold = 0.2;
    let on = shoot(&mut rig);
    support::keep_image(&off);
    support::keep_image(&on);
    Some((rig, off, on))
}

/// The pixel world point `p` lands on.
fn pixel_of(rig: &BatchRig, image: &support::Image, p: Vec3) -> (u32, u32) {
    let c = rig.ctx.scene3d.camera.view_proj() * p.extend(1.0);
    let ndc = c.truncate() / c.w;
    (
        ((ndc.x * 0.5 + 0.5) * image.width as f32) as u32,
        ((0.5 - ndc.y * 0.5) * image.height as f32) as u32,
    )
}

/// What bloom adds at each pixel of the row through both cubes' centers,
/// from just right of the glowing cube to past the dark one (red, green
/// and blue summed, 8-bit sRGB).
fn halo(rig: &BatchRig, off: &support::Image, on: &support::Image) -> Vec<i32> {
    let (from, y) = pixel_of(rig, on, LIT + vec3(0.5, 0.0, -0.5));
    let (to, _) = pixel_of(rig, on, DARK + vec3(1.0, 0.0, 0.0));
    let sum = |px: [u8; 4]| px[..3].iter().map(|&c| i32::from(c)).sum::<i32>();
    // Two pixels clear of the glowing cube's antialiased edge.
    (from + 2..to)
        .map(|x| sum(on.pixel(x, y)) - sum(off.pixel(x, y)))
        .collect()
}

/// Asserts the halo falls off along the row: no pixel more than `slack`
/// brighter than the one before it, nearer the glowing cube.
fn assert_falls_off(what: &str, profile: &[i32], slack: i32) {
    eprintln!("{what}: halo {profile:?}");
    for (i, pair) in profile.windows(2).enumerate() {
        assert!(
            pair[1] <= pair[0] + slack,
            "{what}: pixel {} of the row is brighter than the one nearer the glow ({} after {}): {profile:?}",
            i + 1,
            pair[1],
            pair[0]
        );
    }
}

#[test]
fn a_bloom_halo_falls_off_across_a_neighbours_silhouette_with_no_bright_edge() {
    for samples in [4, 1] {
        for taa in [false, true] {
            let what = format!("{samples}x multisampling, temporal antialiasing {taa}");
            let Some((rig, off, on)) = pictures(samples, taa, true, false) else {
                return;
            };
            let profile = halo(&rig, &off, &on);
            // An edge of the dark cube brighter than the background just
            // outside it would show as a step up of more than rounding.
            assert_falls_off(&what, &profile, 2);
            // Positive control: the halo reaches the background next to
            // the glowing cube, and it is lower further away.
            assert!(
                profile[0] > 30,
                "{what}: bloom lights the background beside the glow: {profile:?}"
            );
            assert!(
                profile[profile.len() - 1] < profile[0] / 4,
                "{what}: and falls off: {profile:?}"
            );
            // Far from the glow (the top corners), the background keeps
            // the exact clear color.
            for x in [0, on.width - 1] {
                assert_eq!(on.pixel(x, 0), off.pixel(x, 0), "{what}: corner {x} untouched");
            }
        }
    }
}

#[test]
fn the_halo_over_the_background_is_the_halo_over_a_dark_wall() {
    // Negative control: with a dark wall behind, every pixel is drawn, and
    // bloom's chain itself spreads the glow smoothly (it never looked at
    // depth or coverage). Without the wall, the background shows the same
    // halo, to rounding.
    let Some((rig, off, on)) = pictures(4, false, true, true) else {
        return;
    };
    let walled = halo(&rig, &off, &on);
    assert_falls_off("dark wall", &walled, 2);
    let Some((rig, off, on)) = pictures(4, false, true, false) else {
        return;
    };
    let open = halo(&rig, &off, &on);
    for (i, (a, b)) in walled.iter().zip(&open).enumerate() {
        assert!(
            (a - b).abs() <= 3,
            "pixel {i}: {a} over the wall, {b} over the background"
        );
    }
}

#[test]
fn without_a_glow_bloom_changes_no_pixel() {
    // Negative control: two dark cubes on the flat sky bloom nothing, so
    // the background keeps the exact clear color.
    let Some((_, off, on)) = pictures(4, false, false, false) else {
        return;
    };
    assert!(off == on, "bloom changes a picture with nothing above the threshold");
}
