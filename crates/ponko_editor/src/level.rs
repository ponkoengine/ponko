//! An open level: its document, what is selected in it, where its view
//! looks, and the stage that draws it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ponko::prelude::*;

use crate::document::{Document, Id};
use crate::recovery;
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
    /// Unsaved work of an earlier run, offered in the view, and its time.
    pub recovered: Option<(String, u64)>,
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
        let doc = Document::parse(&text)?;
        let solid = doc.ids().iter().any(|&id| doc.component(id, "Transform3D").is_some());
        let camera = Camera {
            kind: if solid { Kind::Solid } else { Kind::Flat },
            ..Camera::default()
        };
        Ok(Self {
            name: name.to_string(),
            path: path.to_path_buf(),
            doc,
            selection: Selection::default(),
            hidden: HashSet::new(),
            camera,
            framing: Some(Framing::Everything),
            stage: None,
            stage_error: None,
            recovered: recovery::find(path, &text),
            kept: 0,
            stale: false,
        })
    }

    /// The last part of its name, without the ending.
    pub fn title(&self) -> &str {
        let file = self.name.rsplit('/').next().unwrap_or(&self.name);
        file.strip_suffix(".json").unwrap_or(file)
    }

    /// Writes the level to its file.
    ///
    /// # Errors
    /// If the file can't be written.
    pub fn save(&mut self) -> Result<(), String> {
        let text = self.doc.text();
        crate::settings::write_file(&self.path, &text).map_err(|e| format!("{}: {e}", self.name))?;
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

    /// Takes the recovered work, or lets go of it.
    pub fn recover(&mut self, take: bool) -> Result<(), String> {
        if let Some((text, _)) = self.recovered.take() {
            if take {
                let mut doc = Document::parse(&text)?;
                doc.mark_unsaved();
                self.doc = doc;
                self.selection.clear();
                self.stale = true;
            } else {
                recovery::forget(&self.path);
            }
        }
        Ok(())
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
}
