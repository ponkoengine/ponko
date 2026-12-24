//! The sounds of menus. The engine knows why something in a menu happened
//! (the focus moved, a button was pressed, a screen was closed), so it plays
//! the sounds: [`Ui::set_sounds`] once for the whole game, or `sounds` in a
//! theme file.

use glam::Vec2;

use super::retained::{Ui, UiEvent, UiId, UiInput, UiWidget};
use crate::audio::{Audio, AudioBus, AudioEffects, Sound, SoundParams};

/// The sounds of every menu, given with [`Ui::set_sounds`]. The engine plays
/// them for what the *player* does, with the mouse, a finger, the keyboard or
/// a controller; what code does (opening a screen, moving the focus) makes no
/// sound. A frame plays one at most: the one that says most.
///
/// A theme file has the same under `sounds`.
/// ```
/// use ponko::prelude::*;
/// use ponko::ui::UiSounds;
/// Game::new("Menu", 640, 480).run_headless_with(1, |ctx| {
///     let tick = ctx.audio.create(1_000, &[0.2; 20]);
///     let click = ctx.audio.create(1_000, &[0.4; 40]);
///     ctx.ui.set_sounds(UiSounds {
///         focus: Some(tick),
///         confirm: Some(click),
///         ..UiSounds::on_bus(ctx.audio.bus("ui"))
///     });
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UiSounds {
    /// The focus moved, or the mouse came over something that can be used.
    pub focus: Option<Sound>,
    /// Something was pressed, chosen or dropped.
    pub confirm: Option<Sound>,
    /// A slider moved, or a value changed with the arrows. Without one,
    /// `focus` is heard.
    pub change: Option<Sound>,
    /// A screen, a window or a pop-up was closed. Without one, a button that
    /// closes its screen sounds like any other.
    pub back: Option<Sound>,
    /// Something that is disabled was pressed.
    pub refused: Option<Sound>,
    /// The bus they play on. Default: the one of sound effects, `sfx`.
    pub bus: AudioBus,
    /// 1 (default) is as recorded.
    pub volume: f32,
    /// How far each one's pitch is off, up or down, so that a long list
    /// doesn't sound like a machine. Default 0.04, four hundredths.
    pub pitch: f32,
    /// The least time between two of them in seconds: a dragged slider and a
    /// held key don't rattle. One that says more is always heard. Default
    /// 0.06.
    pub gap: f32,
}

impl Default for UiSounds {
    /// Silence.
    fn default() -> Self {
        Self::on_bus(AudioBus::default())
    }
}

impl UiSounds {
    /// No sounds yet, on this bus: fill in those there are.
    /// ```
    /// use ponko::ui::UiSounds;
    /// let none = UiSounds::on_bus(Default::default());
    /// assert_eq!(none, UiSounds::default());
    /// assert_eq!(none.confirm, None);
    /// ```
    #[must_use]
    pub fn on_bus(bus: AudioBus) -> Self {
        Self {
            focus: None,
            confirm: None,
            change: None,
            back: None,
            refused: None,
            bus,
            volume: 1.0,
            pitch: 0.04,
            gap: 0.06,
        }
    }

    fn of(&self, cue: Cue) -> Option<Sound> {
        match cue {
            Cue::Focus => self.focus,
            Cue::Change => self.change.or(self.focus),
            Cue::Confirm => self.confirm,
            Cue::Back => self.back.or(self.confirm),
            Cue::Refused => self.refused,
        }
    }
}

/// What happened. A later one says more than one before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Cue {
    Focus,
    Change,
    Confirm,
    Back,
    Refused,
}

/// What a widget has instead of the sounds of all.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum OwnSound {
    Silent,
    Plays(Sound),
}

/// A sound to play now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct UiSoundNow {
    sound: Sound,
    bus: AudioBus,
    volume: f32,
    speed: f32,
}

impl UiSoundNow {
    pub fn play(self, audio: &mut Audio) {
        if audio.is_live(self.sound) {
            let params = SoundParams::default().with_volume(self.volume).with_speed(self.speed);
            audio.play_on(self.sound, params, self.bus, AudioEffects::default());
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct SoundState {
    set: Option<UiSounds>,
    /// What a panel in the world has from the screen's UI.
    pub lent: Option<UiSounds>,
    /// The widget the player used in this pass, and its own sound: it may be
    /// gone when the pass ends.
    used: Option<Option<OwnSound>>,
    /// What the mouse was over, and where.
    over: Option<UiId>,
    pointer: Vec2,
    /// What was heard last, and how long ago.
    last: Option<(Cue, f32)>,
    /// How many were played.
    count: u32,
    pub now: Option<UiSoundNow>,
}

impl SoundState {
    /// `dt` seconds go by.
    pub(super) fn rest(&mut self, dt: f32) {
        if let Some((_, ago)) = &mut self.last {
            *ago += dt;
        }
    }
}

/// What a pass found, to be compared with what it leaves.
pub(super) struct Before {
    focus: Option<UiId>,
    popup: bool,
    /// The focus is on its way to a row of a list that wasn't seen yet.
    going: bool,
}

/// # Sounds
///
/// The engine plays the sounds of a menu, since it knows why each thing
/// happened: [`set_sounds`](Self::set_sounds) once, then a widget can have
/// [its own](Self::set_sound) or [none](Self::set_silent).
impl Ui {
    /// Gives every widget its sounds, for the mouse, touch, the keyboard and
    /// controllers. Screens on panels in the 3D world have them too, unless
    /// their own UI was given others. `UiSounds::default()` is silence. Comes
    /// before the `sounds` of a theme file.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::UiSounds;
    /// # fn f(ctx: &mut Ctx) {
    /// let click = ctx.audio.load_sound("ui/click.ogg");
    /// ctx.ui.set_sounds(UiSounds { confirm: Some(click), ..Default::default() });
    /// # }
    /// ```
    pub fn set_sounds(&mut self, sounds: UiSounds) {
        self.sounds.set = Some(sounds);
    }

    /// The sounds in use: those of [`set_sounds`](Self::set_sounds), else
    /// those of the theme file. `None` without either.
    /// ```
    /// assert_eq!(ponko::ui::Ui::default().sounds(), None);
    /// ```
    #[must_use]
    pub fn sounds(&self) -> Option<UiSounds> {
        self.sounds.set.or_else(|| self.styles.sounds(0)).or(self.sounds.lent)
    }

    /// Gives a widget a sound of its own, heard when it is pressed or its
    /// value changes instead of that of [`set_sounds`](Self::set_sounds).
    /// `None` takes it back, and [`set_silent`](Self::set_silent) too.
    /// ```
    /// use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, root: ponko::ui::UiId) {
    /// let coins = ctx.audio.load_sound("ui/coins.ogg");
    /// let buy = ctx.ui.button(root, "Buy").sound(coins).id();
    /// ctx.ui.set_sound(buy, None); // like the others again
    /// # }
    /// ```
    pub fn set_sound(&mut self, id: UiId, sound: Option<Sound>) {
        self.set_own_sound(id, sound.map(OwnSound::Plays));
    }

    /// Whether a widget, and what is in it, makes no sound.
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let skip = ui.button(root, "Skip").silent().id();
    /// ui.set_silent(skip, false); // like the others again
    /// ```
    pub fn set_silent(&mut self, id: UiId, silent: bool) {
        self.set_own_sound(id, silent.then_some(OwnSound::Silent));
    }

    pub(super) fn set_own_sound(&mut self, id: UiId, own: Option<OwnSound>) {
        if self.extra(id).map_or(own.is_some(), |e| e.sound != own)
            && let Some(e) = self.extra_mut(id)
        {
            e.sound = own;
        }
    }

    /// What a node has instead of the sounds of all: said for it, for the
    /// widget it is a part of or by its style; silence comes from around it,
    /// too.
    fn own_sound(&self, id: UiId) -> Option<OwnSound> {
        let of = |id: UiId| {
            let said = self.extra(id).and_then(|e| e.sound);
            said.or_else(|| self.styles.look(self.node(id)?.look).sound)
        };
        let part_of = || self.extra(id).and_then(|e| e.owner).and_then(of);
        if let Some(own) = of(id).or_else(part_of) {
            return Some(own);
        }
        let mut at = self.parent(id);
        while let Some(around) = at {
            if of(around) == Some(OwnSound::Silent) {
                return Some(OwnSound::Silent);
            }
            at = self.parent(around);
        }
        None
    }

    /// The player uses `id`, which may be gone after it did what it does.
    pub(super) fn sound_used(&mut self, id: UiId) {
        if self.sounds.used.is_none() {
            self.sounds.used = Some(self.own_sound(id));
        }
    }

    pub(super) fn before_sounds(&mut self) -> Before {
        self.sounds.used = None;
        Before {
            focus: self.focus,
            popup: self.widgets.popup.is_some(),
            going: self.goes_to_row(),
        }
    }

    /// The end of a pass: what the player did in it is heard. The widgets
    /// still have their own events here, or have been told
    /// ([`sound_used`](Self::sound_used)).
    pub(super) fn after_sounds(&mut self, before: Before, input: &UiInput, dt: f32) {
        self.sounds.rest(dt);
        let over = self.hovered.filter(|_| !input.held && !input.released);
        let came = over != self.sounds.over && input.pointer != self.sounds.pointer;
        self.sounds.pointer = input.pointer;
        self.sounds.over = over;
        let Some(sounds) = self.sounds() else { return };
        let Some((cue, own)) = self.cue(&before, input, over.filter(|_| came)) else {
            return;
        };
        let sound = match own {
            Some(OwnSound::Silent) => return,
            // Its own is for what it does.
            Some(OwnSound::Plays(sound)) if (Cue::Change..=Cue::Back).contains(&cue) => Some(sound),
            _ => sounds.of(cue),
        };
        let Some(sound) = sound else { return };
        let s = &mut self.sounds;
        if s.last.is_some_and(|(last, ago)| cue <= last && ago < sounds.gap) {
            return;
        }
        s.last = Some((cue, 0.0));
        s.count = s.count.wrapping_add(1);
        // Not one of the game's random numbers: those are its own.
        let off = (s.count.wrapping_mul(0x9e37_79b9) >> 16) as f32 / 32_768.0 - 1.0;
        s.now = Some(UiSoundNow {
            sound,
            bus: sounds.bus,
            volume: sounds.volume,
            speed: (1.0 + off * sounds.pitch).max(0.1),
        });
    }

    /// What says most of what the player did, and the own sound of the
    /// widget it was done with.
    fn cue(&self, before: &Before, input: &UiInput, came_over: Option<UiId>) -> Option<(Cue, Option<OwnSound>)> {
        let mut best: Option<(Cue, Option<OwnSound>)> = None;
        let mut add = |cue: Cue, own: Option<OwnSound>| {
            if best.is_none_or(|(b, _)| b < cue) {
                best = Some((cue, own));
            }
        };
        let popup = self.widgets.popup.is_some();
        if let Some(own) = self.sounds.used {
            add(Cue::Confirm, own);
        } else if popup && !before.popup {
            // A context menu.
            add(Cue::Confirm, None);
        } else if self.used.cancel && input.cancel || before.popup && !popup {
            add(Cue::Back, None);
        }
        for event in (0..self.events.sent_now()).filter_map(|i| self.events.now(i)) {
            match event {
                UiEvent::Clicked(id)
                | UiEvent::Submitted(id)
                | UiEvent::Chosen(id, _)
                | UiEvent::LinkClicked(id, _)
                | UiEvent::Dropped(id, _) => add(Cue::Confirm, self.own_sound(id)),
                // A button that closes the screen may have its own.
                UiEvent::ScreenPopped(id) | UiEvent::Closed(id) => {
                    let own = self.sounds.used.unwrap_or_else(|| self.own_sound(id));
                    add(Cue::Back, own);
                }
                UiEvent::ColorChanged(id) => add(Cue::Change, self.own_sound(id)),
                UiEvent::Changed(id) => match self.widget(id) {
                    // Typing, and sizes: nothing was chosen.
                    None | Some(UiWidget::TextInput | UiWidget::Window | UiWidget::Split) => {}
                    Some(_) => add(Cue::Change, self.own_sound(id)),
                },
                _ => {}
            }
        }
        let steered = input.next || input.previous || input.direction != Vec2::ZERO || before.going;
        if let Some(focus) = self.focus.filter(|&f| Some(f) != before.focus)
            && (steered || input.pressed && self.widget(focus) == Some(UiWidget::TextInput))
        {
            add(Cue::Focus, self.own_sound(focus));
        }
        if best.is_none() && input.pressed && self.refused_at(input.pointer) {
            return Some((Cue::Refused, None));
        }
        // A finger isn't over anything until it presses.
        if let Some(id) = came_over.filter(|_| best.is_none() && !self.touch_screen)
            && self.node(id).is_some_and(|n| {
                !matches!(n.widget, UiWidget::Scroll | UiWidget::List | UiWidget::TextInput) && self.takes_focus(n)
            })
        {
            return Some((Cue::Focus, self.own_sound(id)));
        }
        best
    }

    /// Whether a control that can't be used now is at `point`, on top.
    fn refused_at(&self, point: Vec2) -> bool {
        let top = self.visible.iter().rev().find(|&&id| {
            self.node(id).is_some_and(|n| {
                n.pointer_events
                    && n.rect.contains(point)
                    && n.clip.contains(point)
                    && self.top_screen().is_some_and(|top| self.is_inside(id, top))
            })
        });
        let (mut control, mut disabled) = (false, false);
        let mut at = top.copied();
        while let Some(n) = at.and_then(|id| self.node(id)) {
            // Asleep, it is still the control it is.
            let holds = matches!(n.widget, UiWidget::Scroll | UiWidget::List | UiWidget::WindowBar);
            if !control && !holds && self.takes_focus(n) {
                if self.own_sound(n.id) == Some(OwnSound::Silent) {
                    return false;
                }
                control = true;
            }
            disabled |= !n.enabled;
            at = n.parent;
        }
        control && disabled
    }
}
