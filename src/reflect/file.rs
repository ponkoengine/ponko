//! The schema file: what a game reflects, for the editor, agents and Blender.

use std::path::Path;

use serde_json::{Value, json};

use crate::ctx::Ctx;
use crate::error::{Error, ErrorKind};

/// # The schema of the game's files
impl Ctx {
    /// What this game reflects, for a tool that has its files but not its
    /// code: [`component_list`](super::component_list) with the events
    /// ([`Events::reflect`](crate::events::Events::reflect)), the game's
    /// [own settings](crate::game::Game::project_settings) (`"game_settings"`), the
    /// project's that code set (`"set_in_code"`) and, with the
    /// `3d` feature, the `ponko:` properties of glTF files (`"gltf"`).
    #[must_use]
    pub fn schema(&self) -> Value {
        let mut schema = super::component_list(&self.world);
        schema["events"] = json!(self.events.schema_items());
        if let Some(own) = &self.own_settings {
            schema["game_settings"] = own.schema();
        }
        if let Some(project) = &self.project {
            let set = project.set_in_code.iter().cloned();
            schema["set_in_code"] = json!(set.collect::<serde_json::Map<_, _>>());
        }
        #[cfg(feature = "3d")]
        {
            schema["gltf"] = super::name_layers(&self.world, json!(crate::three::gltf_props::convention()));
        }
        schema
    }

    /// Writes [`schema`](Self::schema) to `path`, as `ponko schema` does:
    /// call it at the end of setup, in a test or a build step.
    ///
    /// ```
    /// use ponko::prelude::*;
    ///
    /// /// How the crab moves.
    /// #[derive(Component, serde::Serialize, serde::Deserialize)]
    /// struct Crab {
    ///     #[field(range = 0.0..=10.0, unit = "m/s")]
    ///     speed: f32,
    /// }
    ///
    /// # let path = std::env::temp_dir().join(format!("ponko-schema-doc-{}.json", std::process::id()));
    /// Game::new("Beach", 640, 360).run_headless_with(0, |ctx| {
    ///     ctx.world.reflect::<Crab>();
    ///     ctx.write_schema(&path).unwrap();
    /// });
    /// # assert!(std::fs::read_to_string(&path).unwrap().contains("How the crab moves."));
    /// # std::fs::remove_file(&path).unwrap();
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::Io`] if the file can't be written.
    pub fn write_schema(&self, path: impl AsRef<Path>) -> Result<(), Error> {
        let path = path.as_ref();
        std::fs::write(path, crate::scene::file_text(&self.schema())).map_err(|e| {
            Error::new(
                ErrorKind::Io,
                format!("can't write the schema to {}: {e}", path.display()),
            )
        })
    }
}
