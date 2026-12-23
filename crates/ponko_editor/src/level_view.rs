//! The view of a level: the picture the engine draws, the camera, the
//! tool in use, and the buttons that float over it.

use std::cell::RefCell;
use std::collections::HashMap;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Event, Frame, Key, Margin, MouseWheelUnit, PointerButton, Pos2,
    Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui,
};
use ponko::prelude::*;

use crate::commands::Command;
use crate::editor::Editor;
use crate::level::Level;
use crate::log::Level as Weight;
use crate::panels::files::DraggedFile;
use crate::panels::hierarchy;
use crate::stage::{Look, Place, Stage, entity_for_asset};
use crate::theme::{self, size, space, theme};
use crate::tools::{self, Mark, Tool, View, gizmo2d, gizmo3d};
use crate::view::{Camera, Kind};
use crate::{entities, icons, settings, transform, widgets};

/// The tools with their state, and the icons of each level: made when they
/// are first needed. Only the window's thread draws.
#[derive(Default)]
struct Kept {
    tools: HashMap<&'static str, Box<dyn Tool>>,
    marks: HashMap<String, (u64, Kind, usize, Vec<Mark>)>,
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::default();
}

fn color(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color::rgba(
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
        f32::from(a) / 255.0,
    )
}

/// Where something new goes: what the view looks at.
pub fn middle(level: &Level) -> Place {
    let camera = &level.camera;
    match camera.kind {
        Kind::Flat => Place::Flat(camera.center.round()),
        Kind::Solid => {
            // The ground in front, unless that is far away.
            let ray = gizmo3d::Ray::new(camera.position, camera.forward());
            let ground = gizmo3d::ground_point(&ray, 0.0, camera.distance);
            let near = ground.distance(camera.position) < camera.distance * 3.0;
            let at = if near { ground } else { camera.pivot() };
            Place::Solid((at * 2.0).round() / 2.0)
        }
    }
}

pub fn ui(ui: &mut Ui, editor: &mut Editor, name: &str) {
    let Some(mut level) = editor.take_level(name) else {
        return;
    };
    let shown = show(ui, editor, &mut level);
    editor.put_level(level);
    // Commands look for the level in the editor: only now it is back.
    if let Some((response, rect)) = shown {
        overlay(ui, editor, name, &response, rect);
        response.context_menu(|ui| hierarchy::menu(ui, editor));
    }
}

/// Draws the level and lets the tool have the mouse; where that was, once
/// there is something to see.
fn show(ui: &mut Ui, editor: &mut Editor, level: &mut Level) -> Option<(Response, Rect)> {
    let t = theme(ui);
    let scale = ui.ctx().pixels_per_point();
    let rect = ui.available_rect_before_wrap();
    // Whole pixels, so the picture is shown exactly as it is drawn.
    let snap = |v: f32| (v * scale).round() / scale;
    let rect = Rect::from_min_max(
        egui::pos2(snap(rect.left()), snap(rect.top())),
        egui::pos2(snap(rect.right()), snap(rect.bottom())),
    );
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    let info = egui::WidgetInfo::labeled(egui::Role::Image, true, format!("View of {}", level.title()));
    response.widget_info(|| info.clone());
    if response.is_pointer_button_down_on() {
        editor.set_active(&level.name);
        response.request_focus();
    }
    let size = vec2(rect.width(), rect.height());
    let pixels = [(size.x * scale).round() as u32, (size.y * scale).round() as u32];
    if pixels[0] < 8 || pixels[1] < 8 {
        return None;
    }
    ui.painter().rect_filled(rect, 0.0, t.view_2d);

    let assets = editor.project.as_ref().map(crate::project::Project::assets_folder);
    let gpu = editor.gpu.clone()?;
    let ready = level.stage(&gpu, assets.as_deref()).is_some();
    if !ready {
        let why = level.stage_error.clone().unwrap_or_default();
        ui.put(
            rect,
            egui::Label::new(RichText::new(format!("Can't draw the level: {why}")).color(t.error)),
        );
        return None;
    }
    // Sizes are known once the pictures and models are there.
    let loaded = level.stage_now().is_none_or(|s| s.progress().is_none());
    if let Some(framing) = level.framing.filter(|_| loaded) {
        level.framing = None;
        level.frame(framing, size);
    }
    let flying = steer(ui, &response, &mut level.camera, rect);
    let camera = level.camera;
    let look = Look {
        background: color(t.view_2d),
        grid: editor.grid,
        line: color(t.grid),
        axes: t.axes.map(color),
    };
    let marks = marks(level);
    let selected = level.selection.clone();
    let hidden = level.hidden.clone();
    let (doc, selection, stage) = level.parts();
    let stage = stage?;
    if let Some(picture) = stage.draw(&camera, pixels, scale, &look) {
        let whole = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
        ui.painter().image(picture, rect, whole, Color32::WHITE);
    }
    if stage.is_busy() {
        ui.ctx().request_repaint();
    }
    let lens = *stage.camera_3d();
    let snap = gizmo2d::Snap {
        // Command turns it around for the moment, as in other editors.
        on: editor.snapping != ui.input(|i| i.modifiers.command),
        ..if camera.kind == Kind::Flat {
            gizmo2d::Snap::pixels()
        } else {
            gizmo2d::Snap::default()
        }
    };
    let mut view = View {
        ui,
        response: &response,
        rect,
        doc,
        selection,
        stage,
        hidden: &hidden,
        camera,
        lens,
        snap,
        space: if editor.local_axes {
            gizmo2d::Space::Local
        } else {
            gizmo2d::Space::World
        },
        theme: t,
        marks: &marks,
    };
    if camera.kind == Kind::Flat {
        if editor.grid {
            grid(&view);
        }
        if let Some(window) = editor.project.as_ref().and_then(|p| p.window) {
            game_window(&view, window);
        }
    }
    draw_marks(&view);
    outlines(&mut view, selected.ids());
    let picks = crate::fields::picking(view.ui.ctx());
    if let Some(what) = &picks {
        pick_for_field(&mut view, what);
    }
    let free = picks.is_none() && !flying && !view.ui.input(|i| i.modifiers.alt || i.key_down(Key::Space));
    if free {
        KEPT.with_borrow_mut(|kept| {
            if let Some(def) = tools::all().into_iter().find(|d| d.id == editor.tool) {
                kept.tools.entry(def.id).or_insert_with(def.make).ui(&mut view);
            }
        });
    }
    drop_file(&mut view, editor);
    Some((response, rect))
}

/// Lets a click choose the entity a field of the inspector is to name.
fn pick_for_field(view: &mut View, what: &str) {
    let t = view.theme;
    let hovered = view.response.hover_pos().and_then(|p| {
        let at = p - view.rect.min;
        tools::pick::under(view, vec2(at.x, at.y)).first().copied()
    });
    if let Some(id) = hovered {
        outlines(view, &[id]);
    }
    let banner = match hovered {
        Some(id) => format!("{what}: {}", view.doc.label(id)),
        None => format!("Click the entity for {what}, or press Escape"),
    };
    let font = theme::medium(size::BODY);
    let galley = view.painter().layout_no_wrap(banner, font, t.text);
    let place = view.rect.center_top() + egui::vec2(0.0, 58.0);
    let rect = Align2::CENTER_CENTER.anchor_size(place, galley.size() + egui::vec2(24.0, 12.0));
    let round = CornerRadius::same(space::ROUND);
    let line = Stroke::new(1.0, t.accent);
    view.painter().rect(rect, round, t.raised, line, StrokeKind::Inside);
    view.painter().galley(rect.min + egui::vec2(12.0, 6.0), galley, t.text);
    view.ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    if view.response.clicked() && hovered.is_some() {
        crate::fields::picked(view.ui.ctx(), hovered);
    }
}

/// Moves the camera with the mouse and the keys; whether it is flying.
fn steer(ui: &Ui, response: &Response, camera: &mut Camera, rect: Rect) -> bool {
    let (delta, keys, dt) = ui.input(|i| (i.pointer.delta(), i.modifiers, i.stable_dt.min(0.05)));
    let delta = vec2(delta.x, delta.y);
    let space_held = ui.input(|i| i.key_down(Key::Space)) && !ui.ctx().text_edit_focused();
    let left = response.dragged_by(PointerButton::Primary);
    let right = response.dragged_by(PointerButton::Secondary);
    let pan = response.dragged_by(PointerButton::Middle) || (left && space_held);
    let solid = camera.kind == Kind::Solid;
    let mut flying = false;
    if pan || (!solid && right) || (solid && left && keys.alt && keys.shift) {
        camera.pan(delta, rect.height());
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    } else if solid && left && keys.alt {
        camera.orbit(delta);
    } else if solid && (right || (response.is_pointer_button_down_on() && ui.input(|i| i.pointer.secondary_down()))) {
        flying = true;
        camera.turn(delta);
        let held = |key| ui.input(|i| i.key_down(key));
        let axis = |plus, minus| f32::from(u8::from(held(plus))) - f32::from(u8::from(held(minus)));
        let step = vec3(axis(Key::D, Key::A), axis(Key::E, Key::Q), axis(Key::W, Key::S));
        if step != Vec3::ZERO {
            let speed = camera.distance.clamp(2.0, 60.0) * if keys.shift { 3.0 } else { 0.9 };
            camera.fly(step.normalize() * speed * dt);
            ui.ctx().request_repaint();
        }
    } else if space_held && response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }
    if !response.contains_pointer() {
        return flying;
    }
    let pointer = ui.input(|i| i.pointer.hover_pos()).unwrap_or(rect.center()) - rect.center();
    let pointer = vec2(pointer.x, pointer.y);
    let pinch = ui.input(egui::InputState::zoom_delta);
    if (pinch - 1.0).abs() > 1e-4 {
        camera.zoom_by(pinch, pointer);
        return flying;
    }
    let wheel: Vec<(MouseWheelUnit, egui::Vec2)> = ui.input(|i| {
        let wheel = |event: &Event| match event {
            Event::MouseWheel { unit, delta, .. } => Some((*unit, *delta)),
            _ => None,
        };
        i.events.iter().filter_map(wheel).collect()
    });
    for (unit, by) in wheel {
        match unit {
            // A mouse's wheel zooms; two fingers on a trackpad slide.
            MouseWheelUnit::Line | MouseWheelUnit::Page => camera.zoom_by(1.12f32.powf(by.y), pointer),
            MouseWheelUnit::Point if solid && !keys.shift => camera.orbit(vec2(by.x, by.y)),
            MouseWheelUnit::Point => camera.pan(vec2(by.x, by.y), rect.height()),
        }
    }
    flying
}

/// The entities that need an icon to be seen: lights, sounds, empty ones.
fn marks(level: &Level) -> Vec<Mark> {
    let kind = level.camera.kind;
    let now = (level.doc.revision(), kind, level.hidden.len());
    KEPT.with_borrow_mut(|kept| {
        let (revision, of, hidden, marks) = kept
            .marks
            .entry(level.name.clone())
            .or_insert_with(|| (u64::MAX, kind, 0, Vec::new()));
        if (*revision, *of, *hidden) != now {
            (*revision, *of, *hidden) = now;
            let doc = &level.doc;
            *marks = doc
                .ids()
                .iter()
                .filter(|id| !level.hidden.contains(id))
                .filter_map(|&id| {
                    let entity = doc.entity(id)?;
                    let at = match kind {
                        Kind::Flat if entity.has("Transform2D") && !entity.has("Sprite") => {
                            Place::Flat(transform::world_2d(doc, id)?.position)
                        }
                        Kind::Solid if entity.has("Transform3D") && !entity.has("Model") => {
                            Place::Solid(transform::world_3d(doc, id)?.position)
                        }
                        _ => return None,
                    };
                    Some(Mark { id, at })
                })
                .collect();
        }
        marks.clone()
    })
}

fn draw_marks(view: &View) {
    let t = view.theme;
    let painter = view.painter();
    for mark in view.marks {
        let Some(at) = view.project(mark.at) else { continue };
        let at = view.on_screen(at);
        if !view.rect.expand(12.0).contains(at) {
            continue;
        }
        let Some(entity) = view.doc.entity(mark.id) else {
            continue;
        };
        let (icon, look) = entities::icon(entity);
        let line = if view.selection.contains(mark.id) {
            t.accent
        } else {
            t.line
        };
        painter.circle(at, 11.0, t.panel.gamma_multiply(0.85), Stroke::new(1.5, line));
        painter.text(
            at,
            Align2::CENTER_CENTER,
            icon,
            theme::regular(size::BODY),
            look.color(&t),
        );
    }
}

/// Lines a round number of units apart, never closer than a few points.
fn grid(view: &View) {
    let t = view.theme;
    let painter = view.painter();
    let (camera, size) = (view.camera, view.size());
    let mut step = 1.0;
    while step * camera.zoom < 9.0 {
        step *= 10.0;
    }
    let strength = ((step * camera.zoom - 9.0) / 40.0).clamp(0.0, 1.0);
    let (min, max) = (camera.to_world(Vec2::ZERO, size), camera.to_world(size, size));
    for (step, alpha) in [(step, 0.05 + 0.05 * strength), (step * 10.0, 0.15)] {
        let line = Stroke::new(1.0, t.grid.gamma_multiply(alpha));
        for axis in 0..2 {
            let (first, last) = ((min[axis] / step).floor() as i64, (max[axis] / step).ceil() as i64);
            for i in first..=last.min(first + 2000) {
                let mut at = Vec2::ZERO;
                at[axis] = i as f32 * step;
                let at = view.on_screen(camera.to_view(at, size));
                if axis == 0 {
                    painter.vline(at.x, view.rect.y_range(), line);
                } else {
                    painter.hline(view.rect.x_range(), at.y, line);
                }
            }
        }
    }
    let zero = view.on_screen(camera.to_view(Vec2::ZERO, size));
    painter.hline(
        view.rect.x_range(),
        zero.y,
        Stroke::new(1.0, t.axes[0].gamma_multiply(0.55)),
    );
    painter.vline(
        zero.x,
        view.rect.y_range(),
        Stroke::new(1.0, t.axes[1].gamma_multiply(0.55)),
    );
}

/// The part of the world the game's window shows when it starts.
fn game_window(view: &View, window: [f32; 2]) {
    let t = view.theme;
    let corner = |at: Vec2| view.on_screen(view.camera.to_view(at, view.size()));
    let rect = Rect::from_min_max(corner(Vec2::ZERO), corner(vec2(window[0], window[1])));
    let painter = view.painter();
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.5, t.kind_2d.gamma_multiply(0.7)),
        StrokeKind::Outside,
    );
    if rect.width() > 160.0 {
        let text = format!("Game window  {} × {}", window[0], window[1]);
        let at = rect.right_top() - egui::vec2(0.0, 5.0);
        painter.text(at, Align2::RIGHT_BOTTOM, text, theme::regular(size::SMALL), t.kind_2d);
    }
}

/// Lines around the selected entities.
fn outlines(view: &mut View, ids: &[u64]) {
    let t = view.theme;
    let painter = view.painter();
    let primary = ids.last().copied();
    // Around thousands, single boxes say nothing.
    for &id in ids.iter().rev().take(400) {
        let color = if Some(id) == primary {
            t.accent
        } else {
            t.accent.gamma_multiply(0.6)
        };
        let line = Stroke::new(1.5, color);
        if view.is_solid() {
            let (Some(shape), Some(at)) = (view.stage.shape(view.doc, id), transform::world_3d(view.doc, id)) else {
                continue;
            };
            let corners = shape.corners(&at).map(|c| view.project(Place::Solid(c)));
            for (a, b) in EDGES {
                if let (Some(a), Some(b)) = (corners[a], corners[b]) {
                    painter.line_segment([view.on_screen(a), view.on_screen(b)], line);
                }
            }
        } else if let Some(quad) = view.stage.quad_2d(view.doc, id) {
            let points = quad.map(|at| view.on_screen(view.camera.to_view(at, view.size())));
            painter.add(Shape::closed_line(points.to_vec(), line));
        }
    }
}

/// The edges of a box between the corners `Shape::corners` gives.
const EDGES: [(usize, usize); 12] = [
    (0, 1),
    (1, 2),
    (2, 3),
    (3, 0),
    (4, 5),
    (5, 6),
    (6, 7),
    (7, 4),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

/// Takes a file dragged from the Files panel into the level.
fn drop_file(view: &mut View, editor: &mut Editor) {
    let Some(over) = view.response.dnd_hover_payload::<DraggedFile>() else {
        return;
    };
    let Some(pointer) = view.ui.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let pointer = view.local(pointer);
    let place = if view.is_solid() {
        Place::Solid(gizmo3d::ground_point(&view.ray(pointer), 0.0, view.camera.distance))
    } else {
        Place::Flat(view.world_2d(pointer).round())
    };
    let entity = entity_for_asset(&over.0, place);
    let t = view.theme;
    let line = if entity.is_some() { t.accent } else { t.line };
    view.painter()
        .rect_stroke(view.rect, 0.0, Stroke::new(2.0, line), StrokeKind::Inside);
    if let Some(at) = view.project(place).filter(|_| entity.is_some()) {
        view.painter()
            .circle_stroke(view.on_screen(at), 9.0, Stroke::new(1.5, t.accent));
    }
    if let Some(file) = view.response.dnd_release_payload::<DraggedFile>() {
        match entity {
            Some(entity) => {
                let label = format!("Add {}", entity.label());
                let id = view.doc.edit(label, |tx| tx.spawn(entity, None));
                view.selection.set([id]);
            }
            None => {
                let (kind, of) = if view.is_solid() {
                    ("3D", "models")
                } else {
                    ("2D", "images")
                };
                let text = format!("{} can't be put here: a {kind} view takes {of}.", file.0);
                editor.toast(Weight::Warn, text);
            }
        }
    }
}

/// A group of buttons that floats over the view.
fn island(ui: &mut Ui, at: Rect, right: bool, add: impl FnOnce(&mut Ui)) -> Rect {
    let t = theme(ui);
    let layout = if right {
        egui::Layout::right_to_left(egui::Align::Min)
    } else {
        egui::Layout::left_to_right(egui::Align::Min)
    };
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at).layout(layout));
    let frame = Frame::new()
        .fill(t.panel.gamma_multiply(0.94))
        .stroke(Stroke::new(1.0, t.line))
        .corner_radius(CornerRadius::same(space::ROUND_LARGE - 1))
        .inner_margin(Margin::same(3));
    let shown = frame.show(&mut child, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            add(ui);
        });
    });
    // A click between the buttons doesn't go through to the level.
    ui.interact(shown.response.rect, child.scope_id().with("island"), Sense::hover());
    shown.response.rect
}

fn overlay(ui: &mut Ui, editor: &mut Editor, name: &str, response: &Response, rect: Rect) {
    let t = theme(ui);
    let inner = rect.shrink(10.0);
    let top = Rect::from_min_size(inner.min, egui::vec2(inner.width(), 34.0));
    let mut now = editor.tool;
    island(ui, top, false, |ui| {
        for def in tools::all() {
            let hint = format!("{}   {}", def.name, def.key.name());
            if widgets::icon_button(ui, def.icon, now == def.id, &hint).clicked() {
                now = def.id;
            }
        }
        ui.add_space(space::S);
        let (x, y) = (ui.cursor().left(), ui.max_rect().y_range());
        ui.painter().vline(x, y.shrink(5.0), Stroke::new(1.0, t.line));
        ui.add_space(space::S);
        let on = editor.snapping;
        widgets::command_button(ui, editor, "view.snap", on);
        let local = editor.local_axes;
        widgets::command_button(ui, editor, "view.local", local);
    });
    editor.tool = now;
    let mut kind = editor.level_named(name).map_or(Kind::Flat, |level| level.camera.kind);
    let right = island(ui, top, true, |ui| {
        let grid = editor.grid;
        widgets::command_button(ui, editor, "view.grid", grid);
        widgets::command_button(ui, editor, "view.frame_all", false);
        ui.add_space(space::S);
        for (of, name) in [(Kind::Solid, "3D"), (Kind::Flat, "2D")] {
            let on = kind == of;
            let text = RichText::new(name).font(theme::medium(size::BODY));
            let text = text.color(if on { t.accent } else { t.text_dim });
            let button = egui::Button::new(text)
                .fill(if on { t.selected } else { Color32::TRANSPARENT })
                .stroke(Stroke::NONE)
                .min_size(egui::vec2(32.0, space::ROW + 2.0));
            if ui.add(button).clicked() {
                kind = of;
            }
        }
    });
    let Some(mut level) = editor.take_level(name) else {
        return;
    };
    level.camera.kind = kind;
    more(ui, editor, &mut level, response, rect, right);
    editor.put_level(level);
    // The tools' own keys.
    let quiet = !ui.ctx().text_edit_focused() && editor.palette.is_none();
    let steady = ui.input(|i| !i.pointer.secondary_down() && i.modifiers.is_none());
    if quiet && steady && editor.level_is_active(name) {
        for def in tools::all() {
            if ui.input(|i| i.key_pressed(def.key)) {
                editor.tool = def.id;
            }
        }
    }
}

/// What the buttons leave room for: the axes, news about the level, and
/// where the pointer is.
fn more(ui: &mut Ui, editor: &mut Editor, level: &mut Level, response: &Response, rect: Rect, right: Rect) {
    let t = theme(ui);
    let inner = rect.shrink(10.0);
    if level.camera.kind == Kind::Solid {
        compass(
            ui,
            egui::pos2(right.right() - 38.0, right.bottom() + 50.0),
            &mut level.camera,
        );
    }
    if level.outside.is_some() {
        let text = format!("Another program changed {}.", level.title());
        let answer = notice(
            ui,
            inner,
            icons::WARNING,
            t.warn,
            &text,
            ["Take the file's", "Keep mine"],
        );
        match answer {
            Some(true) => {
                if let Err(error) = level.take_outside() {
                    editor.toast(Weight::Error, format!("The file can't be read as a level: {error}"));
                }
            }
            Some(false) => level.keep_mine(),
            None => {}
        }
    } else if let Some(offer) = level.offers.first() {
        let text = format!("Unsaved work from {} was kept.", settings::ago(offer.when));
        let icon = icons::CLOCK_COUNTER_CLOCKWISE;
        let answer = notice(ui, inner, icon, t.accent, &text, ["Restore", "Discard"]);
        if let Some(take) = answer
            && let Err(error) = level.recover(take)
        {
            editor.toast(Weight::Error, format!("Can't restore it: {error}"));
        }
    } else if level.doc.is_empty() {
        let at = rect.center() + egui::vec2(0.0, 24.0);
        ui.painter().text(
            at,
            Align2::CENTER_CENTER,
            "An empty level",
            theme::medium(size::TITLE),
            t.text_dim,
        );
        let keys = crate::commands::find("entity.add").and_then(|c: &Command| c.keys);
        let keys = keys.map_or_else(String::new, |k| ui.ctx().format_shortcut(&k));
        let hint = format!("Press {keys} to add an entity, or drag a file here");
        ui.painter().text(
            at + egui::vec2(0.0, 24.0),
            Align2::CENTER_CENTER,
            hint,
            theme::regular(size::BODY),
            t.text_faint,
        );
    }
    // Where the pointer is, and how large things are.
    if level.camera.kind == Kind::Flat {
        let size = vec2(rect.width(), rect.height());
        let mut text = format!("{:.0} %", level.camera.zoom * 100.0);
        if let Some(at) = response.hover_pos() {
            let at = level.camera.to_world(vec2(at.x - rect.left(), at.y - rect.top()), size);
            text = format!("{:.0}, {:.0}    {text}", at.x, at.y);
        }
        ui.painter().text(
            inner.left_bottom(),
            Align2::LEFT_BOTTOM,
            text,
            theme::mono(size::SMALL),
            t.text_faint,
        );
    }
}

/// A question about the level in a bar over the view: whether the first of
/// the two answers was clicked, or the second.
fn notice(ui: &mut Ui, over: Rect, icon: &str, color: Color32, text: &str, answers: [&str; 2]) -> Option<bool> {
    let id = ui.scope_id().with(("notice", text));
    let width = ui.data(|d| d.get_temp(id)).unwrap_or(430.0);
    let at = egui::pos2(over.center().x, over.top() + 62.0);
    let bar = Rect::from_center_size(at, egui::vec2(width, 36.0));
    let mut answer = None;
    let shown = island(ui, bar, false, |ui| {
        ui.add_space(space::S);
        ui.label(RichText::new(icon).color(color));
        ui.label(text);
        if widgets::main_button(ui, "", answers[0]).clicked() {
            answer = Some(true);
        }
        if ui.button(answers[1]).clicked() {
            answer = Some(false);
        }
    });
    if (shown.width() - width).abs() > 0.5 {
        // Known now: in the middle from the next frame on.
        ui.data_mut(|d| d.insert_temp(id, shown.width()));
        ui.ctx().request_repaint();
    }
    answer
}

/// The three axes as the camera sees them; a click looks along one.
fn compass(ui: &mut Ui, center: Pos2, camera: &mut Camera) {
    let t = theme(ui);
    let turn = camera.rotation().inverse();
    let mut ends: Vec<(Vec3, usize, bool)> = Vec::new();
    for i in 0..3 {
        let mut axis = Vec3::ZERO;
        axis[i] = 1.0;
        ends.push((turn * axis, i, true));
        ends.push((turn * -axis, i, false));
    }
    ends.sort_by(|a, b| a.0.z.total_cmp(&b.0.z));
    let painter = ui.painter().clone();
    painter.circle_filled(center, 37.0, t.panel.gamma_multiply(0.45));
    for (at, i, positive) in ends {
        let end = center + egui::vec2(at.x, -at.y) * 27.0;
        // What points away is fainter.
        let color = t.axes[i].gamma_multiply(0.55 + 0.45 * (at.z * 0.5 + 0.5));
        let spot = ui.interact(
            Rect::from_center_size(end, egui::Vec2::splat(17.0)),
            ui.scope_id().with(("compass", i, positive)),
            Sense::click(),
        );
        if positive {
            painter.line_segment([center, end], Stroke::new(2.0, color));
            painter.circle_filled(end, 8.5, if spot.hovered() { t.text } else { color });
            let name = ["X", "Y", "Z"][i];
            painter.text(end, Align2::CENTER_CENTER, name, theme::semibold(10.5), t.base);
        } else {
            let fill = if spot.hovered() { t.text } else { t.panel };
            painter.circle(end, 6.0, fill, Stroke::new(1.5, color));
        }
        if spot.clicked() {
            let pivot = camera.pivot();
            let side = if positive { 0.0 } else { std::f32::consts::PI };
            (camera.yaw, camera.pitch) = match i {
                0 => (std::f32::consts::FRAC_PI_2 + side, 0.0),
                1 if positive => (camera.yaw, -std::f32::consts::FRAC_PI_2 + 0.0001),
                1 => (camera.yaw, std::f32::consts::FRAC_PI_2 - 0.0001),
                _ => (side, 0.0),
            };
            camera.look_at(pivot);
        }
    }
}

/// Whether the stage has nothing left to load or draw.
pub fn is_settled(stage: Option<&Stage>) -> bool {
    stage.is_none_or(|stage| !stage.is_busy())
}
