//! The test that a game's migrations still read its old saves.

/// # Old saves
impl crate::ctx::Ctx {
    /// Loads every world save (`*.json`, and binary `*.save`
    /// ([`SaveFormat`](super::SaveFormat))) in `folder` the way
    /// [`load_world`](Self::load_world) and [`load_scene`](Self::load_scene)
    /// do, migrations included, then saves the world and loads that again:
    /// the test that a game's [`SaveMigrations`](super::SaveMigrations) still bring its old saves up
    /// to date. Keep a save of each released version in a folder of the
    /// game's tests and run it in a headless test after the game's setup
    /// (which registers its components and migrations). Returns how many
    /// saves loaded; the world holds the last one afterwards.
    ///
    /// The folder is read from the file system (relative paths from the
    /// working directory, which `cargo test` sets to the package's folder),
    /// not from the assets or the player's storage. Files are sorted by
    /// name; subfolders are not read.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # let dir = std::env::temp_dir().join(format!("ponko-doc-old-saves-{}", std::process::id()));
    /// # std::fs::create_dir_all(&dir).unwrap();
    /// # std::fs::write(dir.join("v0.json"), r#"{"format":"ponko-world","version":1,"entities":[]}"#).unwrap();
    /// Game::new("Crabs", 800, 600).run_headless_with(0, |ctx| {
    ///     // my_game::setup(ctx): reflection and SaveMigrations.
    ///     assert_eq!(ctx.check_old_saves(&dir).unwrap(), 1);
    /// });
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    ///
    /// # Errors
    ///
    /// [`ErrorKind::NotFound`](crate::error::ErrorKind::NotFound) if the
    /// folder has no `.json` or `.save` files (or can't be read), otherwise the first
    /// failure's kind, with every file that failed and why in the message.
    pub fn check_old_saves(&mut self, folder: impl AsRef<std::path::Path>) -> Result<usize, crate::error::Error> {
        use crate::error::{Error, ErrorKind};
        let folder = folder.as_ref();
        let shown = folder.display().to_string();
        let mut files: Vec<_> = std::fs::read_dir(folder)
            .map_err(|e| Error::new(ErrorKind::NotFound, format!("can't read {shown}: {e}")).with_path(&shown))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|p| {
                p.is_file()
                    && p.extension().is_some_and(|x| {
                        x == super::SaveFormat::Json.extension() || x == super::SaveFormat::Binary.extension()
                    })
            })
            .collect();
        files.sort();
        if files.is_empty() {
            return Err(
                Error::new(ErrorKind::NotFound, format!("no .json or .save saves in {shown}")).with_path(&shown),
            );
        }
        let mut failures = Vec::new();
        let mut first_kind = None;
        for path in &files {
            let name = path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let checked = std::fs::read(path)
                .map_err(|e| Error::new(ErrorKind::Io, e.to_string()))
                .and_then(|bytes| super::SaveFormat::decode(&bytes))
                .and_then(|save| self.replace_world_now(&save))
                .and_then(|()| {
                    let again = super::WorldReflect::save(&self.world)?;
                    self.replace_world_now(&again)
                        .map_err(|e| e.context("loading it again after saving it"))
                });
            if let Err(e) = checked {
                first_kind.get_or_insert(e.kind());
                failures.push(format!("{name}: {}", String::from(e)));
            }
        }
        match first_kind {
            None => Ok(files.len()),
            Some(kind) => Err(Error::new(
                kind,
                format!(
                    "{} of {} old saves in {shown} don't load:\n{}",
                    failures.len(),
                    files.len(),
                    failures.join("\n")
                ),
            )
            .with_path(&shown)),
        }
    }
}
