//! How a graph begins: who moves by it, which ready arrangement it starts
//! from, and which clip is which.

use std::collections::BTreeMap;

use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, pos2,
};
use serde_json::Value;

use super::ready::{self, Arrangement};
use super::{Cast, change, file};
use crate::editor::Editor;
use crate::fields::pick;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

const CARD: Vec2 = Vec2::new(300.0, 62.0);
const WIDE: f32 = 2.0 * CARD.x + space::M;

#[derive(Default)]
pub struct Start {
    /// The arrangement that is chosen, once somebody did.
    chosen: Option<usize>,
    /// Clips that somebody chose, by the role; empty for none.
    clips: BTreeMap<&'static str, String>,
    /// The models with clips, and when they were looked for.
    models: Option<(u64, Vec<String>)>,
}

impl Start {
    /// Shows it for graph `name`; `cast` is who moves by it, if somebody is
    /// chosen.
    pub fn ui(&mut self, ui: &mut Ui, editor: &mut Editor, name: &str, whole: &Value, cast: Option<&Cast>) {
        let flat = super::is_flat(whole);
        let character = whole["character"].as_str().unwrap_or("").to_string();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let room = ui.available_width();
            let wide = WIDE.min(room - 2.0 * space::L);
            let side = ((room - wide) / 2.0).max(space::L);
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(side as i8, 24))
                .show(ui, |ui| {
                    ui.set_width(wide);
                    ui.spacing_mut().item_spacing.y = space::S;
                    match cast.filter(|cast| !cast.clips.is_empty()) {
                        Some(cast) => self.arrangements(ui, editor, name, &character, flat, cast),
                        None => self.characters(ui, editor, name, &character),
                    }
                });
        });
    }

    fn characters(&mut self, ui: &mut Ui, editor: &mut Editor, name: &str, now: &str) {
        let Some(project) = &editor.project else { return };
        if self.models.as_ref().is_none_or(|(then, _)| *then != project.revision) {
            self.models = Some((project.revision, super::characters(project)));
        }
        let models = self.models.as_ref().map(|(_, all)| all.clone()).unwrap_or_default();
        title(
            ui,
            "Who moves by it?",
            "Any other character with clips of the same names can use the graph too.",
        );
        if !now.is_empty() {
            let text = format!("{now} has no clips to play.");
            crate::panels::sections::note(ui, icons::WARNING, theme(ui).warn, &text);
        }
        if models.is_empty() {
            let text = "Drag a glTF model with clips from your computer into the Files panel. Characters from \
                        Mixamo, Quaternius or Kenney have some.";
            widgets::empty(ui, icons::PERSON, "No model here has clips yet", text, |_| {});
            return;
        }
        let mut chosen = None;
        cards(ui, models.len(), |ui, i, rect, response| {
            let model = &models[i];
            card(ui, rect, response, false);
            let inner = rect.shrink(7.0);
            let picture = Rect::from_min_size(inner.min, Vec2::splat(inner.height()));
            let made = editor
                .project
                .as_ref()
                .and_then(|p| editor.thumbnails.get(ui.ctx(), p, model));
            match made {
                Some(made) => made.paint(ui.painter(), picture, theme(ui).text),
                None => glyph(ui, picture, icons::PERSON),
            }
            let (folder, title) = model.rsplit_once('/').unwrap_or(("", model));
            words(ui, inner.left() + picture.width() + space::M, inner, title, folder);
            if response.clicked() {
                chosen = Some(model.clone());
            }
        });
        if let Some(model) = chosen {
            let label = format!("Choose {}", model.rsplit('/').next().unwrap_or(&model));
            change(editor, name, label, None, |graph| graph["character"] = model.into());
        }
    }

    fn arrangements(&mut self, ui: &mut Ui, editor: &mut Editor, name: &str, character: &str, flat: bool, cast: &Cast) {
        let clips = cast.names();
        let all: Vec<&Arrangement> = ready::ALL.iter().filter(|a| a.flat || !flat).collect();
        let best = || all.iter().position(|a| a.fits(&clips)).unwrap_or(all.len() - 1);
        let chosen = self.chosen.unwrap_or_else(best).min(all.len() - 1);
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_max_width(ui.available_width() - 130.0);
                let text = "Choose what comes closest. Everything in it can be changed afterwards.";
                title(ui, "How does it move?", text);
            });
            if !flat {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let short = character.rsplit('/').next().unwrap_or(character);
                    let button = widgets::small_button(ui, &format!("{}  {short}", icons::PERSON));
                    if button.on_hover_text("Another character").clicked() {
                        change(editor, name, "Choose Another Character", None, |graph| {
                            file::take(graph, "character");
                        });
                    }
                });
            }
        });
        cards(ui, all.len(), |ui, i, rect, response| {
            let one = all[i];
            card(ui, rect, response, i == chosen);
            let inner = rect.shrink(7.0);
            let picture = Rect::from_min_size(inner.min, Vec2::splat(inner.height()));
            glyph(ui, picture, one.icon);
            words(ui, inner.left() + picture.width() + 2.0, inner, one.title, one.about);
            if response.clicked() {
                self.chosen = Some(i);
            }
        });
        let arrangement = all[chosen];
        if !arrangement.roles.is_empty() {
            ui.add_space(space::L);
            let t = theme(ui);
            let text = RichText::new("Its clips, by their names").font(theme::medium(size::BODY));
            ui.label(text.color(t.text));
        }
        let guessed = |start: &Self, role: &ready::Role| -> Option<String> {
            match start.clips.get(role.key) {
                Some(own) => Some(own.clone()).filter(|own| !own.is_empty()),
                None => ready::guess(role, &clips).map(str::to_string),
            }
        };
        let mut lacks = Vec::new();
        for role in arrangement.roles {
            let now = guessed(self, role);
            if now.is_none() && role.needed {
                lacks.push(role.title);
            }
            ui.horizontal(|ui| {
                let t = theme(ui);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(130.0, space::ROW), Sense::hover());
                let color = if now.is_some() { t.text } else { t.text_dim };
                crate::fields::field_text(ui, rect, role.title, color);
                let shown = now.as_deref().map_or("Has none", file::plain);
                let wide = ui.available_width().min(300.0);
                let head = pick::head(ui, wide, shown, now.is_none());
                let list = pick::List {
                    count: clips.len() + 1,
                    now: Some(
                        now.as_ref()
                            .and_then(|now| clips.iter().position(|c| c == now))
                            .map_or(0, |i| i + 1),
                    ),
                    name: &|i| {
                        i.checked_sub(1)
                            .map_or("Has none".into(), |i| file::plain(&clips[i]).to_string())
                    },
                    about: &|_| String::new(),
                    icon: None,
                };
                if let Some(i) = pick::list(ui, &head, list) {
                    let clip = i.checked_sub(1).map(|i| clips[i].clone()).unwrap_or_default();
                    self.clips.insert(role.key, clip);
                }
            });
        }
        ui.add_space(space::L);
        let mut go = false;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(lacks.is_empty(), |ui| {
                go = widgets::main_button(ui, icons::PLAY, "Begin with It").clicked();
            });
            if let [lack, ..] = lacks.as_slice() {
                let text = format!("Choose the clip in which it {}", lower(lack));
                ui.label(RichText::new(text).size(size::SMALL).color(theme(ui).text_dim));
            }
        });
        if !go {
            return;
        }
        let mut made = arrangement.graph(character, &|key| {
            let role = arrangement.roles.iter().find(|role| role.key == key)?;
            guessed(self, role)
        });
        // The arms' layer is for everything above the hips.
        let names: Vec<String> = cast.joints.iter().map(|(name, _)| name.clone()).collect();
        if let (Some(layer), Some(joint)) = (
            file::list_mut(&mut made, "layers").first_mut(),
            ready::upper_body(&names),
        ) {
            layer["joints"] = serde_json::json!([joint]);
        }
        if file::list(&made, "layers").is_empty() {
            file::take(&mut made, "layers");
        }
        if flat {
            // It has no body to follow: the game says what it does.
            file::take(&mut made, "format");
            file::take(&mut made, "character");
            for value in file::list_mut(&mut made, "parameters") {
                file::take(value, "from");
            }
        }
        let empty = arrangement.roles.is_empty();
        if empty {
            // Something to see at once, and to go on from.
            if let Some(clip) = ready::guess(&ready::ALL[0].roles[0], &clips).or(clips.first().map(String::as_str)) {
                file::add_state(&mut made, Some(clip), [80.0, 120.0]);
            }
        }
        change(
            editor,
            name,
            format!("Begin with {}", arrangement.title),
            None,
            |graph| *graph = made,
        );
        super::state(editor, name).framing = true;
    }
}

fn lower(text: &str) -> String {
    let mut letters = text.chars();
    letters
        .next()
        .map(|first| first.to_lowercase().chain(letters).collect())
        .unwrap_or_default()
}

fn title(ui: &mut Ui, title: &str, text: &str) {
    let t = theme(ui);
    ui.label(RichText::new(title).font(theme::semibold(size::TITLE)).color(t.text));
    ui.add(egui::Label::new(RichText::new(text).size(size::SMALL).color(t.text_dim)).wrap());
    ui.add_space(space::M);
}

/// Cards in one or two columns.
fn cards(ui: &mut Ui, count: usize, mut add: impl FnMut(&mut Ui, usize, Rect, &egui::Response)) {
    let columns = if ui.available_width() >= WIDE - 1.0 { 2 } else { 1 };
    let wide = (ui.available_width() - (columns - 1) as f32 * space::M) / columns as f32;
    for row in 0..count.div_ceil(columns) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::M;
            for i in (row * columns..(row + 1) * columns).take_while(|i| *i < count) {
                let (rect, response) = ui.allocate_exact_size(Vec2::new(wide, CARD.y), Sense::click());
                add(ui, i, rect, &response);
            }
        });
        ui.add_space(space::S);
    }
}

fn card(ui: &Ui, rect: Rect, response: &egui::Response, on: bool) {
    let t = theme(ui);
    let round = CornerRadius::same(space::ROUND_LARGE);
    let fill = if response.hovered() { t.hover } else { t.raised };
    let line = if on || response.has_focus() {
        Stroke::new(2.0, t.accent)
    } else {
        Stroke::new(1.0, t.line)
    };
    ui.painter().rect(rect, round, fill, line, StrokeKind::Inside);
}

fn glyph(ui: &Ui, rect: Rect, icon: &str) {
    let font = theme::regular(24.0);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, icon, font, theme(ui).text_dim);
}

/// A name and what it is, from `left` on.
fn words(ui: &Ui, left: f32, inner: Rect, title: &str, about: &str) {
    let t = theme(ui);
    let wide = inner.right() - left;
    let painter = ui.painter();
    let line = |text: &str, font, color, rows| {
        let mut job = egui::text::LayoutJob::simple(text.into(), font, color, wide);
        job.wrap.max_rows = rows;
        painter.layout_job(job)
    };
    let title = line(title, theme::medium(size::BODY), t.text, 1);
    let about = line(about, theme::regular(size::SMALL), t.text_dim, 2);
    let high = title.size().y + if about.is_empty() { 0.0 } else { about.size().y + 1.0 };
    let top = inner.center().y - high / 2.0;
    let below = top + title.size().y + 1.0;
    painter.galley(pos2(left, top), title, t.text);
    painter.galley(pos2(left, below), about, t.text_dim);
}
