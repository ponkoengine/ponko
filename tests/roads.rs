//! Road networks: drawing, crossings, the ground, ways, undo and saves.
#![cfg(feature = "3d")]

use ponko::prelude::*;
use ponko::roads::*;

fn flat(_: Vec2) -> f32 {
    0.0
}

fn at(x: f32, z: f32) -> Vec3 {
    vec3(x, 0.15, z)
}

/// Draws a road as a tool does: both ends snap.
fn draw(roads: &mut RoadNetwork, from: Vec3, to: Vec3, options: impl Into<RoadOptions>) -> RoadChange {
    let (from, to) = (roads.snap(from, 8.0), roads.snap(to, 8.0));
    let plan = roads.plan(&flat, from, to, options);
    assert_eq!(plan.problem, None, "{from:?} to {to:?}");
    roads.build(&plan).expect("the plan has no problem")
}

/// Whether some triangle of the surface lies over a place, facing up.
fn covered(mesh: &ponko::render::MeshData, p: Vec2) -> bool {
    mesh.indices.as_chunks::<3>().0.iter().any(|t| {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| {
            let p = mesh.positions[i as usize];
            vec2(p.x, p.z)
        });
        // Counter-clockwise from above is clockwise in x and z.
        let side = |a: Vec2, b: Vec2| (b - a).perp_dot(p - a) <= 1e-3;
        side(a, b) && side(b, c) && side(c, a)
    })
}

#[test]
fn a_plan_says_how_long_it_is_and_what_it_costs() {
    let mut roads = RoadNetwork::new(RoadKind::country());
    let plan = roads.plan(&flat, at(0.0, 0.0), at(100.0, 0.0), RoadOptions::default());
    assert!((plan.length - 100.0).abs() < 0.1);
    assert_eq!(plan.bridge_length, 0.0);
    let price = 100.0 * RoadKind::country().cost;
    assert!((plan.cost as f32 - price).abs() < price * 0.05, "{}", plan.cost);
    assert!(roads.build(&plan).is_some());
    assert_eq!((roads.pieces().len(), roads.joints().len()), (1, 2));
    // Planned for the roads as they were.
    assert!(roads.build(&plan).is_none());
}

#[test]
fn a_plan_says_what_does_not_fit() {
    let mut roads = RoadNetwork::new(RoadKind::country());
    draw(&mut roads, at(0.0, 0.0), at(200.0, 0.0), Bend::Straight);
    let first = roads.pieces().next().expect("one piece").0;
    let problem = |plan: RoadPlan| plan.problem.expect("it doesn't fit");
    let straight = Bend::Straight;

    let p = problem(roads.plan(&flat, at(0.0, 50.0), at(3.0, 50.0), straight));
    assert!(matches!(p, RoadProblem::TooShort(_)), "{p}");
    let hill = |p: Vec2| p.y.max(0.0) * 0.5;
    let p = problem(roads.plan(&hill, vec3(0.0, 25.0, 50.0), vec3(0.0, 75.0, 150.0), straight));
    assert!(matches!(p, RoadProblem::TooSteep(_)), "{p}");
    let around = Bend::Around(at(60.0, 60.0));
    let p = problem(roads.plan(&flat, at(50.0, 100.0), at(50.0, 110.0), around));
    assert!(matches!(p, RoadProblem::TooTight(_)), "{p}");
    let joint = roads.snap(at(0.0, 0.0), 8.0);
    let p = problem(roads.plan(&flat, joint, at(100.0, 25.0), straight));
    assert!(matches!(p, RoadProblem::TooSharp(_)), "{p}");
    let ridge = |p: Vec2| (40.0 - (p.x - 100.0).abs()).max(0.0);
    let p = problem(roads.plan(&ridge, at(0.0, 80.0), at(200.0, 80.0), straight));
    assert!(matches!(p, RoadProblem::TooDeep(_)), "{p}");
    let p = problem(roads.plan(&flat, at(20.0, 5.0), at(180.0, 5.0), straight));
    assert!(matches!(p, RoadProblem::TooClose(_)), "{p}");
    let gone = RoadSnap::On(first, 100.0);
    roads.remove(first).expect("there");
    let p = problem(roads.plan(&flat, gone, at(100.0, 80.0), straight));
    assert_eq!(p, RoadProblem::Gone);

    struct House;
    impl RoadGround for House {
        fn height(&self, _: Vec2) -> f32 {
            0.0
        }
        fn blocked(&self, at: Vec2, radius: f32) -> bool {
            at.distance(vec2(50.0, 0.0)) < radius + 5.0
        }
    }
    let p = problem(roads.plan(&House, at(0.0, 0.0), at(100.0, 0.0), straight));
    assert!(
        matches!(p, RoadProblem::Blocked(place) if place.x > 30.0 && place.x < 60.0),
        "{p}"
    );
}

#[test]
fn a_road_across_another_meets_it_and_one_high_above_does_not() {
    let mut roads = RoadNetwork::new(RoadKind::country());
    draw(&mut roads, at(-100.0, 0.0), at(100.0, 0.0), Bend::Straight);
    let mut other = roads.clone();
    draw(&mut roads, at(0.0, -100.0), at(0.0, 100.0), Bend::Straight);
    assert_eq!((roads.pieces().len(), roads.joints().len()), (4, 5));

    let over = RoadOptions::from(Bend::Straight).with_over(true);
    draw(&mut other, at(0.0, -150.0), at(0.0, 150.0), over);
    assert_eq!((other.pieces().len(), other.joints().len()), (2, 4));
    let (_, bridge) = other.pieces().last().expect("two");
    assert!(bridge.is_bridge(150.0) && !bridge.is_bridge(10.0));
    assert!(bridge.at(150.0).position.y > 5.0);
}

#[test]
fn where_two_to_five_roads_meet_the_surface_is_closed() {
    // Angles in degrees; each pair is far enough apart to be allowed.
    for ways in [
        vec![0.0, 180.0],
        vec![0.0, 90.0],
        vec![0.0, 140.0],
        vec![0.0, 90.0, 180.0],
        vec![0.0, 35.0, 200.0],
        vec![0.0, 90.0, 180.0, 270.0],
        vec![10.0, 45.0, 120.0, 230.0],
        vec![0.0, 72.0, 144.0, 216.0, 288.0],
        vec![0.0, 40.0, 80.0, 120.0, 160.0f32],
    ] {
        let mut roads = RoadNetwork::new(RoadKind::country())
            .with_kind(RoadKind::street())
            .with_kind(RoadKind::avenue());
        for (i, way) in ways.iter().enumerate() {
            let (sin, cos) = way.to_radians().sin_cos();
            draw(
                &mut roads,
                at(0.0, 0.0),
                at(cos * 80.0, sin * 80.0),
                RoadOptions::kind(i % 3).with_bend(Bend::Straight),
            );
        }
        assert_eq!(roads.joints().len(), ways.len() + 1, "{ways:?}");
        let mesh = roads.surface(Vec2::ZERO, 10.0);
        // Each road goes over into the joint without a gap.
        for (id, piece) in roads.pieces() {
            let half = roads.kind_of(piece).width / 2.0 - 0.1;
            let lane = RoadLaneId {
                piece: id,
                forward: true,
                number: 0,
            };
            let begins = roads.lane_range(lane).expect("there")[0];
            for step in 0..40 {
                let spot = piece.at(begins + (step - 1) as f32 * 0.03);
                for side in [-half, -half / 2.0, 0.0, half / 2.0, half] {
                    let p = spot.beside(side).position;
                    assert!(covered(&mesh, vec2(p.x, p.z)), "a hole at {p} where {ways:?} meet");
                }
            }
        }
        // And there is road under every way over it.
        let ends: Vec<Vec3> = roads.joints().map(|j| j.1.position()).collect();
        for (from, to) in ends.iter().flat_map(|a| ends.iter().map(move |b| (*a, *b))) {
            if from == to || from.length() < 5.0 || to.length() < 5.0 {
                continue;
            }
            let way = roads.way(from, to).expect("all are joined");
            for step in 0..80 {
                let spot = roads.on(&way, 55.0 + step as f32 * 0.5).expect("on the way");
                let p = spot.spot.position;
                assert!(
                    covered(&mesh, vec2(p.x, p.z)),
                    "off the road at {p} where {ways:?} meet"
                );
            }
        }
    }
}

#[test]
fn undo_brings_the_same_roads_back() {
    let mut roads = RoadNetwork::new(RoadKind::country());
    draw(&mut roads, at(-100.0, 0.0), at(100.0, 0.0), Bend::Straight);
    let before = roads.clone();
    let change = draw(&mut roads, at(0.0, -100.0), at(0.0, 100.0), Bend::Straight);
    let after = roads.clone();
    assert!(change.areas().next().is_some());
    let redo = change.undo(&mut roads).expect("nothing else happened");
    assert_eq!(roads, before);
    assert_eq!(roads.fingerprint(), before.fingerprint());
    redo.undo(&mut roads).expect("nothing else happened");
    assert_eq!(roads, after);
    assert_eq!(roads.fingerprint(), after.fingerprint());
}

#[test]
fn the_ground_follows_and_is_its_own_again() {
    let hill = |p: Vec2| (p.x * 0.03).sin() * 6.0;
    let mut roads = RoadNetwork::new(RoadKind::country());
    let ground = |r: &RoadNetwork, p: Vec2| r.shape(p, hill(p));
    let spots: Vec<Vec2> = (0..60).map(|i| vec2(i as f32 * 5.0 - 150.0, 3.0)).collect();
    let earth = RoadEarth::default();
    assert!(earth.follow(&roads).is_empty());
    let (a, b) = (vec3(-150.0, 6.0, 0.0), vec3(150.0, -6.0, 0.0));
    let plan = roads.plan(&hill, a, b, Bend::Straight);
    let change = roads.build(&plan).expect("fits");
    let (_, piece) = roads.pieces().next().expect("one");
    for p in &spots {
        let (_, along, far) = roads.nearest(*p, 5.0).expect("on it");
        assert!(far < 3.1);
        let road = piece.at(along);
        if !piece.is_bridge(along) {
            let under = road.position.y - ground(&roads, *p);
            assert!((0.05..0.3).contains(&under), "{under} at {p}");
        }
    }
    // Far beside it nothing has changed.
    assert_eq!(ground(&roads, vec2(0.0, 60.0)), hill(vec2(0.0, 60.0)));
    let areas = earth.follow(&roads);
    assert_eq!(areas.len(), 1);
    assert!(areas[0].max.y < 60.0 && areas[0].min.y > -60.0);
    change.undo(&mut roads).expect("nothing else happened");
    assert_eq!(earth.follow(&roads).len(), 1);
    for p in spots {
        assert_eq!(ground(&roads, p), hill(p));
    }
}

/// A road that runs down to a river and over it: at the bridge's ends the
/// bank under the road must not come through the deck, which goes on down.
#[test]
fn no_ground_comes_through_a_bridge() {
    struct Valley(f32);
    impl RoadGround for Valley {
        fn height(&self, at: Vec2) -> f32 {
            let bed = 1.0 - ((at.x.abs() - 14.0) / 30.0).clamp(0.0, 1.0);
            let bank = 3.0 + at.x.abs() * self.0;
            bank + (-5.0 - bank) * bed
        }
        fn water(&self, _: Vec2) -> Option<f32> {
            Some(0.0)
        }
    }
    for slope in [0.0, 0.03, 0.06] {
        let valley = Valley(slope);
        let mut roads = RoadNetwork::new(RoadKind::country());
        let shore = |x: f32| vec3(x, valley.height(vec2(x, 0.0)) + 0.15, 0.0);
        let plan = roads.plan(&valley, shore(-160.0), shore(160.0), Bend::Straight);
        assert_eq!(plan.problem, None);
        assert!(plan.bridge_length > 10.0, "{}", plan.bridge_length);
        roads.build(&plan).expect("the plan has no problem");
        let (_, piece) = roads.pieces().next().expect("one road");
        for step in 0..piece.length() as usize * 2 {
            let deck = piece.at(step as f32 * 0.5);
            for side in [-3.0, 0.0, 3.0] {
                let place = deck.beside(side).position;
                let ground = roads.shape(vec2(place.x, place.z), valley.height(vec2(place.x, place.z)));
                assert!(
                    ground <= place.y + 1e-3,
                    "{ground} over {place} with a slope of {slope}"
                );
            }
        }
    }
}

/// A block of streets with a dead end.
fn town() -> RoadNetwork {
    let mut roads = RoadNetwork::new(RoadKind::street());
    for i in 0..4 {
        let x = i as f32 * 80.0;
        draw(&mut roads, at(x, 0.0), at(x, 240.0), Bend::Straight);
    }
    for i in 0..4 {
        let z = i as f32 * 80.0;
        draw(&mut roads, at(0.0, z), at(240.0, z), Bend::Straight);
    }
    roads
}

#[test]
fn a_vehicle_finds_its_way_and_keeps_to_its_side() {
    let roads = town();
    assert_eq!((roads.pieces().len(), roads.joints().len()), (24, 16));
    let (from, to) = (roads.snap(at(0.0, 40.0), 8.0), roads.snap(at(240.0, 200.0), 8.0));
    let way = roads.way(from, to).expect("the streets are joined");
    // Three blocks east and two south, less what the corners save.
    assert!((330.0..420.0).contains(&way.length()), "{}", way.length());
    let mut last: Option<Vec3> = None;
    let mut turns = 0;
    let mut turning = false;
    for i in 0..=(way.length() * 2.0) as usize {
        let spot = roads.on(&way, i as f32 / 2.0).expect("the roads are the same");
        let here = spot.spot.position;
        if let Some(last) = last {
            assert!(
                (0.3..0.7).contains(&last.distance(here)),
                "a jump from {last} to {here}"
            );
        }
        last = Some(here);
        turns += usize::from(spot.turn.is_some() && !turning);
        turning = spot.turn.is_some();
        if !turning {
            // On the right of the middle.
            let (id, along, far) = roads.nearest(vec2(here.x, here.z), 5.0).expect("on a street");
            let middle = roads.piece(id).expect("there").at(along).position;
            let ahead = spot.spot.direction;
            let right = vec2(ahead.x, ahead.z).perp();
            assert!((far - 1.75).abs() < 0.05 && right.dot(vec2(here.x - middle.x, here.z - middle.z)) > 0.0);
        }
    }
    assert_eq!(turns, roads.turns(&way, 0.0).count());
    let end = last.expect("many steps");
    assert!(end.distance(at(240.0, 200.0)) < 3.0, "{end}");
}

#[test]
fn a_way_over_a_road_that_is_gone_says_so_and_another_is_found() {
    let mut roads = town();
    let (from, to) = (roads.snap(at(0.0, 40.0), 8.0), roads.snap(at(240.0, 200.0), 8.0));
    let way = roads.way(from, to).expect("joined");
    let far = way.length() / 2.0;
    let there = roads.on(&way, far).expect("the same").lane.piece;
    let here = roads.on(&way, 10.0).expect("the same");
    let change = roads.remove(there).expect("there");
    assert!(!roads.still_goes(&way));
    assert!(roads.on(&way, far).is_none());
    assert!(roads.piece(there).is_none());
    assert!(roads.remove(there).is_none());
    let (position, ahead) = (here.spot.position, here.spot.direction);
    let other = roads.way_from(position, ahead, to).expect("around the block");
    assert!(roads.still_goes(&other));
    let start = roads.on(&other, 0.0).expect("new").spot.position;
    assert!(start.distance(position) < 0.5, "it goes on from where it is");
    // Back again: the old way holds, with the same ids.
    change.undo(&mut roads).expect("nothing else happened");
    assert!(roads.still_goes(&way));
}

#[test]
fn turns_that_cross_say_so() {
    let mut roads = RoadNetwork::new(RoadKind::street());
    draw(&mut roads, at(-100.0, 0.0), at(100.0, 0.0), Bend::Straight);
    draw(&mut roads, at(0.0, -100.0), at(0.0, 100.0), Bend::Straight);
    let turn = |from: (f32, f32), to: (f32, f32)| {
        let snap = |p: (f32, f32)| roads.snap(at(p.0, p.1), 8.0);
        let way = roads.way(snap(from), snap(to)).expect("joined");
        roads.turns(&way, 0.0).next().expect("over the crossing").turn
    };
    let (east, west) = (turn((-50.0, 0.0), (50.0, 0.0)), turn((50.0, 0.0), (-50.0, 0.0)));
    let south = turn((0.0, -50.0), (0.0, 50.0));
    assert!(roads.turns_cross(east, south) && roads.turns_cross(west, south));
    assert!(!roads.turns_cross(east, west));
    // Right turns keep out of the way.
    let right = turn((-50.0, 0.0), (0.0, 50.0));
    assert!(!roads.turns_cross(right, west));
    assert!(roads.turns_cross(right, south), "into the same lane");
}

#[test]
fn trains_change_tracks_only_in_a_switch() {
    let mut roads = RoadNetwork::new(RoadKind::rail());
    draw(&mut roads, at(0.0, 0.0), at(300.0, 0.0), Bend::Straight);
    draw(&mut roads, at(100.0, 0.0), at(300.0, 60.0), Bend::Smooth);
    assert_eq!(roads.pieces().len(), 3);
    let [start, main, side] = [(20.0, 0.0), (290.0, 0.0), (300.0, 60.0)].map(|(x, z)| roads.snap(at(x, z), 8.0));
    assert!(roads.way(start, main).is_some());
    let way = roads.way(start, side).expect("through the switch");
    assert!(way.length() < 300.0);
    // From one branch into the other it would have to turn on the spot.
    let ahead = Vec3::NEG_X;
    assert!(
        roads
            .way_from(at(250.0, 0.0), ahead, side)
            .is_none_or(|w| w.length() > 300.0)
    );
    // A sharp corner is none for a train.
    let joint = roads.snap(at(300.0, 0.0), 8.0);
    let plan = roads.plan(&flat, joint, at(310.0, 80.0), Bend::Straight);
    assert!(plan.problem.is_none(), "a tool may build it");
    roads.build(&plan).expect("no problem");
    assert!(roads.way(start, roads.snap(at(310.0, 80.0), 8.0)).is_none());
}

#[test]
fn walls_and_fences_go_with_the_ground() {
    let hill = |p: Vec2| p.x * 0.6;
    let mut roads = RoadNetwork::new(RoadKind::wall()).with_kind(RoadKind::fence());
    let plan = roads.plan(&hill, vec3(0.0, 0.0, 0.0), vec3(40.0, 24.0, 0.0), Bend::Straight);
    assert_eq!(plan.problem, None);
    assert!(plan.points.iter().all(|p| (p.y - hill(vec2(p.x, p.z))).abs() < 0.01));
    roads.build(&plan).expect("fits");
    assert_eq!(roads.shape(vec2(20.0, 0.0), 12.0), 12.0, "the ground stays");
}

#[test]
fn a_saved_network_is_the_same_one() {
    let roads = town();
    let text = serde_json::to_string(&roads).expect("plain data");
    let back: RoadNetwork = serde_json::from_str(&text).expect("the same shape");
    assert_eq!(back, roads);
    assert_eq!(back.fingerprint(), roads.fingerprint());
    // A file somebody has cut pieces out of still loads.
    let broken: Result<RoadNetwork, _> = serde_json::from_str("{}");
    assert!(broken.is_err() || broken.is_ok_and(|r| r.pieces().len() == 0));
}

#[test]
fn the_view_follows_changes_undo_and_loads() {
    let count = |ctx: &mut Ctx| ctx.world.query::<Entity>().filter::<With<Model>>().count();
    Game::new("roads", 64, 64).run_headless_with(0, |ctx| {
        let mut roads = town();
        let mut view = RoadView::new(ctx);
        view.update(ctx, &roads, &flat);
        let full = count(ctx);
        assert!(full > 0);
        let all: Vec<PieceId> = roads.pieces().map(|p| p.0).collect();
        let changes: Vec<RoadChange> = all.iter().filter_map(|id| roads.remove(*id)).collect();
        view.update(ctx, &roads, &flat);
        assert_eq!(count(ctx), 0);
        for change in changes.into_iter().rev() {
            change.undo(&mut roads).expect("in the opposite order");
        }
        view.update(ctx, &roads, &flat);
        assert_eq!(count(ctx), full);
        // A load takes every entity away.
        let mut gone = Vec::new();
        ctx.world
            .query::<Entity>()
            .filter::<With<Model>>()
            .for_each(|e| gone.push(e));
        for e in gone {
            ctx.world.despawn(e);
        }
        view.update(ctx, &roads, &flat);
        assert_eq!(count(ctx), full);
    });
}

#[test]
fn a_change_in_a_network_of_thousands_touches_its_place_only() {
    let mut roads = RoadNetwork::new(RoadKind::street());
    for i in 0..50 {
        let far = i as f32 * 60.0;
        draw(&mut roads, at(far, 0.0), at(far, 49.0 * 60.0), Bend::Straight);
    }
    for i in 0..50 {
        let far = i as f32 * 60.0;
        draw(&mut roads, at(0.0, far), at(49.0 * 60.0, far), Bend::Straight);
    }
    assert_eq!(roads.pieces().len(), 2 * 50 * 49);
    let earth = RoadEarth::default();
    assert_eq!(earth.follow(&roads).len(), 1);
    let change = draw(&mut roads, at(30.0, 0.0), at(30.0, 60.0), Bend::Straight);
    let areas = earth.follow(&roads);
    assert!(areas.iter().all(|a| (a.max - a.min).max_element() < 250.0), "{areas:?}");
    change.undo(&mut roads).expect("nothing else happened");
}
