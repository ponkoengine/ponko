//! The Ponko editor. The [README](../README.md) says how it is built and
//! how to add to it.

mod about;
mod app;
mod arrange;
mod asset_settings;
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
mod entities;
mod fields;
mod files;
mod find;
mod fit;
mod folders;
mod from_model;
mod icons;
mod ids;
mod import;
mod index;
mod inside;
mod json;
mod keys;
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
mod runner;
mod running;
mod schema;
mod settings;
mod shapes;
mod sheet;
mod shot;
mod similar;
mod sizes;
mod stage;
mod start;
mod studio;
mod sun;
mod texts;
mod texture_set;
mod theme;
mod thumbnails;
mod tools;
mod transform;
mod trash;
mod turntable;
mod view;
mod widgets;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use eframe::egui;

use crate::app::App;
use crate::editor::Request;
use crate::settings::Settings;
use crate::stage::Gpu;

const USAGE: &str = "\
The Ponko editor

Usage: ponko_editor [<project>] [--open <asset>]

  <project>        The folder of the project to open (default: the start screen)
  --open <asset>   A level or another file in its assets folder

For pictures of the editor, made without a window:
  --shot <file.png> [--size <width>x<height>] [--scale <n>] [--do <steps>]";

#[derive(Default)]
struct Options {
    project: Option<PathBuf>,
    open: Option<String>,
    shot: Option<shot::Options>,
}

fn parse(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value\n\n{USAGE}"));
        match arg.as_str() {
            "--open" => options.open = Some(value()?),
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
    Ok(options)
}

fn main() -> ExitCode {
    let options = match parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(text) => {
            eprintln!("{text}");
            return ExitCode::FAILURE;
        }
    };
    let done = match options.shot {
        Some(shot) => shot::take(&shot, options.project, options.open),
        None => window(options.project, options.open).map_err(|e| e.to_string()),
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
struct Window(App);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.0.frame(ui);
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        app::clear_color(&self.0.editor.ctx)
    }

    fn on_exit(&mut self) {
        self.0.remember();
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
    // The device the engine wants; egui is content with less.
    if let egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.device_descriptor = Arc::new(ponko::embed::device_descriptor);
        setup.power_preference = egui_wgpu::wgpu::PowerPreference::HighPerformance;
    }
    let make =
        move |cc: &eframe::CreationContext| -> Result<Box<dyn eframe::App>, Box<dyn std::error::Error + Send + Sync>> {
            let state = cc.wgpu_render_state.as_ref().ok_or("no graphics card to draw with")?;
            let gpu = Gpu::new(
                state.adapter.clone(),
                state.device.clone(),
                state.queue.clone(),
                state.renderer.clone(),
            );
            let size = egui::vec2(1440.0, 900.0);
            let mut app = App::new(&cc.egui_ctx, Some(gpu), Settings::load(), size);
            if let Some(project) = project {
                app.editor.request(Request::OpenProject(project));
            }
            if let Some(open) = open {
                app.editor.request(Request::Open(open));
            }
            Ok(Box::new(Window(app)))
        };
    eframe::run_native("Ponko", options, Box::new(make))
}
