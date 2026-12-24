//! Panics the engine expects and handles, such as a decoder's on a damaged
//! file: they get no crash report.

thread_local! {
    /// This thread is writing a crash report, or the engine handles its
    /// panics ([`without_report`]): a panic inside gets no report.
    pub static QUIET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Runs `work`; a panic in it gets no report. Where a panic ends the
/// process whatever catches it (`panic = "abort"`), it does.
pub fn without_report<R>(work: impl FnOnce() -> R) -> R {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            QUIET.with(|w| w.set(self.0));
        }
    }
    let _restore = Restore(QUIET.with(|w| w.replace(w.get() || cfg!(panic = "unwind"))));
    work()
}

/// `catch_unwind` for work whose panics the engine expects and handles, such
/// as a decoder's on a damaged file: they are logged, not reported.
pub fn caught<R>(work: impl FnOnce() -> R) -> std::thread::Result<R> {
    without_report(|| std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)))
}
