//! `ctx.clips` in a browser, where nothing is recorded.

use std::path::PathBuf;

use super::Clip;

/// Records the game: `ctx.clips`. In a browser it does nothing.
#[derive(Default)]
pub struct Clips {}

impl Clips {
    /// Would keep the last `seconds`; does nothing in a browser.
    pub fn keep_last(&mut self, seconds: f32) {
        let _ = seconds;
    }

    /// Would save them; does nothing in a browser.
    pub fn save_last(&mut self, path: impl Into<PathBuf>) {
        let _ = path.into();
    }

    /// Would record; does nothing in a browser.
    pub fn start(&mut self, clip: Clip) {
        let _ = (clip.fps, clip.height, clip.ui, clip.path);
    }

    /// Nothing runs that could be stopped.
    pub fn stop(&mut self) {}

    /// Never, in a browser.
    #[must_use]
    pub fn is_recording(&self) -> bool {
        false
    }
}
