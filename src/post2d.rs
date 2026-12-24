//! What `src/post2d.rs` in `crates/ponko_render` leaves to the engine.

#[allow(unused_imports)]
pub use ponko_render::post2d::*;

use crate::error::OrPanic as _;
use crate::gfx::Graphics;

/// The game's 2D screen effects (`ctx.gfx.effects2d`).
#[derive(Default)]
pub(crate) struct EffectAssets {
    made: u32,
    pub(crate) live: ponko_base::slots::LiveSet,
    loaded: std::collections::HashMap<crate::assets::Origin, Effect2D>,
}

impl EffectAssets {
    /// The effect that was loaded from a file.
    pub(crate) fn loaded(&self, origin: &crate::assets::Origin) -> Option<Effect2D> {
        self.loaded.get(origin).copied()
    }
}

/// What an effect file that doesn't compile draws until fixed.
const STAND_IN: &str = "fn effect(p: Pixel) -> vec4<f32> { return p.color; }";

/// # Screen effects in 2D
impl Graphics {
    /// Loads a full-screen effect for 2D (WGSL, see [`Effect2D`]) from an
    /// [added asset source](crate::assets::Assets::add_source) or `assets/`.
    /// With hot reload on, saving the file changes the running game; an error
    /// keeps the old version, and [`shader_status`](Self::shader_status) says
    /// where it is. Loading the same file again returns the same effect.
    ///
    /// # Panics
    ///
    /// If the file can't be read or doesn't compile (the message says
    /// where). With hot reload on, a file that doesn't compile changes nothing
    /// on the screen until a saved fix compiles.
    #[track_caller]
    pub fn load_effect2d(&mut self, path: &str) -> Effect2D {
        self.try_load_effect2d(path).or_panic()
    }

    /// [`load_effect2d`](Self::load_effect2d) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound),
    /// [`Io`](crate::error::ErrorKind::Io), [`Decode`](crate::error::ErrorKind::Decode)
    /// or [`Shader`](crate::error::ErrorKind::Shader) (with the compiler's log).
    pub fn try_load_effect2d(&mut self, path: &str) -> Result<Effect2D, crate::error::Error> {
        let _loading = crate::slow_frames::loading("load_effect2d", path);
        let found = match self
            .asset_sources
            .lookup(path, |origin| self.effects2d.loaded.get(origin).copied())?
        {
            crate::assets::Lookup::Cached(_, effect) => return Ok(effect),
            crate::assets::Lookup::Found(found) => found,
        };
        let origin = found.origin.clone();
        let source = found.into_text(path)?;
        let effect = match self.try_create_effect2d(path, &source) {
            Ok(effect) => effect,
            Err(e) if self.keeps_failed_load(&origin) => {
                let e = e.with_path(path);
                Self::report_stand_in(path, &e);
                self.compile_effect2d(path, STAND_IN, None).map_err(|_| e)?;
                self.new_effect2d()
            }
            Err(e) => return Err(e.with_path(path)),
        };
        self.effects2d.loaded.insert(origin.clone(), effect);
        if let crate::assets::Origin::File(file) = origin {
            self.watcher
                .watch(path, file, crate::hot_reload::Asset::Effect2D(effect.id));
        }
        Ok(effect)
    }

    /// Makes a 2D screen effect from WGSL source (see [`Effect2D`]); `name`
    /// is for error messages.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let negative = ctx.gfx.create_effect2d("negative", "
    ///         fn effect(p: Pixel) -> vec4<f32> {
    ///             return vec4<f32>(1.0 - p.color.rgb, p.color.a);
    ///         }");
    ///     ctx.gfx.post2d.effects.push(d2::ScreenEffect::new(negative));
    /// });
    /// ```
    ///
    /// # Panics
    ///
    /// If it doesn't compile (the message says where).
    #[track_caller]
    pub fn create_effect2d(&mut self, name: &str, source: &str) -> Effect2D {
        self.try_create_effect2d(name, source).or_panic()
    }

    /// [`create_effect2d`](Self::create_effect2d) with errors as values.
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Shader`](crate::error::ErrorKind::Shader) with the
    /// compiler's log; [`shader_status`](Self::shader_status) has it as data.
    pub fn try_create_effect2d(&mut self, name: &str, source: &str) -> Result<Effect2D, crate::error::Error> {
        let _loading = crate::slow_frames::loading("create_effect2d", name);
        let compiled = self.compile_effect2d(name, source, None);
        self.record_shader(name, crate::render::ShaderKind::Effect2D, false, compiled)?;
        Ok(self.new_effect2d())
    }

    fn new_effect2d(&mut self) -> Effect2D {
        let id = self.effects2d.made;
        self.effects2d.made += 1;
        self.effects2d.live.insert(id);
        Effect2D { id }
    }

    /// Recompiles an effect whose file changed (hot reload). On an error the
    /// last good version stays.
    pub(crate) fn reload_effect2d(&mut self, id: u32, name: &str, source: &str) -> Result<(), String> {
        if !self.effects2d.live.contains(id) {
            return Ok(());
        }
        let compiled = self.compile_effect2d(name, source, Some(id));
        Ok(self.record_shader(name, crate::render::ShaderKind::Effect2D, true, compiled)?)
    }

    /// Checks `source` and hands it to the GPU, as effect `replace` or as the
    /// next one.
    fn compile_effect2d(
        &mut self,
        name: &str,
        source: &str,
        replace: Option<u32>,
    ) -> Result<(), Box<crate::render::ShaderDiagnostic>> {
        let kind = crate::render::ShaderKind::Effect2D;
        let read = crate::shader_api::read_shader(name, kind, source)?;
        #[cfg(feature = "window")]
        crate::render::diagnose(name, kind, VARIANT, &compose(&read.source))?;
        let composed = compose(&self.guarded_shader(read.source, kind));
        let id = replace.unwrap_or(self.effects2d.made);
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.set_effect2d(id, name, &composed)?;
        }
        let _ = composed;
        self.declare((kind, id), read.values);
        Ok(())
    }

    /// Frees effect `id`: where it is still listed it does nothing.
    pub(crate) fn free_effect2d_id(&mut self, id: u32) {
        if !self.effects2d.live.remove(id) {
            return;
        }
        self.undeclare((crate::render::ShaderKind::Effect2D, id));
        self.effects2d.loaded.retain(|_, e| e.id != id);
        self.watcher
            .forget(|a| matches!(a, crate::hot_reload::Asset::Effect2D(e) if *e == id));
        if let Some(renderer) = self.renderer.as_mut()
            && !self.headless
        {
            renderer.free_effect2d(id);
        }
    }
}
