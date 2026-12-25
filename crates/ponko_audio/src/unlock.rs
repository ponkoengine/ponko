//! Sound before the player's first click on the web.
//!
//! Browsers only let a page make sound after the player has clicked,
//! tapped or pressed a key, and an audio context opened before that stays
//! suspended. So on the web the engine opens its output only at the first
//! such gesture ([`Gate::open`]). What loops (music, ambience) and was asked
//! for before it waits as a virtual voice, at its place in the sound, so
//! every call on its handle works; one-shots are dropped, since a click or
//! footstep heard seconds late would be out of place. On the desktop the
//! gate starts open and never holds anything.

/// Whether sound is allowed yet.
#[derive(Debug)]
pub(crate) struct Gate {
    locked: bool,
}

impl Default for Gate {
    /// Locked on the web until the first gesture; open on the desktop.
    fn default() -> Self {
        Self {
            locked: cfg!(target_arch = "wasm32"),
        }
    }
}

impl Gate {
    /// Waits for a gesture, as on the web.
    #[cfg(any(test, feature = "test-support"))]
    pub fn lock(&mut self) {
        self.locked = true;
    }

    pub fn is_locked(&self) -> bool {
        self.locked
    }

    /// The first gesture: sound is allowed from now on.
    pub fn open(&mut self) {
        self.locked = false;
    }
}
