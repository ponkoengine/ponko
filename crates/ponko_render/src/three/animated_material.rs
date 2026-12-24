//! Material values that clips animate ([`AnimatedProperty::Material`]),
//! put on the materials just before a frame is drawn.
//!
//! Each animated material keeps the description the game or file gave it
//! (its base): every frame starts from the base, sets what the clips keyed
//! (mixed with the base by the weight they leave over) and updates the
//! material only when that differs from what was written last. A material
//! no clip keys any more goes back to its base. A material the game
//! updated meanwhile takes that as its new base.

use glam::{Vec2, Vec4};

use super::{Material, MaterialDesc, MaterialProperty, linear};
use crate::color::Color;

/// What a glTF file says of a material, beyond its description, that its
/// animated values combine with: the description's emissive color is the
/// file's emissive factor times its strength, and its alpha the file's
/// times what transmission lets through.
#[derive(Debug, Clone, Copy, PartialEq)]
#[doc(hidden)]
pub struct MaterialFactors {
    /// Linear RGB, before the strength.
    pub emissive: [f32; 3],
    pub emissive_strength: f32,
    /// What the base color's alpha is multiplied by.
    pub alpha_scale: f32,
}

impl MaterialFactors {
    /// The factors a description stands for on its own: its emissive color
    /// at strength 1, its alpha as it is.
    #[doc(hidden)]
    pub fn of(desc: &MaterialDesc) -> Self {
        let [r, g, b, _] = linear(desc.emissive);
        Self {
            emissive: [r, g, b],
            emissive_strength: 1.0,
            alpha_scale: 1.0,
        }
    }
}

/// One material clips animate.
#[derive(Debug, Clone)]
#[doc(hidden)]
pub struct AnimatedMaterial {
    #[doc(hidden)]
    pub material: Material,
    #[doc(hidden)]
    pub base: MaterialDesc,
    #[doc(hidden)]
    pub factors: MaterialFactors,
    /// What the animation wrote last (`None`: the base is on).
    #[doc(hidden)]
    pub written: Option<MaterialDesc>,
    /// This frame's description and factors, while clips key it.
    #[doc(hidden)]
    pub next: Option<(MaterialDesc, MaterialFactors)>,
}

/// sRGB from linear, as glTF factors become a [`Color`].
fn srgb(linear: f32) -> f32 {
    super::to_srgb(linear.max(0.0))
}

impl MaterialProperty {
    /// The property's value in `desc` (and `factors`), in the components the
    /// clip keys it in.
    #[doc(hidden)]
    pub fn value_in(self, desc: &MaterialDesc, factors: &MaterialFactors) -> Vec4 {
        let rgb = |c: Color| {
            let [r, g, b, _] = linear(c);
            Vec4::new(r, g, b, 0.0)
        };
        let layers = &desc.layers;
        let x = |v: f32| Vec4::new(v, 0.0, 0.0, 0.0);
        let xy = |v: Vec2| Vec4::new(v.x, v.y, 0.0, 0.0);
        match self {
            MaterialProperty::Color => {
                let [r, g, b, a] = linear(desc.color);
                Vec4::new(r, g, b, a / factors.alpha_scale.max(1e-6))
            }
            MaterialProperty::Emissive => Vec4::from((glam::Vec3::from(factors.emissive), 0.0)),
            MaterialProperty::EmissiveStrength => x(factors.emissive_strength),
            MaterialProperty::Roughness => x(desc.roughness),
            MaterialProperty::Metallic => x(desc.metallic),
            MaterialProperty::NormalStrength => x(desc.normal_strength),
            MaterialProperty::AlphaCutoff => x(desc.alpha_cutoff),
            MaterialProperty::TextureOffset => xy(desc.texture_transform.offset),
            MaterialProperty::TextureRotation => x(desc.texture_transform.rotation),
            MaterialProperty::TextureScale => xy(desc.texture_transform.scale),
            MaterialProperty::MapTextureOffset(map) => xy(desc.texture_transform_for(map).offset),
            MaterialProperty::MapTextureRotation(map) => x(desc.texture_transform_for(map).rotation),
            MaterialProperty::MapTextureScale(map) => xy(desc.texture_transform_for(map).scale),
            MaterialProperty::Clearcoat => x(layers.clearcoat),
            MaterialProperty::ClearcoatRoughness => x(layers.clearcoat_roughness),
            MaterialProperty::SheenColor => rgb(layers.sheen_color),
            MaterialProperty::SheenRoughness => x(layers.sheen_roughness),
            MaterialProperty::Specular => x(layers.specular),
            MaterialProperty::SpecularColor => rgb(layers.specular_color),
            MaterialProperty::Ior => x(layers.ior),
            MaterialProperty::Anisotropy => x(layers.anisotropy),
            MaterialProperty::AnisotropyRotation => x(layers.anisotropy_rotation),
            MaterialProperty::Iridescence => x(layers.iridescence),
            MaterialProperty::IridescenceIor => x(layers.iridescence_ior),
            MaterialProperty::IridescenceThinnest => x(layers.iridescence_thickness[0]),
            MaterialProperty::IridescenceThickest => x(layers.iridescence_thickness[1]),
        }
    }

    /// Sets the property to `v` in `desc` (and `factors`), each value kept in
    /// the range the material takes.
    #[doc(hidden)]
    pub fn set_in(self, desc: &mut MaterialDesc, factors: &mut MaterialFactors, v: Vec4) {
        let unit = |v: f32| v.clamp(0.0, 1.0);
        let color = |v: Vec4| Color::rgb(srgb(v.x), srgb(v.y), srgb(v.z));
        let layers = &mut desc.layers;
        match self {
            MaterialProperty::Color => {
                desc.color = Color::rgba(srgb(v.x), srgb(v.y), srgb(v.z), unit(v.w * factors.alpha_scale));
            }
            MaterialProperty::Emissive => factors.emissive = [v.x, v.y, v.z].map(|c| c.max(0.0)),
            MaterialProperty::EmissiveStrength => factors.emissive_strength = v.x.max(0.0),
            MaterialProperty::Roughness => desc.roughness = unit(v.x),
            MaterialProperty::Metallic => desc.metallic = unit(v.x),
            MaterialProperty::NormalStrength => desc.normal_strength = v.x,
            MaterialProperty::AlphaCutoff => desc.alpha_cutoff = v.x.max(0.0),
            MaterialProperty::TextureOffset => desc.texture_transform.offset = v.truncate().truncate(),
            MaterialProperty::TextureRotation => desc.texture_transform.rotation = v.x,
            MaterialProperty::TextureScale => desc.texture_transform.scale = v.truncate().truncate(),
            MaterialProperty::MapTextureOffset(map)
            | MaterialProperty::MapTextureRotation(map)
            | MaterialProperty::MapTextureScale(map) => {
                let mut transform = desc.texture_transform_for(map);
                match self {
                    MaterialProperty::MapTextureOffset(_) => transform.offset = v.truncate().truncate(),
                    MaterialProperty::MapTextureRotation(_) => transform.rotation = v.x,
                    _ => transform.scale = v.truncate().truncate(),
                }
                desc.texture_transform_overrides.set(map, Some(transform));
            }
            MaterialProperty::Clearcoat => layers.clearcoat = unit(v.x),
            MaterialProperty::ClearcoatRoughness => layers.clearcoat_roughness = unit(v.x),
            MaterialProperty::SheenColor => layers.sheen_color = color(v),
            MaterialProperty::SheenRoughness => layers.sheen_roughness = unit(v.x),
            MaterialProperty::Specular => layers.specular = unit(v.x),
            MaterialProperty::SpecularColor => layers.specular_color = color(v),
            MaterialProperty::Ior => layers.ior = v.x.max(1.0),
            MaterialProperty::Anisotropy => layers.anisotropy = v.x.clamp(-1.0, 1.0),
            MaterialProperty::AnisotropyRotation => layers.anisotropy_rotation = v.x,
            MaterialProperty::Iridescence => layers.iridescence = unit(v.x),
            MaterialProperty::IridescenceIor => layers.iridescence_ior = v.x.max(1.0),
            MaterialProperty::IridescenceThinnest => layers.iridescence_thickness[0] = v.x.max(0.0),
            MaterialProperty::IridescenceThickest => layers.iridescence_thickness[1] = v.x.max(0.0),
        }
    }
}

impl AnimatedMaterial {
    /// The description `desc` with the emissive color of `factors`.
    #[doc(hidden)]
    pub fn finished(mut desc: MaterialDesc, factors: &MaterialFactors) -> MaterialDesc {
        let [r, g, b] = factors.emissive.map(|c| srgb(c * factors.emissive_strength));
        desc.emissive = Color::rgb(r, g, b);
        desc
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_property_reads_back_what_it_sets() {
        let mut desc = MaterialDesc::default();
        let mut factors = MaterialFactors::of(&desc);
        for (property, v) in [
            (MaterialProperty::Color, Vec4::new(0.25, 0.5, 1.0, 0.5)),
            (MaterialProperty::Emissive, Vec4::new(1.0, 0.5, 0.0, 0.0)),
            (MaterialProperty::EmissiveStrength, Vec4::X * 3.0),
            (MaterialProperty::Roughness, Vec4::X * 0.25),
            (MaterialProperty::Metallic, Vec4::X * 0.75),
            (MaterialProperty::NormalStrength, Vec4::X * 2.0),
            (MaterialProperty::AlphaCutoff, Vec4::X * 0.25),
            (MaterialProperty::TextureOffset, Vec4::new(0.5, -0.25, 0.0, 0.0)),
            (MaterialProperty::TextureRotation, Vec4::X * 1.5),
            (MaterialProperty::TextureScale, Vec4::new(2.0, 3.0, 0.0, 0.0)),
            (MaterialProperty::Clearcoat, Vec4::X * 0.5),
            (MaterialProperty::ClearcoatRoughness, Vec4::X * 0.25),
            (MaterialProperty::SheenColor, Vec4::new(1.0, 0.0, 0.5, 0.0)),
            (MaterialProperty::SheenRoughness, Vec4::X * 0.5),
            (MaterialProperty::Specular, Vec4::X * 0.5),
            (MaterialProperty::SpecularColor, Vec4::new(0.0, 1.0, 0.5, 0.0)),
            (MaterialProperty::Ior, Vec4::X * 1.33),
            (MaterialProperty::Anisotropy, Vec4::X * -0.5),
            (MaterialProperty::AnisotropyRotation, Vec4::X * 0.5),
            (MaterialProperty::Iridescence, Vec4::X * 0.5),
            (MaterialProperty::IridescenceIor, Vec4::X * 1.8),
            (MaterialProperty::IridescenceThinnest, Vec4::X * 150.0),
            (MaterialProperty::IridescenceThickest, Vec4::X * 600.0),
        ] {
            property.set_in(&mut desc, &mut factors, v);
            let back = property.value_in(&desc, &factors);
            assert!(back.abs_diff_eq(v, 1e-4), "{property:?}: set {v}, read {back}");
        }
    }

    #[test]
    fn out_of_range_values_are_kept_in_range() {
        let mut desc = MaterialDesc::default();
        let mut factors = MaterialFactors::of(&desc);
        MaterialProperty::Roughness.set_in(&mut desc, &mut factors, Vec4::X * 3.0);
        MaterialProperty::Ior.set_in(&mut desc, &mut factors, Vec4::X * 0.5);
        MaterialProperty::Color.set_in(&mut desc, &mut factors, Vec4::new(1.0, 1.0, 1.0, 2.0));
        assert_eq!((desc.roughness, desc.layers.ior, desc.color.a), (1.0, 1.0, 1.0));
        assert!(desc.layers.problem().is_none());
    }

    #[test]
    fn the_emissive_color_is_the_factor_times_the_strength() {
        let factors = MaterialFactors {
            emissive: [0.5, 0.25, 0.0],
            emissive_strength: 2.0,
            alpha_scale: 1.0,
        };
        let desc = AnimatedMaterial::finished(MaterialDesc::default(), &factors);
        let [r, g, b, _] = linear(desc.emissive);
        assert!(
            (r - 1.0).abs() < 1e-4 && (g - 0.5).abs() < 1e-4 && b == 0.0,
            "{r} {g} {b}"
        );
    }
}
