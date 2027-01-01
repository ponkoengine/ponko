//! The view of a level: the picture the engine draws, the camera, and the
//! tool in use. What floats over it is in `overlay.rs`.

use std::cell::RefCell;
use std::collections::HashMap;

use eframe::egui::{
    self, Align2, Color32, CursorIcon, Event, EventFilter, Key, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2,
    Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui,
};
use ponko::prelude::*;

use crate::document::Id;
use crate::editor::{Editor, Request};
use crate::import::Target;
use crate::level::{Level, Parts};
use crate::log::Level as Weight;
use crate::settings::Mouse;
use crate::stage::{self, Eye, Inset, Look, Place};
use crate::theme::{self, size, theme};
use crate::tools::dots::Dots;
use crate::tools::gizmo::Ray;
use crate::tools::{self, Tool, View, nudge, pick, transform};
use crate::view::{Camera, Kind};
use crate::{dots, effects, entities, icons, keys, marks, overlay, painter, placing, timelines};

thread_local! {
    /// The tools with their state, made when they are first needed. Only
    /// the window's thread draws.
    static TOOLS: RefCell<HashMap<&'static str, Box<dyn Tool>>> = RefCell::default();
    /// What drags the sizes of components, beside each of them.
    static DOTS: RefCell<Dots> = RefCell::default();
}

/// Whether the pointer is on a dot, or drags one.
fn has_dot() -> bool {
    DOTS.with_borrow(Dots::has_handle)
}

/// Takes the point of a polygon or a path out that was clicked last;
/// whether there was one.
pub fn remove_point(editor: &mut Editor) -> bool {
    let catalog = std::mem::take(&mut editor.catalog);
    let done = editor
        .level_mut()
        .and_then(|level| DOTS.with_borrow_mut(|dots| dots.remove_chosen(&mut level.doc, &catalog)));
    editor.catalog = catalog;
    if done == Some(false) {
        editor.toast(Weight::Info, "It needs the points that are left");
    }
    done.is_some()
}

/// Lets `with` have the tool called `id`.
pub fn with_tool<R>(id: &str, with: impl FnOnce(&mut dyn Tool) -> R) -> Option<R> {
    let def = tools::all().into_iter().find(|d| d.id == id)?;
    TOOLS.with_borrow_mut(|tools| Some(with(tools.entry(def.id).or_insert_with(def.make).as_mut())))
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
            let ray = Ray::new(camera.position, camera.forward());
            let ground = ray.ground(0.0, camera.distance);
            let near = ground.distance(camera.position) < camera.distance * 3.0;
            let at = if near { ground } else { camera.pivot() };
            let at = (at * 2.0).round() / 2.0;
            let height = level
                .stage_now()
                .and_then(|stage| pick::terrain(&level.doc, stage, at, |_| true));
            Place::Solid(height.map_or(at, |y| at.with_y((y * 1000.0).round() / 1000.0)))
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
        overlay::ui(ui, editor, name, &response, rect);
        if !takes_right(editor) {
            response.context_menu(|ui| overlay::context_menu(ui, editor, name));
        }
        tool_keys(ui, editor, name);
    }
}

/// Whether the right button is the tool's.
fn takes_right(editor: &Editor) -> bool {
    with_tool(editor.tool, |tool| tool.takes_right()).unwrap_or(false)
}

/// The letters of the tools.
fn tool_keys(ui: &Ui, editor: &mut Editor, name: &str) {
    let quiet = !ui.ctx().text_edit_focused() && !editor.is_covered() && !editor.panel_has_keys() && !editor.tool_busy;
    let steady = ui.input(|i| !i.pointer.secondary_down());
    if quiet && steady && editor.level_is_active(name) {
        let own = with_tool(editor.tool, |tool| tool.has_keys()).unwrap_or(false);
        for def in tools::all() {
            let now = editor.tool == def.id;
            // One with keys of its own ends with the key it began with.
            let counts = now || !own && (def.id != painter::TILES || painter::can_start(editor));
            if counts && ui.input(|i| keys::is_pressed(i, &format!("tool.{}", def.id))) {
                editor.tool = if now && own { "select" } else { def.id };
            }
        }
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
    // The arrows move what is selected, not the focus.
    let paints = editor.tool == painter::TILES;
    let builds = editor.tool == crate::blocks::BLOCKS || editor.tool == crate::land::TERRAIN;
    let made_with = level
        .selection
        .primary()
        .and_then(|id| tools::made_with(&level.doc, id));
    let own = EventFilter {
        tab: paints || builds || made_with.is_some(),
        horizontal_arrows: true,
        vertical_arrows: true,
        escape: true,
    };
    let tab = own.tab && !ui.ctx().text_edit_focused() && editor.level_is_active(&level.name);
    if tab && ui.input(|i| i.key_pressed(Key::Tab)) {
        response.request_focus();
        // The tiles have the key for themselves.
        if let Some(tool) = made_with.filter(|tool| *tool != painter::TILES) {
            level.selection.primary().into_iter().for_each(tools::path::go_on);
            editor.tool = if editor.tool == tool { "select" } else { tool };
        } else if builds {
            editor.tool = "select";
        }
    }
    ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, own));
    level.seen = ui.ctx().cumulative_frame_nr();
    let size = vec2(rect.width(), rect.height());
    let pixels = [(size.x * scale).round() as u32, (size.y * scale).round() as u32];
    if pixels[0] < 8 || pixels[1] < 8 {
        return None;
    }
    ui.painter().rect_filled(rect, 0.0, t.view_2d);

    let assets = editor.project.as_ref().map(crate::project::Project::assets_folder);
    let gpu = editor.gpu.clone()?;
    if level.stage(&gpu, assets.as_deref()).is_none() {
        let why = level.stage_error.clone().unwrap_or_default();
        let why = RichText::new(format!("Can't draw the level: {why}")).color(t.error);
        ui.put(rect, egui::Label::new(why));
        return None;
    }
    // Sizes are known once the pictures and models are there.
    let loaded = level.stage_now().is_none_or(|s| s.progress().is_none());
    let window = editor.project.as_ref().and_then(|p| p.sizes.world());
    if let Some(framing) = level.framing.filter(|_| loaded) {
        level.framing = None;
        level.frame(framing, size, Vec2::from(window.unwrap_or([800.0, 600.0])));
    }
    level.size = size;
    let options = editor.workspace.options;
    let active = editor.level_is_active(&level.name);
    let keys_are_free = has_keys(ui.ctx(), editor);
    let name = level.name.clone();
    let placing = editor.placer.is_busy(&name);
    let taken = if placing {
        Taken::All
    } else if takes_right(editor) && camera_is_flat(level) {
        let hand = !editor.tool_busy && ui.input(|i| keys::is_down(i, "view.hand"));
        if hand { Taken::Nothing } else { Taken::Both }
    } else if with_tool(editor.tool, |tool| tool.takes_wheel()).unwrap_or(false) {
        Taken::All
    } else if editor.tool_busy || with_tool(editor.tool, |tool| tool.has_handle()).unwrap_or(false) || has_dot() {
        Taken::Left
    } else {
        Taken::Nothing
    };
    let flying = steer(ui, &response, &mut level.camera, rect, taken, editor.settings.mouse());
    if !editor.tool_busy {
        level.go_along();
    }
    let camera = level.camera;
    let window_size = Vec2::from(window.unwrap_or([800.0, 600.0]));
    let sees = level.selection.is_empty() && options.camera && !level.doc.is_prefab() && !builds;
    let shots = editor
        .timelines
        .open
        .as_ref()
        .filter(|open| timelines::scene::has_shots(&open.json));
    let inset = if sees || shots.is_some() {
        start_camera(level, rect, window_size, shots)
    } else {
        None
    };
    // Fire and sparks add their light, which only shows on something dark.
    let night = effects::is_effect(&level.doc);
    let back = if night { theme::Theme::DARK } else { t };
    let look = Look {
        inset: inset.map(|(_, inset)| inset),
        background: color(back.view_2d),
        night,
        lamp: false,
        options,
        line: color(back.grid),
        axes: back.axes.map(color),
    };
    if placing {
        // A line would hide much of what is put down.
        level.hover = None;
    }
    let is_prefab = level.doc.is_prefab();
    let around = around(level, &t);
    let paths = level.paths.update(&level.doc, &level.hidden, camera.kind);
    let mut icons = std::mem::take(&mut level.marks);
    let mut play = std::mem::take(&mut level.effects);
    let mut parts = level.at_hand();
    let stage = parts.stage.as_deref_mut()?;
    let lines = if camera.kind == Kind::Solid && !builds {
        around.iter().map(|&(id, c)| (id, color(c))).collect()
    } else {
        Vec::new()
    };
    editor.texts.speak(stage);
    stage.show_backdrops(options.backdrops, parts.selection.ids());
    let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|at| rect.contains(*at));
    let pointer = pointer.map(|at| vec2(at.x - rect.left(), at.y - rect.top()));
    let eye = *stage.lens();
    let seconds = ui.input(|i| if i.focused { i.stable_dt.min(0.1) } else { 0.0 });
    let around_it = effects::player::Around {
        doc: parts.doc,
        selected: parts.selection.ids(),
        seconds,
        pointer: &|stands| match camera.kind {
            Kind::Flat => Some(camera.to_world(pointer?, size).extend(0.0)),
            Kind::Solid => {
                // On the wall through it that faces the camera.
                let ray = Ray::from_screen(&eye, pointer?);
                let toward = ray.dir.dot(camera.forward());
                Some(ray.at((stands - ray.from).dot(camera.forward()) / toward))
            }
        },
        sees: &|min, max| camera.sees(min, max, size),
    };
    // Building with blocks has its own way to see inside.
    let inside = options.inside && camera.kind == Kind::Solid && !builds;
    let moves = ui.input(|i| i.pointer.primary_down());
    stage.see_inside(inside.then(|| camera.eye()), parts.selection.ids(), moves);
    let away = play.work(stage, &around_it);
    let picture = stage.draw(&camera, pixels, scale, &look, lines);
    away.back(stage);
    if let Some(picture) = picture {
        let whole = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
        ui.painter().image(picture, rect, whole, Color32::WHITE);
    }
    if stage.is_busy() {
        ui.ctx().request_repaint();
    }
    let lens = *stage.lens();
    if let Some(at) = pointer.filter(|_| camera.kind == Kind::Solid) {
        stage.pose_near(&Ray::from_screen(&lens, at));
    }
    let marks = icons.update(&mut parts, &camera, size, &options, |stage, id| {
        let spot = stage.spot(id)?;
        match camera.kind {
            Kind::Flat => Some(camera.to_view(spot.flat?.position, size)),
            Kind::Solid => crate::view::project(&lens, spot.solid?.position),
        }
    });
    let idle = ui.interact(
        Rect::from_min_size(rect.min, egui::Vec2::ZERO),
        response.id.with("idle"),
        Sense::hover(),
    );
    let Parts {
        doc,
        selection,
        stage,
        locked,
        hover,
        caught,
        copied,
        again,
        ..
    } = parts;
    let mut view = View {
        ui,
        response: &response,
        idle: &idle,
        rect,
        doc,
        selection,
        stage: stage?,
        locked,
        hover,
        caught,
        copied,
        again,
        camera,
        lens,
        options,
        theme: t,
        scales: editor.tool == "scale",
        marks: &marks,
        paths: &paths,
        active,
        keys: active && keys_are_free,
    };
    if camera.kind == Kind::Flat {
        if options.grid && !paints {
            grid(&view);
        }
        // The window has no place in a prefab, which can be anywhere.
        if let Some(window) = window.filter(|_| !is_prefab) {
            let look = view.doc.resources().get("LevelLook");
            let start = look.and_then(|look| dots::start_2d(look, window_size));
            // While it can be dragged it is drawn with its dots.
            if start.is_none() || !sees {
                game_window(&view, window, start);
            }
        }
        if !paints {
            outlines(&mut view, &around);
        }
    }
    missing(&view);
    marks::draw(&view, paints, night);
    tools::path::draw_all(&view);
    let picks = crate::fields::picking(view.ui.ctx());
    let listed = if let Some(what) = &picks {
        pick_for_field(&mut view, what);
        None
    } else if placing {
        None
    } else {
        use_tool(&mut view, editor, window_size, flying, active);
        if taken == Taken::Both {
            None
        } else {
            under_right_click(&mut view)
        }
    };
    let words = |key: &str| editor.texts.said(key).map(|said| said.to_string());
    let clicked = listed.as_ref().and_then(|_| Some(place_at(&view, view.pointer()?)));
    padlock(&mut view);
    if let (Some((place, _)), Some(picture)) = (inset, picture) {
        let filming = editor
            .timelines
            .open
            .as_ref()
            .filter(|open| timelines::scene::has_shots(&open.json));
        frame_inset(&view, picture, place, filming.is_some());
        if let Some(open) = filming {
            timelines::scene::draw_captions(view.ui, open, place, words);
        }
    }
    if editor.timelines.open.as_ref().is_some_and(|open| open.recording) {
        // What is changed in here goes into the animation now.
        let line = Stroke::new(2.0, t.error);
        view.painter().rect_stroke(rect, 0.0, line, StrokeKind::Inside);
    }
    if let Some(open) = &editor.timelines.open
        && !timelines::scene::has_shots(&open.json)
    {
        timelines::scene::draw_captions(view.ui, open, rect, words);
    }
    placing::ui(&mut view, editor, &name);
    from_outside(&view, editor, &name);
    if view.doc.has_changes() {
        // The tool changed something this frame's picture doesn't show yet.
        view.ui.ctx().request_repaint();
    }
    level.marks = icons;
    level.effects = play;
    if with_tool(editor.tool, |tool| tool.wants_copy()).unwrap_or(false) {
        // The drag that goes on with the copies is part of the same step.
        let before = level.selection.ids().to_vec();
        // The copies are of what the level has, not of what is shown.
        level.doc.unpose();
        entities::duplicate(level, &editor.catalog);
        level.doc.reopen(transform::DRAG);
        level.copied = Some(before);
    }
    if let Some(listed) = listed {
        level.listed = listed;
        level.clicked = clicked;
    }
    Some((response, rect))
}

/// Lets a click choose the entity a field of the inspector is to name.
fn pick_for_field(view: &mut View, what: &str) {
    let hovered = view.pointer().and_then(|at| pick::under(view, at).first().copied());
    *view.hover = hovered;
    let banner = match hovered {
        Some(id) => format!("{what}: {}", view.doc.label(id)),
        None => format!("Click the entity for {what}, or press Escape"),
    };
    placing::note(view, &banner, true);
    view.ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    if view.response.clicked() && hovered.is_some() {
        crate::fields::picked(view.ui.ctx(), hovered);
    }
}

/// Whether keys are for the view, not for a text box or something over it.
fn has_keys(ctx: &egui::Context, editor: &Editor) -> bool {
    !editor.is_covered()
        && !editor.panel_has_keys()
        && !editor.drawer
        && editor.leaving.is_none()
        && !ctx.text_edit_focused()
        && !egui::Popup::is_any_open(ctx)
}

fn camera_is_flat(level: &Level) -> bool {
    level.camera.kind == Kind::Flat
}

/// Gives the tool the pointer, and Escape.
fn use_tool(view: &mut View, editor: &mut Editor, window: Vec2, flying: bool, active: bool) {
    let solid = view.is_solid();
    let handle = with_tool(editor.tool, |tool| tool.has_handle()).unwrap_or(false) || has_dot();
    let basic = tools::all().iter().any(|d| d.id == editor.tool && d.basic);
    // Alt turns the camera, but on a handle it drags a copy.
    let looking = flying
        || view.ui.input(|i| {
            let turning = solid && i.modifiers.alt && i.pointer.primary_down() && !handle;
            turning || keys::is_down(i, "view.hand")
        });
    let quiet = has_keys(view.ui.ctx(), editor);
    let escape = quiet && active && view.ui.input(|i| i.key_pressed(Key::Escape));
    // Whatever takes the pointer away ends what was begun.
    let away = view
        .ui
        .input(|i| !i.focused || (i.pointer.secondary_pressed() && i.pointer.primary_down()));
    let tool_is_busy = with_tool(editor.tool, |tool| tool.is_busy()).unwrap_or(false);
    let gizmo = editor.tool != "select";
    if view.is_solid()
        && let Some(at) = view.pointer()
    {
        let ray = view.ray(at);
        view.stage.look_for_scatter(at, &ray);
    }
    let own = active && basic && !tool_is_busy && !looking;
    let mut dragged = (false, false);
    if basic {
        dragged = DOTS.with_borrow_mut(|dots| {
            let cancels = active && dots.is_busy() && (escape || away);
            if cancels {
                dots.cancel(view.doc);
            }
            Dots::others(view, &editor.catalog);
            (
                dots.ui(view, &editor.catalog, window, gizmo, own || dots.is_busy()),
                cancels,
            )
        });
    }
    let (held, let_go) = dragged;
    let real = view.response;
    if held {
        view.response = view.idle;
    }
    let busy = with_tool(editor.tool, |tool| {
        let cancels = tool.is_busy() && (escape || away) || tool.keeps_escape() && escape;
        if cancels {
            tool.cancel(view);
        } else if !looking || tool.is_busy() {
            tool.ui(view);
        } else {
            *view.hover = None;
        }
        (tool.is_busy(), cancels)
    });
    view.response = real;
    if own || dragged.0 {
        DOTS.with_borrow(|dots| dots.draw(view, &editor.catalog, gizmo));
    }
    let (busy, cancelled) = busy.unwrap_or_default();
    let (busy, cancelled) = (busy || DOTS.with_borrow(Dots::is_busy), cancelled || let_go);
    editor.tool_busy = busy;
    if basic
        && !held
        && view.response.double_clicked()
        && let Some(at) = view.pointer()
        && let Some(&id) = pick::under(view, at).first()
    {
        if view.doc.entity(id).is_some_and(|e| e.prefab().is_some()) {
            let alone = view.ui.input(|i| i.modifiers.alt);
            editor.request(Request::Enter(id, pick::part(view, at, id), alone));
        } else if let Some(tool) = tools::made_with(view.doc, id) {
            view.selection.set([id]);
            tools::path::go_on(id);
            editor.tool = tool;
        }
    }
    if quiet && !busy && !flying && view.response.has_focus() {
        nudge::nudge(view);
    }
    let ends = with_tool(editor.tool, |tool| tool.ends()).unwrap_or(false);
    if ends || escape && !cancelled {
        if !basic {
            editor.tool = "select";
        } else {
            view.selection.clear();
        }
    }
}

/// What the menu of the right button is about: with Alt everything under
/// the pointer, else the selection, which is what is there.
fn under_right_click(view: &mut View) -> Option<Vec<Id>> {
    if !view.response.secondary_clicked() {
        return None;
    }
    let at = view.pointer()?;
    if view.ui.input(|i| i.modifiers.alt) {
        return Some(pick::under_that(view, at, |_| true));
    }
    let under = pick::under(view, at);
    if let Some(&first) = under.first()
        && !under.iter().any(|&id| view.selection.contains(id))
    {
        view.selection.set([first]);
    }
    Some(Vec::new())
}

/// Says why nothing was selected where something is: it is locked.
fn padlock(view: &mut View) {
    const TIME: f64 = 0.9;
    let Some((at, since)) = *view.caught else { return };
    let part = (view.ui.input(|i| i.time) - since) / TIME;
    if !(0.0..1.0).contains(&part) {
        *view.caught = None;
        return;
    }
    let t = view.theme;
    let fade = (1.0 - part as f32).sqrt();
    let at = view.on_screen(at + vec2(0.0, -22.0));
    let painter = view.painter();
    painter.circle_filled(at, 13.0, t.raised.gamma_multiply(fade));
    let font = theme::regular(size::ICON);
    painter.text(
        at,
        Align2::CENTER_CENTER,
        icons::LOCK,
        font,
        t.warn.gamma_multiply(fade),
    );
    view.ui.ctx().request_repaint();
}

/// What of the mouse the camera must leave alone.
#[derive(Clone, Copy, PartialEq)]
enum Taken {
    Nothing,
    Left,
    /// The left and the right button, and the wheel with Alt.
    Both,
    /// The left button and the wheel.
    All,
}

/// Moves the camera with the mouse and the keys; whether it is flying. The
/// left button and the wheel are the tool's while that has them `taken`.
fn steer(ui: &Ui, response: &Response, camera: &mut Camera, rect: Rect, taken: Taken, mouse: Mouse) -> bool {
    let (delta, held, dt) = ui.input(|i| (i.pointer.delta(), i.modifiers, i.stable_dt.min(0.05)));
    let delta = vec2(delta.x, delta.y);
    let space_held = ui.input(|i| keys::is_down(i, "view.hand")) && !ui.ctx().text_edit_focused();
    let left = response.dragged_by(PointerButton::Primary) && taken == Taken::Nothing;
    let right = response.dragged_by(PointerButton::Secondary) && taken != Taken::Both;
    let solid = camera.kind == Kind::Solid;
    let middle = response.dragged_by(PointerButton::Middle);
    // With Shift it does the other of the two.
    let turns = middle && solid && mouse.middle_turns.unwrap_or(false) != held.shift;
    let pan = (middle && !turns) || (left && space_held);
    let mut flying = false;
    if pan || (!solid && right) || (solid && left && held.alt && held.shift) {
        camera.pan(delta, rect.height());
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    } else if turns || (solid && left && held.alt) {
        camera.orbit(delta);
    } else if solid && (right || (response.is_pointer_button_down_on() && ui.input(|i| i.pointer.secondary_down()))) {
        flying = true;
        camera.turn(delta);
        let down = |id| f32::from(u8::from(ui.input(|i| keys::is_down(i, id))));
        let axis = |plus, minus| down(plus) - down(minus);
        let step = vec3(
            axis("fly.right", "fly.left"),
            axis("fly.up", "fly.down"),
            axis("fly.ahead", "fly.back"),
        );
        if step != Vec3::ZERO {
            let speed =
                camera.distance.clamp(2.0, 60.0) * camera.speed * mouse.fly() * if held.shift { 3.0 } else { 0.9 };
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
    // Whether two fingers did it, and how far.
    let wheel: Vec<(bool, egui::Vec2)> = ui.input(|i| {
        let wheel = |event: &Event| match event {
            Event::MouseWheel {
                unit, delta, source, ..
            } => {
                let points = *unit == MouseWheelUnit::Point;
                Some(match source {
                    // Smooth wheels count in points, about 20 a notch.
                    MouseWheelSource::Wheel if points => (false, *delta / 20.0),
                    _ => (points, *delta),
                })
            }
            _ => None,
        };
        i.events.iter().filter_map(wheel).collect()
    });
    for (fingers, by) in wheel
        .into_iter()
        .filter(|_| !(taken == Taken::All || taken == Taken::Both && held.alt) || flying)
    {
        let turned = if fingers { mouse.fingers_back } else { mouse.wheel_back };
        let by = if turned && !flying { -by } else { by };
        if flying {
            // How fast.
            let notches = if fingers { by.y / 20.0 } else { by.y };
            camera.speed = (camera.speed * 1.12f32.powf(notches.clamp(-3.0, 3.0))).clamp(0.05, 50.0);
        } else if !fingers {
            camera.zoom_by(1.12f32.powf(by.y), pointer);
        } else if solid && !held.shift {
            camera.orbit(vec2(by.x, by.y));
        } else {
            camera.pan(vec2(by.x, by.y), rect.height());
        }
    }
    flying
}

/// The most entities a line is drawn around.
const LINED: usize = 3000;

/// What gets a line around it: what the pointer is over, the selection with
/// what is under it, the primary last.
fn around(level: &Level, t: &theme::Theme) -> Vec<(Id, Color32)> {
    let mut list = Vec::new();
    let tree = level.doc.tree();
    // With all that hangs off it, and the parts of prefabs.
    let whole = |id: Id| {
        let ids = tree.with_descendants(id).into_iter();
        let parts = |id| level.stage_now().map_or(&[][..], |stage| stage.parts(id));
        ids.flat_map(|id| std::iter::once(id).chain(parts(id).iter().copied()))
            .collect::<Vec<_>>()
    };
    let mut add = |id: Id, color: Color32| {
        if list.len() < LINED {
            list.extend(whole(id).into_iter().map(|id| (id, color)));
        }
    };
    if let Some(id) = level.hover.filter(|id| !level.selection.contains(*id)) {
        add(id, t.text.gamma_multiply(0.5));
    }
    // What the step under the pointer in the History changed.
    if level.lit.0 + 1 >= level.seen {
        for &id in &level.lit.1 {
            add(id, t.guide);
        }
    }
    let primary = level.selection.primary();
    let others = level.selection.ids().iter().filter(|id| Some(**id) != primary);
    for &id in others.take(LINED) {
        add(id, t.accent.gamma_multiply(0.65));
    }
    if let Some(id) = primary {
        list.extend(whole(id).into_iter().map(|id| (id, t.accent)));
    }
    list
}

/// The names of images and models that are missing, at what stands in for
/// them.
fn missing(view: &View) {
    for (id, name) in view.stage.missing().take(60) {
        let Some(spot) = view.stage.spot(id) else { continue };
        let at = if view.is_solid() {
            spot.body.as_ref().map(|b| Place::Solid(b.center))
        } else {
            spot.quad.as_ref().map(|q| {
                let [min, max] = q.bounds();
                Place::Flat(vec2((min.x + max.x) / 2.0, max.y))
            })
        };
        if let Some(at) = at.and_then(|at| view.project(at)) {
            let text = match view.stage.problem(id, "prefab") {
                Some(why) => why.to_string(),
                None => format!("{name} is missing"),
            };
            marks::name(view, at + vec2(0.0, 4.0), &text, view.theme.error);
        }
    }
}

/// Lines a step apart, or ten steps where those would be too close.
fn grid(view: &View) {
    let t = view.theme;
    let painter = view.painter();
    let (camera, size) = (view.camera, view.size());
    let step = stage::grid_step(&camera, &view.options);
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

/// The small picture of what the game's camera sees when it starts, where
/// the level says that: its place, and what the stage draws there.
/// While an animation with shots is open, what the camera sees at its cursor.
fn start_camera(
    level: &mut Level,
    rect: Rect,
    window: Vec2,
    filming: Option<&timelines::Open>,
) -> Option<(Rect, Inset)> {
    let kind = level.camera.kind;
    let follows = if kind == Kind::Solid {
        level.at_hand().stage?.follows()
    } else {
        None
    };
    let look = level.doc.resources().get("LevelLook");
    let wide = if filming.is_some() {
        (rect.width() * 0.36).clamp(150.0, 460.0)
    } else {
        (rect.width() * 0.26).clamp(150.0, 320.0)
    };
    let size = egui::vec2(wide, wide * window.y / window.x.max(1.0));
    if rect.width() < 420.0 || size.y > rect.height() * 0.5 {
        return None;
    }
    let corner = rect.right_bottom() - egui::vec2(12.0, 40.0);
    let place = Rect::from_min_max(corner - size, corner);
    let mut eye = match kind {
        Kind::Flat => {
            let start = look.and_then(|look| dots::start_2d(look, window));
            (start.is_some() || filming.is_some()).then(|| timelines::scene::own_2d(start, window))
        }
        Kind::Solid => follows.or_else(|| {
            let (position, turn, view) = dots::start_3d(look?)?;
            Some(Eye::Solid { position, turn, view })
        }),
    };
    if let Some(open) = filming {
        eye = timelines::scene::camera(open, &level.doc, eye, kind == Kind::Flat);
    }
    let mut eye = eye?;
    if let Eye::Flat { zoom, .. } = &mut eye {
        *zoom *= wide / window.x.max(1.0);
    }
    let at = (place.min - rect.min) / rect.size();
    let part = size / rect.size();
    let rect = ponko::camera::Viewport::new(at.x, at.y, part.x, part.y);
    Some((place, Inset { rect, eye }))
}

/// Shows that part of the picture once more, over the grid and the handles.
fn frame_inset(view: &View, picture: egui::TextureId, place: Rect, films: bool) {
    let t = view.theme;
    let painter = view.painter();
    let part = |at: Pos2| ((at - view.rect.min) / view.rect.size()).to_pos2();
    let part = Rect::from_min_max(part(place.min), part(place.max));
    painter.image(picture, place, part, Color32::WHITE);
    painter.rect_stroke(place, 0.0, Stroke::new(1.5, t.kind_2d), StrokeKind::Outside);
    let font = theme::regular(size::SMALL);
    let text = painter.layout_no_wrap(
        if films {
            "What the camera shows"
        } else {
            "The game starts here"
        }
        .into(),
        font,
        t.text,
    );
    let card = Rect::from_min_size(place.min, text.size() + egui::vec2(12.0, 6.0));
    painter.rect_filled(card, 0.0, t.panel.gamma_multiply(0.8));
    painter.galley(place.min + egui::vec2(6.0, 3.0), text, t.text);
}

/// The part of the world the game's window shows when it starts.
fn game_window(view: &View, window: [f32; 2], start: Option<(Vec2, f32)>) {
    let t = view.theme;
    let corner = |at: Vec2| view.on_screen(view.camera.to_view(at, view.size()));
    let whole = Vec2::from(window);
    let (middle, zoom) = start.unwrap_or((whole / 2.0, 1.0));
    let half = whole / 2.0 / zoom;
    let rect = Rect::from_min_max(corner(middle - half), corner(middle + half));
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

/// Lines around what sprites show, in 2D.
fn outlines(view: &mut View, around: &[(Id, Color32)]) {
    let painter = view.painter();
    // Along the pixels while they are few; else around the whole image.
    let fine = around.len() < 200;
    for &(id, color) in around {
        let Some(spot) = view.stage.spot(id) else { continue };
        let Some(quad) = &spot.quad else { continue };
        let mut quad = quad.clone();
        if !view.selection.contains(id) {
            let moved = spot.moved(view.camera.center);
            quad.corners.iter_mut().for_each(|corner| *corner += moved);
        }
        let [min, max] = quad.bounds().map(|at| view.camera.to_view(at, view.size()));
        let size = view.size();
        if max.x < 0.0 || max.y < 0.0 || min.x > size.x || min.y > size.y || (max - min).max_element() < 2.0 {
            continue;
        }
        let loops = if fine {
            view.stage.outline_2d(&quad)
        } else {
            vec![quad.corners.to_vec()]
        };
        for line in loops {
            let points: Vec<Pos2> = line
                .iter()
                .map(|at| view.on_screen(view.camera.to_view(*at, view.size())))
                .collect();
            // One by one: where a line turns back on itself, a joined one
            // would have a long thorn.
            let line = Stroke::new(1.5, color);
            if !fine {
                painter.add(egui::Shape::closed_line(points, line));
                continue;
            }
            for (i, &from) in points.iter().enumerate() {
                painter.line_segment([from, points[(i + 1) % points.len()]], line);
            }
        }
    }
}

/// Shows that files held over the window would go into this level.
fn from_outside(view: &View, editor: &Editor, level: &str) {
    editor.import.spot(view.rect, Target::Level(level.to_string()));
    let Some((count, Target::Level(over))) = editor.import.over() else {
        return;
    };
    if over == level {
        let line = Stroke::new(2.0, view.theme.accent);
        view.painter().rect_stroke(view.rect, 0.0, line, StrokeKind::Inside);
        let what = if count == 1 { "it" } else { "them" };
        placing::note(
            view,
            &format!("Let go to add {what} to the project and place {what} here"),
            true,
        );
    }
}

/// Where something put at `pointer` goes: onto what is there, or the
/// ground.
fn place_at(view: &View, pointer: Vec2) -> Place {
    if view.is_solid() {
        let ray = view.ray(pointer);
        let ground = || ray.ground(0.0, view.camera.distance);
        let on = pick::surface(view.doc, view.stage, &ray, |_| true).map(|(at, _)| at);
        Place::Solid(on.unwrap_or_else(ground))
    } else {
        Place::Flat(view.world_2d(pointer).round())
    }
}

/// Whether `level` is on the screen. In a tab behind another it loads and
/// draws nothing until it is shown again.
pub fn is_shown(ctx: &egui::Context, level: &Level) -> bool {
    level.seen + 1 >= ctx.cumulative_frame_nr()
}

#[cfg(test)]
mod tests {
    use super::*;
    use MouseWheelSource::{Trackpad, Wheel};
    use eframe::egui::{Modifiers, RawInput, TouchPhase};

    const MIDDLE: Pos2 = Pos2::new(400.0, 300.0);

    /// A hand at an empty view of 800 by 600.
    struct Hand {
        ctx: egui::Context,
        camera: Camera,
        keys: Modifiers,
        flying: bool,
        mouse: Mouse,
    }

    impl Hand {
        fn new(kind: Kind) -> Self {
            let camera = Camera {
                kind,
                ..Camera::default()
            };
            let mut hand = Self {
                ctx: egui::Context::default(),
                camera,
                keys: Modifiers::NONE,
                flying: false,
                mouse: Mouse::default(),
            };
            hand.does([Event::PointerMoved(MIDDLE)]);
            hand
        }

        /// What `events` made of the camera.
        fn does(&mut self, events: impl IntoIterator<Item = Event>) -> Camera {
            let whole = Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0));
            let input = RawInput {
                screen_rect: Some(whole),
                events: events.into_iter().collect(),
                ..Default::default()
            };
            let (camera, flying, mouse) = (&mut self.camera, &mut self.flying, self.mouse);
            let mut output = self.ctx.run_ui(input, |ui| {
                let response = ui.interact(whole, egui::Id::unique("view"), Sense::click_and_drag());
                *flying = steer(ui, &response, camera, whole, Taken::Nothing, mouse);
            });
            output.textures_delta.clear();
            self.camera
        }

        fn holds(mut self, keys: Modifiers) -> Self {
            self.keys = keys;
            self.does([Event::ModifiersChanged(keys)]);
            self
        }

        fn key(&mut self, key: Key) -> Camera {
            let modifiers = self.keys;
            self.does([Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }])
        }

        fn presses(&mut self, button: PointerButton) {
            let modifiers = self.keys;
            self.does([Event::PointerButton {
                pos: MIDDLE,
                button,
                pressed: true,
                modifiers,
            }]);
        }

        fn drags(&mut self, button: PointerButton) -> Camera {
            self.presses(button);
            self.does([Event::PointerMoved(MIDDLE + egui::vec2(40.0, 20.0))])
        }

        fn scrolls(&mut self, source: MouseWheelSource, by: f32) -> Camera {
            let modifiers = self.keys;
            self.does([Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: egui::vec2(by / 2.0, by),
                phase: TouchPhase::Move,
                source,
                modifiers,
            }])
        }
    }

    #[test]
    fn a_2d_view_moves_under_the_hand_and_zooms_at_the_pointer() {
        let before = Hand::new(Kind::Flat).camera;
        let moved = |now: Camera| now.center != before.center && now.zoom == before.zoom;
        let hand = || Hand::new(Kind::Flat);
        assert!(moved(hand().drags(PointerButton::Middle)));
        let mut space = hand();
        space.key(Key::Space);
        assert!(moved(space.drags(PointerButton::Primary)), "with Space");
        assert_eq!(hand().drags(PointerButton::Primary), before, "that is the tool's");
        assert!(moved(hand().scrolls(Trackpad, 30.0)), "two fingers");
        let off_centre = MIDDLE + egui::vec2(100.0, 0.0);
        for zooms in [
            Event::Zoom(1.5),
            Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: egui::vec2(0.0, 2.0),
                phase: TouchPhase::Move,
                source: MouseWheelSource::Unknown,
                modifiers: Modifiers::NONE,
            },
        ] {
            let mut hand = hand();
            hand.does([Event::PointerMoved(off_centre)]);
            let now = hand.does([zooms]);
            assert!(now.zoom > before.zoom);
            let (at, size) = (vec2(500.0, 300.0), vec2(800.0, 600.0));
            assert!((now.to_world(at, size) - before.to_world(at, size)).length() < 0.01);
        }
    }

    #[test]
    fn a_3d_view_looks_flies_orbits_slides_and_comes_closer() {
        let before = Hand::new(Kind::Solid).camera;
        let hand = || Hand::new(Kind::Solid);
        let near = |a: Vec3, b: Vec3| (a - b).length() < 1e-3;
        let turned = |now: Camera| now.yaw != before.yaw && now.pitch != before.pitch;
        let orbits = |now: Camera| turned(now) && near(now.pivot(), before.pivot());
        let slides = |now: Camera| !turned(now) && !near(now.position, before.position);
        let looks = hand().drags(PointerButton::Secondary);
        assert!(turned(looks) && near(looks.position, before.position));
        assert!(orbits(hand().holds(Modifiers::ALT).drags(PointerButton::Primary)));
        assert!(slides(hand().drags(PointerButton::Middle)));
        assert!(orbits(hand().scrolls(Trackpad, 30.0)), "two fingers");
        let mut shift = hand().holds(Modifiers::SHIFT);
        assert!(slides(shift.scrolls(Trackpad, 30.0)), "with Shift");
        assert!(hand().scrolls(Wheel, 40.0).distance < before.distance);
        assert!(hand().does([Event::Zoom(1.5)]).distance < before.distance, "a pinch");
        assert_eq!(hand().drags(PointerButton::Primary), before, "that is the tool's");
    }

    #[test]
    fn with_the_right_button_the_keys_fly_and_the_wheel_sets_the_speed() {
        let flown = |keys: Modifiers, key: Key| {
            let mut hand = Hand::new(Kind::Solid).holds(keys);
            hand.presses(PointerButton::Secondary);
            let before = hand.camera;
            let step = hand.key(key).position - before.position;
            assert!(hand.flying);
            (step, before)
        };
        let (ahead, camera) = flown(Modifiers::NONE, Key::W);
        assert!(ahead.normalize().dot(camera.forward()) > 0.99);
        assert!(flown(Modifiers::NONE, Key::S).0.dot(camera.forward()) < 0.0);
        assert!(flown(Modifiers::NONE, Key::E).0.y > 0.0);
        assert!(flown(Modifiers::NONE, Key::Q).0.y < 0.0);
        let (right, left) = (flown(Modifiers::NONE, Key::D).0, flown(Modifiers::NONE, Key::A).0);
        assert!(right.dot(camera.rotation() * Vec3::X) > 0.0 && right.dot(left) < 0.0);
        assert!(flown(Modifiers::SHIFT, Key::W).0.length() > ahead.length() * 2.0);
        let mut hand = Hand::new(Kind::Solid);
        hand.presses(PointerButton::Secondary);
        let before = hand.camera;
        let now = hand.scrolls(Wheel, 40.0);
        assert!(now.speed > before.speed && now.distance == before.distance);
    }
}
