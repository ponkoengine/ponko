//! Region saves ([`Ctx::save_world_by_region`](crate::ctx::Ctx::save_world_by_region)): a world saved as one
//! file per region and per section, with a manifest naming them, so an
//! autosave of a large world where little changed writes little.
//!
//! # Files
//!
//! A slot `s` is the folder `saves/s.regions/`:
//!
//! | File | What |
//! |---|---|
//! | `manifest.json` | the regions and sections, their files and hashes |
//! | `g-<hash>.<ext>` | the entities without a [`SaveRegion`], and the reflected resources |
//! | `r<key>-<hash>.<ext>` | the entities of region `key` |
//! | `s-<name>-<hash>.bin` | the bytes of section `name` |
//!
//! Each region file is a world save of its own (in the storage's
//! [`SaveFormat`]); `<hash>` is a hash of its content, so a region that
//! didn't change since the last save has a file of that name already and is
//! not written again. A save writes the files that are missing, then the
//! manifest (safely: the old one or the new one, never half of one), then
//! deletes the files the new manifest doesn't name. A crash before the
//! manifest is written leaves the old manifest, whose files are all still
//! there: the slot loads as it was saved before.
//!
//! A region save replaces the slot's single file, and the other way round.
//! The new save is written before the old one goes, so a crash can leave
//! both. To tell which is newer, the manifest names the single files it is
//! about to replace by their hash (`"replaces"`), until they are gone: a
//! single file it doesn't name was written after it.

use std::sync::Arc;

use ponko_ecs::{Component, World};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Backend, Crash, SLOTS, Storage, check_name};
use crate::error::{Error, ErrorKind};
use crate::reflect::SaveFormat;
use crate::streaming::Job;

/// The region an entity is saved in by
/// [`Ctx::save_world_by_region`](crate::ctx::Ctx::save_world_by_region): a key
/// of the game's choosing, such as a map chunk's coordinates packed into a
/// number.
///
/// Entities without one are saved with the world's resources. Reflected in
/// every game (as `"SaveRegion"`), so it is saved with the entity and the
/// entity stays in its region after a load.
///
/// ```
/// use ponko::storage::SaveRegion;
/// /// Chunk (x, y) of a map as a region key.
/// fn chunk(x: i32, y: i32) -> SaveRegion {
///     SaveRegion(u64::from(x as u32) << 32 | u64::from(y as u32))
/// }
/// assert_ne!(chunk(1, 0), chunk(0, 1));
/// ```
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SaveRegion(pub u64);

/// The work that writes a [`SaveSection`]'s bytes, made at the capture and
/// run later on another thread.
pub type SectionWriter = Box<dyn FnOnce(&mut Vec<u8>) + Send>;

/// Large state a game keeps outside the ECS (in a resource, or behind a
/// shared handle), saved by [`Ctx::save_world_by_region`](crate::ctx::Ctx::save_world_by_region) in the same
/// capture as the world: taken at the same moment, written on another
/// thread, skipped when its bytes didn't change. Give it with
/// [`Storage::add_save_section`].
///
/// [`capture`](Self::capture) runs on the game thread and should only copy
/// (clone an `Arc` of immutable data, copy a `Vec`); the work it returns
/// encodes the copy on a job thread. [`restore`](Self::restore) runs when
/// the slot is loaded ([`Ctx::load_world`](crate::ctx::Ctx::load_world)),
/// after the world is.
///
/// ```
/// use ponko::prelude::*;
/// use ponko::storage::{SaveSection, SectionWriter};
///
/// /// Terrain heights a game keeps in a resource.
/// #[derive(Clone)]
/// struct Heights(std::sync::Arc<Vec<f32>>);
///
/// struct HeightsSection;
///
/// impl SaveSection for HeightsSection {
///     fn capture(&self, world: &World) -> SectionWriter {
///         let heights = world.resource::<Heights>().0.clone(); // an Arc: no copy
///         Box::new(move |out| {
///             for h in heights.iter() {
///                 out.extend_from_slice(&h.to_le_bytes());
///             }
///         })
///     }
///     fn restore(&self, world: &mut World, bytes: &[u8]) -> Result<(), Error> {
///         let heights = bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
///         world.insert_resource(Heights(std::sync::Arc::new(heights)));
///         Ok(())
///     }
/// }
/// # let mut storage = ponko::storage::Storage::in_folder(std::env::temp_dir());
/// # storage.add_save_section("heights", HeightsSection).unwrap();
/// ```
pub trait SaveSection: Send + Sync + 'static {
    /// On the game thread, at the save: a quick copy of the state, as the
    /// work that appends its bytes to `out` later, on another thread.
    fn capture(&self, world: &World) -> SectionWriter;

    /// When the slot is loaded, after the world: puts the state back from
    /// the bytes the captured work wrote.
    ///
    /// # Errors
    ///
    /// Whatever the game finds wrong with `bytes`; loading the slot fails
    /// with it.
    fn restore(&self, world: &mut World, bytes: &[u8]) -> Result<(), crate::error::Error>;
}

/// What a [`Ctx::save_world_by_region`](crate::ctx::Ctx::save_world_by_region) wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct RegionSaveStats {
    /// Regions in the save, the one without a key (entities without a
    /// [`SaveRegion`], and the resources) included.
    pub regions: usize,
    /// Regions written: those that changed since the slot was last saved.
    pub regions_written: usize,
    /// Sections in the save.
    pub sections: usize,
    /// Sections written.
    pub sections_written: usize,
    /// Bytes written, the manifest included (it isn't written when nothing
    /// changed, the simulation clock included).
    pub bytes_written: u64,
}

/// The sections a storage saves, by name.
#[derive(Default, Clone)]
pub(super) struct Sections(pub(super) Vec<(String, Arc<dyn SaveSection>)>);

impl std::fmt::Debug for Sections {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.0.iter().map(|(n, _)| n)).finish()
    }
}

const MANIFEST_FORMAT: &str = "ponko-world-regions";
const MANIFEST_VERSION: u64 = 1;
pub(super) const MANIFEST: &str = "manifest.json";
const FOLDER: &str = ".regions";

/// The folder of region slot `slot`, with its trailing `/`.
pub(super) fn folder(slot: &str) -> String {
    format!("{SLOTS}{slot}{FOLDER}/")
}

/// The manifest of region slot `slot`.
pub(super) fn manifest_file(slot: &str) -> String {
    format!("{SLOTS}{slot}{FOLDER}/{MANIFEST}")
}

/// Whether slot `slot` is a region save (its manifest is there), once the
/// saves of it on their way are written.
pub(super) fn is_region_slot(storage: &Storage, slot: &str) -> bool {
    let folder = folder(slot);
    storage.queue.wait_for(|n| n == folder);
    storage.exists(&format!("{folder}{MANIFEST}"))
}

/// The slot whose region folder holds `name` (a file name from
/// [`Storage::list`]), if it is a region slot's manifest.
pub(super) fn slot_of(name: &str) -> Option<&str> {
    let rest = name.strip_prefix(SLOTS)?;
    let (slot, file) = rest.split_once('/')?;
    (file == MANIFEST).then_some(slot.strip_suffix(FOLDER)?)
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    format: String,
    version: u64,
    regions: Vec<Entry>,
    #[serde(default)]
    sections: Vec<Entry>,
    /// Hashes of the single files this save replaces, while they may still
    /// be there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    replaces: Vec<String>,
    /// The clock and the players at the save. Here and not in the regions'
    /// files, which don't change when only these do.
    #[serde(flatten)]
    beside: super::Beside,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    /// The region's key (`None`: no key), or the section's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    file: String,
    /// Entities in a region.
    #[serde(default)]
    entities: usize,
}

/// A 64-bit hash of `bytes` (FNV-1a on words, then a SplitMix finish): names
/// a region file by its content.
fn content_hash(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ bytes.len() as u64;
    let (words, rest) = bytes.as_chunks::<8>();
    for w in words {
        h = (h ^ u64::from_le_bytes(*w)).wrapping_mul(0x0000_0100_0000_01b3);
        h ^= h >> 29;
    }
    let mut last = [0u8; 8];
    last[..rest.len()].copy_from_slice(rest);
    h = (h ^ u64::from_le_bytes(last)).wrapping_mul(0x0000_0100_0000_01b3);
    h = (h ^ (h >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

/// A world save of the entities `entities` and, for the region without a
/// key, the resources and versions of `whole`.
fn region_save(whole: &Value, entities: Vec<Value>, global: bool) -> Value {
    let mut save = serde_json::Map::new();
    for (k, v) in whole.as_object().into_iter().flatten() {
        match k.as_str() {
            "entities" => {}
            "resources" | "not_saved" if !global => {}
            _ => {
                save.insert(k.clone(), v.clone());
            }
        }
    }
    save.insert("entities".into(), Value::Array(entities));
    Value::Object(save)
}

/// What a region save writes, made on its job from the capture.
struct RegionSave {
    sections: Vec<(String, SectionWriter)>,
    format: SaveFormat,
    backend: Backend,
    folder: String,
    /// The slot's single files (`saves/<slot>.json` and `.save`), older
    /// than the region save once it is written.
    singles: [String; 2],
    beside: super::Beside,
    about: super::slots::About,
    slot: String,
    /// Tests: fail after writing this many files, as a crash would.
    crash_after: Option<usize>,
}

fn write_files(whole: &Value, work: RegionSave) -> Result<RegionSaveStats, Error> {
    let RegionSave {
        sections,
        format,
        backend,
        folder,
        singles,
        beside,
        about,
        slot,
        crash_after,
    } = work;
    let (backend, folder) = (&backend, folder.as_str());
    // The entities by region, the ones without a key first.
    let mut by_region: std::collections::BTreeMap<Option<u64>, Vec<Value>> = Default::default();
    by_region.insert(None, Vec::new());
    for e in whole["entities"].as_array().into_iter().flatten() {
        let key = e["components"]["SaveRegion"].as_u64();
        by_region.entry(key).or_default().push(e.clone());
    }
    let mut stats = RegionSaveStats::default();
    let mut written = 0usize;
    let mut write = |name: &str, bytes: &[u8], stats: &mut RegionSaveStats| -> Result<bool, Error> {
        if backend.exists(name) {
            return Ok(false);
        }
        if crash_after.is_some_and(|n| written >= n) {
            return Err(Error::new(ErrorKind::Io, "simulated crash between region writes"));
        }
        backend.write(name, bytes, Crash::Never)?;
        written += 1;
        stats.bytes_written += bytes.len() as u64;
        Ok(true)
    };
    let mut manifest = Manifest {
        format: MANIFEST_FORMAT.into(),
        version: MANIFEST_VERSION,
        regions: Vec::with_capacity(by_region.len()),
        sections: Vec::with_capacity(sections.len()),
        replaces: Vec::new(),
        beside,
    };
    for (key, entities) in by_region {
        let count = entities.len();
        let bytes = format.encode(&region_save(whole, entities, key.is_none()));
        let hash = content_hash(&bytes);
        let file = match key {
            None => format!("g-{hash:016x}.{}", format.extension()),
            Some(k) => format!("r{k:016x}-{hash:016x}.{}", format.extension()),
        };
        stats.regions += 1;
        if write(&format!("{folder}{file}"), &bytes, &mut stats)? {
            stats.regions_written += 1;
        }
        manifest.regions.push(Entry {
            key,
            name: None,
            file,
            entities: count,
        });
    }
    let mut bytes = Vec::new();
    for (name, writer) in sections {
        bytes.clear();
        writer(&mut bytes);
        let file = format!("s-{name}-{:016x}.bin", content_hash(&bytes));
        stats.sections += 1;
        if write(&format!("{folder}{file}"), &bytes, &mut stats)? {
            stats.sections_written += 1;
        }
        manifest.sections.push(Entry {
            key: None,
            name: Some(name),
            file,
            entities: 0,
        });
    }
    if crash_after.is_some_and(|n| written >= n) {
        return Err(Error::new(ErrorKind::Io, "simulated crash before the manifest"));
    }
    for single in &singles {
        if backend.exists(single) {
            manifest.replaces.push(hash_text(&backend.read(single)?));
        }
    }
    let manifest_name = format!("{folder}{MANIFEST}");
    let write_manifest = |manifest: &Manifest, stats: &mut RegionSaveStats| -> Result<(), Error> {
        let text = serde_json::to_vec_pretty(manifest).map_err(Error::from)?;
        // Nothing changed: nothing is written.
        if backend.read(&manifest_name).ok().as_deref() != Some(&text[..]) {
            backend.write(&manifest_name, &text, Crash::Never)?;
            stats.bytes_written += text.len() as u64;
        }
        Ok(())
    };
    write_manifest(&manifest, &mut stats)?;
    // Files of earlier saves the manifest no longer names.
    let keep: std::collections::HashSet<&str> = manifest
        .regions
        .iter()
        .chain(&manifest.sections)
        .map(|e| e.file.as_str())
        .chain([MANIFEST])
        .collect();
    for name in backend.names_in(folder)? {
        // The manifest's backup stays: the save before this one.
        if !keep.contains(name.as_str()) && name != format!("{MANIFEST}{}", super::BACKUP) {
            backend.delete(&format!("{folder}{name}"))?;
        }
    }
    for single in &singles {
        backend.delete(single)?;
    }
    if !manifest.replaces.is_empty() {
        manifest.replaces.clear();
        write_manifest(&manifest, &mut stats)?;
    }
    about.of(whole).write(backend, &slot, &backend.read(&manifest_name)?)?;
    Ok(stats)
}

pub(super) fn hash_text(bytes: &[u8]) -> String {
    format!("{:016x}", content_hash(bytes))
}

/// How errors name region slot `slot`.
pub(super) fn describe(slot: &str) -> String {
    format!("save slot {slot:?} ({})", folder(slot))
}

/// Whether region slot `slot` was saved after its single file `single`,
/// which is there too: its manifest says it replaces that very file.
pub(super) fn is_newer(storage: &Storage, slot: &str, single: &str) -> bool {
    let manifest = storage.read_json::<Manifest>(&format!("{}{MANIFEST}", folder(slot)));
    let hash = storage.read_raw(single).map(|bytes| hash_text(&bytes));
    matches!((manifest, hash), (Ok(m), Ok(h)) if m.replaces.contains(&h))
}

/// A region slot read back: the world save of all its regions together,
/// and its sections' bytes by name.
pub(super) struct Loaded {
    pub(super) save: Value,
    pub(super) sections: Vec<(String, Vec<u8>)>,
}

/// Reads region slot `slot` (its manifest and every file it names).
pub(super) fn read(storage: &Storage, slot: &str) -> Result<Loaded, Error> {
    read_files(storage, slot).map_err(|e| e.context(describe(slot)))
}

fn read_files(storage: &Storage, slot: &str) -> Result<Loaded, Error> {
    let folder = folder(slot);
    storage.queue.wait_for(|n| n == folder);
    let manifest_name = format!("{folder}{MANIFEST}");
    let manifest: Manifest = storage.read_json(&manifest_name)?;
    if manifest.format != MANIFEST_FORMAT || manifest.version != MANIFEST_VERSION {
        return Err(Error::new(
            ErrorKind::Decode,
            format!(
                "{manifest_name} is not a region save this engine reads (format {:?}, version {})",
                manifest.format, manifest.version
            ),
        )
        .with_path(&manifest_name));
    }
    let mut save: Option<Value> = None;
    let mut entities = Vec::new();
    for entry in &manifest.regions {
        let name = format!("{folder}{}", entry.file);
        let part = SaveFormat::decode(&storage.read_raw(&name)?).map_err(|e| e.context(&name).with_path(&name))?;
        let Value::Object(mut part) = part else {
            return Err(Error::new(ErrorKind::Decode, format!("{name} is not a world save")).with_path(&name));
        };
        if let Some(Value::Array(list)) = part.remove("entities") {
            entities.extend(list);
        }
        if entry.key.is_none() {
            save = Some(Value::Object(part));
        }
    }
    let mut save = save.ok_or_else(|| {
        Error::new(
            ErrorKind::Decode,
            format!("{manifest_name} names no region without a key"),
        )
        .with_path(&manifest_name)
    })?;
    entities.sort_by_key(|e| e["entity"].as_u64());
    save["entities"] = Value::Array(entities);
    manifest.beside.put(&mut save);
    let mut sections = Vec::with_capacity(manifest.sections.len());
    for entry in manifest.sections {
        let name = format!("{folder}{}", entry.file);
        let bytes = storage.read_raw(&name)?;
        sections.push((entry.name.unwrap_or_default(), bytes));
    }
    Ok(Loaded { save, sections })
}

/// Checks a section name: it becomes part of a file name.
pub(super) fn check_section_name(name: &str) -> Result<(), Error> {
    let fits = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if fits {
        check_name(name)
    } else {
        Err(Error::new(
            ErrorKind::Invalid,
            format!("save section name {name:?}: use 1 to 64 letters, digits, '_' and '-'"),
        ))
    }
}

/// Starts a region save of `world` into `slot` (see
/// [`Ctx::save_world_by_region`](crate::ctx::Ctx::save_world_by_region)), failing after `crash_after` files
/// in tests.
pub(super) fn start(
    storage: &mut Storage,
    world: &World,
    slot: &str,
    crash_after: Option<usize>,
) -> Result<Job<Result<RegionSaveStats, Error>>, Error> {
    let singles = storage.slot_files(slot).map(|(a, b)| [a, b])?;
    let folder = folder(slot);
    check_name(&format!("{folder}{MANIFEST}"))?;
    if !storage.is_available() {
        return Err(super::off(&folder));
    }
    let mut capture = super::lock_spare(&storage.spare).take().unwrap_or_default();
    capture.capture(world);
    let sections = storage
        .sections
        .0
        .iter()
        .map(|(name, s)| (name.clone(), s.capture(world)))
        .collect();
    let work = RegionSave {
        sections,
        format: storage.format,
        backend: storage.backend.clone(),
        singles: singles.clone(),
        folder: folder.clone(),
        beside: storage.beside.clone(),
        about: storage.about(slot),
        slot: slot.to_string(),
        crash_after,
    };
    let [a, b] = singles;
    let [about, picture] = super::slots::beside(slot);
    let ticket = storage.queue.ticket(vec![folder, a, b, about, picture]);
    let spare = Arc::clone(&storage.spare);
    Ok(Job::spawn_on_web_page(move || {
        let whole = capture.save();
        *super::lock_spare(&spare) = Some(capture);
        ticket.wait_turn();
        let slot = format!("{}{MANIFEST}", work.folder);
        let backend = work.backend.clone();
        ticket.report(match whole {
            Ok(whole) => backend.batch(&slot, || write_files(&whole, work)),
            Err(e) => Err(e.into()),
        })
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reflect::WorldReflect;

    #[derive(Component, Clone, Serialize, Deserialize)]
    struct Health(i32);

    fn world(base: i32) -> World {
        let mut w = World::new();
        w.reflect::<Health>();
        w.reflect::<SaveRegion>();
        for i in 0..40 {
            w.spawn((Health(base + i), SaveRegion((i % 4) as u64)));
        }
        w
    }

    /// The healths in the slot, sorted.
    fn healths(storage: &Storage) -> Vec<i64> {
        let loaded = read(storage, "s").unwrap();
        let mut h: Vec<i64> = loaded.save["entities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["components"]["Health"].as_i64().unwrap())
            .collect();
        h.sort_unstable();
        h
    }

    #[test]
    fn a_crash_between_region_writes_leaves_the_slot_as_it_was() {
        let dir = std::env::temp_dir().join(format!("ponko-regions-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut storage = Storage::in_folder(&dir);
        let old = world(0);
        start(&mut storage, &old, "s", None).unwrap().wait().unwrap();
        let before = healths(&storage);
        // Every keyed region changes (the one without a key holds nothing
        // and stays): the save stops after 1, 2 and 3 of its 4 files, and
        // after all 4, before the manifest.
        // (Each attempt saves other values: files a crashed save wrote are
        // complete, and a later save with the same content uses them.)
        for crash_after in 1..=4 {
            let new = world(1000 * crash_after as i32);
            let err = start(&mut storage, &new, "s", Some(crash_after))
                .unwrap()
                .wait()
                .unwrap_err();
            assert!(err.to_string().contains("simulated crash"), "{err}");
            assert_eq!(healths(&storage), before, "after {crash_after} files");
        }
        // The next save that gets through is the new world, and the files of
        // the old one and of the crashed saves are gone.
        start(&mut storage, &world(100), "s", None).unwrap().wait().unwrap();
        let after = healths(&storage);
        assert_eq!(after, (100..140).collect::<Vec<i64>>());
        let left = storage.backend.names_in(&folder("s")).unwrap();
        assert_eq!(left.len(), 7, "manifest, backup, 5 files: {left:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_region_slot_saved_twice_is_deleted_whole() {
        let dir = std::env::temp_dir().join(format!("ponko-regions-delete-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut storage = Storage::in_folder(&dir);
        for base in [0, 100] {
            start(&mut storage, &world(base), "s", None).unwrap().wait().unwrap();
        }
        // Left by a write that was cut off.
        std::fs::write(dir.join("saves/s.regions/manifest.json.tmp"), "{").unwrap();
        std::fs::write(dir.join("saves/s.regions/r1.json.tmp"), "{").unwrap();
        storage.delete_world("s").unwrap();
        assert!(storage.world_slots().unwrap().is_empty());
        assert_eq!(storage.backend.names_in(&folder("s")).unwrap(), Vec::<String>::new());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn with_both_kinds_of_save_in_a_slot_the_newer_one_that_reads_loads() {
        let dir = std::env::temp_dir().join(format!("ponko-regions-both-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ctx = crate::ctx::Ctx::new(1.0 / 60.0, glam::Vec2::new(8.0, 8.0));
        ctx.world = world(0);
        ctx.storage = Storage::in_folder(&dir);
        let first = |ctx: &mut crate::ctx::Ctx| {
            ctx.load_world("s").unwrap();
            ctx.world.query::<&Health>().iter().map(|h| h.0).min().unwrap()
        };
        let single = dir.join("saves/s.json");
        let regions = dir.join("saves/s.regions");
        let files = |ctx: &crate::ctx::Ctx| -> Vec<(std::path::PathBuf, Vec<u8>)> {
            let names = ctx.storage.backend.names_in(&folder("s")).unwrap();
            let read = |n: &String| (regions.join(n), std::fs::read(regions.join(n)).unwrap());
            names.iter().map(read).collect()
        };

        // Region save 0, then single save 100, cut off before the region
        // files went: 100 is newer, also when a region file is gone.
        start(&mut ctx.storage, &world(0), "s", None).unwrap().wait().unwrap();
        let old = files(&ctx);
        ctx.storage.save_world_now(&world(100), "s").unwrap();
        for (path, bytes) in &old {
            std::fs::write(path, bytes).unwrap();
        }
        assert_eq!(first(&mut ctx), 100);
        let part = old.iter().find(|(p, _)| p.to_string_lossy().contains("r0")).unwrap();
        std::fs::remove_file(&part.0).unwrap();
        assert_eq!(first(&mut ctx), 100);

        // Single save 100, then region save 200, cut off before the single
        // file went: 200 is newer, unless one of its files is gone.
        let text = std::fs::read(&single).unwrap();
        start(&mut ctx.storage, &world(200), "s", None).unwrap().wait().unwrap();
        assert!(!single.exists());
        std::fs::write(&single, text).unwrap();
        // The manifest as it was before the single file was removed.
        std::fs::rename(regions.join("manifest.json.bak"), regions.join("manifest.json")).unwrap();
        assert_eq!(first(&mut ctx), 200);
        let part = files(&ctx)
            .into_iter()
            .find(|(p, _)| p.to_string_lossy().contains("r0"))
            .unwrap();
        std::fs::remove_file(&part.0).unwrap();
        assert_eq!(first(&mut ctx), 100);
        let _ = std::fs::remove_dir_all(dir);
    }
}
