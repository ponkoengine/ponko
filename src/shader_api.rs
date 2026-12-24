//! The values a shader declares, by their names in the code: what a game
//! sets them with, and how the engine keeps them.

use std::collections::HashMap;

use glam::{Vec2, Vec3, Vec4};

use crate::color::Color;
use crate::gfx::Graphics;
use crate::material_file::ParamValue;
use crate::render::{ShaderDiagnostic, ShaderKind, ShaderValue, ShaderValues, ValueKind, ValuePlace};
use crate::sprite_material::{SpriteMaterial, SpriteShader};
use crate::texture::Texture;

/// Which shader: its kind and number.
#[doc(hidden)]
pub type ShaderKey = (ShaderKind, u32);

/// What a material keeps for its shader.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Inputs {
    pub numbers: [Vec4; 4],
    pub images: [Option<Texture>; 2],
}

/// A shader whose code can declare values: a material or sprite shader, or a
/// screen effect.
pub trait DeclaresValues: Copy {
    #[doc(hidden)]
    fn key(self) -> ShaderKey;
}

/// A material whose shader can declare values.
pub trait HasShaderValues: Copy {
    /// What it is made with now, if it is live and has a shader.
    #[doc(hidden)]
    fn inputs(self, gfx: &Graphics) -> Option<(ShaderKey, Inputs)>;
    #[doc(hidden)]
    fn set_inputs(self, gfx: &mut Graphics, inputs: Inputs);
}

impl DeclaresValues for SpriteShader {
    fn key(self) -> ShaderKey {
        (ShaderKind::Sprite, self.id)
    }
}

impl DeclaresValues for crate::post2d::Effect2D {
    fn key(self) -> ShaderKey {
        (ShaderKind::Effect2D, self.id)
    }
}

impl HasShaderValues for SpriteMaterial {
    fn inputs(self, gfx: &Graphics) -> Option<(ShaderKey, Inputs)> {
        let desc = gfx.sprite_material_desc(self)?;
        let inputs = Inputs {
            numbers: desc.params,
            images: desc.textures,
        };
        Some((desc.shader?.key(), inputs))
    }

    fn set_inputs(self, gfx: &mut Graphics, inputs: Inputs) {
        if let Some(mut desc) = gfx.sprite_material_desc(self) {
            desc.params = inputs.numbers;
            desc.textures = inputs.images;
            gfx.update_sprite_material(self, desc);
        }
    }
}

#[cfg(feature = "3d")]
impl DeclaresValues for crate::three::Shader {
    fn key(self) -> ShaderKey {
        (ShaderKind::Material, self.id)
    }
}

#[cfg(feature = "3d")]
impl DeclaresValues for crate::three::Effect {
    fn key(self) -> ShaderKey {
        (ShaderKind::Effect, self.id)
    }
}

#[cfg(feature = "3d")]
impl HasShaderValues for crate::three::Material {
    fn inputs(self, gfx: &Graphics) -> Option<(ShaderKey, Inputs)> {
        let desc = gfx.material_desc(self)?;
        let inputs = Inputs {
            numbers: desc.custom,
            images: desc.custom_textures,
        };
        Some((desc.shader?.key(), inputs))
    }

    fn set_inputs(self, gfx: &mut Graphics, inputs: Inputs) {
        if let Some(mut desc) = gfx.material_desc(self) {
            desc.custom = inputs.numbers;
            desc.custom_textures = inputs.images;
            gfx.update_material(self, desc);
        }
    }
}

/// The material that a [`d3::ModelMaterial`](crate::d3::ModelMaterial) names,
/// for all that have it.
#[cfg(feature = "3d")]
impl HasShaderValues for crate::three::ModelMaterial {
    fn inputs(self, gfx: &Graphics) -> Option<(ShaderKey, Inputs)> {
        self.0.inputs(gfx)
    }

    fn set_inputs(self, gfx: &mut Graphics, inputs: Inputs) {
        self.0.set_inputs(gfx, inputs);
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

    fn value_of(&self, written: [f32; 4]) -> ParamValue {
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

    fn get(&self, numbers: &[Vec4; 4]) -> [f32; 4] {
        let (vector, from) = self.slot;
        let mut kept = [0.0; 4];
        kept[..self.kind.size()].copy_from_slice(&numbers[vector].as_ref()[from..from + self.kind.size()]);
        kept
    }
}

impl ShaderValues {
    /// Puts `value` into a material's `numbers` as the value called `name`.
    ///
    /// # Errors
    /// Says what is wrong with it: no such value, or one of another kind.
    pub(crate) fn put(&self, numbers: &mut [Vec4; 4], name: &str, value: &ParamValue) -> Result<(), String> {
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

    /// The numbers a material or a [2D effect](crate::d2::ScreenEffect::params)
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
    fn taken_over(&self, old: &Self, numbers: &[Vec4; 4]) -> [Vec4; 4] {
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
pub(crate) fn unknown(what: &str, name: &str, known: &[&str]) -> String {
    let near = crate::suggest::suggestions(name, known);
    match near.first() {
        Some(near) => format!("the shader has no {what} `{name}`; did you mean `{near}`?"),
        None if known.is_empty() => format!("the shader has no {what} `{name}`: it declares none"),
        None => format!("the shader has no {what} `{name}`, only {}", known.join(", ")),
    }
}

/// What the game's shaders declare (`ctx.gfx.declared`).
#[derive(Default)]
pub(crate) struct Declared {
    of: HashMap<ShaderKey, ShaderValues>,
    /// Names that were told about.
    told: Vec<String>,
    /// Loops of all shaders end (for an editor, where one that doesn't would
    /// take the unsaved work with it).
    guard: bool,
}

/// A shader's code as the renderer takes it, and what it declares.
pub(crate) struct ReadShader<'s> {
    pub source: std::borrow::Cow<'s, str>,
    pub values: ShaderValues,
}

/// Where the renderer keeps the values of shaders of `kind`.
fn place(kind: ShaderKind) -> Option<&'static ValuePlace> {
    use crate::render::shader_values as at;
    Some(match kind {
        ShaderKind::Material => &at::MESH,
        ShaderKind::Sprite => &at::SPRITE,
        ShaderKind::Effect => &at::EFFECT,
        ShaderKind::Effect2D => &at::EFFECT2D,
        _ => return None,
    })
}

/// Reads what shader `source` declares.
///
/// # Errors
/// A declaration that can't be read, at its line.
pub(crate) fn read_shader<'s>(
    name: &str,
    kind: ShaderKind,
    source: &'s str,
) -> Result<ReadShader<'s>, Box<ShaderDiagnostic>> {
    let Some(place) = place(kind) else {
        return Ok(ReadShader {
            source: source.into(),
            values: ShaderValues::default(),
        });
    };
    let read = ShaderValues::read(source)
        .and_then(|values| Ok((crate::render::shader_values::expanded(source, place)?, values)));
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

/// # Values of shaders
///
/// A shader says which values its materials have, beside the code that uses
/// them:
///
/// ```wgsl
/// /// How wide the white line at the shore is.
/// var<private> foam_width: f32 = 0.3; // value 0 to 1
/// // The colour of deep water.
/// var<private> deep: vec3f = vec3f(0.02, 0.2, 0.35); // value color
/// /// Ripples, light and dark.
/// var ripples: texture_2d<f32>; // value
/// ```
///
/// They are `f32`, `i32`, `bool`, `vec2f`, `vec3f` or `vec4f`: up to 16
/// numbers together, and two images, which `sample(ripples, uv)` reads. The
/// editor shows them as sliders, switches and colours, material files set
/// them by name (`params`), and code as below.
impl Graphics {
    /// What `shader` declares: names, ranges, defaults and help. Empty for
    /// one that declares nothing, or was freed.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    /// let flash = ctx.gfx.create_sprite_shader("flash", "
    /// var<private> amount: f32 = 0.0; // value 0 to 1
    /// fn fragment(p: SpritePixel) -> vec4<f32> { return mix(p.color, vec4<f32>(1.0), amount); }");
    /// assert_eq!(ctx.gfx.shader_values(flash).values[0].name, "amount");
    /// # });
    /// ```
    #[must_use]
    pub fn shader_values(&self, shader: impl DeclaresValues) -> &ShaderValues {
        static NONE: ShaderValues = ShaderValues {
            values: Vec::new(),
            images: Vec::new(),
        };
        self.declared.of.get(&shader.key()).unwrap_or(&NONE)
    }

    /// Sets a value that `material`'s shader declares: a number, `true` or
    /// `false`, a vector or a [`Color`]. Cheap enough to do every frame.
    ///
    /// A name the shader doesn't have is told once in the console and
    /// changes nothing, so a renamed value never stops a game.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::SpriteMaterialDesc;
    /// # Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    /// # let flash = ctx.gfx.create_sprite_shader("flash", "
    /// # var<private> amount: f32 = 0.0; // value 0 to 1
    /// # fn fragment(p: SpritePixel) -> vec4<f32> { return mix(p.color, vec4<f32>(1.0), amount); }");
    /// let hurt = ctx.gfx.create_sprite_material(SpriteMaterialDesc::new(flash));
    /// ctx.gfx.set_shader_value(hurt, "amount", 0.7);
    /// assert_eq!(ctx.gfx.shader_value(hurt, "amount"), Some(0.7.into()));
    /// # });
    /// ```
    pub fn set_shader_value(&mut self, material: impl HasShaderValues, name: &str, value: impl Into<ParamValue>) {
        let Some((key, mut inputs)) = material.inputs(self) else {
            return;
        };
        let set = match self.declared.of.get(&key) {
            Some(values) => values.put(&mut inputs.numbers, name, &value.into()),
            None => Err(unknown("value", name, &[])),
        };
        match set {
            Ok(()) => material.set_inputs(self, inputs),
            Err(e) => self.tell_once(name, &e),
        }
    }

    /// What a value that `material`'s shader declares is now; `None` if it
    /// has none of that name.
    #[must_use]
    pub fn shader_value(&self, material: impl HasShaderValues, name: &str) -> Option<ParamValue> {
        let (key, inputs) = material.inputs(self)?;
        let value = self.declared.of.get(&key)?.value(name)?;
        Some(value.value_of(value.written(value.get(&inputs.numbers))))
    }

    /// Sets an image that `material`'s shader declares (`None`: white). As
    /// with [`set_shader_value`](Self::set_shader_value), an unknown name is
    /// told once and changes nothing.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, water: ponko::render::SpriteMaterial, waves: Texture) {
    /// ctx.gfx.set_shader_image(water, "ripples", Some(waves));
    /// # }
    /// ```
    pub fn set_shader_image(&mut self, material: impl HasShaderValues, name: &str, image: Option<Texture>) {
        let Some((key, mut inputs)) = material.inputs(self) else {
            return;
        };
        let images = self.declared.of.get(&key).map_or(&[][..], |v| &v.images);
        match images.iter().position(|i| i.name == name) {
            Some(at) => {
                inputs.images[at] = image;
                material.set_inputs(self, inputs);
            }
            None => {
                let known: Vec<&str> = images.iter().map(|i| i.name.as_str()).collect();
                let e = unknown("image", name, &known);
                self.tell_once(name, &e);
            }
        }
    }

    pub(crate) fn declared_by(&self, key: ShaderKey) -> ShaderValues {
        self.declared.of.get(&key).cloned().unwrap_or_default()
    }

    fn tell_once(&mut self, name: &str, text: &str) {
        const MOST: usize = 64;
        if self.declared.told.len() < MOST && !self.declared.told.iter().any(|t| t == name) {
            self.declared.told.push(name.to_string());
            ponko_base::say!(Warn, "{text}");
        }
    }

    /// Makes loops of shaders compiled from now on end after some thousand
    /// turns, however they were meant (what takes too long is pink): for an
    /// editor, which would otherwise be lost with the graphics card.
    #[doc(hidden)]
    pub fn guard_shaders(&mut self, on: bool) {
        self.declared.guard = on;
    }

    /// The code of a shader for the renderer, after it was checked.
    pub(crate) fn guarded_shader(&self, source: std::borrow::Cow<'_, str>, kind: ShaderKind) -> String {
        #[cfg(feature = "window")]
        if self.declared.guard {
            return crate::render::guarded(&source, kind);
        }
        let _ = kind;
        source.into_owned()
    }

    /// What `key`'s shader declares from now on; materials that had it
    /// already keep their values by name.
    pub(crate) fn declare(&mut self, key: ShaderKey, values: ShaderValues) {
        let old = if values.is_empty() {
            self.declared.of.remove(&key)
        } else {
            self.declared.of.insert(key, values)
        };
        let old = old.unwrap_or_default();
        let now = self.declared.of.get(&key).cloned().unwrap_or_default();
        if old == now {
            return;
        }
        let taken = |inputs: Inputs| Inputs {
            numbers: now.taken_over(&old, &inputs.numbers),
            images: std::array::from_fn(|i| {
                let name = &now.images.get(i)?.name;
                inputs.images[old.images.iter().position(|image| image.name == *name)?]
            }),
        };
        // Without declared values before, its numbers were in order.
        let plain = old.is_empty();
        let mut files: Vec<String> = Vec::new();
        if key.0 == ShaderKind::Sprite {
            for material in self.sprites.all_materials() {
                match material.inputs(self) {
                    Some((of, inputs)) if of == key => match self.sprite_material_names.name(material.id) {
                        Some(path) => files.push(path),
                        None if !plain => material.set_inputs(self, taken(inputs)),
                        None => {}
                    },
                    _ => {}
                }
            }
            for path in &files {
                // Told when it was read.
                let _ = self.reload_sprite_material(path);
            }
        }
        #[cfg(feature = "3d")]
        if key.0 == ShaderKind::Material {
            let shader = Some(crate::three::Shader { id: key.1 });
            let all = self.assets3d.material_descs.iter();
            let of_it: Vec<_> = all
                .filter(|(_, desc)| desc.shader == shader)
                .map(|(&id, _)| crate::three::Material { id })
                .collect();
            for material in of_it {
                match self.path_of_material(material) {
                    Some(path) => files.push(path),
                    None if !plain => {
                        if let Some((_, inputs)) = material.inputs(self) {
                            material.set_inputs(self, taken(inputs));
                        }
                    }
                    None => {}
                }
            }
            let files: Vec<_> = files.into_iter().map(|path| (Default::default(), path)).collect();
            self.reload_materials(&files);
        }
    }

    pub(crate) fn undeclare(&mut self, key: ShaderKey) {
        self.declared.of.remove(&key);
    }

    /// Every error in shader `source` at once, and what it draws `at` a word
    /// of its code: for an editor. Compiles it many times, so not on the
    /// thread that draws.
    #[cfg(feature = "window")]
    #[doc(hidden)]
    #[must_use]
    pub fn shader_errors(kind: ShaderKind, name: &str, source: &str) -> Vec<ShaderDiagnostic> {
        crate::render::all_errors(source, |source| check(kind, name, source))
    }

    /// Shader `source` drawing the value named at byte `at` as a colour.
    ///
    /// # Errors
    /// Why it can't, for a person.
    #[cfg(feature = "window")]
    #[doc(hidden)]
    pub fn show_in_shader(kind: ShaderKind, source: &str, at: usize) -> Result<crate::render::ShownValue, String> {
        crate::render::shown(source, kind, at, |source| check(kind, "", source).is_ok())
    }
}

/// Checks a shader as the game's would be.
#[cfg(feature = "window")]
fn check(kind: ShaderKind, name: &str, source: &str) -> Result<(), Box<ShaderDiagnostic>> {
    let read = read_shader(name, kind, source)?;
    let (variant, composed) = match kind {
        ShaderKind::Sprite => (
            crate::sprite_material::SPRITE_VARIANT,
            crate::sprite_material::compose_sprite_shader(&read.source),
        ),
        ShaderKind::Effect2D => (crate::post2d::VARIANT, crate::post2d::compose(&read.source)),
        #[cfg(feature = "3d")]
        ShaderKind::Material => (
            crate::render::FULL_MATERIAL_VARIANT,
            crate::render::compose_shader(&read.source),
        ),
        #[cfg(feature = "3d")]
        ShaderKind::Effect => (
            crate::render::EFFECT_VARIANT,
            crate::render::compose_effect(&read.source),
        ),
        #[cfg(feature = "3d")]
        ShaderKind::Sky => (crate::render::SKY_VARIANT, crate::render::compose_sky(&read.source)),
        #[cfg(feature = "3d")]
        ShaderKind::Compute => (
            crate::render::COMPUTE_VARIANT,
            crate::render::compose_compute(&read.source),
        ),
        #[cfg(not(feature = "3d"))]
        _ => return Ok(()),
    };
    crate::render::diagnose(name, kind, variant, &composed)
}

impl crate::ctx::Ctx {
    /// Reads the shader of file `path` again for all that use it: material
    /// and sprite shaders, screen effects and skies. A running game does so
    /// by itself when a file changes; this is for a tool that changed it
    /// just now, or has it in memory. Whether one of that file is loaded.
    ///
    /// ```no_run
    /// # fn f(ctx: &mut ponko::Ctx, better: &str) -> Result<(), Box<dyn std::error::Error>> {
    /// std::fs::write("assets/shaders/water.wgsl", better)?;
    /// ctx.reload_shader("shaders/water.wgsl")?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// If the file can't be read, or the shader doesn't compile
    /// ([`ErrorKind::Shader`](crate::error::ErrorKind::Shader)): then what
    /// was loaded stays as it is.
    pub fn reload_shader(&mut self, path: &str) -> Result<bool, crate::error::Error> {
        let gfx = &mut self.gfx;
        let found = match gfx.asset_sources.lookup(path, |_| None::<()>)? {
            crate::assets::Lookup::Found(found) => found,
            crate::assets::Lookup::Cached(..) => return Ok(false),
        };
        let origin = found.origin.clone();
        let source = found.into_text(path)?;
        let mut done = Vec::new();
        if let Some(shader) = gfx.sprites.loaded_shader(&origin) {
            done.push(gfx.reload_sprite_shader(shader.id, path, &source));
        }
        if let Some(effect) = gfx.effects2d.loaded(&origin) {
            done.push(gfx.reload_effect2d(effect.id, path, &source));
        }
        #[cfg(feature = "3d")]
        {
            if let Some(shader) = gfx.files3d.loaded_shaders.get(&origin).copied() {
                done.push(gfx.reload_shader(shader.id, path, &source));
            }
            if let Some(effect) = gfx.files3d.loaded_effects.get(&origin).copied() {
                done.push(gfx.reload_effect(effect.id, path, &source));
            }
            if let Some(sky) = gfx.files3d.loaded_sky_shaders.get(&origin).copied() {
                done.push(gfx.reload_sky_shader(sky.id, path, &source));
            }
        }
        let any = !done.is_empty();
        let all: Result<(), String> = done.into_iter().collect();
        all.map_err(|e| crate::error::Error::new(crate::error::ErrorKind::Shader, e).with_path(path))?;
        Ok(any)
    }
}
