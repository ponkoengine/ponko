//! The beat grid a song's changes keep to.

/// When a music change happens.
///
/// ```
/// use ponko::audio::Quantize;
/// assert_eq!(Quantize::default(), Quantize::Now);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Quantize {
    /// At once.
    #[default]
    Now,
    /// On the next beat.
    Beat,
    /// On the next bar line.
    Bar,
}

/// The first beat at or after `beat` that `at` waits for (`beat` itself for
/// [`Quantize::Now`] or without a tempo).
pub fn boundary(beat: f64, at: Quantize, beats_per_bar: u32, bpm: f32) -> f64 {
    if bpm <= 0.0 {
        return beat;
    }
    // A hair of slack, so a change asked for right on a beat takes it.
    let eps = 1e-6;
    match at {
        Quantize::Now => beat,
        Quantize::Beat => (beat - eps).ceil().max(0.0),
        Quantize::Bar => {
            let bar = f64::from(beats_per_bar.max(1));
            ((beat - eps) / bar).ceil().max(0.0) * bar
        }
    }
}
