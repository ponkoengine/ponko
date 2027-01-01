//! Draws pictures of models, prefabs, levels and tilemaps: the engine shows
//! each on a stage of its own, one after the other, a step in every frame
//! of the window.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use egui_wgpu::wgpu;
use ponko::prelude::*;
use serde_json::json;

use crate::document::{Document, Entity, Id};
use crate::effects::player;
use crate::mood::LOOK;
use crate::options::Options;
use crate::project::AssetKind;
use crate::stage::{Gpu, Look, Place, Stage};
use crate::view::{self, Camera, Kind};

/// The most pictures one engine draws: it keeps the images and models it
/// has loaded.
const PER_STAGE: u32 = 40;
/// Something that takes longer than this many seconds has no picture.
const PATIENCE: f32 = 20.0;

/// What to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub name: String,
    pub kind: AssetKind,
    /// Behind it.
    pub background: Color,
    /// In pixels.
    pub side: u32,
}

enum Step {
    /// Its files are loading.
    Loading,
    /// The camera is set; so many frames are still to be drawn.
    Drawing(u32),
    Copying(wgpu::Buffer, Receiver<bool>),
}

struct Job {
    ask: Ask,
    step: Step,
    since: Instant,
    camera: Camera,
    /// It came out too dark: it gets more light.
    lamp: bool,
    /// A tilemap: what the engine made for it, and its size.
    map: Option<(ponko::prelude::Entity, Vec2)>,
}

#[derive(Default)]
pub struct Studio {
    stage: Option<Stage>,
    /// What is on the stage.
    doc: Document,
    drawn: u32,
    job: Option<Job>,
    waiting: Vec<Ask>,
}

/// What came out of an [`Ask`].
pub type Shot = (Ask, Result<image::RgbaImage, String>);

impl Studio {
    /// Asks for a picture. The last one asked for is drawn first: it is
    /// what someone looks at now.
    pub fn ask(&mut self, ask: Ask) {
        self.waiting.push(ask);
    }

    pub fn is_busy(&self) -> bool {
        self.job.is_some() || !self.waiting.is_empty()
    }

    /// Forgets the files it has loaded: one of them has changed.
    pub fn start_over(&mut self) {
        self.stage = None;
        self.waiting.extend(self.job.take().map(|job| job.ask));
    }

    /// Does the next bit of work; what is finished with it.
    pub fn work(&mut self, gpu: &Gpu, assets: &Path) -> Option<Shot> {
        if self.job.is_none() {
            let ask = self.waiting.pop()?;
            if self.drawn >= PER_STAGE {
                self.stage = None;
            }
            if let Err(error) = self.begin(gpu, assets, &ask) {
                self.clear();
                return Some((ask, Err(error)));
            }
        }
        let done = self.go_on(gpu)?;
        let ask = self.job.take()?.ask;
        self.drawn += 1;
        self.clear();
        Some((ask, done))
    }

    fn begin(&mut self, gpu: &Gpu, assets: &Path, ask: &Ask) -> Result<(), String> {
        if self.stage.is_none() {
            self.stage = Some(Stage::new(gpu, Some(assets))?);
            self.drawn = 0;
        }
        let stage = self.stage.as_mut().ok_or("no stage")?;
        let mut doc = Document::new();
        let map = put_on(stage, assets, &ask.name, ask.kind, &mut doc)?;
        let solid = is_solid(&doc);
        self.doc = doc;
        self.job = Some(Job {
            ask: ask.clone(),
            step: Step::Loading,
            since: Instant::now(),
            lamp: false,
            camera: camera(solid, ask.kind == AssetKind::Terrain),
            map,
        });
        Ok(())
    }

    fn go_on(&mut self, gpu: &Gpu) -> Option<Result<image::RgbaImage, String>> {
        let (Some(stage), Some(job)) = (&mut self.stage, &mut self.job) else {
            return Some(Err("no stage".into()));
        };
        if job.since.elapsed().as_secs_f32() > PATIENCE {
            return Some(Err("it takes too long to load".into()));
        }
        let side = job.ask.side;
        if let Step::Copying(buffer, there) = &job.step {
            let _ = gpu.device.poll(wgpu::PollType::Poll);
            return match there.try_recv() {
                Ok(true) => {
                    let picture = read(buffer, side);
                    let is_room = job.ask.kind == AssetKind::Level && job.camera.kind == Kind::Solid;
                    let dim = is_room && !job.lamp && picture.as_ref().is_ok_and(is_dim);
                    if dim {
                        (job.lamp, job.step) = (true, Step::Drawing(3));
                        return None;
                    }
                    Some(picture)
                }
                Ok(false) => Some(Err("the graphics card didn't give the picture".into())),
                Err(_) => None,
            };
        }
        stage.sync(&mut self.doc, &crate::ids::Ids::default());
        let look = Look {
            inset: None,
            background: job.ask.background,
            night: crate::effects::is_effect(&self.doc),
            lamp: job.lamp,
            options: Options {
                grid: false,
                ..Options::default()
            },
            line: Color::WHITE,
            axes: [Color::WHITE; 3],
        };
        stage.draw(&job.camera, [side, side], 1.0, &look, Vec::new());
        match &mut job.step {
            Step::Loading if stage.progress().is_none() => {
                player::stand_still(stage);
                let size = Vec2::splat(side as f32);
                let seen = match job.map {
                    Some((_, map)) => {
                        fit_flat(&mut job.camera, Vec2::ZERO, map, size);
                        true
                    }
                    None => {
                        fit(&mut job.camera, stage, self.doc.ids(), size)
                            || fit_particles(&mut job.camera, stage, self.doc.ids(), size)
                    }
                };
                if !seen {
                    return Some(Err("nothing in it can be seen".into()));
                }
                if job.ask.kind == AssetKind::Level && job.camera.kind == Kind::Solid {
                    // Nearer, once the roof is off.
                    stage.see_inside(Some(job.camera.eye()), &[], false);
                    fit(&mut job.camera, stage, self.doc.ids(), size);
                    stage.see_inside(Some(job.camera.eye()), &[], false);
                }
                job.step = Step::Drawing(3);
            }
            Step::Drawing(0) => {
                let Some(picture) = stage.picture_drawn() else {
                    return Some(Err("nothing was drawn".into()));
                };
                let (buffer, there) = copy(gpu, picture, side);
                job.step = Step::Copying(buffer, there);
            }
            Step::Drawing(left) => {
                *left -= 1;
                stage.go_on(0.0);
            }
            Step::Loading | Step::Copying(..) => {}
        }
        None
    }

    /// Takes everything off the stage.
    fn clear(&mut self) {
        let map = self.job.take().and_then(|job| job.map);
        let Some(stage) = &mut self.stage else { return };
        if let Some((root, _)) = map {
            stage.engine().despawn_level(root);
        }
        let ids = self.doc.ids().to_vec();
        stage.see_inside(None, &[], false);
        self.doc.edit("Clear", |tx| {
            tx.despawn(&ids);
            // Else the next level with the same look had what `put_on` sets.
            tx.set_resource(LOOK, None);
        });
        stage.sync(&mut self.doc, &crate::ids::Ids::default());
    }
}

/// Whether hardly anything can be made out in the picture of a level.
fn is_dim(picture: &image::RgbaImage) -> bool {
    // Around the level is the background, as in the corner.
    let around = picture.get_pixel(0, 0).0;
    let light = |p: &image::Rgba<u8>| p.0[..3].iter().map(|c| u64::from(*c)).sum::<u64>() / 3;
    let level = picture
        .pixels()
        .filter(|p| p.0.iter().zip(around).any(|(a, b)| a.abs_diff(b) > 4));
    let (sum, count) = level.fold((0, 0), |(sum, count), p| (sum + light(p), count + 1));
    sum < 55 * count
}

/// From the side and a little above, in 3D: more so for a ground.
pub fn camera(solid: bool, ground: bool) -> Camera {
    Camera {
        kind: if solid { Kind::Solid } else { Kind::Flat },
        yaw: 0.66,
        pitch: if ground { -0.8 } else { -0.42 },
        ..Camera::default()
    }
}

/// Puts file `name` on an empty stage, as a document or, for a tilemap,
/// what the engine makes of it with its size.
///
/// # Errors
/// Says what is wrong with the file.
pub fn put_on(
    stage: &mut Stage,
    assets: &Path,
    name: &str,
    kind: AssetKind,
    doc: &mut Document,
) -> Result<Option<(ponko::prelude::Entity, Vec2)>, String> {
    // The colour behind it is the theme's.
    let scene = &mut stage.engine().scene3d;
    scene.sky.atmosphere = false;
    // A ground without layers is white: its slopes would hardly show.
    scene.post.exposure = if kind == AssetKind::Terrain { -1.2 } else { 0.0 };
    let show = |doc: &mut Document, entity: Entity| {
        doc.edit("Show", |tx| tx.spawn(entity));
    };
    match kind {
        AssetKind::Tilemap => {
            let ctx = stage.engine();
            let options = ponko::tilemap::LevelOptions::default();
            let level = ctx.assets.load_level(name, &options).map_err(|e| e.to_string())?;
            let root = ctx.spawn_level(name, Vec2::ZERO).map_err(|e| e.to_string())?;
            return Ok(Some((root, level.size.as_vec2() * level.cell_size)));
        }
        AssetKind::Level => {
            let file = inside(assets, name).ok_or("it is outside of the assets folder")?;
            let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
            *doc = Document::parse(&text)?;
        }
        AssetKind::Prefab | AssetKind::Effect => {
            let link = stage
                .link_for(name, Place::Solid(Vec3::ZERO))
                .or_else(|| stage.link_for(name, Place::Flat(Vec2::ZERO)));
            show(doc, link.ok_or("its root has no place")?);
        }
        AssetKind::Image => {
            let sprite = json!({ "Transform2D": {}, "Sprite": { "texture": name } });
            show(doc, Entity::new(sprite));
        }
        AssetKind::Material if inside(assets, name).is_some_and(|f| is_for_sprites(&f)) => {
            let sprite = json!({
                "Transform2D": {},
                "Sprite": { "texture": "shape:square" },
                "SpriteMaterial": { "file": name },
            });
            show(doc, Entity::new(sprite));
        }
        AssetKind::Material => {
            let ball = json!({
                "Transform3D": {},
                "Model": { "mesh": "shape:sphere" },
                "ModelMaterial": { "file": name },
            });
            show(doc, Entity::new(ball));
        }
        AssetKind::Terrain => {
            let terrain = json!({ "Transform3D": {}, "TerrainFile": { "path": name } });
            show(doc, Entity::new(terrain));
        }
        AssetKind::Model => {
            let model = json!({ "Transform3D": {}, "Model": { "mesh": name } });
            show(doc, Entity::new(model));
        }
        AssetKind::Skeleton => {
            let figure = json!({ "Transform2D": {}, "Skeleton2D": { "file": name } });
            show(doc, Entity::new(figure));
        }
        _ => return Err(format!("{} can't be put on a stage", kind.name())),
    }
    Ok(None)
}

/// Whether the material in `file` has a shader for sprites: its own, or that
/// of the one it is based on.
pub fn is_for_sprites(file: &Path) -> bool {
    let mut file = file.to_path_buf();
    // One based on itself comes to no end.
    for _ in 0..8 {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let Ok((material, _)) = ponko::assets::MaterialFile::parse(&text) else {
            return false;
        };
        let beside = |name: String| file.with_file_name("").join(name);
        if let Some(shader) = material.shader {
            let shader = std::fs::read_to_string(beside(shader)).unwrap_or_default();
            return shader.contains("SpritePixel");
        }
        let Some(other) = material.based_on else { return false };
        file = beside(other);
    }
    false
}

pub fn is_solid(doc: &Document) -> bool {
    doc.ids().iter().any(|&id| doc.component(id, "Transform3D").is_some())
}

/// Points `camera` at the particles on `stage`; whether there are any.
pub fn fit_particles(camera: &mut Camera, stage: &mut Stage, ids: &[Id], size: Vec2) -> bool {
    let Some([min, max]) = player::reach(stage, ids) else {
        return false;
    };
    if camera.kind == Kind::Flat {
        fit_flat(camera, min.truncate(), max.truncate(), size);
    } else {
        camera.frame(min, max, size);
    }
    true
}

/// The file of asset `name`, if that stays in the folder.
pub fn inside(assets: &Path, name: &str) -> Option<PathBuf> {
    let path = Path::new(name);
    let plain = path
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)));
    plain.then(|| assets.join(path))
}

/// A model with more corners than this is framed by its box.
const EXACT: usize = 20_000;

/// Points `camera` at everything of `ids` that is drawn; whether anything
/// is.
pub fn fit(camera: &mut Camera, stage: &Stage, ids: &[Id], size: Vec2) -> bool {
    let spots = || stage.shown(ids.iter().copied());
    if camera.kind == Kind::Flat {
        let quads = spots().filter_map(|s| s.quad.as_ref()).map(|q| q.bounds());
        let Some([min, max]) = quads.reduce(|[a, b], [c, d]| [a.min(c), b.max(d)]) else {
            return false;
        };
        fit_flat(camera, min, max, size);
        return true;
    }
    let bodies: Vec<_> = spots().filter_map(|s| s.body.as_ref()).collect();
    // A ground much larger than all the rest doesn't count.
    let mut reach: Vec<f32> = bodies.iter().map(|b| b.radius).collect();
    reach.sort_by(f32::total_cmp);
    let usual = reach.get(reach.len() / 2).copied().unwrap_or(1.0) * 12.0;
    let corners: Vec<Vec3> = bodies
        .iter()
        .filter(|b| b.radius <= usual)
        .flat_map(|b| {
            // A ball is much smaller than the box around it.
            if b.shape.corner_count() <= EXACT {
                b.shape.corners(&b.at).collect()
            } else {
                b.shape.box_corners(&b.at).to_vec()
            }
        })
        .collect();
    let Some(min) = corners.iter().copied().reduce(Vec3::min) else {
        return false;
    };
    let max = corners.iter().copied().fold(min, Vec3::max);
    camera.look_at((min + max) / 2.0);
    let radius = (max - min).length().max(1e-3) / 2.0;
    camera.distance = radius * 2.6;
    camera.look_at((min + max) / 2.0);
    // As near as all corners stay in the picture.
    let half = view::half_view() * 0.92;
    let (turn, pivot) = (camera.rotation().inverse(), camera.pivot());
    let mut near = radius * 0.02;
    for corner in &corners {
        let at = turn * (*corner - pivot);
        near = near.max(at.x.abs().max(at.y.abs()) / half + at.z);
    }
    camera.distance = near;
    camera.look_at(pivot);
    true
}

pub fn fit_flat(camera: &mut Camera, min: Vec2, max: Vec2, size: Vec2) {
    let extent = (max - min).max(Vec2::splat(1e-3));
    camera.zoom = (size * 0.92 / extent).min_element();
    camera.center = (min + max) / 2.0;
}

/// Asks the graphics card for a picture; the receiver hears when it is
/// there.
fn copy(gpu: &Gpu, picture: &wgpu::Texture, side: u32) -> (wgpu::Buffer, Receiver<bool>) {
    let row = (side * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("picture"),
        size: u64::from(row) * u64::from(side),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        picture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit([encoder.finish()]);
    let (send, there) = channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |done| {
        let _ = send.send(done.is_ok());
    });
    (buffer, there)
}

fn read(buffer: &wgpu::Buffer, side: u32) -> Result<image::RgbaImage, String> {
    let row = (side * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let bytes = buffer.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
    Ok(image::RgbaImage::from_fn(side, side, |x, y| {
        let at = (y * row + x * 4) as usize;
        image::Rgba([bytes[at], bytes[at + 1], bytes[at + 2], 255])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A room of cubes, closed on all sides, with a red floor.
    fn cellar(lamp: bool) -> String {
        let part = |id: u64, at: [f32; 3], size: [f32; 3], color: &str| {
            json!({ "entity": id, "components": {
                "Transform3D": { "position": at, "scale": size },
                "Model": { "mesh": "shape:cube" },
                "ModelMaterial": { "texture": color },
            } })
        };
        let mut all = vec![
            part(1, [0.0, -0.1, 0.0], [8.0, 0.2, 6.0], "red.png"),
            part(2, [0.0, 3.1, 0.0], [8.0, 0.2, 6.0], "blue.png"),
            part(3, [3.9, 1.5, 0.0], [0.2, 3.0, 6.0], "blue.png"),
            part(4, [-3.9, 1.5, 0.0], [0.2, 3.0, 6.0], "blue.png"),
            part(5, [0.0, 1.5, 2.9], [7.6, 3.0, 0.2], "blue.png"),
            part(6, [0.0, 1.5, -2.9], [7.6, 3.0, 0.2], "blue.png"),
        ];
        if lamp {
            let lamp = json!({ "Transform3D": { "position": [0.0, 2.0, 0.0] }, "PointLight3D": { "range": 9.0 } });
            all.push(json!({ "entity": 7, "components": lamp }));
        }
        json!({ "format": "ponko-world", "version": 1, "entities": all }).to_string()
    }

    #[test]
    fn the_picture_of_a_closed_room_shows_what_is_in_it() {
        let Ok(gpu) = crate::random::gpu() else {
            eprintln!("skipped: there is no graphics card");
            return;
        };
        let assets = crate::settings::folder().unwrap().join("rooms");
        std::fs::create_dir_all(&assets).unwrap();
        for (name, color) in [("red.png", [255, 40, 40]), ("blue.png", [40, 40, 255])] {
            let picture = image::RgbImage::from_pixel(4, 4, image::Rgb(color));
            picture.save(assets.join(name)).unwrap();
        }
        let mut studio = Studio::default();
        for (name, lamp) in [("lit.json", true), ("dark.json", false)] {
            std::fs::write(assets.join(name), cellar(lamp)).unwrap();
            studio.ask(Ask {
                name: name.into(),
                kind: AssetKind::Level,
                background: Color::rgb(0.1, 0.1, 0.1),
                side: 64,
            });
        }
        let mut done = 0;
        while studio.is_busy() {
            let Some((ask, picture)) = studio.work(gpu, &assets) else {
                std::thread::sleep(std::time::Duration::from_millis(2));
                continue;
            };
            done += 1;
            let picture = picture.unwrap();
            let red = |p: &&image::Rgba<u8>| p.0[0] > 60 && p.0[0] / 2 > p.0[2];
            let floor = picture.pixels().filter(red).count();
            assert!(floor > 64 * 64 / 12, "{}: {floor} pixels of the floor", ask.name);
            assert!(!is_dim(&picture), "{}", ask.name);
        }
        assert_eq!(done, 2);
    }
}
