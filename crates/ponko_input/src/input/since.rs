//! What changed since each kind of system last looked.
//!
//! Frames and simulation ticks don't come in pairs: a frame runs no tick on
//! a display faster than the simulation, and several on a slower one. So
//! everything in [`Input`](super::Input) that means "since last time" (a
//! press, a release, the wheel, typed text) is kept twice: since the last
//! frame ended, for frame systems and the UI, and since the last tick
//! ended, for simulation systems. An event goes into both; each is cleared
//! on its own; a query reads the one of the system that is running.
//!
//! A button the UI used (the key that chose "Resume") is the UI's until it
//! is let go: ticks see it up, frames see it as it is.

/// Who reads the input now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[doc(hidden)]
pub enum Reader {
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
#[doc(hidden)]
pub struct Since<T> {
    #[doc(hidden)]
    pub frame: T,
    #[doc(hidden)]
    pub tick: T,
    /// Never written: what a tick that runs again reads.
    nothing: T,
}

impl<T: Copy> Since<T> {
    /// `nothing` happened yet.
    #[doc(hidden)]
    pub const fn new(nothing: T) -> Self {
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
    #[doc(hidden)]
    pub fn of(&self, reader: Reader) -> &T {
        match reader {
            Reader::Frame => &self.frame,
            Reader::Tick => &self.tick,
            Reader::Again => &self.nothing,
        }
    }

    /// What frames see, and what ticks do.
    pub(crate) fn each(&self) -> [&T; 2] {
        [&self.frame, &self.tick]
    }

    /// Something happened: it is new to frames and to ticks.
    #[inline]
    #[doc(hidden)]
    pub fn both(&mut self, mut change: impl FnMut(&mut T)) {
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

impl Edge {
    /// The button went down (`true`) or came up.
    #[inline]
    fn turn(&mut self, down: bool) {
        if down {
            self.pressed = true;
        } else {
            self.released = true;
        }
    }
}

impl Since<Edge> {
    /// The button went down (`true`) or came up.
    #[inline]
    pub(crate) fn turned(&mut self, down: bool) {
        self.both(|e| e.turn(down));
    }
}

/// One button: whether it is down, and what changed.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Button {
    down: bool,
    /// Whether it is down for ticks: not while the UI has it.
    down_in_ticks: bool,
    /// Whether it was down, for ticks, when the last tick ended.
    down_at_tick: bool,
    edges: Since<Edge>,
}

impl Button {
    #[inline]
    pub(crate) fn down(&self) -> bool {
        self.down
    }

    /// Whether it is down for `reader`.
    #[inline]
    pub(crate) fn down_for(&self, reader: Reader) -> bool {
        match reader {
            Reader::Frame => self.down,
            Reader::Tick | Reader::Again => self.down_in_ticks,
        }
    }

    #[inline]
    #[doc(hidden)]
    pub fn edge(&self, reader: Reader) -> Edge {
        *self.edges.of(reader)
    }

    #[inline]
    pub(crate) fn set(&mut self, down: bool) {
        self.set_both(down, down);
    }

    /// It is `down`, and `in_ticks` for ticks (what the UI has left out).
    #[inline]
    pub(crate) fn set_both(&mut self, down: bool, in_ticks: bool) {
        if self.down != down {
            self.edges.frame.turn(down);
            self.down = down;
        }
        if self.down_in_ticks != in_ticks {
            self.edges.tick.turn(in_ticks);
            self.down_in_ticks = in_ticks;
        }
    }

    /// The UI used what went down or up here: the next tick sees only what
    /// is left without it.
    pub(crate) fn taken(&mut self) {
        if !self.down {
            // Pressed and let go: not even the letting go is seen.
            self.down_at_tick = self.down_in_ticks;
        }
        self.paused();
    }

    /// As it was when the last tick ended, for everybody.
    pub(crate) fn undo_since_tick(&mut self) {
        self.down = self.down_at_tick;
        self.down_in_ticks = self.down_at_tick;
        self.edges = Since::default();
    }

    /// It is down, and not because someone pressed it.
    pub(crate) fn hold(&mut self) {
        self.down = true;
        self.down_in_ticks = true;
        self.down_at_tick = true;
    }

    /// It is as it is: nothing changed.
    pub(crate) fn clear_edges(&mut self) {
        self.end_frame();
        self.end_tick();
    }

    #[inline]
    #[doc(hidden)]
    pub fn end_frame(&mut self) {
        self.edges.frame = Edge::default();
    }

    #[inline]
    #[doc(hidden)]
    pub fn end_tick(&mut self) {
        self.edges.tick = Edge::default();
        self.down_at_tick = self.down_in_ticks;
    }

    /// The simulation is paused: the next tick sees what is different from
    /// the last one, not what went down and up in between.
    #[inline]
    pub(crate) fn paused(&mut self) {
        self.edges.tick = Edge {
            pressed: self.down_in_ticks && !self.down_at_tick,
            released: !self.down_in_ticks && self.down_at_tick,
        };
    }
}
