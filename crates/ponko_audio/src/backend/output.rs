//! The output device: listing the devices, opening the chosen one, and
//! opening one again when it goes away, without restarting the game.
//!
//! Kira's stream already moves to the system's default device when its
//! device disconnects (and, on Windows and Linux, when the default
//! changes; on macOS the system reroutes the default device's stream
//! itself). The engine reports that ([`AudioDeviceEvent`]), opens the whole
//! output again when the device is gone (every voice carries on from where
//! it was, as when it comes back from being virtual), and goes back to the
//! device the player chose when it comes back.
//!
//! [`Outputs`] is what the engine asks the system: the real one through
//! cpal, an in-memory one for `Audio::open_offline`,
//! and in tests a fake whose devices come and go.

use super::Audio;
use crate::dsp::buffer::Output;
use crate::tracks::{BusTracks, Manager};
use crate::{AudioDevice, AudioDeviceEvent};

/// How often the engine looks for a lost device to come back, in seconds.
const RETRY_SECONDS: f32 = 2.0;
/// Looking costs a little each time: with no device to open for long, it
/// waits twice as long after each try, up to this.
const MAX_RETRY_SECONDS: f32 = 16.0;

/// What happened to the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// The browser reports nothing of its device.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub enum DeviceIssue {
    /// The device went away: the output has to be opened again.
    Lost,
    /// The system moved the stream to its new default device.
    Rerouted,
}

/// An opened output: the mixer, the device it plays on, and for an
/// in-memory output the side the test reads.
pub struct Opened {
    pub manager: Manager,
    pub device: Option<AudioDevice>,
    pub buffer: Option<Output>,
}

/// What the engine asks the system about output devices.
pub trait Outputs {
    /// The devices sound can go to now.
    fn list(&mut self) -> Vec<AudioDevice>;
    /// Opens the device whose id or name is `device` (the default for
    /// `None`); `None` if it isn't there or won't open.
    fn open(&mut self, device: Option<&str>) -> Option<Opened>;
    /// The next thing that happened to `manager`'s stream.
    fn issue(&mut self, manager: &mut Manager) -> Option<DeviceIssue>;
}

/// Whether `device` is the one `wanted` names (by id or name).
fn names(device: &AudioDevice, wanted: &str) -> bool {
    device.id == wanted || device.name == wanted
}

/// The system's devices, or the browser's one output.
pub(crate) struct SystemOutputs;

/// `PONKO_MUTE=1` (any value but empty or `0`): the device output plays
/// silence, for automated runs on a machine or phone someone is using.
/// Everything else runs as usual: the stream, the mixer, the meters, the
/// music clock; offline mixing (`render_offline`) is not muted.
#[cfg(not(target_arch = "wasm32"))]
fn muted_by_environment() -> bool {
    let muted = mute_asked(std::env::var_os("PONKO_MUTE").as_deref());
    static SAID: std::sync::Once = std::sync::Once::new();
    if muted {
        SAID.call_once(|| ponko_base::say!(Info, "PONKO_MUTE is set: the audio output plays silence"));
    }
    muted
}

/// The output's main track: silent when muted.
#[cfg(any(test, not(target_arch = "wasm32")))]
fn main_track(muted: bool) -> kira::track::MainTrackBuilder {
    let track = kira::track::MainTrackBuilder::new();
    if muted {
        track.volume(kira::Decibels::SILENCE)
    } else {
        track
    }
}

/// Whether a `PONKO_MUTE` value asks for silence.
#[cfg(not(target_arch = "wasm32"))]
fn mute_asked(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| !v.is_empty() && v != "0")
}

#[cfg(not(target_arch = "wasm32"))]
impl Outputs for SystemOutputs {
    fn list(&mut self) -> Vec<AudioDevice> {
        use kira::backend::cpal::cpal::traits::{DeviceTrait, HostTrait};
        let host = kira::backend::cpal::cpal::default_host();
        let default = host
            .default_output_device()
            .and_then(|d| d.id().ok())
            .map(|id| id.to_string());
        let Ok(devices) = host.output_devices() else {
            return Vec::new();
        };
        devices
            .filter_map(|d| {
                let id = d.id().ok()?.to_string();
                Some(AudioDevice {
                    default: default.as_deref() == Some(id.as_str()),
                    name: d.to_string(),
                    id,
                })
            })
            .collect()
    }
    fn open(&mut self, device: Option<&str>) -> Option<Opened> {
        use kira::backend::cpal::cpal::traits::{DeviceTrait, HostTrait};
        use kira::backend::cpal::{CpalBackendSettings, cpal};
        let host = cpal::default_host();
        let chosen = match device {
            Some(wanted) => Some(
                host.output_devices()
                    .ok()?
                    .find(|d| d.id().is_ok_and(|id| id.to_string() == wanted) || d.to_string() == wanted)?,
            ),
            None => None,
        };
        let described = chosen.clone().or_else(|| host.default_output_device()).and_then(|d| {
            Some(AudioDevice {
                id: d.id().ok()?.to_string(),
                name: d.to_string(),
                default: device.is_none(),
            })
        });
        let settings = kira::AudioManagerSettings {
            backend_settings: CpalBackendSettings {
                device: chosen,
                config: None,
            },
            main_track_builder: main_track(muted_by_environment()),
            ..Default::default()
        };
        let manager = kira::AudioManager::new(settings).ok()?;
        Some(Opened {
            manager: Manager::Device(manager),
            device: described,
            buffer: None,
        })
    }
    fn issue(&mut self, manager: &mut Manager) -> Option<DeviceIssue> {
        let Manager::Device(m) = manager else {
            return None;
        };
        while let Some(error) = m.backend_mut().pop_error() {
            use kira::backend::cpal::cpal::ErrorKind;
            match error.kind() {
                ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated => return Some(DeviceIssue::Lost),
                ErrorKind::DeviceChanged => return Some(DeviceIssue::Rerouted),
                _ => {}
            }
        }
        None
    }
}

/// The web: one output, with device routing managed by the browser.
#[cfg(target_arch = "wasm32")]
impl Outputs for SystemOutputs {
    fn list(&mut self) -> Vec<AudioDevice> {
        vec![browser()]
    }
    fn open(&mut self, _device: Option<&str>) -> Option<Opened> {
        use crate::web_output::{BrowserOutput, BrowserStatus, warn_unavailable};
        let status = BrowserStatus::default();
        let settings = kira::AudioManagerSettings {
            backend_settings: status.clone(),
            ..Default::default()
        };
        let manager = match kira::AudioManager::<BrowserOutput>::new(settings) {
            Ok(manager) => manager,
            Err(error) => {
                warn_unavailable(&error);
                return None;
            }
        };
        Some(Opened {
            manager: Manager::Browser(manager, status),
            device: Some(browser()),
            buffer: None,
        })
    }
    fn issue(&mut self, _manager: &mut Manager) -> Option<DeviceIssue> {
        None
    }
}
#[cfg(target_arch = "wasm32")]
fn browser() -> AudioDevice {
    AudioDevice {
        id: "default".into(),
        name: "Browser".into(),
        default: true,
    }
}

/// An in-memory output that nothing hears: the mix is rendered on demand.
pub(crate) struct OfflineOutputs {
    pub sample_rate: u32,
}
impl Outputs for OfflineOutputs {
    fn list(&mut self) -> Vec<AudioDevice> {
        vec![offline()]
    }
    fn open(&mut self, _device: Option<&str>) -> Option<Opened> {
        let (manager, buffer) = Manager::buffer(self.sample_rate)?;
        Some(Opened {
            manager,
            device: Some(offline()),
            buffer: Some(buffer),
        })
    }
    fn issue(&mut self, _manager: &mut Manager) -> Option<DeviceIssue> {
        None
    }
}
fn offline() -> AudioDevice {
    AudioDevice {
        id: "offline".into(),
        name: "Offline".into(),
        default: true,
    }
}

/// Which device was asked for, which one plays, and what happened.
pub(crate) struct OutputState {
    outputs: Box<dyn Outputs>,
    /// The device asked for by id or name; `None`: the system's default.
    pub chosen: Option<String>,
    /// The device playing now.
    pub current: Option<AudioDevice>,
    /// The chosen device is gone: the default plays while the engine
    /// looks for it.
    missing: bool,
    /// Seconds between two looks for the missing device: more each time it
    /// is there but won't open.
    look: f32,
    /// There is no device: the engine keeps trying to open one, this many
    /// seconds after the last try.
    retry: Option<f32>,
    since: f32,
    /// What happened this frame.
    pub events: Vec<AudioDeviceEvent>,
    /// The offline output's side to render from.
    pub offline: Option<Output>,
    /// Closed by `Audio::hold_output`: the app is away or a call has the
    /// audio. With whether it was open then.
    held: Option<bool>,
}
impl Default for OutputState {
    fn default() -> Self {
        Self::with(Box::new(SystemOutputs))
    }
}
impl OutputState {
    pub fn with(outputs: Box<dyn Outputs>) -> Self {
        Self {
            outputs,
            chosen: None,
            current: None,
            missing: false,
            look: RETRY_SECONDS,
            retry: None,
            since: 0.0,
            events: Vec::new(),
            offline: None,
            held: None,
        }
    }
    /// Opens the chosen device, or the default if it isn't there.
    pub fn open_chosen(&mut self) -> Option<Manager> {
        let mut opened = None;
        if let Some(chosen) = self.chosen.clone() {
            opened = self.outputs.open(Some(&chosen));
            self.missing = opened.is_none();
            self.look = RETRY_SECONDS;
        }
        let opened = opened.or_else(|| self.outputs.open(None));
        let Some(opened) = opened else {
            self.current = None;
            return None;
        };
        Some(self.take(opened))
    }
    /// `opened` is the output from now on.
    fn take(&mut self, opened: Opened) -> Manager {
        self.current = opened.device;
        self.offline = opened.buffer;
        opened.manager
    }
    /// Opens the missing chosen device if it is back, next to the default
    /// that plays, which goes on if it won't open.
    fn open_missing(&mut self) -> Option<Opened> {
        let chosen = self.chosen.clone()?;
        if !self.list().iter().any(|d| names(d, &chosen)) {
            self.look = RETRY_SECONDS;
            return None;
        }
        let opened = self.outputs.open(Some(&chosen));
        if opened.is_some() {
            self.missing = false;
        } else {
            self.look = (self.look * 2.0).min(MAX_RETRY_SECONDS);
        }
        opened
    }
    pub fn list(&mut self) -> Vec<AudioDevice> {
        self.outputs.list()
    }
    /// No device opened: look for one again in a while. Not in a browser,
    /// whose output isn't a device that comes and goes.
    pub fn keep_trying(&mut self) {
        if cfg!(not(target_arch = "wasm32")) {
            self.since = 0.0;
            self.retry = Some(
                self.retry
                    .map_or(RETRY_SECONDS, |last| (last * 2.0).min(MAX_RETRY_SECONDS)),
            );
        }
    }
}

impl Audio {
    /// Opens the output again, on the chosen device or the default: every
    /// voice goes virtual first, so it carries on from where it was.
    /// Whether a device opened.
    pub(crate) fn reopen(&mut self) -> bool {
        self.close_output();
        self.open_output()
    }

    /// Closes the output: every voice goes virtual first, so it carries on
    /// from where it was.
    fn close_output(&mut self) {
        let ids: Vec<u64> = self.playing.keys().copied().collect();
        for id in ids {
            let stopping = self.playing.get(&id).is_some_and(|v| v.stopping);
            if stopping {
                self.end(id, true);
            } else {
                self.virtualize(id);
                if let Some(v) = self.playing.get_mut(&id) {
                    v.forget_clock();
                }
            }
        }
        // The old output goes first: a device can't always be open twice.
        self.tracks = BusTracks::default();
        self.reverb = None;
        self.drop_music_clock();
        self.manager = None;
    }

    /// Opens the output on the chosen device or the default, every voice
    /// and the music going on from where they are. Whether a device opened;
    /// if not, the engine keeps trying.
    pub(crate) fn open_output(&mut self) -> bool {
        let opened = self.output.open_chosen();
        self.play_on_output(opened)
    }

    /// Every voice and the music go on from where they are on `opened`.
    /// Whether there is one; if not, the engine keeps trying.
    fn play_on_output(&mut self, opened: Option<Manager>) -> bool {
        let music_at = self.music_position();
        let ok = opened.is_some();
        self.manager = Some(opened);
        self.tracks.push(&self.buses);
        if ok && let Some(at) = music_at {
            self.restart_music_clock(at);
        }
        if ok {
            self.output.retry = None;
            // Heard again at once, not a frame later.
            self.rank();
        } else {
            self.output.keep_trying();
        }
        ok
    }

    /// Closes the output (`true`) while the app is in the background or a
    /// phone call has the audio, so no stream runs and nothing is heard;
    /// sounds played meanwhile are virtual. `false` opens it again (if it
    /// was open, or something should be heard), every voice and the music
    /// going on from where they are by then: where they were, if the game
    /// stood still too.
    pub fn hold_output(&mut self, held: bool) {
        if held == self.output.held.is_some() {
            return;
        }
        if held {
            let open = matches!(self.manager, Some(Some(_)));
            if open {
                self.close_output();
            }
            // Nothing opens it while held.
            self.manager = Some(None);
            self.output.held = Some(open);
        } else if let Some(open) = self.output.held.take() {
            self.manager = None;
            if open || (!self.playing.is_empty() && !self.headless) {
                self.open_output();
            }
        }
    }

    /// Whether [`hold_output`](Self::hold_output) closed the output.
    #[cfg(any(test, feature = "test-support"))]
    pub fn output_held(&self) -> bool {
        self.output.held.is_some()
    }

    /// The frame's look at the output: what happened to the stream, and
    /// whether a lost device came back.
    pub(crate) fn poll_output(&mut self, dt: f32) {
        // Last frame's news is old now.
        self.output.events.clear();
        if self.output.held.is_some() {
            return;
        }
        self.output.since += dt.max(0.0);
        let mut lost = false;
        let mut rerouted = false;
        if let Some(Some(manager)) = &mut self.manager {
            while let Some(issue) = self.output.outputs.issue(manager) {
                match issue {
                    DeviceIssue::Lost => lost = true,
                    DeviceIssue::Rerouted => rerouted = true,
                }
            }
        }
        if lost {
            let gone = self.output.current.as_ref().map(|d| d.name.clone()).unwrap_or_default();
            self.output.events.push(AudioDeviceEvent::Lost(gone));
            self.output.since = 0.0;
            if self.reopen() {
                self.switched();
            }
            return;
        }
        if rerouted {
            // The system's default moved: say where sound plays now.
            let now = self.output.list().into_iter().find(|d| d.default);
            if let Some(now) = now {
                self.output.current = Some(now);
                self.switched();
            }
        }
        if let Some(wait) = self.output.retry {
            // Nothing plays: any device will do.
            if self.output.since >= wait {
                self.output.since = 0.0;
                if self.reopen() {
                    self.switched();
                }
            }
        } else if self.output.missing && self.output.since >= self.output.look {
            // The default plays: only the chosen one is better.
            self.output.since = 0.0;
            if let Some(opened) = self.output.open_missing() {
                self.close_output();
                let manager = self.output.take(opened);
                self.play_on_output(Some(manager));
                self.switched();
            }
        }
    }

    fn switched(&mut self) {
        let name = self.output.current.as_ref().map(|d| d.name.clone()).unwrap_or_default();
        self.output.events.push(AudioDeviceEvent::Switched(name));
    }

    pub fn output_devices(&mut self) -> Vec<AudioDevice> {
        self.output.list()
    }

    /// Plays on `device` (an id or name from `output_devices`; `None`: the
    /// system's default) from now on, opening the output again if it is open.
    pub fn set_output_device(&mut self, device: Option<&str>) -> Result<(), String> {
        if let Some(wanted) = device
            && !self.output.list().iter().any(|d| names(d, wanted))
        {
            return Err(format!("no audio output device \"{wanted}\""));
        }
        self.output.chosen = device.map(str::to_owned);
        self.output.missing = false;
        self.output.retry = None;
        // While held it opens on the new one afterwards.
        if self.manager.is_some() && self.output.held.is_none() && self.reopen() {
            self.switched();
        }
        Ok(())
    }

    /// Mixes into memory from now on instead of a device.
    pub fn open_offline(&mut self, sample_rate: u32) {
        self.output = OutputState::with(Box::new(OfflineOutputs {
            sample_rate: sample_rate.max(1),
        }));
        // Nothing is heard, so no browser has to allow it, and a headless
        // run mixes too.
        self.headless = false;
        self.gate.open();
        self.reopen();
    }

    pub fn output_device(&self) -> Option<&AudioDevice> {
        self.output.current.as_ref()
    }
    pub fn device_events(&self) -> &[AudioDeviceEvent] {
        &self.output.events
    }

    /// The next `seconds` of the offline mix.
    pub fn render_offline(&mut self, seconds: f32, _sample_rate: u32) -> Vec<[f32; 2]> {
        self.output
            .offline
            .as_ref()
            .map_or_else(Vec::new, |o| o.render(seconds))
    }

    /// For tests: as on the web before the player's first gesture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn lock(&mut self) {
        self.gate.lock();
    }

    /// For tests: the backend on a set of fake devices.
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_outputs(outputs: Box<dyn Outputs>) -> Self {
        Self {
            output: OutputState::with(outputs),
            ..Default::default()
        }
    }
}

/// Devices that come and go as a test says, each playing into a buffer.
#[cfg(all(any(test, feature = "test-support"), not(target_arch = "wasm32")))]
pub mod fake {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    pub struct Devices {
        pub list: Vec<AudioDevice>,
        /// Things to happen to the stream, oldest first.
        pub issues: std::collections::VecDeque<DeviceIssue>,
        /// The device each output was opened on, oldest first, and its buffer.
        pub opened: Vec<(String, Output)>,
        /// Outputs open as `PONKO_MUTE` opens the device's.
        pub muted: bool,
        /// The device that is there but won't open, as one another program
        /// has for itself.
        pub busy: Option<String>,
        /// How often `busy` was tried.
        pub refused: u32,
    }
    #[derive(Clone, Default)]
    pub struct FakeOutputs(pub Arc<Mutex<Devices>>);
    impl FakeOutputs {
        pub fn device(id: &str, default: bool) -> AudioDevice {
            AudioDevice {
                id: id.into(),
                name: format!("{id} speakers"),
                default,
            }
        }
    }
    impl Outputs for FakeOutputs {
        fn list(&mut self) -> Vec<AudioDevice> {
            self.0.lock().unwrap().list.clone()
        }
        fn open(&mut self, device: Option<&str>) -> Option<Opened> {
            let mut devices = self.0.lock().unwrap();
            let found = match device {
                Some(wanted) => devices.list.iter().find(|d| names(d, wanted))?.clone(),
                None => devices.list.iter().find(|d| d.default)?.clone(),
            };
            if devices.busy.as_ref() == Some(&found.id) {
                devices.refused += 1;
                return None;
            }
            let (manager, buffer) = Manager::buffer_with(48_000, main_track(devices.muted))?;
            let reader = crate::dsp::buffer::Output {
                renderer: buffer.renderer.clone(),
                sample_rate: buffer.sample_rate,
            };
            devices.opened.push((found.id.clone(), reader));
            Some(Opened {
                manager,
                device: Some(found),
                buffer: Some(buffer),
            })
        }
        fn issue(&mut self, _manager: &mut Manager) -> Option<DeviceIssue> {
            self.0.lock().unwrap().issues.pop_front()
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod mute_tests {
    use super::mute_asked;
    use std::ffi::OsStr;

    #[test]
    fn ponko_mute_is_on_for_any_value_but_empty_or_zero() {
        assert!(!mute_asked(None));
        assert!(!mute_asked(Some(OsStr::new(""))));
        assert!(!mute_asked(Some(OsStr::new("0"))));
        assert!(mute_asked(Some(OsStr::new("1"))));
        assert!(mute_asked(Some(OsStr::new("yes"))));
    }
}
