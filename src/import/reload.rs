//! `import.json` saved while the game runs: what it says of the loaded
//! assets now is given to them.

use std::path::PathBuf;

use super::{FILE, Imports, entries, is_about, parse, together};
use crate::assets::SharedSources;
use crate::hot_reload::{Asset, SharedWatcher};

/// A file that is read again.
type Changed = (Asset, PathBuf, String);

impl Imports {
    /// Reads settings file `file`, at `place`, again. The `loaded` files it
    /// says something else of now; on an error everything stays as it was.
    fn reread(
        &self,
        (sources, watcher): (&SharedSources, &SharedWatcher),
        (file, place): (&str, &std::path::Path),
        loaded: Vec<Changed>,
    ) -> Result<Vec<Changed>, String> {
        let text = crate::assets::read_to_string(place)?;
        let new = parse(&text, file).map_err(String::from)?;
        let known = self.0.borrow().contains_key(file);
        let said = |name: &str| {
            let said = entries(name, &mut |file| self.folder(sources, watcher, file)).ok()?;
            together(&said).ok()
        };
        let before: Vec<_> = loaded.iter().map(|(.., name)| known.then(|| said(name))).collect();
        self.0
            .borrow_mut()
            .insert(file.to_string(), Some(std::rc::Rc::new(new)));
        let changed = loaded.into_iter().zip(before).filter(|((.., name), before)| {
            // Not known: a mistake in it kept it from being read before.
            before.as_ref().is_none_or(|before| *before != said(name))
        });
        Ok(changed.map(|(file, _)| file).collect())
    }
}

impl crate::ctx::Ctx {
    /// Takes the changed settings files out of `changed` and puts the assets
    /// in that are to be loaded again for what they say.
    pub(crate) fn reload_imports(&mut self, changed: &mut Vec<Changed>) {
        let mut files = Vec::new();
        changed.retain(|(asset, place, name)| {
            let settings = *asset == Asset::Import;
            if settings {
                files.push((name.clone(), place.clone()));
            }
            !settings
        });
        for (file, place) in files {
            debug_assert!(file.ends_with(FILE));
            let loaded = self.assets.watcher.loaded(|name| is_about(&file, name));
            let shared = (&self.assets.asset_sources, &self.assets.watcher);
            match self.gfx.imports.reread(shared, (&file, &place), loaded) {
                Ok(assets) => {
                    for asset in assets {
                        if !changed.contains(&asset) {
                            changed.push(asset);
                        }
                    }
                    let clips = self.gfx.reload_sprite_clips(|path| is_about(&file, path));
                    self.assets.report_reload(file, clips.map_err(String::from));
                }
                Err(e) => self.assets.report_reload(file, Err(e)),
            }
        }
    }
}
