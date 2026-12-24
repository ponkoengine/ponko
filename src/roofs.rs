//! Rain and snow stay out of houses by themselves. While something falls,
//! this looks down on the level's solid things from above, a few rays each
//! frame, and keeps how high the topmost is over each quarter of a metre
//! around the camera: the [`PrecipitationCover`] a game would have to make
//! by hand. The same keeps wetness and snow off what is under a roof, but
//! there only what has air under it is one: the box a game puts around a
//! rock or a whole house is higher than they are, and snow lies on both.

use glam::{IVec2, Vec2, Vec3};

use crate::audio::walls::{Mover, Space};
use crate::ctx::Ctx;
use crate::render::PrecipitationCover;

/// Cells on each side of the grid.
const SIDE: i32 = 160;
/// The smallest cell, in metres: a wall is about as thick.
const CELL: f32 = 0.25;
/// How many cells the grid moves by.
const STEP: i32 = 4;
/// How far above the camera a roof is still seen, in metres.
const ABOVE: f32 = 300.0;
/// And how far below it.
const BELOW: f32 = 60.0;
/// Cells looked at in a frame: where nothing is known yet, and again after
/// something changed.
const NEW: usize = 4_000;
const AGAIN: usize = 1_500;
/// What isn't known yet counts as under a roof: rain that comes a moment
/// late isn't noticed, rain in a room is.
const UNKNOWN: f32 = f32::INFINITY;
/// How many cells next to a roof still are under it if they are solid all
/// the way down: the walls it lies on.
const WALL: usize = 2;

/// The roofs around the camera.
pub(crate) struct Roofs {
    /// The grid's first cell, counted from the world's origin.
    first: IVec2,
    cell: f32,
    heights: Vec<f32>,
    /// Which of them have air under them.
    roofs: Vec<bool>,
    /// What moves, as it was when its cells were looked at last.
    movers: Vec<Mover>,
    now: Vec<Mover>,
    /// The cells, the nearest to the middle first.
    order: Vec<u32>,
    unknown: usize,
    /// How far looking again has come in `order`; its length when done.
    again: usize,
    /// The physics' count of changes when `again` began.
    seen: u64,
    /// `heights` as they are drawn.
    shown: PrecipitationCover,
    /// Those that keep what lies under them dry.
    shelter: PrecipitationCover,
    changed: bool,
}

impl Roofs {
    fn new(cell: f32) -> Self {
        let cells = (SIDE * SIDE) as usize;
        let mut order: Vec<u32> = (0..cells as u32).collect();
        let middle = |i: &u32| {
            let at = IVec2::new(*i as i32 % SIDE, *i as i32 / SIDE) - IVec2::splat(SIDE / 2);
            at.length_squared()
        };
        order.sort_by_key(middle);
        let heights = vec![UNKNOWN; cells];
        let shown = PrecipitationCover::new(Vec2::ZERO, cell, SIDE as u32, &heights[..]);
        Self {
            first: IVec2::MAX,
            cell,
            shelter: shown.clone(),
            shown,
            heights,
            roofs: vec![false; cells],
            movers: Vec::new(),
            now: Vec::new(),
            order,
            unknown: cells,
            again: cells,
            seen: 0,
            changed: false,
        }
    }

    fn middle(&self) -> Vec2 {
        (self.first.as_vec2() + SIDE as f32 * 0.5) * self.cell
    }

    /// Moves the grid along with the camera; what was known of the cells it
    /// keeps stays.
    fn follow(&mut self, eye: Vec3) {
        let middle = Vec2::new(eye.x, eye.z) / (self.cell * STEP as f32);
        let first = middle.round().as_ivec2() * STEP - IVec2::splat(SIDE / 2);
        if first == self.first {
            return;
        }
        let moved = first.saturating_sub(self.first);
        self.first = first;
        self.changed = true;
        let old = std::mem::replace(&mut self.heights, vec![UNKNOWN; (SIDE * SIDE) as usize]);
        let roofs = std::mem::replace(&mut self.roofs, vec![false; (SIDE * SIDE) as usize]);
        self.unknown = self.heights.len();
        for z in 0..SIDE {
            for x in 0..SIDE {
                let from = IVec2::new(x, z).saturating_add(moved);
                if from.min_element() < 0 || from.max_element() >= SIDE {
                    continue;
                }
                let (from, to) = ((from.y * SIDE + from.x) as usize, (z * SIDE + x) as usize);
                let height = old[from];
                self.heights[to] = height;
                self.roofs[to] = roofs[from];
                self.unknown -= usize::from(height != UNKNOWN);
            }
        }
    }

    /// Looks down on cell `i` again.
    fn look(&mut self, physics: &crate::d3::Physics, eye: Vec3, i: usize) {
        let cell = IVec2::new(i as i32 % SIDE, i as i32 / SIDE) + self.first;
        let at = (cell.as_vec2() + 0.5) * self.cell;
        let from = Vec3::new(at.x, eye.y + ABOVE, at.y);
        let top = physics.topmost(from, ABOVE + BELOW);
        let roof = top.is_some_and(|y| physics.is_roof(Vec3::new(at.x, y, at.y), y - (eye.y - BELOW)));
        let height = top.unwrap_or(f32::NEG_INFINITY);
        let known = &mut self.heights[i];
        self.unknown -= usize::from(*known == UNKNOWN);
        self.changed |= *known != height || self.roofs[i] != roof;
        *known = height;
        self.roofs[i] = roof;
    }

    /// The heights of the roofs and of the walls they lie on, and nothing
    /// anywhere else.
    fn sheltering(&self) -> std::sync::Arc<[f32]> {
        let side = SIDE as usize;
        let mut near = self.roofs.clone();
        for (step, line) in [(1, side), (side, 1)] {
            let before = near.clone();
            for k in 0..side * side {
                let (start, at) = (k / side * line, k % side);
                let around = at.saturating_sub(WALL)..=(at + WALL).min(side - 1);
                near[start + at * step] = around.into_iter().any(|at| before[start + at * step]);
            }
        }
        let known = |(&height, &near): (&f32, &bool)| {
            if near && height != UNKNOWN {
                height
            } else {
                f32::NEG_INFINITY
            }
        };
        self.heights.iter().zip(&near).map(known).collect()
    }

    /// Looks again where something moved. A large one is left to the round
    /// over all cells.
    fn follow_movers(&mut self, physics: &crate::d3::Physics, eye: Vec3) {
        let reach = Vec3::new(SIDE as f32, 0.0, SIDE as f32) * self.cell * 0.5;
        let (mut now, before) = (std::mem::take(&mut self.now), std::mem::take(&mut self.movers));
        now.clear();
        physics.movers(eye - reach - Vec3::Y * BELOW, eye + reach + Vec3::Y * ABOVE, &mut now);
        let mut left = AGAIN;
        let gone = before.iter().filter(|old| !now.contains(old));
        let come = now.iter().filter(|new| !before.contains(new));
        for part in gone.chain(come) {
            let cell = |at: Vec3| (Vec2::new(at.x, at.z) / self.cell).floor().as_ivec2() - self.first;
            let low = cell(part.min).max(IVec2::ZERO);
            let high = cell(part.max).min(IVec2::splat(SIDE - 1));
            let cells = (high - low + 1).max(IVec2::ZERO);
            if (cells.x * cells.y) as usize > left {
                self.again = 0;
                continue;
            }
            left -= (cells.x * cells.y) as usize;
            for z in low.y..=high.y {
                for x in low.x..=high.x {
                    self.look(physics, eye, (z * SIDE + x) as usize);
                }
            }
        }
        (self.now, self.movers) = (before, now);
    }

    /// One frame's work; whether `shown` is another now.
    fn keep(&mut self, physics: &crate::d3::Physics, eye: Vec3) -> bool {
        self.follow(eye);
        if physics.fixed_changes() != self.seen {
            self.seen = physics.fixed_changes();
            self.again = 0;
        }
        self.follow_movers(physics, eye);
        if self.unknown > 0 {
            let mut left = NEW;
            for k in 0..self.order.len() {
                let i = self.order[k] as usize;
                if self.heights[i] == UNKNOWN {
                    self.look(physics, eye, i);
                    left -= 1;
                    if left == 0 || self.unknown == 0 {
                        break;
                    }
                }
            }
        }
        let until = (self.again + AGAIN).min(self.order.len());
        for k in self.again..until {
            self.look(physics, eye, self.order[k] as usize);
        }
        self.again = until;
        let changed = std::mem::take(&mut self.changed);
        if changed {
            self.shown.corner = self.first.as_vec2() * self.cell;
            self.shown.heights = self.heights[..].into();
            self.shelter.corner = self.shown.corner;
            self.shelter.heights = self.sheltering();
        }
        changed
    }
}

/// Once a frame, before it is drawn: what is under a roof around the camera
/// and around each window view's. Nothing is done where nothing falls or
/// lies, nothing is solid, or the game says itself where roofs are.
pub(crate) fn update(ctx: &mut Ctx) {
    let scene = &mut ctx.scene3d;
    let falls = scene.precipitation.as_ref();
    let own = falls.is_some_and(|p| p.cover.is_some());
    let weather = &scene.weather;
    let any = falls.is_some_and(|p| p.intensity > 0.0)
        || weather.intensity > 0.0
        || weather.wetness > 0.0
        || weather.snow_cover > 0.0;
    if own || !any || ctx.physics3d.fixed_changes() == 0 {
        scene.roofs.clear();
        scene.shelters.clear();
        ctx.roofs.clear();
        return;
    }
    let radius = falls.map_or(0.0, |p| p.radius);
    let cell = (2.0 * radius / (SIDE - 2 * STEP) as f32).max(CELL);
    let cell = if cell.is_finite() { cell } else { CELL };
    let mut count = 0;
    for k in 0..=scene.views.len() {
        let eye = match k.checked_sub(1) {
            Some(view) => scene.views[view].camera.position,
            None => scene.camera.position,
        };
        // Two who stand together share one.
        let near = |r: &Roofs| (r.middle() - Vec2::new(eye.x, eye.z)).abs().max_element() < STEP as f32 * r.cell;
        if !eye.is_finite() || k > 0 && ctx.roofs[..count].iter().any(near) {
            continue;
        }
        if count == ctx.roofs.len() {
            ctx.roofs.push(Roofs::new(cell));
        }
        let roofs = &mut ctx.roofs[count];
        if roofs.cell != cell {
            *roofs = Roofs::new(cell);
        }
        let changed = roofs.keep(&ctx.physics3d, eye);
        if count == scene.roofs.len() {
            scene.roofs.push(roofs.shown.clone());
            scene.shelters.push(roofs.shelter.clone());
        } else if changed {
            scene.roofs[count] = roofs.shown.clone();
            scene.shelters[count] = roofs.shelter.clone();
        }
        count += 1;
    }
    ctx.roofs.truncate(count);
    scene.roofs.truncate(count);
    scene.shelters.truncate(count);
}
