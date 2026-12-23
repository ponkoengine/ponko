//! The Inspector panel: the components of the selected entities and their
//! fields. The widgets are in `fields/`; this file lists the components,
//! keeps what was read of them, and writes what changed into the document.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, CornerRadius, CursorIcon, Frame, Layout, Margin, Popup, Rect, Response, RichText, ScrollArea,
    Sense, Stroke, TextEdit, Ui, Vec2, pos2,
};
use serde_json::{Map, Value};

use super::{Panel, PanelDef, Place};
use crate::about::{icon, title};
use crate::document::{Document, Id, Tx, words};
use crate::editor::{Editor, Request};
use crate::fields::{self, Ask, Env, Field, Kept};
use crate::level::Level;
use crate::log::Level as Weight;
use crate::schema::{Catalog, INTERNAL, guess};
use crate::theme::{self, size, space, theme};
use crate::{code, entities, icons, transform, widgets};

inventory::submit! {
    PanelDef {
        id: "inspector",
        title: "Inspector",
        icon: icons::SLIDERS_HORIZONTAL,
        place: Place::Right,
        order: 0,
        open_by_default: true,
        make: || Box::new(Inspector::default()),
    }
}

#[derive(Default)]
struct Inspector {
    /// The name while it is being typed, and whose it is.
    name: Option<(Id, String)>,
    search: String,
    shown: Shown,
}

/// A component as it is shown.
struct Section {
    name: String,
    /// Every field, as it was read and as the widgets change it.
    before: Value,
    value: Value,
    schema: Value,
    base: Option<Value>,
    /// Where the selected entities differ.
    mixed: BTreeSet<String>,
    problem: Option<String>,
    known: bool,
    from_game: bool,
}

/// What was read of the selected entities: read again only after a change.
#[derive(Default)]
struct Shown {
    made: Option<Made>,
    /// The engine draws a change a frame after it was made, and may refuse
    /// it then.
    settled: bool,
    /// When it was read last, and how long that took.
    took: Option<(Instant, Duration)>,
    sections: Vec<Section>,
    /// Components only some of the selected have, and how many do.
    some: Vec<(String, usize)>,
    /// Components switched off in at least one of them.
    off: BTreeSet<String>,
    /// Whose size and model these are.
    of: Option<Id>,
    size: [f32; 3],
    model: Option<String>,
    /// The sound that is playing.
    heard: Option<String>,
}

#[derive(PartialEq, Clone)]
struct Made {
    level: String,
    revision: u64,
    ids: Vec<Id>,
    world_place: bool,
    /// Changes when a build brings other components, or a picture or a
    /// model is loaded.
    catalog: usize,
    loading: bool,
    problems: usize,
    order: usize,
}

/// What a click in a component's head or menu asks for.
enum Do {
    Remove(String),
    Reset(String),
    Copy(String),
    Paste,
    /// Switch it off, or on again.
    Switch(String, bool),
    /// Throw away what is switched off.
    Forget(String),
    /// The first goes to where the second is.
    Move(String, String),
    /// One place up, or down.
    Shift(String, bool),
}

/// A component copied: `{ "format": "ponko-component", .. }`.
fn copied(editor: &Editor) -> Option<(String, Value)> {
    entities::component_text(editor.copied.as_deref()?)
}

/// The section being dragged to another place.
struct DraggedSection(String);

impl Panel for Inspector {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let Some(name) = editor.level().map(|l| l.name.clone()) else {
            widgets::empty(ui, icons::SLIDERS_HORIZONTAL, "No level open", "", |_| {});
            return;
        };
        let Some(mut level) = editor.take_level(&name) else {
            return;
        };
        match level.selection.primary() {
            Some(id) => {
                // Each entity's fields are its own: what is being typed in
                // one must not turn up in the next.
                ui.push_id(id, |ui| self.entities(ui, editor, &mut level, id));
            }
            None => self.level(ui, editor, &mut level),
        }
        editor.put_level(level);
    }
}

impl Inspector {
    fn entities(&mut self, ui: &mut Ui, editor: &mut Editor, level: &mut Level, id: Id) {
        self.head(ui, level, id);
        self.shown.read(editor, level, id);
        let stage = level.parts().2;
        self.shown.heard = stage.and_then(|s| s.heard().map(str::to_string));
        let mut kept = std::mem::take(&mut editor.workspace.fields);
        let mut asks = Vec::new();
        let mut todo = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.pinned(ui, editor, level, &mut kept, &mut asks);
            let mut sections = std::mem::take(&mut self.shown.sections);
            let words = search_words(&self.search);
            let mut found = false;
            for section in &mut sections {
                let name = section.name.clone();
                let shown = ui.push_id(name, |ui| {
                    self.section(ui, editor, level, section, &words, &mut kept, &mut asks, &mut todo)
                });
                found |= shown.inner;
            }
            self.shown.sections = sections;
            if !words.is_empty() && !found {
                ui.add_space(space::XL);
                nothing_found(ui, &self.search);
                return;
            }
            if words.is_empty() {
                self.switched_off(ui, &mut todo);
                self.some_have(ui, level);
                ui.add_space(space::L);
                add_buttons(ui, editor, level, &mut todo);
                ui.add_space(space::XL);
            }
        });
        editor.workspace.fields = kept;
        if let Some(todo) = todo {
            self.do_it(editor, level, todo);
        }
        answer(editor, level, asks);
    }

    /// The name of the entity and its switches, or how many are selected.
    fn head(&mut self, ui: &mut Ui, level: &mut Level, id: Id) {
        let t = theme(ui);
        let Some(entity) = level.doc.entity(id).cloned() else {
            return;
        };
        let ids = level.selection.ids().to_vec();
        Frame::new().inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                self.switches(ui, level, id, &ids);
                let (icon, look) = entities::icon(&entity);
                ui.label(RichText::new(icon).size(18.0).color(look.color(&t)));
                if ids.len() > 1 {
                    ui.label(RichText::new(format!("{} entities", ids.len())).font(theme::medium(14.0)))
                        .on_hover_text("What is changed here changes in all of them");
                } else {
                    self.name(ui, level, id);
                }
            });
            if let Some(prefab) = entity.prefab().filter(|_| ids.len() == 1) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = space::S;
                    ui.label(widgets::icon(icons::PACKAGE).color(t.kind_group));
                    ui.add(egui::Label::new(RichText::new(prefab).size(size::SMALL).color(t.text_dim)).truncate())
                        .on_hover_text("It is made from this prefab, and keeps here only what differs from it");
                });
            }
            let width = ui.available_width();
            widgets::search(ui, &mut self.search, "Search fields", width);
        });
        line_under(ui);
    }

    fn switches(&self, ui: &mut Ui, level: &mut Level, id: Id, ids: &[Id]) {
        let off = entities::off(&level.doc, id, "Disabled");
        let mut on = !off.itself;
        let response = ui.scope(|ui| fields::switch(ui, &mut on));
        let hint = match (off.itself, off.above) {
            (true, _) => "Switched off, with everything under it: the game leaves it out until it is switched on",
            (false, true) => "What it hangs off is switched off, and it with it",
            _ => "Part of the game. Without the tick it is there, but switched off.",
        };
        response.response.on_hover_text(hint);
        if response.inner {
            entities::set_off(level, ids, "Disabled", !on);
        }
        let hidden = entities::off(&level.doc, id, "Hidden");
        let icon = if hidden.itself { icons::EYE_SLASH } else { icons::EYE };
        let hint = match (hidden.itself, hidden.above) {
            (true, _) => "Hidden in the game: it moves and collides, but isn't drawn",
            (false, true) => "What it hangs off is hidden, and it with it",
            _ => "Hide it in the game",
        };
        if widgets::icon_button(ui, icon, hidden.itself, hint).clicked() {
            entities::set_off(level, ids, "Hidden", !hidden.itself);
        }
    }

    fn name(&mut self, ui: &mut Ui, level: &mut Level, id: Id) {
        if self.name.as_ref().is_none_or(|(of, _)| *of != id) {
            self.name = Some((id, level.doc.label(id)));
        }
        let Some((_, name)) = &mut self.name else { return };
        let edit = TextEdit::singleline(name)
            .id(ui.scope_id().with("name"))
            .font(theme::medium(14.0))
            .margin(Margin::symmetric(8, 4))
            .event_filter(fields::KEYS)
            .desired_width(ui.available_width());
        let edit = ui.add(edit);
        if fields::escaped(ui, &edit) {
            level.doc.cancel();
            self.name = None;
            return;
        }
        // Each letter counts at once, so none is lost whatever comes next.
        if edit.changed() {
            entities::rename_live(level, id, name);
        }
        if !edit.has_focus() {
            self.name = None;
        }
    }

    /// The fields somebody wants at the top, of those that are here.
    fn pinned(&mut self, ui: &mut Ui, editor: &mut Editor, level: &mut Level, kept: &mut Kept, asks: &mut Vec<Ask>) {
        if kept.pinned.is_empty() || !self.search.is_empty() {
            return;
        }
        let mut sections = std::mem::take(&mut self.shown.sections);
        let pins = kept.pinned.clone();
        let mut here = Vec::new();
        for (component, path) in &pins {
            let Some(at) = sections.iter().position(|s| s.name == *component) else {
                continue;
            };
            if resolve(&sections[at].schema, &sections[at].value, path).is_some() {
                here.push((at, path.as_str()));
            }
        }
        if !here.is_empty() {
            heading(ui, icons::PUSH_PIN, "Kept at the top");
            body(ui, |ui| {
                for (at, path) in here {
                    let section = &mut sections[at];
                    let Some((schema, _)) = resolve(&section.schema, &section.value, path) else {
                        continue;
                    };
                    let schema = schema.clone();
                    let base = section.base.as_ref().and_then(|base| at_path(base, path)).cloned();
                    let Some(slot) = at_path_mut(&mut section.value, path) else {
                        continue;
                    };
                    let mut env = self.env(&level.doc, editor, kept);
                    env.size = self.size_for(level, &section.name);
                    env.mixed.clone_from(&section.mixed);
                    env.line_up(ui);
                    let mut field = Field::new(&section.name, &schema, base.as_ref(), &mut env);
                    field.path = path.to_string();
                    let changed = ui
                        .push_id(("pinned", at), |ui| fields::show(ui, &mut field, slot))
                        .inner;
                    let cancel = env.cancel;
                    asks.append(&mut env.asks);
                    write_back(level, section, changed, cancel, kept.world_place);
                }
            });
        }
        self.shown.sections = sections;
    }

    fn env<'e>(&self, doc: &'e Document, editor: &'e mut Editor, kept: &'e mut Kept) -> Env<'e> {
        let mut env = Env::new(Some(doc), editor.project.as_ref(), &mut editor.thumbnails, kept);
        env.size = self.shown.size;
        env.heard.clone_from(&self.shown.heard);
        env.model.clone_from(&self.shown.model);
        env
    }

    /// How large what is shown is, as component `name` counts it.
    fn size_for(&self, level: &Level, name: &str) -> [f32; 3] {
        let size = self.shown.size;
        self.shown
            .of
            .map_or(size, |id| entities::size_for(level, id, name, size))
    }

    /// One component; whether anything of it is shown.
    #[expect(clippy::too_many_arguments, reason = "what a section can ask for")]
    fn section(
        &self,
        ui: &mut Ui,
        editor: &mut Editor,
        level: &mut Level,
        section: &mut Section,
        search: &[String],
        kept: &mut Kept,
        asks: &mut Vec<Ask>,
        todo: &mut Option<Do>,
    ) -> bool {
        let t = theme(ui);
        let title = title(&section.name);
        let low = title.to_lowercase();
        let by_name = !search.is_empty() && search.iter().all(|word| low.contains(word));
        if !search.is_empty() && !by_name && !fields::inside(&section.schema, &section.value, search, 0) {
            return false;
        }
        let key = section.name.clone();
        let mut open = *kept.open.get(&key).unwrap_or(&true);
        let head = self.section_head(ui, editor, section, &title, open || !search.is_empty(), todo);
        if head.clicked() {
            open = !open;
            kept.open.insert(key, open);
        }
        if !open && search.is_empty() {
            return true;
        }
        body(ui, |ui| {
            if let Some(problem) = &section.problem {
                note(ui, icons::WARNING, t.warn, problem);
            }
            if !section.known {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add_space(14.0);
                    let text = RichText::new("From code that isn't compiled").size(size::SMALL);
                    ui.label(text.color(t.text_dim));
                    if editor.project.is_some()
                        && widgets::small_button(ui, "Build")
                            .on_hover_text("Builds the game and asks it for its components")
                            .clicked()
                    {
                        editor.read_components();
                    }
                });
            }
            if section.name.starts_with("Transform") {
                seen_from(ui, level, kept);
            }
            let world = kept.world_place;
            let mut env = self.env(&level.doc, editor, kept);
            env.size = self.size_for(level, &section.name);
            env.code = section.from_game;
            env.mixed.clone_from(&section.mixed);
            if !by_name {
                env.search = search.to_vec();
            }
            env.line_up(ui);
            let changed = fields_of(ui, section, &mut env);
            let cancel = env.cancel;
            asks.append(&mut env.asks);
            write_back(level, section, changed, cancel, world);
        });
        true
    }

    fn section_head(
        &self,
        ui: &mut Ui,
        editor: &Editor,
        section: &Section,
        title: &str,
        open: bool,
        todo: &mut Option<Do>,
    ) -> Response {
        let t = theme(ui);
        let name = &section.name;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
        let head = ui.interact(rect, ui.scope_id().with(("section", name)), Sense::click_and_drag());
        let info = egui::WidgetInfo::selected(egui::Role::DisclosureTriangle, true, open, title);
        head.widget_info(|| info.clone());
        let hot = ui.rect_contains_pointer(rect);
        let fill = if hot || head.has_focus() { t.hover } else { t.raised };
        ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
        ui.painter()
            .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, t.panel));
        let at = |x: f32| pos2(rect.left() + x, rect.center().y);
        let middle = Align2::CENTER_CENTER;
        let caret = if open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
        let small = theme::regular(size::SMALL);
        ui.painter().text(at(14.0), middle, caret, small, t.text_faint);
        let color = if section.from_game { t.accent } else { t.text_dim };
        let font = theme::regular(size::ICON);
        ui.painter().text(
            at(33.0),
            middle,
            icon(&section.name, section.from_game),
            font.clone(),
            color,
        );
        let left = at(48.0);
        let text = ui
            .painter()
            .text(left, Align2::LEFT_CENTER, title, theme::medium(size::BODY), t.text);
        if section.problem.is_some() || !section.known {
            let at = pos2(text.right() + 14.0, rect.center().y);
            ui.painter()
                .text(at, middle, icons::WARNING, theme::regular(size::BODY), t.warn);
        }

        // Dragged to another place among the sections.
        if head.drag_started() {
            head.dnd_set_drag_payload(DraggedSection(name.clone()));
        }
        if head.dragged() {
            ui.set_cursor_icon(CursorIcon::Grabbing);
        }
        if head.dnd_hover_payload::<DraggedSection>().is_some_and(|d| d.0 != *name) {
            ui.painter()
                .hline(rect.x_range(), rect.top() + 1.0, Stroke::new(2.0, t.accent));
        }
        if let Some(dragged) = head.dnd_release_payload::<DraggedSection>()
            && dragged.0 != *name
        {
            *todo = Some(Do::Move(dragged.0.clone(), name.clone()));
        }

        let menu = Rect::from_center_size(pos2(rect.right() - 18.0, rect.center().y), Vec2::splat(24.0));
        let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(menu).id_salt(("dots", name)));
        let dots = widgets::icon_button(&mut corner, icons::DOTS_THREE, false, "");
        let info = egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Menu of {title}"));
        dots.widget_info(|| info.clone());
        let changed = section
            .base
            .as_ref()
            .is_some_and(|b| fields::differs(b, &section.value));
        if changed && (hot || dots.has_focus()) {
            let back = menu.translate(Vec2::new(-26.0, 0.0));
            let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(back).id_salt(("reset", name)));
            let hint = "Back to the defaults";
            if widgets::icon_button(&mut corner, icons::ARROW_COUNTER_CLOCKWISE, false, hint).clicked() {
                *todo = Some(Do::Reset(name.clone()));
            }
        }
        let clip = copied(editor).is_some_and(|(of, _)| of == *name);
        let mut items = |ui: &mut Ui| section_menu(ui, name, changed, clip, todo);
        Popup::menu(&dots).show(&mut items);
        Popup::context_menu(&head).width(220.0).show(&mut items);
        head
    }

    /// The components that are switched off: a click brings them back.
    fn switched_off(&self, ui: &mut Ui, todo: &mut Option<Do>) {
        let t = theme(ui);
        for name in &self.shown.off {
            let title = title(name);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
            ui.painter()
                .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, t.raised));
            let font = theme::regular(size::ICON);
            let at = |x: f32| pos2(rect.left() + x, rect.center().y);
            ui.painter()
                .text(at(33.0), Align2::CENTER_CENTER, icons::POWER, font, t.text_faint);
            let font = theme::regular(size::BODY);
            ui.painter()
                .text(at(48.0), Align2::LEFT_CENTER, &title, font, t.text_faint);
            let inside = Rect::from_min_max(rect.min, rect.max - Vec2::new(6.0, 0.0));
            let layout = egui::Layout::right_to_left(egui::Align::Center);
            let place = egui::UiBuilder::new()
                .max_rect(inside)
                .layout(layout)
                .id_salt(("off", name));
            let mut ui = ui.new_child(place);
            if widgets::icon_button(&mut ui, icons::TRASH, false, "Remove it for good").clicked() {
                *todo = Some(Do::Forget(name.clone()));
            }
            let on = widgets::small_button(&mut ui, "Switch on");
            if on
                .on_hover_text("It is kept here as it was, but the game doesn't see it")
                .clicked()
            {
                *todo = Some(Do::Switch(name.clone(), true));
            }
        }
    }

    /// Says which components only some of the selected have.
    fn some_have(&self, ui: &mut Ui, level: &Level) {
        if self.shown.some.is_empty() {
            return;
        }
        let t = theme(ui);
        ui.add_space(space::M);
        body(ui, |ui| {
            ui.label(
                RichText::new("Only some of them have")
                    .size(size::SMALL)
                    .color(t.text_faint),
            );
            let count = level.selection.len();
            for (name, have) in &self.shown.some {
                let text = format!("{}   {have} of {count}", title(name));
                ui.label(RichText::new(text).color(t.text_dim));
            }
        });
    }

    fn do_it(&mut self, editor: &mut Editor, level: &mut Level, todo: Do) {
        let ids = level.selection.ids().to_vec();
        match todo {
            Do::Remove(name) => level.doc.edit(format!("Remove {}", title(&name)), |tx| {
                for &id in &ids {
                    tx.remove(id, &name);
                }
            }),
            Do::Reset(name) => {
                let Some(id) = level.selection.primary() else { return };
                let value = entities::new_component(level, &editor.catalog, id, &name);
                let world = editor.workspace.fields.world_place;
                level.doc.edit(format!("Reset {}", title(&name)), |tx| {
                    for &id in &ids {
                        write(tx, id, &name, value.clone(), world);
                    }
                });
            }
            Do::Switch(name, on) => entities::switch_component(level, &ids, &name, on),
            Do::Forget(name) => level.doc.edit(format!("Remove {}", title(&name)), |tx| {
                for &id in &ids {
                    tx.update(id, |entity| entities::forget_off(entity, &name));
                }
            }),
            Do::Copy(name) => {
                let Some(id) = level.selection.primary() else { return };
                if let Some(text) = entities::copy_component(&level.doc, id, &name) {
                    editor.ctx.copy_text(text.clone());
                    editor.copied = Some(text);
                }
            }
            Do::Paste => {
                if let Some(text) = editor.copied.clone() {
                    entities::paste(level, &editor.catalog, &text, None);
                }
            }
            Do::Shift(name, up) => {
                let sections = &self.shown.sections;
                let at = sections.iter().position(|s| s.name == name);
                let pair = at.and_then(|at| {
                    let above = if up { at.checked_sub(1)? } else { at };
                    Some((sections.get(above + 1)?.name.clone(), sections[above].name.clone()))
                });
                if let Some((below, above)) = pair {
                    self.do_it(editor, level, Do::Move(below, above));
                }
            }
            Do::Move(from, to) => {
                let kept = &mut editor.workspace.fields.order;
                let mut order: Vec<String> = self.shown.sections.iter().map(|s| s.name.clone()).collect();
                let was = order.iter().position(|n| *n == from);
                let goal = order.iter().position(|n| *n == to);
                if let (Some(was), Some(goal)) = (was, goal) {
                    let moved = order.remove(was);
                    order.insert(if was < goal { goal - 1 } else { goal }, moved);
                }
                // Those that aren't here keep their places after them.
                order.extend(kept.iter().filter(|n| !order.contains(n)).cloned().collect::<Vec<_>>());
                *kept = order;
                self.shown.made = None;
            }
        }
    }

    /// What the panel shows while nothing is selected: the level itself.
    fn level(&mut self, ui: &mut Ui, editor: &mut Editor, level: &mut Level) {
        let t = theme(ui);
        Frame::new().inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = space::S;
            ui.horizontal(|ui| {
                ui.label(RichText::new(icons::MAP_TRIFOLD).size(18.0).color(t.text_dim));
                ui.label(RichText::new(words(level.title())).font(theme::medium(14.0)));
            });
            let count = match level.doc.len() {
                0 => "Nothing in it yet".to_string(),
                1 => "1 entity".to_string(),
                n => format!("{n} entities"),
            };
            ui.label(RichText::new(count).size(size::SMALL).color(t.text_dim));
        });
        line_under(ui);
        let resources = level.doc.resources().clone();
        if resources.is_empty() {
            let text = "Click an entity in the view or in the hierarchy to change it here.";
            widgets::empty(ui, icons::CURSOR_CLICK, "Nothing selected", text, |_| {});
            return;
        }
        let mut kept = std::mem::take(&mut editor.workspace.fields);
        let mut asks = Vec::new();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (name, value) in &resources {
                let known = editor.catalog.resource(name).cloned();
                heading(ui, icons::GEAR, &title(name));
                body(ui, |ui| {
                    let base = known.as_ref().and_then(|c| c.default.clone());
                    let mut whole = known.as_ref().map_or_else(|| value.clone(), |c| c.filled(value));
                    let schema = known.and_then(|c| c.schema).unwrap_or_else(|| guess(&whole));
                    let mut env = self.env(&level.doc, editor, &mut kept);
                    env.line_up(ui);
                    let mut field = Field::new(name, &schema, base.as_ref(), &mut env);
                    let changed = ui.push_id(name, |ui| fields::rows(ui, &mut field, &mut whole)).inner;
                    let cancel = env.cancel;
                    asks.append(&mut env.asks);
                    if cancel {
                        level.doc.cancel();
                    } else if changed {
                        let mut key = DefaultHasher::new();
                        ("resource", name).hash(&mut key);
                        let label = format!("Change {}", title(name));
                        level
                            .doc
                            .edit_merged(label, key.finish(), |tx| tx.set_resource(name, Some(whole)));
                    }
                });
            }
        });
        editor.workspace.fields = kept;
        answer(editor, level, asks);
    }
}

fn search_words(search: &str) -> Vec<String> {
    search.split_whitespace().map(str::to_lowercase).collect()
}

fn nothing_found(ui: &mut Ui, search: &str) {
    let t = theme(ui);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(format!("No field has “{}” in it", search.trim())).color(t.text_faint));
    });
}

fn line_under(ui: &Ui) {
    let t = theme(ui);
    ui.painter()
        .hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0, t.line));
}

/// The name of a part that can't be folded.
fn heading(ui: &mut Ui, icon: &str, text: &str) {
    let t = theme(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, t.raised);
    let at = |x: f32| pos2(rect.left() + x, rect.center().y);
    let font = theme::regular(size::BODY);
    ui.painter()
        .text(at(17.0), Align2::CENTER_CENTER, icon, font, t.text_faint);
    let font = theme::medium(size::SMALL);
    ui.painter().text(at(30.0), Align2::LEFT_CENTER, text, font, t.text_dim);
}

/// The place for the fields of a section.
fn body(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let margin = Margin {
        left: 6,
        right: 10,
        top: 6,
        bottom: 9,
    };
    Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        ui.set_width(ui.available_width());
        add(ui);
    });
}

/// A line that says something about a component.
fn note(ui: &mut Ui, icon: &str, color: egui::Color32, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add_space(8.0);
        ui.label(RichText::new(icon).size(size::BODY).color(color));
        ui.add(egui::Label::new(RichText::new(text).size(size::SMALL).color(color)).wrap());
    });
}

/// Which place the numbers of something attached mean, and the other one.
fn seen_from(ui: &mut Ui, level: &Level, kept: &mut Kept) {
    let Some(parent) = level
        .selection
        .primary()
        .and_then(|id| level.doc.entity(id)?.parent())
        .filter(|&up| level.doc.entity(up).is_some())
    else {
        return;
    };
    let t = theme(ui);
    let label = level.doc.label(parent);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S;
        ui.add_space(14.0);
        let text = if kept.world_place {
            "In the world".to_string()
        } else {
            format!("Seen from {label}")
        };
        let other = if kept.world_place {
            "From its parent"
        } else {
            "In the world"
        };
        let room = ui.available_width() - 100.0;
        let text = RichText::new(text).size(size::SMALL).color(t.text_faint);
        ui.allocate_ui_with_layout(
            Vec2::new(room, space::ROW - 4.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(room);
                ui.add(egui::Label::new(text).truncate());
            },
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::small_button(ui, other)
                .on_hover_text("Shows its place the other way; it stays where it is")
                .clicked()
            {
                kept.world_place = !kept.world_place;
            }
        });
    });
}

fn section_menu(ui: &mut Ui, name: &str, changed: bool, clip: bool, todo: &mut Option<Do>) {
    let fixed = name.starts_with("Transform");
    let mut item = |ui: &mut Ui, icon: &str, text: &str, on: bool, what: Do| {
        if widgets::menu_item(ui, icon, text, None, on).clicked() {
            *todo = Some(what);
            ui.close();
        }
    };
    ui.spacing_mut().item_spacing.y = 0.0;
    let own = || name.to_string();
    item(ui, icons::COPY, "Copy Component", true, Do::Copy(own()));
    item(ui, icons::CLIPBOARD, "Paste Values", clip, Do::Paste);
    item(
        ui,
        icons::ARROW_COUNTER_CLOCKWISE,
        "Reset to Defaults",
        changed,
        Do::Reset(own()),
    );
    item(ui, icons::CARET_UP, "Move Up", true, Do::Shift(own(), true));
    item(ui, icons::CARET_DOWN, "Move Down", true, Do::Shift(own(), false));
    ui.separator();
    item(ui, icons::POWER, "Switch Off", !fixed, Do::Switch(own(), false));
    item(ui, icons::TRASH, "Remove", !fixed, Do::Remove(own()));
}

fn add_buttons(ui: &mut Ui, editor: &mut Editor, level: &Level, todo: &mut Option<Do>) {
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        if widgets::button(ui, icons::PLUS, "Add component").clicked() {
            editor.request(Request::Command("entity.add_component"));
        }
        let clip = copied(editor).map(|(name, _)| name);
        let lacks = |name: &String| {
            let mut ids = level.selection.ids().iter();
            ids.any(|&id| level.doc.component(id, name).is_none())
        };
        if let Some(name) = clip.filter(lacks)
            && widgets::button(ui, icons::CLIPBOARD, &format!("Paste {}", title(&name))).clicked()
        {
            *todo = Some(Do::Paste);
        }
    });
}

/// Does what the fields asked for.
fn answer(editor: &mut Editor, level: &mut Level, asks: Vec<Ask>) {
    for ask in asks {
        match ask {
            Ask::Go(id) => {
                if level.doc.entity(id).is_some() {
                    level.selection.set([id]);
                }
            }
            Ask::Show(name) => {
                super::files::show(&editor.ctx, &name);
                editor.request(Request::Panel("files"));
            }
            Ask::Hear(name) => {
                let done = level.parts().2.map(|stage| stage.hear(&name));
                if let Some(Err(error)) = done {
                    editor.toast(Weight::Error, format!("Can't play {name}: {error}"));
                }
            }
            Ask::Code(name) => {
                let source = editor.project.as_ref().map(|p| p.root.join("src"));
                let found = source.and_then(|folder| code::find(&folder, &name));
                let done = match found {
                    Some((file, line)) => code::open(&file)
                        .map(|()| format!("{name} is in line {line}"))
                        .map_err(|e| format!("Can't open the code: {e}")),
                    None => Err(format!("Found no {name} in the game's code")),
                };
                match done {
                    Ok(text) => editor.toast(Weight::Info, text),
                    Err(text) => editor.toast(Weight::Error, text),
                }
            }
            Ask::Say(text) => editor.toast(Weight::Info, text),
        }
    }
}

// Reading ------------------------------------------------------------------

impl Shown {
    /// Reads what the selected entities have, if it isn't what was read.
    fn read(&mut self, editor: &Editor, level: &mut Level, id: Id) {
        let stage = level.stage_now();
        let now = Made {
            level: level.name.clone(),
            revision: level.doc.revision(),
            ids: level.selection.ids().to_vec(),
            world_place: editor.workspace.fields.world_place,
            catalog: editor.catalog.version(),
            loading: stage.is_some_and(|s| s.progress().is_some()),
            problems: stage.map_or(0, |s| s.problems().count()),
            order: editor.workspace.fields.order.len(),
        };
        let same = self.made.as_ref() == Some(&now);
        if same && self.settled {
            return;
        }
        // Thousands that are being dragged are read now and then, so that
        // the drag stays smooth.
        let still_the_same = self.made.as_ref().is_some_and(|made| made.ids == now.ids);
        if let Some((at, took)) = self.took.filter(|_| still_the_same) {
            let rest = (took * 10).saturating_sub(at.elapsed());
            if took > Duration::from_millis(2) && !rest.is_zero() {
                editor.ctx.request_repaint_after(rest);
                return;
            }
        }
        let begun = Instant::now();
        self.settled = same;
        let ids = now.ids.clone();
        let world = now.world_place;
        self.made = Some(now);
        self.of = Some(id);
        (self.size, self.model) = entities::size_of(level, id);
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for &other in &ids {
            let Some(entity) = level.doc.entity(other) else {
                continue;
            };
            for name in entity
                .components
                .keys()
                .filter(|name| !INTERNAL.contains(&name.as_str()))
            {
                match counts.get_mut(name) {
                    Some(count) => *count += 1,
                    None => {
                        counts.insert(name.clone(), 1);
                    }
                }
            }
        }
        let entities = ids.iter().filter_map(|&id| level.doc.entity(id));
        self.off = entities
            .flat_map(|e| entities::components_off(e).map(|(name, _)| name.clone()))
            .collect();
        let all = |count: usize| count == ids.len();
        self.some = counts
            .iter()
            .filter(|(_, count)| !all(**count))
            .map(|(name, count)| (name.clone(), *count))
            .collect();
        let order = &editor.workspace.fields.order;
        let mut names: Vec<String> = counts
            .into_iter()
            .filter(|(_, n)| all(*n))
            .map(|(name, _)| name)
            .collect();
        names.sort_by_key(|name| {
            let placed = order.iter().position(|o| o == name).unwrap_or(usize::MAX);
            (placed, rank(&editor.catalog, name), name.clone())
        });
        self.sections = names
            .into_iter()
            .map(|name| Section::read(&editor.catalog, level, &ids, id, name, world))
            .collect();
        self.took = Some((Instant::now(), begun.elapsed()));
    }
}

impl Section {
    fn read(catalog: &Catalog, level: &mut Level, ids: &[Id], id: Id, name: String, world: bool) -> Self {
        let value = whole(catalog, level, id, &name, world);
        let known = catalog.get(&name);
        let schema = known.and_then(|c| c.schema.clone()).unwrap_or_else(|| guess(&value));
        let mut mixed = BTreeSet::new();
        if ids.len() > 1 {
            let of = |id: Id| place(&level.doc, id, &name, world).or_else(|| level.doc.component(id, &name).cloned());
            let mine = catalog.filled(&name, &of(id).unwrap_or(Value::Null));
            for &other in ids {
                let raw = level.doc.component(other, &name);
                if other == id || (raw == level.doc.component(id, &name) && !name.starts_with("Transform")) {
                    continue;
                }
                let theirs = catalog.filled(&name, &of(other).unwrap_or(Value::Null));
                find_mixed(&mut String::new(), &mine, &theirs, &mut mixed);
            }
        }
        Self {
            before: value.clone(),
            value,
            schema,
            // Without a change of its own a link has what its prefab says.
            base: known.and_then(|c| c.default.clone()).map(|base| {
                let given = level.doc.given(id).and_then(|given| given.get(&name));
                given.map_or_else(|| base.clone(), |given| over(base.clone(), given))
            }),
            mixed,
            problem: level.stage_now().and_then(|s| s.problem(id, &name)).map(str::to_string),
            known: known.is_some(),
            from_game: known.is_some_and(|c| c.from_game),
            name,
        }
    }
}

/// Notes the paths at which two values differ.
fn find_mixed(path: &mut String, a: &Value, b: &Value, out: &mut BTreeSet<String>) {
    if a == b || out.contains(path.as_str()) {
        return;
    }
    let long = path.len();
    let mut go = |path: &mut String, key: &str, a: &Value, b: &Value| {
        if !path.is_empty() {
            path.push('.');
        }
        path.push_str(key);
        find_mixed(path, a, b, out);
        path.truncate(long);
    };
    match (a, b) {
        (Value::Object(a), Value::Object(b)) if a.keys().eq(b.keys()) => {
            for (key, value) in a {
                go(path, key, value, &b[key]);
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() && a.len() <= 4 => {
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                go(path, &i.to_string(), a, b);
            }
        }
        _ => {
            out.insert(path.clone());
        }
    }
}

/// Where a component comes in the list: where the entity is, what it
/// shows, the game's own, the rest.
fn rank(catalog: &Catalog, name: &str) -> usize {
    match name {
        "Transform2D" | "Transform3D" => 0,
        "Sprite" | "Model" => 1,
        _ if catalog.get(name).is_some_and(|c| c.from_game) => 2,
        _ => 3,
    }
}

/// The place of something attached, in the world or from its parent, and of
/// a link to a prefab; `None` for other components, and where the component
/// itself says it.
fn place(doc: &Document, id: Id, name: &str, world: bool) -> Option<Value> {
    let link = || transform::of_link(doc, id, name);
    match name {
        "Transform2D" if world => transform::world_2d(doc, id).map(|at| transform::write_2d(&at)),
        "Transform3D" if world => transform::world_3d(doc, id).map(|at| transform::write_3d(&at)),
        "Transform2D" => transform::local_2d(doc, id)
            .map(|at| transform::write_2d(&at))
            .or_else(link),
        "Transform3D" => transform::local_3d(doc, id)
            .map(|at| transform::write_3d(&at))
            .or_else(link),
        _ => None,
    }
}

/// The whole value of a component: what the file says over what the
/// engine makes of the rest.
fn whole(catalog: &Catalog, level: &mut Level, id: Id, name: &str, world: bool) -> Value {
    if let Some(place) = place(&level.doc, id, name, world) {
        return place;
    }
    let saved = level.doc.component(id, name).cloned().unwrap_or(Value::Null);
    if saved.is_null() && catalog.get(name).is_some_and(|c| c.default.is_none()) {
        return saved;
    }
    let (_, _, stage) = level.parts();
    match stage.and_then(|stage| stage.value(id, name)) {
        Some(whole) => over(whole, &saved),
        None => catalog.filled(name, &saved),
    }
}

fn over(mut base: Value, top: &Value) -> Value {
    match (&mut base, top) {
        // Another shape than the engine still has: nothing of the old one
        // is left.
        (Value::Object(old), Value::Object(top)) if top.len() == 1 && old.len() == 1 && old.keys().ne(top.keys()) => {
            return Value::Object(top.clone());
        }
        (Value::Object(base), Value::Object(top)) => {
            for (key, value) in top {
                let merged = match base.remove(key) {
                    Some(below) => over(below, value),
                    None => value.clone(),
                };
                base.insert(key.clone(), merged);
            }
        }
        (_, Value::Null) => {}
        (base, top) => *base = top.clone(),
    }
    base
}

// Fields -------------------------------------------------------------------

/// Shows the fields of a component; whether one changed.
fn fields_of(ui: &mut Ui, section: &mut Section, env: &mut Env) -> bool {
    let t = theme(ui);
    let schema = &section.schema;
    let value = &mut section.value;
    let mut field = Field::new(&section.name, schema, section.base.as_ref(), env);
    let fields = schema["properties"].as_object();
    let nothing = schema["type"] == "null"
        || fields.is_some_and(Map::is_empty)
        || (value.is_null() && fields.is_none() && schema["type"].is_null() && schema["anyOf"].is_null());
    if nothing {
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            let text = "Nothing to set: having it is enough.";
            ui.label(RichText::new(text).size(size::SMALL).color(t.text_faint));
        });
        return false;
    }
    if (fields.is_some() && !crate::schema::is_color(schema)) || value.is_object() && schema["anyOf"].is_null() {
        return fields::rows(ui, &mut field, value);
    }
    // A component that is a single value: a number, a choice.
    field.label = Some("Value".into());
    fields::show(ui, &mut field, value)
}

/// The schema and the value at `path`, if both are there.
fn resolve<'v>(schema: &'v Value, value: &'v Value, path: &str) -> Option<(&'v Value, &'v Value)> {
    let (mut schema, mut value) = (schema, value);
    for part in path.split('.') {
        if let Some(options) = schema["anyOf"].as_array() {
            schema = options.iter().find(|o| crate::schema::accepts(o, value))?;
        }
        schema = schema["properties"].get(part)?;
        value = value.get(part)?;
    }
    Some((schema, value))
}

fn at_path<'v>(value: &'v Value, path: &str) -> Option<&'v Value> {
    path.split('.').try_fold(value, |value, part| value.get(part))
}

fn at_path_mut<'v>(value: &'v mut Value, path: &str) -> Option<&'v mut Value> {
    path.split('.').try_fold(value, |value, part| value.get_mut(part))
}

// Writing ------------------------------------------------------------------

/// Puts what the widgets made of a section into the document.
fn write_back(level: &mut Level, section: &mut Section, changed: bool, cancel: bool, world: bool) {
    if cancel {
        level.doc.cancel();
        section.value = section.before.clone();
    } else if changed {
        let ids = level.selection.ids().to_vec();
        change(level, &ids, &section.name, &section.before, &section.value, world);
        section.before = section.value.clone();
    }
}

/// Makes the change from `before` to `after` in every entity of `ids`,
/// leaving alone what it didn't touch.
fn change(level: &mut Level, ids: &[Id], name: &str, before: &Value, after: &Value, world: bool) {
    let mut key = DefaultHasher::new();
    let what = differing(before, after);
    (ids, name, what.first().map(|(path, ..)| path)).hash(&mut key);
    let label = match what.first() {
        Some((path, ..)) if !path.is_empty() => format!("Set {}", words(&path[0]).to_lowercase()),
        _ => format!("Change {}", title(name)),
    };
    level.doc.edit_merged(label, key.finish(), |tx| {
        for &id in ids {
            let now = place(tx.doc(), id, name, world).or_else(|| tx.doc().component(id, name).cloned());
            let mut value = now.unwrap_or(Value::Null);
            for (path, from, to) in &what {
                put(&mut value, path, from, to);
            }
            write(tx, id, name, value, world);
        }
    });
}

/// Sets component `name`; a transform through the entity's attachment.
fn write(tx: &mut Tx, id: Id, name: &str, value: Value, world: bool) {
    let attached = tx.doc().entity(id).is_some_and(|e| e.parent().is_some());
    match name {
        // Kept as it is otherwise: also what the editor doesn't know.
        "Transform2D" | "Transform3D" if !attached => transform::set(tx, id, name, value),
        _ if !attached => tx.set(id, name, value),
        "Transform2D" if world => transform::place_2d(tx, id, &transform::read_2d(&value)),
        "Transform3D" if world => transform::place_3d(tx, id, &transform::read_3d(&value)),
        "Transform2D" => transform::place_local_2d(tx, id, &transform::read_2d(&value)),
        "Transform3D" => transform::place_local_3d(tx, id, &transform::read_3d(&value)),
        _ => tx.set(id, name, value),
    }
}

/// One change: where, what was there, and what is there now.
type Part = (Vec<String>, Value, Value);

/// The smallest parts in which two values differ.
fn differing(before: &Value, after: &Value) -> Vec<Part> {
    fn go(path: &mut Vec<String>, before: &Value, after: &Value, out: &mut Vec<Part>) {
        match (before, after) {
            (a, b) if a == b => {}
            (Value::Object(a), Value::Object(b)) if a.keys().all(|k| b.contains_key(k)) => {
                for (key, value) in b {
                    path.push(key.clone());
                    go(path, a.get(key).unwrap_or(&Value::Null), value, out);
                    path.pop();
                }
            }
            (a, b) => out.push((path.clone(), a.clone(), b.clone())),
        }
    }
    let mut out = Vec::new();
    go(&mut Vec::new(), before, after, &mut out);
    out
}

/// Puts `to` at `path` in `value`. Of a short list of numbers only those
/// that changed are set: moving several entities to one X keeps their Ys.
fn put(value: &mut Value, path: &[String], from: &Value, to: &Value) {
    if let Some((key, rest)) = path.split_first() {
        if !value.is_object() {
            *value = Value::Object(Map::new());
        }
        return put(&mut value[key.as_str()], rest, from, to);
    }
    match (value, from, to) {
        (Value::Array(value), Value::Array(from), Value::Array(to))
            if value.len() == to.len() && from.len() == to.len() && to.len() <= 3 =>
        {
            for (i, slot) in value.iter_mut().enumerate().filter(|(i, _)| from[*i] != to[*i]) {
                *slot = to[i].clone();
            }
        }
        (value, _, to) => *value = to.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_change_touches_only_what_it_is_about() {
        let before = json!({ "position": [1.0, 2.0], "color": { "r": 1.0, "g": 0.5 }, "z": 0.0 });
        let mut after = before.clone();
        after["position"][0] = json!(9.0);
        after["color"]["g"] = json!(0.1);
        let what = differing(&before, &after);
        let mut other = json!({ "position": [5.0, 6.0], "mine": true });
        for (path, from, to) in &what {
            put(&mut other, path, from, to);
        }
        assert_eq!(
            other,
            json!({ "position": [9.0, 6.0], "color": { "g": 0.1 }, "mine": true })
        );
    }

    #[test]
    fn another_shape_leaves_nothing_of_the_last_one() {
        let engine = json!({ "shape": { "Circle": { "radius": 1.0 } }, "sensor": false });
        let saved = json!({ "shape": { "Rect": { "size": [1.0, 2.0] } } });
        let whole = json!({ "shape": { "Rect": { "size": [1.0, 2.0] } }, "sensor": false });
        assert_eq!(over(engine, &saved), whole);
    }

    #[test]
    fn where_entities_differ_is_found_down_to_the_number() {
        let mut out = BTreeSet::new();
        let a = json!({ "at": [1, 2], "color": { "r": 1, "g": 1 }, "same": 3 });
        let b = json!({ "at": [1, 5], "color": { "r": 1, "g": 0 }, "same": 3 });
        find_mixed(&mut String::new(), &a, &b, &mut out);
        assert_eq!(out.into_iter().collect::<Vec<_>>(), ["at.1", "color.g"]);
    }
}
