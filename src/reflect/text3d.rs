//! Reflects a text in the 3D world, [`Text3D`], as `"Text3D"`: its font by
//! the file it is from, and how it looks.

use ponko_ecs::World;
use ponko_macros::Describe;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::texts::{AlignJson, font_name, font_named};
use super::{ByFile, add_by_file};
use crate::color::Color;
use crate::d3::Text as Text3D;
use ponko_base::floats::{self, from_json};

/// The reflected name.
pub(crate) const NAME: &str = "Text3D";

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
    let font = font_name(world, text.font).ok()?;
    let json = TextJson {
        text: text.text.clone(),
        font,
        size: text.size,
        color: text.color,
        outline: text.outline,
        outline_width: text.outline_width,
        softness: text.softness,
        align: text.align.into(),
        billboard: text.billboard,
    };
    Some(floats::to_json(&json))
}

fn text_from_json(world: &World, value: Value) -> Result<Text3D, String> {
    let json: TextJson = from_json(value)?;
    Ok(Text3D {
        font: font_named(world, json.font.as_deref())?,
        text: json.text,
        size: json.size,
        color: json.color,
        outline: json.outline,
        outline_width: json.outline_width,
        softness: json.softness,
        align: json.align.into(),
        billboard: json.billboard,
    })
}

/// Reflects [`Text3D`] as `"Text3D"`.
pub(crate) fn reflect_text3d(world: &mut World) {
    let how = ByFile::<_, TextJson>::new(text_json, text_from_json);
    add_by_file(world, NAME, &how);
}
