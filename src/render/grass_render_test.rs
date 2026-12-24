//! Offscreen GPU tests of ready-made grass (`three::grass`), drawn by the
//! production renderer on the example meadow: it grows where the terrain
//! shows its layer and nowhere else, on a desktop GPU and with WebGL2's
//! limits, and what pushes it leaves a trail that closes again.
use super::render_test_support::Image;
use super::water_kit_render_test::{frame, image, offscreen};
use crate::d3::Transform as Transform3D;
use crate::prelude::*;
use crate::render::{GpuTier, Wind};
use crate::terrain::{Grass, PushesGrass, TerrainFile};

const SIDE: u32 = 192;
/// Straight above the path of the meadow, whose middle is about there.
const PATH: Vec2 = vec2(66.4, 60.0);

/// The example meadow from `up` metres above `at`, in still air.
fn meadow(tier: Option<GpuTier>, at: Vec2, up: f32) -> Option<(Box<Ctx>, Entity)> {
    let mut ctx = offscreen((SIDE, SIDE), tier, false)?;
    let ground = TerrainFile::spawn(&mut ctx, "terrain/meadow.json", Vec3::ZERO).expect("the example's terrain");
    let height = ctx
        .terrain(ground)
        .and_then(|map| map.height_at(at.x, at.y))
        .expect("it is on the terrain");
    let camera = &mut ctx.scene3d.camera;
    camera.position = vec3(at.x, height + up, at.y);
    camera.rotation = Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2);
    ctx.scene3d.wind = Wind::new(Vec2::ZERO);
    Some((ctx, ground))
}

/// How many of a hundred pixels differ by more than a little, between
/// columns `from` and `to` (shares of the width).
fn changed(a: &Image, b: &Image, from: f32, to: f32) -> f32 {
    changed_in(a, b, (from, to), (0.0, 1.0))
}

/// The same in a part of the rows only.
fn changed_in(a: &Image, b: &Image, columns: (f32, f32), rows: (f32, f32)) -> f32 {
    let part = |(from, to): (f32, f32)| (from * SIDE as f32) as usize..(to * SIDE as f32) as usize;
    let (columns, rows) = (part(columns), part(rows));
    let mut differ = 0;
    let mut all = 0;
    for y in rows {
        for x in columns.clone() {
            let at = (y * SIDE as usize + x) * 4;
            let away = (0..3).map(|c| a.rgba[at + c].abs_diff(b.rgba[at + c])).max();
            differ += u32::from(away > Some(6));
            all += 1;
        }
    }
    100.0 * differ as f32 / all as f32
}

/// The path of the meadow, as a share of the picture's width, in a camera
/// that looks straight down at it from `up` metres.
fn path_columns(ctx: &Ctx, ground: Entity, up: f32) -> (f32, f32) {
    let map = ctx.terrain(ground).expect("it is there");
    let weights = (map.weight_side() - 1) as f32 / map.size();
    let half = up * (ctx.scene3d.camera.fov_y * 0.5).tan();
    let bare = |x: f32| map.weights_at((x * weights) as usize, (PATH.y * weights) as usize)[1] > 200;
    let mut within = (0..100)
        .map(|i| PATH.x - half + half * 0.02 * i as f32)
        .filter(|x| bare(*x));
    let first = within.next().expect("the path is in the picture");
    let last = within.last().expect("it is wider than a point");
    let share = |x: f32| (x - PATH.x + half) / (2.0 * half);
    (share(first), share(last))
}

#[test]
fn grass_covers_its_layer_and_leaves_the_path_free() {
    for tier in [None, Some(GpuTier::WebGl2)] {
        let Some((mut ctx, ground)) = meadow(tier, PATH, 6.0) else {
            return;
        };
        for _ in 0..3 {
            frame(&mut ctx);
        }
        let bare = image(&mut ctx, "bare");
        // Wide and red: it stands out from the ground also from above.
        let mut grass = Grass::default()
            .on_layer("grass")
            .blade(0.08, 0.4)
            .colors(Color::RED, Color::RED);
        grass.match_ground = 0.0;
        ctx.world.insert(ground, grass);
        for _ in 0..3 {
            frame(&mut ctx);
        }
        let grown = image(&mut ctx, "grown");
        let (first, last) = path_columns(&ctx, ground, 6.0);
        let inset = (last - first) * 0.3;
        // The path winds: only the rows next to where it was measured.
        let on_path = changed_in(&bare, &grown, (first + inset, last - inset), (0.42, 0.58));
        let beside = changed(&bare, &grown, 0.0, 0.2);
        assert!(
            beside > 40.0,
            "{tier:?}: grass covers its layer: {beside} % of it changed"
        );
        assert!(
            on_path < 10.0,
            "{tier:?}: the path stays free: {on_path} % of it changed"
        );

        // Without the component there is no grass.
        ctx.world.remove::<Grass>(ground);
        frame(&mut ctx);
        let again = image(&mut ctx, "again");
        assert_eq!(
            changed(&bare, &again, 0.0, 1.0),
            0.0,
            "{tier:?}: it is gone with its component"
        );
    }
}

#[test]
fn a_trail_through_grass_closes_again() {
    // In the grass beside the path.
    let at = PATH + vec2(-18.0, 0.0);
    let Some((mut ctx, ground)) = meadow(None, at, 5.0) else {
        return;
    };
    ctx.world.insert(ground, Grass::default().on_layer("grass"));
    for _ in 0..3 {
        frame(&mut ctx);
    }
    let before = image(&mut ctx, "before");
    let height = ctx
        .terrain(ground)
        .and_then(|m| m.height_at(at.x, at.y))
        .expect("ground");
    let walker = ctx
        .world
        .spawn((Transform3D::at(vec3(at.x, height + 0.9, at.y)), PushesGrass::default()));
    for _ in 0..3 {
        frame(&mut ctx);
    }
    ctx.world.despawn(walker);
    let pushed = image(&mut ctx, "pushed");
    let middle = changed(&before, &pushed, 0.45, 0.55);
    let edge = changed(&before, &pushed, 0.0, 0.1);
    assert!(middle > 5.0, "the grass bends where somebody stood: {middle} % changed");
    assert_eq!(edge, 0.0, "and only there");
    for _ in 0..60 * 10 {
        frame(&mut ctx);
    }
    let after = image(&mut ctx, "after");
    assert_eq!(
        changed(&before, &after, 0.0, 1.0),
        0.0,
        "ten seconds later it stands again"
    );

    // Who is high above it leaves it alone.
    ctx.world
        .spawn((Transform3D::at(vec3(at.x, height + 3.0, at.y)), PushesGrass::default()));
    for _ in 0..3 {
        frame(&mut ctx);
    }
    let above = image(&mut ctx, "above");
    assert_eq!(changed(&before, &above, 0.0, 1.0), 0.0, "a jump over it bends nothing");
}
