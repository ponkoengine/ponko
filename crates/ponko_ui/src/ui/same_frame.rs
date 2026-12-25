//! A second pass of the UI in one frame, for input that a system fed.

use super::Ui;

/// A [`Ui`]'s state across the passes of one frame.
#[derive(Debug, Default)]
#[doc(hidden)]
pub struct SameFrame {
    /// The next [`Ui::frame`] is a second pass of this frame: it keeps the
    /// events, the closed screens and the clock of the first.
    #[doc(hidden)]
    pub again: bool,
}

impl Ui {
    /// The start of [`Ui::frame`]: `true` for a second pass in the same
    /// frame.
    pub(super) fn start_frame_pass(&mut self) -> bool {
        let again = std::mem::take(&mut self.same_frame.again);
        self.events.begin(again);
        again
    }
}
