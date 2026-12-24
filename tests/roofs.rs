//! Rain and snow stay out of a level's houses without a line of code
//! ([`ponko::render::Precipitation`]).
#![cfg(all(feature = "physics", feature = "physics3d", feature = "navmesh"))]

mod common;

use common::TempAsset;
use ponko::d3;
use ponko::prelude::*;
use ponko::render::{Precipitation, PrecipitationCover};

/// A house of 6 x 3 x 6 m on open ground: `WHAT` falls, and `ROOF`.
const LEVEL: &str = r#"{ "format": "ponko-world", "version": 1,
    "resources": { "LevelLook": { "weather": { "kind": "WHAT", "strength": 1.0 } } }, "entities": [
    { "entity": 1, "components": { "Transform3D": { "position": [0, -0.5, 0], "scale": [60, 1, 60] }, "Collider3D": { "shape": { "Cuboid": { "size": [1, 1, 1] } } } } },
    { "entity": 2, "components": { "Transform3D": { "position": [-3, 1.5, 0], "scale": [0.2, 3, 6.2] }, "Collider3D": { "shape": { "Cuboid": { "size": [1, 1, 1] } } } } },
    { "entity": 3, "components": { "Transform3D": { "position": [3, 1.5, 0], "scale": [0.2, 3, 6.2] }, "Collider3D": { "shape": { "Cuboid": { "size": [1, 1, 1] } } } } }ROOF
] }"#;
const ROOF: &str = r#",
    { "entity": 4, "components": { "EntityName": "Roof", "Transform3D": { "position": [0, 3.1, 0], "scale": [6.4, 0.2, 6.4] }, "Collider3D": { "shape": { "Cuboid": { "size": [1, 1, 1] } } } } }"#;

const INDOORS: Vec3 = vec3(1.0, 1.0, -1.0);
const OUTDOORS: Vec3 = vec3(8.0, 0.0, 2.0);

/// Whether it rains on each of `points` after a second, seen from `eye`.
fn wet<const N: usize>(eye: Vec3, points: [Vec3; N], setup: impl FnOnce(&mut Ctx) + 'static) -> [bool; N] {
    struct Wet<const N: usize>([bool; N]);
    let world = Game::new("roofs", 1, 1)
        .headless_frames(true)
        .physics3d(Vec3::ZERO)
        .system(move |ctx: &mut Ctx| {
            // A look may bring a camera of its own.
            ctx.scene3d.camera.position = eye;
            let wet = points.map(|point| ctx.scene3d.rains_on(point));
            ctx.world.insert_resource(Wet(wet));
        })
        .run_headless_with(90, setup);
    world.resource::<Wet<N>>().0
}

fn level(kind: &'static str, roof: &'static str) -> impl FnOnce(&mut Ctx) + 'static {
    move |ctx| {
        let level = LEVEL.replace("WHAT", kind).replace("ROOF", roof);
        ctx.load_scene(TempAsset::with_contents("roofs.json", &level).name())
            .unwrap();
    }
}

#[test]
fn a_house_from_a_level_file_is_dry_inside_and_wet_outside() {
    for kind in ["rain", "snow"] {
        // Also from outside, through the window.
        for eye in [vec3(0.0, 1.6, 0.0), vec3(7.0, 1.6, 7.0)] {
            let on_the_roof = vec3(0.0, 3.2, 0.0);
            let points = [INDOORS, OUTDOORS, on_the_roof];
            assert_eq!(
                wet(eye, points, level(kind, ROOF)),
                [false, true, true],
                "{kind} from {eye}"
            );
        }
        let open = wet(INDOORS, [INDOORS, OUTDOORS], level(kind, ""));
        assert_eq!(open, [true, true], "{kind} falls through an open roof");
    }
    assert_eq!(wet(INDOORS, [INDOORS, OUTDOORS], level("dry", ROOF)), [false; 2]);
}

#[test]
fn a_block_map_has_dry_rooms() {
    let points = [vec3(2.5, 0.5, 2.5), vec3(12.0, 0.0, 2.5)];
    let under = wet(vec3(2.5, 1.5, 9.0), points, |ctx| {
        let mut map = BlockMap::default();
        let cube = Some(Block::new("cube"));
        map.fill(ivec3(-10, -1, -10), ivec3(20, -1, 20), cube.clone());
        map.fill(ivec3(0, 3, 0), ivec3(4, 3, 4), cube);
        ctx.world.spawn((d3::Transform::default(), map));
        ctx.scene3d.precipitation = Some(Precipitation::rain().with_fade(0.0));
    });
    assert_eq!(under, [false, true]);
}

#[test]
fn roofs_are_followed_as_they_come_go_and_move() {
    #[derive(Default)]
    struct Seen(Vec<bool>);
    let world = Game::new("roofs", 1, 1)
        .headless_frames(true)
        .physics3d(Vec3::ZERO)
        .system(|ctx: &mut Ctx| {
            ctx.scene3d.camera.position = vec3(0.0, 1.6, 0.0);
            let frame = ctx.time.frame();
            if frame > 0 && frame.is_multiple_of(60) {
                let inside = ctx.scene3d.rains_on(INDOORS);
                ctx.world.resource_mut::<Seen>().0.push(inside);
            }
            let roof = ctx
                .world
                .query::<(Entity, &d3::RigidBody)>()
                .iter()
                .find(|(_, body)| **body == d3::RigidBody::kinematic())
                .map(|(e, _)| e);
            match (frame, roof) {
                // A roof that slides away, and one that is taken off.
                (60, Some(roof)) => ctx.world.get_mut::<d3::Transform>(roof).unwrap().position.x = 30.0,
                (120, Some(roof)) => ctx.world.get_mut::<d3::Transform>(roof).unwrap().position.x = 0.0,
                (180, Some(roof)) => drop(ctx.world.despawn(roof)),
                (240, _) => {
                    // The game's own grid counts instead, whatever stands there.
                    let all = PrecipitationCover::new(vec2(-50.0, -50.0), 100.0, 1, vec![9.0]);
                    let rain = ctx.scene3d.precipitation.as_mut().unwrap();
                    rain.cover = Some(all);
                }
                _ => {}
            }
        })
        .run_headless_with(301, |ctx| {
            level("rain", "")(ctx);
            let roof = d3::Transform {
                scale: vec3(6.4, 0.2, 6.4),
                ..d3::Transform::at(vec3(0.0, 3.1, 0.0))
            };
            ctx.world
                .spawn((roof, d3::RigidBody::kinematic(), d3::Collider::cuboid(Vec3::ONE)));
            ctx.world.insert_resource(Seen::default());
        });
    assert_eq!(world.resource::<Seen>().0, [false, true, false, true, false]);
}
