//! The large preview of a file, over the window: a model to turn with its
//! clips, a sound to hear, an image with its size. Space or Escape closes
//! it, and the arrow keys go through the files beside it.

use std::path::Path;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, CornerRadius, Frame, Id, Key, Layout, Margin, Modifiers, Order, Pos2,
    Rect, RichText, ScrollArea, Sense, Stroke, TextureHandle, TextureOptions, Ui, UiBuilder, Vec2,
};
use ponko::prelude::Color;
use serde_json::json;

use crate::document::Document;
use crate::editor::{Editor, Request};
use crate::menus::styles::{Board, Cell};
use crate::options::Options;
use crate::panels::files::bytes;
use crate::pieces::Contents;
use crate::project::{AssetKind, Project};
use crate::stage::{Look, Stage};
use crate::theme::{self, size, space};
use crate::turntable::Turntable;
use crate::view::Camera;
use crate::{files, icons, menus, studio, thumbnails, widgets};

/// The most of a text that is shown.
const LONGEST: usize = 200_000;
/// Bars of a sound's picture.
const BARS: usize = 220;

pub struct Preview {
    pub name: String,
    kind: AssetKind,
    /// The file as it was read: another is read again.
    stamp: Option<(u64, Option<std::time::SystemTime>)>,
    show: Show,
}

enum Show {
    Reading(Receiver<Result<Read, String>>),
    Image(TextureHandle),
    Scene(Box<Scene>),
    Menu(Box<Menu>),
    Theme(Box<Board>),
    Sound(Box<Sound>),
    Font(Vec<TextureHandle>),
    Text(String),
    Not(String),
}

/// What a thread read.
enum Read {
    Image(image::RgbaImage),
    Sound { peaks: Vec<f32>, seconds: f32 },
    Font(Vec<image::RgbaImage>),
    Text(String),
}

/// A file on a stage, to be looked at from all sides.
pub struct Scene {
    pub table: Turntable,
    clips: Vec<String>,
    /// The clip that plays.
    pub clip: Option<String>,
    pub plays: bool,
    again: bool,
}

/// A menu as the game draws it in its window, with its example values.
struct Menu {
    picture: menus::preview::Preview,
    look: menus::preview::Look,
}

struct Sound {
    peaks: Vec<f32>,
    seconds: f32,
    /// Made for the first sound: the engine plays it.
    stage: Option<Stage>,
    plays: bool,
    at: f32,
}

impl Preview {
    pub fn new(name: String) -> Self {
        Self {
            name,
            kind: AssetKind::Other,
            stamp: None,
            show: Show::Not(String::new()),
        }
    }

    /// Whether it will look different by itself.
    pub fn is_busy(&self) -> bool {
        match &self.show {
            Show::Reading(_) => true,
            Show::Scene(scene) => scene.table.is_busy(),
            Show::Menu(menu) => menu.picture.is_busy(),
            Show::Theme(board) => board.ready().is_none_or(menus::preview::Preview::is_busy) && board.wrong().is_none(),
            _ => false,
        }
    }

    /// Reads the file, if it isn't what is shown.
    fn look(&mut self, ctx: &egui::Context, editor: &Editor) {
        let Some(project) = &editor.project else { return };
        let asset = project.asset(&self.name);
        let stamp = Some((asset.map_or(0, |a| a.size), asset.and_then(|a| a.changed)));
        if self.stamp == stamp {
            return;
        }
        self.stamp = stamp;
        self.kind = project.kind(&self.name);
        let built_in = self.name.starts_with("shape:");
        if asset.is_none() && !built_in {
            self.show = Show::Not("The file is gone".into());
            return;
        }
        let ktx = self.name.to_ascii_lowercase().ends_with(".ktx2");
        let read: fn(&Path, &str) -> Result<Read, String> = match self.kind {
            AssetKind::Image if !ktx => read_image,
            AssetKind::Sound => read_sound,
            AssetKind::Font => read_font,
            AssetKind::Menu => {
                self.show = match Menu::new(editor, project, &self.name) {
                    Ok(menu) => Show::Menu(Box::new(menu)),
                    Err(why) => Show::Not(why),
                };
                return;
            }
            AssetKind::Theme => {
                self.show = Show::Theme(Box::new(Board::new("preview")));
                return;
            }
            AssetKind::Text
            | AssetKind::Table
            | AssetKind::Shader
            | AssetKind::Code
            | AssetKind::Project
            | AssetKind::Controls
            | AssetKind::Look
            | AssetKind::Scatter
            | AssetKind::Graph
            | AssetKind::Timeline => read_text,
            AssetKind::Other => {
                self.show = Show::Not("There is no preview of files like this".into());
                return;
            }
            AssetKind::Level
            | AssetKind::Prefab
            | AssetKind::Effect
            | AssetKind::Material
            | AssetKind::Terrain
            | AssetKind::Tilemap
            | AssetKind::Skeleton
            | AssetKind::Image
            | AssetKind::Model => {
                self.show = match Scene::new(editor, project, &self.name, self.kind) {
                    Ok(scene) => Show::Scene(Box::new(scene)),
                    Err(why) => Show::Not(why),
                };
                return;
            }
        };
        let (send, ready) = channel();
        let (file, name, ctx) = (project.file(&self.name), self.name.clone(), ctx.clone());
        let work = move || {
            let _ = send.send(read(&file, &name));
            ctx.request_repaint();
        };
        let started = std::thread::Builder::new().name("preview".into()).spawn(work).is_ok();
        self.show = if started {
            Show::Reading(ready)
        } else {
            Show::Not("It can't be read now".into())
        };
    }

    fn take(&mut self, ctx: &egui::Context, plays: bool) {
        let Show::Reading(ready) = &self.show else { return };
        let Ok(read) = ready.try_recv() else { return };
        let texture = |image: &image::RgbaImage, options| {
            let shape = [image.width() as usize, image.height() as usize];
            let pixels = ColorImage::from_rgba_unmultiplied(shape, image);
            ctx.load_texture("preview", pixels, options)
        };
        self.show = match read {
            Ok(Read::Image(image)) => {
                let most = ctx.input(|i| i.max_texture_side) as u32;
                let image = if image.width().max(image.height()) > most {
                    image::imageops::thumbnail(&image, most.min(image.width()), most.min(image.height()))
                } else {
                    image
                };
                // Pixel art stays sharp when it is enlarged.
                let options = TextureOptions {
                    magnification: egui::TextureFilter::Nearest,
                    ..TextureOptions::LINEAR
                };
                Show::Image(texture(&image, options))
            }
            Ok(Read::Sound { peaks, seconds }) => Show::Sound(Box::new(Sound {
                peaks,
                seconds,
                stage: None,
                plays,
                at: 0.0,
            })),
            Ok(Read::Font(lines)) => {
                Show::Font(lines.iter().map(|line| texture(line, TextureOptions::LINEAR)).collect())
            }
            Ok(Read::Text(text)) => Show::Text(text),
            Err(why) => Show::Not(why),
        };
    }

    /// What there is to say about it: "Image · 64 × 64 · 2 KB".
    fn about(&self, project: &Project) -> String {
        let mut parts = vec![self.kind.name().to_string()];
        let facts = project.index.facts(&self.name);
        if let Some([w, h]) = facts.and_then(|f| f.pixels) {
            parts.push(format!("{w} × {h}"));
        }
        if let Some(count) = facts.map(|f| f.entities).filter(|count| *count > 0) {
            parts.push(if count == 1 {
                "1 entity".into()
            } else {
                format!("{count} entities")
            });
        }
        if let Show::Sound(sound) = &self.show {
            parts.push(time(sound.seconds));
        }
        if let Some(asset) = project.asset(&self.name) {
            parts.push(bytes(asset.size));
            let used = files::used_in_words(project, std::slice::from_ref(&self.name));
            parts.push(used.unwrap_or_else(|| "not used".into()));
        }
        parts.join("  ·  ")
    }
}

/// Seconds as a player shows them, `1:05` or `0.4 s`.
fn time(seconds: f32) -> String {
    if seconds < 10.0 {
        format!("{seconds:.1} s")
    } else {
        format!("{}:{:02}", seconds as u32 / 60, seconds as u32 % 60)
    }
}

fn read_image(file: &Path, name: &str) -> Result<Read, String> {
    match thumbnails::shape(name) {
        Some(shape) => Ok(Read::Image(shape)),
        None => thumbnails::open_image(file).map(Read::Image),
    }
}

fn read_sound(file: &Path, _: &str) -> Result<Read, String> {
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    let sound = ponko::audio::SoundSamples::decode(bytes).map_err(|e| e.to_string())?;
    Ok(Read::Sound {
        peaks: thumbnails::peaks(&sound, BARS),
        seconds: sound.seconds(),
    })
}

fn read_font(file: &Path, _: &str) -> Result<Read, String> {
    let bytes = std::fs::read(file).map_err(|e| e.to_string())?;
    let font = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())?;
    let line = |(text, size)| thumbnails::write(&font, text, size);
    let lines: Vec<_> = [
        ("Aa Bb Cc", 150.0),
        ("Sphinx of black quartz, judge my vow", 60.0),
        ("0123456789 ?!&@#%", 60.0),
        ("Sphinx of black quartz, judge my vow. Příliš žluťoučký kůň", 34.0),
    ]
    .into_iter()
    .filter_map(line)
    .collect();
    if lines.is_empty() {
        return Err("It has no Latin letters to show".into());
    }
    Ok(Read::Font(lines))
}

fn read_text(file: &Path, _: &str) -> Result<Read, String> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    let open = std::fs::File::open(file).map_err(|e| e.to_string())?;
    open.take(LONGEST as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.contains(&0) {
        return Err("This isn't a text".into());
    }
    Ok(Read::Text(String::from_utf8_lossy(&bytes).into_owned()))
}

impl Scene {
    pub fn new(editor: &Editor, project: &Project, name: &str, kind: AssetKind) -> Result<Self, String> {
        let gpu = editor.gpu.as_ref().ok_or("There is no graphics card to draw it")?;
        let assets = project.assets_folder();
        let mut stage = Stage::new(gpu, Some(&assets))?;
        let mut doc = Document::new();
        let map = studio::put_on(&mut stage, &assets, name, kind, &mut doc)?;
        let clips = if kind == AssetKind::Model {
            let contents = Contents::read(&project.file(name)).unwrap_or_default();
            contents.clips.into_iter().map(|(name, _)| name).collect()
        } else {
            Vec::new()
        };
        let mut scene = Self {
            table: Turntable {
                stage,
                camera: studio::camera(studio::is_solid(&doc), kind == AssetKind::Terrain),
                doc,
                map: map.map(|(_, size)| size),
                away: 1.0,
                framed: false,
            },
            clips,
            clip: None,
            plays: true,
            again: false,
        };
        // Standing still says most of a figure.
        let idle = scene.clips.iter().find(|clip| clip.to_lowercase().contains("idle"));
        if let Some(first) = idle.or(scene.clips.first()).cloned() {
            scene.play(name, Some(first));
        }
        Ok(scene)
    }

    /// Plays `clip` of model `name`, or has it stand still.
    pub fn play(&mut self, name: &str, clip: Option<String>) {
        let doc = &mut self.table.doc;
        let Some(&id) = doc.ids().first() else { return };
        doc.edit("Play", |tx| match &clip {
            Some(clip) => tx.set(id, "CharacterAnimator", json!({ "file": name, "play": clip })),
            None => tx.remove(id, "CharacterAnimator"),
        });
        self.clip = clip;
        self.plays = true;
    }

    /// Has the clip that plays go on from `time`.
    pub fn seek(&mut self, name: &str, time: f32) {
        let (Some(&id), Some(clip)) = (self.table.doc.ids().first(), self.clip.clone()) else {
            return;
        };
        // The same time once more would be no change.
        self.again = !self.again;
        let time = if self.again { time + 1e-5 } else { time };
        let value = json!({ "file": name, "play": clip, "time": time, "fade": 0.0 });
        self.table.doc.amend(id, |entity| {
            entity.components.insert("CharacterAnimator".into(), value.clone());
        });
        self.table.stage.go_on(0.0);
    }

    /// Goes on loading; whether all of it is there.
    pub fn is_loaded(&mut self) -> bool {
        let table = &mut self.table;
        table.stage.sync(&mut table.doc, &crate::ids::Ids::default());
        let look = look(Color32::BLACK);
        table.stage.draw(&table.camera, [8, 8], 1.0, &look, Vec::new());
        table.stage.progress().is_none()
    }

    fn ui(&mut self, ui: &mut Ui, name: &str, back: Color32) -> Result<(), String> {
        if !self.clips.is_empty() {
            self.clips(ui, name);
        }
        self.view(ui, &look(back))
    }

    /// Draws it over the rest of `ui`, and lets it be turned.
    pub fn view(&mut self, ui: &mut Ui, look: &Look) -> Result<(), String> {
        let plays = self.clip.is_some() && self.plays;
        let seconds = if plays {
            ui.input(|i| i.stable_dt).min(0.05)
        } else {
            0.0
        };
        self.table.show(ui, look, seconds)
    }

    /// The bar with the clips.
    fn clips(&mut self, ui: &mut Ui, name: &str) {
        let mut chosen = None;
        egui::Panel::bottom("clips")
            .frame(Frame::new().inner_margin(Margin::symmetric(4, 8)))
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (icon, hint) = if self.plays {
                        (icons::PAUSE, "Pause")
                    } else {
                        (icons::PLAY, "Play")
                    };
                    if widgets::icon_button(ui, icon, false, hint).clicked() {
                        self.plays = !self.plays;
                    }
                    ScrollArea::horizontal().show(ui, |ui| {
                        let still = [None].into_iter().chain(self.clips.iter().map(Some));
                        for clip in still {
                            let text = clip.map_or("No clip", String::as_str);
                            if ui.selectable_label(self.clip.as_ref() == clip, text).clicked() {
                                chosen = Some(clip.cloned());
                            }
                        }
                    });
                });
            });
        if let Some(clip) = chosen {
            self.play(name, clip);
        }
    }
}

/// Only the file, on `back`.
pub fn look(back: Color32) -> Look {
    Look {
        inset: None,
        background: color(back),
        night: false,
        lamp: false,
        options: Options {
            grid: false,
            ..Options::default()
        },
        line: Color::WHITE,
        axes: [Color::WHITE; 3],
    }
}

pub fn color(color: Color32) -> Color {
    let [r, g, b, _] = color.to_array().map(|c| f32::from(c) / 255.0);
    Color::rgb(r, g, b)
}

impl Menu {
    fn new(editor: &Editor, project: &Project, name: &str) -> Result<Self, String> {
        let size = menus::frames::screens(editor)[0].size;
        let mut look = menus::preview::Look::new(name, size);
        look.theme = menus::frames::theme_of(project);
        let picture = menus::preview::Preview::new(editor, look.clone())?;
        Ok(Self { picture, look })
    }

    fn ui(&mut self, ui: &Ui, editor: &Editor) -> Result<(), String> {
        let room = ui.available_rect_before_wrap();
        let size = Vec2::from(self.look.size);
        let fits = (room.size() / size).min_elem();
        let ppp = ui.pixels_per_point();
        let at = menus::frames::sharp(Rect::from_center_size(room.center(), size * fits), ppp);
        self.look.scale = fits * ppp;
        if self.picture.is_old(editor) {
            self.picture = menus::preview::Preview::new(editor, self.look.clone())?;
        }
        self.picture.show(editor, self.look.clone());
        if let Some(picture) = self.picture.texture() {
            let whole = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
            ui.painter().image(picture, at, whole, Color32::WHITE);
        }
        Ok(())
    }
}

/// Shows the theme `name` on a few widgets.
fn show_theme(ui: &Ui, editor: &Editor, board: &mut Board, name: &str) {
    let room = ui.available_rect_before_wrap();
    let room = menus::frames::sharp(room, ui.pixels_per_point());
    let (left, right) = Rect::from_min_size(Pos2::ZERO, room.size()).split_left_right_at_fraction(0.5);
    let cells = [
        (left, menus::styles::look::some_panel()),
        (right, menus::styles::look::some_widgets()),
    ];
    let cells = cells.map(|(rect, node)| Cell {
        rect,
        node,
        pose: None,
        on: None,
    });
    let behind = menus::preview::Look::new("", [0.0; 2]).behind;
    board.show(editor, name, &cells, room.size(), behind, false);
    menus::styles::picture(ui, room, board, behind);
}

impl Sound {
    fn ui(&mut self, ui: &mut Ui, editor: &Editor, name: &str) -> Result<(), String> {
        let t = theme::theme(ui);
        let rect = ui.available_rect_before_wrap();
        let wave = Rect::from_center_size(
            rect.center() - Vec2::new(0.0, 24.0),
            Vec2::new(rect.width() * 0.86, 170.0),
        );
        let response = ui.interact(wave, ui.scope_id().with("wave"), Sense::click_and_drag());
        let mut seek = None;
        if let Some(at) = response
            .interact_pointer_pos()
            .filter(|_| response.clicked() || response.dragged())
        {
            let part = ((at.x - wave.left()) / wave.width()).clamp(0.0, 1.0);
            self.at = part * self.seconds;
            seek = Some(self.at);
        }
        let button = Rect::from_center_size(egui::pos2(rect.center().x, wave.bottom() + 34.0), Vec2::splat(44.0));
        let click = ui.interact(button, ui.scope_id().with("play"), Sense::click());
        let info = egui::WidgetInfo::labeled(egui::Role::Button, true, if self.plays { "Pause" } else { "Play" });
        click.widget_info(|| info.clone());
        if click.clicked() || ui.input(|i| i.key_pressed(Key::P)) {
            self.plays = !self.plays;
            seek = Some(if self.at >= self.seconds - 0.02 { 0.0 } else { self.at });
        }
        self.sound(ui, editor, name, seek)?;

        let painter = ui.painter();
        let step = wave.width() / self.peaks.len().max(1) as f32;
        for (i, peak) in self.peaks.iter().enumerate() {
            let x = wave.left() + (i as f32 + 0.5) * step;
            let half = (peak * wave.height() / 2.0).max(1.0);
            let past = (i as f32 + 0.5) / self.peaks.len() as f32 * self.seconds <= self.at;
            let color = if past { t.accent } else { t.text_faint };
            let bar = Rect::from_center_size(egui::pos2(x, wave.center().y), Vec2::new(step * 0.62, half * 2.0));
            painter.rect_filled(bar, step * 0.3, color);
        }
        let small = theme::regular(size::SMALL);
        let under = wave.bottom() + 12.0;
        painter.text(
            egui::pos2(wave.left(), under),
            Align2::LEFT_TOP,
            time(self.at),
            small.clone(),
            t.text_dim,
        );
        painter.text(
            egui::pos2(wave.right(), under),
            Align2::RIGHT_TOP,
            time(self.seconds),
            small,
            t.text_dim,
        );
        painter.circle_filled(
            button.center(),
            22.0,
            if click.hovered() {
                t.accent.gamma_multiply(0.85)
            } else {
                t.accent
            },
        );
        let icon = if self.plays { icons::PAUSE } else { icons::PLAY };
        painter.text(
            button.center(),
            Align2::CENTER_CENTER,
            icon,
            theme::regular(20.0),
            t.on_accent,
        );
        Ok(())
    }

    /// Has the engine play it as the buttons say.
    fn sound(&mut self, ui: &Ui, editor: &Editor, name: &str, seek: Option<f32>) -> Result<(), String> {
        if self.stage.is_none() {
            if !self.plays {
                return Ok(());
            }
            let gpu = editor.gpu.as_ref().ok_or("There is no engine to play it")?;
            let assets = editor.project.as_ref().map(Project::assets_folder);
            self.stage = Some(Stage::new(gpu, assets.as_deref())?);
        }
        let Some(stage) = &mut self.stage else { return Ok(()) };
        let on = stage.heard().is_some();
        if self.plays && (!on || seek.is_some()) {
            if !on && seek.is_none() && self.at > 0.0 {
                // It came to its end.
                self.plays = false;
                self.at = self.seconds;
                return Ok(());
            }
            if !on {
                stage.hear(name)?;
            }
            stage.hear_from(seek.unwrap_or(self.at));
        } else if !self.plays && on {
            stage.hear(name)?;
        }
        if self.plays {
            if let Some(at) = stage.heard_at() {
                self.at = at.max(1e-3);
            }
            // The mixer goes on with the engine's frames.
            let look = Look {
                inset: None,
                background: Color::BLACK,
                night: false,
                lamp: false,
                options: Options::default(),
                line: Color::BLACK,
                axes: [Color::BLACK; 3],
            };
            stage.go_on(ui.input(|i| i.stable_dt).min(0.1));
            stage.draw(&Camera::default(), [8, 8], 1.0, &look, Vec::new());
            ui.ctx().request_repaint();
        }
        Ok(())
    }
}

/// Draws the preview that is open; once a frame, over all the rest.
pub fn ui(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut preview) = editor.preview.take() else {
        return;
    };
    if editor.project.is_none() {
        return;
    }
    preview.look(ctx, editor);
    preview.take(ctx, editor.opens_programs);
    let t = theme::of(ctx);
    let mut close = false;
    let mut step = 0isize;
    ctx.input_mut(|i| {
        close = i.consume_key(Modifiers::NONE, Key::Escape) || i.consume_key(Modifiers::NONE, Key::Space);
        for (key, by) in [
            (Key::ArrowLeft, -1),
            (Key::ArrowUp, -1),
            (Key::ArrowRight, 1),
            (Key::ArrowDown, 1),
        ] {
            if i.consume_key(Modifiers::NONE, key) {
                step = by;
            }
        }
    });
    let window = ctx.content_rect();
    let shade = egui::Area::new(Id::unique("preview shade"))
        .order(Order::Foreground)
        .fixed_pos(window.min)
        .show(ctx, |ui| {
            ui.painter().rect_filled(window, 0.0, Color32::from_black_alpha(120));
            ui.allocate_response(window.size(), Sense::click())
        });
    close |= shade.inner.clicked();
    let side = |all: f32, most: f32| (all - 48.0).min(most).max(200.0);
    let card = Vec2::new(side(window.width(), 1100.0), side(window.height(), 780.0));
    let card = Rect::from_center_size(window.center(), card);
    let area = egui::Area::new(Id::unique("preview"))
        .order(Order::Foreground)
        .fixed_pos(card.min);
    area.show(ctx, |ui| {
        let frame = Frame::new()
            .fill(t.raised)
            .stroke(Stroke::new(1.0, t.active))
            .corner_radius(CornerRadius::same(space::ROUND_LARGE + 2))
            .shadow(ui.visuals().window_shadow);
        ui.painter().add(frame.paint(card));
        // Clicks beside the buttons stay here.
        ui.allocate_rect(card, Sense::click());
        let mut ui = ui.new_child(
            UiBuilder::new()
                .max_rect(card.shrink(12.0))
                .layout(Layout::top_down(Align::Min)),
        );
        close |= head(&mut ui, editor, &preview, &mut step);
        ui.add_space(space::S);
        let name = preview.name.clone();
        let shown = match &mut preview.show {
            Show::Reading(_) => {
                ui.centered_and_justified(|ui| ui.add(egui::Spinner::new().size(22.0).color(t.accent)));
                Ok(())
            }
            Show::Image(image) => {
                show_image(&ui, image);
                Ok(())
            }
            Show::Scene(scene) => scene.ui(&mut ui, &name, t.raised),
            Show::Menu(menu) => menu.ui(&ui, editor),
            Show::Theme(board) => {
                show_theme(&ui, editor, board, &name);
                Ok(())
            }
            Show::Sound(sound) => sound.ui(&mut ui, editor, &name),
            Show::Font(lines) => {
                show_font(&mut ui, lines, t.text);
                Ok(())
            }
            Show::Text(text) => {
                ScrollArea::both().auto_shrink(false).show(&mut ui, |ui| {
                    let text = RichText::new(text.as_str()).monospace().size(size::SMALL);
                    ui.add(egui::Label::new(text).extend().selectable(true));
                });
                Ok(())
            }
            Show::Not(why) => {
                widgets::empty(&mut ui, icons::WARNING_CIRCLE, "It can't be shown", why, |_| {});
                Ok(())
            }
        };
        if let Err(why) = shown {
            preview.show = Show::Not(why);
        }
    });
    if step != 0
        && let Some(at) = editor.preview_among.iter().position(|n| *n == preview.name)
        && let Some(next) = at.checked_add_signed(step).and_then(|i| editor.preview_among.get(i))
    {
        preview = Preview::new(next.clone());
        editor.show_in_files = Some(next.clone());
        ctx.request_repaint();
    }
    if !close {
        editor.preview = Some(preview);
    }
}

/// The name and the buttons; whether it closes.
fn head(ui: &mut Ui, editor: &mut Editor, preview: &Preview, step: &mut isize) -> bool {
    let t = theme::theme(ui);
    let mut close = false;
    let about = editor.project.as_ref().map(|p| preview.about(p)).unwrap_or_default();
    ui.horizontal(|ui| {
        ui.set_min_height(34.0);
        ui.add_space(space::S);
        ui.label(widgets::icon(preview.kind.icon()).color(t.text_dim));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            close |= widgets::icon_button(ui, icons::X, false, "Close  Space").clicked();
            let at = editor.preview_among.iter().position(|n| *n == preview.name);
            if at.is_some() && editor.preview_among.len() > 1 {
                if widgets::icon_button(ui, icons::CARET_RIGHT, false, "The next file  →").clicked() {
                    *step = 1;
                }
                if widgets::icon_button(ui, icons::CARET_LEFT, false, "The file before  ←").clicked() {
                    *step = -1;
                }
            }
            if editor
                .project
                .as_ref()
                .is_some_and(|p| p.asset(&preview.name).is_some())
            {
                let level = preview.kind == AssetKind::Level;
                let own = crate::editors::for_kind(preview.kind).is_some() || level;
                let text = if own { "Open" } else { "Open in its program" };
                if ui.button(text).clicked() {
                    close = true;
                    if own {
                        editor.request(Request::Open(preview.name.clone()));
                    } else {
                        files::open_outside(editor, &format!("assets/{}", preview.name));
                    }
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let title = preview.name.rsplit(['/', ':']).next().unwrap_or(&preview.name);
                ui.label(RichText::new(title).font(theme::medium(size::BODY)));
                ui.add(egui::Label::new(RichText::new(about).size(size::SMALL).color(t.text_dim)).truncate());
            });
        });
    });
    close
}

fn show_image(ui: &Ui, image: &TextureHandle) {
    let t = theme::theme(ui);
    let room = ui.available_rect_before_wrap();
    let pixels = image.size_vec2().max(Vec2::splat(1.0));
    let scale = (room.size() / pixels).min_elem();
    // Pixel art in whole steps, nothing blurred up to the window's size.
    let scale = if scale > 1.0 { scale.floor().min(16.0) } else { scale };
    let at = Rect::from_center_size(room.center(), pixels * scale);
    crate::editors::squares(ui.painter(), at, t.panel, t.field);
    let whole = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
    ui.painter().image(image.id(), at, whole, Color32::WHITE);
}

fn show_font(ui: &mut Ui, lines: &[TextureHandle], ink: Color32) {
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 26.0;
        ui.add_space(space::L);
        for line in lines {
            let size = line.size_vec2() / 2.0;
            let fit = (ui.available_width() / size.x).min(1.0);
            ui.add(egui::Image::new((line.id(), size * fit)).tint(ink));
        }
    });
}
