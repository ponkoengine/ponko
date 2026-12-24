//! The engine's clock, which works in a browser too.

/// A point in time for measuring how long something took, like
/// `std::time::Instant` (which it is, on desktop), but also working in web
/// builds, where `std::time::Instant::now()` panics. Re-exported from
/// `web-time`; `ponko` has it as `ponko::perf::Instant`.
pub use web_time::Instant;
