//! Named clips of a sprite, and the component that plays them.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard};

use ponko_ecs::{Component, Entity, HookWorld};

use glam::Vec2;

use super::SpriteSheet;
use crate::aseprite::Aseprite;
use crate::camera::Rect;
use crate::ctx::Ctx;
use crate::ecs::Sprite;
use crate::texture::Texture;
use crate::time::{Passed, RealTime};

/// The shortest a frame can show, in milliseconds: a clip whose frames take
/// no time would never get through one.
const SHORTEST: f64 = 0.1;

/// One clip: which frames it shows, for how long each.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Clip {
    pub(crate) name: Arc<str>,
    pub(crate) steps: Vec<Step>,
    /// After how many steps it holds the last one; `None` if it goes on
    /// forever.
    pub(crate) stops: Option<u32>,
    /// What happens when a step begins, in the order it was said.
    pub(crate) events: Vec<(u32, Arc<str>)>,
}

/// A frame and how long it shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Step {
    pub(crate) frame: u32,
    /// In milliseconds, as Aseprite has them.
    pub(crate) time: f64,
}

impl Clip {
    pub(crate) fn new(name: &str, steps: impl IntoIterator<Item = Step>, stops: Option<u32>) -> Self {
        let mut steps: Vec<Step> = steps.into_iter().collect();
        if steps.is_empty() {
            steps.push(Step {
                frame: 0,
                time: f64::INFINITY,
            });
        }
        for step in &mut steps {
            step.time = step.time.max(SHORTEST);
        }
        Self {
            name: name.into(),
            steps,
            stops,
            events: Vec::new(),
        }
    }

    fn len(&self) -> u32 {
        self.steps.len() as u32
    }

    /// The step that is shown after `step` of them, counted over every round.
    fn step(&self, step: u32) -> Step {
        self.steps[(step % self.len()) as usize]
    }

    /// The frame that shows after `time` milliseconds.
    fn frame_at(&self, time: f64) -> u32 {
        let round: f64 = self.steps.iter().map(|s| s.time).sum();
        let rounds = (time / round).floor().max(0.0);
        let mut step = rounds * f64::from(self.len());
        let mut left = time.max(0.0) - if rounds > 0.0 { rounds * round } else { 0.0 };
        for one in &self.steps {
            if left < one.time {
                break;
            }
            left -= one.time;
            step += 1.0;
        }
        match self.stops {
            Some(stops) if step >= f64::from(stops) => self.step(stops - 1).frame,
            _ => self.steps[(step % f64::from(self.len())) as usize].frame,
        }
    }
}

/// How long one frame shows at `fps`, in milliseconds; for ever if it
/// doesn't move.
pub(crate) fn time_at(fps: f32) -> f64 {
    if fps > 0.0 {
        1000.0 / f64::from(fps)
    } else {
        f64::INFINITY
    }
}

/// The clip called `name`.
pub(crate) fn find<'a>(clips: &'a [Clip], name: &str) -> Option<&'a Clip> {
    clips.iter().find(|c| *c.name == *name)
}

/// The clips of a sprite by name: "idle", "run", "jump". Cheap to clone, and
/// every clone shows the same ones.
///
/// Say them in code, as here; keep them in a file beside the image with
/// [`load_sprite_clips`](crate::gfx::Graphics::load_sprite_clips); or take
/// the tags of an Aseprite file with [`aseprite`](Self::aseprite). A
/// [`SpriteAnimator`] plays them all the same way.
///
/// ```
/// # use ponko::prelude::*;
/// # fn setup(ctx: &mut Ctx) {
/// let sheet = SpriteSheet::new(ctx.gfx.load_texture("hero.png"), 16, 16);
/// let hero = SpriteClips::new(sheet)
///     .clip("idle", 0..2, 3.0) // frames 0 and 1, 3 a second
///     .clip("run", 2..6, 10.0)
///     .once("jump", [6, 7], 8.0) // holds its last frame
///     .event("run", 3, "step"); // when the fourth frame of "run" shows
/// ctx.world.spawn((ponko::d2::Transform::at(vec2(100.0, 100.0)), SpriteAnimator::new(hero, "idle")));
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct SpriteClips(Arc<Shared>);

#[derive(Debug)]
struct Shared {
    set: RwLock<ClipSet>,
    /// The names that were asked for and aren't there, so that each is said
    /// once and not in every tick.
    reported: Mutex<HashSet<String>>,
}

/// What a file names, or what was put together in code.
#[derive(Debug, Clone)]
pub(crate) struct ClipSet {
    pub(crate) images: Images,
    /// Those of a sheet. An Aseprite file has its own, as it may be reloaded.
    pub(crate) clips: Vec<Clip>,
    /// Events on the clips of an Aseprite file: clip, step and name.
    pub(crate) events: Vec<(Arc<str>, u32, Arc<str>)>,
    /// The file they were loaded from, by which levels and saves name them.
    pub(crate) file: Option<Arc<str>>,
    /// The layer of an Aseprite file with split layers.
    pub(crate) layer: Option<Arc<str>>,
    /// The file isn't there, or says nothing of clips.
    pub(crate) stands_in: bool,
}

impl ClipSet {
    /// The frames of `images`, without a clip.
    pub(crate) fn new(images: Images) -> Self {
        Self {
            images,
            clips: Vec::new(),
            events: Vec::new(),
            file: None,
            layer: None,
            stands_in: false,
        }
    }
}

/// Where the frames are.
#[derive(Debug, Clone)]
pub(crate) enum Images {
    Sheet(SpriteSheet),
    Cut(Cut),
    Aseprite(Aseprite),
}

/// An image cut into frames, which can have pixels between them that are none.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Cut {
    pub(crate) texture: Texture,
    pub(crate) frame: [u32; 2],
    /// Between two frames.
    pub(crate) gap: u32,
    /// Around all of them.
    pub(crate) edge: u32,
}

impl Cut {
    /// How many frames are beside and below each other.
    pub(crate) fn grid(&self) -> [u32; 2] {
        let fit = |size: u32, frame: u32| {
            let inside = u64::from(size).saturating_sub(2 * u64::from(self.edge));
            ((inside + u64::from(self.gap)) / (u64::from(frame) + u64::from(self.gap)).max(1)) as u32
        };
        [
            fit(self.texture.width(), self.frame[0]),
            fit(self.texture.height(), self.frame[1]),
        ]
    }

    /// Frame `index`, counted row by row; past the last one from the first.
    fn region(&self, index: u32) -> Rect {
        let [columns, rows] = self.grid().map(|n| n.max(1));
        let i = index % (columns * rows);
        let at = |i: u32, frame: u32| (self.edge + i * (frame + self.gap)) as f32;
        let min = Vec2::new(at(i % columns, self.frame[0]), at(i / columns, self.frame[1]));
        Rect {
            min,
            max: min + Vec2::new(self.frame[0] as f32, self.frame[1] as f32),
        }
    }
}

impl SpriteClips {
    /// The frames of `sheet`, without a clip yet: add them with
    /// [`clip`](Self::clip) and [`once`](Self::once).
    #[must_use]
    pub fn new(sheet: SpriteSheet) -> Self {
        Self::of(ClipSet::new(Images::Sheet(sheet)))
    }

    /// The tags of an Aseprite file, with the speeds, directions and repeats
    /// the artist gave them. `""` is the whole timeline. `layer` is one of a
    /// file with split layers.
    ///
    /// ```no_run
    /// # use ponko::prelude::*;
    /// # fn setup(ctx: &mut Ctx) {
    /// let hero = SpriteClips::aseprite(&ctx.gfx.load_aseprite("hero.json", false), None);
    /// ctx.world.spawn((ponko::d2::Transform::at(vec2(100.0, 100.0)), SpriteAnimator::new(hero, "idle")));
    /// # }
    /// ```
    #[must_use]
    pub fn aseprite(atlas: &Aseprite, layer: Option<&str>) -> Self {
        Self::of(ClipSet {
            file: Some(atlas.path().into()),
            layer: layer.map(Into::into),
            ..ClipSet::new(Images::Aseprite(atlas.clone()))
        })
    }

    pub(crate) fn of(set: ClipSet) -> Self {
        Self(Arc::new(Shared {
            set: RwLock::new(set),
            reported: Mutex::default(),
        }))
    }

    pub(crate) fn set(&self) -> RwLockReadGuard<'_, ClipSet> {
        self.0.set.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts what a changed file says in place of what is there, for every
    /// clone.
    pub(crate) fn replace(&self, set: ClipSet) {
        *self.0.set.write().unwrap_or_else(PoisonError::into_inner) = set;
        self.0.reported.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// A copy that is `change`d: what plays the clips already goes on with
    /// them as they are.
    fn changed(self, change: impl FnOnce(&mut ClipSet)) -> Self {
        let mut set = self.set().clone();
        change(&mut set);
        // What was said in code isn't in the file.
        set.file = None;
        Self::of(set)
    }

    /// Adds a clip that starts over at its end: `frames` of the sheet, as a
    /// range or in any order (`[0, 1, 2, 1]`), at `fps` frames a second. One
    /// that has the name already is replaced.
    #[must_use]
    pub fn clip(self, name: &str, frames: impl IntoIterator<Item = u32>, fps: f32) -> Self {
        self.with(name, frames, fps, false)
    }

    /// Adds a clip that is played once and then holds its last frame.
    #[must_use]
    pub fn once(self, name: &str, frames: impl IntoIterator<Item = u32>, fps: f32) -> Self {
        self.with(name, frames, fps, true)
    }

    fn with(self, name: &str, frames: impl IntoIterator<Item = u32>, fps: f32, once: bool) -> Self {
        let time = time_at(fps);
        let steps = frames.into_iter().map(|frame| Step { frame, time });
        let mut clip = Clip::new(name, steps, None);
        clip.stops = once.then(|| clip.len());
        self.changed(|set| match set.clips.iter_mut().find(|c| *c.name == *name) {
            Some(there) => *there = clip,
            None => set.clips.push(clip),
        })
    }

    /// Sends a [`SpriteEvent`] called `name` each time frame `frame` of
    /// `clip` begins to show, counted from 0 within the clip: the foot that
    /// touches the ground, the sword that hits.
    #[must_use]
    pub fn event(self, clip: &str, frame: u32, name: &str) -> Self {
        if !self.has(clip) {
            self.report(clip);
            return self;
        }
        self.changed(|set| set.add_event(clip, frame, name))
    }

    /// The names of the clips.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        self.set()
            .read(|clips| clips.iter().map(|c| c.name.to_string()).collect())
    }

    /// The sprite a clip begins with, for the color, the pivot or the depth
    /// an animated sprite should have: spawn it beside the
    /// [`SpriteAnimator`], which adds one by itself if there is none. The
    /// first frame of all if there is no such clip.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, hero: SpriteClips) {
    /// let sprite = hero.sprite("idle").with_z(0.5);
    /// ctx.world.spawn((ponko::d2::Transform::at(vec2(100.0, 100.0)), sprite, SpriteAnimator::new(hero, "idle")));
    /// # }
    /// ```
    #[must_use]
    pub fn sprite(&self, clip: &str) -> Sprite {
        let set = self.set();
        let frame = set.read(|clips| find(clips, clip).map_or(0, |c| c.step(0).frame));
        set.sprite(frame)
    }

    /// The sprite that `clip` shows `seconds` after its start. `None` if there
    /// is no such clip.
    #[must_use]
    pub fn sprite_at(&self, clip: &str, seconds: f64) -> Option<Sprite> {
        let set = self.set();
        let frame = set.read(|clips| Some(find(clips, clip)?.frame_at(seconds * 1000.0)))?;
        Some(set.sprite(frame))
    }

    /// The file they are from and the layer of it.
    pub(crate) fn source(&self) -> (Option<Arc<str>>, Option<Arc<str>>) {
        let set = self.set();
        (set.file.clone(), set.layer.clone())
    }

    fn has(&self, clip: &str) -> bool {
        self.set().read(|clips| find(clips, clip).is_some())
    }

    /// The name of the first clip.
    fn first(&self) -> Arc<str> {
        self.set().read(|clips| {
            let named = clips.iter().find(|c| !c.name.is_empty());
            named.or(clips.first()).map_or_else(|| "".into(), |c| c.name.clone())
        })
    }

    /// Says once that there is no clip `name`, and which one may be meant.
    fn report(&self, name: &str) {
        let mut reported = self.0.reported.lock().unwrap_or_else(PoisonError::into_inner);
        if reported.contains(name) {
            return;
        }
        reported.insert(name.to_string());
        let names = self.names();
        let known: Vec<&str> = names.iter().map(String::as_str).filter(|n| !n.is_empty()).collect();
        let place = self.set().file.as_ref().map_or(String::new(), |f| format!(" in {f}"));
        let all = if known.is_empty() {
            "it has none".to_string()
        } else {
            format!("the clips are {}", known.join(", "))
        };
        let meant = crate::suggest::suggestions(name, &known);
        let meant = meant
            .first()
            .map_or(String::new(), |m| format!(". Did you mean \"{m}\"?"));
        ponko_base::say!(Warn, "no sprite clip \"{name}\"{place}: {all}{meant}");
    }
}

impl ClipSet {
    /// Lets `read` see the clips, wherever they are.
    fn read<R>(&self, read: impl FnOnce(&[Clip]) -> R) -> R {
        match &self.images {
            Images::Sheet(_) | Images::Cut(_) => read(&self.clips),
            Images::Aseprite(atlas) => atlas.read_clips(read),
        }
    }

    fn sprite(&self, frame: u32) -> Sprite {
        match &self.images {
            Images::Sheet(sheet) => sheet.sprite(frame),
            Images::Cut(cut) => Sprite::new(cut.texture).with_region(cut.region(frame)),
            Images::Aseprite(atlas) => atlas.frame(frame, self.layer.as_deref()),
        }
    }

    pub(crate) fn add_event(&mut self, clip: &str, step: u32, name: &str) {
        match &self.images {
            Images::Sheet(_) | Images::Cut(_) => {
                if let Some(clip) = self.clips.iter_mut().find(|c| *c.name == *clip) {
                    clip.events.push((step, name.into()));
                }
            }
            Images::Aseprite(..) => self.events.push((clip.into(), step, name.into())),
        }
    }

    /// Tells `event` what happens when `step` of `clip` begins.
    fn begins(&self, clip: &Clip, step: u32, event: &mut dyn FnMut(&Arc<str>, &Arc<str>)) {
        let step = step % clip.len();
        for (at, name) in &clip.events {
            if *at == step {
                event(&clip.name, name);
            }
        }
        for (of, at, name) in &self.events {
            if *at == step && **of == *clip.name {
                event(&clip.name, name);
            }
        }
    }
}

/// Frame `frame` of a clip with an event on it has begun to show: a
/// footstep, a hit. Sent as other events are, once each time it is passed,
/// also when a long frame passes several.
///
/// ```
/// # use ponko::prelude::*;
/// fn footsteps(ctx: &mut Ctx) {
///     for event in ctx.events.read::<SpriteEvent>() {
///         if event.is("step") {
///             println!("{:?} puts a foot down", event.entity);
///         }
///     }
/// }
/// ```
///
/// Frames play sprites, each machine at its own times, and a server that
/// draws nothing plays none. What every player of a lockstep game must agree
/// on is better counted in ticks.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SpriteEvent {
    /// What is animated.
    pub entity: Entity,
    /// The clip that played.
    pub clip: Arc<str>,
    /// The name of the event.
    pub name: Arc<str>,
}

impl SpriteEvent {
    /// Whether this is the event called `name`.
    #[must_use]
    pub fn is(&self, name: &str) -> bool {
        *self.name == *name
    }
}

/// Plays the named clips of a sprite: say in every tick what the character
/// does, and it changes only when that does.
///
/// ```
/// # use ponko::prelude::*;
/// # fn pose(animator: &mut SpriteAnimator, grounded: bool, moving: bool) {
/// animator.play(if !grounded { "jump" } else if moving { "run" } else { "idle" });
/// # }
/// ```
///
/// It adds a [`Sprite`] to its entity if there is none, and gives it its
/// image; the color, the depth and [`flip_x`](Sprite::flip_x) are yours. The
/// clips are [`SpriteClips`], from a sheet or an Aseprite file.
#[derive(Debug, Clone, Component)]
pub struct SpriteAnimator {
    clips: SpriteClips,
    clip: Arc<str>,
    /// The clip after this one, for [`play_then`](Self::play_then).
    next: Option<Arc<str>>,
    /// What the game asked for last. What plays goes on by itself, at
    /// another time on every machine.
    asked: (Arc<str>, Option<Arc<str>>),
    /// How fast it plays: `1` as the clips say, `0` stands still.
    pub speed: f32,
    at: Place,
}

/// How far a clip is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Place {
    /// How many frames of it are over.
    pub(crate) step: u32,
    /// For how long this one is showing, in milliseconds.
    pub(crate) into: f64,
    /// Its first frame wasn't shown yet, so its event is to come.
    pub(crate) new: bool,
    /// It was played once and holds its last frame.
    pub(crate) finished: bool,
}

impl Place {
    pub(crate) const START: Self = Self {
        step: 0,
        into: 0.0,
        new: true,
        finished: false,
    };
}

impl SpriteAnimator {
    /// Plays `clip` of `clips`. If there is no such clip the log says so, and
    /// the first frame shows.
    #[must_use]
    pub fn new(clips: SpriteClips, clip: &str) -> Self {
        Self::start(clips, Some(clip))
    }

    /// As [`new`](Self::new), with the first clip if `clip` says none.
    pub(crate) fn start(clips: SpriteClips, clip: Option<&str>) -> Self {
        let clip = clip.map_or_else(|| clips.first(), Into::into);
        Self {
            clips,
            asked: (clip.clone(), None),
            clip,
            next: None,
            speed: 1.0,
            at: Place::START,
        }
    }

    /// Plays `clip`. Nothing happens if that is what plays already, so call
    /// it in every tick. If there is no such clip the log says so once, and
    /// what plays goes on.
    pub fn play(&mut self, clip: &str) {
        self.go(clip, None, false);
    }

    /// Plays `clip` from its start, also if it plays already.
    pub fn restart(&mut self, clip: &str) {
        self.go(clip, None, true);
    }

    /// Plays `clip` to its end once, and `next` from there on. Nothing
    /// happens while `clip` plays already.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(animator: &mut SpriteAnimator) {
    /// animator.play_then("attack", "idle");
    /// # }
    /// ```
    pub fn play_then(&mut self, clip: &str, next: &str) {
        self.go(clip, Some(next), false);
    }

    fn go(&mut self, clip: &str, next: Option<&str>, again: bool) {
        // The usual case, in every tick.
        if !again && *self.clip == *clip && self.next.as_deref() == next && self.asked() == (clip, next) {
            return;
        }
        for name in [Some(clip), next].into_iter().flatten() {
            if !self.clips.has(name) {
                self.clips.report(name);
                return;
            }
        }
        if again || *self.clip != *clip {
            self.clip = clip.into();
            self.at = Place::START;
        }
        self.next = next.map(Into::into);
        self.asked = (self.clip.clone(), self.next.clone());
    }

    /// The clip that plays.
    #[must_use]
    pub fn clip(&self) -> &str {
        &self.clip
    }

    /// The frame of the clip that shows, counted from 0 within the clip.
    #[must_use]
    pub fn frame(&self) -> u32 {
        let set = self.clips.set();
        set.read(|clips| find(clips, &self.clip).map_or(0, |c| self.at.step % c.len()))
    }

    /// `true` once a clip that is played once is at its end.
    #[must_use]
    pub fn finished(&self) -> bool {
        self.at.finished
    }

    /// The clips it plays.
    #[must_use]
    pub fn clips(&self) -> &SpriteClips {
        &self.clips
    }

    /// Plays other clips, the same one if they have it: another costume.
    pub fn set_clips(&mut self, clips: SpriteClips) {
        self.clips = clips;
    }

    /// The same at another [`speed`](Self::speed).
    #[must_use]
    pub fn with_speed(self, speed: f32) -> Self {
        Self { speed, ..self }
    }

    pub(crate) fn asked(&self) -> (&str, Option<&str>) {
        (&self.asked.0, self.asked.1.as_deref())
    }

    pub(crate) fn place(&self) -> (Option<&str>, Place) {
        (self.next.as_deref(), self.at)
    }

    /// Goes on where a save was, with what the game had asked for if that
    /// isn't what plays any more.
    pub(crate) fn resume(&mut self, next: Option<&str>, asked: Option<(&str, Option<&str>)>, at: Place) {
        self.next = next.map(Into::into);
        self.asked = match asked {
            Some((clip, next)) => (clip.into(), next.map(Into::into)),
            None => (self.clip.clone(), self.next.clone()),
        };
        self.at = at;
    }

    /// Plays `dt` more seconds and gives `sprite` its image. `event` is told
    /// the clip and the name of what happens meanwhile.
    fn advance(&mut self, dt: f32, sprite: &mut Sprite, event: &mut dyn FnMut(&Arc<str>, &Arc<str>)) {
        let set = self.clips.set();
        let frame = set.read(|clips| {
            let mut clip = find(clips, &self.clip)?;
            let mut left = f64::from(dt) * 1000.0 * f64::from(self.speed.max(0.0));
            if !left.is_finite() {
                left = 0.0; // it would never get there
            }
            if self.at.new {
                self.at.new = false;
                set.begins(clip, 0, event);
            }
            while !self.at.finished {
                let time = clip.step(self.at.step).time;
                // Below 0 for a place that was set further on: from there.
                let rest = time - self.at.into;
                if left < rest {
                    self.at.into += left;
                    break;
                }
                left -= rest;
                let stops = clip.stops.or(self.next.is_some().then(|| clip.len()));
                if stops.is_none_or(|stops| self.at.step + 1 < stops) {
                    self.at.step += 1;
                    if stops.is_none() {
                        self.at.step %= clip.len();
                    }
                    self.at.into = 0.0;
                    set.begins(clip, self.at.step, event);
                } else if let Some(next) = self.next.as_ref().and_then(|next| find(clips, next)) {
                    clip = next;
                    self.clip = next.name.clone();
                    self.next = None;
                    self.at = Place {
                        new: false,
                        ..Place::START
                    };
                    set.begins(clip, 0, event);
                } else {
                    self.at.into = time;
                    self.at.finished = true;
                }
            }
            Some(clip.step(self.at.step).frame)
        });
        // Without the clip (a changed file lost it) the last image stays.
        if let Some(frame) = frame {
            let now = set.sprite(frame);
            sprite.texture = now.texture;
            sprite.region = now.region;
        } else {
            drop(set);
            self.clips.report(&self.clip);
        }
    }
}

/// Gives an entity with a [`SpriteAnimator`] a sprite to show it with.
pub(crate) fn dress(world: &mut HookWorld, e: Entity) {
    if world.has::<Sprite>(e) {
        return;
    }
    if let Some(sprite) = world.get::<SpriteAnimator>(e).map(|a| a.clips.sprite(&a.clip)) {
        world.commands().insert(e, sprite);
    }
}

/// Plays every [`SpriteAnimator`] for `dt` seconds and sends its events.
pub(super) fn play(ctx: &mut Ctx, passed: Passed) {
    let events = Mutex::new(std::mem::take(&mut ctx.gfx.sprite_events));
    ctx.world
        .query::<(Entity, &mut SpriteAnimator, &mut Sprite, Option<&RealTime>)>()
        .par_for_each(|(entity, animator, sprite, real)| {
            animator.advance(passed.of(real), sprite, &mut |clip, name| {
                let event = SpriteEvent {
                    entity,
                    clip: clip.clone(),
                    name: name.clone(),
                };
                events.lock().unwrap_or_else(PoisonError::into_inner).push(event);
            });
        });
    let mut events = events.into_inner().unwrap_or_else(PoisonError::into_inner);
    // Threads add them in any order; those of one entity stay in theirs.
    events.sort_by_key(|e| e.entity);
    for event in events.drain(..) {
        ctx.events.send(event);
    }
    ctx.gfx.sprite_events = events;
}
