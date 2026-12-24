//! What a menu shows of the save slots without loading them: a file beside
//! each save (`saves/<slot>.about`) with its text, time, playtime and
//! version, and its picture (`saves/<slot>.png`). They are written and
//! deleted with the save, so the slot is one thing for the game, the
//! browser's storage and Steam's cloud.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Backend, Crash, SLOTS, Shared, Storage, regions, slot_file, wait_for};
use crate::assets::ImageLimits;
use crate::error::Error;
use crate::gfx::Graphics;
use crate::reflect::SaveFormat;
#[cfg(feature = "window")]
use crate::streaming::Job;
use crate::texture::Texture;

/// How large a picture's longer side is.
#[cfg(feature = "window")]
const PICTURE: u32 = 320;
/// What a picture may be, from wherever the file came.
const PICTURE_LIMITS: ImageLimits = ImageLimits::new(1024, 16 << 20);

/// What a save says about itself in a menu: a line of text, and whether a
/// picture is taken. For [`Ctx::save_slot`](crate::ctx::Ctx::save_slot) and
/// [`Storage::set_save_note`].
///
/// ```
/// use ponko::storage::SaveNote;
/// let note = SaveNote::text("Forest, level 7").with_picture();
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveNote {
    text: String,
    pub(super) picture: bool,
}

impl SaveNote {
    /// Where the player is, in the words of the game.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            picture: false,
        }
    }

    /// Takes a picture too: the world as the next frame shows it, without
    /// the UI, 320 pixels wide. The game doesn't stop for it, so it is there
    /// a few frames after the save.
    #[must_use]
    pub fn with_picture(mut self) -> Self {
        self.picture = true;
        self
    }
}

impl From<&str> for SaveNote {
    fn from(text: &str) -> Self {
        Self::text(text)
    }
}

impl From<String> for SaveNote {
    fn from(text: String) -> Self {
        Self::text(text)
    }
}

/// A save slot as a menu shows it, from [`Storage::slots`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct SaveSlot {
    /// The slot, for [`Ctx::load_world`](crate::ctx::Ctx::load_world) and
    /// [`Storage::delete_world`].
    pub name: String,
    /// The [`SaveNote`]'s text.
    pub text: String,
    /// When it was saved, if that is known.
    pub saved_at: Option<SystemTime>,
    /// How long it was played ([`Time::playtime`](crate::time::Time::playtime)),
    /// if that is known.
    pub playtime: Option<Duration>,
    /// A newer version of the game made it
    /// ([`SaveMigrations`](crate::reflect::SaveMigrations)): this one can't
    /// load it.
    pub from_newer_version: bool,
    /// The save is damaged: it can only be deleted.
    pub broken: bool,
    files: Files,
}

/// Where a slot's picture is read from.
#[derive(Debug, Clone)]
struct Files {
    backend: Backend,
    saves: Arc<Shared>,
}

impl SaveSlot {
    /// Whether [`Ctx::load_world`](crate::ctx::Ctx::load_world) can be
    /// offered: it is neither damaged nor from a newer version.
    #[must_use]
    pub fn loads(&self) -> bool {
        !self.broken && !self.from_newer_version
    }

    /// How long ago it was saved: `None` if that isn't known, zero if the
    /// computer's clock went back since.
    #[must_use]
    pub fn ago(&self) -> Option<Duration> {
        let now = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).ok()?;
        let then = self.saved_at?.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        Some(now.saturating_sub(then))
    }

    /// The picture, if the save has one. Each call reads the file and makes
    /// a texture: call it when the menu opens, and free the texture
    /// ([`Ctx::free`](crate::ctx::Ctx::free)) when it closes.
    pub fn picture(&self, gfx: &mut Graphics) -> Option<Texture> {
        let name = picture_file(&self.name);
        wait_for(&self.files.saves, |file| file == name);
        let bytes = self.files.backend.read(&name).ok()?;
        gfx.try_decode_texture(&bytes, &name, PICTURE_LIMITS).ok()
    }
}

fn about_file(slot: &str) -> String {
    format!("{SLOTS}{slot}.about")
}

fn picture_file(slot: &str) -> String {
    format!("{SLOTS}{slot}.png")
}

/// The two files beside slot `slot`'s save.
pub(super) fn beside(slot: &str) -> [String; 2] {
    [about_file(slot), picture_file(slot)]
}

/// The file beside a save.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct About {
    #[serde(default)]
    text: String,
    /// Milliseconds since 1970.
    saved_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    playtime: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    game_version: Option<u32>,
    /// The save it is about: how long its file is (a region save's
    /// manifest), and its hash.
    #[serde(default)]
    length: u64,
    #[serde(default)]
    hash: String,
}

impl About {
    /// What is known at the call that saves.
    pub(super) fn new(note: &SaveNote, playtime: Option<f64>) -> Self {
        let now = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH);
        Self {
            text: note.text.clone(),
            saved_at: now.map_or(0, |now| now.as_millis() as u64),
            playtime,
            ..Self::default()
        }
    }

    /// The version `save` was made with.
    pub(super) fn of(mut self, save: &Value) -> Self {
        self.game_version = game_version(save);
        self
    }

    /// Writes it beside slot `slot`'s save, whose file holds `bytes`. The
    /// picture there is of the save before.
    pub(super) fn write(mut self, backend: &Backend, slot: &str, bytes: &[u8]) -> Result<(), Error> {
        self.length = bytes.len() as u64;
        self.hash = regions::hash_text(bytes);
        let text = serde_json::to_vec_pretty(&self).map_err(Error::from)?;
        backend.delete(&picture_file(slot))?;
        backend.write(&about_file(slot), &text, Crash::Never)
    }
}

fn game_version(save: &Value) -> Option<u32> {
    save[crate::reflect::GAME_VERSION].as_u64()?.try_into().ok()
}

/// The pictures that are still to come.
#[derive(Debug, Default)]
pub(super) struct Pictures {
    /// Those that wait for a frame to be drawn.
    wanted: Vec<Picture>,
    /// Those whose frame is on its way back from the GPU.
    taken: Vec<Picture>,
}

/// A save that has asked for its picture.
#[derive(Debug)]
struct Picture {
    slot: String,
    /// [`About::saved_at`] of the save.
    saved_at: u64,
}

#[cfg(any(feature = "window", test))]
impl Picture {
    /// Writes it beside its save, or not at all when that save failed: what is
    /// in the slot then is an older one, with a picture of its own.
    fn write(&self, backend: &Backend, png: &[u8]) -> Result<(), Error> {
        let about = backend.read(&about_file(&self.slot)).ok();
        let about = about.and_then(|bytes| serde_json::from_slice::<About>(&bytes).ok());
        if about.is_none_or(|about| about.saved_at != self.saved_at) {
            return Ok(());
        }
        backend.write(&picture_file(&self.slot), png, Crash::Never)
    }
}

impl Pictures {
    /// Slot `slot` is saved or was deleted: a picture still on its way is of
    /// the save before. `wanted`: the new save, if it gets one.
    pub(super) fn slot_changed(&mut self, slot: &str, wanted: Option<&About>) {
        self.wanted.retain(|p| p.slot != slot);
        self.taken.retain(|p| p.slot != slot);
        self.wanted.extend(wanted.map(|about| Picture {
            slot: slot.to_string(),
            saved_at: about.saved_at,
        }));
    }
}

impl Storage {
    /// What every save from now on says about itself, however it is made
    /// ([`Ctx::save_world`](crate::ctx::Ctx::save_world), in the background,
    /// by region): set it where the player gets to a new place, and an
    /// autosave has it too. [`Ctx::save_slot`](crate::ctx::Ctx::save_slot)
    /// has one of its own.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// # let dir = std::env::temp_dir().join(format!("ponko-doc-save-note-{}", std::process::id()));
    /// Game::new("Crabs", 800, 600).data_dir(&dir).run_headless_with(0, |ctx| {
    ///     ctx.storage.set_save_note("Forest, level 7");
    ///     ctx.save_world_in_background("autosave").unwrap();
    ///     assert_eq!(ctx.storage.slots().unwrap()[0].text, "Forest, level 7");
    /// });
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    pub fn set_save_note(&mut self, note: impl Into<SaveNote>) {
        self.note = note.into();
    }

    /// The save slots as a menu shows them, the newest first. No world is
    /// read; a save on its way is waited for.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::storage::SaveNote;
    /// # let dir = std::env::temp_dir().join(format!("ponko-doc-slot-list-{}", std::process::id()));
    /// Game::new("Crabs", 800, 600).data_dir(&dir).run_headless_with(0, |ctx| {
    ///     ctx.save_slot("slot1", SaveNote::text("Forest, level 7").with_picture()).unwrap();
    ///     for slot in ctx.storage.slots().unwrap() {
    ///         let hours = slot.playtime.unwrap_or_default().as_secs() / 3600;
    ///         println!("{}: {}, {hours} h", slot.name, slot.text);
    ///         let picture = slot.picture(&mut ctx.gfx);
    /// #       assert!(picture.is_none() && slot.loads());
    ///     }
    /// });
    /// # let _ = std::fs::remove_dir_all(dir);
    /// ```
    ///
    /// A damaged save is in the list as [`broken`](SaveSlot::broken), so the
    /// menu can say so and the player can delete it.
    ///
    /// # Errors
    ///
    /// As [`list`](Self::list).
    pub fn slots(&self) -> Result<Vec<SaveSlot>, Error> {
        let mut slots: Vec<SaveSlot> = self
            .world_slots()?
            .into_iter()
            .map(|name| self.slot_about(name))
            .collect();
        slots.sort_by_key(|slot| std::cmp::Reverse(slot.saved_at));
        Ok(slots)
    }

    /// The newest save that can be loaded, for "Continue": one that is
    /// damaged or from a newer version of the game is passed over.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn go_on(ctx: &mut Ctx) -> Result<(), Error> {
    /// if let Some(last) = ctx.storage.latest_slot()? {
    ///     ctx.load_world(&last.name)?;
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// As [`list`](Self::list).
    pub fn latest_slot(&self) -> Result<Option<SaveSlot>, Error> {
        let slots = self.slots()?.into_iter();
        Ok(slots.filter(SaveSlot::loads).find(|slot| self.is_whole(&slot.name)))
    }

    /// The files that slot `slot` may be in: one, or two after a save that
    /// was cut off.
    fn save_files(&self, slot: &str) -> impl Iterator<Item = String> {
        let single = |format| slot_file(slot, format).ok();
        let files = [
            single(SaveFormat::Json),
            single(SaveFormat::Binary),
            Some(regions::manifest_file(slot)),
        ];
        files.into_iter().flatten()
    }

    fn slot_about(&self, name: String) -> SaveSlot {
        let bytes = self.backend.read(&about_file(&name)).ok();
        let about: Option<About> = bytes.and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let fits = |about: &About| {
            let mut lengths = self.save_files(&name).filter_map(|file| self.backend.length(&file));
            lengths.any(|length| length == about.length)
        };
        let mut broken = false;
        let about = about.filter(fits).unwrap_or_else(|| {
            // Copied here without it, damaged, or cut off: what the save
            // itself says.
            let save = self.read_whole(&name);
            broken = save.is_none();
            let save = save.unwrap_or_default();
            let times = self.save_files(&name).filter_map(|file| self.modified(&file));
            let latest = times.max().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
            About {
                saved_at: latest.map_or(0, |t| t.as_millis() as u64),
                playtime: save[super::PLAYTIME].as_f64(),
                ..About::default()
            }
            .of(&save)
        });
        SaveSlot {
            name,
            text: about.text,
            saved_at: Some(about.saved_at)
                .filter(|&at| at > 0)
                .and_then(|at| SystemTime::UNIX_EPOCH.checked_add(Duration::from_millis(at))),
            playtime: about.playtime.and_then(|s| Duration::try_from_secs_f64(s).ok()),
            from_newer_version: about.game_version.unwrap_or(0) > self.game_version,
            broken,
            files: Files {
                backend: self.backend.clone(),
                saves: Arc::clone(&self.queue.0),
            },
        }
    }

    /// The whole save in slot `slot`, if it can be read.
    fn read_whole(&self, slot: &str) -> Option<Value> {
        let singles = [SaveFormat::Json, SaveFormat::Binary].into_iter();
        let mut read = singles.filter_map(|format| {
            let bytes = self.backend.read(&slot_file(slot, format).ok()?).ok()?;
            SaveFormat::decode(&bytes).ok()
        });
        read.next()
            .or_else(|| Some(regions::read(self, slot).ok()?.save))
            .filter(|save| save["entities"].is_array())
    }

    /// Whether the save is as it was written.
    fn is_whole(&self, slot: &str) -> bool {
        let about = self.backend.read(&about_file(slot)).ok();
        let about = about.and_then(|bytes| serde_json::from_slice::<About>(&bytes).ok());
        let same = about.is_some_and(|about| {
            // A region save's manifest says nothing about its other files.
            let singles = [SaveFormat::Json, SaveFormat::Binary].into_iter();
            let mut files = singles.filter_map(|format| slot_file(slot, format).ok());
            files.any(|file| {
                let bytes = self.backend.read(&file);
                bytes.is_ok_and(|bytes| regions::hash_text(&bytes) == about.hash)
            })
        });
        same || self.read_whole(slot).is_some()
    }

    /// Whether the next frame is to be drawn once more, as a picture.
    #[cfg(feature = "window")]
    pub(crate) fn picture_wanted(&self) -> bool {
        !self.pictures.wanted.is_empty() && self.pictures.taken.is_empty()
    }

    /// The frame was drawn: its pixels are on their way.
    #[cfg(feature = "window")]
    pub(crate) fn picture_taken(&mut self) {
        self.pictures.taken = std::mem::take(&mut self.pictures.wanted);
    }

    /// The pixels came: they are scaled and written beside the game.
    #[cfg(feature = "window")]
    pub(crate) fn keep_picture(&mut self, shot: crate::render::Screenshot) {
        let pictures = std::mem::take(&mut self.pictures.taken);
        if pictures.is_empty() {
            return;
        }
        let ticket = self
            .queue
            .ticket(pictures.iter().map(|p| picture_file(&p.slot)).collect());
        let backend = self.backend.clone();
        drop(Job::spawn_on_web_page(move || {
            let png = crate::ctx::small_png(shot, PICTURE);
            ticket.wait_turn();
            let png = match png {
                Ok(png) => png,
                Err(e) => {
                    ponko_base::say!(Warn, "the picture of a save: {e}");
                    return;
                }
            };
            for picture in pictures {
                let _ = ticket.report(picture.write(&backend, &png));
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_of_a_save_that_failed_is_not_put_beside_the_older_one() {
        let dir = std::env::temp_dir().join(format!("ponko-save-pictures-{}", std::process::id()));
        let mut storage = Storage::in_folder(&dir);
        storage.set_save_note(SaveNote::text("Forest").with_picture());
        let mut save = |arrives: bool, png: &[u8]| {
            let mut about = storage.about("a");
            // A while before the next.
            about.saved_at -= u64::from(arrives) * 1000;
            storage.pictures.slot_changed("a", Some(&about));
            if arrives {
                about.write(&storage.backend, "a", b"{}").unwrap();
            }
            let picture = storage.pictures.wanted.pop().unwrap();
            picture.write(&storage.backend, png).unwrap();
            storage.backend.read("saves/a.png").unwrap()
        };
        assert_eq!(save(true, b"the forest"), b"the forest");
        assert_eq!(save(false, b"the cave"), b"the forest");
        let _ = std::fs::remove_dir_all(dir);
    }
}
