//! Ready-made grass (`ponko::terrain::Grass`, `GrassField`) without a GPU:
//! where it grows, what it asks the ground for, and the wind of a level's
//! look. What it looks like is in `src/render/grass_render_test.rs`.
#![cfg(feature = "3d")]

use std::cell::Cell;

use ponko::origin;
use ponko::prelude::*;
use ponko::render::{PrecipitationKind, Wind};
use ponko::terrain::{Grass, GrassField, GrassPoint};

fn run(test: impl FnOnce(&mut Ctx) + 'static) {
    let mut test = Some(test);
    Game::new("grass", 64, 64).run_headless_with(0, move |ctx| {
        if let Some(test) = test.take() {
            test(ctx);
        }
    });
}

#[test]
fn grass_grows_round_the_camera_and_is_gone_behind_it() {
    run(|ctx| {
        let mut field = GrassField::new(Grass::default().distance(30.0));
        ctx.scene3d.camera.position = vec3(0.0, 2.0, 0.0);
        field.update(ctx, |_| Some(GrassPoint::at(0.0)));
        let here = field.squares();
        let circle = std::f32::consts::PI * 30.0 * 30.0;
        assert!(here as f32 > circle, "{here} m² for a circle of {circle}");
        assert!(here < 100 * 100, "and not without end: {here}");

        ctx.scene3d.camera.position.x = 1000.0;
        for _ in 0..40 {
            field.update(ctx, |_| Some(GrassPoint::at(0.0)));
        }
        let there = field.squares();
        assert!(there < here * 3 / 2, "nothing is kept a kilometre behind: {there} m²");
        field.clear(ctx);
        assert_eq!(field.squares(), 0);
    });
}

#[test]
fn nothing_grows_in_holes_on_cliffs_or_where_it_says_none() {
    run(|ctx| {
        ctx.scene3d.camera.position = vec3(0.0, 2.0, 0.0);
        let mut grown = |ground: fn(Vec2) -> Option<GrassPoint>| {
            let mut field = GrassField::new(Grass::default().distance(20.0));
            field.update(ctx, ground);
            let squares = field.squares();
            field.clear(ctx);
            squares
        };
        let all = grown(|_| Some(GrassPoint::at(1.0)));
        assert_eq!(grown(|_| None), 0, "no ground");
        assert_eq!(grown(|_| Some(GrassPoint::at(0.0).with_density(0.0))), 0, "none of it");
        assert_eq!(grown(|p| Some(GrassPoint::at(p.x * 2.0))), 0, "63 degrees steep");
        assert_eq!(grown(|p| Some(GrassPoint::at(p.x * 0.5))), all, "a gentle slope");
        assert_eq!(grown(|_| Some(GrassPoint::at(f32::NAN))), 0, "ground that is no number");
        let half = grown(|p| (p.x >= 0.0).then(|| GrassPoint::at(0.0)));
        assert!(
            (half * 2).abs_diff(all) <= 200,
            "half the ground, half the grass: {half} of {all}"
        );
    });
}

#[test]
fn ground_is_asked_for_once_and_again_only_where_it_changed() {
    run(|ctx| {
        ctx.scene3d.camera.position = vec3(0.0, 2.0, 0.0);
        let asked = Cell::new(0);
        let dug = Cell::new(false);
        let ground = |p: Vec2| {
            asked.set(asked.get() + 1);
            (!dug.get() || p.length() > 3.0).then(|| GrassPoint::at(0.0))
        };
        let mut field = GrassField::new(Grass::default().distance(40.0));
        field.update(ctx, ground);
        let (first, before) = (asked.replace(0), field.squares());
        field.update(ctx, ground);
        assert_eq!(asked.get(), 0, "a camera that stands still costs nothing");

        // The ground moves with the origin: the grass does too.
        origin::shift(ctx, vec3(4096.0, 0.0, 0.0));
        assert_eq!(ctx.scene3d.camera.position.x, -4096.0);
        field.update(ctx, |p| ground(p + vec2(4096.0, 0.0)));
        assert_eq!(
            (asked.get(), field.squares()),
            (0, before),
            "a new origin asks for nothing"
        );
        origin::shift(ctx, vec3(-4096.0, 0.0, 0.0));

        dug.set(true);
        field.refresh(vec2(-3.0, -3.0), vec2(3.0, 3.0));
        field.update(ctx, ground);
        assert!(
            asked.get() > 0 && asked.get() < first / 4,
            "{} of {first} points",
            asked.get()
        );
        assert!(field.squares() < before, "no grass in the crater");
    });
}

#[test]
fn any_look_can_be_drawn_and_kept_in_a_level() {
    run(|ctx| {
        ctx.scene3d.camera.position = vec3(0.0, 2.0, 0.0);
        let mut wild = Grass::default()
            .blade(f32::NAN, -3.0)
            .density(1e9)
            .distance(f32::INFINITY);
        (wild.sway, wild.variation, wild.max_slope) = (f32::NEG_INFINITY, 40.0, f32::NAN);
        let mut field = GrassField::new(wild);
        ctx.scene3d.wind = Wind::new(Vec2::splat(f32::NAN));
        field.update(ctx, |_| Some(GrassPoint::at(0.0)));
        assert!(field.squares() > 0);
        field.set_look(Grass::default().density(0.0));
        field.update(ctx, |_| Some(GrassPoint::at(0.0)));
        assert_eq!(field.squares(), 0, "none at density 0");

        // A level says what is its own, and gets the rest.
        let said = serde_json::json!({ "layer": "meadow", "height": 0.3 });
        let grass: Grass = serde_json::from_value(said).expect("a grass");
        let mut same = Grass::default().on_layer("meadow");
        same.height = 0.3;
        assert_eq!(grass, same);
        let saved = serde_json::to_value(&grass).expect("plain values");
        assert_eq!(serde_json::from_value::<Grass>(saved).expect("what was saved"), grass);
    });
}

#[test]
fn the_wind_of_a_level_bends_grass_and_drives_rain() {
    run(|ctx| {
        assert!(ctx.scene3d.wind.velocity.length() > 0.5, "a breeze without a word");
        let look = |json| serde_json::from_value::<LevelLook>(json).expect("a look");
        let storm = look(serde_json::json!({ "weather": { "wind": [12.0, 3.0], "gusts": 0.9 } }));
        ctx.show_look(storm, 0.0);
        assert_eq!(ctx.scene3d.wind, Wind::new(vec2(12.0, 3.0)).with_gusts(0.9));
        assert!(ctx.scene3d.precipitation.is_none(), "wind alone brings no rain");

        let rain = look(serde_json::json!({ "weather": { "kind": "rain", "wind": [5.0, 0.0] } }));
        ctx.show_look(rain, 0.0);
        let falls = ctx.scene3d.precipitation.as_ref().expect("rain");
        assert_eq!((falls.kind, falls.wind), (PrecipitationKind::Rain, vec2(5.0, 0.0)));
        assert_eq!(ctx.scene3d.wind.velocity, vec2(5.0, 0.0));
    });
}
