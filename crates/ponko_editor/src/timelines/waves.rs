//! How the sounds on a timeline look, and how long they are: read once, in
//! the background.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::SystemTime;

use eframe::egui;
use ponko::audio::SoundSamples;

use crate::project::Project;

/// So many times a second it is said how loud it is.
const EACH: usize = 100;

#[derive(Debug, Clone, Default)]
pub struct Wave {
    pub seconds: f32,
    /// The loudest of each hundredth of a second.
    pub loud: Vec<f32>,
}

type Stamp = (u64, Option<SystemTime>);

pub struct Waves {
    /// None while it is read; empty for one that can't be.
    all: HashMap<String, (Stamp, Option<Wave>)>,
    send: Sender<(String, Wave)>,
    ready: Receiver<(String, Wave)>,
}

impl Default for Waves {
    fn default() -> Self {
        let (send, ready) = channel();
        Self {
            all: HashMap::new(),
            send,
            ready,
        }
    }
}

fn read(file: &std::path::Path) -> Option<Wave> {
    let samples = SoundSamples::decode(std::fs::read(file).ok()?).ok()?;
    let block = (samples.rate as usize / EACH).max(1);
    let loudest = |frames: &[[f32; 2]]| frames.iter().flatten().fold(0.0_f32, |most, s| most.max(s.abs()));
    Some(Wave {
        seconds: samples.seconds(),
        loud: samples.frames.chunks(block).map(loudest).collect(),
    })
}

impl Waves {
    /// Sound `name` of the project, once it was read.
    pub fn get(&mut self, ctx: &egui::Context, project: Option<&Project>, name: &str) -> Option<&Wave> {
        while let Ok((name, wave)) = self.ready.try_recv() {
            if let Some((_, slot)) = self.all.get_mut(&name) {
                *slot = Some(wave);
            }
        }
        let project = project?;
        let stamp = project.asset(name).map(|asset| (asset.size, asset.changed))?;
        if self.all.get(name).is_none_or(|(of, _)| *of != stamp) {
            self.all.insert(name.to_string(), (stamp, None));
            let (send, ctx) = (self.send.clone(), ctx.clone());
            let (file, name) = (project.file(name), name.to_string());
            let work = move || {
                let _ = send.send((name, read(&file).unwrap_or_default()));
                ctx.request_repaint();
            };
            if std::thread::Builder::new().name("wave".into()).spawn(work).is_err() {
                return None;
            }
        }
        self.all.get(name)?.1.as_ref()
    }
}

impl Wave {
    /// How loud it is between two times.
    pub fn peak(&self, from: f32, to: f32) -> f32 {
        let at = |time: f32| ((time * EACH as f32).max(0.0) as usize).min(self.loud.len());
        let (from, to) = (at(from), at(to).max(at(from) + 1).min(self.loud.len()));
        self.loud[from.min(to)..to].iter().copied().fold(0.0, f32::max)
    }
}
