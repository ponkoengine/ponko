//! Captions: what a sound says, as text for as long as it plays, with who
//! says it and where it comes from.
//!
//! ```
//! use ponko::prelude::*;
//! use ponko::captions::Caption;
//!
//! fn speak(ctx: &mut Ctx, voice: Sound, captain: Entity) {
//!     let line = ctx.audio.play(voice);
//!     ctx.caption(line, Caption::new("The bridge is out!").speaker("Captain").at(captain));
//! }
//! ```
//!
//! The player turns them off in [`ctx.settings`](crate::settings::Settings::set_captions),
//! or on the [options page](crate::options). See
//! [Captions](https://ponko.dev/guide/captions.html) in the guide.
//!
//! **Maturity: experimental**, from the guide chapter `captions.md`. Game: none yet. Tests:
//! `tests/accessibility.rs`. Platforms: macOS, headless. Graphics: the `accessibility` example.
//! Missing: a game that uses them. Rust only.

#![deny(missing_docs)]

use crate::audio::Playing;
use crate::color::Color;
use crate::ctx::Ctx;
use crate::math::{Vec2, Vec3, vec2};
use crate::texture::{Texture, TextureFilter};
use crate::ui::UiId;
use ponko_ecs::Entity;

/// Where the lines are, and one of them.
const PLACE: &str = "ponko/captions/place.json";
const LINE: &str = "ponko/captions/line.json";

/// The files every game has.
pub(crate) const READY: [(&str, &str); 2] = [
    (PLACE, include_str!("../assets/ponko/captions/place.json")),
    (LINE, include_str!("../assets/ponko/captions/line.json")),
];

/// Most lines at once: more can't be read.
const MOST: usize = 3;

/// The text of a sound, for [`Ctx::caption`]. A plain text is one too.
///
/// ```
/// use ponko::captions::Caption;
/// use ponko::prelude::*;
/// let line = Caption::new("The bridge is out!").speaker("Captain").at(vec2(300.0, 80.0));
/// let noise = Caption::from("[A door creaks]");
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Caption {
    text: String,
    speaker: Option<String>,
    color: Option<Color>,
    from: Option<CaptionPlace>,
    most: Option<f32>,
    /// Of a timeline: stays for exactly this long, for whom, and whether
    /// also with captions off.
    timed: Option<Timed>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Timed {
    seconds: f32,
    by: Entity,
    always: bool,
}

impl Caption {
    /// What is said, or what the sound is: `"[A door creaks]"`. The words
    /// themselves or a key of the string tables.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            speaker: None,
            color: None,
            from: None,
            most: None,
            timed: None,
        }
    }

    /// Who says it, before the text: a name or a key of the string tables.
    #[must_use]
    pub fn speaker(mut self, name: impl Into<String>) -> Self {
        self.speaker = Some(name.into());
        self
    }

    /// The colour of the speaker's name, to tell speakers apart.
    #[must_use]
    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// Where the sound comes from: an arrow points there while it isn't in
    /// front of the player. An entity is followed.
    #[must_use]
    pub fn at(mut self, place: impl Into<CaptionPlace>) -> Self {
        self.from = Some(place.into());
        self
    }

    /// Goes after this long, though the sound goes on: an alarm needs no
    /// text for as long as it rings.
    #[must_use]
    pub fn seconds(mut self, seconds: f32) -> Self {
        self.most = Some(seconds).filter(|s| s.is_finite());
        self
    }

    /// Without a sound: is up for `seconds`, or until the timeline of `by`
    /// ends; `always`: also with captions off.
    pub(crate) fn timed(mut self, seconds: f32, always: bool, by: Entity) -> Self {
        self.timed = Some(Timed { seconds, by, always });
        self
    }

    /// The shortest time that is enough to read it.
    fn reading_time(&self) -> f32 {
        1.0 + 0.04 * self.text.chars().count() as f32
    }
}

impl From<&str> for Caption {
    fn from(text: &str) -> Self {
        Self::new(text)
    }
}

impl From<String> for Caption {
    fn from(text: String) -> Self {
        Self::new(text)
    }
}

/// Where a sound comes from: a point of the 2D world, one of the 3D world, or
/// an entity. [`Caption::at`] takes each as it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CaptionPlace {
    /// A point of the 2D world.
    Point(Vec2),
    /// A point of the 3D world.
    Point3D(Vec3),
    /// Where this entity is, as long as it is there.
    Entity(Entity),
}

impl From<Vec2> for CaptionPlace {
    fn from(point: Vec2) -> Self {
        Self::Point(point)
    }
}

impl From<Vec3> for CaptionPlace {
    fn from(point: Vec3) -> Self {
        Self::Point3D(point)
    }
}

impl From<Entity> for CaptionPlace {
    fn from(entity: Entity) -> Self {
        Self::Entity(entity)
    }
}

/// A caption that is up.
struct Line {
    playing: Option<Playing>,
    caption: Caption,
    /// How long it is up.
    age: f32,
    shown: Option<UiId>,
}

/// The captions of a game.
#[derive(Default)]
pub(crate) struct Captions {
    /// The latest last.
    lines: Vec<Line>,
    place: Option<UiId>,
    /// Points right.
    arrow: Option<Texture>,
}

/// # Captions
impl Ctx {
    /// Shows what `playing` says, at the bottom of the window, until the
    /// sound ends. A short sound's text stays long enough to be read.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::captions::Caption;
    /// Game::new("t", 640, 480).headless_frames(true).run_headless_with(1, |ctx| {
    ///     let creak = ctx.audio.create(8000, &[0.0; 800]);
    ///     let playing = ctx.audio.play(creak);
    ///     ctx.caption(playing, "[A door creaks]");
    ///     assert_eq!(ctx.captions().collect::<Vec<_>>(), ["[A door creaks]"]);
    /// });
    /// ```
    ///
    /// At most three are up, the newest at the bottom. The same text again,
    /// as of steps, stays one line. Nothing is shown to a player who turned
    /// captions off ([`Settings::set_captions`](crate::settings::Settings::set_captions)),
    /// and the game need not ask.
    pub fn caption(&mut self, playing: Playing, caption: impl Into<Caption>) {
        if self.net.is_resimulating() {
            return; // it was said the first time
        }
        if self.sequences.in_skipped {
            return; // nobody heard it
        }
        self.caption_line(Some(playing), caption.into());
    }

    /// Shows a line that no sound says.
    pub(crate) fn caption_line(&mut self, playing: Option<Playing>, caption: Caption) {
        let lines = &mut self.captions.lines;
        let same = |line: &Line| line.caption.text == caption.text && line.caption.speaker == caption.speaker;
        if let Some(line) = lines.iter_mut().find(|line| same(line)) {
            (line.playing, line.caption, line.age) = (playing, caption, 0.0);
            return;
        }
        lines.push(Line {
            playing,
            caption,
            age: 0.0,
            shown: None,
        });
        if lines.len() > MOST
            && let Some(node) = lines.remove(0).shown
        {
            self.ui.remove(node);
        }
    }

    /// The texts of the captions there are now, the oldest first, also while
    /// the player has them off.
    pub fn captions(&self) -> impl Iterator<Item = &str> {
        self.captions.lines.iter().map(|line| line.caption.text.as_str())
    }

    /// Takes the lines away that the timelines of `by` said.
    pub(crate) fn hush(&mut self, by: Entity) {
        let ui = &mut self.ui;
        self.captions.lines.retain_mut(|line| {
            let stays = line.caption.timed.is_none_or(|timed| timed.by != by);
            if !stays && let Some(node) = line.shown {
                ui.remove(node);
            }
            stays
        });
    }

    /// Takes all captions away: a scene was skipped.
    pub fn clear_captions(&mut self) {
        for line in std::mem::take(&mut self.captions.lines) {
            if let Some(node) = line.shown {
                self.ui.remove(node);
            }
        }
    }

    /// Once a frame, after the game's systems.
    #[inline]
    pub(crate) fn drive_captions(&mut self) {
        if !self.captions.lines.is_empty() || self.captions.place.is_some() {
            self.show_captions();
        }
    }

    fn show_captions(&mut self) {
        let mut captions = std::mem::take(&mut self.captions);
        // They are read at the player's pace, not at the game's speed. Paused,
        // only the ticks count that a tool or a debug key steps.
        let dt = if self.time.is_paused() {
            self.time.game_dt()
        } else {
            self.time.frame_dt()
        };
        captions.lines.retain_mut(|line| {
            line.age += dt;
            let over = line.caption.most.is_some_and(|most| line.age >= most);
            let read = line.age >= line.caption.reading_time();
            let stays = match line.caption.timed {
                Some(timed) => line.age < timed.seconds,
                None => !over && (!read || line.playing.is_some_and(|sound| self.audio.is_playing(sound))),
            };
            if !stays && let Some(node) = line.shown {
                self.ui.remove(node);
            }
            stays
        });
        let on = self.settings.captions();
        let wanted = |line: &Line| on || line.caption.timed.is_some_and(|timed| timed.always);
        if !captions.lines.iter().any(wanted) {
            if let Some(place) = captions.place.take() {
                self.ui.close(place);
            }
            captions.lines.iter_mut().for_each(|line| line.shown = None);
            self.captions = captions;
            return;
        }
        // The game may have cleared the whole UI.
        let place = match captions.place.filter(|&place| self.ui.is_hud(place)) {
            Some(place) => place,
            None => {
                captions.lines.iter_mut().for_each(|line| line.shown = None);
                *captions.place.insert(self.ui.open_hud(PLACE))
            }
        };
        let arrow = *captions.arrow.get_or_insert_with(|| {
            let arrow = self.gfx.create_texture(ARROW as u32, ARROW as u32, &arrow());
            self.gfx.set_texture_filter(arrow, TextureFilter::Linear);
            arrow
        });
        let lines = self.ui.find_in(place, "lines").unwrap_or(place);
        for line in captions.lines.iter_mut().filter(|line| wanted(line)) {
            let node = *line.shown.get_or_insert_with(|| self.ui.add_file(lines, LINE));
            let caption = &line.caption;
            let text = self.told(&caption.text);
            let speaker = caption.speaker.as_ref().map(|name| self.told(name));
            let way = caption.from.and_then(|from| self.way_to(from));
            let color = caption.color.unwrap_or(self.ui.theme().accent);
            self.ui.set(node, "text", text);
            self.ui.set(node, "has_speaker", speaker.is_some());
            self.ui.set(
                node,
                "speaker",
                speaker.map(|name| format!("{name}:")).unwrap_or_default(),
            );
            self.ui.set(node, "color", color);
            self.ui.set(node, "arrow", arrow);
            for (name, of) in Way::ALL {
                self.ui.set(node, name, way == Some(of));
            }
        }
        self.captions = captions;
    }

    /// Which way the player finds `place`; `None` in front of them.
    fn way_to(&self, place: CaptionPlace) -> Option<Way> {
        match place {
            CaptionPlace::Point(point) => {
                let window = self.window_size();
                let seen = self.camera.world_to_screen(point) / window.max(Vec2::ONE);
                way_on_screen(seen)
            }
            #[cfg(feature = "3d")]
            CaptionPlace::Point3D(point) => {
                let ears = self.audio.listener();
                way_around(ears.rotation.inverse() * (point - ears.position))
            }
            #[cfg(not(feature = "3d"))]
            CaptionPlace::Point3D(_) => None,
            CaptionPlace::Entity(entity) => {
                #[cfg(feature = "3d")]
                if let Some(at) = self.world.get::<crate::d3::Transform>(entity) {
                    return self.way_to(CaptionPlace::Point3D(at.position));
                }
                let at = self.world.get::<crate::d2::Transform>(entity)?.position;
                self.way_to(CaptionPlace::Point(at))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    Left,
    Right,
    /// Above the picture.
    Up,
    /// Below the picture, or behind the player.
    Down,
}

impl Way {
    /// With their names in the file of a line.
    const ALL: [(&str, Self); 4] = [
        ("left", Self::Left),
        ("right", Self::Right),
        ("up", Self::Up),
        ("down", Self::Down),
    ];
}

/// How many pixels the arrow is wide and high.
const ARROW: usize = 32;

/// The pixels of a white arrow that points right. The built-in font has none.
fn arrow() -> Vec<u8> {
    let pixel = |i: usize| {
        let at = vec2((i % ARROW) as f32 + 0.5, (i / ARROW) as f32 + 0.5);
        // How far it is inside of the long sides, and of the short one.
        let y = (at.y - 16.0).abs();
        let inside = ((30.0 - at.x) * 0.5 - y).min(at.x - 3.0);
        [255, 255, 255, (inside.clamp(0.0, 1.0) * 255.0) as u8]
    };
    (0..ARROW * ARROW).flat_map(pixel).collect()
}

/// The way to a point of the window, from 0 to 1.
fn way_on_screen(seen: Vec2) -> Option<Way> {
    match (seen.x, seen.y) {
        (x, _) if x < 0.25 => Some(Way::Left),
        (x, _) if x > 0.75 => Some(Way::Right),
        (_, y) if y < 0.0 => Some(Way::Up),
        (_, y) if y > 1.0 => Some(Way::Down),
        _ => None,
    }
}

/// The way to a point around the player's head, who looks at -Z.
#[cfg(feature = "3d")]
fn way_around(offset: Vec3) -> Option<Way> {
    let turn = offset.x.atan2(-offset.z).to_degrees();
    if offset.length_squared() < 0.01 || turn.abs() < 25.0 {
        None
    } else if turn.abs() > 150.0 {
        Some(Way::Down)
    } else if turn > 0.0 {
        Some(Way::Right)
    } else {
        Some(Way::Left)
    }
}

#[cfg(all(test, feature = "3d"))]
mod tests {
    use super::*;
    use crate::math::{vec2, vec3};

    #[test]
    fn the_way_is_told_from_the_player() {
        assert_eq!(way_around(vec3(0.0, 0.0, -5.0)), None);
        assert_eq!(way_around(vec3(5.0, 0.0, -1.0)), Some(Way::Right));
        assert_eq!(way_around(vec3(-5.0, 0.0, 1.0)), Some(Way::Left));
        assert_eq!(way_around(vec3(0.1, 0.0, 5.0)), Some(Way::Down));
        assert_eq!(way_on_screen(vec2(0.5, 0.5)), None);
        assert_eq!(way_on_screen(vec2(-3.0, 0.5)), Some(Way::Left));
        assert_eq!(way_on_screen(vec2(0.5, 1.2)), Some(Way::Down));
    }
}
