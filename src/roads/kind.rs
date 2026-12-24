//! What a road, a track, a wall or a fence is like: its measures, its limits,
//! its prices and its looks, all of it plain data.

use glam::{Vec2, vec2};
use serde::{Deserialize, Serialize};

use crate::color::Color;

/// A kind of road, track, wall or fence: how wide it is, what it can do and
/// what it looks like. A [`RoadNetwork`](super::RoadNetwork) has one or more
/// of them.
///
/// Start from one of the ready ones ([`street`](Self::street),
/// [`avenue`](Self::avenue), [`country`](Self::country),
/// [`rail`](Self::rail), [`wall`](Self::wall), [`fence`](Self::fence)) and
/// change what is different:
///
/// ```
/// use ponko::roads::RoadKind;
/// let lane = RoadKind { width: 4.0, max_slope: 0.16, ..RoadKind::country() };
/// assert_eq!(lane.lanes.len(), 2);
/// ```
///
/// It can be read from a data file too, so a mod can bring a road of its own;
/// what the file leaves out is as in [`country`](Self::country).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoadKind {
    /// What it is called, for the game's own use.
    pub name: String,
    /// How wide the part is that is driven on (or the wall, or the fence).
    pub width: f32,
    /// What lies beside it on each side: a pavement, gravel. The ground is
    /// flat that far.
    pub edge: f32,
    /// How far beyond that the ground stays flat. At least one and a half
    /// times as far as the terrain's heights are apart, or the ground shows
    /// through the road on a slope.
    pub verge: f32,
    /// How high its surface lies over the ground beside it.
    pub raised: f32,
    /// The lanes, for [`RoadNetwork::way`](super::RoadNetwork::way). None: nobody goes
    /// along it.
    pub lanes: Vec<RoadLane>,
    /// How fast one goes on it, in units a second. Ways are the quickest,
    /// not the shortest.
    pub speed: f32,
    /// The steepest it may be: 0.12 climbs 12 for every 100. 0: any slope.
    pub max_slope: f32,
    /// The tightest bend, measured to its middle. 0: corners are fine.
    pub min_radius: f32,
    /// The sharpest angle to another one at a joint, in radians. 0 lets a
    /// switch leave a railway track.
    pub min_angle: f32,
    /// How far one can turn from one piece into another at a joint, in
    /// radians. π (the default) lets everybody turn anywhere; a train on
    /// rails can hardly turn at all.
    pub max_turn: f32,
    /// How wide the corners are where two meet.
    pub corner: f32,
    /// Whether the ground is cut and filled for it. Without, it goes up and
    /// down with the ground, however steep: a fence.
    pub earthworks: bool,
    /// How steep the ground beside it is where it was cut or filled: 0.6
    /// climbs 6 for every 10.
    pub bank: f32,
    /// The deepest cut into the ground. 0: any.
    pub max_cut: f32,
    /// It is a bridge where the ground lies further below it than this. 0:
    /// never.
    pub bridge: f32,
    /// The room under a bridge over another road.
    pub clearance: f32,
    /// How high over the water a bridge is, at least.
    pub above_water: f32,
    /// What a unit of length costs.
    pub cost: f32,
    /// What a unit of length costs where it is a bridge.
    pub bridge_cost: f32,
    /// What a cubic unit of ground costs that is dug away or filled up.
    pub earth_cost: f32,
    /// What it looks like.
    pub look: RoadLook,
}

/// One lane of a [`RoadKind`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoadLane {
    /// How far right of the middle of the road it lies, seen the way the
    /// road was drawn; negative for the left.
    pub side: f32,
    /// Whether it goes against the way the road was drawn.
    pub back: bool,
}

/// What a [`RoadKind`] looks like. Colours are multiplied into the materials
/// of the [`RoadView`](super::RoadView).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoadLook {
    /// The colour of the surface; `None` has none (a wall, a fence).
    pub surface: Option<Color>,
    /// Painted lines on it: along the edges, between the lanes and where
    /// others are let through first. `None`: no paint.
    pub paint: Option<Color>,
    /// Whether a line is painted along each edge.
    pub edge_lines: bool,
    /// Whether people cross on stripes at crossings.
    pub zebra: bool,
    /// The shape beside the surface, on both sides and around every corner:
    /// points outward (`x`, from the edge of the surface) and up (`y`), each
    /// with the colour from the point before to this one.
    pub edge: Vec<(Vec2, Color)>,
    /// Bars that go all along it and through the joints: the rails of a
    /// track, the boards of a fence, a wall.
    pub bars: Vec<RoadBar>,
    /// What stands or lies there again and again: sleepers, fence posts.
    pub posts: Vec<RoadPost>,
    /// The colour of its bridges.
    pub stone: Color,
    /// How high the walls beside a bridge are. 0: none.
    pub parapet: f32,
}

/// A bar along a road: a rail, a board, a wall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoadBar {
    /// How far right of the middle (`x`) and how high (`y`) its lower edge
    /// lies.
    pub at: Vec2,
    /// How wide and high it is.
    pub size: Vec2,
    /// Its colour.
    pub color: Color,
}

/// A block that comes again and again along a road.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoadPost {
    /// How far from one to the next.
    pub every: f32,
    /// How far right of the middle (`x`) and how high (`y`) its lower edge
    /// lies.
    pub at: Vec2,
    /// How wide (across the road), high and long (along it) it is.
    pub size: glam::Vec3,
    /// Its colour.
    pub color: Color,
}

impl Default for RoadKind {
    fn default() -> Self {
        Self::country()
    }
}

/// Two lanes that far from the middle, for driving on the right.
fn two_lanes(side: f32) -> Vec<RoadLane> {
    vec![
        RoadLane { side, back: false },
        RoadLane {
            side: -side,
            back: true,
        },
    ]
}

const STONE: Color = Color::rgb(0.66, 0.64, 0.59);

impl RoadKind {
    /// A road between towns: two lanes, 7 wide, with gravel beside it.
    #[must_use]
    pub fn country() -> Self {
        let gravel = Color::rgb(0.46, 0.41, 0.33);
        let soil = Color::rgb(0.33, 0.29, 0.21);
        Self {
            name: "road".into(),
            width: 7.0,
            edge: 1.2,
            verge: 2.5,
            raised: 0.15,
            lanes: two_lanes(1.75),
            speed: 20.0,
            max_slope: 0.12,
            min_radius: 18.0,
            min_angle: 0.5,
            max_turn: std::f32::consts::PI,
            corner: 6.0,
            earthworks: true,
            bank: 0.55,
            max_cut: 14.0,
            bridge: 5.0,
            clearance: 5.0,
            above_water: 3.0,
            cost: 90.0,
            bridge_cost: 620.0,
            earth_cost: 1.0,
            look: RoadLook {
                surface: Some(Color::rgb(0.25, 0.25, 0.26)),
                paint: Some(Color::rgb(0.86, 0.86, 0.82)),
                edge_lines: true,
                zebra: false,
                edge: vec![(vec2(1.1, -0.06), gravel), (vec2(1.9, -0.75), soil)],
                bars: Vec::new(),
                posts: Vec::new(),
                stone: STONE,
                parapet: 0.95,
            },
        }
    }

    /// A road in a town: two lanes, 7 wide, with pavements.
    #[must_use]
    pub fn street() -> Self {
        let (kerb, slabs) = (Color::rgb(0.60, 0.59, 0.56), Color::rgb(0.52, 0.51, 0.48));
        let country = Self::country();
        Self {
            name: "street".into(),
            edge: 2.4,
            speed: 14.0,
            min_radius: 10.0,
            corner: 5.0,
            cost: 140.0,
            look: RoadLook {
                edge_lines: false,
                zebra: true,
                edge: vec![
                    (vec2(0.0, 0.14), kerb),
                    (vec2(0.22, 0.14), kerb),
                    (vec2(2.4, 0.16), slabs),
                    (vec2(2.4, -1.1), kerb),
                ],
                ..country.look
            },
            ..country
        }
    }

    /// A wide road in a town: four lanes, 14 wide, with pavements.
    #[must_use]
    pub fn avenue() -> Self {
        let lane = |side: f32, back| RoadLane { side, back };
        Self {
            name: "avenue".into(),
            width: 14.0,
            lanes: vec![
                lane(5.25, false),
                lane(1.75, false),
                lane(-5.25, true),
                lane(-1.75, true),
            ],
            speed: 17.0,
            min_radius: 20.0,
            corner: 7.0,
            cost: 260.0,
            bridge_cost: 1100.0,
            ..Self::street()
        }
    }

    /// A railway with one track. It is hardly steep, bends wide, and leaves
    /// another track only in a switch; trains go both ways on it.
    #[must_use]
    pub fn rail() -> Self {
        let (ballast, steel, wood) = (
            Color::rgb(0.42, 0.39, 0.36),
            Color::rgb(0.52, 0.47, 0.43),
            Color::rgb(0.24, 0.17, 0.11),
        );
        let rail = |side: f32| RoadBar {
            at: vec2(side, 0.12),
            size: vec2(0.09, 0.16),
            color: steel,
        };
        Self {
            name: "rail".into(),
            width: 3.2,
            edge: 0.9,
            raised: 0.45,
            lanes: vec![RoadLane { side: 0.0, back: false }, RoadLane { side: 0.0, back: true }],
            speed: 30.0,
            max_slope: 0.035,
            min_radius: 60.0,
            min_angle: 0.0,
            max_turn: 0.45,
            corner: 0.0,
            bridge: 5.0,
            clearance: 6.0,
            cost: 160.0,
            bridge_cost: 900.0,
            look: RoadLook {
                surface: Some(ballast),
                paint: None,
                edge_lines: false,
                zebra: false,
                edge: vec![(vec2(1.0, -0.55), ballast), (vec2(1.4, -0.9), ballast)],
                bars: vec![rail(-0.76), rail(0.76)],
                posts: vec![RoadPost {
                    every: 0.65,
                    at: vec2(0.0, -0.02),
                    size: glam::vec3(2.5, 0.15, 0.24),
                    color: wood,
                }],
                stone: STONE,
                parapet: 0.0,
            },
            ..Self::country()
        }
    }

    /// A wall of stone, 2.4 high. It goes up and down with the ground.
    #[must_use]
    pub fn wall() -> Self {
        let (stone, cap) = (Color::rgb(0.55, 0.53, 0.48), Color::rgb(0.66, 0.64, 0.58));
        Self {
            name: "wall".into(),
            width: 0.8,
            cost: 60.0,
            look: RoadLook {
                bars: vec![
                    RoadBar {
                        at: vec2(0.0, -1.0),
                        size: vec2(0.6, 3.2),
                        color: stone,
                    },
                    RoadBar {
                        at: vec2(0.0, 2.2),
                        size: vec2(0.8, 0.2),
                        color: cap,
                    },
                ],
                stone,
                ..RoadLook::default()
            },
            ..Self::along_the_ground()
        }
    }

    /// A fence of wood, 1.2 high. It goes up and down with the ground.
    #[must_use]
    pub fn fence() -> Self {
        let wood = Color::rgb(0.42, 0.30, 0.19);
        let board = |up: f32| RoadBar {
            at: vec2(0.0, up),
            size: vec2(0.05, 0.14),
            color: wood,
        };
        Self {
            name: "fence".into(),
            width: 0.3,
            cost: 12.0,
            look: RoadLook {
                bars: vec![board(0.4), board(0.85)],
                posts: vec![RoadPost {
                    every: 2.5,
                    at: vec2(0.0, -0.4),
                    size: glam::vec3(0.13, 1.6, 0.13),
                    color: Color::rgb(0.35, 0.25, 0.16),
                }],
                stone: wood,
                ..RoadLook::default()
            },
            ..Self::along_the_ground()
        }
    }

    /// What walls and fences have in common: corners, no limits, no lanes.
    fn along_the_ground() -> Self {
        Self {
            edge: 0.0,
            raised: 0.0,
            lanes: Vec::new(),
            max_slope: 0.0,
            min_radius: 0.0,
            min_angle: 0.15,
            corner: 0.0,
            earthworks: false,
            max_cut: 0.0,
            bridge: 0.0,
            clearance: 0.0,
            above_water: 0.0,
            earth_cost: 0.0,
            ..Self::country()
        }
    }

    /// The same with every lane on the other side, for driving on the left.
    #[must_use]
    pub fn left_hand(mut self) -> Self {
        for lane in &mut self.lanes {
            lane.side = -lane.side;
        }
        self
    }

    /// Half of what it takes up of the ground.
    pub(super) fn half(&self) -> f32 {
        self.width / 2.0 + self.edge
    }

    /// Whether it leaves another one in a switch, as rails do, instead of
    /// meeting it on a surface.
    pub(super) fn switches(&self) -> bool {
        self.max_turn < std::f32::consts::FRAC_PI_2
    }

    /// Whether one can turn from going `from` to going `to`.
    pub(super) fn turns(&self, from: Vec2, to: Vec2) -> bool {
        self.max_turn > 3.1 || from.dot(to) >= self.max_turn.cos()
    }
}
