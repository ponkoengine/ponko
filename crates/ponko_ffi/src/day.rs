//! The day clock over the C ABI (`ponko::day`).
#![deny(clippy::undocumented_unsafe_blocks)]

use ponko::prelude::DayClock;

use crate::ctx::ctx_access;
use crate::types::{SameLayout, same_layout, to_c};
use crate::{PonkoCtx, PonkoStatus, boundary, invalid};

/// The game's time of day (Rust `DayClock`). Start from
/// `ponko_day_clock_default()`.
/// ```
/// let c = ponko_ffi::ponko_day_clock_default();
/// assert_eq!((c.hour, c.seasons), (6.0, 4));
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoDayClock {
    /// The time of day, 0 to 24. Default 6.
    pub hour: f64,
    /// Whole days gone by since the start. Default 0.
    pub day: u32,
    /// How many minutes go by in a second of the game; 0 holds the time.
    /// Default 1.
    pub minutes_per_second: f32,
    /// Default 28.
    pub days_in_a_season: u32,
    /// How many seasons a year has. Default 4.
    pub seasons: u32,
    /// The hour at which it gets light. Default 6.
    pub sunrise: f32,
    /// The hour at which it gets dark. Default 20.
    pub sunset: f32,
    /// How many hours it takes to get light or dark. Default 1.
    pub twilight: f32,
}

same_layout!(
    PonkoDayClock,
    DayClock,
    hour = hour,
    day = day,
    minutes_per_second = minutes_per_second,
    days_in_a_season = days_in_a_season,
    seasons = seasons,
    sunrise = sunrise,
    sunset = sunset,
    twilight = twilight
);

/// A clock with the engine's defaults (Rust `DayClock::default()`).
/// ```
/// assert_eq!(ponko_ffi::ponko_day_clock_default().days_in_a_season, 28);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_day_clock_default() -> PonkoDayClock {
    to_c(DayClock::default())
}

/// How dark it is by `clock`: 0 by day, 1 at night (Rust `DayClock::dark`).
/// ```
/// assert_eq!(ponko_ffi::ponko_day_clock_dark(ponko_ffi::ponko_day_clock_default()), 0.5);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_day_clock_dark(clock: PonkoDayClock) -> f32 {
    to_c::<_, DayClock>(clock).dark()
}

/// Which season it is, from 0 (Rust `DayClock::season`).
/// ```
/// assert_eq!(ponko_ffi::ponko_day_clock_season(ponko_ffi::ponko_day_clock_default()), 0);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_day_clock_season(clock: PonkoDayClock) -> u32 {
    to_c::<_, DayClock>(clock).season()
}

/// The day of the season, from 1 (Rust `DayClock::day_of_season`).
/// ```
/// assert_eq!(ponko_ffi::ponko_day_clock_day_of_season(ponko_ffi::ponko_day_clock_default()), 1);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_day_clock_day_of_season(clock: PonkoDayClock) -> u32 {
    to_c::<_, DayClock>(clock).day_of_season()
}

/// The year, from 1 (Rust `DayClock::year`).
/// ```
/// assert_eq!(ponko_ffi::ponko_day_clock_year(ponko_ffi::ponko_day_clock_default()), 1);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_day_clock_year(clock: PonkoDayClock) -> u32 {
    to_c::<_, DayClock>(clock).year()
}

/// `clock` at the next time it is `hour`: tomorrow, if it is that late
/// already (Rust `DayClock::skip_to`).
/// ```
/// let c = ponko_ffi::ponko_day_clock_skip_to(ponko_ffi::ponko_day_clock_default(), 5.0);
/// assert_eq!((c.day, c.hour), (1, 5.0));
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_day_clock_skip_to(clock: PonkoDayClock, hour: f64) -> PonkoDayClock {
    let mut clock: DayClock = to_c(clock);
    clock.skip_to(hour);
    to_c(clock)
}

/// Puts `clock` into the world as its `DayClock`, where its hours go by, or
/// takes the world's away with null.
/// ```
/// let c = ponko_ffi::ponko_day_clock_default();
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_day_clock(std::ptr::null_mut(), &c) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; `clock` null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_day_clock(ctx: *mut PonkoCtx, clock: *const PonkoDayClock) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let clock = clock.as_ref().map(|c| to_c::<_, DayClock>(*c));
        ctx_access(ctx, |c| {
            match clock {
                Some(clock) => _ = c.world.insert_resource(clock),
                None => _ = c.world.remove_resource::<DayClock>(),
            }
            Ok(())
        })
    })
}

/// The world's day clock: whether it has one, and the clock (left alone when
/// it has none).
/// ```
/// let (mut on, mut c) = (false, ponko_ffi::ponko_day_clock_default());
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_day_clock(std::ptr::null_mut(), &mut on, &mut c) } as u32, 1);
/// ```
/// # Safety
/// `ctx` null or live; outputs writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_day_clock(
    ctx: *mut PonkoCtx,
    out_on: *mut bool,
    out_clock: *mut PonkoDayClock,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if out_on.is_null() || out_clock.is_null() {
            return Err(invalid("output is null"));
        }
        let clock = ctx_access(ctx, |c| Ok(c.world.get_resource::<DayClock>().copied()))?;
        out_on.write(clock.is_some());
        if let Some(clock) = clock {
            out_clock.write(to_c(clock));
        }
        Ok(())
    })
}
