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
    outline: u64,
    /// Which are hidden, as one number.
    hidden: u64,
    sounds: bool,
    kind: Kind,
}

/// The icons of a level, worked out again only when something changed.
#[derive(Debug, Default)]
pub struct Marks {
    from: Option<From>,
    /// Which entities have one.
    ids: Vec<Id>,
    seen: Option<(Camera, Vec2, u64)>,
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
            outline: level.doc.outline(),
            hidden: level.hidden.iter().fold(level.hidden.len() as u64, |all, id| {
                all ^ (id + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            }),
            sounds: options.sounds,
            kind: camera.kind,
        };
        let moved = self.from != Some(from);
        if moved {
            self.from = Some(from);
            self.ids = wanted(level, camera.kind, options);
        }
        let seen = Some((*camera, size, level.doc.placed()));
        if moved || self.seen != seen {
            self.seen = seen;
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
    let Some(stage) = level.stage.as_deref() else {
        return Vec::new();
    };
    let (picture, text) = match kind {
        Kind::Flat => ("Sprite", "Text2D"),
        Kind::Solid => ("Model", "Text3D"),
    };
    let mut ids = Vec::new();
    for &id in doc.ids() {
        let Some(entity) = doc.entity(id) else { continue };
        let there = stage.spot(id).is_some_and(|spot| match kind {
            Kind::Flat => spot.flat.is_some(),
            Kind::Solid => spot.solid.is_some(),
        });
        if !there
            || stage.has_picture(id, entity, picture)
            || stage.has_picture(id, entity, text)
            || (kind == Kind::Solid
                && (entity.has(crate::blocks::NAME) || entity.has("TerrainFile") || entity.has("ScatterFile")
                    // It would lie on the middle of the land.
                    || entities::is_sea(entity.get("Water"))))
            || level.hidden.contains(&id)
        {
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

/// While a map is painted its own would be in the way.
/// In an effect, whose parts stand where it burns, they are only dots.
pub fn draw(view: &View, paints: bool, effect: bool) {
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
        if effect && !selected && !hot {
            painter.circle(at, 3.5, t.accent, Stroke::new(1.5, t.panel));
            continue;
        }
        if let [id] = mark.ids[..] {
            let Some(entity) = view.doc.entity(id) else { continue };
            if paints && entity.get("TileMapFile").is_some() {
                continue;
            }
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
