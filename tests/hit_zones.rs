//! Hit zones: shots find the head, the torso and the limbs of a character as
//! its animation moves them.
#![cfg(all(feature = "physics3d", feature = "3d"))]

use ponko::anim::{AnimationClip, AnimationGraph, AnimationState, Animator, Motion, Skeleton, StateId};
use ponko::assets::MemorySource;
use ponko::attach::Attached3D;
use ponko::d3::{Character, HitZones, QueryFilter, RigidBody, Transform};
use ponko::prelude::*;

const RUN: f32 = 5.0;

struct Actor {
    body: Entity,
    rest: Skeleton,
    wave: AnimationClip,
}

/// Someone who runs along +X, turned to +Z, and lifts their left arm from
/// level to 60 degrees up within a second.
fn runner(ctx: &mut Ctx) -> Actor {
    let bytes = include_bytes!("fixtures/unity/humanoid_wave.glb").to_vec();
    ctx.assets.add_source(MemorySource::new("test").with("wave.glb", bytes));
    let rest = ctx.gfx.load_skeleton("wave.glb");
    let wave = ctx.gfx.load_clip("wave.glb", "Wave");
    let state = AnimationState::new(Motion::Clip(wave.clone()));
    let graph = AnimationGraph::new(vec![], vec![state], vec![], StateId(0)).expect("a graph");
    let mut walk = Character::new(1.8, 0.3);
    walk.velocity.x = RUN;
    let body = ctx.world.spawn((Transform::default(), walk, HitZones::humanoid()));
    ctx.world.spawn((
        Transform::default(),
        Attached3D::to(body),
        rest.clone(),
        Animator::new(graph),
    ));
    Actor { body, rest, wave }
}

/// Where the joint `name` is `ticks` after the start, worked out by hand.
fn joint(actor: &Actor, name: &str, ticks: u64) -> Vec3 {
    let mut posed = actor.rest.clone();
    let seconds = ticks as f32 / 50.0;
    actor.wave.sample(seconds, &mut posed);
    let joint = posed.find(name).unwrap_or_else(|| panic!("no joint {name}"));
    posed.joint_matrix(joint).w_axis.truncate() + Vec3::X * RUN * seconds
}

/// Shoots along -Z through `at` and says what was hit.
fn shot(ctx: &Ctx, at: Vec3, filter: QueryFilter) -> Option<(Entity, Option<String>)> {
    let hit = ctx.physics3d.cast_ray(at + Vec3::Z * 5.0, Vec3::NEG_Z, 10.0, filter)?;
    Some((hit.entity, hit.zone(ctx).map(String::from)))
}

/// Every tick, shots at a runner; and what they hit.
#[derive(Default)]
struct Log(Vec<Vec<Option<String>>>);

fn run(game: Game) -> Vec<Vec<Option<String>>> {
    let mut world = game
        .physics3d(Vec3::ZERO)
        .setup(|ctx: &mut Ctx| {
            let actor = runner(ctx);
            ctx.world.insert_resource(actor);
            ctx.world.insert_resource(Log::default());
        })
        .add(Phase::AfterPhysics, |ctx: &mut Ctx| {
            let ticks = ctx.time.sim_tick() + 1;
            let shots = {
                let actor = ctx.world.resource::<Actor>();
                let hand = joint(actor, "bone_lefthand", ticks);
                let at = |name| joint(actor, name, ticks);
                let rest = joint(actor, "bone_lefthand", 0) + Vec3::X * RUN * ticks as f32 / 50.0;
                [
                    ("hand", hand),
                    ("over the hand", hand + Vec3::Y * 0.25),
                    ("where the hand was", rest),
                    ("head", at("bone_head") + Vec3::Y * 0.1),
                    ("belly", at("bone_spine")),
                    ("shin", at("bone_leftlowerleg") - Vec3::Y * 0.1),
                ]
            };
            let body = ctx.world.resource::<Actor>().body;
            let hits: Vec<Option<String>> = (shots.iter())
                .map(|(_, at)| {
                    let hit = shot(ctx, *at, QueryFilter::shots());
                    assert!(
                        hit.as_ref().is_none_or(|(e, _)| *e == body),
                        "the character, not its model"
                    );
                    hit.and_then(|(_, zone)| zone)
                })
                .collect();
            let zone = |i: usize| hits[i].as_deref();
            assert_eq!(zone(0), Some("arms"), "tick {ticks}: the hand at {}", shots[0].1);
            assert_eq!(zone(1), None, "tick {ticks}: beside the hand");
            if ticks > 25 && ticks <= 50 {
                assert_eq!(zone(2), None, "tick {ticks}: the hand isn't there any more");
            }
            assert_eq!(zone(3), Some("head"), "tick {ticks}");
            assert_eq!(zone(4), Some("torso"), "tick {ticks}");
            assert_eq!(zone(5), Some("legs"), "tick {ticks}");
            ctx.world.resource_mut::<Log>().0.push(hits);
        })
        .run_headless(45);
    std::mem::take(&mut world.resource_mut::<Log>().0)
}

/// Also what a player sees and a server without frames say is the same.
#[test]
fn a_raised_hand_is_hit_where_the_animation_has_it_at_every_frame_rate() {
    let server = run(Game::new("server", 1, 1));
    assert_eq!(server.len(), 45);
    for fps in [30.0, 50.0, 144.0] {
        assert_eq!(run(Game::new("player", 1, 1).headless_frame_rate(fps)), server, "{fps}");
    }
}

#[test]
fn only_shots_see_zones_and_everything_else_the_capsule() {
    Game::new("filters", 1, 1)
        .physics3d(Vec3::ZERO)
        .setup(|ctx: &mut Ctx| {
            let actor = runner(ctx);
            ctx.world.insert_resource(actor);
            let wall = ponko::d3::Collider::cuboid(vec3(20.0, 6.0, 1.0));
            ctx.world
                .spawn((Transform::at(vec3(0.0, 1.0, -3.0)), RigidBody::fixed(), wall));
        })
        .add(Phase::AfterPhysics, |ctx: &mut Ctx| {
            if ctx.time.sim_tick() != 5 {
                return;
            }
            let body = ctx.world.resource::<Actor>().body;
            let actor = ctx.world.resource::<Actor>();
            let (hand, head, foot) = (
                joint(actor, "bone_lefthand", 6),
                joint(actor, "bone_head", 6),
                joint(actor, "bone_leftfoot", 6),
            );
            let hit = |at, filter| shot(ctx, at, filter).expect("there is a wall behind");
            let shots = QueryFilter::shots();
            // The hand is outside of the capsule, the gap between the feet in it.
            assert_ne!(hit(hand, QueryFilter::default()).0, body);
            assert_eq!(hit(hand, shots), (body, Some("arms".into())));
            let between = foot.with_x(head.x) + Vec3::Y * 0.1;
            assert_eq!(hit(between, QueryFilter::default()), (body, None));
            assert_ne!(hit(between, shots).0, body, "between the legs");
            assert_ne!(hit(head, shots.exclude_tree(body)).0, body);
            // A thick shot, and an explosion: once each, by the nearest zone.
            let ball = ctx
                .physics3d
                .cast_sphere(hand + Vec3::Y * 0.2 + Vec3::Z * 5.0, 0.2, Vec3::NEG_Z, 10.0, shots);
            assert_eq!(ball.and_then(|h| h.zone(ctx)), Some("arms"));
            let (mut near, mut all) = (Vec::new(), Vec::new());
            ctx.physics3d.overlap_sphere(head, 0.4, shots, &mut near);
            assert_eq!(near, [body]);
            let from = head + vec3(0.0, 0.1, 5.0);
            ctx.physics3d.cast_ray_all(from, Vec3::NEG_Z, 10.0, shots, &mut all);
            assert_eq!(all.len(), 2, "the character once, then the wall: {all:?}");
            assert_eq!((all[0].zone(ctx), all[1].zone(ctx)), (Some("head"), None));
            // Hidden, there is nobody to hit from the next step on.
            use ponko::hierarchy::WorldHierarchy as _;
            ctx.world.set_hidden(body, true);
        })
        .add(Phase::SimLast, |ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 7 {
                let actor = ctx.world.resource::<Actor>();
                let (hand, body) = (joint(actor, "bone_lefthand", 8), actor.body);
                let hit = shot(ctx, hand, QueryFilter::shots()).expect("the wall");
                assert_ne!(hit.0, body);
            }
        })
        .run_headless(9);
}

#[test]
fn zones_of_your_own_have_a_place_a_shape_and_the_scale_of_the_character() {
    Game::new("boss", 1, 1)
        .physics3d(Vec3::ZERO)
        .setup(|ctx: &mut Ctx| {
            let joint = |name: &str, parent, y| {
                ponko::anim::SkeletonJoint::new(name, parent).with_rest(Transform::at(Vec3::Y * y))
            };
            let bones = Skeleton::new(vec![joint("Spine", None, 1.0), joint("Head", Some(0), 1.0)]);
            let zones = HitZones::new()
                .capsule("body", "Spine", 0.2)
                .sphere("eye", "Head", 0.1)
                .offset(vec3(0.0, 0.5, 0.0))
                .cuboid("shield", "Spine", vec3(0.2, 1.0, 0.2))
                .offset(vec3(0.8, 0.0, 0.0))
                .cylinder("barrel", "Spine", 0.6, 0.3)
                .offset(vec3(-0.9, 0.0, 0.0));
            let large = Transform::default().scaled(2.0);
            ctx.world.spawn((large, bones, zones));
        })
        .add(Phase::AfterPhysics, |ctx: &mut Ctx| {
            let zone = |x, y| {
                let hit = ctx
                    .physics3d
                    .cast_ray(vec3(x, y, 9.0), Vec3::NEG_Z, 20.0, QueryFilter::shots());
                hit.and_then(|h| h.zone(ctx))
            };
            assert_eq!(zone(0.0, 3.0), Some("body"));
            assert_eq!(zone(0.35, 3.0), Some("body"), "twice as thick");
            assert_eq!(zone(0.5, 3.0), None);
            assert_eq!(zone(0.0, 5.15), Some("eye"));
            assert_eq!(zone(1.6, 2.9), Some("shield"));
            assert_eq!(zone(1.85, 2.9), None);
            // Twice 0.6 tall and 0.3 thick, flat on top.
            assert_eq!(zone(-1.8, 2.55), Some("barrel"));
            assert_eq!(zone(-2.35, 2.55), Some("barrel"), "in its corner");
            assert_eq!(zone(-1.8, 2.65), None);
            assert_eq!(zone(-2.45, 2.0), None);
        })
        .run_headless(2);
}

// ANCHOR: head_shot
/// What an enemy can still take.
#[derive(Component)]
struct Toughness(f32);

/// Once for each enemy: `body` has the character's model attached, or is it.
fn can_be_shot(ctx: &mut Ctx, body: Entity) {
    ctx.world.insert(body, HitZones::humanoid()); // head, torso, arms, legs
    ctx.world.insert(body, Toughness(100.0));
}

/// A shot from the eyes of `shooter`: one in the head is enough.
fn shoot(ctx: &mut Ctx, shooter: Entity, eye: Vec3, ahead: Vec3) {
    let filter = QueryFilter::shots().exclude_tree(shooter);
    let Some(hit) = ctx.physics3d.cast_ray(eye, ahead, 100.0, filter) else {
        return;
    };
    let damage = match hit.zone(ctx) {
        Some("head") => 100.0,
        Some("torso") => 34.0,
        _ => 20.0,
    };
    if let Some(enemy) = ctx.world.get_mut::<Toughness>(hit.entity) {
        enemy.0 -= damage;
    }
}
// ANCHOR_END: head_shot

#[test]
fn a_shot_in_the_torso_hurts_and_one_in_the_head_is_enough() {
    let left = |bone: &'static str| {
        let mut world = Game::new("recipe", 1, 1)
            .physics3d(Vec3::ZERO)
            .setup(|ctx: &mut Ctx| {
                let actor = runner(ctx);
                can_be_shot(ctx, actor.body);
                ctx.world.insert_resource(actor);
            })
            .add(Phase::AfterPhysics, move |ctx: &mut Ctx| {
                if ctx.time.sim_tick() == 4 {
                    let at = joint(ctx.world.resource::<Actor>(), bone, 5) + Vec3::Y * 0.05;
                    let shooter = ctx.world.spawn((Transform::at(at + Vec3::Z * 9.0),));
                    shoot(ctx, shooter, at + Vec3::Z * 9.0, Vec3::NEG_Z);
                }
            })
            .run_headless(6);
        world.query::<&Toughness>().iter().next().expect("the runner").0
    };
    assert_eq!((left("bone_spine"), left("bone_head")), (66.0, 0.0));
}
