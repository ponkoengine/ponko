//! What `src/sprite_material.rs` in `crates/ponko_render` leaves to the engine.

use crate::error::OrPanic as _;
#[allow(unused_imports)]
pub use ponko_render::sprite_material::*;

use crate::gfx::Graphics;

/// The game's sprite shaders and materials (`ctx.gfx.sprites`).
#[derive(Default)]
pub(crate) struct SpriteAssets {
    /// Shaders made so far; ids are `0..shaders`.
    shaders: u32,
    pub(crate) shaders_live: ponko_base::slots::LiveSet,
    loaded_shaders: std::collections::HashMap<crate::assets::Origin, SpriteShader>,
    /// Every material made, by id (freed ones too).
    materials: Vec<SpriteMaterialDesc>,
    pub(crate) materials_live: ponko_base::slots::LiveSet,
}

impl SpriteAssets {
    /// The materials there are.
    pub(crate) fn all_materials(&self) -> Vec<SpriteMaterial> {
        let ids = 0..self.materials.len() as u32;
        ids.filter(|&id| self.materials_live.contains(id))
            .map(|id| SpriteMaterial { id })
            .collect()
    }

    /// The shader that was loaded from a file.
    pub(crate) fn loaded_shader(&self, origin: &crate::assets::Origin) -> Option<SpriteShader> {
        self.loaded_shaders.get(origin).copied()
    }
}

/// What a sprite shader file that doesn't compile draws with until fixed.
const SPRITE_STAND_IN: &str = "fn fragment(p: SpritePixel) -> vec4<f32> { return p.color; }";

/// # Sprite shaders and materials
impl Graphics {
    /// Loads a sprite shader (WGSL with a `fragment` hook, see
    /// [`SpriteShader`]) from an [added asset
    /// source](crate::assets::Assets::add_source) or `assets/`. With hot
    /// reload on, saving the file updates every material using it (an
    /// error keeps the old version, and [`shader_status`](Self::shader_status)
    /// says where it is). Loading the same file again returns the same shader.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// let dissolve = ctx.gfx.load_sprite_shader("shaders/dissolve.wgsl");
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If the file can't be read or doesn't compile (the message says
    /// where). With hot reload on, a file that doesn't compile gets a
    /// stand-in (the built-in look) and stays watched until a saved fix compiles.
    #[track_caller]
    pub fn load_sprite_shader(&mut self, path: &str) -> SpriteShader {
        self.try_load_sprite_shader(path).or_panic()
    }

    /// [`load_sprite_shader`](Self::load_sprite_shader) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound),
    /// [`Io`](crate::error::ErrorKind::Io), [`Decode`](crate::error::ErrorKind::Decode)
    /// or [`Shader`](crate::error::ErrorKind::Shader) (with the compiler's log).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_load_sprite_shader("shaders/missing.wgsl").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::NotFound);
    /// });
    /// ```
    pub fn try_load_sprite_shader(&mut self, path: &str) -> Result<SpriteShader, crate::error::Error> {
        let _loading = crate::slow_frames::loading("load_sprite_shader", path);
        let found = match self
            .asset_sources
            .lookup(path, |origin| self.sprites.loaded_shaders.get(origin).copied())?
        {
            crate::assets::Lookup::Cached(_, shader) => return Ok(shader),
            crate::assets::Lookup::Found(found) => found,
        };
        let origin = found.origin.clone();
        let source = found.into_text(path)?;
        let shader = match self.try_create_sprite_shader(path, &source) {
            Ok(shader) => shader,
            Err(e) if self.keeps_failed_load(&origin) => {
                let e = e.with_path(path);
                Self::report_stand_in(path, &e);
                self.compile_sprite_shader(path, SPRITE_STAND_IN, None).map_err(|_| e)?;
                self.new_sprite_shader()
            }
            Err(e) => return Err(e.with_path(path)),
        };
        self.sprites.loaded_shaders.insert(origin.clone(), shader);
        if let crate::assets::Origin::File(file) = origin {
            self.watcher
                .watch(path, file, crate::hot_reload::Asset::SpriteShader(shader.id));
        }
        Ok(shader)
    }

    /// Makes a sprite shader from WGSL source (see [`SpriteShader`]);
    /// `name` is for error messages.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let flash = ctx.gfx.create_sprite_shader("flash", "
    ///         fn fragment(p: SpritePixel) -> vec4<f32> {
    ///             return vec4<f32>(mix(p.color.rgb, vec3<f32>(1.0), material.params[0].x), p.color.a);
    ///         }");
    ///     assert!(ctx.gfx.is_live(flash));
    /// });
    /// ```
    ///
    /// # Panics
    ///
    /// If it doesn't compile (the message says where).
    #[track_caller]
    pub fn create_sprite_shader(&mut self, name: &str, source: &str) -> SpriteShader {
        self.try_create_sprite_shader(name, source).or_panic()
    }

    /// [`create_sprite_shader`](Self::create_sprite_shader) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Shader`](crate::error::ErrorKind::Shader) with
    /// the compiler's log; [`shader_status`](Self::shader_status) has it as data.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_create_sprite_shader("broken", "fn fragment(p: SpritePixel) -> vec4<f32> { return 1.0; }").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::Shader);
    /// });
    /// ```
    pub fn try_create_sprite_shader(&mut self, name: &str, source: &str) -> Result<SpriteShader, crate::error::Error> {
        let _loading = crate::slow_frames::loading("create_sprite_shader", name);
        let compiled = self.compile_sprite_shader(name, source, None);
        self.record_shader(name, crate::render::ShaderKind::Sprite, false, compiled)?;
        Ok(self.new_sprite_shader())
    }

    fn new_sprite_shader(&mut self) -> SpriteShader {
        let id = self.sprites.shaders;
        self.sprites.shaders += 1;
        self.sprites.shaders_live.insert(id);
        SpriteShader { id }
    }

    /// Recompiles a sprite shader whose file changed (hot reload). On an
    /// error the last good version stays in use.
    pub(crate) fn reload_sprite_shader(&mut self, id: u32, name: &str, source: &str) -> Result<(), String> {
        if !self.sprites.shaders_live.contains(id) {
            return Ok(());
        }
        let compiled = self.compile_sprite_shader(name, source, Some(id));
        Ok(self.record_shader(name, crate::render::ShaderKind::Sprite, true, compiled)?)
    }

    /// Checks sprite shader `source` and hands it to the GPU, as shader
    /// `replace` or as the next one.
    fn compile_sprite_shader(
        &mut self,
        name: &str,
        source: &str,
        replace: Option<u32>,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        let kind = crate::render::ShaderKind::Sprite;
        let read = crate::shader_api::read_shader(name, kind, source)?;
        #[cfg(feature = "window")]
        crate::render::diagnose(name, kind, SPRITE_VARIANT, &compose_sprite_shader(&read.source))?;
        let composed = compose_sprite_shader(&self.guarded_shader(read.source, kind));
        let id = replace.unwrap_or(self.sprites.shaders);
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.set_sprite_shader(id, name, &composed)?;
        }
        let _ = composed;
        self.declare((kind, id), read.values);
        Ok(())
    }

    /// Frees sprite shader `id`: its materials draw with the built-in look.
    pub(crate) fn free_sprite_shader_id(&mut self, id: u32) {
        if !self.sprites.shaders_live.remove(id) {
            return;
        }
        self.undeclare((crate::render::ShaderKind::Sprite, id));
        self.sprites.loaded_shaders.retain(|_, s| s.id != id);
        self.watcher
            .forget(|a| matches!(a, crate::hot_reload::Asset::SpriteShader(s) if *s == id));
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.free_sprite_shader(id);
        }
    }

    /// Makes a sprite material (see [`SpriteMaterial`]).
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::SpriteMaterialDesc;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let tint = ctx.gfx.create_sprite_shader("tint", "
    ///         fn fragment(p: SpritePixel) -> vec4<f32> { return p.color * material.params[0]; }");
    ///     let red = ctx.gfx.create_sprite_material(SpriteMaterialDesc::new(tint).with_param(0, vec4(1.0, 0.0, 0.0, 1.0)));
    ///     assert_eq!(ctx.gfx.sprite_material_desc(red).unwrap().params[0], vec4(1.0, 0.0, 0.0, 1.0));
    /// });
    /// ```
    pub fn create_sprite_material(&mut self, desc: SpriteMaterialDesc) -> SpriteMaterial {
        let id = self.sprites.materials.len() as u32;
        self.sprites.materials.push(desc);
        self.sprites.materials_live.insert(id);
        self.send_sprite_material(id, &desc);
        SpriteMaterial { id }
    }

    /// Changes what `material` is made of; everything drawn with it from
    /// now on looks the new way. Cheap enough to call every frame (to
    /// animate a parameter). Does nothing for a freed material.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # use ponko::render::{SpriteMaterial, SpriteMaterialDesc};
    /// fn fade(ctx: &mut Ctx, dissolve: SpriteMaterial) {
    ///     let Some(desc) = ctx.gfx.sprite_material_desc(dissolve) else { return };
    ///     let t = ctx.time.elapsed() as f32;
    ///     ctx.gfx.update_sprite_material(dissolve, desc.with_param(0, vec4(t.sin() * 0.5 + 0.5, 0.0, 0.0, 0.0)));
    /// }
    /// ```
    pub fn update_sprite_material(&mut self, material: SpriteMaterial, desc: SpriteMaterialDesc) {
        if !self.sprites.materials_live.contains(material.id) {
            return;
        }
        self.sprites.materials[material.id as usize] = desc;
        self.send_sprite_material(material.id, &desc);
    }

    /// What `material` is made of now; `None` once freed.
    #[must_use]
    pub fn sprite_material_desc(&self, material: SpriteMaterial) -> Option<SpriteMaterialDesc> {
        if !self.sprites.materials_live.contains(material.id) {
            return None;
        }
        self.sprites.materials.get(material.id as usize).copied()
    }

    fn send_sprite_material(&mut self, id: u32, desc: &SpriteMaterialDesc) {
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            let shader = desc
                .shader
                .filter(|s| self.sprites.shaders_live.contains(s.id))
                .map(|s| s.id);
            let textures = desc.textures.map(|t| t.map(|t| t.id));
            renderer.set_sprite_material(id, shader, &desc.params, textures);
        }
    }

    /// Frees sprite material `id`: what still uses it draws with the
    /// built-in look.
    pub(crate) fn free_sprite_material_id(&mut self, id: u32) {
        if !self.sprites.materials_live.remove(id) {
            return;
        }
        self.forget_sprite_material(id);
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.free_sprite_material(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_and_draws_with_a_look_are_batched_by_it() {
        use crate::d2::{Sprite, Transform};
        use crate::prelude::*;
        let mut ctx = Ctx::new(1.0 / 60.0, Vec2::new(64.0, 64.0));
        let pixel = Texture::new(0, 1, 1);
        let material = SpriteMaterial { id: 3 };
        let at = Transform::at(Vec2::splat(8.0));
        ctx.world.spawn((at, Sprite::new(pixel)));
        ctx.world.spawn((at, Sprite::new(pixel), BlendMode::Additive));
        ctx.world.spawn((at, Sprite::new(pixel), material));
        ctx.world.spawn((at, Sprite::new(pixel), material, BlendMode::Multiply));
        ctx.world.spawn((at, Sprite::new(pixel)));
        ctx.draw_world_sprites();
        ctx.gfx.draw_ex(
            pixel,
            Vec2::ONE,
            DrawParams::default()
                .with_blend(BlendMode::Premultiplied)
                .with_material(material),
        );
        let (sprites, batches) = ctx.gfx.draw_list.finish();
        assert_eq!(sprites.len(), 6);
        // In the order they were spawned, and then what the game draws.
        let looks: Vec<_> = batches.iter().map(|b| (b.material, b.end - b.start)).collect();
        let some = Some(material);
        assert_eq!(
            looks,
            [
                (0, 1),
                (style_key(BlendMode::Additive, None), 1),
                (style_key(BlendMode::Alpha, some), 1),
                (style_key(BlendMode::Multiply, some), 1),
                (0, 1),
                (style_key(BlendMode::Premultiplied, some), 1),
            ]
        );
    }
}
