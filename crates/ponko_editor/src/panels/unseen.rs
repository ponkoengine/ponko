//! Why what is selected can't be seen in the view, under its name in the
//! Inspector: what the engine says of it (`why_not_visible`), and the eye in
//! the hierarchy, which is only about the view.

use eframe::egui::{self, RichText, Ui};
use ponko::Entity;
use ponko::visibility::Why;

use crate::document::Id;
use crate::editor::{Editor, Request};
use crate::entities;
use crate::icons;
use crate::level::Level;
use crate::theme::{size, space, theme};
use crate::widgets;

/// What helps, on a button.
enum Fix {
    /// Shows it in the view again: the eye.
    Eye(Id),
    /// Takes `Hidden` or `Disabled` off it.
    Switch(Id, &'static str),
    /// Moves the view to it.
    Go,
}

pub fn line(ui: &mut Ui, editor: &mut Editor, level: &mut Level, id: Id) {
    let reasons = reasons(level, id);
    if reasons.is_empty() {
        return;
    }
    let t = theme(ui);
    let mut wanted = None;
    for (text, fix) in reasons {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            ui.label(widgets::icon(icons::EYE_SLASH).color(t.warn));
            let word = match fix {
                Some(Fix::Eye(_)) => Some("Show"),
                Some(Fix::Switch(_, "Hidden")) => Some("Show"),
                Some(Fix::Switch(..)) => Some("Switch on"),
                Some(Fix::Go) => Some("Go there"),
                None => None,
            };
            let button = if word.is_some() { 74.0 } else { 0.0 };
            let room = (ui.available_width() - button).max(40.0);
            let text = RichText::new(text).size(size::SMALL).color(t.text_dim);
            ui.allocate_ui_with_layout(
                egui::vec2(room, 0.0),
                egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                |ui| {
                    ui.set_min_width(room);
                    ui.add(egui::Label::new(text).wrap());
                },
            );
            if word.is_some_and(|word| widgets::small_button(ui, word).clicked()) {
                wanted = fix;
            }
        });
    }
    match wanted {
        Some(Fix::Eye(id)) => level.hide(&[id], false),
        Some(Fix::Switch(id, switch)) => entities::set_off(level, &[id], switch, false),
        Some(Fix::Go) => editor.request(Request::Command("entity.frame")),
        None => {}
    }
}

fn reasons(level: &mut Level, id: Id) -> Vec<(String, Option<Fix>)> {
    let mut out = Vec::new();
    for (switch, word) in [("Disabled", "Switched off"), ("Hidden", "Hidden in the game")] {
        let off = entities::off(&level.doc, id, switch);
        if !off.itself && !off.above {
            continue;
        }
        let line = std::iter::successors(Some(id), |&id| level.doc.entity(id).and_then(|e| e.parent())).take(256);
        let at = line.filter(|&id| entities::off(&level.doc, id, switch).itself).last();
        let at = at.unwrap_or(id);
        let text = if at == id {
            word.to_string()
        } else {
            format!("{word} with {}, which it hangs off", level.doc.label(at))
        };
        out.push((text, Some(Fix::Switch(at, switch))));
    }
    if level.hidden.contains(&id) {
        let text = "Hidden in this view only, by the eye in the hierarchy. The game shows it.";
        out.push((text.into(), Some(Fix::Eye(id))));
        return out;
    }
    if !out.is_empty() {
        return out;
    }
    let Some(seen) = level.engine().map(|ctx| ctx.why_not_visible(Entity::from_bits(id))) else {
        return out;
    };
    for reason in seen.reasons {
        let (text, fix) = match reason.why {
            // A trigger or a sound has no picture, and particles may not
            // have begun.
            Why::NothingToDraw | Why::NoParticles | Why::Gone | Why::Hidden | Why::Disabled => continue,
            Why::OutOfView => ("Outside this view".to_string(), Some(Fix::Go)),
            Why::TooSmall => ("Smaller than a pixel in this view".to_string(), Some(Fix::Go)),
            _ => {
                let mut letters = reason.text.chars();
                let first = letters.next().map(|c| c.to_uppercase().collect::<String>());
                (first.unwrap_or_default() + letters.as_str(), None)
            }
        };
        if out.iter().all(|(said, _)| *said != text) {
            out.push((text, fix));
        }
    }
    out
}
