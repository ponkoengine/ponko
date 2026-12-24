//! Holding the canvas back while a browser's GPU process compiles shaders
//! (WebGPU in a browser only).
//!
//! Safari compiles a pipeline in its GPU process, in order with everything
//! else the page sends it, and a canvas shows a frame only once that
//! process has reached the frame: the page's main thread waits for it,
//! synchronously, when the browser composites. A lit mesh pipeline takes
//! about a second to compile there when its shader isn't cached yet, and
//! a 3D scene's first frame makes dozens of pipelines. Safari 27 gives
//! that wait about 15 seconds: when the compiles ahead of a frame take
//! longer, the canvas never shows a frame again, and the page sits on its
//! first picture (issue #701). Spreading the same compiles over frames, or
//! not presenting until they are done, keeps the page running.
//!
//! So in a browser on WebGPU a frame that may have made pipelines is drawn
//! offscreen and not presented: the first frame with the 3D renderer, and
//! any frame after the 3D renderer built or compiled pipelines (the game's
//! shaders, variants first drawn). After a frame that made pipelines,
//! frames wait, neither prepared nor drawn, until the GPU reports all the
//! work submitted so far done (`Queue::on_submitted_work_done`), which in a
//! browser comes after the compiles. Frames that make no pipelines present
//! as before. WebGL2 and native builds don't hold.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether frames are held back, and what was made since the last frame.
#[derive(Default)]
pub(super) struct CompileHold {
    /// Set by the GPU once the work submitted before the hold is done;
    /// `None` without a hold.
    pending: Option<Arc<AtomicBool>>,
    /// When the current hold began.
    since: Option<web_time::Instant>,
    /// The 3D renderer was there in an earlier frame.
    seen_3d: bool,
}

impl CompileHold {
    /// Whether this frame waits: a hold whose work isn't done yet. A hold
    /// whose work is done ends here; how long it lasted comes back the
    /// first time (`Some`), for the console.
    #[doc(hidden)]
    pub fn holding(&mut self) -> (bool, Option<std::time::Duration>) {
        match &self.pending {
            Some(done) if !done.load(Ordering::Acquire) => (true, None),
            Some(_) => {
                self.pending = None;
                (false, self.since.take().map(|since| since.elapsed()))
            }
            None => (false, None),
        }
    }

    /// Whether this frame is drawn offscreen and not presented: the first
    /// frame with the 3D renderer (`has_3d`), or one after the 3D renderer
    /// made pipelines (`made`, since the last frame's count).
    #[doc(hidden)]
    pub fn offscreen(&mut self, made: usize, has_3d: bool) -> bool {
        let first_3d = has_3d && !self.seen_3d;
        self.seen_3d |= has_3d;
        first_3d || made > 0
    }

    /// Holds the frames from now on until `done` is set (by the GPU, once
    /// the work submitted so far is done).
    pub(super) fn hold_until(&mut self, done: Arc<AtomicBool>) {
        self.pending = Some(done);
        self.since.get_or_insert_with(web_time::Instant::now);
    }

    /// Holds the frames until `queue` has done the work submitted so far.
    #[doc(hidden)]
    pub fn hold(&mut self, queue: &wgpu::Queue) {
        let done = Arc::new(AtomicBool::new(false));
        let set = done.clone();
        queue.on_submitted_work_done(move || set.store(true, Ordering::Release));
        self.hold_until(done);
    }
}

/// The console line for a hold that lasted `held`: only one long enough
/// for a person to notice.
pub(super) fn held_line(held: std::time::Duration) -> Option<String> {
    (held >= std::time::Duration::from_secs(1)).then(|| {
        format!(
            "ponko: held frames back {:.1} s while the browser compiled shaders (issue #701)",
            held.as_secs_f32()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_without_new_pipelines_present() {
        let mut hold = CompileHold::default();
        assert!(hold.offscreen(0, true), "the first 3D frame");
        assert!(!hold.offscreen(0, true));
        assert!(!hold.offscreen(0, true));
        assert_eq!(hold.holding(), (false, None));
    }

    #[test]
    fn the_first_frame_with_the_3d_renderer_draws_offscreen() {
        let mut hold = CompileHold::default();
        // 2D frames before the 3D renderer exists present.
        assert!(!hold.offscreen(0, false));
        assert!(!hold.offscreen(0, false));
        assert!(hold.offscreen(0, true));
        assert!(!hold.offscreen(0, true));
    }

    #[test]
    fn a_frame_after_new_pipelines_draws_offscreen() {
        let mut hold = CompileHold::default();
        hold.offscreen(0, true);
        assert!(hold.offscreen(3, true));
        assert!(!hold.offscreen(0, true));
    }

    #[test]
    fn frames_wait_until_the_gpu_reports_the_work_done() {
        let mut hold = CompileHold::default();
        let done = Arc::new(AtomicBool::new(false));
        hold.hold_until(done.clone());
        assert!(hold.holding().0);
        assert!(hold.holding().0, "still compiling");
        done.store(true, Ordering::Release);
        let (waiting, held) = hold.holding();
        assert!(!waiting);
        assert!(held.is_some(), "how long it held, once");
        assert_eq!(hold.holding(), (false, None), "the hold is over");
    }

    #[test]
    fn a_hold_renewed_before_it_ends_keeps_its_start() {
        let mut hold = CompileHold::default();
        hold.hold_until(Arc::new(AtomicBool::new(false)));
        let start = hold.since;
        let done = Arc::new(AtomicBool::new(true));
        hold.hold_until(done);
        assert_eq!(hold.since, start);
        assert!(!hold.holding().0);
    }

    #[test]
    fn only_a_noticeable_hold_is_logged() {
        assert_eq!(held_line(std::time::Duration::from_millis(40)), None);
        let line = held_line(std::time::Duration::from_millis(23_400)).expect("a line");
        assert!(line.starts_with("ponko: held frames back 23.4 s"), "{line}");
    }
}
