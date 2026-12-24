//! The ready effects as moving pictures, to start from one of them.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Key, Modifiers, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2,
};
use ponko::prelude::*;
use serde_json::{Value, json};

use super::player::Several;
use super::ready::{self, METER, Ready};
use super::{EMITTERS, emitter_of};
use crate::document::{Document, Entity, Id};
use crate::editor::Editor;
use crate::level_view;
use crate::stage::{Gpu, Place, Stage};
use crate::theme::{self, Theme, size, space, theme};
use crate::view::{Camera, Kind};
use crate::{entities, icons, preview, transform, widgets};

const COLUMNS: usize = 3;
/// How large a picture is, and what is kept between two on the stage, so
/// that none reaches into the next.
const PICTURE: Vec2 = Vec2::new(222.0, 132.0);
const APART: f32 = 90.0;

/// What becomes of the chosen one.
enum To {
    /// It takes the place of all that is in the effect of this name.
    Instead(String),
    /// It is added to the level in front.
    Beside(Option<Place>),
}

pub struct Gallery {
    to: To,
    chosen: usize,
    show: Option<Show>,
    /// The engine can't draw them.
    failed: bool,
}

struct Show {
    stage: Stage,
    doc: Document,
    roots: Vec<Id>,
    several: Several,
}

impl Gallery {
    pub fn instead(level: &str) -> Self {
        Self::new(To::Instead(level.to_string()))
    }

    pub fn beside(place: Option<Place>) -> Self {
        Self::new(To::Beside(place))
    }

    const fn new(to: To) -> Self {
        Self {
            to,
            chosen: 0,
            show: None,
            failed: false,
        }
    }
}

/// Whether nobody has done anything with an effect yet: one emitter that is
/// as every new one.
pub fn is_blank(doc: &Document) -> bool {
    let mut emitters = doc.ids().iter().filter_map(|&id| {
        let entity = doc.entity(id)?;
        entity.get(emitter_of(entity)?)
    });
    let blank = |value: &Value| *value == json!({}) || *value == spray(true);
    emitters.next().is_some_and(blank) && emitters.next().is_none() && doc.undo_label().is_none()
}

/// A new effect file called `name`: one emitter, until another start is
/// chosen.
pub fn blank(name: &str, solid: bool) -> Document {
    let (place, link, emitter) = if solid {
        ("Transform3D", "Attached3D", EMITTERS[1])
    } else {
        ("Transform2D", "Attached", EMITTERS[0])
    };
    let offset = if solid { json!({}) } else { json!([0.0, 0.0]) };
    let mut to = json!({ "to": 0, "offset": offset });
    if !solid {
        to["rotation"] = json!(0.0);
    }
    Document::new_prefab(vec![
        (0, Entity::new(json!({ "EntityName": name, place: {} }))),
        (
            1,
            Entity::new(json!({ "EntityName": "Particles", place: {}, link: to, emitter: spray(solid) })),
        ),
    ])
}

/// What a new emitter gives off: a small fountain, all of it in the view.
pub fn spray(solid: bool) -> Value {
    if solid {
        json!({ "shape": { "cone": { "angle": 0.3 } }, "speed": [2.0, 3.0], "gravity": [0.0, -3.0, 0.0] })
    } else {
        json!({})
    }
}

impl Show {
    fn new(gpu: &Gpu) -> Result<Self, String> {
        let mut doc = Document::new();
        let mut roots = Vec::new();
        for (i, ready) in ready::all().iter().enumerate() {
            let [_, up, half] = ready.frame;
            let meter = PICTURE.y / 2.0 / half;
            let middle = middle(i) + vec2(0.0, up * meter);
            let parts = ready.entities(false, meter);
            let root = doc.edit("Show", |tx| {
                let mut root = None;
                for (_, mut entity) in parts {
                    link(&mut entity, root);
                    let local = entity.get("Attached").map(offset_2d);
                    let id = tx.spawn(entity);
                    match local {
                        Some(local) => transform::place_local_2d(tx, id, &local),
                        None => transform::place_2d(tx, id, &d2::Transform::at(middle)),
                    }
                    root.get_or_insert(id);
                }
                root
            });
            roots.extend(root);
        }
        let mut stage = Stage::new(gpu, None)?;
        stage.engine().scene3d.sky.atmosphere = false;
        Ok(Self {
            stage,
            doc,
            roots,
            several: Several::default(),
        })
    }
}

/// Where picture `i` is on the stage, its middle.
fn middle(i: usize) -> glam::Vec2 {
    let at = uvec2((i % COLUMNS) as u32, (i / COLUMNS) as u32).as_vec2();
    let one = vec2(PICTURE.x, PICTURE.y);
    at * (one + APART) + one / 2.0
}

/// Hangs `entity` off `root` instead of the root it was written for.
fn link(entity: &mut Entity, root: Option<Id>) {
    for name in ["Attached", "Attached3D"] {
        if let (Some(link), Some(root)) = (entity.components.get_mut(name), root) {
            link["to"] = json!(root);
        }
    }
}

fn offset_2d(link: &Value) -> d2::Transform {
    d2::Transform::at(transform::read_2d(&json!({ "position": link["offset"] })).position)
}

/// Puts the emitters of `ready` under `root`.
fn put_under(tx: &mut crate::document::Tx, ready: &Ready, solid: bool, root: Id) -> Vec<Id> {
    let mut added = Vec::new();
    for (_, mut entity) in ready.entities(solid, METER).into_iter().skip(1) {
        link(&mut entity, Some(root));
        let flat = entity.get("Attached").map(offset_2d);
        let deep = entity.get("Attached3D").map(|link| transform::read_3d(&link["offset"]));
        let id = tx.spawn(entity);
        if let Some(at) = flat {
            transform::place_local_2d(tx, id, &at);
        }
        if let Some(at) = deep {
            transform::place_local_3d(tx, id, &at);
        }
        added.push(id);
    }
    added
}

/// Does with `ready` what the page was opened for.
fn take(editor: &mut Editor, to: &To, ready: &Ready) {
    match to {
        To::Instead(name) => {
            let Some(level) = editor.level_named_mut(name) else {
                return;
            };
            let Some(root) = level.doc.root() else { return };
            let solid = transform::has(&level.doc, root, "Transform3D");
            let others: Vec<Id> = level.doc.ids().iter().copied().filter(|&id| id != root).collect();
            level.doc.edit(format!("Start from {}", ready.name), |tx| {
                tx.despawn(&others);
                for name in EMITTERS {
                    if tx.doc().component(root, name).is_some() {
                        tx.remove(root, name);
                    }
                }
                put_under(tx, ready, solid, root);
            });
            level.selection.clear();
            level.framing = Some(crate::level::Framing::Everything);
        }
        To::Beside(place) => {
            let Some(level) = editor.level_mut() else { return };
            let solid = level.camera.kind == Kind::Solid;
            let place = place.unwrap_or_else(|| level_view::middle(level));
            let steps = level.doc.steps();
            let mut root = ready.entities(solid, METER).swap_remove(0).1;
            root.components.retain(|name, _| name == "EntityName");
            let root = entities::add(level, root, place);
            level.doc.edit(format!("Add {}", ready.name), |tx| {
                put_under(tx, ready, solid, root);
            });
            level.doc.join_since(steps);
            level.selection.set([root]);
        }
    }
}

/// The page over the window, if it is open.
pub fn ui(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut gallery) = editor.gallery.take() else {
        return;
    };
    if gallery.show.is_none() && !gallery.failed {
        gallery.show = editor.gpu.as_ref().and_then(|gpu| Show::new(gpu).ok());
        gallery.failed = gallery.show.is_none();
    }
    let all = ready::all();
    let step = |key, by: isize, now: usize| {
        let pressed = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let to = now.checked_add_signed(by).filter(|to| *to < all.len());
        if pressed { to.unwrap_or(now) } else { now }
    };
    let columns = COLUMNS as isize;
    for (key, by) in [
        (Key::ArrowLeft, -1),
        (Key::ArrowRight, 1),
        (Key::ArrowUp, -columns),
        (Key::ArrowDown, columns),
    ] {
        gallery.chosen = step(key, by, gallery.chosen);
    }
    let mut taken = ctx
        .input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
        .then_some(gallery.chosen);
    let mut leaves = false;
    let width = COLUMNS as f32 * (PICTURE.x + space::L) - space::L + 32.0;
    let closed = widgets::modal(ctx, "ready effects", width, |ui| {
        let t = theme(ui);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Start from a ready effect").font(theme::medium(size::TITLE)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                leaves = widgets::icon_button(ui, icons::X, false, "Close   Esc").clicked();
            });
        });
        let hint = match gallery.to {
            To::Instead(_) => "Everything in it can be changed afterwards. Escape goes on with a single emitter.",
            To::Beside(_) => "It is added to the level as a few emitters, and everything in them can be changed.",
        };
        ui.label(RichText::new(hint).size(size::SMALL).color(t.text_dim));
        ui.add_space(space::M);
        let picture = draw(ui, gallery.show.as_mut());
        for (row, line) in all.chunks(COLUMNS).enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::L;
                for (column, ready) in line.iter().enumerate() {
                    let i = row * COLUMNS + column;
                    if tile(ui, ready, i, picture, &mut gallery.chosen) {
                        taken = Some(i);
                    }
                }
            });
            ui.add_space(space::M);
        }
    });
    if let Some(ready) = taken.and_then(|i| all.get(i)) {
        take(editor, &gallery.to, ready);
        ctx.request_repaint();
    } else if !closed && !leaves {
        editor.gallery = Some(gallery);
    }
}

/// How large the picture of all of them is, in points.
fn whole() -> Vec2 {
    let rows = ready::all().len().div_ceil(COLUMNS) as f32;
    let columns = COLUMNS as f32;
    Vec2::new(
        columns * (PICTURE.x + APART) - APART,
        rows * (PICTURE.y + APART) - APART,
    )
}

/// Draws all of them into one picture.
fn draw(ui: &Ui, show: Option<&mut Show>) -> Option<egui::TextureId> {
    let show = show?;
    let scale = ui.ctx().pixels_per_point();
    let size = whole();
    show.stage.sync(&mut show.doc, &crate::ids::Ids::default());
    if show.stage.progress().is_none() {
        let seconds = ui.input(|i| i.stable_dt.min(0.05));
        show.several.work(&mut show.stage, &show.doc, &show.roots, seconds);
    }
    ui.ctx().request_repaint();
    let camera = Camera {
        kind: Kind::Flat,
        center: vec2(size.x, size.y) / 2.0,
        zoom: 1.0,
        ..Camera::default()
    };
    // Light only shows on something dark.
    let look = preview::look(Theme::DARK.view_2d);
    let pixels = [(size.x * scale).round() as u32, (size.y * scale).round() as u32];
    show.stage.draw(&camera, pixels, scale, &look, Vec::new())
}

/// One of them; whether it is taken.
fn tile(ui: &mut Ui, ready: &Ready, i: usize, picture: Option<egui::TextureId>, chosen: &mut usize) -> bool {
    let t = theme(ui);
    let words = 40.0;
    let (rect, response) = ui.allocate_exact_size(PICTURE + Vec2::new(0.0, words), Sense::click());
    let info = || egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}: {}", ready.name, ready.about));
    response.widget_info(info);
    if response.hovered() && ui.input(|i| i.pointer.is_moving()) {
        *chosen = i;
    }
    let at = Rect::from_min_size(rect.min, PICTURE);
    let round = CornerRadius::same(space::ROUND_LARGE - 2);
    let painter = ui.painter();
    painter.rect_filled(at, round, Theme::DARK.view_2d);
    if let Some(picture) = picture {
        let size = whole();
        let middle = middle(i);
        let part = Rect::from_center_size(pos2(middle.x / size.x, middle.y / size.y), PICTURE / size);
        let image = egui::epaint::RectShape::filled(at, round, Color32::WHITE).with_texture(picture, part);
        painter.add(image);
    }
    let line = if *chosen == i {
        Stroke::new(2.0, t.accent)
    } else {
        Stroke::new(1.0, t.line)
    };
    painter.rect_stroke(at, round, line, StrokeKind::Outside);
    let below = |y: f32| pos2(at.left() + 2.0, at.bottom() + y);
    let name = format!("{}  {}", ready.icon(), ready.name);
    painter.text(below(5.0), Align2::LEFT_TOP, name, theme::medium(size::BODY), t.text);
    let about = painter.layout(
        ready.about.clone(),
        theme::regular(size::SMALL),
        t.text_dim,
        PICTURE.x - 4.0,
    );
    painter.galley(below(22.0), about, t.text_dim);
    response.clicked()
}
