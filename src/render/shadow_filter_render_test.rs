//! The fixed-width sun shadow filters (`ShadowFilter::Sharp` to `Tent7`):
//! each edge's width from 10 % to 90 %, in shadow map texels, against
//! issue #781's table and the exact widths in the book's shadow section
//! (and `ShadowFilter`'s docs). The
//! floor is drawn with a shader that shows `sunlight` itself (1 lit, 0 in
//! shadow, unlit), and a pixel covers a small part of a texel, so the edge
//! is measured straight from the shadow lookup. Every filter is measured
//! the same way, so the older filters are the negative control: a tent
//! drawn as `Softest` (or any other filter) misses its own row. Skips
//! without a GPU.
use super::gpu3d::*;
use super::regression_stage::*;
use super::render_test_support::*;
use crate::prelude::*;
use crate::render::{MaterialDesc, MeshData, ShadowFilter};

/// A floor material showing how much sun reaches it, unlit.
const MASK: &str = "fn surface(s: Surface) -> Surface {
    var o = s;
    o.unlit = true;
    o.albedo = vec3<f32>(0.0);
    o.emissive = vec3<f32>(sunlight(s.world, s.normal));
    return o;
}";

/// The frame size measurements are made at.
const MEASURE: (u32, u32) = (512, 512);

/// Each filter's 10 % to 90 % edge width in texels: as issue #781's table
/// gives it (from a normal approximation, 2.56 standard deviations, and
/// rounded), and exactly, for a straight edge along a row of texels (the
/// book's table). A bilinear lookup spreads a texel's step evenly over the
/// texel between two centers, so `Sharp`, `Soft` and `Softest` are even
/// ramps 1, 2 and 3 texels wide (80 % of that from 10 % to 90 %); a tent of
/// radius r gives 2 (1 - √0.2) r.
const TABLE: [(ShadowFilter, f32, f32); 5] = [
    (ShadowFilter::Sharp, 0.8, 0.8),
    (ShadowFilter::Soft, 1.7, 1.6),
    (ShadowFilter::Softest, 2.3, 2.4),
    (ShadowFilter::Tent5, 2.6, 2.764),
    (ShadowFilter::Tent7, 3.7, 3.870),
];

/// How far a measured width may be from the issue's, as a share of it: its
/// widths are rounded and approximate (the tents' exact widths are 6 %
/// wider).
const TOLERANCE: f32 = 0.15;

/// How far a measured width may be from the exact one, in texels: the
/// measurement steps a pixel at a time, about a ninth of a texel here.
const EXACT_TOLERANCE: f32 = 0.12;

fn new_stage(size: (u32, u32)) -> Option<Stage> {
    Stage::with(Setup {
        size,
        ..Setup::default()
    })
}

/// A wide plate 2 above a floor showing the sun mask, the sun coming down
/// at 45 degrees towards +x: its shadow covers z below 0 from x 0 to 6,
/// with a straight edge along x at z 0 (the sun has no z, so the edge stays
/// there however far the lookup moves out along the floor's normal). One
/// 256² cascade over 8 units, the camera looking straight down on the edge
/// at x 3.
fn plate(stage: &mut Stage, filter: ShadowFilter) {
    let (shader, _) = stage.shader("sun_mask.wgsl", MASK);
    let floor = stage.mesh(
        &MeshData::cube(1.0),
        literal!(MaterialDesc {
            shader: Some(shader),
            ..MaterialDesc::color(Color::WHITE)
        }),
    );
    stage.block(floor, vec3(-10.0, -1.0, -10.0), vec3(10.0, 0.0, 10.0));
    let white = stage.cube(Color::WHITE);
    stage.block(white, vec3(-2.0, 2.0, -6.0), vec3(4.0, 2.2, 0.0));
    let lighting = &mut stage.ctx.scene3d.lighting;
    lighting.sun_direction = vec3(1.0, -1.0, 0.0);
    lighting.shadows = true;
    lighting.shadow_filter = filter;
    lighting.shadow_cascades = 1;
    lighting.shadow_resolution = 256;
    lighting.shadow_distance = 8.0;
    lighting.shadow_refresh = 1;
    stage.ctx.scene3d.camera.position = vec3(3.0, 1.6, 0.01);
    stage.ctx.scene3d.camera.look_at(vec3(3.0, 0.0, 0.0));
}

/// The sun mask at floor point `p` (0 to 1, linear): the red channel,
/// decoded from sRGB.
fn mask_at(stage: &Stage, image: &Image, p: Vec3) -> f32 {
    let (x, y) = stage.pixel(p);
    let v = f32::from(image.pixel(x, y)[0]) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// What one filter's edge measures: its width from 10 % to 90 % in shadow
/// map texels, and the mask on open floor and deep in the shadow.
#[derive(Debug, Clone, Copy)]
struct Edge {
    texels: f32,
    open: f32,
    shadow: f32,
}

/// The plate's shadow edge at x 3, walking along z from lit floor (z 1)
/// into the shadow (z -1), each step averaged over 0.2 along the edge.
fn measure(stage: &mut Stage) -> Edge {
    let image = stage.settled(3);
    let frame = &stage.ctx.gfx.frame3d;
    assert_eq!(frame.cascades, 1);
    // The shadow map's texels along z, measured from its matrix: z must be
    // one of the map's axes, so the edge runs along a row of texels and the
    // 1-D width is the kernel's.
    let m = frame.sun_view_proj[0];
    let d = m.project_point3(vec3(3.0, 0.0, 1.0)) - m.project_point3(vec3(3.0, 0.0, 0.0));
    let (major, minor) = (d.x.abs().max(d.y.abs()), d.x.abs().min(d.y.abs()));
    assert!(minor < major * 1e-3, "z runs along one of the map's axes: {d}");
    let texels_per_unit = major * 0.5 * frame.shadow_size as f32;
    let at = |p: Vec3| {
        (-2..=2)
            .map(|k| mask_at(stage, &image, p + vec3(0.05 * k as f32, 0.0, 0.0)))
            .sum::<f32>()
            / 5.0
    };
    let (lit, dark) = (vec3(3.0, 0.0, 1.0), vec3(3.0, 0.0, -1.0));
    let (top, bottom) = (at(lit), at(dark));
    assert!(top - bottom > 0.9, "an edge from {top} to {bottom}");
    let steps = 2000;
    let mut start = None;
    let mut end = None;
    for k in 0..=steps {
        let t = k as f32 / steps as f32;
        let v = at(lit.lerp(dark, t));
        if start.is_none() && v < top - 0.1 * (top - bottom) {
            start = Some(t);
        }
        if v < top - 0.9 * (top - bottom) {
            end = Some(t);
            break;
        }
    }
    let (start, end) = (start.unwrap(), end.expect("the edge gets dark"));
    Edge {
        texels: (end - start) * lit.distance(dark) * texels_per_unit,
        open: top,
        shadow: bottom,
    }
}

fn edge_of(filter: ShadowFilter) -> Option<Edge> {
    let mut stage = new_stage(MEASURE)?;
    plate(&mut stage, filter);
    let edge = measure(&mut stage);
    stage.finish();
    Some(edge)
}

#[test]
fn each_fixed_filters_edge_is_as_wide_as_the_table_says() {
    let Some(first) = edge_of(TABLE[0].0) else { return };
    let mut edges = vec![first];
    for &(filter, ..) in &TABLE[1..] {
        edges.push(edge_of(filter).unwrap());
    }
    for (&(filter, issue, exact), edge) in TABLE.iter().zip(&edges) {
        eprintln!(
            "{filter:?}: {:.2} texels (issue {issue}, exactly {exact}), {edge:?}",
            edge.texels
        );
    }
    for (&(filter, issue, exact), edge) in TABLE.iter().zip(&edges) {
        assert!(
            (edge.texels / issue - 1.0).abs() < TOLERANCE,
            "{filter:?}'s edge is about {issue} texels wide, within {TOLERANCE}: measured {}",
            edge.texels
        );
        assert!(
            (edge.texels - exact).abs() < EXACT_TOLERANCE,
            "{filter:?}'s edge is {exact} texels wide, within {EXACT_TOLERANCE}: measured {}",
            edge.texels
        );
        // The wider kernels move the lookup further out along the normal:
        // open floor at 45 degrees to the sun stays fully lit, and the
        // shadow fully dark.
        assert!(edge.open > 0.97, "{filter:?} lights open floor: {}", edge.open);
        assert!(edge.shadow < 0.03, "{filter:?} darkens the shadow: {}", edge.shadow);
    }
    // Each filter in the table is softer than the one before.
    for w in edges.windows(2) {
        assert!(w[1].texels > w[0].texels, "softer down the table: {edges:?}");
    }
    let width = |f: ShadowFilter| edges[TABLE.iter().position(|&(g, ..)| g == f).unwrap()].texels;
    assert!(
        width(ShadowFilter::Tent5) > width(ShadowFilter::Softest) + 0.2,
        "the 5x5 tent is wider than Softest"
    );
    assert!(
        width(ShadowFilter::Tent7) > width(ShadowFilter::Softest) * 1.4,
        "the 7x7 tent is far wider than Softest"
    );
}

#[test]
fn the_tent_filters_draw_the_same_on_the_gl_backends_shaders() {
    // The GL backend's shaders (see `shaders::for_samples`), on this
    // machine's GPU: the tents use only comparing lookups, which GL has,
    // so they keep their width there.
    for filter in [ShadowFilter::Tent5, ShadowFilter::Tent7] {
        FORCE_FLOAT_DEPTH.set(true);
        let made = new_stage(MEASURE);
        FORCE_FLOAT_DEPTH.set(false);
        let Some(mut gl) = made else { return };
        plate(&mut gl, filter);
        let gl_edge = measure(&mut gl);
        gl.finish();
        let native = edge_of(filter).unwrap();
        eprintln!(
            "{filter:?}: {:.2} texels on GL's shaders, {:.2} natively",
            gl_edge.texels, native.texels
        );
        assert!(
            (gl_edge.texels - native.texels).abs() < 0.1,
            "{filter:?} as wide on GL's shaders: {gl_edge:?} vs {native:?}"
        );
    }
    // Negative control: the measurement tells the two tents apart.
    let five = edge_of(ShadowFilter::Tent5).unwrap();
    let seven = edge_of(ShadowFilter::Tent7).unwrap();
    assert!(seven.texels > five.texels + 0.5, "{five:?} vs {seven:?}");
}

#[test]
fn switching_to_a_tent_and_back_draws_each_filter() {
    // The tents' code is in the material shaders only while one is chosen
    // (`Shaders::set_parts`): switching recomposes them off the frame,
    // and the frames meanwhile draw with the sets they have. One stage
    // goes Soft, Tent7, Soft; until the new sets are in place the tent
    // draws as the fixed 3x3 filter, and after, each edge must be the one
    // a stage made with that filter draws.
    let Some(mut stage) = new_stage(MEASURE) else { return };
    stage.renderer.build_parts_off_frame(true);
    plate(&mut stage, ShadowFilter::Soft);
    // A stencil material drawn beside the plate: its pipelines are built
    // off the frame with the shader sets (see `shaders/parts.rs`).
    let stenciled = stage.mesh(
        &MeshData::cube(1.0),
        literal!(MaterialDesc {
            stencil: Some(crate::render::Stencil::once(1)),
            ..MaterialDesc::color(Color::WHITE)
        }),
    );
    stage.block(stenciled, vec3(5.0, 0.0, 2.0), vec3(6.0, 1.0, 3.0));
    let soft = measure(&mut stage);
    stage.ctx.scene3d.lighting.shadow_filter = ShadowFilter::Tent7;
    stage.render();
    // The frame asked for the tents and didn't wait for them to be built.
    assert!(
        !stage.renderer.shader_parts_settled(),
        "the tents' sets are built off the frame"
    );
    // A settings screen sees the rebuild running, and how far it is.
    let (built, total) = stage
        .renderer
        .shader_rebuild_progress()
        .expect("the rebuild reports its progress");
    assert!(total > 0 && built <= total, "{built} of {total}");
    assert!(stage.renderer.settle_shader_parts(), "the tents' sets are put in place");
    assert!(stage.renderer.shader_parts_settled());
    assert_eq!(
        stage.renderer.shader_rebuild_progress(),
        None,
        "nothing runs once in place"
    );
    // Everything the scene draws was built with them: the first frame
    // drawing the new sets builds no pipeline.
    let builds = stage.renderer.pipeline_stats().builds;
    stage.render();
    assert_eq!(
        stage.renderer.pipeline_stats().builds,
        builds,
        "the first frame after the swap builds nothing"
    );
    let tent = measure(&mut stage);
    stage.ctx.scene3d.lighting.shadow_filter = ShadowFilter::Soft;
    stage.render();
    // Back to the sets kept from before: in place at once, nothing to build.
    assert!(
        stage.renderer.shader_parts_settled(),
        "the kept sets come back in the frame"
    );
    let soft_again = measure(&mut stage);
    stage.finish();
    let fresh_tent = edge_of(ShadowFilter::Tent7).unwrap();
    eprintln!("soft {soft:?}, tent {tent:?}, soft again {soft_again:?}, a fresh tent {fresh_tent:?}");
    assert!(
        (tent.texels - fresh_tent.texels).abs() < EXACT_TOLERANCE,
        "the tent after switching is the tent: {tent:?} vs {fresh_tent:?}"
    );
    assert!(
        (soft_again.texels - soft.texels).abs() < EXACT_TOLERANCE,
        "back to Soft draws Soft: {soft_again:?} vs {soft:?}"
    );
    // Negative control: the two filters measure apart.
    assert!(tent.texels > soft.texels + 1.5, "{soft:?} vs {tent:?}");
}

#[test]
fn a_shader_made_while_the_parts_are_built_is_composed_for_them() {
    // A shader made after a frame asked for the tents, before their sets
    // are in place, is composed with them at once: putting the others in
    // place builds it no second time, and it draws the tent.
    let Some(mut stage) = new_stage(MEASURE) else { return };
    stage.renderer.build_parts_off_frame(true);
    let white = stage.cube(Color::WHITE);
    stage.block(white, vec3(-12.0, -1.0, -12.0), vec3(-11.0, 0.0, -11.0));
    stage.render();
    stage.ctx.scene3d.lighting.shadow_filter = ShadowFilter::Tent7;
    stage.render();
    assert!(
        !stage.renderer.shader_parts_settled(),
        "the tents' sets are built off the frame"
    );
    plate(&mut stage, ShadowFilter::Tent7);
    assert!(stage.renderer.settle_shader_parts(), "the tents' sets are put in place");
    let edge = measure(&mut stage);
    stage.finish();
    let fresh = edge_of(ShadowFilter::Tent7).unwrap();
    assert!(
        (edge.texels - fresh.texels).abs() < EXACT_TOLERANCE,
        "the shader made meanwhile draws the tent: {edge:?} vs {fresh:?}"
    );
    // Negative control: Soft measures apart from the tent.
    let soft = edge_of(ShadowFilter::Soft).unwrap();
    assert!(edge.texels > soft.texels + 1.5, "{soft:?} vs {edge:?}");
}
