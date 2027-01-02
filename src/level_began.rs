//! The moment a level is there: the event [`LevelBegan`], and the work of
//! [`Game::on_level`] that gets it ready.
//!
//! ```
//! use ponko::prelude::*;
//!
//! Game::new("Levels", 320, 180)
//!     .on_level(|ctx, level| {
//!         ctx.ui.toast(format!("You are in {}", level.path));
//!     })
//! #   .run_headless(0);
//! ```
//!
//! See [Scenes and prefabs](https://ponko.dev/guide/scenes.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
#![deny(missing_docs)]

use std::collections::VecDeque;

use ponko_ecs::Entity;
use serde::Serialize;

use crate::ctx::Ctx;
use crate::game::Game;

/// Event: a level is there, and whatever has to be got ready for it can be.
/// It comes once for each level, whichever way it came:
///
/// | The game calls | [`why`](Self::why) | [`root`](Self::root) |
/// |---|---|---|
/// | [`load_scene`](Ctx::load_scene), [`load_start_level`](Ctx::load_start_level) (a project's first level too) | [`Loaded`](LevelWhy::Loaded) | none |
/// | [`go_to_level`](Ctx::go_to_level), [`enter_level`](Ctx::enter_level) | [`Entered`](LevelWhy::Entered), or [`CameBack`](LevelWhy::CameBack) if it was left before | yes |
/// | [`load_world`](Ctx::load_world) | [`FromSave`](LevelWhy::FromSave), for each level that was open | yes |
/// | nothing: this machine joined a [lockstep](crate::net::Lockstep) game that goes on | [`Joined`](LevelWhy::Joined), for each level that was open | yes |
/// | nothing: the file was saved while the game runs | [`Reloaded`](LevelWhy::Reloaded) | if it has one |
///
/// Entering a level that is open already isn't a beginning. Neither is a
/// piece spawned into a level ([`spawn_scene`](Ctx::spawn_scene),
/// [`spawn_level`](Ctx::spawn_level), a prefab).
///
/// To get something ready for the level, like the ways of the enemies, use
/// [`Game::on_level`]: it is done before any system sees the level. An event
/// is read whenever the system that reads it runs:
///
/// ```
/// use ponko::level_began::LevelBegan;
/// use ponko::prelude::*;
///
/// struct Visited(u32);
///
/// fn count(ctx: &mut Ctx) {
///     for _ in ctx.events.read::<LevelBegan>() {
///         ctx.world.resource_mut::<Visited>().0 += 1;
///     }
/// }
/// # Game::new("t", 1, 1).sim_system(count).run_headless_with(1, |ctx| {
/// #     ctx.world.insert_resource(Visited(0));
/// # });
/// ```
///
/// With players on other machines it comes on each, when its own copy of the
/// level is loaded. [`LevelStarted`](crate::net::LevelStarted) comes later:
/// everybody is there, and the round begins.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct LevelBegan {
    /// The level's file, as the game asked for it. Empty for a save of a
    /// world that no level was entered in: a save knows the files of levels
    /// that came with [`Ctx::go_to_level`] or [`Ctx::enter_level`].
    pub path: String,
    /// The level's root, for one that was entered. What came with the level
    /// has [`BelongsToLevel`](crate::level_memory::BelongsToLevel) with it.
    pub root: Option<Entity>,
    /// How it came.
    pub why: LevelWhy,
}

/// How a level came ([`LevelBegan::why`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub enum LevelWhy {
    /// As its file has it, with [`Ctx::load_scene`] or as the first level of
    /// a project.
    Loaded,
    /// Entered for the first time.
    Entered,
    /// Entered again: it is as it was left.
    CameBack,
    /// Part of a save that was loaded: what the game spawned into it before
    /// is there again.
    FromSave,
    /// Part of the world this machine got when it joined a lockstep game that
    /// was going on. It is as the others have it: make only what isn't a part
    /// of it, like a [`NavMesh`](crate::d3::NavMesh), and the same as they
    /// did.
    Joined,
    /// It was there, and its file changed while the game runs: what is new in
    /// the file is in the level, and the rest went on.
    Reloaded,
}

/// What [`Game::on_level`] registers.
type LevelWork = Box<dyn FnMut(&mut Ctx, &LevelBegan)>;

/// The most levels that begin in a row, each in the work for the one before.
const IN_A_ROW: usize = 100;

/// The levels that began and aren't ready, and what gets them ready.
#[derive(Default)]
pub(crate) struct Beginnings {
    /// Each with the count of loads it belongs to.
    waiting: VecDeque<(u64, LevelBegan)>,
    work: Vec<LevelWork>,
    /// The work is being done, and out of `work` for that long.
    busy: bool,
}

/// # Levels that begin
impl Game {
    /// Runs `work` for every level that begins, whichever way it came (see
    /// [`LevelBegan`]): bake where enemies walk, put the camera somewhere,
    /// start the music, show the name.
    ///
    /// ```no_run
    /// use ponko::d3::NavMesh;
    /// use ponko::level_began::LevelBegan;
    /// use ponko::nav::NavBakeSettings;
    /// use ponko::prelude::*;
    ///
    /// fn find_ways(ctx: &mut Ctx, _: &LevelBegan) {
    ///     match NavMesh::bake_level(ctx, NavBakeSettings::default()) {
    ///         Ok(mesh) => ctx.world.insert_resource(mesh),
    ///         Err(e) => ponko::error!("nobody can walk here: {e}"),
    ///     }
    /// }
    ///
    /// Game::new("Levels", 1280, 720).on_level(find_ways).run();
    /// ```
    ///
    /// When it is done:
    ///
    /// - Once the system that loaded the level returns and its
    ///   [`commands`](Ctx::commands) are applied, before its
    ///   [`later`](Ctx::later) and before the next system. So no system runs
    ///   in a level that isn't ready.
    /// - For a level that a setup loaded: when all setups are done, before
    ///   the first tick.
    /// - In the order registered, each level with all of it before the next.
    /// - A level that is replaced before that is left out, and so is one that
    ///   isn't there any more.
    pub fn on_level(self, work: impl FnMut(&mut Ctx, &LevelBegan) + 'static) -> Self {
        self.setup(move |ctx| ctx.beginnings.work.push(Box::new(work)))
    }
}

impl Ctx {
    /// Engine side: a level is there.
    pub(crate) fn level_began(&mut self, path: &str, root: Option<Entity>, why: LevelWhy) {
        let level = LevelBegan {
            path: path.to_string(),
            root,
            why,
        };
        self.events.send(level.clone());
        if self.beginnings.busy || !self.beginnings.work.is_empty() {
            self.beginnings.waiting.push_back((self.scene_loads, level));
        }
    }

    /// Engine side: the world is one that was saved, here or on another
    /// machine. `path` is its level if none was entered in it.
    pub(crate) fn saved_levels_began(&mut self, path: &str, why: LevelWhy) {
        let levels = self.entered_files();
        if levels.is_empty() {
            self.level_began(path, None, why);
        }
        for (root, path) in levels {
            self.level_began(&path, Some(root), why);
        }
    }

    /// Engine side: the map or glTF file `path` changed, and the levels that
    /// were entered from it with it.
    pub(crate) fn entered_reloaded(&mut self, path: &str) {
        for (root, file) in self.entered_files() {
            if file == path {
                self.level_began(path, Some(root), LevelWhy::Reloaded);
            }
        }
    }

    /// Does the work of [`Game::on_level`] for the levels that began. Not
    /// while the setups run: a later one may make what the work needs.
    pub(crate) fn get_levels_ready(&mut self) {
        if self.beginnings.waiting.is_empty() || self.beginnings.busy || self.in_setup() {
            return;
        }
        let mut work = std::mem::take(&mut self.beginnings.work);
        self.beginnings.busy = true;
        for _ in 0..IN_A_ROW {
            let Some((loads, level)) = self.beginnings.waiting.pop_front() else {
                break;
            };
            for f in &mut work {
                let gone = level.root.is_some_and(|root| !self.world.is_alive(root));
                if gone || self.scene_loads != loads {
                    break;
                }
                f(self, &level);
                self.apply_world_commands();
            }
        }
        self.beginnings.busy = false;
        self.beginnings.work = work;
        if let Some((_, level)) = self.beginnings.waiting.pop_front() {
            self.beginnings.waiting.clear();
            ponko_base::say!(
                Error,
                "on_level: {IN_A_ROW} levels began in a row, and the work for the last one asks for {:?}: does it \
                 load a level each time?",
                level.path
            );
        }
    }
}
