//! What `src/render/shader_status.rs` in `crates/ponko_render` leaves to the engine.

use crate::gfx::Graphics;
#[allow(unused_imports)]
pub use ponko_render::render::shader_status::*;

/// # Budgets and diagnostics: shaders
impl Graphics {
    /// What happened to each of the game's shaders (sprite shaders, and
    /// with the `3d` feature material shaders, screen effects and compute
    /// passes) the last time it was compiled: one
    /// entry per name and kind, oldest first. Freeing the last 3D resource
    /// with a name and kind removes its entry. A coding agent or tool can
    /// check here whether an edit took effect, and where an error is,
    /// without reading logs.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx) {
    /// for status in ctx.gfx.shader_status() {
    ///     for error in &status.diagnostics {
    ///         eprintln!("{error}"); // water.wgsl:4:5: error: ...
    ///     }
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn shader_status(&self) -> &[ShaderStatus] {
        &self.shader_statuses
    }

    /// [`shader_status`](Self::shader_status) as JSON, the same as the `shaders.status`
    /// control method returns (for the C API).
    #[doc(hidden)]
    #[must_use]
    pub fn shader_status_json(&self) -> String {
        crate::control::shader_status_json(self).to_string()
    }

    /// Records how compiling shader `name` went; `reload`: a changed file.
    pub(crate) fn record_shader(
        &mut self,
        name: &str,
        kind: ShaderKind,
        reload: bool,
        result: Result<(), Box<ShaderDiagnostic>>,
    ) -> Result<(), crate::error::Error> {
        let frame = self.frame;
        let list = &mut self.shader_statuses;
        let at = match list.iter().position(|s| s.shader == name && s.kind == kind) {
            Some(at) => at,
            None => {
                list.push(ShaderStatus::first(name, kind, frame));
                list.len() - 1
            }
        };
        let status = &mut list[at];
        status.frame = frame;
        match result {
            Ok(()) => {
                status.diagnostics.clear();
                status.outcome = if reload {
                    status.reloads += 1;
                    ShaderOutcome::Reloaded
                } else {
                    ShaderOutcome::Compiled
                };
                Ok(())
            }
            Err(diagnostic) => {
                let message = diagnostic.to_string();
                // A file that never compiled has no good version to keep.
                status.outcome = if reload && status.outcome != ShaderOutcome::Failed {
                    ShaderOutcome::ReloadFailed
                } else {
                    ShaderOutcome::Failed
                };
                status.diagnostics = vec![*diagnostic];
                Err(crate::error::Error::new(crate::error::ErrorKind::Shader, message))
            }
        }
    }

    /// Whether a shader file that fails when loaded from `origin` gets a
    /// stand-in and stays watched (hot reload on, a file on disk).
    pub(crate) fn keeps_failed_load(&self, origin: &crate::assets::Origin) -> bool {
        self.watcher.on() && matches!(origin, crate::assets::Origin::File(_))
    }

    /// Says that `path` failed to compile and uses a stand-in until fixed.
    pub(crate) fn report_stand_in(path: &str, error: &crate::error::Error) {
        ponko_base::messages::say_plain(ponko_base::messages::Level::Error, Some(path), &error.to_string());
        ponko_base::say!(Info in path, "{path} uses a stand-in until it compiles; hot reload is watching it");
    }
}
