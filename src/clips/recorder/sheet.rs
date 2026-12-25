//! A few frames of a running game side by side in one picture, for tools: a
//! still doesn't show whether something moves as it should.

use serde_json::{Value, json};

use crate::control::ClaimedFile;
use crate::render::Screenshot;

/// Who asked for it.
type Reply = std::sync::mpsc::Sender<Result<Value, String>>;

/// Pixels between two frames.
const GAP: u32 = 4;

/// One that is being made.
pub(crate) struct Sheet {
    columns: u32,
    /// How many frames are still to be taken, and how many seconds apart.
    left: u32,
    step: f64,
    next: Option<f64>,
    /// The longer side of the whole picture.
    max_size: u32,
    frames: Vec<(f64, Screenshot)>,
    to: Option<(ClaimedFile, Reply)>,
}

impl Sheet {
    /// `frames` frames over `seconds`, saved to `file`.
    pub(crate) fn new(seconds: f64, frames: u32, max_size: u32, file: ClaimedFile, reply: Reply) -> Self {
        let frames = frames.clamp(2, 64);
        Self {
            columns: f64::from(frames).sqrt().ceil() as u32,
            left: frames,
            step: seconds / f64::from(frames - 1),
            next: None,
            max_size: max_size.clamp(64, 4096),
            frames: Vec::new(),
            to: Some((file, reply)),
        }
    }

    /// Whether a frame drawn at `now` is one of them.
    pub(super) fn is_due(&self, now: f64) -> bool {
        self.left > 0 && self.next.is_none_or(|next| now >= next - 0.002)
    }

    pub(super) fn took(&mut self, now: f64) {
        self.left -= 1;
        self.next = Some(self.next.unwrap_or(now) + self.step);
    }

    /// How big each of them is, in a window of `size`.
    pub(super) fn frame_size(&self, size: [u32; 2]) -> [u32; 2] {
        let across = (self.max_size - GAP * (self.columns - 1)) / self.columns;
        let scale = (f64::from(across) / f64::from(size[0].max(size[1]))).min(1.0);
        size.map(|side| ((f64::from(side) * scale) as u32).max(1))
    }

    /// Another one came; whether that was the last.
    pub(super) fn add(&mut self, time: f64, shot: Screenshot) -> bool {
        self.frames.push((time, shot));
        if self.left > 0 {
            return false;
        }
        if let Some((file, reply)) = self.to.take() {
            // The tool may have gone.
            let _ = reply.send(self.save(file));
        }
        true
    }

    fn save(&self, file: ClaimedFile) -> Result<Value, String> {
        let mut saved = crate::ctx::save_claimed_png(file, &self.picture(), 0)?;
        let begin = self.frames[0].0;
        let seconds = self
            .frames
            .iter()
            .map(|(time, _)| ((time - begin) * 1000.0).round() / 1000.0);
        saved["frames"] = json!(self.frames.len());
        saved["columns"] = json!(self.columns);
        saved["seconds"] = seconds.collect();
        Ok(saved)
    }

    /// All of them, row by row.
    fn picture(&self) -> Screenshot {
        let [wide, high] = self
            .frames
            .iter()
            .fold([1, 1], |[w, h], (_, shot)| [w.max(shot.width), h.max(shot.height)]);
        let rows = (self.frames.len() as u32).div_ceil(self.columns);
        let width = self.columns * (wide + GAP) - GAP;
        let height = rows * (high + GAP) - GAP;
        let mut rgba = [255, 0, 255, 255].repeat((width * height) as usize);
        for (n, (_, shot)) in (0..).zip(&self.frames) {
            let left = (n % self.columns) * (wide + GAP);
            let top = (n / self.columns) * (high + GAP);
            for (row, line) in (top..).zip(shot.rgba.chunks_exact(shot.width as usize * 4)) {
                let at = ((row * width + left) * 4) as usize;
                rgba[at..at + line.len()].copy_from_slice(line);
            }
        }
        Screenshot { width, height, rgba }
    }
}
