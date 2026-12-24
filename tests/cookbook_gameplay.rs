//! Cookbook, "Fighting and collecting": recipes for shooting, pickups,
//! damage, health bars, waves and enemy behaviour. Every recipe between
//! `ANCHOR` lines is what `book/src/cookbook/gameplay.md` shows, and each test
//! runs it headless for a few ticks and checks that it did its job.
#![allow(clippy::type_complexity)]

use ponko::actions::InputEvent;
use ponko::d2::*;
use ponko::prelude::*;
use ponko::scenario::InputScenario;

fn hold(scenario: InputScenario, key: Key, from: u64, to: u64) -> InputScenario {
    scenario
        .at(from, InputEvent::Key(key, true))
        .at(to, InputEvent::Key(key, false))
}

fn count<T: Component>(world: &mut World) -> usize {
    world.query::<&T>().count()
}

#[derive(Component)]
struct Player;

// ANCHOR: shoot
#[derive(Component)]
struct Gun {
    ready: Cooldown, // `Cooldown::new(0.25)`: four shots a second
}

#[derive(Component)]
struct Bullet {
    velocity: Vec2,
}

fn shoot(ctx: &mut Ctx) {
    let firing = ctx.input.key_down(Key::Space);
    ctx.world.query::<(&mut Gun, &Transform)>().for_each(|(gun, t)| {
        if firing && gun.ready.try_use(&ctx.time) {
            let aim = Vec2::from_angle(t.rotation);
            // Commands wait until the system is done, and `spawn` hands back the entity.
            ctx.commands.spawn((
                Transform::at(t.position + aim * 20.0),
                Bullet { velocity: aim * 600.0 },
                Lifetime::seconds(0.5), // then it is gone, by itself
            ));
        }
    });
}
// ANCHOR_END: shoot

// ANCHOR: bullet_life
fn fly_bullets(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    ctx.world
        .query::<(&Bullet, &mut Transform)>()
        .for_each(|(bullet, t)| t.position += bullet.velocity * dt);
}
// ANCHOR_END: bullet_life

#[test]
fn holding_fire_shoots_four_bullets_a_second_in_the_aimed_direction() {
    #[derive(Default)]
    struct Shots(std::collections::HashSet<Entity>);
    let mut world = Game::new("shoot", 640, 480)
        .setup(|ctx| {
            ctx.world.insert_resource(Shots::default());
            ctx.world.spawn((
                Player,
                Gun {
                    ready: Cooldown::new(0.25),
                },
                Transform::at(vec2(100.0, 100.0)),
            ));
        })
        .sim_system(shoot)
        .sim_system(|ctx: &mut Ctx| {
            // They live half a second: count each one while it is there.
            let bullets: Vec<Entity> = ctx.world.query::<(Entity, &Bullet)>().iter().map(|(e, _)| e).collect();
            ctx.world.resource_mut::<Shots>().0.extend(bullets);
        })
        .input_scenario(hold(InputScenario::new(), Key::Space, 0, 55))
        .run_headless(60);
    let shots = world.resource::<Shots>().0.len();
    assert_eq!(shots, 4, "at 0, 0.25, 0.5 and 0.75 s");
    let first = world
        .query::<(&Bullet, &Transform)>()
        .iter()
        .map(|(b, t)| (b.velocity, t.position))
        .next()
        .unwrap();
    assert_eq!(first.0, vec2(600.0, 0.0));
    assert_eq!(first.1, vec2(120.0, 100.0), "20 pixels in front of the gun");
}

#[test]
fn bullets_fly_and_vanish_after_half_a_second() {
    let mut world = Game::new("bullets", 640, 480)
        .setup(|ctx| {
            ctx.world.spawn((
                Bullet {
                    velocity: vec2(600.0, 0.0),
                },
                Lifetime::seconds(0.5),
                Transform::at(Vec2::ZERO),
            ));
        })
        .sim_system(fly_bullets)
        .run_headless(15);
    let at = world.query::<(&Bullet, &Transform)>().iter().next().unwrap().1.position;
    assert!(
        (at.x - 150.0).abs() < 1.0,
        "a quarter second at 600 pixels per second: {at}"
    );
    let mut world = Game::new("bullets", 640, 480)
        .setup(|ctx| {
            ctx.world.spawn((
                Bullet {
                    velocity: vec2(600.0, 0.0),
                },
                Lifetime::seconds(0.5),
                Transform::at(Vec2::ZERO),
            ));
        })
        .sim_system(fly_bullets)
        .run_headless(40);
    assert_eq!(count::<Bullet>(&mut world), 0, "the bullet's time ran out");
}

// ANCHOR: pickup
#[derive(Component)]
struct Coin;

#[derive(Default)]
struct Coins(u32);

// Turned on with `Game::spatial_grid(32.0)`: the engine files every entity with
// a `Transform` into `ctx.spatial` at the start of each tick.
fn collect_coins(ctx: &mut Ctx) {
    let Some(at) = ctx
        .world
        .query::<(&Player, &Transform)>()
        .iter()
        .next()
        .map(|(_, t)| t.position)
    else {
        return;
    };
    let mut near = Vec::new();
    ctx.spatial
        .for_each_in_radius(at, 24.0, |entry| near.push(entry.entity));
    for e in near {
        if ctx.world.has::<Coin>(e) {
            ctx.commands.despawn(e);
            ctx.world.resource_mut::<Coins>().0 += 1;
        }
    }
}
// ANCHOR_END: pickup

#[test]
fn walking_over_a_coin_picks_it_up_and_far_coins_stay() {
    let mut world = Game::new("coins", 640, 480)
        .spatial_grid(32.0)
        .setup(|ctx| {
            ctx.world.insert_resource(Coins::default());
            ctx.world.spawn((Player, Transform::at(vec2(100.0, 100.0))));
            ctx.world.spawn((Coin, Transform::at(vec2(110.0, 100.0)))); // close
            ctx.world.spawn((Coin, Transform::at(vec2(300.0, 100.0)))); // far
        })
        .sim_system(collect_coins)
        .run_headless(3);
    assert_eq!(world.resource::<Coins>().0, 1);
    assert_eq!(count::<Coin>(&mut world), 1, "the far one is still there");
}

// ANCHOR: damage
#[derive(Component)]
struct Health {
    hp: i32,
    max: i32,
}

/// Anything that hurts something sends one of these.
struct Damage {
    target: Entity,
    amount: i32,
}

/// Sent once when something runs out of health. It says where that was: the
/// entity is gone by the time the others hear of it.
struct Died {
    who: Entity,
    at: Vec2,
}

fn apply_damage(ctx: &mut Ctx) {
    for hit in ctx.events.read::<Damage>() {
        if let Some(health) = ctx.world.get_mut::<Health>(hit.target) {
            health.hp = (health.hp - hit.amount).max(0);
        }
    }
}

fn deaths(ctx: &mut Ctx) {
    let mut all = ctx.world.query::<(Entity, &Health, &Transform)>();
    all.for_each(|(who, health, t)| {
        if health.hp <= 0 {
            ctx.events.send(Died { who, at: t.position }); // for sounds, score, loot...
            ctx.commands.despawn(who);
        }
    });
}
// ANCHOR_END: damage

#[test]
fn damage_lowers_health_and_the_last_point_removes_the_entity() {
    #[derive(Default)]
    struct Funerals(Vec<Entity>);
    let mut world = Game::new("damage", 640, 480)
        .setup(|ctx| {
            ctx.world.insert_resource(Funerals::default());
            let tough = ctx.world.spawn((Health { hp: 10, max: 10 }, Transform::at(Vec2::ZERO)));
            let weak = ctx.world.spawn((Health { hp: 3, max: 3 }, Transform::at(Vec2::ZERO)));
            ctx.events.send(Damage {
                target: tough,
                amount: 4,
            });
            ctx.events.send(Damage {
                target: weak,
                amount: 99,
            }); // overkill stops at zero
        })
        .sim_system(apply_damage)
        .sim_system(deaths)
        .sim_system(|ctx: &mut Ctx| {
            let dead: Vec<Entity> = ctx.events.read::<Died>().iter().map(|d| d.who).collect();
            ctx.world.resource_mut::<Funerals>().0.extend(dead);
        })
        .run_headless(3);
    let left: Vec<i32> = world.query::<&Health>().iter().map(|h| h.hp).collect();
    assert_eq!(left, [6], "the tough one lost four points");
    assert_eq!(world.resource::<Funerals>().0.len(), 1, "one death was announced, once");
}

// ANCHOR: invincibility
const BLINK_SECS: f32 = 0.1; // how long each blink phase lasts

/// On anything a hit protects for a while: `HitGuard(Cooldown::new(1.0))`.
#[derive(Component)]
struct HitGuard(Cooldown);

/// Like `apply_damage`, but a protected entity ignores the hit, and a hit that lands protects.
fn hurt(ctx: &mut Ctx) {
    for hit in ctx.events.read::<Damage>() {
        let guard = ctx.world.get_mut::<HitGuard>(hit.target);
        if guard.is_some_and(|g| !g.0.try_use(&ctx.time)) {
            continue; // still protected
        }
        if let Some(health) = ctx.world.get_mut::<Health>(hit.target) {
            health.hp = (health.hp - hit.amount).max(0);
        }
    }
}

/// Blinks the sprite while the protection lasts.
fn blink(ctx: &mut Ctx) {
    ctx.world
        .query::<(&HitGuard, &mut Sprite)>()
        .for_each(|(guard, sprite)| {
            let phase = (guard.0.left(&ctx.time) / BLINK_SECS) as u32;
            // Faint in every other phase; 0, unprotected, is a full one.
            sprite.color.a = if phase.is_multiple_of(2) { 1.0 } else { 0.25 };
        });
}
// ANCHOR_END: invincibility

#[test]
fn a_hit_protects_for_a_second_the_sprite_blinks_and_the_next_hit_lands_after() {
    #[derive(Default)]
    struct Seen {
        hp: Vec<i32>,
        alpha: Vec<f32>,
        protected: Vec<bool>,
    }
    let world = Game::new("invincibility", 640, 480)
        .setup(|ctx| {
            ctx.world.insert_resource(Seen::default());
            ctx.world.spawn((
                Health { hp: 10, max: 10 },
                HitGuard(Cooldown::new(1.0)),
                Sprite::new(Texture::NONE),
            ));
        })
        .sim_system(|ctx: &mut Ctx| {
            // Three hits: at the start, while protected, and after it ended.
            if [0, 10, 80].contains(&ctx.time.sim_tick()) {
                let target = ctx.world.query::<Entity>().iter().next().unwrap();
                ctx.events.send(Damage { target, amount: 3 });
            }
        })
        .sim_system(hurt)
        .sim_system(blink)
        .sim_system(|ctx: &mut Ctx| {
            let mut now = (0, 0.0);
            ctx.world.query::<(&Health, &Sprite)>().for_each(|(health, sprite)| {
                now = (health.hp, sprite.color.a);
            });
            let (hp, alpha) = now;
            let protected = ctx.world.query::<&HitGuard>().iter().any(|g| !g.0.ready(&ctx.time));
            let seen = ctx.world.resource_mut::<Seen>();
            seen.hp.push(hp);
            seen.alpha.push(alpha);
            seen.protected.push(protected);
        })
        .run_headless(100);
    let seen = world.resource::<Seen>();
    assert_eq!(seen.hp[5], 7, "the first hit landed");
    assert_eq!(seen.hp[40], 7, "the hit during the protection was ignored");
    assert_eq!(seen.hp[99], 4, "the hit after it ended landed, and nothing else did");
    assert!(
        seen.protected[5] && !seen.protected[70],
        "protected for about a second, then not"
    );
    let blinking = &seen.alpha[1..50];
    assert!(
        blinking.contains(&1.0) && blinking.contains(&0.25),
        "the sprite alternates while it lasts"
    );
    let flips = blinking.windows(2).filter(|w| w[0] != w[1]).count();
    assert!(flips >= 6, "it blinks every few ticks, not once: {flips} flips");
    assert!(seen.alpha[70] == 1.0, "back to normal when it ends");
}

// ANCHOR: damage_numbers
const NUMBER_SECS: f32 = 0.8; // how long a number is seen
const NUMBER_RISE: f32 = 40.0; // how far it floats up in that time

/// A number over everything that is hit: it floats up, fades and is gone.
fn damage_numbers(ctx: &mut Ctx) {
    for hit in ctx.events.read::<Damage>() {
        let Some(at) = ctx.world.get::<Transform>(hit.target).copied() else {
            continue; // the target is already gone
        };
        let text = d2::Text::new(hit.amount.to_string())
            .with_size(28.0)
            .with_color(Color::hex(0xffe066))
            .with_outline(Color::BLACK, 2.0)
            .with_z(100.0); // in front of the sprites
        let number = ctx.world.spawn((Transform::at(at.position), text));

        let rise = Tween::move_by(vec2(0.0, -NUMBER_RISE)).seconds(NUMBER_SECS);
        let fade = Tween::alpha(0.0).seconds(NUMBER_SECS).ease(Ease::IN); // late, so that it can be read
        ctx.world.tween(number, rise.with(fade).then_despawn());
    }
}
// ANCHOR_END: damage_numbers

#[test]
fn every_hit_shows_its_number_which_rises_fades_and_goes() {
    /// Per tick: each number's text, height and how much of it is seen.
    #[derive(Default)]
    struct Seen(Vec<Vec<(String, f32, f32)>>);
    let world = Game::new("damage numbers", 640, 480)
        .setup(|ctx| {
            ctx.world.insert_resource(Seen::default());
            let target = ctx
                .world
                .spawn((Health { hp: 20, max: 20 }, Transform::at(vec2(320.0, 200.0))));
            ctx.events.send(Damage { target, amount: 4 });
            ctx.events.send(Damage { target, amount: 7 });
        })
        .sim_system(apply_damage)
        .sim_system(damage_numbers)
        .sim_system(|ctx: &mut Ctx| {
            let mut now = Vec::new();
            ctx.world.query::<(&Transform, &d2::Text)>().for_each(|(t, text)| {
                now.push((text.text.clone(), t.position.y, text.color.a));
            });
            ctx.world.resource_mut::<Seen>().0.push(now);
        })
        .run_headless(60);
    let seen = &world.resource::<Seen>().0;
    let texts = |tick: usize| seen[tick].iter().map(|n| n.0.as_str()).collect::<Vec<_>>();
    assert_eq!(texts(1), ["4", "7"], "a number for each hit");
    let (early, late) = (&seen[2][0], &seen[40][0]);
    assert!(
        early.1 < 200.0 && late.1 < early.1 - 10.0,
        "it floats up: {} then {}",
        early.1,
        late.1
    );
    assert!(early.2 > 0.9 && late.2 < 0.7, "it fades: {} then {}", early.2, late.2);
    let ticks = (NUMBER_SECS * 60.0) as usize;
    assert!(seen[ticks + 3].is_empty(), "none is left after its time");
}

// ANCHOR: health_bar
/// The empty bar and the full part of it, above a unit at `at`.
fn bar_rects(at: Vec2, health: &Health) -> (Rect, Rect) {
    let width = 40.0;
    let corner = at + vec2(-width / 2.0, -30.0);
    let full = width * health.hp as f32 / health.max as f32;
    (
        Rect::new(corner.x, corner.y, width, 5.0),
        Rect::new(corner.x, corner.y, full, 5.0),
    )
}

/// A frame system: bars are drawn in world units, so they follow the unit and the camera.
fn draw_health_bars(ctx: &mut Ctx) {
    ctx.world.query::<(&Transform, &Health)>().for_each(|(t, health)| {
        let (back, front) = bar_rects(t.position, health);
        ctx.gfx.draw_rect(back, Color::hex(0x402020));
        ctx.gfx.draw_rect(front, Color::hex(0x40c040));
    });
}
// ANCHOR_END: health_bar

#[test]
fn the_bar_shrinks_with_health_and_the_system_draws_in_a_frame() {
    let (back, front) = bar_rects(vec2(100.0, 100.0), &Health { hp: 3, max: 4 });
    assert_eq!((back.max.x - back.min.x, front.max.x - front.min.x), (40.0, 30.0));
    assert_eq!(front.min, vec2(80.0, 70.0));
    // Frames on: the drawing system runs headless too (the draw calls are dropped).
    Game::new("bar", 640, 480)
        .headless_frames(true)
        .setup(|ctx| {
            ctx.world
                .spawn((Health { hp: 1, max: 4 }, Transform::at(vec2(100.0, 100.0))));
        })
        .system(draw_health_bars)
        .run_headless(3);
}

// ANCHOR: waves
#[derive(Component)]
struct Enemy;

#[derive(Default)]
struct Wave(u32);

/// When the field is clear, the next wave comes: one more enemy each time.
fn spawn_waves(ctx: &mut Ctx) {
    if ctx.world.query::<&Enemy>().count() > 0 {
        return;
    }
    let wave = ctx.world.resource_mut::<Wave>();
    wave.0 += 1;
    let number = wave.0;
    let centre = ctx.window_size() / 2.0;
    let mut random = Rng::new(number as u64); // the same waves in every run
    for _ in 0..number + 2 {
        let edge = centre + random.unit_vec2() * 300.0; // on a ring around the screen
        ctx.commands.spawn((Enemy, Transform::at(edge)));
    }
}
// ANCHOR_END: waves

#[test]
fn each_cleared_wave_brings_one_more_enemy() {
    let mut world = Game::new("waves", 640, 480)
        .setup(|ctx| ctx.world.insert_resource(Wave::default()))
        .sim_system(spawn_waves)
        // The player clears the field on ticks 5 and 10.
        .sim_system(|ctx: &mut Ctx| {
            if [5, 10].contains(&ctx.time.sim_tick()) {
                let all: Vec<Entity> = ctx.world.query::<(Entity, &Enemy)>().iter().map(|(e, _)| e).collect();
                all.into_iter().for_each(|e| {
                    ctx.world.despawn(e);
                });
            }
        })
        .run_headless(12);
    assert_eq!(world.resource::<Wave>().0, 3);
    assert_eq!(count::<Enemy>(&mut world), 5, "wave 3 has 3 + 2 enemies");
}

#[test]
fn a_wave_is_the_same_whenever_the_field_is_cleared() {
    let second_wave = |cleared_at: u64| {
        let mut world = Game::new("waves", 640, 480)
            .seed(cleared_at)
            .setup(|ctx| ctx.world.insert_resource(Wave::default()))
            .sim_system(spawn_waves)
            .sim_system(move |ctx: &mut Ctx| {
                if ctx.time.sim_tick() == cleared_at {
                    let all: Vec<Entity> = ctx.world.query::<(Entity, &Enemy)>().iter().map(|(e, _)| e).collect();
                    all.into_iter().for_each(|e| {
                        ctx.world.despawn(e);
                    });
                }
            })
            .run_headless(20);
        let mut enemies = world.query::<(&Enemy, &Transform)>();
        enemies.iter().map(|(_, t)| t.position).collect::<Vec<_>>()
    };
    assert_eq!(second_wave(5).len(), 4);
    assert_eq!(second_wave(5), second_wave(12));
}

// ANCHOR: chase
fn chase_the_player(ctx: &mut Ctx) {
    let Some(target) = ctx
        .world
        .query::<(&Player, &Transform)>()
        .iter()
        .next()
        .map(|(_, t)| t.position)
    else {
        return;
    };
    let step = 80.0 * ctx.time.dt();
    ctx.world.query::<(&Enemy, &mut Transform)>().for_each(|(_, t)| {
        let to = target - t.position;
        if to.length() > 24.0 {
            t.position += to.normalize() * step; // stop at arm's length
        }
    });
}
// ANCHOR_END: chase

#[test]
fn enemies_close_in_and_stop_at_arms_length() {
    let mut world = Game::new("chase", 640, 480)
        .setup(|ctx| {
            ctx.world.spawn((Player, Transform::at(vec2(200.0, 200.0))));
            ctx.world.spawn((Enemy, Transform::at(vec2(200.0, 300.0))));
        })
        .sim_system(chase_the_player)
        .run_headless(300);
    let at = world.query::<(&Enemy, &Transform)>().iter().next().unwrap().1.position;
    assert!((at.distance(vec2(200.0, 200.0)) - 24.0).abs() < 2.0, "{at}");
}

// ANCHOR: patrol
/// A guard, and the entity with the path it walks.
#[derive(Component)]
struct Guard {
    beat: Entity,
}

fn on_patrol(beat: Entity) -> PathFollower {
    PathFollower::new(beat).speed(60.0).at_end(PathEnd::PingPong)
}

fn guard_ai(ctx: &mut Ctx) {
    let mut players = ctx.world.query::<(&Player, &Transform)>();
    let Some(player) = players.iter().next().map(|(_, t)| t.position) else {
        return;
    };
    let step = 60.0 * ctx.time.dt();
    let mut guards = ctx.world.query::<(Entity, &Guard, &Transform)>();
    let guards: Vec<_> = guards.iter().map(|(e, guard, t)| (e, guard.beat, t.position)).collect();
    for (guard, beat, at) in guards {
        let walks = ctx.world.has::<PathFollower>(guard);
        if at.distance(player) < 100.0 {
            ctx.world.remove::<PathFollower>(guard); // the chase is on
            let t = ctx.world.get_mut::<Transform>(guard).unwrap();
            t.position = t.position.move_towards(player, step * 1.5);
        } else if !walks && let Some(path) = ctx.world.get::<Path>(beat) {
            let back = path.nearest(at); // the shortest way back to the path
            let t = ctx.world.get_mut::<Transform>(guard).unwrap();
            t.position = t.position.move_towards(back.position.truncate(), step);
            if at.distance(back.position.truncate()) <= step {
                ctx.world.insert(guard, on_patrol(beat).from(back.distance));
            }
        }
    }
}
// ANCHOR_END: patrol

#[test]
fn a_guard_walks_its_beat_then_chases_the_player_who_comes_near() {
    // Where the guard is after every tick.
    let watch = |player: Vec2, leaves: u64, ticks: u64| {
        let mut world = Game::new("guard", 640, 480)
            .setup(move |ctx| {
                ctx.world.spawn((Player, Transform::at(player)));
                let beat = Path::straight([vec2(0.0, 0.0), vec2(150.0, 0.0)]);
                let beat = ctx.world.spawn((Transform::default(), beat));
                ctx.world.spawn((Guard { beat }, Transform::default(), on_patrol(beat)));
                ctx.world.insert_resource(Vec::<Vec2>::new());
            })
            .sim_system(guard_ai)
            .sim_system(move |ctx: &mut Ctx| {
                if ctx.time.sim_tick() == leaves {
                    let mut players = ctx.world.query::<(&Player, &mut Transform)>();
                    players.for_each(|(_, t)| t.position = vec2(0.0, 1000.0));
                }
                let mut guards = ctx.world.query::<(&Guard, &Transform)>();
                let at = guards.iter().next().unwrap().1.position;
                ctx.world.resource_mut::<Vec<Vec2>>().push(at);
            })
            .run_headless(ticks);
        std::mem::take(world.resource_mut::<Vec<Vec2>>())
    };
    // Far away: the guard walks to the end of its beat and turns back.
    let at = watch(vec2(0.0, 1000.0), 0, 200);
    let far = at.iter().map(|at| at.x).fold(0.0, f32::max);
    assert!((149.0..=150.0).contains(&far) && at[199].x < 140.0, "{far} {}", at[199]);
    // A player within 100 pixels is chased; once away, the beat goes on.
    let at = watch(vec2(0.0, 90.0), 30, 100);
    assert!(at[29].y > 40.0, "walking towards the player: {}", at[29]);
    assert!(at[99].y == 0.0 && at[99].x > 10.0, "back on the beat: {}", at[99]);
}

// ANCHOR: loot
#[derive(Component)]
struct Drop;

/// Each death may leave a coin behind: 30 per cent of the time.
fn drop_loot(ctx: &mut Ctx) {
    let mut random = ctx.random().stream(0);
    for died in ctx.events.read::<Died>() {
        if random.chance(0.3) {
            ctx.commands.spawn((Drop, Transform::at(died.at)));
        }
    }
}
// ANCHOR_END: loot

#[test]
fn about_three_in_ten_deaths_leave_loot_and_the_same_seed_the_same_loot() {
    let run = |loot_first: bool| {
        let game = Game::new("loot", 640, 480).seed(7).setup(|ctx| {
            // Contact damage takes hit points below zero.
            for i in 0..400 {
                let at = Transform::at(vec2(i as f32, 50.0));
                ctx.world.spawn((Health { hp: -(i % 3), max: 5 }, at));
            }
        });
        let mut world = match loot_first {
            true => game.sim_system(drop_loot).sim_system(deaths),
            false => game.sim_system(deaths).sim_system(drop_loot),
        }
        .run_headless(5);
        assert_eq!(count::<Health>(&mut world), 0, "all of them are dead");
        let mut drops = world.query::<(&Drop, &Transform)>();
        drops.iter().map(|(_, t)| t.position).collect::<Vec<_>>()
    };
    for loot_first in [false, true] {
        let drops = run(loot_first);
        assert!(
            (80..160).contains(&drops.len()),
            "30% of 400 is 120, got {}",
            drops.len()
        );
        assert!(drops.iter().all(|at| at.y == 50.0), "where they died");
        assert_eq!(drops, run(loot_first));
    }
}

// ANCHOR: effect
/// What the effect looks like: made once, played as often as you like.
struct Puff(ParticleSettings);

fn make_puff(ctx: &mut Ctx) {
    let puff = ParticleSettings::default()
        .with_rate(0.0)
        .with_burst(20)
        .with_shape(ParticleShape::Circle { radius: 4.0 })
        .with_lifetime(0.2, 0.5);
    ctx.world.insert_resource(Puff(puff));
}

/// A puff of smoke where something died.
fn puff_at_deaths(ctx: &mut Ctx) {
    let puff = ctx.world.resource::<Puff>().0.clone();
    let dead: Vec<Vec2> = ctx.events.read::<Died>().iter().map(|d| d.at).collect();
    for at in dead {
        ctx.play_effect(&puff, at); // gone by itself when it is over
    }
}
// ANCHOR_END: effect

#[test]
fn a_puff_plays_where_something_died_and_leaves_nothing_behind() {
    let run = |ticks| {
        let mut world = Game::new("effect", 640, 480)
            .setup(make_puff)
            .setup(|ctx| {
                ctx.world
                    .spawn((Health { hp: 0, max: 1 }, Transform::at(vec2(30.0, 40.0))));
            })
            .sim_system(deaths)
            .sim_system(puff_at_deaths)
            .run_headless(ticks);
        let mut puffs = world.query::<(&ParticleEmitter, &Transform)>();
        puffs.iter().map(|(_, t)| t.position).collect::<Vec<_>>()
    };
    assert_eq!(run(10), [vec2(30.0, 40.0)]);
    assert_eq!(run(60), [Vec2::ZERO; 0]);
}
