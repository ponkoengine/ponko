//! [`Time`], the clock service at `ctx.time`, and the fixed-timestep
//! accumulator behind it.
//!
//! **What lives here:** the frame clock (`frame_dt`, `elapsed`, `frame`,
//! `fps`), the simulation clock (`sim_dt`, `sim_tick`, `sim_time`,
//! `fixed_dt`, `fixed_steps`, `fixed_alpha`) and its controls (`pause`,
//! `resume`, `step`, `set_speed`), plus [`Time::turns`] for spreading work
//! over ticks.
//!
//! **When to call it:** anywhere a system has `ctx`. Reads are valid in
//! setup, simulation systems and frame systems; `dt()` follows the kind of
//! system that is running, `frame_dt()` and `sim_dt()` say which one they
//! mean, and `game_dt()` is a frame's part of the game's clock: 0 while it is
//! paused. The controls take effect from the next frame.
//!
//! **What it needs:** nothing. It works headless, without a window, GPU or
//! audio device, and only borrows `ctx.time`, so it can be read while a
//! query over `ctx.world` is alive.
//!
//! Kept free of any windowing types so it can be unit tested directly.

#[allow(unused_imports)] // some only with a window
pub(crate) use ponko_world::time::{
    Clock, DEFAULT_FIXED_HZ, FrameTiming, MAX_FRAME_DT, MAX_SIM_TIME_PER_FRAME, MAX_STEPS_PER_FRAME, Passed, run_due,
};
pub use ponko_world::time::{RealTime, Time, Turns};
