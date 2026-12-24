//! Mirrored 3D objects (one or three negative scale components) against
//! their twins: the same shape mirrored in the mesh itself (corners and
//! normals mirrored, triangles turned around) and drawn unmirrored. Both
//! have the same triangles in the world, so the pictures must agree:
//! outside, light, shadow, cut-out, glass and normal map, as models,
//! children, instance batches, crowds, skinned models and glTF nodes, and
//! from the first frame after a scale changes sign. Skips without a GPU.
use super::render_test_support::{Image, Tolerance, diff_within, keep_image, offscreen_ctx};
use crate::anim::{AnimationClip, Skeleton, SkeletonJoint};
use crate::assets::MemorySource;
use crate::attach::Attached3D;
use crate::d3::{GltfOptions, GltfRoot, Transform};
use crate::prelude::*;
use crate::render::{
    AntiAliasing, Blend, Crowd, CrowdAnimation, CrowdInstance, CrowdLevel, CrowdOptions, InstanceBatch,
    InstanceBatchOptions, Material, MaterialDesc, Mesh, MeshData, Model, Stencil, StencilCompare, StencilFace, Tonemap,
};

const SIZE: (u32, u32) = (200, 150);
/// Both draw the same triangles, wound the other way: only rounding differs.
const SAME: Tolerance = Tolerance {
    channel: 6,
    outliers: 0.002,
    edge: 0,
};
/// One and three negative components, and another single one.
const SIGNS: [Vec3; 3] = [vec3(-1.0, 1.0, 1.0), vec3(-1.0, -1.0, -1.0), vec3(1.0, 1.0, -1.0)];

/// An L of two blocks and a one-sided sheet leaning on it: a shape no
/// mirroring or turning maps onto itself.
fn shape() -> MeshData {
    let mut mesh = MeshData::default();
    let mut add = |mut part: MeshData, by: Mat4| {
        part.positions.iter_mut().for_each(|p| *p = by.transform_point3(*p));
        let turn = glam::Mat3::from_mat4(by).inverse().transpose();
        part.normals.iter_mut().for_each(|n| *n = (turn * *n).normalize());
        mesh.append(&part).expect("plain meshes join");
    };
    let block = |size: Vec3, at: Vec3| Mat4::from_translation(at) * Mat4::from_scale(size);
    add(MeshData::cube(1.0), block(vec3(0.5, 1.4, 0.5), vec3(-0.35, 0.0, 0.0)));
    add(MeshData::cube(1.0), block(vec3(0.8, 0.45, 0.7), vec3(0.3, -0.45, 0.1)));
    add(
        MeshData::plane(0.7),
        Mat4::from_translation(vec3(0.35, 0.25, 0.1)) * Mat4::from_rotation_x(0.9),
    );
    mesh
}

/// `mesh` mirrored in itself by `signs`, still facing out.
fn mirrored(mesh: &MeshData, signs: Vec3) -> MeshData {
    let mut mesh = mesh.clone();
    mesh.positions.iter_mut().for_each(|p| *p *= signs);
    mesh.normals.iter_mut().for_each(|n| *n *= signs);
    if signs.element_product() < 0.0 {
        mesh.indices
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .for_each(|t| t.swap(1, 2));
    }
    mesh
}

/// The shape bound to the second of two joints, for skinned models.
fn skinned(mut mesh: MeshData) -> MeshData {
    let n = mesh.positions.len();
    mesh.joints = vec![[1, 0, 0, 0]; n];
    mesh.weights = vec![[1.0, 0.0, 0.0, 0.0]; n];
    mesh
}

fn skeleton(scale: Vec3) -> Skeleton {
    let armature = Transform {
        scale,
        ..Transform::default()
    };
    Skeleton::new(vec![
        SkeletonJoint::new("armature", None).with_rest(armature),
        SkeletonJoint::new("bone", 0),
    ])
}

struct Stage {
    ctx: Ctx,
    /// Materials by name.
    materials: Vec<(&'static str, Material)>,
}

impl Stage {
    fn new() -> Option<Self> {
        let mut ctx = offscreen_ctx(SIZE)?;
        ctx.scene3d.sky.atmosphere = false;
        ctx.scene3d.post.tonemap = Tonemap::None;
        ctx.scene3d.post.anti_aliasing = AntiAliasing::None;
        ctx.scene3d.post.bloom = 0.0;
        ctx.scene3d.post.ssr = 0.0;
        ctx.scene3d.lighting.sun_direction = vec3(-0.5, -1.0, -0.6).normalize();
        ctx.gfx.clear_color = Color::rgb(0.1, 0.1, 0.3);
        ctx.scene3d.camera.position = vec3(1.2, 1.8, 4.4);
        ctx.scene3d.camera.look_at(vec3(0.0, 0.1, 0.0));
        let ground = ctx.gfx.create_material(MaterialDesc::color(Color::rgb(0.6, 0.6, 0.6)));
        let ground = ctx.gfx.create_mesh(&MeshData::plane(12.0), ground);
        ctx.world
            .spawn((Transform::at(vec3(0.0, -0.75, 0.0)), Model::new(ground)));
        // Red to the right, green down, holes near one corner of each face.
        let (mut holes, mut bumps) = (Vec::new(), Vec::new());
        for y in 0..16u8 {
            for x in 0..16u8 {
                let hole = x < 6 && y < 5;
                holes.extend([80 + x * 11, 80 + y * 11, 90, if hole { 0 } else { 255 }]);
                // Leaning towards +u on the left half, up the image below.
                let lean = 0.6f32;
                let up = (1.0 - lean * lean).sqrt();
                let n = if x < 8 {
                    vec3(lean, 0.0, up)
                } else {
                    vec3(0.0, lean, up)
                };
                let n = (n * 0.5 + 0.5) * 255.0;
                bumps.extend([n.x as u8, n.y as u8, n.z as u8, 255]);
            }
        }
        let holes = ctx.gfx.create_texture(16, 16, &holes);
        let bumps = ctx.gfx.create_texture(16, 16, &bumps);
        let plain = MaterialDesc::color(Color::rgb(0.9, 0.5, 0.3)).with_texture(holes);
        // Draws its front faces only, by the stencil test.
        let fronts = literal!(Stencil {
            front: StencilFace::test(StencilCompare::Always),
            back: StencilFace::test(StencilCompare::Never),
            ..Stencil::default()
        });
        let mut materials = Vec::new();
        for (name, desc) in [
            ("one-sided", plain),
            ("double-sided", plain.with_double_sided(true)),
            ("normal map", plain.with_normal_map(bumps).with_roughness(0.35)),
            ("cut-out", plain.with_blend(Blend::Cutout)),
            (
                "cut-out, double-sided",
                plain.with_blend(Blend::Cutout).with_double_sided(true),
            ),
            (
                "glass",
                MaterialDesc::color(Color::rgba(0.3, 0.8, 0.9, 0.5)).with_blend(Blend::Transparent),
            ),
            (
                "stencil for front faces",
                plain.with_double_sided(true).with_stencil(fronts),
            ),
        ] {
            materials.push((name, ctx.gfx.create_material(desc)));
        }
        Some(Self { ctx, materials })
    }

    /// Draws a frame.
    fn frame(&mut self) -> Image {
        let path = std::env::temp_dir().join(format!(
            "ponko-mirrored-{}-{:?}.png",
            std::process::id(),
            std::thread::current().id()
        ));
        self.ctx.gfx.queue_screenshot(path.clone(), 0, None);
        assert_eq!(self.ctx.render_frame(), crate::render::FrameStatus::Offscreen);
        let shot = image::open(&path).expect("the frame was captured").to_rgba8();
        let _ = std::fs::remove_file(&path);
        Image {
            width: shot.width(),
            height: shot.height(),
            rgba: shot.into_raw(),
        }
    }

    /// The picture with a model of `mesh` at `at`, removed again.
    fn model(&mut self, mesh: Mesh, at: Transform) -> Image {
        let e = self.ctx.world.spawn((at, Model::new(mesh)));
        let image = self.frame();
        self.ctx.world.despawn(e);
        image
    }

    fn batch(&mut self, mesh: Mesh, at: &[Mat4]) -> InstanceBatch {
        self.ctx
            .gfx
            .create_instance_batch(mesh, at, InstanceBatchOptions::default())
    }
}

/// Side by side, `a` over `b`, kept for people to look at.
fn keep_pair(a: &Image, b: &Image) {
    let mut rgba = a.rgba.clone();
    rgba.extend_from_slice(&b.rgba);
    keep_image(&Image {
        width: a.width,
        height: a.height * 2,
        rgba,
    });
}

fn assert_twins(what: &str, drawn: &Image, twin: &Image) {
    keep_pair(drawn, twin);
    let d = diff_within(drawn, twin, SAME);
    assert!(d.within(SAME), "{what}: not as its twin ({d})");
}

fn assert_differ(what: &str, a: &Image, b: &Image) {
    let d = diff_within(a, b, SAME);
    assert!(
        d.outliers as f32 > 0.02 * d.pixels as f32,
        "{what}: the pictures should differ clearly ({d})"
    );
}

/// Where the tested thing stands: turned, so no face lines up with an axis.
fn place(signs: Vec3) -> Transform {
    Transform {
        position: vec3(0.1, 0.2, 0.0),
        rotation: Quat::from_euler(glam::EulerRot::YXZ, 0.6, 0.25, 0.1),
        scale: signs,
    }
}

#[test]
fn a_mirrored_model_is_drawn_as_its_twin_with_every_material() {
    let Some(mut s) = Stage::new() else { return };
    let shape = shape();
    for (name, material) in s.materials.clone() {
        let mesh = s.ctx.gfx.create_mesh(&shape, material);
        let unmirrored = s.model(mesh, place(Vec3::ONE));
        for signs in SIGNS {
            let twin = s.ctx.gfx.create_mesh(&mirrored(&shape, signs), material);
            let expected = s.model(twin, place(Vec3::ONE));
            let drawn = s.model(mesh, place(signs));
            assert_twins(&format!("{name}, scale {signs}"), &drawn, &expected);
            // Negative control: mirroring shows.
            assert_differ(name, &expected, &unmirrored);
        }
    }
}

#[test]
fn a_scale_changing_sign_shows_the_mirrored_model_in_that_frame() {
    let Some(mut s) = Stage::new() else { return };
    let (shape, signs) = (shape(), SIGNS[0]);
    let material = s.materials[0].1;
    let mesh = s.ctx.gfx.create_mesh(&shape, material);
    let twin = s.ctx.gfx.create_mesh(&mirrored(&shape, signs), material);
    let (plain, expected) = (s.model(mesh, place(Vec3::ONE)), s.model(twin, place(Vec3::ONE)));
    let e = s.ctx.world.spawn((place(Vec3::ONE), Model::new(mesh)));
    for _ in 0..3 {
        s.frame();
    }
    for _ in 0..2 {
        s.ctx.world.get_mut::<Transform>(e).unwrap().scale = signs;
        assert_twins("mirrored this frame", &s.frame(), &expected);
        s.ctx.world.get_mut::<Transform>(e).unwrap().scale = Vec3::ONE;
        assert_twins("turned back this frame", &s.frame(), &plain);
    }
}

#[test]
fn a_child_of_a_mirrored_parent_is_drawn_as_its_twin() {
    let Some(mut s) = Stage::new() else { return };
    let (shape, material) = (shape(), s.materials[0].1);
    let offset = Transform {
        position: vec3(0.2, 0.1, -0.1),
        rotation: Quat::from_euler(glam::EulerRot::YXZ, 0.5, 0.2, -0.3),
        scale: Vec3::splat(0.8),
    };
    // The twin has the child's place in its mesh, mirrored with it.
    let mut placed = shape.clone();
    let normal = glam::Mat3::from_quat(offset.rotation);
    placed
        .positions
        .iter_mut()
        .for_each(|p| *p = offset.matrix().transform_point3(*p));
    placed.normals.iter_mut().for_each(|n| *n = normal * *n);
    let mesh = s.ctx.gfx.create_mesh(&shape, material);
    for signs in SIGNS {
        let twin = s.ctx.gfx.create_mesh(&mirrored(&placed, signs), material);
        let expected = s.model(twin, place(Vec3::ONE));
        let parent = s.ctx.world.spawn((place(signs),));
        let link = Attached3D::to(parent).offset(offset);
        let child = s.ctx.world.spawn((Transform::default(), link, Model::new(mesh)));
        crate::systems::follow_attachments(&mut s.ctx);
        let drawn = s.frame();
        s.ctx.world.despawn(child);
        s.ctx.world.despawn(parent);
        assert_twins(&format!("child, parent scale {signs}"), &drawn, &expected);
    }
}

#[test]
fn mirrored_instances_are_drawn_as_their_twins() {
    let Some(mut s) = Stage::new() else { return };
    let (shape, signs) = (shape(), SIGNS[0]);
    let at = |x: f32, signs: Vec3| {
        let mut t = place(signs);
        t.position.x += x;
        t.matrix()
    };
    let xs = [-1.5, 0.0, 1.5];
    for (name, material) in s.materials.clone() {
        let mesh = s.ctx.gfx.create_mesh(&shape, material);
        let twin = s.ctx.gfx.create_mesh(&mirrored(&shape, signs), material);
        // Which of the three are mirrored: some, all, none.
        for which in [[false, true, false], [true; 3], [false; 3], [true, false, true]] {
            let models: Vec<_> = xs
                .iter()
                .zip(which)
                .map(|(&x, m)| {
                    let mut t = place(Vec3::ONE);
                    t.position.x += x;
                    s.ctx.world.spawn((t, Model::new(if m { twin } else { mesh })))
                })
                .collect();
            let expected = s.frame();
            for e in models {
                s.ctx.world.despawn(e);
            }
            let transforms: Vec<Mat4> = xs
                .iter()
                .zip(which)
                .map(|(&x, m)| at(x, if m { signs } else { Vec3::ONE }))
                .collect();
            let batch = s.batch(mesh, &transforms);
            assert_twins(&format!("{name}, batch {which:?}"), &s.frame(), &expected);
            s.ctx.gfx.free(batch);
            // Moved there from a batch with none mirrored, in one frame.
            let batch = s.batch(mesh, &xs.map(|x| at(x, Vec3::ONE)));
            s.frame();
            assert!(s.ctx.gfx.set_instance_transforms(batch, 0, &transforms));
            assert_twins(&format!("{name}, batch moved to {which:?}"), &s.frame(), &expected);
            s.ctx.gfx.free(batch);
        }
    }
}

fn crowd(s: &mut Stage, mesh: Mesh, skeleton: &Skeleton, at: &[Mat4]) -> Crowd {
    let still = AnimationClip::new("still", skeleton, Vec::new());
    let animation = CrowdAnimation::bake(skeleton, &[still.into()], 30.0);
    let people: Vec<_> = at.iter().map(|m| CrowdInstance::new(*m)).collect();
    s.ctx.gfx.create_crowd(
        &animation,
        &[CrowdLevel::new(mesh, 0.0, f32::INFINITY)],
        &people,
        CrowdOptions::default(),
    )
}

#[test]
fn mirrored_skinned_models_and_crowds_are_drawn_as_their_twins() {
    let Some(mut s) = Stage::new() else { return };
    let (shape, signs) = (skinned(shape()), SIGNS[0]);
    let (plain, turned) = (skeleton(Vec3::ONE), skeleton(signs));
    for (name, material) in s.materials.clone() {
        let mesh = s.ctx.gfx.create_skinned_mesh(&shape, material, &plain);
        let twin = s.ctx.gfx.create_mesh(&mirrored(&shape, signs), material);
        let same = s.ctx.gfx.create_mesh(&shape, material);
        let expected = s.model(twin, place(Vec3::ONE));
        let unmirrored = s.model(same, place(Vec3::ONE));
        // Mirrored by the model, by the armature, and by both (which is not
        // mirrored at all), and not mirrored.
        for (how, scale, skeleton, expected) in [
            ("model", signs, &plain, &expected),
            ("armature", Vec3::ONE, &turned, &expected),
            ("both", signs, &turned, &unmirrored),
            ("nothing", Vec3::ONE, &plain, &unmirrored),
        ] {
            let e = s.ctx.world.spawn((place(scale), Model::new(mesh), skeleton.clone()));
            let drawn = s.frame();
            s.ctx.world.despawn(e);
            assert_twins(&format!("{name}, skinned, mirrored by {how}"), &drawn, expected);
            let c = crowd(&mut s, mesh, skeleton, &[place(scale).matrix()]);
            let drawn = s.frame();
            s.ctx.gfx.free(c);
            assert_twins(&format!("{name}, crowd, mirrored by {how}"), &drawn, expected);
        }
        // One mirrored character beside one that is not, from an update.
        let beside = |x: f32, signs: Vec3| {
            let mut t = place(signs);
            t.position.x = x;
            t
        };
        let models = [
            s.ctx.world.spawn((beside(-1.0, Vec3::ONE), Model::new(same))),
            s.ctx.world.spawn((beside(1.0, Vec3::ONE), Model::new(twin))),
        ];
        let expected = s.frame();
        for e in models {
            s.ctx.world.despawn(e);
        }
        let (left, right) = (beside(-1.0, Vec3::ONE).matrix(), beside(1.0, signs).matrix());
        let c = crowd(&mut s, mesh, &plain, &[left, beside(1.0, Vec3::ONE).matrix()]);
        s.frame();
        assert!(s.ctx.gfx.update_crowd(c, &[left, right].map(CrowdInstance::new)));
        assert_twins(&format!("{name}, one of two characters"), &s.frame(), &expected);
        s.ctx.gfx.free(c);
    }
}

/// A `.gltf` of `mesh` on a node "Child" at `child` under a node "House"
/// with `scale`, and its buffer, the file `bin`.
fn gltf(mesh: &MeshData, child: Transform, scale: Vec3, uri: &str) -> (Vec<u8>, Vec<u8>) {
    let mut bin: Vec<u8> = Vec::new();
    for v in [&mesh.positions, &mesh.normals] {
        v.iter()
            .flat_map(|p| p.to_array())
            .for_each(|f| bin.extend(f.to_le_bytes()));
    }
    mesh.indices.iter().for_each(|i| bin.extend(i.to_le_bytes()));
    let (n, k) = (mesh.positions.len(), mesh.indices.len());
    let (lo, hi) = mesh
        .positions
        .iter()
        .fold((Vec3::MAX, Vec3::MIN), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
    let json = serde_json::json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [
            { "name": "House", "scale": scale.to_array(), "children": [1] },
            { "name": "Child", "mesh": 0, "translation": child.position.to_array(),
              "rotation": child.rotation.to_array(), "scale": child.scale.to_array() }
        ],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0, "NORMAL": 1 }, "indices": 2, "material": 0 }] }],
        "materials": [{ "pbrMetallicRoughness": { "baseColorFactor": [0.8, 0.3, 0.2, 1.0], "metallicFactor": 0.0 } }],
        "buffers": [{ "byteLength": bin.len(), "uri": uri }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": n * 12 },
            { "buffer": 0, "byteOffset": n * 12, "byteLength": n * 12 },
            { "buffer": 0, "byteOffset": n * 24, "byteLength": k * 4 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": n, "type": "VEC3",
              "min": lo.to_array(), "max": hi.to_array() },
            { "bufferView": 1, "componentType": 5126, "count": n, "type": "VEC3" },
            { "bufferView": 2, "componentType": 5125, "count": k, "type": "SCALAR" }
        ]
    });
    (json.to_string().into_bytes(), bin)
}

#[test]
fn a_turned_node_under_a_mirrored_gltf_node_is_drawn_as_its_twin() {
    let Some(mut s) = Stage::new() else { return };
    let shape = shape();
    let child = Transform {
        position: vec3(0.2, 0.0, 0.1),
        rotation: Quat::from_euler(glam::EulerRot::YXZ, 0.5, 0.2, -0.3),
        scale: Vec3::splat(0.9),
    };
    let mut placed = shape.clone();
    let normal = glam::Mat3::from_quat(child.rotation);
    placed
        .positions
        .iter_mut()
        .for_each(|p| *p = child.matrix().transform_point3(*p));
    placed.normals.iter_mut().for_each(|n| *n = normal * *n);
    for (i, signs) in SIGNS.into_iter().enumerate() {
        let (file, twin) = (format!("house{i}.gltf"), format!("twin{i}.gltf"));
        let (json, bin) = gltf(&shape, child, signs, &format!("house{i}.bin"));
        let whole = mirrored(&placed, signs);
        let (twin_json, twin_bin) = gltf(&whole, Transform::default(), Vec3::ONE, &format!("twin{i}.bin"));
        s.ctx.assets.add_source(
            MemorySource::new(format!("mem{i}"))
                .with(&file, json)
                .with(format!("house{i}.bin"), bin)
                .with(&twin, twin_json)
                .with(format!("twin{i}.bin"), twin_bin),
        );
        let mut picture = |file: &str| {
            let root = GltfRoot::spawn(&mut s.ctx, file, place(Vec3::ONE), GltfOptions::default()).unwrap();
            let image = s.frame();
            s.ctx.despawn_prefab(root);
            image
        };
        let (drawn, expected) = (picture(&file), picture(&twin));
        assert_twins(&format!("glTF scene, scale {signs}"), &drawn, &expected);
        // The whole file as one model.
        let mesh = s.ctx.gfx.load_mesh(&file);
        let drawn = s.model(mesh, place(Vec3::ONE));
        assert_twins(&format!("glTF model, scale {signs}"), &drawn, &expected);
    }
}
