//! Levels of detail `ponko cook` made of a model (its `"lods"` setting),
//! loaded with `Graphics::load_mesh_levels` and drawn offscreen through a
//! game's own frame: near the camera the full mesh, far away its cheapest
//! level, as a `LodGroup` entity and as an instance batch on both culling
//! paths, the far level drawing the picture the full mesh draws there.
//! The negative control is the same model uncooked: without levels, the
//! full mesh is drawn at every distance. Skips without a GPU.
use super::render_test_support::{Image, keep_image, offscreen_ctx};
use crate::assets::MemorySource;
use crate::prelude::*;
use crate::render::{BatchCulling, InstanceBatchOptions, MeshData, MeshLevels};

const SIZE: (u32, u32) = (128, 128);

/// The fixture: a bumpy two-material ball about 2.1 m across, its source
/// and what `ponko cook` made of it with three levels.
fn sources() -> MemorySource {
    let mut memory = MemorySource::new("lod fixture");
    for folder in ["source", "cooked"] {
        let path = format!(
            "{}/tests/fixtures/cook-lods/{folder}/ball.glb",
            env!("CARGO_MANIFEST_DIR")
        );
        memory.insert(format!("{folder}/ball.glb"), std::fs::read(path).unwrap());
    }
    memory
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Draw {
    Group,
    Batch(BatchCulling),
}

/// What a frame drew of a file's levels.
struct Shot {
    image: Image,
    levels: MeshLevels,
    /// Triangles the camera drew with each level's mesh (entities only:
    /// a batch's draws aren't counted per mesh).
    per_level: Vec<usize>,
}

/// `file`'s levels drawn as `draw`, the camera `distance` from the ball,
/// under a level-of-detail `bias`.
fn shot(file: &str, draw: Draw, distance: f32, bias: f32) -> Option<Shot> {
    shot_of(sources(), file, draw, distance, bias)
}

/// [`shot`] of `file` in `memory`.
fn shot_of(memory: MemorySource, file: &str, draw: Draw, distance: f32, bias: f32) -> Option<Shot> {
    let mut ctx = offscreen_ctx(SIZE)?;
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;
    ctx.gfx.clear_color = Color::rgb(0.1, 0.1, 0.1);
    ctx.scene3d.lod.bias = bias;
    ctx.assets.add_source(memory);
    let levels = ctx.gfx.load_mesh_levels(file);
    let group = levels.lod_group();
    let mut camera = ctx.scene3d.camera;
    camera.position = vec3(0.0, 0.0, distance);
    camera.far = 1_000.0;
    camera.look_at(Vec3::ZERO);
    ctx.scene3d.camera = camera;
    match draw {
        Draw::Group => {
            ctx.world.spawn((crate::d3::Transform::default(), group));
        }
        Draw::Batch(culling) => {
            let bands = group
                .instance_levels(1.0, camera.fov_y, &ctx.scene3d.lod)
                .expect("a batch draws loaded levels");
            let options = InstanceBatchOptions::default()
                .with_culling(culling)
                .with_cast_shadows(false);
            ctx.gfx
                .create_instance_batch_levels(&bands, &[Mat4::IDENTITY], &[], options);
        }
    }
    ctx.render_frame();
    let path = std::env::temp_dir().join(format!(
        "ponko-mesh-levels-{}-{:?}.png",
        std::process::id(),
        std::thread::current().id()
    ));
    ctx.gfx.queue_screenshot(path.clone(), 0, None);
    assert_eq!(ctx.render_frame(), crate::render::FrameStatus::Offscreen);
    let picture = image::open(&path).expect("the frame was captured").to_rgba8();
    let _ = std::fs::remove_file(&path);
    let image = Image {
        width: picture.width(),
        height: picture.height(),
        rgba: picture.into_raw(),
    };
    keep_image(&image);
    let costs = ctx.gfx.mesh_costs();
    let per_level = levels
        .levels
        .iter()
        .map(|l| costs.iter().filter(|c| c.mesh == l.mesh).map(|c| c.triangles).sum())
        .collect();
    Some(Shot {
        image,
        levels,
        per_level,
    })
}

/// Pixels that aren't the background.
fn covered(image: &Image) -> usize {
    image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[..3].iter().any(|&c| c.abs_diff(26) > 12))
        .count()
}

/// The share of pixels where two pictures differ by more than 48 in some
/// channel.
fn differing(a: &Image, b: &Image) -> f64 {
    let off = a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(p, q)| (0..3).any(|i| p[i].abs_diff(q[i]) > 48))
        .count();
    off as f64 / (a.rgba.len() / 4) as f64
}

#[test]
fn the_cheapest_level_is_drawn_far_away_and_the_full_mesh_near() {
    let Some(near) = shot("cooked/ball.glb", Draw::Group, 5.0, 1.0) else {
        return;
    };
    let levels = &near.levels;
    assert_eq!(levels.levels.len(), 4, "the full mesh and three levels");
    assert!(near.per_level[0] > 0, "near: the full mesh: {:?}", near.per_level);
    assert!(near.per_level[1..].iter().all(|&t| t == 0), "{:?}", near.per_level);
    assert!(covered(&near.image) > 200, "the ball fills part of the view");
    // Past where the last level starts (its switch distance, with a margin).
    let fov = 60f32.to_radians();
    let start = |i: usize| {
        let group = levels.lod_group();
        crate::render::LodGroup::distance_at(group.size, group.levels[i].screen_height, fov)
    };
    let far = shot("cooked/ball.glb", Draw::Group, start(2) * 1.2, 1.0).unwrap();
    assert!(far.per_level[3] > 0, "far: the cheapest level: {:?}", far.per_level);
    assert!(far.per_level[..3].iter().all(|&t| t == 0), "{:?}", far.per_level);
    assert!(
        far.per_level[3] * 6 < near.per_level[0],
        "{:?} vs {:?}",
        far.per_level,
        near.per_level
    );
    // Between: each middle level where it belongs.
    for i in 1..3 {
        let between = shot("cooked/ball.glb", Draw::Group, (start(i - 1) + start(i)) / 2.0, 1.0).unwrap();
        let drawn: Vec<usize> = (0..4).filter(|&k| between.per_level[k] > 0).collect();
        assert_eq!(drawn, vec![i], "level {i}: {:?}", between.per_level);
    }
    // Negative control: the source has no levels, so the full mesh is
    // drawn just as far away.
    let source = shot("source/ball.glb", Draw::Group, start(2) * 1.2, 1.0).unwrap();
    assert_eq!(source.levels.levels.len(), 1);
    assert_eq!(
        source.per_level[0], near.per_level[0],
        "uncooked: every triangle, far away too"
    );
}

/// Where the comparisons look from: close enough for the ball to fill a
/// good part of the view (about 60 of its 128 pixels across).
const CLOSE: f32 = 4.0;
/// A bias that picks the cheapest level at [`CLOSE`] (the ball covers 45%
/// of the screen's height there, and the last level starts below 1.9%).
const FAR_BIAS: f32 = 0.02;

#[test]
fn the_far_level_draws_the_picture_the_full_mesh_draws_there() {
    let Some(far_level) = shot("cooked/ball.glb", Draw::Group, CLOSE, FAR_BIAS) else {
        return;
    };
    assert!(far_level.per_level[3] > 0, "{:?}", far_level.per_level);
    let full = shot("source/ball.glb", Draw::Group, CLOSE, FAR_BIAS).unwrap();
    let empty_view = shot("source/ball.glb", Draw::Group, 900.0, 1.0).unwrap();
    let missing = differing(&full.image, &empty_view.image);
    assert!(missing > 0.1, "the control: the ball shows ({missing:.3})");
    let off = differing(&full.image, &far_level.image);
    println!("the cheapest level: {off:.4} of the pixels off; without the ball {missing:.4}");
    assert!(
        off < missing / 5.0,
        "the cheapest level: {off:.3} of the pixels off, against {missing:.3} without the ball"
    );
}

#[test]
fn an_instance_batch_of_the_levels_draws_the_same_on_both_culling_paths() {
    let Some(group_near) = shot("cooked/ball.glb", Draw::Group, CLOSE, 1.0) else {
        return;
    };
    let group_far = shot("cooked/ball.glb", Draw::Group, CLOSE, FAR_BIAS).unwrap();
    assert!(group_near.per_level[0] > 0 && group_far.per_level[3] > 0);
    // The two levels draw a few pixels differently up close: enough to
    // tell which one a batch drew.
    let apart = differing(&group_near.image, &group_far.image);
    println!("full mesh against the cheapest level: {apart:.4} of the pixels");
    assert!(
        apart > 0.002,
        "the levels must look apart up close to tell them: {apart:.4}"
    );
    for culling in [BatchCulling::PreferCpu, BatchCulling::PreferGpu] {
        let near = shot("cooked/ball.glb", Draw::Batch(culling), CLOSE, 1.0).unwrap();
        let far = shot("cooked/ball.glb", Draw::Batch(culling), CLOSE, FAR_BIAS).unwrap();
        let (n, f) = (
            differing(&near.image, &group_near.image),
            differing(&far.image, &group_far.image),
        );
        let (n_wrong, f_wrong) = (
            differing(&near.image, &group_far.image),
            differing(&far.image, &group_near.image),
        );
        println!("{culling:?}: near {n:.4} (wrong level {n_wrong:.4}), far {f:.4} (wrong level {f_wrong:.4})");
        assert!(
            n < apart / 4.0 && f < apart / 4.0,
            "{culling:?}: the entity's level: {n:.4}, {f:.4} vs {apart:.4}"
        );
    }
}

/// A rock of three authored levels (`MSFT_lod`): a fine ball, a coarse one
/// and a box, switching at a third and a tenth of the screen's height. Or,
/// for the negative control, the fine ball alone (no extension).
fn authored_rock(authored: bool) -> MemorySource {
    use crate::three::gltf_levels::scene_files::SceneFile;
    let mut file = SceneFile::default();
    let stone = file.material([0.6, 0.6, 0.6]);
    let meshes = [
        file.mesh(&MeshData::sphere(1.0, 32), stone),
        file.mesh(&MeshData::sphere(1.0, 8), stone),
        file.mesh(&MeshData::cube(1.6), stone),
    ];
    let mut rock = serde_json::json!({ "name": "Rock", "mesh": meshes[0] });
    if authored {
        rock["extensions"] = serde_json::json!({ "MSFT_lod": { "ids": [1, 2] } });
        rock["extras"] = serde_json::json!({ "MSFT_screencoverage": [0.3, 0.1, 0.0] });
    }
    let nodes = serde_json::json!([rock, { "mesh": meshes[1] }, { "mesh": meshes[2] }]);
    let mut memory = MemorySource::new("authored rock");
    memory.insert("rock.gltf", file.file(nodes, &[0]).into_bytes());
    memory
}

/// The distance at which a model of `size` covers `height` of the screen.
fn at_height(size: f32, height: f32) -> f32 {
    crate::render::LodGroup::distance_at(size, height, 60f32.to_radians())
}

#[test]
fn authored_levels_are_drawn_where_their_screen_coverage_says() {
    let Some(near) = shot_of(authored_rock(true), "rock.gltf", Draw::Group, 5.0, 1.0) else {
        return;
    };
    assert_eq!(near.levels.levels.len(), 3, "the rock and its two authored levels");
    let size = near.levels.size;
    for (height, level) in [(0.5, 0), (0.2, 1), (0.05, 2)] {
        let shot = shot_of(
            authored_rock(true),
            "rock.gltf",
            Draw::Group,
            at_height(size, height),
            1.0,
        )
        .unwrap();
        let drawn: Vec<usize> = (0..3).filter(|&k| shot.per_level[k] > 0).collect();
        assert_eq!(drawn, vec![level], "at {height} of the screen: {:?}", shot.per_level);
        assert!(covered(&shot.image) > 0, "at {height}: something drawn");
    }
    // The box is twelve triangles.
    let far = shot_of(
        authored_rock(true),
        "rock.gltf",
        Draw::Group,
        at_height(size, 0.05),
        1.0,
    )
    .unwrap();
    assert_eq!(far.per_level[2], 12);
    // Negative control: without the extension the fine ball is drawn far away too.
    let plain = shot_of(
        authored_rock(false),
        "rock.gltf",
        Draw::Group,
        at_height(size, 0.05),
        1.0,
    )
    .unwrap();
    assert_eq!(plain.levels.levels.len(), 1);
    assert_eq!(plain.per_level[0], near.per_level[0], "the fine ball's every triangle");
}

/// A cart: a 2 m body, four wheels 0.6 m across and forty rivets 2 cm
/// across, each a node of its own; or the body alone.
fn cart(parts: bool) -> MemorySource {
    use crate::three::gltf_levels::scene_files::SceneFile;
    let mut file = SceneFile::default();
    let paint = file.material([0.8, 0.2, 0.2]);
    let rubber = file.material([0.1, 0.1, 0.1]);
    let body = file.mesh(&MeshData::sphere(1.0, 24), paint);
    let wheel = file.mesh(&MeshData::sphere(0.3, 16), rubber);
    let rivet = file.mesh(&MeshData::sphere(0.01, 6), paint);
    let mut nodes = vec![serde_json::json!({ "name": "Body", "mesh": body })];
    if parts {
        for k in 0..4 {
            let at = [
                if k % 2 == 0 { -0.7 } else { 0.7 },
                -0.8,
                if k < 2 { -0.7 } else { 0.7 },
            ];
            nodes.push(serde_json::json!({ "mesh": wheel, "translation": at }));
        }
        for k in 0..40 {
            let a = k as f32 * std::f32::consts::TAU / 40.0;
            nodes.push(serde_json::json!({ "mesh": rivet, "translation": [a.cos(), 0.0, a.sin()] }));
        }
    }
    let roots: Vec<usize> = (0..nodes.len()).collect();
    let mut memory = MemorySource::new("cart");
    memory.insert(
        "cart.gltf",
        file.file(serde_json::Value::Array(nodes), &roots).into_bytes(),
    );
    memory
}

#[test]
fn a_far_model_of_parts_draws_without_its_small_parts() {
    let Some(near) = shot_of(cart(true), "cart.gltf", Draw::Group, 6.0, 1.0) else {
        return;
    };
    let body = shot_of(cart(false), "cart.gltf", Draw::Group, 6.0, 1.0).unwrap();
    let levels = &near.levels;
    assert_eq!(levels.levels.len(), 3, "all, without the rivets, the body alone");
    assert!(near.per_level[0] > body.per_level[0] && near.per_level[1..].iter().all(|&t| t == 0));
    // Where the wheels are less than a line tall: the body alone, as
    // many triangles as the body drawn by itself.
    let group = levels.lod_group();
    let far = shot_of(
        cart(true),
        "cart.gltf",
        Draw::Group,
        at_height(group.size, group.levels[1].screen_height * 0.8),
        1.0,
    )
    .unwrap();
    assert_eq!(far.per_level[..2], [0, 0], "{:?}", far.per_level);
    assert_eq!(far.per_level[2], body.per_level[0], "the body alone");
    // Between: the body and the wheels, no rivets.
    let between = (group.levels[0].screen_height + group.levels[1].screen_height) / 2.0;
    let mid = shot_of(
        cart(true),
        "cart.gltf",
        Draw::Group,
        at_height(group.size, between),
        1.0,
    )
    .unwrap();
    assert!(mid.per_level[1] > body.per_level[0], "{:?}", mid.per_level);
    let rivets = 40 * MeshData::sphere(0.01, 6).indices.len() / 3;
    assert_eq!(mid.per_level[1], near.per_level[0] - rivets, "{:?}", mid.per_level);
    // Negative control: the body alone has nothing to leave out.
    assert_eq!(body.levels.levels.len(), 1);
}
