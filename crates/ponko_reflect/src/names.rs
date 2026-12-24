//! The files that handles came from.

use std::collections::HashMap;
use std::sync::Arc;

/// File names of loaded assets by handle id, and the handles by name, so
/// components are saved by file name (`"texture": "crab.png"`).
///
/// One table is shared by the world (a resource: saving and loading read
/// it) and the graphics service (which fills it in as files load, without
/// borrowing the world).
#[doc(hidden)]
pub struct Names<H>(Arc<std::sync::Mutex<NameTable<H>>>);

struct NameTable<H> {
    by_id: HashMap<u32, String>,
    by_name: HashMap<String, H>,
}

impl<H> Default for Names<H> {
    fn default() -> Self {
        Self(Arc::new(std::sync::Mutex::new(NameTable {
            by_id: HashMap::new(),
            by_name: HashMap::new(),
        })))
    }
}

impl<H> Clone for Names<H> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<H: Copy> Names<H> {
    fn table(&self) -> std::sync::MutexGuard<'_, NameTable<H>> {
        // A panic while holding the lock leaves the maps as they were.
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The file name handle `id` was loaded from.
    #[doc(hidden)]
    pub fn name(&self, id: u32) -> Option<String> {
        self.table().by_id.get(&id).cloned()
    }

    /// The handle loaded from file `name`.
    #[doc(hidden)]
    pub fn get(&self, name: &str) -> Option<H> {
        self.table().by_name.get(name).copied()
    }

    /// Names handle `id` after file `name`, unless either is taken.
    #[doc(hidden)]
    pub fn add(&self, id: u32, name: &str, handle: H) {
        let mut table = self.table();
        table.by_id.entry(id).or_insert_with(|| name.to_string());
        table.by_name.entry(name.to_string()).or_insert(handle);
    }

    /// Names handle `id` after file `name`, over what was there.
    #[doc(hidden)]
    pub fn set(&self, id: u32, name: &str, handle: H) {
        let mut table = self.table();
        table.by_id.insert(id, name.to_string());
        table.by_name.insert(name.to_string(), handle);
    }

    /// Puts `handle` in place of every named handle that `is` it.
    #[doc(hidden)]
    pub fn replace(&self, is: impl Fn(&H) -> bool, handle: H) {
        for named in self.table().by_name.values_mut().filter(|h| is(h)) {
            *named = handle;
        }
    }

    /// Forgets handle `id` (it was freed).
    #[doc(hidden)]
    pub fn remove(&self, id: u32) {
        let mut table = self.table();
        if let Some(name) = table.by_id.remove(&id) {
            table.by_name.remove(&name);
        }
    }
}
