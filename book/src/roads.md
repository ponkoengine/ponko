# Roads and rails

> **Maturity: [tested](maturity.md).** Game: none yet. Tests: `tests/roads.rs`.
> Platforms: Linux, macOS and Windows, headless (the workspace tests in the list
> of checks). Graphics: pictures of a small town by day and in the evening were
> looked at on macOS. Rust only.

For a game in which the player builds roads: a town, a transport company, a
park. A `RoadNetwork` snaps to what is there, bends, joins roads where they
cross, bridges rivers, cuts into hills, says what doesn't fit and what it
costs, and tells the buses where to go. Rails, walls and fences are the same
thing with other [kinds](#kinds). It needs the `3d` feature.

![A town of streets, an avenue, rails and a bridge](images/roads.jpg)

For a line that you draw yourself, in the editor or in code, and that somebody
walks along, a [`Path`](paths.md) is enough.

The example [`builder`](https://github.com/ponkoengine/ponko/blob/main/examples/builder.rs)
is a small game with roads, and [A game of building](builder-games.md) goes
through it.

## Drawing one with the mouse

The network is plain data, kept as a resource. A tool asks it three things:
what is under the mouse (`snap`), how a road would go from here to there
(`plan`), and then to build that (`build`).

```rust
use ponko::d3::MapCamera;
use ponko::render::Mesh;
use ponko::roads::*;

fn hills(at: Vec2) -> f32 { (at.x * 0.01).sin() * 8.0 }

struct Tool {
    from: Option<RoadSnap>,
    preview: Mesh,
    built: Vec<RoadChange>,
    says: String,
}

fn draw_roads(ctx: &mut Ctx) {
    let Some(mouse) = ctx.world.resource::<MapCamera>().ground_under(ctx.input.mouse_pos()) else {
        return;
    };
    let roads = ctx.world.resource::<RoadNetwork>();
    let here = roads.snap(mouse, 8.0);
    let from = ctx.world.resource::<Tool>().from;
    // Nothing is changed by planning, so it is asked anew in every frame.
    let plan = roads.plan(&hills, from.unwrap_or(here), here, Bend::Smooth);
    let says = match plan.problem {
        Some(problem) => problem.to_string(),
        None => format!("{:.0} m, ${}", plan.length, plan.cost),
    };
    let strip = plan.mesh();

    let click = ctx.input.mouse_pressed(MouseButton::Left) && !ctx.ui.wants_pointer();
    let built = if click && from.is_some() {
        ctx.world.resource_mut::<RoadNetwork>().build(&plan)
    } else {
        None
    };
    let mut tool = ctx.world.resource_mut::<Tool>();
    tool.says = says;
    if let Some(change) = built {
        // The next one goes on from here.
        tool.from = change.ends.map(|ends| ends[1].into());
        tool.built.push(change);
    } else if click && from.is_none() {
        tool.from = Some(here);
    }
    let preview = tool.preview;
    drop(tool);
    ctx.gfx.update_mesh(preview, &strip);
}
# let _ = draw_roads;
```

- **Snapping** prefers joints, then places on a road, and else gives the free
  ground. A place just beside a joint is the joint.
- **`Bend::Smooth`** goes on from the end of a road in one even bend;
  `Bend::Straight` makes a corner; `Bend::Around(point)` is for a tool with
  three clicks.
- **Crossing another road** makes a joint there. If the new road passes high
  above, or with `RoadOptions::kind(0).with_over(true)`, it is a bridge.
- **`plan.problem`** says why it can't be built, as a sentence for the player
  and with the place: too steep, too tight, too sharp an angle, too deep into
  a hill, too close to another road, something in the way. `plan.points` is
  there all the same, so the preview can be drawn in red.
- **`plan.cost`** comes from the prices of the kind: by length, by length of
  bridge, and by how much earth is moved.

The preview is an ordinary mesh with a [see-through
material](3d-models.md#change-a-mesh-made-in-code).

The ground you give to `plan` is a function from a place (x and z) to a height:
always the ground *without* roads. For water, houses and the edge of the map
write a `RoadGround`:

```rust
use ponko::roads::RoadGround;

struct Map { houses: Vec<Vec2> }

impl RoadGround for Map {
    fn height(&self, at: Vec2) -> f32 { (at.x * 0.01).sin() * 8.0 }
    // Roads cross it on bridges.
    fn water(&self, _at: Vec2) -> Option<f32> { Some(0.0) }
    fn blocked(&self, at: Vec2, radius: f32) -> bool {
        self.houses.iter().any(|house| house.distance(at) < radius + 6.0)
    }
}
```

## Undo

`build`, `remove`, `split` and `change_kind` give a `RoadChange`. Its `undo`
takes it back, and gives the change that does it again. Changes are undone in
the opposite order. Every piece has its old id again, so a line that ran there
still does.

```rust
# use ponko::roads::*;
# fn undo(roads: &mut RoadNetwork, built: &mut Vec<RoadChange>, undone: &mut Vec<RoadChange>) {
if let Some(change) = built.pop() {
    undone.extend(change.undo(roads));
}
# }
# let _ = undo;
```

## The ground

Roads cut into hills and fill up hollows, with banks on both sides. That is
never stored: `roads.shape(at, height)` gives the height of the ground at a
place with the roads in it, from its height without them. So after an undo or a
load the ground is right by itself. Use it wherever the game asks for the
ground: for the camera, for houses, for trees. `roads.beside(at)` says how far
a road is, to keep trees off it.

A [`LargeTerrain`](terrain.md#large-terrain) is built on other
threads. `RoadEarth` is what they read, and says where the ground has changed,
so that only this is built again. `RoadView` draws the roads:

```rust,no_run
use ponko::roads::*;
use ponko::terrain::{LargeTerrain, LargeTerrainDesc, TerrainRegion};

fn hills(at: Vec2) -> f32 { (at.x * 0.01).sin() * 8.0 }

Game::new("Valley", 1280, 720)
    .setup(|ctx| {
        ctx.world.insert_resource(RoadNetwork::new(RoadKind::country()));
        let earth = RoadEarth::default();
        let shared = earth.clone();
        let grass = ctx.gfx.create_material(ponko::render::MaterialDesc::color(Color::hex(0x6F8F3F)));
        let desc = LargeTerrainDesc::new(Vec2::splat(-1024.0), 2048.0, 5);
        let mut terrain = LargeTerrain::new(desc, grass, move |region: &TerrainRegion, out: &mut [f32]| {
            let n = region.count();
            for (k, height) in out.iter_mut().enumerate() {
                *height = hills(region.point(k % n, k / n));
            }
            shared.shape_region(region, out);
        });
        let mut view = RoadView::new(ctx);
        move |ctx: &mut Ctx| {
            let roads = ctx.world.remove_resource::<RoadNetwork>().expect("inserted above");
            // Both do nothing while the roads are the same.
            for area in earth.follow(&roads) {
                terrain.refresh_region(ctx, area.min, area.max);
            }
            view.update(ctx, &roads, &hills);
            ctx.world.insert_resource(roads);
            terrain.update(ctx);
        }
    })
    .run();
```

`RoadView` draws surfaces with their lines, closed crossings with kerbs and
zebras, sleepers and rails, walls, fences, and bridges with piers.
`with_surface(kind, material)` gives a kind your own material.

Vehicles with physics need more than the terrain to stand on, which has no
bridges: `roads.surface(at, 200.0)` is what one drives on around a place, as a
mesh for a collider.

## Vehicles

`way` finds the quickest way between two places along the lanes, and `on` says
where a vehicle is on it, on its side of the road and around the corners:

```rust
use ponko::d3::Transform;
use ponko::roads::*;

#[derive(Component, Clone, serde::Serialize, serde::Deserialize)]
struct Bus { way: RoadWay, driven: f32, to: JointId }

fn drive(ctx: &mut Ctx) {
    let dt = ctx.time.sim_dt();
    ctx.world.resource_scope::<RoadNetwork, _>(|world, roads| {
        world.query::<(&mut Bus, &mut Transform)>().for_each(|(bus, at)| {
            if !roads.still_goes(&bus.way) {
                // Somebody has built or removed a road on its way.
                let Some(way) = roads.way_from(at.position, at.forward(), bus.to) else {
                    return; // It waits until there is one.
                };
                (bus.way, bus.driven) = (way, 0.0);
            }
            bus.driven = (bus.driven + 14.0 * dt).min(bus.way.length());
            if let Some(spot) = roads.on(&bus.way, bus.driven) {
                *at = spot.spot.transform();
            }
        });
    });
}
# let _ = drive;
```

Whether to stop for the one in front, and who goes first at a crossing, are
rules of your game. The network helps: `spot.lane` and `spot.distance` say
which lane a vehicle is in and how far along, to find the next one there;
`roads.turns(&way, driven)` gives the crossings ahead, and
`roads.turns_cross(a, b)` says whether two turns get in each other's way.

Vehicles go on the lane at the kerb. For the other lanes of an avenue, change
`number` in the `RoadLaneId` and ask `roads.at(lane, distance)`.

## Kinds

| | |
|---|---|
| `RoadKind::country()` | Two lanes, gravel beside it |
| `RoadKind::street()` | Two lanes, pavements, zebras |
| `RoadKind::avenue()` | Four lanes, pavements |
| `RoadKind::rail()` | One track: hardly steep, wide bends, and it branches in switches |
| `RoadKind::wall()` | A stone wall that goes up and down with the ground |
| `RoadKind::fence()` | A wooden fence |

`RoadNetwork::new(RoadKind::street()).with_kind(RoadKind::rail())` has two of
them, 0 and 1, and `RoadOptions::kind(1)` plans rails. Where rails cross a
street there is a level crossing. `.left_hand()` has a kind drive on the left.

Every kind is plain data you can change or load from a file: width, lanes,
speed, the steepest slope and the tightest bend, prices, colours, kerbs and
rails:

```rust
use ponko::roads::RoadKind;

let track = RoadKind {
    name: "dirt track".into(),
    width: 4.0,
    speed: 8.0,
    max_slope: 0.2,
    min_radius: 8.0,
    cost: 20.0,
    ..RoadKind::country()
};
# let _ = track;
```

## Saves, replays, several players

The network is a resource the engine knows: a [saved game](storage.md) has it
in it, and `RoadView` and `RoadEarth` follow a load by themselves. It works
with square roots and plain arithmetic only and in a fixed order, so the same
clicks give the same roads on every computer. In a
[lockstep game](lockstep.md) send what the player clicked (`RoadSnap` and
`RoadOptions` can be sent), and plan and build in the simulation.

`roads.fingerprint()` is another number whenever the roads are, and the same
again after an undo: for whatever your game works out from them.

## How much it takes

A change touches only what is around it. In a network of 4,900 pieces, in a
debug build on a busy Apple laptop, planning and building a street took
0.24 ms (median), and finding a way between two random places of the whole town
7 ms: ask for ways when a vehicle sets off, not every tick. `RoadView` puts the
roads of 160 by 160 metres into a few draws, and leaves sleepers and posts out
in the distance.

What it doesn't do: tunnels, slip roads, roundabouts made by themselves (draw
the ring yourself), traffic lights, and banked bends.
