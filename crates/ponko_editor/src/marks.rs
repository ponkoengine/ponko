//! Icons for what has no picture of its own: lights, sounds, spawn points.
//! They have the same size however far away they are; those too close to
//! each other become one with a number.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{Align2, Color32, CornerRadius, Rect, Stroke};
use ponko::prelude::*;

use crate::document::Id;
use crate::options::Options;
use crate::theme::{self, size};
use crate::tools::View;
use crate::view::{Camera, Kind};
use crate::{entities, icons};

/// The icon's radius in points.
pub const RADIUS: f32 = 11.0;
/// Icons closer than this become one.
const TOGETHER: f32 = 18.0;
/// With more icons than this in the view, names would lie over each other.
const NAMED: usize = 40;

/// An icon in the view.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// The entity it stands for, or several.
    pub ids: Vec<Id>,
    /// Its middle, in points from the view's corner.
    pub at: Vec2,
}

/// What the icons were last worked out from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct From {
    revision: u64,
    hidden: usize,
    inside: Option<Id>,
    sounds: bool,
    kind: Kind,
}

/// The icons of a level, worked out again only when something changed.
#[derive(Debug, Default)]
pub struct Marks {
    from: Option<From>,
    /// Which entities have one.
    ids: Vec<Id>,
    seen: Option<(Camera, Vec2)>,
    list: Arc<Vec<Mark>>,
}

impl Marks {
    /// The icons as `camera` sees them in a view of `size`. `project` says
    /// where an entity is in the view.
    pub fn update(
        &mut self,
        level: &mut crate::level::Parts,
        camera: &Camera,
        size: Vec2,
        options: &Options,
        project: impl Fn(&crate::stage::Stage, Id) -> Option<Vec2>,
    ) -> Arc<Vec<Mark>> {
        let from = From {
            revision: level.doc.revision(),
            hidden: level.hidden.len(),
            inside: *level.inside,
            sounds: options.sounds,
            kind: camera.kind,
        };
        let moved = self.from != Some(from);
        if moved {
            self.from = Some(from);
            self.ids = wanted(level, camera.kind, options);
        }
        if moved || self.seen != Some((*camera, size)) {
            self.seen = Some((*camera, size));
            let there = self
                .ids
                .iter()
                .filter_map(|&id| Some((id, project(level.stage.as_deref()?, id)?)));
            self.list = Arc::new(gather(there.filter(|(_, at)| {
                at.x > -RADIUS && at.y > -RADIUS && at.x < size.x + RADIUS && at.y < size.y + RADIUS
            })));
        }
        self.list.clone()
    }
}

/// The entities that need an icon to be seen.
fn wanted(level: &mut crate::level::Parts, kind: Kind, options: &Options) -> Vec<Id> {
    let doc = &*level.doc;
    let picture = |id: Id| {
        let entity = doc.entity(id);
        entity.is_some_and(|e| e.has(if kind == Kind::Flat { "Sprite" } else { "Model" }))
    };
    let mut ids = Vec::new();
    for &id in doc.ids() {
        let Some(entity) = doc.entity(id) else { continue };
        let there = entity.has(if kind == Kind::Flat {
            "Transform2D"
        } else {
            "Transform3D"
        });
        if !there || picture(id) || level.hidden.contains(&id) {
            continue;
        }
        // The parts of a prefab have theirs once one looks inside, and a
        // prefab has none if its parts can be seen.
        if level.prefabs.whole(doc, id, *level.inside) != id {
            continue;
        }
        let parts = entity.get("PrefabParts").and_then(serde_json::Value::as_array);
        if parts.is_some_and(|parts| parts.iter().filter_map(serde_json::Value::as_u64).any(picture)) {
            continue;
        }
        if !options.sounds && entities::icon(entity).0 == icons::SPEAKER_HIGH {
            continue;
        }
        ids.push(id);
    }
    ids
}

/// Joins icons that would lie over each other.
fn gather(points: impl Iterator<Item = (Id, Vec2)>) -> Vec<Mark> {
    let mut marks: Vec<Mark> = Vec::new();
    let mut cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (id, at) in points {
        let cell = (at / TOGETHER).floor();
        let (x, y) = (cell.x as i32, cell.y as i32);
        let around = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy)));
        let near = around
            .filter_map(|cell| cells.get(&cell))
            .flatten()
            .copied()
            .find(|&i| marks[i].at.distance(at) < TOGETHER);
        if let Some(i) = near {
            marks[i].ids.push(id);
        } else {
            cells.entry((x, y)).or_default().push(marks.len());
            marks.push(Mark { ids: vec![id], at });
        }
    }
    marks
}

pub fn draw(view: &View) {
    let t = view.theme;
    let painter = view.painter();
    let named = view.options.names && view.marks.len() <= NAMED;
    for mark in view.marks {
        let at = view.on_screen(mark.at);
        let selected = mark.ids.iter().any(|id| view.selection.contains(*id));
        let hot = mark.ids.iter().any(|id| *view.hover == Some(*id));
        let line = match (selected, hot) {
            (true, _) => t.accent,
            (_, true) => t.text,
            _ => t.line,
        };
        if let [id] = mark.ids[..] {
            let Some(entity) = view.doc.entity(id) else { continue };
            let (icon, look) = entities::icon(entity);
            painter.circle(at, RADIUS, t.panel.gamma_multiply(0.85), Stroke::new(1.5, line));
            let color = if view.locked.contains(&id) {
                t.text_faint
            } else {
                look.color(&t)
            };
            painter.text(at, Align2::CENTER_CENTER, icon, theme::regular(size::BODY), color);
            if named || selected || hot {
                let color = if selected || hot { t.text } else { t.text_dim };
                name(view, mark.at + vec2(0.0, RADIUS + 3.0), &entity.label(), color);
            }
        } else {
            let text = match mark.ids.len() {
                n if n < 1000 => n.to_string(),
                n => format!("{}k", n / 1000),
            };
            let galley = painter.layout_no_wrap(text, theme::semibold(size::SMALL), t.text);
            let wide = (galley.size().x + 14.0).max(RADIUS * 2.0);
            let card = Rect::from_center_size(at, eframe::egui::vec2(wide, RADIUS * 2.0));
            let round = CornerRadius::same(RADIUS as u8);
            painter.rect(
                card,
                round,
                t.panel.gamma_multiply(0.92),
                Stroke::new(1.5, line),
                eframe::egui::StrokeKind::Middle,
            );
            painter.galley(at - galley.size() / 2.0, galley, t.text);
        }
    }
}

/// A name in the view with its top middle at `at`, readable on anything.
pub fn name(view: &View, at: Vec2, text: &str, color: Color32) {
    let painter = view.painter();
    let galley = painter.layout_no_wrap(text.to_string(), theme::regular(size::SMALL), color);
    let corner = view.on_screen(at) - eframe::egui::vec2(galley.size().x / 2.0, 0.0);
    let card = Rect::from_min_size(corner, galley.size()).expand2(eframe::egui::vec2(4.0, 0.5));
    painter.rect_filled(card, CornerRadius::same(4), view.theme.panel.gamma_multiply(0.6));
    painter.galley(corner, galley, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_on_one_heap_become_one_and_the_others_stay() {
        let near = (0..500u64).map(|i| (i, vec2(100.0 + (i % 5) as f32, 100.0 + (i % 7) as f32)));
        let far = (500..503u64).map(|i| (i, vec2((i - 500) as f32 * 40.0, 300.0)));
        let marks = gather(near.chain(far));
        let counts: Vec<usize> = marks.iter().map(|m| m.ids.len()).collect();
        assert_eq!(counts, [500, 1, 1, 1]);
    }
}
