//! Ambient emitters: looping sounds placed in a large world (rivers, surf,
//! forests, town squares, machinery), registered once and heard when the
//! listener comes near.
//!
//! An emitter costs no voice and no decoding while it is out of earshot:
//! the engine keeps it in a grid of 256 m cells on the ground plane (x and
//! z), each cell listing the emitters that can be heard from somewhere in
//! it, so a frame looks only at the emitters listed in the listener's cell.
//! The work per frame depends on how many emitters are near the listener,
//! not on how many there are.
//!
//! In earshot an emitter gets a voice, which the voice limits rank like any
//! other sound ([`Audio::set_voice_limit`], priority, then loudness): past
//! the limit it is virtual (followed, not mixed), and a heard one gives up
//! its place to a clearly louder one with a short fade, so neither clicks.
//!
//! Positions are absolute [`DVec3`]s, in the world's own coordinates
//! however far from the origin; the listener is placed there through
//! [`ctx.gfx.world_origin()`](crate::gfx::Graphics::world_origin), so a
//! game that shifts the origin ([`origin::shift`](crate::origin::shift))
//! keeps every emitter where it was, with nothing to move.
use super::rooms::{Between, Placed, SoundHeard, Turn, muffle};
use super::spatial::{AudioListener3D, Motion, blend, doppler, gain, pan};
use super::walls::Muffle;
use super::{Audio, AudioSettings3D, Playing, Sound};
use glam::{DVec3, Vec3};
use ponko_audio::mix;
use std::collections::HashMap;

/// The grid's cells: 256 m squares on the ground plane.
const CELL: f64 = 256.0;
/// Half a cell's diagonal: a cell lists everything heard from any point of
/// it, measured from its centre.
const HALF_DIAGONAL: f64 = CELL * std::f64::consts::FRAC_1_SQRT_2;
/// The farthest an emitter is heard, whatever its `max_distance`.
const MAX_REACH: f64 = 100_000.0;
/// How long an emitter's voice fades out when it leaves earshot or is
/// removed.
const LEAVE_FADE: f32 = 0.1;

/// Where an ambient emitter's sound comes from. Positions are absolute
/// world coordinates in metres.
///
/// An area (a line, a polyline, a region) is heard from its point nearest
/// the listener: a river from its nearest bank as the listener walks
/// along it, a forest from its edge, and all around inside it.
///
/// ```
/// use ponko::audio::AmbientShape;
/// use ponko::math::DVec3;
/// let river = AmbientShape::polyline([DVec3::ZERO, DVec3::new(100.0, 0.0, 0.0), DVec3::new(100.0, 0.0, 100.0)]);
/// assert_eq!(river.nearest(DVec3::new(50.0, 0.0, -20.0)), DVec3::new(50.0, 0.0, 0.0));
/// let forest = AmbientShape::region(DVec3::new(0.0, 0.0, 0.0), DVec3::new(500.0, 30.0, 500.0));
/// assert_eq!(forest.nearest(DVec3::new(250.0, 2.0, 250.0)), DVec3::new(250.0, 2.0, 250.0), "inside");
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum AmbientShape {
    /// One point: a fountain, a machine, a bird in a tree.
    Point(DVec3),
    /// A line through the points, in order: a river, a coast, a road. One
    /// point is a point; none is never heard.
    Polyline(Vec<DVec3>),
    /// An axis-aligned box between two corners: a forest, a field, a town.
    /// Heard from its nearest point outside, and all around inside.
    Region {
        /// One corner.
        min: DVec3,
        /// The opposite corner.
        max: DVec3,
    },
}

/// All along the path: a river, a road.
impl From<&crate::path::Path> for AmbientShape {
    fn from(path: &crate::path::Path) -> Self {
        let mut points: Vec<DVec3> = path.line().iter().map(|p| p.as_dvec3()).collect();
        points.extend(points.first().copied().filter(|_| path.is_closed()));
        Self::Polyline(points)
    }
}

impl AmbientShape {
    /// A point.
    #[must_use]
    pub const fn point(at: DVec3) -> Self {
        Self::Point(at)
    }

    /// A straight line from `a` to `b`.
    #[must_use]
    pub fn line(a: DVec3, b: DVec3) -> Self {
        Self::Polyline(vec![a, b])
    }

    /// A line through `points`, in order.
    #[must_use]
    pub fn polyline(points: impl Into<Vec<DVec3>>) -> Self {
        Self::Polyline(points.into())
    }

    /// An axis-aligned box with corners `a` and `b`, in any order.
    #[must_use]
    pub fn region(a: DVec3, b: DVec3) -> Self {
        Self::Region {
            min: a.min(b),
            max: a.max(b),
        }
    }

    /// The shape's point nearest `to`: where the sound comes from. `to`
    /// itself inside a region; `to` for a polyline with no points.
    #[must_use]
    pub fn nearest(&self, to: DVec3) -> DVec3 {
        let mut best = to;
        let mut best_d = f64::INFINITY;
        for part in 0..self.parts() {
            let p = self.part_nearest(part, to);
            let d = p.distance_squared(to);
            if d < best_d {
                (best, best_d) = (p, d);
            }
        }
        best
    }

    /// How many pieces the grid files the shape under: a polyline's
    /// segments, or one.
    fn parts(&self) -> u32 {
        match self {
            Self::Point(_) | Self::Region { .. } => 1,
            Self::Polyline(points) => match points.len() {
                0 => 0,
                1 => 1,
                n => u32::try_from(n - 1).unwrap_or(u32::MAX),
            },
        }
    }

    /// The nearest point to `to` on piece `part`.
    fn part_nearest(&self, part: u32, to: DVec3) -> DVec3 {
        match self {
            Self::Point(p) => *p,
            Self::Region { min, max } => to.max(min.min(*max)).min(min.max(*max)),
            Self::Polyline(points) => {
                let i = part as usize;
                match (points.get(i), points.get(i + 1)) {
                    (Some(&a), Some(&b)) => {
                        let ab = b - a;
                        let len2 = ab.length_squared();
                        if len2 <= 0.0 {
                            return a;
                        }
                        a + ab * ((to - a).dot(ab) / len2).clamp(0.0, 1.0)
                    }
                    (Some(&a), None) => a,
                    _ => to,
                }
            }
        }
    }

    /// Piece `part`'s ends (a polyline segment), or its two corners.
    fn part_ends(&self, part: u32) -> (DVec3, DVec3) {
        match self {
            Self::Point(p) => (*p, *p),
            Self::Region { min, max } => (min.min(*max), min.max(*max)),
            Self::Polyline(points) => {
                let i = part as usize;
                let a = points.get(i).copied().unwrap_or(DVec3::NAN);
                (a, points.get(i + 1).copied().unwrap_or(a))
            }
        }
    }
}

/// A looping sound placed in the world, for
/// [`Audio::add_ambient`]: what plays, where it comes from, how it fades
/// with distance (`settings`, the same as a positional sound's) and how
/// it ranks against the voice limits.
///
/// An emitter always loops (`settings.sound.looping` is ignored). Its
/// voice starts where the loop would be had it played all along, each
/// emitter at its own offset, so many emitters of one sound don't play in
/// step. Doppler applies to points only: an area's nearest point slides
/// as the listener moves, which isn't motion.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::audio::{AmbientEmitter, AmbientShape};
/// use ponko::math::DVec3;
/// # fn f(ctx: &mut Ctx, surf: Sound) {
/// let coast = AmbientShape::polyline(vec![DVec3::new(0.0, 0.0, 0.0), DVec3::new(4_000.0, 0.0, 900.0)]);
/// let settings = ponko::d3::AudioSettings::default().with_min_distance(20.0).with_max_distance(600.0);
/// ctx.audio.add_ambient(AmbientEmitter::new(surf, coast).with_settings(settings).with_priority(100));
/// # }
/// ```
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct AmbientEmitter {
    /// The loop to play.
    pub sound: Sound,
    /// Where it comes from.
    pub shape: AmbientShape,
    /// Volume, speed, bus, effects, distances and rolloff. Heard up to
    /// `max_distance` from the shape (at most 100 km). The bus applies
    /// when its voice starts.
    pub settings: AudioSettings3D,
    /// Rank against the voice limits, 0–255, higher first
    /// ([`DEFAULT_PRIORITY`](super::DEFAULT_PRIORITY) unless set).
    pub priority: u8,
}

impl AmbientEmitter {
    /// `sound` from `shape`, with default settings (full volume within
    /// 1 m, logarithmic rolloff, silent past 100 m) and priority.
    #[must_use]
    pub fn new(sound: Sound, shape: AmbientShape) -> Self {
        Self {
            sound,
            shape,
            settings: AudioSettings3D::default(),
            priority: super::DEFAULT_PRIORITY,
        }
    }

    /// The same, with [`settings`](Self::settings) set to `settings`.
    #[must_use]
    pub fn with_settings(mut self, settings: AudioSettings3D) -> Self {
        self.settings = settings;
        self
    }

    /// The same, with [`priority`](Self::priority) set to `priority`.
    #[must_use]
    pub fn with_priority(mut self, priority: u8) -> Self {
        self.priority = priority;
        self
    }
}

/// An ambient emitter, from [`Audio::add_ambient`]. Stays valid until
/// [`Audio::remove_ambient`]; a removed emitter's id is never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AmbientId {
    index: u32,
    generation: u32,
}

/// How an emitter in earshot is heard, from [`Audio::ambient_heard`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct AmbientHeard {
    /// Its voice: virtual past the voice limits
    /// ([`Audio::is_virtual`]); effects change with
    /// [`Audio::set_effects`].
    pub voice: Playing,
    /// Where the sound comes from: the shape's point nearest the listener.
    pub nearest: DVec3,
    /// From the listener to `nearest`, metres.
    pub distance: f64,
    /// What distance and walls leave of the volume, 0–1.
    pub gain: f32,
    /// Stereo panning, -1 (left) to 1 (right). Within the minimum
    /// distance it narrows to the middle, so a sound all around (inside a
    /// region, on a river bank) doesn't jump from one ear to the other.
    pub pan: f32,
}

/// The ambient emitters at the last update, from
/// [`Audio::ambient_stats`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct AmbientStats {
    /// Emitters added and not removed.
    pub registered: u32,
    /// Pieces of emitters the last update measured: those listed in the
    /// listener's grid cell. The update's cost follows this number.
    pub checked: u32,
    /// Emitters in earshot, each with a voice (heard or virtual).
    pub in_range: u32,
}

/// A piece of an emitter the grid lists in a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    slot: u32,
    part: u32,
}

struct Slot {
    generation: u32,
    emitter: Option<AmbientEmitter>,
    /// The distance it was filed in the grid with.
    reach: f64,
    /// Seconds into the loop it is ahead of the shared clock.
    offset: f64,
    voice: Option<Playing>,
    /// The update that last measured it, and what it found.
    stamp: u32,
    distance: f64,
    nearest: DVec3,
    /// A point emitter's position at the last update, and its velocity.
    last: Option<(DVec3, Motion)>,
    gain: f32,
    pan: f32,
    /// What walls leave of it.
    muffle: Muffle,
}

/// Every ambient emitter, the grid, and the update's reused lists.
#[derive(Default)]
pub(crate) struct AmbientState {
    slots: Vec<Slot>,
    free: Vec<u32>,
    cells: HashMap<(i32, i32), Vec<Entry>>,
    /// Slots with a voice.
    active: Vec<u32>,
    /// Slots measured by the current update.
    touched: Vec<u32>,
    stamp: u32,
    /// Seconds of ambience: where every loop is.
    clock: f64,
    registered: u32,
    checked: u32,
}

fn cell_index(v: f64) -> i32 {
    // Saturating: a far-off coordinate lands in the edge cell.
    (v / CELL).floor().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

fn cell_of(p: DVec3) -> (i32, i32) {
    (cell_index(p.x), cell_index(p.z))
}

fn cell_centre((x, z): (i32, i32)) -> DVec3 {
    DVec3::new((f64::from(x) + 0.5) * CELL, 0.0, (f64::from(z) + 0.5) * CELL)
}

/// The distance an emitter with `settings` is heard to, as the rolloff
/// has it (silent at `max_distance`), within the grid's limit.
fn reach(settings: &AudioSettings3D) -> f64 {
    let min = settings.min_distance.max(0.001);
    let max = settings.max_distance.max(min + 0.001);
    if max.is_finite() {
        f64::from(max).min(MAX_REACH)
    } else {
        MAX_REACH
    }
}

/// The extra distance an emitter in earshot keeps its voice for, so one
/// at the edge doesn't start and stop as the listener steps back and forth.
fn hysteresis(reach: f64) -> f64 {
    1.0 + reach * 0.02
}

/// The cells a point heard up to `reach` is filed in: first and last along
/// x, then along z.
fn point_cells(p: DVec3, reach: f64) -> (i32, i32, i32, i32) {
    (
        cell_index(p.x - reach),
        cell_index(p.x + reach),
        cell_index(p.z - reach),
        cell_index(p.z + reach),
    )
}

/// Calls `visit` with each cell piece `part` of `shape` is heard from at
/// `reach`, each cell once in a row. The same arguments always visit the
/// same cells, so removing undoes adding.
fn for_each_cell(shape: &AmbientShape, part: u32, reach: f64, mut visit: impl FnMut((i32, i32))) {
    let (a, b) = shape.part_ends(part);
    if !(a.is_finite() && b.is_finite()) {
        return;
    }
    let square = |centre_lo: DVec3, centre_hi: DVec3, pad: f64, visit: &mut dyn FnMut((i32, i32))| {
        let (x0, x1) = (cell_index(centre_lo.x - pad), cell_index(centre_hi.x + pad));
        let (z0, z1) = (cell_index(centre_lo.z - pad), cell_index(centre_hi.z + pad));
        for x in x0..=x1 {
            for z in z0..=z1 {
                let cell = (x, z);
                let centre = cell_centre(cell);
                let near = shape.part_nearest(part, DVec3::new(centre.x, a.y, centre.z));
                let flat = DVec3::new(near.x - centre.x, 0.0, near.z - centre.z);
                if flat.length() <= reach + HALF_DIAGONAL {
                    visit(cell);
                }
            }
        }
    };
    match shape {
        // The corners too, which it isn't heard from: a point that moves is
        // filed anew only when its square covers other cells.
        AmbientShape::Point(p) => {
            let (x0, x1, z0, z1) = point_cells(*p, reach);
            for x in x0..=x1 {
                for z in z0..=z1 {
                    visit((x, z));
                }
            }
        }
        AmbientShape::Region { .. } => square(a, b, reach, &mut visit),
        AmbientShape::Polyline(_) => {
            // Walk along the segment half a cell at a time, filing the
            // cells around each step: a long diagonal segment files a
            // band, not its whole bounding box.
            let length = DVec3::new(b.x - a.x, 0.0, b.z - a.z).length();
            let steps = (length / (CELL * 0.5)).ceil().clamp(1.0, 1e7) as u64;
            for step in 0..=steps {
                let at = a.lerp(b, step as f64 / steps as f64);
                square(at, at, reach + CELL * 0.5, &mut visit);
            }
        }
    }
}

impl AmbientState {
    fn insert(&mut self, slot: u32) {
        let Some(s) = self.slots.get(slot as usize) else {
            return;
        };
        let Some(emitter) = &s.emitter else {
            return;
        };
        let cells = &mut self.cells;
        for part in 0..emitter.shape.parts() {
            let entry = Entry { slot, part };
            for_each_cell(&emitter.shape, part, s.reach, |cell| {
                let list = cells.entry(cell).or_default();
                // Only this piece is being filed, so a repeat visit to a
                // cell finds it last.
                if list.last() != Some(&entry) {
                    list.push(entry);
                }
            });
        }
    }

    fn remove(&mut self, slot: u32) {
        let Some(s) = self.slots.get(slot as usize) else {
            return;
        };
        let Some(emitter) = &s.emitter else {
            return;
        };
        let cells = &mut self.cells;
        for part in 0..emitter.shape.parts() {
            for_each_cell(&emitter.shape, part, s.reach, |cell| {
                // Emptied cells stay: an emitter moving back and forth
                // over them refiles without allocating.
                if let Some(list) = cells.get_mut(&cell) {
                    list.retain(|e| e.slot != slot);
                }
            });
        }
    }

    fn slot(&self, id: AmbientId) -> Option<&Slot> {
        self.slots
            .get(id.index as usize)
            .filter(|s| s.generation == id.generation && s.emitter.is_some())
    }
}

/// An emitter's own offset into its loop, as a fraction, from its slot.
fn offset_fraction(slot: u32) -> f64 {
    let mut x = u64::from(slot).wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

impl Audio {
    /// Places a looping sound in the world: heard when the listener comes
    /// within its `settings.max_distance` of its shape, silent and free
    /// (no voice, no decoding) until then. Register every emitter of a
    /// level or a whole world once; the engine decides each frame which
    /// ones play.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::audio::{AmbientEmitter, AmbientShape};
    /// use ponko::math::DVec3;
    /// #[derive(Clone, Copy)]
    /// struct Emitters(AmbientId, AmbientId);
    /// # use ponko::audio::AmbientId;
    /// Game::new("t", 1, 1)
    ///     .headless_frames(true) // whole frames, with the frame's sound update
    ///     .setup(|ctx| {
    ///         let hum = ctx.audio.create(8_000, &[0.1; 8_000]);
    ///         let near = ctx.audio.add_ambient(AmbientEmitter::new(hum, AmbientShape::point(DVec3::new(5.0, 0.0, 0.0))));
    ///         let far = ctx.audio.add_ambient(AmbientEmitter::new(hum, AmbientShape::point(DVec3::new(5_000.0, 0.0, 0.0))));
    ///         ctx.world.insert_resource(Emitters(near, far));
    ///     })
    ///     .system(|ctx: &mut Ctx| {
    ///         let Emitters(near, far) = *ctx.world.resource::<Emitters>();
    ///         if ctx.time.frame() > 1 { // after the first frame's sound update
    ///             assert!(ctx.audio.ambient_heard(near).is_some(), "in earshot: a voice");
    ///             assert!(ctx.audio.ambient_heard(far).is_none(), "out of earshot: nothing");
    ///         }
    ///     })
    ///     .run_headless(3);
    /// ```
    pub fn add_ambient(&mut self, emitter: AmbientEmitter) -> AmbientId {
        let mut emitter = emitter;
        emitter.settings.sound.looping = true;
        let state = &mut self.ambient;
        let index = match state.free.pop() {
            Some(index) => index,
            None => {
                state.slots.push(Slot {
                    generation: 0,
                    emitter: None,
                    reach: 0.0,
                    offset: 0.0,
                    voice: None,
                    stamp: 0,
                    distance: f64::INFINITY,
                    nearest: DVec3::ZERO,
                    last: None,
                    gain: 0.0,
                    pan: 0.0,
                    muffle: Muffle::default(),
                });
                u32::try_from(state.slots.len() - 1).unwrap_or(u32::MAX)
            }
        };
        let generation = {
            let Some(slot) = state.slots.get_mut(index as usize) else {
                return AmbientId { index, generation: 0 };
            };
            slot.reach = reach(&emitter.settings);
            slot.offset = offset_fraction(index) * f64::from(emitter.sound.seconds());
            slot.voice = None;
            slot.stamp = 0;
            slot.last = None;
            slot.emitter = Some(emitter);
            slot.generation
        };
        state.insert(index);
        state.registered += 1;
        AmbientId { index, generation }
    }

    /// Removes an emitter; its voice fades out. Whether it was there.
    pub fn remove_ambient(&mut self, id: AmbientId) -> bool {
        if self.ambient.slot(id).is_none() {
            return false;
        }
        let state = &mut self.ambient;
        state.remove(id.index);
        state.active.retain(|&s| s != id.index);
        let mut voice = None;
        if let Some(slot) = state.slots.get_mut(id.index as usize) {
            slot.emitter = None;
            slot.generation = slot.generation.wrapping_add(1);
            voice = slot.voice.take();
        }
        state.free.push(id.index);
        state.registered -= 1;
        if let Some(voice) = voice {
            self.fade_out(voice, LEAVE_FADE);
        }
        true
    }

    /// Moves or reshapes an emitter, such as a machine on a moving
    /// vehicle; its voice carries on. Moving a point within the cells it
    /// is filed under (the usual frame-to-frame step) touches only the
    /// emitter itself. Whether it was there.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::audio::{AmbientEmitter, AmbientShape};
    /// use ponko::math::DVec3;
    /// # fn f(ctx: &mut Ctx, engine: ponko::audio::AmbientId, at: DVec3) {
    /// ctx.audio.set_ambient_shape(engine, AmbientShape::point(at));
    /// # }
    /// ```
    pub fn set_ambient_shape(&mut self, id: AmbientId, shape: AmbientShape) -> bool {
        let Some(slot) = self.ambient.slot(id) else {
            return false;
        };
        let refile = match (&slot.emitter.as_ref().map(|e| &e.shape), &shape) {
            (Some(AmbientShape::Point(old)), AmbientShape::Point(new)) => {
                !(old.is_finite() && new.is_finite()) || point_cells(*old, slot.reach) != point_cells(*new, slot.reach)
            }
            _ => true,
        };
        if refile {
            self.ambient.remove(id.index);
        }
        if let Some(emitter) = self
            .ambient
            .slots
            .get_mut(id.index as usize)
            .and_then(|s| s.emitter.as_mut())
        {
            emitter.shape = shape;
        }
        if refile {
            self.ambient.insert(id.index);
        }
        true
    }

    /// Changes an emitter's settings. Volume, speed, distances, rolloff
    /// and effects apply to its voice at once; a new bus when it next
    /// comes into earshot. Whether it was there.
    pub fn set_ambient_settings(&mut self, id: AmbientId, settings: AudioSettings3D) -> bool {
        let Some(slot) = self.ambient.slot(id) else {
            return false;
        };
        let mut settings = settings;
        settings.sound.looping = true;
        let new_reach = reach(&settings);
        let refile = new_reach != slot.reach;
        let effects_changed = slot
            .emitter
            .as_ref()
            .is_some_and(|e| e.settings.effects != settings.effects);
        let voice = slot.voice;
        if refile {
            self.ambient.remove(id.index);
        }
        if let Some(slot) = self.ambient.slots.get_mut(id.index as usize) {
            slot.reach = new_reach;
            if let Some(emitter) = &mut slot.emitter {
                emitter.settings = settings;
            }
        }
        if refile {
            self.ambient.insert(id.index);
        }
        if effects_changed && let Some(voice) = voice {
            self.set_effects(voice, settings.effects);
        }
        true
    }

    /// Changes an emitter's rank against the voice limits, 0–255; applies
    /// to its voice at once. Whether it was there.
    pub fn set_ambient_priority(&mut self, id: AmbientId, priority: u8) -> bool {
        let Some(slot) = self.ambient.slot(id) else {
            return false;
        };
        let voice = slot.voice;
        if let Some(emitter) = self
            .ambient
            .slots
            .get_mut(id.index as usize)
            .and_then(|s| s.emitter.as_mut())
        {
            emitter.priority = priority;
        }
        if let Some(voice) = voice {
            self.set_priority(voice, priority);
        }
        true
    }

    /// An emitter as added and changed since; `None` once removed.
    #[must_use]
    pub fn ambient(&self, id: AmbientId) -> Option<&AmbientEmitter> {
        self.ambient.slot(id)?.emitter.as_ref()
    }

    /// How an emitter is heard: `None` while it is out of earshot (it has
    /// no voice) or removed. Updated once a frame, after the systems.
    #[must_use]
    pub fn ambient_heard(&self, id: AmbientId) -> Option<AmbientHeard> {
        let slot = self.ambient.slot(id)?;
        Some(AmbientHeard {
            voice: slot.voice?,
            nearest: slot.nearest,
            distance: slot.distance,
            gain: slot.gain,
            pan: slot.pan,
        })
    }

    /// [`heard`](Self::heard) for an emitter's voice.
    pub(super) fn ambient_voice(&self, playing: Playing) -> Option<SoundHeard> {
        let mut heard = self
            .ambient
            .active
            .iter()
            .filter_map(|&i| self.ambient.slots.get(i as usize));
        let slot = heard.find(|slot| slot.voice == Some(playing))?;
        let volume = slot.emitter.as_ref()?.settings.sound.volume * slot.gain;
        Some(slot.muffle.heard((volume, slot.pan)))
    }

    /// How many emitters there are, how many the last update measured and
    /// how many are in earshot.
    #[must_use]
    pub fn ambient_stats(&self) -> AmbientStats {
        let state = &self.ambient;
        AmbientStats {
            registered: state.registered,
            checked: state.checked,
            in_range: u32::try_from(state.active.len()).unwrap_or(u32::MAX),
        }
    }

    /// The frame's ambient work: measures the emitters listed in the
    /// listener's cell, starts the voices of those that came into earshot,
    /// fades out those that left, and moves the others. `ears` is the
    /// listener's absolute position; `velocity` its velocity, for doppler;
    /// `dt` the frame's seconds and `step` a simulation step's.
    /// Allocates nothing unless a voice starts.
    /// `listener` is the same place in the scene's coordinates, as the walls
    /// `between` are.
    pub(super) fn update_ambient(
        &mut self,
        ears: DVec3,
        listener: AudioListener3D,
        velocity: Vec3,
        (turn, step): (Turn, f32),
        between: &mut Option<&mut dyn Between>,
    ) {
        let (rotation, dt) = (listener.rotation, turn.dt);
        let room = self.around.echo();
        let state = &mut self.ambient;
        if state.active.is_empty() && state.registered == 0 {
            state.checked = 0;
            return;
        }
        if !ears.is_finite() {
            return;
        }
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        state.clock += f64::from(dt);
        state.stamp = state.stamp.wrapping_add(1).max(1);
        let stamp = state.stamp;
        state.touched.clear();
        state.checked = 0;
        if let Some(entries) = state.cells.get(&cell_of(ears)) {
            state.checked = u32::try_from(entries.len()).unwrap_or(u32::MAX);
            for entry in entries {
                let Some(slot) = state.slots.get_mut(entry.slot as usize) else {
                    continue;
                };
                let Some(emitter) = &slot.emitter else {
                    continue;
                };
                let nearest = emitter.shape.part_nearest(entry.part, ears);
                let distance = nearest.distance(ears);
                if slot.stamp != stamp {
                    slot.stamp = stamp;
                    (slot.distance, slot.nearest) = (distance, nearest);
                    state.touched.push(entry.slot);
                } else if distance < slot.distance {
                    (slot.distance, slot.nearest) = (distance, nearest);
                }
            }
        }
        // Out of earshot (or its voice was stopped from outside): fade out.
        let mut i = 0;
        while i < self.ambient.active.len() {
            let index = self.ambient.active[i];
            let Some(slot) = self.ambient.slots.get_mut(index as usize) else {
                self.ambient.active.swap_remove(i);
                continue;
            };
            let heard = slot.stamp == stamp && slot.distance <= slot.reach + hysteresis(slot.reach);
            let alive = slot.voice.is_some_and(|v| self.backend.is_virtual(v.0).is_some());
            if heard && alive {
                i += 1;
                continue;
            }
            let voice = slot.voice.take();
            slot.last = None;
            self.ambient.active.swap_remove(i);
            if let Some(voice) = voice.filter(|_| alive) {
                self.backend.fade_out(voice.0, LEAVE_FADE);
            }
        }
        // Came into earshot: a voice, from where its loop is now.
        for k in 0..self.ambient.touched.len() {
            let index = self.ambient.touched[k];
            let Some(slot) = self.ambient.slots.get(index as usize) else {
                continue;
            };
            let Some(emitter) = &slot.emitter else {
                continue;
            };
            if slot.voice.is_some() || slot.distance >= slot.reach {
                continue;
            }
            let (sound, settings, priority) = (emitter.sound, emitter.settings, emitter.priority);
            let from = self.ambient.clock + slot.offset;
            let offset = (slot.nearest - ears).as_vec3();
            let mut params = settings.sound;
            let blend = blend(&settings);
            params.volume *= mix(1.0, gain(slot.distance as f32, settings), blend);
            self.backend.begins_later = between.is_some();
            let voice = self.play_from(sound, params, settings.bus, settings.effects, from);
            self.backend.begins_later = false;
            if priority != super::DEFAULT_PRIORITY {
                self.backend.set_priority(voice.0, priority);
            }
            let pan = pan(offset, rotation);
            self.backend
                .spatialize(voice.0, params.volume, pan, settings.sound.speed.max(0.01), blend);
            if let Some(slot) = self.ambient.slots.get_mut(index as usize) {
                slot.voice = Some(voice);
                slot.muffle = Muffle::default();
            }
            self.ambient.active.push(index);
        }
        // In earshot: volume, panning and doppler from where it is heard.
        for k in 0..self.ambient.active.len() {
            let index = self.ambient.active[k];
            let Some(slot) = self.ambient.slots.get_mut(index as usize) else {
                continue;
            };
            let (Some(emitter), Some(voice)) = (&slot.emitter, slot.voice) else {
                continue;
            };
            let settings = emitter.settings;
            let offset = (slot.nearest - ears).as_vec3();
            let distance = slot.distance as f32;
            let blend = blend(&settings);
            let loud = |distance: f32| gain(distance, settings);
            let own_walls = blend * settings.walls.clamp(0.0, 1.0);
            let placed = Placed {
                index: k,
                at: listener.position + offset,
                ear: listener.position,
                walls: own_walls * self.around.walls,
                loud: &loud,
            };
            muffle(&mut slot.muffle, between, turn, &placed);
            let through = slot.muffle.now;
            let g = through.gain * mix(1.0, loud(distance), blend);
            let min = settings.min_distance.max(0.001);
            let p = pan(through.toward, rotation) * (distance / min).clamp(0.0, 1.0);
            let mut speed = settings.sound.speed.max(0.01);
            if let AmbientShape::Point(at) = emitter.shape {
                let (last, mut motion) = slot.last.unwrap_or((at, Motion::default()));
                let moved = motion.advance((at - last).as_vec3(), dt, step);
                slot.last = Some((at, motion));
                let shift = doppler(offset.normalize_or_zero(), moved, velocity, settings.doppler);
                speed *= mix(1.0, shift, blend);
            }
            (slot.gain, slot.pan) = (g, p);
            self.backend
                .spatialize(voice.0, settings.sound.volume * g, p, speed, blend);
            let echo = room.sent(g) * own_walls;
            self.backend.surround(voice.0, through.low_pass_hz, echo);
            self.backend.begin(voice.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_segment_files_a_band_of_cells_not_its_bounding_box() {
        let shape = AmbientShape::line(DVec3::ZERO, DVec3::new(10_000.0, 0.0, 10_000.0));
        let mut cells = Vec::new();
        for_each_cell(&shape, 0, 100.0, |c| cells.push(c));
        cells.sort_unstable();
        cells.dedup();
        let bounding = (10_000.0f64 / CELL).ceil().powi(2) as usize;
        assert!(cells.len() < bounding / 5, "{} cells of {bounding}", cells.len());
        // Every point within reach of the segment is in a filed cell.
        for k in 0..=200 {
            let along = DVec3::new(50.0 * k as f64, 0.0, 50.0 * k as f64);
            for side in [-99.0, 0.0, 99.0] {
                let p = along + DVec3::new(side, 0.0, -side) * std::f64::consts::FRAC_1_SQRT_2;
                assert!(cells.binary_search(&cell_of(p)).is_ok(), "{p} heard but not filed");
            }
        }
    }

    #[test]
    fn removing_unfiles_every_cell_adding_filed() {
        let mut state = AmbientState::default();
        let sound = Sound::new(1, 1.0);
        let shapes = [
            AmbientShape::point(DVec3::new(10.0, 0.0, -300.0)),
            AmbientShape::polyline(vec![
                DVec3::ZERO,
                DVec3::new(3_000.0, 0.0, 200.0),
                DVec3::new(3_100.0, 5.0, 4_000.0),
            ]),
            AmbientShape::region(DVec3::new(-900.0, 0.0, -900.0), DVec3::new(-100.0, 20.0, 100.0)),
        ];
        for (i, shape) in shapes.into_iter().enumerate() {
            state.slots.push(Slot {
                generation: 0,
                emitter: Some(AmbientEmitter::new(sound, shape)),
                reach: 150.0,
                offset: 0.0,
                voice: None,
                stamp: 0,
                distance: 0.0,
                nearest: DVec3::ZERO,
                last: None,
                gain: 0.0,
                pan: 0.0,
                muffle: Muffle::default(),
            });
            state.insert(i as u32);
        }
        assert!(state.cells.values().map(Vec::len).sum::<usize>() > 0);
        for i in 0..3 {
            state.remove(i);
        }
        assert_eq!(state.cells.values().map(Vec::len).sum::<usize>(), 0);
    }

    #[test]
    fn far_and_non_finite_coordinates_neither_hang_nor_file_everything() {
        let mut cells = 0;
        for_each_cell(&AmbientShape::point(DVec3::splat(f64::NAN)), 0, 100.0, |_| cells += 1);
        assert_eq!(cells, 0);
        for_each_cell(&AmbientShape::point(DVec3::splat(1e300)), 0, 100.0, |_| cells += 1);
        assert!(cells <= 4, "{cells}");
    }

    #[test]
    fn emitters_get_their_own_offsets_into_the_loop() {
        let offsets: Vec<f64> = (0..64).map(offset_fraction).collect();
        assert!(offsets.iter().all(|&o| (0.0..1.0).contains(&o)));
        let mean = offsets.iter().sum::<f64>() / 64.0;
        assert!((0.3..0.7).contains(&mean), "{mean}");
    }
}
