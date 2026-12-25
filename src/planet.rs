//! Planets: a globe seen from orbit that hands over to a flat map up close
//! (feature `3d`).
//!
//! ```
//! use ponko::math::DVec3;
//! use ponko::planet::{LatLon, PlanetDesc};
//!
//! // The Earth, with the place the game plays on top, at the origin.
//! let radius = 6_371_000.0;
//! let home = LatLon::new(45.8, 16.0);
//! let earth = PlanetDesc::new(radius)
//!     .with_rotation(PlanetDesc::upright_at(home))
//!     .with_center(DVec3::new(0.0, -radius, 0.0));
//! assert!(earth.point(home, 0.0).length() < 1.0);
//! ```
//!
//! See [Planets](https://ponko.dev/guide/terrain.html#planets) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
//!
//! A game that plays on a flat, projected map of a region of a planet (a
//! strategy, transport or flight game) can show the whole planet as a sphere
//! when zoomed far out, let the player spin it and pick a place, and zoom
//! back in to the flat map there:
//!
//! - [`Planet`] draws the sphere: an equal-angle cube sphere, each face a
//!   quadtree of patches whose heights, colours, night lights and water the
//!   game fills on worker threads ([`PlanetPatch`], [`PatchSamples`]), with
//!   levels of detail by screen error, skirts against cracks and `f64`
//!   placement. [`planet_material`] lights it by the scene's sun with a
//!   night side, city lights and a glint on water;
//!   [`Planet::set_atmosphere`] adds a rim of air.
//! - [`LatLon`] places, and [`PlanetDesc`] converts them to world positions
//!   and back and picks them with rays ([`Planet::pick_screen`] under the
//!   mouse).
//! - [`MapProjection`] goes between latitude and longitude and the flat
//!   map's coordinates: [`MapProjection::equirectangular`],
//!   [`MapProjection::lambert_conformal_conic`], or any pair of functions.
//! - [`GlobeCamera`] spins and zooms round the globe, and [`Handover`] gives
//!   the matching camera over the flat map and a blend factor, so the place
//!   under the camera stays put on screen while the game cross-fades from
//!   one to the other.
#![deny(missing_docs)]
pub use crate::three::planet::{
    GlobeCamera, GlobePose, Handover, HandoverViews, LatLon, MapProjection, PLANET_MAX_LEVELS, PatchSamples, Planet,
    PlanetAtmosphere, PlanetDesc, PlanetLook, PlanetPatch, PlanetStats, planet_material,
};
