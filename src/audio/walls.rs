//! What lies between a sound and the ear: walls make it duller and quieter,
//! and it finds its way through an open door.
//!
//! Nothing says which room is where. The physics world knows what is solid,
//! and this asks it three things:
//!
//! 1. **Straight on.** A line from the ear to the sound. Nothing in between:
//!    it is heard as it is. Otherwise each wall on the line takes something
//!    away, more the thicker it is ([`through`]).
//! 2. **Round the corner.** The air around the ear is cut into cells of half
//!    a metre. A wave ([`Flow`]) runs through them from the ear, through every
//!    gap and open door, and leaves in each cell how far it came. One wave
//!    serves every sound: its way is read back from its cell to the ear, and
//!    pulled tight. Both ways are heard together.
//! 3. **How it echoes.** Lines all around the ear ([`Walls::measure`]).
//!
//! Whether a wall is between two cells is asked once and kept until something
//! that stands still changes; only things that move (a door) are looked at
//! again, each when it moved. All of it runs a little each frame.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use glam::{IVec3, Vec3};
use ponko_ecs::Entity;

/// A physics world, as sound sees it. Lengths are the world's own.
pub(crate) trait Space {
    /// How long a metre is.
    const METRE: f32;
    /// Everything lies at `z` 0.
    const FLAT: bool;
    /// Goes up when something that stands still comes, goes or changes.
    fn fixed_changes(&self) -> u64;
    /// `point`, moved out of a wall it is just inside of, and the thing that
    /// moves it is inside of (a player's body, a car, a door that creaks).
    fn settle(&self, point: Vec3) -> (Vec3, Option<Entity>);
    /// Whether nothing solid is on the line; nothing is, seen from inside
    /// something solid.
    fn clear(&self, from: Vec3, to: Vec3, seen: Seen) -> bool;
    /// How far along the line the next surface is, from outside or inside.
    fn surface(&self, from: Vec3, to: Vec3, seen: Seen) -> Option<(f32, Entity)>;
    /// Whether nothing that stands still is in the box.
    fn empty(&self, min: Vec3, max: Vec3) -> bool;
    /// The solid things in the box that can move.
    fn movers(&self, min: Vec3, max: Vec3, out: &mut Vec<Mover>);
}

/// Which things count.
#[derive(Clone, Copy, Default)]
pub(crate) struct Seen {
    pub(crate) through: [Option<Entity>; 2],
    pub(crate) fixed_only: bool,
}

/// A solid thing that can move, and where it is.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Mover {
    pub(crate) entity: Entity,
    pub(crate) min: Vec3,
    pub(crate) max: Vec3,
    /// Its place and turn.
    pub(crate) pose: [f32; 7],
}

/// What is left of a sound on its way to the ear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Passage {
    /// How much of its loudness, 0 to 1.
    pub(crate) gain: f32,
    /// The highest pitch that comes through, in Hz.
    pub(crate) low_pass_hz: f32,
    /// Where it comes from: towards the sound, or the door it comes through.
    pub(crate) toward: Vec3,
}

/// The highest cutoff: nothing is taken away.
pub(crate) const OPEN_HZ: f32 = 20_000.0;

impl Passage {
    /// Nothing is in between.
    pub(crate) fn open(toward: Vec3) -> Self {
        Self {
            gain: 1.0,
            low_pass_hz: OPEN_HZ,
            toward: toward.normalize_or_zero(),
        }
    }

    /// As much of it as `share`: 0 leaves the sound alone.
    pub(crate) fn share(self, share: f32, straight: Vec3) -> Self {
        if share >= 1.0 {
            return self;
        }
        let toward = straight.normalize_or_zero().lerp(self.toward, share);
        Self {
            gain: self.gain.powf(share),
            low_pass_hz: OPEN_HZ * (self.low_pass_hz / OPEN_HZ).powf(share),
            toward: toward.normalize_or_zero(),
        }
    }
}

/// Follows a [`Passage`] smoothly, so that neither a door nor a step past a
/// corner is heard as a jump.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Muffle {
    pub(crate) now: Passage,
    goal: Option<Passage>,
}

/// How long a change of what is between takes to be heard, in seconds.
const FOLLOW: f32 = 0.09;

impl Default for Muffle {
    fn default() -> Self {
        Self {
            now: Passage::open(Vec3::ZERO),
            goal: None,
        }
    }
}

impl Muffle {
    /// Whether it was ever told a goal: a sound that begins has none.
    pub(crate) fn begun(&self) -> bool {
        self.goal.is_some()
    }

    /// Goes there from now on; at once if the sound just begins.
    pub(crate) fn aim(&mut self, goal: Passage) {
        if self.goal.replace(goal).is_none() {
            self.now = goal;
        }
    }

    /// What a sound with this `volume` and `pan` is heard as.
    pub(crate) fn heard(&self, (volume, pan): (f32, f32)) -> super::SoundHeard {
        super::SoundHeard {
            volume,
            pan,
            through: self.now.gain,
            low_pass_hz: self.now.low_pass_hz,
        }
    }

    /// `dt` seconds along.
    pub(crate) fn advance(&mut self, dt: f32) {
        let Some(goal) = self.goal else { return };
        let share = 1.0 - (-dt.max(0.0) / FOLLOW).exp();
        let now = &mut self.now;
        now.gain += (goal.gain - now.gain) * share;
        // In steps of pitch, as the ear counts.
        now.low_pass_hz *= (goal.low_pass_hz / now.low_pass_hz).powf(share);
        let toward = now.toward.lerp(goal.toward, share);
        now.toward = if toward.length_squared() > 1e-4 {
            toward.normalize()
        } else {
            goal.toward
        };
    }
}

/// How long a cell is, in metres.
const CELL: f32 = 0.5;
/// The farthest a way round corners is followed, in cells.
const FAR: f32 = 60.0;
/// The work of one frame: a cell the wave passes counts 1, a line
/// [`LINE_WORK`] times that.
const WORK: i32 = 6000;
const LINE_WORK: i32 = 1;
/// How long a finished wave is used before the next, in seconds, when the
/// ear or a door moved.
const RENEW: f32 = 0.1;

/// Not asked yet.
const UNKNOWN: u8 = u8::MAX;
/// Wide open, of a way between two cells.
const WIDE: u8 = 100;

/// The way from one cell to the next along x, y and z: how much of it is
/// open, 0 to [`WIDE`]. The array wraps around: a cell keeps its place as
/// the ear moves along.
struct Ways {
    size: IVec3,
    ways: Vec<[u8; 3]>,
    /// The block of 4 x 4 x 4 cells each part of `ways` holds now.
    blocks: Vec<Option<IVec3>>,
    /// The state of what stands still these are of.
    made: Option<u64>,
    movers: Vec<Known>,
    /// How open the ways are that something that moves is near.
    moving: HashMap<(IVec3, u8), u8>,
    found: Vec<Mover>,
    /// What the ear is inside of: the wave begins in it.
    inside: Option<Entity>,
}

/// A thing that moves, as it was when its cells were asked.
struct Known {
    mover: Mover,
    seen: bool,
}

/// Along x, y and z.
const AXES: [IVec3; 3] = [IVec3::X, IVec3::Y, IVec3::Z];

impl Ways {
    fn new(flat: bool) -> Self {
        let size = if flat {
            IVec3::new(128, 128, 1)
        } else {
            IVec3::new(64, 32, 64)
        };
        let blocks = (size + 3) / 4;
        Self {
            size,
            ways: vec![[UNKNOWN; 3]; (size.x * size.y * size.z) as usize],
            blocks: vec![None; (blocks.x * blocks.y * blocks.z) as usize],
            made: None,
            movers: Vec::new(),
            moving: HashMap::new(),
            found: Vec::new(),
            inside: None,
        }
    }

    fn at(&self, cell: IVec3) -> usize {
        let s = self.size;
        let c = cell & (s - 1);
        (c.x + s.x * (c.y + s.y * c.z)) as usize
    }

    /// How open the way from `cell` to the next one along `axis` is.
    fn open<S: Space>(&mut self, space: &S, cell: IVec3, axis: usize, work: &mut i32) -> u8 {
        if !self.moving.is_empty()
            && let Some(&open) = self.moving.get(&(cell, axis as u8))
        {
            return open;
        }
        let block = cell >> 2;
        let blocks = (self.size + 3) / 4;
        let b: IVec3 = block & (blocks - 1);
        let slot = (b.x + blocks.x * (b.y + blocks.y * b.z)) as usize;
        if self.blocks[slot] != Some(block) {
            self.blocks[slot] = Some(block);
            let cells = if S::FLAT { IVec3::new(4, 4, 1) } else { IVec3::splat(4) };
            let first = block * 4 * IVec3::new(1, 1, i32::from(!S::FLAT));
            let (min, max) = (middle::<S>(first - 1), middle::<S>(first + cells));
            let fill = if space.empty(min.min(max), min.max(max)) {
                WIDE
            } else {
                UNKNOWN
            };
            *work -= LINE_WORK;
            for z in 0..cells.z {
                for y in 0..4 {
                    for x in 0..4 {
                        let at = self.at(first + IVec3::new(x, y, z));
                        self.ways[at] = [fill; 3];
                    }
                }
            }
        }
        let at = self.at(cell);
        let known = self.ways[at][axis];
        if known != UNKNOWN {
            return known;
        }
        let fixed = Seen {
            fixed_only: true,
            ..Seen::default()
        };
        let open = gap(space, cell, axis, 2, fixed, work);
        self.ways[at][axis] = open;
        open
    }

    /// Looks at what moves around `cell` again, but for what the ear is
    /// `inside` of. Whether anything changed.
    fn follow<S: Space>(&mut self, space: &S, cell: IVec3, inside: Option<Entity>, work: &mut i32) -> bool {
        let fixed = space.fixed_changes();
        let mut changed = self.made != Some(fixed);
        if changed {
            self.made = Some(fixed);
            self.blocks.fill(None);
        }
        // Where things were long ago isn't kept forever.
        if changed || self.inside != inside || self.moving.len() > 20_000 {
            changed = true;
            self.inside = inside;
            self.movers.clear();
            self.moving.clear();
        }
        let half = self.size / 2;
        self.found.clear();
        space.movers(middle::<S>(cell - half), middle::<S>(cell + half), &mut self.found);
        self.found.retain(|mover| Some(mover.entity) != inside);
        for known in &mut self.movers {
            known.seen = false;
        }
        for i in 0..self.found.len() {
            let mover = self.found[i];
            let old = self.movers.iter_mut().find(|k| k.mover.entity == mover.entity);
            let was = match old {
                Some(known) => {
                    known.seen = true;
                    if known.mover == mover {
                        continue;
                    }
                    Some(std::mem::replace(&mut known.mover, mover))
                }
                None => {
                    self.movers.push(Known { mover, seen: true });
                    None
                }
            };
            changed = true;
            if let Some(was) = was {
                self.ask_around(space, was, work);
            }
            self.ask_around(space, mover, work);
        }
        while let Some(i) = self.movers.iter().position(|k| !k.seen) {
            let gone = self.movers.swap_remove(i).mover;
            self.ask_around(space, gone, work);
            changed = true;
        }
        changed
    }

    /// Asks again how open the ways are where `mover` is.
    fn ask_around<S: Space>(&mut self, space: &S, mover: Mover, work: &mut i32) {
        let (min, max) = (cell_of::<S>(mover.min) - 1, cell_of::<S>(mover.max) + 1);
        let (min, max) = if S::FLAT {
            (min.with_z(0), max.with_z(0))
        } else {
            (min, max)
        };
        let seen = Seen {
            through: [self.inside, None],
            fixed_only: false,
        };
        // Something huge (a ship) isn't worth a cell each.
        let cells = (max - min + 1).max(IVec3::ONE);
        if cells.x.saturating_mul(cells.y).saturating_mul(cells.z) > 4096 {
            return;
        }
        for z in min.z..=max.z {
            for y in min.y..=max.y {
                for x in min.x..=max.x {
                    let cell = IVec3::new(x, y, z);
                    for (axis, step) in AXES.iter().enumerate().take(if S::FLAT { 2 } else { 3 }) {
                        // Only where the lines could meet it.
                        let (a, b) = (middle::<S>(cell), middle::<S>(cell + *step));
                        let wide = Vec3::splat(CELL * S::METRE * 0.5);
                        let (low, high) = (a.min(b) - wide, a.max(b) + wide);
                        if low.cmpgt(mover.max).any() || high.cmplt(mover.min).any() {
                            continue;
                        }
                        let open = gap(space, cell, axis, if S::FLAT { 12 } else { 6 }, seen, work);
                        self.moving.insert((cell, axis as u8), open);
                    }
                }
            }
        }
    }
}

/// The cell `point` is in.
fn cell_of<S: Space>(point: Vec3) -> IVec3 {
    let c = (point / (CELL * S::METRE))
        .floor()
        .clamp(Vec3::splat(-1e8), Vec3::splat(1e8));
    if S::FLAT {
        c.with_z(0.0).as_ivec3()
    } else {
        c.as_ivec3()
    }
}

/// The middle of `cell`.
fn middle<S: Space>(cell: IVec3) -> Vec3 {
    let p = (cell.as_vec3() + 0.5) * CELL * S::METRE;
    if S::FLAT { p.with_z(0.0) } else { p }
}

/// How much of the way from `cell` to the next one along `axis` is open, by
/// `n` lines side by side (and as many on top of each other, in 3D).
fn gap<S: Space>(space: &S, cell: IVec3, axis: usize, n: usize, seen: Seen, work: &mut i32) -> u8 {
    let (from, to) = (middle::<S>(cell), middle::<S>(cell + AXES[axis]));
    let aside = |i: usize| ((i as f32 + 0.5) / n as f32 - 0.5) * CELL * S::METRE;
    let (one, two) = (AXES[(axis + 1) % 3].as_vec3(), AXES[(axis + 2) % 3].as_vec3());
    let (one, two) = if S::FLAT {
        (if axis == 0 { Vec3::Y } else { Vec3::X }, Vec3::ZERO)
    } else {
        (one, two)
    };
    let rows = if S::FLAT { 1 } else { n };
    let mut open = 0;
    for j in 0..rows {
        for i in 0..n {
            let off = one * aside(i) + two * aside(j);
            open += usize::from(space.clear(from + off, to + off, seen));
        }
    }
    *work -= (rows * n) as i32 * LINE_WORK;
    (open * WIDE as usize / (rows * n)) as u8
}

/// A cell the wave reaches next, nearest first.
#[derive(PartialEq)]
struct Next(f32, IVec3);
impl Eq for Next {}
impl PartialOrd for Next {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Next {
    fn cmp(&self, other: &Self) -> Ordering {
        other.0.total_cmp(&self.0)
    }
}

/// How far the wave came in each cell around where it began.
#[derive(Default)]
struct Flow {
    /// The lowest cell of the box around the ear.
    origin: IVec3,
    size: IVec3,
    /// In cells, from the ear; infinite where it didn't come.
    far: Vec<f32>,
    /// The narrowest gap on the way, 0 to [`WIDE`].
    gap: Vec<u8>,
    next: BinaryHeap<Next>,
}

/// A gap as wide as this part of a cell is as good as an open one.
const ENOUGH: u8 = 50;

impl Flow {
    fn index(&self, cell: IVec3) -> Option<usize> {
        let c = cell - self.origin;
        let inside = c.cmpge(IVec3::ZERO).all() && c.cmplt(self.size).all();
        inside.then(|| (c.x + self.size.x * (c.y + self.size.y * c.z)) as usize)
    }

    /// Begins again at `ear`.
    fn begin<S: Space>(&mut self, space: &S, ear: Vec3, size: IVec3, seen: Seen) {
        let cell = cell_of::<S>(ear);
        self.origin = cell - size / 2;
        self.size = size;
        let cells = (size.x * size.y * size.z) as usize;
        self.far.clear();
        self.far.resize(cells, f32::INFINITY);
        self.gap.clear();
        self.gap.resize(cells, 0);
        self.next.clear();
        for corner in corners::<S>(ear) {
            let at = middle::<S>(corner);
            if space.clear(ear, at, seen)
                && let Some(i) = self.index(corner)
            {
                self.far[i] = ear.distance(at) / (CELL * S::METRE);
                self.gap[i] = WIDE;
                self.next.push(Next(self.far[i], corner));
            }
        }
    }

    /// Runs on until it is through (`true`) or the frame's `work` is done.
    fn run<S: Space>(&mut self, space: &S, ways: &mut Ways, work: &mut i32) -> bool {
        let axes = if S::FLAT { 2 } else { 3 };
        while let Some(Next(far, cell)) = self.next.pop() {
            let Some(i) = self.index(cell) else { continue };
            if far > self.far[i] {
                continue; // A nearer way was found since.
            }
            *work -= 1;
            for (axis, &step) in AXES.iter().enumerate().take(axes) {
                for step in [step, -step] {
                    let to = cell + step;
                    let Some(k) = self.index(to) else { continue };
                    if self.far[k] <= far {
                        continue;
                    }
                    let open = ways.open(space, cell.min(to), axis, work);
                    if open == 0 {
                        continue;
                    }
                    let (new, gap) = self.reach::<S>(space, ways, to, axes, work);
                    if new < self.far[k] - 1e-3 && new < FAR {
                        self.far[k] = new;
                        self.gap[k] = gap;
                        self.next.push(Next(new, to));
                    }
                }
            }
            if *work <= 0 {
                return self.next.is_empty();
            }
        }
        true
    }

    /// How far it is to `cell` from its neighbours, as a wave comes from
    /// them (slanting too, not only along the axes), and the narrowest gap.
    fn reach<S: Space>(&self, space: &S, ways: &mut Ways, cell: IVec3, axes: usize, work: &mut i32) -> (f32, u8) {
        let mut from = [f32::INFINITY; 3];
        let mut nearest = (f32::INFINITY, 0);
        for (axis, from) in from.iter_mut().enumerate().take(axes) {
            for step in [AXES[axis], -AXES[axis]] {
                let near = cell + step;
                let Some(i) = self.index(near) else { continue };
                if self.far[i].is_infinite() {
                    continue;
                }
                let open = ways.open(space, cell.min(near), axis, work);
                if open == 0 {
                    continue;
                }
                let open = (u16::from(open) * u16::from(WIDE) / u16::from(ENOUGH)).min(u16::from(WIDE)) as u8;
                // A wide way is worth a small detour.
                let far = self.far[i] + 2.0 * (1.0 - f32::from(open) / f32::from(WIDE));
                *from = from.min(far);
                if far < nearest.0 {
                    nearest = (far, self.gap[i].min(open));
                }
            }
        }
        from.sort_unstable_by(f32::total_cmp);
        // sum of (u - from)^2 = 1 over those that come before u.
        let mut u = from[0] + 1.0;
        for n in 2..=axes {
            if from[n - 1] >= u {
                break;
            }
            let sum: f32 = from[..n].iter().sum();
            let squares: f32 = from[..n].iter().map(|f| f * f).sum();
            let n = n as f32;
            let root = sum * sum - n * (squares - 1.0);
            if root < 0.0 {
                break;
            }
            u = (sum + root.sqrt()) / n;
        }
        (u, nearest.1)
    }
}

/// The cells whose middles are around `point`.
fn corners<S: Space>(point: Vec3) -> impl Iterator<Item = IVec3> {
    let low = cell_of::<S>(point - CELL * S::METRE * 0.5);
    (0..if S::FLAT { 4 } else { 8 }).map(move |i| low + IVec3::new(i & 1, (i >> 1) & 1, i >> 2))
}

/// The way of a sound round corners.
struct Way {
    /// In the world's units.
    length: f32,
    /// How much it turns, in radians.
    turns: f32,
    /// The narrowest gap, 0 to 1.
    gap: f32,
    /// The first point it goes to from the ear.
    toward: Vec3,
}

/// How many lines around the ear feel out the room.
const FEELERS: usize = 32;
/// How far they go, in metres.
const FEELER: f32 = 30.0;

/// The walls around the ear, for one world.
pub(crate) struct Walls {
    ways: Ways,
    /// The wave that is used, and the one that runs.
    flow: Flow,
    running: Flow,
    runs: bool,
    /// Whether `flow` holds one.
    ready: bool,
    /// Where the ear is, moved out of walls, and what it is inside of.
    ear: Vec3,
    inside: Option<Entity>,
    /// Where the last wave began, and how long ago.
    began: Vec3,
    age: f32,
    /// Seconds until the wave stops being kept up: no sound asked for it.
    wanted: f32,
    /// Reused by [`round`](Self::round).
    trail: Vec<Vec3>,
    /// How far it is all around, in metres; infinite where nothing is.
    feelers: [f32; FEELERS],
    /// The line that is measured next; how many were.
    feeler: usize,
    felt_at: Option<Vec3>,
}

impl Walls {
    pub(crate) fn new<S: Space>() -> Self {
        Self {
            ways: Ways::new(S::FLAT),
            flow: Flow::default(),
            running: Flow::default(),
            runs: false,
            ready: false,
            ear: Vec3::ZERO,
            inside: None,
            began: Vec3::INFINITY,
            age: 0.0,
            wanted: 0.0,
            trail: Vec::new(),
            feelers: [f32::INFINITY; FEELERS],
            feeler: 0,
            felt_at: None,
        }
    }

    /// The frame's part of the work, with the ear at `ear`.
    pub(crate) fn advance<S: Space>(&mut self, space: &S, ear: Vec3, dt: f32) {
        (self.ear, self.inside) = space.settle(ear);
        self.measure(space);
        self.age += dt;
        self.wanted -= dt;
        if self.wanted <= 0.0 {
            return;
        }
        let mut work = WORK;
        if !self.runs {
            let near = self.began.distance(self.ear) < 0.2 * CELL * S::METRE;
            if self.age < RENEW && self.ready {
                return;
            }
            let changed = self.ways.follow(space, cell_of::<S>(self.ear), self.inside, &mut work);
            if self.ready && near && !changed {
                self.age = 0.0;
                return;
            }
            self.running.begin(space, self.ear, self.ways.size, self.seen(None));
            (self.runs, self.began, self.age) = (true, self.ear, 0.0);
        }
        if self.running.run(space, &mut self.ways, &mut work) {
            std::mem::swap(&mut self.flow, &mut self.running);
            (self.runs, self.ready) = (false, true);
        }
    }

    fn seen(&self, source: Option<Entity>) -> Seen {
        Seen {
            through: [self.inside, source],
            fixed_only: false,
        }
    }

    /// What is left at the ear of a sound at `source`, which is as loud as
    /// `loud` says at a distance.
    pub(crate) fn passage<S: Space>(&mut self, space: &S, source: Vec3, loud: &dyn Fn(f32) -> f32) -> Passage {
        let straight = source - self.ear;
        let (at, inside) = space.settle(source);
        let seen = self.seen(inside);
        let Some(through) = through(space, self.ear, at, seen) else {
            return Passage::open(straight);
        };
        self.wanted = 1.0;
        let round = self.round(space, at, seen).map(|way| {
            let near = loud(self.ear.distance(source)).max(1e-6);
            let farther = (loud(way.length) / near).min(1.0);
            // Low notes go round corners better than high ones.
            let turned = 10.0f32.powf(-(3.0 * way.turns).min(9.0) / 20.0);
            Passage {
                gain: farther * turned * way.gap.powf(0.7),
                low_pass_hz: OPEN_HZ * (-0.9 * way.turns).exp() * (0.2 + 0.8 * way.gap),
                toward: (way.toward - self.ear).normalize_or_zero(),
            }
        });
        let through = Passage {
            toward: straight.normalize_or_zero(),
            ..through
        };
        match round {
            Some(round) => both(through, round),
            None => through,
        }
    }

    /// The way from `source` to the ear through the open air.
    fn round<S: Space>(&mut self, space: &S, source: Vec3, seen: Seen) -> Option<Way> {
        if !self.ready {
            return None;
        }
        let cell = CELL * S::METRE;
        let (mut best, mut start) = (f32::INFINITY, IVec3::ZERO);
        let mut enter = |flow: &Flow, near: Vec3| {
            for corner in corners::<S>(near) {
                let Some(i) = flow.index(corner) else { continue };
                if flow.far[i].is_infinite() {
                    continue;
                }
                let middle = middle::<S>(corner);
                let far = flow.far[i] * cell + middle.distance(source);
                if far < best && space.clear(source, middle, seen) {
                    (best, start) = (far, corner);
                }
            }
        };
        if self.flow.index(cell_of::<S>(source)).is_some() {
            enter(&self.flow, source);
        } else {
            // Too far for the cells: where a line enters them, straight on,
            // over what is in between, and at its sides.
            let low = middle::<S>(self.flow.origin + 1);
            let high = middle::<S>(self.flow.origin + self.flow.size - 2);
            let to = source - self.ear;
            let edge = |from: f32, to: f32, low: f32, high: f32| {
                if to > 0.0 {
                    (high - from) / to
                } else if to < 0.0 {
                    (low - from) / to
                } else {
                    f32::INFINITY
                }
            };
            let (e, x) = (self.ear, edge(self.ear.x, to.x, low.x, high.x));
            let share = x.min(edge(e.y, to.y, low.y, high.y));
            let share = if S::FLAT {
                share
            } else {
                share.min(edge(e.z, to.z, low.z, high.z))
            };
            let door = e + to * share.clamp(0.0, 1.0);
            let ahead = to.normalize_or_zero();
            let aside = if S::FLAT {
                ahead.cross(Vec3::Z)
            } else {
                ahead.cross(Vec3::Y)
            };
            let up = if S::FLAT { Vec3::ZERO } else { Vec3::Y };
            for off in [
                Vec3::ZERO,
                up * 2.5,
                up * 5.0,
                aside * 4.0,
                aside * -4.0,
                aside * 9.0,
                aside * -9.0,
            ] {
                enter(&self.flow, (door + off * S::METRE).clamp(low, high));
            }
        }
        if best.is_infinite() {
            return None;
        }
        // Back to the ear from cell to cell, each time to the nearest one.
        let flow = &self.flow;
        self.trail.clear();
        self.trail.push(source);
        let (mut at, mut far) = (start, flow.far[flow.index(start)?]);
        let gap = f32::from(flow.gap[flow.index(start)?]) / f32::from(WIDE);
        self.trail.push(middle::<S>(at));
        let mut work = 0;
        while far > 1.0 && self.trail.len() < 400 {
            let mut near = None;
            for (axis, step) in AXES.iter().enumerate().take(if S::FLAT { 2 } else { 3 }) {
                for to in [at + *step, at - *step] {
                    let Some(i) = flow.index(to) else { continue };
                    if flow.far[i] < far && self.ways.open(space, at.min(to), axis, &mut work) > 0 {
                        (near, far) = (Some(to), flow.far[i]);
                    }
                }
            }
            let Some(to) = near else { break };
            at = to;
            self.trail.push(middle::<S>(at));
        }
        self.trail.push(self.ear);
        self.trail.reverse();
        // Pulled tight, from the ear: each time as far as can be seen.
        let trail = &self.trail;
        let last = trail.len() - 1;
        let (mut i, mut length, mut turns) = (0, 0.0, 0.0);
        let mut toward = None;
        let mut heading: Option<Vec3> = None;
        while i < last {
            let sees = |k: usize| space.clear(trail[i], trail[k], seen);
            // Doubling steps, then halving the last.
            let (mut near, mut step) = (i + 1, 2);
            while near < last && sees((i + step).min(last)) {
                near = (i + step).min(last);
                step *= 2;
            }
            let mut blocked = (i + step).min(last + 1);
            while blocked - near > 1 {
                let between = usize::midpoint(near, blocked);
                if sees(between) {
                    near = between
                } else {
                    blocked = between
                }
            }
            let part = trail[near] - trail[i];
            length += part.length();
            if let Some(before) = heading {
                turns += before.angle_between(part);
            }
            if part.length_squared() > 1e-6 {
                heading = Some(part);
                toward.get_or_insert(trail[near]);
            }
            i = near;
        }
        Some(Way {
            length,
            turns: if turns.is_finite() { turns.min(2.8) } else { 0.0 },
            gap,
            toward: toward?,
        })
    }

    /// Feels out the room around the ear: a few lines a frame, all of them
    /// after a jump.
    fn measure<S: Space>(&mut self, space: &S) {
        let jumped = self
            .felt_at
            .is_none_or(|at| at.distance_squared(self.ear) > (3.0 * S::METRE).powi(2));
        for _ in 0..if jumped { FEELERS } else { 2 } {
            let i = self.feeler;
            self.feeler = (i + 1) % FEELERS;
            let to = feeler::<S>(i) * FEELER * S::METRE;
            let hit = space.surface(self.ear, self.ear + to, self.seen(None));
            self.feelers[i] = hit.map_or(f32::INFINITY, |(far, _)| far / S::METRE);
        }
        self.felt_at = Some(self.ear);
    }

    /// How closed in the ear is, 0 (outdoors) to 1, and how far the walls are,
    /// in metres.
    pub(crate) fn room(&self) -> (f32, f32) {
        if self.felt_at.is_none() {
            return (0.0, 0.0);
        }
        let hits = self.feelers.iter().filter(|far| far.is_finite());
        let (count, sum) = hits.fold((0, 0.0), |(n, sum), far| (n + 1, sum + far));
        // The ground alone is half of everything around.
        let closed = (count as f32 / FEELERS as f32 * 2.0 - 1.0).max(0.0);
        (closed * closed, sum / (count.max(1) as f32))
    }
}

/// The direction of line `i` of the [`FEELERS`], evenly all around; those
/// after each other lie far apart.
fn feeler<S: Space>(i: usize) -> Vec3 {
    let i = (i * 13 % FEELERS) as f32 + 0.5;
    if S::FLAT {
        let (sin, cos) = (i / FEELERS as f32 * std::f32::consts::TAU).sin_cos();
        return Vec3::new(cos, sin, 0.0);
    }
    let y = 1.0 - 2.0 * i / FEELERS as f32;
    let (sin, cos) = (i * 2.399_963).sin_cos();
    let flat = (1.0 - y * y).sqrt();
    Vec3::new(cos * flat, y, sin * flat)
}

/// Two ways at once: as loud as both together, and as clear as the louder.
fn both(a: Passage, b: Passage) -> Passage {
    let (x, y) = (a.gain * a.gain, b.gain * b.gain);
    let sum = x + y;
    if sum <= 1e-12 {
        return a;
    }
    let toward = a.toward * x + b.toward * y;
    Passage {
        gain: sum.sqrt().min(1.0),
        low_pass_hz: ((x * a.low_pass_hz.ln() + y * b.low_pass_hz.ln()) / sum).exp(),
        toward: if toward.length_squared() > 1e-8 * sum * sum {
            toward.normalize()
        } else {
            b.toward
        },
    }
}

/// What the walls on a line take away.
struct Taken {
    /// In dB.
    quieter: f32,
    hz: f32,
    count: i32,
}

impl Default for Taken {
    fn default() -> Self {
        Self {
            quieter: 0.0,
            hz: OPEN_HZ,
            count: 0,
        }
    }
}

impl Taken {
    /// One more wall, `thick` in metres: a door takes 11 dB, 20 cm of wall
    /// 16, half a metre 25.
    fn add(&mut self, thick: f32) {
        self.quieter += 10.0 + 30.0 * thick.min(1.0);
        self.hz = self.hz.min((1200.0 * (-4.0 * thick).exp()).max(150.0));
        self.count += 1;
    }
}

/// How thick a single surface counts, in metres: a door, a sheet.
const THIN: f32 = 0.04;
/// The most surfaces that are looked at on one line.
const SURFACES: usize = 16;

/// What comes through what is on the line from `from` to `to`; `None` if
/// nothing is.
fn through<S: Space>(space: &S, from: Vec3, to: Vec3, seen: Seen) -> Option<Passage> {
    if space.clear(from, to, seen) {
        return None;
    }
    let (length, ahead) = (from.distance(to), (to - from).normalize_or_zero());
    let mut at = [0.0f32; SURFACES];
    let mut count = 0;
    let (mut done, step) = (0.0, 0.01 * S::METRE);
    while count < SURFACES && done < length {
        let Some((far, _)) = space.surface(from + ahead * done, to, seen) else {
            break;
        };
        at[count] = done + far;
        count += 1;
        done += far + step;
    }
    let mut walls = Taken::default();
    // From each surface to the next it is solid or not; what is solid
    // without a break is one wall. Two faces of a mesh close to each other
    // are the two sides of one.
    let (mut thick, mut after_solid) = (0.0, false);
    for k in 0..count {
        let next = (k + 1 < count).then(|| at[k + 1] - at[k]);
        let solid = next.is_some_and(|gap| {
            let between = from + ahead * (at[k] + gap * 0.5);
            gap < 0.5 * S::METRE && !after_solid || !space.clear(between, between + ahead * step * 0.1, seen)
        });
        if solid {
            thick += next.unwrap_or(0.0) / S::METRE;
        } else {
            if !after_solid || thick > 0.0 {
                walls.add(thick.max(THIN));
            }
            thick = 0.0;
        }
        after_solid = solid;
    }
    if walls.count == 0 {
        walls.add(THIN);
    }
    Some(Passage {
        gain: 10.0f32.powf(-walls.quieter.min(50.0) / 20.0),
        low_pass_hz: (walls.hz * 0.7f32.powi(walls.count - 1)).max(100.0),
        toward: ahead,
    })
}
