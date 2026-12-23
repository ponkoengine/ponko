//! What changed since each kind of system last looked.
//!
//! Frames and simulation ticks don't come in pairs: a frame runs no tick on
//! a display faster than the simulation, and several on a slower one. So
//! everything in [`Input`](super::Input) that means "since last time" (a
//! press, a release, the wheel, typed text) is kept twice: since the last
//! frame ended, for frame systems and the UI, and since the last tick
//! ended, for simulation systems. An event goes into both; each is cleared
//! on its own; a query reads the one of the system that is running.

/// Who reads the input now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Reader {
    /// Setup, frame systems, the UI and the engine: since the last frame.
    #[default]
    Frame,
    /// Simulation systems: since the last tick.
    Tick,
    /// Simulation systems in a tick a rollback runs again: nothing is new,
    /// the presses belong to the present tick.
    Again,
}

/// A value kept since the last frame and since the last tick.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Since<T> {
    pub(crate) frame: T,
    pub(crate) tick: T,
    /// Never written: what a tick that runs again reads.
    nothing: T,
}

impl<T: Copy> Since<T> {
    /// `nothing` happened yet.
    pub(crate) const fn new(nothing: T) -> Self {
        Self {
            frame: nothing,
            tick: nothing,
            nothing,
        }
    }
}

impl<T> Since<T> {
    /// The value `reader` sees.
    #[inline]
    pub(crate) fn of(&self, reader: Reader) -> &T {
        match reader {
            Reader::Frame => &self.frame,
            Reader::Tick => &self.tick,
            Reader::Again => &self.nothing,
        }
    }

    /// Something happened: it is new to frames and to ticks.
    #[inline]
    pub(crate) fn both(&mut self, mut change: impl FnMut(&mut T)) {
        change(&mut self.frame);
        change(&mut self.tick);
    }
}

/// Whether one button went down and whether it came up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Edge {
    pub(crate) pressed: bool,
    pub(crate) released: bool,
}

impl Since<Edge> {
    /// The button went down (`true`) or came up.
    #[inline]
    pub(crate) fn turned(&mut self, down: bool) {
        self.both(|e| if down { e.pressed = true } else { e.released = true });
    }
}

/// One button: whether it is down, and what changed.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Button {
    down: bool,
    /// Whether it was down when the last tick ended.
    down_at_tick: bool,
    edges: Since<Edge>,
}

impl Button {
    #[inline]
    pub(crate) fn down(&self) -> bool {
        self.down
    }

    #[inline]
    pub(crate) fn edge(&self, reader: Reader) -> Edge {
        *self.edges.of(reader)
    }

    #[inline]
    pub(crate) fn set(&mut self, down: bool) {
        if self.down != down {
            self.edges.turned(down);
            self.down = down;
        }
    }

    /// It is down, and not because someone pressed it.
    pub(crate) fn hold(&mut self) {
        self.down = true;
        self.down_at_tick = true;
    }

    /// It is as it is: nothing changed.
    pub(crate) fn clear_edges(&mut self) {
        self.end_frame();
        self.end_tick();
    }

    #[inline]
    pub(crate) fn end_frame(&mut self) {
        self.edges.frame = Edge::default();
    }

    #[inline]
    pub(crate) fn end_tick(&mut self) {
        self.edges.tick = Edge::default();
        self.down_at_tick = self.down;
    }

    /// The simulation is paused: the next tick sees what is different from
    /// the last one, not what went down and up in between.
    #[inline]
    pub(crate) fn paused(&mut self) {
        self.edges.tick = Edge {
            pressed: self.down && !self.down_at_tick,
            released: !self.down && self.down_at_tick,
        };
    }
}
