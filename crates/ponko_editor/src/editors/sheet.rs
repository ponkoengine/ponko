//! How an image is cut into frames, and the clips made of them, as
//! `import.json` says it. Finds the size of a frame by looking at a sheet.

use eframe::egui::{Rect, pos2, vec2};
use image::RgbaImage;
use serde_json::{Map, Value, json};

/// Frames of one size, row by row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cut {
    pub frame: [u32; 2],
    /// The pixels between two frames.
    pub gap: u32,
    /// The pixels around all of them.
    pub edge: u32,
}

/// One image of a clip.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub frame: u32,
    pub event: Option<String>,
}

impl Cut {
    /// The one in the settings of an image.
    pub fn of(said: &Map<String, Value>) -> Option<Self> {
        let sheet = said.get("sheet")?;
        let number = |v: &Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
        let side = |i: usize| number(&sheet["frame"][i]).filter(|n| *n > 0);
        Some(Self {
            frame: [side(0)?, side(1)?],
            gap: number(&sheet["gap"]).unwrap_or(0),
            edge: number(&sheet["edge"]).unwrap_or(0),
        })
    }

    /// The sheet of settings with this in it.
    pub fn write(self) -> Value {
        let mut sheet = json!({ "frame": self.frame });
        for (name, n) in [("gap", self.gap), ("edge", self.edge)] {
            if n > 0 {
                sheet[name] = json!(n);
            }
        }
        sheet
    }

    /// How many frames are beside and below each other in an image of `size`.
    pub fn grid(self, size: [u32; 2]) -> [u32; 2] {
        let fit = |size: u32, frame: u32| {
            let inside = u64::from(size).saturating_sub(2 * u64::from(self.edge));
            ((inside + u64::from(self.gap)) / (u64::from(frame) + u64::from(self.gap)).max(1)) as u32
        };
        [fit(size[0], self.frame[0]), fit(size[1], self.frame[1])]
    }

    pub fn count(self, size: [u32; 2]) -> u32 {
        let [columns, rows] = self.grid(size);
        columns.saturating_mul(rows)
    }

    /// Where frame `i` is, in pixels.
    pub fn rect(self, size: [u32; 2], i: u32) -> Rect {
        let columns = self.grid(size)[0].max(1);
        let at = |i: u32, frame: u32| self.edge as f32 + i as f32 * (frame + self.gap) as f32;
        let min = pos2(at(i % columns, self.frame[0]), at(i / columns, self.frame[1]));
        Rect::from_min_size(min, vec2(self.frame[0] as f32, self.frame[1] as f32))
    }

    /// The column and row at a pixel, the nearest one if there is none.
    pub fn cell(self, size: [u32; 2], x: f32, y: f32) -> [u32; 2] {
        let grid = self.grid(size);
        let at = |v: f32, i: usize| {
            let each = (self.frame[i] + self.gap) as f32;
            ((v - self.edge as f32 + self.gap as f32 / 2.0) / each)
                .floor()
                .clamp(0.0, grid[i].saturating_sub(1) as f32) as u32
        };
        [at(x, 0), at(y, 1)]
    }

    /// All frames in the rectangle between two of them, row by row.
    pub fn between(self, size: [u32; 2], a: [u32; 2], b: [u32; 2]) -> Vec<u32> {
        let columns = self.grid(size)[0];
        let span = |i: usize| a[i].min(b[i])..=a[i].max(b[i]);
        span(1).flat_map(|y| span(0).map(move |x| y * columns + x)).collect()
    }
}

/// The steps of a clip as the settings have it.
pub fn steps(clip: &Value) -> Vec<Step> {
    let frames = clip["frames"].as_array().into_iter().flatten();
    let events = &clip["events"];
    let step = |(i, frame): (usize, &Value)| {
        Some(Step {
            frame: frame.as_u64().and_then(|n| u32::try_from(n).ok())?,
            event: events[i.to_string()].as_str().map(str::to_string),
        })
    };
    frames.enumerate().filter_map(step).collect()
}

/// `clip` with other steps; the rest of it stays.
pub fn with_steps(clip: &Value, steps: &[Step]) -> Value {
    let mut clip = clip.clone();
    clip["frames"] = json!(steps.iter().map(|s| s.frame).collect::<Vec<_>>());
    let events = steps.iter().enumerate();
    let events: Map<String, Value> = events
        .filter_map(|(i, s)| Some((i.to_string(), json!(s.event.as_ref()?))))
        .collect();
    if let Some(clip) = clip.as_object_mut() {
        if events.is_empty() {
            clip.remove("events");
        } else {
            clip.insert("events".into(), Value::Object(events));
        }
    }
    clip
}

/// How the sheet in file `name` seems to be cut: as its name says, by what
/// is empty between its frames, else in squares.
pub fn guess(name: &str, image: &RgbaImage) -> Option<Cut> {
    let size = [image.width(), image.height()];
    let plain = |frame: [u32; 2]| Cut { frame, gap: 0, edge: 0 };
    let many = |cut: &Cut| cut.count(size) > 1;
    if let Some(cut) = named(name, size).map(plain).filter(many) {
        return Some(cut);
    }
    let full = [filled(image, 0), filled(image, 1)];
    if let Some(cut) = with_gaps(&full, size).filter(many) {
        return Some(cut);
    }
    // Where nothing that is drawn goes across a line, on either axis.
    let [across, down] = [0, 1].map(|axis| pitch(image, axis));
    let cut = match (across, down) {
        (Some(w), Some(h)) => Some([w, h]),
        // One row, or one column.
        (Some(w), None) => Some([w, size[1]]),
        (None, Some(h)) => Some([size[0], h]),
        (None, None) => None,
    };
    if let Some(cut) = cut.map(plain).filter(many) {
        return Some(cut);
    }
    let square = size[0].min(size[1]);
    if square >= 8 && size[0].max(size[1]) % square == 0 && size[0] != size[1] {
        return Some(plain([square; 2]));
    }
    // A sheet of tiles without a gap.
    let usual = [16, 32, 64, 48, 24, 8, 128];
    let fits = |side: &u32| size.iter().all(|s| s % side == 0 && s / side > 1);
    usual.into_iter().find(fits).map(|side| plain([side; 2]))
}

/// The size in a name such as `hero_32x32.png` or `run-48x64-sheet.png`.
fn named(name: &str, size: [u32; 2]) -> Option<[u32; 2]> {
    let name = name.rsplit('/').next()?.to_ascii_lowercase();
    let mut parts = name.split(|c: char| !(c.is_ascii_digit() || c == 'x'));
    parts.find_map(|part| {
        let (w, h) = part.split_once('x')?;
        let frame = [w.parse::<u32>().ok()?, h.parse::<u32>().ok()?];
        let fits = (0..2).all(|i| frame[i] >= 4 && frame[i] <= size[i]);
        (fits && frame != size).then_some(frame)
    })
}

/// Of each column (or row) of an image, whether something is in it.
fn filled(image: &RgbaImage, axis: usize) -> Vec<bool> {
    let mut lines = vec![false; if axis == 0 { image.width() } else { image.height() } as usize];
    for (x, y, pixel) in image.enumerate_pixels() {
        if pixel.0[3] > 8 {
            lines[if axis == 0 { x } else { y } as usize] = true;
        }
    }
    lines
}

/// Where one gap after another begins and ends: runs of what is filled.
fn runs(lines: &[bool]) -> Vec<(u32, u32)> {
    let mut runs = Vec::new();
    let mut start = None;
    for (i, on) in lines.iter().copied().chain([false]).enumerate() {
        match (on, start) {
            (true, None) => start = Some(i as u32),
            (false, Some(from)) => {
                runs.push((from, i as u32));
                start = None;
            }
            _ => {}
        }
    }
    runs
}

/// Tiles that fill their frames, with the same gap between them all.
fn with_gaps(full: &[Vec<bool>; 2], size: [u32; 2]) -> Option<Cut> {
    let axis = |i: usize| {
        let runs = runs(&full[i]);
        let &(edge, end) = runs.first()?;
        let frame = end - edge;
        let gap = runs.get(1).map(|next| next.0 - end);
        let same = runs.iter().all(|(a, b)| b - a == frame);
        let even = runs.windows(2).all(|w| Some(w[1].0 - w[0].1) == gap);
        let whole = runs.last()?.1 + edge == size[i];
        (same && even && whole && frame >= 4).then_some((frame, gap, edge))
    };
    let (across, down) = (axis(0)?, axis(1)?);
    let gap = across.1.or(down.1)?;
    let agree = across.1.is_none_or(|g| g == gap) && down.1.is_none_or(|g| g == gap) && across.2 == down.2;
    // Figures with room around them: that room is part of the frame.
    let room = across.2 * 2 == gap;
    (agree && !room).then_some(Cut {
        frame: [across.0, down.0],
        gap,
        edge: across.2,
    })
}

/// The smallest step along one axis at whose multiples nothing goes across.
fn pitch(image: &RgbaImage, axis: usize) -> Option<u32> {
    let (long, wide) = match axis {
        0 => (image.width(), image.height()),
        _ => (image.height(), image.width()),
    };
    let on = |along: u32, across: u32| {
        let (x, y) = if axis == 0 { (along, across) } else { (across, along) };
        image.get_pixel(x, y).0[3] > 8
    };
    let clean = |line: u32| (0..wide).all(|i| !(on(line - 1, i) && on(line, i)));
    // Smaller than this, a hole in a figure would do.
    let least = if long >= 128 { 16 } else { 8 };
    let steps = (least..=long / 2).filter(|step| long % step == 0);
    steps
        .into_iter()
        .find(|step| (1..long / step).all(|n| clean(n * step)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sheet of `grid` frames with a block of `block` pixels in each.
    fn sheet(cut: Cut, grid: [u32; 2], block: [u32; 2]) -> RgbaImage {
        let side = |i: usize| 2 * cut.edge + grid[i] * (cut.frame[i] + cut.gap) - cut.gap;
        let size = [side(0), side(1)];
        let mut image = RgbaImage::new(size[0], size[1]);
        for i in 0..cut.count(size) {
            let at = cut.rect(size, i).center();
            for y in 0..block[1] {
                for x in 0..block[0] {
                    let x = at.x as u32 - block[0] / 2 + x;
                    let y = at.y as u32 - block[1] / 2 + y;
                    image.put_pixel(x, y, image::Rgba([9, 9, 9, 255]));
                }
            }
        }
        image
    }

    #[test]
    fn a_sheet_says_itself_how_it_is_cut() {
        let cut = |frame, gap, edge| Cut { frame, gap, edge };
        // Figures with room around them.
        let plain = cut([32, 48], 0, 0);
        assert_eq!(guess("run.png", &sheet(plain, [6, 2], [14, 30])), Some(plain));
        // Tiles that fill theirs.
        let tiles = cut([16, 16], 1, 2);
        assert_eq!(guess("tiles.png", &sheet(tiles, [5, 4], [16, 16])), Some(tiles));
        // Nothing is empty: the name, or squares in a row.
        let full = sheet(cut([24, 24], 0, 0), [6, 1], [24, 24]);
        assert_eq!(guess("a.png", &full), Some(cut([24, 24], 0, 0)));
        assert_eq!(guess("art/a_12x24.png", &full), Some(cut([12, 24], 0, 0)));
        // One picture that says its own size is no sheet.
        assert_eq!(guess("a_9x9.png", &RgbaImage::new(9, 9)), None);
    }

    #[test]
    fn events_go_along_with_the_frames_they_are_on() {
        let clip = json!({ "frames": [4, 5, 6], "fps": 9, "events": { "2": "step" } });
        let mut steps = steps(&clip);
        steps.swap(0, 2);
        let swapped = with_steps(&clip, &steps);
        assert_eq!(
            swapped,
            json!({ "frames": [6, 5, 4], "fps": 9, "events": { "0": "step" } })
        );
    }
}
