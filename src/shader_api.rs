//! The values a shader declares, by their names in the code: what a game
//! sets them with, and how the engine keeps them.

use std::collections::HashMap;
#[cfg(feature = "3d")]
use std::collections::HashSet;

use glam::Vec4;

use crate::gfx::Graphics;
use crate::material_file::ParamValue;
#[cfg(feature = "window")]
use crate::render::ShaderDiagnostic;
pub(crate) use crate::render::shader_inputs::{read_shader, unknown};
use crate::render::{ShaderKind, ShaderValues};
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

/// Why something has no values to set.
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub enum NoInputs {
    /// It was freed: nothing to say, as with other calls on a freed handle.
    Freed,
    /// Something is missing that the game can give it.
    Missing(&'static str),
}

/// What keeps values for a shader that can declare them: a material or sprite
/// material with a shader of its own, or a screen effect with its material.
pub trait HasShaderValues: Copy {
    /// What it is made with now.
    #[doc(hidden)]
    fn inputs(self, gfx: &Graphics) -> Result<(ShaderKey, Inputs), NoInputs>;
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
    fn inputs(self, gfx: &Graphics) -> Result<(ShaderKey, Inputs), NoInputs> {
        let desc = gfx.sprite_material_desc(self).ok_or(NoInputs::Freed)?;
        let shader = desc
            .shader
            .ok_or(NoInputs::Missing("the sprite material has no shader"))?;
        let inputs = Inputs {
            numbers: desc.params,
            images: desc.textures,
        };
        Ok((shader.key(), inputs))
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
    fn inputs(self, gfx: &Graphics) -> Result<(ShaderKey, Inputs), NoInputs> {
        let inputs = kept_by(self, gfx)?;
        let shader = gfx.material_desc(self).and_then(|desc| desc.shader);
        let shader = shader.ok_or(NoInputs::Missing(
            "the material has no shader (for a screen effect, pass the effect with its material: \
             `ScreenEffect::new(effect).with_material(material)`)",
        ))?;
        Ok((shader.key(), inputs))
    }

    fn set_inputs(self, gfx: &mut Graphics, inputs: Inputs) {
        if let Some(mut desc) = gfx.material_desc(self) {
            desc.custom = inputs.numbers;
            desc.custom_textures = inputs.images;
            gfx.update_material(self, desc);
        }
    }
}

/// What `material` keeps, whichever shader reads it.
#[cfg(feature = "3d")]
fn kept_by(material: crate::three::Material, gfx: &Graphics) -> Result<Inputs, NoInputs> {
    let desc = gfx.material_desc(material).ok_or(NoInputs::Freed)?;
    Ok(Inputs {
        numbers: desc.custom,
        images: desc.custom_textures,
    })
}

/// What the material of a screen effect keeps for it.
#[cfg(feature = "3d")]
fn effect_inputs(
    effect: crate::three::Effect,
    material: Option<crate::three::Material>,
    gfx: &Graphics,
) -> Result<(ShaderKey, Inputs), NoInputs> {
    let material = material.ok_or(NoInputs::Missing(
        "the screen effect has no material to keep it in (give it one with `with_material`)",
    ))?;
    Ok((effect.key(), kept_by(material, gfx)?))
}

#[cfg(feature = "3d")]
fn set_effect_inputs(
    effect: crate::three::Effect,
    material: Option<crate::three::Material>,
    gfx: &mut Graphics,
    inputs: Inputs,
) {
    if let Some(material) = material {
        gfx.declared.effect_materials.insert((effect.id, material));
        material.set_inputs(gfx, inputs);
    }
}

/// The values are in the effect's material.
#[cfg(feature = "3d")]
impl HasShaderValues for crate::three::ScreenEffect {
    fn inputs(self, gfx: &Graphics) -> Result<(ShaderKey, Inputs), NoInputs> {
        effect_inputs(self.effect, self.material, gfx)
    }

    fn set_inputs(self, gfx: &mut Graphics, inputs: Inputs) {
        set_effect_inputs(self.effect, self.material, gfx, inputs);
    }
}

/// The values are in the effect's material.
#[cfg(feature = "3d")]
impl HasShaderValues for crate::three::TargetEffect {
    fn inputs(self, gfx: &Graphics) -> Result<(ShaderKey, Inputs), NoInputs> {
        effect_inputs(self.effect, self.material, gfx)
    }

    fn set_inputs(self, gfx: &mut Graphics, inputs: Inputs) {
        set_effect_inputs(self.effect, self.material, gfx, inputs);
    }
}

/// The material that a [`d3::ModelMaterial`](crate::render::ModelMaterial) names,
/// for all that have it.
#[cfg(feature = "3d")]
impl HasShaderValues for crate::three::ModelMaterial {
    fn inputs(self, gfx: &Graphics) -> Result<(ShaderKey, Inputs), NoInputs> {
        self.0.inputs(gfx)
    }

    fn set_inputs(self, gfx: &mut Graphics, inputs: Inputs) {
        self.0.set_inputs(gfx, inputs);
    }
}

/// What the game's shaders declare (`ctx.gfx.declared`).
#[derive(Default)]
pub(crate) struct Declared {
    of: HashMap<ShaderKey, ShaderValues>,
    /// Screen effects by number, with the materials that values were set in
    /// for them: a material doesn't know its effect.
    #[cfg(feature = "3d")]
    pub(crate) effect_materials: HashSet<(u32, crate::three::Material)>,
    /// What was told.
    told: Vec<String>,
    /// Loops of all shaders end (for an editor, where one that doesn't would
    /// take the unsaved work with it).
    guard: bool,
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
        static NONE: ShaderValues = ShaderValues::NONE;
        self.declared.of.get(&shader.key()).unwrap_or(&NONE)
    }

    /// Sets a value that `material`'s shader declares: a number, `true` or
    /// `false`, a vector or a [`Color`](crate::color::Color). Cheap enough to do every frame.
    ///
    /// A name the shader doesn't have is told once in the console and
    /// changes nothing, so a renamed value never stops a game. So is a
    /// material without a shader.
    ///
    /// The values of a 3D screen effect are in its material, which doesn't
    /// know the effect: pass the
    /// [`ScreenEffect`](crate::d3::ScreenEffect) or
    /// [`TargetEffect`](crate::render::TargetEffect) itself.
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
        let (key, mut inputs) = match material.inputs(self) {
            Ok(found) => found,
            Err(why) => return self.tell_missing(name, why),
        };
        let set = match self.declared.of.get(&key) {
            Some(values) => values.put(&mut inputs.numbers, name, &value.into()),
            None => Err(unknown("value", name, &[])),
        };
        match set {
            Ok(()) => material.set_inputs(self, inputs),
            Err(e) => self.tell_once(e),
        }
    }

    /// What a value that `material`'s shader declares is now; `None` if it
    /// has none of that name, or the material has no shader.
    #[must_use]
    pub fn shader_value(&self, material: impl HasShaderValues, name: &str) -> Option<ParamValue> {
        let (key, inputs) = material.inputs(self).ok()?;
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
        let (key, mut inputs) = match material.inputs(self) {
            Ok(found) => found,
            Err(why) => return self.tell_missing(name, why),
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
                self.tell_once(e);
            }
        }
    }

    pub(crate) fn declared_by(&self, key: ShaderKey) -> ShaderValues {
        self.declared.of.get(&key).cloned().unwrap_or_default()
    }

    fn tell_missing(&mut self, name: &str, why: NoInputs) {
        if let NoInputs::Missing(what) = why {
            self.tell_once(format!("the shader value `{name}` can't be set: {what}"));
        }
    }

    fn tell_once(&mut self, text: String) {
        const MOST: usize = 64;
        if self.declared.told.len() < MOST && !self.declared.told.contains(&text) {
            ponko_base::say!(Warn, "{text}");
            self.declared.told.push(text);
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
                    Ok((of, inputs)) if of == key => match self.sprite_material_names.name(material.id) {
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
                        if let Ok((_, inputs)) = material.inputs(self) {
                            material.set_inputs(self, taken(inputs));
                        }
                    }
                    None => {}
                }
            }
            let files: Vec<_> = files.into_iter().map(|path| (Default::default(), path)).collect();
            self.reload_materials(&files);
        }
        #[cfg(feature = "3d")]
        if key.0 == ShaderKind::Effect && !plain {
            let all = self.declared.effect_materials.iter();
            let of_it: Vec<_> = all.filter(|(id, _)| *id == key.1).map(|(_, m)| *m).collect();
            for material in of_it {
                if let Ok(inputs) = kept_by(material, self) {
                    material.set_inputs(self, taken(inputs));
                }
            }
        }
    }

    pub(crate) fn undeclare(&mut self, key: ShaderKey) {
        self.declared.of.remove(&key);
        #[cfg(feature = "3d")]
        if key.0 == ShaderKind::Effect {
            self.declared.effect_materials.retain(|(id, _)| *id != key.1);
        }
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
        _ => return Ok(()),
    };
    crate::render::diagnose(name, kind, variant, &composed)
}

/// # Shaders
impl crate::ctx::Ctx {
    /// Reads the shader of file `path` again for all that use it: material
    /// and sprite shaders, screen effects and skies. A running game does so
    /// by itself when a file changes; this is for a tool that changed it
    /// just now, or has it in memory. Whether one of that file is loaded.
    ///
    /// ```no_run
    /// # fn f(ctx: &mut ponko::prelude::Ctx, better: &str) -> Result<(), Box<dyn std::error::Error>> {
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

#[cfg(all(test, feature = "3d"))]
mod tests {
    use crate::d3::ScreenEffect;
    use crate::prelude::*;
    use crate::render::{MaterialDesc, SpriteMaterialDesc, TargetEffect};

    const TINT: &str = "
var<private> strength: f32 = 1.0; // value 0 to 1
var<private> tint: vec3f = vec3f(1.0, 0.0, 0.0); // value color
var noise: texture_2d<f32>; // value
fn effect(p: Pixel) -> vec3<f32> { return tint * strength * sample(noise, p.uv).r; }";

    fn run(test: impl FnOnce(&mut Ctx)) {
        Game::new("t", 1, 1).run_headless_with(0, test);
    }

    #[test]
    fn a_screen_effect_has_its_values_in_its_material() {
        run(|ctx| {
            let effect = ctx.gfx.create_effect("tint", TINT);
            let material = ctx.gfx.create_material(MaterialDesc::default());
            let screen = ScreenEffect::new(effect).with_material(material);
            assert_eq!(ctx.gfx.shader_value(screen, "strength"), Some(1.0.into()));
            ctx.gfx.set_shader_value(screen, "strength", 0.0);
            assert_eq!(ctx.gfx.shader_value(screen, "strength"), Some(0.0.into()));
            let noise = ctx.gfx.create_texture(1, 1, &[255; 4]);
            ctx.gfx.set_shader_image(screen, "noise", Some(noise));
            let kept = ctx.gfx.material_desc(material).unwrap();
            assert_eq!(kept.custom_textures[0], Some(noise));

            let target = ctx.gfx.create_render_target(4, 4);
            let other = ctx.gfx.create_material(MaterialDesc::default());
            let into = TargetEffect::new(effect, target).with_material(other);
            ctx.gfx.set_shader_value(into, "strength", 0.5);
            assert_eq!(ctx.gfx.shader_value(into, "strength"), Some(0.5.into()));
            assert_eq!(ctx.gfx.shader_value(screen, "strength"), Some(0.0.into()));
            assert!(ctx.gfx.declared.told.is_empty(), "{:?}", ctx.gfx.declared.told);
        });
    }

    #[test]
    fn an_effect_read_again_keeps_its_values_by_name() {
        run(|ctx| {
            let effect = ctx.gfx.create_effect("tint", TINT);
            let material = ctx.gfx.create_material(MaterialDesc::default());
            let screen = ScreenEffect::new(effect).with_material(material);
            ctx.gfx.set_shader_value(screen, "strength", 0.25);
            let more = format!("var<private> first: vec4f = vec4f(0.0); // value\n{TINT}");
            let values = crate::render::ShaderValues::read(&more).unwrap();
            ctx.gfx.declare(super::DeclaresValues::key(effect), values);
            assert_eq!(ctx.gfx.shader_value(screen, "strength"), Some(0.25.into()));
            assert_eq!(ctx.gfx.shader_value(screen, "first"), Some(Vec4::ZERO.into()));
            ctx.gfx.free(material);
            assert!(ctx.gfx.declared.effect_materials.is_empty());
        });
    }

    #[test]
    fn what_has_no_shader_or_no_material_is_told_once() {
        run(|ctx| {
            let gfx = &mut ctx.gfx;
            let effect = gfx.create_effect("tint", TINT);
            let material = gfx.create_material(MaterialDesc::default());
            for _ in 0..3 {
                gfx.set_shader_value(material, "strength", 0.5);
            }
            assert_eq!(gfx.declared.told.len(), 1);
            assert!(gfx.declared.told[0].contains("`strength`") && gfx.declared.told[0].contains("with_material"));
            for _ in 0..3 {
                gfx.set_shader_image(ScreenEffect::new(effect), "noise", None);
            }
            assert_eq!(gfx.declared.told.len(), 2);
            let sprite = gfx.create_sprite_material(SpriteMaterialDesc::default());
            gfx.set_shader_value(sprite, "strength", 0.5);
            assert_eq!(gfx.declared.told.len(), 3);
            // Freed is gone, as everywhere.
            gfx.free(material);
            gfx.set_shader_value(material, "other", 0.5);
            assert_eq!(gfx.declared.told.len(), 3);
        });
    }
}
