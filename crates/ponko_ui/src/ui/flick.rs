//! Dragging the content of scroll areas: a press that moves far enough
//! scrolls instead of clicking, and content that is let go while it moves
//! goes on and slows down.

use super::Ui;
use super::retained::{UiId, UiInput};
use glam::{BVec2, Vec2};

/// How much of its speed the content loses, per second: after a third of a
/// second it has a third of it.
const FRICTION: f32 = 3.0;
/// Slower than this, in UI units a second, it stands still.
const SLOWEST: f32 = 20.0;
/// Slower than this, a press on it is a press on what is there: nobody aims
/// at content that rushes by.
const CATCH: f32 = 80.0;
/// How long the pointer's movement counts for its speed, in seconds: one that
/// rested before it let go doesn't throw.
const MEMORY: f32 = 0.04;

/// The content of the areas under a held pointer.
#[derive(Debug, Clone, Copy)]
#[doc(hidden)]
pub struct Pull {
    /// The areas scrolled sideways and up or down.
    pub areas: [Option<UiId>; 2],
    /// Where the pointer was when it was pressed; once the content moves,
    /// where it would have been to be moving from the start.
    start: Vec2,
    /// How far the areas were scrolled when pressed.
    offset: Vec2,
    /// The pointer went far enough: this is no click.
    moves: bool,
    last: Vec2,
    /// UI units a second.
    speed: Vec2,
}

impl Pull {
    pub(super) fn new(areas: [Option<UiId>; 2], pointer: Vec2, offset: Vec2) -> Self {
        Self {
            areas,
            start: pointer,
            offset,
            moves: false,
            last: pointer,
            speed: Vec2::ZERO,
        }
    }
}

/// Content that was let go while it moved.
#[derive(Debug, Clone, Copy)]
pub(super) struct Flick {
    areas: [Option<UiId>; 2],
    /// UI units a second.
    speed: Vec2,
    /// Where each area was put last: one that is elsewhere came to its end, or
    /// something else scrolled it.
    at: Vec2,
}

impl Ui {
    /// How far the pointer moves until a press is a drag, in the pixels of its
    /// input.
    pub(super) fn drag_distance(&self, input: &UiInput) -> f32 {
        let units = if input.finger {
            self.navigation.finger_drag_distance
        } else {
            self.navigation.drag_distance
        };
        units * self.scale
    }

    /// The held pointer moves the content under it. False while it hasn't
    /// gone far enough for that.
    pub(super) fn pull(&mut self, pull: &mut Pull, input: &UiInput) -> bool {
        // Sideways over a list that goes up and down is no movement.
        let scrolls = BVec2::new(pull.areas[0].is_some(), pull.areas[1].is_some());
        let along = |v: Vec2| Vec2::select(scrolls, v, Vec2::ZERO);
        let gone = along(input.pointer - pull.start);
        if !pull.moves {
            let least = self.drag_distance(input);
            if gone.length() <= least {
                pull.last = input.pointer;
                return false;
            }
            // From here on, so that the content doesn't jump.
            pull.start += gone.normalize_or_zero() * least;
            pull.moves = true;
        }
        let dt = self.widgets.dt;
        if dt > 0.0 {
            let now = along(pull.last - input.pointer) / self.scale / dt;
            pull.speed += (now - pull.speed) * (1.0 - (-dt / MEMORY).exp());
            pull.last = input.pointer;
        }
        self.scroll_areas(pull.areas, pull.offset - (input.pointer - pull.start) / self.scale);
        true
    }

    /// The pointer let go of the content.
    pub(super) fn let_go(&mut self, pull: &Pull) {
        if pull.moves && pull.speed.length() > SLOWEST && !self.reduced_motion() {
            self.flick = Some(Flick {
                areas: pull.areas,
                speed: pull.speed,
                at: self.scrolled(pull.areas),
            });
        }
    }

    /// A press stops what goes on by itself. True if that is what is pressed:
    /// then the press does nothing else.
    pub(super) fn catch_flick(&mut self) -> bool {
        let Some(flick) = self.flick.take() else { return false };
        let (under, now) = (self.scrolled_from(self.hovered), self.scrolled(flick.areas));
        (0..2).any(|axis| {
            flick.speed[axis].abs() > CATCH && flick.areas[axis] == under[axis] && now[axis] == flick.at[axis]
        })
    }

    /// What was let go moves on.
    pub(super) fn move_flick(&mut self) {
        let Some(mut flick) = self.flick.take() else { return };
        if self.reduced_motion() {
            return;
        }
        let now = self.scrolled(flick.areas);
        for axis in 0..2 {
            if flick.areas[axis].is_none() || now[axis] != flick.at[axis] {
                flick.areas[axis] = None;
                flick.speed[axis] = 0.0;
            }
        }
        if flick.speed.length() < SLOWEST {
            return;
        }
        // As far whatever the frame rate is.
        let kept = (-FRICTION * self.widgets.dt).exp();
        self.scroll_areas(flick.areas, now + flick.speed * (1.0 - kept) / FRICTION);
        flick.speed *= kept;
        flick.at = self.scrolled(flick.areas);
        self.flick = Some(flick);
    }

    fn scrolled(&self, [x, y]: [Option<UiId>; 2]) -> Vec2 {
        let from = |id: Option<UiId>| id.and_then(|id| self.scroll(id)).unwrap_or_default();
        Vec2::new(from(x).x, from(y).y)
    }

    fn scroll_areas(&mut self, [x, y]: [Option<UiId>; 2], to: Vec2) {
        if let Some(id) = x {
            self.nodes.set(id, |n| &mut n.scroll.x, to.x);
        }
        if let Some(id) = y {
            self.nodes.set(id, |n| &mut n.scroll.y, to.y);
        }
    }
}
