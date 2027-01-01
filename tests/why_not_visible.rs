//! "I spawned it and I can't see it": `Ctx::why_not_visible` finds the reason
//! in 2D and 3D, without a window or a GPU, and calls nothing invisible that
//! is on the screen.
#![cfg(feature = "3d")]
use ponko::camera::RenderLayers;
use ponko::d3;
use ponko::hierarchy::EntityName;
use ponko::prelude::*;
use ponko::render::{Blend, MaterialDesc, MeshData, Model};
use ponko::tilemap::TileMap;
use ponko::visibility::{Visibility, Why};

/// Runs `look` in a game with a window of 800 x 600, its cameras in place.
fn game(look: impl FnOnce(&mut Ctx) + 'static) {
    let mut look = Some(look);
    Game::new("Look", 800, 600)
        .headless_frames(true)
        .system(move |ctx: &mut Ctx| look.take().expect("one frame")(ctx))
        .run_headless(1);
}

fn sprite(ctx: &mut Ctx) -> Sprite {
    Sprite::new(ctx.gfx.create_texture(16, 16, &[255; 1024]))
}

fn sized(at: d2::Transform, scale: f32) -> d2::Transform {
    d2::Transform {
        scale: Vec2::splat(scale),
        ..at
    }
}

fn cube(ctx: &mut Ctx, material: MaterialDesc) -> Model {
    let material = ctx.gfx.create_material(material);
    Model::new(ctx.gfx.create_mesh(&MeshData::cube(1.0), material))
}

/// A camera at (0, 0, 10) that looks at the origin.
fn camera(ctx: &mut Ctx) {
    ctx.scene3d.camera.position = vec3(0.0, 0.0, 10.0);
    ctx.scene3d.camera.look_at(Vec3::ZERO);
}

fn kinds(seen: &Visibility) -> Vec<Why> {
    seen.reasons.iter().map(|r| r.why).collect()
}

#[track_caller]
fn only(ctx: &mut Ctx, e: Entity, why: Why, words: &str) {
    let seen = ctx.why_not_visible(e);
    assert_eq!(kinds(&seen), [why], "{seen}");
    assert!(seen.to_string().contains(words), "{seen}");
}

#[track_caller]
fn visible(ctx: &mut Ctx, e: Entity) -> Visibility {
    let seen = ctx.why_not_visible(e);
    assert!(seen.is_visible(), "{seen}");
    seen
}

#[test]
fn a_sprite_in_view_is_visible_and_where_it_is_is_known() {
    game(|ctx| {
        let s = sprite(ctx);
        let e = ctx.world.spawn((d2::Transform::at(vec2(100.0, 50.0)), s));
        let seen = visible(ctx, e);
        let at = seen.on_screen.unwrap();
        assert_eq!((at.center(), at.size()), (vec2(100.0, 50.0), Vec2::splat(16.0)));
        // Half of it is enough, and a corner too.
        for at in [vec2(-7.0, 50.0), vec2(807.0, 607.0)] {
            ctx.world.insert(e, d2::Transform::at(at));
            visible(ctx, e);
        }
    });
}

#[test]
fn each_reason_is_found_in_2d() {
    game(|ctx| {
        let s = sprite(ctx);
        let here = d2::Transform::at(vec2(100.0, 50.0));

        let gone = ctx.world.spawn((here, s));
        ctx.world.despawn(gone);
        only(ctx, gone, Why::Gone, "doesn't exist");

        let e = ctx.world.spawn((here, s));
        ctx.world.set_hidden(e, true);
        only(ctx, e, Why::Hidden, "it is hidden");
        ctx.world.set_hidden(e, false);
        ctx.world.set_disabled(e, true);
        only(ctx, e, Why::Disabled, "it is disabled");
        ctx.world.set_disabled(e, false);
        visible(ctx, e);

        let bare = ctx.world.spawn((here,));
        only(ctx, bare, Why::NothingToDraw, "`Sprite`");

        let nowhere = ctx.world.spawn((s,));
        ctx.world.remove::<d2::Transform>(nowhere);
        only(ctx, nowhere, Why::NoTransform, "`d2::Transform`");
        ctx.world.insert(nowhere, d3::Transform::default());
        only(ctx, nowhere, Why::NoTransform, "it has a `d3::Transform`");

        let nan = ctx.world.spawn((d2::Transform::at(vec2(f32::NAN, 0.0)), s));
        only(ctx, nan, Why::BadTransform, "isn't a number");
        let flat = ctx.world.spawn((sized(here, 0.0), s));
        only(ctx, flat, Why::BadTransform, "scale of 0");

        let clear = ctx.world.spawn((here, s.with_color(Color::rgba(1.0, 1.0, 1.0, 0.0))));
        only(ctx, clear, Why::Transparent, "alpha is 0");

        let lost = sprite(ctx);
        let white = ctx.world.spawn((here, lost));
        ctx.free(lost.texture);
        assert!(visible(ctx, white).to_string().contains("drawn white"));
        let nothing = Sprite {
            region: Some(Rect::new(0.0, 0.0, 0.0, 16.0)),
            ..s
        };
        let empty = ctx.world.spawn((here, nothing));
        only(ctx, empty, Why::NoPicture, "0 x 16 pixels");

        let layer = ctx.world.spawn((here, s, RenderLayers::layer(5)));
        ctx.camera.layers = RenderLayers::DEFAULT;
        only(ctx, layer, Why::OffLayers, "layer 5");

        let far = ctx.world.spawn((d2::Transform::at(vec2(-3208.0, 50.0)), s));
        only(ctx, far, Why::OutOfView, "3,200 units left of");
        let below = ctx.world.spawn((d2::Transform::at(vec2(100.0, 708.0)), s));
        only(ctx, below, Why::OutOfView, "100 units below");

        let tiny = ctx.world.spawn((sized(here, 0.01), s));
        only(ctx, tiny, Why::TooSmall, "smaller than a pixel");
    });
}

#[test]
fn each_reason_is_found_in_3d() {
    game(|ctx| {
        camera(ctx);
        let model = cube(ctx, MaterialDesc::default());
        let at = |x: f32, y: f32, z: f32| d3::Transform::at(vec3(x, y, z));

        let e = ctx.world.spawn((at(0.0, 0.0, 0.0), model));
        let seen = visible(ctx, e);
        assert!((seen.on_screen.unwrap().center() - vec2(400.0, 300.0)).length() < 1.0);
        ctx.world.set_hidden(e, true);
        only(ctx, e, Why::Hidden, "it is hidden");

        let nowhere = ctx.world.spawn((model, d2::Transform::default()));
        ctx.world.remove::<d3::Transform>(nowhere);
        only(ctx, nowhere, Why::NoTransform, "it has a `d2::Transform`");

        let flat = ctx.world.spawn((
            d3::Transform {
                scale: Vec3::splat(0.0),
                ..at(0.0, 0.0, 0.0)
            },
            model,
        ));
        only(ctx, flat, Why::BadTransform, "scale of 0");

        let glass = cube(ctx, MaterialDesc::default().with_blend(Blend::Transparent));
        let clear = Model {
            color: Color::rgba(1.0, 1.0, 1.0, 0.0),
            ..glass
        };
        let clear = ctx.world.spawn((at(0.0, 0.0, 0.0), clear));
        only(ctx, clear, Why::Transparent, "alpha is 0");

        let lost = cube(ctx, MaterialDesc::default());
        let unloaded = ctx.world.spawn((at(0.0, 0.0, 0.0), lost));
        ctx.free(lost.mesh);
        only(ctx, unloaded, Why::NoPicture, "freed");

        let layer = ctx.world.spawn((at(0.0, 0.0, 0.0), model, RenderLayers::layer(5)));
        ctx.scene3d.camera.layers = RenderLayers::DEFAULT;
        only(ctx, layer, Why::OffLayers, "layer 5");

        for (place, words) in [
            (at(0.0, 0.0, 30.0), "20 m behind the camera"),
            (at(-100.0, 0.0, 0.0), "left of"),
            (at(100.0, 0.0, 0.0), "right of"),
            (at(0.0, 100.0, 0.0), "above"),
            (at(0.0, -100.0, 0.0), "below"),
            (at(0.0, 0.0, -1.0e5), "the camera sees"),
        ] {
            let e = ctx.world.spawn((place, model));
            only(ctx, e, Why::OutOfView, words);
        }

        let tiny = ctx.world.spawn((
            d3::Transform {
                scale: Vec3::splat(1e-4),
                ..at(0.0, 0.0, 0.0)
            },
            model,
        ));
        only(ctx, tiny, Why::TooSmall, "smaller than a pixel");

        ctx.scene3d.lighting.sun_intensity = 0.0;
        ctx.scene3d.lighting.ambient_intensity = 0.0;
        let dark = ctx.world.spawn((at(0.0, 0.0, 0.0), model));
        only(ctx, dark, Why::Unlit, "nothing lights it");
        ctx.world.spawn((at(0.0, 2.0, 2.0), d3::PointLight::default()));
        visible(ctx, dark);
    });
}

#[test]
fn a_parent_that_hides_it_is_named() {
    game(|ctx| {
        let s = sprite(ctx);
        let here = d2::Transform::at(vec2(100.0, 50.0));
        let crab = ctx.world.spawn((here, EntityName::new("Crab")));
        let hat = ctx.world.spawn((here, s));
        ctx.world.set_parent(hat, crab).unwrap();
        ctx.world.update_hierarchy();
        // The crab has no picture, but its hat has.
        visible(ctx, crab);
        ctx.world.set_hidden(crab, true);
        only(ctx, hat, Why::Hidden, "its parent Crab is hidden");
        assert_eq!(ctx.why_not_visible(hat).reasons[0].entity, crab);
        only(ctx, crab, Why::Hidden, "it is hidden");
        ctx.world.set_hidden(crab, false);
        ctx.world.get_mut::<d2::Transform>(crab).unwrap().position.x = 9000.0;
        ctx.world.update_hierarchy();
        only(ctx, crab, Why::OutOfView, "which hangs off it");
    });
}

#[test]
fn every_reason_is_listed_and_a_second_view_counts() {
    game(|ctx| {
        let s = sprite(ctx).with_color(Color::rgba(1.0, 1.0, 1.0, 0.0));
        let e = ctx.world.spawn((d2::Transform::at(vec2(5000.0, 50.0)), s));
        ctx.world.set_hidden(e, true);
        let seen = ctx.why_not_visible(e);
        assert_eq!(kinds(&seen), [Why::Hidden, Why::Transparent, Why::OutOfView]);
        assert_eq!(seen.to_string().lines().count(), 3);

        let s = sprite(ctx);
        let e = ctx.world.spawn((d2::Transform::at(vec2(5000.0, 50.0)), s));
        let mut other = ctx.camera;
        other.look_at(vec2(5000.0, 50.0));
        ctx.views2d.push(d2::View::new(other));
        visible(ctx, e);
    });
}

#[test]
fn what_lies_over_it_is_named() {
    game(|ctx| {
        let s = sprite(ctx);
        let here = d2::Transform::at(vec2(100.0, 50.0));
        let e = ctx.world.spawn((here, s));
        let wall = Sprite { z: 5.0, ..s };
        ctx.world.spawn((sized(here, 4.0), wall, EntityName::new("Wall")));
        let seen = visible(ctx, e);
        assert!(
            seen.to_string().contains("Wall (z 5 over its 0) may cover it"),
            "{seen}"
        );
    });
}

#[test]
fn the_console_and_the_tools_say_it_too() {
    Game::new("Look", 800, 600)
        .developer_console(true)
        .run_headless_with(1, |ctx| {
            let e = ctx.world.spawn((d2::Transform::default(), EntityName::new("Crab")));
            for asked in ["Crab".to_string(), e.to_bits().to_string()] {
                let answer = ponko::console::Console::run(ctx, &format!("why {asked}")).unwrap();
                assert!(answer.contains("nothing on it can be drawn"), "{answer}");
            }
            assert!(ponko::console::Console::run(ctx, "why Nobody").is_err());
        });
}

#[test]
fn a_tile_map_is_looked_for_where_its_tiles_are_and_a_backdrop_everywhere() {
    game(|ctx| {
        let texture = ctx.gfx.create_texture(16, 16, &[255; 1024]);
        let sheet = SpriteSheet::new(texture, 16, 16);
        let mut map = TileMap::new(sheet, 100, 10);
        let empty = ctx.world.spawn((d2::Transform::default(), map.clone()));
        only(ctx, empty, Why::NoPicture, "all tiles");
        map.set(0, 0, Some(0));
        // Its corner is outside, but it is 1600 wide.
        let long = ctx.world.spawn((d2::Transform::at(vec2(-1000.0, 0.0)), map.clone()));
        visible(ctx, long);
        let away = ctx.world.spawn((d2::Transform::at(vec2(900.0, 0.0)), map));
        only(ctx, away, Why::OutOfView, "right of");
        let hills = (
            d2::Transform::at(vec2(-5000.0, 0.0)),
            sprite(ctx),
            d2::Backdrop::new(0.3),
        );
        let hills = ctx.world.spawn(hills);
        visible(ctx, hills);
    });
}
