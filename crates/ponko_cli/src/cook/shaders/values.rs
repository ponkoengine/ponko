//! The values a shader declares for its materials: names, ranges, defaults
//! and help, written once beside the code that reads them:
//!
//! ```wgsl
//! /// How wide the white line at the shore is.
//! var<private> foam_width: f32 = 0.3; // value 0 to 1
//! /// What the foam looks like.
//! var foam: texture_2d<f32>; // value
//! ```
//!
//! The renderer keeps 16 numbers and two images for a material.
//! [`expanded`] writes the code that reads them into the declared names
//! before a hook runs, without moving a line, so that a shader with values
//! is an ordinary one for everything after it. A number is kept as its
//! difference from the declared default: a material that says nothing (16
//! zeros) has the defaults, whoever made it.
//!
//! This file uses only `std` and the tokens of `shader_rules.rs`: `ponko
//! cook` has a copy (`crates/ponko_cli/src/cook/shaders/values.rs`), which
//! the engine's test `the_cooks_shader_values_are_the_engines` keeps so.

use std::borrow::Cow;
use std::ops::Range;

/// What a value is, by its type in the shader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ValueKind {
    /// `f32`: a slider if it has a range.
    Number,
    /// `i32`.
    Whole,
    /// `bool`.
    Switch,
    /// `vec2f`.
    Two,
    /// `vec3f`.
    Three,
    /// `vec4f`.
    Four,
    /// `vec3f` with `// value color`: chosen as it looks on the screen, and
    /// linear in the shader, like every colour there.
    Color,
    /// `vec4f` with `// value color`: a colour with its opacity.
    ColorAlpha,
}

impl ValueKind {
    /// How many of the 16 numbers it takes.
    #[must_use]
    pub fn size(self) -> usize {
        match self {
            Self::Number | Self::Whole | Self::Switch => 1,
            Self::Two => 2,
            Self::Three | Self::Color => 3,
            Self::Four | Self::ColorAlpha => 4,
        }
    }
}

/// A value that a shader declares.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ShaderValue {
    /// The name in the code and in material files.
    pub name: String,
    /// What it does, from the `///` lines above it.
    pub help: String,
    /// What it is.
    pub kind: ValueKind,
    /// The ends of its slider.
    pub range: Option<(f32, f32)>,
    /// What it is when a material doesn't say, as written.
    pub default: [f32; 4],
    /// Which of the four vectors holds it, and from which number on.
    pub slot: (usize, usize),
    /// Its line in the file, from 1.
    pub line: u32,
}

/// An image that a shader declares.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ShaderImage {
    /// The name in the code and in material files.
    pub name: String,
    /// What it is for, from the `///` lines above it.
    pub help: String,
    /// Its line in the file, from 1.
    pub line: u32,
}

/// What a shader declares for its materials, in the order of the file: what
/// `Graphics::shader_values` gives.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ShaderValues {
    /// The numbers, switches and colours.
    pub values: Vec<ShaderValue>,
    /// The images: the first is the material's first texture.
    pub images: Vec<ShaderImage>,
}

/// Where the renderer keeps the values of a kind of shader.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    /// The four vectors.
    pub numbers: &'static str,
    /// The engine's names of the images.
    pub images: &'static [&'static str],
    /// The functions that the values are read before.
    pub hooks: &'static [&'static str],
    /// The sampler that `sample` reads with.
    pub sampler: &'static str,
}

/// Material shaders.
pub(crate) const MESH: Place = Place {
    numbers: "material.custom",
    images: &["custom_texture0", "custom_texture1"],
    hooks: &["surface", "vertex", "ponko_drawn_position"],
    sampler: "material_sampler",
};
/// Sprite shaders.
pub(crate) const SPRITE: Place = Place {
    numbers: "material.params",
    images: &["material_texture0", "material_texture1"],
    hooks: &["fragment"],
    sampler: "material_sampler",
};

/// Effects over the 3D frame.
pub(crate) const EFFECT: Place = Place {
    numbers: "material.custom",
    images: &["custom_texture0", "custom_texture1"],
    hooks: &["effect"],
    sampler: "material_sampler",
};
/// Effects over the 2D world.
pub(crate) const EFFECT2D: Place = Place {
    numbers: "material.params",
    images: &["material_texture0", "material_texture1"],
    hooks: &["effect"],
    sampler: "material_sampler",
};

/// The function that reads the values, and its call at the start of a hook.
const READ: &str = "ponko_values";
const CALL: &str = " ponko_values();";

type Problem = (Range<usize>, String);

/// The line without its end, and where it starts in `source`.
fn lines(source: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    source.split('\n').map(move |line| {
        let start = at;
        at += line.len() + 1;
        (start, line)
    })
}

/// What follows `// value` in a comment, if that is what it says.
fn mark(comment: &str) -> Option<&str> {
    let rest = comment.trim_start_matches('/').trim_start().strip_prefix("value")?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

impl ShaderValue {
    /// `written`, as the material keeps it: its difference from the default.
    pub(crate) fn kept(&self, written: [f32; 4]) -> [f32; 4] {
        let (to, from) = (self.in_code(written), self.in_code(self.default));
        std::array::from_fn(|i| if i < self.kind.size() { to[i] - from[i] } else { 0.0 })
    }

    /// What `kept` numbers of a material stand for, as written.
    pub(crate) fn written(&self, kept: [f32; 4]) -> [f32; 4] {
        let from = self.in_code(self.default);
        let mut out: [f32; 4] = std::array::from_fn(|i| if i < self.kind.size() { kept[i] + from[i] } else { 0.0 });
        if self.is_color() {
            out[..3].iter_mut().for_each(|c| *c = on_screen(*c));
        }
        out
    }

    fn is_color(&self) -> bool {
        matches!(self.kind, ValueKind::Color | ValueKind::ColorAlpha)
    }

    /// As the shader has it: a colour is linear there.
    fn in_code(&self, mut written: [f32; 4]) -> [f32; 4] {
        if self.is_color() {
            written[..3].iter_mut().for_each(|c| *c = linear(*c));
        }
        written
    }
}

fn linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A linear part of a colour as it is chosen.
pub(crate) fn on_screen(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

impl ShaderValues {
    /// Reads what WGSL `source` declares.
    ///
    /// ```
    /// use ponko::render::ShaderValues;
    /// let source = "/// How wide the foam is.\nvar<private> foam: f32 = 0.3; // value 0 to 1";
    /// let values = ShaderValues::read(source).unwrap();
    /// assert_eq!(values.values[0].help, "How wide the foam is.");
    /// assert_eq!(values.value("foam").unwrap().range, Some((0.0, 1.0)));
    /// ```
    ///
    /// # Errors
    /// The first declaration that can't be read: the bytes it is at, and why.
    pub fn read(source: &str) -> Result<Self, Problem> {
        let mut all = Self::default();
        let mut help = String::new();
        let mut free = [4_usize; 4];
        for (n, (start, line)) in lines(source).enumerate() {
            let text = line.trim_start();
            if let Some(more) = text.strip_prefix("///") {
                if !help.is_empty() {
                    help.push(' ');
                }
                help.push_str(more.trim());
                continue;
            }
            let help = std::mem::take(&mut help);
            let Some((code, comment)) = line.split_once("//") else {
                continue;
            };
            let Some(says) = mark(comment) else { continue };
            let code = code.trim();
            if !code.starts_with("var") {
                continue;
            }
            let here = start + line.len() - text.len()..start + line.trim_end().len();
            let fail = |what: String| (here.clone(), what);
            let line = n as u32 + 1;
            let (name, what) = declared(code).map_err(&fail)?;
            match what {
                Declared::Image => {
                    if all.images.len() == 2 {
                        return Err(fail(format!(
                            "`{name}` is the third image: a material has room for two"
                        )));
                    }
                    all.images.push(ShaderImage { name, help, line });
                }
                Declared::Value(mut kind, default) => {
                    let range = says_more(says, &mut kind).map_err(&fail)?;
                    all.values.push(ShaderValue {
                        name,
                        help,
                        kind,
                        range,
                        default,
                        slot: (0, 0),
                        line,
                    });
                }
            }
        }
        // The large ones first, so that the small ones fill what is left.
        let mut order: Vec<usize> = (0..all.values.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(all.values[i].kind.size()));
        for i in order {
            let size = all.values[i].kind.size();
            let Some(vector) = free.iter().position(|&left| left >= size) else {
                let line = all.values[i].line as usize - 1;
                let (start, text) = lines(source).nth(line).unwrap_or_default();
                let needed: usize = all.values.iter().map(|v| v.kind.size()).sum();
                let name = &all.values[i].name;
                return Err((
                    start..start + text.trim_end().len(),
                    format!(
                        "no room for `{name}`: a material keeps 16 numbers in four groups of four, these values need {needed}"
                    ),
                ));
            };
            all.values[i].slot = (vector, 4 - free[vector]);
            free[vector] -= size;
        }
        Ok(all)
    }

    /// Whether it declares none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty() && self.images.is_empty()
    }

    /// The value called `name`.
    #[must_use]
    pub fn value(&self, name: &str) -> Option<&ShaderValue> {
        self.values.iter().find(|v| v.name == name)
    }
}

enum Declared {
    Image,
    Value(ValueKind, [f32; 4]),
}

/// The name, type and default of `var<private> name: type = default;`.
fn declared(code: &str) -> Result<(String, Declared), String> {
    const HOW: &str = "a value is written like `var<private> width: f32 = 0.3; // value 0 to 1`";
    let code = code.strip_suffix(';').ok_or(HOW)?;
    let (what, default) = match code.split_once('=') {
        Some((what, default)) => (what.trim(), Some(default.trim())),
        None => (code.trim(), None),
    };
    let (head, kind) = what.split_once(':').ok_or(HOW)?;
    let kind: String = kind.split_whitespace().collect();
    let (space, name) = match head.trim().strip_prefix("var<private>") {
        Some(name) => (true, name.trim()),
        None => (false, head.trim().strip_prefix("var").ok_or(HOW)?.trim()),
    };
    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return Err(HOW.into());
    }
    let name = name.to_string();
    if kind == "texture_2d<f32>" {
        return if space || default.is_some() {
            Err(format!(
                "an image is written like `var {name}: texture_2d<f32>; // value`"
            ))
        } else {
            Ok((name, Declared::Image))
        };
    }
    let kind = match kind.as_str() {
        "f32" => ValueKind::Number,
        "i32" => ValueKind::Whole,
        "bool" => ValueKind::Switch,
        "vec2f" | "vec2<f32>" => ValueKind::Two,
        "vec3f" | "vec3<f32>" => ValueKind::Three,
        "vec4f" | "vec4<f32>" => ValueKind::Four,
        other => {
            return Err(format!(
                "`{name}` can't be set in a material: a value is an f32, i32, bool, vec2f, vec3f, vec4f or an image (texture_2d<f32>), not {other}"
            ));
        }
    };
    if !space {
        return Err(format!("write `var<private> {name}` for a value that isn't an image"));
    }
    let default = match default {
        Some(text) => plain(text, kind).ok_or_else(|| {
            format!(
                "what `{name}` starts with has to be written in plain numbers, such as `= {}`",
                example(kind)
            )
        })?,
        None => {
            return Err(format!(
                "`{name}` needs something to start with, such as `= {}`",
                example(kind)
            ));
        }
    };
    Ok((name, Declared::Value(kind, default)))
}

fn example(kind: ValueKind) -> &'static str {
    match kind {
        ValueKind::Number => "0.5",
        ValueKind::Whole => "3",
        ValueKind::Switch => "true",
        ValueKind::Two => "vec2f(1.0, 0.5)",
        ValueKind::Three | ValueKind::Color => "vec3f(1.0, 0.8, 0.2)",
        ValueKind::Four | ValueKind::ColorAlpha => "vec4f(1.0, 0.8, 0.2, 1.0)",
    }
}

/// A number, `true`, or a vector of numbers.
fn plain(text: &str, kind: ValueKind) -> Option<[f32; 4]> {
    let number = |text: &str| -> Option<f32> {
        let text = text.trim();
        let text = text.strip_suffix(['f', 'i']).unwrap_or(text);
        text.parse::<f32>().ok().filter(|n| n.is_finite())
    };
    let mut all = [0.0; 4];
    match kind {
        ValueKind::Switch => all[0] = f32::from(u8::from(text.parse::<bool>().ok()?)),
        ValueKind::Number | ValueKind::Whole => all[0] = number(text)?,
        _ => {
            let (head, rest) = text.split_once('(')?;
            if !head.trim().starts_with("vec") {
                return None;
            }
            let numbers: Vec<f32> = rest.strip_suffix(')')?.split(',').map(number).collect::<Option<_>>()?;
            match numbers.len() {
                1 => all[..kind.size()].fill(numbers[0]),
                n if n == kind.size() => all[..n].copy_from_slice(&numbers),
                _ => return None,
            }
        }
    }
    Some(all)
}

/// `color`, or the ends of the slider: `0 to 1`.
fn says_more(says: &str, kind: &mut ValueKind) -> Result<Option<(f32, f32)>, String> {
    if says.is_empty() {
        return Ok(None);
    }
    if matches!(says, "color" | "colour") {
        *kind = match kind {
            ValueKind::Three => ValueKind::Color,
            ValueKind::Four => ValueKind::ColorAlpha,
            _ => return Err("a color is a vec3f, or a vec4f with its opacity".into()),
        };
        return Ok(None);
    }
    let ends = says.split_once(" to ").and_then(|(from, to)| {
        let (from, to) = (from.trim().parse::<f32>().ok()?, to.trim().parse::<f32>().ok()?);
        (from < to).then_some((from, to))
    });
    match ends {
        Some(ends) => Ok(Some(ends)),
        None => Err(format!(
            "after `value` goes the range of its slider, such as `0 to 1`, or `color`, not {says:?}"
        )),
    }
}

/// The game's code with what reads its declared values, line for line where
/// it was; the code as it is if it declares none.
///
/// # Errors
/// As [`ShaderValues::read`].
pub(crate) fn expanded<'s>(source: &'s str, place: &Place) -> Result<Cow<'s, str>, Problem> {
    let all = ShaderValues::read(source)?;
    let tokens = super::shader_rules::tokens(source);
    let has = |name: &str| tokens.windows(2).any(|t| t[0].0 == "fn" && t[1].0 == name);
    let samples = tokens.windows(2).any(|t| t[0].0 == "sample" && t[1].0 == "(") && !has("sample");
    if all.is_empty() && !samples {
        return Ok(Cow::Borrowed(source));
    }
    let mut out = String::with_capacity(source.len() + 1024);
    // An image's declaration is the engine's: its line stays, empty.
    let gone = |line: usize| all.images.iter().any(|i| i.line as usize == line + 1);
    for (n, line) in source.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
        }
        if !gone(n) {
            out.push_str(line);
        }
    }
    if !all.values.is_empty() {
        for hook in place.hooks {
            if let Some(at) = body_of(&out, hook) {
                out.insert_str(at, CALL);
            }
        }
        out.push_str(&format!("\nfn {READ}() {{"));
        for v in &all.values {
            out.push_str(&read_code(v, place));
        }
        out.push_str(" }");
    }
    if samples {
        out.push_str(&format!(
            "\nfn sample(image: texture_2d<f32>, uv: vec2<f32>) -> vec4<f32> {{ return textureSample(image, {}, uv); }}",
            place.sampler
        ));
    }
    for (image, name) in all.images.iter().zip(place.images) {
        out.push_str(&format!("\n{NAMES}{name} {}", image.name));
    }
    out.push('\n');
    Ok(Cow::Owned(out))
}

/// Says in [`expanded`] code which name of the engine's an image has.
const NAMES: &str = "// ponko-image ";

/// The engine's names of the images that [`expanded`] code declares, and its
/// own for them.
pub(crate) fn image_names(expanded: &str) -> Vec<(String, String)> {
    let said = expanded
        .lines()
        .filter_map(|line| line.strip_prefix(NAMES)?.split_once(' '));
    said.map(|(engine, own)| (engine.to_string(), own.to_string()))
        .collect()
}

/// `code` with the engine's images called what the game's part calls them.
pub(crate) fn renamed(code: String, names: &[(String, String)]) -> String {
    if names.is_empty() {
        return code;
    }
    let mut out = String::with_capacity(code.len());
    let mut last = 0;
    for (token, span) in super::shader_rules::tokens(&code) {
        if let Some((_, own)) = names.iter().find(|(engine, _)| engine == token) {
            out.push_str(&code[last..span.start]);
            out.push_str(own);
            last = span.end;
        }
    }
    out.push_str(&code[last..]);
    out
}

/// A line of a composed shader and a column in it, as the person wrote it.
pub(crate) fn as_written(line: &str, column: u32) -> (String, u32) {
    let Some(at) = line.find(CALL) else {
        return (line.to_string(), column);
    };
    let before = line[..at].chars().count() as u32;
    let column = if column > before {
        column.saturating_sub(CALL.len() as u32).max(before)
    } else {
        column
    };
    (line.replacen(CALL, "", 1), column)
}

/// Where the body of function `name` begins: after its `{`.
fn body_of(source: &str, name: &str) -> Option<usize> {
    let tokens = super::shader_rules::tokens(source);
    let at = tokens.windows(2).position(|t| t[0].0 == "fn" && t[1].0 == name)?;
    tokens[at..].iter().find(|t| t.0 == "{").map(|t| t.1.end)
}

fn read_code(v: &ShaderValue, place: &Place) -> String {
    let (vector, from) = v.slot;
    let size = v.kind.size();
    let kept = format!("{}[{vector}].{}", place.numbers, &"xyzw"[from..from + size]);
    let default = v.in_code(v.default);
    let is = match v.kind {
        ValueKind::Number => format!("{:?} + {kept}", default[0]),
        ValueKind::Whole => format!("i32(round({:?} + {kept}))", default[0]),
        ValueKind::Switch => format!("{:?} + {kept} != 0.0", default[0]),
        _ => {
            let list: Vec<String> = default[..size].iter().map(|n| format!("{n:?}")).collect();
            format!("vec{size}<f32>({}) + {kept}", list.join(", "))
        }
    };
    format!(" {} = {is};", v.name)
}
