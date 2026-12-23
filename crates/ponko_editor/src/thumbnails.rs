//! Small pictures of images, read and shrunk by threads.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions, Vec2};

/// The longer side of a small picture, in pixels.
const SIDE: u32 = 160;
/// The most read at a time.
const AT_ONCE: usize = 4;

/// An image as shown: the picture, and the size of the whole image.
#[derive(Clone)]
pub struct Picture {
    pub texture: TextureHandle,
    pub size: [u32; 2],
}

impl Picture {
    /// Its size when made to fit in `room`, never enlarged past `most`.
    pub fn fit(&self, room: Vec2, most: f32) -> Vec2 {
        let size = Vec2::new(self.size[0] as f32, self.size[1] as f32).max(Vec2::splat(1.0));
        size * (room / size).min_elem().min(most)
    }
}

enum Entry {
    Reading,
    Ready(Picture),
    Failed,
}

type Read = (String, Option<(ColorImage, [u32; 2])>);

/// The pictures of a project's images by asset name.
pub struct Thumbnails {
    list: HashMap<String, Entry>,
    send: Sender<Read>,
    ready: Receiver<Read>,
    reading: usize,
}

impl Default for Thumbnails {
    fn default() -> Self {
        let (send, ready) = channel();
        Self {
            list: HashMap::new(),
            send,
            ready,
            reading: 0,
        }
    }
}

impl Thumbnails {
    /// The picture of asset `name` in `file`, once it is read.
    pub fn get(&mut self, ctx: &egui::Context, name: &str, file: PathBuf) -> Option<Picture> {
        for (name, image) in self.ready.try_iter() {
            self.reading -= 1;
            let entry = match image {
                Some((image, size)) => {
                    // Pixel art stays sharp.
                    let options = if size[0].max(size[1]) <= SIDE {
                        TextureOptions::NEAREST
                    } else {
                        TextureOptions::LINEAR
                    };
                    let texture = ctx.load_texture(&name, image, options);
                    Entry::Ready(Picture { texture, size })
                }
                None => Entry::Failed,
            };
            self.list.insert(name, entry);
        }
        match self.list.get(name) {
            Some(Entry::Ready(picture)) => return Some(picture.clone()),
            Some(_) => return None,
            None => {}
        }
        if self.reading < AT_ONCE {
            self.reading += 1;
            self.list.insert(name.to_string(), Entry::Reading);
            let (send, name, ctx) = (self.send.clone(), name.to_string(), ctx.clone());
            let read = move || {
                let image = read(&file);
                let _ = send.send((name, image));
                ctx.request_repaint();
            };
            if std::thread::Builder::new().name("picture".into()).spawn(read).is_err() {
                self.reading -= 1;
            }
        }
        None
    }

    /// Whether pictures are still being read.
    pub fn is_busy(&self) -> bool {
        self.reading > 0
    }

    /// Reads `name` again when it is next asked for.
    pub fn forget(&mut self, name: &str) {
        self.list.remove(name);
    }
}

fn read(file: &std::path::Path) -> Option<(ColorImage, [u32; 2])> {
    // Shapes of the engine have no file; they are drawn from theirs.
    let image = if let Some(name) = file
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| n.starts_with("shape:"))
    {
        shape(name)?
    } else {
        image::open(file).ok()?.into_rgba8()
    };
    let size = [image.width(), image.height()];
    let longest = size[0].max(size[1]);
    let image = if longest > SIDE {
        let part = |side: u32| (side * SIDE / longest).max(1);
        image::imageops::thumbnail(&image, part(size[0]), part(size[1]))
    } else {
        image
    };
    let shown = [image.width() as usize, image.height() as usize];
    Some((ColorImage::from_rgba_unmultiplied(shown, &image), size))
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
