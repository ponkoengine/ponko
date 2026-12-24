//! The bar under the particles that play: from the start, stop, any moment,
//! slower, again, and how many there are.

use eframe::egui::{self, Align2, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2};

use super::player::Motion;
use super::{gallery, is_effect};
use crate::commands::Command;
use crate::editor::Editor;
use crate::level::{Framing, Level};
use crate::overlay::{island, line, menu_button};
use crate::theme::{self, size, space, theme};
use crate::{icons, keys, widgets};

inventory::submit! {
    Command::new("effect.restart", "Restart Particles", icons::SKIP_BACK, |editor| {
        if let Some(level) = editor.level_mut() {
            level.effects.restart();
            level.effects.play(true);
        }
    })
    .when(plays)
}

inventory::submit! {
    Command::new("effect.play", "Play or Stop Particles", icons::PLAY, |editor| {
        if let Some(level) = editor.level_mut() {
            let on = !level.effects.playing;
            level.effects.play(on);
        }
    })
    .when(plays)
}

fn plays(editor: &Editor) -> bool {
    editor.level().is_some_and(|level| !level.effects.live.is_empty())
}

/// How far above the lower edge of the view it is: over what is said there.
const OVER: f32 = 34.0;

/// Draws it in the view `rect`, if there is something that plays.
pub fn ui(ui: &mut Ui, editor: &mut Editor, level: &mut Level, view: egui::Id, rect: Rect) {
    let t = theme(ui);
    let bottom = rect.bottom() - OVER;
    if let Some(why) = level.effects.why.clone() {
        let id = ui.scope_id().with("why");
        let wide = ui.data(|d| d.get_temp(id)).unwrap_or(300.0);
        let over = if level.effects.live.is_empty() { 0.0 } else { 38.0 };
        let at = Rect::from_center_size(pos2(rect.center().x, bottom - 17.0 - over), Vec2::new(wide, 34.0));
        let shown = island(ui, at, false, |ui| {
            ui.add_space(space::S);
            ui.label(RichText::new(icons::WARNING).color(t.warn));
            ui.label(RichText::new(&why.text).color(t.text));
            ui.add_space(space::S);
            if why.away && widgets::small_button(ui, "Show It").clicked() {
                level.framing = Some(Framing::Everything);
            }
        });
        keep_width(ui, id, wide, shown.width());
    }
    if level.effects.live.is_empty() {
        return;
    }
    let is_effect = is_effect(&level.doc);
    if is_effect && !level.effects.offered {
        level.effects.offered = true;
        if gallery::is_blank(&level.doc) {
            editor.gallery = Some(gallery::Gallery::instead(&level.name));
        }
    }
    // What there is no room for is left out, the least needed first.
    let room = rect.width();
    let id = ui.scope_id().with("effect bar");
    let wide = ui.data(|d| d.get_temp(id)).unwrap_or(560.0);
    let at = Rect::from_center_size(pos2(rect.center().x, bottom - 17.0), Vec2::new(wide, 34.0));
    let shown = island(ui, at, false, |ui| {
        let play = &mut level.effects;
        let hint = format!("From the start   {}", keys::text(ui.ctx(), "view.hand"));
        if widgets::icon_button(ui, icons::SKIP_BACK, false, hint.trim_end()).clicked() {
            play.restart();
            play.play(true);
        }
        let (icon, hint) = if play.playing {
            (icons::PAUSE, "Stop here")
        } else {
            (icons::PLAY, "Go on")
        };
        if widgets::icon_button(ui, icon, false, hint).clicked() {
            let on = !play.playing;
            play.play(on);
        }
        if let Some(to) = time(ui, play.at, play.length, (room - 420.0).clamp(80.0, 220.0)) {
            play.seek(to);
        }
        line(ui);
        let speeds = [
            (1.0, "1×", "As in the game"),
            (0.5, "½×", "Half as fast"),
            (0.25, "¼×", "A quarter as fast"),
        ];
        let now = speeds.iter().find(|s| s.0 == play.speed).map_or("1×", |s| s.1);
        menu_button(ui, now, |ui| {
            for (speed, _, name) in speeds {
                let on = play.speed == speed;
                if widgets::menu_item(ui, check(on), name, None, true).clicked() {
                    play.speed = speed;
                    ui.close();
                }
            }
        });
        let every = play
            .every
            .map_or_else(|| icons::REPEAT.to_string(), |s| format!("{} {s} s", icons::REPEAT));
        menu_button(ui, &every, |ui| {
            let ways = [None, Some(0.5), Some(1.0), Some(2.0), Some(3.0), Some(5.0), Some(10.0)];
            for way in ways {
                let name = way.map_or_else(|| "Again when it is over".into(), |s| format!("Again every {s} s"));
                if widgets::menu_item(ui, check(play.every == way), &name, None, true).clicked() {
                    play.every = way;
                    play.restart();
                    ui.close();
                }
            }
        });
        if room > 620.0 {
            menu_button(ui, icons::PATH, |ui| {
                for (motion, name) in Motion::ALL {
                    if widgets::menu_item(ui, check(play.motion == motion), name, None, true).clicked() {
                        play.motion = motion;
                        play.play(true);
                        ui.close();
                    }
                }
            });
            if widgets::icon_button(
                ui,
                icons::DICE_FIVE,
                play.dice != 0,
                "Other chances: does it look good each time?",
            )
            .clicked()
            {
                play.roll();
            }
        }
        if room > 520.0 {
            line(ui);
            counter(ui, play.count, play.limit, play.full);
        }
        if room > 460.0 {
            line(ui);
            let hint = if is_effect {
                "Take another ready effect"
            } else {
                "Add a ready effect"
            };
            if widgets::icon_button(ui, icons::SPARKLE, false, hint).clicked() {
                editor.gallery = Some(if is_effect {
                    gallery::Gallery::instead(&level.name)
                } else {
                    gallery::Gallery::beside(None)
                });
            }
        }
    });
    keep_width(ui, id, wide, shown.width());
    space_restarts(ui, editor, level, view);
    if level.effects.is_running() {
        ui.ctx().request_repaint();
    }
}

fn check(on: bool) -> &'static str {
    if on { icons::CHECK } else { "" }
}

/// How wide it was is known for the next frame, to be in the middle.
fn keep_width(ui: &Ui, id: egui::Id, was: f32, wide: f32) {
    if (was - wide).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, wide));
        ui.ctx()
            .request_discard("the bar under the particles got another width");
    }
}

/// The line of time; where it was put.
fn time(ui: &mut Ui, at: f32, length: f32, width: f32) -> Option<f32> {
    let t = theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width + 44.0, space::ROW + 2.0), Sense::click_and_drag());
    let info = || egui::WidgetInfo::slider(true, f64::from(at), "Time of the particles");
    response.widget_info(info);
    let bar = Rect::from_min_max(
        pos2(rect.left() + 8.0, rect.center().y - 2.0),
        pos2(rect.left() + width, rect.center().y + 2.0),
    );
    let part = (at / length.max(0.01)).clamp(0.0, 1.0);
    let painter = ui.painter();
    let round = CornerRadius::same(2);
    painter.rect(bar, round, t.field, Stroke::new(1.0, t.line), StrokeKind::Outside);
    let x = bar.left() + part * bar.width();
    painter.rect_filled(Rect::from_min_max(bar.min, pos2(x, bar.bottom())), round, t.accent);
    let hot = response.hovered() || response.dragged() || response.has_focus();
    painter.circle(
        pos2(x, bar.center().y),
        if hot { 6.0 } else { 4.5 },
        t.accent,
        Stroke::NONE,
    );
    let text = format!("{at:.2} s");
    let end = pos2(rect.right(), rect.center().y);
    painter.text(end, Align2::RIGHT_CENTER, text, theme::mono(size::SMALL), t.text_dim);
    let to = |p: Pos2| (p.x - bar.left()) / bar.width() * length;
    if response.dragged() || response.clicked() {
        return response.interact_pointer_pos().map(to);
    }
    let by = ui.input(|i| {
        let pressed = |key| f32::from(u8::from(i.key_pressed(key)));
        pressed(egui::Key::ArrowRight) - pressed(egui::Key::ArrowLeft)
    });
    let moved = (response.has_focus() && by != 0.0).then_some(at + by * 0.05);
    response.on_hover_text("Drag to look at a moment");
    moved
}

fn counter(ui: &mut Ui, count: usize, limit: usize, full: bool) {
    let t = theme(ui);
    // As wide as the most, or the bar would tremble.
    let font = theme::regular(size::SMALL);
    let most = format!("{limit} of {limit}");
    let wide = ui.painter().layout_no_wrap(most, font.clone(), t.text).size().x;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(wide + 16.0, space::ROW + 2.0), Sense::hover());
    let color = if full { t.warn } else { t.text_dim };
    let text = format!("{count} of {limit}");
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, text, font, color);
    response.on_hover_text(if full {
        "The limit is reached: some particles are left out. Raise Max Particles, or give off fewer."
    } else {
        "Particles there now, of the most there can be. The memory for the most is always taken."
    });
}

/// The key that moves the view while it is held begins again when it is
/// only tapped.
fn space_restarts(ui: &Ui, editor: &Editor, level: &mut Level, view: egui::Id) {
    // On a button, the key presses that.
    let focus = ui.memory(|m| m.focused()).is_none_or(|focus| focus == view);
    let free = focus && editor.level_is_active(&level.name) && !editor.is_covered() && !editor.panel_has_keys();
    let (down, dragged, now) = ui.input(|i| {
        let down = keys::is_down(i, "view.hand");
        (down, i.pointer.any_down() || i.pointer.any_pressed(), i.time)
    });
    match level.effects.held {
        None if down && free => level.effects.held = Some((now, dragged)),
        Some((since, used)) if down => level.effects.held = Some((since, used || dragged)),
        Some((since, used)) => {
            level.effects.held = None;
            if !used && now - since < 0.3 {
                level.effects.restart();
                level.effects.play(true);
            }
        }
        None => {}
    }
}

/// Asks for the page with the ready effects, for the Add menus.
pub fn ready_item(ui: &mut Ui, editor: &mut Editor, place: Option<crate::stage::Place>) {
    if widgets::menu_item(ui, icons::SPARKLE, "Ready Effect…", None, true).clicked() {
        editor.gallery = Some(gallery::Gallery::beside(place));
        ui.close();
    }
}
