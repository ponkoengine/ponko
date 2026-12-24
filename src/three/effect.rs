//! What `src/three/effect.rs` in `crates/ponko_render` leaves to the engine.

use crate::error::OrPanic as _;
use crate::gfx::Graphics;
use ponko_base::slots::INDEX_MASK;
#[allow(unused_imports)]
pub use ponko_render::three::effect::*;

/// # Fullscreen effects
impl Graphics {
    /// Loads a screen effect shader (WGSL) from an [added asset
    /// source](crate::assets::Assets::add_source) or `assets/`. It defines
    /// `fn effect(p: Pixel) -> vec3<f32>`: the new light at each pixel of
    /// the 3D frame, from what's there (`p.color`, `p.world`, `p.distance`,
    /// `p.sky`, `p.screen`, `p.uv`). It can call `scene_color(screen)` and
    /// `scene_position(screen)` for other pixels, and read `frame` and
    /// `material` as material shaders do. With hot reload on, saving the
    /// file in `assets/` updates the game (an error keeps the old one). Loading the same
    /// file again returns the same effect.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let haze = ctx.gfx.load_effect("effects/haze.wgsl");
    /// ctx.scene3d.passes.effects.push(ponko::d3::ScreenEffect::new(haze));
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If the file can't be read or doesn't compile (the message says where).
    /// With hot reload on, a file that doesn't compile doesn't panic: it
    /// gets a stand-in and stays watched until a saved fix compiles
    /// ([`ShaderOutcome::Failed`](crate::render::ShaderOutcome::Failed), [`Graphics::shader_status`](crate::gfx::Graphics::shader_status)).
    #[track_caller]
    pub fn load_effect(&mut self, path: &str) -> Effect {
        self.try_load_effect(path).or_panic()
    }

    /// [`load_effect`](Self::load_effect) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if the file
    /// is missing, [`Io`](crate::error::ErrorKind::Io) if it can't be read,
    /// [`Decode`](crate::error::ErrorKind::Decode) if it isn't UTF-8 text and
    /// [`Shader`](crate::error::ErrorKind::Shader) if it doesn't compile (the
    /// message has the compiler's log). With hot reload on, a file that doesn't
    /// compile still returns a stand-in, as `load_effect` does.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_load_effect("missing.wgsl").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::NotFound);
    /// });
    /// ```
    pub fn try_load_effect(&mut self, path: &str) -> Result<Effect, crate::error::Error> {
        let _loading = crate::slow_frames::loading("load_effect", path);
        let found = match self
            .asset_sources
            .lookup(path, |origin| self.files3d.loaded_effects.get(origin).copied())?
        {
            crate::assets::Lookup::Cached(_, effect) => return Ok(effect),
            crate::assets::Lookup::Found(found) => found,
        };
        let origin = found.origin.clone();
        let source = found.into_text(path)?;
        let effect = match self.try_create_effect(path, &source) {
            Ok(effect) => effect,
            // With hot reload on, it shows the frame as it is until a saved
            // fix compiles; its status says what's wrong.
            Err(e) if self.keeps_failed_load(&origin) => {
                let e = e.with_path(path);
                Self::report_stand_in(path, &e);
                let id = self.assets3d.effect_ids.next("effect");
                self.compile_effect(path, super::EFFECT_STAND_IN, id, false)
                    .map_err(|_| e)?;
                let id = self.assets3d.effect_ids.make("effect");
                self.keep_shader_name(super::ShaderKind::Effect, id, path);
                self.assets3d.effects_live.insert(id);
                self.asset_ledger.made(crate::inventory::AssetClass::Effect, id);
                Effect { id }
            }
            Err(e) => return Err(e.with_path(path)),
        };
        self.files3d.loaded_effects.insert(origin.clone(), effect);
        self.asset_ledger
            .own(crate::inventory::AssetClass::Effect, effect.id, path);
        if let crate::assets::Origin::File(file) = origin {
            self.watcher
                .watch(path, file, crate::hot_reload::Asset::Effect(effect.id));
        }
        Ok(effect)
    }

    /// Makes a screen effect shader from WGSL source; `name` is for error
    /// messages. See [`Graphics::load_effect`](crate::gfx::Graphics::load_effect) for what it defines.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// let grey = ctx.gfx.create_effect("grey", "
    ///     fn effect(p: Pixel) -> vec3<f32> {
    ///         return vec3<f32>(dot(p.color, vec3<f32>(0.2126, 0.7152, 0.0722)));
    ///     }");
    /// ctx.scene3d.passes.effects.push(ponko::d3::ScreenEffect::new(grey));
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// If it doesn't compile (the message says where).
    #[track_caller]
    pub fn create_effect(&mut self, name: &str, source: &str) -> Effect {
        self.try_create_effect(name, source).or_panic()
    }

    /// [`create_effect`](Self::create_effect) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Shader`](crate::error::ErrorKind::Shader) if it doesn't
    /// compile, with the compiler's log in the message.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let err = ctx.gfx.try_create_effect("broken", "fn effect(p: Pixel) -> vec3<f32> { return 1; }").unwrap_err();
    ///     assert_eq!(err.kind(), ErrorKind::Shader);
    /// });
    /// ```
    pub fn try_create_effect(&mut self, name: &str, source: &str) -> Result<Effect, crate::error::Error> {
        let _loading = crate::slow_frames::loading("create_effect", name);
        let id = self.assets3d.effect_ids.next("effect");
        let compiled = self.compile_effect(name, source, id, false);
        self.record_shader(name, super::ShaderKind::Effect, false, compiled)?;
        let id = self.assets3d.effect_ids.make("effect");
        self.keep_shader_name(super::ShaderKind::Effect, id, name);
        self.assets3d.effects_live.insert(id);
        self.asset_ledger.made(crate::inventory::AssetClass::Effect, id);
        Ok(Effect { id })
    }

    /// Checks effect `source` and builds its pipeline, as `replace` or as the next one.
    fn compile_effect(
        &mut self,
        name: &str,
        source: &str,
        id: u32,
        replace: bool,
    ) -> Result<(), Box<super::ShaderDiagnostic>> {
        let kind = super::ShaderKind::Effect;
        let read = crate::shader_api::read_shader(name, kind, source)?;
        #[cfg(feature = "window")]
        crate::render::diagnose(
            name,
            kind,
            crate::render::EFFECT_VARIANT,
            &crate::render::compose_effect(&read.source),
        )?;
        let source = self.guarded_shader(read.source, kind);
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            let slot = id & INDEX_MASK;
            if replace {
                renderer.replace_effect(slot, name, &source)?;
            } else {
                renderer.create_effect(slot, name, &source)?;
            }
        }
        let _ = (source, replace);
        self.declare((kind, id), read.values);
        Ok(())
    }

    /// Recompiles an effect whose file changed (hot reload).
    pub(crate) fn reload_effect(&mut self, id: u32, name: &str, source: &str) -> Result<(), String> {
        if !self.assets3d.effects_live.contains(id) {
            return Ok(());
        }
        let compiled = self.compile_effect(name, source, id, true);
        Ok(self.record_shader(name, super::ShaderKind::Effect, true, compiled)?)
    }

    /// Frees screen effect `id` (see [`Ctx::free`](crate::ctx::Ctx::free)): entries of
    /// [`RenderPasses::effects`](crate::render::RenderPasses::effects) showing it are skipped from now on.
    pub(crate) fn free_effect_id(&mut self, id: u32) {
        if !self.assets3d.effects_live.remove(id) {
            return;
        }
        self.assets3d.effect_ids.release(id);
        self.forget_shader_name(super::ShaderKind::Effect, id);
        self.undeclare((super::ShaderKind::Effect, id));
        self.asset_ledger.freed(crate::inventory::AssetClass::Effect, id);
        self.files3d.loaded_effects.retain(|_, e| e.id != id);
        self.watcher
            .forget(|a| matches!(a, crate::hot_reload::Asset::Effect(e) if *e == id));
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.free_effect(id & INDEX_MASK);
        }
    }
}
