//! The words of a shader: what the engine gives it, what the language has,
//! and what the file has itself. For completing them, and for saying what
//! the one at the cursor is.

use ponko::render::{ShaderKind, ShaderValues};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub name: String,
    /// Its type, or how it is called.
    pub sign: String,
    pub about: String,
}

type Known = (&'static str, &'static str, &'static str);

/// What comes in with a pixel of a model.
const SURFACE: &[Known] = &[
    ("albedo", "vec3f", "the color of the surface; change it"),
    ("alpha", "f32", "how solid it is, 0 to 1, in see-through materials"),
    ("normal", "vec3f", "where the surface looks to, in the world"),
    ("roughness", "f32", "0 like a mirror, 1 like chalk"),
    ("metallic", "f32", "1 for metal, 0 for anything else"),
    ("occlusion", "f32", "how much light of the surroundings gets here"),
    ("emissive", "vec3f", "light it gives off itself; above 1 it glows"),
    ("unlit", "bool", "true: no light falls on it, it is as bright as it is"),
    ("world", "vec3f", "where this point is in the world, in metres"),
    ("uv", "vec2f", "where this point is on the image, 0 to 1"),
    ("color", "vec4f", "the tint of the model"),
    ("view", "vec3f", "the way from here to the camera"),
    (
        "screen",
        "vec2f",
        "where this pixel is in the picture, from the top left",
    ),
    ("uv1", "vec2f", "the second image coordinates of the model"),
    ("origin", "vec3f", "where the middle of the model is in the world"),
];

const VERTEX: &[Known] = &[
    (
        "position",
        "vec3f",
        "where this corner of the model is in the world; move it",
    ),
    ("normal", "vec3f", "where the surface looks to at this corner"),
    ("uv", "vec2f", "where this corner is on the image, 0 to 1"),
    ("color", "vec4f", "the tint of the model at this corner"),
    ("uv1", "vec2f", "the second image coordinates"),
    ("origin", "vec3f", "where the middle of the model is in the world"),
    ("instance_index", "u32", "which of the models drawn at once this is"),
];

const SPRITE: &[Known] = &[
    ("color", "vec4f", "what would be drawn: the image with the tint"),
    ("texture", "vec4f", "the image at this pixel, without the tint"),
    ("tint", "vec4f", "the tint of the sprite"),
    ("uv", "vec2f", "where this pixel is on the whole image"),
    (
        "local",
        "vec2f",
        "where this pixel is on the sprite, 0 to 1 from the top left",
    ),
    ("world", "vec2f", "where this pixel is in the world"),
];

const EFFECT: &[Known] = &[
    ("color", "vec3f", "the light here so far; above 1 it glows"),
    ("world", "vec3f", "where the nearest solid thing is here, in the world"),
    ("distance", "f32", "how far that is from the camera, in metres"),
    ("sky", "bool", "true where there is nothing but sky"),
    ("screen", "vec2f", "this pixel, from the top left"),
    ("uv", "vec2f", "where this is in the picture, 0 to 1 from the top left"),
];

const EFFECT2D: &[Known] = &[
    ("color", "vec4f", "the picture here so far; above 1 it glows"),
    ("uv", "vec2f", "where this is in the picture, 0 to 1 from the top left"),
    ("screen", "vec2f", "this pixel, from the top left"),
    ("size", "vec2f", "how large the picture is, in pixels"),
    ("world", "vec2f", "where this is in the world"),
    ("time", "f32", "seconds since the game began"),
];

const FRAME: &[Known] = &[
    (
        "time",
        "vec4f",
        "x: seconds since the game began, y: since the last picture",
    ),
    ("sun_dir", "vec4f", "xyz: the way towards the sun"),
    ("sun_color", "vec4f", "rgb: the light of the sun"),
    ("camera", "vec4f", "xyz: where the camera is"),
    ("screen", "vec4f", "xy: how large the picture is, in pixels"),
    ("sky", "vec4f", "rgb: the light from above"),
    ("ground", "vec4f", "rgb: the light from below"),
];

/// What the engine has for shaders in the 3D world.
const WORLD: &[Known] = &[
    ("frame", "the picture", "time, sun, camera and size of this picture"),
    (
        "noise2",
        "(vec2f) -> f32",
        "soft clouds, 0 to 1; larger numbers in it make them smaller",
    ),
    ("fbm2", "(vec2f) -> f32", "clouds with fine detail, 0 to 1"),
    ("hash2", "(vec2f) -> f32", "a number by chance for each point, 0 to 1"),
    ("fog", "(color, world) -> vec3f", "the color as it is behind the fog"),
    ("sunlight", "(world, normal) -> f32", "1 in the sun, 0 in the shadow"),
    (
        "sky_radiance",
        "(vec3f) -> vec3f",
        "the light of the sky from a direction",
    ),
    (
        "toward_viewer",
        "(vec3f) -> vec3f",
        "the way from a point to whoever looks",
    ),
    (
        "ponko_weather",
        "() -> vec4f",
        "x: rain or snow falling, y: how wet, z: how much snow lies",
    ),
    (
        "drawing_shadows",
        "() -> bool",
        "true while the shadow is drawn, not the picture",
    ),
];

const BEHIND: &[Known] = &[
    (
        "scene_color",
        "(vec2f) -> vec3f",
        "what is behind a see-through surface, at a pixel",
    ),
    (
        "scene_position",
        "(vec2f) -> vec3f",
        "where the solid thing behind is, in the world",
    ),
    (
        "scene_distance",
        "(vec2f) -> f32",
        "how far the solid thing behind is from the camera",
    ),
];

const OF_SPRITES: &[Known] = &[
    (
        "sprite_sample",
        "(vec2f) -> vec4f",
        "the sprite's image at another place",
    ),
    (
        "sprite_texel",
        "() -> vec2f",
        "how large one pixel of the image is, for looking beside",
    ),
];

const OF_EFFECT2D: &[Known] = &[
    (
        "screen_color",
        "(vec2f) -> vec4f",
        "the picture so far at another place, 0 to 1",
    ),
    (
        "uv_to_world",
        "(vec2f) -> vec2f",
        "where in the world a place of the picture is",
    ),
    (
        "world_to_uv",
        "(vec2f) -> vec2f",
        "where in the picture a place of the world is",
    ),
];

/// What the language has, as far as it is used in shaders like these.
const LANGUAGE: &[Known] = &[
    ("mix", "(a, b, how much)", "from a to b: 0 is a, 1 is b"),
    ("smoothstep", "(from, to, x)", "0 below from, 1 above to, soft between"),
    ("step", "(edge, x)", "0 below the edge, 1 above it"),
    ("clamp", "(x, least, most)", "keeps x between two numbers"),
    ("saturate", "(x)", "keeps x between 0 and 1"),
    ("fract", "(x)", "what is behind the point: repeats 0 to 1"),
    ("floor", "(x)", "the whole number below"),
    ("ceil", "(x)", "the whole number above"),
    ("round", "(x)", "the nearest whole number"),
    ("abs", "(x)", "without its minus"),
    ("sign", "(x)", "-1, 0 or 1"),
    ("min", "(a, b)", "the smaller of two"),
    ("max", "(a, b)", "the larger of two"),
    ("sin", "(x)", "a wave between -1 and 1"),
    ("cos", "(x)", "a wave between -1 and 1, a quarter ahead of sin"),
    ("tan", "(x)", "the tangent"),
    ("atan2", "(y, x)", "the angle of a direction"),
    ("pow", "(x, how often)", "x times itself: makes a soft edge harder"),
    ("exp", "(x)", "grows ever faster; exp(-x) fades out"),
    ("sqrt", "(x)", "the square root"),
    ("length", "(v)", "how long a vector is: the distance from the middle"),
    ("distance", "(a, b)", "how far two points are apart"),
    ("normalize", "(v)", "the same direction, one long"),
    (
        "dot",
        "(a, b)",
        "1 if two directions are the same, 0 across, -1 against",
    ),
    ("cross", "(a, b)", "the direction across two others"),
    ("reflect", "(v, normal)", "a direction thrown back by a surface"),
    ("select", "(no, yes, when)", "one of two, by a condition"),
    ("dpdx", "(x)", "how much x changes to the next pixel at the right"),
    ("dpdy", "(x)", "how much x changes to the next pixel below"),
    (
        "fwidth",
        "(x)",
        "how much x changes from pixel to pixel, for clean edges",
    ),
    (
        "sample",
        "(image, uv) -> vec4f",
        "an image that the shader declares, at a place",
    ),
    ("vec2f", "(x, y)", "two numbers"),
    ("vec3f", "(x, y, z)", "three numbers, such as a color"),
    (
        "vec4f",
        "(x, y, z, w)",
        "four numbers, such as a color with its opacity",
    ),
    ("return", "", "gives back what the function worked out"),
    ("discard", "", "draws nothing here"),
    ("let", "", "a name for something that stays as it is"),
    ("var", "", "a name for something that changes"),
];

impl From<&Known> for Word {
    fn from((name, sign, about): &Known) -> Self {
        Self {
            name: (*name).into(),
            sign: (*sign).into(),
            about: (*about).into(),
        }
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The bytes of the word around byte `at`.
pub fn word_at(source: &str, at: usize) -> std::ops::Range<usize> {
    let at = at.min(source.len());
    let start = source[..at]
        .rfind(|c| !is_word(c))
        .map_or(0, |i| i + source[i..].chars().next().map_or(1, char::len_utf8));
    let end = source[at..].find(|c| !is_word(c)).map_or(source.len(), |i| at + i);
    start..end
}

/// What the variable `name` has inside, by where it was declared.
fn members(source: &str, name: &str, kind: ShaderKind) -> Option<&'static [Known]> {
    if name == "frame" {
        return matches!(kind, ShaderKind::Material | ShaderKind::Effect | ShaderKind::Sky).then_some(FRAME);
    }
    let mut name = name.to_string();
    for _ in 0..4 {
        let mut next = None;
        for line in source.lines() {
            let line = line.split("//").next().unwrap_or("");
            for (at, _) in line.match_indices(name.as_str()) {
                let whole = word_at(line, at) == (at..at + name.len());
                let rest = line[at + name.len()..].trim_start();
                let before = line[..at].trim_end();
                if !whole {
                    continue;
                }
                if let Some(of) = rest.strip_prefix(':') {
                    let of = of.trim_start();
                    let of = &of[..of.find(|c| !is_word(c)).unwrap_or(of.len())];
                    let known = match of {
                        "Surface" => SURFACE,
                        "Vertex" => VERTEX,
                        "SpritePixel" => SPRITE,
                        "Pixel" if kind == ShaderKind::Effect2D => EFFECT2D,
                        "Pixel" => EFFECT,
                        _ => continue,
                    };
                    return Some(known);
                }
                let is_new = before.ends_with("var") || before.ends_with("let");
                if let Some(from) = rest.strip_prefix('=').filter(|_| is_new) {
                    next = from
                        .trim()
                        .strip_suffix(';')
                        .map(str::trim)
                        .filter(|f| f.chars().all(is_word))
                        .map(str::to_string);
                }
            }
        }
        name = next?;
    }
    None
}

/// The words of the file itself: its values, functions and variables.
fn own(source: &str, values: &ShaderValues) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let mut add = |name: &str, sign: &str, about: &str| {
        if !name.is_empty() && out.iter().all(|w| w.name != name) {
            out.push(Word {
                name: name.into(),
                sign: sign.into(),
                about: about.into(),
            });
        }
    };
    for value in &values.values {
        add(&value.name, "a value of the material", &value.help);
    }
    for image in &values.images {
        add(&image.name, "an image of the material", &image.help);
    }
    let mut comment = String::new();
    for line in source.lines() {
        let line = line.trim();
        if let Some(text) = line.strip_prefix("//") {
            comment = text.trim_start_matches('/').trim().to_string();
            continue;
        }
        if let Some(rest) = line.strip_prefix("fn ") {
            let name = &rest[..rest.find(|c| !is_word(c)).unwrap_or(rest.len())];
            let sign = rest[name.len()..].split('{').next().unwrap_or("").trim();
            if !matches!(name, "surface" | "vertex" | "fragment" | "effect") {
                add(name, sign, &comment);
            }
        } else {
            for start in ["let ", "var ", "const "] {
                if let Some(rest) = line.strip_prefix(start) {
                    let name = &rest[..rest.find(|c| !is_word(c)).unwrap_or(rest.len())];
                    add(name, LOCAL, "");
                }
            }
        }
        comment.clear();
    }
    out
}

/// Everything of the engine for a kind of shader.
fn engine(kind: ShaderKind) -> Vec<&'static [Known]> {
    match kind {
        ShaderKind::Material | ShaderKind::Effect => vec![WORLD, BEHIND],
        ShaderKind::Sprite => vec![OF_SPRITES],
        ShaderKind::Effect2D => vec![OF_EFFECT2D],
        _ => vec![WORLD],
    }
}

/// The sign of a variable in a function.
const LOCAL: &str = "in this file";

/// What could be meant at byte `at`: the bytes of what is there already,
/// and the words, best first.
pub fn fitting(
    source: &str,
    at: usize,
    kind: ShaderKind,
    values: &ShaderValues,
) -> (std::ops::Range<usize>, Vec<Word>) {
    let typed = word_at(source, at).start..at;
    let line = source[..typed.start].rfind('\n').map_or(0, |i| i + 1);
    if source[line..typed.start].contains("//") {
        return (typed, Vec::new());
    }
    let start = &source[typed.clone()];
    if let Some(before) = source[..typed.start].strip_suffix('.') {
        let of = &before[word_at(before, before.len())];
        let all = members(source, of, kind).unwrap_or(&[]);
        let fit = all.iter().filter(|(name, ..)| name.starts_with(start)).map(Word::from);
        return (typed.clone(), fit.collect());
    }
    if start.is_empty() || start.starts_with(|c: char| c.is_ascii_digit()) {
        return (typed, Vec::new());
    }
    let mut all = own(source, values);
    // The word that is being typed isn't one yet.
    let once = |name: &str| source.split(|c| !is_word(c)).filter(|w| *w == name).count() < 2;
    all.retain(|word| word.name != start || !once(&word.name));
    all.extend(engine(kind).into_iter().chain([LANGUAGE]).flatten().map(Word::from));
    let low = start.to_lowercase();
    let mut fit: Vec<(u8, Word)> = all
        .into_iter()
        .filter_map(|word| {
            let name = word.name.to_lowercase();
            let rank = if name.starts_with(&low) {
                0
            } else if name.split('_').any(|part| part.starts_with(&low)) {
                1
            } else {
                return None;
            };
            Some((rank, word))
        })
        .collect();
    fit.sort_by_key(|(rank, _)| *rank);
    (typed, fit.into_iter().map(|(_, word)| word).collect())
}

/// What the compiler says about a name that isn't there, in words, with the
/// one that was meant if there is one like it.
pub fn no_such_name(source: &str, message: &str, kind: ShaderKind) -> Option<String> {
    let name = |rest: &str| Some(rest.strip_prefix('`')?.strip_suffix('`')?.to_string());
    let values = ShaderValues::read(source).unwrap_or_default();
    let inside: [&[Known]; 6] = [SURFACE, VERTEX, SPRITE, EFFECT, EFFECT2D, FRAME];
    let (name, all): (_, Vec<Word>) = if let Some(rest) = message.strip_prefix("invalid field accessor ") {
        (name(rest)?, inside.into_iter().flatten().map(Word::from).collect())
    } else {
        let name = name(message.strip_prefix("no definition in scope for identifier: ")?)?;
        let known = engine(kind).into_iter().chain([LANGUAGE]).flatten().map(Word::from);
        (name, own(source, &values).into_iter().chain(known).collect())
    };
    let all: Vec<&str> = all
        .iter()
        .map(|word| word.name.as_str())
        .filter(|word| *word != name)
        .collect();
    let text = format!("there is no `{name}` here");
    Some(match ponko::suggestions(&name, &all).first() {
        Some(meant) => format!("{text}. Did you mean `{meant}`?"),
        None => text,
    })
}

/// What the word at byte `at` is, if that is known.
pub fn at(source: &str, at: usize, kind: ShaderKind, values: &ShaderValues) -> Option<Word> {
    let range = word_at(source, at);
    let name = &source[range.clone()];
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let line = source[..range.start].rfind('\n').map_or(0, |i| i + 1);
    if source[line..range.start].contains("//") {
        return None;
    }
    if let Some(before) = source[..range.start].strip_suffix('.') {
        let of = &before[word_at(before, before.len())];
        let known = members(source, of, kind)?.iter().find(|(known, ..)| *known == name)?;
        let mut word = Word::from(known);
        word.name = format!("{of}.{name}");
        return Some(word);
    }
    if let Some(own) = own(source, values).into_iter().find(|word| word.name == name) {
        // Of a variable in a function there is nothing to say.
        return (own.sign != LOCAL).then_some(own);
    }
    let mut all = engine(kind).into_iter().chain([LANGUAGE]).flatten();
    all.find(|(known, ..)| *known == name).map(Word::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = "/// How wide.\nvar<private> width: f32 = 0.3; // value 0 to 1\nfn surface(value: Surface) -> Surface {\n    var s = value;\n    s.al\n    wi\n    return s;\n}\n";

    fn names(after: &str) -> Vec<String> {
        let values = ShaderValues::read(CODE).unwrap();
        let at = CODE.find(after).unwrap() + after.len();
        let (_, words) = fitting(CODE, at, ShaderKind::Material, &values);
        words.into_iter().map(|w| w.name).collect()
    }

    #[test]
    fn what_a_surface_has_is_offered_after_its_point() {
        assert_eq!(names("s.al"), ["albedo", "alpha"]);
        assert_eq!(names("    wi"), ["width"]);
        assert!(names("// value").is_empty());
    }

    #[test]
    fn a_typo_is_told_with_what_was_meant() {
        let say = |message: &str| no_such_name(CODE, message, ShaderKind::Material);
        let text = say("no definition in scope for identifier: `widht`");
        assert_eq!(text.as_deref(), Some("there is no `widht` here. Did you mean `width`?"));
        let text = say("invalid field accessor `emisive`");
        assert_eq!(
            text.as_deref(),
            Some("there is no `emisive` here. Did you mean `emissive`?")
        );
        assert_eq!(say("expected `;`, found `}`"), None);
    }

    #[test]
    fn a_word_says_what_it_is() {
        let values = ShaderValues::read(CODE).unwrap();
        let at_word = |text: &str| at(CODE, CODE.find(text).unwrap() + 1, ShaderKind::Material, &values);
        assert_eq!(at_word("width").unwrap().about, "How wide.");
        assert!(at_word("s.al").is_none());
    }
}
