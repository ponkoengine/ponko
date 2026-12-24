//! Meshes updated in place (`Graphics::update_mesh`), through a game's own
//! frame (`Ctx::render_frame` with the offscreen renderer): models and
//! instance batches of the handle draw the new geometry where it now is,
//! culled by its new bounds, the meshes beside it in the shared arena keep
//! theirs, and updating it again and again neither grows the arena nor
//! uses new handles. Each test has its negative control. Skips without a
//! GPU (a skip is not a pass).
use super::render_test_support::{Image, keep_image, offscreen_ctx};
use crate::prelude::*;
use crate::render::{InstanceBatchOptions, Material, MaterialDesc, Mesh, MeshData, Model, RenderTarget, TargetCamera};

const SIZE: (u32, u32) = (96, 64);

fn glow(color: Color) -> MaterialDesc {
    literal!(MaterialDesc {
        color: Color::BLACK,
        emissive: color,
        ..Default::default()
    })
}

/// `data` moved by `x` along X.
fn shifted(mut data: MeshData, x: f32) -> MeshData {
    for p in &mut data.positions {
        p.x += x;
    }
    data
}

/// A game with a black background, no sky and no shadows, and a camera
/// (also a target camera into an HDR target) looking at the origin from
/// 8 m in front: X from about -6 to 6 is in view.
struct Scene {
    ctx: crate::ctx::Ctx,
    target: RenderTarget,
}

impl Scene {
    fn new() -> Option<Self> {
        let mut ctx = offscreen_ctx(SIZE)?;
        ctx.scene3d.sky.atmosphere = false;
        ctx.scene3d.lighting.shadows = false;
        ctx.gfx.clear_color = Color::BLACK;
        let target = ctx.gfx.create_render_target(SIZE.0, SIZE.1);
        let mut camera = ctx.scene3d.camera;
        camera.position = vec3(0.0, 0.0, 8.0);
        camera.look_at(Vec3::ZERO);
        ctx.scene3d.camera = camera;
        ctx.scene3d
            .passes
            .target_cameras
            .push(TargetCamera::new(camera, target));
        Some(Self { ctx, target })
    }

    fn mesh(&mut self, data: &MeshData, color: Color) -> (Mesh, Material) {
        let material = self.ctx.gfx.create_material(glow(color));
        (self.ctx.gfx.create_mesh(data, material), material)
    }

    /// Draws two frames and reads the target: for each third of the
    /// picture (left, middle, right), the share of its texels where
    /// `channel` clearly glows.
    fn thirds(&mut self, channel: usize) -> [f32; 3] {
        self.ctx.render_frame();
        self.ctx.render_frame();
        let renderer = self.ctx.gfx.renderer.as_ref().expect("an offscreen renderer");
        let (bytes, width, height) = renderer
            .read_texture_level(self.target.texture().id, 0)
            .expect("the render target");
        let texels: Vec<[f32; 4]> = bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|p| std::array::from_fn(|i| half::f16::from_le_bytes([p[2 * i], p[2 * i + 1]]).to_f32()))
            .collect();
        let encode = |v: f32| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
        keep_image(&Image {
            width,
            height,
            rgba: texels
                .iter()
                .flat_map(|c| [encode(c[0]), encode(c[1]), encode(c[2]), 255])
                .collect(),
        });
        let third = width / 3;
        std::array::from_fn(|t| {
            let mut lit = 0;
            for y in 0..height {
                for x in t as u32 * third..(t as u32 + 1) * third {
                    let c = texels[(y * width + x) as usize];
                    lit += usize::from(c[channel] > 0.3 && (0..3).all(|i| i == channel || c[i] < 0.1));
                }
            }
            lit as f32 / (third * height) as f32
        })
    }

    /// The renderer's meshes and their GPU bytes.
    fn residency(&self) -> (usize, u64) {
        let r = self.ctx.gfx.renderer.as_ref().and_then(|r| r.residency()).unwrap();
        (r.meshes, r.mesh_bytes)
    }
}

#[test]
fn a_model_draws_its_meshs_new_geometry_and_the_meshes_beside_it_keep_theirs() {
    let Some(mut scene) = Scene::new() else { return };
    let (red, _) = scene.mesh(&shifted(MeshData::cube(1.5), -3.5), Color::RED);
    // Made after the red mesh, so it lies after it in the arena: a red
    // mesh that grows has to move.
    let (green, _) = scene.mesh(&MeshData::cube(1.5), Color::GREEN);
    scene
        .ctx
        .world
        .spawn((crate::d3::Transform::default(), Model::new(red)));
    scene
        .ctx
        .world
        .spawn((crate::d3::Transform::default(), Model::new(green)));
    let [left, _, right] = scene.thirds(0);
    eprintln!("before: red left {left:.3}, right {right:.3}");
    assert!(left > 0.05 && right == 0.0, "the red cube is on the left");
    let (meshes, _) = scene.residency();

    // Grows (a sphere has more corners than a cube): moved in the arena.
    let ball = shifted(MeshData::sphere(1.0, 32), 3.5);
    scene.ctx.gfx.update_mesh(red, &ball);
    let [left, _, right] = scene.thirds(0);
    let [_, middle, _] = scene.thirds(1);
    eprintln!("grown: red left {left:.3}, right {right:.3}; green middle {middle:.3}");
    assert!(left == 0.0 && right > 0.05, "the red mesh is a ball on the right now");
    assert!(middle > 0.05, "the green mesh beside it in the arena still draws");

    // Shrinks (back to a cube): in place.
    scene.ctx.gfx.update_mesh(red, &shifted(MeshData::cube(1.0), 3.5));
    let [left, _, small] = scene.thirds(0);
    assert!(
        left == 0.0 && small > 0.02 && small < right,
        "a smaller cube on the right: {small:.3}"
    );

    // Updated many times, alternating sizes: no new meshes, and the arena
    // doesn't grow past what the larger shape needs once.
    let (_, settled) = {
        scene.ctx.gfx.update_mesh(red, &ball);
        scene.thirds(0);
        scene.residency()
    };
    for i in 0..40 {
        let data = if i % 2 == 0 {
            shifted(MeshData::cube(1.0), 3.5)
        } else {
            ball.clone()
        };
        scene.ctx.gfx.update_mesh(red, &data);
        scene.ctx.render_frame();
    }
    let (after, bytes) = scene.residency();
    eprintln!("meshes {meshes} -> {after}, arena {settled} -> {bytes} bytes");
    assert_eq!(after, meshes, "no new meshes");
    assert!(bytes <= settled, "the arena didn't grow: {settled} -> {bytes}");
    assert!(scene.ctx.gfx.is_live(red));
    let [_, middle, _] = scene.thirds(1);
    assert!(middle > 0.05, "the green mesh still draws");
}

#[test]
fn a_model_is_culled_by_its_meshs_new_bounds() {
    let Some(mut scene) = Scene::new() else { return };
    // Far out of view on the left: culled.
    let far = shifted(MeshData::cube(1.5), -40.0);
    let (red, material) = scene.mesh(&far, Color::RED);
    scene
        .ctx
        .world
        .spawn((crate::d3::Transform::default(), Model::new(red)));
    assert_eq!(scene.thirds(0), [0.0; 3], "out of view");
    let near = MeshData::cube(1.5);
    let parts = [(0..near.indices.len() as u32, material)];

    // Negative control: the geometry moved into view on the GPU, but the
    // engine still culls the model with the old bounds, so it isn't drawn.
    let renderer = scene.ctx.gfx.renderer.as_mut().unwrap();
    renderer.update_mesh(red.slot(), &near, &parts);
    let stale = scene.thirds(0);
    eprintln!("bounds not updated: {stale:?}");
    assert_eq!(stale, [0.0; 3], "culled with the old bounds");

    scene.ctx.gfx.update_mesh(red, &near);
    let [_, middle, _] = scene.thirds(0);
    eprintln!("updated: red middle {middle:.3}");
    assert!(middle > 0.05, "the new bounds are in view: drawn");
}

fn batch_draws_the_new_geometry(instances: usize) {
    let Some(mut scene) = Scene::new() else { return };
    // Far out of view on the left: its cells are culled.
    let cube = shifted(MeshData::cube(1.5), -40.0);
    let (blue, material) = scene.mesh(&cube, Color::BLUE);
    // After it in the arena, so the blue mesh moves when it grows.
    let (_after, _) = scene.mesh(&MeshData::cube(0.5), Color::GREEN);
    let batch =
        scene
            .ctx
            .gfx
            .create_instance_batch(blue, &vec![Mat4::IDENTITY; instances], InstanceBatchOptions::default());
    assert_eq!(scene.thirds(2), [0.0; 3], "{instances} instances: out of view");
    let renderer = scene.ctx.gfx.renderer.as_ref().and_then(|r| r.renderer3d()).unwrap();
    let stats = renderer.instance_batch_stats();
    eprintln!("{instances} instances: {} on the GPU path", stats.gpu_driven);
    if instances < super::capabilities::GPU_BATCH_MIN as usize {
        assert_eq!(stats.gpu_driven, 0, "the CPU path");
    } else {
        assert_eq!(
            stats.gpu_driven + stats.cpu_no_compute,
            1,
            "the GPU path where it has compute"
        );
    }
    let ball = shifted(MeshData::sphere(1.0, 32), 3.5);

    // Negative control: the mesh updated on the GPU without the batch
    // built and handed over again: its cells keep the old bounds (out of
    // view) and, on the GPU path, its draws the old place in the arena.
    let parts = [(0..ball.indices.len() as u32, material)];
    scene
        .ctx
        .gfx
        .renderer
        .as_mut()
        .unwrap()
        .update_mesh(blue.slot(), &ball, &parts);
    let stale = scene.thirds(2);
    eprintln!("batch not handed over: {stale:?}");
    assert_eq!(stale, [0.0; 3], "still culled, or drawing the old cube");

    scene.ctx.gfx.update_mesh(blue, &ball);
    let [left, middle, right] = scene.thirds(2);
    eprintln!("updated: blue left {left:.3}, middle {middle:.3}, right {right:.3}");
    assert!(
        left == 0.0 && middle == 0.0 && right > 0.05,
        "the batch draws the ball on the right"
    );
    assert!(scene.ctx.gfx.is_live(batch));
}

#[test]
fn an_instance_batch_on_the_cpu_path_draws_its_meshs_new_geometry() {
    batch_draws_the_new_geometry(3);
}

#[test]
fn an_instance_batch_on_the_gpu_path_draws_its_meshs_new_geometry() {
    batch_draws_the_new_geometry(super::capabilities::GPU_BATCH_MIN as usize);
}

/// What a frame that changes one model's mesh costs on the game's thread:
/// the call that changes it (`update_mesh`, or `create_mesh`, pointing the
/// model at the new mesh and freeing the old) and the frame that draws it
/// (which uploads the geometry), the median of many, for meshes of about
/// 1k, 10k and 100k triangles. Prints the numbers.
/// `cargo test --release --lib --features gpu-tests,window -- --ignored mesh_update_cost --nocapture`
#[test]
#[ignore = "a measurement: prints numbers"]
fn mesh_update_cost() {
    let Some(mut scene) = Scene::new() else { return };
    let material = scene.ctx.gfx.default_material();
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let ms = |since: std::time::Instant| since.elapsed().as_secs_f64() * 1e3;
    for segments in [32, 100, 316] {
        // Two shapes of the same size, alternated so every frame changes.
        let shapes = [MeshData::sphere(1.0, segments), MeshData::sphere(1.2, segments)];
        let triangles = shapes[0].indices.len() / 3;
        let frames = if triangles > 50_000 { 40 } else { 200 };
        let mesh = scene.ctx.gfx.create_mesh(&shapes[0], material);
        let model = scene
            .ctx
            .world
            .spawn((crate::d3::Transform::default(), Model::new(mesh)));
        for _ in 0..5 {
            scene.ctx.render_frame();
        }
        let (mut idle, mut update_call, mut update_frame) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..frames {
            let t = std::time::Instant::now();
            scene.ctx.render_frame();
            idle.push(ms(t));
            let t = std::time::Instant::now();
            scene.ctx.gfx.update_mesh(mesh, &shapes[i % 2]);
            update_call.push(ms(t));
            let t = std::time::Instant::now();
            scene.ctx.render_frame();
            update_frame.push(ms(t));
        }
        let (mut remake_call, mut remake_frame) = (Vec::new(), Vec::new());
        let mut current = mesh;
        for i in 0..frames {
            let t = std::time::Instant::now();
            let next = scene.ctx.gfx.create_mesh(&shapes[i % 2], material);
            scene.ctx.world.get_mut::<Model>(model).unwrap().mesh = next;
            scene.ctx.gfx.free(current);
            current = next;
            remake_call.push(ms(t));
            let t = std::time::Instant::now();
            scene.ctx.render_frame();
            remake_frame.push(ms(t));
        }
        println!(
            "{triangles:>6} triangles: frame alone {:.3} ms | update_mesh call {:.3} ms + frame {:.3} ms | \
             create+repoint+free call {:.3} ms + frame {:.3} ms",
            median(idle),
            median(update_call),
            median(update_frame),
            median(remake_call),
            median(remake_frame),
        );
        scene.ctx.world.despawn(model);
        scene.ctx.gfx.free(current);
    }
}
