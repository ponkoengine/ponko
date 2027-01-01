//! What the parts of a collision mesh are made of: the materials of the
//! file its triangles are from, the layers painted on a terrain.

use std::sync::Arc;

use glam::Vec3;

use crate::collision::SurfaceId;

/// What a collision mesh knows of what it is made of.
#[derive(Clone, Default)]
#[doc(hidden)]
pub enum Surfaces {
    /// Nothing.
    #[default]
    Unknown,
    /// From which triangle on it is what, the first ones first.
    Triangles(Arc<[(u32, SurfaceId)]>),
    /// A terrain, as painted.
    Painted(Arc<Painted>),
}

/// The layer that shows most at each point of a terrain's weights.
#[doc(hidden)]
pub struct Painted {
    layers: Vec<SurfaceId>,
    side: u32,
    strongest: Vec<u8>,
}

impl Surfaces {
    #[doc(hidden)]
    pub fn triangles(parts: impl IntoIterator<Item = (u32, SurfaceId)>) -> Self {
        let mut parts: Vec<_> = parts.into_iter().collect();
        parts.sort_by_key(|(first, _)| *first);
        if parts.iter().all(|(_, name)| name.is_empty()) {
            return Self::Unknown;
        }
        Self::Triangles(parts.into())
    }

    /// The `layers` of a terrain, and which of them is the `strongest` at
    /// each of `side` × `side` points from edge to edge.
    #[doc(hidden)]
    pub fn painted(layers: Vec<SurfaceId>, side: u32, strongest: Vec<u8>) -> Self {
        if layers.len() < 2 || side < 2 || strongest.len() != (side * side) as usize {
            return layers.first().map_or(Self::Unknown, |&all| Self::triangles([(0, all)]));
        }
        Self::Painted(Arc::new(Painted {
            layers,
            side,
            strongest,
        }))
    }

    /// What it is made of at `triangle` or, for a terrain, at `place`: 0 to 1
    /// along its X and Z.
    pub(crate) fn at(&self, triangle: Option<u32>, place: impl FnOnce() -> Option<Vec3>) -> SurfaceId {
        match self {
            Self::Unknown => SurfaceId::default(),
            Self::Triangles(parts) => {
                let of = triangle.unwrap_or(0);
                let after = parts.partition_point(|(first, _)| *first <= of);
                after.checked_sub(1).map_or_else(SurfaceId::default, |at| parts[at].1)
            }
            Self::Painted(paint) => {
                let Some(place) = place() else {
                    return SurfaceId::default();
                };
                let last = paint.side - 1;
                let pixel = |along: f32| ((along * last as f32).round() as u32).min(last);
                let at = pixel(place.z) * paint.side + pixel(place.x);
                let layer = paint.strongest[at as usize];
                paint.layers.get(usize::from(layer)).copied().unwrap_or_default()
            }
        }
    }

    /// Its triangles' surfaces `by` triangles further on, to join meshes.
    #[doc(hidden)]
    pub fn moved(&self, by: u32) -> Vec<(u32, SurfaceId)> {
        match self {
            Self::Triangles(parts) => parts.iter().map(|&(first, name)| (first + by, name)).collect(),
            _ => vec![(by, SurfaceId::default())],
        }
    }
}
