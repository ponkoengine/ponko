//! An image in a tab: at any size, with the point it hangs from and the
//! corners that keep theirs, or cut into the frames of a sprite sheet.
//! Frames are picked by dragging over them; `sprite_clips.rs` makes them
//! clips.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::SystemTime;

use eframe::egui::{
    self, Align2, Color32, ColorImage, CursorIcon, DragValue, PointerButton, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, TextureFilter, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2,
};
use image::RgbaImage;
use serde_json::{Map, Value, json};

use super::said::{Num, Rows};
use super::sheet::{self, Cut};
use super::sprite_clips::Clips;
use super::{AssetEditor, EditorDef, said};
use crate::asset_settings::{self, In};
use crate::editor::Editor;
use crate::log::Level as Weight;
use crate::project::AssetKind;
use crate::theme::{self, size, space, theme};
use crate::{icons, manifest, thumbnails, widgets};

inventory::submit! {
    EditorDef {
        opens: |kind| kind == AssetKind::Image,
        make: |name| Box::new(Image::new(name)),
    }
}

/// The narrowest tab with everything in one bar.
const WIDE: f32 = 640.0;

struct Image {
    name: String,
    /// The file as it was read: another is read again.
    stamp: Option<(u64, Option<SystemTime>)>,
    reading: Option<Receiver<Result<RgbaImage, String>>>,
    shown: Option<Result<Picture, String>>,
    /// Whether the game's images are sharp unless said otherwise.
    sharp: bool,
    /// Points per pixel; `None` to fit the tab.
    zoom: Option<f32>,
    shift: Vec2,
    /// The frames that are picked, and while more are dragged over, the
    /// cell that began and those before.
    picked: Vec<u32>,
    from: Option<([u32; 2], Vec<u32>)>,
    /// The point it hangs from is dragged.
    pivot: bool,
    clips: Clips,
}

/// The image as it was read.
pub struct Picture {
    pub texture: TextureHandle,
    pub pixels: Arc<RgbaImage>,
    pub size: [u32; 2],
    sharp: bool,
}

impl Picture {
    /// Draws the pixels of `part` into `rect`.
    pub fn paint(&self, painter: &egui::Painter, part: Rect, rect: Rect, tint: Color32) {
        let size = vec2(self.size[0] as f32, self.size[1] as f32);
        let uv = Rect::from_min_max(
            (part.min.to_vec2() / size).to_pos2(),
            (part.max.to_vec2() / size).to_pos2(),
        );
        painter.image(self.texture.id(), rect, uv, tint);
    }
}

impl Image {
    fn new(name: String) -> Self {
        Self {
            name,
            stamp: None,
            reading: None,
            shown: None,
            sharp: false,
            zoom: None,
            shift: Vec2::ZERO,
            picked: Vec::new(),
            from: None,
            pivot: false,
            clips: Clips::default(),
        }
    }

    /// Reads the file, if it isn't what is shown.
    fn look(&mut self, ctx: &egui::Context, editor: &Editor) {
        let Some(project) = &editor.project else { return };
        let stamp = project.asset(&self.name).map(|a| (a.size, a.changed));
        if self.stamp != stamp || self.shown.is_none() && self.reading.is_none() {
            self.stamp = stamp;
            self.sharp = manifest::sharp_pixels(&project.root);
            let (send, ready) = channel();
            let (file, ctx) = (project.file(&self.name), ctx.clone());
            let read = move || {
                let _ = send.send(thumbnails::open_image(&file));
                ctx.request_repaint();
            };
            let started = std::thread::Builder::new().name("image".into()).spawn(read).is_ok();
            self.reading = started.then_some(ready);
        }
        let Some(read) = self.reading.as_ref().and_then(|r| r.try_recv().ok()) else {
            return;
        };
        self.reading = None;
        self.shown = Some(read.map(|image| {
            let most = ctx.input(|i| i.max_texture_side) as u32;
            let size = [image.width(), image.height()];
            let fits = size[0].max(size[1]) <= most;
            let small = (!fits).then(|| image::imageops::thumbnail(&image, size[0].min(most), size[1].min(most)));
            let shown = small.as_ref().unwrap_or(&image);
            let shape = [shown.width() as usize, shown.height() as usize];
            let colors = ColorImage::from_rgba_unmultiplied(shape, shown);
            Picture {
                texture: ctx.load_texture(&self.name, colors, options(false)),
                pixels: Arc::new(image),
                size,
                sharp: false,
            }
        }));
    }

    /// What `import.json` says of it, what is being typed included.
    fn said(&self, editor: &Editor) -> Result<Map<String, Value>, String> {
        let project = editor.project.as_ref().ok_or("No project is open")?;
        let mut all = asset_settings::said(project, &editor.asset_settings, In::Use, &self.name)?.all;
        editor.asset_settings.with_typing(In::Use, &self.name, &mut all);
        Ok(all)
    }
}

/// Enlarged as it is in the game; small it is smooth.
fn options(sharp: bool) -> TextureOptions {
    let magnification = if sharp {
        TextureFilter::Nearest
    } else {
        TextureFilter::Linear
    };
    TextureOptions {
        magnification,
        ..TextureOptions::LINEAR
    }
}

impl AssetEditor for Image {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        self.look(ui.ctx(), editor);
        let said = match self.said(editor) {
            Ok(said) => said,
            Err(why) => {
                widgets::empty(ui, icons::WARNING, "Its settings can't be read", &why, |_| {});
                return;
            }
        };
        let mut picture = match self.shown.take() {
            Some(Ok(picture)) => picture,
            Some(Err(why)) => {
                widgets::empty(ui, icons::WARNING, "This image can't be shown", &why, |_| {});
                self.shown = Some(Err(why));
                return;
            }
            None => {
                let t = theme(ui);
                ui.centered_and_justified(|ui| ui.add(egui::Spinner::new().size(22.0).color(t.accent)));
                return;
            }
        };
        let sharp = said.get("filter").map_or(self.sharp, |f| f == "nearest");
        if picture.sharp != sharp {
            // The texture is uploaded again with it: only on a change.
            picture.sharp = sharp;
            let image = ColorImage::from_rgba_unmultiplied(
                [picture.size[0] as usize, picture.size[1] as usize],
                &picture.pixels,
            );
            if image.width().max(image.height()) <= ui.input(|i| i.max_texture_side) {
                picture.texture.set(image, options(sharp));
            }
        }
        let cut = Cut::of(&said);
        self.bar(ui, editor, &picture, &said, cut);
        if let Some(cut) = cut {
            self.picked.retain(|f| *f < cut.count(picture.size));
            self.clips
                .ui(ui, editor, &self.name, &picture, &said, cut, &mut self.picked);
        }
        self.canvas(ui, editor, &picture, &said, cut);
        self.shown = Some(Ok(picture));
    }
}

impl Image {
    fn bar(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        picture: &Picture,
        said: &Map<String, Value>,
        cut: Option<Cut>,
    ) {
        let t = theme(ui);
        let wide = ui.available_width() > WIDE;
        widgets::toolbar(ui, |ui| {
            let words = ["One picture", "Sprite sheet"];
            let room = vec2(190.0, space::ROW);
            let picked = ui
                .allocate_ui(room, |ui| said::segments(ui, &words, Some(usize::from(cut.is_some()))))
                .inner;
            match picked {
                Some(1) => self.guess(editor, picture),
                Some(_) => {
                    let clips = said["sheet"]["clips"].as_object().map_or(0, Map::len);
                    self.set(editor, &[(&["sheet"], None)], "One picture");
                    self.picked.clear();
                    if clips > 0 {
                        let text = format!("Its clips went with the sheet: {clips}");
                        editor.toast_with(Weight::Info, text, Some(("Undo", "files.undo")));
                    }
                }
                None => {}
            }
            if let Some(cut) = cut.filter(|_| wide) {
                self.numbers(ui, editor, picture, cut);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::icon_button(ui, icons::FRAME_CORNERS, self.zoom.is_none(), "Fit the tab").clicked() {
                    self.zoom = None;
                    self.shift = Vec2::ZERO;
                }
                let [w, h] = picture.size;
                let text = format!("{w} × {h}");
                ui.add(egui::Label::new(RichText::new(text).color(t.text_dim).size(size::SMALL)).truncate());
            });
        });
        if let Some(cut) = cut.filter(|_| !wide) {
            widgets::toolbar(ui, |ui| self.numbers(ui, editor, picture, cut));
        }
    }

    /// The size of the frames.
    fn numbers(&self, ui: &mut Ui, editor: &mut Editor, picture: &Picture, cut: Cut) {
        let t = theme(ui);
        let names = std::slice::from_ref(&self.name);
        let word = |ui: &mut Ui, text: &str| {
            ui.add_space(space::S);
            ui.label(RichText::new(text).color(t.text_dim));
        };
        let Ok(mut rows) = Rows::new(ui, editor, names) else {
            return;
        };
        word(ui, "Frame");
        for i in 0..2 {
            let mut side = cut.frame[i];
            let field = DragValue::new(&mut side).speed(0.2).range(1..=picture.size[i]);
            let response = ui.add_sized(vec2(42.0, space::ROW), field);
            let name = ["Width of a frame", "Height of a frame"][i];
            let info = egui::WidgetInfo::labeled(egui::Role::SpinButton, true, name);
            response.widget_info(|| info.clone());
            let mut frame = cut.frame;
            frame[i] = side;
            let path: &[&str] = &["sheet", "frame"];
            rows.typed(ui, &response, In::Use, path, json!(frame), "Frame size");
            response.on_hover_text(name);
            if i == 0 {
                ui.label(RichText::new("×").color(t.text_faint));
            }
        }
        for (key, name) in [("gap", "Gap"), ("edge", "Edge")] {
            word(ui, name);
            let number = Num::new(0.0, 0.0..=512.0, 0.1, 0, "");
            rows.number(ui, 34.0, &number, In::Use, &["sheet", key], name);
        }
        let hint = "Find the size of the frames by what is empty between them";
        if widgets::icon_button(ui, icons::MAGIC_WAND, false, hint).clicked() {
            self.guess(editor, picture);
        }
    }

    /// Makes it a sheet, cut as it seems to be.
    fn guess(&self, editor: &mut Editor, picture: &Picture) {
        let cut = sheet::guess(&self.name, &picture.pixels);
        if cut.is_none() {
            let text = "Nothing says how large its frames are: type it in the bar over the picture";
            editor.toast(Weight::Info, text);
        }
        let [w, h] = picture.size;
        let half = |side: u32| if side >= 64 { side / 2 } else { side };
        let cut = cut.unwrap_or(Cut {
            frame: [half(w), half(h)],
            gap: 0,
            edge: 0,
        });
        let sheet = cut.write();
        let mut sets: Vec<asset_settings::Set> = Vec::new();
        for path in [&["sheet", "frame"][..], &["sheet", "gap"], &["sheet", "edge"]] {
            sets.push((path, sheet.get(path[1]).cloned()));
        }
        self.set(editor, &sets, "Sprite sheet");
    }

    fn set(&self, editor: &mut Editor, sets: &[asset_settings::Set], label: &str) {
        set(editor, &self.name, sets, label);
    }

    fn canvas(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        picture: &Picture,
        said: &Map<String, Value>,
        cut: Option<Cut>,
    ) {
        let t = theme(ui);
        let pixels = vec2(picture.size[0] as f32, picture.size[1] as f32);
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        let fit = ((rect.size() - Vec2::splat(40.0)) / pixels)
            .min_elem()
            .clamp(0.01, 16.0);
        let mut zoom = self.zoom.unwrap_or(fit);
        if response.contains_pointer() {
            let scrolled = ui.input(|i| i.smooth_scroll_delta().y);
            let by = ui.input(egui::InputState::zoom_delta) * (scrolled * 0.004).exp();
            if (by - 1.0).abs() > 1e-4 {
                let at = ui.input(|i| i.pointer.hover_pos()).unwrap_or(rect.center()) - rect.center();
                let before = zoom;
                zoom = (zoom * by).clamp(0.05, 64.0);
                self.shift = at - (at - self.shift) * (zoom / before);
                self.zoom = Some(zoom);
            }
        }
        let hand = ui.input(|i| i.key_down(egui::Key::Space));
        let left = response.dragged_by(PointerButton::Primary);
        let pans = response.dragged() && (!left || hand || cut.is_none() && !self.pivot);
        if pans && self.from.is_none() {
            self.shift += response.drag_delta();
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        let shown = Rect::from_center_size(rect.center() + self.shift, pixels * zoom);
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 0.0, t.field);
        squares(&painter, shown.intersect(rect), t.panel, t.raised);
        let whole = Rect::from_min_size(Pos2::ZERO, pixels);
        picture.paint(&painter, whole, shown, Color32::WHITE);
        let view = Canvas { rect, shown, zoom };
        match cut {
            Some(cut) => self.frames(ui, &painter, &response, view, picture.size, said, cut, hand),
            None => self.marks(ui, editor, &painter, &response, view, said),
        }
    }

    /// The frames of a sheet, and picking them.
    #[allow(clippy::too_many_arguments)]
    fn frames(
        &mut self,
        ui: &Ui,
        painter: &egui::Painter,
        response: &egui::Response,
        view: Canvas,
        size: [u32; 2],
        said: &Map<String, Value>,
        cut: Cut,
        hand: bool,
    ) {
        let t = theme(ui);
        let [columns, rows] = cut.grid(size);
        if columns == 0 || rows == 0 {
            return;
        }
        let cell = |at: Pos2| {
            let at = view.pixel(at);
            cut.cell(size, at.x, at.y)
        };
        let keys = ui.input(|i| i.modifiers);
        let more = keys.shift || keys.command;
        let origin = ui.input(|i| i.pointer.press_origin());
        if response.drag_started_by(PointerButton::Primary) && !hand {
            let before = if more { self.picked.clone() } else { Vec::new() };
            self.from = origin.map(|at| (cell(at), before));
        }
        if let Some((from, before)) = &self.from {
            if let Some(to) = ui.input(|i| i.pointer.latest_pos()) {
                let new = cut.between(size, *from, cell(to));
                self.picked.clone_from(before);
                self.picked.retain(|f| !new.contains(f));
                self.picked.extend(new);
            }
            if !response.dragged() {
                self.from = None;
                self.clips.name_it();
            }
        } else if response.clicked()
            && let Some(at) = response.interact_pointer_pos()
        {
            let [x, y] = cell(at);
            let frame = y * columns + x;
            let there = self.picked.contains(&frame);
            if !more {
                self.picked.clear();
            }
            if !view.shown.contains(at) {
                self.picked.clear();
            } else if there && more {
                self.picked.retain(|f| *f != frame);
            } else if !there || self.picked.is_empty() {
                self.picked.push(frame);
            }
        }
        // Only what can be seen, of some thousand.
        let [first, last] = [view.rect.min, view.rect.max].map(cell);
        let faint = Stroke::new(1.0, t.text_faint.gamma_multiply(0.55));
        let used = self.clips.frames(said);
        let numbers = cut.frame[0].min(cut.frame[1]) as f32 * view.zoom >= 26.0;
        for y in first[1]..=last[1] {
            for x in first[0]..=last[0] {
                let frame = y * columns + x;
                let place = view.place(cut.rect(size, frame));
                if place.width() >= 4.0 {
                    painter.rect_stroke(place, 0.0, faint, StrokeKind::Middle);
                }
                if used.contains(&frame) {
                    painter.rect_stroke(
                        place.shrink(1.0),
                        0.0,
                        Stroke::new(1.0, t.accent.gamma_multiply(0.7)),
                        StrokeKind::Inside,
                    );
                }
                if numbers {
                    let font = theme::regular(10.0);
                    let at = place.min + vec2(3.0, 1.0);
                    painter.text(at + vec2(1.0, 1.0), Align2::LEFT_TOP, frame, font.clone(), t.field);
                    painter.text(at, Align2::LEFT_TOP, frame, font, t.text_dim);
                }
            }
        }
        for frame in &self.picked {
            let place = view.place(cut.rect(size, *frame));
            let line = Stroke::new(1.5, t.accent);
            painter.rect(place, 0.0, t.accent.gamma_multiply(0.22), line, StrokeKind::Inside);
        }
    }

    /// The point it hangs from, to be dragged, and the lines of the corners.
    fn marks(
        &mut self,
        ui: &Ui,
        editor: &mut Editor,
        painter: &egui::Painter,
        response: &egui::Response,
        view: Canvas,
        said: &Map<String, Value>,
    ) {
        let t = theme(ui);
        let corners = said.get("corners").and_then(Value::as_f64).unwrap_or(0.0) as f32 * view.zoom;
        if corners > 0.0 {
            let inner = view.shown.shrink(corners);
            let line = Stroke::new(1.0, t.guide);
            for x in [inner.left(), inner.right()] {
                painter.vline(x, view.shown.y_range(), line);
            }
            for y in [inner.top(), inner.bottom()] {
                painter.hline(view.shown.x_range(), y, line);
            }
        }
        let share = |i: usize| said.get("pivot").and_then(|p| p[i].as_f64()).unwrap_or(0.5) as f32;
        let at = view.shown.min + vec2(share(0), share(1)) * view.shown.size();
        let near = |p: Pos2| p.distance(at) < 11.0;
        let over = self.pivot || response.hover_pos().is_some_and(near);
        if response.drag_started_by(PointerButton::Primary) && ui.input(|i| i.pointer.press_origin()).is_some_and(near)
        {
            self.pivot = true;
        }
        if self.pivot {
            let names = [self.name.clone()];
            if let (Some(to), Ok(mut rows)) = (ui.input(|i| i.pointer.latest_pos()), Rows::new(ui, editor, &names)) {
                // On the edges between pixels; with Alt anywhere.
                let free = ui.input(|i| i.modifiers.alt);
                let pixel = view.pixel(to);
                let half = |v: f32| if free { v } else { (v * 2.0).round() / 2.0 };
                let whole = view.shown.size() / view.zoom;
                let value = [half(pixel.x) / whole.x, half(pixel.y) / whole.y].map(|v| v.clamp(-4.0, 5.0));
                let mut response = response.clone();
                if response.dragged() {
                    response.mark_changed();
                }
                let value = crate::json::nums(&value);
                rows.typed(ui, &response, In::Use, &["pivot"], value, "Pivot");
            }
            if !response.dragged() {
                self.pivot = false;
            }
        }
        let color = if over { t.accent } else { t.text };
        for (width, color) in [(3.5, t.field), (1.5, color)] {
            let line = Stroke::new(width, color);
            painter.circle_stroke(at, 5.0, line);
            for way in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
                painter.line_segment([at + way * 5.0, at + way * 10.0], line);
            }
        }
        if over {
            ui.ctx().set_cursor_icon(CursorIcon::Move);
            response
                .clone()
                .on_hover_text("The point it hangs from: where its entity is. Drag it.");
        }
    }
}

/// Where the image is in the tab.
#[derive(Clone, Copy)]
struct Canvas {
    rect: Rect,
    shown: Rect,
    zoom: f32,
}

impl Canvas {
    fn pixel(self, at: Pos2) -> Pos2 {
        ((at - self.shown.min) / self.zoom).to_pos2()
    }

    fn place(self, pixels: Rect) -> Rect {
        let at = |p: Pos2| self.shown.min + p.to_vec2() * self.zoom;
        Rect::from_min_max(at(pixels.min), at(pixels.max))
    }
}

/// Changes what is said of asset `name`, as one step to undo.
pub fn set(editor: &mut Editor, name: &str, sets: &[asset_settings::Set], label: &str) {
    asset_settings::settle(editor, true);
    let title = name.rsplit('/').next().unwrap_or(name);
    let label = format!("{label} of {title}");
    asset_settings::change(editor, In::Use, &[name.to_string()], label, &|_| sets.to_vec());
}

/// The pattern that shows where an image is see-through.
pub fn squares(painter: &egui::Painter, rect: Rect, a: Color32, b: Color32) {
    const SIDE: f32 = 12.0;
    if !rect.is_positive() {
        return;
    }
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    painter.rect_filled(rect, 0.0, a);
    let (columns, rows) = (
        (rect.width() / SIDE).ceil() as i32,
        (rect.height() / SIDE).ceil() as i32,
    );
    for y in 0..rows {
        for x in (y % 2..columns).step_by(2) {
            let at = pos2(rect.left() + x as f32 * SIDE, rect.top() + y as f32 * SIDE);
            painter.rect_filled(Rect::from_min_size(at, Vec2::splat(SIDE)), 0.0, b);
        }
    }
}
