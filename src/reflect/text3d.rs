//! Reflects a text in the 3D world, [`Text3D`], as `"Text3D"`: its font by
//! the file it is from, and how it looks.

use ponko_ecs::World;
use ponko_macros::Describe;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::names::Names;
use super::parts::{Part, share};
use super::{ByFile, add_by_file};
use crate::color::Color;
use crate::d3::Text as Text3D;
use crate::text::{Font, TextAlign};
use ponko_base::floats::{self, from_json};

/// The reflected name.
pub(crate) const NAME: &str = "Text3D";

/// The file names of the fonts loaded with `Graphics::load_font`.
pub(crate) type FontNames = Names<Font>;

::inventory::submit! { Part::Shared(share::<FontNames>) }

#[derive(Describe, Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum AlignJson {
    /// Where the line begins: left, or right for Arabic.
    Start,
    Center,
    End,
}

/// Text that stands in the world: a sign, a name.
#[derive(Describe, Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(default, deny_unknown_fields)]
struct TextJson {
    /// What it says, or a key of the string tables.
    text: String,
    /// The font file; none is the engine's own.
    #[field(asset = "font")]
    font: Option<String>,
    /// The height of a line.
    #[field(range = 0.0..=100.0, unit = "m")]
    size: f32,
    /// The color of the letters.
    color: Color,
    /// The color of the line around them.
    outline: Color,
    /// How wide that line is, in heights of a line.
    #[field(range = 0.0..=0.12)]
    outline_width: f32,
    /// How soft the edges are, in heights of a line.
    #[field(range = 0.0..=0.12)]
    softness: f32,
    /// Where a line stands that is shorter than others.
    align: AlignJson,
    /// Always turned to the camera.
    billboard: bool,
}

impl Default for TextJson {
    fn default() -> Self {
        let usual = Text3D::new("Text");
        Self {
            text: usual.text,
            font: None,
            size: usual.size,
            color: usual.color,
            outline: usual.outline,
            outline_width: usual.outline_width,
            softness: usual.softness,
            align: AlignJson::Center,
            billboard: usual.billboard,
        }
    }
}

/// `None` for one in a font that no file can name.
fn text_json(world: &World, text: &Text3D) -> Option<Result<Value, String>> {
    let font = match text.font {
        Font::DEFAULT => None,
        font => Some(world.get_resource::<FontNames>()?.name(font.0)?),
    };
    let json = TextJson {
        text: text.text.clone(),
        font,
        size: text.size,
        color: text.color,
        outline: text.outline,
        outline_width: text.outline_width,
        softness: text.softness,
        align: match text.align {
            TextAlign::Start => AlignJson::Start,
            TextAlign::Center => AlignJson::Center,
            TextAlign::End => AlignJson::End,
        },
        billboard: text.billboard,
    };
    Some(floats::to_json(&json))
}

fn text_from_json(world: &World, value: Value) -> Result<Text3D, String> {
    let json: TextJson = from_json(value)?;
    let font = match &json.font {
        None => Font::DEFAULT,
        Some(name) => world
            .get_resource::<FontNames>()
            .and_then(|names| names.get(name))
            .ok_or_else(|| format!("font \"{name}\" isn't loaded: ctx.gfx.load_font(\"{name}\") first"))?,
    };
    Ok(Text3D {
        text: json.text,
        font,
        size: json.size,
        color: json.color,
        outline: json.outline,
        outline_width: json.outline_width,
        softness: json.softness,
        align: match json.align {
            AlignJson::Start => TextAlign::Start,
            AlignJson::Center => TextAlign::Center,
            AlignJson::End => TextAlign::End,
        },
        billboard: json.billboard,
    })
}

/// Reflects [`Text3D`] as `"Text3D"`.
pub(crate) fn reflect_text3d(world: &mut World) {
    if world.get_resource::<FontNames>().is_none() {
        world.insert_resource(FontNames::default());
    }
    let how = ByFile::<_, TextJson>::new(text_json, text_from_json);
    add_by_file(world, NAME, &how);
}
