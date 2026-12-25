//! Steering wheels, pedals, flight sticks and other joysticks: devices read
//! by axis, button and hat number rather than as a standard gamepad, and the
//! force feedback they can play.
//!
//! A backend reports them through
//! [`GamepadEvents::joystick_connected`](crate::input::GamepadEvents::joystick_connected)
//! and the other `joystick_*` events; the SDL backend (feature
//! `gamepad-sdl`) does for wheels, flight sticks, throttles and anything SDL
//! can't read as a gamepad. Each gets a [`Joystick`] slot, kept for the same
//! device when it comes back, like a gamepad's.

use glam::IVec2;
use serde::{Deserialize, Serialize};

use crate::actions::InputEvent;

use super::Input;
use super::since::{Button, Since};

/// How many joysticks can be connected at once.
pub const MAX_JOYSTICKS: usize = 8;
/// The default axis count when a backend supplies no layout.
pub const MAX_JOYSTICK_AXES: usize = 16;
/// The default button count when a backend supplies no layout.
pub const MAX_JOYSTICK_BUTTONS: usize = 64;
/// The default hat count when a backend supplies no layout.
pub const MAX_JOYSTICK_HATS: usize = 4;

/// SDL joystick events address each control with a byte.
pub(crate) const INDEXED_CONTROLS: usize = 256;

/// One connected joystick, by slot: [`Input::joysticks`].
///
/// ```
/// let j = ponko::input::Joystick::from_slot(0).unwrap();
/// assert_eq!(j.slot(), 0);
/// assert_eq!(ponko::input::Joystick::from_slot(ponko::input::MAX_JOYSTICKS), None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Joystick(pub(crate) u8);

impl TryFrom<u8> for Joystick {
    type Error = &'static str;

    fn try_from(slot: u8) -> Result<Self, Self::Error> {
        Self::from_slot(usize::from(slot)).ok_or("joystick slot out of range")
    }
}

impl From<Joystick> for u8 {
    fn from(joystick: Joystick) -> Self {
        joystick.0
    }
}

impl Joystick {
    /// Its slot, `0..MAX_JOYSTICKS`.
    #[must_use]
    pub fn slot(self) -> usize {
        usize::from(self.0)
    }

    /// The joystick in `slot`, or `None` past [`MAX_JOYSTICKS`].
    #[must_use]
    pub fn from_slot(slot: usize) -> Option<Joystick> {
        (slot < MAX_JOYSTICKS).then_some(Joystick(slot as u8))
    }
}

/// What kind of device a joystick is, where its backend can tell, so a
/// game can choose a layout: steering on axis 0 for a wheel, say.
///
/// ```
/// let info = ponko::input::JoystickInfo::new("Racing Wheel").kind(ponko::input::JoystickKind::Wheel);
/// assert_eq!(info.kind, ponko::input::JoystickKind::Wheel);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub enum JoystickKind {
    /// The backend can't tell.
    #[default]
    Unknown,
    /// A steering wheel, often with pedals and a shifter.
    Wheel,
    /// A flight stick.
    FlightStick,
    /// A throttle quadrant.
    Throttle,
    /// An arcade stick.
    ArcadeStick,
    /// An arcade button pad.
    ArcadePad,
    /// A dance mat.
    DancePad,
    /// A guitar controller.
    Guitar,
    /// A drum kit.
    DrumKit,
    /// A gamepad read as a joystick (one the backend has no gamepad layout for).
    Gamepad,
}

/// Which force-feedback effects a joystick can play, as its backend
/// reports them in [`JoystickInfo::force_feedback`]. Effects it can't play
/// are ignored.
///
/// It can gain fields in a minor release, so it is built from `default()`
/// (nothing supported) and the `with_*` methods:
///
/// ```
/// use ponko::input::{ForceFeedbackSupport, ForceWaveform};
/// let s = ForceFeedbackSupport::default().with_spring().with_waveform(ForceWaveform::Sine).with_gain();
/// assert!(s.spring && s.sine && s.gain && !s.square);
/// assert!(s.any());
/// assert!(!ForceFeedbackSupport::default().any());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct ForceFeedbackSupport {
    /// [`ForceFeedback::constant`].
    pub constant: bool,
    /// [`ForceFeedback::spring`].
    pub spring: bool,
    /// [`ForceFeedback::damper`].
    pub damper: bool,
    /// [`ForceFeedback::friction`].
    pub friction: bool,
    /// [`ForceFeedback::vibration`].
    pub vibration: bool,
    /// [`ForceFeedback::autocenter`].
    pub autocenter: bool,
    /// [`ForceFeedback::periodic`] with [`ForceWaveform::Sine`].
    pub sine: bool,
    /// [`ForceFeedback::periodic`] with [`ForceWaveform::Square`].
    pub square: bool,
    /// [`ForceFeedback::periodic`] with [`ForceWaveform::Triangle`].
    pub triangle: bool,
    /// [`ForceFeedback::periodic`] with [`ForceWaveform::SawtoothUp`].
    pub sawtooth_up: bool,
    /// [`ForceFeedback::periodic`] with [`ForceWaveform::SawtoothDown`].
    pub sawtooth_down: bool,
    /// [`ForceFeedback::ramp`].
    pub ramp: bool,
    /// [`ForceFeedback::gain`]: a device-wide gain setting.
    pub gain: bool,
}

impl ForceFeedbackSupport {
    /// Whether it can play any effect. A gain setting alone is not an effect.
    #[must_use]
    pub fn any(&self) -> bool {
        self.constant
            || self.spring
            || self.damper
            || self.friction
            || self.vibration
            || self.autocenter
            || self.sine
            || self.square
            || self.triangle
            || self.sawtooth_up
            || self.sawtooth_down
            || self.ramp
    }

    /// The same, with [`ForceFeedback::constant`] supported.
    #[must_use]
    pub const fn with_constant(mut self) -> Self {
        self.constant = true;
        self
    }

    /// The same, with [`ForceFeedback::spring`] supported.
    #[must_use]
    pub const fn with_spring(mut self) -> Self {
        self.spring = true;
        self
    }

    /// The same, with [`ForceFeedback::damper`] supported.
    #[must_use]
    pub const fn with_damper(mut self) -> Self {
        self.damper = true;
        self
    }

    /// The same, with [`ForceFeedback::friction`] supported.
    #[must_use]
    pub const fn with_friction(mut self) -> Self {
        self.friction = true;
        self
    }

    /// The same, with [`ForceFeedback::vibration`] supported.
    #[must_use]
    pub const fn with_vibration(mut self) -> Self {
        self.vibration = true;
        self
    }

    /// The same, with [`ForceFeedback::autocenter`] supported.
    #[must_use]
    pub const fn with_autocenter(mut self) -> Self {
        self.autocenter = true;
        self
    }

    /// The same, with a [`ForceFeedback::periodic`] force of `waveform` supported.
    #[must_use]
    pub const fn with_waveform(mut self, waveform: ForceWaveform) -> Self {
        match waveform {
            ForceWaveform::Sine => self.sine = true,
            ForceWaveform::Square => self.square = true,
            ForceWaveform::Triangle => self.triangle = true,
            ForceWaveform::SawtoothUp => self.sawtooth_up = true,
            ForceWaveform::SawtoothDown => self.sawtooth_down = true,
        }
        self
    }

    /// The same, with [`ForceFeedback::ramp`] supported.
    #[must_use]
    pub const fn with_ramp(mut self) -> Self {
        self.ramp = true;
        self
    }

    /// The same, with [`ForceFeedback::gain`] supported.
    #[must_use]
    pub const fn with_gain(mut self) -> Self {
        self.gain = true;
        self
    }

    /// Whether it can play a [`ForceFeedback::periodic`] force of `waveform`.
    #[must_use]
    pub fn supports_waveform(self, waveform: ForceWaveform) -> bool {
        match waveform {
            ForceWaveform::Sine => self.sine,
            ForceWaveform::Square => self.square,
            ForceWaveform::Triangle => self.triangle,
            ForceWaveform::SawtoothUp => self.sawtooth_up,
            ForceWaveform::SawtoothDown => self.sawtooth_down,
        }
    }
}

/// One connected joystick, as its backend described it when it connected:
/// [`Input::joystick_info`].
///
/// It can gain fields in a minor release (a backend builds it with
/// [`new`](Self::new) and the setters):
///
/// ```
/// use ponko::input::{JoystickInfo, JoystickKind};
/// let info = JoystickInfo::new("Racing Wheel").kind(JoystickKind::Wheel).ids(0x046d, 0xc24f).layout(4, 25, 1);
/// assert_eq!((info.axes, info.buttons, info.hats), (4, 25, 1));
/// assert_eq!(info.vendor_id, Some(0x046d));
/// ```
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct JoystickInfo {
    /// The name the system gives it. Can be empty.
    pub name: String,
    /// What kind of device it is.
    pub kind: JoystickKind,
    /// USB vendor id, where the backend reports one.
    pub vendor_id: Option<u16>,
    /// USB product id, where the backend reports one.
    pub product_id: Option<u16>,
    /// How many axes it has.
    pub axes: usize,
    /// How many buttons it has.
    pub buttons: usize,
    /// How many hats it has.
    pub hats: usize,
    /// The force-feedback effects it can play.
    pub force_feedback: ForceFeedbackSupport,
}

impl JoystickInfo {
    /// A joystick called `name`, of unknown kind, with no ids, inputs or effects.
    ///
    /// ```
    /// let info = ponko::input::JoystickInfo::new("Stick");
    /// assert_eq!(info.name, "Stick");
    /// ```
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// Sets its kind.
    ///
    /// ```
    /// use ponko::input::{JoystickInfo, JoystickKind};
    /// assert_eq!(JoystickInfo::new("T").kind(JoystickKind::Throttle).kind, JoystickKind::Throttle);
    /// ```
    #[must_use]
    pub fn kind(mut self, kind: JoystickKind) -> Self {
        self.kind = kind;
        self
    }

    /// Sets the USB vendor and product ids.
    ///
    /// ```
    /// let info = ponko::input::JoystickInfo::new("W").ids(1, 2);
    /// assert_eq!((info.vendor_id, info.product_id), (Some(1), Some(2)));
    /// ```
    #[must_use]
    pub fn ids(mut self, vendor_id: u16, product_id: u16) -> Self {
        self.vendor_id = Some(vendor_id);
        self.product_id = Some(product_id);
        self
    }

    /// Sets how many axes, buttons and hats it has.
    ///
    /// ```
    /// let info = ponko::input::JoystickInfo::new("W").layout(3, 12, 1);
    /// assert_eq!(info.buttons, 12);
    /// ```
    #[must_use]
    pub fn layout(mut self, axes: usize, buttons: usize, hats: usize) -> Self {
        self.axes = axes;
        self.buttons = buttons;
        self.hats = hats;
        self
    }

    /// Sets the force-feedback effects it can play.
    ///
    /// ```
    /// use ponko::input::{ForceFeedbackSupport, JoystickInfo};
    /// let info = JoystickInfo::new("W").force_feedback(ForceFeedbackSupport::default().with_constant());
    /// assert!(info.force_feedback.constant);
    /// ```
    #[must_use]
    pub fn force_feedback(mut self, support: ForceFeedbackSupport) -> Self {
        self.force_feedback = support;
        self
    }
}

/// A vibration through a joystick's force-feedback motor: a rough road, an
/// engine. It is a shake of one strength at one rate, part of
/// [`ForceFeedback`]; a gamepad's motors are [`Rumble`](crate::input::Rumble)
/// (what a game asks for) and [`MotorLevels`](crate::input::MotorLevels)
/// (what they run at), which have levels per motor and no rate.
///
/// It can gain fields in a minor release: make one with [`new`](Self::new).
///
/// ```
/// let v = ponko::input::Vibration::new(0.3, 40.0);
/// assert!(!v.is_off());
/// assert!(ponko::input::Vibration::default().is_off());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vibration {
    /// How strong, `0..=1`.
    pub strength: f32,
    /// How fast, in shakes per second.
    pub hz: f32,
}

impl Vibration {
    /// A vibration of `strength` (`0..=1`) at `hz` shakes a second.
    #[must_use]
    pub const fn new(strength: f32, hz: f32) -> Self {
        Self { strength, hz }
    }

    /// Whether it plays nothing.
    #[must_use]
    pub fn is_off(&self) -> bool {
        !(self.strength > 0.0 && self.hz > 0.0)
    }
}

/// The force-feedback effects a joystick plays, all at once, until changed:
/// set with [`Input::set_force_feedback`]. On a wheel, positive is right.
/// Strengths are `0..=1` (clamped), and an effect the device can't play
/// ([`JoystickInfo::force_feedback`]) is left out.
///
/// It can gain fields in a minor release, so build it from [`OFF`](Self::OFF)
/// and the setters, one per effect:
///
/// ```
/// use ponko::input::{ForceFeedback, ForceRamp, ForceWaveform, PeriodicForce};
/// // A car at speed: the wheel pulls back to the middle, feels heavy, and
/// // the road shakes it a little.
/// let ff = ForceFeedback::OFF.spring(0.6, 0.0).damper(0.2).vibration(0.1, 30.0);
/// assert!(!ff.is_off());
/// assert!(ForceFeedback::OFF.is_off());
/// // Over a kerb: a triangle wave and a short push, at half the device's gain.
/// let kerb = ff
///     .periodic(PeriodicForce::new(ForceWaveform::Triangle, 0.1, 12.0))
///     .ramp(ForceRamp::new(-0.1, 0.1, 0.75))
///     .gain(0.5);
/// assert_eq!(kerb.gain, Some(0.5));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ForceFeedback {
    /// A steady push, `-1..=1`: left (or forward) to right (or back). A car
    /// sliding, the wind.
    pub constant: f32,
    /// A spring pulling toward [`spring_center`](Self::spring_center): how
    /// strongly.
    pub spring: f32,
    /// Where the spring pulls to, `-1..=1` (0 is the middle).
    pub spring_center: f32,
    /// Resistance that grows with how fast it turns: weight.
    pub damper: f32,
    /// Resistance to any turning: grip.
    pub friction: f32,
    /// A sine vibration.
    pub vibration: Vibration,
    /// The device's own centring spring, which most wheels have built in:
    /// how strongly. Off while the game plays its own `spring`.
    pub autocenter: f32,
    /// A repeating force of any waveform. Where the device can play it, it
    /// replaces [`vibration`](Self::vibration).
    pub periodic: Option<PeriodicForce>,
    /// A one-shot ramp. Clear it for a frame before playing an identical
    /// ramp again.
    pub ramp: Option<ForceRamp>,
    /// The overall gain of every effect, `0..=1`. `None` uses the device's
    /// default gain.
    pub gain: Option<f32>,
}

impl ForceFeedback {
    /// Nothing plays, at the device's default gain.
    pub const OFF: ForceFeedback = ForceFeedback {
        constant: 0.0,
        spring: 0.0,
        spring_center: 0.0,
        damper: 0.0,
        friction: 0.0,
        vibration: Vibration { strength: 0.0, hz: 0.0 },
        autocenter: 0.0,
        periodic: None,
        ramp: None,
        gain: None,
    };

    /// Whether nothing plays and the gain is the device's default.
    #[must_use]
    pub fn is_off(&self) -> bool {
        self.clamped() == Self::OFF
    }

    /// With a steady push of `strength`, `-1..=1`.
    ///
    /// ```
    /// assert_eq!(ponko::input::ForceFeedback::OFF.constant(-0.5).constant, -0.5);
    /// ```
    #[must_use]
    pub const fn constant(mut self, strength: f32) -> Self {
        self.constant = strength;
        self
    }

    /// With a spring of `strength` (`0..=1`) pulling toward `center` (`-1..=1`).
    ///
    /// ```
    /// let ff = ponko::input::ForceFeedback::OFF.spring(0.6, 0.1);
    /// assert_eq!((ff.spring, ff.spring_center), (0.6, 0.1));
    /// ```
    #[must_use]
    pub const fn spring(mut self, strength: f32, center: f32) -> Self {
        self.spring = strength;
        self.spring_center = center;
        self
    }

    /// With a damper of `strength`, `0..=1`.
    #[must_use]
    pub const fn damper(mut self, strength: f32) -> Self {
        self.damper = strength;
        self
    }

    /// With friction of `strength`, `0..=1`.
    #[must_use]
    pub const fn friction(mut self, strength: f32) -> Self {
        self.friction = strength;
        self
    }

    /// With a vibration of `strength` (`0..=1`) at `hz` shakes a second.
    ///
    /// ```
    /// let ff = ponko::input::ForceFeedback::OFF.vibration(0.5, 20.0);
    /// assert_eq!(ff.vibration.hz, 20.0);
    /// ```
    #[must_use]
    pub const fn vibration(mut self, strength: f32, hz: f32) -> Self {
        self.vibration = Vibration { strength, hz };
        self
    }

    /// With the device's own centring spring at `strength`, `0..=1`.
    #[must_use]
    pub const fn autocenter(mut self, strength: f32) -> Self {
        self.autocenter = strength;
        self
    }

    /// With the repeating force `periodic`.
    #[must_use]
    pub const fn periodic(mut self, periodic: PeriodicForce) -> Self {
        self.periodic = Some(periodic);
        self
    }

    /// With the one-shot `ramp`.
    #[must_use]
    pub const fn ramp(mut self, ramp: ForceRamp) -> Self {
        self.ramp = Some(ramp);
        self
    }

    /// With the overall gain `gain` (`0..=1`) instead of the device's default.
    #[must_use]
    pub const fn gain(mut self, gain: f32) -> Self {
        self.gain = Some(gain);
        self
    }

    /// Every field in its range, NaN as 0, and an effect that plays nothing
    /// as none: a silent vibration, a spring centre without a spring, a
    /// periodic force of no strength or rate, a ramp of no length or force.
    ///
    /// ```
    /// let ff = ponko::input::ForceFeedback::OFF.constant(3.0).spring(-1.0, 0.5).clamped();
    /// assert_eq!((ff.constant, ff.spring, ff.spring_center), (1.0, 0.0, 0.0));
    /// ```
    #[must_use]
    pub fn clamped(&self) -> Self {
        let unit = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        let signed = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(-1.0, 1.0) };
        let vibration = Vibration {
            strength: unit(self.vibration.strength),
            hz: if self.vibration.hz.is_nan() {
                0.0
            } else {
                self.vibration.hz.max(0.0)
            },
        };
        let spring = unit(self.spring);
        Self {
            constant: signed(self.constant),
            spring,
            spring_center: if spring == 0.0 { 0.0 } else { signed(self.spring_center) },
            damper: unit(self.damper),
            friction: unit(self.friction),
            vibration: if vibration.is_off() {
                Vibration::default()
            } else {
                vibration
            },
            autocenter: unit(self.autocenter),
            periodic: self
                .periodic
                .filter(|p| p.strength > 0.0 && p.hz > 0.0 && p.hz.is_finite())
                .map(|p| PeriodicForce {
                    strength: p.strength.min(1.0),
                    ..p
                }),
            ramp: self
                .ramp
                .filter(|r| r.seconds > 0.0)
                .map(|r| ForceRamp {
                    start: signed(r.start),
                    end: signed(r.end),
                    seconds: r.seconds.min(MAX_RAMP_SECONDS),
                })
                .filter(|r| r.start != 0.0 || r.end != 0.0),
            gain: self.gain.map(unit),
        }
    }
}

/// The waveform of a repeating directional force.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ForceWaveform {
    /// Smooth sine wave.
    Sine,
    /// Alternates between the two extremes.
    Square,
    /// Rises and falls linearly.
    Triangle,
    /// Rises linearly and then drops.
    SawtoothUp,
    /// Falls linearly and then rises.
    SawtoothDown,
}

/// A repeating force along the steering axis, made with [`new`](Self::new)
/// (it can gain fields in a minor release).
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct PeriodicForce {
    /// The shape of the force over a cycle.
    pub waveform: ForceWaveform,
    /// Amplitude, from 0 to 1.
    pub strength: f32,
    /// Cycles per second.
    pub hz: f32,
}

impl PeriodicForce {
    /// A `waveform` of amplitude `strength` (0 to 1) repeating `hz` times a second.
    #[must_use]
    pub const fn new(waveform: ForceWaveform, strength: f32, hz: f32) -> Self {
        Self { waveform, strength, hz }
    }
}

/// A one-shot force that changes linearly along the steering axis, made with
/// [`new`](Self::new) (it can gain fields in a minor release).
///
/// ```
/// use ponko::input::ForceRamp;
/// let ramp = ForceRamp::new(-0.1, 0.1, 0.75);
/// assert_eq!(ramp.seconds, 0.75);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ForceRamp {
    /// Initial force, from -1 to 1.
    pub start: f32,
    /// Final force, from -1 to 1.
    pub end: f32,
    /// How long it takes, in seconds. Zero (or less, or NaN) disables the ramp.
    pub seconds: f32,
}

impl ForceRamp {
    /// A force going from `start` to `end` (each -1 to 1) over `seconds`.
    #[must_use]
    pub const fn new(start: f32, end: f32, seconds: f32) -> Self {
        Self { start, end, seconds }
    }
}

/// The longest ramp a device is asked to play: what fits a `u32` of
/// milliseconds, the unit drivers take.
const MAX_RAMP_SECONDS: f32 = (u32::MAX - 1) as f32 / 1000.0;

/// One joystick's buttons, axes and hats.
#[derive(Debug, Clone, Default)]
pub(crate) struct JoystickState {
    #[doc(hidden)]
    pub buttons: Vec<Button>,
    pub(crate) axes: Vec<f32>,
    pub(crate) hats: Vec<IVec2>,
}

impl JoystickState {
    fn resize(&mut self, info: &JoystickInfo) {
        let count = |count: usize, fallback| {
            if count == 0 {
                fallback
            } else {
                count.min(INDEXED_CONTROLS)
            }
        };
        self.axes.resize(count(info.axes, MAX_JOYSTICK_AXES), 0.0);
        self.buttons
            .resize(count(info.buttons, MAX_JOYSTICK_BUTTONS), Button::default());
        self.hats.resize(count(info.hats, MAX_JOYSTICK_HATS), IVec2::ZERO);
    }
}

/// Every joystick's state, what each is, and the force feedback the game asked for.
#[derive(Debug, Clone)]
pub(crate) struct Joysticks {
    pub(super) states: [JoystickState; MAX_JOYSTICKS],
    infos: [Option<JoystickInfo>; MAX_JOYSTICKS],
    /// Connected joysticks, sorted by slot.
    pub(super) connected: Vec<Joystick>,
    connected_edges: Since<[bool; MAX_JOYSTICKS]>,
    disconnected_edges: Since<[bool; MAX_JOYSTICKS]>,
    pub(crate) force_feedback: [ForceFeedback; MAX_JOYSTICKS],
}

impl Default for Joysticks {
    fn default() -> Self {
        Self {
            states: std::array::from_fn(|_| JoystickState::default()),
            infos: [const { None }; MAX_JOYSTICKS],
            connected: Vec::with_capacity(MAX_JOYSTICKS),
            connected_edges: Since::default(),
            disconnected_edges: Since::default(),
            force_feedback: [ForceFeedback::OFF; MAX_JOYSTICKS],
        }
    }
}

impl Joysticks {
    pub(crate) fn connected(&self) -> impl Iterator<Item = (&JoystickState, &JoystickInfo)> {
        self.connected.iter().filter_map(|joystick| {
            let slot = joystick.slot();
            Some((&self.states[slot], self.infos[slot].as_ref()?))
        })
    }

    #[doc(hidden)]
    pub fn end_frame(&mut self) {
        self.connected_edges.frame.fill(false);
        self.disconnected_edges.frame.fill(false);
        for button in self.states.iter_mut().flat_map(|s| &mut s.buttons) {
            button.end_frame();
        }
    }

    #[doc(hidden)]
    pub fn end_tick(&mut self) {
        self.connected_edges.tick.fill(false);
        self.disconnected_edges.tick.fill(false);
        for button in self.states.iter_mut().flat_map(|s| &mut s.buttons) {
            button.end_tick();
        }
    }

    /// The simulation is paused ([`Button::paused`]).
    pub(crate) fn paused(&mut self) {
        for button in self.states.iter_mut().flat_map(|s| &mut s.buttons) {
            button.paused();
        }
    }
}

/// A hat's position as SDL and most systems report it (bits: up 1, right
/// 2, down 4, left 8) as `x` left -1 to right 1 and `y` up -1 to down 1.
///
/// ```
/// use glam::IVec2;
/// assert_eq!(ponko::input::hat_from_bits(0b0011), IVec2::new(1, -1)); // up and right
/// assert_eq!(ponko::input::hat_from_bits(0), IVec2::ZERO);
/// ```
#[must_use]
pub fn hat_from_bits(bits: u8) -> IVec2 {
    let axis = |neg: u8, pos: u8| i32::from(bits & pos != 0) - i32::from(bits & neg != 0);
    IVec2::new(axis(8, 2), axis(1, 4))
}

fn joystick_edges(edges: &[bool; MAX_JOYSTICKS]) -> impl Iterator<Item = Joystick> + '_ {
    edges
        .iter()
        .enumerate()
        .filter(|(_, edge)| **edge)
        .map(|(slot, _)| Joystick(slot as u8))
}

impl Input {
    pub(crate) fn connect_joystick_at(&mut self, joystick: Joystick, info: JoystickInfo) {
        self.record_joystick_connected(joystick, &info);
        let j = &mut self.joysticks;
        j.states[joystick.slot()].resize(&info);
        j.infos[joystick.slot()] = Some(info);
        if let Err(at) = j.connected.binary_search(&joystick) {
            j.connected.insert(at, joystick);
            j.connected_edges.both(|e| e[joystick.slot()] = true);
        }
        self.refresh_actions();
    }

    /// Unplugged: its held buttons read as released this frame, its axes
    /// and hats rest, and its force feedback is forgotten.
    pub(crate) fn disconnect_joystick(&mut self, joystick: Joystick) {
        self.record(InputEvent::JoystickDisconnected(joystick));
        self.mutes(&InputEvent::JoystickDisconnected(joystick));
        let j = &mut self.joysticks;
        if let Ok(index) = j.connected.binary_search(&joystick) {
            j.connected.remove(index);
            j.disconnected_edges.both(|e| e[joystick.slot()] = true);
        }
        let state = &mut j.states[joystick.slot()];
        for button in &mut state.buttons {
            button.set(false);
        }
        state.axes.fill(0.0);
        state.hats.fill(IVec2::ZERO);
        j.force_feedback[joystick.slot()] = ForceFeedback::OFF;
        self.refresh_actions();
    }

    pub(crate) fn set_joystick_axis(&mut self, joystick: Joystick, axis: usize, value: f32) {
        let event = InputEvent::JoystickAxis(joystick, axis, value);
        if self.mutes(&event) {
            self.record(event);
            return;
        }
        if self.joysticks.connected.contains(&joystick)
            && let Some(a) = self.joysticks.states[joystick.slot()].axes.get_mut(axis)
        {
            let value = if value.is_nan() { 0.0 } else { value.clamp(-1.0, 1.0) };
            *a = value;
            self.record(InputEvent::JoystickAxis(joystick, axis, value));
            self.refresh_actions();
        }
    }

    pub(crate) fn set_joystick_button(&mut self, joystick: Joystick, button: usize, down: bool) {
        let event = InputEvent::JoystickButton(joystick, button, down);
        if self.mutes(&event) {
            self.record(event);
            return;
        }
        if self.joysticks.connected.contains(&joystick)
            && let Some(state) = self.joysticks.states[joystick.slot()].buttons.get_mut(button)
        {
            state.set(down);
            self.record(InputEvent::JoystickButton(joystick, button, down));
            self.refresh_actions();
        }
    }

    pub(crate) fn set_joystick_hat(&mut self, joystick: Joystick, hat: usize, value: IVec2) {
        let event = InputEvent::JoystickHat(joystick, hat, value);
        if self.mutes(&event) {
            self.record(event);
            return;
        }
        if self.joysticks.connected.contains(&joystick)
            && let Some(h) = self.joysticks.states[joystick.slot()].hats.get_mut(hat)
        {
            let value = value.clamp(IVec2::NEG_ONE, IVec2::ONE);
            *h = value;
            self.record(InputEvent::JoystickHat(joystick, hat, value));
            self.refresh_actions();
        }
    }

    pub(crate) fn joystick_state(&self, joystick: Joystick) -> Option<&JoystickState> {
        self.joysticks
            .connected
            .contains(&joystick)
            .then(|| &self.joysticks.states[joystick.slot()])
    }

    /// Connects a synthetic joystick in a specific slot, with the supplied identity.
    pub fn feed_joystick_connected(&mut self, joystick: Joystick, info: JoystickInfo) {
        self.connect_joystick_at(joystick, info);
    }

    /// The joysticks connected now, by slot: wheels, flight sticks and other
    /// devices exposing raw controls. A mapped gamepad can also have a
    /// raw joystick view.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::input::{FakeGamepads, JoystickInfo, JoystickKind};
    /// let fake = FakeGamepads::new();
    /// fake.connect_joystick(JoystickInfo::new("Wheel").kind(JoystickKind::Wheel).layout(3, 12, 1));
    /// Game::new("t", 1, 1).gamepad_backend(fake).run_headless_with(1, |ctx| {
    ///     let wheel = ctx.input.joysticks()[0];
    ///     assert_eq!(ctx.input.joystick_info(wheel).unwrap().kind, JoystickKind::Wheel);
    /// });
    /// ```
    #[must_use]
    pub fn joysticks(&self) -> &[Joystick] {
        &self.joysticks.connected
    }

    /// Joystick slots connected this frame, in slot order.
    pub fn joysticks_connected(&self) -> impl Iterator<Item = Joystick> + '_ {
        joystick_edges(self.joysticks.connected_edges.of(self.reader))
    }

    /// Joystick slots disconnected this frame, in slot order.
    pub fn joysticks_disconnected(&self) -> impl Iterator<Item = Joystick> + '_ {
        joystick_edges(self.joysticks.disconnected_edges.of(self.reader))
    }

    /// What `joystick` is, while it is connected.
    #[must_use]
    pub fn joystick_info(&self, joystick: Joystick) -> Option<&JoystickInfo> {
        self.joystick_state(joystick)?;
        self.joysticks.infos[joystick.slot()].as_ref()
    }

    /// Axis number `axis` of `joystick`, `-1..=1` as the device reports it
    /// (a pedal may rest at -1 and read 1 pressed). 0 for an axis it
    /// doesn't have, or when it isn't connected. No dead zone is taken out.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::input::{FakeGamepads, JoystickInfo};
    /// let fake = FakeGamepads::new();
    /// let device = fake.connect_joystick(JoystickInfo::new("Wheel").layout(3, 0, 0));
    /// fake.set_joystick_axis(device, 0, -0.25);
    /// Game::new("t", 1, 1).gamepad_backend(fake).run_headless_with(1, |ctx| {
    ///     let wheel = ctx.input.joysticks()[0];
    ///     assert_eq!(ctx.input.joystick_axis(wheel, 0), -0.25);
    ///     assert_eq!(ctx.input.joystick_axis(wheel, 99), 0.0);
    /// });
    /// ```
    #[must_use]
    pub fn joystick_axis(&self, joystick: Joystick, axis: usize) -> f32 {
        self.joystick_state(joystick)
            .and_then(|s| s.axes.get(axis).copied())
            .unwrap_or(0.0)
    }

    /// Whether button number `button` of `joystick` is held.
    #[must_use]
    pub fn joystick_down(&self, joystick: Joystick, button: usize) -> bool {
        self.joystick_state(joystick)
            .and_then(|s| s.buttons.get(button))
            .is_some_and(|b| b.down())
    }

    /// Whether button number `button` of `joystick` went down this frame.
    #[must_use]
    pub fn joystick_pressed(&self, joystick: Joystick, button: usize) -> bool {
        self.joystick_state(joystick)
            .and_then(|s| s.buttons.get(button))
            .is_some_and(|b| b.edge(self.reader).pressed)
    }

    /// Whether button number `button` of `joystick` came up this frame.
    #[must_use]
    pub fn joystick_released(&self, joystick: Joystick, button: usize) -> bool {
        self.joysticks.states[joystick.slot()]
            .buttons
            .get(button)
            .is_some_and(|b| b.edge(self.reader).released)
    }

    /// Hat number `hat` of `joystick`: `x` left -1 to right 1, `y` up -1 to
    /// down 1 (a diagonal sets both). Zero when centred, missing or not connected.
    #[must_use]
    pub fn joystick_hat(&self, joystick: Joystick, hat: usize) -> IVec2 {
        self.joystick_state(joystick)
            .and_then(|s| s.hats.get(hat).copied())
            .unwrap_or(IVec2::ZERO)
    }

    /// Plays `effects` on `joystick` until changed ([`ForceFeedback::OFF`]
    /// stops them and restores the device's default gain): the backend gets
    /// them, clamped, at the start of the next frame, only when they
    /// changed. Effects the joystick can't play
    /// ([`JoystickInfo::force_feedback`]) are ignored. Ignored for a
    /// joystick that isn't connected; forgotten when it disconnects.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::input::{FakeGamepads, ForceFeedback, ForceFeedbackSupport, JoystickInfo};
    /// let fake = FakeGamepads::new();
    /// let support = ForceFeedbackSupport::default().with_spring();
    /// let device = fake.connect_joystick(JoystickInfo::new("Wheel").force_feedback(support));
    /// let played = fake.clone();
    /// Game::new("t", 1, 1)
    ///     .gamepad_backend(fake)
    ///     .sim_system(|ctx: &mut Ctx| {
    ///         let wheel = ctx.input.joysticks()[0];
    ///         ctx.input.set_force_feedback(wheel, ForceFeedback::OFF.spring(0.5, 0.0));
    ///     })
    ///     .run_headless(2);
    /// assert_eq!(played.force_feedback(device).spring, 0.5);
    /// assert_eq!(played.force_feedback_changes(device), 1, "sent once, not every frame");
    /// ```
    pub fn set_force_feedback(&mut self, joystick: Joystick, effects: ForceFeedback) {
        if self.joystick_state(joystick).is_some() {
            self.joysticks.force_feedback[joystick.slot()] = effects.clamped();
        }
    }

    /// The force feedback the game asked `joystick` to play (clamped).
    #[must_use]
    pub fn force_feedback(&self, joystick: Joystick) -> ForceFeedback {
        self.joysticks.force_feedback[joystick.slot()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hats_read_every_direction_and_opposites_cancel() {
        assert_eq!(hat_from_bits(1), IVec2::new(0, -1));
        assert_eq!(hat_from_bits(2), IVec2::new(1, 0));
        assert_eq!(hat_from_bits(4), IVec2::new(0, 1));
        assert_eq!(hat_from_bits(8), IVec2::new(-1, 0));
        assert_eq!(hat_from_bits(4 | 8), IVec2::new(-1, 1));
        assert_eq!(hat_from_bits(1 | 4), IVec2::ZERO, "a broken hat reporting both");
    }

    #[test]
    fn force_feedback_is_clamped_and_a_silent_vibration_is_none() {
        let ff = ForceFeedback::OFF
            .constant(f32::NAN)
            .spring(0.5, -2.0)
            .damper(7.0)
            .vibration(1.0, 0.0)
            .gain(f32::NAN)
            .clamped();
        assert_eq!(ff.constant, 0.0);
        assert_eq!(ff.spring_center, -1.0);
        assert_eq!(ff.damper, 1.0);
        assert_eq!(ff.vibration, Vibration::default());
        assert_eq!(ff.gain, Some(0.0));
        assert!(ForceFeedback::OFF.vibration(0.0, 50.0).is_off());
        assert!(
            ForceFeedback::OFF.spring(0.0, 0.7).is_off(),
            "a centre without a spring plays nothing"
        );
        assert!(
            ForceFeedback::OFF
                .periodic(PeriodicForce::new(ForceWaveform::Sine, 1.0, f32::INFINITY))
                .is_off()
        );
        assert!(!ForceFeedback::OFF.gain(0.5).is_off(), "a gain is sent too");
    }

    #[test]
    fn a_ramp_needs_a_positive_duration_in_seconds_and_is_capped() {
        let ramp = |seconds| {
            ForceFeedback::OFF
                .ramp(ForceRamp::new(-2.0, 0.5, seconds))
                .clamped()
                .ramp
        };
        for off in [0.0, -1.0, f32::NAN] {
            assert_eq!(ramp(off), None, "{off}");
        }
        assert_eq!(ramp(0.75), Some(ForceRamp::new(-1.0, 0.5, 0.75)));
        assert_eq!(ramp(f32::INFINITY).unwrap().seconds, MAX_RAMP_SECONDS);
        assert_eq!(
            ForceFeedback::OFF.ramp(ForceRamp::new(0.0, 0.0, 1.0)).clamped().ramp,
            None,
            "a ramp of no force is no ramp"
        );
    }

    #[test]
    fn a_disconnected_joystick_reads_at_rest_and_forgets_its_effects() {
        let mut input = Input::new();
        let j = Joystick(2);
        input.connect_joystick_at(j, JoystickInfo::new("W").layout(2, 4, 1));
        input.set_joystick_axis(j, 1, 0.5);
        input.set_joystick_button(j, 3, true);
        input.set_joystick_hat(j, 0, IVec2::new(1, 0));
        input.set_force_feedback(j, ForceFeedback::OFF.damper(0.5));
        assert!(input.joystick_pressed(j, 3) && input.joystick_down(j, 3));
        input.end_frame();
        assert!(!input.joystick_pressed(j, 3) && input.joystick_down(j, 3));
        input.disconnect_joystick(j);
        assert!(input.joysticks().is_empty());
        assert_eq!(input.joystick_axis(j, 1), 0.0);
        assert!(!input.joystick_down(j, 3));
        assert_eq!(input.joystick_hat(j, 0), IVec2::ZERO);
        assert!(input.force_feedback(j).is_off());
        assert!(input.joystick_info(j).is_none());
        input.set_force_feedback(j, ForceFeedback::OFF.damper(0.5));
        assert!(input.force_feedback(j).is_off(), "ignored while unplugged");
    }

    #[test]
    fn large_reported_layouts_keep_high_input_indices() {
        let mut input = Input::new();
        let joystick = Joystick(0);
        input.connect_joystick_at(joystick, JoystickInfo::new("Large").layout(24, 90, 8));
        input.set_joystick_axis(joystick, 23, 0.25);
        input.set_joystick_button(joystick, 89, true);
        input.set_joystick_hat(joystick, 7, IVec2::Y);
        assert_eq!(input.joystick_axis(joystick, 23), 0.25);
        assert!(input.joystick_pressed(joystick, 89));
        assert_eq!(input.joystick_hat(joystick, 7), IVec2::Y);
    }

    #[test]
    fn inputs_past_the_limits_are_ignored() {
        let mut input = Input::new();
        let j = Joystick(0);
        input.connect_joystick_at(j, JoystickInfo::new("Big"));
        input.set_joystick_axis(j, MAX_JOYSTICK_AXES, 1.0);
        input.set_joystick_button(j, MAX_JOYSTICK_BUTTONS, true);
        input.set_joystick_hat(j, MAX_JOYSTICK_HATS, IVec2::ONE);
        assert_eq!(input.joystick_axis(j, MAX_JOYSTICK_AXES), 0.0);
        assert!(!input.joystick_down(j, MAX_JOYSTICK_BUTTONS));
        assert_eq!(input.joystick_hat(j, MAX_JOYSTICK_HATS), IVec2::ZERO);
        input.set_joystick_axis(j, 0, 5.0);
        assert_eq!(input.joystick_axis(j, 0), 1.0, "clamped");
    }
}
