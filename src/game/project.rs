//! A game that starts from its project file ([`Game::from_project`]):
//! what the file says goes into the builder, what only a running game can
//! take is done around the setups, and the first level is loaded.

use glam::{UVec2, Vec2};
use serde_json::{Value, json};
use std::path::Path;

use super::Game;
use crate::ctx::Ctx;
use crate::error::{Error, ErrorKind};
use crate::project::{Gravity, Project, ProjectFile, RunningProject};

/// A project and what it made of the builder, to see what code changes.
pub(super) type Made = (RunningProject, Settings);
type Settings = Vec<(&'static str, Value)>;

impl Game {
    /// Describes a game by its project file, `assets/project.json`: title,
    /// icon, window, physics, keys, languages, sound, quality and the level
    /// it starts with. See [`ponko::project`](mod@crate::project).
    ///
    /// What is called after it counts more than the file. The level is loaded
    /// after the game's [`setup`](Self::setup)s, unless one of them loaded a
    /// level. One that spawns entities has to, with
    /// [`Ctx::load_start_level`]: a level replaces what was there. What is wrong in the
    /// file is printed with its line, and the rest counts.
    ///
    /// ```no_run
    /// use ponko::prelude::*;
    /// # const _: &str = stringify!(
    /// Game::from_project(ponko::project!())
    /// # );
    /// # Game::from_project(ponko::project!("assets/coin_dash/project.json"))
    ///     .sim_system(|ctx: &mut Ctx| { /* the rules */ })
    ///     .run();
    /// ```
    pub fn from_project(project: Project) -> Self {
        let (file, text, mut problems) = project.load();
        let title = file.title.clone().unwrap_or_else(|| project.game().to_string());
        let size = file.window.size.unwrap_or(UVec2::new(1280, 720));
        let mut game = Self::new(title, size.x, size.y);
        if let Some(id) = &file.id {
            game = game.app_id(id);
        }
        if let Some(version) = project.version() {
            game = game.crash_reports(crate::crash::CrashReports::default().game_version(version));
        }
        if let Some(size) = file.window.pixel_art {
            game = game.pixel_art(size.x, size.y);
        }
        if let Some(color) = file.window.bars {
            game = game.with_bars(color);
        }
        if let Some(fit) = file.window.fit {
            game = game.window_fit(fit);
        }
        if let Some(on) = file.window.resizable {
            game = game.resizable(on);
        }
        if let Some(on) = file.window.fullscreen {
            game = game.fullscreen(on);
        }
        if let Some(on) = file.window.vsync {
            game = game.vsync(on);
        }
        if let Some(ticks) = file.physics.ticks {
            game = game.fixed_hz(ticks);
        }
        match file.physics.gravity {
            None => {}
            #[cfg(feature = "physics")]
            Some(Gravity::Flat(gravity)) => game = game.physics(gravity),
            #[cfg(feature = "physics3d")]
            Some(Gravity::Solid(gravity)) => game = game.physics3d(gravity),
            #[cfg(not(all(feature = "physics", feature = "physics3d")))]
            Some(other) => {
                let (d, feature) = match other {
                    Gravity::Flat(_) => ("2D", "physics"),
                    Gravity::Solid(_) => ("3D", "physics3d"),
                };
                problems.push(crate::project::at(
                    &text,
                    &["physics", "gravity"],
                    &format!("this game is built without {d} physics; turn on ponko's cargo feature `{feature}`"),
                ));
            }
        }
        #[cfg(any(feature = "physics", feature = "physics3d"))]
        {
            game.collision_layers = layers(&file, &text, &mut problems);
        }
        for problem in &problems {
            ponko_base::say!(Error in project.name(), "assets/{}: {problem}", project.name());
        }
        let made = game.settings();
        let running = RunningProject {
            file,
            name: project.name().to_string(),
            problems,
            set_in_code: Vec::new(),
        };
        game.project = Some(Box::new((running, made)));
        game
    }

    /// The window's title and the name tools see, instead of the one the
    /// game was made with.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("Crabs", 800, 600).title("Crabs (demo)").run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.window.settings().title, "Crabs (demo)");
    /// });
    /// ```
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// The window's size in (logical) pixels, instead of the one the game was
    /// made with.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("Crabs", 800, 600).window_size(1280, 720).run_headless_with(0, |ctx| {
    ///     assert_eq!(ctx.window_size(), vec2(1280.0, 720.0));
    /// });
    /// ```
    pub fn window_size(mut self, width: u32, height: u32) -> Self {
        (self.width, self.height) = (width, height);
        self
    }

    /// What the builder holds of the settings a project file has.
    fn settings(&self) -> Settings {
        #[cfg_attr(not(any(feature = "physics", feature = "physics3d")), allow(unused_mut))]
        let mut list = vec![
            ("title", json!(self.title)),
            ("id", json!(self.app_id)),
            ("window.size", json!([self.width, self.height])),
            (
                "window.pixel_art",
                json!(self.pixel_art.map(|p| p.resolution.to_array())),
            ),
            ("window.bars", json!(self.bars)),
            ("window.fit", json!(self.window_fit)),
            ("window.resizable", json!(self.resizable)),
            ("window.fullscreen", json!(self.fullscreen)),
            ("window.vsync", json!(self.vsync)),
            ("physics.ticks", json!(self.fixed_hz)),
        ];
        #[cfg(feature = "physics")]
        list.push(("physics.gravity", json!(self.gravity.map(|g| g.to_array()))));
        #[cfg(feature = "physics3d")]
        list.push(("physics.gravity", json!(self.gravity3d.map(|g| g.to_array()))));
        #[cfg(any(feature = "physics", feature = "physics3d"))]
        {
            let layers = &self.collision_layers;
            let names: Vec<&str> = layers.names().collect();
            let pairs = names
                .iter()
                .enumerate()
                .flat_map(|(i, a)| names[i..].iter().map(move |b| (*a, *b)));
            let apart: Vec<_> = pairs.filter(|(a, b)| !layers.touch(a, b)).collect();
            list.push(("physics.layers", json!(names)));
            list.push(("physics.apart", json!(apart)));
        }
        list
    }

    /// Hands the project to the game that starts, with what code changed.
    pub(super) fn start_project(&mut self, ctx: &mut Ctx) {
        ctx.own_settings = self.own_settings.take();
        let Some(project) = self.project.take() else { return };
        let (mut project, made) = *project;
        let now = self.settings();
        project.set_in_code = std::iter::zip(made, now)
            .filter(|((_, made), (_, now))| made != now)
            .map(|(_, (key, now))| (key.to_string(), now))
            .collect();
        ctx.project = Some(Box::new(project));
    }
}

/// The collision layers of a project.
#[cfg(any(feature = "physics", feature = "physics3d"))]
fn layers(file: &ProjectFile, text: &str, problems: &mut Vec<String>) -> crate::collision::CollisionLayers {
    let names = file.physics.layers.clone().unwrap_or_default();
    let mut layers = crate::collision::CollisionLayers::from_names(names).unwrap_or_else(|why| {
        problems.push(crate::project::at(text, &["physics", "layers"], &why));
        Default::default()
    });
    for [a, b] in file.physics.apart.iter().flatten() {
        if let Err(why) = layers.set_touch(a, b, false) {
            problems.push(crate::project::at(text, &["physics", "apart"], &why));
        }
    }
    layers
}

/// The file with all languages; without it each has one of its own.
const ALL_TEXTS: &str = "lang/texts.csv";

/// Before the game's setups: what they may want to use or change.
pub(super) fn before_setups(ctx: &mut Ctx) {
    let Some(mut project) = ctx.project.take() else {
        ctx.read_own_settings(None);
        return;
    };
    let file = &project.file;
    let mut wrong = Vec::new();
    let mut tell = |key: &str, done: Result<(), Error>| {
        if let Err(e) = done {
            wrong.push(format!("\"{key}\": {e}"));
        }
    };
    if ctx.assets.watcher.on()
        && let Ok(path) = crate::assets::resolve(&project.name)
    {
        ctx.assets
            .watcher
            .watch(&project.name, path, crate::hot_reload::Asset::Project);
    }
    for (key, why) in ctx.read_own_settings(file.game.as_ref()) {
        tell(&format!("game.{key}"), Err(Error::new(ErrorKind::Json, why)));
    }
    if let Some(input) = &file.input {
        tell("input", ctx.load_actions(input));
    }
    let languages = file.languages.as_deref().unwrap_or_default();
    if !languages.is_empty() && ctx.assets.asset_sources.locate(ALL_TEXTS).is_some() {
        tell(
            "languages",
            ctx.assets.load_languages(&mut ctx.world, ALL_TEXTS, languages),
        );
    } else {
        for language in languages {
            let path = format!("lang/{language}.json");
            tell("languages", ctx.assets.try_load_strings(&mut ctx.world, &path));
        }
    }
    if let Some(mixer) = &file.sound {
        tell("sound", ctx.audio.try_load_mixer(mixer));
    }
    if let Some(theme) = &file.theme {
        // What is wrong in it the UI says itself.
        ctx.ui.load_theme(theme);
    }
    #[cfg(feature = "3d")]
    if let Some(quality) = file.quality.here()
        && ctx.scene3d.is_auto_quality()
    {
        ctx.scene3d.set_quality(quality.into());
        ctx.follow_msaa();
    }
    if let Some(icon) = &file.icon
        && !ctx.headless
        && !cfg!(target_arch = "wasm32")
    {
        tell("icon", ctx.show_project_icon(icon));
    }
    for problem in &wrong {
        ponko_base::say!(Error in &project.name, "assets/{}: {problem}", project.name);
    }
    project.problems.extend(wrong);
    ctx.project = Some(project);
}

/// After the game's setups: the first level, unless one of them loaded one.
/// `there` is how many entities there were before them.
pub(super) fn after_setups(ctx: &mut Ctx, there: usize) -> Result<(), Error> {
    if ctx.scene_loads == 0
        && let Some(level) = ctx.start_level()
    {
        let made = ctx.world.len().saturating_sub(there);
        if made > 0 {
            return Err(Error::new(
                ErrorKind::Invalid,
                format!(
                    "the game's setup made {made} entities, and loading the first level ({level}) would take them \
                     away: call ctx.load_start_level()? before making them"
                ),
            ));
        }
        ctx.load_start_level()?;
        ctx.apply_commands();
        ctx.follow_msaa();
    }
    let set = ctx.own_settings_from_code();
    if let Some(project) = &mut ctx.project {
        project.set_in_code.extend(set);
    }
    Ok(())
}

/// # The project
impl Ctx {
    /// The project file the game was made from, what is wrong in it and what
    /// code set to something else; `None` without [`Game::from_project`].
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let project = ponko::project!("assets/coin_dash/project.json");
    /// Game::from_project(project).title("A test").run_headless_with(0, |ctx| {
    ///     let project = ctx.project().unwrap();
    ///     assert_eq!(project.file.title.as_deref(), Some("Coin Dash"));
    ///     assert_eq!(project.set_in_code, [("title".to_string(), "A test".into())]);
    /// });
    /// ```
    #[must_use]
    pub fn project(&self) -> Option<&RunningProject> {
        self.project.as_deref()
    }

    /// The level the game starts with. The editor's Play has another one loaded
    /// for it (`load_scene` does that), and needs none in the project.
    fn start_level(&self) -> Option<String> {
        let project = self.project.as_ref()?;
        let start = project.file.start.clone();
        start.or_else(|| self.level_to_play())
    }

    /// The level that is open in the editor, when its Play started the game to
    /// try that one; `None` for a player. The levels that
    /// [`load_scene`](Self::load_scene) is asked for until the first tick is
    /// over are replaced by it anyway. This is for a game that keeps in mind
    /// which level it is in, for "Try again" or to know what comes next.
    /// [`Game::play_from`] skips the title.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # #[derive(Debug, PartialEq)]
    /// struct Run { level: String }
    ///
    /// let world = Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     let level = ctx.level_to_play().unwrap_or("levels/one.json".into());
    ///     ctx.world.insert_resource(Run { level });
    /// });
    /// assert_eq!(world.resource::<Run>().level, "levels/one.json");
    /// ```
    #[must_use]
    pub fn level_to_play(&self) -> Option<String> {
        crate::played::asked(crate::played::LEVEL)
    }

    /// Loads the level the project starts with (`"start"` in
    /// `assets/project.json`), or the one the editor's Play has open. A game
    /// [from a project](Game::from_project) does this by itself after its
    /// setups. Call it in a setup that changes what is in the level or puts
    /// more into it, or later to begin again.
    ///
    /// ```no_run
    /// use ponko::prelude::*;
    /// #[derive(Component, serde::Serialize, serde::Deserialize)]
    /// struct Door { open: bool }
    ///
    /// Game::from_project(ponko::project!("assets/coin_dash/project.json"))
    ///     .try_setup(|ctx| {
    ///         ctx.load_start_level()?;
    ///         ctx.world.query::<&mut Door>().for_each(|door| door.open = true);
    ///         Ok(())
    ///     })
    ///     .run();
    /// ```
    ///
    /// # Errors
    /// [`ErrorKind::NotFound`] if the game has no project or the project no
    /// `start`, else those of [`load_scene`](Self::load_scene).
    pub fn load_start_level(&mut self) -> Result<(), Error> {
        let Some(level) = self.start_level() else {
            return Err(Error::new(
                ErrorKind::NotFound,
                "no level to start with: name one as \"start\" in assets/project.json, for Game::from_project",
            ));
        };
        self.load_scene(&level)
    }

    /// Loads the file of actions `path` in the assets folder, as the editor's
    /// page of controls writes it, and reads it again when it changes while
    /// the game runs. What the code binds after this, and what the player
    /// changed ([`Settings::rebind`](crate::settings::Settings::rebind)),
    /// stays on top.
    ///
    /// A game made with [`Game::from_project`](crate::game::Game::from_project)
    /// has loaded the one its project names as `"input"` before its setup.
    ///
    /// # Errors
    /// The file isn't there, or says something that is no action.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) -> Result<(), ponko::error::Error> {
    /// ctx.load_actions("input.json")?;
    /// # Ok(()) }
    /// ```
    pub fn load_actions(&mut self, path: &str) -> Result<(), Error> {
        let found = self.gfx.asset_sources.find(path)?;
        if let crate::assets::Origin::File(file) = &found.origin {
            let file = file.clone();
            self.assets.watcher.watch(path, file, crate::hot_reload::Asset::Project);
        }
        let text = found.into_text(path)?;
        let mut actions = crate::actions::ActionMap::from_json(&text).map_err(|e| e.with_path(path))?;
        // What the code bound until now is among the game's own bindings.
        self.follow_settings();
        if let Some(before) = self.input.actions_file.replace(actions.clone()) {
            let code = self.settings.game_bindings().new_since(&before);
            actions.overlay(&code);
        }
        self.input.set_actions(actions);
        self.follow_settings();
        Ok(())
    }

    fn show_project_icon(&mut self, path: &str) -> Result<(), Error> {
        let bytes = self.gfx.asset_sources.find(path)?.into_bytes()?;
        let image = crate::assets::decode_image(&bytes, path, path)?;
        self.window.set_icon(Some(crate::window::WindowImage {
            width: image.width,
            height: image.height,
            rgba: image.rgba,
        }))
    }

    /// The project file, or its file of keys, changed while the game runs.
    pub(crate) fn reload_project(&mut self, name: &str, path: &Path) -> Result<(), String> {
        if self.project.as_ref().is_none_or(|project| project.name != name) {
            return self.load_actions(name).map_err(|e| e.to_string());
        }
        let Some(mut project) = self.project.take() else {
            return Ok(());
        };
        let read = crate::assets::read_to_string(path);
        let done = read.and_then(|text| self.apply_project(&mut project, &text));
        self.project = Some(project);
        done
    }

    fn apply_project(&mut self, project: &mut RunningProject, text: &str) -> Result<(), String> {
        #[cfg_attr(not(any(feature = "physics", feature = "physics3d")), allow(unused_mut))]
        let (file, mut problems) = ProjectFile::parse(text).map_err(|e| e.to_string())?;
        let code = |key: &str| project.set_in_code.iter().any(|(k, _)| k == key);
        if let Some(title) = &file.title
            && !code("title")
        {
            self.window.set_title(title.clone()).map_err(|e| e.to_string())?;
        }
        if !code("physics.gravity") {
            match (project.file.physics.gravity, file.physics.gravity) {
                #[cfg(feature = "physics")]
                (Some(Gravity::Flat(_)), Some(Gravity::Flat(gravity))) => self.physics.set_gravity(gravity),
                #[cfg(feature = "physics3d")]
                (Some(Gravity::Solid(_)), Some(Gravity::Solid(gravity))) => self.physics3d.set_gravity(gravity),
                _ => {}
            }
        }
        if file.game != project.file.game {
            for (key, why) in self.read_own_settings(file.game.as_ref()) {
                problems.push(crate::project::at(text, &["game", &key], &why));
            }
        }
        self.apply_window(&project.file, &file, &code);
        if let Some(icon) = &file.icon
            && file.icon != project.file.icon
            && !self.headless
            && !cfg!(target_arch = "wasm32")
            && let Err(e) = self.show_project_icon(icon)
        {
            problems.push(crate::project::at(text, &["icon"], &e.to_string()));
        }
        if let Some(input) = file.input.as_ref().filter(|_| file.input != project.file.input)
            && let Err(e) = self.load_actions(input)
        {
            problems.push(crate::project::at(text, &["input"], &e.to_string()));
        }
        if let Some(mixer) = file.sound.as_ref().filter(|_| file.sound != project.file.sound)
            && let Err(e) = self.audio.try_load_mixer(mixer)
        {
            problems.push(crate::project::at(text, &["sound"], &e.to_string()));
        }
        if let Some(theme) = file.theme.as_ref().filter(|_| file.theme != project.file.theme) {
            self.ui.load_theme(theme);
        }
        #[cfg(feature = "3d")]
        if let Some(quality) = file.quality.here()
            && project.file.quality.here() != Some(quality)
        {
            self.scene3d.set_quality(quality.into());
        }
        #[cfg(any(feature = "physics", feature = "physics3d"))]
        if !code("physics.layers") && !code("physics.apart") {
            let layers = layers(&file, text, &mut problems);
            self.world.insert_resource(layers);
        }
        for problem in &problems {
            ponko_base::say!(Error in &project.name, "assets/{}: {problem}", project.name);
        }
        // Everything but what was just done.
        let later = |of: &ProjectFile| {
            let mut of = of.clone();
            of.title = None;
            of.icon = None;
            of.input = None;
            of.sound = None;
            of.theme = None;
            of.game = None;
            of.quality = Default::default();
            // These are chosen when the textures are loaded; with bars the
            // picture grows with the window.
            let bars = of.window.bars.map(|_| crate::window::WindowFit::Scale);
            let sort = (of.window.pixel_art.is_some(), of.window.fit);
            of.window = Default::default();
            of.window.pixel_art = sort.0.then_some(glam::UVec2::ONE);
            of.window.fit = if sort.0 { sort.1 } else { bars.or(sort.1) };
            of.z_layers = None;
            of.commands = None;
            of.physics.layers = None;
            of.physics.apart = None;
            of.physics.gravity = of.physics.gravity.map(|g| match g {
                Gravity::Flat(_) => Gravity::Flat(Vec2::ZERO),
                Gravity::Solid(_) => Gravity::Solid(glam::Vec3::ZERO),
            });
            of
        };
        if later(&file) != later(&project.file) {
            ponko_base::say!(Warn in &project.name,
                "assets/{}: some of what changed counts when the game starts next",
                project.name
            );
        }
        project.file = file;
        project.problems = problems;
        Ok(())
    }

    /// The window as `new` has it where that isn't as in `old`: what the
    /// player did to it stays otherwise.
    fn apply_window(&mut self, old: &ProjectFile, new: &ProjectFile, code: &dyn Fn(&str) -> bool) {
        let (old, new) = (&old.window, &new.window);
        let size = |of: &crate::project::ProjectWindow| of.size.unwrap_or(UVec2::new(1280, 720)).as_vec2();
        let mut done = Vec::new();
        if size(old) != size(new) && !code("window.size") {
            if self.headless {
                self.set_window_size(size(new));
            }
            done.push(self.window.set_size(size(new)));
            if old.pixel_art.is_none() && new.pixel_art.is_none() {
                self.camera.change_drawn_for(size(new));
            }
        }
        if let (Some(before), Some(art)) = (old.pixel_art, new.pixel_art)
            && before != art
            && !code("window.pixel_art")
        {
            self.camera.change_drawn_for(art.as_vec2());
        }
        if old.bars != new.bars && !code("window.bars") {
            self.camera.bars = new.bars;
        }
        if old.resizable != new.resizable && !code("window.resizable") {
            done.push(self.window.set_resizable(new.resizable.unwrap_or(true)));
        }
        if old.fullscreen != new.fullscreen && !code("window.fullscreen") {
            let mode = match new.fullscreen {
                Some(true) => crate::window::WindowMode::Borderless(None),
                _ => crate::window::WindowMode::Windowed,
            };
            done.push(self.window.set_mode(mode));
        }
        if old.vsync != new.vsync && !code("window.vsync") {
            self.gfx.set_vsync(new.vsync.unwrap_or(true));
        }
        for error in done.into_iter().filter_map(Result::err) {
            ponko_base::say!(Warn, "{error}");
        }
    }
}
