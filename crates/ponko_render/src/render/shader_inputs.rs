//! What the values of a shader are set to, and how the numbers of a material
//! hold them.

use glam::{Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};

use super::shader_values::{self, Place, ShaderValue, ShaderValues, ValueKind, expanded};
use super::{ShaderDiagnostic, ShaderKind};
use crate::color::Color;

/// What a value of a shader is set to, in a material file (`MaterialParam`)
/// and in code. A shader reads it as a `vec4f`, with 0 in
/// the numbers it doesn't have.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    /// One number.
    Number(f32),
    /// On or off.
    Switch(bool),
    /// Two numbers.
    Two(Vec2),
    /// Three numbers.
    Three(Vec3),
    /// Four numbers.
    Four(Vec4),
    /// A colour, as `#rrggbb` or `#rrggbbaa`.
    Color(#[serde(with = "hex_color")] Color),
}

impl ParamValue {
    /// As the shader reads it.
    ///
    /// ```
    /// use ponko::assets::ParamValue;
    /// use ponko::prelude::*;
    /// assert_eq!(ParamValue::Number(2.0).vec4(), vec4(2.0, 0.0, 0.0, 0.0));
    /// ```
    #[must_use]
    pub fn vec4(&self) -> Vec4 {
        match self {
            Self::Number(x) => Vec4::new(*x, 0.0, 0.0, 0.0),
            Self::Switch(on) => Vec4::new(f32::from(u8::from(*on)), 0.0, 0.0, 0.0),
            Self::Two(v) => v.extend(0.0).extend(0.0),
            Self::Three(v) => v.extend(0.0),
            Self::Four(v) => *v,
            Self::Color(c) => Vec4::new(c.r, c.g, c.b, c.a),
        }
    }
}

/// `#rrggbb` in a file.
#[doc(hidden)]
pub mod hex_color {
    use serde::{Deserialize, Deserializer, Serializer, de::Error as _};

    use crate::color::Color;

    /// By its name the engine's `reflect::shape::shape_of` knows it.
    #[derive(Deserialize)]
    struct ColorCode(String);

    pub fn serialize<S: Serializer>(c: &Color, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(c)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Color, D::Error> {
        ColorCode::deserialize(d)?.0.parse().map_err(D::Error::custom)
    }
}

impl From<f32> for ParamValue {
    fn from(value: f32) -> Self {
        Self::Number(value)
    }
}

impl From<i32> for ParamValue {
    fn from(value: i32) -> Self {
        Self::Number(value as f32)
    }
}

impl From<bool> for ParamValue {
    fn from(value: bool) -> Self {
        Self::Switch(value)
    }
}

impl From<Vec2> for ParamValue {
    fn from(value: Vec2) -> Self {
        Self::Two(value)
    }
}

impl From<Vec3> for ParamValue {
    fn from(value: Vec3) -> Self {
        Self::Three(value)
    }
}

impl From<Vec4> for ParamValue {
    fn from(value: Vec4) -> Self {
        Self::Four(value)
    }
}

impl From<Color> for ParamValue {
    fn from(value: Color) -> Self {
        Self::Color(value)
    }
}

/// What a value of a kind has to be, for messages.
fn wanted(kind: ValueKind) -> &'static str {
    match kind {
        ValueKind::Number => "a number",
        ValueKind::Whole => "a whole number",
        ValueKind::Switch => "true or false",
        ValueKind::Two => "two numbers",
        ValueKind::Three => "three numbers",
        ValueKind::Four => "four numbers",
        ValueKind::Color | ValueKind::ColorAlpha => "a color",
    }
}

impl ShaderValue {
    /// `value` in numbers as written, if it is of this kind.
    fn numbers(&self, value: &ParamValue) -> Option<[f32; 4]> {
        use ValueKind as K;
        let fits = match value {
            ParamValue::Number(_) => matches!(self.kind, K::Number | K::Whole),
            ParamValue::Switch(_) => self.kind == K::Switch,
            ParamValue::Two(_) => self.kind == K::Two,
            ParamValue::Three(_) => matches!(self.kind, K::Three | K::Color),
            ParamValue::Four(_) => matches!(self.kind, K::Four | K::ColorAlpha),
            ParamValue::Color(_) => self.kind.size() >= 3,
        };
        fits.then(|| value.vec4().to_array())
    }

    /// What it is when a material doesn't say.
    ///
    /// ```
    /// use ponko::{assets::ParamValue, render::ShaderValues};
    /// let values = ShaderValues::read("var<private> width: f32 = 0.3; // value").unwrap();
    /// assert_eq!(values.values[0].default_value(), ParamValue::Number(0.3));
    /// ```
    #[must_use]
    pub fn default_value(&self) -> ParamValue {
        self.value_of(self.default)
    }

    #[doc(hidden)]
    #[must_use]
    pub fn value_of(&self, written: [f32; 4]) -> ParamValue {
        let [x, y, z, w] = written;
        match self.kind {
            ValueKind::Number | ValueKind::Whole => ParamValue::Number(x),
            ValueKind::Switch => ParamValue::Switch(x != 0.0),
            ValueKind::Two => ParamValue::Two(Vec2::new(x, y)),
            ValueKind::Three => ParamValue::Three(Vec3::new(x, y, z)),
            ValueKind::Four => ParamValue::Four(Vec4::new(x, y, z, w)),
            ValueKind::Color => ParamValue::Color(Color::rgb(x, y, z)),
            ValueKind::ColorAlpha => ParamValue::Color(Color::rgba(x, y, z, w)),
        }
    }

    fn put(&self, numbers: &mut [Vec4; 4], written: [f32; 4]) {
        let (vector, from) = self.slot;
        let kept = self.kept(written);
        numbers[vector].as_mut()[from..from + self.kind.size()].copy_from_slice(&kept[..self.kind.size()]);
    }

    #[doc(hidden)]
    #[must_use]
    pub fn get(&self, numbers: &[Vec4; 4]) -> [f32; 4] {
        let (vector, from) = self.slot;
        let mut kept = [0.0; 4];
        kept[..self.kind.size()].copy_from_slice(&numbers[vector].as_ref()[from..from + self.kind.size()]);
        kept
    }
}

impl ShaderValues {
    /// Of a shader that declares nothing.
    pub const NONE: Self = Self {
        values: Vec::new(),
        images: Vec::new(),
    };

    /// Puts `value` into a material's `numbers` as the value called `name`.
    ///
    /// # Errors
    /// Says what is wrong with it: no such value, or one of another kind.
    #[doc(hidden)]
    pub fn put(&self, numbers: &mut [Vec4; 4], name: &str, value: &ParamValue) -> Result<(), String> {
        let Some(declared) = self.value(name) else {
            let known: Vec<&str> = self.values.iter().map(|v| v.name.as_str()).collect();
            return Err(unknown("value", name, &known));
        };
        let written = declared
            .numbers(value)
            .ok_or_else(|| format!("`{name}` is {}", wanted(declared.kind)))?;
        declared.put(numbers, written);
        Ok(())
    }

    /// The numbers a material or a 2D effect (`d2::ScreenEffect::params`)
    /// has when its values are `set`, and the others are as the shader says.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    /// let tint = ctx.gfx.create_effect2d("tint", "
    /// var<private> strength: f32 = 0.5; // value 0 to 1
    /// fn effect(p: Pixel) -> vec4<f32> { return p.color * strength; }");
    /// let mut screen = d2::ScreenEffect::new(tint);
    /// screen.params = ctx.gfx.shader_values(tint).numbers(&[("strength", 0.8.into())]);
    /// ctx.gfx.post2d.effects.push(screen);
    /// # });
    /// ```
    ///
    /// # Panics
    /// If the shader has no value of a name, or it is of another kind.
    #[track_caller]
    #[must_use]
    pub fn numbers(&self, set: &[(&str, ParamValue)]) -> [Vec4; 4] {
        let mut numbers = [Vec4::ZERO; 4];
        for (name, value) in set {
            if let Err(e) = self.put(&mut numbers, name, value) {
                panic!("ponko: a shader's values: {e}");
            }
        }
        numbers
    }

    /// `numbers` that were for `old` values, for these: by name. What was as
    /// the old shader has it is as this one has it.
    #[doc(hidden)]
    #[must_use]
    pub fn taken_over(&self, old: &Self, numbers: &[Vec4; 4]) -> [Vec4; 4] {
        let mut out = [Vec4::ZERO; 4];
        for v in &self.values {
            let Some(was) = old.value(&v.name).filter(|was| was.kind == v.kind) else {
                continue;
            };
            let kept = was.get(numbers);
            if kept != [0.0; 4] {
                v.put(&mut out, was.written(kept));
            }
        }
        out
    }
}

/// Says that there is no `what` called `name`, and which was probably meant.
pub fn unknown(what: &str, name: &str, known: &[&str]) -> String {
    let near = crate::suggest::suggestions(name, known);
    match near.first() {
        Some(near) => format!("the shader has no {what} `{name}`; did you mean `{near}`?"),
        None if known.is_empty() => format!("the shader has no {what} `{name}`: it declares none"),
        None => format!("the shader has no {what} `{name}`, only {}", known.join(", ")),
    }
}

/// A shader's code as the renderer takes it, and what it declares.
pub struct ReadShader<'s> {
    pub source: std::borrow::Cow<'s, str>,
    pub values: ShaderValues,
}

/// Where the renderer keeps the values of shaders of `kind`.
fn place(kind: ShaderKind) -> Option<&'static Place> {
    Some(match kind {
        ShaderKind::Material => &shader_values::MESH,
        ShaderKind::Sprite => &shader_values::SPRITE,
        ShaderKind::Effect => &shader_values::EFFECT,
        ShaderKind::Effect2D => &shader_values::EFFECT2D,
        _ => return None,
    })
}

/// Reads what shader `source` declares.
///
/// # Errors
/// A declaration that can't be read, at its line.
pub fn read_shader<'s>(name: &str, kind: ShaderKind, source: &'s str) -> Result<ReadShader<'s>, Box<ShaderDiagnostic>> {
    let Some(place) = place(kind) else {
        return Ok(ReadShader {
            source: source.into(),
            values: ShaderValues::default(),
        });
    };
    let read = ShaderValues::read(source).and_then(|values| Ok((expanded(source, place)?, values)));
    let (range, message) = match read {
        Ok((source, values)) => return Ok(ReadShader { source, values }),
        Err(problem) => problem,
    };
    let start = source[..range.start].rfind('\n').map_or(0, |n| n + 1);
    Err(Box::new(ShaderDiagnostic {
        shader: name.to_string(),
        kind,
        variant: String::new(),
        line: Some(source[..start].matches('\n').count() as u32 + 1),
        column: Some(source[start..range.start].chars().count() as u32 + 1),
        in_engine_code: false,
        message,
        label: String::new(),
        notes: Vec::new(),
        source_line: source[start..].lines().next().map(|line| line.trim_end().to_string()),
    }))
}
