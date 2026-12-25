//! The day clock and the pictures of tilesets through the C ABI.
mod common;
use common::last_error;
use ponko_ffi::PonkoStatus::*;
use ponko_ffi::*;
use std::ptr::{null, null_mut};

#[test]
fn the_clock_is_kept_in_the_world_and_says_the_season() {
    common::run_ctx(|ctx| unsafe {
        let (mut on, mut clock) = (true, ponko_day_clock_default());
        assert_eq!(ponko_ctx_day_clock(ctx, &mut on, &mut clock), PONKO_OK);
        assert!(!on);
        (clock.day, clock.hour) = (90, 22.0);
        assert_eq!(ponko_ctx_set_day_clock(ctx, &clock), PONKO_OK);
        let mut now = ponko_day_clock_default();
        assert_eq!(ponko_ctx_day_clock(ctx, &mut on, &mut now), PONKO_OK);
        assert!(on && now == clock);
        assert_eq!((ponko_day_clock_season(clock), ponko_day_clock_year(clock)), (3, 1));
        assert_eq!(ponko_day_clock_day_of_season(clock), 7);
        assert_eq!(ponko_day_clock_dark(clock), 1.0);
        let morning = ponko_day_clock_skip_to(clock, 6.0);
        assert_eq!((morning.day, morning.hour), (91, 6.0));
        assert_ne!(ponko_ctx_day_clock(ctx, null_mut(), &mut clock), PONKO_OK);
        assert_eq!(ponko_ctx_set_day_clock(ctx, null()), PONKO_OK);
        assert_eq!(ponko_ctx_day_clock(ctx, &mut on, &mut clock), PONKO_OK);
        assert!(!on);
    });
}

#[test]
fn a_picture_that_is_missing_is_refused() {
    common::run_ctx(|ctx| unsafe {
        let ground = c"ground".as_ptr();
        let missing = c"no such.png".as_ptr();
        assert_eq!(ponko_ctx_set_tileset_picture(ctx, ground, missing), PONKO_NOT_FOUND);
        assert!(last_error().contains("no such.png"), "{}", last_error());
        assert_eq!(ponko_ctx_set_tileset_picture(ctx, ground, null()), PONKO_OK);
    });
}
