//! Input a system feeds reaches the retained UI in the frame it was fed.
//!
//! The UI takes the frame's input before the first system (so systems see
//! its focus, events and screens). A system that feeds input later (a
//! replay, a test, a bot pressing a menu button) would otherwise reach the
//! UI only on the next frame, after the frame's edges were cleared: a tap
//! fed by a system never clicked anything. Now the engine runs the UI again
//! before the next system (and once after the last), over only what was
//! fed since: the edges the first pass took are hidden from it, its clock
//! does not move, and the events it queues join the frame's.
//! The pass lays out only what the input changed (see `retained_layout`).

use super::Ui;
use crate::ctx::Ctx;

/// A [`Ui`]'s state across the passes of one frame.
#[derive(Debug, Default)]
pub(super) struct SameFrame {
    /// The next [`Ui::frame`] is a second pass of this frame: it keeps the
    /// events, the closed screens and the clock of the first.
    pub(super) again: bool,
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

impl Ctx {
    /// Between systems: if a system fed input since the retained UI took
    /// this frame's, the UI takes what is new now, so the next system sees
    /// the click, the focus or the closed screen it made.
    #[inline]
    pub(crate) fn feed_ui_same_frame(&mut self) {
        if self.input.fed_since_ui() {
            self.ui_same_frame_pass();
        } else if self.input.touch.arrange_before.is_some() {
            // A system asked for the arrange screen: built for the next one.
            self.update_touch_arrange();
        }
    }

    #[cold]
    fn ui_same_frame_pass(&mut self) {
        self.input.hide_seen_edges();
        self.ui.same_frame.again = true;
        #[cfg(feature = "3d")]
        self.world
            .query::<&mut super::panel3d::UiPanel3D>()
            .for_each(|p| p.ui.same_frame.again = true);
        self.update_retained_ui();
        #[cfg(feature = "3d")]
        self.world
            .query::<&mut super::panel3d::UiPanel3D>()
            .for_each(|p| p.ui.same_frame.again = false);
        // The arrange screen's buttons take effect before the next system.
        self.update_touch_arrange();
        self.update_onscreen_keyboard();
        self.ui.same_frame.again = false;
        // What the UI left is the world's: only what is new.
        self.update_pointer();
        self.input.show_seen_edges();
    }
}
