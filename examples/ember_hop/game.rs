//! The game: rules, levels, input mapping and drawing. Shared with
//! `tests/ember_hop.rs`, which plays it without a window.
//!
//! Four layers, each a [`Plugin`]:
//!
//! 1. [`Controls`]: the actions by name, and the keys, buttons and on-screen
//!    controls bound to them.
//! 2. [`Rules`]: `rules` (sim system, after the physics step) is the whole
//!    game. It reads only the actions, the world and the physics results, so
//!    a test that presses the same keys gets the same game every run.
//! 3. [`Presentation`]: the glows and the text.
//!    None of it changes the game. The camera that follows the hero is the
//!    engine's: a `FollowCamera` resource and a `CameraTarget` on the hero.
//!    The title scene is fitted into the window, and the text placed in
//!    its safe area, every frame: a phone upright or turned, with a notch
//!    or a home bar, shows the whole scene and every line (see `fit2d`).
//!    On a touch screen the hints name taps and the on-screen buttons.
//! 4. [`Music`]: the music, started once.
//!
//! What the engine does for it: levels are Tiled maps (`assets/ember_hop/levels`)
//! spawned with `ctx.spawn_level_with`, which makes the tile layers, the
//! colliders of the solid tiles and an entity per object; objects of the
//! classes `Spark`, `Drip`, `Checkpoint` and `Exit` are prefabs
//! (`assets/ember_hop/prefabs`, the way out is a prefab with children). The
//! ground layer holds plain rock and is autotiled at spawn (`AutoTile::four`).
//! The hero is a dynamic physics body; sparks, drips, hazards, braziers and the
//! way out are sensors whose `CollisionStarted` events are the game's rules.
//! The title is a scene file (`ctx.load_scene`). Lighting a brazier saves the
//! world in a save slot (`ctx.save_world`): the hero and the prefab
//! objects with their state and animations, not the level, which the engine
//! leaves out of saves. Falling, spikes, water or a drip load it again
//! (`ctx.load_world`) and spawn the level around it. Progress (best time, most
//! sparks) is a small JSON file in `ctx.storage`.

// The test file includes this module but needs only part of it.
#![allow(dead_code)]

// Next to this file, whichever crate includes it (`main.rs` or `tests/ember_hop.rs`).
#[path = "smoke.rs"]
pub mod smoke;
// Shared with Coin Dash: the title scene and the text for any window.
#[path = "../common/fit2d.rs"]
pub mod fit2d;

use ponko::d2::{
    Character, Collider, FollowCamera, ParticleEmitter, ParticleSettings, ParticleShape, PixelPerfect, QueryFilter,
    Transform,
};
use ponko::particles::{ParticleCurve, ParticleGradient};
use ponko::prelude::*;
use ponko::problem_reports::ProblemReports;
use ponko::render::BlendMode;
use ponko::sheet::Animation;
use ponko::state::State;
use ponko::storage::Storage;
use ponko::tilemap::{AutoTile, LevelLayer, LevelOptions, LevelRoot, TileMap};
use ponko::ui::{ToastKind, UiTransition};
use serde::{Deserialize, Serialize};

// ---- tuning ---------------------------------------------------------------------

/// The window, in pixels. The camera zooms in [`ZOOM`] times, so 320 x 180
/// world pixels (20 x 11 tiles) are on screen.
pub const WINDOW: Vec2 = vec2(960.0, 540.0);
pub const ZOOM: f32 = 3.0;
/// Pulling down, pixels per second squared.
pub const GRAVITY: f32 = 900.0;
/// Running speed, pixels per second.
pub const RUN_SPEED: f32 = 92.0;
/// Upward speed of a jump: about 3.3 tiles high, 4 tiles far at full run.
pub const JUMP_SPEED: f32 = 310.0;
/// Letting go of jump early keeps this much of the upward speed.
pub const JUMP_CUT: f32 = 0.45;
/// The flare: drips this close burn up.
pub const FLARE_RADIUS: f32 = 26.0;
pub const FLARE_COOLDOWN: f32 = 0.6;
/// Landing on a drip bounces the hero up this fast.
pub const STOMP_BOUNCE: f32 = 240.0;
/// Seconds between losing a life and starting again at the last brazier.
pub const DEATH_DELAY: f32 = 0.8;
/// Seconds the wipe between levels closes, and opens.
pub const WIPE: f32 = 0.45;
/// The hero's collider: 10 x 14 pixels, its bottom 8 pixels below the centre.
pub const HERO_SIZE: Vec2 = vec2(10.0, 14.0);
pub const HERO_OFFSET: Vec2 = vec2(0.0, 1.0);

// ---- files -------------------------------------------------------------------------

/// The levels, in order.
pub const LEVELS: [&str; 2] = ["ember_hop/levels/hollow.tmx", "ember_hop/levels/deep.tmx"];
pub const SPARK_PREFAB: &str = "ember_hop/prefabs/spark.json";
pub const DRIP_PREFAB: &str = "ember_hop/prefabs/drip.json";
pub const CHECKPOINT_PREFAB: &str = "ember_hop/prefabs/checkpoint.json";
pub const EXIT_PREFAB: &str = "ember_hop/prefabs/exit.json";
pub const TITLE_SCENE: &str = "ember_hop/scenes/title.json";
pub const MUSIC: &str = "ember_hop/music/cave.ogg";

/// The save slot the run is kept in: written at the start of each level and
/// at every brazier, read when the hero is lost and by "continue".
pub const RUN_SLOT: &str = "run";
/// Best results, kept beside the save slot.
pub const PROGRESS_FILE: &str = "progress.json";
/// Random seed: the same seed and inputs always give the same game.
pub const SEED: u64 = 374;

// ---- components ------------------------------------------------------------------
// The reflected ones (serde) are in the save slot and in the prefab files, with
// the engine's (sprites, animations, bodies).

/// The hero, an ember spirit. Its position is its `Transform`, how it moves
/// its `Character`; this is the rest of its state.
#[derive(Component, Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Player {
    /// 1 right, -1 left.
    pub facing: f32,
    pub flare: Cooldown,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            facing: 1.0,
            flare: Cooldown::new(FLARE_COOLDOWN),
        }
    }
}

/// A spark to collect (prefab `spark.json`).
#[derive(Component, Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Spark {
    pub value: u32,
}

impl Default for Spark {
    fn default() -> Self {
        Self { value: 1 }
    }
}

/// A drip: a slime that crawls along its ledge, turning at walls and edges
/// (prefab `drip.json`).
#[derive(Component, Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Drip {
    /// Pixels per second.
    pub speed: f32,
    /// 1 right, -1 left.
    pub heading: f32,
}

impl Default for Drip {
    fn default() -> Self {
        Self {
            speed: 28.0,
            heading: 1.0,
        }
    }
}

/// A brazier: lighting it saves the run (prefab `checkpoint.json`).
#[derive(Component, Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Checkpoint {
    pub lit: bool,
}

/// The way out of a level (the root of prefab `exit.json`).
#[derive(Component, Debug, Clone, Default, Serialize, Deserialize)]
pub struct Exit {}

/// Spikes and water: a sensor made from the level's `Hazard` rectangles.
#[derive(Component, Debug, Clone, Copy)]
pub struct Hazard;

/// Where a level puts the hero: its `Spawn` object.
#[derive(Component, Debug, Clone, Copy)]
pub struct SpawnPoint;

// ---- resources -------------------------------------------------------------------

/// The run so far. Reflected, so it is in the save slot with the world.
#[derive(Resource, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Run {
    /// Index into [`LEVELS`].
    pub level: usize,
    /// Sparks collected in the whole run.
    pub sparks: u32,
    /// Sparks collected in this level, and how many it has.
    pub level_sparks: u32,
    pub level_total: u32,
    /// Times the hero was lost (kept across loads of the save slot).
    pub deaths: u32,
    /// Seconds played (kept across loads of the save slot).
    pub time: f32,
}

/// Which screen the game is on: the game's state. Only `rules` changes it.
/// `Dying` reads how long it has been on from the state
/// ([`screen_seconds`]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Screen {
    /// The title scene: "new run", "continue".
    Title,
    Playing,
    /// Nothing moves, the physics step included.
    Paused,
    /// The hero was lost; the run starts again at the last brazier after
    /// [`DEATH_DELAY`].
    Dying,
    /// Every level done: the results, until any key or button.
    Finished,
}

/// The level being played.
#[derive(Resource, Debug, Clone, Default)]
#[resource(no_reflect)]
pub struct CurrentLevel {
    pub root: Option<Entity>,
    /// Width and height in pixels.
    pub size: Vec2,
    pub title: String,
}

/// Counts of what happened, for tests and the smoke report. Not saved.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
#[resource(no_reflect, no_snapshot)]
pub struct Tally {
    pub jumps: u32,
    pub flares: u32,
    pub stomps: u32,
    pub burned: u32,
    pub checkpoints: u32,
    pub saves: u32,
    pub loads: u32,
    pub levels_cleared: u32,
}

/// The pictures and their frames, loaded once.
#[derive(Resource, Clone, Copy)]
#[resource(no_reflect)]
pub struct Art {
    pub spark: SpriteSheet,
    pub drip: SpriteSheet,
    pub brazier: SpriteSheet,
    pub lantern: SpriteSheet,
    pub ember: Texture,
    pub glow: Texture,
}

/// The sound files, loaded once; the music is streamed.
#[derive(Resource, Clone, Copy)]
#[resource(no_reflect)]
pub struct Sounds {
    pub jump: Sound,
    pub spark: Sound,
    pub flare: Sound,
    pub stomp: Sound,
    pub hurt: Sound,
    pub checkpoint: Sound,
    pub clear: Sound,
    pub select: Sound,
    pub music: Sound,
}

pub const HERO_PNG: &str = "ember_hop/sprites/hero.png";

// ---- the game --------------------------------------------------------------------

/// Title, window, the id of the saves folder and what `ponko package` ships are
/// in `assets/ember_hop/project.json`.
fn project() -> Game {
    Game::from_project(ponko::project!("assets/ember_hop/project.json"))
}

/// The game without a window, ready for `run` or `run_headless`, with its
/// files in the player's data folder (`PONKO_DATA_DIR` moves it).
pub fn build() -> Game {
    project()
        .seed(SEED)
        .problem_reports(ProblemReports::on_key(Key::F8).when_opened(rehydrate))
        .plugin(EmberHop)
}

/// The whole game: physics and its layers.
pub struct EmberHop;

impl Plugin for EmberHop {
    fn build(&self, game: Game) -> Game {
        game.plugin(Controls).plugin(Rules).plugin(Presentation).plugin(Music)
    }
}

// ANCHOR: controls
actions! {
    /// The action names, resolved once at startup.
    pub struct Act {
        movement = "move",
        jump = "jump",
        down = "down",
        flare = "flare",
        pause = "pause",
        confirm = "confirm",
        resume_run = "continue",
        back = "back",
    }
}

/// Keyboard and gamepad, bound to the same names.
pub fn bindings() -> ActionMap {
    let mut map = ActionMap::default();
    map.axis(
        "move",
        (
            [Key::A, Key::D],
            [Key::Left, Key::Right],
            GamepadAxis::LeftStickX,
            [GamepadButton::DPadLeft, GamepadButton::DPadRight],
        ),
    );
    map.button(
        "jump",
        (Key::Space, Key::Up, Key::W, Key::Z, Key::K, GamepadButton::South),
    );
    // With jump: down through the planks.
    map.button("down", (Key::Down, Key::S, GamepadButton::DPadDown));
    map.button(
        "flare",
        (
            Key::X,
            Key::J,
            Key::LeftShift,
            GamepadButton::West,
            GamepadButton::RightBumper,
        ),
    );
    map.button("pause", (Key::Escape, Key::P, GamepadButton::Start));
    // On a touch screen: a tap starts a run (and resumes), a long press
    // continues the saved one.
    map.button("confirm", (Key::Enter, Key::Space, GamepadButton::South, Gesture::Tap));
    map.button("continue", (Key::C, GamepadButton::North, Gesture::LongPress));
    map.button("back", (Key::Q, GamepadButton::East, GamepadButton::Select));
    map
}
// ANCHOR_END: controls

/// Layer 1: the controls. The rules read them by name, see [`rules`].
pub struct Controls;

impl Plugin for Controls {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::Frame, show_touch_controls)
    }
    fn setup(&self, ctx: &mut Ctx) {
        ctx.input.set_actions(bindings());
        ctx.world.insert_resource(Act::resolve(ctx));
        ctx.world.insert_resource(Hints::default());
        ctx.input.set_touch_controls(touch_controls());
    }
}

/// Which hints the screens show: taps and the on-screen buttons while the
/// on-screen controls are up, else keys. Kept by `show_touch_controls`.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
#[resource(no_reflect)]
pub struct Hints {
    pub touch: bool,
    /// The player holds a controller.
    pub pad: bool,
}

// ANCHOR: touch
/// The on-screen controls, shown on touch screens only: a stick to run,
/// jump and flare buttons, and pause in the corner while a run is on.
pub fn touch_controls() -> ponko::ui::touch::TouchControls {
    ponko::ui::touch::TouchControls::new()
        .stick("move")
        .button("jump", "Jump")
        .button("flare", "Flare")
        .corner_button("pause", "II")
}
// ANCHOR_END: touch

/// Frame system: shows the pause button while a run is on (pausing the
/// title would quit), and notes which hints to draw.
pub fn show_touch_controls(ctx: &mut Ctx) {
    let in_run = matches!(screen(&ctx.world), Screen::Playing | Screen::Paused);
    let pause = ctx.world.resource::<Act>().pause;
    ctx.input.set_touch_control_shown(pause, in_run);
    let touch = ctx.input.touch_controls_shown();
    let pad = ctx.input.last_device().gamepad().is_some();
    *ctx.world.resource_mut::<Hints>() = Hints { touch, pad };
}

/// Layer 2: the rules, the levels and the physics step (held while paused).
pub struct Rules;

impl Plugin for Rules {
    fn build(&self, game: Game) -> Game {
        // The physics step runs only while something should move: not on the
        // title, the pause or the end screen.
        // Every start of play (a new run, the next level, a respawn without
        // a save) saves the run, on the playing screen.
        game.state(Screen::Title)
            .on_enter(Screen::Playing, save_run)
            .physics(vec2(0.0, GRAVITY))
            // Pixel art; the cameras below keep to its grid.
            .default_texture_filter(TextureFilter::Nearest)
            .level_class("Spawn", |e, _| {
                e.insert(SpawnPoint);
            })
            .level_class("Hazard", |e, object| {
                e.insert((Hazard, Collider::rect(object.size).sensor()));
            })
            .add(Phase::BeforePhysics, hold_physics)
            .sim_system(rules)
    }
    fn setup(&self, ctx: &mut Ctx) {
        let art = load_art(ctx);
        ctx.world.insert_resource(art);
        let sounds = load_sounds(ctx);
        ctx.world.insert_resource(sounds);
        ctx.world.insert_resource(Run::default());
        ctx.world.insert_resource(CurrentLevel::default());
        ctx.world.insert_resource(Tally::default());
        let (progress, status) = Progress::load(&mut ctx.storage);
        ctx.world.insert_resource(progress);
        ctx.world.insert_resource(status);
        // ANCHOR: camera
        // The camera: a `FollowCamera` resource the engine moves every frame
        // toward a point ahead of the `CameraTarget` (the hero, see
        // `spawn_hero`), inside the level (`spawn_level` sets the bounds),
        // on the pixel grid. No camera system.
        let look = FollowCamera::default().with_look_ahead(vec2(24.0, 0.0));
        ctx.world
            .insert_resource(look.with_offset(vec2(0.0, -12.0)).with_pixel_perfect(PIXELS));
        // ANCHOR_END: camera
        // The game starts on the title screen (`Game::state`): only its scene.
        show_title(ctx);
    }
}

/// Holds the physics step while the game is paused or between runs, and the
/// hero's timers under the pause screen; the rules keep running, so they see
/// the press that resumes.
pub fn hold_physics(ctx: &mut Ctx) {
    let moving = matches!(screen(&ctx.world), Screen::Playing | Screen::Dying);
    if moving {
        ctx.physics.resume();
    } else {
        ctx.physics.pause();
    }
    ctx.hold_timers(screen(&ctx.world) == Screen::Paused);
}

fn load_art(ctx: &mut Ctx) -> Art {
    let sheet = |ctx: &mut Ctx, path: &str, w, h| SpriteSheet::new(ctx.gfx.load_texture(path), w, h);
    let art = Art {
        spark: sheet(ctx, "ember_hop/sprites/spark.png", 16, 16),
        drip: sheet(ctx, "ember_hop/sprites/drip.png", 16, 16),
        brazier: sheet(ctx, "ember_hop/sprites/brazier.png", 16, 16),
        lantern: sheet(ctx, "ember_hop/sprites/lantern.png", 16, 16),
        ember: ctx.gfx.load_texture("ember_hop/sprites/ember.png"),
        glow: ctx.gfx.load_texture("ember_hop/sprites/glow.png"),
    };
    // Pixel art is sharp by default here (`Rules`); light is not pixel art.
    for soft in [art.ember, art.glow] {
        ctx.gfx.set_texture_filter(soft, TextureFilter::Linear);
    }
    art
}

fn load_sounds(ctx: &mut Ctx) -> Sounds {
    let mut sound = |name: &str| ctx.audio.load_sound(&format!("ember_hop/sounds/{name}.ogg"));
    Sounds {
        jump: sound("jump"),
        spark: sound("spark"),
        flare: sound("flare"),
        stomp: sound("stomp"),
        hurt: sound("hurt"),
        checkpoint: sound("checkpoint"),
        clear: sound("clear"),
        select: sound("select"),
        // Music is long: streamed from the file rather than decoded whole.
        music: ctx.audio.load_stream(MUSIC),
    }
}

/// Plays a sound effect.
fn sfx(ctx: &mut Ctx, pick: fn(&Sounds) -> Sound) {
    let sound = pick(ctx.world.resource::<Sounds>());
    ctx.audio.play_ex(sound, SoundParams::default().with_volume(0.6));
}

/// The current game screen; changes requested by rules apply between ticks.
pub fn screen(world: &World) -> Screen {
    *world.resource::<State<Screen>>().get()
}

/// Seconds the current screen has been on (a pause doesn't count).
pub fn screen_seconds(ctx: &Ctx) -> f32 {
    ctx.seconds_in_state::<Screen>()
}

// ---- screens -------------------------------------------------------------------

/// To the title: the title scene replaces the world.
pub fn to_title(ctx: &mut Ctx) {
    show_title(ctx);
    ctx.set_state(Screen::Title);
}

/// The title scene, in place of the world.
fn show_title(ctx: &mut Ctx) {
    if let Err(e) = ctx.load_scene(TITLE_SCENE) {
        // The title is decoration: say why it is missing and go on.
        eprintln!("ember_hop: {e}");
        ctx.world.clear();
    }
    ctx.camera.zoom = ZOOM;
    ctx.camera.look_at(vec2(160.0, 90.0));
}

/// A saved run to continue.
pub fn has_saved_run(storage: &Storage) -> bool {
    storage
        .world_slots()
        .is_ok_and(|slots| slots.iter().any(|s| s == RUN_SLOT))
}

/// Starts a new run on the first level.
pub fn new_run(ctx: &mut Ctx) {
    *ctx.world.resource_mut::<Run>() = Run::default();
    enter_level(ctx, 0);
    ctx.set_state(Screen::Playing);
}

/// Continues the saved run: the world as it was saved, the level around it.
/// The run is saved on the playing screen, which the load brings back with
/// the world (a load isn't a change of screen: nothing is entered or left).
/// `false` (and a message) if there is none or it can't be read.
pub fn continue_run(ctx: &mut Ctx) -> bool {
    match ctx.load_world(RUN_SLOT) {
        Ok(()) => {
            ctx.world.resource_mut::<Tally>().loads += 1;
            rehydrate(ctx);
            true
        }
        Err(e) => {
            ctx.ui
                .toast(format!("No run to continue ({:?})", e.kind()))
                .kind(ToastKind::Warning);
            false
        }
    }
}

/// Starts level `index` from its file; entering the playing screen saves
/// the run.
pub fn enter_level(ctx: &mut Ctx, index: usize) {
    ctx.world.clear();
    {
        let run = ctx.world.resource_mut::<Run>();
        run.level = index;
        run.level_sparks = 0;
    }
    if let Err(e) = spawn_level(ctx, index, false) {
        // A level that doesn't load is a broken install: say which file.
        panic!("ember_hop: level {} doesn't load: {e}", LEVELS[index]);
    }
    let total = ctx.world.query::<&Spark>().iter().map(|s| s.value).sum::<u32>();
    ctx.world.resource_mut::<Run>().level_total = total;
    let start = ctx
        .world
        .query::<(&Transform, &SpawnPoint)>()
        .iter()
        .next()
        .map_or(vec2(40.0, 40.0), |(t, _)| t.position);
    spawn_hero(ctx, start); // a new hero: the camera cuts to it
}

/// The hero at `at`.
pub fn spawn_hero(ctx: &mut Ctx, at: Vec2) -> Entity {
    let art = *ctx.world.resource::<Art>();
    // Its clips are cut and timed in the `import.json` beside the image.
    let clips = ctx.gfx.load_sprite_clips(HERO_PNG);
    ctx.world.spawn((
        Transform::at(at),
        clips.sprite("idle").with_z(0.5),
        SpriteAnimator::new(clips, "idle"),
        Collider::rect(HERO_SIZE).offset(HERO_OFFSET),
        Character::default(),
        Player::default(),
        CameraTarget,
        ParticleEmitter::new(trail(art.ember)),
    ))
}

/// Spawns level `index` with its prefabs and autotiles its ground. After
/// loading a save (`loaded`), without the prefab objects: the save has them,
/// as they were.
pub fn spawn_level(ctx: &mut Ctx, index: usize, loaded: bool) -> Result<Entity, Error> {
    // ANCHOR: spawn_level
    let mut options = LevelOptions::default()
        .prefab("Spark", SPARK_PREFAB)
        .prefab("Drip", DRIP_PREFAB)
        .prefab("Checkpoint", CHECKPOINT_PREFAB)
        .prefab("Exit", EXIT_PREFAB);
    if loaded {
        options = options.without_saved_objects();
    }
    let root = ctx.spawn_level_with(LEVELS[index], Vec2::ZERO, options)?;

    // The ground layer is painted with one rock tile; the edges and the moss
    // on top are picked here from each cell's four neighbours.
    let rule = AutoTile::four(std::array::from_fn(|mask| mask as u16)).outside(true);
    ctx.world
        .query::<(&mut TileMap, &LevelLayer)>()
        .for_each(|(map, layer)| {
            if layer.name == "Ground" {
                let filled: Vec<bool> = map.tiles.iter().map(|&t| t != TileMap::EMPTY).collect();
                let width = map.size.x;
                map.autotile(&rule, |x, y| filled[(y * width + x) as usize]);
            }
        });
    // ANCHOR_END: spawn_level

    let (size, title) = {
        let level = ctx.world.get::<LevelRoot>(root).expect("a level root");
        let title = level.properties.str("title").unwrap_or("").to_string();
        let size = ctx
            .world
            .query::<(&TileMap, &LevelLayer)>()
            .iter()
            .find(|(_, l)| l.name == "Ground")
            .map_or(Vec2::ZERO, |(m, _)| m.size.as_vec2() * m.tile_size);
        (size, title)
    };
    *ctx.world.resource_mut::<CurrentLevel>() = CurrentLevel {
        root: Some(root),
        size,
        title,
    };
    // The camera never shows outside the level.
    if let Some(follow) = ctx.world.get_resource_mut::<FollowCamera>() {
        follow.bounds = Some(Rect::new(0.0, 0.0, size.x, size.y));
    }
    Ok(root)
}

/// After `load_world`: the save holds the hero and the level's prefab objects
/// (sparks left, drips, braziers, the way out) with their animations; the
/// level around them comes from its file.
pub fn rehydrate(ctx: &mut Ctx) {
    let level = ctx.world.resource::<Run>().level.min(LEVELS.len() - 1);
    if let Err(e) = spawn_level(ctx, level, true) {
        panic!("ember_hop: level {} doesn't load: {e}", LEVELS[level]);
    }
    // A rule, not a repair: the hero starts again from rest.
    let heroes: Vec<Entity> = ctx.world.query::<(Entity, &Player)>().iter().map(|(e, _)| e).collect();
    for e in heroes {
        ctx.world.insert(e, Character::default());
        ctx.world.insert(e, CameraTarget); // saves from before it was saved
    }
}

/// Saves the run in its slot. A failed write is shown, and play goes on.
pub fn save_run(ctx: &mut Ctx) {
    match ctx.save_world(RUN_SLOT) {
        Ok(()) => ctx.world.resource_mut::<Tally>().saves += 1,
        Err(e) if e.kind() == ErrorKind::Unsupported => {} // no storage: a demo without saves
        Err(e) => {
            ctx.ui.toast(format!("Couldn't save: {e}")).kind(ToastKind::Error);
        }
    }
}

/// The hero is lost: a puff of embers, then the last save.
pub(crate) fn lose_hero(ctx: &mut Ctx, hero: Entity) {
    let at = ctx.world.get::<Transform>(hero).map_or(Vec2::ZERO, |t| t.position);
    ctx.world.despawn(hero);
    let art = *ctx.world.resource::<Art>();
    ctx.play_effect(&puff(art.ember, Color::hex(0xff8a2a), 40, 120.0), at);
    sfx(ctx, |s| s.hurt);
    ctx.set_state(Screen::Dying);
}

/// Back at the last save (the level's start or its last brazier); the
/// deaths and the clock keep counting.
pub fn respawn(ctx: &mut Ctx) {
    let (deaths, time) = {
        let run = ctx.world.resource::<Run>();
        (run.deaths + 1, run.time)
    };
    // The save is on the playing screen: loading it brings that back.
    if ctx.load_world(RUN_SLOT).is_ok() {
        ctx.world.resource_mut::<Tally>().loads += 1;
        rehydrate(ctx);
    } else {
        let level = ctx.world.resource::<Run>().level;
        enter_level(ctx, level);
        ctx.set_state(Screen::Playing);
    }
    let run = ctx.world.resource_mut::<Run>();
    run.deaths = deaths;
    run.time = time;
}

/// Every level done: the results are recorded and the run's slot deleted.
fn finish_run(ctx: &mut Ctx) {
    let run = ctx.world.resource::<Run>().clone();
    let new_best = ctx.world.resource_mut::<Progress>().record(&run);
    ctx.world.resource_mut::<Progress>().last_new_best = new_best;
    let progress = ctx.world.resource::<Progress>().clone();
    if let Err(e) = progress.save(&mut ctx.storage)
        && e.kind() != ErrorKind::Unsupported
    {
        ctx.ui.toast(format!("Couldn't save: {e}")).kind(ToastKind::Error);
    }
    let _ = ctx.storage.delete_world(RUN_SLOT);
    if ctx.load_scene(TITLE_SCENE).is_err() {
        ctx.world.clear();
    }
    ctx.camera.look_at(vec2(160.0, 90.0));
}

// ---- the rules -------------------------------------------------------------------

// ANCHOR: rules
/// Sim system, after the physics step: the whole game.
pub fn rules(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    // A press is true in exactly one tick, however many frames are drawn.
    let act = *ctx.world.resource::<Act>();
    let confirm = ctx.input.action_pressed(act.confirm);
    let resume_run = ctx.input.action_pressed(act.resume_run);
    let pause = ctx.input.action_pressed(act.pause);
    let back = ctx.input.action_pressed(act.back);
    // This tick's collisions. Read every tick, so none are left over for a
    // later tick (after a load they would name the old world's entities).
    let hits: Vec<CollisionStarted> = ctx.events.read::<CollisionStarted>().to_vec();

    match screen(&ctx.world) {
        Screen::Title => {
            if confirm {
                sfx(ctx, |s| s.select);
                new_run(ctx);
            } else if resume_run {
                sfx(ctx, |s| s.select);
                continue_run(ctx);
            } else if pause || back {
                ctx.quit();
            }
        }
        Screen::Playing if pause => ctx.push_state(Screen::Paused),
        // The way out was reached: the level stands still behind the wipe.
        Screen::Playing if ctx.wipe_covers() => {}
        Screen::Playing => {
            ctx.world.resource_mut::<Run>().time += dt;
            play(ctx, &hits);
        }
        Screen::Paused if pause || confirm => ctx.pop_state::<Screen>(),
        // The run stays in its slot: "continue" picks it up.
        Screen::Paused if back => to_title(ctx),
        Screen::Paused => {}
        Screen::Dying if screen_seconds(ctx) >= DEATH_DELAY => respawn(ctx),
        Screen::Dying => {}
        Screen::Finished => {
            // Any key or button, bound to an action or not.
            let any = ctx.input.pressed_this_frame().next().is_some();
            if any || confirm || back {
                to_title(ctx);
            }
        }
    }
}
// ANCHOR_END: rules

/// One tick of play: the hero, the drips, then what touched what.
fn play(ctx: &mut Ctx, hits: &[CollisionStarted]) {
    let dt = ctx.time.dt();
    let Some((hero, mut at)) = ctx
        .world
        .query::<(Entity, &Transform, &Player)>()
        .iter()
        .next()
        .map(|(e, t, _)| (e, t.position))
    else {
        return;
    };
    move_hero(ctx, hero, dt);
    if ctx.input.action_pressed(ctx.world.resource::<Act>().flare) {
        flare(ctx, hero, at);
    }
    crawl_drips(ctx, dt);

    let art = *ctx.world.resource::<Art>();
    for hit in hits {
        let Some(other) = hit.other(hero) else {
            continue;
        };
        if !ctx.world.is_alive(other) || !ctx.world.is_alive(hero) {
            continue;
        }
        at = ctx.world.get::<Transform>(hero).map_or(at, |t| t.position);
        if let Some(value) = ctx.world.get::<Spark>(other).map(|s| s.value) {
            let spot = ctx.world.get::<Transform>(other).map_or(at, |t| t.position);
            ctx.world.despawn(other);
            let run = ctx.world.resource_mut::<Run>();
            run.sparks += value;
            run.level_sparks += value;
            ctx.play_effect(&puff(art.ember, Color::hex(0xffd35a), 14, 60.0), spot);
            sfx(ctx, |s| s.spark);
        } else if ctx.world.get::<Checkpoint>(other).is_some_and(|c| !c.lit) {
            ctx.world.insert(other, Checkpoint { lit: true });
            ctx.world.insert(other, Animation::new(art.brazier, 1..3, 6.0));
            ctx.world.insert(other, ParticleEmitter::new(flames(art.ember)));
            ctx.world.resource_mut::<Tally>().checkpoints += 1;
            sfx(ctx, |s| s.checkpoint);
            save_run(ctx);
            ctx.ui.toast("The brazier keeps your progress");
        } else if ctx.world.has::<Drip>(other) {
            let drip_at = ctx.world.get::<Transform>(other).map_or(at, |t| t.position);
            let fall = ctx.world.get::<Character>(hero).map_or(0.0, |c| c.velocity.y);
            // The hit is from the start of the step: where the hero was then.
            if fall > 20.0 && at.y - fall * dt < drip_at.y - 3.0 {
                burn_drip(ctx, other, art);
                if let Some(c) = ctx.world.get_mut::<Character>(hero) {
                    c.velocity.y = -STOMP_BOUNCE;
                }
                ctx.world.resource_mut::<Tally>().stomps += 1;
                sfx(ctx, |s| s.stomp);
            } else {
                lose_hero(ctx, hero);
                return;
            }
        } else if ctx.world.has::<Hazard>(other) {
            lose_hero(ctx, hero);
            return;
        } else if ctx.world.has::<Exit>(other) {
            level_cleared(ctx);
            return;
        }
    }
    // Fell out of the level.
    let bottom = ctx.world.resource::<CurrentLevel>().size.y;
    if bottom > 0.0 && at.y > bottom + 32.0 {
        lose_hero(ctx, hero);
        return;
    }
    pose_hero(ctx, hero);
}

/// Runs, jumps and faces where it goes.
fn move_hero(ctx: &mut Ctx, hero: Entity, dt: f32) {
    let act = *ctx.world.resource::<Act>();
    let move_x = ctx.input.action_axis(act.movement); // -1 left .. 1 right
    let jump = ctx.input.action_pressed(act.jump);
    let jump_held = ctx.input.action_down(act.jump);
    let dropped = jump && ctx.input.action_down(act.down) && ctx.physics.drop_through(hero);
    let mut jumped = None;
    ctx.world
        .query::<(&Transform, &mut Player, &mut Character, &mut Sprite)>()
        .for_each(|(t, player, body, sprite)| {
            let grip = if body.grounded { 20.0 } else { 9.0 };
            body.velocity.x += (move_x * RUN_SPEED - body.velocity.x) * (grip * dt).min(1.0);
            if jump && !dropped {
                body.jump(JUMP_SPEED);
            }
            if !jump_held && body.velocity.y < 0.0 {
                // Let go early: a short hop.
                body.velocity.y *= JUMP_CUT.powf(dt * 60.0 / 4.0);
            }
            if move_x.abs() > 0.1 {
                player.facing = move_x.signum();
            }
            // Mirror the picture only: the trail and the collider stay as they are.
            sprite.flip_x = player.facing < 0.0;
            if body.jumped {
                jumped = Some(t.position + HERO_OFFSET + vec2(0.0, HERO_SIZE.y / 2.0));
            }
        });
    if let Some(feet) = jumped {
        ctx.world.resource_mut::<Tally>().jumps += 1;
        let art = *ctx.world.resource::<Art>();
        ctx.play_effect(&puff(art.ember, Color::hex(0x9a8fb0), 6, 30.0), feet);
        sfx(ctx, |s| s.jump);
    }
}

/// The flare: every drip within [`FLARE_RADIUS`] burns up.
fn flare(ctx: &mut Ctx, hero: Entity, at: Vec2) {
    let player = ctx.world.get_mut::<Player>(hero);
    if !player.is_some_and(|p| p.flare.try_use(&ctx.time)) {
        return;
    }
    let mut near = Vec::new();
    ctx.physics.overlap_circle(
        at,
        FLARE_RADIUS,
        QueryFilter::default().with_sensors().exclude(hero),
        &mut near,
    );
    let art = *ctx.world.resource::<Art>();
    for e in near {
        if ctx.world.has::<Drip>(e) {
            burn_drip(ctx, e, art);
        }
    }
    ctx.world.resource_mut::<Tally>().flares += 1;
    ctx.play_effect(&ring(art.ember), at);
    sfx(ctx, |s| s.flare);
}

fn burn_drip(ctx: &mut Ctx, drip: Entity, art: Art) {
    let at = ctx.world.get::<Transform>(drip).map_or(Vec2::ZERO, |t| t.position);
    ctx.world.despawn(drip);
    ctx.world.resource_mut::<Tally>().burned += 1;
    ctx.play_effect(&puff(art.ember, Color::hex(0x3fb59a), 18, 70.0), at);
}

/// Drips crawl along their ledge and turn at walls and edges.
fn crawl_drips(ctx: &mut Ctx, dt: f32) {
    let drips: Vec<(Entity, Vec2, Drip)> = ctx
        .world
        .query::<(Entity, &Transform, &Drip)>()
        .iter()
        .map(|(e, t, d)| (e, t.position, d.clone()))
        .collect();
    for (e, at, mut drip) in drips {
        let filter = QueryFilter::default();
        let ahead = vec2(drip.heading, 0.0);
        let wall = ctx.physics.cast_ray(at + vec2(0.0, 4.0), ahead, 8.0, filter).is_some();
        let floor = ctx
            .physics
            .cast_ray(at + vec2(drip.heading * 7.0, 4.0), vec2(0.0, 1.0), 8.0, filter)
            .is_some();
        if wall || !floor {
            drip.heading = -drip.heading;
        }
        let step = drip.heading * drip.speed * dt;
        if let Some(t) = ctx.world.get_mut::<Transform>(e) {
            t.position.x += step;
        }
        // The sheet faces left: mirror it when the drip walks right.
        if let Some(sprite) = ctx.world.get_mut::<Sprite>(e) {
            sprite.flip_x = drip.heading > 0.0;
        }
        ctx.world.insert(e, drip);
    }
}

/// The hero shows what it does.
fn pose_hero(ctx: &mut Ctx, hero: Entity) {
    let Some(body) = ctx.world.get::<Character>(hero).copied() else {
        return;
    };
    if let Some(animator) = ctx.world.get_mut::<SpriteAnimator>(hero) {
        animator.play(match body {
            _ if body.grounded && body.velocity.x.abs() > 12.0 => "run",
            _ if body.grounded => "idle",
            _ if body.velocity.y < 0.0 => "jump",
            _ => "fall",
        });
    }
}

/// The way out was reached: a wipe closes around the hero and opens on the
/// next level, or on the end.
fn level_cleared(ctx: &mut Ctx) {
    let level = ctx.world.resource::<Run>().level;
    let next = (level + 1 < LEVELS.len()).then_some(level + 1);
    ctx.world.resource_mut::<Tally>().levels_cleared += 1;
    sfx(ctx, |s| s.clear);
    let hero = ctx.world.query::<(Entity, &Player)>().iter().map(|(e, _)| e).next();
    let wipe = ScreenWipe::circle(WIPE).color(Color::hex(0x08050d));
    let wipe = hero.map_or(wipe, |hero| wipe.centered_on(hero));
    ctx.wipe(wipe, move |ctx| match next {
        Some(level) => {
            enter_level(ctx, level);
            let hero = ctx.world.query::<(Entity, &Player)>().iter().map(|(e, _)| e).next();
            if let Some(hero) = hero {
                ctx.center_wipe(hero);
            }
            ctx.set_state(Screen::Playing); // entered again: that saves the run
        }
        None => {
            finish_run(ctx);
            ctx.set_state(Screen::Finished);
        }
    });
}

// ---- particles -------------------------------------------------------------------

fn ember_colors(color: Color) -> ParticleGradient {
    ParticleGradient::new(vec![
        (0.0, color.with_alpha(1.0)),
        (0.6, color.with_alpha(0.7)),
        (1.0, color.with_alpha(0.0)),
    ])
}

/// The hero's trail of embers, rising behind it.
fn trail(ember: Texture) -> ParticleSettings {
    ParticleSettings::default()
        .with_rate(14.0)
        .with_lifetime(0.4, 0.8)
        .with_speed(4.0, 12.0)
        .with_shape(ParticleShape::Circle { radius: 3.0 })
        .with_gravity(vec2(0.0, -30.0))
        .with_size(1.5, 3.0)
        .with_size_over_life(ParticleCurve::new(vec![(0.0, 1.0), (1.0, 0.3)]))
        .with_color_over_life(ember_colors(Color::hex(0xffa040)))
        .with_texture(ember)
        .with_blend(BlendMode::Additive)
        .with_z(0.4)
        .with_seed(1)
}

/// A lit brazier's flames.
fn flames(ember: Texture) -> ParticleSettings {
    ParticleSettings::default()
        .with_rate(20.0)
        .with_lifetime(0.3, 0.7)
        .with_speed(10.0, 25.0)
        .with_shape(ParticleShape::Rect { size: vec2(6.0, 2.0) })
        .with_gravity(vec2(0.0, -40.0))
        .with_size(2.0, 4.0)
        .with_color_over_life(ember_colors(Color::hex(0xff7a1f)))
        .with_texture(ember)
        .with_blend(BlendMode::Additive)
        .with_z(0.6)
        .with_seed(2)
}

/// A one-shot puff of `count` particles.
fn puff(ember: Texture, color: Color, count: usize, speed: f32) -> ParticleSettings {
    ParticleSettings::default()
        .with_rate(0.0)
        .with_burst(count)
        .with_lifetime(0.3, 0.7)
        .with_speed(speed * 0.4, speed)
        .with_shape(ParticleShape::Circle { radius: 3.0 })
        .with_gravity(vec2(0.0, 120.0))
        .with_drag(2.0)
        .with_size(1.5, 3.5)
        .with_color_over_life(ember_colors(color))
        .with_texture(ember)
        .with_blend(BlendMode::Additive)
        .with_z(0.8)
}

/// The flare's ring of fire.
fn ring(ember: Texture) -> ParticleSettings {
    ParticleSettings::default()
        .with_rate(0.0)
        .with_burst(48)
        .with_lifetime(0.25, 0.4)
        .with_speed(70.0, 90.0)
        .with_shape(ParticleShape::Circle { radius: 4.0 })
        .with_gravity(Vec2::ZERO)
        .with_drag(1.0)
        .with_size(2.0, 4.0)
        .with_color_over_life(ember_colors(Color::hex(0xffc04a)))
        .with_texture(ember)
        .with_blend(BlendMode::Additive)
        .with_z(0.8)
}

// ---- layer 3: presentation ----------------------------------------------------------

/// The glows and the text.
pub struct Presentation;

impl Plugin for Presentation {
    fn build(&self, game: Game) -> Game {
        game.add(Phase::Draw, draw_overlay)
    }
    fn setup(&self, ctx: &mut Ctx) {
        ctx.gfx.clear(Color::hex(0x0d0b12));
        ctx.world.insert_resource(MenuFade::default());
    }
}

/// The camera's pixel grid: 320 x 180 art pixels at a whole zoom.
const PIXELS: PixelPerfect = PixelPerfect::new(WINDOW.x / ZOOM, WINDOW.y / ZOOM);

/// The title scene, in world units.
pub const TITLE_VIEW: Rect = Rect {
    min: Vec2::ZERO,
    max: vec2(WINDOW.x / ZOOM, WINDOW.y / ZOOM),
};

/// Whether the title scene is what the camera shows: on the title and end
/// screens.
pub fn title_shown(ctx: &Ctx) -> bool {
    matches!(screen(&ctx.world), Screen::Title | Screen::Finished)
}

/// Frame system: the title scene's camera, additive glows, the dark of a lost
/// life and the text.
pub fn draw_overlay(ctx: &mut Ctx) {
    // The whole title scene, as large as fits the window (3 times in the
    // window the game starts with); a run's camera is the `FollowCamera`.
    if title_shown(ctx) {
        let window = Rect::new(0.0, 0.0, ctx.window_size().x, ctx.window_size().y);
        ctx.camera.fit(TITLE_VIEW, window);
    }
    let art = *ctx.world.resource::<Art>();
    // Light around the hero, the sparks, lit braziers and the lantern.
    let mut glows: Vec<(Vec2, f32, Color)> = Vec::new();
    for (t, _) in ctx.world.query::<(&Transform, &Player)>().iter() {
        glows.push((t.position, 3.0, Color::rgba(1.0, 0.55, 0.2, 0.5)));
    }
    for (t, _) in ctx.world.query::<(&Transform, &Spark)>().iter() {
        glows.push((t.position, 1.2, Color::rgba(1.0, 0.8, 0.3, 0.35)));
    }
    for (t, c) in ctx.world.query::<(&Transform, &Checkpoint)>().iter() {
        if c.lit {
            glows.push((t.position, 2.5, Color::rgba(1.0, 0.5, 0.15, 0.45)));
        }
    }
    for (t, s) in ctx.world.query::<(&Transform, &Sprite)>().iter() {
        if s.texture == art.lantern.texture {
            glows.push((t.position, 3.0, Color::rgba(1.0, 0.85, 0.4, 0.5)));
        }
    }
    for (at, scale, color) in glows {
        ctx.gfx.draw_ex(
            art.glow,
            at,
            DrawParams::default()
                .with_blend(BlendMode::Additive)
                .with_scale(Vec2::splat(scale))
                .with_color(color)
                .with_z(0.9),
        );
    }
    let t = screen_seconds(ctx);
    let fade = match screen(&ctx.world) {
        Screen::Dying => (t / DEATH_DELAY).min(1.0) * 0.6,
        _ => 0.0,
    };
    if fade > 0.0 {
        let view = ctx.camera.visible_rect();
        ctx.gfx.draw_rect(view, Color::rgba(0.03, 0.02, 0.05, fade));
    }
    hud(ctx);
}

/// A line of text on the screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub text: String,
    pub size: f32,
    pub color: Color,
}

fn line(text: impl Into<String>, size: f32, color: Color) -> Line {
    Line {
        text: text.into(),
        size,
        color,
    }
}

/// The centred text of the current screen (empty while playing). A function
/// of the world only, so tests can read the screens.
pub fn screen_lines(world: &World, storage: &Storage) -> Vec<Line> {
    let title = Color::hex(0xffd35a);
    let text = Color::hex(0xe8dcc8);
    let dim = Color::hex(0x9a8fb0);
    let progress = world.resource::<Progress>();
    let hints = world.get_resource::<Hints>();
    let touch = hints.is_some_and(|h| h.touch);
    let pad = hints.is_some_and(|h| h.pad);
    match screen(world) {
        Screen::Title => {
            let mut lines = vec![
                line("Ember Hop", 64.0, title),
                line("Carry the light through the caves.", 24.0, text),
                line("", 16.0, text),
                line(
                    if touch {
                        "Tap: new run"
                    } else if pad {
                        "A: new run"
                    } else {
                        "Enter / Space: new run"
                    },
                    22.0,
                    text,
                ),
            ];
            if has_saved_run(storage) {
                let hint = if touch {
                    "Hold: continue the saved run"
                } else if pad {
                    "Y: continue the saved run"
                } else {
                    "C: continue the saved run"
                };
                lines.push(line(hint, 22.0, text));
            }
            // A phone's system closes apps: no quit there.
            if !touch && !pad {
                lines.push(line("Esc: quit", 18.0, dim));
            }
            if let Some(best) = progress.best_time {
                lines.push(line(
                    format!("Best run {:.1} s, most sparks {}", best, progress.most_sparks),
                    18.0,
                    dim,
                ));
            }
            if let Some(why) = &world.resource::<LoadStatus>().message() {
                lines.push(line(why.clone(), 16.0, Color::hex(0xff8a6a)));
            }
            lines
        }
        Screen::Paused => vec![
            line("Paused", 48.0, title),
            line(
                if touch {
                    "Tap or II: resume"
                } else if pad {
                    "Start: resume    B: to the title (the run is saved)"
                } else {
                    "Esc: resume    Q: to the title (the run is saved)"
                },
                20.0,
                text,
            ),
        ],
        Screen::Finished => {
            let run = world.resource::<Run>();
            let mut lines = vec![
                line("The light made it out", 48.0, title),
                line(
                    format!(
                        "{} sparks   {:.1} s   lost {} time{}",
                        run.sparks,
                        run.time,
                        run.deaths,
                        if run.deaths == 1 { "" } else { "s" }
                    ),
                    24.0,
                    text,
                ),
            ];
            if progress.last_new_best {
                lines.push(line("A new best!", 24.0, title));
            }
            let hint = if touch {
                "Tap to go on"
            } else if pad {
                "Press any button"
            } else {
                "Press any key or button"
            };
            lines.push(line(hint, 18.0, dim));
            lines
        }
        _ => Vec::new(),
    }
}

/// How the text of a screen comes in: it fades in and rises into place, on
/// the UI clock, which runs on while the game is paused.
pub const MENU_IN: UiTransition = UiTransition::new(0.3);
/// How far the text rises as it comes in, in window pixels.
const MENU_RISE: f32 = 14.0;

/// The text of which screen is shown, since when on the UI clock
/// ([`Ui::clock`](ponko::ui::Ui::clock)), and how far it has come in.
#[derive(Resource, Debug, Clone, Copy, Default)]
#[resource(no_reflect)]
pub struct MenuFade {
    pub screen: Option<Screen>,
    pub since: f64,
    /// 0 when the screen has just changed, 1 once its text is in.
    pub shown: f32,
}

/// How far the current screen's text has come in, 0 to 1.
fn menu_fade(ctx: &mut Ctx) -> f32 {
    let now = ctx.ui.clock();
    let reduced = ctx.ui.reduced_motion();
    let current = screen(&ctx.world);
    let fade = ctx.world.resource_mut::<MenuFade>();
    if fade.screen != Some(current) {
        fade.screen = Some(current);
        fade.since = now;
    }
    fade.shown = if reduced {
        1.0
    } else {
        MENU_IN.progress((now - fade.since) as f32)
    };
    fade.shown
}

fn hud(ctx: &mut Ctx) {
    for p in hud_text(ctx) {
        ctx.gfx.draw_text(&p.text, p.at, p.size, p.color);
    }
}

/// The text `hud` draws this frame, where it draws it: the status line in
/// the top corner of the window's safe area (clear of the on-screen pause
/// button), the keys along its bottom (not on a touch screen, whose
/// controls are there) and the screen's lines centred in it,
/// each made smaller only where it wouldn't fit.
pub fn hud_text(ctx: &mut Ctx) -> Vec<fit2d::Placed> {
    let shown = menu_fade(ctx);
    let screen = screen(&ctx.world);
    let room = ctx.window.safe_area();
    let touch = ctx.world.resource::<Hints>().touch;
    let mut placed = Vec::new();
    let mut fitted_line = |ctx: &mut Ctx, text: String, at: Vec2, size: f32, room_x: f32, color: Color| {
        let width = ctx.gfx.measure_text(&text, size).x;
        let fitted = fit2d::fit_size(size, width, room_x);
        placed.push(fit2d::Placed {
            text,
            at,
            size: fitted,
            width: width * fitted / size,
            color,
        });
    };
    if matches!(screen, Screen::Playing | Screen::Paused | Screen::Dying) {
        let run = ctx.world.resource::<Run>();
        let level = &ctx.world.resource::<CurrentLevel>().title;
        let status = format!(
            "{level}   Sparks {}/{}   {:.0} s",
            run.level_sparks, run.level_total, run.time
        );
        // The on-screen pause button sits in the top right corner (its rect
        // is in window pixels).
        let mut right = room.max.x;
        if touch && let Some(button) = ctx.ui.find("touch.pause").and_then(|id| ctx.ui.rect(id)) {
            right = right.min(button.min.x - 8.0);
        }
        let at = room.min + vec2(14.0, 10.0);
        fitted_line(ctx, status, at, 22.0, right - at.x - 14.0, Color::hex(0xe8dcc8));
        if !touch {
            let keys = if ctx.world.resource::<Hints>().pad {
                "Move: stick   Jump: A   Flare: X   Pause: Start"
            } else {
                "Move: arrows / A D   Jump: Space   Flare: X / Shift   Pause: Esc"
            };
            fitted_line(
                ctx,
                keys.into(),
                vec2(room.min.x + 14.0, room.max.y - 26.0),
                14.0,
                room.size().x - 28.0,
                // As light as the status line: it lies on the cave's purple ground.
                Color::hex(0xe8dcc8),
            );
        }
    }
    let lines: Vec<_> = screen_lines(&ctx.world, &ctx.storage)
        .into_iter()
        .map(|l| {
            let width = ctx.gfx.measure_text(&l.text, l.size).x;
            (l.text, l.size, width, l.color.with_alpha(l.color.a * shown))
        })
        .collect();
    let height: f32 = lines.iter().map(|l| l.1 * 1.4).sum();
    let mut top = room.min.y + (room.size().y - height) / 2.0 - 40.0;
    // A tall window (a phone held upright) has room above the title scene:
    // the text goes there, not over the scene.
    let above = ctx.camera.world_to_screen(TITLE_VIEW.min).y - room.min.y;
    if title_shown(ctx) && above >= height + 28.0 {
        top = room.min.y + (above - height) / 2.0;
    }
    let top = top + MENU_RISE * (1.0 - shown);
    placed.extend(fit2d::stack_lines(lines, 1.4, room, 14.0, Some(top)));
    placed
}

// ---- layer 4: music -------------------------------------------------------------------

/// The music: one streamed loop for the whole game.
pub struct Music;

impl Plugin for Music {
    fn build(&self, game: Game) -> Game {
        game
    }
    fn setup(&self, ctx: &mut Ctx) {
        let music = ctx.world.resource::<Sounds>().music;
        ctx.audio
            .play_ex(music, SoundParams::default().with_volume(0.35).with_looping(true));
    }
}

// ---- progress --------------------------------------------------------------------------

/// The best results, kept in [`PROGRESS_FILE`].
#[derive(Resource, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[resource(no_reflect, no_snapshot)]
#[serde(default)]
pub struct Progress {
    pub version: u32,
    pub runs_finished: u32,
    /// Fastest finished run, seconds.
    pub best_time: Option<f32>,
    pub most_sparks: u32,
    /// The last finished run beat a best (not saved).
    #[serde(skip)]
    pub last_new_best: bool,
}

/// How the progress file was found at startup.
#[derive(Resource, Debug, Clone, PartialEq)]
#[resource(no_reflect)]
pub enum LoadStatus {
    /// No file yet (or no storage).
    Fresh,
    Loaded,
    /// It was damaged: kept as `progress.json.bad`, started over.
    Recovered(String),
}

impl LoadStatus {
    pub fn message(&self) -> Option<String> {
        match self {
            LoadStatus::Recovered(why) => Some(format!("The progress file was damaged and set aside ({why}).")),
            _ => None,
        }
    }
}

impl Progress {
    pub const VERSION: u32 = 1;

    /// Reads [`PROGRESS_FILE`]; a missing one is a first run, a damaged one
    /// is copied to `.bad` and replaced by the defaults.
    pub fn load(storage: &mut Storage) -> (Progress, LoadStatus) {
        let fresh = Progress {
            version: Self::VERSION,
            ..Progress::default()
        };
        match storage.read_json::<Progress>(PROGRESS_FILE) {
            Ok(p) if p.version == Self::VERSION && p.best_time.is_none_or(|t| t.is_finite() && t > 0.0) => {
                (p, LoadStatus::Loaded)
            }
            Ok(_) => {
                Self::set_aside(storage);
                (fresh, LoadStatus::Recovered("unexpected values".into()))
            }
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::Unsupported) => (fresh, LoadStatus::Fresh),
            Err(e) => {
                Self::set_aside(storage);
                (fresh, LoadStatus::Recovered(format!("{:?}", e.kind())))
            }
        }
    }

    fn set_aside(storage: &mut Storage) {
        if let Ok(bytes) = storage.read(PROGRESS_FILE) {
            let _ = storage.write(&format!("{PROGRESS_FILE}.bad"), &bytes);
        }
    }

    pub fn save(&self, storage: &mut Storage) -> Result<(), Error> {
        storage.write_json(PROGRESS_FILE, self)
    }

    /// Adds a finished run; `true` if it beat a best.
    pub fn record(&mut self, run: &Run) -> bool {
        self.version = Self::VERSION;
        self.runs_finished += 1;
        let faster = self.best_time.is_none_or(|t| run.time < t);
        let more = run.sparks > self.most_sparks;
        if faster {
            self.best_time = Some(run.time);
        }
        if more {
            self.most_sparks = run.sparks;
        }
        faster || more
    }
}
