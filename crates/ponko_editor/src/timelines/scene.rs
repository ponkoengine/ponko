//! What a moment of a timeline has beside the values: where the camera is,
//! the captions, and the sounds while it plays.

use eframe::egui::{Align2, CornerRadius, Rect, Ui, pos2, vec2};
use ponko::prelude::{Quat, Vec2, Vec3};
use ponko::timeline::{CaptionCue, Shot, TrackKind};
use serde_json::Value;

use super::Open;
use super::parts::{self, Who};
use crate::document::Document;
use crate::level::Level;
use crate::stage::Eye;
use crate::theme::{self, size, theme};
use crate::transform;

/// The part of a second a sound may be late when the cursor starts in it.
const LATE: f32 = 0.05;

fn towards(from: Eye, to: Eye, k: f32) -> Eye {
    match (from, to) {
        (Eye::Flat { center, zoom }, Eye::Flat { center: c, zoom: z }) => Eye::Flat {
            center: center.lerp(c, k),
            zoom: zoom * (z / zoom.max(1e-6)).max(1e-6).powf(k),
        },
        (
            Eye::Solid { position, turn, view },
            Eye::Solid {
                position: p,
                turn: r,
                view: v,
            },
        ) => Eye::Solid {
            position: position.lerp(p, k),
            turn: turn.slerp(r, k).normalize(),
            view: view + (v - view) * k,
        },
        _ => to,
    }
}

/// How the camera stands at the entity that `shot` names. `own` is the
/// game's.
fn at_shot(doc: &Document, root: &Who, shot: &Shot, own: Eye) -> Option<Eye> {
    let Some(from) = &shot.from else { return Some(own) };
    let who = parts::find(doc, root, from)?;
    let says = parts::component(doc, &who, "CameraShot").unwrap_or_default();
    let number = |name: &str| says[name].as_f64().map(|v| v as f32);
    let Who::Own(id) = who else { return None };
    Some(match own {
        Eye::Flat { zoom, .. } => Eye::Flat {
            center: transform::world_2d(doc, id)?.position,
            zoom: number("zoom").unwrap_or(zoom).max(1e-4),
        },
        Eye::Solid { view, .. } => {
            let there = transform::world_3d(doc, id)?;
            Eye::Solid {
                position: there.position,
                turn: there.rotation,
                view: number("fov").map_or(view, f32::to_degrees).clamp(0.6, 177.0),
            }
        }
    })
}

/// What the camera shows at the cursor, by the shots of the timeline; `own`
/// is what the game's shows then. As the engine has it in
/// `ponko::timeline`.
pub fn camera(open: &Open, doc: &Document, own: Option<Eye>, flat: bool) -> Option<Eye> {
    let root = open.root.as_ref()?;
    let tracks = open.timeline.tracks.iter().filter(|track| !track.muted);
    let mut shots = tracks.filter_map(|track| match &track.kind {
        TrackKind::Shots(shots) if !shots.is_empty() => Some(shots),
        _ => None,
    });
    let shots = shots.next_back()?;
    let own = own.unwrap_or(if flat {
        Eye::Flat {
            center: Vec2::ZERO,
            zoom: 1.0,
        }
    } else {
        Eye::Solid {
            position: Vec3::new(0.0, 5.0, 10.0),
            turn: Quat::from_rotation_x(-0.4),
            view: 60.0,
        }
    });
    let mut now = own;
    for shot in shots.iter().filter(|shot| shot.at <= open.time) {
        let Some(there) = at_shot(doc, root, shot, own) else {
            continue;
        };
        let k = if shot.blend > 0.0 {
            ((open.time - shot.at) / shot.blend).clamp(0.0, 1.0)
        } else {
            1.0
        };
        now = if k >= 1.0 {
            there
        } else {
            towards(now, there, shot.ease.at(k))
        };
    }
    Some(now)
}

/// The captions that are up at the cursor.
pub fn captions(open: &Open) -> impl Iterator<Item = &CaptionCue> {
    let tracks = open.timeline.tracks.iter().filter(|track| !track.muted);
    let all = tracks.filter_map(|track| match &track.kind {
        TrackKind::Captions(list) => Some(list),
        _ => None,
    });
    all.flatten()
        .filter(|cue| (cue.at..cue.at + cue.seconds).contains(&open.time))
}

/// Draws the captions at the bottom of `rect`; `words` finds the text of a
/// key.
pub fn draw_captions(ui: &Ui, open: &Open, rect: Rect, words: impl Fn(&str) -> Option<String>) {
    let t = theme(ui);
    let mut bottom = rect.bottom() - 10.0;
    let all: Vec<_> = captions(open).collect();
    for cue in all.into_iter().rev() {
        let mut text = words(&cue.text).unwrap_or_else(|| cue.text.clone());
        if !cue.speaker.is_empty() {
            text = format!("{}: {text}", cue.speaker);
        }
        let wide = (rect.width() - 40.0).max(60.0);
        let galley = ui.painter().layout(text, theme::medium(size::BODY + 1.0), t.text, wide);
        let card = Align2::CENTER_BOTTOM.anchor_size(pos2(rect.center().x, bottom), galley.size() + vec2(20.0, 10.0));
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(card, CornerRadius::same(4), t.panel.gamma_multiply(0.88));
        painter.galley(card.min + vec2(10.0, 5.0), galley, t.text);
        bottom = card.top() - 4.0;
    }
}

/// Plays the sounds that begin between `before` and the cursor; with
/// `begins`, also those that are going on there.
pub fn hear(open: &Open, level: &mut Level, before: f32, begins: bool) {
    let mut cues: Vec<(&str, f32, f32)> = Vec::new();
    for track in open.timeline.tracks.iter().filter(|track| !track.muted) {
        let TrackKind::Sounds(sounds) = &track.kind else {
            continue;
        };
        for cue in sounds {
            // One that starts again at its end goes on from there.
            let passed = if before <= open.time {
                before < cue.at && cue.at <= open.time
            } else {
                cue.at > before || cue.at <= open.time
            };
            let goes_on = begins && cue.at <= open.time;
            if passed || goes_on {
                let from = if goes_on { open.time - cue.at } else { 0.0 };
                cues.push((&cue.file, cue.volume, if from < LATE { 0.0 } else { from }));
            }
        }
    }
    if cues.is_empty() {
        return;
    }
    if let Some(stage) = level.parts().2 {
        for (file, volume, from) in cues {
            // A file that isn't there says so in the lanes.
            let _ = stage.play_cue(file, volume, from);
        }
    }
}

/// The size of the game's window and its 2D camera, for a level without a
/// start of its own.
pub fn own_2d(start: Option<(Vec2, f32)>, window: Vec2) -> Eye {
    let (center, zoom) = start.unwrap_or((window / 2.0, 1.0));
    Eye::Flat { center, zoom }
}

/// Whether any shot is there at all.
pub fn has_shots(json: &Value) -> bool {
    super::file::tracks(json)
        .iter()
        .any(|track| super::file::list_of(track) == "shots")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use ponko::math::vec2 as at;

    use super::*;
    use crate::document::Entity;

    #[test]
    fn a_camera_goes_from_the_games_to_the_places_of_the_shots() {
        let mut doc = Document::new();
        let root = doc.edit("Add", |tx| {
            tx.spawn(Entity::new(
                json!({ "EntityName": "Close", "Transform2D": { "position": [100, 0] },
                "CameraShot": { "zoom": 4.0 } }),
            ));
            tx.spawn(Entity::new(json!({ "EntityName": "Scene" })))
        });
        let mut open = Open::new("scene.json");
        open.root = Some(Who::Own(root));
        let text = r#"{ "format": "ponko-timeline", "seconds": 4, "tracks": [
            { "shots": [{ "at": 1, "from": "/Close", "blend": 1, "ease": "linear" }, { "at": 3 }] },
            { "captions": [{ "at": 1, "seconds": 1, "text": "Look." }] }
        ] }"#;
        open.timeline = std::sync::Arc::new(ponko::timeline::Timeline::from_json(text).unwrap());
        let own = own_2d(None, at(200.0, 100.0));
        let mut then = |time: f32| {
            open.time = time;
            let Some(Eye::Flat { center, zoom }) = camera(&open, &doc, Some(own), true) else {
                panic!("2D")
            };
            (center.to_array().map(f32::round), zoom.round(), captions(&open).count())
        };
        assert_eq!(then(0.5), ([100.0, 50.0], 1.0, 0));
        assert_eq!(then(1.5), ([100.0, 25.0], 2.0, 1));
        assert_eq!(then(2.5), ([100.0, 0.0], 4.0, 0));
        assert_eq!(then(3.5), ([100.0, 50.0], 1.0, 0));
    }
}
