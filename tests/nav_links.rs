#![cfg(feature = "navmesh")]
//! Ground that costs something, and links: jumps, ladders, drops, doors and
//! teleporters, for agents with and without avoidance.
use ponko::d3::{NavAgent, NavAgentStatus, NavLink, NavLinkKind, NavMesh, Transform};
use ponko::nav::{NavArea, NavBakeSettings, NavRules, NavSource, NavZone};
use ponko::prelude::*;
use ponko::render::MeshData;

const ROAD: NavArea = NavArea::new(1);
const MUD: NavArea = NavArea::new(2);

fn slab(center: Vec3, size: Vec3) -> NavSource {
    let mut at = Transform::at(center - Vec3::Y * size.y / 2.0);
    at.scale = size;
    NavSource::from_mesh(&MeshData::cube(1.0), at)
}

fn zone(center: Vec3, size: Vec3, area: NavArea) -> NavSource {
    NavSource::zone(NavZone::cuboid(center, size, area).unwrap())
}

fn length(path: &[Vec3]) -> f32 {
    path.windows(2).map(|p| p[0].distance(p[1])).sum()
}

/// A floor, and 10 m further one that is 3 m up.
fn terrace() -> [NavSource; 2] {
    [
        slab(Vec3::ZERO, vec3(12.0, 1.0, 12.0)),
        slab(vec3(12.0, 3.0, 0.0), vec3(12.0, 4.0, 12.0)),
    ]
}

/// What one agent did, tick by tick.
#[derive(Default)]
struct Seen {
    at: Vec<Vec3>,
    status: Vec<NavAgentStatus>,
    kinds: Vec<NavLinkKind>,
    links: Vec<Option<Entity>>,
}

/// Runs one agent from `from` to `to` for `ticks` of 60 Hz.
fn walk(sources: &[NavSource], links: &[NavLink], from: Vec3, agent: NavAgent, ticks: u64) -> Seen {
    let watch = |ctx: &mut Ctx| {
        let mut agents = ctx.world.query::<(&Transform, &NavAgent)>();
        let (t, a) = agents.iter().next().map(|(t, a)| (*t, a.clone())).unwrap();
        let seen = ctx.world.resource_mut::<Seen>();
        seen.at.push(t.position);
        seen.status.push(a.status());
        assert_eq!(a.crossing().is_some(), a.status() == NavAgentStatus::Crossing);
        if let Some(crossing) = a.crossing()
            && seen.status.iter().rev().nth(1) != Some(&NavAgentStatus::Crossing)
        {
            seen.kinds.push(crossing.kind);
            seen.links.push(crossing.link);
        }
    };
    let mut world = Game::new("links", 1, 1)
        .fixed_hz(60)
        .sim_system(watch)
        .run_headless_with(ticks, |ctx| {
            let nav = NavMesh::bake(sources, NavBakeSettings::default()).unwrap();
            ctx.world.insert_resource(nav);
            ctx.world.insert_resource(Seen::default());
            for &link in links {
                ctx.world.spawn((link,));
            }
            ctx.world.spawn((Transform::at(from), agent));
        });
    std::mem::take(world.resource_mut::<Seen>())
}

fn sent(to: Vec3, avoidance: bool) -> NavAgent {
    NavAgent {
        destination: Some(to),
        avoidance,
        ..Default::default()
    }
}

fn no_leaps(seen: &Seen, most: f32) {
    for (i, step) in seen.at.windows(2).enumerate() {
        let far = step[0].distance(step[1]);
        assert!(far < most, "{far} m in tick {i}, at {}", step[0]);
    }
}

#[test]
fn an_agent_takes_the_longer_road_when_it_is_cheaper() {
    // A 24 m field of mud, and a road around one side of it.
    let field = [
        slab(Vec3::ZERO, vec3(24.0, 1.0, 24.0)),
        zone(Vec3::ZERO, vec3(24.0, 2.0, 24.0), MUD),
        zone(vec3(-9.0, 0.0, 6.0), vec3(3.0, 2.0, 12.0), ROAD),
        zone(vec3(9.0, 0.0, 6.0), vec3(3.0, 2.0, 12.0), ROAD),
        zone(vec3(0.0, 0.0, 10.0), vec3(21.0, 2.0, 3.0), ROAD),
    ];
    for carving in [false, true] {
        let settings = NavBakeSettings::default().with_carving(carving);
        let mut nav = NavMesh::bake(&field, settings).unwrap();
        let (a, b) = (vec3(-9.0, 0.0, 1.0), vec3(9.0, 0.0, 1.0));
        let straight = nav.find_path(a, b).unwrap();
        assert!(length(&straight) < 18.5, "all ground costs the same: {straight:?}");
        nav.set_area_cost(MUD, 4.0);
        let road = nav.find_path(a, b).unwrap();
        assert!(length(&road) > 28.0, "carving {carving}: {road:?}");
        // Cheap roads are as good as dear mud.
        nav.set_area_cost(MUD, 1.0);
        nav.set_area_cost(ROAD, 0.25);
        assert_eq!(nav.find_path(a, b).unwrap(), road);
        // A pig likes mud; and one agent's rules are its own.
        let pig = NavRules::default().with_cost(MUD, 0.1);
        assert!(length(&nav.find_path_for(a, b, &pig).unwrap()) < 18.5);
        assert_eq!(nav.find_path(a, b).unwrap(), road);
        // Whoever never goes into mud keeps to the road, and out of the middle.
        let cat = NavRules::default().never(MUD);
        assert!(length(&nav.find_path_for(a, b, &cat).unwrap()) > 28.0);
        assert!(nav.find_path_for(a, Vec3::ZERO, &cat).is_err());
        // The kinds are in the file, what they cost isn't.
        let mut loaded = NavMesh::from_bytes(&nav.to_bytes()).unwrap();
        assert_eq!(loaded.area_cost(ROAD), 1.0);
        loaded.set_area_cost(ROAD, 0.25);
        assert_eq!(loaded.find_path(a, b).unwrap(), road);
    }
}

#[test]
fn agents_with_their_own_rules_walk_by_them() {
    let field = [
        slab(Vec3::ZERO, vec3(20.0, 1.0, 20.0)),
        zone(Vec3::ZERO, vec3(4.0, 2.0, 14.0), MUD),
    ];
    let through = |seen: &Seen| seen.at.iter().any(|p| p.x.abs() < 1.5 && p.z.abs() < 6.5);
    for avoidance in [false, true] {
        let (from, to) = (vec3(-7.0, 0.0, 0.0), vec3(7.0, 0.0, 0.0));
        let duck = walk(&field, &[], from, sent(to, avoidance), 700);
        assert!(through(&duck));
        let cat = NavAgent {
            rules: NavRules::default().never(MUD),
            ..sent(to, avoidance)
        };
        let cat = walk(&field, &[], from, cat, 700);
        assert!(!through(&cat), "avoidance {avoidance}");
        assert_eq!(cat.status.last(), Some(&NavAgentStatus::Arrived));
    }
}

#[test]
fn a_ladder_is_climbed_up_and_down() {
    // The wall is at x = 6. Both ends are drawn right at it.
    let ladder = NavLink::ladder(vec3(6.0, 0.0, 0.0), vec3(6.0, 3.0, 0.0));
    let (below, above) = (vec3(-3.0, 0.0, 0.0), vec3(10.0, 3.0, 0.0));
    for avoidance in [false, true] {
        for (from, to) in [(below, above), (above, below)] {
            let up = to.y > from.y;
            let seen = walk(&terrace(), &[ladder], from, sent(to, avoidance), 1000);
            let what = format!("avoidance {avoidance}, up {up}");
            assert_eq!(seen.status.last(), Some(&NavAgentStatus::Arrived), "{what}");
            assert!(seen.at.last().unwrap().distance(to) < 0.4, "{what}");
            assert_eq!(seen.kinds, [NavLinkKind::Ladder], "{what}");
            assert!(seen.links[0].is_some());
            // At half the speed: 3 m at 1.5 m/s and a little across.
            let on_it = seen.status.iter().filter(|s| **s == NavAgentStatus::Crossing).count();
            assert!((110..260).contains(&on_it), "{what}: {on_it} ticks");
            no_leaps(&seen, 0.08);
        }
    }
}

#[test]
fn a_jump_is_taken_when_it_is_shorter() {
    // Two floors with a 2 m gap, joined by a bridge at the far end.
    let gap = [
        slab(vec3(-6.0, 0.0, 0.0), vec3(10.0, 1.0, 24.0)),
        slab(vec3(6.0, 0.0, 0.0), vec3(10.0, 1.0, 24.0)),
        slab(vec3(0.0, 0.0, 10.0), vec3(4.0, 1.0, 3.0)),
    ];
    let jump = NavLink::jump(vec3(-1.2, 0.0, -8.0), vec3(1.2, 0.0, -8.0));
    let (from, to) = (vec3(-5.0, 0.0, -8.0), vec3(5.0, 0.0, -8.0));
    for avoidance in [false, true] {
        let around = walk(&gap, &[], from, sent(to, avoidance), 1000);
        assert!(around.at.iter().any(|p| p.z > 7.0));
        let over = walk(&gap, &[jump], from, sent(to, avoidance), 400);
        assert_eq!(over.kinds, [NavLinkKind::Jump], "avoidance {avoidance}");
        assert!(over.at.iter().all(|p| p.z < -6.0));
        assert!(over.at.iter().any(|p| p.y > 0.4), "in an arc");
        assert_eq!(over.status.last(), Some(&NavAgentStatus::Arrived));
        no_leaps(&over, 0.2);
        // Not the other way, not for one that only walks, and not when it is
        // closed or dearer than the way around.
        let back = walk(&gap, &[jump], to, sent(from, avoidance), 100);
        assert!(back.kinds.is_empty() && back.at.last().unwrap().z > -7.0);
        let tank = NavAgent {
            rules: NavRules::default().without_links(),
            ..sent(to, avoidance)
        };
        assert!(walk(&gap, &[jump], from, tank, 400).kinds.is_empty());
        let closed = NavLink { open: false, ..jump };
        assert!(walk(&gap, &[closed], from, sent(to, avoidance), 400).kinds.is_empty());
    }
    let mut nav = NavMesh::bake(&gap, NavBakeSettings::default()).unwrap();
    nav.set_links(&[jump.with_area(ROAD)]);
    assert!(length(&nav.find_path(from, to).unwrap()) < 11.0);
    nav.set_area_cost(ROAD, 30.0);
    assert!(length(&nav.find_path(from, to).unwrap()) > 30.0);
}

#[test]
fn a_drop_falls_and_a_teleport_is_at_once() {
    let (above, below) = (vec3(10.0, 3.0, 0.0), vec3(-3.0, 0.0, 0.0));
    for avoidance in [false, true] {
        let drop = NavLink::drop(vec3(6.0, 3.0, 0.0), vec3(5.0, 0.0, 0.0));
        let seen = walk(&terrace(), &[drop], above, sent(below, avoidance), 600);
        assert_eq!(seen.kinds, [NavLinkKind::Drop]);
        assert_eq!(seen.status.last(), Some(&NavAgentStatus::Arrived));
        let falls = seen.status.iter().filter(|s| **s == NavAgentStatus::Crossing).count();
        assert!((35..70).contains(&falls), "3 m take 0.8 s: {falls} ticks");
        let seen = walk(&terrace(), &[drop], below, sent(above, avoidance), 400);
        assert_eq!(seen.status.last(), Some(&NavAgentStatus::AsNearAsPossible), "not up");

        let gate = NavLink::teleport(vec3(-4.0, 0.0, 4.0), vec3(16.0, 3.0, 4.0));
        let seen = walk(&terrace(), &[gate], below, sent(above, avoidance), 700);
        assert_eq!(seen.kinds, [NavLinkKind::Teleport]);
        assert_eq!(seen.status.last(), Some(&NavAgentStatus::Arrived));
        assert!(seen.at.windows(2).any(|p| p[0].distance(p[1]) > 15.0));
    }
}

#[test]
fn an_agent_waits_at_a_door_until_the_game_lets_it_through() {
    struct Knocks(Option<Entity>, u32);
    let rooms = [
        slab(vec3(-6.0, 0.0, 0.0), vec3(10.0, 1.0, 8.0)),
        slab(vec3(6.0, 0.0, 0.0), vec3(10.0, 1.0, 8.0)),
    ];
    for avoidance in [false, true] {
        let door = NavLink::door(vec3(-1.0, 0.0, 0.0), vec3(1.0, 0.0, 0.0));
        let mut world = Game::new("door", 1, 1)
            .fixed_hz(60)
            .sim_system(|ctx: &mut Ctx| {
                let mut knocks = 0;
                let mut link = None;
                ctx.world.query::<(&Transform, &mut NavAgent)>().for_each(|(t, a)| {
                    let Some(crossing) = a.crossing() else { return };
                    assert!(crossing.kind == NavLinkKind::Door && t.position.x < -0.9);
                    (link, knocks) = (crossing.link, 1);
                    // Loading and saving doesn't lose the way.
                    let saved = serde_json::to_string(&*a).unwrap();
                    *a = serde_json::from_str(&saved).unwrap();
                });
                let k = ctx.world.resource_mut::<Knocks>();
                (k.0, k.1) = (k.0.or(link), k.1 + knocks);
                if k.1 == 60 {
                    ctx.world.query::<&mut NavAgent>().for_each(NavAgent::finish_crossing);
                }
            })
            .run_headless_with(700, |ctx| {
                let nav = NavMesh::bake(&rooms, NavBakeSettings::default()).unwrap();
                ctx.world.insert_resource(nav);
                ctx.world.insert_resource(Knocks(None, 0));
                let door = ctx.world.spawn((door,));
                assert!(ctx.world.is_alive(door));
                let to = sent(vec3(6.0, 0.0, 0.0), avoidance);
                ctx.world.spawn((Transform::at(vec3(-6.0, 0.0, 0.0)), to));
            });
        assert_eq!(world.resource::<Knocks>().1, 60, "it waited");
        let door = world.resource::<Knocks>().0.expect("the door's entity");
        assert!(world.get::<NavLink>(door).is_some());
        let mut agents = world.query::<(&Transform, &NavAgent)>();
        let (t, a) = agents.iter().next().unwrap();
        assert!(
            t.position.x > 5.6 && a.status() == NavAgentStatus::Arrived,
            "{}",
            t.position
        );
    }
}

#[test]
fn agents_turn_to_a_link_that_opens_and_away_from_one_that_closes() {
    let ladder = NavLink::ladder(vec3(6.0, 0.0, 0.0), vec3(6.0, 3.0, 0.0));
    for avoidance in [false, true] {
        let mut world = Game::new("bridge", 1, 1)
            .fixed_hz(60)
            .sim_system(|ctx: &mut Ctx| {
                let tick = ctx.time.sim_tick();
                let open = |ctx: &mut Ctx, open| ctx.world.query::<&mut NavLink>().for_each(|l| l.open = open);
                let status = |ctx: &mut Ctx| {
                    let mut agents = ctx.world.query::<&NavAgent>();
                    agents.iter().next().unwrap().status()
                };
                match tick {
                    300 => {
                        assert_eq!(status(ctx), NavAgentStatus::AsNearAsPossible);
                        open(ctx, true);
                    }
                    305 => {
                        assert_ne!(status(ctx), NavAgentStatus::AsNearAsPossible);
                        open(ctx, false);
                    }
                    400 => {
                        assert_eq!(status(ctx), NavAgentStatus::AsNearAsPossible);
                        open(ctx, true);
                    }
                    _ => {}
                }
            })
            .run_headless_with(1000, |ctx| {
                let nav = NavMesh::bake(&terrace(), NavBakeSettings::default()).unwrap();
                ctx.world.insert_resource(nav);
                ctx.world.spawn((NavLink { open: false, ..ladder },));
                let agent = sent(vec3(10.0, 3.0, 3.0), avoidance);
                ctx.world.spawn((Transform::at(vec3(0.0, 0.0, 3.0)), agent));
            });
        let up = world.query::<&Transform>().iter().next().unwrap().position;
        assert!(up.distance(vec3(10.0, 3.0, 3.0)) < 0.4, "avoidance {avoidance}: {up}");
    }
}
