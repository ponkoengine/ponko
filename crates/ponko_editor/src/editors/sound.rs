//! A sound in a tab: its waveform, with the ends that are used and the loop
//! to be dragged, played as the game plays it.

use std::sync::mpsc::{Receiver, channel};
use std::time::SystemTime;

use eframe::egui::{self, Color32, CornerRadius, Key, Modifiers, Pos2, Rect, RichText, Sense, Ui, vec2};
use ponko::audio::SoundSamples;
use ponko::prelude::Color;
use serde_json::{Map, Value, json};

use super::image::set;
use super::said::Rows;
use super::track::{Part, RULER, Track, clock};
use super::{AssetEditor, EditorDef};
use crate::asset_settings::{self, In};
use crate::editor::Editor;
use crate::options::Options;
use crate::project::AssetKind;
use crate::stage::{Look, Stage};
use crate::theme::{size, theme};
use crate::view::Camera;
use crate::{icons, widgets};

inventory::submit! {
    EditorDef {
        opens: |kind| kind == AssetKind::Sound,
        make: |name| Box::new(Sound::new(name)),
    }
}

/// So many frames are looked at together when much is shown.
const BLOCK: usize = 256;

struct Sound {
    name: String,
    stamp: Option<(u64, Option<SystemTime>)>,
    reading: Option<Receiver<Result<Wave, String>>>,
    wave: Option<Result<Wave, String>>,
    part: Part,
    /// How loud it is in each column, and of which part that is.
    columns: Vec<f32>,
    columns_of: Option<(Part, usize)>,
    /// The engine that plays it, and what was said of the sound then.
    stage: Option<(Stage, Map<String, Value>)>,
    plays: bool,
    /// In seconds of the file.
    at: f32,
}

struct Wave {
    samples: SoundSamples,
    /// The loudest of each [`BLOCK`].
    blocks: Vec<f32>,
}

fn loudest(frames: &[[f32; 2]]) -> f32 {
    frames.iter().flatten().fold(0.0, |most, s| most.max(s.abs()))
}

impl Wave {
    /// How loud it is between two times.
    fn peak(&self, from: f32, to: f32) -> f32 {
        let rate = self.samples.rate as f32;
        let frame = |time: f32| ((time * rate).max(0.0) as usize).min(self.samples.frames.len());
        let (from, to) = (frame(from), frame(to).max(frame(from) + 1));
        if to - from > BLOCK * 2 {
            let blocks = self.blocks.get(from / BLOCK..(to / BLOCK).min(self.blocks.len()));
            return blocks.unwrap_or_default().iter().copied().fold(0.0, f32::max);
        }
        let to = to.min(self.samples.frames.len());
        self.samples.frames.get(from..to).map_or(0.0, loudest)
    }

    /// The nearest time at which the sound goes through zero: a loop that
    /// turns around there doesn't click.
    fn quiet(&self, time: f32) -> f32 {
        let rate = self.samples.rate as f32;
        let frames = &self.samples.frames;
        let near = (rate * 0.004) as usize;
        let at = ((time * rate).max(0.0) as usize).min(frames.len());
        let sum = |i: usize| frames[i][0] + frames[i][1];
        let range = at.saturating_sub(near).max(1)..(at + near).min(frames.len());
        let best = range
            .filter(|&i| sum(i - 1) <= 0.0 && sum(i) > 0.0)
            .min_by_key(|i| i.abs_diff(at));
        best.map_or(time, |i| i as f32 / rate)
    }
}

fn pair(said: &Map<String, Value>, key: &str) -> Option<[f32; 2]> {
    let value = said.get(key)?;
    Some([value[0].as_f64()? as f32, value[1].as_f64()? as f32])
}

impl Sound {
    fn new(name: String) -> Self {
        Self {
            name,
            stamp: None,
            reading: None,
            wave: None,
            part: Part::default(),
            columns: Vec::new(),
            columns_of: None,
            stage: None,
            plays: false,
            at: 0.0,
        }
    }

    fn look(&mut self, ctx: &egui::Context, editor: &Editor) {
        let Some(project) = &editor.project else { return };
        let stamp = project.asset(&self.name).map(|a| (a.size, a.changed));
        if self.stamp != stamp {
            self.stamp = stamp;
            self.stage = None;
            let (send, ready) = channel();
            let (file, ctx) = (project.file(&self.name), ctx.clone());
            let read = move || {
                let bytes = std::fs::read(file).map_err(|e| e.to_string());
                let samples = bytes.and_then(|b| SoundSamples::decode(b).map_err(|e| e.to_string()));
                let wave = samples.map(|samples| Wave {
                    blocks: samples.frames.chunks(BLOCK).map(loudest).collect(),
                    samples,
                });
                let _ = send.send(wave);
                ctx.request_repaint();
            };
            let started = std::thread::Builder::new().name("sound".into()).spawn(read).is_ok();
            self.reading = started.then_some(ready);
        }
        if let Some(read) = self.reading.as_ref().and_then(|r| r.try_recv().ok()) {
            self.reading = None;
            self.columns_of = None;
            self.wave = Some(read);
        }
    }

    /// Has the engine play it, as the game would.
    fn sound(&mut self, ui: &Ui, editor: &Editor, said: &Map<String, Value>, seek: bool) -> Result<(), String> {
        if !self.plays {
            self.stage = None;
            return Ok(());
        }
        let start = pair(said, "trim").map_or(0.0, |t| t[0]);
        let loops = said.contains_key("loop");
        // Everything it is told of a sound, it is told when it loads it.
        let same = self.stage.as_ref().is_some_and(|(_, then)| then == said);
        if !same {
            let gpu = editor.gpu.as_ref().ok_or("There is no engine to play it")?;
            let assets = editor.project.as_ref().map(crate::project::Project::assets_folder);
            let mut stage = Stage::new(gpu, assets.as_deref())?;
            stage.hear_as(&self.name, loops)?;
            stage.hear_from((self.at - start).max(0.0));
            self.stage = Some((stage, said.clone()));
        }
        let Some((stage, _)) = &mut self.stage else { return Ok(()) };
        if seek && same {
            stage.hear_from((self.at - start).max(0.0));
        }
        if stage.heard().is_none() {
            self.plays = false;
            self.at = start;
            self.stage = None;
            return Ok(());
        }
        if let Some(at) = stage.heard_at() {
            self.at = start + at;
        }
        // The mixer goes on with the engine's frames.
        let look = Look {
            inset: None,
            background: Color::BLACK,
            options: Options::default(),
            line: Color::BLACK,
            axes: [Color::BLACK; 3],
        };
        stage.go_on(ui.input(|i| i.stable_dt).min(0.1));
        stage.draw(&Camera::default(), [8, 8], 1.0, &look, Vec::new());
        ui.ctx().request_repaint();
        Ok(())
    }
}

impl AssetEditor for Sound {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let t = theme(ui);
        self.look(ui.ctx(), editor);
        let said = editor.project.as_ref().map(|project| {
            let said = asset_settings::said(project, &editor.asset_settings, In::Use, &self.name)?;
            let mut shown = said.all.clone();
            editor
                .asset_settings
                .with_typing(In::Use, &self.name, &mut shown);
            Ok::<_, String>((said.all, shown))
        });
        let (written, said) = match said {
            Some(Ok(said)) => said,
            Some(Err(why)) => {
                widgets::empty(ui, icons::WARNING, "Its settings can't be read", &why, |_| {});
                return;
            }
            None => return,
        };
        let wave = match self.wave.take() {
            Some(Ok(wave)) => wave,
            Some(Err(why)) => {
                widgets::empty(ui, icons::WARNING, "This sound can't be read", &why, |_| {});
                self.wave = Some(Err(why));
                return;
            }
            None => {
                ui.centered_and_justified(|ui| ui.add(egui::Spinner::new().size(22.0).color(t.accent)));
                return;
            }
        };
        let whole = wave.samples.seconds();
        let mut seek = false;
        let trim = pair(&said, "trim").unwrap_or([0.0, whole]).map(|x| x.min(whole));
        let loops = pair(&said, "loop");
        widgets::toolbar(ui, |ui| {
            let (icon, hint) = if self.plays {
                (icons::PAUSE, "Pause")
            } else {
                (icons::PLAY, "Play  P")
            };
            let key = !ui.ctx().egui_wants_keyboard_input() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::P));
            if widgets::icon_button(ui, icon, self.plays, hint).clicked() || key {
                self.plays = !self.plays;
                seek = true;
                if self.at >= trim[1] - 0.02 || self.at < trim[0] {
                    self.at = trim[0];
                }
            }
            let hint = if loops.is_some() {
                "It loops between the two marks above. Click for once through"
            } else {
                "Loop it, between two marks to drag"
            };
            if widgets::icon_button(ui, icons::REPEAT, loops.is_some(), hint).clicked() {
                let value = loops.is_none().then(|| crate::json::nums(&trim));
                set(editor, &self.name, &[(&["loop"], value)], "Loop");
            }
            let trims = said.contains_key("trim");
            let hint = "The ends that are cut off: drag the marks below. Click to use all of it";
            ui.add_enabled_ui(trims, |ui| {
                if widgets::icon_button(ui, icons::SCISSORS, trims, hint).clicked() {
                    set(editor, &self.name, &[(&["trim"], None)], "Trim");
                }
            });
            let text = format!("{} / {} s", clock(self.at, 0.01), clock(trim[1] - trim[0], 0.01));
            ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let all = self.part.to.is_none();
                if widgets::icon_button(ui, icons::FRAME_CORNERS, all, "Show all of it").clicked() {
                    self.part = Part::default();
                }
                let rate = wave.samples.rate as f32 / 1000.0;
                let text = format!("{rate} kHz");
                ui.label(RichText::new(text).size(size::SMALL).color(t.text_faint));
            });
        });
        let all = ui.available_rect_before_wrap();
        ui.painter().rect_filled(all, 0.0, t.field);
        let rect = all.shrink2(vec2(14.0, 8.0));
        let response = ui.allocate_rect(all, Sense::click_and_drag());
        let track = self.part.track(ui, &response, rect, whole);
        track.ruler(ui);
        self.draw(ui, &wave, track, trim, loops);
        seek |= self.marks(ui, editor, &wave, track, trim, loops, &said);
        if (response.clicked() || response.dragged_by(egui::PointerButton::Primary))
            && let Some(at) = response.interact_pointer_pos()
        {
            self.at = track.time(at.x).clamp(trim[0], trim[1]);
            seek = true;
        }
        track.cursor(ui, self.at);
        if let Err(why) = self.sound(ui, editor, &written, seek) {
            self.plays = false;
            editor.toast(crate::log::Level::Error, format!("It can't be played: {why}"));
        }
        self.wave = Some(Ok(wave));
    }
}

impl Sound {
    /// The waveform: what isn't used is faint, the loop lit.
    fn draw(&mut self, ui: &Ui, wave: &Wave, track: Track, trim: [f32; 2], loops: Option<[f32; 2]>) {
        const EACH: f32 = 3.0;
        let t = theme(ui);
        let count = (track.rect.width() / EACH) as usize;
        let of = Some((self.part, count));
        let time = |i: usize| track.time(track.rect.left() + i as f32 * EACH);
        if self.columns_of != of {
            self.columns_of = of;
            self.columns = (0..count).map(|i| wave.peak(time(i), time(i + 1))).collect();
        }
        let painter = ui.painter().with_clip_rect(track.rect);
        if let Some([from, to]) = loops {
            let lit = track.between(from, to);
            painter.rect_filled(lit, 0.0, t.accent.gamma_multiply(0.10));
        }
        let room = Rect::from_min_max(track.rect.min + vec2(0.0, RULER + 8.0), track.rect.max - vec2(0.0, 8.0));
        for (i, peak) in self.columns.iter().enumerate() {
            let middle = time(i) + (time(1) - time(0)) / 2.0;
            let used = middle >= trim[0] && middle <= trim[1];
            let past = middle <= self.at;
            let color = match (used, past) {
                (false, _) => t.text_faint.gamma_multiply(0.35),
                (_, true) => t.accent,
                _ => t.text_dim,
            };
            let half = (peak * room.height() / 2.0).max(0.7);
            let x = track.rect.left() + (i as f32 + 0.5) * EACH;
            let bar = Rect::from_center_size(Pos2::new(x, room.center().y), vec2(EACH - 1.0, half * 2.0));
            painter.rect_filled(bar, CornerRadius::same(1), color);
        }
        for (from, to) in [(0.0, trim[0]), (trim[1], wave.samples.seconds())] {
            if to > from {
                painter.rect_filled(track.between(from, to), 0.0, Color32::from_black_alpha(50));
            }
        }
    }

    /// The marks of the ends and of the loop. Whether where it plays has to
    /// change.
    #[allow(clippy::too_many_arguments)]
    fn marks(
        &mut self,
        ui: &Ui,
        editor: &mut Editor,
        wave: &Wave,
        track: Track,
        trim: [f32; 2],
        loops: Option<[f32; 2]>,
        said: &Map<String, Value>,
    ) -> bool {
        /// The shortest that is left.
        const LEAST: f32 = 0.01;
        let t = theme(ui);
        let whole = wave.samples.seconds();
        let names = [self.name.clone()];
        let Ok(mut rows) = Rows::new(ui, editor, &names) else {
            return false;
        };
        let round = |v: f32| (v * 1e4).round() / 1e4;
        let mut mark = |key: &str, label: &str, i: usize, now: [f32; 2], limits: [f32; 2], usual: bool| {
            let name = format!("{label}, {}", ["start", "end"][i]);
            let is_loop = key == "loop";
            let color = if is_loop { t.accent } else { t.text_dim };
            let (response, time) = track.handle(ui, &name, now[i], color, is_loop, i == 1);
            let mut new = now;
            let time = if is_loop && !ui.input(|i| i.modifiers.alt) {
                wave.quiet(time)
            } else {
                time
            };
            let most = if i == 0 { now[1] - LEAST } else { limits[1] };
            let least = if i == 0 { limits[0] } else { now[0] + LEAST };
            new[i] = round(time.clamp(least.min(most), most));
            rows.typed(ui, &response, In::Use, &[key], json!(crate::json::nums(&new)), label);
            let text = match (is_loop, usual) {
                (true, _) => "Where the loop turns around, at a quiet spot. Alt: anywhere",
                (_, true) => "Drag it to cut off an end",
                _ => "What is beyond isn't used",
            };
            response.on_hover_text(text);
        };
        let trims = said.contains_key("trim");
        for i in 0..2 {
            mark("trim", "Trim", i, trim, [0.0, whole], !trims);
        }
        if let Some(loops) = loops {
            for i in 0..2 {
                mark("loop", "Loop", i, loops, trim, false);
            }
        }
        // Outside of what is used, there is nothing to hear.
        if !self.plays && (self.at < trim[0] || self.at > trim[1]) {
            self.at = trim[0];
        }
        false
    }
}
