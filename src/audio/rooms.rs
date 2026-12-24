//! How a place sounds: the echo of the room the ear is in, measured from its
//! walls or said by a [`SoundRoom`], and what [`Audio`] keeps of the walls
//! around ([`walls`](super::walls)).

use glam::{Quat, Vec3};
use ponko_ecs::{Component, World};
use serde::{Deserialize, Serialize};

use super::walls::{Muffle, Passage, Walls};
use super::{Audio, Playing};

/// What a room's echo is like, by what its walls are made of or by what
/// it is.
#[derive(ponko_macros::Describe, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Echo {
    /// As large and as closed in as the walls around the ear are, measured
    /// from their colliders.
    #[default]
    Walls,
    /// None, as outdoors.
    None,
    /// Carpet, curtains, beds: hardly any.
    Soft,
    /// A furnished room.
    Wood,
    /// A bathroom, a kitchen: short, bright and loud.
    Tiles,
    /// A cellar, a stairwell, a dungeon.
    Stone,
    /// A container, a ship's hold, a pipe: long and shrill.
    Metal,
    /// A church, a station.
    Hall,
    /// A cave, a mine.
    Cave,
}

impl Echo {
    /// `None` for the measured one.
    fn sound(self) -> Option<RoomEcho> {
        let (amount, seconds, dull) = match self {
            Self::Walls => return None,
            Self::None => (0.0, 0.4, 0.4),
            Self::Soft => (0.08, 0.25, 0.5),
            Self::Wood => (0.18, 0.5, 0.25),
            Self::Tiles => (0.34, 1.1, 0.03),
            Self::Stone => (0.32, 1.6, 0.12),
            Self::Metal => (0.36, 2.0, 0.0),
            Self::Hall => (0.32, 2.6, 0.1),
            Self::Cave => (0.4, 4.5, 0.08),
        };
        Some(RoomEcho { amount, seconds, dull })
    }
}

/// A room for the ear: while the listener is inside the box, everything with
/// a place in the world echoes as this room does, and a snapshot of the
/// mixer is on. Needed only where the walls don't say enough: without one,
/// the echo comes from how far the walls around the listener are
/// ([`Echo::Walls`]), and walls and doors muffle sounds by themselves.
///
/// Give it a `Transform` in the middle of the room, in 2D or 3D. In rooms
/// inside each other, the smallest counts. Going from one to another
/// is heard as a soft change.
///
/// In a level file:
///
/// ```json
/// "Transform3D": { "position": [0.0, 1.4, 0.0] },
/// "SoundRoom": { "size": [3.0, 2.8, 2.5], "echo": "Tiles" }
/// ```
///
/// ```no_run
/// # use ponko::prelude::*;
/// use ponko::audio::{Echo, SoundRoom};
/// # fn setup(ctx: &mut Ctx) {
/// let cellar = SoundRoom::new(vec3(6.0, 2.4, 5.0), Echo::Stone);
/// ctx.world.spawn((ponko::d2::Transform::default(), cellar));
/// # }
/// ```
#[derive(Clone, Debug, PartialEq, Component, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundRoom {
    /// How large it is, with the entity in its middle. In 2D the third
    /// number doesn't count.
    #[field(handle = "box")]
    pub size: Vec3,
    /// What its echo is like.
    pub echo: Echo,
    /// How loud the echo is: 1 is usual, 0 none.
    #[field(range = 0.0..=2.0)]
    pub amount: f32,
    /// The mixer's snapshot that is on inside, by its name in the mixer
    /// file: quieter weather, louder music. Empty for none.
    pub snapshot: String,
    /// How long the snapshot takes to come and go.
    #[field(range = 0.0..=10.0, unit = "s")]
    pub fade: f32,
}

impl Default for SoundRoom {
    fn default() -> Self {
        Self {
            size: Vec3::new(6.0, 3.0, 6.0),
            echo: Echo::Walls,
            amount: 1.0,
            snapshot: String::new(),
            fade: 0.6,
        }
    }
}

impl SoundRoom {
    /// A room of `size` that echoes like `echo`.
    #[must_use]
    pub fn new(size: Vec3, echo: Echo) -> Self {
        Self {
            size,
            echo,
            ..Self::default()
        }
    }

    /// The same, with the mixer's `snapshot` on inside.
    #[must_use]
    pub fn snapshot(self, snapshot: impl Into<String>) -> Self {
        Self {
            snapshot: snapshot.into(),
            ..self
        }
    }
}

/// The echo around the ear, from [`Audio::room_echo`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct RoomEcho {
    /// How loud it is beside a sound close by: 0 none, 0.5 as in a cave.
    pub amount: f32,
    /// How long a clap is heard, in seconds, until it is a thousandth as
    /// loud.
    pub seconds: f32,
    /// How fast it loses its high notes: 0 bright, 1 dull.
    pub dull: f32,
}

impl RoomEcho {
    const NONE: Self = Self {
        amount: 0.0,
        seconds: 0.4,
        dull: 0.4,
    };

    /// Of a room `closed` in on all sides (1) or none (0), with walls `far`
    /// metres away.
    fn measured(closed: f32, far: f32) -> Self {
        // Sabine's formula, for walls that take a sixth of what hits them.
        let seconds = (0.32 * far).clamp(0.15, 5.0);
        Self {
            amount: closed * 0.4 * seconds / (seconds + 0.6),
            seconds,
            dull: 0.15,
        }
    }

    /// How much of a sound that is left with `gain` by its distance goes into
    /// the reverb: one far away is heard more by its echo than by itself.
    pub(super) fn sent(self, gain: f32) -> f32 {
        let (_, send) = self.reverb();
        send * gain.max(0.01).powf(-0.4).min(3.0)
    }

    /// How much of the reverb's output comes back into it, and how much is
    /// sent into it for [`amount`](Self::amount).
    pub(super) fn reverb(self) -> (f32, f32) {
        // The reverb goes round in about 31 ms.
        let feedback = 10.0f32.powf(-0.093 / self.seconds.max(0.05));
        let send = self.amount * (1.0 - feedback * feedback).sqrt() / 0.2;
        (feedback, send)
    }
}

/// How a sound with a place is heard, from [`Audio::heard`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct SoundHeard {
    /// Its volume at the ear, with distance and walls, before its bus's.
    pub volume: f32,
    /// From the left (-1) or the right (1).
    pub pan: f32,
    /// How much of its loudness the walls between leave: 1 is nothing in
    /// between.
    pub through: f32,
    /// The highest pitch that is heard, in Hz: 20,000 with nothing in
    /// between.
    pub low_pass_hz: f32,
}

/// The walls and rooms around the ear, as [`Audio`] keeps them.
pub(crate) struct Surroundings {
    /// How much walls and rooms do ([`Audio::set_walls`],
    /// [`Audio::set_rooms`]).
    pub(super) walls: f32,
    pub(super) rooms: f32,
    pub(super) flat: Option<Box<Walls>>,
    #[cfg(feature = "3d")]
    pub(super) solid: Option<Box<Walls>>,
    /// The echo as it is heard now.
    now: RoomEcho,
    /// Whether [`now`](Self::now) was ever set.
    begun: bool,
    /// The 3D world has walls or rooms: the 2D one doesn't count.
    is_3d: bool,
    /// The snapshot of the room the ear is in, and its fade.
    snapshot: Option<(String, f32)>,
    /// Counts the frames of the 2D and the 3D world, to look at some of
    /// their sounds in each.
    frame: [u32; 2],
}

impl Default for Surroundings {
    fn default() -> Self {
        Self {
            walls: 1.0,
            rooms: 1.0,
            flat: None,
            #[cfg(feature = "3d")]
            solid: None,
            now: RoomEcho::NONE,
            begun: false,
            is_3d: false,
            snapshot: None,
            frame: [0; 2],
        }
    }
}

/// How long the echo takes to become the next room's, in seconds.
const SETTLE: f32 = 0.25;
/// How often what is between is looked at again, for each sound, in seconds.
const LOOK: f32 = 0.08;

/// Which sounds are looked at this frame.
#[derive(Clone, Copy)]
pub(super) struct Turn {
    frame: usize,
    of: usize,
    pub(super) dt: f32,
}

impl Turn {
    fn is(self, index: usize) -> bool {
        (index + self.frame).is_multiple_of(self.of)
    }
}

impl Surroundings {
    pub(super) fn turn(&mut self, dt: f32, solid: bool) -> Turn {
        let frame = &mut self.frame[usize::from(solid)];
        *frame = frame.wrapping_add(1);
        let of = if dt > 0.0 { (LOOK / dt).clamp(1.0, 12.0) } else { 12.0 };
        Turn {
            frame: *frame as usize,
            of: of as usize,
            dt,
        }
    }

    /// The echo that is heard now.
    pub(super) fn echo(&self) -> RoomEcho {
        self.now
    }
}

/// What a sound asks for what lies between it and the ear.
pub(super) trait Between {
    fn passage(&mut self, source: Vec3, loud: &dyn Fn(f32) -> f32) -> Passage;
    fn room(&self) -> (f32, f32);
}

/// [`Between`] in a physics world.
#[cfg(any(feature = "physics", feature = "physics3d"))]
pub(super) struct In<'a, S> {
    pub(super) walls: &'a mut Walls,
    pub(super) space: &'a S,
}

#[cfg(any(feature = "physics", feature = "physics3d"))]
impl<S: super::walls::Space> Between for In<'_, S> {
    fn passage(&mut self, source: Vec3, loud: &dyn Fn(f32) -> f32) -> Passage {
        self.walls.passage(self.space, source, loud)
    }
    fn room(&self) -> (f32, f32) {
        self.walls.room()
    }
}

/// A sound's place, for [`muffle`].
pub(super) struct Placed<'a> {
    pub(super) index: usize,
    pub(super) at: Vec3,
    pub(super) ear: Vec3,
    /// How much walls do to it, 0 to 1.
    pub(super) walls: f32,
    /// How loud it is at a distance.
    pub(super) loud: &'a dyn Fn(f32) -> f32,
}

/// Brings `muffle` up to this frame: looks at what is between now and then,
/// and follows it smoothly.
pub(super) fn muffle(muffle: &mut Muffle, between: &mut Option<&mut dyn Between>, turn: Turn, placed: &Placed) {
    let straight = placed.at - placed.ear;
    let Some(between) = between.as_deref_mut().filter(|_| placed.walls > 0.0) else {
        *muffle = Muffle::default();
        muffle.now.toward = straight.normalize_or_zero();
        return;
    };
    if !muffle.begun() || turn.is(placed.index) {
        // Out of earshot nothing is in the way.
        let heard = (placed.loud)(straight.length()) > 0.0;
        if heard {
            let passage = between.passage(placed.at, placed.loud);
            muffle.aim(passage.share(placed.walls, straight));
        } else {
            *muffle = Muffle::default();
            muffle.now.toward = straight.normalize_or_zero();
        }
    }
    muffle.advance(turn.dt);
}

/// The smallest room `ear` is in, of those with a place.
fn room_at<'a>(rooms: impl Iterator<Item = (Vec3, Quat, Vec3, &'a SoundRoom)>, ear: Vec3) -> Option<&'a SoundRoom> {
    let mut best: Option<(f32, &SoundRoom)> = None;
    for (at, turn, scale, room) in rooms {
        let half = (room.size * scale).abs() * 0.5;
        if (turn.inverse() * (ear - at)).abs().cmpgt(half).any() {
            continue;
        }
        let volume = half.x * half.y * half.z.min(1e6);
        if best.is_none_or(|(least, _)| volume < least) {
            best = Some((volume, room));
        }
    }
    best.map(|(_, room)| room)
}

/// Follows the room the ear is in: its echo and its snapshot. `measured` is
/// what the walls around say, `solid` whether this is the 3D world.
pub(super) fn follow_room(
    audio: &mut Audio,
    world: &World,
    ear: Vec3,
    measured: Option<(f32, f32)>,
    solid: bool,
    dt: f32,
) {
    let mut any = false;
    #[cfg(feature = "3d")]
    let rooms_3d;
    let rooms_2d;
    let room = if solid {
        #[cfg(feature = "3d")]
        {
            rooms_3d = world.query_ref::<(&crate::d3::Transform, &SoundRoom)>();
            let rooms = rooms_3d.iter().inspect(|_| any = true);
            room_at(rooms.map(|(t, room)| (t.position, t.rotation, t.scale, room)), ear).cloned()
        }
        #[cfg(not(feature = "3d"))]
        None
    } else {
        rooms_2d = world.query_ref::<(&crate::ecs::Transform2D, &SoundRoom)>();
        let rooms = rooms_2d.iter().inspect(|_| any = true);
        let flat = rooms.map(|(t, room)| {
            let turn = Quat::from_rotation_z(t.rotation);
            let scale = t.scale.extend(f32::INFINITY);
            (t.position.extend(0.0), turn, scale, room)
        });
        room_at(flat, ear).cloned()
    };
    any |= measured.is_some();
    let around = &mut audio.around;
    if solid {
        around.is_3d = any;
    } else if around.is_3d {
        return;
    }
    if !any && !around.begun {
        return;
    }
    let (closed, far) = measured.unwrap_or_default();
    let mut echo = match &room {
        Some(room) => {
            let mut echo = room.echo.sound().unwrap_or_else(|| RoomEcho::measured(closed, far));
            echo.amount *= room.amount.max(0.0);
            echo
        }
        None => RoomEcho::measured(closed, far),
    };
    echo.amount *= around.rooms;
    // Leaving a room, its echo rings out as it was.
    if echo.amount < 0.005 {
        echo = RoomEcho {
            amount: 0.0,
            ..around.now
        };
    }
    let share = if around.begun {
        1.0 - (-dt.max(0.0) / SETTLE).exp()
    } else {
        1.0
    };
    around.begun = true;
    let now = &mut around.now;
    now.amount += (echo.amount - now.amount) * share;
    now.seconds *= (echo.seconds / now.seconds).powf(share);
    now.dull += (echo.dull - now.dull) * share;
    let (feedback, _) = now.reverb();
    let dull = now.dull;
    audio.backend.set_room(feedback, dull);
    let wanted = room.filter(|room| !room.snapshot.is_empty());
    let on = audio.around.snapshot.as_ref().map(|(name, _)| name.as_str());
    if on != wanted.as_ref().map(|room| room.snapshot.as_str()) {
        if let Some((name, fade)) = audio.around.snapshot.take() {
            audio.stop_snapshot(name.as_str(), fade);
        }
        if let Some(room) = wanted {
            audio.start_snapshot(room.snapshot.as_str(), room.fade);
            audio.around.snapshot = Some((room.snapshot, room.fade));
        }
    }
}

impl Audio {
    /// How much walls and shut doors muffle the sounds behind them: 1 as
    /// they are (the default), 0 not at all, between them less. For one
    /// sound, its own `walls` setting. A mixer file says it as `"walls"`.
    ///
    /// It needs the game's physics (`Game::physics`, `Game::physics3d`):
    /// what is solid there is a wall here.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.audio.set_walls(0.0); // a game seen from far above
    /// # }
    /// ```
    pub fn set_walls(&mut self, amount: f32) {
        self.around.walls = super::mixer::finite(amount, 1.0).clamp(0.0, 1.0);
    }

    /// How loud the echo of rooms is: 1 as it is (the default), 0 none, up
    /// to 2. A mixer file says it as `"rooms"`.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// ctx.audio.set_rooms(0.5);
    /// # }
    /// ```
    pub fn set_rooms(&mut self, amount: f32) {
        self.around.rooms = super::mixer::finite(amount, 1.0).clamp(0.0, 2.0);
    }

    /// The echo where the ear is now.
    #[must_use]
    pub fn room_echo(&self) -> RoomEcho {
        self.around.now
    }

    /// How a sound with a place is heard as of the last frame: how loud,
    /// from which side, and what the walls between left of it. `None` for
    /// one without a place, and once it ended. Works without an output, so a
    /// test can ask it too (with
    /// [`headless_frames`](crate::game::Game::headless_frames)).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, clock: Playing) {
    /// if ctx.audio.heard(clock).is_some_and(|heard| heard.through < 0.5) {
    ///     // It ticks behind a wall.
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn heard(&self, playing: Playing) -> Option<SoundHeard> {
        #[cfg(feature = "3d")]
        if let Some(heard) = self
            .backend
            .spatial
            .heard(playing)
            .or_else(|| self.ambient_voice(playing))
        {
            return Some(heard);
        }
        self.placed2d.heard(playing)
    }
}
