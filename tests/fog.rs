//! Fog of war: who sees what, what is remembered, and what of it is drawn.

use ponko::fog::{FogOfWar, FogPicture, HiddenInFog, Remembered, RememberedInFog, Sight, Team};
use ponko::net::{HostOptions, Lockstep, PeerId, Replicate, Replicated, Replication};
use ponko::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const US: Team = Team(0);
const THEM: Team = Team(1);

/// A map of 48 by 48 cells of 1 with walls here and there.
fn walls(at: Vec2) -> bool {
    let (x, y) = (at.x as i32, at.y as i32);
    (x * 7 + y * 13 + x * y) % 5 == 0
}

fn see(at: Vec2, sight: Sight, team: Team) -> (d2::Transform, Sight, Team) {
    (d2::Transform::at(at), sight, team)
}

fn headless(ticks: u64, setup: impl FnOnce(&mut Ctx) + 'static) -> World {
    Game::new("fog", 100, 100).run_headless_with(ticks, setup)
}

/// What one eye sees, for every cell of `fog`.
fn seen_from(fog: &FogOfWar, from: UVec2, range: f32) -> Vec<UVec2> {
    let fog = fog.clone();
    let at = fog.center_of(from);
    let world = headless(1, move |ctx| {
        ctx.world.insert_resource(fog);
        ctx.world.spawn(see(at, Sight::new(range), US));
    });
    let fog = world.resource::<FogOfWar>();
    let size = fog.size();
    (0..size.element_product())
        .map(|i| uvec2(i % size.x, i / size.x))
        .filter(|&cell| fog.visible(US, fog.center_of(cell)))
        .collect()
}

fn sees_both_ways(fog: &FogOfWar, range: f32, every: u32) {
    let size = fog.size();
    let floor: Vec<UVec2> = (0..size.element_product())
        .map(|i| uvec2(i % size.x, i / size.x))
        .filter(|&cell| !fog.is_blocked(cell))
        .collect();
    let views: Vec<(UVec2, Vec<UVec2>)> = floor
        .iter()
        .filter(|cell| (cell.x + cell.y * 3) % every == 0)
        .map(|&cell| (cell, seen_from(fog, cell, range)))
        .collect();
    let mut hidden = 0;
    for (a, from_a) in &views {
        for (b, from_b) in &views {
            assert_eq!(from_a.contains(b), from_b.contains(a), "{a} and {b}");
            hidden += usize::from(!from_a.contains(b));
        }
    }
    assert!(hidden > views.len(), "walls hide something");
}

#[test]
fn a_sees_b_exactly_when_b_sees_a() {
    let mut fog = FogOfWar::new(uvec2(20, 20), 1.0);
    fog.block_where(walls);
    sees_both_ways(&fog, 9.0, 3);
}

#[test]
fn sight_goes_both_ways_between_hexagons_too() {
    headless(0, |ctx| {
        let tiles = ctx.gfx.create_texture(56, 32, &[255; 56 * 32 * 4]);
        let shape = ponko::tilemap::TileShape::hexagon(true);
        let mut map = ponko::tilemap::TileMap::new(SpriteSheet::new(tiles, 28, 32), 16, 16).with_shape(shape);
        for i in 0..256 {
            map.set(i % 16, i / 16, Some(u16::from(i * i % 11 == 3)));
        }
        let fog = FogOfWar::of_map(&map, vec2(50.0, 20.0), |tile| tile == Some(1));
        assert!(fog.is_blocked(uvec2(5, 0)));
        sees_both_ways(&fog, 28.0 * 6.0, 3);
        // Everything next to one is in sight, whatever stands around.
        let seen = seen_from(&fog, uvec2(8, 8), 28.0);
        let mut next = shape.neighbours(ivec2(8, 8));
        assert!(next.all(|cell| seen.contains(&cell.as_uvec2())), "{seen:?}");
    });
}

#[test]
fn walls_and_doors_cones_and_hills() {
    let mut world = headless(1, |ctx| {
        let mut fog = FogOfWar::new(uvec2(48, 48), 1.0);
        fog.block_where(|at| at.x as i32 == 20);
        fog.levels_from(1.0, |at| if at.y > 40.0 { 2.0 } else { 0.0 });
        ctx.world.insert_resource(fog);
        ctx.world.spawn(see(vec2(10.5, 10.5), Sight::new(15.0), US));
        // Looks down (+y), 90 degrees wide.
        let down = d2::Transform::at(vec2(35.5, 20.5)).rotated(std::f32::consts::FRAC_PI_2);
        ctx.world.spawn((down, Sight::new(10.0).cone(90.0), THEM));
        ctx.world.spawn(see(vec2(5.5, 36.5), Sight::new(8.0), Team(2)));
        ctx.world.spawn(see(vec2(5.5, 42.5), Sight::new(8.0), Team(3)));
        ctx.world.spawn(see(vec2(5.5, 36.5), Sight::new(8.0).above(2), Team(4)));
    });
    let fog = world.resource::<FogOfWar>();
    assert!(fog.visible(US, vec2(20.5, 10.5)), "the wall itself");
    assert!(!fog.visible(US, vec2(22.5, 10.5)), "behind it");
    assert!(!fog.visible(US, vec2(10.5, 27.5)), "too far");
    assert!(!fog.explored(US, vec2(-3.0, 0.0)), "beside the map");
    assert!(fog.visible(THEM, vec2(35.5, 28.5)) && fog.visible(THEM, vec2(32.5, 27.5)));
    assert!(!fog.visible(THEM, vec2(35.5, 15.5)) && !fog.visible(THEM, vec2(42.5, 21.5)));
    let (low, high) = (vec2(5.5, 37.5), vec2(5.5, 42.5));
    assert!(
        !fog.visible(Team(2), high) && fog.visible(Team(3), low),
        "down the hill, not up"
    );
    assert!(fog.visible(Team(4), high), "from a tower");

    // The door opens.
    world.resource_mut::<FogOfWar>().set_blocked(uvec2(20, 10), false);
    let fog = world.resource::<FogOfWar>().clone();
    let from = seen_from(&fog, uvec2(10, 10), 15.0);
    assert!(from.contains(&uvec2(22, 10)));
}

#[test]
fn it_follows_those_who_move_turn_change_sides_and_leave() {
    #[derive(Component)]
    struct Walker;
    let mut fog = FogOfWar::new(uvec2(64, 64), 1.0);
    fog.block_where(walls);
    let fresh = fog.clone();
    let world = Game::new("walk", 1, 1)
        .sim_system(|ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let mut gone = Vec::new();
            ctx.world
                .query::<(Entity, &mut d2::Transform, &mut Team, &Walker)>()
                .for_each(|(e, t, team, _)| {
                    let i = u64::from(e.index());
                    t.position += Vec2::from_angle(i as f32 + tick as f32 * 0.1) * 0.7;
                    t.rotation += 0.2;
                    if (tick + i).is_multiple_of(17) {
                        team.0 = (team.0 + 1) % 3;
                    }
                    if tick == 40 && i % 4 == 0 {
                        gone.push(e);
                    }
                });
            for e in gone {
                ctx.world.despawn(e);
            }
            if tick == 30 {
                ctx.world.resource_mut::<FogOfWar>().set_blocked(uvec2(30, 30), true);
            }
        })
        .run_headless_with(60, move |ctx| {
            ctx.world.insert_resource(fog);
            for i in 0..40u8 {
                let at = vec2(f32::from(i % 8), f32::from(i / 8)) * 7.0 + 4.0;
                let sight = Sight::new(4.0 + f32::from(i % 5)).cone(if i % 2 == 0 { 120.0 } else { 360.0 });
                let (t, sight, team) = see(at, sight, Team(i % 3));
                ctx.world.spawn((t, sight, team, Walker));
            }
        });
    // The same as if everybody had only just come.
    let mut world = world;
    let everybody: Vec<(d2::Transform, Sight, Team)> = world
        .query::<(&d2::Transform, &Sight, &Team)>()
        .iter()
        .map(|(t, s, team)| (*t, *s, *team))
        .collect();
    let mut fresh = fresh;
    fresh.set_blocked(uvec2(30, 30), true);
    let again = headless(1, move |ctx| {
        ctx.world.insert_resource(fresh);
        for eyes in everybody {
            ctx.world.spawn(eyes);
        }
    });
    let (now, again) = (world.resource::<FogOfWar>(), again.resource::<FogOfWar>());
    for i in 0..64 * 64 {
        let at = vec2((i % 64) as f32 + 0.5, (i / 64) as f32 + 0.5);
        for team in 0..3 {
            assert_eq!(now.visible(Team(team), at), again.visible(Team(team), at), "{at}");
        }
    }
}

#[test]
fn a_save_and_a_snapshot_have_the_same_fog() {
    let mut fog = FogOfWar::new(uvec2(40, 30), 2.0).with_origin(vec2(-40.0, -30.0));
    fog.block_where(walls);
    fog.reveal(THEM, vec2(20.0, 10.0), 6.0);
    let world = headless(3, move |ctx| {
        ctx.world.insert_resource(fog);
        ctx.world.spawn(see(vec2(1.0, 1.0), Sight::new(14.0), US));
        let mut snapshot = ponko::ecs_core::WorldSnapshot::new();
        ctx.world.save_snapshot(&mut snapshot).unwrap();
        ctx.world.resource_mut::<FogOfWar>().reveal_all(US);
        ctx.world.restore_snapshot(&snapshot).unwrap();
    });
    let fog = world.resource::<FogOfWar>();
    assert!(fog.explored_part(US) < 0.9, "back with the snapshot");
    assert!(fog.explored(THEM, vec2(20.0, 10.0)) && !fog.visible(THEM, vec2(20.0, 10.0)));
    let text = serde_json::to_string(fog).unwrap();
    let loaded: FogOfWar = serde_json::from_str(&text).unwrap();
    assert_eq!(*fog, loaded);
    assert!(loaded.visible(US, vec2(1.0, 1.0)));
    assert!(serde_json::from_str::<FogOfWar>(&text.replace("\"walls\":[", "\"walls\":[9,1,")).is_err());
}

#[test]
fn a_building_stays_as_it_was_seen_and_is_drawn_so() {
    #[derive(Component)]
    struct Scout;
    #[derive(Component)]
    struct Building;
    #[derive(Component)]
    struct Enemy;
    /// Where there are sprites to draw.
    fn drawn(ctx: &mut Ctx) -> Vec<f32> {
        let mut sprites = ctx.world.query::<(Entity, &d2::Transform)>().filter::<With<Sprite>>();
        let mut at: Vec<(Entity, f32)> = sprites.iter().map(|(e, t)| (e, t.position.x)).collect();
        drop(sprites);
        assert!(
            at.iter().all(|(_, x)| *x < 1000.0),
            "a game's system sees everything where it is"
        );
        at.retain(|(e, _)| !ctx.hidden_in_fog(*e));
        at.sort_by(|a, b| a.1.total_cmp(&b.1));
        at.into_iter().map(|(_, x)| x).collect()
    }
    Game::new("memory", 400, 100)
        .headless_frames(true)
        .sim_system(|ctx: &mut Ctx| {
            let tick = ctx.time.sim_tick();
            let mut scout = ctx.world.query::<(&mut d2::Transform, &Scout)>();
            for (t, _) in scout.iter() {
                // There, away again, and back.
                t.position.x = if (5..10).contains(&tick) || tick >= 20 {
                    180.0
                } else {
                    20.0
                };
            }
            drop(scout);
            if tick == 15 {
                let gone: Vec<Entity> = ctx
                    .world
                    .query::<(Entity, &Building)>()
                    .iter()
                    .map(|(e, _)| e)
                    .collect();
                ctx.world.despawn(gone[0]);
            }
        })
        .add(Phase::Draw, |ctx: &mut Ctx| {
            let (tick, at) = (ctx.time.sim_tick(), drawn(ctx));
            let kept = ctx.world.query::<&Remembered>().count();
            match tick {
                2..=4 => assert_eq!(at, [20.0], "nobody was there yet"),
                7..=9 => assert_eq!((at, kept), (vec![180.0, 200.0, 220.0], 0)),
                12..=19 => assert_eq!((at, kept), (vec![20.0, 200.0], 1), "the building, not the enemy"),
                22.. => assert_eq!((at, kept), (vec![180.0, 220.0], 0), "the building is gone"),
                _ => {}
            }
        })
        .run_headless_with(25, |ctx| {
            let sprite = Sprite::new(ctx.gfx.create_texture(1, 1, &[255; 4]));
            ctx.world.insert_resource(FogOfWar::new(uvec2(40, 10), 10.0));
            let at = |x: f32| d2::Transform::at(vec2(x, 50.0));
            ctx.world.spawn((at(20.0), Sight::new(60.0), sprite, Scout));
            ctx.world
                .spawn((at(200.0), sprite, THEM, RememberedInFog::new(10.0), Building));
            ctx.world.spawn((at(220.0), sprite, THEM, HiddenInFog, Enemy));
        });
}

#[test]
fn what_the_fog_hides_cannot_be_chosen_and_says_why() {
    #[derive(Component)]
    struct Enemy;
    Game::new("choose", 400, 100)
        .headless_frames(true)
        .system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() != 2 {
                return;
            }
            let enemy = ctx
                .world
                .query::<(Entity, &Enemy)>()
                .iter()
                .map(|(e, _)| e)
                .next()
                .unwrap();
            let all = Rect::new(0.0, 0.0, 400.0, 100.0);
            assert_eq!(ctx.inside_box::<Enemy>(all), []);
            assert!(ctx.why_not_visible(enemy).to_string().contains("fog of war"));
            assert_eq!(ctx.world.get::<d2::Transform>(enemy).unwrap().position.x, 220.0);
            ctx.world.insert_resource(FogPicture::of(US).and(THEM));
            assert_eq!(ctx.inside_box::<Enemy>(all), [enemy]);
        })
        .run_headless_with(4, |ctx| {
            ctx.world.insert_resource(FogOfWar::new(uvec2(40, 10), 10.0));
            let sprite = Sprite::new(ctx.gfx.create_texture(1, 1, &[255; 4]));
            let at = |x: f32| d2::Transform::at(vec2(x, 50.0));
            ctx.world.spawn((at(20.0), Sight::new(60.0), sprite));
            ctx.world.spawn((at(220.0), sprite, HiddenInFog, Enemy));
            // Theirs, so that they see it.
            ctx.world.spawn((at(230.0), Sight::new(60.0), THEM));
        });
}

#[test]
fn two_players_in_lockstep_have_the_same_fog() {
    #[derive(Serialize, Deserialize, Clone, Copy)]
    struct Steer(Vec2);
    let play = |net: Lockstep| {
        thread::spawn(move || {
            let mut fog = FogOfWar::new(uvec2(48, 48), 1.0);
            fog.block_where(walls);
            Game::new("lockstep", 1, 1)
                .lockstep(net.checksum_every(10))
                .sim_system(|ctx: &mut Ctx| {
                    let turn = ctx.time.sim_tick() as f32 * 0.05 + ctx.net.lockstep.player() as f32;
                    ctx.net.lockstep.set_input(&Steer(Vec2::from_angle(turn)));
                    for player in 0..2u8 {
                        let Some(Steer(way)) = ctx.net.lockstep.input::<Steer>(player.into()) else {
                            continue;
                        };
                        ctx.world.query::<(&mut d2::Transform, &Team)>().for_each(|(t, team)| {
                            if team.0 == player {
                                t.position = (t.position + way * 0.3).clamp(Vec2::splat(0.5), Vec2::splat(47.5));
                            }
                        });
                    }
                    assert!(ctx.net.lockstep.desync().is_none());
                })
                .run_headless_with(300, move |ctx| {
                    ctx.world.insert_resource(fog);
                    for i in 0..20u8 {
                        let at = vec2(f32::from(i % 5), f32::from(i / 5)) * 9.0 + 5.0;
                        ctx.world.spawn(see(at, Sight::new(7.0).cone(200.0), Team(i % 2)));
                    }
                })
        })
    };
    let runs: Vec<_> = Lockstep::loopback(2).into_iter().map(play).collect();
    let worlds: Vec<World> = runs.into_iter().map(|run| run.join().unwrap()).collect();
    let [a, b] = [0, 1].map(|i| worlds[i].resource::<FogOfWar>());
    assert!(a.explored_part(US) > 0.1 && a.explored_part(THEM) > 0.1);
    assert_eq!(a, b);
}

#[derive(Component, Replicate, Clone, Copy, Default)]
struct Foe(u8);

/// What the players share, and who may know of what.
fn hidden_from_players() -> Game {
    Game::new("sees", 1, 1)
        .replication(
            Replication::new()
                .component::<d2::Transform>()
                .component::<Foe>()
                .seen_by(|world, player, e| {
                    let at = world.get::<d2::Transform>(e).unwrap().position;
                    let team = Team(u8::from(player != PeerId::HOST));
                    world.resource::<FogOfWar>().visible(team, at)
                }),
        )
        .sim_system(|_: &mut Ctx| thread::sleep(Duration::from_millis(1)))
}

#[test]
fn a_server_sends_a_player_only_what_their_team_sees() {
    let (port, ports) = mpsc::channel();
    let (say, told) = mpsc::channel::<f32>();
    let host = thread::spawn(move || {
        hidden_from_players()
            .setup(move |ctx: &mut Ctx| {
                ctx.net.host(HostOptions::new().port(0)).unwrap();
                ctx.world.insert_resource(FogOfWar::new(uvec2(60, 10), 1.0));
                ctx.world.spawn(see(vec2(5.0, 5.0), Sight::new(8.0), THEM));
                for (i, x) in [(1, 7.0), (2, 40.0)] {
                    ctx.world
                        .spawn((d2::Transform::at(vec2(x, 5.0)), Foe(i), Replicated::new()));
                }
                let at = ctx.net.messages.as_ref().unwrap().local_addr().unwrap();
                port.send(at.port()).unwrap();
            })
            .sim_system(move |ctx: &mut Ctx| match told.try_recv() {
                // The second foe goes there.
                Ok(x) => ctx.world.query::<(&mut d2::Transform, &Foe)>().for_each(|(t, foe)| {
                    if foe.0 == 2 {
                        t.position.x = x;
                    }
                }),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => ctx.quit(),
            })
            .run_headless(60_000);
    });
    let to = format!("127.0.0.1:{}", ports.recv().unwrap());
    let (begun, mut step, mut quiet) = (Instant::now(), 0, 0);
    hidden_from_players()
        .setup(move |ctx: &mut Ctx| ctx.net.join(&to, "Jo").unwrap())
        .sim_system(move |ctx: &mut Ctx| {
            assert!(begun.elapsed() < Duration::from_secs(60), "step {step}");
            let mut foes: Vec<u8> = ctx.world.query::<&Foe>().iter().map(|foe| foe.0).collect();
            foes.sort_unstable();
            // Into the light, and out of it again.
            let wanted: &[u8] = if step == 1 { &[1, 2] } else { &[1] };
            assert!(step != 0 || !foes.contains(&2), "never told of who is in the dark");
            quiet = if foes == wanted { quiet + 1 } else { 0 };
            if quiet < 30 {
                return;
            }
            quiet = 0;
            match step {
                0 => say.send(9.0).unwrap(),
                1 => say.send(40.0).unwrap(),
                _ => ctx.quit(),
            }
            step += 1;
        })
        .run_headless(60_000);
    host.join().unwrap();
}
