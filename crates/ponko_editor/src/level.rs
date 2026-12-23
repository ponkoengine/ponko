//! An open level: its document, what is selected in it, where its view
//! looks, and the stage that draws it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ponko::prelude::*;

use crate::document::{Document, Id};
use crate::recovery::{self, Offer};
use crate::settings;
use crate::stage::{Gpu, Stage};
use crate::transform;
use crate::view::{Camera, Kind};

/// The selected entities in the order they were picked. The last one is
/// the primary: the inspector shows it, tools turn around it.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Selection {
    list: Vec<Id>,
    set: HashSet<Id>,
}

impl Selection {
    pub fn ids(&self) -> &[Id] {
        &self.list
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn contains(&self, id: Id) -> bool {
        self.set.contains(&id)
    }

    pub fn primary(&self) -> Option<Id> {
        self.list.last().copied()
    }

    pub fn clear(&mut self) {
        self.list.clear();
        self.set.clear();
    }

    pub fn set(&mut self, ids: impl IntoIterator<Item = Id>) {
        self.clear();
        self.add(ids);
    }

    /// Adds `ids`; the last of them becomes the primary.
    pub fn add(&mut self, ids: impl IntoIterator<Item = Id>) {
        for id in ids {
            if !self.set.insert(id) {
                self.list.retain(|&other| other != id);
            }
            self.list.push(id);
        }
    }

    pub fn toggle(&mut self, id: Id) {
        if self.set.remove(&id) {
            self.list.retain(|&other| other != id);
        } else {
            self.add([id]);
        }
    }

    fn keep(&mut self, there: impl Fn(Id) -> bool) {
        self.list.retain(|&id| there(id));
        self.set.retain(|&id| there(id));
    }
}

/// What the view should show at the next opportunity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    Everything,
    Selection,
}

/// What another program wrote into a level's file.
#[derive(Debug)]
pub struct Outside {
    text: String,
    hash: u64,
}

impl Outside {
    fn new(bytes: &[u8]) -> Self {
        Self {
            text: String::from_utf8_lossy(bytes).into_owned(),
            hash: settings::hash(bytes),
        }
    }
}

pub struct Level {
    /// Its name in the assets folder: `levels/main.json`.
    pub name: String,
    pub path: PathBuf,
    pub doc: Document,
    pub selection: Selection,
    /// Entities hidden in the view; not saved.
    pub hidden: HashSet<Id>,
    pub camera: Camera,
    pub framing: Option<Framing>,
    stage: Option<Stage>,
    /// Why there is no stage.
    pub stage_error: Option<String>,
    /// Unsaved work of earlier runs, offered in the view one by one.
    pub offers: Vec<Offer>,
    /// The file as another program wrote it since it was last read or
    /// saved here. The view asks which of the two to keep.
    pub outside: Option<Outside>,
    /// What the file had when it was last read or saved, as a hash.
    known: u64,
    /// The revision last kept for recovery.
    kept: u64,
    /// The world is drawn new: a file it uses has changed.
    stale: bool,
}

impl Level {
    /// Reads the level in file `path`, called `name` in its project.
    ///
    /// # Errors
    /// Says what is wrong with the file.
    pub fn open(path: &Path, name: &str) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut level = Self::new(name, path, Document::parse(&text)?);
        level.offers = recovery::offers(path, &text);
        level.known = settings::hash(text.as_bytes());
        Ok(level)
    }

    /// The level `doc`, to be saved to file `path`.
    pub fn new(name: &str, path: &Path, doc: Document) -> Self {
        let solid = doc.ids().iter().any(|&id| doc.component(id, "Transform3D").is_some());
        let camera = Camera {
            kind: if solid { Kind::Solid } else { Kind::Flat },
            ..Camera::default()
        };
        Self {
            name: name.to_string(),
            path: path.to_path_buf(),
            doc,
            selection: Selection::default(),
            hidden: HashSet::new(),
            camera,
            framing: Some(Framing::Everything),
            stage: None,
            stage_error: None,
            offers: Vec::new(),
            outside: None,
            known: 0,
            kept: 0,
            stale: false,
        }
    }

    /// The last part of its name, without the ending.
    pub fn title(&self) -> &str {
        let file = self.name.rsplit('/').next().unwrap_or(&self.name);
        file.strip_suffix(".json").unwrap_or(file)
    }

    /// Writes the level to its file.
    ///
    /// # Errors
    /// If the file can't be written, or another program changed it.
    pub fn save(&mut self) -> Result<(), String> {
        // One that is gone is written again.
        let now = std::fs::read(&self.path).ok();
        let now = now.filter(|bytes| settings::hash(bytes) != self.known);
        self.outside = now.map(|bytes| Outside::new(&bytes));
        if self.outside.is_some() {
            return Err(format!(
                "another program changed {}. Choose in its view which one to keep.",
                self.name
            ));
        }
        let text = self.doc.text();
        settings::write_file(&self.path, &text).map_err(|e| format!("{}: {e}", self.name))?;
        self.known = settings::hash(text.as_bytes());
        self.doc.mark_saved();
        recovery::forget(&self.path);
        self.kept = self.doc.revision();
        Ok(())
    }

    /// Keeps unsaved changes for recovery, if there are new ones.
    pub fn keep_for_recovery(&mut self) {
        if self.kept != self.doc.revision() && self.doc.is_dirty() {
            self.kept = self.doc.revision();
            // A full disk shows itself on the next save, with a message.
            let _ = recovery::keep(&self.path, &self.doc.text());
        }
    }

    /// Takes the first of the offered works, or throws it away. Taken, it
    /// is a change like any other: unsaved, and one step to undo.
    ///
    /// # Errors
    /// If the kept file is damaged. It stays on offer.
    pub fn recover(&mut self, take: bool) -> Result<(), String> {
        let Some(offer) = self.offers.first() else {
            return Ok(());
        };
        if take {
            let doc = Document::parse(&offer.text)?;
            // Kept as today's work before the old file goes.
            recovery::keep(&self.path, &offer.text).map_err(|e| e.to_string())?;
            self.doc.replace("Restore Unsaved Work", doc);
            self.kept = self.doc.revision();
        }
        self.offers.remove(0).forget();
        Ok(())
    }

    /// Looks at the file after something wrote to it. Without unsaved
    /// changes the level becomes what the file has; else, and if the file
    /// can't be read as a level, [`outside`](Self::outside) asks.
    pub fn look_at_file(&mut self) {
        let Ok(bytes) = std::fs::read(&self.path) else { return };
        if settings::hash(&bytes) == self.known {
            // Written here, or put back as it was.
            self.outside = None;
            return;
        }
        self.outside = Some(Outside::new(&bytes));
        if !self.doc.is_dirty() {
            // One that is only half written is looked at again when it is
            // whole; until then the question is there.
            let _ = self.take_outside();
        }
    }

    /// Makes the level what the file has now, as one step to undo.
    ///
    /// # Errors
    /// If the file isn't a level any more; the question stays.
    pub fn take_outside(&mut self) -> Result<(), String> {
        let Some(outside) = &self.outside else { return Ok(()) };
        let doc = Document::parse(&outside.text)?;
        self.known = outside.hash;
        self.outside = None;
        self.doc.replace("Take the File's Version", doc);
        self.doc.mark_saved();
        let doc = &self.doc;
        self.selection.keep(|id| doc.entity(id).is_some());
        recovery::forget(&self.path);
        self.kept = self.doc.revision();
        Ok(())
    }

    /// Goes on with the level as it is here; the next save replaces what
    /// the other program wrote.
    pub fn keep_mine(&mut self) {
        if let Some(outside) = self.outside.take() {
            self.known = outside.hash;
            self.doc.mark_unsaved();
        }
    }

    /// Goes on under another name: its file, or a folder it is in, was
    /// renamed.
    pub fn renamed(&mut self, name: &str, path: PathBuf) {
        recovery::rename(&self.path, &path);
        self.name = name.to_string();
        self.path = path;
    }

    /// Draws the level from scratch: a file it shows changed.
    pub fn redraw(&mut self) {
        self.stale = true;
    }

    /// The stage, made on first use and brought up to date.
    pub fn stage(&mut self, gpu: &Gpu, assets: Option<&Path>) -> Option<&mut Stage> {
        if self.stale {
            self.stale = false;
            self.stage = None;
            self.stage_error = None;
        }
        if self.stage.is_none() && self.stage_error.is_none() {
            match Stage::new(gpu, assets) {
                Ok(stage) => self.stage = Some(stage),
                Err(error) => self.stage_error = Some(error),
            }
            self.doc.touch_all();
        }
        let doc = &mut self.doc;
        self.selection.keep(|id| doc.entity(id).is_some());
        let stage = self.stage.as_mut()?;
        stage.sync(doc, &self.hidden);
        Some(stage)
    }

    /// The stage as it is, with the parts of the level tools work on.
    pub fn parts(&mut self) -> (&mut Document, &mut Selection, Option<&mut Stage>) {
        (&mut self.doc, &mut self.selection, self.stage.as_mut())
    }

    pub fn stage_now(&self) -> Option<&Stage> {
        self.stage.as_ref()
    }

    /// Shows or hides `ids` in the view.
    pub fn hide(&mut self, ids: &[Id], hide: bool) {
        for &id in ids {
            if hide {
                self.hidden.insert(id);
            } else {
                self.hidden.remove(&id);
            }
        }
        self.doc.touch(ids);
    }

    /// Selects what an undo or redo touched.
    pub fn select_touched(&mut self, touched: Option<Vec<Id>>) {
        if let Some(touched) = touched.filter(|t| !t.is_empty()) {
            self.selection.set(touched);
        }
    }

    /// Points the camera at what `framing` asks for, in a view of `size`.
    pub fn frame(&mut self, framing: Framing, size: Vec2) {
        let ids: Vec<Id> = match framing {
            Framing::Everything => self.doc.ids().to_vec(),
            Framing::Selection => self.selection.ids().to_vec(),
        };
        match self.camera.kind {
            Kind::Flat => {
                let mut points = Vec::new();
                for id in ids {
                    let quad = self.stage.as_mut().and_then(|stage| stage.quad_2d(&self.doc, id));
                    match (quad, transform::world_2d(&self.doc, id)) {
                        (Some(quad), _) => points.extend(quad),
                        (None, Some(at)) => points.push(at.position),
                        _ => {}
                    }
                }
                let Some(&first) = points.first() else { return };
                let min = points.iter().fold(first, |a, b| a.min(*b));
                let max = points.iter().fold(first, |a, b| a.max(*b));
                self.camera.frame_flat(min, max, size);
            }
            Kind::Solid => {
                let mut spheres = Vec::new();
                for id in ids {
                    let sphere = self.stage.as_mut().and_then(|stage| stage.sphere(&self.doc, id));
                    let point = || Some((transform::world_3d(&self.doc, id)?.position, 0.5));
                    spheres.extend(sphere.or_else(point));
                }
                // A ground plane would push everything else far away.
                if framing == Framing::Everything && spheres.len() > 2 {
                    let mut radii: Vec<f32> = spheres.iter().map(|s| s.1).collect();
                    radii.sort_by(f32::total_cmp);
                    let usual = radii[radii.len() / 2].max(0.5);
                    if spheres.iter().any(|s| s.1 <= usual * 8.0) {
                        spheres.retain(|s| s.1 <= usual * 8.0);
                    }
                }
                let Some(&(first, _)) = spheres.first() else { return };
                let min = spheres.iter().fold(first, |a, (c, r)| a.min(*c - Vec3::splat(*r)));
                let max = spheres.iter().fold(first, |a, (c, r)| a.max(*c + Vec3::splat(*r)));
                self.camera.frame_solid((min + max) / 2.0, (max - min).length() / 2.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_picked_is_the_primary() {
        let mut selection = Selection::default();
        selection.set([1, 2, 3]);
        selection.add([1]);
        assert_eq!(selection.ids(), [2, 3, 1]);
        selection.toggle(1);
        assert_eq!(selection.primary(), Some(3));
        selection.keep(|id| id != 3);
        assert_eq!(selection.ids(), [2]);
        assert!(!selection.contains(3));
    }

    /// A level file with one entity, in a folder of its own.
    fn file(name: &str) -> PathBuf {
        let path = settings::folder().unwrap().join(name).join("main.json");
        let mut doc = Document::new();
        doc.edit("Add", |tx| tx.spawn(crab(1), None));
        settings::write_file(&path, &doc.text()).unwrap();
        path
    }

    fn crab(at: u32) -> crate::document::Entity {
        crate::document::Entity::new(serde_json::json!({ "Crab": { "at": at } }))
    }

    fn add(level: &mut Level, at: u32) -> Id {
        level.doc.edit("Add", |tx| tx.spawn(crab(at), None))
    }

    #[test]
    fn an_offer_nobody_answered_stays_and_new_work_does_not_replace_it() {
        let path = file("offers");
        let open = || Level::open(&path, "main.json").unwrap();
        let mut level = open();
        add(&mut level, 2);
        level.keep_for_recovery();
        let first = level.doc.text();
        drop(level); // The editor crashed.

        let mut level = open();
        assert_eq!(level.offers.len(), 1);
        add(&mut level, 3);
        level.keep_for_recovery();
        let second = level.doc.text();
        drop(level); // And again.

        let mut level = open();
        let texts: Vec<&str> = level.offers.iter().map(|o| o.text.as_str()).collect();
        assert_eq!(
            texts,
            [second.as_str(), first.as_str()],
            "both are there, the newest first"
        );
        level.recover(false).unwrap();
        recovery::forget(&path); // As closing it does.

        let mut level = open();
        assert_eq!(level.offers.len(), 1, "the unanswered one");
        let before = level.doc.text();
        level.recover(true).unwrap();
        assert_eq!(level.doc.text(), first);
        assert!(level.doc.is_dirty());
        level.doc.undo();
        assert_eq!(level.doc.text(), before);
        level.doc.redo();
        level.save().unwrap();
        assert!(open().offers.is_empty(), "saved, there is nothing to offer");
    }

    #[test]
    fn a_level_changed_by_another_program_is_read_again_or_asked_about() {
        let path = file("outside");
        let mut level = Level::open(&path, "main.json").unwrap();
        let mine = add(&mut level, 2);
        level.save().unwrap();
        level.look_at_file();
        assert!(level.outside.is_none(), "written here");
        level.selection.set([0, mine]);

        // Without unsaved changes the file's version comes by itself.
        let mut other = Level::open(&path, "main.json").unwrap();
        other.doc.edit("Delete", |tx| tx.despawn(&[mine]));
        add(&mut other, 9);
        other.save().unwrap();
        level.look_at_file();
        assert_eq!(level.doc.text(), other.doc.text());
        assert!(!level.doc.is_dirty() && level.outside.is_none());
        assert_eq!(level.selection.ids(), [0], "what is still there");

        // With them nothing is written over before the question is answered.
        add(&mut level, 3);
        add(&mut other, 4);
        other.save().unwrap();
        let theirs = std::fs::read_to_string(&path).unwrap();
        assert!(level.save().unwrap_err().contains("another program"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs);
        let text = level.doc.text();
        level.take_outside().unwrap();
        assert_eq!(level.doc.text(), theirs);
        level.doc.undo();
        assert_eq!(level.doc.text(), text, "taking the file's is a step to undo");

        std::fs::write(&path, "<<<<<<< half a merge").unwrap();
        level.look_at_file();
        assert!(level.take_outside().is_err());
        assert!(level.save().is_err(), "the question is still there");
        level.keep_mine();
        level.save().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }
}
