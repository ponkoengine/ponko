//! The time of day of a game: hours, days, seasons and years that go by
//! ([`DayClock`]).
//!
//! **Maturity: tested**, from the guide chapter `looks.md`. Game: none. Tests:
//! `tests/level_looks.rs`. Platforms: Linux, macOS and Windows, headless (the workspace tests in
//! the list of checks). Graphics: not covered by an image test of its own. Missing: a reference
//! game that uses it.
//!
//! ```
//! use ponko::prelude::*;
//!
//! fn setup(ctx: &mut Ctx) {
//!     ctx.world.insert_resource(DayClock {
//!         hour: 6.0,
//!         minutes_per_second: 5.0,
//!         days_in_a_season: 7,
//!         ..Default::default()
//!     });
//! }
//!
//! fn winter_kills_the_crops(ctx: &mut Ctx) {
//!     let clock = ctx.world.resource::<DayClock>();
//!     if clock.season() == 3 { /* .. */ }
//! }
//! # Game::new("t", 1, 1).sim_system(winter_kills_the_crops).setup(setup).run_headless(1);
//! ```
#![deny(missing_docs)]

use serde::{Deserialize, Serialize};

use crate::ecs_core::World;

const HOURS: f64 = 24.0;

/// The game's time of day, as a resource: put one in the world and its hours
/// go by, day after day and season after season.
///
/// The light of a 2D level goes with it
/// ([`LevelLook::hours_2d`](crate::look::LevelLook::hours_2d)), and so do
/// 2D lights that are [only on at
/// night](crate::d2::PointLight::only_at_night). In 3D, set the
/// `hour` and `day` of a `DayNight` to those of the clock.
///
/// It goes with the ticks of the simulation: a pause holds it, slow motion
/// slows it down, [`Ctx::hold_timers`](crate::ctx::Ctx::hold_timers) stops it
/// with the timers, and it is the same for everybody in lockstep. A world
/// save has it.
///
/// To do something once a day, keep the day it was done last, and compare:
/// that also counts for days that were [slept through](Self::skip_to).
///
/// ```
/// use ponko::prelude::*;
/// struct Farm { grown: u32 }
/// fn grow(ctx: &mut Ctx) {
///     let day = ctx.world.resource::<DayClock>().day;
///     let farm = ctx.world.resource_mut::<Farm>();
///     while farm.grown < day {
///         farm.grown += 1;
///         // One day's growth.
///     }
/// }
/// # Game::new("t", 1, 1).setup(|ctx| { ctx.world.insert_resource(DayClock::default()); ctx.world.insert_resource(Farm { grown: 0 }); }).sim_system(grow).run_headless(1);
/// ```
#[repr(C)] // shared with C/C++ (`PonkoDayClock`)
#[derive(ponko_macros::Describe, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DayClock {
    /// The time of day: 0 to 24, with 13.5 for half past one in the
    /// afternoon. Default 6.
    #[field(range = 0.0..=24.0)]
    pub hour: f64,
    /// Whole days gone by since the start. Default 0.
    pub day: u32,
    /// How many minutes go by in a second of the game. Default 1, a day in
    /// 24 minutes; 0 holds the time.
    #[field(range = 0.0..=60.0)]
    pub minutes_per_second: f32,
    /// Default 28.
    pub days_in_a_season: u32,
    /// How many seasons a year has. Default 4.
    pub seasons: u32,
    /// The hour at which it gets light. Default 6.
    #[field(range = 0.0..=24.0)]
    pub sunrise: f32,
    /// The hour at which it gets dark. Default 20.
    #[field(range = 0.0..=24.0)]
    pub sunset: f32,
    /// How many hours it takes to get light or dark, half of them before
    /// [`sunrise`](Self::sunrise) and [`sunset`](Self::sunset) and half
    /// after. Default 1.
    #[field(range = 0.0..=6.0)]
    pub twilight: f32,
}

impl Default for DayClock {
    fn default() -> Self {
        Self {
            hour: 6.0,
            day: 0,
            minutes_per_second: 1.0,
            days_in_a_season: 28,
            seasons: 4,
            sunrise: 6.0,
            sunset: 20.0,
            twilight: 1.0,
        }
    }
}

impl DayClock {
    /// Which season it is, from 0.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let clock = DayClock { day: 30, ..Default::default() };
    /// let name = ["spring", "summer", "autumn", "winter"][clock.season() as usize];
    /// assert_eq!((name, clock.day_of_season(), clock.year()), ("summer", 3, 1));
    /// ```
    #[must_use]
    pub fn season(&self) -> u32 {
        self.day / self.days_in_a_season.max(1) % self.seasons.max(1)
    }

    /// The day of the season, from 1.
    #[must_use]
    pub fn day_of_season(&self) -> u32 {
        self.day % self.days_in_a_season.max(1) + 1
    }

    /// The year, from 1.
    #[must_use]
    pub fn year(&self) -> u32 {
        (self.day / self.days_in_a_season.max(1) / self.seasons.max(1)).saturating_add(1)
    }

    /// Hours and minutes, as a clock shows them.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let (hours, minutes) = DayClock { hour: 6.5, ..Default::default() }.time();
    /// assert_eq!(format!("{hours}:{minutes:02}"), "6:30");
    /// ```
    #[must_use]
    pub fn time(&self) -> (u32, u32) {
        // What rounding took off a whole minute isn't a minute less.
        let minutes = (self.hour.clamp(0.0, HOURS) * 60.0 + 1e-6) as u32 % (24 * 60);
        (minutes / 60, minutes % 60)
    }

    /// How dark it is: 0 by day, 1 at night, and between them around
    /// [`sunrise`](Self::sunrise) and [`sunset`](Self::sunset).
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let at = |hour| DayClock { hour, ..Default::default() }.dark();
    /// assert_eq!((at(12.0), at(23.0)), (0.0, 1.0));
    /// assert!((at(20.0) - 0.5).abs() < 1e-6);
    /// ```
    #[must_use]
    pub fn dark(&self) -> f32 {
        let hour = self.hour as f32;
        let half = (self.twilight / 2.0).max(1e-4);
        // How far `hour` is past `from`, the short way round.
        let past = |from: f32| (hour - from + 12.0).rem_euclid(24.0) - 12.0;
        let share = |from: f32| {
            let t = ((past(from) + half) / (2.0 * half)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        // The nearer of the two is the one that counts.
        if past(self.sunrise).abs() <= past(self.sunset).abs() {
            1.0 - share(self.sunrise)
        } else {
            share(self.sunset)
        }
    }

    /// Has `minutes` go by at once.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut clock = DayClock { hour: 23.0, ..Default::default() };
    /// clock.advance(90.0);
    /// assert_eq!((clock.day, clock.time()), (1, (0, 30)));
    /// ```
    pub fn advance(&mut self, minutes: f64) {
        let hours = self.hour + minutes.max(0.0) / 60.0;
        if !hours.is_finite() {
            return;
        }
        let days = (hours / HOURS).floor();
        self.day = self.day.saturating_add(days as u32);
        self.hour = (hours - days * HOURS).max(0.0);
    }

    /// Goes on to the next time it is `hour`: tomorrow, if it is that late
    /// already. For a night in bed.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let mut clock = DayClock { hour: 22.0, ..Default::default() };
    /// clock.skip_to(6.0);
    /// assert_eq!((clock.day, clock.hour), (1, 6.0));
    /// ```
    pub fn skip_to(&mut self, hour: f64) {
        if !hour.is_finite() {
            return;
        }
        let hour = hour.rem_euclid(HOURS);
        if hour <= self.hour {
            self.day = self.day.saturating_add(1);
        }
        self.hour = hour;
    }
}

/// A tick of `seconds` is over.
pub(crate) fn tick_ran(world: &mut World, seconds: f64) {
    if let Some(clock) = world.get_resource_mut::<DayClock>() {
        let pace = f64::from(clock.minutes_per_second);
        if pace > 0.0 {
            clock.advance(seconds * pace);
        }
    }
}

/// How dark it is for lights that are only on at night: without a clock it
/// is always night.
pub(crate) fn dark(world: &World) -> f32 {
    world.get_resource::<DayClock>().map_or(1.0, DayClock::dark)
}
