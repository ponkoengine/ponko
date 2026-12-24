//! What `src/three/bake/tests.rs` in `crates/ponko_render` leaves to the engine.

use super::*;
use crate::three::Transform3D;

/// A box from `lo` to `hi`, its own lightmap coordinates at `tpu`.
fn block(lo: Vec3, hi: Vec3, tpu: f32) -> (MeshData, Mat4) {
    let size = hi - lo;
    let mut mesh = MeshData::cube(1.0);
    // Coordinates for the box as it stands: generated on the scaled mesh,
    // then the mesh is scaled back (the coordinates stay).
    for p in &mut mesh.positions {
        *p *= size;
    }
    mesh.generate_lightmap_uvs(tpu);
    for p in &mut mesh.positions {
        *p /= size;
    }
    let t = Transform3D {
        position: (lo + hi) * 0.5,
        scale: size,
        ..Default::default()
    };
    (mesh, t.matrix())
}

fn gray_sky(level: f32, sun: f32) -> LightBakeScene {
    let lighting = literal!(Lighting {
        sun_intensity: sun,
        sun_direction: Vec3::new(-1.0, -1.0, 0.0),
        ambient_intensity: 1.0,
        ..Default::default()
    });
    let sky = literal!(Sky {
        sky_color: Color::rgb(level, level, level),
        ground_color: Color::rgb(level, level, level),
        equator_color: None,
        atmosphere: false,
        ..Default::default()
    });
    LightBakeScene::new(&lighting, &sky)
}

fn settings() -> LightBakeSettings {
    LightBakeSettings::default()
        .with_samples(24)
        .with_texels_per_unit(2.0)
        .with_page_size(128)
        .with_probe_spacing(0.0)
}

/// The baked light at world point `p` of model `index` (by its texel
/// nearest `p`, searched over the rectangle).
fn light_near(baked: &BakedLighting, scene: &LightBakeScene, index: usize, p: Vec3) -> Vec3 {
    let model = &scene.models[index];
    let rect = baked.rect(index).unwrap();
    let mut best = (f32::INFINITY, Vec3::ZERO);
    for [a, b, c] in model.triangles() {
        let q = [a, b, c].map(|i| model.uvs1[i]);
        for k in 0..64 {
            let w1 = (k % 8) as f32 / 8.0 + 1.0 / 16.0;
            let w2 = (k / 8) as f32 / 8.0 + 1.0 / 16.0;
            if w1 + w2 > 1.0 {
                continue;
            }
            let w0 = 1.0 - w1 - w2;
            let world = model.positions[a] * w0 + model.positions[b] * w1 + model.positions[c] * w2;
            let d = world.distance(p);
            if d < best.0 {
                let uv = q[0] * w0 + q[1] * w1 + q[2] * w2;
                let tx = rect.x + ((uv.x * rect.width as f32) as u32).min(rect.width - 1);
                let ty = rect.y + ((uv.y * rect.height as f32) as u32).min(rect.height - 1);
                best = (d, baked.texel(rect.page, tx, ty).unwrap().0);
            }
        }
    }
    best.1
}

/// A closed room (inside -2..2 across, 0..3 high, walls 0.3 thick), its
/// west wall red; with `opening`, a hole in the roof the sun shines in by.
fn room(opening: bool, scene: &mut LightBakeScene, tpu: f32) -> Vec<usize> {
    let (i, o) = (2.0, 2.3);
    let mut blocks = vec![
        (Color::WHITE, Vec3::new(-o, -0.3, -o), Vec3::new(o, 0.0, o)),
        (
            Color::rgb(0.9, 0.05, 0.05),
            Vec3::new(-o, 0.0, -o),
            Vec3::new(-i, 3.0, o),
        ),
        (Color::WHITE, Vec3::new(i, 0.0, -o), Vec3::new(o, 3.0, o)),
        (Color::WHITE, Vec3::new(-i, 0.0, -o), Vec3::new(i, 3.0, -i)),
        (Color::WHITE, Vec3::new(-i, 0.0, i), Vec3::new(i, 3.0, o)),
    ];
    if opening {
        blocks.push((Color::WHITE, Vec3::new(-o, 3.0, -o), Vec3::new(-1.0, 3.3, o)));
        blocks.push((Color::WHITE, Vec3::new(0.5, 3.0, -o), Vec3::new(o, 3.3, o)));
        blocks.push((Color::WHITE, Vec3::new(-1.0, 3.0, -o), Vec3::new(0.5, 3.3, -1.0)));
        blocks.push((Color::WHITE, Vec3::new(-1.0, 3.0, 1.0), Vec3::new(0.5, 3.3, o)));
    } else {
        blocks.push((Color::WHITE, Vec3::new(-o, 3.0, -o), Vec3::new(o, 3.3, o)));
    }
    blocks
        .into_iter()
        .map(|(color, lo, hi)| {
            let (mesh, m) = block(lo, hi, tpu);
            scene.add(BakeModel::new(&mesh, m).with_albedo(color))
        })
        .collect()
}

/// The room of [`room`] (with the opening) as entities drawn with meshes
/// made while `gfx` keeps bake sources, a level of detail group, an
/// instance batch of crates, a lamp and a ball that moves ([`Unbaked`]);
/// and the same listed by hand, in the order the world bake adds them.
fn world_room(ctx: &mut crate::ctx::Ctx, tpu: f32) -> (LightBakeScene, Vec<ponko_ecs::Entity>) {
    use crate::render::{InstanceBatchOptions, LodLevel, LodRenderer, Model};
    let mut hand = LightBakeScene::new(&ctx.scene3d.lighting, &ctx.scene3d.sky);
    let (i, o) = (2.0, 2.3);
    let white = Color::rgb(0.8, 0.8, 0.8);
    let red = Color::rgb(0.8, 0.1, 0.1);
    let boxes = [
        (white, Vec3::new(-o, -0.3, -o), Vec3::new(o, 0.0, o)),
        (red, Vec3::new(-o, 0.0, -o), Vec3::new(-i, 3.0, o)),
        (white, Vec3::new(i, 0.0, -o), Vec3::new(o, 3.0, o)),
        (white, Vec3::new(-i, 0.0, -o), Vec3::new(i, 3.0, -i)),
        (white, Vec3::new(-i, 0.0, i), Vec3::new(i, 3.0, o)),
        (white, Vec3::new(-o, 3.0, -o), Vec3::new(0.5, 3.3, o)),
    ];
    let mut entities = Vec::new();
    for (color, lo, hi) in boxes {
        let (mesh, m) = block(lo, hi, tpu);
        let material = ctx.gfx.create_material(MaterialDesc::color(color));
        let handle = ctx.gfx.create_mesh(&mesh, material);
        let size = hi - lo;
        let t = Transform3D {
            position: (lo + hi) * 0.5,
            scale: size,
            ..Default::default()
        };
        entities.push(ctx.world.spawn((t, Model::new(handle))));
        hand.add(BakeModel::new(&mesh, m).with_albedo(color));
    }
    // A column without lightmap coordinates: it only blocks and bounces.
    let column = MeshData::cube(0.4);
    let stone = ctx.gfx.create_material(MaterialDesc::color(white));
    let handle = ctx.gfx.create_mesh(&column, stone);
    let at = Transform3D::at(Vec3::new(1.0, 0.2, 1.0));
    entities.push(ctx.world.spawn((at, Model::new(handle))));
    hand.add(
        BakeModel::new(&column, at.matrix())
            .with_albedo(white)
            .with_lightmapped(false),
    );
    // A crate as a level of detail group: its first level is baked.
    let (near, _) = block(Vec3::splat(-0.3), Vec3::splat(0.3), tpu);
    let near_mesh = ctx.gfx.create_mesh(&near, stone);
    let far_mesh = ctx.gfx.create_mesh(&MeshData::cube(0.6), stone);
    let offset = Transform3D::at(Vec3::new(0.0, 0.3, 0.0));
    let group = crate::render::LodGroup::new(
        0.6,
        vec![
            LodLevel::new(0.2, vec![LodRenderer::new(near_mesh).with_offset(offset)]),
            LodLevel::new(0.05, vec![LodRenderer::new(far_mesh).with_offset(offset)]),
        ],
    );
    let place = Transform3D::at(Vec3::new(-1.0, 0.0, -1.0));
    entities.push(ctx.world.spawn((place, group)));
    hand.add(BakeModel::new(&near, place.matrix() * offset.matrix()).with_albedo(white));
    // Crates in an instance batch: they block and bounce.
    let small = MeshData::cube(0.3);
    let small_mesh = ctx.gfx.create_mesh(&small, stone);
    let crates = [
        Mat4::from_translation(Vec3::new(1.5, 0.15, -1.5)),
        Mat4::from_translation(Vec3::new(1.5, 0.15, -1.0)),
    ];
    ctx.gfx
        .create_instance_batch(small_mesh, &crates, InstanceBatchOptions::default());
    for m in crates {
        hand.add(BakeModel::new(&small, m).with_albedo(white).with_lightmapped(false));
    }
    // A ball that rolls around: lit by the probes, not baked.
    let ball = ctx.gfx.create_mesh(&MeshData::sphere(0.3, 12), stone);
    ctx.world
        .spawn((Transform3D::at(Vec3::new(0.0, 0.3, 0.0)), Model::new(ball), Unbaked));
    let lamp = PointLight3D {
        intensity: 4.0,
        range: 6.0,
        ..Default::default()
    };
    ctx.world.spawn((Transform3D::at(Vec3::new(0.0, 2.5, 0.0)), lamp));
    hand.add_lights_from(&mut ctx.world);
    (hand, entities)
}

#[test]
fn a_world_bake_bakes_the_same_as_its_models_listed_by_hand() {
    crate::game::Game::new("world bake", 1, 1).run_headless_with(0, |ctx| {
        ctx.scene3d.lighting.sun_direction = Vec3::new(-1.0, -1.0, 0.0);
        ctx.gfx.keep_bake_sources(true);
        let (hand, entities) = world_room(ctx, 2.0);
        let mut scene = LightBakeScene::new(&ctx.scene3d.lighting, &ctx.scene3d.sky);
        let added = scene.add_world(&mut ctx.world, &ctx.gfx).unwrap();
        assert!(added.skipped().is_empty());
        assert_eq!(
            scene.len(),
            hand.len(),
            "every model, the group's first level and each crate"
        );
        assert_eq!(scene.lamps.len(), 1);
        // The boxes and the group get lightmaps; the column has no
        // lightmap coordinates and the ball moves.
        let with_lightmaps: Vec<_> = added.entries().iter().map(|e| e.0).collect();
        let expected: Vec<_> = entities.iter().copied().filter(|&e| e != entities[6]).collect();
        assert_eq!(with_lightmaps, expected);
        let settings = settings().with_samples(8).with_probe_spacing(2.0);
        let from_world = bake_lighting(&scene, &settings).unwrap();
        let by_hand = bake_lighting(&hand, &settings).unwrap();
        assert!(
            from_world.to_bytes() == by_hand.to_bytes(),
            "the world's models bake as the same models listed by hand"
        );
        assert_eq!(added.insert_lightmaps(&from_world, &mut ctx.world), 7);
        let floor = ctx.world.get::<Lightmapped>(entities[0]).copied();
        assert_eq!(floor, from_world.lightmap(0));
        assert_eq!(
            ctx.world.get::<Lightmapped>(entities[7]).copied(),
            Some(Lightmapped(7)),
            "the group's entry is its first renderer's"
        );
    });
}

#[test]
fn a_world_bake_needs_the_meshes_kept_and_skips_the_ones_made_before() {
    crate::game::Game::new("world bake", 1, 1).run_headless_with(0, |ctx| {
        let mut scene = LightBakeScene::new(&ctx.scene3d.lighting, &ctx.scene3d.sky);
        let err = scene.add_world(&mut ctx.world, &ctx.gfx).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Invalid);
        assert!(err.to_string().contains("keep_bake_sources(true)"), "{err}");
        let early = ctx.gfx.create_plain_mesh(&MeshData::cube(1.0));
        let early = ctx
            .world
            .spawn((Transform3D::default(), crate::render::Model::new(early)));
        ctx.gfx.keep_bake_sources(true);
        let added = scene.add_world(&mut ctx.world, &ctx.gfx).unwrap();
        assert_eq!(added.skipped(), &[early][..]);
        assert!(scene.is_empty());
        // Off again: the copies are dropped.
        ctx.gfx.keep_bake_sources(false);
        assert!(ctx.gfx.files3d.bake_sources.is_none());
    });
}

/// A glTF file in the engine's `assets/` folder, deleted when dropped.
struct AssetFile(String);

impl AssetFile {
    fn new(stem: &str, ext: &str, bytes: &[u8]) -> Self {
        static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = format!("test-{}-{n}-{stem}.{ext}", std::process::id());
        std::fs::write(Self::path(&name), bytes).expect("the test writes its asset");
        Self(name)
    }

    fn path(name: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join(name)
    }
}

impl Drop for AssetFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(Self::path(&self.0));
    }
}

/// A glTF level: a 4 x 4 floor with lightmap coordinates (`TEXCOORD_1`), a
/// red pillar on it without them, and a spawn point with a mesh (not
/// level geometry). Returns the `.gltf` and its buffer.
fn gltf_level() -> (AssetFile, AssetFile) {
    let mut bin = Vec::new();
    let floor = [
        [-2.0f32, 0.0, -2.0],
        [2.0, 0.0, -2.0],
        [2.0, 0.0, 2.0],
        [-2.0, 0.0, 2.0],
    ];
    let uv1 = [[0.0f32, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let floor_indices: [u16; 6] = [0, 2, 1, 0, 3, 2];
    let (lo, hi) = ([-0.3f32, 0.0, -0.3], [0.3f32, 2.0, 0.3]);
    let pillar: Vec<[f32; 3]> = (0..8)
        .map(|k| {
            [
                if k & 1 == 0 { lo[0] } else { hi[0] },
                if k & 2 == 0 { lo[1] } else { hi[1] },
                if k & 4 == 0 { lo[2] } else { hi[2] },
            ]
        })
        .collect();
    // Corners k: bit 0 x, bit 1 y, bit 2 z; outward faces.
    let pillar_indices: [u16; 36] = [
        0, 2, 3, 0, 3, 1, 4, 5, 7, 4, 7, 6, 0, 1, 5, 0, 5, 4, 2, 6, 7, 2, 7, 3, 0, 4, 6, 0, 6, 2, 1, 3, 7, 1, 7, 5,
    ];
    for v in floor
        .iter()
        .flatten()
        .chain(uv1.iter().flatten())
        .chain(pillar.iter().flatten())
    {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for i in floor_indices.iter().chain(&pillar_indices) {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    let bin_file = AssetFile::new("level", "bin", &bin);
    let json = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0, 1, 2] }],
        "nodes": [
            { "name": "Floor", "mesh": 0 },
            { "name": "Pillar", "mesh": 1, "translation": [0.5, 0.0, 0.0] },
            { "name": "Start", "mesh": 1, "translation": [1.5, 0.0, 1.5], "extras": { "ponko:spawn": true } }
        ],
        "materials": [
            { "pbrMetallicRoughness": { "baseColorFactor": [0.8, 0.8, 0.8, 1.0] } },
            { "pbrMetallicRoughness": { "baseColorFactor": [0.9, 0.05, 0.05, 1.0] } }
        ],
        "meshes": [
            { "primitives": [{ "attributes": { "POSITION": 0, "TEXCOORD_1": 1 }, "indices": 3, "material": 0 }] },
            { "primitives": [{ "attributes": { "POSITION": 2 }, "indices": 4, "material": 1 }] }
        ],
        "buffers": [{ "byteLength": bin.len(), "uri": bin_file.0 }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 48 },
            { "buffer": 0, "byteOffset": 48, "byteLength": 32 },
            { "buffer": 0, "byteOffset": 80, "byteLength": 96 },
            { "buffer": 0, "byteOffset": 176, "byteLength": 12 },
            { "buffer": 0, "byteOffset": 188, "byteLength": 72 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-2.0, 0.0, -2.0], "max": [2.0, 0.0, 2.0] },
            { "bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC2" },
            { "bufferView": 2, "componentType": 5126, "count": 8, "type": "VEC3", "min": lo, "max": hi },
            { "bufferView": 3, "componentType": 5123, "count": 6, "type": "SCALAR" },
            { "bufferView": 4, "componentType": 5123, "count": 36, "type": "SCALAR" }
        ]
    });
    (AssetFile::new("level", "gltf", json.to_string().as_bytes()), bin_file)
}

#[test]
fn a_gltf_bake_takes_the_level_geometry_with_its_materials_and_lightmaps_the_spawned_scene() {
    let (level, _bin) = gltf_level();
    crate::game::Game::new("gltf bake", 1, 1).run_headless_with(0, |ctx| {
        ctx.scene3d.lighting.sun_intensity = 0.0;
        ctx.scene3d.lighting.ambient_intensity = 1.0;
        ctx.scene3d.sky.sky_color = Color::WHITE;
        ctx.scene3d.sky.ground_color = Color::WHITE;
        ctx.scene3d.sky.equator_color = None;
        ctx.scene3d.sky.atmosphere = false;
        let at = Transform3D::at(Vec3::new(10.0, 0.0, 0.0));
        let mut scene = LightBakeScene::new(&ctx.scene3d.lighting, &ctx.scene3d.sky);
        let added = scene.add_gltf(ctx, &level.0, at.matrix()).unwrap();
        // The floor and the pillar; the spawn point isn't level geometry.
        assert_eq!(scene.len(), 2);
        assert_eq!(
            added.nodes(),
            &[("Floor".to_string(), 0)][..],
            "only the floor has lightmap coordinates"
        );
        // glTF's base color factor is linear already.
        let red = scene.models[1].parts[0].1.albedo;
        assert!((red - Vec3::new(0.9, 0.05, 0.05)).abs().max_element() < 1e-3, "{red}");
        let baked = bake_lighting(&scene, &settings().with_samples(32).with_texels_per_unit(4.0)).unwrap();
        // Placed where the scene is: the floor beside the red pillar takes
        // red light from it, the far corner hardly any.
        let beside = light_near(&baked, &scene, 0, Vec3::new(10.95, 0.0, 0.0));
        let corner = light_near(&baked, &scene, 0, Vec3::new(8.2, 0.0, 1.8));
        let tint = |l: Vec3| l.x - l.y;
        assert!(
            tint(beside) > 0.02 && tint(beside) > tint(corner) * 3.0,
            "beside {beside}, corner {corner}"
        );
        let root = crate::d3::GltfRoot::spawn(ctx, &level.0, at, Default::default()).unwrap();
        assert_eq!(added.insert_lightmaps(&baked, &mut ctx.world, root), 1);
        let floor = ctx
            .world
            .get::<crate::d3::GltfRoot>(root)
            .unwrap()
            .entity("Floor")
            .unwrap();
        assert_eq!(ctx.world.get::<Lightmapped>(floor), Some(&Lightmapped(0)));
    });
}

#[test]
fn a_world_bake_reads_its_materials_textures() {
    crate::game::Game::new("world bake", 1, 1).run_headless_with(0, |ctx| {
        ctx.gfx.keep_bake_sources(true);
        let texture = ctx.gfx.create_texture(1, 1, &[10, 200, 10, 255]);
        let green = ctx.gfx.create_material(MaterialDesc::default().with_texture(texture));
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), green);
        ctx.world
            .spawn((Transform3D::default(), crate::render::Model::new(mesh)));
        let mut scene = LightBakeScene::new(&ctx.scene3d.lighting, &ctx.scene3d.sky);
        scene.add_world(&mut ctx.world, &ctx.gfx).unwrap();
        let map = scene.models[0].parts[0].1.map.as_ref().expect("the material's texture");
        let c = map.sample(Vec2::splat(0.5));
        assert!(c.y > 0.5 && c.x < 0.01, "{c}");
    });
}

#[test]
fn a_world_bake_takes_each_copys_emissive_strength() {
    crate::game::Game::new("world bake", 1, 1).run_headless_with(0, |ctx| {
        ctx.gfx.keep_bake_sources(true);
        let lamp = literal!(MaterialDesc {
            emissive: crate::color::Color::rgb(1.0, 1.0, 1.0),
            ..Default::default()
        });
        let lamp_material = ctx.gfx.create_material(lamp);
        let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), lamp_material);
        // A lit and a dark model, then a batch of a dark and a bright copy.
        ctx.world
            .spawn((Transform3D::default(), crate::render::Model::new(mesh)));
        ctx.world.spawn((
            Transform3D::default(),
            crate::render::Model::new(mesh),
            crate::render::ModelEmissive(0.0),
        ));
        let batch = ctx
            .gfx
            .create_instance_batch(mesh, &[glam::Mat4::IDENTITY; 2], Default::default());
        ctx.gfx.set_instance_emissive(batch, 0, &[0.0, 2.0]);
        let mut scene = LightBakeScene::new(&ctx.scene3d.lighting, &ctx.scene3d.sky);
        scene.add_world(&mut ctx.world, &ctx.gfx).unwrap();
        let mut glow: Vec<f32> = scene.models.iter().map(|m| m.parts[0].1.emissive.x).collect();
        glow.sort_by(f32::total_cmp);
        assert_eq!(glow, [0.0, 0.0, 1.0, 2.0]);
    });
}

#[test]
fn bakes_run_on_the_frame_pool_inside_their_scope() {
    // The scope the web's threaded build checks for (`threads.mjs`): it opens
    // inside the frame pool's runner, where the bake's parallel loops start.
    let (_, report) = crate::game::Game::new("bake", 1, 1)
        .sim_system(|_ctx: &mut crate::ctx::Ctx| {
            let mut scene = gray_sky(0.4, 4.0);
            room(true, &mut scene, 1.0);
            let s = settings().with_texels_per_unit(1.0).with_samples(2);
            std::hint::black_box(bake_lighting(&scene, &s).unwrap());
        })
        .profile_headless(0, 2);
    let scope = report.scope("three/shared_bake");
    assert!(
        scope.is_some_and(|s| s.calls_per_frame >= 1.0),
        "three/shared_bake didn't run: {report}"
    );
}
