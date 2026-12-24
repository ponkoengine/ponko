//! Rain and snow stay out of houses by themselves. While something falls,
//! this looks down on the level's solid things from above, a few rays each
//! frame, and keeps how high the topmost is over each quarter of a metre
//! around the camera: the [`PrecipitationCover`] a game would have to make
//! by hand.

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

/// The roofs around the camera.
pub(crate) struct Roofs {
    /// The grid's first cell, counted from the world's origin.
    first: IVec2,
    cell: f32,
    heights: Vec<f32>,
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
        Self {
            first: IVec2::MAX,
            cell,
            shown: PrecipitationCover::new(Vec2::ZERO, cell, SIDE as u32, &heights[..]),
            heights,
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
        self.unknown = self.heights.len();
        for z in 0..SIDE {
            for x in 0..SIDE {
                let from = IVec2::new(x, z).saturating_add(moved);
                if from.min_element() < 0 || from.max_element() >= SIDE {
                    continue;
                }
                let height = old[(from.y * SIDE + from.x) as usize];
                self.heights[(z * SIDE + x) as usize] = height;
                self.unknown -= usize::from(height != UNKNOWN);
            }
        }
    }

    /// Looks down on cell `i` again.
    fn look(&mut self, physics: &crate::d3::Physics, eye: Vec3, i: usize) {
        let cell = IVec2::new(i as i32 % SIDE, i as i32 / SIDE) + self.first;
        let at = (cell.as_vec2() + 0.5) * self.cell;
        let from = Vec3::new(at.x, eye.y + ABOVE, at.y);
        let height = physics.topmost(from, ABOVE + BELOW).unwrap_or(f32::NEG_INFINITY);
        let known = &mut self.heights[i];
        self.unknown -= usize::from(*known == UNKNOWN);
        self.changed |= *known != height;
        *known = height;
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
        }
        changed
    }
}

/// Once a frame, before it is drawn: what is under a roof around the camera
/// and around each window view's. Nothing is done where nothing falls,
/// nothing is solid, or the game says itself where roofs are.
pub(crate) fn update(ctx: &mut Ctx) {
    let scene = &mut ctx.scene3d;
    let falls = scene.precipitation.as_ref();
    let falls = falls.filter(|p| p.cover.is_none() && (p.intensity > 0.0 || scene.weather.intensity > 0.0));
    let (Some(falls), true) = (falls, ctx.physics3d.fixed_changes() > 0) else {
        scene.roofs.clear();
        ctx.roofs.clear();
        return;
    };
    let cell = (2.0 * falls.radius / (SIDE - 2 * STEP) as f32).max(CELL);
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
        } else if changed {
            scene.roofs[count] = roofs.shown.clone();
        }
        count += 1;
    }
    ctx.roofs.truncate(count);
    scene.roofs.truncate(count);
}
