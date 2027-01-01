//! How large somebody is who walks: physics says it, navigation asks for it.

/// Who walks over a mesh, for `NavBakeSettings::for_character`: a
/// `d3::Character`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is no character",
    note = "`NavBakeSettings::for_character` takes a `d3::Character`"
)]
pub trait Walker {
    /// How large it is, and what it climbs.
    fn size(&self) -> WalkerSize;
}

/// The size of a [`Walker`].
#[derive(Clone, Copy, Debug)]
pub struct WalkerSize {
    /// How wide it is from its middle, in metres.
    pub radius: f32,
    /// How high it is, in metres.
    pub height: f32,
    /// The highest step it takes, in metres.
    pub step_height: f32,
    /// The steepest slope it climbs, in radians.
    pub max_slope: f32,
}
