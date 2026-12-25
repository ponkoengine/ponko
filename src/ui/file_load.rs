//! Where UI files are read from, and the pictures, fonts and sounds they name.

use std::cell::RefCell;

use super::Ui;
use super::file_tree::ReadUiFile;
use super::theme_file::{Asset, Loaded};
use crate::assets::{SharedSources, Sources};
use crate::audio::Audio;
use crate::error::{Error, ErrorKind};
use crate::gfx::Graphics;
use crate::text::Font;

thread_local! {
    /// Where the UIs of each running game find their files. A `Ui` can go to
    /// another thread, what reads files can't: it keeps only the number.
    static HOMES: RefCell<Vec<Home>> = const { RefCell::new(Vec::new()) };
}

struct Home {
    id: u32,
    sources: SharedSources,
    watcher: crate::hot_reload::SharedWatcher,
}

/// Lends a game's files to its UIs for as long as it lives.
pub(crate) struct UiFilesHome(u32);

impl UiFilesHome {
    pub(crate) fn new(sources: SharedSources, watcher: crate::hot_reload::SharedWatcher) -> Self {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        HOMES.with_borrow_mut(|homes| homes.push(Home { id, sources, watcher }));
        Self(id)
    }

    pub(crate) fn lend(&self, ui: &mut Ui) {
        if ui.files.home != Some(self.0) {
            ui.files.home = Some(self.0);
            // What it opened before is watched from now on.
            ui.files.parts.clear();
            for file in &ui.files.open {
                for path in std::iter::once(&file.path).chain(&file.uses) {
                    let _ = ui.files.read(path);
                }
            }
        }
    }
}

/// The text of a UI file for the game with number `home`, which is told when
/// it changes; without one, from the assets folder.
fn read_ui_file(home: Option<u32>, path: &str) -> Result<String, Error> {
    let found = HOMES.with_borrow(|homes| match homes.iter().find(|h| Some(h.id) == home) {
        Some(home) => {
            if let Some(place) = crate::assets::place_of(&home.sources, path) {
                home.watcher.watch(path, place, crate::hot_reload::Asset::UiFile);
            }
            home.sources.find(path)?.into_text(path)
        }
        None => Sources::default().find(path)?.into_text(path),
    });
    // The engine's own, which a game can have instead.
    match crate::options::ready_file(path) {
        Some(ready) if found.as_ref().is_err_and(|e| e.kind() == ErrorKind::NotFound) => Ok(ready.to_string()),
        _ => found,
    }
}

::inventory::submit! { ReadUiFile(read_ui_file) }

impl Drop for UiFilesHome {
    fn drop(&mut self) {
        // At the end of a thread the list may be gone first.
        let _ = HOMES.try_with(|homes| homes.borrow_mut().retain(|h| h.id != self.0));
    }
}

/// Loads the pictures, fonts and sounds that the open files of `ui` name. A
/// picture that isn't there is shown as squares, and waited for.
pub(crate) fn load_ui_files(gfx: &mut Graphics, audio: &mut Audio, ui: &mut Ui) {
    gfx.ui_files.lend(ui);
    let mut load = |path: &str, kind: Asset, owner: Option<&str>| {
        let (loaded, why) = match kind {
            Asset::Font => match gfx.try_load_font(path) {
                Ok(font) => {
                    if gfx.font_fallbacks(font).is_empty() {
                        gfx.set_font_fallbacks(font, &[Font::DEFAULT]);
                    }
                    (Loaded::Font(font), None)
                }
                Err(why) => (Loaded::Nothing, Some(why)),
            },
            Asset::Picture => match gfx.try_load_texture(path) {
                Ok(texture) => (Loaded::Picture(texture), None),
                Err(why) => (Loaded::Picture(gfx.squares(crate::material_load::COLOR)), Some(why)),
            },
            Asset::Sound => match audio.try_load_sound(path) {
                Ok(sound) => (Loaded::Sound(sound), None),
                Err(why) => (Loaded::Nothing, Some(why)),
            },
            Asset::Bus => (Loaded::Bus(audio.bus(path)), None),
        };
        if why.is_some()
            && let (Some(file), Some(place)) = (owner, gfx.place_of(path))
        {
            gfx.watcher.watch(file, place, crate::hot_reload::Asset::UiFile);
        }
        (loaded, why)
    };
    let styles = std::mem::take(&mut ui.styles.quiet().wanted);
    for (path, kind) in &styles {
        let owner = ui.theme_naming(path);
        let (loaded, why) = load(path, *kind, owner.as_deref());
        ui.style_file_loaded(path, loaded, why.map(|w| w.to_string()));
    }
    if !styles.is_empty() {
        ui.restyle(None);
    }
    for wanted in std::mem::take(&mut ui.files.wanted) {
        let owner = ui.file_of(&wanted).map(str::to_string);
        let (loaded, why) = load(&wanted.path, wanted.kind, owner.as_deref());
        ui.file_loaded(&wanted, loaded, why);
    }
}
