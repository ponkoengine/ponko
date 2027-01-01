//! The state of the whole editor: the open project and its levels, the
//! running game, the log. Panels, tools and commands get it as `&mut
//! Editor`. What must wait until nobody is drawing (opening a tab, running
//! another command) is asked for with [`Editor::request`].

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use eframe::egui;
use serde_json::Value;

use crate::document::{Document, Id};
use crate::elsewhere::Elsewhere;
use crate::folders::Item;
use crate::game_view::GameView;
use crate::import::{Import, Target};
use crate::layers::Layers;
use crate::level::Level;
use crate::log::{Level as Weight, Log};
use crate::palette::Palette;
use crate::placing::Placer;
use crate::preview::Preview;
use crate::problems::Place;
use crate::project::{AssetKind, PROJECT, Project};
use crate::rearrange;
use crate::runner::Runner;
use crate::schema::Catalog;
use crate::settings::{Settings, Workspace};
use crate::sheet::Sheets;
use crate::stage::{Gpu, Stage};
use crate::start::Start;
use crate::theme::size;
use crate::thumbnails::Thumbnails;
use crate::view::Kind;
use crate::{asset_settings, commands, inside, land, live, maps, painter, recovery};

/// Something to do once the current frame is drawn.
pub enum Request {
    /// Run the command with this id.
    Command(&'static str),
    /// Bring the panel with this id to the front, opening it if needed.
    Panel(&'static str),
    /// Open one more panel of this kind, beside the first.
    Another(&'static str),
    /// Show an asset: a level in a view, others in their editor.
    Open(String),
    /// Open an asset and show one entity in it, by its id in the file.
    Show(String, Option<Id>),
    /// Show the view of the level that commands are for, if a page of
    /// something else is in front of it.
    LevelInFront,
    /// Edit the prefab of an instance where it stands, with this part of it
    /// selected; or in a tab of its own.
    Enter(Id, Option<String>, bool),
    /// Go back from prefabs edited where they stand to this level.
    Back(String),
    /// Open a project, asking first if something in the open one is unsaved.
    OpenProject(PathBuf),
    /// Open a project now, whatever happens to the open one.
    SwitchProject(PathBuf),
    /// The tabs of an asset, or of all in a folder, go on under a new name.
    Renamed(String, String),
    ResetLayout,
    /// Show a file or folder in the system's file manager.
    Reveal(PathBuf),
    /// Show an asset large, over the window.
    Preview(String),
}

/// What is about to be closed while something in it is unsaved.
#[derive(Debug, Clone, PartialEq)]
pub enum Leaving {
    Level(String),
    Project,
    /// The project, for the form for a new one.
    NewProject,
    /// The project, for the one in this folder.
    OpenProject(PathBuf),
    Window,
}

/// A short message in the corner.
pub struct Toast {
    pub weight: Weight,
    pub text: String,
    pub since: Instant,
    /// The text of a button on it, and the command that it runs.
    pub button: Option<(&'static str, &'static str)>,
}

/// Levels are opened and closed by the dock; see `dock.rs`.
pub struct Editor {
    pub ctx: egui::Context,
    /// None without a GPU, as in tests.
    pub gpu: Option<Gpu>,
    pub settings: Settings,
    pub start: Start,
    pub project: Option<Project>,
    pub workspace: Workspace,
    pub catalog: Catalog,
    /// The names for ranges of `z`, from the project file.
    pub layers: Layers,
    pub(crate) levels: Vec<Level>,
    /// The files that a page edits, such as materials.
    pub sheets: Sheets,
    /// How the open menus are looked at.
    pub menus: crate::menus::Menus,
    /// How the open animation graphs are looked at.
    pub graphs: crate::graphs::Graphs,
    /// The animation that is worked on.
    pub timelines: crate::timelines::Timelines,
    /// Goes up when an image or a model changed: what shows them is drawn
    /// anew.
    pub drawn: u64,
    /// Goes up when a shader did, with its name.
    pub shaders: (u64, String),
    /// Goes up when a material did: what shows it is told.
    pub materials: u64,
    /// The name of the level in front.
    active: Option<String>,
    pub runner: Runner,
    pub running: crate::running::Running,
    /// The running game in this window.
    pub game: GameView,
    /// Games that run without the editor's doing.
    pub elsewhere: Elsewhere,
    /// The way in for scripts and agents.
    pub outside: crate::outside::Outside,
    /// The levels whose light is being baked.
    pub bakes: crate::bake::Bakes,
    pub log: Log,
    pub thumbnails: Thumbnails,
    pub toasts: Vec<Toast>,
    pub palette: Option<Palette>,
    pub new_component: Option<crate::new_component::Form>,
    /// The ready effects, while one can be chosen.
    pub gallery: Option<crate::effects::gallery::Gallery>,
    /// To be opened once it is known which program is for code.
    pub code_wanted: Option<Place>,
    /// Where the last game started, to start it there again.
    pub played_from: crate::playing::From,
    /// The helper that puts changed code into a running game, while it is
    /// missing.
    pub helper: crate::playing::Helper,
    pub preview: Option<Preview>,
    /// The files the arrow keys go through in the preview.
    pub preview_among: Vec<String>,
    /// What the Files panel is to show next: an asset, or `uses:` and one.
    pub show_in_files: Option<String>,
    /// The files selected in the Files panel last, if nothing in a level
    /// was selected since: the inspector shows how they are used.
    pub chosen_files: Vec<String>,
    /// Whether the files are shown over the view for one drag.
    pub drawer: bool,
    /// Files on their way in from the system's file manager.
    pub import: Import,
    /// What was done with files, and is asked before it is.
    pub files: rearrange::Files,
    /// The files that say how assets are used, as they were read.
    pub asset_settings: asset_settings::Texts,
    /// The languages of the project.
    pub texts: crate::texts::Texts,
    /// What is dragged over a level's view.
    pub placer: Placer,
    /// The frame in which the Files panel last had the keys.
    keys_at: Option<u64>,
    /// The frame in which the settings last waited for a key.
    pub captures: Option<u64>,
    plain_keys_at: Option<u64>,
    /// Whether the keys of the tool in use are shown in the view.
    pub shows_keys: bool,
    /// Whether other programs are opened and sounds start by themselves:
    /// not while pictures are made.
    pub opens_programs: bool,
    /// Asked for in a bar across the window.
    pub leaving: Option<Leaving>,
    /// Asked before a game starts that lacks something, in the same way.
    pub question: Option<crate::physics::Question>,
    /// What the person played without, so as not to ask again.
    pub waived: Vec<crate::physics::Need>,
    /// The entity or folder whose name is being edited in the hierarchy.
    pub renaming: Option<Item>,
    /// While the pointer is over the hierarchy: the entities its search found.
    pub found: Option<Vec<Id>>,
    /// The search of the hierarchy is to have the keys.
    pub finding: bool,
    /// The search of the settings is to have the keys.
    pub find_setting: bool,
    /// The last entities copied, and text the system just pasted.
    pub copied: Option<String>,
    pub paste_text: Option<String>,
    /// What was asked for while something was typed: the field, and the
    /// commands, which run once it has taken over what it shows.
    pub after_typing: Option<(egui::Id, Vec<&'static str>)>,
    /// The window was to be closed then.
    pub closes: bool,
    /// The id of the view tool in use.
    pub tool: &'static str,
    /// Whether that tool is in the middle of something: keys are for it.
    pub tool_busy: bool,
    /// Whether a page that is shown still loads what it draws, for tests.
    pub page_loads: bool,
    /// Whether a project is built before anybody presses Play, for its
    /// components and so that Play starts at once.
    pub builds_ahead: bool,
    /// Whether the window may close now.
    pub quit: bool,
    /// What was just done to many entities, for the status bar.
    done: Option<(String, Instant)>,
    requests: Vec<Request>,
    picked: Option<Receiver<PathBuf>>,
    kept: Instant,
}

impl Editor {
    pub fn new(ctx: &egui::Context, gpu: Option<Gpu>, settings: Settings) -> Self {
        let mut catalog = Catalog::default();
        catalog.add(&crate::stage::components(), false);
        Self {
            ctx: ctx.clone(),
            gpu,
            start: Start::new(&settings),
            settings,
            project: None,
            workspace: Workspace::default(),
            catalog,
            layers: Layers::default(),
            levels: Vec::new(),
            sheets: Sheets::default(),
            menus: crate::menus::Menus::default(),
            graphs: crate::graphs::Graphs::default(),
            timelines: crate::timelines::Timelines::default(),
            drawn: 0,
            shaders: (0, String::new()),
            materials: 0,
            active: None,
            runner: Runner::new(ctx),
            running: crate::running::Running::default(),
            game: GameView::new(ctx),
            elsewhere: Elsewhere::default(),
            outside: crate::outside::Outside::default(),
            bakes: crate::bake::Bakes::default(),
            log: Log::default(),
            thumbnails: Thumbnails::default(),
            toasts: Vec::new(),
            palette: None,
            new_component: None,
            gallery: None,
            code_wanted: None,
            played_from: Default::default(),
            helper: Default::default(),
            preview: None,
            preview_among: Vec::new(),
            show_in_files: None,
            chosen_files: Vec::new(),
            drawer: false,
            import: Import::default(),
            files: rearrange::Files::default(),
            asset_settings: asset_settings::Texts::default(),
            texts: crate::texts::Texts::default(),
            placer: Placer::default(),
            keys_at: None,
            captures: None,
            plain_keys_at: None,
            shows_keys: false,
            opens_programs: true,
            leaving: None,
            question: None,
            waived: Vec::new(),
            renaming: None,
            found: None,
            finding: false,
            find_setting: false,
            copied: None,
            paste_text: None,
            after_typing: None,
            closes: false,
            tool: "move",
            tool_busy: false,
            page_loads: false,
            builds_ahead: true,
            quit: false,
            done: None,
            requests: Vec::new(),
            picked: None,
            kept: Instant::now(),
        }
    }

    // Requests ---------------------------------------------------------

    pub fn request(&mut self, request: Request) {
        self.requests.push(request);
        self.ctx.request_repaint();
    }

    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// Runs command `id` now, if it can run.
    pub fn run(&mut self, id: &str) {
        let command = commands::find(id);
        debug_assert!(command.is_some(), "there is no command {id:?}: see src/commands");
        if let Some(command) = command.filter(|c| c.can(self)) {
            let others = crate::menus::run(self, id) || crate::graphs::run(self, id);
            if !others && !crate::timelines::run(self, id) {
                (command.run)(self);
            }
            self.write_files();
            self.ctx.request_repaint();
        }
    }

    /// Whether something lies over the window that has the keys.
    pub fn is_covered(&self) -> bool {
        self.palette.is_some()
            || self.preview.is_some()
            || self.files.asking.is_some()
            || self.new_component.is_some()
            || self.gallery.is_some()
            || self.code_wanted.is_some()
            || !matches!(self.helper, crate::playing::Helper::Unasked)
            || self.running.left.is_some()
            || self.menus.styles.asking.is_some()
    }

    /// The Files panel has the keys in this frame.
    pub fn has_keys(&mut self, ctx: &egui::Context) {
        self.keys_at = Some(ctx.cumulative_frame_nr());
    }

    /// Letters and the like are a page's in this frame; shortcuts with Ctrl
    /// or Cmd go on.
    pub fn has_plain_keys(&mut self, ctx: &egui::Context) {
        self.plain_keys_at = Some(ctx.cumulative_frame_nr());
    }

    /// Whether they are.
    pub fn page_has_keys(&self) -> bool {
        let now = self.ctx.cumulative_frame_nr();
        self.plain_keys_at.is_some_and(|at| at + 1 >= now)
    }

    /// Whether the next key that is pressed is to be somebody's shortcut.
    pub fn asks_for_key(&self) -> bool {
        let now = self.ctx.cumulative_frame_nr();
        self.captures.is_some_and(|at| at + 1 >= now)
    }

    /// Whether the keys are the Files panel's, not the level's.
    pub fn panel_has_keys(&self) -> bool {
        let now = self.ctx.cumulative_frame_nr();
        if self.asks_for_key() || self.page_has_keys() {
            return true;
        }
        self.keys_at.is_some_and(|at| at + 1 >= now)
    }

    /// Files from outside can be dropped on `rect` in this frame.
    pub fn drop_spot(&self, rect: egui::Rect, target: Target) {
        self.import.spot(rect, target);
    }

    /// What files held over the window would go to.
    pub fn dropping_over(&self) -> Option<Target> {
        self.import.over().map(|(_, target)| target)
    }

    // Levels -----------------------------------------------------------

    /// The level in front.
    pub fn level(&self) -> Option<&Level> {
        let name = self.active.as_deref()?;
        self.levels.iter().find(|l| l.name == name)
    }

    pub fn level_mut(&mut self) -> Option<&mut Level> {
        self.level_and_catalog().0
    }

    pub fn level_and_catalog(&mut self) -> (Option<&mut Level>, &Catalog) {
        let name = self.active.as_deref();
        let level = self.levels.iter_mut().find(|l| Some(l.name.as_str()) == name);
        (level, &self.catalog)
    }

    /// The level in front, and what says where new things go in it.
    pub fn level_and_layers(&mut self) -> (Option<&mut Level>, &Catalog, &Layers) {
        let level = self.levels.iter_mut().find(|l| Some(&l.name) == self.active.as_ref());
        (level, &self.catalog, &self.layers)
    }

    pub fn level_and_project(&mut self) -> (Option<&mut Level>, Option<&Project>) {
        let name = self.active.as_deref();
        let level = self.levels.iter_mut().find(|l| Some(l.name.as_str()) == name);
        (level, self.project.as_ref())
    }

    pub fn level_is_active(&self, name: &str) -> bool {
        self.active.as_deref() == Some(name)
    }

    pub fn levels(&self) -> impl Iterator<Item = &Level> {
        self.levels.iter()
    }

    pub fn level_named(&self, name: &str) -> Option<&Level> {
        self.levels.iter().find(|l| l.name == name)
    }

    pub fn level_named_mut(&mut self, name: &str) -> Option<&mut Level> {
        self.levels.iter_mut().find(|l| l.name == name)
    }

    /// Takes the level called `name` out while its view is drawn with the
    /// editor at hand; [`put_level`](Self::put_level) puts it back.
    pub fn take_level(&mut self, name: &str) -> Option<Level> {
        let at = self.levels.iter().position(|l| l.name == name)?;
        Some(self.levels.swap_remove(at))
    }

    /// Ends the drag or the typing that is one step to undo.
    pub fn seal(&mut self) {
        for level in &mut self.levels {
            level.doc.seal();
        }
        self.sheets.seal();
        if self.sheets.is_busy() {
            // It is written in the next frame.
            self.ctx.request_repaint();
        }
    }

    /// Says in the status bar what was done to many entities at once.
    pub fn done(&mut self, text: String) {
        self.done = Some((text, Instant::now()));
    }

    /// What [`done`](Self::done) said a moment ago.
    pub fn done_now(&self) -> Option<&str> {
        let (text, since) = self.done.as_ref()?;
        (since.elapsed().as_secs() < 4).then_some(text.as_str())
    }

    pub fn put_level(&mut self, level: Level) {
        self.levels.push(level);
    }

    /// Brings level `name` to the front, or the prefab that is edited in it.
    pub fn set_active(&mut self, name: &str) {
        let name = self.innermost(name);
        if self.active.as_deref() != Some(&*name) {
            self.active = Some(name);
            self.renaming = None;
        }
    }

    /// Opens level or prefab `name` of the project for a tab of its own.
    ///
    /// # Errors
    /// Says what is wrong with the file.
    pub fn load_level(&mut self, name: &str) -> Result<(), String> {
        self.read_level(name)?;
        if self.level_named(name).is_some_and(|l| l.home.is_some()) {
            inside::let_go(self, name);
        }
        self.set_active(name);
        Ok(())
    }

    /// Reads level or prefab `name` of the project, unless it is open.
    ///
    /// # Errors
    /// Says what is wrong with the file.
    pub fn read_level(&mut self, name: &str) -> Result<(), String> {
        if self.level_named(name).is_none() {
            let project = self.project.as_ref().ok_or("no project is open")?;
            let mut level = Level::open(&project.file(name), name)?;
            if let Some(view) = self.workspace.views.get(name) {
                level.set_view(view);
            } else if level.doc.is_empty() && project.solid {
                level.camera.kind = Kind::Solid;
            }
            self.levels.push(level);
        }
        Ok(())
    }

    /// Forgets level `name` with the prefabs that are edited in it, saved or
    /// not.
    pub fn close_level(&mut self, name: &str) {
        inside::let_go(self, name);
        let mut names = self.in_tab(name);
        names.push(name.to_string());
        for name in &names {
            if let Some(level) = self.take_level(name) {
                if level.home.is_none() {
                    self.workspace.views.insert(level.name.clone(), level.view());
                }
                let others = self.levels.iter().flat_map(|l| l.doc.maps());
                let others: BTreeSet<_> = others.cloned().collect();
                maps::forget(&level.doc.maps().difference(&others).cloned().collect());
                // Offers nobody answered stay for the next time.
                recovery::forget(&level.path);
                if live::set(&level.path, None) {
                    self.prefab_changed(name);
                }
            }
        }
        if self.active.as_ref().is_some_and(|active| names.contains(active)) {
            let next = self.levels.iter().rev().find(|l| l.home.is_none());
            let next = next.map(|l| self.innermost(&l.name));
            self.active = next;
        }
    }

    /// Has the open levels go on under their new names after asset `from`,
    /// or the folder `from`, was renamed to `to`.
    pub fn renamed(&mut self, from: &str, to: &str) {
        let new_name = |name: &str| {
            let rest = name.strip_prefix(from)?;
            (rest.is_empty() || rest.starts_with('/')).then(|| format!("{to}{rest}"))
        };
        let Some(project) = &self.project else { return };
        for level in &mut self.levels {
            if let Some(name) = new_name(&level.name) {
                let path = project.file(&name);
                level.renamed(&name, path);
            }
            let outer = level.within.as_mut().map(|within| &mut within.outer);
            for other in [&mut level.inner, &mut level.home].into_iter().flatten().chain(outer) {
                if let Some(name) = new_name(other) {
                    *other = name;
                }
            }
        }
        if let Some(name) = self.active.as_deref().and_then(new_name) {
            self.active = Some(name);
        }
        maps::renamed(&project.file(from), &project.file(to));
        self.sheets.renamed(new_name, |name| project.file(name));
        let views = std::mem::take(&mut self.workspace.views);
        let moved = views
            .into_iter()
            .map(|(name, view)| (new_name(&name).unwrap_or(name), view));
        self.workspace.views = moved.collect();
        self.request(Request::Renamed(from.to_string(), to.to_string()));
    }

    /// Makes an empty level in folder `parent` and opens it.
    pub fn new_level(&mut self, parent: &str) {
        let Some(project) = &mut self.project else { return };
        let name = project.free_name(parent, "level", ".json");
        let text = blank_level(project).text();
        match crate::settings::write_file(&project.file(&name), &text) {
            Ok(()) => {
                project.rescan();
                self.request(Request::Open(name));
            }
            Err(error) => self.toast(Weight::Error, format!("Can't make {name}: {error}")),
        }
    }

    /// A new level as this project wants it.
    pub fn blank_level(&self) -> Document {
        self.project.as_ref().map_or_else(Document::new, blank_level)
    }

    /// Saves level `name`; whether that worked.
    pub fn save(&mut self, name: &str) -> bool {
        asset_settings::settle(self, true);
        let Some(level) = self.levels.iter_mut().find(|l| l.name == name) else {
            return true;
        };
        match level.save() {
            Ok(()) => true,
            Err(error) => {
                self.toast(Weight::Error, format!("Not saved: {error}"));
                false
            }
        }
    }

    /// Saves the level in front, with the prefabs that are edited in it.
    pub fn save_front(&mut self) -> bool {
        let Some(tab) = self.level().map(|l| self.tab_of(&l.name)) else {
            return true;
        };
        let mut names = self.in_tab(&tab);
        names.retain(|name| *name == tab || self.level_named(name).is_some_and(|l| l.doc.is_dirty()));
        self.save_each(&names)
    }

    pub fn save_all(&mut self) -> bool {
        asset_settings::settle(self, true);
        let unsaved = self.levels.iter().filter(|l| l.doc.is_dirty());
        let names: Vec<String> = unsaved.map(|l| l.name.clone()).collect();
        self.save_each(&names)
    }

    /// Saves all of `names`, even if one fails; whether none did.
    fn save_each(&mut self, names: &[String]) -> bool {
        let failed = names.iter().filter(|name| !self.save(name)).count();
        failed == 0
    }

    // Closing ----------------------------------------------------------

    fn unsaved_in(&self, what: &Leaving) -> Vec<String> {
        let inside = |level: &&Level| match what {
            Leaving::Level(name) => level.name == *name || self.tab_of(&level.name) == *name,
            Leaving::Project | Leaving::NewProject | Leaving::OpenProject(_) | Leaving::Window => true,
        };
        let dirty = self.levels.iter().filter(inside).filter(|l| l.doc.is_dirty());
        dirty.map(|l| l.name.clone()).collect()
    }

    /// Closes `what`, asking first if something in it is unsaved.
    pub fn leave(&mut self, what: Leaving) {
        asset_settings::settle(self, true);
        if self.unsaved_in(&what).is_empty() {
            self.leave_now(&what);
        } else {
            self.leaving = Some(what);
        }
    }

    /// The names of the unsaved levels the question in
    /// [`leaving`](Self::leaving) is about.
    pub fn leaving_unsaved(&self) -> Vec<String> {
        self.leaving
            .as_ref()
            .map_or_else(Vec::new, |what| self.unsaved_in(what))
    }

    /// The answer to the question: save first, or not.
    pub fn answer_leaving(&mut self, save: bool) {
        let Some(what) = self.leaving.take() else { return };
        let saved = !save || self.save_each(&self.unsaved_in(&what));
        if saved {
            self.leave_now(&what);
        }
    }

    fn leave_now(&mut self, what: &Leaving) {
        match what {
            Leaving::Level(name) => self.close_level(name),
            Leaving::Project => self.close_project(),
            Leaving::NewProject => {
                self.close_project();
                self.start.new_project();
            }
            // Closes the open one once the other is known to be a project.
            Leaving::OpenProject(folder) => self.request(Request::SwitchProject(folder.clone())),
            Leaving::Window => {
                self.close_project();
                self.quit = true;
            }
        }
    }

    // Projects ---------------------------------------------------------

    /// Opens the project in `root`, after closing the one that is open.
    pub fn open_project(&mut self, root: &Path) {
        match Project::open(root, &self.ctx) {
            Ok(project) => {
                self.close_project();
                self.timelines.forget();
                self.settings.remember(&project.root, &project.name);
                self.workspace = Workspace::load(&project.root);
                self.log.open(&project.root);
                self.catalog.forget_game();
                self.thumbnails = Thumbnails::default();
                let cached = project.root.join("target/ponko-editor/components.json");
                let list = std::fs::read(cached)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
                if let Some(list) = list {
                    self.catalog.add(&list, true);
                }
                self.runner.open(&project.root, self.builds_ahead);
                self.runner.program.clone_from(&self.workspace.play.program);
                self.layers.read(&project.root);
                self.layers.chosen.clone_from(&self.workspace.layer);
                self.texts = crate::texts::Texts::default();
                self.project = Some(project);
                self.know_project();
                rearrange::opened(self);
            }
            Err(error) => self.toast(Weight::Error, error),
        }
    }

    /// Learns what the project file says, as it is on its page.
    pub fn know_project(&mut self) {
        let Some(project) = &mut self.project else { return };
        let text = live::read(&project.file(PROJECT)).ok();
        let text = text.and_then(|bytes| String::from_utf8(bytes).ok());
        let Some((file, _)) = text.and_then(|text| ponko::project::ProjectFile::parse(&text).ok()) else {
            return;
        };
        project.solid |= matches!(file.physics.gravity, Some(ponko::project::Gravity::Solid(_)));
        project.sizes = project.in_code.with(&file);
        self.outside.own.commands = file.commands.unwrap_or_default();
        let list = |of: &Option<Vec<String>>| of.clone().unwrap_or_default();
        self.catalog
            .take_layers(&list(&file.physics.layers), &file.physics.apart.unwrap_or_default());
    }

    fn close_project(&mut self) {
        self.stop_playing();
        self.runner.close();
        self.game.forget();
        self.elsewhere = Elsewhere::default();
        self.sheets.seal();
        self.go_on_with_sheets();
        self.sheets = Sheets::default();
        for level in std::mem::take(&mut self.levels) {
            if level.home.is_none() {
                self.workspace.views.insert(level.name.clone(), level.view());
            }
            maps::forget(level.doc.maps());
            recovery::forget(&level.path);
            live::set(&level.path, None);
        }
        if let Some(project) = self.project.take() {
            maps::close(&project.assets_folder());
            self.workspace.save(&project.root);
        }
        self.active = None;
        self.question = None;
        self.waived.clear();
        self.start = Start::new(&self.settings);
    }

    /// Asks the system for a project folder; the window stays alive.
    pub fn pick_project(&mut self) {
        if !self.opens_programs {
            return;
        }
        let (send, picked) = channel();
        let dialog = rfd::AsyncFileDialog::new().set_title("Open a project folder");
        let dialog = match self.settings.recent.first().and_then(|r| r.path.parent()) {
            Some(folder) => dialog.set_directory(folder),
            None => dialog,
        };
        // Asked for here, on the main thread, as macOS wants it.
        let answer = dialog.pick_folder();
        let ctx = self.ctx.clone();
        let wait = move || {
            if let Some(folder) = pollster::block_on(answer) {
                let _ = send.send(folder.path().to_path_buf());
                ctx.request_repaint();
            }
        };
        if std::thread::Builder::new().name("dialog".into()).spawn(wait).is_ok() {
            self.picked = Some(picked);
        }
    }

    // Every frame ------------------------------------------------------

    /// Takes in what happened outside: files, the game, the build.
    pub fn update(&mut self) {
        if let Some(folder) = self.picked.as_ref().and_then(|p| p.try_recv().ok()) {
            self.picked = None;
            self.request(Request::OpenProject(folder));
        }
        if let Some(changes) = self.project.as_mut().and_then(Project::poll) {
            self.assets_changed(&changes.written, &changes.gone);
            rearrange::look(self);
        }
        asset_settings::settle(self, false);
        if let Some(project) = &self.project {
            self.thumbnails.work(&self.ctx, self.gpu.as_ref(), project);
            self.texts.look(project);
        }
        painter::watch(self);
        crate::blocks::watch(self);
        crate::land::watch(self);
        crate::scatter::watch(self);
        self.write_files();
        self.go_on_with_sheets();
        self.share_prefabs();
        for event in self.runner.poll() {
            self.take_played(event);
        }
        crate::bake::poll(self);
        self.update_running();
        self.update_game();
        self.update_elsewhere();
        // Not in the middle of a drag, which it would hold up.
        let dragging = self.ctx.input(|i| i.pointer.any_down());
        if self.kept.elapsed().as_secs() >= u64::from(self.settings.keep_every()) && !dragging {
            self.kept = Instant::now();
            for level in &mut self.levels {
                level.keep_for_recovery();
            }
        }
        self.toasts.retain(|t| t.since.elapsed().as_secs_f32() < toast_time(t));
        if !self.toasts.is_empty() {
            self.ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    pub fn assets_changed(&mut self, written: &[String], gone: &[String]) {
        let mut touched = [written, gone].concat();
        if let Some(project) = &self.project {
            // What is said of files changed: they look different.
            let said = touched.iter().filter(|name| crate::index::is_settings(name));
            let about = said.flat_map(|file| asset_settings::assets_of(project, file).cloned());
            let about: Vec<String> = about.collect();
            touched.extend(about);
            if touched.iter().any(|name| name == PROJECT) {
                self.layers.read(&project.root);
            }
        }
        if touched.iter().any(|name| name == PROJECT) {
            self.know_project();
        }
        if let Some(project) = self.project.as_ref().filter(|_| !touched.is_empty()) {
            self.thumbnails.forget(&project.index.affected(&touched));
        }
        self.sheets.look_at(&touched);
        self.look_at_maps(&touched);
        for level in &mut self.levels {
            for name in &touched {
                if level.name != *name {
                    level.file_changed(name);
                } else if written.contains(name) {
                    level.look_at_file();
                }
            }
        }
        let project = self.project.as_ref();
        let kind = |name: &String| project.map_or_else(|| crate::project::kind_of(name), |p| p.kind(name));
        let drawn = |name: &String| {
            matches!(
                kind(name),
                AssetKind::Image | AssetKind::Model | AssetKind::Terrain | AssetKind::Other
            )
        };
        let materials: Vec<String> = written
            .iter()
            .filter(|name| kind(name) == AssetKind::Material)
            .cloned()
            .collect();
        let shaders = touched.iter().filter(|name| kind(name) == AssetKind::Shader);
        let shaders: Vec<String> = shaders.cloned().collect();
        // What was in a file that is gone isn't known any more: it may have
        // been a material.
        let lost = |name: &String| kind(name) == AssetKind::Text;
        let all = touched.iter().any(drawn) || gone.iter().any(lost);
        if all {
            self.drawn += 1;
            for level in &mut self.levels {
                level.redraw();
            }
        } else {
            for name in &materials {
                self.material_shown(name);
            }
            for name in &shaders {
                self.shader_shown(name);
            }
        }
    }

    /// Looks at tile maps and tilesets that something else may have written.
    fn look_at_maps(&mut self, names: &[String]) {
        let Some(project) = &self.project else { return };
        let mine = names.iter().filter(|name| maps::look_at(&project.file(name)));
        let ground = |name: &String| land::store::is_theirs(&project.file(name));
        let mine: Vec<(String, bool)> = mine.map(|name| (name.clone(), ground(name))).collect();
        for (name, ground) in mine {
            let text = format!("Another program changed {name}. What is painted here stays, and is written on saving.");
            self.toast_with(Weight::Warn, text, ground.then_some(("Take Theirs", land::THEIRS)));
        }
    }

    /// Has everything that shows material `name` show it as it is now.
    pub fn material_shown(&mut self, name: &str) {
        self.materials += 1;
        for level in &mut self.levels {
            level.material_changed(name);
        }
        self.ctx.request_repaint();
    }

    /// Has everything that shows something with shader `name` show it as its
    /// file is now. One that is broken for a moment stays as it was.
    fn shader_shown(&mut self, name: &str) {
        self.shaders = (self.shaders.0 + 1, name.to_string());
        for level in &mut self.levels {
            level.shader_changed(name);
        }
        self.ctx.request_repaint();
    }

    /// Says something in the corner of the window for a few seconds.
    pub fn toast(&mut self, weight: Weight, text: impl Into<String>) {
        self.toast_with(weight, text, None);
    }

    /// The same with a button that runs a command: its text and the id.
    pub fn toast_with(
        &mut self,
        weight: Weight,
        text: impl Into<String>,
        button: Option<(&'static str, &'static str)>,
    ) {
        let text = text.into().replace("ponko: ", "");
        self.toasts.retain(|t| t.text != text);
        self.toasts.push(Toast {
            weight,
            text,
            since: Instant::now(),
            button,
        });
        self.ctx.request_repaint();
    }

    pub fn open_url(&self, url: &str) {
        self.ctx.open_url(egui::OpenUrl::new_tab(url));
    }

    /// Counts by which panels know that their rows are out of date.
    pub fn problems(&self) -> HashMap<Id, String> {
        let stage = self.level().and_then(Level::stage_now);
        let list = stage.into_iter().flat_map(Stage::problems);
        list.map(|(id, component, why)| (id, format!("{component}: {why}")))
            .collect()
    }
}

fn blank_level(project: &Project) -> Document {
    if project.solid {
        Document::new_3d()
    } else {
        Document::new()
    }
}

/// How long a toast stays: longer for more text.
fn toast_time(toast: &Toast) -> f32 {
    let stays = toast.weight == Weight::Error || toast.button.is_some();
    let base = if stays { 6.0 } else { 3.0 };
    base + toast.text.len() as f32 / (size::BODY * 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Document, Entity};

    /// An editor with a small project open, and its level.
    fn editor(name: &str) -> Editor {
        let root = crate::settings::folder().unwrap().join(name);
        let _ = std::fs::remove_dir_all(&root);
        let write = |file: &str, text: &str| crate::settings::write_file(&root.join(file), text).unwrap();
        write("Cargo.toml", "[package]\nname = \"reef\"\n");
        write("assets/levels/main.json", &Document::new().text());
        let mut editor = Editor::new(&egui::Context::default(), None, Settings::default());
        editor.builds_ahead = false;
        editor.open_project(&root);
        editor.load_level("levels/main.json").unwrap();
        editor
    }

    fn change(editor: &mut Editor) {
        let level = editor.level_mut().unwrap();
        let entity = Entity::new(serde_json::json!({ "Crab": 1 }));
        level.doc.edit("Add", |tx| tx.spawn(entity));
    }

    #[test]
    fn another_project_is_opened_only_once_unsaved_levels_are_answered_for() {
        let mut editor = editor("switching");
        change(&mut editor);
        let other = PathBuf::from("other");
        let to_other = |editor: &mut Editor| {
            let asked = editor.take_requests();
            asked
                .iter()
                .any(|r| matches!(r, Request::SwitchProject(p) if *p == other))
        };
        editor.leave(Leaving::OpenProject(other.clone()));
        assert_eq!(editor.leaving_unsaved(), ["levels/main.json"]);
        assert!(!to_other(&mut editor));
        editor.leaving = None; // Cancel.
        assert!(editor.level().unwrap().doc.is_dirty(), "everything is as it was");

        editor.leave(Leaving::OpenProject(other.clone()));
        editor.answer_leaving(true);
        assert!(to_other(&mut editor));
        assert!(!editor.level().unwrap().doc.is_dirty(), "saved");

        change(&mut editor);
        editor.leave(Leaving::NewProject);
        assert!(!editor.start.asks_for_name());
        editor.answer_leaving(false);
        assert!(editor.project.is_none() && editor.start.asks_for_name());
    }

    #[test]
    fn a_renamed_folder_takes_its_open_levels_along() {
        let mut editor = editor("renaming");
        change(&mut editor);
        editor.level_mut().unwrap().keep_for_recovery();
        let assets = editor.project.as_ref().unwrap().assets_folder();
        std::fs::rename(assets.join("levels"), assets.join("maps")).unwrap();
        editor.renamed("levels", "maps");
        assert_eq!(editor.level().map(|l| l.name.as_str()), Some("maps/main.json"));
        let there = Level::open(&assets.join("maps/main.json"), "maps/main.json").unwrap();
        assert_eq!(there.offers.len(), 1, "what was kept of it came along");
        assert!(editor.save("maps/main.json"));
        assert!(!assets.join("levels").exists(), "nothing is written to the old place");
        editor.renamed("map", "chart");
        assert!(editor.level_named("maps/main.json").is_some(), "another folder's name");
    }
}
