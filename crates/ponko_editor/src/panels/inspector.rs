//! The Inspector panel: the components of the selected entities and their
//! fields. The widgets are in `fields/`; this file lists the components,
//! keeps what was read of them, and writes what changed into the document.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, CornerRadius, CursorIcon, Frame, Layout, Margin, Popup, Rect, Response, RichText, ScrollArea,
    Sense, Stroke, TextEdit, Ui, Vec2, pos2,
};
use serde_json::{Map, Value};

use super::level_look::LightAndSky;
use super::sections::{body, note};
use super::size_row::{self, SizeRow};
use super::{Panel, PanelDef, Place, live};
use crate::about::{icon, title};
use crate::changes::{Answer, Changes};
use crate::components::{self, Edit};
use crate::document::{Document, Id, words};
use crate::editor::{Editor, Request};
use crate::editors::said;
use crate::fields::{self, Ask, Env, Field, Kept};
use crate::fit::As;
use crate::level::Level;
use crate::log::Level as Weight;
use crate::many::{self, Began, How, Mixed};
use crate::menus::styles;
use crate::overrides::{Difference, Files, What};
use crate::palette::Palette;
use crate::schema::{Catalog, guess};
use crate::theme::{self, size, space, theme};
use crate::{entities, fit, icons, overrides, similar, texts, widgets};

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
    /// What it stays on, whatever is selected.
    lock: Option<Lock>,
    /// What was selected in the level when it was last drawn.
    selected: Vec<Id>,
    /// Whether it was drawn before.
    begun: bool,
    writer: Writer,
    /// The fields picked to be copied together: component and path.
    picked: Vec<(String, String)>,
    changes: Changes,
    sizes: SizeRow,
    light: LightAndSky,
}

struct Lock {
    level: String,
    ids: Vec<Id>,
}

/// What a change needs to know about those before it.
#[derive(Default)]
struct Writer {
    began: Began,
    /// Who couldn't have the last change: the component, the path, and why.
    refused: Option<(String, String, String)>,
    watch: Option<Watch>,
}

/// A change to many the engine hasn't seen yet: it may still refuse it for
/// one of them.
struct Watch {
    name: String,
    key: u64,
    ids: HashSet<Id>,
    /// Those that had a problem before.
    known: HashSet<Id>,
    frames: usize,
}

/// What an inspector shows, for another one to compare with.
#[derive(Clone)]
struct Compared {
    ids: Vec<Id>,
    values: Arc<HashMap<String, Value>>,
    locked: bool,
    frame: u64,
}

/// Whether another inspector is open.
fn beside_another(ui: &Ui) -> bool {
    let frame = ui.ctx().cumulative_frame_nr();
    let all = ui.data(|d| d.get_temp::<HashMap<egui::Id, Compared>>(compared()));
    all.is_some_and(|all| all.values().any(|other| other.frame + 2 >= frame))
}

/// What is around a section while it is drawn.
struct Around<'a> {
    editor: &'a mut Editor,
    level: &'a mut Level,
    ids: &'a [Id],
    /// The same component in another inspector.
    other: Option<&'a Value>,
    kept: &'a mut Kept,
    asks: &'a mut Vec<Ask>,
    todo: &'a mut Option<Do>,
}

fn compared() -> egui::Id {
    egui::Id::unique("what the inspectors show")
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
    mixed: Mixed,
    problem: Option<String>,
    known: bool,
    from_game: bool,
}

/// What was read of the selected entities: read again only after a change.
struct Partly {
    name: String,
    /// How many of the selected do.
    have: usize,
    from_game: bool,
}

#[derive(Default)]
struct Shown {
    made: Option<Made>,
    /// The engine draws a change a frame after it was made, and may refuse
    /// it then.
    settled: bool,
    /// When it was read last, and how long that took.
    took: Option<(Instant, Duration)>,
    sections: Vec<Section>,
    /// Components only some of the selected have.
    some: Vec<Partly>,
    /// Components switched off in at least one of them.
    off: BTreeSet<String>,
    /// Components of their prefab that at least one of them leaves out.
    removed: BTreeSet<String>,
    /// Those the one that is shown has from its prefab.
    given: BTreeSet<String>,
    /// What an instance has other than its prefab, and what hangs off it.
    differences: Vec<Difference>,
    /// The prefabs a change to it can go to, by name.
    gives: Vec<String>,
    gives_of: Option<String>,
    /// "8 Lamp, 4 Torch".
    who: String,
    /// Whether some of them are switched off, or hidden, and others not.
    mixed_switches: [bool; 2],
    /// The values of all components, for another inspector.
    values: Arc<HashMap<String, Value>>,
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
    /// The language of the signs, which are as wide as their words.
    speaks: Option<(u64, String)>,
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
    /// Have a component of the prefab again.
    BringBack(String),
    /// Something about what differs from the prefab.
    Answer(Answer),
    /// Give all that is other in a component to the prefab.
    Give(String),
    /// Have a collider be as large as what is shown.
    Fit(String, As),
    /// The first goes to where the second is.
    Move(String, String),
    /// One place up, or down.
    Shift(String, bool),
    /// Show where it is written.
    Code(String),
}

/// A component copied: `{ "format": "ponko-component", .. }`.
fn copied(editor: &Editor) -> Option<(String, Value)> {
    entities::component_text(editor.copied.as_deref()?)
}

/// Whether what was copied can go into component `name`.
fn clip_for(editor: &Editor, name: &str) -> bool {
    copied(editor).is_some_and(|(of, _)| of == name)
}

/// The fields that were copied together, if the last copy was one of them.
fn copied_fields(editor: &Editor) -> Option<components::Fields> {
    components::read_fields(editor.copied.as_deref()?)
}

/// The section being dragged to another place.
struct DraggedSection(String);

impl Panel for Inspector {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        if live::inspect(ui, editor)
            || crate::menus::inspect(ui, editor)
            || styles::inspect(ui, editor)
            || crate::timelines::inspect(ui, editor)
        {
            return;
        }
        // While another level is in front, that one is shown.
        let front = editor.level().map(|l| l.name.clone());
        let selected = editor.level().map_or(Vec::new(), |l| l.selection.ids().to_vec());
        if selected != self.selected {
            // Something else was selected without the pointer.
            self.selected = selected;
            editor.chosen_files.clear();
        }
        if !editor.chosen_files.is_empty() && self.lock.is_none() {
            let files = std::mem::take(&mut editor.chosen_files);
            said::panel(ui, editor, &files);
            if editor.chosen_files.is_empty() {
                editor.chosen_files = files;
            }
            return;
        }
        let Some(name) = front else {
            widgets::empty(ui, icons::SLIDERS_HORIZONTAL, "No level open", "", |_| {});
            return;
        };
        let Some(mut level) = editor.take_level(&name) else {
            return;
        };
        if !std::mem::replace(&mut self.begun, true) && beside_another(ui) {
            // One more is opened to compare with what is shown now.
            let ids = level.selection.ids().to_vec();
            self.lock = (!ids.is_empty()).then(|| Lock {
                level: name.clone(),
                ids,
            });
        }
        self.check_lock(editor, &level);
        let lock = self.lock.as_ref().filter(|lock| lock.level == name);
        let ids = lock.map_or(level.selection.ids(), |lock| &lock.ids).to_vec();
        self.watch(editor, &mut level);
        match ids.last() {
            Some(&id) => {
                // Each entity's fields are its own: what is being typed in
                // one must not turn up in the next.
                ui.push_id(id, |ui| self.entities(ui, editor, &mut level, &ids, id));
            }
            None => self.level(ui, editor, &mut level),
        }
        editor.put_level(level);
        // The view, which comes next, may name a file made here.
        editor.write_files();
    }
}

impl Inspector {
    /// Lets go of what isn't there any more.
    fn check_lock(&mut self, editor: &mut Editor, level: &Level) {
        let Some(lock) = self.lock.as_mut().filter(|lock| lock.level == level.name) else {
            return;
        };
        lock.ids.retain(|&id| level.doc.entity(id).is_some());
        if lock.ids.is_empty() {
            self.lock = None;
            editor.toast(
                Weight::Info,
                "What the inspector was locked on is gone. It shows the selection again.",
            );
        }
    }

    /// Takes a change to many back if the engine refuses it for one.
    fn watch(&mut self, editor: &mut Editor, level: &mut Level) {
        let Some(watch) = &mut self.writer.watch else { return };
        watch.frames += 1;
        let done = watch.frames > 3;
        let new = |(id, name, _): &(Id, &str, &str)| {
            name == &watch.name && watch.ids.contains(id) && !watch.known.contains(id)
        };
        let refused = level.stage_now().and_then(|stage| stage.problems().find(new));
        let refused = refused.map(|(id, _, why)| (id, why.to_string()));
        if let Some((id, why)) = refused {
            level.doc.take_back(watch.key);
            let label = level.doc.label(id);
            editor.toast(
                Weight::Error,
                format!("Nothing was changed: {label} can't have that. {why}"),
            );
            self.writer.watch = None;
        } else if done {
            self.writer.watch = None;
        }
    }

    fn entities(&mut self, ui: &mut Ui, editor: &mut Editor, level: &mut Level, ids: &[Id], id: Id) {
        if self.shown.read(editor, level, ids, id) {
            self.sizes.read(level, ids, id);
        }
        let mut todo = None;
        self.head(ui, editor, level, ids, id, &mut todo);
        let other = self.compare(ui, ids);
        let stage = level.parts().2;
        self.shown.heard = stage.and_then(|s| s.heard().map(str::to_string));
        let mut kept = std::mem::take(&mut editor.workspace.fields);
        let mut asks = Vec::new();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.pinned(ui, editor, level, ids, &mut kept, &mut asks);
            let mut sections = std::mem::take(&mut self.shown.sections);
            let words = search_words(&self.search);
            let mut found = false;
            for section in &mut sections {
                let name = section.name.clone();
                let mut around = Around {
                    editor: &mut *editor,
                    level: &mut *level,
                    ids,
                    other: other.as_ref().and_then(|values| values.get(&name)),
                    kept: &mut kept,
                    asks: &mut asks,
                    todo: &mut todo,
                };
                let shown = ui.push_id(name, |ui| self.section(ui, &mut around, section, &words));
                found |= shown.inner;
            }
            self.shown.sections = sections;
            if !words.is_empty() && !found {
                ui.add_space(space::XL);
                nothing_found(ui, &self.search);
                return;
            }
            if words.is_empty() {
                self.left_out(ui, &mut todo);
                self.some_have(ui, level, ids);
                ui.add_space(space::L);
                add_buttons(ui, editor, level, ids, &mut todo);
                ui.add_space(space::XL);
            }
        });
        editor.workspace.fields = kept;
        if let Some(todo) = todo {
            self.do_it(editor, level, ids, todo);
        }
        if asks.contains(&Ask::Copy) {
            self.copy_picked(editor);
        }
        for ask in &asks {
            if let Ask::Give(component, path, to) = ask {
                let all = self.shown.differences.iter().filter(|d| d.is_in(component, path));
                let all: Vec<Difference> = all.cloned().collect();
                self.give(editor, level, ids, &all, *to);
            }
        }
        if let Some(name) = answer(editor, level, asks)
            && let Some(lock) = &mut self.lock
        {
            // A locked one goes along to what it named itself.
            lock.ids = vec![name];
        }
    }

    /// Tells other inspectors what is shown here; what another one shows, if
    /// that is something else.
    fn compare(&self, ui: &Ui, ids: &[Id]) -> Option<Arc<HashMap<String, Value>>> {
        let frame = ui.ctx().cumulative_frame_nr();
        let me = ui.unique_id();
        let here = Compared {
            ids: ids.to_vec(),
            values: self.shown.values.clone(),
            locked: self.lock.is_some(),
            frame,
        };
        ui.data_mut(|data| {
            let all = data.get_temp_mut_or_default::<HashMap<egui::Id, Compared>>(compared());
            all.retain(|_, other| other.frame + 2 >= frame);
            all.insert(me, here);
            let others = all.iter().filter(|(of, other)| **of != me && other.ids != ids);
            let other = others.max_by_key(|(_, other)| other.locked)?;
            Some(other.1.values.clone())
        })
    }

    /// Copies the picked fields, as they are here.
    fn copy_picked(&mut self, editor: &mut Editor) {
        let value = |component: &str, path: &str| {
            let section = self.shown.sections.iter().find(|s| s.name == component)?;
            many::get(&section.value, path).cloned()
        };
        let picked = self.picked.iter();
        let fields: Vec<_> = picked
            .filter_map(|(component, path)| Some((component.clone(), path.clone(), value(component, path)?)))
            .collect();
        let count = fields.len();
        let text = components::fields_text(&fields);
        editor.ctx.copy_text(text.clone());
        editor.copied = Some(text);
        self.picked.clear();
        let what = if count == 1 { "field" } else { "fields" };
        editor.toast(
            Weight::Info,
            format!("Copied {count} {what}. Paste them on other entities."),
        );
    }

    /// The name of the entity and its switches, or how many are selected.
    fn head(&mut self, ui: &mut Ui, editor: &mut Editor, level: &mut Level, ids: &[Id], id: Id, todo: &mut Option<Do>) {
        let t = theme(ui);
        let Some(entity) = level.doc.entity(id).cloned() else {
            return;
        };
        Frame::new().inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                self.switches(ui, level, id, ids);
                let (icon, look) = entities::icon(&entity);
                ui.label(RichText::new(icon).size(18.0).color(look.color(&t)));
                let padlock = 26.0;
                if ids.len() > 1 {
                    let room = Vec2::new((ui.available_width() - padlock - space::S).max(0.0), space::ROW);
                    let layout = Layout::left_to_right(Align::Center);
                    ui.allocate_ui_with_layout(room, layout, |ui| {
                        ui.set_min_width(room.x);
                        let count = format!("{} selected", ids.len());
                        ui.label(RichText::new(count).font(theme::medium(14.0)));
                        let who = RichText::new(&self.shown.who).size(size::BODY).color(t.text_dim);
                        ui.add(egui::Label::new(who).truncate())
                            .on_hover_text("What is changed here changes in all of them");
                    });
                } else {
                    let room = (ui.available_width() - padlock - space::S).max(0.0);
                    self.name(ui, level, id, room);
                }
                self.padlock(ui, level, ids);
            });
            if ids.len() == 1 {
                self.prefab(ui, editor, level, id, todo);
                super::unseen::line(ui, editor, level, id);
            }
            let width = ui.available_width();
            widgets::search(ui, &mut self.search, "Search fields", width);
        });
        line_under(ui);
    }

    /// Keeps the panel on what it shows.
    fn padlock(&mut self, ui: &mut Ui, level: &Level, ids: &[Id]) {
        let locked = self.lock.as_ref().is_some_and(|lock| lock.level == level.name);
        let (icon, hint) = if locked {
            (icons::LOCK, "Locked on this. Click to show the selection again.")
        } else {
            (icons::LOCK_OPEN, "Stay on this, whatever is selected")
        };
        if widgets::icon_button(ui, icon, locked, hint).clicked() {
            self.lock = (!locked).then(|| Lock {
                level: level.name.clone(),
                ids: ids.to_vec(),
            });
        }
    }

    /// The prefab it is from, what can be done with that, and what is other
    /// here.
    fn prefab(&mut self, ui: &mut Ui, editor: &mut Editor, level: &Level, id: Id, todo: &mut Option<Do>) {
        let t = theme(ui);
        let Some(file) = level.doc.entity(id).and_then(|e| e.prefab()) else {
            return;
        };
        let missing = level
            .stage_now()
            .is_some_and(|stage| stage.missing_of(id) == Some(file));
        // Commands are about the selection.
        let here = level.selection.ids() == [id];
        let room = Vec2::new(ui.available_width(), space::ROW);
        ui.allocate_ui_with_layout(room, Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            if here {
                let dots = widgets::icon_button(ui, icons::DOTS_THREE, false, "What to do with the prefab");
                Popup::menu(&dots).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    widgets::command_item(ui, editor, "prefab.open");
                    if widgets::menu_item(ui, icons::FOLDER_OPEN, "Show in Files", None, !missing).clicked() {
                        editor.show_in_files = Some(file.to_string());
                        editor.request(Request::Panel("files"));
                        ui.close();
                    }
                    ui.separator();
                    for id in ["prefab.swap", "prefab.variant"] {
                        widgets::command_item(ui, editor, id);
                    }
                    ui.separator();
                    for id in ["prefab.unpack", "prefab.unpack_all"] {
                        widgets::command_item(ui, editor, id);
                    }
                });
            }
            if missing {
                let find = widgets::small_button(ui, "Find…");
                let hint = "Say which file it is now. What is changed here stays.";
                if find.on_hover_text(hint).clicked() {
                    editor.palette = Some(Palette::prefabs().to(vec![id]));
                }
            } else {
                let hint = format!("Edit the prefab here   {}", crate::keys::text(ui.ctx(), "prefab.edit"));
                if here && widgets::icon_button(ui, icons::PENCIL_SIMPLE, false, hint.trim_end()).clicked() {
                    editor.request(Request::Command("prefab.edit"));
                }
                let all = &self.shown.differences;
                if !all.is_empty() {
                    let mut answer = None;
                    self.changes.ui(ui, editor, level, id, all, &mut answer);
                    if let Some(answer) = answer {
                        *todo = Some(Do::Answer(answer));
                    }
                }
            }
            ui.add_space(space::XS);
            let rest = ui.available_size();
            ui.allocate_ui_with_layout(rest, Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(rest.x);
                ui.spacing_mut().item_spacing.x = space::S;
                let (icon, color, text, hint) = if missing {
                    let hint = "The file is missing. What is changed here is kept.";
                    (icons::WARNING, t.warn, format!("{file} is missing"), hint)
                } else {
                    let hint = "It is made from this prefab, and keeps here only what differs from it";
                    (icons::PACKAGE, t.kind_group, file.to_string(), hint)
                };
                ui.label(widgets::icon(icon).color(color));
                let text = RichText::new(text).size(size::SMALL).color(t.text_dim);
                ui.add(egui::Label::new(text).truncate())
                    .on_hover_text(format!("{file}\n{hint}"));
            });
        });
    }

    fn switches(&self, ui: &mut Ui, level: &mut Level, id: Id, ids: &[Id]) {
        let off = entities::off(&level.doc, id, "Disabled");
        let mut on = !off.itself;
        let [some_off, some_hidden] = self.shown.mixed_switches;
        let response = ui.scope(|ui| fields::tick(ui, &mut on, some_off));
        let hint = match (off.itself, off.above) {
            _ if some_off => "Some are switched off. Switch all on.",
            (true, _) => "Switched off, with everything under it: the game leaves it out until it is switched on",
            (false, true) => "What it hangs off is switched off, and it with it",
            _ => "Part of the game. Without the tick it is there, but switched off.",
        };
        response.response.on_hover_text(hint);
        if response.inner {
            entities::set_off(level, ids, "Disabled", !on);
        }
        let hidden = entities::off(&level.doc, id, "Hidden");
        if some_hidden {
            if widgets::icon_button(ui, icons::MINUS, true, "Some are hidden in the game. Show all.").clicked() {
                entities::set_off(level, ids, "Hidden", false);
            }
            return;
        }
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

    fn name(&mut self, ui: &mut Ui, level: &mut Level, id: Id, width: f32) {
        if self.name.as_ref().is_none_or(|(of, _)| *of != id) {
            self.name = Some((id, level.doc.label(id)));
        }
        let Some((_, name)) = &mut self.name else { return };
        let edit = TextEdit::singleline(name)
            .id(ui.scope_id().with("name"))
            .font(theme::medium(14.0))
            .margin(Margin::symmetric(8, 4))
            .event_filter(fields::KEYS)
            .desired_width(width);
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
    fn pinned(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        level: &mut Level,
        ids: &[Id],
        kept: &mut Kept,
        asks: &mut Vec<Ask>,
    ) {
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
                    let base = section.base.as_ref().and_then(|base| many::get(base, path)).cloned();
                    if many::get(&section.value, path).is_none() {
                        continue;
                    }
                    let Some(slot) = many::slot(&mut section.value, path) else {
                        continue;
                    };
                    let mut env = self.env(&level.doc, editor, kept);
                    env.size = self.size_for(level, &section.name);
                    self.of_section(&mut env, &section.name, &section.mixed, ids);
                    env.line_up(ui);
                    let mut field = Field::new(&section.name, &schema, base.as_ref(), &mut env);
                    field.path = path.to_string();
                    let changed = ui
                        .push_id(("pinned", at), |ui| fields::show(ui, &mut field, slot))
                        .inner;
                    let done = Done::of(&mut env, changed);
                    self.picked = std::mem::take(&mut env.picked);
                    asks.append(&mut env.asks);
                    let world = kept.world_place;
                    write_back(editor, level, ids, section, done, &mut self.writer, world);
                }
            });
        }
        self.shown.sections = sections;
    }

    fn env<'e>(&self, doc: &'e Document, editor: &'e mut Editor, kept: &'e mut Kept) -> Env<'e> {
        let keys = self.shown.of.and_then(|id| crate::timelines::keyed(editor, doc, id));
        let mut env = Env::new(Some(doc), editor.project.as_ref(), &mut editor.thumbnails, kept);
        env.texts = Some(&editor.texts);
        env.size = self.shown.size;
        env.heard.clone_from(&self.shown.heard);
        env.model.clone_from(&self.shown.model);
        env.keys = keys;
        env
    }

    /// What fields of component `name` have to know of all that are selected.
    fn of_section(&self, env: &mut Env, name: &str, mixed: &Mixed, ids: &[Id]) {
        env.many = ids.len();
        env.mixed.clone_from(mixed);
        env.picked.clone_from(&self.picked);
        env.prefab = self.shown.given.contains(name);
        env.gives.clone_from(&self.shown.gives);
        let refused = self.writer.refused.as_ref().filter(|(of, ..)| of == name);
        env.refused = refused.map(|(_, path, why)| (path.clone(), why.clone()));
    }

    /// How large what is shown is, as component `name` counts it.
    fn size_for(&self, level: &Level, name: &str) -> [f32; 3] {
        let size = self.shown.size;
        self.shown
            .of
            .map_or(size, |id| entities::size_for(level, id, name, size))
    }

    /// One component; whether anything of it is shown.
    fn section(&mut self, ui: &mut Ui, around: &mut Around, section: &mut Section, search: &[String]) -> bool {
        let Around {
            editor,
            level,
            ids,
            other,
            kept,
            asks,
            todo,
        } = around;
        let t = theme(ui);
        let title = title(&section.name);
        let low = title.to_lowercase();
        let by_name = !search.is_empty() && search.iter().all(|word| low.contains(word));
        let has_size = self.sizes.is_of(&section.name);
        let size_found = has_size && size_row::is_found(search);
        let inside = search.is_empty() || by_name || fields::inside(&section.schema, &section.value, search, 0);
        if !inside && !size_found {
            return false;
        }
        let key = section.name.clone();
        let mut open = *kept.open.get(&key).unwrap_or(&true);
        let apart = other.map(|other| {
            let mut apart = Mixed::default();
            apart.compare(&section.value, other);
            apart
        });
        let head = self.section_head(ui, editor, section, &title, open || !search.is_empty(), ids.len(), todo);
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
                    let text = RichText::new("Not built yet").size(size::SMALL);
                    ui.label(text.color(t.text_dim));
                    if editor.project.is_some()
                        && widgets::small_button(ui, "Build")
                            .on_hover_text("Builds the game and asks it for its components")
                            .clicked()
                    {
                        editor.request(Request::Command("play.build"));
                    }
                });
                // It may well have fields: nobody knows yet.
                if section.value.as_object().is_none_or(Map::is_empty) {
                    return;
                }
            }
            if section.name.starts_with("Transform") {
                seen_from(ui, level, ids, kept);
            }
            if let Some(why) = section
                .value
                .get("layer")
                .and_then(|layer| editor.catalog.touches_nothing(layer))
            {
                note(ui, icons::WARNING, t.warn, &why);
            }
            if matches!(section.name.as_str(), "Collider" | "Collider3D") && search.is_empty() {
                fit_row(ui, &section.name, todo);
            }
            let world = kept.world_place;
            let mut env = self.env(&level.doc, editor, kept);
            env.size = self.size_for(level, &section.name);
            env.code = section.from_game;
            self.of_section(&mut env, &section.name, &section.mixed, ids);
            if let Some(apart) = apart {
                env.apart = apart;
                env.other = other.cloned();
            }
            if !by_name {
                env.search = search.to_vec();
            }
            env.line_up(ui);
            let changed = fields_of(ui, section, &mut env);
            let done = Done::of(&mut env, changed);
            self.picked = std::mem::take(&mut env.picked);
            asks.append(&mut env.asks);
            write_back(editor, level, ids, section, done, &mut self.writer, world);
            if has_size && (search.is_empty() || by_name || size_found) {
                self.sizes.ui(ui, editor, level, ids, kept);
            }
        });
        true
    }

    #[expect(clippy::too_many_arguments, reason = "all of it is needed to draw one line")]
    fn section_head(
        &self,
        ui: &mut Ui,
        editor: &Editor,
        section: &Section,
        title: &str,
        open: bool,
        many: usize,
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
        let mut after = text.right() + 14.0;
        if section.problem.is_some() || !section.known {
            let at = pos2(after, rect.center().y);
            ui.painter()
                .text(at, middle, icons::WARNING, theme::regular(size::BODY), t.warn);
            after += 18.0;
        }
        let added = What::Added(name.clone());
        let added = self
            .shown
            .differences
            .iter()
            .any(|d| d.part.is_none() && d.what == added);
        if added {
            let around = Rect::from_center_size(pos2(after, rect.center().y), Vec2::splat(16.0));
            let font = theme::regular(size::SMALL);
            ui.painter().text(around.center(), middle, icons::PLUS, font, t.accent);
            ui.interact(around, head.id.with("added"), Sense::hover())
                .on_hover_text("Added here: the prefab doesn't have it");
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
        let given = self.shown.given.contains(name);
        let changed = section
            .base
            .as_ref()
            .is_some_and(|b| !section.mixed.is_empty() || fields::differs(b, &section.value));
        if many > 1 && !(changed && hot) {
            let text = format!("{many} of {many}");
            let font = theme::regular(size::SMALL);
            let at = pos2(menu.left() - 6.0, rect.center().y);
            ui.painter().text(at, Align2::RIGHT_CENTER, text, font, t.text_faint);
        }
        if changed && (hot || dots.has_focus()) {
            let back = menu.translate(Vec2::new(-26.0, 0.0));
            let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(back).id_salt(("reset", name)));
            let hint = if given {
                "As in the prefab"
            } else {
                "Back to the defaults"
            };
            if widgets::icon_button(&mut corner, icons::ARROW_COUNTER_CLOCKWISE, false, hint).clicked() {
                *todo = Some(Do::Reset(name.clone()));
            }
        }
        let clip = clip_for(editor, name);
        let differs = self.shown.differences.iter().any(|d| d.is_in(name, ""));
        let give = self.shown.gives.first().filter(|_| differs);
        let written = section.from_game || !section.known;
        if written && head.double_clicked() {
            *todo = Some(Do::Code(name.clone()));
        }
        let mut items = |ui: &mut Ui| {
            if written && widgets::menu_item(ui, icons::FILE_CODE, "Open the Code", None, true).clicked() {
                *todo = Some(Do::Code(name.clone()));
                ui.close();
            }
            section_menu(ui, name, changed, given, clip, todo);
            if let Some(to) = give {
                ui.separator();
                if widgets::menu_item(ui, icons::ARROW_UP, &format!("Give to {to}"), None, true).clicked() {
                    *todo = Some(Do::Give(name.clone()));
                    ui.close();
                }
            }
        };
        Popup::menu(&dots).show(&mut items);
        Popup::context_menu(&head).width(220.0).show(&mut items);
        head
    }

    /// The components that are switched off or left out of the prefab: a
    /// click brings them back.
    fn left_out(&self, ui: &mut Ui, todo: &mut Option<Do>) {
        let t = theme(ui);
        let off = self.shown.off.iter().map(|name| (name, true));
        let removed = self.shown.removed.iter().filter(|name| !self.shown.off.contains(*name));
        for (name, off) in off.chain(removed.map(|name| (name, false))) {
            let title = title(name);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
            ui.painter()
                .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, t.raised));
            let font = theme::regular(size::ICON);
            let at = |x: f32| pos2(rect.left() + x, rect.center().y);
            ui.painter().text(
                at(33.0),
                Align2::CENTER_CENTER,
                if off { icons::POWER } else { icons::PACKAGE },
                font,
                t.text_faint,
            );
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
            if !off {
                let back = widgets::small_button(&mut ui, "Bring back");
                if back
                    .on_hover_text("The prefab has it, but it is left out here")
                    .clicked()
                {
                    *todo = Some(Do::BringBack(name.clone()));
                }
                continue;
            }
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

    /// The components only some of the selected have: a click selects those.
    fn some_have(&mut self, ui: &mut Ui, level: &mut Level, ids: &[Id]) {
        if self.shown.some.is_empty() {
            return;
        }
        let t = theme(ui);
        ui.add_space(space::M);
        heading(ui, icons::DOTS_THREE, "Only some of them have");
        let mut chosen = None;
        for Partly { name, have, from_game } in &self.shown.some {
            let size = Vec2::new(ui.available_width(), 26.0);
            let (rect, response) = ui.allocate_exact_size(size, Sense::click());
            let label = title(name);
            let info = egui::WidgetInfo::labeled(egui::Role::Button, true, &label);
            response.widget_info(|| info.clone());
            let hot = response.hovered() || response.has_focus();
            if hot {
                ui.painter().rect_filled(rect, CornerRadius::ZERO, t.hover);
            }
            let at = |x: f32| pos2(x, rect.center().y);
            let color = if hot { t.text } else { t.text_dim };
            let font = theme::regular(size::BODY);
            ui.painter().text(
                at(rect.left() + 17.0),
                Align2::CENTER_CENTER,
                icon(name, *from_game),
                font.clone(),
                color,
            );
            ui.painter()
                .text(at(rect.left() + 34.0), Align2::LEFT_CENTER, label, font, color);
            let count = format!("{have} of {}", ids.len());
            let small = theme::regular(size::SMALL);
            ui.painter().text(
                at(rect.right() - 12.0),
                Align2::RIGHT_CENTER,
                count,
                small,
                t.text_faint,
            );
            if response.on_hover_text("Click to go on with only these").clicked() {
                chosen = Some(name.clone());
            }
        }
        let Some(name) = chosen else { return };
        let those: Vec<Id> = ids
            .iter()
            .copied()
            .filter(|&id| components::has(&level.doc, id, &name))
            .collect();
        match self.lock.as_mut().filter(|lock| lock.level == level.name) {
            Some(lock) => lock.ids = those,
            None => level.selection.set(those),
        }
    }

    /// Gives `all` to one of the prefabs of the one that is shown.
    fn give(&self, editor: &mut Editor, level: &mut Level, ids: &[Id], all: &[Difference], to: usize) {
        let &[id] = ids else { return };
        if let Err(why) = overrides::give(level, &editor.catalog, id, all, to) {
            editor.toast(Weight::Warn, why);
        }
    }

    fn do_it(&mut self, editor: &mut Editor, level: &mut Level, ids: &[Id], todo: Do) {
        match todo {
            Do::Remove(name) => components::remove(level, ids, &name),
            Do::Reset(name) => {
                let world = editor.workspace.fields.world_place;
                components::reset(level, &editor.catalog, ids, &name, world);
            }
            Do::Switch(name, on) => entities::switch_component(level, ids, &name, on),
            Do::Forget(name) => level.doc.edit(format!("Remove {}", title(&name)), |tx| {
                for &id in ids {
                    tx.update(id, |entity| entities::forget_off(entity, &name));
                }
            }),
            Do::BringBack(name) => components::bring_back(level, ids, &name),
            Do::Answer(Answer::TakeBack(all)) => {
                if let Some(&id) = ids.last() {
                    overrides::take_back(level, id, &all);
                }
            }
            Do::Code(name) => editor.open_type(&name),
            Do::Answer(Answer::Give(all, to)) => self.give(editor, level, ids, &all, to),
            Do::Fit(name, how) => {
                let count = fit::fit(level, &editor.catalog, ids, &name, how);
                if count == 0 {
                    let text = match how {
                        As::Capsule => "A capsule stands upright, and this is wider than it is high",
                        _ => "There is no picture or model to fit it to",
                    };
                    editor.toast(Weight::Info, text);
                }
            }
            Do::Give(name) => {
                let all = self.shown.differences.iter().filter(|d| d.is_in(&name, ""));
                let all: Vec<Difference> = all.cloned().collect();
                self.give(editor, level, ids, &all, 0);
            }
            Do::Copy(name) => {
                let Some(&id) = ids.last() else { return };
                if let Some(text) = entities::copy_component(&level.doc, id, &name) {
                    editor.ctx.copy_text(text.clone());
                    editor.copied = Some(text);
                }
            }
            Do::Paste => {
                if let Some(text) = editor.copied.clone() {
                    entities::paste_values(level, &editor.catalog, ids, &text);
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
                    self.do_it(editor, level, ids, Do::Move(below, above));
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
                let icon = crate::effects::icon_of(&level.doc);
                ui.label(RichText::new(icon).size(18.0).color(t.text_dim));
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
        let mut resources = level.doc.resources().clone();
        resources.remove(crate::mood::LOOK);
        if level.doc.is_prefab() && resources.is_empty() {
            let text = "Click an entity in the view or in the hierarchy to change it here.";
            widgets::empty(ui, icons::CURSOR_CLICK, "Nothing selected", text, |_| {});
            return;
        }
        let mut kept = std::mem::take(&mut editor.workspace.fields);
        let mut asks = Vec::new();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if !level.doc.is_prefab() {
                self.light.ui(ui, editor, level, &mut kept, &mut asks);
            }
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

pub(super) fn search_words(search: &str) -> Vec<String> {
    search.split_whitespace().map(str::to_lowercase).collect()
}

fn nothing_found(ui: &mut Ui, search: &str) {
    let t = theme(ui);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(format!("No field has “{}” in it", search.trim())).color(t.text_faint));
    });
}

pub(super) fn line_under(ui: &Ui) {
    let t = theme(ui);
    ui.painter()
        .hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0, t.line));
}

/// The name of a part that can't be folded.
pub(super) fn heading(ui: &mut Ui, icon: &str, text: &str) {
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

/// Has a collider be as large as what its entity shows, in one of the
/// shapes there are.
fn fit_row(ui: &mut Ui, name: &str, todo: &mut Option<Do>) {
    let solid = name.ends_with("3D");
    let mut chosen = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = space::S;
        ui.add_space(14.0);
        let best =
            widgets::small_button(ui, "Fit").on_hover_text("As large as what is shown, in the shape that fits best");
        if best.clicked() {
            chosen = Some(As::Best);
        }
        let ball = if solid { "A ball" } else { "A circle" };
        let outline = if solid {
            "The hull of the model"
        } else {
            "The outline, with up to eight corners"
        };
        for (icon, how, hint) in [
            (icons::SQUARE, As::Box, "A box"),
            (icons::CIRCLE, As::Ball, ball),
            (icons::PILL, As::Capsule, "A capsule"),
            (icons::CYLINDER, As::Cylinder, "A cylinder"),
            (icons::POLYGON, As::Outline, outline),
        ] {
            if how == As::Cylinder && !solid {
                continue;
            }
            if widgets::icon_button(
                ui,
                icon,
                false,
                &format!("Fit {}", hint[..1].to_lowercase() + &hint[1..]),
            )
            .clicked()
            {
                chosen = Some(how);
            }
        }
    });
    if let Some(how) = chosen {
        *todo = Some(Do::Fit(name.to_string(), how));
    }
}

/// Which place the numbers of something attached mean, and the other one.
fn seen_from(ui: &mut Ui, level: &Level, ids: &[Id], kept: &mut Kept) {
    let above = |id: &Id| level.doc.entity(*id).and_then(|e| e.parent());
    let mut parents = ids.iter().take(1000).filter_map(above);
    let Some(parent) = parents.next().filter(|&up| level.doc.entity(up).is_some()) else {
        return;
    };
    let t = theme(ui);
    let label = if parents.all(|other| other == parent) {
        level.doc.label(parent)
    } else {
        "what each hangs off".to_string()
    };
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
        let room = (ui.available_width() - 100.0).max(0.0);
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

fn section_menu(ui: &mut Ui, name: &str, changed: bool, given: bool, clip: bool, todo: &mut Option<Do>) {
    let fixed = name.starts_with("Transform");
    let mut item = |ui: &mut Ui, icon: &str, text: &str, on: bool, what: Do| {
        if widgets::menu_item(ui, icon, text, None, on).clicked() {
            *todo = Some(what);
            ui.close();
        }
    };
    ui.set_max_width(200.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    let own = || name.to_string();
    item(ui, icons::COPY, "Copy Component", true, Do::Copy(own()));
    item(ui, icons::CLIPBOARD, "Paste Values", clip, Do::Paste);
    item(
        ui,
        icons::ARROW_COUNTER_CLOCKWISE,
        if given {
            "Reset to the Prefab"
        } else {
            "Reset to Defaults"
        },
        changed,
        Do::Reset(own()),
    );
    item(ui, icons::CARET_UP, "Move Up", true, Do::Shift(own(), true));
    item(ui, icons::CARET_DOWN, "Move Down", true, Do::Shift(own(), false));
    ui.separator();
    item(ui, icons::POWER, "Switch Off", !fixed, Do::Switch(own(), false));
    item(ui, icons::TRASH, "Remove", !fixed, Do::Remove(own()));
}

fn add_buttons(ui: &mut Ui, editor: &mut Editor, level: &Level, ids: &[Id], todo: &mut Option<Do>) {
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        if widgets::button(ui, icons::PLUS, "Add component").clicked() {
            editor.palette = Some(Palette::components().to(ids.to_vec()));
        }
        let clip = copied(editor).map(|(name, _)| name);
        let lacks = |name: &String| ids.iter().any(|&id| !components::has(&level.doc, id, name));
        if let Some(name) = clip.filter(lacks)
            && widgets::button(ui, icons::CLIPBOARD, &format!("Paste {}", title(&name))).clicked()
        {
            *todo = Some(Do::Paste);
        }
        let fields = copied_fields(editor).unwrap_or_default();
        let mut takes = fields
            .iter()
            .flat_map(|(name, ..)| ids.iter().map(move |&id| (id, name)));
        if takes.any(|(id, name)| components::has(&level.doc, id, name)) {
            let count = fields.len();
            let text = format!("Paste {count} {}", if count == 1 { "field" } else { "fields" });
            if widgets::button(ui, icons::CLIPBOARD, &text).clicked() {
                *todo = Some(Do::Paste);
            }
        }
    });
}

/// Has the text at `path` of `component` stand among the translations; the
/// field takes its key then.
fn translate(editor: &mut Editor, level: &Level, component: String, path: String, text: &str) {
    let id = level.selection.primary();
    let name = id.map(|id| level.doc.label(id)).unwrap_or_default();
    // `shop.door_sign`: the level, and what it is called there.
    let title = crate::rearrange::title(&level.name).split('.').next().unwrap_or("");
    let parts = [texts::part(title), texts::part(&name)];
    let parts: Vec<&str> = parts.iter().map(String::as_str).filter(|p| !p.is_empty()).collect();
    let wish = if parts.is_empty() {
        "text".to_string()
    } else {
        parts.join(".")
    };
    let Some(key) = texts::translate(editor, text, &wish) else {
        return;
    };
    editor.texts.go = Some((key.clone(), 1));
    let said = format!("The text is {key} in the translations now");
    editor.toast_with(Weight::Info, said, Some(("Show", "texts.open")));
    editor.texts.keys.replace(Some((component, path, key)));
}

/// Does what the fields asked for; returns an entity that was gone to.
fn answer(editor: &mut Editor, level: &mut Level, asks: Vec<Ask>) -> Option<Id> {
    let mut gone_to = None;
    for ask in asks {
        match ask {
            Ask::Go(id) => {
                if level.doc.entity(id).is_some() {
                    level.selection.set([id]);
                    gone_to = Some(id);
                }
            }
            Ask::Show(name) => {
                editor.show_in_files = Some(name);
                editor.request(Request::Panel("files"));
            }
            Ask::Hear(name) => {
                let done = level.parts().2.map(|stage| stage.hear(&name));
                if let Some(Err(error)) = done {
                    editor.toast(Weight::Error, format!("Can't play {name}: {error}"));
                }
            }
            Ask::Code(name) => editor.open_type(&name),
            Ask::Draw => {
                if let Some(id) = level.selection.primary()
                    && let Some(tool) = crate::tools::made_with(&level.doc, id)
                {
                    crate::tools::path::go_on(id);
                    editor.tool = tool;
                }
            }
            Ask::Say(text) => editor.toast(Weight::Info, text),
            Ask::Text(key) => {
                editor.texts.go = Some((key, 0));
                editor.request(Request::Panel("texts"));
            }
            Ask::Translate(component, path, text) => translate(editor, level, component, path, &text),
            // The panel does the first two; only the running game's has the last.
            Ask::Key(component, path) => editor.timelines.asked = Some((component, path)),
            Ask::Copy | Ask::Give(..) | Ask::Watch(..) => {}
        }
    }
    gone_to
}

// Reading ------------------------------------------------------------------

impl Shown {
    /// Reads what `ids` have, if it isn't what was read; `id` is the one
    /// whose values are shown. Whether it did.
    fn read(&mut self, editor: &Editor, level: &mut Level, ids: &[Id], id: Id) -> bool {
        let stage = level.stage_now();
        let now = Made {
            level: level.name.clone(),
            revision: level.doc.revision(),
            ids: ids.to_vec(),
            world_place: editor.workspace.fields.world_place,
            catalog: editor.catalog.version(),
            loading: stage.is_some_and(|s| s.progress().is_some()),
            problems: stage.map_or(0, |s| s.problems().count()),
            order: editor.workspace.fields.order.len(),
            speaks: stage.and_then(|s| s.speaks.clone()),
        };
        let same = self.made.as_ref() == Some(&now);
        if same && self.settled {
            return false;
        }
        // Thousands that are being dragged are read now and then, so that
        // the drag stays smooth.
        let still_the_same = self.made.as_ref().is_some_and(|made| made.ids == now.ids);
        if let Some((at, took)) = self.took.filter(|_| still_the_same) {
            let rest = (took * 10).saturating_sub(at.elapsed());
            if took > Duration::from_millis(2) && !rest.is_zero() {
                editor.ctx.request_repaint_after(rest);
                return false;
            }
        }
        let begun = Instant::now();
        self.settled = same;
        let world = now.world_place;
        self.made = Some(now);
        self.of = Some(id);
        (self.size, self.model) = entities::size_of(level, id);
        let doc = &level.doc;
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let mut who: HashMap<String, usize> = HashMap::new();
        let mut switched = [0, 0];
        (self.off, self.removed, self.given) = Default::default();
        for &other in ids {
            let Some(entity) = doc.entity(other) else { continue };
            for name in components::names(doc, other) {
                *counts.entry(name).or_default() += 1;
            }
            for (name, _) in entities::components_off(entity) {
                self.off.insert(name.clone());
            }
            let left_out = entity.removed().filter(|name| components::is_given(doc, other, name));
            self.removed.extend(left_out.map(str::to_string));
            for (count, switch) in switched.iter_mut().zip(["Disabled", "Hidden"]) {
                *count += usize::from(entities::off(doc, other, switch).itself);
            }
            if ids.len() > 1 {
                *who.entry(similar::plain_name(&entity.label()).to_string()).or_default() += 1;
            }
        }
        self.mixed_switches = switched.map(|count| count > 0 && count < ids.len());
        self.who = who_text(who);
        self.given
            .extend(doc.given(id).into_iter().flat_map(Map::keys).cloned());
        self.differences = match ids {
            [_] if doc.entity(id).is_some_and(|e| e.prefab().is_some()) => {
                let mut all = overrides::differences(&editor.catalog, doc, id);
                all.extend(overrides::added(doc, id));
                all
            }
            _ => Vec::new(),
        };
        let file = doc.entity(id).and_then(|e| e.prefab()).filter(|_| ids.len() == 1);
        let file = file.map(str::to_string);
        if self.gives_of != file {
            let all = file.as_ref().and_then(|file| Files::of(level).targets(file, None).ok());
            self.gives = all.into_iter().flatten().map(|target| target.label).collect();
            self.gives_of = file;
        }
        let all = |count: usize| count == ids.len();
        let some = counts.iter().filter(|(_, count)| !all(**count));
        let some = some.map(|(name, count)| Partly {
            name: name.to_string(),
            have: *count,
            from_game: editor.catalog.get(name).is_some_and(|c| c.from_game),
        });
        self.some = some.collect();
        self.some.sort_by(|a, b| a.name.cmp(&b.name));
        let order = &editor.workspace.fields.order;
        let mut names: Vec<String> = counts
            .into_iter()
            .filter(|(_, n)| all(*n))
            .map(|(name, _)| name.to_string())
            .collect();
        names.sort_by_key(|name| {
            let placed = order.iter().position(|o| o == name).unwrap_or(usize::MAX);
            (placed, rank(&editor.catalog, name), name.clone())
        });
        self.sections = names
            .into_iter()
            .map(|name| Section::read(&editor.catalog, level, ids, id, name, world))
            .collect();
        let values = self.sections.iter().map(|s| (s.name.clone(), s.value.clone()));
        self.values = Arc::new(values.collect());
        self.took = Some((Instant::now(), begun.elapsed()));
        true
    }
}

/// "8 Lamp, 4 Torch": what most of them are called comes first.
fn who_text(who: HashMap<String, usize>) -> String {
    let mut who: Vec<(String, usize)> = who.into_iter().collect();
    if let [(name, _)] = who.as_slice() {
        return name.clone();
    }
    who.sort_by(|(a, n), (b, m)| m.cmp(n).then_with(|| a.cmp(b)));
    let rest: usize = who.iter().skip(3).map(|(_, n)| n).sum();
    let mut out: Vec<String> = who.iter().take(3).map(|(name, n)| format!("{n} {name}")).collect();
    if rest > 0 {
        out.push(format!("{rest} others"));
    }
    out.join(", ")
}

impl Section {
    fn read(catalog: &Catalog, level: &mut Level, ids: &[Id], id: Id, name: String, world: bool) -> Self {
        let value = components::drawn(catalog, level, id, &name, world);
        let known = catalog.get(&name);
        let schema = known.and_then(|c| c.schema.clone()).unwrap_or_else(|| guess(&value));
        let doc = &level.doc;
        let mut mixed = Mixed::default();
        if ids.len() > 1 {
            let is_place = name.starts_with("Transform");
            let raw = |id: Id| (doc.component(id, &name), doc.entity(id).and_then(|e| e.prefab()));
            let own = raw(id);
            let mine = components::value(catalog, doc, id, &name, world);
            for &other in ids {
                if other == id || (!is_place && raw(other) == own) {
                    continue;
                }
                let theirs = components::value(catalog, doc, other, &name, world);
                mixed.compare(&mine, &theirs);
                if is_place && mine["rotation"].is_array() && mine["rotation"] != theirs["rotation"] {
                    let apart = fields::turns_apart(&mine["rotation"], &theirs["rotation"]);
                    for (i, _) in apart.iter().enumerate().filter(|(_, apart)| **apart) {
                        mixed.note(fields::turn_path("rotation", i));
                    }
                }
            }
        }
        Self {
            base: components::base_of(catalog, doc, id, &name, &value),
            before: value.clone(),
            value,
            schema,
            mixed,
            problem: level.stage_now().and_then(|s| s.problem(id, &name)).map(str::to_string),
            known: known.is_some(),
            from_game: known.is_some_and(|c| c.from_game),
            name,
        }
    }
}

/// Where a component comes in the list: where the entity is, what it
/// shows, the game's own, the rest.
pub(super) fn rank(catalog: &Catalog, name: &str) -> usize {
    match name {
        "Transform2D" | "Transform3D" => 0,
        "Sprite" | "Model" => 1,
        _ if catalog.get(name).is_some_and(|c| c.from_game) => 2,
        _ => 3,
    }
}

// Fields -------------------------------------------------------------------

/// Shows the fields of a section; whether one changed.
fn fields_of(ui: &mut Ui, section: &mut Section, env: &mut Env) -> bool {
    let mut field = Field::new(&section.name, &section.schema, section.base.as_ref(), env);
    fields::component(ui, &mut field, &mut section.value)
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

// Writing ------------------------------------------------------------------

/// What the fields of a section did.
struct Done {
    changed: bool,
    cancel: bool,
    how: BTreeMap<String, How>,
}

impl Done {
    fn of(env: &mut Env, changed: bool) -> Self {
        Self {
            changed,
            cancel: env.cancel,
            how: std::mem::take(&mut env.how),
        }
    }
}

/// Puts what the widgets made of a section into the document.
fn write_back(
    editor: &mut Editor,
    level: &mut Level,
    ids: &[Id],
    section: &mut Section,
    done: Done,
    writer: &mut Writer,
    world: bool,
) {
    let name = &section.name;
    if done.cancel {
        level.doc.cancel();
        writer.refused = None;
        section.value = section.before.clone();
        return;
    }
    if !done.changed {
        return;
    }
    let what = many::changes(&section.before, &section.value, &done.how);
    let Some(first) = what.first() else { return };
    let mut key = DefaultHasher::new();
    (ids, name, &first.path).hash(&mut key);
    let key = key.finish();
    let field = first.path.split('.').next().filter(|field| !field.is_empty());
    let mut label = match field {
        Some(field) => format!("Set {}", words(field).to_lowercase()),
        None => format!("Change {}", title(name)),
    };
    if ids.len() > 1 {
        label.push_str(&format!(" of {} entities", ids.len()));
    }
    let edit = Edit {
        catalog: &editor.catalog,
        ids,
        name,
        shown: Some((*ids.last().unwrap_or(&0), &section.before)),
        world,
        key,
        label: label.clone(),
    };
    // Those the engine didn't like before the change aren't its fault.
    let known = || -> HashSet<Id> {
        let problems = level.stage_now().into_iter().flat_map(|stage| stage.problems());
        problems.filter(|(_, of, _)| of == name).map(|(id, ..)| id).collect()
    };
    let known = match writer.watch.take_if(|watch| watch.key == key) {
        Some(watch) => watch.known,
        None if ids.len() > 1 => known(),
        None => HashSet::new(),
    };
    let refused = writer.refused.take();
    match edit.make(level, &what, &mut writer.began) {
        Ok(()) if ids.len() > 1 => {
            editor.done(label);
            writer.watch = Some(Watch {
                name: name.clone(),
                key,
                ids: ids.iter().copied().collect(),
                known,
                frames: 0,
            });
        }
        Ok(()) => {}
        Err((id, why)) => {
            let label = level.doc.label(id);
            let why = format!("{label}: {why}. Nothing was changed.");
            let now = Some((name.clone(), first.path.clone(), why.clone()));
            // A drag that goes on says it once.
            if ids.len() > 1 && refused != now {
                editor.toast(Weight::Error, why);
            }
            writer.refused = now;
            section.value = section.before.clone();
            return;
        }
    }
    section.before = section.value.clone();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_selected_is_said_in_a_few_words() {
        let who = [("Torch", 4), ("Lamp", 8)].map(|(name, n)| (name.to_string(), n));
        assert_eq!(who_text(who.into()), "8 Lamp, 4 Torch");
        assert_eq!(who_text([("Lamp".to_string(), 8)].into()), "Lamp");
        let who = (0..6).map(|i| (format!("Thing{i}"), 1));
        assert_eq!(who_text(who.collect()), "1 Thing0, 1 Thing1, 1 Thing2, 3 others");
    }
}
