//! Compiled Direct3D 12 bytecode by key, in memory and in a file.
//!
//! A key is the 128-bit hash of everything DXC is given (the HLSL wgpu
//! would generate, the entry point, the profile and the arguments). A
//! store holds the bytecode of one compiler setup ([`Store::salt`]: the
//! engine and DXC versions, the adapter and driver, the shader model and
//! the arguments' switches); the file says which setup it was written
//! for, and a file of another one is not loaded (it is replaced on save).
//!
//! File layout (little-endian): `MAGIC`, format version (u32), salt
//! (u128), entry count (u32); per entry its key (u128), the launches it
//! went unused (u16) and its length (u32) followed by the bytecode; at
//! the end the xxh3-128 of everything before. A file that is short,
//! damaged or of another setup is ignored, never trusted: the shaders it
//! would have held are compiled again.

// The file half (open, save) is reached through `Graphics::open_pipeline_cache`,
// which only the `3d` feature has.
#![cfg_attr(not(feature = "3d"), allow(dead_code))]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};

const MAGIC: &[u8; 8] = b"PONKOD3D";
const FORMAT: u32 = 1;
/// An entry not used for this many launches in a row is dropped on save.
const MAX_UNUSED_LAUNCHES: u16 = 8;
/// The most bytecode written to the file; least recently used entries go first.
pub(super) const MAX_FILE_BYTES: usize = 256 << 20;
/// A file larger than this is not read.
const MAX_READ_BYTES: u64 = 2 * MAX_FILE_BYTES as u64;

/// One shader's bytecode, or why it couldn't be made (compiled at most
/// once per key while the store lives: other threads wait for it).
type Slot = Arc<OnceLock<Option<Arc<[u8]>>>>;

struct Entry {
    slot: Slot,
    /// Launches in a row it went unused, as read from the file; 0 once used.
    unused: u16,
    used: bool,
}

#[doc(hidden)]
pub struct Store {
    pub salt: u128,
    entries: RwLock<HashMap<u128, Entry>>,
    /// The file it was opened from and is saved to.
    file: Mutex<Option<PathBuf>>,
    pub stats: Stats,
}

/// What the store did since it was made.
#[derive(Default)]
#[doc(hidden)]
pub struct Stats {
    pub hits: AtomicU64,
    pub compiles: AtomicU64,
    pub compile_ns: AtomicU64,
    pub failures: AtomicU64,
}

impl Store {
    pub fn new(salt: u128) -> Self {
        Self {
            salt,
            entries: RwLock::default(),
            file: Mutex::default(),
            stats: Stats::default(),
        }
    }

    /// The bytecode for `key`, made by `compile` if no thread made it yet
    /// (the others wait for that one). `None` when `compile` failed.
    pub fn get_or_compile(&self, key: u128, compile: impl FnOnce() -> Option<Vec<u8>>) -> Option<Arc<[u8]>> {
        let slot = {
            let entries = self.entries.read().unwrap_or_else(PoisonError::into_inner);
            entries.get(&key).map(|e| e.slot.clone())
        };
        let slot = match slot {
            Some(slot) => slot,
            None => {
                let mut entries = self.entries.write().unwrap_or_else(PoisonError::into_inner);
                entries
                    .entry(key)
                    .or_insert_with(|| Entry {
                        slot: Slot::default(),
                        unused: 0,
                        used: false,
                    })
                    .slot
                    .clone()
            }
        };
        let mut compiled = false;
        let bytes = slot
            .get_or_init(|| {
                compiled = true;
                let start = std::time::Instant::now();
                let made = compile().map(Arc::from);
                let ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
                self.stats.compile_ns.fetch_add(ns, Ordering::Relaxed);
                if made.is_some() {
                    self.stats.compiles.fetch_add(1, Ordering::Relaxed);
                } else {
                    self.stats.failures.fetch_add(1, Ordering::Relaxed);
                }
                made
            })
            .clone();
        if !compiled && bytes.is_some() {
            self.stats.hits.fetch_add(1, Ordering::Relaxed);
        }
        if bytes.is_some() {
            let mut entries = self.entries.write().unwrap_or_else(PoisonError::into_inner);
            if let Some(e) = entries.get_mut(&key)
                && !e.used
            {
                e.used = true;
                e.unused = 0;
            }
        }
        bytes
    }

    /// Whether `key` is held or being compiled (a lookup would not compile it).
    pub fn holds(&self, key: u128) -> bool {
        self.entries
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(&key)
    }

    /// Forgets `key`'s bytecode (the GPU refused it): compiled again next
    /// time, and not saved.
    pub fn forget(&self, key: u128) {
        self.entries
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&key);
    }

    /// Flips a byte in the middle of every bytecode held (tests).
    #[cfg(all(any(test, feature = "test-support"), feature = "3d"))]
    pub fn damage_all(&self) {
        let mut entries = self.entries.write().unwrap_or_else(PoisonError::into_inner);
        for entry in entries.values_mut() {
            if let Some(Some(code)) = entry.slot.get() {
                let mut bad = code.to_vec();
                let mid = bad.len() / 2;
                bad[mid] ^= 0x5a;
                entry.slot = Arc::new(OnceLock::from(Some(Arc::from(bad))));
            }
        }
    }

    /// Entries held (made or loaded).
    pub fn len(&self) -> usize {
        self.entries.read().unwrap_or_else(PoisonError::into_inner).len()
    }

    /// Loads `path` (if it is a whole file of this setup) and saves there
    /// from now on. Returns the bytes loaded, `None` when nothing was.
    pub fn open(&self, path: &Path) -> Option<usize> {
        *self.file.lock().unwrap_or_else(PoisonError::into_inner) = Some(path.to_path_buf());
        let size = std::fs::metadata(path).ok()?.len();
        if size > MAX_READ_BYTES {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        let loaded = parse(&bytes, self.salt)?;
        let mut entries = self.entries.write().unwrap_or_else(PoisonError::into_inner);
        for (key, unused, code) in loaded {
            entries.entry(key).or_insert_with(|| Entry {
                slot: Arc::new(OnceLock::from(Some(Arc::from(code)))),
                unused,
                used: false,
            });
        }
        Some(bytes.len())
    }

    /// Writes the store to the file it was opened from (a new file renamed
    /// over the old one); returns the bytes written, 0 without a file.
    pub fn save(&self) -> std::io::Result<usize> {
        let Some(path) = self.file.lock().unwrap_or_else(PoisonError::into_inner).clone() else {
            return Ok(0);
        };
        let bytes = {
            let entries = self.entries.read().unwrap_or_else(PoisonError::into_inner);
            let mut kept: Vec<(u128, u16, Arc<[u8]>)> = entries
                .iter()
                .filter_map(|(&key, e)| {
                    let code = e.slot.get()?.clone()?;
                    let unused = if e.used { 0 } else { e.unused.saturating_add(1) };
                    (unused <= MAX_UNUSED_LAUNCHES).then_some((key, unused, code))
                })
                .collect();
            // Recently used first, then by key: the same file for the same entries.
            kept.sort_by_key(|&(key, unused, _)| (unused, key));
            let mut total = 0usize;
            kept.retain(|(_, _, code)| {
                total += code.len();
                total <= MAX_FILE_BYTES
            });
            serialize(self.salt, &kept)
        };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temp = path.with_extension("new");
        std::fs::write(&temp, &bytes)?;
        std::fs::rename(&temp, &path)?;
        Ok(bytes.len())
    }
}

fn serialize(salt: u128, entries: &[(u128, u16, Arc<[u8]>)]) -> Vec<u8> {
    let size: usize = entries.iter().map(|(_, _, c)| 22 + c.len()).sum();
    let mut out = Vec::with_capacity(MAGIC.len() + 24 + size + 16);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT.to_le_bytes());
    out.extend_from_slice(&salt.to_le_bytes());
    out.extend_from_slice(&u32::try_from(entries.len()).unwrap_or(u32::MAX).to_le_bytes());
    for (key, unused, code) in entries {
        out.extend_from_slice(&key.to_le_bytes());
        out.extend_from_slice(&unused.to_le_bytes());
        out.extend_from_slice(&u32::try_from(code.len()).unwrap_or(u32::MAX).to_le_bytes());
        out.extend_from_slice(code);
    }
    let sum = xxhash_rust::xxh3::xxh3_128(&out);
    out.extend_from_slice(&sum.to_le_bytes());
    out
}

/// The entries of a whole, undamaged file written for `salt`.
fn parse(bytes: &[u8], salt: u128) -> Option<Vec<(u128, u16, Vec<u8>)>> {
    let body_len = bytes.len().checked_sub(16)?;
    let (body, sum) = bytes.split_at(body_len);
    if u128::from_le_bytes(sum.try_into().ok()?) != xxhash_rust::xxh3::xxh3_128(body) {
        return None;
    }
    let mut r = Reader(body);
    if r.take(MAGIC.len())? != MAGIC || r.u32()? != FORMAT || r.u128()? != salt {
        return None;
    }
    let count = r.u32()? as usize;
    let mut entries = Vec::with_capacity(count.min(body.len() / 22));
    for _ in 0..count {
        let key = r.u128()?;
        let unused = u16::from_le_bytes(r.take(2)?.try_into().ok()?);
        let len = r.u32()? as usize;
        let code = r.take(len)?;
        if code.is_empty() {
            return None;
        }
        entries.push((key, unused, code.to_vec()));
    }
    r.0.is_empty().then_some(entries)
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if n > self.0.len() {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(head)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u128(&mut self) -> Option<u128> {
        Some(u128::from_le_bytes(self.take(16)?.try_into().ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ponko-dx12-store-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("shaders.bin")
    }

    #[test]
    fn a_saved_store_is_loaded_by_the_next_and_compiles_nothing() {
        let path = temp_file("roundtrip");
        let a = Store::new(7);
        assert_eq!(a.open(&path), None, "no file yet");
        assert!(a.get_or_compile(1, || Some(vec![1, 2, 3])).is_some());
        assert!(a.get_or_compile(2, || Some(vec![4; 100])).is_some());
        assert!(a.get_or_compile(3, || None).is_none(), "a failed compile is not kept");
        assert!(a.save().expect("saved") > 0);

        let b = Store::new(7);
        assert!(b.open(&path).is_some());
        let code = b.get_or_compile(2, || panic!("loaded entries are not compiled again"));
        assert_eq!(code.as_deref(), Some(&[4u8; 100][..]));
        assert_eq!(b.stats.compiles.load(Ordering::Relaxed), 0);
        assert_eq!(b.stats.hits.load(Ordering::Relaxed), 1);

        let other = Store::new(8);
        assert_eq!(other.open(&path), None, "a file of another setup is not loaded");
        let _ = std::fs::remove_dir_all(path.parent().expect("dir"));
    }

    #[test]
    fn a_damaged_or_cut_file_loads_nothing() {
        let path = temp_file("damaged");
        let a = Store::new(1);
        a.open(&path);
        a.get_or_compile(5, || Some(vec![9; 64]));
        a.save().expect("saved");
        let whole = std::fs::read(&path).expect("file");
        for cut in [0, 7, 20, whole.len() / 2, whole.len() - 1] {
            std::fs::write(&path, &whole[..cut]).expect("write");
            assert_eq!(Store::new(1).open(&path), None, "cut at {cut}");
        }
        let mut flipped = whole.clone();
        flipped[whole.len() / 2] ^= 0x40;
        std::fs::write(&path, &flipped).expect("write");
        assert_eq!(Store::new(1).open(&path), None, "a flipped bit");
        std::fs::write(&path, &whole).expect("write");
        assert!(Store::new(1).open(&path).is_some(), "the whole file still loads");
        let _ = std::fs::remove_dir_all(path.parent().expect("dir"));
    }

    #[test]
    fn entries_unused_for_many_launches_are_dropped() {
        let path = temp_file("aging");
        let first = Store::new(3);
        first.open(&path);
        first.get_or_compile(10, || Some(vec![1; 8]));
        first.save().expect("saved");
        for launch in 1..=MAX_UNUSED_LAUNCHES as usize + 1 {
            let store = Store::new(3);
            store.open(&path);
            store.get_or_compile(20, || Some(vec![2; 8]));
            store.save().expect("saved");
            let kept = Store::new(3);
            kept.open(&path);
            let has_old = kept.get_or_compile(10, || None).is_some();
            assert_eq!(
                has_old,
                launch <= MAX_UNUSED_LAUNCHES as usize,
                "after {launch} unused launches"
            );
        }
        let _ = std::fs::remove_dir_all(path.parent().expect("dir"));
    }

    #[test]
    fn one_thread_compiles_a_key_while_the_others_wait() {
        let store = Store::new(0);
        let calls = AtomicU64::new(0);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    store.get_or_compile(42, || {
                        calls.fetch_add(1, Ordering::Relaxed);
                        std::thread::sleep(std::time::Duration::from_millis(20));
                        Some(vec![1])
                    })
                });
            }
        });
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }
}
