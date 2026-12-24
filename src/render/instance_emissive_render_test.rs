//! Offscreen per-instance emission: of two copies of one mesh and one
//! material in one instance batch (or cell, or as two models), the one
//! whose emissive strength is on glows in the dark and the other, the
//! negative control, stays dark; on the GPU-driven path, the CPU path,
//! WebGL2's limits and the cells' shared vertices. Changing one copy's
//! strength uploads that copy's record alone, draws no more than before,
//! and its glow blooms as a material's does.
use super::gpu3d::{BatchPath, Route};
use super::render_test_support as support;
use super::static_batch_render_test::{BatchRig, RigSetup};
use crate::d3::Transform as Transform3D;
use crate::prelude::*;
use crate::render::traffic;
use crate::render::{GpuFeature, InstanceBatch, InstanceCell, MaterialDesc, Mesh, MeshData, Model, ModelEmissive};

/// Where the two copies stand: left and right of the camera's view.
pub(super) const LEFT: Vec3 = Vec3::new(-1.5, 0.0, 0.0);
pub(super) const RIGHT: Vec3 = Vec3::new(1.5, 0.0, 0.0);

/// A grey cube whose material glows orange.
pub(super) fn lamp_material() -> MaterialDesc {
    literal!(MaterialDesc {
        color: Color::rgb(0.3, 0.3, 0.3),
        emissive: Color::rgb(1.0, 0.5, 0.1),
        // Fully rough: no reflection of one copy shows on the other.
        roughness: 1.0,
        ..Default::default()
    })
}

/// A rig in the dark (no sun, no sky or ambient light), looking at the two
/// copies' places, and the lamp mesh.
pub(super) fn dark_rig(setup: RigSetup, path: BatchPath) -> Option<(BatchRig, Mesh)> {
    let mut rig = BatchRig::new(setup)?;
    rig.renderer.batching.path = path;
    // Index 0 is the left copy on every path.
    rig.keep_order = true;
    rig.ctx.scene3d.lighting.sun_intensity = 0.0;
    rig.ctx.scene3d.lighting.ambient_intensity = 0.0;
    rig.ctx.scene3d.post.bloom = 0.0;
    rig.ctx.scene3d.camera.position = vec3(0.0, 0.5, 6.0);
    rig.ctx.scene3d.camera.look_at(Vec3::ZERO);
    let mesh = rig.mesh(&MeshData::cube(1.0), lamp_material());
    Some((rig, mesh))
}

/// How bright the picture is around world point `p` (the mean of red,
/// green and blue over a 7x7 box), and `offset` pixels to its right.
pub(super) fn brightness(rig: &BatchRig, image: &support::Image, p: Vec3, offset: i32) -> f32 {
    let c = rig.ctx.scene3d.camera.view_proj() * p.extend(1.0);
    let ndc = c.truncate() / c.w;
    let x = ((ndc.x * 0.5 + 0.5) * image.width as f32) as i32 + offset;
    let y = ((0.5 - ndc.y * 0.5) * image.height as f32) as i32;
    let mut sum = 0.0;
    for dy in -3..=3 {
        for dx in -3..=3 {
            let px = image.pixel((x + dx) as u32, (y + dy) as u32);
            sum += f32::from(px[0]) + f32::from(px[1]) + f32::from(px[2]);
        }
    }
    sum / (49.0 * 3.0)
}

/// Sets the emissive strengths of `batch` from `first` on, on both sides
/// (as `Graphics` does with its renderer), and returns the bytes of batch
/// data that uploaded.
fn set_batch(rig: &mut BatchRig, batch: InstanceBatch, first: usize, emissive: &[f32]) -> u64 {
    traffic::take();
    assert!(rig.ctx.gfx.set_instance_emissive(batch, first, emissive));
    write_changed(rig, batch.id)
}

/// The same for `cell`.
fn set_cell(rig: &mut BatchRig, cell: InstanceCell, first: usize, emissive: &[f32]) -> u64 {
    traffic::take();
    assert!(rig.ctx.gfx.set_instance_cell_emissive(cell, first, emissive));
    let row = rig.ctx.gfx.instance_cell_row(cell).expect("uploaded");
    write_changed(rig, row)
}

/// Hands the instances the last emissive change changed to the renderer.
fn write_changed(rig: &mut BatchRig, row: u32) -> u64 {
    let assets = &rig.ctx.gfx.assets3d;
    let batch = assets.instance_batches[row as usize].as_ref().expect("live");
    rig.renderer
        .write_instance_records(&rig.gpu.queue, row, batch, &assets.emissive_changed);
    traffic::take().static_batches
}

/// Asserts the left copy glows and the right one is dark in `image`.
fn assert_left_lit(what: &str, rig: &BatchRig, image: &support::Image) {
    let (lit, dark) = (brightness(rig, image, LEFT, 0), brightness(rig, image, RIGHT, 0));
    eprintln!("{what}: lit copy {lit:.1}, dark copy {dark:.1}");
    assert!(lit > 60.0, "{what}: the copy with emission on glows: {lit}");
    assert!(dark < 6.0, "{what}: the copy with emission off is dark: {dark}");
}

/// The bytes of one instance where a batch on `route` keeps it.
fn record_bytes(route: Route) -> u64 {
    match route {
        Route::Gpu => 96,
        _ => size_of::<crate::three::Instance3D>() as u64,
    }
}

/// One batch of two copies, the left lit and the right dark; then one copy
/// switched: only it is uploaded, and the picture follows.
fn lit_and_dark_copies(setup: RigSetup, path: BatchPath, route: Route) {
    let Some((mut rig, mesh)) = dark_rig(setup, path) else {
        return;
    };
    // A forced CPU path on a device without compute culling (as one on
    // `PONKO_GPU_TIER=webgl2`'s limits) is routed there for that reason.
    let route = if route == Route::CpuSmall && !support::available(&rig.gpu.device, GpuFeature::ComputeCulling) {
        Route::CpuNoCompute
    } else {
        route
    };
    let transforms = [Mat4::from_translation(LEFT), Mat4::from_translation(RIGHT)];
    let batch = rig.batch(mesh, &transforms, Default::default());
    assert_eq!(rig.renderer.batch_route(batch.id), Some(route));
    // As made: both copies glow as their material says.
    let image = rig.image();
    let both = [LEFT, RIGHT].map(|p| brightness(&rig, &image, p, 0));
    assert!(
        both.iter().all(|&b| b > 60.0),
        "{route:?}: both glow by default: {both:?}"
    );
    let draws = rig.frame().changes.draws;
    // The right one off: one instance, one record uploaded.
    let bytes = set_batch(&mut rig, batch, 1, &[0.0]);
    assert_eq!(bytes, record_bytes(route), "{route:?}: one instance's record uploaded");
    let image = rig.image();
    assert_left_lit(&format!("{route:?}"), &rig, &image);
    assert_eq!(
        rig.frame().changes.draws,
        draws,
        "{route:?}: no more draws for lit and dark copies"
    );
    // Setting what is already set uploads nothing.
    assert_eq!(set_batch(&mut rig, batch, 0, &[1.0, 0.0]), 0, "{route:?}: unchanged");
    // Switched round, brighter: both change.
    let bytes = set_batch(&mut rig, batch, 0, &[0.0, 3.0]);
    assert_eq!(bytes, 2 * record_bytes(route), "{route:?}: two records");
    let image = rig.image();
    let (left, right) = (brightness(&rig, &image, LEFT, 0), brightness(&rig, &image, RIGHT, 0));
    assert!(
        left < 6.0 && right > both[1] + 20.0,
        "{route:?}: the left off, the right brighter than at 1: {left} {right} (was {})",
        both[1]
    );
    // New transforms set every strength back to 1.
    let moved = rig.ctx.gfx.update_instance_batch(batch, &transforms);
    assert!(moved);
    let data = rig.ctx.gfx.assets3d.instance_batches[batch.id as usize].as_ref();
    rig.renderer
        .set_instance_batch(&rig.gpu.device, &rig.gpu.queue, batch.id, data);
    assert_eq!(rig.ctx.gfx.instance_emissive(batch, 0), Some(1.0));
    let image = rig.image();
    let both = [LEFT, RIGHT].map(|p| brightness(&rig, &image, p, 0));
    assert!(both.iter().all(|&b| b > 60.0), "{route:?}: both glow again: {both:?}");
}

#[test]
fn a_batch_draws_a_lit_and_a_dark_copy_of_one_mesh_on_the_gpu_driven_path() {
    let Some(rig) = BatchRig::new(RigSetup::default()) else {
        return;
    };
    if !support::needs(&rig.gpu.device, GpuFeature::ComputeCulling) {
        return;
    }
    drop(rig);
    lit_and_dark_copies(RigSetup::default(), BatchPath::Gpu, Route::Gpu);
}

#[test]
fn a_batch_draws_a_lit_and_a_dark_copy_of_one_mesh_on_the_cpu_path() {
    lit_and_dark_copies(RigSetup::default(), BatchPath::Cpu, Route::CpuSmall);
}

#[test]
fn a_batch_draws_a_lit_and_a_dark_copy_of_one_mesh_at_webgl2_limits() {
    let webgl2 = RigSetup {
        compute: false,
        ..Default::default()
    };
    lit_and_dark_copies(webgl2, BatchPath::Auto, Route::CpuNoCompute);
}

#[test]
fn cells_draw_lit_and_dark_copies_and_upload_only_the_changed_one() {
    for path in [BatchPath::Cpu, BatchPath::Gpu] {
        let Some((mut rig, mesh)) = dark_rig(RigSetup::default(), path) else {
            return;
        };
        if path == BatchPath::Gpu && !support::needs(&rig.gpu.device, GpuFeature::ComputeCulling) {
            return;
        }
        let batch = rig.batch(mesh, &[], Default::default());
        // Two cells: one brings its strengths, as a streamed cell's data
        // does; the other is set after it is uploaded.
        let left = rig
            .ctx
            .gfx
            .add_instance_cell(batch, &[Mat4::from_translation(LEFT)], &[]);
        let right = rig
            .ctx
            .gfx
            .add_instance_cell(batch, &[Mat4::from_translation(RIGHT)], &[]);
        for cell in [left, right] {
            let row = rig.ctx.gfx.instance_cell_row(cell).expect("uploaded");
            let data = rig.ctx.gfx.assets3d.instance_batches[row as usize].as_ref();
            rig.renderer
                .set_instance_batch(&rig.gpu.device, &rig.gpu.queue, row, data);
        }
        let route = rig
            .renderer
            .batch_route(rig.ctx.gfx.instance_cell_row(right).unwrap())
            .unwrap();
        assert_eq!(set_cell(&mut rig, right, 0, &[0.0]), record_bytes(route), "{path:?}");
        let image = rig.image();
        assert_left_lit(&format!("cells, {path:?}"), &rig, &image);
        assert_eq!(rig.ctx.gfx.instance_cell_emissive(right, 0), Some(0.0));
        assert_eq!(rig.ctx.gfx.instance_cell_emissive(left, 0), Some(1.0));
    }
}

#[test]
fn a_streamed_cell_brings_its_emissive_strengths() {
    let Some((mut rig, mesh)) = dark_rig(RigSetup::default(), BatchPath::Cpu) else {
        return;
    };
    let batch = rig.batch(mesh, &[], Default::default());
    let data = crate::render::InstanceCellData::new(vec![Mat4::from_translation(LEFT), Mat4::from_translation(RIGHT)])
        .with_emissive(vec![1.0, 0.0]);
    let cell = rig
        .ctx
        .gfx
        .stream_instance_cell(batch, crate::streaming::Job::spawn(move || data));
    rig.ctx.finish_uploads();
    let row = rig.ctx.gfx.instance_cell_row(cell).expect("uploaded");
    let data = rig.ctx.gfx.assets3d.instance_batches[row as usize].as_ref();
    rig.renderer
        .set_instance_batch(&rig.gpu.device, &rig.gpu.queue, row, data);
    let image = rig.image();
    assert_left_lit("a streamed cell", &rig, &image);
}

#[test]
fn models_draw_lit_and_dark_with_model_emissive() {
    let Some((mut rig, mesh)) = dark_rig(RigSetup::default(), BatchPath::Auto) else {
        return;
    };
    rig.ctx.world.spawn((Transform3D::at(LEFT), Model::new(mesh)));
    let right = rig
        .ctx
        .world
        .spawn((Transform3D::at(RIGHT), Model::new(mesh), ModelEmissive(0.0)));
    let image = rig.image();
    assert_left_lit("models", &rig, &image);
    // Switched on: the component's change reaches the model's instance.
    rig.ctx.world.insert(right, ModelEmissive(1.0));
    let image = rig.image();
    let both = [LEFT, RIGHT].map(|p| brightness(&rig, &image, p, 0));
    assert!(both.iter().all(|&b| b > 60.0), "both glow: {both:?}");
    // Removed: as the material says.
    rig.ctx.world.insert(right, ModelEmissive(0.0));
    let _ = rig.image();
    let _ = rig.ctx.world.remove::<ModelEmissive>(right);
    let image = rig.image();
    let after = brightness(&rig, &image, RIGHT, 0);
    assert!((after - both[1]).abs() < 2.0, "without the component, as at 1: {after}");
}

/// The picture of the two copies with bloom on (a low threshold, so the
/// material's glow blooms), after a frame to settle: as one batch with
/// `emissive` strengths, or (`None`) as two models of two materials, the
/// lamp's and the same without emission.
fn bloomed(emissive: Option<[f32; 2]>) -> Option<(support::Image, support::Image)> {
    let (mut rig, mesh) = dark_rig(RigSetup::default(), BatchPath::Cpu)?;
    match emissive {
        Some(strengths) => {
            let transforms = [Mat4::from_translation(LEFT), Mat4::from_translation(RIGHT)];
            let batch = rig.batch(mesh, &transforms, Default::default());
            set_batch(&mut rig, batch, 0, &strengths);
        }
        None => {
            let dark = literal!(MaterialDesc {
                emissive: Color::BLACK,
                ..lamp_material()
            });
            let unlit = rig.mesh(&MeshData::cube(1.0), dark);
            rig.ctx.world.spawn((Transform3D::at(LEFT), Model::new(mesh)));
            rig.ctx.world.spawn((Transform3D::at(RIGHT), Model::new(unlit)));
        }
    }
    let _ = rig.image();
    let plain = rig.image();
    rig.ctx.scene3d.post.bloom = 1.0;
    rig.ctx.scene3d.post.bloom_threshold = 0.2;
    let _ = rig.image();
    let bloomed = rig.image();
    support::keep_image(&plain);
    support::keep_image(&bloomed);
    Some((plain, bloomed))
}

#[test]
fn a_lit_copys_glow_blooms_as_a_materials_does_and_a_dark_ones_does_not() {
    let Some((plain, batch)) = bloomed(Some([1.0, 0.0])) else {
        return;
    };
    let Some((_, materials)) = bloomed(None) else {
        return;
    };
    let Some((dark_plain, dark)) = bloomed(Some([0.0, 0.0])) else {
        return;
    };
    let differ = |a: &support::Image, b: &support::Image| {
        a.rgba.iter().zip(&b.rgba).filter(|(x, y)| x.abs_diff(**y) > 2).count()
    };
    // Positive control: bloom changes the picture of a glowing copy.
    let bloom = differ(&plain, &batch);
    assert!(bloom > 100, "bloom changes {bloom} channels");
    // Bloom takes a copy's glow as it takes a material's: the same picture
    // as a lit and an unlit material.
    let off = differ(&batch, &materials);
    assert!(off == 0, "{off} channels differ from two materials with bloom");
    // Negative control: two dark copies bloom nothing.
    let none = differ(&dark_plain, &dark);
    assert!(none == 0, "dark copies: bloom changes {none} channels");
    assert!(
        dark.rgba.chunks(4).all(|p| p[..3] == [0, 0, 0]),
        "dark copies draw black"
    );
}

#[test]
fn emission_casts_no_shadow_and_shadows_are_unchanged() {
    // A lit and a dark copy under the sun over a ground: the shadow maps
    // draw the same whatever the copies' strengths.
    let Some((mut rig, mesh)) = dark_rig(RigSetup::default(), BatchPath::Cpu) else {
        return;
    };
    super::static_batch_render_test::ground(&mut rig);
    rig.ctx.scene3d.lighting.sun_intensity = 3.0;
    rig.ctx.scene3d.lighting.shadows = true;
    rig.ctx.scene3d.camera.position = vec3(0.0, 6.0, 8.0);
    rig.ctx.scene3d.camera.look_at(Vec3::ZERO);
    let up = Mat4::from_translation(vec3(0.0, 1.0, 0.0));
    let transforms = [up * Mat4::from_translation(LEFT), up * Mat4::from_translation(RIGHT)];
    let batch = rig.batch(mesh, &transforms, Default::default());
    let before = rig.image();
    set_batch(&mut rig, batch, 0, &[0.0, 0.0]);
    let after = rig.image();
    // The ground (the image's lower edge rows, away from the cubes) is the
    // same: its light and shadows don't depend on the copies' emission.
    let rows = before.height - 12..before.height;
    for y in rows {
        for x in 0..before.width {
            let (a, b) = (before.pixel(x, y), after.pixel(x, y));
            assert!(
                (0..3).all(|k| a[k].abs_diff(b[k]) <= 1),
                "ground pixel ({x}, {y}) changed: {a:?} vs {b:?}"
            );
        }
    }
}

/// A material shader that adds a green glow of its own, as strong as the
/// copy's emissive strength, to the (already multiplied) material's.
const OWN_GLOW: &str = "
fn surface(s: Surface) -> Surface {
    var o = s;
    o.emissive = s.emissive + vec3<f32>(0.0, 0.8, 0.0) * ponko_instance_emissive();
    return o;
}
";

#[test]
fn a_material_shader_reads_each_copys_emissive_strength() {
    let Some((mut rig, _)) = dark_rig(RigSetup::default(), BatchPath::Cpu) else {
        return;
    };
    let shader = rig.ctx.gfx.create_shader("own glow", OWN_GLOW);
    rig.renderer
        .create_shader(&rig.gpu.device, "own glow", OWN_GLOW)
        .expect("compiles");
    let mesh = rig.mesh(
        &MeshData::cube(1.0),
        literal!(MaterialDesc {
            shader: Some(shader),
            ..lamp_material()
        }),
    );
    let transforms = [Mat4::from_translation(LEFT), Mat4::from_translation(RIGHT)];
    let batch = rig.batch(mesh, &transforms, Default::default());
    set_batch(&mut rig, batch, 1, &[0.0]);
    let image = rig.image();
    // Off, neither the material's glow nor the shader's own shows.
    assert_left_lit("a material shader", &rig, &image);
    let c = rig.ctx.scene3d.camera.view_proj() * LEFT.extend(1.0);
    let (x, y) = ((c.x / c.w * 0.5 + 0.5) * 128.0, (0.5 - c.y / c.w * 0.5) * 128.0);
    let lit = image.pixel(x as u32, y as u32);
    assert!(lit[1] > 200, "the shader's own green glows on the lit copy: {lit:?}");
}
