//! The Ponko editor. The [README](../README.md) says how it is built and
//! how to add to it.
// That what egui draws with is `Send + Sync` is proven through wgpu's
// internals, deeper than the default limit of 128.
#![recursion_limit = "256"]

mod about;
mod app;
mod arrange;
mod asset_settings;
mod bake;
mod blocks;
mod cargo;
mod changes;
mod code;
mod commands;
mod components;
mod dock;
mod document;
mod dots;
mod editor;
mod editors;
mod effects;
mod elsewhere;
mod entities;
mod fields;
mod files;
mod find;
mod fit;
mod folders;
mod from_model;
mod game_view;
mod graphs;
mod icons;
mod ids;
mod import;
mod index;
mod inside;
mod json;
mod keys;
mod land;
mod languages;
mod layers;
mod level;
mod level_view;
mod literals;
mod live;
mod log;
mod logo;
mod manifest;
mod many;
mod maps;
mod marks;
mod materials;
mod menus;
mod mood;
mod moving;
mod new_code;
mod new_component;
mod options;
mod order;
mod outside;
mod overlay;
mod overrides;
mod painter;
mod palette;
mod panels;
mod physics;
mod pieces;
mod places;
mod placing;
mod playing;
mod posed;
mod prefabs;
mod preview;
mod problems;
mod project;
#[cfg(test)]
mod random;
mod rearrange;
mod recovery;
mod references;
mod remote;
mod rooms;
mod router;
mod runner;
mod running;
mod scatter;
mod schema;
mod settings;
mod shaders;
mod shapes;
mod sheet;
mod shot;
mod similar;
mod sizes;
mod stage;
mod start;
mod studio;
mod sun;
mod tables;
mod texts;
mod texture_set;
mod theme;
mod thumbnails;
mod timelines;
mod tools;
mod transform;
mod trash;
mod turntable;
mod view;
mod widgets;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;

use eframe::{UserEvent, egui};
use ponko::shown::winit::application::ApplicationHandler;
use ponko::shown::winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use ponko::shown::winit::event_loop::{ActiveEventLoop, EventLoop};
use ponko::shown::winit::window::WindowId;

use crate::app::App;
use crate::editor::Request;
use crate::router::Router;
use crate::settings::Settings;
use crate::stage::Gpu;

const USAGE: &str = "\
The Ponko editor

Usage: ponko_editor [<project>] [--open <asset>]

  <project>        The folder of the project to open (default: the start screen)
  --open <asset>   A level or another file in its assets folder

For a script, without a window and without a graphics card:
  --run <file.json>  Does the requests in the file (- reads them from what is
                     piped in) and prints the answers
  --save <level>     Saves the level under this name when all of them worked

For pictures of the editor, made without a window:
  --shot <file.png> [--size <width>x<height>] [--scale <n>] [--do <steps>]";

#[derive(Default)]
struct Options {
    project: Option<PathBuf>,
    open: Option<String>,
    shot: Option<shot::Options>,
    run: Option<outside::run::Options>,
}

fn parse(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value\n\n{USAGE}"));
        match arg.as_str() {
            "--open" => options.open = Some(value()?),
            "--run" => options.run.get_or_insert_default().requests = PathBuf::from(value()?),
            "--save" => options.run.get_or_insert_default().save = Some(value()?),
            "--shot" => options.shot.get_or_insert_default().file = PathBuf::from(value()?),
            "--size" => {
                let text = value()?;
                let size = text
                    .split_once('x')
                    .and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]));
                options.shot.get_or_insert_default().size = size.ok_or("--size takes 1600x1000")?;
            }
            "--scale" => {
                let scale = value()?.parse().map_err(|_| "--scale takes a number")?;
                options.shot.get_or_insert_default().scale = scale;
            }
            "--do" => options.shot.get_or_insert_default().steps = value()?,
            "--help" | "-h" => return Err(USAGE.to_string()),
            other if other.starts_with('-') => return Err(format!("unknown option {other}\n\n{USAGE}")),
            _ if options.project.is_none() => options.project = Some(PathBuf::from(arg)),
            _ => return Err(format!("one project only\n\n{USAGE}")),
        }
    }
    if options
        .run
        .as_ref()
        .is_some_and(|run| run.requests.as_os_str().is_empty())
    {
        return Err(format!("--save goes with --run\n\n{USAGE}"));
    }
    Ok(options)
}

fn main() -> ExitCode {
    // For a game whose code changes while it runs, this program stands in
    // for the compiler.
    if let Some(done) = ponko_cli::hot::stands_in() {
        return done;
    }
    let options = match parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(text) => {
            eprintln!("{text}");
            return ExitCode::FAILURE;
        }
    };
    let done = match (options.run, options.shot) {
        (Some(run), _) => outside::run::run(&run, options.project, options.open),
        (None, Some(shot)) => shot::take(&shot, options.project, options.open),
        (None, None) => window(options.project, options.open).map_err(|e| e.to_string()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ponko editor: {error}");
            ExitCode::FAILURE
        }
    }
}

/// eframe's side of the window.
struct Window {
    app: App,
    /// Set when the window is gone.
    over: Rc<Cell<bool>>,
}

impl eframe::App for Window {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let hidden = |v: &egui::ViewportInfo| v.minimized == Some(true) || v.occluded == Some(true);
        if ctx.input(|i| hidden(i.viewport())) {
            self.app.while_hidden();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.editor.game.router.borrow_mut().in_window(frame.winit_window());
        self.app.frame(ui);
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        app::clear_color(&self.app.editor.ctx)
    }

    fn on_exit(&mut self) {
        self.app.remember();
        self.over.set(true);
    }
}

fn window(project: Option<PathBuf>, open: Option<String>) -> eframe::Result {
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Ponko")
            .with_app_id("dev.ponko.editor")
            .with_icon(logo::window_icon())
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([800.0, 520.0]),
        ..Default::default()
    };
    // A picture of the running game is on the screen with the next refresh,
    // not after others that wait.
    options.wgpu_options.surface.desired_maximum_frame_latency = Some(1);
    // The device the engine wants; egui is content with less.
    if let egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.device_descriptor = Arc::new(ponko::embed::device_descriptor);
        setup.power_preference = egui_wgpu::wgpu::PowerPreference::HighPerformance;
    }
    let router: Rc<RefCell<Option<Rc<RefCell<Router>>>>> = Rc::default();
    let made = router.clone();
    let over = Rc::new(Cell::new(false));
    let gone = over.clone();
    let make =
        move |cc: &eframe::CreationContext| -> Result<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>> {
            let state = cc.wgpu_render_state.as_ref().ok_or("no graphics card to draw with")?;
            let gpu = Gpu::new(
                state.adapter.clone(),
                state.device.clone(),
                state.queue.clone(),
                state.renderer.clone(),
                state.target_format,
            );
            let size = egui::vec2(1440.0, 900.0);
            let mut app = App::new(&cc.egui_ctx, Some(gpu), Settings::load(), size);
            app.editor.outside = outside::Outside::from_env();
            *made.borrow_mut() = Some(app.editor.game.router.clone());
            if let Some(project) = project {
                app.editor.request(Request::OpenProject(project));
            }
            if let Some(open) = open {
                app.editor.request(Request::Open(open));
            }
            Ok(Box::new(Window { app, over: gone }))
        };
    let events = EventLoop::with_user_event().build()?;
    let app = eframe::create_native("Ponko", options, Box::new(make), &events);
    events.run_app(&mut First { router, over, app })?;
    Ok(())
}

/// The window's events, which a game that is shown in it may have for itself.
struct First<'a> {
    router: Rc<RefCell<Option<Rc<RefCell<Router>>>>>,
    over: Rc<Cell<bool>>,
    app: eframe::EframeWinitApplication<'a>,
}

impl First<'_> {
    /// Whether the editor doesn't hear of it.
    fn takes(&self, what: impl FnOnce(&mut Router) -> bool) -> bool {
        let router = self.router.borrow();
        router.as_ref().is_some_and(|router| what(&mut router.borrow_mut()))
    }
}

impl ApplicationHandler<UserEvent> for First<'_> {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        self.app.resumed(events);
    }

    fn window_event(&mut self, events: &ActiveEventLoop, window: WindowId, event: WindowEvent) {
        if !self.takes(|router| router.window_event(&event)) {
            self.app.window_event(events, window, event);
        }
    }

    fn device_event(&mut self, events: &ActiveEventLoop, device: DeviceId, event: DeviceEvent) {
        let caught = match event {
            DeviceEvent::MouseMotion { delta: (x, y) } => {
                let by = ponko::prelude::vec2(x as f32, y as f32);
                self.takes(|router| router.mouse_motion(by))
            }
            _ => false,
        };
        if !caught {
            self.app.device_event(events, device, event);
        }
    }

    fn new_events(&mut self, events: &ActiveEventLoop, cause: StartCause) {
        self.app.new_events(events, cause);
    }

    fn user_event(&mut self, events: &ActiveEventLoop, event: UserEvent) {
        self.app.user_event(events, event);
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        self.app.about_to_wait(events);
        // eframe ends with the next event after the window's last, and there
        // may be none.
        if self.over.get() {
            events.exit();
        }
    }

    fn suspended(&mut self, events: &ActiveEventLoop) {
        self.app.suspended(events);
    }

    fn exiting(&mut self, events: &ActiveEventLoop) {
        self.app.exiting(events);
    }

    fn memory_warning(&mut self, events: &ActiveEventLoop) {
        self.app.memory_warning(events);
    }
}
