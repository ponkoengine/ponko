//! Frames as a GIF.
//!
//! A GIF has 256 colors at a time. A game that has no more in the whole clip,
//! as pixel art does, keeps every one of them. For others each frame gets the
//! colors that suit it best, and a pattern of dots makes up for the ones in
//! between. Only what changed since the frame before is written, so what
//! stands still doesn't flicker and takes no room.

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::sync::Arc;

use super::film::Kept;

type Rgb = [u8; 3];

/// One color stands for "as before".
const COLORS: usize = 255;
/// By how much a pixel may differ from what is shown and still stay: grain
/// that nobody sees, but that would be written in every frame.
const SAME: u8 = 3;

/// Writes `frames`, each shown until the time of the next, the last one for
/// `step` seconds.
pub(super) fn write(mut to: impl Write, frames: &[Arc<Kept>], step: f64) -> Result<(), String> {
    let Some(first) = frames.first() else {
        return Err("there was no frame".into());
    };
    let [width, height] = first.size;
    let [Ok(wide), Ok(high)] = [u16::try_from(width), u16::try_from(height)] else {
        return Err(format!("{width}x{height} is too big for a GIF"));
    };
    let all = few_colors(frames)?;
    let mut encoder = {
        // The one after the last is for what isn't painted.
        let palette: Vec<u8> = all
            .iter()
            .flat_map(|all| all.iter().chain(&[[0; 3]]))
            .flatten()
            .copied()
            .collect();
        gif::Encoder::new(&mut to, wide, high, &palette).map_err(|e| e.to_string())?
    };
    encoder.set_repeat(gif::Repeat::Infinite).map_err(|e| e.to_string())?;
    let mut painter = Painter {
        width: width as usize,
        shown: Vec::new(),
        all,
    };
    // Times in hundredths of a second, rounded so that they don't add up to
    // something else.
    let at = |i: usize| {
        let time = frames.get(i).map_or_else(
            || frames.last().map_or(0.0, |last| last.time + step),
            |frame| frame.time,
        );
        ((time - first.time) * 100.0).round() as i64
    };
    let mut waiting: Option<(gif::Frame<'static>, i64)> = None;
    for (i, frame) in frames.iter().enumerate() {
        let Some(picture) = painter.paint(&frame.unpacked()?) else {
            continue; // Nothing moved: the one before stays.
        };
        if let Some((before, since)) = waiting.replace((picture, at(i))) {
            put(&mut encoder, before, at(i) - since)?;
        }
    }
    if let Some((last, since)) = waiting {
        put(&mut encoder, last, at(frames.len()) - since)?;
    }
    drop(encoder);
    to.flush().map_err(|e| e.to_string())
}

fn put<W: Write>(encoder: &mut gif::Encoder<W>, mut frame: gif::Frame<'static>, delay: i64) -> Result<(), String> {
    // Anything shorter is shown for a tenth of a second by browsers.
    frame.delay = delay.clamp(2, i64::from(u16::MAX)) as u16;
    encoder.write_frame(&frame).map_err(|e| e.to_string())
}

/// All colors of the clip, if there are so few.
fn few_colors(frames: &[Arc<Kept>]) -> Result<Option<Vec<Rgb>>, String> {
    let mut colors = HashSet::new();
    for frame in frames {
        let mut last = None;
        for color in frame.unpacked()? {
            if last.replace(color) != Some(color) && colors.insert(color) && colors.len() > COLORS {
                return Ok(None);
            }
        }
    }
    let mut colors: Vec<Rgb> = colors.into_iter().collect();
    colors.sort_unstable();
    Ok(Some(colors))
}

struct Painter {
    width: usize,
    /// What each pixel had when it was written last.
    shown: Vec<Rgb>,
    /// The colors of the whole clip, if they fit.
    all: Option<Vec<Rgb>>,
}

impl Painter {
    /// What is new in `now`, or nothing.
    fn paint(&mut self, now: &[Rgb]) -> Option<gif::Frame<'static>> {
        let begin = self.shown.is_empty();
        let near = if self.all.is_some() { 0 } else { SAME };
        let changed = |i: usize| begin || differ(now[i], self.shown[i]) > near;
        // The part of the picture that has all of it.
        let (mut x, mut y) = ([usize::MAX, 0], [usize::MAX, 0]);
        for i in (0..now.len()).filter(|&i| changed(i)) {
            x = [x[0].min(i % self.width), x[1].max(i % self.width)];
            y = [y[0].min(i / self.width), y[1].max(i / self.width)];
        }
        if y[0] == usize::MAX {
            return None;
        }
        let part = |row: usize| (x[0]..=x[1]).map(move |column| (row, column));
        let mut pixels = Vec::with_capacity((x[1] - x[0] + 1) * (y[1] - y[0] + 1));
        for (row, column) in (y[0]..=y[1]).flat_map(part) {
            let i = row * self.width + column;
            pixels.push((row, column, changed(i).then_some(now[i])));
        }
        let own = self
            .all
            .is_none()
            .then(|| palette_for(pixels.iter().filter_map(|p| p.2)));
        let palette = own.as_ref().or(self.all.as_ref())?;
        let mut picker = Picker::new(palette);
        let buffer: Vec<u8> = pixels
            .iter()
            .map(|&(row, column, color)| match color {
                Some(color) => picker.pick(color, row, column),
                None => palette.len() as u8,
            })
            .collect();
        if begin {
            self.shown = now.to_vec();
        } else {
            for &(row, column, color) in &pixels {
                if let Some(color) = color {
                    self.shown[row * self.width + column] = color;
                }
            }
        }
        let unpainted = palette.len() as u8;
        // The color after the last one is the one that isn't painted.
        let own = own.map(|colors| colors.iter().chain(&[[0; 3]]).flatten().copied().collect());
        Some(gif::Frame {
            dispose: gif::DisposalMethod::Keep,
            transparent: (!begin).then_some(unpainted),
            left: x[0] as u16,
            top: y[0] as u16,
            width: (x[1] - x[0] + 1) as u16,
            height: (y[1] - y[0] + 1) as u16,
            palette: own,
            buffer: buffer.into(),
            ..Default::default()
        })
    }
}

fn differ(a: Rgb, b: Rgb) -> u8 {
    (a[0].abs_diff(b[0])).max(a[1].abs_diff(b[1])).max(a[2].abs_diff(b[2]))
}

/// Colors that are close together, as one.
#[derive(Clone, Copy, Default)]
struct Shade {
    sum: [u64; 3],
    count: u64,
}

impl Shade {
    fn mean(&self) -> Rgb {
        self.sum.map(|s| ((s + self.count / 2) / self.count.max(1)) as u8)
    }

    /// How much it counts: a few dots of a color aren't lost beside a wall
    /// of another.
    fn weight(&self) -> f64 {
        (self.count as f64).sqrt()
    }
}

/// The colors that suit `colors` best: they are split where they differ most
/// until there are as many groups as colors (median cut).
fn palette_for(colors: impl Iterator<Item = Rgb>) -> Vec<Rgb> {
    let mut bins = vec![Shade::default(); 1 << 15];
    for color in colors {
        let [r, g, b] = color.map(|c| usize::from(c >> 3));
        let bin = &mut bins[r << 10 | g << 5 | b];
        bin.count += 1;
        for (sum, c) in bin.sum.iter_mut().zip(color) {
            *sum += u64::from(c);
        }
    }
    let mut shades: Vec<(Rgb, Shade)> = bins.iter().filter(|b| b.count > 0).map(|b| (b.mean(), *b)).collect();
    let mut groups = vec![Group::of(&shades, 0..shades.len())];
    while groups.len() < COLORS {
        let widest = (0..groups.len()).max_by(|&a, &b| groups[a].spread.total_cmp(&groups[b].spread));
        let Some(widest) = widest.filter(|&g| groups[g].spread > 0.0) else {
            break;
        };
        let Group { range, channel, .. } = groups.swap_remove(widest);
        let part = &mut shades[range.clone()];
        part.sort_unstable_by_key(|(color, _)| color[channel]);
        let half: f64 = part.iter().map(|(_, s)| s.weight()).sum::<f64>() / 2.0;
        let mut sum = 0.0;
        let cut = part.iter().position(|(_, s)| {
            sum += s.weight();
            sum >= half
        });
        let cut = range.start + (cut.unwrap_or(0) + 1).min(range.len() - 1);
        groups.push(Group::of(&shades, range.start..cut));
        groups.push(Group::of(&shades, cut..range.end));
    }
    let mean = |group: &Group| {
        let mut all = Shade::default();
        for (_, shade) in &shades[group.range.clone()] {
            all.count += shade.count;
            all.sum = std::array::from_fn(|i| all.sum[i] + shade.sum[i]);
        }
        all.mean()
    };
    let mut palette: Vec<Rgb> = groups.iter().map(mean).collect();
    palette.sort_unstable();
    palette.dedup();
    palette
}

struct Group {
    range: std::ops::Range<usize>,
    /// Where its colors differ most, and how much is gained by a cut.
    channel: usize,
    spread: f64,
}

impl Group {
    fn of(shades: &[(Rgb, Shade)], range: std::ops::Range<usize>) -> Self {
        let part = &shades[range.clone()];
        let weight: f64 = part.iter().map(|(_, s)| s.weight()).sum();
        let spread = |channel: usize| {
            let mean = part
                .iter()
                .map(|(c, s)| f64::from(c[channel]) * s.weight())
                .sum::<f64>()
                / weight.max(1.0);
            let off = |(c, s): &(Rgb, Shade)| (f64::from(c[channel]) - mean).powi(2) * s.weight();
            part.iter().map(off).sum::<f64>()
        };
        let spreads = [spread(0), spread(1), spread(2)];
        let channel = (0..3).max_by(|&a, &b| spreads[a].total_cmp(&spreads[b])).unwrap_or(1);
        Self {
            range,
            channel,
            spread: spreads[channel],
        }
    }
}

/// Finds the palette's color for a pixel.
struct Picker<'p> {
    palette: &'p [Rgb],
    exact: HashMap<Rgb, u8>,
    /// The nearest color to each of 64 steps of red, green and blue.
    near: Vec<u16>,
    last: Option<(Rgb, u8)>,
}

impl<'p> Picker<'p> {
    fn new(palette: &'p [Rgb]) -> Self {
        Self {
            palette,
            exact: palette.iter().enumerate().map(|(i, c)| (*c, i as u8)).collect(),
            near: vec![u16::MAX; 1 << 18],
            last: None,
        }
    }

    fn pick(&mut self, color: Rgb, row: usize, column: usize) -> u8 {
        if let Some((_, index)) = self.last.filter(|(c, _)| *c == color) {
            return index;
        }
        if let Some(&index) = self.exact.get(&color) {
            self.last = Some((color, index));
            return index;
        }
        self.last = None;
        let index = self.nearest(color);
        if differ(self.palette[usize::from(index)], color) <= 2 {
            return index;
        }
        // Between two colors: more of the nearer one, in a pattern.
        let up = (f32::from(PATTERN[row % 8][column % 8]) / 64.0 - 0.5) * 14.0;
        self.nearest(color.map(|c| (f32::from(c) + up).clamp(0.0, 255.0) as u8))
    }

    fn nearest(&mut self, color: Rgb) -> u8 {
        let [r, g, b] = color.map(|c| usize::from(c >> 2));
        let known = &mut self.near[r << 12 | g << 6 | b];
        if *known == u16::MAX {
            let middle = color.map(|c| i32::from(c | 2));
            // The eye sees green best and blue least.
            let far = |c: &Rgb| {
                let [r, g, b]: [i32; 3] = std::array::from_fn(|i| i32::from(c[i]) - middle[i]);
                3 * r * r + 6 * g * g + 2 * b * b
            };
            let nearest = (0..self.palette.len()).min_by_key(|&i| far(&self.palette[i]));
            *known = nearest.unwrap_or(0) as u16;
        }
        *known as u8
    }
}

/// In what order the dots of an 8 by 8 square take the brighter color
/// (Bayer's matrix).
const PATTERN: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];
