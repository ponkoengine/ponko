//! Recording live input into an [`InputScenario`] that replays it.

use super::{InputScenario, Scenarios};
use crate::actions::InputEvent;
use crate::input::{Gamepad, GamepadInfo, ImeEvent, Input, Joystick, JoystickInfo, TouchPhase};
use glam::Vec2;

/// An input recording in progress: [`Input::start_recording`].
#[derive(Debug, Clone)]
pub(crate) struct Recording {
    /// The simulation tick that is the scenario's tick 0: the first tick
    /// that began after the recording started.
    start: Option<u64>,
    /// The tick running now, between its beginning and its end.
    in_tick: Option<u64>,
    /// How many ticks ended since `start`.
    ticks: u64,
    /// Events seen since the last tick boundary, in order; stamped with the
    /// next tick that begins or ends.
    pending: Vec<Recorded>,
    scenario: InputScenario,
}

/// The input of the last while, for a problem report.
#[derive(Debug, Clone)]
pub(crate) struct Recent {
    now: Recording,
    /// The stretch before `now`.
    before: Option<InputScenario>,
    typing: bool,
}

impl InputScenario {
    /// This one, and `next` after it.
    fn followed_by(mut self, next: &Self) -> Self {
        let start = self.ticks();
        for (tick, step, event) in &next.inputs {
            let tick = start + tick;
            let pad = next.pad_info.iter().find(|p| p.0 == *step);
            let joystick = next.joystick_info.iter().find(|j| j.0 == *step);
            self = match (event, pad, joystick) {
                (InputEvent::GamepadConnected(pad), Some((_, info)), _) => {
                    self.connect_gamepad(tick, *pad, info.clone())
                }
                (InputEvent::JoystickConnected(joystick), _, Some((_, info))) => {
                    self.connect_joystick(tick, *joystick, info.clone())
                }
                _ => self.at(tick, *event),
            };
        }
        for (tick, _, event) in &next.ime {
            self = self.ime(start + tick, event.clone());
        }
        self.duration(start + next.ticks())
    }
}

#[derive(Debug, Clone)]
enum Recorded {
    Input(InputEvent),
    Ime(ImeEvent),
    /// A pad connecting, with its description.
    Connected(Gamepad, GamepadInfo),
    JoystickConnected(Joystick, JoystickInfo),
}

/// The button, key or finger `event` turns on or off (as the event that
/// turns it off), and which of the two.
fn turned(event: &InputEvent) -> Option<(InputEvent, bool)> {
    Some(match *event {
        InputEvent::Key(key, down) => (InputEvent::Key(key, false), down),
        InputEvent::Mouse(button, down) => (InputEvent::Mouse(button, false), down),
        InputEvent::GamepadButton(pad, button, down) => (InputEvent::GamepadButton(pad, button, false), down),
        InputEvent::JoystickButton(joystick, button, down) => {
            (InputEvent::JoystickButton(joystick, button, false), down)
        }
        InputEvent::Touch { id, phase, .. } if phase != TouchPhase::Moved => {
            (InputEvent::touch_end(id, Vec2::ZERO), phase == TouchPhase::Started)
        }
        _ => return None,
    })
}

impl Recording {
    fn push(&mut self, event: InputEvent) {
        // The mouse's movement between two ticks is one sum.
        if let InputEvent::MouseMotion(by) = event
            && let Some(sum) = self.pending.iter_mut().find_map(|e| match e {
                Recorded::Input(InputEvent::MouseMotion(sum)) => Some(sum),
                _ => None,
            })
        {
            *sum += by;
            return;
        }
        // Pointer moves and stick readings between two ticks: only the last
        // one matters, so a busy mouse doesn't grow the scenario per event.
        let replaces = match (self.pending.last(), &event) {
            (Some(Recorded::Input(InputEvent::MouseMove(_))), InputEvent::MouseMove(_)) => true,
            (Some(Recorded::Input(InputEvent::GamepadAxis(p, a, _))), InputEvent::GamepadAxis(q, b, _)) => {
                p == q && a == b
            }
            (Some(Recorded::Input(InputEvent::JoystickAxis(p, a, _))), InputEvent::JoystickAxis(q, b, _))
            | (Some(Recorded::Input(InputEvent::JoystickHat(p, a, _))), InputEvent::JoystickHat(q, b, _)) => {
                p == q && a == b
            }
            (Some(Recorded::Input(InputEvent::GamepadMotion(p, _))), InputEvent::GamepadMotion(q, _)) => p == q,
            _ => false,
        };
        if replaces {
            self.pending.pop();
        }
        self.pending.push(Recorded::Input(event));
    }

    /// The simulation is paused: takes out what the next tick won't see
    /// ([`Input::end_frame`]), so the replay's doesn't either. That is a
    /// button, key or finger that went down and up again (or up and down
    /// again), the wheel and committed text.
    fn paused(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let mut kept: Vec<Recorded> = Vec::with_capacity(self.pending.len());
        for event in self.pending.drain(..) {
            match &event {
                Recorded::Input(InputEvent::MouseWheel(_) | InputEvent::MouseMotion(_))
                | Recorded::Ime(ImeEvent::Commit(_)) => continue,
                Recorded::Input(InputEvent::FocusLost) => kept.retain(|e| {
                    !matches!(
                        e,
                        Recorded::Input(InputEvent::Key(_, true) | InputEvent::Mouse(_, true))
                    )
                }),
                Recorded::Input(input) => {
                    if let Some((control, down)) = turned(input)
                        && let Some((at, was)) = kept.iter().enumerate().rev().find_map(|(i, e)| match e {
                            Recorded::Input(e) => turned(e).filter(|t| t.0 == control).map(|t| (i, t.1)),
                            _ => None,
                        })
                    {
                        if was != down {
                            kept.remove(at);
                            // A finger's moves in between go with it.
                            if let InputEvent::Touch { id, .. } = *input {
                                let mut i = 0;
                                kept.retain(|e| {
                                    i += 1;
                                    i <= at
                                        || !matches!(e, Recorded::Input(InputEvent::Touch { id: other, .. }) if *other == id)
                                });
                            }
                        }
                        continue;
                    }
                }
                _ => {}
            }
            kept.push(event);
        }
        self.pending = kept;
    }

    /// The scenario, as long as the ticks it recorded.
    fn finish(mut self) -> InputScenario {
        // Inside a tick, what was fed so far belongs to it; between ticks,
        // nothing has seen what is pending yet.
        let mut ticks = self.ticks;
        if let Some(tick) = self.in_tick {
            self.flush(tick);
            ticks += 1;
        }
        self.scenario.duration(ticks)
    }

    /// The simulation clock jumped `by` ticks (wrapping).
    pub(super) fn clock_moved(&mut self, by: u64) {
        if let Some(start) = &mut self.start {
            *start = start.wrapping_add(by);
        }
    }

    /// Stamps what is pending with simulation tick `sim_tick` (once tick 0
    /// began; before that, it waits for it).
    fn flush(&mut self, sim_tick: u64) {
        let Some(start) = self.start else {
            return;
        };
        if self.pending.is_empty() {
            return;
        }
        let tick = super::ticks_since(start, sim_tick).unwrap_or(0);
        let mut scenario = std::mem::take(&mut self.scenario);
        for event in self.pending.drain(..) {
            scenario = match event {
                Recorded::Input(event) => scenario.at(tick, event),
                Recorded::Ime(event) => scenario.ime(tick, event),
                Recorded::Connected(pad, info) => scenario.connect_gamepad(tick, pad, info),
                Recorded::JoystickConnected(joystick, info) => scenario.connect_joystick(tick, joystick, info),
            };
        }
        self.scenario = scenario;
    }
}

impl Input {
    /// Starts recording the input into an [`InputScenario`] that
    /// [`stop_recording`](Self::stop_recording) returns: keys, mouse
    /// buttons, the pointer, the wheel, gamepad buttons and axes, gamepads
    /// connecting (with their [`GamepadInfo`], so a replay shows the same
    /// prompts) and disconnecting, gamepad motion (gyro and accelerometer),
    /// joystick connections, axes, buttons and hats, focus loss and IME events, from the window, a backend or fed by
    /// code, each at the simulation tick that first sees it. Replaying it
    /// ([`Game::run_headless_scenario`](crate::game::Game::run_headless_scenario),
    /// [`Ctx::start_scenario`](crate::ctx::Ctx::start_scenario)) feeds the
    /// same events before the same ticks, so a deterministic game replays
    /// the same play; compare worlds with
    /// [`world_hash`](crate::reflect::world_hash).
    ///
    /// The recording's tick 0 is the next simulation tick that begins (from
    /// a system: the tick after this one). What is there when it starts
    /// (the pads connected, keys, buttons, the pointer, stick positions,
    /// each pad's last motion reading) is recorded at tick 0.
    /// Starting again restarts it.
    ///
    /// Not recorded: text typed without an IME (`typed_text` comes from key
    /// events on the window, which records the keys), raw mouse motion for
    /// mouse-look, and rumble (an output). Motion readings and stick
    /// positions between two ticks keep only the last. What is pressed and let
    /// go again while the simulation is paused is not recorded: no tick
    /// sees it.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::actions::InputEvent;
    /// use ponko::scenario::InputScenario;
    /// struct Recorded(Option<InputScenario>);
    ///
    /// let world = Game::new("t", 1, 1)
    ///     .sim_system(|ctx: &mut Ctx| match ctx.time.sim_tick() {
    ///         2 => ctx.input.feed(InputEvent::Key(Key::Space, true)), // as if live
    ///         4 => {
    ///             let scenario = ctx.input.stop_recording();
    ///             ctx.world.insert_resource(Recorded(scenario));
    ///         }
    ///         _ => {}
    ///     })
    ///     .run_headless_with(5, |ctx| ctx.input.start_recording());
    /// let scenario = world.resource::<Recorded>().0.clone().unwrap();
    /// assert_eq!((scenario.ticks(), scenario.step_count()), (5, 1));
    /// ```
    pub fn start_recording(&mut self) {
        let recording = self.new_recording();
        self.scenarios.recording = Some(Box::new(recording));
    }

    /// A recording that begins with what is held and connected now.
    fn new_recording(&self) -> Recording {
        let mut recording = Recording {
            start: None,
            in_tick: None,
            ticks: 0,
            pending: Vec::new(),
            scenario: InputScenario::new(),
        };
        // Pads first, so their held buttons replay onto a connected pad.
        for &pad in self.gamepads() {
            let info = self.controllers.info[pad.slot()].clone().unwrap_or_default();
            recording.pending.push(Recorded::Connected(pad, info));
        }
        for event in self.held_as_events() {
            recording.push(event);
        }
        for &pad in self.gamepads() {
            if let Some(motion) = self.controllers.motion[pad.slot()] {
                recording.push(InputEvent::GamepadMotion(pad, motion));
            }
            if let Some([first, second]) = self.gamepad_touchpad(pad) {
                for (finger, contact) in [(0, first), (1, second)] {
                    if contact != Default::default() {
                        recording.push(InputEvent::GamepadTouchpad(pad, finger, contact));
                    }
                }
            }
        }
        for &joystick in self.joysticks() {
            if let (Some(info), Some(state)) = (self.joystick_info(joystick), self.joystick_state(joystick)) {
                recording
                    .pending
                    .push(Recorded::JoystickConnected(joystick, info.clone()));
                for (axis, &value) in state.axes.iter().enumerate() {
                    if value != 0.0 {
                        recording.push(InputEvent::JoystickAxis(joystick, axis, value));
                    }
                }
                for (button, state) in state.buttons.iter().enumerate() {
                    if state.down() {
                        recording.push(InputEvent::JoystickButton(joystick, button, true));
                    }
                }
                for (hat, &direction) in state.hats.iter().enumerate() {
                    if direction != glam::IVec2::ZERO {
                        recording.push(InputEvent::JoystickHat(joystick, hat, direction));
                    }
                }
            }
        }
        recording
    }

    /// Stops the recording [`start_recording`](Self::start_recording) began
    /// and returns it as a scenario lasting the ticks it recorded (`None`
    /// when none was running). Name it with [`InputScenario::named`], save
    /// it with [`InputScenario::to_json`]. From a system, the tick running
    /// now is the last one, with what was fed so far.
    pub fn stop_recording(&mut self) -> Option<InputScenario> {
        Some(self.scenarios.recording.take()?.finish())
    }

    /// Keeps the input of the last `ticks` ticks at least, twice that at
    /// most, for [`recent_input`](Self::recent_input): called every frame.
    /// While `typing`, the keys and the text are left out.
    pub(crate) fn keep_recent(&mut self, ticks: u64, typing: bool) {
        if let Some(recent) = self.scenarios.recent.as_deref_mut() {
            recent.typing = typing;
            if recent.now.ticks < ticks {
                return;
            }
        }
        let mut now = self.new_recording();
        if typing {
            now.pending
                .retain(|e| !matches!(e, Recorded::Input(InputEvent::Key(..)) | Recorded::Ime(_)));
        }
        let before = self.scenarios.recent.take().map(|recent| recent.now.finish());
        self.scenarios.recent = Some(Box::new(Recent { now, before, typing }));
    }

    /// What [`keep_recent`](Self::keep_recent) kept, as one scenario.
    pub(crate) fn recent_input(&self) -> Option<InputScenario> {
        let recent = self.scenarios.recent.as_deref()?;
        let now = recent.now.clone().finish();
        Some(match recent.before.clone() {
            Some(before) => before.followed_by(&now),
            None => now,
        })
    }

    /// Every recording in progress.
    pub(super) fn recordings(&mut self) -> impl Iterator<Item = &mut Recording> {
        let Scenarios { recording, recent, .. } = &mut self.scenarios;
        let recent = recent.as_deref_mut().map(|r| &mut r.now);
        recording.as_deref_mut().into_iter().chain(recent)
    }

    /// Whether what is typed now stays out of the kept input.
    fn typing(&self) -> bool {
        self.scenarios.recent.as_ref().is_some_and(|r| r.typing)
    }

    /// Whether [`start_recording`](Self::start_recording) is recording the
    /// input.
    /// ```
    /// use ponko::prelude::*;
    /// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
    ///     assert!(!ctx.input.is_recording());
    ///     ctx.input.start_recording();
    ///     assert!(ctx.input.is_recording());
    /// });
    /// ```
    #[must_use]
    pub fn is_recording(&self) -> bool {
        self.scenarios.recording.is_some()
    }

    /// Notes a raw input event for a recording in progress (cheap when off).
    #[inline]
    pub(crate) fn record(&mut self, event: InputEvent) {
        if let Some(recording) = self.scenarios.recording.as_deref_mut() {
            recording.push(event);
        }
        let typed = matches!(event, InputEvent::Key(_, true)) && self.typing();
        if let Some(recent) = self.scenarios.recent.as_deref_mut()
            && !typed
        {
            recent.now.push(event);
        }
    }

    /// Notes a pad connecting, described by `info`, for a recording in progress.
    #[inline]
    pub(crate) fn record_connected(&mut self, pad: Gamepad, info: &GamepadInfo) {
        for recording in self.recordings() {
            recording.pending.push(Recorded::Connected(pad, info.clone()));
        }
    }

    pub(crate) fn record_joystick_connected(&mut self, joystick: Joystick, info: &JoystickInfo) {
        for recording in self.recordings() {
            recording
                .pending
                .push(Recorded::JoystickConnected(joystick, info.clone()));
        }
    }

    /// Notes an IME event for a recording in progress.
    #[inline]
    pub(crate) fn record_ime(&mut self, event: &ImeEvent) {
        if let Some(recording) = self.scenarios.recording.as_deref_mut() {
            recording.pending.push(Recorded::Ime(event.clone()));
        }
        let typing = self.typing();
        if let Some(recent) = self.scenarios.recent.as_deref_mut()
            && !typing
        {
            recent.now.pending.push(Recorded::Ime(event.clone()));
        }
    }

    /// A frame of a paused simulation ended.
    pub(crate) fn recording_paused(&mut self) {
        for recording in self.recordings() {
            recording.paused();
        }
    }

    /// Before tick `sim_tick`'s systems: what arrived since the last tick is
    /// first seen by this one.
    pub(crate) fn recording_tick_begins(&mut self, sim_tick: u64) {
        for recording in self.recordings() {
            recording.start.get_or_insert(sim_tick);
            recording.in_tick = Some(sim_tick);
            recording.flush(sim_tick);
        }
    }

    /// After tick `sim_tick`: what was fed during it (by a scenario or by
    /// systems) is this tick's.
    pub(crate) fn recording_tick_ends(&mut self, sim_tick: u64) {
        for recording in self.recordings() {
            recording.flush(sim_tick);
            if recording.in_tick.take().is_some() {
                recording.ticks += 1;
            }
        }
    }
}
