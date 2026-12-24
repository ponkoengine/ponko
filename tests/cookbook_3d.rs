//! Cookbook, "In 3D": clicking a 3D object, walking a character with a
//! third-person camera and laying a layer on the terrain. Every recipe between `ANCHOR` lines is what
//! `book/src/cookbook/three-d.md` shows, and each test runs it headless for a
//! few ticks and checks that it did its job.
#![cfg(feature = "physics3d")]
#![allow(clippy::type_complexity)]

use ponko::actions::InputEvent;
use ponko::anim::CharacterAnimator;
use ponko::d3::*;
use ponko::prelude::*;
use ponko::render::{Blend, MaterialDesc, MeshData};
use ponko::scenario::InputScenario;
use ponko::terrain::{Heightfield, TerrainHeightMapDesc};

/// A cube you can see (a model) and click (a collider) at `at`.
fn crate_at(ctx: &mut Ctx, at: Vec3) -> Entity {
    let paint = ctx.gfx.create_material(MaterialDesc::color(Color::hex(0xc08040)));
    let mesh = ctx.gfx.create_mesh(&MeshData::cube(1.0), paint);
    ctx.world.spawn((
        Transform::at(at),
        Model::new(mesh),
        RigidBody::fixed(),
        Collider::cuboid(Vec3::ONE),
    ))
}

// ANCHOR: click_3d
#[derive(Component)]
struct Picked;

/// What is under a point of the window: a ray from the camera through it,
/// into the 3D physics world.
fn pick_at(ctx: &Ctx, pointer: Vec2) -> Option<Entity> {
    let (origin, direction) = ctx.scene3d.camera.screen_ray(pointer);
    ctx.physics3d
        .cast_ray(origin, direction, 100.0, QueryFilter::default())
        .map(|hit| hit.entity)
}

fn click_to_pick(ctx: &mut Ctx) {
    if ctx.input.mouse_pressed(MouseButton::Left)
        && !ctx.ui.wants_pointer()
        && let Some(clicked) = pick_at(ctx, ctx.input.mouse_pos())
    {
        ctx.commands.insert(clicked, Picked);
    }
}
// ANCHOR_END: click_3d

#[test]
fn a_ray_through_the_cursor_finds_the_cube_under_it_and_nothing_in_the_sky() {
    #[derive(Default)]
    struct Found(Vec<Option<Entity>>);
    let world = Game::new("pick", 800, 600)
        .physics3d(Vec3::ZERO)
        .setup(|ctx| {
            ctx.scene3d.camera.position = vec3(0.0, 2.0, 10.0);
            ctx.scene3d.camera.look_at(Vec3::ZERO);
            let left = crate_at(ctx, vec3(-3.0, 0.0, 0.0));
            let right = crate_at(ctx, vec3(3.0, 0.0, 0.0));
            ctx.world.insert_resource((left, right));
            ctx.world.insert_resource(Found::default());
        })
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 2 {
                // Where the cubes appear on the window, and the top corner (sky).
                let (left, right) = *ctx.world.resource::<(Entity, Entity)>();
                let at = |ctx: &Ctx, e: Entity| {
                    let p = ctx.world.get::<Transform>(e).unwrap().position;
                    ctx.scene3d.camera.world_to_screen(p).unwrap()
                };
                let (l, r) = (at(ctx, left), at(ctx, right));
                let found = vec![pick_at(ctx, l), pick_at(ctx, r), pick_at(ctx, Vec2::new(5.0, 5.0))];
                ctx.world.resource_mut::<Found>().0 = found;
            }
        })
        .run_headless(4);
    let (left, right) = *world.resource::<(Entity, Entity)>();
    assert_eq!(world.resource::<Found>().0, [Some(left), Some(right), None]);
}

#[test]
fn clicking_marks_what_the_pointer_is_over() {
    // Two cubes; the test puts the pointer on the right one and clicks.
    let mut world = Game::new("click", 800, 600)
        .physics3d(Vec3::ZERO)
        .setup(|ctx| {
            ctx.scene3d.camera.position = vec3(0.0, 2.0, 10.0);
            ctx.scene3d.camera.look_at(Vec3::ZERO);
            crate_at(ctx, vec3(-3.0, 0.0, 0.0));
            let right = crate_at(ctx, vec3(3.0, 0.0, 0.0));
            let on_screen = ctx.scene3d.camera.world_to_screen(vec3(3.0, 0.0, 0.0)).unwrap();
            ctx.input.feed(InputEvent::MouseMove(on_screen));
            ctx.world.insert_resource(right);
        })
        .sim_system(click_to_pick)
        .input_scenario(
            InputScenario::new()
                .at(3, InputEvent::Mouse(MouseButton::Left, true))
                .at(4, InputEvent::Mouse(MouseButton::Left, false)),
        )
        .run_headless(8);
    let right = *world.resource::<Entity>();
    let picked: Vec<Entity> = world.query::<(Entity, &Picked)>().iter().map(|(e, _)| e).collect();
    assert_eq!(picked, [right], "only the cube under the pointer");
}

// ANCHOR: walk_3d
#[derive(Component)]
struct Hero;

/// The `move` action, resolved once when it is bound.
#[derive(Clone, Copy)]
struct Move(ActionId);

fn bind_walk(ctx: &mut Ctx) {
    ctx.input.set_action("move", Action::move2d()); // WASD, arrow keys, left stick and d-pad
    let movement = ctx.input.action_id("move");
    ctx.world.insert_resource(Move(movement));
}

/// A frame system: walk relative to the camera, which follows from behind
/// and comes in front of walls.
fn walk_and_follow(ctx: &mut Ctx) {
    let dt = ctx.time.frame_dt();
    let Move(movement) = *ctx.world.resource::<Move>();
    let stick = ctx.input.action_axis2(movement); // y is down: W is -1
    ctx.world.resource_scope(|world, rig: &mut ThirdPersonCamera| {
        world.query::<(Entity, &Hero, &mut Transform)>().for_each(|(me, _, t)| {
            let wish = rig.walk_direction(stick);
            t.position += wish * 5.0 * dt;
            t.turn_towards(wish, 10.0 * dt); // the model's front, the shorter way round
            let not_me = QueryFilter::default().exclude(me);
            rig.update_with_physics(&mut ctx.scene3d.camera, t.position, &ctx.physics3d, not_me, dt);
        });
    });
}
// ANCHOR_END: walk_3d

#[test]
fn the_hero_walks_where_the_camera_looks_and_the_camera_stays_behind() {
    let scenario = InputScenario::new()
        .at(0, InputEvent::Key(Key::W, true))
        .at(60, InputEvent::Key(Key::W, false))
        .duration(120);
    let (mut world, report) = Game::new("walk3d", 800, 600)
        .physics3d(Vec3::ZERO)
        .setup(|ctx| {
            bind_walk(ctx);
            ctx.world.insert_resource(ThirdPersonCamera::default());
            ctx.world.spawn((Hero, Transform::at(Vec3::ZERO)));
        })
        .system(walk_and_follow)
        .system(|ctx: &mut Ctx| {
            let camera = ctx.scene3d.camera.position;
            ctx.world.insert_resource(camera);
        })
        .headless_frames(true)
        .run_headless_scenario(scenario);
    report.assert_passed();
    // About a second at 5 units a second along the camera's flat forward: -Z by default.
    let at = world.query::<(&Hero, &Transform)>().iter().next().unwrap().1.position;
    assert!(
        (-7.0..-4.5).contains(&at.z) && at.x.abs() < 0.01,
        "walked forward: {at}"
    );
    let front = world
        .query::<(&Hero, &Transform)>()
        .iter()
        .next()
        .unwrap()
        .1
        .model_forward();
    assert!(front.z < -0.99, "and turned that way: {front}");
    let camera = *world.resource::<Vec3>();
    assert!(
        camera.z > at.z + 2.0 && camera.y > 0.5,
        "behind and above the hero: {camera} (hero {at})"
    );
}

// ANCHOR: character
#[derive(Component, Default)]
struct Guard {
    speed: f32,
}

fn spawn_guard(ctx: &mut Ctx, at: Vec3) {
    let look = ctx.gfx.load_character("shard_grove/warden.glb"); // model, skeleton, clips
    ctx.world.spawn((Transform::at(at), look, Guard::default()));
}

/// Every tick, without checking what plays already.
fn animate_guards(ctx: &mut Ctx) {
    let (hit, waves) = (ctx.input.key_pressed(Key::H), ctx.input.key_pressed(Key::E));
    ctx.world
        .query::<(&Guard, &mut CharacterAnimator)>()
        .for_each(|(guard, anim)| {
            anim.play(if guard.speed > 0.4 { "walk" } else { "idle" });
            anim.match_speed("walk", guard.speed, 1.1); // made for 1.1 m/s: the feet don't slide
            if hit {
                anim.play_once("hurt"); // then back to what `play` asks for
            }
            if waves {
                anim.play_once("pulse").only("Chest"); // the legs go on walking
            }
        });
}
// ANCHOR_END: character

#[test]
fn a_guard_stands_walks_waves_and_takes_a_hit() {
    let key = |s: InputScenario, tick: u64, key: Key| {
        s.at(tick, InputEvent::Key(key, true))
            .at(tick + 2, InputEvent::Key(key, false))
    };
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = seen.clone();
    let game = Game::new("guard", 64, 64)
        .headless_frames(true)
        .setup(|ctx| spawn_guard(ctx, Vec3::ZERO))
        .sim_system(|ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            ctx.world
                .query::<&mut Guard>()
                .for_each(|g| g.speed = if (30..200).contains(&tick) { 1.6 } else { 0.0 });
        })
        .sim_system(animate_guards)
        .sim_system(move |ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let mut guards = ctx.world.query::<&CharacterAnimator>();
            let a = guards.iter().next().unwrap();
            log.borrow_mut()
                .push((tick, ["idle", "walk", "pulse", "hurt"].map(|clip| a.is_playing(clip))));
        });
    let keys = key(key(InputScenario::new(), 50, Key::E), 180, Key::H);
    let (_, report) = game.run_headless_scenario(keys.duration(300));
    report.assert_passed();
    let at = |tick: u64| seen.borrow().iter().find(|s| s.0 == tick).unwrap().1;
    assert_eq!(at(20), [true, false, false, false]);
    assert_eq!(at(45), [false, true, false, false]);
    assert_eq!(at(60), [false, true, true, false], "it walks and waves");
    assert_eq!(at(170), [false, true, false, false], "the wave is over");
    assert_eq!(at(190), [false, true, false, true]);
    assert_eq!(at(290), [true, false, false, false], "back to standing");
}

// ANCHOR: ground_layer
/// Puddles in the dips of a 128 m tile: a flat sheet over it whose vertices
/// stand on the terrain height map, drawn only where the ground is below 1 m
/// and fading out over the next 0.3 m. `assets/shaders/ground_layer.wgsl`
/// does the work; the engine keeps the map's texture, you write the ground
/// into it (and again where it changes: see the guide's terrain chapter).
fn lay_puddles(ctx: &mut Ctx, ground: &Heightfield, corner: Vec2) -> Result<Entity, Error> {
    let map = TerrainHeightMapDesc::new(corner, Vec2::splat(128.0), [257, 257]);
    ctx.gfx.create_terrain_height_map(&map)?; // an error where the GPU can't (WebGL2)
    ctx.gfx.write_terrain_heights(ground, corner)?;

    let shader = ctx.gfx.load_shader("shaders/ground_layer.wgsl");
    let water = ctx.gfx.create_material(
        MaterialDesc::color(Color::rgba(0.15, 0.3, 0.45, 0.8))
            .with_roughness(0.05)
            .with_blend(Blend::Transparent)
            .with_shader(shader)
            // float 3 cm above the ground, water line at 1 m, fade over 0.3 m
            .with_custom([vec4(0.03, 1.0, 0.3, 0.0), Vec4::ZERO, Vec4::ZERO, Vec4::ZERO]),
    );
    // A flat grid a metre apart. The shader lifts it, so say where it reaches
    // or it is culled by the flat sheet's bounds.
    let sheet = ctx
        .gfx
        .create_mesh(&MeshData::heightfield(&vec![0.0; 129 * 129], 128.0, 1), water);
    ctx.gfx.set_mesh_gpu_bounds(sheet, vec3(64.0, 0.0, 64.0), 150.0);
    Ok(ctx
        .world
        .spawn((Transform::at(vec3(corner.x, 0.0, corner.y)), Model::new(sheet))))
}
// ANCHOR_END: ground_layer

#[test]
fn the_puddle_sheet_is_made_over_the_ground_and_asks_for_the_map() {
    let mut world = Game::new("puddles", 64, 64).run_headless_with(1, |ctx| {
        let mut dips = vec![2.0; 65 * 65];
        dips[32 * 65 + 32] = 0.0;
        let ground = Heightfield::new(&dips, 128.0);
        let sheet = lay_puddles(ctx, &ground, vec2(-64.0, -64.0)).unwrap();
        assert!(ctx.world.get::<Model>(sheet).is_some());
        let map = ctx.gfx.terrain_height_map().unwrap();
        assert_eq!((map.corner, map.texels), (vec2(-64.0, -64.0), [257, 257]));
    });
    assert_eq!(world.query::<&Model>().iter().count(), 1);
}
