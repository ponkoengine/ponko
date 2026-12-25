//! Reflects [`d2::Text`](crate::d2::Text) as `"Text2D"`, the font by its file
//! name; and what texts in 2D and 3D worlds have in common.

use ponko_ecs::World;
use ponko_macros::Describe;
use serde::{Deserialize, Serialize};

use super::names::Names;
use super::parts::{Part, share};
use super::{ByFile, add_by_file};
use crate::color::Color;
use crate::math::Vec2;
use crate::text::{Font, TextAlign, TextOutline, TextShadow};
use ponko_base::floats::{self, from_json};

/// The file names of the fonts loaded with `Graphics::load_font`.
pub(crate) type FontNames = Names<Font>;

::inventory::submit! { Part::Shared(share::<FontNames>) }

#[derive(Describe, Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum AlignJson {
    /// Where the line begins: left, or right for Arabic.
    Start,
    Center,
    End,
}

impl From<TextAlign> for AlignJson {
    fn from(align: TextAlign) -> Self {
        match align {
            TextAlign::Start => Self::Start,
            TextAlign::Center => Self::Center,
            TextAlign::End => Self::End,
        }
    }
}

impl From<AlignJson> for TextAlign {
    fn from(align: AlignJson) -> Self {
        match align {
            AlignJson::Start => Self::Start,
            AlignJson::Center => Self::Center,
            AlignJson::End => Self::End,
        }
    }
}

/// The name of `font`'s file: `Ok(None)` for the built-in one, `Err` for one
/// that has no file.
pub(super) fn font_name(world: &World, font: Font) -> Result<Option<String>, ()> {
    if font == Font::DEFAULT {
        return Ok(None);
    }
    let names = world.get_resource::<FontNames>().ok_or(())?;
    names.name(font.id()).map(Some).ok_or(())
}

pub(super) fn font_named(world: &World, name: Option<&str>) -> Result<Font, String> {
    let Some(name) = name.filter(|name| !name.is_empty()) else {
        return Ok(Font::DEFAULT);
    };
    world
        .get_resource::<FontNames>()
        .and_then(|names| names.get(name))
        .ok_or_else(|| format!("font \"{name}\" isn't loaded: ctx.gfx.load_font(\"{name}\") first"))
}

/// A text in the 2D world.
#[derive(Describe, Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
struct Text2DJson {
    /// What it says, or a key of the string tables.
    text: String,
    /// The font file; without one, the built-in font.
    #[field(asset = "font")]
    #[serde(skip_serializing_if = "Option::is_none")]
    font: Option<String>,
    /// Height of a line.
    #[field(range = 1.0..=400.0, unit = "px")]
    size: f32,
    color: Color,
    /// Higher is in front, among sprites too.
    z: f32,
    /// Where lines of different lengths line up.
    align: AlignJson,
    /// The color of the line around the letters.
    outline: Color,
    /// How wide that line is; 0 is none.
    #[field(range = 0.0..=40.0, unit = "px")]
    outline_width: f32,
    /// The color of the shadow; see-through is none.
    shadow: Color,
    /// How far right and down the shadow falls.
    #[field(unit = "px")]
    shadow_offset: Vec2,
    /// How soft the shadow's edge is.
    #[field(range = 0.0..=40.0, unit = "px")]
    shadow_blur: f32,
    /// A thin soft edge that keeps the letters readable over any picture,
    /// unless they have an outline or a shadow.
    halo: bool,
}

impl Text2DJson {
    fn of(font: Option<String>, t: &crate::d2::Text) -> Self {
        Self {
            text: t.text.clone(),
            font,
            size: t.size,
            color: t.color,
            z: t.z,
            align: t.align.into(),
            outline: t.outline.color,
            outline_width: t.outline.width,
            shadow: t.shadow.color,
            shadow_offset: t.shadow.offset,
            shadow_blur: t.shadow.blur,
            halo: t.halo,
        }
    }
}

impl Default for Text2DJson {
    fn default() -> Self {
        Self::of(None, &crate::d2::Text::new("Text"))
    }
}

/// Reflects [`d2::Text`](crate::d2::Text) as `"Text2D"`. One whose font was
/// made in code isn't saved.
pub(crate) fn reflect_text2d(world: &mut World) {
    if world.get_resource::<FontNames>().is_none() {
        world.insert_resource(FontNames::default());
    }
    let how = ByFile::<crate::d2::Text, Text2DJson>::new(
        |world, t| {
            let font = font_name(world, t.font).ok()?;
            Some(floats::to_json(&Text2DJson::of(font, t)))
        },
        |world, value| {
            let json: Text2DJson = from_json(value)?;
            Ok(crate::d2::Text {
                font: font_named(world, json.font.as_deref())?,
                text: json.text,
                size: json.size,
                color: json.color,
                z: json.z,
                align: json.align.into(),
                outline: TextOutline::new(json.outline, json.outline_width),
                shadow: TextShadow {
                    offset: json.shadow_offset,
                    color: json.shadow,
                    blur: json.shadow_blur,
                },
                halo: json.halo,
            })
        },
    );
    add_by_file(world, "Text2D", &how);
}
