//! Pictures of the editor without a window: for looking at a change, and
//! for the guide. The interface runs as in a window, on input made here,
//! and is drawn into a texture.
//!
//! Steps are separated by `;`: `select:Crab`, `run:edit.duplicate`,
//! `add:Collider`, `type:grid`, `key:Shift+ArrowUp`, `click:800,300`,
//! `menu:800,300` (the right button), `drag:10,10>200,90`, `move:800,300`,
//! `wait` (until everything is loaded), `sleep:1.5`, `until:playing`,
//! `palette:words`, `new:my-game`, `theme:light`, `3d`, `2d`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use egui_wgpu::wgpu;

use crate::app::App;
use crate::editor::Request;
use crate::level_view;
use crate::palette::Palette;
use crate::runner::State;
use crate::settings::Settings;
use crate::stage::Gpu;
use crate::theme::{self, Mode};
use crate::view::Kind;

pub struct Options {
    pub file: PathBuf,
    /// In pixels.
    pub size: [u32; 2],
    pub scale: f32,
    pub steps: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            file: PathBuf::from("editor.png"),
            size: [1600, 1000],
            scale: 1.0,
            steps: String::new(),
        }
    }
}

struct Studio {
    ctx: egui::Context,
    app: App,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Arc<egui::mutex::RwLock<egui_wgpu::Renderer>>,
    size: [u32; 2],
    scale: f32,
    /// Frames drawn so far: the clock, so that animations end soon.
    frames: u32,
    events: Vec<Event>,
    pointer: Pos2,
    /// Where the interface knows it is.
    moved: Pos2,
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub fn take(options: &Options, project: Option<PathBuf>, open: Option<String>) -> Result<(), String> {
    let instance = wgpu::Instance::default();
    let wanted = wgpu::RequestAdapterOptions::default();
    let adapter = pollster::block_on(instance.request_adapter(&wanted)).map_err(|e| e.to_string())?;
    let descriptor = ponko::embed::device_descriptor(&adapter);
    let (device, queue) = pollster::block_on(adapter.request_device(&descriptor)).map_err(|e| e.to_string())?;
    let renderer = egui_wgpu::Renderer::new(&device, FORMAT, egui_wgpu::RendererOptions::default());
    let renderer = Arc::new(egui::mutex::RwLock::new(renderer));
    let gpu = Gpu::new(adapter, device.clone(), queue.clone(), renderer.clone());
    let ctx = egui::Context::default();
    let size = Vec2::new(options.size[0] as f32, options.size[1] as f32) / options.scale;
    let settings = Settings::load();
    let mut app = App::new(&ctx, Some(gpu), settings, size);
    app.editor.reads_components = false;
    let mut studio = Studio {
        ctx,
        app,
        device,
        queue,
        renderer,
        size: options.size,
        scale: options.scale,
        frames: 0,
        events: Vec::new(),
        pointer: Pos2::ZERO,
        moved: Pos2::new(-1.0, -1.0),
    };
    if let Some(project) = project {
        studio.app.editor.request(Request::OpenProject(project));
    }
    studio.frame(false)?;
    if let Some(open) = open {
        studio.app.editor.request(Request::Open(open));
    }
    studio.settle()?;
    for step in options.steps.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        studio.step(step)?;
    }
    studio.settle()?;
    let image = studio.frame(true)?.ok_or("nothing was drawn")?;
    studio.app.editor.runner.stop();
    if let Some(folder) = options.file.parent() {
        std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    }
    image.save(&options.file).map_err(|e| e.to_string())
}

fn point(text: &str) -> Result<Pos2, String> {
    let (x, y) = text.split_once(',').ok_or("a point is written 100,200")?;
    let number = |t: &str| t.trim().parse::<f32>().map_err(|e| format!("{t}: {e}"));
    Ok(Pos2::new(number(x)?, number(y)?))
}

impl Studio {
    fn step(&mut self, step: &str) -> Result<(), String> {
        let (what, with) = step.split_once(':').unwrap_or((step, ""));
        let editor = &mut self.app.editor;
        match what {
            "wait" => {}
            "run" => editor.run(with),
            "open" => editor.request(Request::Open(with.to_string())),
            "panel" => {
                let id = crate::panels::find(with).ok_or_else(|| format!("no panel {with}"))?.id;
                editor.request(Request::Panel(id));
            }
            "tool" => {
                let tools = crate::tools::all();
                let tool = tools.iter().find(|t| t.id == with);
                editor.tool = tool.ok_or_else(|| format!("no tool {with}"))?.id;
            }
            "select" => {
                let level = editor.level_mut().ok_or("no level is open")?;
                let named = |id: &u64| with.split(',').any(|name| level.doc.label(*id) == name);
                let ids: Vec<u64> = level.doc.ids().iter().copied().filter(named).collect();
                if ids.is_empty() {
                    return Err(format!("nothing is called {with}"));
                }
                level.selection.set(ids);
            }
            "palette" => editor.palette = Some(Palette::everything().typed(with)),
            "new" => editor.start.fill(with),
            "theme" => {
                let mode = if with == "light" { Mode::Light } else { Mode::Dark };
                editor.settings.theme = mode;
                theme::apply(&self.ctx, mode);
            }
            "2d" | "3d" => {
                let level = editor.level_mut().ok_or("no level is open")?;
                level.camera.kind = if what == "2d" { Kind::Flat } else { Kind::Solid };
            }
            "camera" => {
                // yaw, pitch and distance in 3D; zoom in 2D.
                let level = editor.level_mut().ok_or("no level is open")?;
                let numbers: Vec<f32> = with.split(',').filter_map(|n| n.trim().parse().ok()).collect();
                let pivot = level.camera.pivot();
                match numbers.as_slice() {
                    [yaw, pitch, distance] => {
                        (level.camera.yaw, level.camera.pitch, level.camera.distance) = (*yaw, *pitch, *distance);
                        level.camera.look_at(pivot);
                    }
                    [zoom] => level.camera.zoom = *zoom,
                    _ => return Err("camera:yaw,pitch,distance or camera:zoom".into()),
                }
            }
            "env" => {
                let (key, value) = with.split_once('=').ok_or("env:KEY=value")?;
                editor.runner.extra_env.push((key.to_string(), value.to_string()));
            }
            "type" => self.events.push(Event::Text(with.to_string())),
            "move" => self.pointer = point(with)?,
            "key" => {
                // `Escape`, `Shift+ArrowUp`, `Command+D`.
                let mut parts: Vec<&str> = with.split('+').collect();
                let name = parts.pop().unwrap_or("");
                let key = egui::Key::from_name(name).ok_or_else(|| format!("no key is called {name}"))?;
                let held = |name: &str| parts.contains(&name);
                let modifiers = Modifiers {
                    alt: held("Alt"),
                    ctrl: held("Ctrl"),
                    shift: held("Shift"),
                    mac_cmd: false,
                    command: held("Command"),
                };
                for pressed in [true, false] {
                    self.events.push(Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    });
                    self.frame(false)?;
                }
            }
            "add" => {
                // `*` for every component there is.
                let all = || editor.catalog.iter().map(|c| c.name.clone()).collect();
                let internal = |name: &String| crate::schema::INTERNAL.contains(&name.as_str());
                let names: Vec<String> = match with {
                    "*" => all(),
                    some => some.split(',').map(str::to_string).collect(),
                };
                for name in names.iter().filter(|name| !internal(name)) {
                    crate::palette::add_component(editor, name);
                }
            }
            "click" | "menu" => {
                self.pointer = point(with)?;
                self.frame(false)?;
                let button = if what == "menu" {
                    PointerButton::Secondary
                } else {
                    PointerButton::Primary
                };
                self.button(button, true)?;
                self.button(button, false)?;
            }
            "drag" => {
                let (from, to) = with.split_once('>').ok_or("drag:1,2>3,4")?;
                let (from, to) = (point(from)?, point(to)?);
                self.pointer = from;
                self.frame(false)?;
                self.button(PointerButton::Primary, true)?;
                for i in 1..=8 {
                    self.pointer = from + (to - from) * (i as f32 / 8.0);
                    self.frame(false)?;
                }
                self.button(PointerButton::Primary, false)?;
            }
            "sleep" => {
                let time: f32 = with.parse().map_err(|_| "sleep takes seconds")?;
                let end = Instant::now() + Duration::from_secs_f32(time);
                while Instant::now() < end {
                    self.frame(false)?;
                    std::thread::sleep(Duration::from_millis(30));
                }
            }
            "until" => {
                let end = Instant::now() + Duration::from_secs(900);
                loop {
                    self.frame(false)?;
                    let state = &self.app.editor.runner.state;
                    let there = match with {
                        "playing" => matches!(state, State::Running(game) if game.connected),
                        _ => *state == State::Idle,
                    };
                    if there {
                        break;
                    }
                    if Instant::now() > end || (with == "playing" && *state == State::Idle) {
                        let log = self.app.editor.log.lines().iter().rev().take(12);
                        let log: Vec<&str> = log.map(|l| l.text.as_str()).collect();
                        return Err(format!("it never came to {with}:\n{}", log.join("\n")));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            _ => return Err(format!("no step is called {what}")),
        }
        self.settle()
    }

    fn button(&mut self, button: PointerButton, pressed: bool) -> Result<(), String> {
        self.events.push(Event::PointerButton {
            pos: self.pointer,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
        self.frame(false).map(|_| ())
    }

    /// Draws frames until nothing is loading any more.
    fn settle(&mut self) -> Result<(), String> {
        let end = Instant::now() + Duration::from_secs(20);
        let mut still = 0;
        while still < 10 {
            self.frame(false)?;
            let editor = &self.app.editor;
            // One behind another tab waits until it is drawn again.
            let busy =
                editor.thumbnails.is_busy() || editor.level().is_some_and(|level| !level_view::is_settled(level.stage_now()));
            still = if busy { 0 } else { still + 1 };
            if busy {
                std::thread::sleep(Duration::from_millis(5));
            }
            if Instant::now() > end {
                let pictures = editor.thumbnails.is_busy();
                let assets = editor.level().and_then(|l| l.stage_now()?.progress());
                return Err(format!("something never stopped loading: pictures {pictures}, assets {assets:?}"));
            }
        }
        Ok(())
    }

    fn frame(&mut self, keep: bool) -> Result<Option<image::RgbaImage>, String> {
        self.frames += 1;
        let size = Vec2::new(self.size[0] as f32, self.size[1] as f32) / self.scale;
        let mut events = Vec::new();
        if self.moved != self.pointer {
            // Only then: hints wait for it to be still.
            self.moved = self.pointer;
            events.push(Event::PointerMoved(self.pointer));
        }
        events.append(&mut self.events);
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(f64::from(self.frames) / 20.0),
            events,
            focused: true,
            ..Default::default()
        };
        if let Some(viewport) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
            viewport.native_pixels_per_point = Some(self.scale);
        }
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| app.frame(ui));
        // The pipette asks for a picture of the window.
        let commands = output.viewport_output.values().flat_map(|v| &v.commands);
        let asked: Vec<_> = commands
            .filter_map(|command| match command {
                egui::ViewportCommand::Screenshot(callback) => Some(callback.clone()),
                _ => None,
            })
            .collect();
        let shown = keep || !asked.is_empty();
        let jobs = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: self.size,
            pixels_per_point: output.pixels_per_point,
        };
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let mut renderer = self.renderer.write();
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                renderer.update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        let mut image = None;
        if shown {
            let extra = renderer.update_buffers(&self.device, &self.queue, &mut encoder, &jobs, &screen);
            let extent = wgpu::Extent3d {
                width: self.size[0],
                height: self.size[1],
                depth_or_array_layers: 1,
            };
            let target = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("editor"),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = target.create_view(&wgpu::TextureViewDescriptor::default());
            {
                let mut pass = encoder
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("editor"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    })
                    .forget_lifetime();
                renderer.render(&mut pass, &jobs, &screen);
            }
            let row = (self.size[0] * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("editor"),
                size: u64::from(row) * u64::from(self.size[1]),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            encoder.copy_texture_to_buffer(
                target.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(row),
                        rows_per_image: None,
                    },
                },
                extent,
            );
            self.queue.submit(extra.into_iter().chain([encoder.finish()]));
            buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            self.device
                .poll(wgpu::PollType::wait_indefinitely())
                .map_err(|e| e.to_string())?;
            let bytes = buffer.slice(..).get_mapped_range().map_err(|e| e.to_string())?;
            let pixels = image::RgbaImage::from_fn(self.size[0], self.size[1], |x, y| {
                let at = (y * row + x * 4) as usize;
                image::Rgba([bytes[at], bytes[at + 1], bytes[at + 2], 255])
            });
            image = Some(pixels);
        } else {
            self.queue.submit([encoder.finish()]);
        }
        for id in &output.textures_delta.free {
            renderer.free_texture(id);
        }
        output.textures_delta.clear();
        if let Some(image) = image.as_ref().filter(|_| !asked.is_empty()) {
            let size = [image.width() as usize, image.height() as usize];
            let picture = Arc::new(egui::ColorImage::from_rgba_unmultiplied(size, image));
            for callback in asked {
                callback.complete(picture.clone());
            }
        }
        Ok(image)
    }
}
