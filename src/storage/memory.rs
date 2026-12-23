//! The web build's files in memory: what the game reads, and which writes
//! the browser hasn't settled yet.

use std::collections::BTreeMap;

use super::BACKUP;

/// One change to store: a file's new bytes, or its removal.
#[derive(Debug, PartialEq)]
pub(crate) enum Change {
    Put(String, Vec<u8>),
    Remove(String),
}

/// What changed keys held before (`None`: nothing).
type Before = BTreeMap<String, Option<Vec<u8>>>;

/// Files kept in memory with the same rules as the folder: a write keeps the
/// old bytes as the backup. The web build's copy of its browser storage.
///
/// Changes gather until [`commit`](Self::commit) hands them over to be stored
/// together. The bytes they replaced are kept until the browser
/// [settled](Self::stored) them, so rejected ones can be
/// [taken back](Self::rejected).
#[derive(Debug, Default)]
pub(crate) struct MemoryFiles {
    files: BTreeMap<String, Vec<u8>>,
    /// Changes not handed over yet, and what they replaced.
    changes: Vec<Change>,
    before: Before,
    /// What each unsettled transaction replaced, oldest first.
    unsettled: Vec<(u64, Before)>,
    next: u64,
}

impl MemoryFiles {
    /// Adds a file as it is stored already.
    pub(crate) fn insert(&mut self, name: String, bytes: Vec<u8>) {
        self.files.insert(name, bytes);
    }

    pub(crate) fn get(&self, name: &str) -> Option<Vec<u8>> {
        self.files.get(name).cloned()
    }

    pub(crate) fn names(&self) -> Vec<String> {
        self.files.keys().cloned().collect()
    }

    /// Writes `name`, keeping the old bytes as its backup.
    pub(crate) fn write(&mut self, name: &str, bytes: &[u8]) {
        if let Some(old) = self.files.get(name).cloned() {
            self.set(format!("{name}{BACKUP}"), Some(old));
        }
        self.set(name.to_string(), Some(bytes.to_vec()));
    }

    /// Removes `name` and its backup.
    pub(crate) fn delete(&mut self, name: &str) {
        self.set(format!("{name}{BACKUP}"), None);
        self.set(name.to_string(), None);
    }

    fn set(&mut self, name: String, bytes: Option<Vec<u8>>) {
        let old = match &bytes {
            Some(bytes) => self.files.insert(name.clone(), bytes.clone()),
            None => self.files.remove(&name),
        };
        if old.is_none() && bytes.is_none() {
            return;
        }
        self.before.entry(name.clone()).or_insert(old);
        self.changes.push(match bytes {
            Some(bytes) => Change::Put(name, bytes),
            None => Change::Remove(name),
        });
    }

    /// The changes since the last commit, to store in one transaction, and
    /// the number that transaction is [settled](Self::stored) by. `None`
    /// when nothing changed.
    pub(crate) fn commit(&mut self) -> Option<(u64, Vec<Change>)> {
        if self.changes.is_empty() {
            return None;
        }
        let id = self.next;
        self.next += 1;
        self.unsettled.push((id, std::mem::take(&mut self.before)));
        Some((id, std::mem::take(&mut self.changes)))
    }

    /// Takes back the changes since the last commit.
    pub(crate) fn roll_back(&mut self) {
        if let Some((id, _)) = self.commit() {
            self.rejected(id);
        }
    }

    /// Whether a committed transaction isn't settled yet.
    pub(crate) fn is_saving(&self) -> bool {
        !self.unsettled.is_empty()
    }

    /// Transaction `id` is stored.
    pub(crate) fn stored(&mut self, id: u64) {
        self.unsettled.retain(|(i, _)| *i != id);
    }

    /// Transaction `id` was rejected whole: its files hold again what they
    /// held before it, but for those a later transaction changed, which
    /// goes back to that itself if it is rejected too.
    pub(crate) fn rejected(&mut self, id: u64) {
        let Some(at) = self.unsettled.iter().position(|(i, _)| *i == id) else {
            return;
        };
        let (_, before) = self.unsettled.remove(at);
        for (name, bytes) in before {
            let later = self.unsettled[at..]
                .iter_mut()
                .map(|(_, b)| b)
                .chain([&mut self.before]);
            if let Some(kept) = later.into_iter().find_map(|b| b.get_mut(&name)) {
                *kept = bytes;
            } else if let Some(bytes) = bytes {
                self.files.insert(name, bytes);
            } else {
                self.files.remove(&name);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(name: &str, bytes: &[u8]) -> Change {
        Change::Put(name.into(), bytes.to_vec())
    }

    #[test]
    fn a_write_and_its_backup_are_stored_together() {
        let mut files = MemoryFiles::default();
        files.write("a", b"1");
        assert_eq!(files.commit().unwrap().1, [put("a", b"1")]);
        files.write("a", b"2");
        assert_eq!(files.commit().unwrap().1, [put("a.bak", b"1"), put("a", b"2")]);
        assert_eq!(files.get("a").unwrap(), b"2");
        assert_eq!(files.get("a.bak").unwrap(), b"1");
        assert_eq!(files.names(), ["a", "a.bak"]);
        files.delete("a");
        assert!(files.names().is_empty());
        files.commit().unwrap();
        files.delete("a");
        assert!(files.commit().is_none(), "nothing was there to delete");
    }

    #[test]
    fn a_rejected_write_leaves_the_file_as_the_browser_still_has_it() {
        let mut files = MemoryFiles::default();
        files.write("a", b"1");
        let (first, _) = files.commit().unwrap();
        files.stored(first);
        files.write("a", b"2");
        files.write("new", b"x");
        let (second, _) = files.commit().unwrap();
        assert!(files.is_saving());
        files.rejected(second);
        assert!(!files.is_saving());
        assert_eq!(files.get("a").unwrap(), b"1");
        assert_eq!(files.names(), ["a"], "no backup and no new file");
    }

    #[test]
    fn a_batch_that_fails_leaves_the_files_as_they_were() {
        let mut files = MemoryFiles::default();
        files.insert("a".into(), b"0".to_vec());
        files.write("a", b"1");
        files.write("new", b"x");
        files.roll_back();
        assert_eq!(files.get("a").unwrap(), b"0");
        assert_eq!(files.names(), ["a"]);
        assert!(files.commit().is_none(), "nothing is left to store");
        assert!(!files.is_saving());
    }

    #[test]
    fn a_rejected_write_keeps_what_later_writes_changed() {
        let mut files = MemoryFiles::default();
        files.insert("a".into(), b"0".to_vec());
        files.write("a", b"1");
        let (first, _) = files.commit().unwrap();
        files.write("a", b"2");
        let (second, _) = files.commit().unwrap();
        files.rejected(first);
        assert_eq!(files.get("a").unwrap(), b"2", "the later write may still be stored");
        files.rejected(second);
        assert_eq!(files.get("a").unwrap(), b"0", "neither was");
        assert_eq!(files.get("a.bak"), None);
    }
}
