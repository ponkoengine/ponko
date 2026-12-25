//! Doors, ladders and other links in the 2D navigation grid
//! (`d2::NavLink`), taken by `d2::NavAgent`s and flow fields.

use std::sync::{Arc, Mutex};

use ponko::d2::{NavAgent, NavLink, Transform};
use ponko::flow::{FlowField, FlowStatus, Formation, NavGrid};
use ponko::prelude::*;

const CELL: f32 = 16.0;

/// Four rooms of 10 x 10 cells next to each other, with walls between them.
/// The middle of room `i` is at (88 + 176 i, 80).
fn rooms() -> NavGrid {
    let mut nav = NavGrid::new(43, 10, CELL);
    for x in [10, 21, 32] {
        for y in 0..10 {
            nav.set_cost(x, y, NavGrid::WALL);
        }
    }
    nav
}

fn at(room: usize, x: f32, y: f32) -> Vec2 {
    vec2(176.0 * room as f32 + x, y)
}

/// What one agent did.
#[derive(Clone, Default)]
struct Seen {
    places: Vec<Vec2>,
    status: Option<FlowStatus>,
    progress: Vec<f32>,
}

/// One agent from the first room to `to`, and what it does in `ticks`.
/// `each` runs before every tick.
fn walk(links: Vec<NavLink>, to: Vec2, ticks: u64, each: impl Fn(&mut Ctx, u64) + Send + Sync + 'static) -> Seen {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let out = seen.clone();
    Game::new("rooms", 1, 1)
        .setup(move |ctx| {
            ctx.world.insert_resource(rooms());
            for link in &links {
                ctx.world.spawn((*link,));
            }
            let agent = NavAgent {
                destination: Some(to),
                ..Default::default()
            };
            ctx.world.spawn((Transform::at(at(0, 80.0, 80.0)), agent));
        })
        .sim_system(move |ctx: &mut Ctx| {
            each(ctx, ctx.time.sim_tick());
            let mut seen = out.lock().unwrap();
            for (t, a) in ctx.world.query::<(&Transform, &NavAgent)>().iter() {
                seen.places.push(t.position);
                seen.status = a.status();
                seen.progress.extend(a.crossing().map(|c| c.progress));
            }
        })
        .run_headless(ticks);
    let seen = seen.lock().unwrap();
    seen.clone()
}

/// The rooms it was in, one after the other.
fn rooms_of(seen: &Seen) -> Vec<usize> {
    let mut all: Vec<usize> = seen.places.iter().map(|p| (p.x / 176.0) as usize).collect();
    all.dedup();
    all
}

#[test]
fn an_agent_goes_through_two_doors_in_a_row() {
    let doors = vec![
        NavLink::door(at(0, 24.0, 24.0), at(2, 24.0, 24.0)),
        NavLink::door(at(2, 120.0, 120.0), at(1, 120.0, 24.0)),
    ];
    let to = at(1, 30.0, 140.0);
    let seen = walk(doors, to, 900, |_, _| {});
    assert_eq!(seen.status, Some(FlowStatus::Arrived));
    assert_eq!(rooms_of(&seen), [0, 2, 1]);
    assert_eq!(*seen.places.last().unwrap(), to);
}

#[test]
fn it_takes_the_shorter_way() {
    let to = at(1, 80.0, 80.0);
    let near = NavLink::door(at(0, 80.0, 24.0), at(1, 80.0, 24.0));
    let far = NavLink::door(at(0, 8.0, 152.0), at(1, 152.0, 152.0));
    let first_end = |links: Vec<NavLink>| {
        let seen = walk(links, to, 400, |_, _| {});
        assert_eq!(seen.status, Some(FlowStatus::Arrived));
        let i = seen.places.iter().position(|p| p.x > 176.0).unwrap();
        seen.places[i]
    };
    assert_eq!(first_end(vec![far, near]), near.to);
    // One that counts as a long way isn't.
    let slow = NavLink {
        length: Some(5000.0),
        ..near
    };
    assert_eq!(first_end(vec![slow, far]), far.to);
}

#[test]
fn a_closed_door_sends_it_another_way_or_leaves_it_near() {
    let to = at(1, 80.0, 80.0);
    let near = NavLink::door(at(0, 80.0, 24.0), at(1, 80.0, 24.0));
    let far = NavLink::door(at(0, 8.0, 152.0), at(1, 152.0, 152.0));
    // Closed when it is on its way there.
    let close = |ctx: &mut Ctx, tick: u64| {
        if tick == 10 {
            ctx.world
                .query::<&mut NavLink>()
                .for_each(|l| l.open &= l.from.y > 100.0);
        }
    };
    let seen = walk(vec![near, far], to, 600, close);
    assert_eq!(seen.status, Some(FlowStatus::Arrived));
    assert!(seen.places.contains(&far.to));
    let seen = walk(vec![near], to, 600, close);
    assert_eq!(seen.status, Some(FlowStatus::AsNearAsPossible));
    assert_eq!(rooms_of(&seen), [0]);
    // Opened again.
    let seen = walk(vec![near], to, 900, |ctx, tick| {
        let open = !(10..500).contains(&tick);
        ctx.world.query::<&mut NavLink>().for_each(|l| l.open = open);
    });
    assert_eq!(seen.status, Some(FlowStatus::Arrived));
}

#[test]
fn one_way_links_lead_back_nowhere() {
    let to = at(1, 80.0, 80.0);
    let link = NavLink::door(at(0, 80.0, 24.0), at(1, 80.0, 24.0)).one_way();
    assert_eq!(walk(vec![link], to, 400, |_, _| {}).status, Some(FlowStatus::Arrived));
    let back = NavLink {
        from: link.to,
        to: link.from,
        ..link
    };
    let seen = walk(vec![back], to, 400, |_, _| {});
    assert_eq!(seen.status, Some(FlowStatus::AsNearAsPossible));
}

#[test]
fn a_ladder_takes_its_time_and_a_door_can_wait_for_the_game() {
    let to = at(1, 80.0, 80.0);
    let ladder = NavLink::over(at(0, 152.0, 80.0), at(1, 24.0, 80.0)).in_seconds(1.0);
    let seen = walk(vec![ladder], to, 400, |_, _| {});
    assert_eq!(seen.status, Some(FlowStatus::Arrived));
    assert!((55..=60).contains(&seen.progress.len()), "{}", seen.progress.len());
    assert!(seen.progress.is_sorted());
    let gate = NavLink {
        by_game: true,
        ..NavLink::door(at(0, 80.0, 24.0), at(1, 80.0, 24.0))
    };
    let seen = walk(vec![gate], to, 400, |_, _| {});
    assert_eq!((seen.status, rooms_of(&seen)), (Some(FlowStatus::Moving), vec![0]));
    let seen = walk(vec![gate], to, 600, |ctx, tick| {
        if tick > 200 {
            ctx.world.query::<&mut NavAgent>().for_each(NavAgent::finish_crossing);
        }
    });
    assert_eq!(seen.status, Some(FlowStatus::Arrived));
}

#[test]
fn one_that_is_put_elsewhere_isnt_on_the_ladder_any_more() {
    let ladder = NavLink::over(at(0, 80.0, 80.0), at(1, 80.0, 80.0)).in_seconds(2.0);
    let seen = walk(vec![ladder], at(3, 80.0, 80.0), 200, |ctx, tick| {
        if tick == 60 {
            let put = at(3, 40.0, 80.0);
            ctx.world
                .query::<(&mut Transform, &NavAgent)>()
                .for_each(|(t, _)| t.position = put);
        }
    });
    assert_eq!(seen.status, Some(FlowStatus::Arrived));
    assert_eq!(seen.places.last(), Some(&at(3, 80.0, 80.0)));
}

#[test]
fn a_door_moves_with_its_house_and_may_be_on_its_wall() {
    let seen = Arc::new(Mutex::new(None));
    let out = seen.clone();
    Game::new("house", 1, 1)
        .setup(|ctx| {
            ctx.world.insert_resource(rooms());
            // The start is on the wall between the first two rooms.
            let door = NavLink::door(vec2(68.0, 0.0), vec2(80.0, 24.0));
            ctx.world.spawn((Transform::at(vec2(100.0, 80.0)), door));
            let agent = NavAgent {
                destination: Some(at(1, 80.0, 80.0)),
                ..Default::default()
            };
            ctx.world.spawn((Transform::at(at(0, 80.0, 80.0)), agent));
        })
        .sim_system(move |ctx: &mut Ctx| {
            *out.lock().unwrap() = ctx.world.query::<&NavAgent>().iter().next().unwrap().status();
        })
        .run_headless(400);
    assert_eq!(*seen.lock().unwrap(), Some(FlowStatus::Arrived));
}

#[test]
fn a_group_is_sent_through_a_door() {
    let done = Arc::new(Mutex::new((0, false)));
    let out = done.clone();
    Game::new("group", 1, 1)
        .setup(|ctx| {
            ctx.world.insert_resource(rooms());
            ctx.world.spawn((NavLink::door(at(0, 80.0, 24.0), at(3, 80.0, 24.0)),));
            for i in 0..6 {
                let place = at(0, 20.0 + 20.0 * i as f32, 100.0);
                ctx.world.spawn((Transform::at(place), NavAgent::default()));
            }
        })
        .sim_system({
            let mut order = None;
            move |ctx: &mut Ctx| {
                let units: Vec<Entity> = ctx
                    .world
                    .query::<(Entity, &NavAgent)>()
                    .iter()
                    .map(|(e, _)| e)
                    .collect();
                let order = *order.get_or_insert_with(|| {
                    let order = ctx.order_move_2d(&units, at(3, 80.0, 100.0), Formation::Loose).unwrap();
                    order.id
                });
                let mut there = 0;
                ctx.world
                    .query::<(&Transform, &NavAgent)>()
                    .for_each(|(t, _)| there += usize::from(t.position.x > at(3, 0.0, 0.0).x));
                *out.lock().unwrap() = (there, ctx.order_done(order));
            }
        })
        .run_headless(900);
    assert_eq!(*done.lock().unwrap(), (6, true));
}

#[test]
fn a_flow_field_says_where_the_link_leads() {
    let nav = Arc::new(Mutex::new(None));
    let out = nav.clone();
    Game::new("field", 1, 1)
        .setup(|ctx| {
            ctx.world.insert_resource(rooms());
            ctx.world.spawn((NavLink::door(at(0, 24.0, 24.0), at(1, 24.0, 24.0)),));
        })
        .sim_system(move |ctx: &mut Ctx| *out.lock().unwrap() = Some(ctx.world.resource::<NavGrid>().clone()))
        .run_headless(3);
    let nav = nav.lock().unwrap().take().unwrap();
    let mut ways = FlowField::new();
    ways.compute_exact(&nav, &[at(1, 100.0, 24.0)]);
    assert_eq!(ways.link_at(at(0, 24.0, 24.0)), Some(at(1, 24.0, 24.0)));
    assert_eq!(ways.link_at(at(0, 80.0, 24.0)), None);
    assert!(ways.distance_at(at(0, 80.0, 24.0)).is_some());
    assert_eq!(ways.distance_at(at(2, 80.0, 24.0)), None);
}
