//! An open level: its document, what is selected in it, where its view
//! looks, and the stage that draws it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ponko::prelude::*;
use ponko::visibility::Visibility;
use serde_json::json;

use crate::document::{Document, Id};
use crate::effects;
use crate::folders::{FolderId, Item};
use crate::ids::Ids;
use crate::inside::Within;
use crate::maps;
use crate::marks::Marks;
use crate::placing;
use crate::project::Project;
use crate::recovery::{self, Offer};
use crate::settings::{self, LevelView};
use crate::stage::{Around, Gpu, Place, Stage};
use crate::tools::motion::Motion;
use crate::view::{Camera, Kind};

/// The selected entities in the order they were picked. The last one is
/// the primary: the inspector shows it, tools turn around it.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Selection {
    list: Vec<Id>,
    set: Ids,
    /// The folder whose contents these are, picked by its row.
    folder: Option<FolderId>,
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
        self.folder = None;
    }

    /// Selects `folder` with the entities in it, `ids`.
    pub fn set_folder(&mut self, folder: FolderId, ids: impl IntoIterator<Item = Id>) {
        self.set(ids);
        self.folder = Some(folder);
    }

    pub fn folder(&self) -> Option<FolderId> {
        self.folder
    }

    pub fn set(&mut self, ids: impl IntoIterator<Item = Id>) {
        self.clear();
        self.add(ids);
    }

    /// Adds `ids`; the last of them becomes the primary.
    pub fn add(&mut self, ids: impl IntoIterator<Item = Id>) {
        self.folder = None;
        for id in ids {
            if !self.set.insert(id) {
                self.list.retain(|&other| other != id);
            }
            self.list.push(id);
        }
    }

    pub fn toggle(&mut self, id: Id) {
        self.folder = None;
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
    /// A level opened for the first time.
    Start,
    Everything,
    /// The selection; the second time in a row, from closer.
    Selection,
    /// The selection, if it is out of sight.
    Reveal,
}

/// What a tool works on, all at hand at once.
pub struct Parts<'l> {
    pub doc: &'l mut Document,
    pub selection: &'l mut Selection,
    pub stage: Option<&'l mut Stage>,
    pub hidden: &'l Ids,
    pub locked: &'l Ids,
    pub hover: &'l mut Option<Id>,
    pub caught: &'l mut Option<(Vec2, f64)>,
    pub copied: &'l mut Option<Vec<Id>>,
    pub again: &'l mut Option<Motion>,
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
    /// Entities that aren't shown, and those a click goes through. Neither
    /// is part of the level: see [`LevelView`].
    pub hidden: Ids,
    pub locked: Ids,
    /// Rows of the hierarchy whose contents aren't listed.
    pub closed: HashSet<Item>,
    pub marks: Marks,
    pub paths: crate::tools::path::Paths,
    /// What the pointer is over.
    pub hover: Option<Id>,
    /// What the step under the pointer in the History changed, and the
    /// frame that was in.
    pub lit: (u64, Vec<Id>),
    /// What is under the pointer, back to front, listed in a menu.
    pub listed: Vec<Id>,
    /// Where the right button was clicked in the view: new things go there.
    pub clicked: Option<Place>,
    /// What was selected before the copies that are dragged now were made.
    pub copied: Option<Vec<Id>>,
    /// How far the last copies were dragged.
    pub again: Option<Motion>,
    /// Where a click only met something locked, and when.
    pub caught: Option<(Vec2, f64)>,
    pub camera: Camera,
    /// How large the view is.
    pub size: Vec2,
    pub framing: Option<Framing>,
    /// What was framed last and how it was then seen.
    framed: Option<(Vec<Id>, Camera)>,
    /// The camera goes along with the selection, which was here.
    follow: Option<Vec3>,
    stage: Option<Stage>,
    /// Why there is no stage.
    pub stage_error: Option<String>,
    /// The frame of the window it was last shown in.
    pub seen: u64,
    /// Unsaved work of earlier runs, offered in the view one by one.
    pub offers: Vec<Offer>,
    /// The same of the tile maps in it, for the first of them.
    map_offers: Vec<(PathBuf, Offer)>,
    /// The file as another program wrote it since it was last read or
    /// saved here. The view asks which of the two to keep.
    pub outside: Option<Outside>,
    /// What the file had when it was last read or saved, as a hash.
    known: u64,
    /// The revision last kept for recovery.
    kept: u64,
    /// The world is drawn new: a file it uses has changed.
    stale: bool,
    /// How the particles in it play.
    pub effects: effects::Player,
    /// The prefab that is edited in its view now; see `inside.rs`.
    pub inner: Option<String>,
    /// For a prefab that is edited in another level's view: where.
    pub within: Option<Within>,
    /// The level whose tab it belongs to, if it was opened from its view.
    pub home: Option<String>,
    /// What the stage is to draw around it from now on.
    pub around: Option<Option<Around>>,
    /// For a prefab: the revision its instances show, when they got that,
    /// and how long it took.
    pub shared: u64,
    pub shared_at: Option<Instant>,
    pub sharing: Duration,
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
        level.look_for_maps(&text);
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
            hidden: Ids::default(),
            locked: Ids::default(),
            closed: HashSet::new(),
            marks: Marks::default(),
            paths: Default::default(),
            hover: None,
            lit: (0, Vec::new()),
            listed: Vec::new(),
            clicked: None,
            copied: None,
            again: None,
            caught: None,
            camera,
            size: Vec2::ONE,
            framing: Some(Framing::Start),
            framed: None,
            follow: None,
            stage: None,
            stage_error: None,
            seen: 0,
            offers: Vec::new(),
            map_offers: Vec::new(),
            outside: None,
            known: 0,
            kept: 0,
            stale: false,
            effects: effects::Player::default(),
            inner: None,
            within: None,
            home: None,
            around: None,
            shared: 0,
            shared_at: None,
            sharing: Duration::ZERO,
        }
    }

    /// The last part of its name, without the ending.
    pub fn title(&self) -> &str {
        let file = self.name.rsplit('/').next().unwrap_or(&self.name);
        file.strip_suffix(".json").unwrap_or(file)
    }

    /// Looks for unsaved work of earlier runs on the tile maps, terrains and scatters in it. With
    /// none on the level, whose file has `text`, it is offered by itself.
    fn look_for_maps(&mut self, text: &str) {
        let depth = Path::new(&self.name).components().count();
        let Some(assets) = self.path.ancestors().nth(depth) else {
            return;
        };
        let name = |&id: &Id| {
            let of = |name| self.doc.component(id, name);
            let file = of("TileMapFile")
                .or_else(|| of("TerrainFile"))
                .or_else(|| of("ScatterFile"))?;
            file["path"].as_str().map(|path| assets.join(path))
        };
        let mut files: Vec<PathBuf> = self.doc.ids().iter().filter_map(name).collect();
        for at in 0..files.len() {
            if let Ok(map) = maps::get(&files[at]) {
                files.extend(maps::sets(&map, &files[at]).into_iter().filter_map(|set| set.file));
            }
        }
        files.sort();
        files.dedup();
        for file in files {
            let on_disk = std::fs::read_to_string(&file).unwrap_or_default();
            if let Some(offer) = recovery::offers(&file, &on_disk).into_iter().next() {
                self.map_offers.push((file, offer));
            }
        }
        if let Some((_, first)) = self.map_offers.first().filter(|_| self.offers.is_empty()) {
            self.offers.push(Offer::of(text.to_string(), first.when));
        }
    }

    /// Writes the level to its file.
    ///
    /// # Errors
    /// If the file can't be written, or another program changed it.
    pub fn save(&mut self) -> Result<(), String> {
        if self.doc.is_prefab() && self.doc.is_empty() {
            return Err(format!("{} would have nothing in it", self.name));
        }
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
        maps::save(self.doc.maps())?;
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
            maps::keep_for_recovery(self.doc.maps());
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
            let steps = self.doc.steps();
            self.doc.replace("Restore Unsaved Work", doc);
            self.doc.edit("Restore Unsaved Work", |tx| {
                for (file, offer) in &self.map_offers {
                    if let Some(change) = maps::recovered(file, &offer.text) {
                        tx.map(change);
                    }
                }
            });
            self.doc.join_since(steps);
            self.kept = self.doc.revision();
        }
        for (_, offer) in std::mem::take(&mut self.map_offers) {
            offer.forget();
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

    /// The editor itself changed the file from `old` to `new`, and did the
    /// same to the level.
    pub fn file_rewritten(&mut self, old: &[u8], new: &[u8]) {
        if settings::hash(old) == self.known {
            self.known = settings::hash(new);
            self.outside = None;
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
        self.forget_gone();
        recovery::forget(&self.path);
        self.kept = self.doc.revision();
        Ok(())
    }

    /// Makes the level what its file has, as one step to undo, whatever is
    /// unsaved in it.
    ///
    /// # Errors
    /// If the file can't be read as a level.
    pub fn reload(&mut self) -> Result<(), String> {
        let bytes = std::fs::read(&self.path).map_err(|error| format!("{}: {error}", self.name))?;
        self.outside = Some(Outside::new(&bytes));
        self.take_outside()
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

    /// File `name` changed: shows the prefabs that have it in them anew.
    pub fn file_changed(&mut self, name: &str) {
        if let Some(stage) = &mut self.stage {
            stage.file_changed(&mut self.doc, name);
        }
    }

    /// The file of shader `name` changed.
    pub fn shader_changed(&mut self, name: &str) {
        if let Some(stage) = &mut self.stage
            && !stage.shader_changed(name)
        {
            // It couldn't be loaded before, and may be now.
            self.redraw();
        }
    }

    /// Material `name` changed: whatever has it shows it so.
    pub fn material_changed(&mut self, name: &str) {
        if let Some(stage) = &mut self.stage {
            stage.material_changed(name);
        }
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
            self.doc.forget_given();
            self.doc.touch_all();
            if let (Some(within), None) = (&self.within, &self.around) {
                self.around = Some(Some(within.around().clone()));
            }
        }
        if let (Some(stage), Some(around)) = (&mut self.stage, self.around.take()) {
            stage.surround(around);
        }
        self.forget_gone();
        let stage = self.stage.as_mut()?;
        stage.sync(&mut self.doc, &self.hidden);
        Some(stage)
    }

    /// The stage as it is, beside the document and the selection.
    pub fn parts(&mut self) -> (&mut Document, &mut Selection, Option<&mut Stage>) {
        (&mut self.doc, &mut self.selection, self.stage.as_mut())
    }

    /// What a tool works on.
    pub fn at_hand(&mut self) -> Parts<'_> {
        Parts {
            doc: &mut self.doc,
            selection: &mut self.selection,
            stage: self.stage.as_mut(),
            hidden: &self.hidden,
            locked: &self.locked,
            hover: &mut self.hover,
            caught: &mut self.caught,
            copied: &mut self.copied,
            again: &mut self.again,
        }
    }

    /// A new entity showing file `name` of the project at a place.
    ///
    /// # Errors
    /// Says why it can't be there.
    pub fn entity_for(&mut self, project: &Project, name: &str, at: Place) -> Result<crate::document::Entity, String> {
        crate::overrides::can_hold(self, name)?;
        let stage = self.stage.as_mut().ok_or("The level isn't there yet.")?;
        placing::entity(stage, &self.camera, project, name, at)
    }

    /// The stage, if the level was drawn already.
    pub fn stage_mut(&mut self) -> Option<&mut Stage> {
        self.stage.as_mut()
    }

    pub fn stage_now(&self) -> Option<&Stage> {
        self.stage.as_ref()
    }

    /// Why this view doesn't show an entity, once the level is drawn.
    pub fn why_not_visible(&mut self, id: Id) -> Option<Visibility> {
        self.stage.as_mut().map(|stage| stage.why_not_visible(id))
    }

    /// How the level is looked at now, to be remembered.
    pub fn view(&self) -> LevelView {
        LevelView {
            camera: (self.framing != Some(Framing::Start)).then_some(self.camera),
            hidden: self.hidden.iter().copied().collect(),
            locked: self.locked.iter().copied().collect(),
            closed: self.closed.iter().copied().collect(),
        }
    }

    /// Looks at the level as it was looked at before.
    pub fn set_view(&mut self, view: &LevelView) {
        let there = |ids: &std::collections::BTreeSet<Id>| {
            let there = ids.iter().copied().filter(|&id| self.doc.entity(id).is_some());
            there.collect()
        };
        (self.hidden, self.locked) = (there(&view.hidden), there(&view.locked));
        self.closed = view.closed.iter().copied().collect();
        if let Some(camera) = view.camera {
            self.camera = camera;
            self.framing = None;
        }
    }

    fn with_descendants(&self, ids: &[Id]) -> Vec<Id> {
        let tree = self.doc.tree();
        ids.iter().flat_map(|&id| tree.with_descendants(id)).collect()
    }

    /// Shows or hides `ids` and what is under them in the view.
    pub fn hide(&mut self, ids: &[Id], hide: bool) {
        let ids = self.with_descendants(ids);
        for &id in &ids {
            if hide {
                self.hidden.insert(id);
            } else {
                self.hidden.remove(&id);
            }
        }
        self.doc.touch(&ids);
    }

    /// Shows or hides `ids` alone, whatever is under them.
    pub fn hide_these(&mut self, ids: &[Id], hide: bool) {
        if hide {
            self.hidden.extend(ids);
        } else {
            self.hidden.retain(|id| !ids.contains(id));
        }
        self.doc.touch(ids);
    }

    /// Shows only `ids` with what is under them; everything, if that is so
    /// already.
    pub fn show_only(&mut self, ids: &[Id]) {
        let shown: Ids = self.with_descendants(ids).into_iter().collect();
        let others = self.doc.ids().iter().copied().filter(|id| !shown.contains(id));
        let others: Ids = others.collect();
        if self.hidden == others {
            self.show_everything();
        } else {
            let changed: Vec<Id> = self.hidden.symmetric_difference(&others).copied().collect();
            self.hidden = others;
            self.doc.touch(&changed);
        }
    }

    pub fn show_everything(&mut self) {
        let hidden: Vec<Id> = std::mem::take(&mut self.hidden).into_iter().collect();
        self.doc.touch(&hidden);
    }

    /// Locks or unlocks `ids` and what is under them: clicks in the view go
    /// through locked ones.
    pub fn lock(&mut self, ids: &[Id], lock: bool) {
        for id in self.with_descendants(ids) {
            if lock {
                self.locked.insert(id);
            } else {
                self.locked.remove(&id);
            }
        }
    }

    /// Lets go of selected entities that aren't there any more.
    pub fn forget_gone(&mut self) {
        let doc = &self.doc;
        self.selection.keep(|id| doc.entity(id).is_some());
    }

    /// Selects what an undo or redo touched, and shows it. One that only
    /// changed tiles leaves the selection.
    pub fn select_touched(&mut self, touched: Option<Vec<Id>>) {
        self.forget_gone();
        if let Some(touched) = touched.filter(|touched| !touched.is_empty()) {
            self.selection
                .set(touched.into_iter().filter(|&id| self.doc.entity(id).is_some()));
            if !self.selection.is_empty() {
                self.reveal();
            }
        }
    }

    // The camera -------------------------------------------------------

    /// The corners of the box around `ids` and what is under them, as last
    /// drawn. In 2D its depth is 0.
    fn extent(&self, ids: &[Id], kind: Kind) -> Option<(Vec3, Vec3)> {
        let stage = self.stage.as_ref()?;
        let mut boxes = Vec::new();
        // Its pieces are elsewhere: see `Stage::scatter_box`.
        let mut all = self.with_descendants(ids);
        all.retain(|&id| !crate::scatter::is_scatter(&self.doc, id));
        // The sea is everywhere: only by itself has it a place.
        let sea = |id: &Id| crate::entities::is_sea(self.doc.component(*id, "Water"));
        if !all.iter().all(sea) {
            all.retain(|id| !sea(id));
        }
        for spot in stage.shown(all) {
            match kind {
                Kind::Flat => match (&spot.quad, &spot.flat) {
                    (Some(quad), _) => {
                        let [min, max] = quad.bounds();
                        boxes.push((min.extend(0.0), max.extend(0.0)));
                    }
                    (None, Some(at)) => boxes.push((at.position.extend(0.0), at.position.extend(0.0))),
                    _ => {}
                },
                Kind::Solid => match (&spot.body, &spot.solid) {
                    (Some(body), _) => {
                        let corners = body.shape.box_corners(&body.at);
                        let start = (corners[0], corners[0]);
                        boxes.push(corners.iter().fold(start, |(a, b), p| (a.min(*p), b.max(*p))));
                    }
                    (None, Some(at)) => boxes.push((at.position - 0.5, at.position + 0.5)),
                    _ => {}
                },
            }
        }
        // A ground would push everything else far away.
        if kind == Kind::Solid && ids.len() > 2 {
            let mut sizes: Vec<f32> = boxes.iter().map(|(a, b)| b.x - a.x).collect();
            sizes.sort_by(f32::total_cmp);
            let usual = sizes.get(sizes.len() / 2).copied().unwrap_or(1.0).max(1.0);
            if boxes.iter().any(|(a, b)| b.x - a.x <= usual * 8.0) {
                boxes.retain(|(a, b)| b.x - a.x <= usual * 8.0);
            }
        }
        boxes.into_iter().reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
    }

    /// Has the game start with the camera where this one is. `window` is the
    /// size of the game's.
    pub fn start_here(&mut self, window: Vec2) {
        let camera = self.camera;
        let mut look = self.doc.resources().get("LevelLook").cloned().unwrap_or(json!({}));
        let near = |at: f32, steps: f32| f64::from((at * steps).round()) / f64::from(steps);
        match camera.kind {
            Kind::Flat => {
                let zoom = (window / self.size.max(Vec2::ONE)).min_element() * camera.zoom;
                // Pictures stay sharp in whole steps.
                let zoom = if zoom >= 1.0 { zoom.round() } else { zoom };
                look["camera_2d"]["center"] = json!([near(camera.center.x, 1.0), near(camera.center.y, 1.0)]);
                look["camera_2d"]["zoom"] = json!(near(zoom, 100.0));
            }
            Kind::Solid => {
                let (eye, to) = (camera.eye(), camera.pivot());
                look["camera"]["position"] = json!([near(eye.x, 100.0), near(eye.y, 100.0), near(eye.z, 100.0)]);
                look["camera"]["look_at"] = json!([near(to.x, 100.0), near(to.y, 100.0), near(to.z, 100.0)]);
            }
        }
        self.doc
            .edit("Start from This View", |tx| tx.set_resource("LevelLook", Some(look)));
    }

    /// Points the camera at what `framing` asks for, in a view of `size`.
    /// `window` is the size of the game's.
    pub fn frame(&mut self, framing: Framing, size: Vec2, window: Vec2) {
        let kind = self.camera.kind;
        if framing == Framing::Start && self.look_as_it_starts(size, window) {
            return;
        }
        let ids: Vec<Id> = match framing {
            Framing::Everything | Framing::Start => self.doc.ids().to_vec(),
            Framing::Selection | Framing::Reveal => self.selection.ids().to_vec(),
        };
        let mut extent = self.extent(&ids, kind);
        let all = matches!(framing, Framing::Everything | Framing::Start);
        // With everything the ground says it already.
        if kind == Kind::Solid && (!all || extent.is_none()) {
            let both = |(a, b): (Vec3, Vec3), (c, d): (Vec3, Vec3)| (a.min(c), b.max(d));
            let stage = self.stage.as_mut();
            let around = stage.and_then(|stage| ids.iter().filter_map(|&id| stage.scatter_box(id)).reduce(both));
            extent = extent.into_iter().chain(around).reduce(both);
        }
        // Particles go far from where they come from.
        let reach = self
            .stage
            .as_mut()
            .and_then(|stage| effects::player::reach(stage, &ids));
        let all = match (extent, reach) {
            (Some((min, max)), Some([a, b])) => Some((min.min(a), max.max(b))),
            (extent, reach) => extent.or(reach.map(|[a, b]| (a, b))),
        };
        // Over the bar with which it plays.
        let all = all.map(|(min, max)| match (reach, kind) {
            (Some(_), Kind::Flat) => (min, max + Vec3::Y * (max.y - min.y) * 0.16),
            (Some(_), Kind::Solid) => (min - Vec3::Y * (max.y - min.y) * 0.1, max),
            _ => (min, max),
        });
        let Some((min, max)) = all else {
            // Nothing there yet: the place where the game begins.
            if matches!(framing, Framing::Everything | Framing::Start) {
                match kind {
                    Kind::Flat => self.camera.frame_window(window, size),
                    Kind::Solid => {
                        self.camera = Camera {
                            kind,
                            speed: self.camera.speed,
                            parallel: self.camera.parallel,
                            ..Camera::default()
                        }
                    }
                }
            }
            return;
        };
        let middle = (min + max) / 2.0;
        match framing {
            Framing::Reveal => {
                if !self.camera.sees(min, max, size) {
                    match kind {
                        Kind::Flat => self.camera.center = middle.truncate(),
                        Kind::Solid => self.camera.look_at(middle),
                    }
                    if !self.camera.sees(min, max, size) {
                        self.camera.frame(min, max, size);
                    }
                }
            }
            Framing::Selection if self.framed.as_ref().is_some_and(|f| *f == (ids.clone(), self.camera)) => {
                match kind {
                    Kind::Flat => {
                        let at = self.camera.to_view(middle.truncate(), size) - size / 2.0;
                        self.camera.zoom_by(2.0, at);
                    }
                    Kind::Solid => self.camera.zoom_by(2.0, Vec2::ZERO),
                }
                self.framed = Some((ids, self.camera));
            }
            Framing::Start if kind == Kind::Flat => {
                self.camera.frame_start(min.truncate(), max.truncate(), size, window);
            }
            _ => {
                self.camera.frame(min, max, size);
                if framing == Framing::Selection {
                    self.framed = Some((ids, self.camera));
                }
            }
        }
    }

    /// Goes where the game's camera starts, if the level says where.
    fn look_as_it_starts(&mut self, size: Vec2, window: Vec2) -> bool {
        let Some(look) = self.doc.resources().get("LevelLook") else {
            return false;
        };
        match self.camera.kind {
            Kind::Flat => {
                let Some((center, zoom)) = crate::dots::start_2d(look, window) else {
                    return false;
                };
                self.camera.center = center;
                self.camera.zoom = ((size / window.max(Vec2::ONE)).min_element() * zoom).clamp(0.02, 64.0);
            }
            Kind::Solid => {
                let Some((position, turn, _)) = crate::dots::start_3d(look) else {
                    return false;
                };
                let to = crate::dots::vector(look, "/camera/look_at");
                let (yaw, pitch, _) = turn.to_euler(glam::EulerRot::YXZ);
                self.camera = Camera {
                    position,
                    yaw,
                    pitch,
                    distance: to.map_or(self.camera.distance, |to| to.distance(position).clamp(0.5, 60.0)),
                    parallel: false,
                    ..self.camera
                };
            }
        }
        true
    }

    fn middle_of_selection(&self) -> Option<Vec3> {
        let (min, max) = self.extent(self.selection.ids(), self.camera.kind)?;
        Some((min + max) / 2.0)
    }

    /// Shows the selection, if the camera has a place yet.
    fn reveal(&mut self) {
        self.framing = self.framing.or(Some(Framing::Reveal));
    }

    /// Whether the camera goes along with the selection.
    pub fn is_following(&self) -> bool {
        self.follow.is_some()
    }

    pub fn follow(&mut self, on: bool) {
        self.follow = self.middle_of_selection().filter(|_| on);
        if self.follow.is_some() {
            self.reveal();
        }
    }

    /// Goes where the selection went.
    pub fn go_along(&mut self) {
        if let Some(before) = self.follow {
            self.follow = self.middle_of_selection();
            if let Some(now) = self.follow {
                match self.camera.kind {
                    Kind::Flat => self.camera.center += (now - before).truncate(),
                    Kind::Solid => self.camera.position += now - before,
                }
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

    #[test]
    fn a_level_never_shown_is_framed_when_it_is() {
        let mut level = Level::open(&file("never_shown"), "main.json").unwrap();
        let all = level.doc.ids().to_vec();
        level.lock(&all, true);
        level.hide(&all, true);
        let seen = level.view();
        level.set_view(&seen);
        assert_eq!(
            level.framing,
            Some(Framing::Start),
            "the camera it began with isn't a choice"
        );
        level.framing = None;
        level.camera.center.x = 40.0;
        let seen = level.view();
        let mut again = Level::open(&file("never_shown"), "main.json").unwrap();
        again.set_view(&seen);
        assert_eq!((again.framing, again.camera), (None, level.camera));
        assert_eq!(again.locked, level.locked);
        assert!(!again.hidden.is_empty(), "what the eye hid stays hidden");
        assert_eq!(again.hidden, level.hidden);
    }

    /// A level file with one entity, in a folder of its own.
    fn file(name: &str) -> PathBuf {
        let path = settings::folder().unwrap().join(name).join("main.json");
        let mut doc = Document::new();
        doc.edit("Add", |tx| tx.spawn(crab(1)));
        settings::write_file(&path, &doc.text()).unwrap();
        path
    }

    fn crab(at: u32) -> crate::document::Entity {
        crate::document::Entity::new(serde_json::json!({ "Crab": { "at": at } }))
    }

    fn add(level: &mut Level, at: u32) -> Id {
        level.doc.edit("Add", |tx| tx.spawn(crab(at)))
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
