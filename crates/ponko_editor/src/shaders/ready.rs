//! The shaders a new one can begin with: each does something visible, says
//! in its comments how, and has values to pull at.

use crate::icons;

pub struct Ready {
    pub title: &'static str,
    pub about: &'static str,
    pub icon: &'static str,
    pub source: &'static str,
}

/// For models, for sprites, and over the whole picture.
pub const GROUPS: [(&str, &[Ready]); 3] = [
    (
        "For models",
        &[
            Ready {
                title: "Plain surface",
                about: "A color with soft spots, to begin with",
                icon: icons::SPHERE,
                source: include_str!("ready/plain.wgsl"),
            },
            Ready {
                title: "Water",
                about: "Waves, depth, and foam at the shore",
                icon: icons::WAVES,
                source: include_str!("ready/water.wgsl"),
            },
            Ready {
                title: "Dissolve",
                about: "Burns away with a glowing edge",
                icon: icons::FIRE,
                source: include_str!("ready/dissolve.wgsl"),
            },
            Ready {
                title: "Flag in the wind",
                about: "Bends the model itself, over time",
                icon: icons::FLAG_BANNER,
                source: include_str!("ready/flag.wgsl"),
            },
            Ready {
                title: "Outline",
                about: "Drawn like a comic, with a dark line",
                icon: icons::PENCIL_SIMPLE,
                source: include_str!("ready/outline.wgsl"),
            },
            Ready {
                title: "Hologram",
                about: "A figure of light, see-through and shaky",
                icon: icons::CUBE_TRANSPARENT,
                source: include_str!("ready/hologram.wgsl"),
            },
        ],
    ),
    (
        "For sprites",
        &[
            Ready {
                title: "Flash",
                about: "Lights up when something is hit",
                icon: icons::LIGHTNING,
                source: include_str!("ready/sprite_flash.wgsl"),
            },
            Ready {
                title: "Dissolve",
                about: "Goes away in glowing pieces",
                icon: icons::FIRE,
                source: include_str!("ready/sprite_dissolve.wgsl"),
            },
            Ready {
                title: "Outline",
                about: "A line around what is chosen",
                icon: icons::SELECTION,
                source: include_str!("ready/sprite_outline.wgsl"),
            },
        ],
    ),
    (
        "Over the whole picture",
        &[Ready {
            title: "Old film",
            about: "Less color, dark corners and a grain",
            icon: icons::FILM_STRIP,
            source: include_str!("ready/screen.wgsl"),
        }],
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use ponko::gfx::Graphics;
    use ponko::render::ShaderValues;

    #[test]
    fn every_ready_shader_compiles_and_has_values_with_help() {
        for one in GROUPS.iter().flat_map(|(_, all)| all.iter()) {
            let kind = crate::shaders::kind_of(one.source).expect(one.title);
            let errors = Graphics::shader_errors(kind, one.title, one.source);
            assert!(errors.is_empty(), "{}: {errors:?}", one.title);
            let values = ShaderValues::read(one.source).unwrap();
            assert!(values.values.len() > 1, "{}", one.title);
            assert!(
                values.values.iter().all(|value| !value.help.is_empty()),
                "{}",
                one.title
            );
        }
    }
}
