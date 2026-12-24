//! Fades and wipes between screens and levels: [`ScreenWipe`], shown by
//! [`Ctx::set_state_with`] and [`Ctx::wipe`].
//!
//! **Maturity: tested**, from the guide chapter `states.md`. Game: Coin Dash and Ember Hop,
//! packaged and played by the list of checks (recorded on macOS) (title, play, pause and end
//! screens). Tests: `tests/states.rs`. Platforms: Linux, macOS and Windows, headless (the workspace
//! tests in the list of checks). Graphics: not involved. Missing: a run on Linux and Windows
//! recorded under `check-results/` for this release (#500, #528); the level is tested until it
//! lands (#474).
//!
//! The clock counts ticks, so the change lands on the same tick in every run
//! of the same inputs; only while no tick runs (the simulation is paused) or
//! ticks run again (rollback) does it count frames.

use std::any::TypeId;

use glam::{Vec2, Vec4, vec4};
use ponko_ecs::Entity;

use crate::assets::{Assets, GroupId, GroupState};
use crate::color::Color;
use crate::ctx::Ctx;
use crate::ecs::Transform2D;
use crate::render::SpriteMaterialDesc;
use crate::render::batch::SpriteInstance;
use crate::sprite_material::{BlendMode, SpriteMaterial, style_key};
use crate::state::States;
use crate::texture::Texture;

/// Seconds everything stays covered before the change, so that a frame of it
/// is on the screen while a long load holds up the next one.
const HOLD: f32 = 0.05;
/// Seconds a paused game stays covered after the change: nothing says when
/// it is ready.
const PAUSED_HOLD: f32 = 0.25;
/// Opening shows no more than this many seconds in one frame: the first
/// frame after a load took long.
const LONGEST_STEP: f32 = 0.05;

/// How the screen is covered and shown again around a change:
/// [`Ctx::set_state_with`] and [`Ctx::wipe`] take one.
///
/// ```
/// # use ponko::prelude::*;
/// # fn f(player: Entity, spiral: Texture) {
/// let fade = ScreenWipe::fade(0.4);
/// let flash = ScreenWipe::fade(0.2).color(Color::WHITE);
/// let iris = ScreenWipe::circle(0.5).centered_on(player);
/// let curtain = ScreenWipe::side(Vec2::X, 0.4);
/// let swirl = ScreenWipe::image(spiral, 0.6); // its dark parts go first
/// # let _ = (fade, flash, iris, curtain, swirl);
/// # }
/// ```
///
/// It is drawn over everything, the UI too, in 2D, 3D and split screen. With
/// [reduced motion](crate::ui::Ui::set_reduced_motion) on, every shape is a
/// plain fade.
#[derive(Debug, Clone, Copy, PartialEq)]
#[must_use = "a wipe does nothing until `Ctx::set_state_with` or `Ctx::wipe` takes it"]
pub struct ScreenWipe {
    shape: Shape,
    seconds: f32,
    color: Color,
    softness: f32,
    center: Option<Entity>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    Fade,
    Circle,
    Side(Vec2),
    Image(Texture),
}

impl ScreenWipe {
    fn new(shape: Shape, seconds: f32, softness: f32) -> Self {
        Self {
            shape,
            seconds: if seconds.is_finite() { seconds.max(0.0) } else { 0.0 },
            color: Color::BLACK,
            softness,
            center: None,
        }
    }

    /// The whole screen turns black in `seconds`, and clears in as many.
    pub fn fade(seconds: f32) -> Self {
        Self::new(Shape::Fade, seconds, 0.0)
    }

    /// A round hole closes in `seconds` and opens in as many, in the middle
    /// of the window or [around an entity](Self::centered_on).
    pub fn circle(seconds: f32) -> Self {
        Self::new(Shape::Circle, seconds, 0.0)
    }

    /// An edge moves across the window in `direction` (`Vec2::X`: from left
    /// to right) in `seconds`, then on the same way to open it again.
    pub fn side(direction: Vec2, seconds: f32) -> Self {
        Self::new(Shape::Side(direction.normalize_or(Vec2::X)), seconds, 0.0)
    }

    /// Covers the window in the order of a picture's brightness: black parts
    /// first, white ones last, and opens it in the same order. A gradient, a
    /// spiral, a pattern of tiles. The picture fills the window, cut to keep
    /// its shape.
    pub fn image(picture: Texture, seconds: f32) -> Self {
        Self::new(Shape::Image(picture), seconds, 0.05)
    }

    /// Covers the screen with `color` instead of black.
    pub fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// How soft the edge is, from 0 (sharp) to 1: a part of the window's
    /// shorter side, or of the picture's range of brightness.
    pub fn softness(mut self, softness: f32) -> Self {
        self.softness = if softness.is_finite() {
            softness.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }

    /// The [circle](Self::circle) closes around `entity`, in 2D or 3D, as
    /// the main camera sees it. Gone with the old level, it opens in the
    /// middle of the window; call [`Ctx::center_wipe`] to open it around
    /// something of the new one.
    pub fn centered_on(mut self, entity: Entity) -> Self {
        self.center = Some(entity);
        self
    }
}

type Work = Box<dyn FnOnce(&mut Ctx)>;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    /// Covering; how long it has all been covered.
    Closing(f32),
    /// The change was made; how long ago, while no tick ran.
    Covered(f32),
    Opening,
}

struct Running {
    wipe: ScreenWipe,
    stage: Stage,
    /// How far it is closed, 0 to 1.
    cover: f32,
    /// As the last frame showed it.
    shown: f32,
    /// Where the circle's middle was last.
    at: Option<Vec2>,
    /// What to do under cover. The type says who asked: asked again, it
    /// takes the place of what was asked before.
    work: Vec<(TypeId, Work)>,
}

/// `Ctx`'s wipe: the one that runs and what it waits for.
#[derive(Default)]
pub(crate) struct Wipes {
    /// Frames run, so there is something to see and wait for.
    pub(crate) timed: bool,
    running: Option<Running>,
    /// The groups of [loading states](crate::game::Game::loading_state).
    loading: Vec<GroupId>,
    material: Option<SpriteMaterial>,
}

impl Wipes {
    pub(crate) fn loading_started(&mut self, group: GroupId) {
        self.loading.push(group);
    }

    pub(crate) fn loading_left(&mut self, group: GroupId) {
        self.loading.retain(|g| *g != group);
    }

    /// Whether a loading state still has something to wait for: a group that
    /// failed keeps the game there, which has to be seen.
    fn loads(&self, assets: &Assets) -> bool {
        self.loading
            .iter()
            .any(|&g| matches!(assets.group_state(g), GroupState::Loading | GroupState::Ready))
    }
}

/// # Fades and wipes between screens
impl Ctx {
    /// Covers the screen with `wipe`, [sets](Self::set_state) the state while
    /// nothing can be seen, and shows the screen again once the new state is
    /// ready: a level change with a fade in one line.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use serde::{Deserialize, Serialize};
    ///
    /// #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
    /// enum Screen { Title, Playing }
    ///
    /// fn title(ctx: &mut Ctx) {
    ///     if ctx.input.key_pressed(Key::Enter) {
    ///         ctx.set_state_with(Screen::Playing, ScreenWipe::fade(0.4));
    ///     }
    /// }
    /// # Game::new("t", 1, 1).state(Screen::Title).sim_system(title.run_if(in_state(Screen::Title))).run_headless(1);
    /// ```
    ///
    /// - **What waits:** the old state goes on until everything is covered.
    ///   A [loading state](crate::game::Game::loading_state) entered under
    ///   cover stays covered until it has loaded, so the first thing seen is
    ///   the level; go there with [`set_state`](Self::set_state) to show a
    ///   loading screen instead.
    /// - **Input:** from the call until the screen opens again, nothing is
    ///   pressed or held ([`wipe_covers`](Self::wipe_covers) is true). What
    ///   the player holds then is held again, without a new press.
    /// - **Another call meanwhile** replaces the state asked for and the
    ///   look; if the screen was opening, it closes again from where it is.
    /// - **Without frames** ([headless](crate::game::Game::run_headless)
    ///   without [`headless_frames`](crate::game::Game::headless_frames)) and
    ///   in a game with rollback the state changes at once.
    ///
    /// # Panics
    /// If the game has no state of type `S`.
    #[track_caller]
    pub fn set_state_with<S: States>(&mut self, state: S, wipe: ScreenWipe) {
        // Says so here, not under cover.
        let _ = self.state::<S>();
        if !self.wipes.timed {
            self.set_state(state);
            return;
        }
        self.wipe_for(TypeId::of::<S>(), wipe, Box::new(move |ctx| ctx.set_state(state)));
    }

    /// Covers the screen with `wipe`, does `work` while nothing can be seen,
    /// between two ticks, and shows the screen again:
    /// [`set_state_with`](Self::set_state_with) for a change that isn't a
    /// state. Without frames, `work` runs before the next tick.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn door(ctx: &mut Ctx, player: Entity) {
    /// ctx.wipe(ScreenWipe::circle(0.4).centered_on(player), move |ctx| {
    ///     if let Some(t) = ctx.world.get_mut::<d2::Transform>(player) {
    ///         t.position = vec2(2000.0, 80.0); // the other side of the door
    ///     }
    /// });
    /// # }
    /// ```
    ///
    /// Called again before the screen is covered (a door touched for several
    /// ticks), the same `work` takes the place of the one before; different
    /// ones all run, in order.
    pub fn wipe<F: FnOnce(&mut Ctx) + 'static>(&mut self, wipe: ScreenWipe, work: F) {
        self.wipe_for(TypeId::of::<F>(), wipe, Box::new(work));
    }

    fn wipe_for(&mut self, by: TypeId, wipe: ScreenWipe, work: Work) {
        if self.net.rollback.is_some() {
            // Part of the tick, which may run again: only the opening shows.
            work(self);
            if self.wipes.timed && !self.net.is_resimulating() {
                self.wipes.running = Some(Running {
                    wipe,
                    stage: Stage::Opening,
                    cover: 1.0,
                    shown: 1.0,
                    at: None,
                    work: Vec::new(),
                });
            }
            return;
        }
        let new = self.wipes.running.is_none();
        let running = self.wipes.running.get_or_insert_with(|| Running {
            wipe,
            stage: Stage::Closing(0.0),
            cover: 0.0,
            shown: 0.0,
            at: None,
            work: Vec::new(),
        });
        if running.stage == Stage::Opening {
            running.stage = Stage::Closing(0.0);
        }
        if !new && running.cover < 1.0 {
            running.wipe = wipe;
        }
        running.work.retain(|(who, _)| *who != by);
        running.work.push((by, work));
        if self.wipes.timed {
            self.input.mute();
        }
    }

    /// True from [`set_state_with`](Self::set_state_with) or
    /// [`wipe`](Self::wipe) until the screen starts to open again: the game
    /// gets no input meanwhile. For what shouldn't go on under it, such as a
    /// clock or an enemy's attack.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn hurt(ctx: &mut Ctx) {
    /// if ctx.wipe_covers() {
    ///     return; // the player is on the way out
    /// }
    /// # }
    /// ```
    #[must_use]
    pub fn wipe_covers(&self) -> bool {
        self.wipes.running.as_ref().is_some_and(|r| r.stage != Stage::Opening)
    }

    /// Moves the middle of the running wipe's circle to `entity`: from the
    /// new level's setup, so that it opens around the player there.
    pub fn center_wipe(&mut self, entity: Entity) {
        if let Some(running) = &mut self.wipes.running {
            running.wipe.center = Some(entity);
            running.at = None;
        }
    }

    /// Engine side, before a tick.
    pub(crate) fn wipe_before_tick(&mut self) {
        if self.wipes.running.is_none() {
            return;
        }
        // Slow motion doesn't slow it down.
        let dt = self.time.fixed_dt() / self.time.speed().max(0.01);
        self.advance_wipe(dt, true);
    }

    /// Engine side, as a frame begins: a paused game runs no ticks.
    pub(crate) fn wipe_begin_frame(&mut self) {
        if self.wipes.running.is_some() && self.wipe_counts_frames() {
            self.advance_wipe(self.time.frame_dt().min(LONGEST_STEP), false);
        }
    }

    fn wipe_counts_frames(&self) -> bool {
        let ticks = self.headless && self.time.paused_by_state();
        (self.time.is_paused() && !ticks) || self.time.speed() <= 0.0 || self.net.rollback.is_some()
    }

    fn advance_wipe(&mut self, dt: f32, tick: bool) {
        let loads = self.wipes.loads(&self.assets);
        let timed = self.wipes.timed;
        let Some(r) = &mut self.wipes.running else { return };
        let step = if r.wipe.seconds > 0.0 { dt / r.wipe.seconds } else { 1.0 };
        match r.stage {
            Stage::Closing(held) => {
                if timed && r.cover < 1.0 {
                    r.cover = (r.cover + step).min(1.0);
                    return;
                }
                if timed && held < HOLD {
                    r.stage = Stage::Closing(held + dt);
                    return;
                }
                r.cover = 1.0;
                r.stage = Stage::Covered(0.0);
                r.at = None;
                for (_, work) in std::mem::take(&mut r.work) {
                    work(self);
                    self.apply_commands();
                }
                if !timed {
                    self.wipes.running = None;
                }
            }
            Stage::Covered(waited) => {
                // Asked for while covered: nothing to see, so at once.
                if !r.work.is_empty() {
                    r.stage = Stage::Closing(HOLD);
                } else if loads || (!tick && waited < PAUSED_HOLD) {
                    r.stage = Stage::Covered(waited + dt);
                } else {
                    r.stage = Stage::Opening;
                    self.input.unmute();
                }
            }
            Stage::Opening => {
                r.cover -= step;
                if r.cover <= 0.0 {
                    self.wipes.running = None;
                }
            }
        }
    }

    /// Where `entity` is in the window, as the main camera sees it.
    fn wipe_center(&self, entity: Entity) -> Option<Vec2> {
        if let Some(t) = self.world.get::<Transform2D>(entity) {
            return Some(self.camera.world_to_screen(t.position));
        }
        #[cfg(feature = "3d")]
        if let Some(t) = self.world.get::<crate::three::Transform3D>(entity) {
            return self.scene3d.camera.world_to_screen(t.position);
        }
        None
    }

    /// Engine side: the wipe over everything drawn this frame.
    pub(crate) fn draw_wipe(&mut self) {
        let Some(running) = &self.wipes.running else { return };
        let center = running.wipe.center.and_then(|e| self.wipe_center(e));
        // Ticks and frames don't line up: go on between two ticks.
        let ahead = if self.wipe_counts_frames() || running.wipe.seconds <= 0.0 {
            0.0
        } else {
            self.time.fixed_alpha() * self.time.fixed_dt() / self.time.speed() / running.wipe.seconds
        };
        let window = self.window_size();
        let reduced = self.ui.reduced_motion();
        let dt = self.time.frame_dt().min(LONGEST_STEP);
        let Some(r) = &mut self.wipes.running else { return };
        r.at = center.or(r.at);
        r.shown = match r.stage {
            Stage::Closing(_) => (r.cover + ahead).clamp(0.0, 1.0),
            Stage::Covered(_) => 1.0,
            Stage::Opening => {
                let slowest = r.shown - dt / r.wipe.seconds.max(1e-3);
                (r.cover - ahead).max(slowest).clamp(0.0, 1.0)
            }
        };
        let (wipe, cover, at) = (r.wipe, r.shown, r.at.unwrap_or(window * 0.5));
        let opening = r.stage == Stage::Opening;
        if cover <= 0.0 {
            return;
        }
        let desc = look(
            if reduced { Shape::Fade } else { wipe.shape },
            wipe.softness,
            cover,
            opening,
            at,
            window,
        );
        let material = match self.wipes.material {
            Some(material) if self.gfx.is_live(material) => {
                let shader = self.gfx.sprite_material_desc(material).and_then(|d| d.shader);
                self.gfx
                    .update_sprite_material(material, literal!(SpriteMaterialDesc { shader, ..desc }));
                material
            }
            _ => {
                let shader = self
                    .gfx
                    .create_sprite_shader("ponko: screen wipe", include_str!("wipe.wgsl"));
                let shader = Some(shader);
                let material = self
                    .gfx
                    .create_sprite_material(literal!(SpriteMaterialDesc { shader, ..desc }));
                self.wipes.material = Some(material);
                material
            }
        };
        let white = self.gfx.white_texture().id;
        let quad = SpriteInstance::new([0.0; 2], window.into(), [0.0; 2], 0.0, wipe.color.to_rgba8());
        let list = &mut self.gfx.ui_list;
        list.set_clip(None);
        list.push_styled(white, style_key(BlendMode::Alpha, Some(material)), f32::MAX, quad);
    }
}

/// What `wipe.wgsl` needs to draw `shape` closed by `cover`.
fn look(shape: Shape, softness: f32, cover: f32, opening: bool, at: Vec2, window: Vec2) -> SpriteMaterialDesc {
    // Starts and stops gently.
    let eased = cover * cover * (3.0 - 2.0 * cover);
    // Half the width of the edge: at least enough to look smooth.
    let edge = (softness * window.min_element() * 0.5).max(0.75);
    let opens = f32::from(u8::from(opening));
    let mut desc = SpriteMaterialDesc::default();
    desc.params[2] = vec4(window.x, window.y, 1.0, 1.0);
    match shape {
        Shape::Fade => desc.params[0] = vec4(0.0, cover, 0.0, opens),
        Shape::Circle => {
            let corner = at.abs().max((window - at).abs());
            desc.params[0] = vec4(1.0, eased, edge, opens);
            desc.params[1] = vec4(at.x, at.y, corner.length(), 0.0);
        }
        Shape::Side(direction) => {
            desc.params[0] = vec4(2.0, eased, edge, opens);
            desc.params[1] = Vec4::from((direction, Vec2::ZERO));
        }
        Shape::Image(picture) => {
            desc.params[0] = vec4(3.0, cover, (softness * 0.5).max(0.004), opens);
            desc.params[2] = vec4(window.x, window.y, picture.width() as f32, picture.height() as f32);
            desc.textures[0] = Some(picture);
        }
    }
    desc
}
