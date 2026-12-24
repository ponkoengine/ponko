//! Material pipeline-set selection (renderer-internal).

/// Which faces of a material's triangles are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[doc(hidden)]
pub enum MaterialSides {
    /// Back faces culled: the default.
    One,
    /// Both faces drawn (`MaterialDesc::double_sided`); `surface` sees the
    /// normal flipped on the back.
    Both,
}

impl MaterialSides {
    /// Every supported value, in renderer build order.
    #[doc(hidden)]
    pub const ALL: [MaterialSides; 2] = [MaterialSides::One, MaterialSides::Both];

    /// Resolve the draw flags using the renderer's precedence.
    #[doc(hidden)]
    pub fn of(double_sided: bool) -> Self {
        if double_sided {
            MaterialSides::Both
        } else {
            MaterialSides::One
        }
    }

    #[cfg(feature = "window")]
    #[doc(hidden)]
    pub fn index(self) -> usize {
        self as usize
    }
}

/// How a draw's instances reach the vertex shader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[doc(hidden)]
pub enum MaterialInstancing {
    /// One instance record per model (transform, tint, decal layers).
    Plain,
    /// Like `Plain`, for models crossfading between two levels of detail:
    /// every fragment entry point discards the pixels the dither drops.
    Crossfade,
    /// Every instance of the draw reads the same record (zero stride): a
    /// mesh drawn `count` times from a GPU buffer, read as `items` in
    /// `vertex`. Buffer-driven draws never crossfade.
    Shared,
    /// Like `Plain`, for a CPU-path instance batch with custom values
    /// whose shader reads them (`ponko_instance_custom`): a second
    /// per-instance buffer holds each instance's value, read by the `_custom`
    /// vertex entry points. Built only for shaders that read them.
    Custom,
}

impl MaterialInstancing {
    /// Every supported value, in renderer build order.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub const ALL: [MaterialInstancing; 4] = [
        MaterialInstancing::Plain,
        MaterialInstancing::Crossfade,
        MaterialInstancing::Shared,
        MaterialInstancing::Custom,
    ];

    /// The instancing of a draw: buffer-driven wins over crossfading.
    /// Resolve the draw flags using the renderer's precedence.
    #[doc(hidden)]
    pub fn of(fading: bool, shared: bool) -> Self {
        if shared {
            MaterialInstancing::Shared
        } else if fading {
            MaterialInstancing::Crossfade
        } else {
            MaterialInstancing::Plain
        }
    }

    #[cfg(feature = "window")]
    #[doc(hidden)]
    pub fn fades(self) -> bool {
        self == MaterialInstancing::Crossfade
    }

    #[cfg(feature = "window")]
    #[doc(hidden)]
    pub fn shared(self) -> bool {
        self == MaterialInstancing::Shared
    }

    /// Whether its draws bring each instance's custom value in a buffer of
    /// their own (see [`MaterialInstancing::Custom`]).
    #[cfg(feature = "window")]
    #[doc(hidden)]
    pub fn custom(self) -> bool {
        self == MaterialInstancing::Custom
    }
}

/// Reusable key for a material shader's pipeline set, independent of GPU handles.
///
/// Blend selects a pass inside this set, rather than another set. Skinning
/// happens before drawing; lit/unlit is selected by the surface hook. Shader
/// identity, target formats, samples and device features also enter the
/// renderer's private pipeline cache key. This is not a serialized cache ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[doc(hidden)]
pub struct MaterialVariantKey {
    /// Which triangle faces are drawn.
    #[doc(hidden)]
    pub sides: MaterialSides,
    /// How vertex instances are supplied.
    pub(crate) instancing: MaterialInstancing,
    /// Whether the draw's transforms mirror the mesh (a negative
    /// determinant: one or three negative scales), which turns every
    /// triangle around: its outside then faces the camera clockwise.
    #[doc(hidden)]
    pub mirrored: bool,
}

impl MaterialVariantKey {
    /// Every variant, in renderer build order: the plain ones first (those
    /// are built with the shader), the mirrored ones last. A place here is
    /// what a recorded pipeline list holds.
    #[doc(hidden)]
    pub const ALL: [MaterialVariantKey; 16] = [
        MaterialVariantKey::new(MaterialSides::One, MaterialInstancing::Plain),
        MaterialVariantKey::new(MaterialSides::Both, MaterialInstancing::Plain),
        MaterialVariantKey::new(MaterialSides::One, MaterialInstancing::Crossfade),
        MaterialVariantKey::new(MaterialSides::Both, MaterialInstancing::Crossfade),
        MaterialVariantKey::new(MaterialSides::One, MaterialInstancing::Shared),
        MaterialVariantKey::new(MaterialSides::Both, MaterialInstancing::Shared),
        MaterialVariantKey::new(MaterialSides::One, MaterialInstancing::Custom),
        MaterialVariantKey::new(MaterialSides::Both, MaterialInstancing::Custom),
        MaterialVariantKey::new(MaterialSides::One, MaterialInstancing::Plain).facing(true),
        MaterialVariantKey::new(MaterialSides::Both, MaterialInstancing::Plain).facing(true),
        MaterialVariantKey::new(MaterialSides::One, MaterialInstancing::Crossfade).facing(true),
        MaterialVariantKey::new(MaterialSides::Both, MaterialInstancing::Crossfade).facing(true),
        MaterialVariantKey::new(MaterialSides::One, MaterialInstancing::Shared).facing(true),
        MaterialVariantKey::new(MaterialSides::Both, MaterialInstancing::Shared).facing(true),
        MaterialVariantKey::new(MaterialSides::One, MaterialInstancing::Custom).facing(true),
        MaterialVariantKey::new(MaterialSides::Both, MaterialInstancing::Custom).facing(true),
    ];

    /// The variants warming builds before play: all but the mirrored ones
    /// of crossfading and buffer-driven draws, which few games have (they
    /// are built when first drawn, and with a recorded pipeline list).
    pub(crate) fn warmed() -> impl Iterator<Item = MaterialVariantKey> {
        Self::ALL
            .into_iter()
            .filter(|v| !v.mirrored || v.instancing == MaterialInstancing::Plain)
    }

    /// The key of an unmirrored draw from its two independent features.
    #[doc(hidden)]
    pub const fn new(sides: MaterialSides, instancing: MaterialInstancing) -> Self {
        Self {
            sides,
            instancing,
            mirrored: false,
        }
    }

    /// The same, for a draw whose transforms mirror the mesh or don't.
    #[doc(hidden)]
    pub const fn facing(mut self, mirrored: bool) -> Self {
        self.mirrored = mirrored;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variant_keys_cover_the_renderer_sets_without_device_handles() {
        let keys: std::collections::HashSet<_> = MaterialVariantKey::ALL.into_iter().collect();
        assert_eq!(keys.len(), 16);
        for sides in MaterialSides::ALL {
            for instancing in MaterialInstancing::ALL {
                for mirrored in [false, true] {
                    assert!(keys.contains(&MaterialVariantKey::new(sides, instancing).facing(mirrored)));
                }
            }
        }
        assert_eq!(MaterialInstancing::of(true, true), MaterialInstancing::Shared);
    }
}
