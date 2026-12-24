//! Small pictures of the project's files: images shrunk, sounds as waves,
//! fonts as letters, and models, prefabs, levels and maps drawn by the
//! engine. Made when they are first looked at, a few at a time, and kept in
//! the project's `target` folder for the next time.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, Color32, ColorImage, Rect, TextureHandle, TextureOptions, Vec2};

use crate::project::{AssetKind, Project};
use crate::settings;
use crate::stage::Gpu;
use crate::studio::{Ask, Studio};
use crate::theme;

/// The longer side of a small picture, in pixels.
const SIDE: u32 = 256;
/// The most read at a time.
const AT_ONCE: usize = 4;
/// The most pictures kept on the graphics card.
const KEPT: usize = 700;
/// Counts up when the pictures of old files must be made again.
const VERSION: u32 = 4;

/// A picture as shown.
#[derive(Clone)]
pub struct Picture {
    pub texture: TextureHandle,
    /// The size of the whole image.
    pub size: [u32; 2],
    /// Only its shape counts: it is drawn in the colour of what is around.
    pub mask: bool,
}

impl Picture {
    /// Its size when made to fit in `room`, never enlarged past `most`.
    pub fn fit(&self, room: Vec2, most: f32) -> Vec2 {
        let size = Vec2::new(self.size[0] as f32, self.size[1] as f32).max(Vec2::splat(1.0));
        size * (room / size).min_elem().min(most)
    }

    /// Draws it in the middle of `room`; `ink` is the colour of a mask.
    pub fn paint(&self, painter: &egui::Painter, room: Rect, ink: Color32) {
        // Small pixel art is shown larger, in whole steps.
        let small = self.size[0].max(self.size[1]) as f32 * 2.0 <= room.width().min(room.height());
        let mut fit = self.fit(room.size(), if small { 100.0 } else { 1.5 });
        if small {
            let times = (fit.x / self.size[0].max(1) as f32).floor().max(1.0);
            fit = Vec2::new(self.size[0] as f32, self.size[1] as f32) * times;
        }
        let whole = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
        let tint = if self.mask { ink } else { Color32::WHITE };
        let at = Rect::from_center_size(room.center(), fit);
        painter.image(self.texture.id(), at, whole, tint);
    }
}

enum Entry {
    Making,
    Ready { picture: Picture, used: u64 },
    Failed,
}

/// A picture as a thread made it.
struct Made {
    image: image::RgbaImage,
    size: [u32; 2],
    mask: bool,
}

/// What a thread answers: there is one, there can't be one, or the engine
/// must draw it.
enum Answer {
    Made(Made),
    Nothing,
    Draw(Ask),
}

/// The pictures of a project's files by asset name.
pub struct Thumbnails {
    list: HashMap<String, Entry>,
    send: Sender<(String, Answer)>,
    ready: Receiver<(String, Answer)>,
    reading: usize,
    studio: Studio,
    /// Where the pictures are kept that the studio draws, by name.
    keep: HashMap<String, PathBuf>,
    frame: u64,
    mode: theme::Mode,
}

impl Default for Thumbnails {
    fn default() -> Self {
        let (send, ready) = channel();
        Self {
            list: HashMap::new(),
            send,
            ready,
            reading: 0,
            studio: Studio::default(),
            keep: HashMap::new(),
            frame: 0,
            mode: theme::Mode::Dark,
        }
    }
}

/// Whether files of this kind have a picture of their own.
pub fn has_picture(kind: AssetKind) -> bool {
    matches!(
        kind,
        AssetKind::Level
            | AssetKind::Prefab
            | AssetKind::Effect
            | AssetKind::Terrain
            | AssetKind::Material
            | AssetKind::Tilemap
            | AssetKind::Image
            | AssetKind::Model
            | AssetKind::Sound
            | AssetKind::Font
    )
}

/// Whether the engine draws them.
fn is_drawn(name: &str, kind: AssetKind) -> bool {
    matches!(
        kind,
        AssetKind::Level
            | AssetKind::Prefab
            | AssetKind::Effect
            | AssetKind::Tilemap
            | AssetKind::Model
            | AssetKind::Material
    ) || name.to_ascii_lowercase().ends_with(".ktx2")
}

impl Thumbnails {
    /// The picture of asset `name`, once it is made.
    pub fn get(&mut self, ctx: &egui::Context, project: &Project, name: &str) -> Option<Picture> {
        let now = self.frame;
        match self.list.get_mut(name) {
            Some(Entry::Ready { picture, used }) => {
                *used = now;
                return Some(picture.clone());
            }
            Some(_) => return None,
            None => {}
        }
        let kind = project.kind(name);
        // A picture of several files shows whether one of them changed.
        let known = project.index.ready || matches!(kind, AssetKind::Image | AssetKind::Sound | AssetKind::Font);
        if !has_picture(kind) || self.reading >= AT_ONCE || !known {
            return None;
        }
        let broken = project.index.facts(name).is_some_and(|f| f.broken.is_some());
        if broken {
            self.list.insert(name.to_string(), Entry::Failed);
            return None;
        }
        let t = theme::of(ctx);
        let kept = kept_file(project, name, kind, t.mode);
        let background = t.raised;
        let drawn = is_drawn(name, kind);
        let file = project.file(name);
        self.reading += 1;
        self.list.insert(name.to_string(), Entry::Making);
        let (send, name, ctx) = (self.send.clone(), name.to_string(), ctx.clone());
        let read = move || {
            let old = kept.as_deref().and_then(open_kept);
            let answer = match old {
                Some(made) => Answer::Made(made),
                None if drawn => {
                    let [r, g, b, _] = background.to_array().map(|c| f32::from(c) / 255.0);
                    Answer::Draw(Ask {
                        name: name.clone(),
                        kind,
                        background: ponko::prelude::Color::rgb(r, g, b),
                        side: SIDE,
                    })
                }
                None => match make(&name, kind, &file) {
                    Some(made) => {
                        // What is quick to read again isn't kept.
                        if made.size[0].max(made.size[1]) > SIDE * 4 || kind == AssetKind::Sound {
                            keep(kept.as_deref(), &made);
                        }
                        Answer::Made(made)
                    }
                    None => Answer::Nothing,
                },
            };
            let _ = send.send((name, answer));
            ctx.request_repaint();
        };
        if std::thread::Builder::new().name("picture".into()).spawn(read).is_err() {
            self.reading -= 1;
        }
        None
    }

    /// Takes in what the threads made and draws a little; once a frame.
    pub fn work(&mut self, ctx: &egui::Context, gpu: Option<&Gpu>, project: &Project) {
        self.frame += 1;
        let mode = theme::of(ctx).mode;
        if mode != self.mode {
            // What the engine draws has the theme's colour behind it.
            self.mode = mode;
            self.list.retain(|name, _| !is_drawn(name, project.kind(name)));
        }
        while let Ok((name, answer)) = self.ready.try_recv() {
            self.reading -= 1;
            match answer {
                Answer::Made(made) => self.put(ctx, name, &made),
                Answer::Nothing => drop(self.list.insert(name, Entry::Failed)),
                Answer::Draw(ask) => {
                    if let Some(file) = kept_file(project, &name, ask.kind, mode) {
                        self.keep.insert(name, file);
                    }
                    self.studio.ask(ask);
                }
            }
        }
        if !self.studio.is_busy() {
            return;
        }
        ctx.request_repaint();
        let Some((ask, shot)) = gpu.and_then(|gpu| self.studio.work(gpu, &project.assets_folder())) else {
            return;
        };
        let file = self.keep.remove(&ask.name);
        match shot {
            Ok(image) => {
                let made = Made {
                    size: [ask.side; 2],
                    image,
                    mask: false,
                };
                self.put(ctx, ask.name, &made);
                std::thread::spawn(move || keep(file.as_deref(), &made));
            }
            Err(_) => drop(self.list.insert(ask.name, Entry::Failed)),
        }
    }

    fn put(&mut self, ctx: &egui::Context, name: String, made: &Made) {
        if self.list.len() > KEPT {
            let mut used: Vec<u64> = self.list.values().map(used).collect();
            used.sort_unstable();
            let old = used[used.len() / 4].min(self.frame.saturating_sub(2));
            self.list
                .retain(|_, e| matches!(e, Entry::Making) || used_since(e, old));
        }
        // Pixel art stays sharp.
        let options = if made.size[0].max(made.size[1]) <= SIDE && !made.mask {
            TextureOptions::NEAREST
        } else {
            TextureOptions::LINEAR
        };
        let shape = [made.image.width() as usize, made.image.height() as usize];
        let pixels = ColorImage::from_rgba_unmultiplied(shape, &made.image);
        let picture = Picture {
            texture: ctx.load_texture(&name, pixels, options),
            size: made.size,
            mask: made.mask,
        };
        let used = self.frame;
        self.list.insert(name, Entry::Ready { picture, used });
    }

    /// Whether pictures are still being made.
    pub fn is_busy(&self) -> bool {
        self.reading > 0 || self.studio.is_busy()
    }

    /// Makes the pictures of `names` again when they are next asked for.
    pub fn forget<'n>(&mut self, names: impl IntoIterator<Item = &'n String>) {
        let mut any = false;
        for name in names {
            any = true;
            // One that is being made comes a moment too late; the next
            // change of the file gets it.
            if !matches!(self.list.get(name), Some(Entry::Making)) {
                self.list.remove(name);
            }
            if crate::index::is_gltf(name) {
                let of_it = |entry: &str| entry != name && crate::pieces::file(entry) == name;
                self.list
                    .retain(|entry, now| !of_it(entry) || matches!(now, Entry::Making));
            }
        }
        if any {
            self.studio.start_over();
        }
    }
}

const fn used(entry: &Entry) -> u64 {
    match entry {
        Entry::Ready { used, .. } => *used,
        Entry::Making | Entry::Failed => 0,
    }
}

fn used_since(entry: &Entry, frame: u64) -> bool {
    used(entry) > frame
}

/// Where the picture of `name` is kept: under a name that changes with the
/// file and with all it shows.
fn kept_file(project: &Project, name: &str, kind: AssetKind, mode: theme::Mode) -> Option<PathBuf> {
    let asset = project.asset(name)?;
    let mut key = format!("{VERSION} {name} {} {:?}", asset.size, asset.changed);
    // What is said of a file beside it, or of all files of its folder.
    let said = |key: &mut String, name: &str| {
        let folders = name.match_indices('/').map(|(at, _)| &name[..=at]);
        for folder in [""].into_iter().chain(folders) {
            if let Some(file) = project.asset(&format!("{folder}{}", ponko::import::FILE)) {
                key.push_str(&format!(" {} {:?}", file.size, file.changed));
            }
        }
    };
    said(&mut key, name);
    if is_drawn(name, kind) || kind == AssetKind::Terrain {
        key.push_str(&format!(" {mode:?}"));
        for part in project.index.made_of(name) {
            if let Some(part) = project.asset(&part) {
                key.push_str(&format!(" {} {} {:?}", part.name, part.size, part.changed));
                said(&mut key, &part.name);
            }
        }
    }
    let hash = settings::hash(key.as_bytes());
    let folder = project.root.join("target/ponko-editor/pictures");
    Some(folder.join(format!("{hash:016x}.png")))
}

/// A kept picture. Its first row of pixels says what else is known of it.
fn open_kept(file: &Path) -> Option<Made> {
    let image = image::open(file).ok()?.into_rgba8();
    let note = |x: u32| u32::from_le_bytes(image.get_pixel(x, 0).0);
    if image.width() < 4 || note(0) != 0xff_0f_0f_0f {
        return None;
    }
    let size = [note(1) & 0xff_ffff, note(2) & 0xff_ffff];
    let mask = note(3) & 1 == 1;
    let image = image::imageops::crop_imm(&image, 0, 1, image.width(), image.height() - 1).to_image();
    Some(Made { image, size, mask })
}

fn keep(file: Option<&Path>, made: &Made) {
    let Some(file) = file.filter(|_| made.image.width() >= 4) else {
        return;
    };
    let mut image = image::RgbaImage::new(made.image.width(), made.image.height() + 1);
    let notes = [0x0f_0f0f, made.size[0], made.size[1], u32::from(made.mask)];
    for (x, note) in notes.into_iter().enumerate() {
        image.put_pixel(x as u32, 0, image::Rgba((note | 0xff00_0000).to_le_bytes()));
    }
    image::imageops::replace(&mut image, &made.image, 0, 1);
    let mut bytes = std::io::Cursor::new(Vec::new());
    if image.write_to(&mut bytes, image::ImageFormat::Png).is_ok() {
        // Without it, the picture is made again next time.
        let _ = settings::write_bytes(file, &bytes.into_inner());
    }
}

fn make(name: &str, kind: AssetKind, file: &Path) -> Option<Made> {
    match kind {
        AssetKind::Image => {
            let built_in = shape(name);
            let mask = built_in.is_some();
            let image = built_in.or_else(|| open_image(file).ok())?;
            let size = [image.width(), image.height()];
            Some(Made {
                image: shrink(image),
                size,
                // White on white can't be seen.
                mask,
            })
        }
        AssetKind::Sound => {
            let sound = ponko::audio::SoundSamples::decode(std::fs::read(file).ok()?).ok()?;
            let image = wave(&peaks(&sound, 64));
            Some(Made {
                size: [image.width(), image.height()],
                image,
                mask: true,
            })
        }
        AssetKind::Font => {
            let image = letters(&std::fs::read(file).ok()?)?;
            Some(Made {
                size: [image.width(), image.height()],
                image,
                mask: true,
            })
        }
        AssetKind::Terrain => {
            let image = hills(file)?;
            Some(Made {
                size: [SIDE; 2],
                image,
                mask: false,
            })
        }
        _ => None,
    }
}

/// The image in `file`, whatever its ending says.
///
/// # Errors
/// Says what is wrong with it.
pub fn open_image(file: &Path) -> Result<image::RgbaImage, String> {
    let reader = image::ImageReader::open(file).and_then(image::ImageReader::with_guessed_format);
    let image = reader.map_err(|e| e.to_string())?.decode();
    Ok(image.map_err(|e| e.to_string())?.into_rgba8())
}

fn shrink(image: image::RgbaImage) -> image::RgbaImage {
    let size = [image.width(), image.height()];
    let longest = size[0].max(size[1]);
    if longest <= SIDE {
        return image;
    }
    let part = |side: u32| (side * SIDE / longest).max(1);
    image::imageops::thumbnail(&image, part(size[0]), part(size[1]))
}

/// How loud a sound is in each of `count` parts of it, 0 to 1.
pub fn peaks(sound: &ponko::audio::SoundSamples, count: usize) -> Vec<f32> {
    let each = sound.frames.len().div_ceil(count).max(1);
    let loudest = |part: &[[f32; 2]]| part.iter().flatten().fold(0.0f32, |most, s| most.max(s.abs()));
    let mut peaks: Vec<f32> = sound.frames.chunks(each).map(loudest).collect();
    peaks.resize(count, 0.0);
    // A quiet sound has a shape, too.
    let most = peaks.iter().copied().fold(0.0, f32::max).max(0.05);
    peaks.iter_mut().for_each(|p| *p = (*p / most).min(1.0));
    peaks
}

/// Round bars, as wide as the gaps between them.
fn wave(peaks: &[f32]) -> image::RgbaImage {
    let (bars, wide) = (24, 10);
    let height = 160u32;
    let each = peaks.len().div_ceil(bars);
    let of: Vec<f32> = peaks
        .chunks(each.max(1))
        .map(|p| p.iter().copied().fold(0.0, f32::max))
        .collect();
    image::RgbaImage::from_fn(of.len() as u32 * wide, height, |x, y| {
        let (bar, x) = (of[(x / wide) as usize], (x % wide) as f32 + 0.5);
        let radius = wide as f32 * 0.3;
        let half = (bar * (height as f32 / 2.0 - radius)).max(0.5);
        let across = x - wide as f32 / 2.0;
        let along = ((y as f32 + 0.5 - height as f32 / 2.0).abs() - half).max(0.0);
        let inside = (radius + 0.5 - across.hypot(along)).clamp(0.0, 1.0);
        image::Rgba([255, 255, 255, (inside * 255.0) as u8])
    })
}

/// "Aa" in a font, or the first letters it has.
fn letters(font: &[u8]) -> Option<image::RgbaImage> {
    let font = fontdue::Font::from_bytes(font, fontdue::FontSettings::default()).ok()?;
    if font.has_glyph('A') && font.has_glyph('a') {
        return write(&font, "Aa", 150.0);
    }
    let mut all: Vec<char> = font.chars().keys().copied().filter(|c| c.is_alphabetic()).collect();
    all.sort_unstable();
    write(&font, &all.iter().take(2).collect::<String>(), 150.0)
}

/// `text` in a font, as a mask; without the letters it doesn't have.
pub fn write(font: &fontdue::Font, text: &str, size: f32) -> Option<image::RgbaImage> {
    let mut glyphs = Vec::new();
    let mut x = 0.0f32;
    for c in text.chars().filter(|c| font.has_glyph(*c)) {
        let (about, pixels) = font.rasterize(c, size);
        glyphs.push((x + about.xmin as f32, about, pixels));
        x += about.advance_width;
    }
    let top = glyphs.iter().map(|(_, m, _)| m.ymin + m.height as i32).max()?;
    let bottom = glyphs.iter().map(|(_, m, _)| m.ymin).min()?;
    let left = glyphs.iter().map(|(x, ..)| *x as i32).min()?;
    let right = glyphs.iter().map(|(x, m, _)| *x as i32 + m.width as i32).max()?;
    let (width, height) = (
        (right - left).clamp(1, 4096) as u32,
        (top - bottom).clamp(1, 1024) as u32,
    );
    let mut image = image::RgbaImage::from_pixel(width, height, image::Rgba([255, 255, 255, 0]));
    for (x, about, pixels) in glyphs {
        for (i, alpha) in pixels.iter().enumerate() {
            let px = x as i32 - left + (i % about.width) as i32;
            let py = top - (about.ymin + about.height as i32) + (i / about.width) as i32;
            if let Some(pixel) = image.get_pixel_mut_checked(px.max(0) as u32, py.max(0) as u32) {
                pixel.0[3] = pixel.0[3].max(*alpha);
            }
        }
    }
    Some(image)
}

/// A terrain from above, lit from the top left.
fn hills(file: &Path) -> Option<image::RgbaImage> {
    let ground = crate::project::read_ground(file)?;
    let (size, heights) = (ground.size(), ground.heights());
    let low = heights.iter().copied().reduce(f32::min)?;
    let high = heights.iter().copied().reduce(f32::max)?.max(low + 1e-3);
    let steep = (high - low) / size;
    let w = heights.len().isqrt();
    let at = |x: f32, y: f32| {
        let height = ground.height_at(x.clamp(0.0, 1.0) * size, y.clamp(0.0, 1.0) * size);
        (height.unwrap_or(low) - low) / (high - low)
    };
    let step = (1.0 / SIDE as f32).max(0.5 / w as f32);
    Some(image::RgbaImage::from_fn(SIDE, SIDE, |px, py| {
        let (x, y) = (px as f32 / SIDE as f32, py as f32 / SIDE as f32);
        let height = at(x, y);
        let slope = |a: f32, b: f32| (a - b) * steep.max(0.15) / step;
        let light = slope(at(x + step, y), height) + slope(at(x, y + step), height);
        let light = (0.72 + light * 0.5).clamp(0.25, 1.15);
        let low = [96.0, 128.0, 88.0];
        let high = [214.0, 206.0, 184.0];
        let mix = |i: usize| ((low[i] + (high[i] - low[i]) * height) * light).clamp(0.0, 255.0) as u8;
        image::Rgba([mix(0), mix(1), mix(2), 255])
    }))
}

/// The engine's built-in textures, as plain as they are.
pub fn shape(name: &str) -> Option<image::RgbaImage> {
    let inside: fn(f32, f32) -> bool = match name {
        "shape:square" => |_, _| true,
        "shape:circle" => |x, y| x * x + y * y <= 1.0,
        "shape:triangle" => |x, y| x.abs() * 2.0 <= y + 1.0,
        _ => return None,
    };
    Some(image::RgbaImage::from_fn(128, 128, |x, y| {
        // Four samples a pixel for smooth edges.
        let covered = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)]
            .iter()
            .filter(|(dx, dy)| inside((x as f32 + dx) / 64.0 - 1.0, (y as f32 + dy) / 64.0 - 1.0))
            .count();
        image::Rgba([255, 255, 255, (covered * 63) as u8])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_picture_comes_back_as_it_was() {
        let file = settings::folder().unwrap().join("picture.png");
        let made = Made {
            image: image::RgbaImage::from_fn(8, 5, |x, y| image::Rgba([x as u8, y as u8, 7, 200])),
            size: [4000, 2500],
            mask: true,
        };
        keep(Some(&file), &made);
        let back = open_kept(&file).unwrap();
        assert_eq!((back.image, back.size, back.mask), (made.image, made.size, made.mask));
    }
}
