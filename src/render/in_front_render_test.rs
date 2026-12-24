//! Materials that show through what is before them
//! (`MaterialDesc::in_front`): a green pane half behind a red wall, drawn
//! through a game's own frame with the offscreen renderer; skips without a
//! GPU.
use super::render_test_support::{Image, keep_image, offscreen_ctx};
use crate::prelude::*;
use crate::render::{Blend, InFront, InstanceBatchOptions, MaterialDesc, MeshData, Model};

const SIZE: (u32, u32) = (64, 48);

/// The pane as a model, or as an instance batch of one.
#[derive(Clone, Copy, PartialEq)]
enum As {
    Model,
    Batch,
}

/// Black, a red wall over the left half, and the pane behind it over the
/// whole middle: what is seen of the pane (behind the wall, in the open),
/// and how many see-through draws the frame recorded. A blue see-through pane stands before both when
/// `glass`.
fn seen(material: MaterialDesc, pane: As, glass: bool) -> Option<([[u8; 3]; 2], u32)> {
    let mut ctx = offscreen_ctx(SIZE)?;
    ctx.scene3d.sky.atmosphere = false;
    ctx.scene3d.lighting.shadows = false;
    ctx.scene3d.post.bloom = 0.0;
    ctx.gfx.clear_color = Color::BLACK;
    let unlit = |color| MaterialDesc::color(color).with_unlit(true);
    let put = |ctx: &mut Ctx, desc: MaterialDesc, size: Vec3, at: Vec3| {
        let material = ctx.gfx.create_material(desc);
        let mesh = ctx.gfx.create_mesh(&MeshData::cuboid(size), material);
        ctx.world.spawn((crate::d3::Transform::at(at), Model::new(mesh)));
    };
    put(
        &mut ctx,
        unlit(Color::rgb(1.0, 0.0, 0.0)),
        vec3(20.0, 20.0, 0.2),
        vec3(-10.0, 0.0, -5.0),
    );
    if glass {
        let blue = unlit(Color::rgba(0.0, 0.0, 1.0, 0.5)).with_blend(Blend::Transparent);
        put(&mut ctx, blue, vec3(40.0, 40.0, 0.2), vec3(0.0, 0.0, -3.0));
    }
    let (size, at) = (vec3(30.0, 4.0, 0.2), vec3(0.0, 0.0, -10.0));
    match pane {
        As::Model => put(&mut ctx, material, size, at),
        As::Batch => {
            let material = ctx.gfx.create_material(material);
            let mesh = ctx.gfx.create_mesh(&MeshData::cuboid(size), material);
            let options = InstanceBatchOptions::default();
            ctx.gfx
                .create_instance_batch(mesh, &[Mat4::from_translation(at)], options);
        }
    }
    ctx.scene3d.camera.position = Vec3::ZERO;
    ctx.scene3d.camera.look_at(vec3(0.0, 0.0, -10.0));
    // Pipelines are built on the way; the third frame has them all.
    for _ in 0..2 {
        ctx.render_frame();
    }
    let path = std::env::temp_dir().join(format!(
        "ponko-in-front-{}-{:?}.png",
        std::process::id(),
        std::thread::current().id()
    ));
    ctx.gfx.queue_screenshot(path.clone(), 0, None);
    assert_eq!(ctx.render_frame(), crate::render::FrameStatus::Offscreen);
    let shot = image::open(&path).expect("the frame was captured").to_rgba8();
    let _ = std::fs::remove_file(&path);
    let at = |x: u32| {
        let [r, g, b, _] = shot.get_pixel(x, SIZE.1 / 2).0;
        [r, g, b]
    };
    let seen = [at(SIZE.0 / 4), at(SIZE.0 * 3 / 4)];
    keep_image(&Image {
        width: shot.width(),
        height: shot.height(),
        rgba: shot.into_raw(),
    });
    let recorded = ctx.perf.last_render_detail.and_then(|d| d.see_through_changes);
    let [.., draws] = recorded.expect("a frame was drawn");
    Some((seen, draws))
}

#[test]
fn a_material_in_front_shows_through_walls() {
    let green = MaterialDesc::color(Color::rgb(0.0, 1.0, 0.0)).with_unlit(true);
    for pane in [As::Model, As::Batch] {
        // The control: a wall hides what is behind it.
        let plain = green.with_blend(Blend::Transparent);
        let Some(([hidden, open], plain_draws)) = seen(plain, pane, false) else {
            return;
        };
        assert!(hidden[0] > 200 && hidden[1] < 20, "the wall: {hidden:?}");
        assert!(open[1] > 200 && open[0] < 20, "the pane: {open:?}");

        let always = green.with_in_front(InFront::Always);
        let ([hidden, open], draws) = seen(always, pane, false).expect("there was a GPU above");
        assert!(hidden[1] > 200 && hidden[0] < 20, "over the wall: {hidden:?}");
        assert!(open[1] > 200, "and in the open: {open:?}");
        assert_eq!((draws, plain_draws), (1, 1), "one draw, as any see-through pane");

        // Less of it where the wall is: both show there.
        let faint = green.with_in_front(InFront::Faint(0.35));
        let ([hidden, open], draws) = seen(faint, pane, false).expect("there was a GPU above");
        assert!(
            (60..220).contains(&hidden[1]) && hidden[0] > 120,
            "a third over the wall: {hidden:?}"
        );
        assert!(open[1] > 200 && open[0] < 20, "whole in the open: {open:?}");
        assert_eq!(draws, 2, "one more, for what is hidden");
    }
}

#[test]
fn a_material_in_front_is_drawn_over_glass_too() {
    let green = MaterialDesc::color(Color::rgb(0.0, 1.0, 0.0)).with_unlit(true);
    let Some(([_, open], _)) = seen(green, As::Model, true) else {
        return;
    };
    assert!(open[2] > 60, "the glass before it: {open:?}");
    let ([hidden, open], _) = seen(green.with_in_front(InFront::Always), As::Model, true).unwrap();
    for pixel in [hidden, open] {
        assert!(pixel[1] > 200 && pixel[2] < 20, "over the glass: {pixel:?}");
    }
}

#[test]
fn a_material_in_front_says_what_it_cannot_have() {
    let mut ctx = Ctx::new(1.0 / 60.0, vec2(64.0, 48.0));
    let faint = MaterialDesc::default().with_in_front(InFront::Faint(1.5));
    let error = ctx.gfx.try_create_material(faint).unwrap_err().to_string();
    assert!(error.contains("from 0 to 1"), "{error}");
}
