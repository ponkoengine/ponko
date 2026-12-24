//! Offscreen per-instance custom values and partial moves.
//!
//! Custom values: two copies of one mesh and one material in one instance
//! batch (or cell) take their colour from their own custom value in a
//! material shader, on the GPU-driven path, the CPU path and WebGL2's
//! limits; given the same value (the negative control) they draw the same.
//! A shader that doesn't read the value draws a batch that has them as one
//! without; one that reads it reads zero where nothing was set; the
//! `vertex` stage reads it too.
//!
//! Partial moves: an instance moved with `set_instance_transforms` draws
//! where it went and not where it was, even from a cell that was out of
//! view, while only its record (and on the GPU-driven path its cell's box)
//! is uploaded.
use super::gpu3d::{BatchPath, Route};
use super::instance_emissive_render_test::{LEFT, RIGHT, brightness, dark_rig, lamp_material};
use super::render_test_support as support;
use super::static_batch_render_test::{BatchRig, RigSetup};
use crate::prelude::*;
use crate::render::traffic;
use crate::render::{GpuFeature, InstanceBatch, InstanceCell, MaterialDesc, Mesh, MeshData};

/// Paints each copy unlit in the colour of its custom value's red, green
/// and blue.
const PAINT: &str = "
fn surface(s: Surface) -> Surface {
    var o = s;
    o.unlit = true;
    o.albedo = vec3<f32>(0.0);
    o.emissive = ponko_instance_custom().rgb;
    return o;
}
";

/// Lifts each copy by its custom value's w in `vertex`, and draws it white.
const LIFT: &str = "
fn vertex(v: Vertex) -> Vertex {
    var o = v;
    o.position.y += ponko_instance_custom().w;
    return o;
}
fn surface(s: Surface) -> Surface {
    var o = s;
    o.unlit = true;
    o.albedo = vec3<f32>(0.0);
    o.emissive = vec3<f32>(1.0);
    return o;
}
";

const RED: Vec4 = Vec4::new(1.0, 0.0, 0.0, 0.0);
const BLUE: Vec4 = Vec4::new(0.0, 0.0, 1.0, 0.0);

/// A cube drawn with material shader `code`.
fn shaded_cube(rig: &mut BatchRig, name: &str, code: &str) -> Mesh {
    let shader = rig.ctx.gfx.create_shader(name, code);
    rig.renderer
        .create_shader(&rig.gpu.device, name, code)
        .expect("compiles");
    rig.mesh(
        &MeshData::cube(1.0),
        literal!(MaterialDesc {
            shader: Some(shader),
            ..lamp_material()
        }),
    )
}

/// The mean colour (0 to 255 a channel) of a 7x7 box around world point
/// `p` in `image`.
fn color_at(rig: &BatchRig, image: &support::Image, p: Vec3) -> Vec3 {
    let c = rig.ctx.scene3d.camera.view_proj() * p.extend(1.0);
    let ndc = c.truncate() / c.w;
    let x = ((ndc.x * 0.5 + 0.5) * image.width as f32) as i32;
    let y = ((0.5 - ndc.y * 0.5) * image.height as f32) as i32;
    let mut sum = Vec3::ZERO;
    for dy in -3..=3 {
        for dx in -3..=3 {
            let px = image.pixel((x + dx) as u32, (y + dy) as u32);
            sum += Vec3::new(f32::from(px[0]), f32::from(px[1]), f32::from(px[2]));
        }
    }
    sum / 49.0
}

/// Asserts the copy at `p` is drawn mostly in `channel` (0 red, 2 blue).
fn assert_tinted(what: &str, rig: &BatchRig, image: &support::Image, p: Vec3, channel: usize) {
    let c = color_at(rig, image, p);
    eprintln!("{what}: {c:?} at {p}");
    assert!(
        c[channel] > 150.0,
        "{what}: the copy at {p} is drawn in its colour: {c:?}"
    );
    for other in (0..3).filter(|&k| k != channel) {
        assert!(c[other] < 30.0, "{what}: and only in it: {c:?}");
    }
}

/// A forced CPU path on a device without compute culling (as one on
/// `PONKO_GPU_TIER=webgl2`'s limits) is routed there for that reason.
fn expected_route(rig: &BatchRig, route: Route) -> Route {
    if route == Route::CpuSmall && !support::available(&rig.gpu.device, GpuFeature::ComputeCulling) {
        Route::CpuNoCompute
    } else {
        route
    }
}

/// Whether `path` can run on the rig's device (logged as a skip if not).
fn runs(rig: &BatchRig, path: BatchPath) -> bool {
    path != BatchPath::Gpu || support::needs(&rig.gpu.device, GpuFeature::ComputeCulling)
}

/// Sets custom values on the engine's side and hands the batch's change to
/// the renderer as `Graphics` does: the whole batch the first time (it
/// takes room for them then), else its changed records. The bytes of batch
/// data that uploaded.
fn set_custom(rig: &mut BatchRig, batch: InstanceBatch, first: usize, values: &[Vec4]) -> u64 {
    let had = rig.ctx.gfx.assets3d.instance_batches[batch.id as usize]
        .as_ref()
        .is_some_and(|b| b.custom.is_some());
    traffic::take();
    assert!(rig.ctx.gfx.set_instance_custom(batch, first, values));
    if had {
        write_changed(rig, batch.id)
    } else {
        rig.upload(batch);
        traffic::take().static_batches
    }
}

/// The same for `cell`, whose row has custom values already.
fn set_cell_custom(rig: &mut BatchRig, cell: InstanceCell, first: usize, values: &[Vec4]) -> u64 {
    traffic::take();
    assert!(rig.ctx.gfx.set_instance_cell_custom(cell, first, values));
    let row = rig.ctx.gfx.instance_cell_row(cell).expect("uploaded");
    write_changed(rig, row)
}

/// Hands the instances the last change changed to the renderer.
fn write_changed(rig: &mut BatchRig, row: u32) -> u64 {
    let assets = &rig.ctx.gfx.assets3d;
    let batch = assets.instance_batches[row as usize].as_ref().expect("live");
    rig.renderer
        .write_instance_records(&rig.gpu.queue, row, batch, &assets.emissive_changed);
    traffic::take().static_batches
}

/// Hands the instances moved since the last frame to the renderer (as the
/// next frame would) and returns the bytes of batch data that uploaded.
fn flush_moves(rig: &mut BatchRig) -> u64 {
    traffic::take();
    let (renderer, gpu, assets) = (&mut rig.renderer, &rig.gpu, &mut rig.ctx.gfx.assets3d);
    renderer.move_instances_gathered(&gpu.device, &gpu.queue, |send| assets.flush_instance_moves(send));
    traffic::take().static_batches
}

/// Hands cell `cell`'s row to the renderer, as uploading it does.
fn upload_cell(rig: &mut BatchRig, cell: InstanceCell) {
    let row = rig.ctx.gfx.instance_cell_row(cell).expect("uploaded");
    let data = rig.ctx.gfx.assets3d.instance_batches[row as usize].as_ref();
    rig.renderer
        .set_instance_batch(&rig.gpu.device, &rig.gpu.queue, row, data);
}

/// The bytes one instance with a custom value takes where a batch on
/// `route` keeps it: its record, or its vertex and its custom value.
fn custom_record_bytes(route: Route) -> u64 {
    match route {
        Route::Gpu => 112,
        _ => size_of::<crate::three::Instance3D>() as u64 + 16,
    }
}

/// One batch of two copies of a painted cube: black without values, each
/// in its own colour with them, the same with the same value; one value
/// changed uploads one instance; a moved copy keeps its colour; an origin
/// shift keeps them; new transforms set them back to zero.
fn copies_draw_their_own_custom_values(setup: RigSetup, path: BatchPath, route: Route) {
    let Some((mut rig, _)) = dark_rig(setup, path) else {
        return;
    };
    if !runs(&rig, path) {
        return;
    }
    let route = expected_route(&rig, route);
    let mesh = shaded_cube(&mut rig, "paint", PAINT);
    let transforms = [Mat4::from_translation(LEFT), Mat4::from_translation(RIGHT)];
    let batch = rig.batch(mesh, &transforms, Default::default());
    assert_eq!(rig.renderer.batch_route(batch.id), Some(route));
    // Nothing set: the shader reads zero.
    let image = rig.image();
    let none = [LEFT, RIGHT].map(|p| brightness(&rig, &image, p, 0));
    assert!(none.iter().all(|&b| b < 6.0), "{route:?}: zero paints black: {none:?}");
    // Red and blue.
    set_custom(&mut rig, batch, 0, &[RED, BLUE]);
    assert_eq!(
        rig.renderer.batch_route(batch.id),
        Some(route),
        "{route:?}: the same path"
    );
    let image = rig.image();
    support::keep_image(&image);
    assert_tinted(&format!("{route:?}"), &rig, &image, LEFT, 0);
    assert_tinted(&format!("{route:?}"), &rig, &image, RIGHT, 2);
    // The negative control: the same value, the same picture of each.
    let bytes = set_custom(&mut rig, batch, 1, &[RED]);
    assert_eq!(bytes, custom_record_bytes(route), "{route:?}: one instance uploaded");
    let image = rig.image();
    let (left, right) = (color_at(&rig, &image, LEFT), color_at(&rig, &image, RIGHT));
    assert!(
        (left - right).abs().max_element() < 8.0,
        "{route:?}: one value draws both alike: {left:?} {right:?}"
    );
    assert_tinted(&format!("{route:?}, both red"), &rig, &image, RIGHT, 0);
    assert_eq!(set_custom(&mut rig, batch, 0, &[RED, RED]), 0, "{route:?}: unchanged");
    // Blue again, and the left copy moved up: it keeps its colour.
    set_custom(&mut rig, batch, 1, &[BLUE]);
    let up = vec3(-1.5, 1.6, 0.0);
    assert!(
        rig.ctx
            .gfx
            .set_instance_transforms(batch, 0, &[Mat4::from_translation(up)])
    );
    let image = rig.image();
    assert_tinted(&format!("{route:?}, moved"), &rig, &image, up, 0);
    assert!(
        brightness(&rig, &image, LEFT, 0) < 6.0,
        "{route:?}: gone from where it was"
    );
    assert_tinted(&format!("{route:?}, moved"), &rig, &image, RIGHT, 2);
    // A world origin shift keeps them (the GPU-driven path moves its
    // records where they are).
    let delta = vec3(1000.0, 0.0, -500.0);
    rig.shift_origin(delta);
    let image = rig.image();
    assert_tinted(&format!("{route:?}, shifted"), &rig, &image, up - delta, 0);
    assert_tinted(&format!("{route:?}, shifted"), &rig, &image, RIGHT - delta, 2);
    // New transforms set them back to zero.
    rig.update(batch, &transforms.map(|m| Mat4::from_translation(-delta) * m));
    let image = rig.image();
    let none = [LEFT, RIGHT].map(|p| brightness(&rig, &image, p - delta, 0));
    assert!(none.iter().all(|&b| b < 6.0), "{route:?}: back to zero: {none:?}");
}

#[test]
fn a_batch_draws_two_copies_in_their_own_custom_colours_on_the_gpu_driven_path() {
    copies_draw_their_own_custom_values(RigSetup::default(), BatchPath::Gpu, Route::Gpu);
}

#[test]
fn a_batch_draws_two_copies_in_their_own_custom_colours_on_the_cpu_path() {
    copies_draw_their_own_custom_values(RigSetup::default(), BatchPath::Cpu, Route::CpuSmall);
}

#[test]
fn a_batch_draws_two_copies_in_their_own_custom_colours_at_webgl2_limits() {
    let webgl2 = RigSetup {
        compute: false,
        ..Default::default()
    };
    copies_draw_their_own_custom_values(webgl2, BatchPath::Auto, Route::CpuNoCompute);
}

#[test]
fn cells_draw_their_own_custom_colours_set_or_streamed() {
    for path in [BatchPath::Cpu, BatchPath::Gpu] {
        let Some((mut rig, _)) = dark_rig(RigSetup::default(), path) else {
            return;
        };
        if !runs(&rig, path) {
            return;
        }
        let mesh = shaded_cube(&mut rig, "paint", PAINT);
        let batch = rig.batch(mesh, &[], Default::default());
        // One cell streams its values in, the other gets them set later.
        let data = crate::render::InstanceCellData::new(vec![Mat4::from_translation(LEFT)]).with_custom(vec![RED]);
        let left = rig
            .ctx
            .gfx
            .stream_instance_cell(batch, crate::streaming::Job::spawn(move || data));
        rig.ctx.finish_uploads();
        let right = rig
            .ctx
            .gfx
            .add_instance_cell(batch, &[Mat4::from_translation(RIGHT)], &[]);
        for cell in [left, right] {
            upload_cell(&mut rig, cell);
        }
        // A cell with values and one without, in one batch.
        let image = rig.image();
        assert_tinted(&format!("cells, {path:?}"), &rig, &image, LEFT, 0);
        let zero = brightness(&rig, &image, RIGHT, 0);
        assert!(
            zero < 6.0,
            "cells, {path:?}: the cell without values reads zero: {zero}"
        );
        assert!(rig.ctx.gfx.set_instance_cell_custom(right, 0, &[RED]));
        upload_cell(&mut rig, right);
        let image = rig.image();
        assert_tinted(&format!("cells, {path:?}"), &rig, &image, LEFT, 0);
        assert_tinted(&format!("cells, {path:?}"), &rig, &image, RIGHT, 0);
        let row = rig.ctx.gfx.instance_cell_row(right).unwrap();
        let route = rig.renderer.batch_route(row).unwrap();
        let bytes = set_cell_custom(&mut rig, right, 0, &[BLUE]);
        assert_eq!(bytes, custom_record_bytes(route), "cells, {path:?}: one instance");
        let image = rig.image();
        assert_tinted(&format!("cells, {path:?}"), &rig, &image, LEFT, 0);
        assert_tinted(&format!("cells, {path:?}"), &rig, &image, RIGHT, 2);
    }
}

#[test]
fn a_shader_that_reads_no_custom_value_draws_a_batch_with_them_as_one_without() {
    for path in [BatchPath::Cpu, BatchPath::Gpu] {
        let Some((mut rig, lamp)) = dark_rig(RigSetup::default(), path) else {
            return;
        };
        if !runs(&rig, path) {
            return;
        }
        let transforms = [Mat4::from_translation(LEFT), Mat4::from_translation(RIGHT)];
        let batch = rig.batch(lamp, &transforms, Default::default());
        let _ = rig.image();
        let without = rig.image();
        set_custom(&mut rig, batch, 0, &[RED, vec4(5.0, -3.0, 1e6, 2.0)]);
        let _ = rig.image();
        let with = rig.image();
        let lit = [LEFT, RIGHT].map(|p| brightness(&rig, &with, p, 0));
        assert!(lit.iter().all(|&b| b > 60.0), "{path:?}: both glow: {lit:?}");
        let differ = with
            .rgba
            .iter()
            .zip(&without.rgba)
            .filter(|(a, b)| a.abs_diff(**b) > 2)
            .count();
        assert_eq!(differ, 0, "{path:?}: {differ} channels differ with custom values");
    }
}

#[test]
fn a_material_shaders_vertex_stage_reads_each_copys_custom_value() {
    for path in [BatchPath::Cpu, BatchPath::Gpu] {
        let Some((mut rig, _)) = dark_rig(RigSetup::default(), path) else {
            return;
        };
        if !runs(&rig, path) {
            return;
        }
        let mesh = shaded_cube(&mut rig, "lift", LIFT);
        let transforms = [Mat4::from_translation(LEFT), Mat4::from_translation(RIGHT)];
        let batch = rig.batch(mesh, &transforms, Default::default());
        // The negative control: neither lifted.
        let image = rig.image();
        let both = [LEFT, RIGHT].map(|p| brightness(&rig, &image, p, 0));
        assert!(
            both.iter().all(|&b| b > 150.0),
            "{path:?}: both where they stand: {both:?}"
        );
        set_custom(&mut rig, batch, 1, &[vec4(0.0, 0.0, 0.0, 1.6)]);
        let image = rig.image();
        let (left, right, lifted) = (
            brightness(&rig, &image, LEFT, 0),
            brightness(&rig, &image, RIGHT, 0),
            brightness(&rig, &image, RIGHT + Vec3::Y * 1.6, 0),
        );
        assert!(
            left > 150.0 && right < 6.0 && lifted > 150.0,
            "{path:?}: the right copy is lifted: {left} {right} {lifted}"
        );
    }
}

/// Two glowing copies, the left one in view and the right one far out of
/// view in a cell of its own; the far one moved into view at `RIGHT` draws
/// there (its cell's box follows it), uploading its record and on the
/// GPU-driven path its cell's box and the block's header; moved again
/// twice before a frame, the last place wins.
fn moved_copies_draw_where_they_went(setup: RigSetup, path: BatchPath, route: Route) {
    let Some((mut rig, lamp)) = dark_rig(setup, path) else {
        return;
    };
    if !runs(&rig, path) {
        return;
    }
    let route = expected_route(&rig, route);
    let far = vec3(300.0, 0.0, 0.0);
    let transforms = [Mat4::from_translation(LEFT), Mat4::from_translation(far)];
    let batch = rig.batch(lamp, &transforms, Default::default());
    assert_eq!(rig.renderer.batch_route(batch.id), Some(route));
    // The negative control: nothing at the right before the move.
    let image = rig.image();
    let (left, right) = (brightness(&rig, &image, LEFT, 0), brightness(&rig, &image, RIGHT, 0));
    assert!(left > 60.0 && right < 6.0, "{route:?}: as made: {left} {right}");
    let draws = rig.frame().changes.draws;
    assert!(
        rig.ctx
            .gfx
            .set_instance_transforms(batch, 1, &[Mat4::from_translation(RIGHT)])
    );
    let bytes = flush_moves(&mut rig);
    let expected = match route {
        // The block's header, the record and its cell's box.
        Route::Gpu => 16 + 96 + 32,
        _ => size_of::<crate::three::Instance3D>() as u64,
    };
    assert_eq!(bytes, expected, "{route:?}: one record uploaded");
    let image = rig.image();
    support::keep_image(&image);
    let (left, right) = (brightness(&rig, &image, LEFT, 0), brightness(&rig, &image, RIGHT, 0));
    assert!(
        left > 60.0 && right > 60.0,
        "{route:?}: the moved copy draws where it went: {left} {right}"
    );
    assert_eq!(rig.frame().changes.draws, draws, "{route:?}: no more draws");
    // Moved up, then down to the left one's place's below: the last wins.
    let up = RIGHT + Vec3::Y * 1.6;
    let down = RIGHT - Vec3::Y * 1.6;
    rig.ctx
        .gfx
        .set_instance_transforms(batch, 1, &[Mat4::from_translation(up)]);
    rig.ctx
        .gfx
        .set_instance_transforms(batch, 1, &[Mat4::from_translation(down)]);
    let image = rig.image();
    let [at_right, at_up, at_down] = [RIGHT, up, down].map(|p| brightness(&rig, &image, p, 0));
    assert!(
        at_right < 6.0 && at_up < 6.0 && at_down > 60.0,
        "{route:?}: only the last place: {at_right} {at_up} {at_down}"
    );
    // Back out of view: gone, and the left one stays.
    rig.ctx
        .gfx
        .set_instance_transforms(batch, 1, &[Mat4::from_translation(far)]);
    let image = rig.image();
    let (left, gone) = (brightness(&rig, &image, LEFT, 0), brightness(&rig, &image, down, 0));
    assert!(left > 60.0 && gone < 6.0, "{route:?}: moved away: {left} {gone}");
}

#[test]
fn a_moved_instance_draws_where_it_went_on_the_gpu_driven_path() {
    moved_copies_draw_where_they_went(RigSetup::default(), BatchPath::Gpu, Route::Gpu);
}

#[test]
fn a_moved_instance_draws_where_it_went_on_the_cpu_path() {
    moved_copies_draw_where_they_went(RigSetup::default(), BatchPath::Cpu, Route::CpuSmall);
}

#[test]
fn a_moved_instance_draws_where_it_went_at_webgl2_limits() {
    let webgl2 = RigSetup {
        compute: false,
        ..Default::default()
    };
    moved_copies_draw_where_they_went(webgl2, BatchPath::Auto, Route::CpuNoCompute);
}

#[test]
fn a_cells_moved_instance_draws_where_it_went() {
    for path in [BatchPath::Cpu, BatchPath::Gpu] {
        let Some((mut rig, lamp)) = dark_rig(RigSetup::default(), path) else {
            return;
        };
        if !runs(&rig, path) {
            return;
        }
        let batch = rig.batch(lamp, &[], Default::default());
        let far = vec3(300.0, 0.0, 0.0);
        let cell =
            rig.ctx
                .gfx
                .add_instance_cell(batch, &[Mat4::from_translation(LEFT), Mat4::from_translation(far)], &[]);
        upload_cell(&mut rig, cell);
        let image = rig.image();
        assert!(brightness(&rig, &image, RIGHT, 0) < 6.0, "{path:?}: nothing there yet");
        assert!(
            rig.ctx
                .gfx
                .set_instance_cell_transforms(cell, 1, &[Mat4::from_translation(RIGHT)])
        );
        let image = rig.image();
        let (left, right) = (brightness(&rig, &image, LEFT, 0), brightness(&rig, &image, RIGHT, 0));
        assert!(left > 60.0 && right > 60.0, "{path:?}: moved into view: {left} {right}");
    }
}

#[test]
fn moving_a_copy_draws_its_shadow_where_it_went() {
    for path in [BatchPath::Cpu, BatchPath::Gpu] {
        let Some((mut rig, lamp)) = dark_rig(RigSetup::default(), path) else {
            return;
        };
        if !runs(&rig, path) {
            return;
        }
        super::static_batch_render_test::ground(&mut rig);
        rig.ctx.scene3d.lighting.sun_intensity = 3.0;
        rig.ctx.scene3d.lighting.shadows = true;
        rig.ctx.scene3d.camera.position = vec3(0.0, 6.0, 8.0);
        rig.ctx.scene3d.camera.look_at(Vec3::ZERO);
        let up = Mat4::from_translation(vec3(0.0, 1.0, 0.0));
        let batch = rig.batch(lamp, &[up * Mat4::from_translation(LEFT)], Default::default());
        let _ = rig.image();
        let before = rig.image();
        // Moved to the right: the picture is that of a batch made there.
        rig.ctx
            .gfx
            .set_instance_transforms(batch, 0, &[up * Mat4::from_translation(RIGHT)]);
        let _ = rig.image();
        let moved = rig.image();
        rig.free(batch);
        rig.batch(lamp, &[up * Mat4::from_translation(RIGHT)], Default::default());
        let _ = rig.image();
        let made = rig.image();
        let differ = |a: &support::Image, b: &support::Image| {
            a.rgba.iter().zip(&b.rgba).filter(|(x, y)| x.abs_diff(**y) > 3).count()
        };
        assert!(differ(&before, &moved) > 100, "{path:?}: the move shows");
        let off = differ(&moved, &made);
        assert!(
            off < 20,
            "{path:?}: moved as made there, shadow and all: {off} channels differ"
        );
    }
}

#[test]
fn see_through_copies_sorted_far_to_near_keep_their_custom_colours() {
    let Some((mut rig, _)) = dark_rig(RigSetup::default(), BatchPath::Cpu) else {
        return;
    };
    let shader = rig.ctx.gfx.create_shader("paint", PAINT);
    rig.renderer
        .create_shader(&rig.gpu.device, "paint", PAINT)
        .expect("compiles");
    let glass = rig.mesh(
        &MeshData::cube(1.0),
        literal!(MaterialDesc {
            shader: Some(shader),
            color: Color::rgba(1.0, 1.0, 1.0, 0.6),
            blend: crate::render::Blend::Transparent,
            ..lamp_material()
        }),
    );
    // Three copies, the middle one far behind: sorting reorders them.
    let back = vec3(0.0, 0.0, -8.0);
    let transforms = [LEFT, back, RIGHT].map(Mat4::from_translation);
    let batch = rig.batch(glass, &transforms, Default::default());
    set_custom(&mut rig, batch, 0, &[RED, vec4(0.0, 1.0, 0.0, 0.0), BLUE]);
    let image = rig.image();
    for (p, channel) in [(LEFT, 0), (back, 1), (RIGHT, 2)] {
        let c = color_at(&rig, &image, p);
        assert!(
            c[channel] > 80.0 && (0..3).filter(|&k| k != channel).all(|k| c[k] < 20.0),
            "the see-through copy at {p} is drawn in its colour: {c:?}"
        );
    }
    // One changed: the sorted copy follows.
    set_custom(&mut rig, batch, 0, &[BLUE]);
    let image = rig.image();
    let c = color_at(&rig, &image, LEFT);
    assert!(c[2] > 80.0 && c[0] < 20.0, "changed: {c:?}");
}

/// The guide's palette shader (`tests/fixtures/shaders/instance-palette.wgsl`)
/// on its two-part mesh, lit by the sun: the bottom halves (the body) of
/// the copies at `LEFT` and `RIGHT` and their top faces (the trim), as
/// `[body, trim]` colours per copy.
fn palette_copies(path: BatchPath, teams: [Vec4; 2]) -> Option<[[Vec3; 2]; 2]> {
    let (mut rig, _) = dark_rig(RigSetup::default(), path)?;
    if !runs(&rig, path) {
        return None;
    }
    rig.ctx.scene3d.lighting.sun_intensity = 3.0;
    rig.ctx.scene3d.lighting.ambient_intensity = 0.5;
    rig.ctx.scene3d.camera.position = vec3(0.0, 2.5, 6.0);
    rig.ctx.scene3d.camera.look_at(Vec3::ZERO);
    let code = include_str!("../../tests/fixtures/shaders/instance-palette.wgsl");
    let shader = rig.ctx.gfx.create_shader("palette", code);
    rig.renderer
        .create_shader(&rig.gpu.device, "palette", code)
        .expect("compiles");
    let mut data = MeshData::cube(1.0);
    data.colors = data
        .positions
        .iter()
        .map(|p| {
            if p.y > 0.25 {
                Color::rgb(0.0, 1.0, 0.0)
            } else {
                Color::rgb(1.0, 0.0, 0.0)
            }
        })
        .collect();
    let mesh = rig.mesh(&data, MaterialDesc::default().with_shader(shader));
    let transforms = [Mat4::from_translation(LEFT), Mat4::from_translation(RIGHT)];
    let batch = rig.batch(mesh, &transforms, Default::default());
    set_custom(&mut rig, batch, 0, &teams);
    let image = rig.image();
    support::keep_image(&image);
    let at = |p: Vec3| {
        [
            color_at(&rig, &image, p - Vec3::Y * 0.3 + Vec3::Z * 0.5),
            color_at(&rig, &image, p + Vec3::Y * 0.5),
        ]
    };
    Some([at(LEFT), at(RIGHT)])
}

#[test]
fn the_guides_palette_paints_each_copys_parts_from_its_custom_value() {
    for path in [BatchPath::Cpu, BatchPath::Gpu] {
        // Red with white trim, and blue with yellow trim.
        let Some([left, right]) = palette_copies(path, [vec4(0.0, 3.0, 0.0, 0.0), vec4(1.0, 2.0, 0.0, 0.0)]) else {
            return;
        };
        eprintln!("{path:?}: left {left:?}, right {right:?}");
        let [body, trim] = left;
        assert!(
            body.x > 1.5 * body.z && body.x > 1.5 * body.y && body.x > 40.0,
            "{path:?}: a red body: {body:?}"
        );
        assert!(
            trim.min_element() > 0.7 * trim.max_element(),
            "{path:?}: white trim: {trim:?}"
        );
        let [body, trim] = right;
        assert!(
            body.z > 1.5 * body.x && body.z > 40.0,
            "{path:?}: a blue body: {body:?}"
        );
        assert!(
            trim.x > 1.4 * trim.z && trim.y > 1.4 * trim.z,
            "{path:?}: yellow trim: {trim:?}"
        );
        // The negative control: one team for both, one picture of each.
        let Some([left, right]) = palette_copies(path, [vec4(1.0, 2.0, 0.0, 0.0); 2]) else {
            return;
        };
        for (a, b) in left.iter().zip(&right) {
            assert!(
                (*a - *b).abs().max_element() < 12.0,
                "{path:?}: alike: {left:?} {right:?}"
            );
        }
    }
}
