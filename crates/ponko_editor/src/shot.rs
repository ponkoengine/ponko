//! Pictures of the editor without a window: for looking at a change, and
//! for the guide. The interface runs as in a window, on input made here,
//! and is drawn into a texture.
//!
//! Steps are separated by `;`: `select:Crab`, `run:edit.duplicate`,
//! `add:Collider` (or `add:*` for every component),
//! `type:grid`, `key:F`, `down:V` and `up:V`, `hold:shift alt` (and `hold:`
//! for none),
//! `click:800,300`, `double:800,300`, `right:800,300`, `move:800,300`,
//! `scroll:0,-300`, `drag:10,10>200,90` (or `press` and `release` to stay in the middle),
//! `camera:0.5,-0.8,45` (yaw, pitch and distance, in radians and metres; a
//! negative pitch looks down; in 2D the zoom),
//! `wait` (until everything is loaded), `sleep:1.5`, `until:playing`,
//! `until:shown` (the game, in here), `until:building`, `until:idle`,
//! `preview:props/barrel.glb`, `hover:/tmp/a.png,/tmp/b.ogg@800,300` (files
//! from outside over that place) and `drop:` alike,
//! `effect:1.5` (the particles then, standing still),
//! `paste` (what was copied, or `paste:text`), `monkey:17,500` (500 things at
//! random, see `shot/monkey.rs`),
//! `shot:other.png` (one more picture, of how it is now),
//! `palette:words`, `new:my-game`, `theme:light`, `3d`, `2d`, `quit` (writes
//! down what closing the window would, for the next picture).
//!
//! `bench:still` (or `pan`, `zoom`, `hover`, `scroll`, `type:crab`,
//! `drag:10,10>200,90`) says how long a frame takes, `bench:game` how fast
//! the pictures of the running game come, `idle` whether a still
//! window asks for frames, and `where` what undo would take back and where
//! the selection is.

mod monkey;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use egui_wgpu::wgpu;

use crate::app::App;
use crate::editor::Request;
use crate::level_view;
use crate::palette::Palette;
use crate::settings::Settings;
use crate::stage::Gpu;
use crate::theme::{self, Mode};
use crate::transform;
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
    /// Files from outside over the window, and let go there.
    held: Vec<PathBuf>,
    dropped: Vec<PathBuf>,
    pointer: Pos2,
    /// The left button is held, by `press`.
    is_down: bool,
    /// Where the interface last heard it is.
    pointed: Option<Pos2>,
    modifiers: Modifiers,
    /// The text that was copied last.
    copied: String,
    /// How long the last frame took, drawing the level included.
    took: Duration,
    /// When the last frame wants to be followed by another.
    again: Duration,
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
    let gpu = Gpu::new(adapter, device.clone(), queue.clone(), renderer.clone(), FORMAT);
    let ctx = egui::Context::default();
    // As the window has it.
    ctx.add_font_provider(Arc::new(egui_system_font_provider::SystemFontProvider::new()));
    let size = Vec2::new(options.size[0] as f32, options.size[1] as f32) / options.scale;
    let settings = Settings::load();
    let mut app = App::new(&ctx, Some(gpu), settings, size);
    app.editor.builds_ahead = false;
    app.editor.opens_programs = false;
    app.editor.outside = crate::outside::Outside::from_env();
    crate::trash::ASIDE.store(true, std::sync::atomic::Ordering::Relaxed);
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
        held: Vec::new(),
        dropped: Vec::new(),
        pointer: Pos2::ZERO,
        is_down: false,
        pointed: None,
        modifiers: Modifiers::NONE,
        copied: String::new(),
        took: Duration::ZERO,
        again: Duration::MAX,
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
    studio.write(&options.file)?;
    studio.app.editor.runner.close();
    Ok(())
}

fn point(text: &str) -> Result<Pos2, String> {
    let (x, y) = text.split_once(',').ok_or("a point is written 100,200")?;
    let number = |t: &str| t.trim().parse::<f32>().map_err(|e| format!("{t}: {e}"));
    Ok(Pos2::new(number(x)?, number(y)?))
}

/// A file let go over the window.
#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

fn hovered(file: &std::path::Path) -> egui::HoveredFile {
    egui::HoveredFile {
        path: Some(file.to_path_buf()),
        ..Default::default()
    }
}

impl Studio {
    /// Writes a picture of how it is now.
    fn write(&mut self, file: &std::path::Path) -> Result<(), String> {
        let image = self.frame(true)?.ok_or("nothing was drawn")?;
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        image.save(file).map_err(|e| e.to_string())
    }

    fn step(&mut self, step: &str) -> Result<(), String> {
        let (what, with) = step.split_once(':').unwrap_or((step, ""));
        let editor = &mut self.app.editor;
        match what {
            "wait" => {}
            "quit" => self.app.remember(),
            "run" if crate::commands::find(with).is_none() => return Err(format!("no command {with}")),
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
            "preview" => editor.request(Request::Preview(with.to_string())),
            // Files from outside, held over the window or let go there.
            "hover" | "drop" => {
                let (files, at) = with.rsplit_once('@').ok_or("drop:a.png,b.png@100,200")?;
                self.pointer = point(at)?;
                let files = || files.split(',').map(PathBuf::from);
                self.held = files().collect();
                self.frame(false)?;
                self.frame(false)?;
                if what == "drop" {
                    self.held.clear();
                    self.dropped = files().collect();
                }
            }
            "new" => editor.start.fill(with),
            // The particles at a moment, in seconds.
            "effect" => {
                let level = editor.level_mut().ok_or("no level is open")?;
                let at: f32 = with.parse().map_err(|_| "effect takes seconds")?;
                level.effects.length = level.effects.length.max(at);
                level.effects.seek(at);
            }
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
            "paste" if with.is_empty() => self.events.push(Event::Paste(self.copied.clone())),
            "paste" => self
                .events
                .push(Event::Paste(with.replace("\\t", "\t").replace("\\n", "\n"))),
            "move" => self.pointer = point(with)?,
            "key" => {
                let key = egui::Key::from_name(with).ok_or_else(|| format!("no key {with}"))?;
                for pressed in [true, false] {
                    self.events.push(Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: self.modifiers,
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
                    crate::palette::add_component(editor, name, None);
                }
            }
            "scroll" => self.events.push(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: point(with)?.to_vec2(),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: self.modifiers,
            }),
            "down" | "up" => self.events.push(Event::Key {
                key: egui::Key::from_name(with).ok_or_else(|| format!("no key {with}"))?,
                physical_key: None,
                pressed: what == "down",
                repeat: false,
                modifiers: self.modifiers,
            }),
            "where" => {
                let level = editor.level().ok_or("no level is open")?;
                println!("undo: {}", level.doc.undo_label().unwrap_or("nothing"));
                for &id in level.selection.ids().iter().take(20) {
                    let flat = transform::world_2d(&level.doc, id).map(|at| transform::write_2d(&at));
                    let solid = transform::world_3d(&level.doc, id).map(|at| transform::write_3d(&at));
                    let at = flat.or(solid).unwrap_or_default();
                    println!("{id} {}: {at}", level.doc.label(id));
                }
            }
            "hold" => {
                let held = |name: &str| with.split(' ').any(|w| w == name);
                self.modifiers = Modifiers {
                    alt: held("alt"),
                    shift: held("shift"),
                    command: held("command"),
                    ..Modifiers::NONE
                };
                self.events.push(Event::ModifiersChanged(self.modifiers));
            }
            "click" | "double" | "right" => {
                self.pointer = point(with)?;
                self.frame(false)?;
                let button = if what == "right" {
                    PointerButton::Secondary
                } else {
                    PointerButton::Primary
                };
                for _ in 0..if what == "double" { 2 } else { 1 } {
                    self.press(button, true)?;
                    self.press(button, false)?;
                }
            }
            "press" => {
                let (from, to) = with.split_once('>').ok_or("press:1,2>3,4")?;
                self.pull(point(from)?, point(to)?)?;
            }
            "release" => self.button(false)?,
            "drag" => {
                let (from, to) = with.split_once('>').ok_or("drag:1,2>3,4")?;
                self.pull(point(from)?, point(to)?)?;
                self.button(false)?;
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
                    let runner = &self.app.editor.runner;
                    let idle = !runner.is_playing() && runner.building().is_none() && !self.app.editor.elsewhere.wanted;
                    let there = match with {
                        "playing" => runner.game().is_some_and(|game| game.connected),
                        "shown" => {
                            let games = &self.app.editor.game.games;
                            !games.is_empty() && games.iter().all(|shown| shown.size().is_some())
                        }
                        "building" => runner.building().is_some_and(|b| b.parts.is_some()),
                        _ => idle,
                    };
                    if there {
                        break;
                    }
                    if Instant::now() > end || (matches!(with, "playing" | "shown") && idle) {
                        let log = self.app.editor.log.lines().iter().rev().take(12);
                        let problems = self.app.editor.log.problems.iter().map(|p| p.text.as_str());
                        let log: Vec<&str> = problems.chain(log.map(|l| l.text.as_str())).collect();
                        return Err(format!("it never came to {with}:\n{}", log.join("\n")));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            "bench" if with == "game" => return self.bench_game(),
            "shot" => return self.write(std::path::Path::new(with)),
            "monkey" => return monkey::run(self, with),
            "bench" => return self.bench(with),
            "idle" => {
                self.settle()?;
                let mut asked = 0;
                for _ in 0..60 {
                    self.frame(false)?;
                    asked += u32::from(self.again < Duration::from_secs(1));
                }
                println!("idle: {asked} of 60 still frames ask for another");
                if asked > 0 {
                    for cause in self.ctx.repaint_causes() {
                        println!("  {cause}");
                    }
                }
            }
            _ => return Err(format!("no step is called {what}")),
        }
        if self.is_down {
            // A held brush goes on and on: a step is one frame of it.
            return self.frame(false).map(|_| ());
        }
        self.settle()
    }

    /// Says how fast the pictures of the running game come, in a window that
    /// is drawn at the rate of a screen, while the mouse moves in it.
    fn bench_game(&mut self) -> Result<(), String> {
        let shown = self.app.editor.game.games.first().ok_or("no game is shown")?.clone();
        for rate in [60, 120] {
            let start = Instant::now();
            let mut ours = Vec::new();
            for i in 0..rate * 4 {
                self.pointer += Vec2::new(if i % 2 == 0 { 3.0 } else { -3.0 }, 0.0);
                self.frame(false)?;
                ours.push(self.took.as_secs_f64() * 1000.0);
                let next = start + Duration::from_secs_f64(f64::from(i + 1) / f64::from(rate));
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
                // What a window does once the screen is ready for a picture.
                self.app.editor.game.looked_at();
            }
            ours.sort_by(f64::total_cmp);
            let (timing, size) = (shown.timing(), shown.size().unwrap_or_default());
            println!(
                "game {}x{} at {rate} Hz: {:.0} fps, a frame takes {:.2} ms, input is seen after {:.2} ms, the editor's own frame {:.2} ms",
                size.0,
                size.1,
                timing.fps,
                timing.frame_ms,
                timing.delay_ms,
                ours[ours.len() / 2],
            );
        }
        Ok(())
    }

    /// Says how long frames take while something goes on.
    fn bench(&mut self, what: &str) -> Result<(), String> {
        const FRAMES: usize = 120;
        self.settle()?;
        let (what, with) = what.split_once(':').unwrap_or((what, ""));
        let line = with
            .split_once('>')
            .filter(|_| what == "drag")
            .map(|(a, b)| Ok::<_, String>((point(a)?, point(b)?)));
        let line = line.transpose()?;
        let start = self.pointer;
        if let Some((from, _)) = line {
            self.pointer = from;
            self.frame(false)?;
            self.button(true)?;
        }
        let mut times = Vec::with_capacity(FRAMES);
        for i in 0..FRAMES {
            let part = i as f32 / FRAMES as f32;
            match what {
                "still" => {}
                "pan" | "zoom" => {
                    let level = self.app.editor.level_mut().ok_or("no level is open")?;
                    let by = if part < 0.5 { 1.0 } else { -1.0 };
                    if what == "pan" {
                        level.camera.pan(ponko::prelude::vec2(by * 4.0, by), 600.0);
                    } else {
                        level.camera.zoom_by(1.0 + by * 0.01, ponko::prelude::Vec2::ZERO);
                    }
                }
                "scroll" => self.events.push(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(0.0, if part < 0.5 { -400.0 } else { 400.0 }),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: self.modifiers,
                }),
                "type" => {
                    // Letter by letter, taken back the same way, and again.
                    let letters: Vec<char> = with.chars().collect();
                    match letters.get(i % (letters.len() * 2).max(1)) {
                        Some(letter) => self.events.push(Event::Text(letter.to_string())),
                        None => self.events.push(Event::Key {
                            key: egui::Key::Backspace,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: Modifiers::NONE,
                        }),
                    }
                }
                "hover" => self.pointer = start + Vec2::new(part * 200.0, part * 90.0),
                "drag" => {
                    let (from, to) = line.ok_or("bench:drag:1,2>3,4")?;
                    self.pointer = from + (to - from) * part;
                }
                _ => return Err(format!("there is no bench {what}")),
            }
            self.frame(false)?;
            times.push(self.took.as_secs_f64() * 1000.0);
        }
        if line.is_some() {
            self.button(false)?;
            times.push(self.took.as_secs_f64() * 1000.0);
        }
        times.sort_by(f64::total_cmp);
        let at = |part: f64| times[((times.len() - 1) as f64 * part) as usize];
        println!(
            "bench {what}: median {:.2} ms, 95 % under {:.2} ms, longest {:.2} ms",
            at(0.5),
            at(0.95),
            at(1.0)
        );
        Ok(())
    }

    /// Presses the left button at `from` and moves to `to`.
    fn pull(&mut self, from: Pos2, to: Pos2) -> Result<(), String> {
        self.pointer = from;
        self.frame(false)?;
        self.button(true)?;
        for i in 1..=8 {
            self.pointer = from + (to - from) * (i as f32 / 8.0);
            self.frame(false)?;
        }
        Ok(())
    }

    fn button(&mut self, pressed: bool) -> Result<(), String> {
        self.press(PointerButton::Primary, pressed)
    }

    fn press(&mut self, button: PointerButton, pressed: bool) -> Result<(), String> {
        self.is_down = pressed && button == PointerButton::Primary;
        self.events.push(Event::PointerButton {
            pos: self.pointer,
            button,
            pressed,
            modifiers: self.modifiers,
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
            let mut what: Vec<String> = Vec::new();
            for level in editor.levels().filter(|l| level_view::is_shown(&self.ctx, l)) {
                if let Some(stage) = level.stage_now().filter(|stage| stage.is_busy()) {
                    what.push(format!("{}: {}", level.name, stage.busy_with().unwrap_or_default()));
                }
                if editor.placer.is_landing(&level.name) {
                    what.push(format!("{}: something being placed", level.name));
                }
            }
            let others = [
                (editor.thumbnails.is_busy(), "pictures of files"),
                (editor.page_loads, "a page"),
                (editor.import.is_busy(), "an import"),
                (
                    editor.preview.as_ref().is_some_and(crate::preview::Preview::is_busy),
                    "a preview",
                ),
            ];
            what.extend(
                others
                    .iter()
                    .filter(|(busy, _)| *busy)
                    .map(|(_, name)| name.to_string()),
            );
            let busy = !what.is_empty();
            still = if busy { 0 } else { still + 1 };
            if busy {
                std::thread::sleep(Duration::from_millis(5));
            }
            if Instant::now() > end {
                return Err(format!("still not done after 20 seconds: {}", what.join("; ")));
            }
        }
        Ok(())
    }

    fn frame(&mut self, keep: bool) -> Result<Option<image::RgbaImage>, String> {
        self.frames += 1;
        let size = Vec2::new(self.size[0] as f32, self.size[1] as f32) / (self.scale * self.ctx.zoom_factor());
        let mut events = Vec::new();
        if self.pointed != Some(self.pointer) {
            let by = self.pointer - self.pointed.unwrap_or(self.pointer);
            self.app
                .editor
                .game
                .router
                .borrow_mut()
                .mouse_motion(ponko::prelude::vec2(by.x, by.y));
            self.pointed = Some(self.pointer);
            events.push(Event::PointerMoved(self.pointer));
        }
        events.append(&mut self.events);
        // As in the window, the running game has them first.
        let router = self.app.editor.game.router.clone();
        events.retain(|event| !router.borrow_mut().egui_event(event, self.scale));
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(f64::from(self.frames) / 20.0),
            events,
            focused: true,
            hovered_files: self.held.iter().map(|file| hovered(file)).collect(),
            dropped_files: self
                .dropped
                .drain(..)
                .map(|file| Arc::new(Dropped(file)) as _)
                .collect(),
            ..Default::default()
        };
        if let Some(viewport) = input.viewports.get_mut(&egui::ViewportId::ROOT) {
            viewport.native_pixels_per_point = Some(self.scale);
        }
        let app = &mut self.app;
        let begun = Instant::now();
        let mut output = self.ctx.run_ui(input, |ui| app.frame(ui));
        for command in &output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                self.copied.clone_from(text);
            }
        }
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
        self.took = begun.elapsed();
        let root = output.viewport_output.get(&egui::ViewportId::ROOT);
        self.again = root.map_or(Duration::MAX, |v| v.repaint_delay);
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
            self.app.editor.game.looked_at();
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
