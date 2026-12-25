//! Which system runs now, for queues that each system reads on its own.

thread_local! {
    /// The system that runs on this thread and the number of its run.
    static CURRENT: std::cell::Cell<(u32, u64)> = const { std::cell::Cell::new((0, 0)) };
}

/// The id of the system that runs and which run it is, for queues that are
/// read like the engine's events (`ctx.ui.events()`). Outside systems the id
/// is 0.
#[must_use]
pub fn now() -> (u32, u64) {
    CURRENT.get()
}

/// The system that runs from now on, and the number of its run.
pub fn set(run: (u32, u64)) {
    CURRENT.set(run);
}
