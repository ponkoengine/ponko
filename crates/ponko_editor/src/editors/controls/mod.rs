//! The page of the controls: the actions of the game and what is pressed for
//! them, in the file that the project names as `input`. Everything that is
//! held lights up, so it is tried here without starting the game.

mod choices;
mod detail;
mod file;
mod hands;
mod listen;
mod live;
mod names;
mod pad;
mod sets;
mod uses;

pub use file::read;
pub use hands::is_plain;

use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Frame, Key, Layout, Margin, Popup, Rect, RichText, ScrollArea, Sense,
    Stroke, TextEdit, Ui, Vec2, pos2,
};
use ponko::actions::{Action, SharedBinding};
use ponko::prelude::ActionMap;
use serde_json::{Value, json};

use self::hands::{Hands, Mode};
use self::listen::{Heard, Listen};
use self::live::{Live, Trails};
use self::names::Art;
use self::uses::Uses;
use super::{AssetEditor, EditorDef};
use crate::editor::{Editor, Request};
use crate::log::Level as Weight;
use crate::panels::sections::{body, note};
use crate::project::{AssetKind, PROJECT};
use crate::theme::{self, size, space, theme};
use crate::{fields, icons, manifest, rearrange, settings, widgets};

inventory::submit! {
    EditorDef {
        opens: |kind| kind == AssetKind::Controls,
        make: |name| Box::new(Page::new(name)),
    }
}

/// The file that is made for a project without one.
const USUAL: &str = "input.json";
/// How high a line of the list is.
const LINE: f32 = 30.0;

/// The file of actions that the project names.
pub fn file_of(editor: &Editor) -> Option<String> {
    let project = editor.project.as_ref()?;
    let (file, _) = crate::project::project_file(&project.root.join("assets"))?;
    file.input
}

/// Opens the page, with a file for it if the project has none.
pub fn open(editor: &mut Editor) {
    let name = file_of(editor).unwrap_or_else(|| USUAL.into());
    let Some(project) = &mut editor.project else { return };
    if !project.file(&name).exists() {
        if let Err(error) = settings::write_file(&project.file(&name), "{\n  \"bindings\": {}\n}\n") {
            editor.toast(Weight::Error, format!("assets/{name} can't be written: {error}"));
            return;
        }
        project.rescan();
        editor.toast(Weight::Info, format!("Made assets/{name} for the controls"));
    }
    if file_of(editor).is_none() {
        use_file(editor, &name);
    }
    editor.request(Request::Open(name));
}

/// Has the project name `name` as its file of actions.
fn use_file(editor: &mut Editor, name: &str) {
    if !super::project::make(editor) {
        return;
    }
    match editor.sheet(PROJECT) {
        Ok(sheet) if sheet.broken.is_none() => {
            let mut json = sheet.value().clone();
            json["input"] = name.into();
            sheet.edit("Use These Controls", None, json);
        }
        Ok(_) => editor.toast(Weight::Error, format!("assets/{PROJECT} can't be read")),
        Err(why) => editor.toast(Weight::Error, why),
    }
}

/// A change of the file.
struct Change {
    label: String,
    joins: Option<u64>,
    json: Value,
}

/// A new action while its name is typed.
struct New {
    name: String,
    /// The kind that was picked; until then the name says it.
    kind: Option<usize>,
    group: Option<String>,
    focus: bool,
}

/// A name that is typed for something that has one.
struct Naming {
    /// The group; an action has its name in the detail.
    of: String,
    text: String,
    focus: bool,
}

struct Page {
    name: String,
    search: String,
    /// The action whose keys are shown at the side.
    chosen: Option<String>,
    new: Option<New>,
    naming: Option<Naming>,
    /// The name of the chosen action while it is typed.
    typed: Option<String>,
    /// The old name and the new one, while code still says the old.
    renamed: Option<(String, String)>,
    listen: Option<Listen>,
    /// Where a press counts for it, in the last frame.
    card: Rect,
    /// The picture of a controller is open.
    picture: bool,
    hands: Hands,
    art: Art,
    trails: Trails,
    /// What the file says, as it was read last.
    read: (Value, Result<ActionMap, String>),
    /// What the code says, and when it was looked at.
    code: Option<(Instant, Code)>,
}

/// What the code and the project say about the file.
#[derive(Clone, Default)]
struct Code {
    uses: Uses,
    /// The game starts from the project file, which names this one.
    is_read: bool,
    /// The project names this file.
    is_named: bool,
}

/// The three kinds of actions.
const KINDS: [&str; 3] = ["Button", "Two ways", "All ways"];
const ABOUT_KINDS: [&str; 3] = [
    "It is pressed or not: to jump, to shoot",
    "A number from -1 to 1: to steer, to zoom, to walk in a side view",
    "Two numbers at once: to walk seen from above, to look around",
];

fn kind_of(action: &Action) -> usize {
    match action {
        Action::Axis(_) => 1,
        Action::Axis2(_) => 2,
        _ => 0,
    }
}

fn empty_of(kind: usize) -> Action {
    match kind {
        1 => Action::Axis(Vec::new()),
        2 => Action::Axis2(Vec::new()),
        _ => Action::Button(Vec::new()),
    }
}

/// The kind that an action called `name` most likely is.
fn likely(name: &str) -> usize {
    let name = name.to_lowercase();
    let has = |words: &[&str]| {
        words
            .iter()
            .any(|word| name.split([' ', '_', '-', '.']).any(|part| part == *word))
    };
    if has(&["move", "look", "aim", "pan", "walk", "go", "camera"]) {
        2
    } else if has(&["steer", "zoom", "turn", "throttle", "scroll", "lean", "climb"]) {
        1
    } else {
        0
    }
}

/// `name`, or with a number if there is one already.
fn free(name: &str, there: impl Fn(&str) -> bool) -> String {
    let mut names = std::iter::once(name.to_string()).chain((2..).map(|n| format!("{name} {n}")));
    names.find(|name| !there(name)).unwrap_or_default()
}

/// Everything the list and the detail are drawn from.
struct Shown {
    json: Value,
    map: ActionMap,
    shared: Vec<SharedBinding>,
    code: Code,
}

impl Shown {
    /// The keys of `name` that other actions of its group have too.
    fn clashes<'s>(&'s self, name: &'s str) -> impl Iterator<Item = &'s SharedBinding> {
        let shared = self.shared.iter();
        shared.filter(move |shared| shared.actions.iter().any(|other| other == name))
    }

    fn change(&self, label: impl Into<String>, change: impl FnOnce(&mut Value)) -> Change {
        let mut json = self.json.clone();
        if !json["bindings"].is_object() {
            json["bindings"] = json!({});
        }
        change(&mut json);
        Change {
            label: label.into(),
            joins: None,
            json,
        }
    }

    fn set(&self, name: &str, action: &Action) -> Change {
        self.change(format!("Change Keys of “{name}”"), |json| {
            file::set(json, name, action)
        })
    }
}

impl Page {
    fn new(name: String) -> Self {
        Self {
            name,
            search: String::new(),
            chosen: None,
            new: None,
            naming: None,
            typed: None,
            renamed: None,
            listen: None,
            card: Rect::NOTHING,
            picture: false,
            hands: Hands::default(),
            art: Art::default(),
            trails: Trails::default(),
            read: (Value::Null, Ok(ActionMap::default())),
            code: None,
        }
    }

    /// Looks at the code now and then.
    fn look_up(&mut self, ui: &Ui, editor: &Editor) -> Code {
        let every = Duration::from_secs(2);
        if let Some((_, code)) = self.code.as_ref().filter(|(when, _)| when.elapsed() < every) {
            return code.clone();
        }
        let mut code = Code::default();
        if let Some(project) = &editor.project {
            code.uses = Uses::of(&project.root);
            let named = editor
                .sheets
                .get(PROJECT)
                .map(|sheet| sheet.value()["input"] == *self.name);
            code.is_named = named.unwrap_or_else(|| file_of(editor).as_ref() == Some(&self.name));
            code.is_read = manifest::starts_from_project(&project.root);
        }
        self.code = Some((Instant::now(), code.clone()));
        ui.ctx().request_repaint_after(every);
        code
    }

    fn choose(&mut self, name: Option<String>) {
        if self.chosen != name {
            self.typed = None;
            self.listen = None;
            self.picture = false;
        }
        self.new = None;
        self.chosen = name;
    }

    fn begin_new(&mut self, group: Option<String>) {
        self.choose(None);
        self.new = Some(New {
            name: String::new(),
            kind: None,
            group,
            focus: true,
        });
    }

    /// Adds an action without keys and listens for the first.
    fn add(&mut self, shown: &Shown, name: &str, kind: usize, group: Option<&str>) -> Change {
        let action = empty_of(kind);
        self.choose(Some(name.to_string()));
        self.listen = Some(Listen::first(name, &action));
        shown.change(format!("Add Action “{name}”"), |json| {
            file::set(json, name, &action);
            if group.is_some() {
                file::put_in(json, name, group);
            }
        })
    }

    /// The keys go to the actions or to what is bound now; the change if
    /// something was bound.
    fn hear(&mut self, ui: &Ui, editor: &mut Editor, shown: &Shown) -> Option<Change> {
        let ctx = ui.ctx();
        let front = editor.sheets.front.as_ref() == Some(&self.name) && !editor.is_covered();
        let menu = Popup::is_any_open(ctx);
        let typing = ctx.memory(egui::Memory::focused).is_some();
        let mode = if !front || menu {
            Mode::Nobody
        } else if self.listen.is_some() && !typing {
            Mode::Listen(self.card)
        } else if typing {
            Mode::Nobody
        } else {
            Mode::Try(ui.max_rect())
        };
        if !front {
            self.listen = None;
        }
        let ends = self.hands.frame(ui, editor, mode);
        if let Some((family, _)) = self.hands.controller() {
            self.art.family = family;
        }
        let input = self.hands.input();
        let mut change = None;
        if let (Some(listen), Mode::Listen(_)) = (&mut self.listen, mode) {
            let pressed: Vec<_> = input.pressed_this_frame().collect();
            let pressed = listen.join(pressed, |key| input.key_down(key));
            let name = listen.action.clone();
            let mut now = shown.map.get(&name).cloned();
            let mut done = now.is_none();
            for one in &pressed {
                let Some(action) = now.as_mut().filter(|_| !done) else {
                    break;
                };
                match listen.hear(one, action) {
                    Heard::More => {}
                    Heard::Set(new) => {
                        change = Some(shown.set(&name, &new));
                        *action = new;
                    }
                    Heard::Done(new) => {
                        change = Some(shown.set(&name, &new));
                        done = true;
                    }
                }
            }
            if done || ends {
                self.listen = None;
            }
        }
        change
    }

    fn toolbar(&mut self, ui: &mut Ui, editor: &mut Editor, shown: &Shown) -> Option<Change> {
        let mut change = None;
        let t = theme(ui);
        let narrow = ui.available_width() < 520.0;
        widgets::toolbar(ui, |ui| {
            if widgets::button(ui, icons::PLUS, "Action")
                .on_hover_text("Something the player does, such as “jump”")
                .clicked()
            {
                let group = self.chosen.as_ref().and_then(|name| shown.map.group_of(name));
                self.begin_new(group.map(String::from));
            }
            let sets = widgets::button(ui, icons::STACK, if narrow { "Sets" } else { "Usual Sets" });
            let sets = sets.on_hover_text("Controls that many games have, for keyboard, controller and fingers");
            Popup::menu(&sets).show(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for set in &sets::ALL {
                    let line = widgets::menu_item(ui, set.icon, set.name, None, true);
                    if line.on_hover_text(set.about).clicked() {
                        change = add_set(editor, shown, set);
                        ui.close();
                    }
                }
            });
            let width = (ui.available_width() - if narrow { 60.0 } else { 220.0 }).clamp(60.0, 220.0);
            let search = widgets::search(ui, &mut self.search, "Find", width);
            if fields::escaped(ui, &search) {
                self.search.clear();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let dots = widgets::icon_button(ui, icons::DOTS_THREE, false, "More");
                Popup::menu(&dots).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let some = !shown.map.is_empty();
                    let copy = widgets::menu_item(ui, icons::COPY_SIMPLE, "Copy the Names as Code", None, some);
                    let help = "A constant for each action: a typing mistake doesn't compile then";
                    if copy.on_hover_text(help).clicked() {
                        let names = shown.map.iter().map(|(name, _)| name);
                        ui.ctx().copy_text(sets::code(names, &self.name));
                        editor.toast(Weight::Info, "Copied. Paste it into the game's code");
                        ui.close();
                    }
                    if widgets::menu_item(ui, icons::APP_WINDOW, "Open as Text", None, true).clicked() {
                        crate::files::open_outside(editor, &format!("assets/{}", self.name));
                        ui.close();
                    }
                    if widgets::menu_item(ui, icons::FOLDER_OPEN, "Show in Files", None, true).clicked() {
                        editor.show_in_files = Some(self.name.clone());
                        editor.request(Request::Panel("files"));
                        ui.close();
                    }
                });
                if narrow {
                    return;
                }
                let (text, color) = match self.hands.controller() {
                    Some((_, name)) if name.is_empty() => ("Controller".to_string(), t.text_dim),
                    Some((_, name)) => (name, t.text_dim),
                    None => ("No controller".to_string(), t.text_faint),
                };
                let text = RichText::new(text).size(size::SMALL).color(color);
                ui.add(egui::Label::new(text).truncate())
                    .on_hover_text("Plug one in, and its buttons light up here");
                ui.label(widgets::icon(icons::GAME_CONTROLLER).color(color));
            });
        });
        change
    }

    /// What keeps the game from using the file.
    fn warn(&mut self, ui: &mut Ui, editor: &mut Editor, shown: &Shown) {
        let code = &shown.code;
        let warn = theme(ui).warn;
        if let Some(line) = code.uses.replaces.first() {
            body(ui, |ui| {
                let text = "The code sets bindings of its own, which count instead of these. Take this line out, and \
                            the game goes by this page:";
                note(ui, icons::WARNING, warn, text);
                Frame::new().inner_margin(Margin::symmetric(26, 0)).show(ui, |ui| {
                    rearrange::list_code(ui, editor, std::slice::from_ref(line));
                });
            });
        }
        if code.uses.loads || (code.is_named && code.is_read) {
            return;
        }
        body(ui, |ui| {
            if !code.is_named {
                note(
                    ui,
                    icons::WARNING,
                    warn,
                    "The project settings don't name this file, so the game doesn't read it.",
                );
                ui.horizontal(|ui| {
                    ui.add_space(26.0);
                    if widgets::small_button(ui, "Use These Controls").clicked() {
                        use_file(editor, &self.name);
                        self.code = None;
                    }
                });
            } else {
                let text = format!(
                    "The game doesn't read this file: its code has to start with Game::from_project(ponko::project!()), \
                     or call ctx.load_actions({:?}) in its setup.",
                    self.name
                );
                note(ui, icons::WARNING, warn, &text);
            }
        });
    }

    fn start(&mut self, ui: &mut Ui, editor: &mut Editor, shown: &Shown) -> Option<Change> {
        let mut change = None;
        let text = "An action is something the player does, such as “jump”. The code asks for it by its name, and here \
                    you say what is pressed for it.";
        widgets::empty(ui, icons::KEYBOARD, "What can the player do?", text, |ui| {
            if widgets::main_button(ui, icons::PLUS, "Action").clicked() {
                self.begin_new(None);
            }
            ui.add_space(space::L);
            let faint = theme(ui).text_faint;
            ui.label(
                RichText::new("Or begin with what many games have:")
                    .size(size::SMALL)
                    .color(faint),
            );
            ui.add_space(space::S);
            for set in &sets::ALL {
                if set_line(ui, set) {
                    change = add_set(editor, shown, set);
                }
            }
        });
        change
    }

    /// The groups and their actions. `narrow`: with the detail under the one
    /// that is chosen.
    fn list(&mut self, ui: &mut Ui, editor: &mut Editor, shown: &Shown, narrow: bool) -> Option<Change> {
        let mut change = None;
        let search = self.search.trim().to_lowercase();
        let groups = file::groups(&shown.json, &shown.map);
        let named = groups.iter().any(|(name, _)| name.is_some());
        let mut found = false;
        if narrow && self.new.is_some() {
            change = self.new_action(ui, shown);
        }
        for (group, actions) in &groups {
            let fits = |name: &&String| search.is_empty() || name.to_lowercase().contains(&search);
            let fitting: Vec<&String> = actions.iter().filter(fits).collect();
            if fitting.is_empty() && !search.is_empty() {
                continue;
            }
            if named {
                change = self.group_head(ui, shown, group.as_deref()).or(change.take());
            }
            if fitting.is_empty() && group.is_some() {
                let faint = theme(ui).text_faint;
                ui.horizontal(|ui| {
                    ui.add_space(38.0);
                    ui.label(RichText::new("Nothing in it").size(size::SMALL).color(faint));
                });
            }
            for name in fitting {
                found = true;
                let Some(action) = shown.map.get(name) else { continue };
                let live = self.trails.live(self.hands.input(), name, action);
                let on = self.chosen.as_ref() == Some(name) && self.new.is_none();
                if self.line(ui, shown, name, action, live, on) {
                    self.choose((!on || !narrow).then(|| name.clone()));
                }
                if narrow && on {
                    let t = theme(ui);
                    let frame = Frame::new().fill(t.raised).inner_margin(Margin::symmetric(4, 8));
                    frame.show(ui, |ui| {
                        change = self.detail(ui, editor, shown).or(change.take());
                    });
                }
            }
        }
        if !found && !search.is_empty() {
            let text = "Try fewer letters.";
            widgets::empty(ui, icons::MAGNIFYING_GLASS, "No action is called that", text, |_| {});
        }
        if search.is_empty() {
            change = self.only_in_code(ui, editor, shown).or(change.take());
        }
        change
    }

    fn group_head(&mut self, ui: &mut Ui, shown: &Shown, group: Option<&str>) -> Option<Change> {
        let t = theme(ui);
        let mut change = None;
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
        ui.painter().rect_filled(rect, CornerRadius::ZERO, t.raised);
        let mut inside = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(6.0, 0.0)))
                .id_salt(group),
        );
        let ui = &mut inside;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if let Some(name) = group {
                let dots = widgets::icon_button(ui, icons::DOTS_THREE, false, "More");
                Popup::menu(&dots).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    if widgets::menu_item(ui, icons::PENCIL_SIMPLE, "Rename", None, true).clicked() {
                        self.name_group(name);
                        ui.close();
                    }
                    let line = widgets::menu_item(ui, icons::X, "Take the Group Away", None, true);
                    if line.on_hover_text("Its actions stay").clicked() {
                        let label = format!("Remove Group “{name}”");
                        change = Some(shown.change(label, |json| file::remove_group(json, name)));
                        ui.close();
                    }
                });
            }
            let hint = "A new action in this group";
            if widgets::icon_button(ui, icons::PLUS, false, hint).clicked() {
                self.begin_new(group.map(String::from));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add_space(4.0);
                let naming = self.naming.as_mut().filter(|naming| Some(naming.of.as_str()) == group);
                if let Some(naming) = naming {
                    let edit = TextEdit::singleline(&mut naming.text).desired_width(ui.available_width() - 8.0);
                    let edit = ui.add(edit);
                    if std::mem::take(&mut naming.focus) {
                        widgets::go_to(ui, &edit, &naming.text);
                    } else if fields::escaped(ui, &edit) {
                        self.naming = None;
                    } else if !edit.has_focus() {
                        let (old, new) = (naming.of.clone(), naming.text.trim().to_string());
                        let taken = shown.map.groups().iter().any(|group| group.name == new);
                        if !new.is_empty() && !taken {
                            let label = format!("Rename Group “{old}”");
                            change = Some(shown.change(label, |json| file::rename_group(json, &old, &new)));
                        }
                        self.naming = None;
                    }
                    return;
                }
                let title = RichText::new(group.unwrap_or("In no group")).font(theme::medium(size::BODY));
                let color = if group.is_some() { t.text } else { t.text_dim };
                ui.add(egui::Label::new(title.color(color)).selectable(false).truncate());
            });
        });
        if let Some(name) = group.filter(|_| response.double_clicked()) {
            self.name_group(name);
        }
        change
    }

    fn name_group(&mut self, name: &str) {
        self.naming = Some(Naming {
            of: name.to_string(),
            text: name.to_string(),
            focus: true,
        });
    }

    /// One action in the list; whether it was clicked.
    fn line(&mut self, ui: &mut Ui, shown: &Shown, name: &str, action: &Action, live: Live, on: bool) -> bool {
        let t = theme(ui);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), LINE), Sense::click());
        let bits = self.art.of(action);
        let keys = bits.iter().map(|bits| Art::text(bits)).collect::<Vec<_>>().join("; ");
        let info = egui::WidgetInfo::selected(egui::Role::ListItem, true, on, format!("{name}: {keys}"));
        response.widget_info(|| info.clone());
        let fill = if on {
            t.selected
        } else if response.hovered() || response.has_focus() {
            t.hover
        } else {
            Color32::TRANSPARENT
        };
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, CornerRadius::ZERO, fill);
        let y = rect.center().y;
        live::lamp(&painter, &t, pos2(rect.left() + 22.0, y), action, live);
        let left = rect.left() + 44.0;
        let keys_at = left + ((rect.width() - 44.0) * 0.36).clamp(70.0, 150.0);
        let color = if live.is_on() { t.accent } else { t.text };
        let words = Rect::from_x_y_ranges(left..=keys_at - 8.0, rect.y_range());
        fields::field_text(ui, words, name, color);
        let mut right = rect.right() - 8.0;
        let mut marks: Vec<(&str, Color32, String)> = Vec::new();
        let clashes: Vec<String> = shown.clashes(name).map(|shared| self.clash(shared, name)).collect();
        if !clashes.is_empty() {
            marks.push((icons::WARNING, t.warn, clashes.join("\n")));
        }
        if shown.code.uses.lines(name).is_empty() {
            let text = "No line of the code names it, as far as can be seen";
            marks.push((icons::LINK_BREAK, t.text_faint, text.into()));
        }
        for (icon, color, text) in marks {
            let at = Rect::from_center_size(pos2(right - 9.0, y), Vec2::splat(20.0));
            painter.text(
                at.center(),
                Align2::CENTER_CENTER,
                icon,
                theme::regular(size::ICON),
                color,
            );
            ui.interact(at, response.id.with(icon), Sense::hover())
                .on_hover_text(text);
            right -= 22.0;
        }
        let mut x = keys_at;
        if bits.is_empty() {
            let font = theme::regular(size::SMALL);
            painter.text(pos2(x, y), Align2::LEFT_CENTER, "nothing yet", font, t.text_faint);
        }
        // Whole bindings only, and dots for those that have no room.
        for (i, bits) in bits.iter().enumerate() {
            let last = i + 1 == self.art.of(action).len();
            let room = if last { right } else { right - 18.0 };
            if x + Art::width(&painter, bits, 20.0) > room {
                let font = theme::regular(size::ICON);
                painter.text(
                    pos2(x + 8.0, y),
                    Align2::CENTER_CENTER,
                    icons::DOTS_THREE,
                    font,
                    t.text_dim,
                );
                break;
            }
            x = self.art.draw(&painter, &t, pos2(x, y), room, bits, 20.0).0 + 11.0;
        }
        response.clicked()
    }

    /// A key that does two things, in words.
    fn clash(&self, shared: &SharedBinding, name: &str) -> String {
        let others: Vec<String> = shared
            .actions
            .iter()
            .filter(|other| *other != name)
            .map(|o| format!("“{o}”"))
            .collect();
        format!("{} also does {}", self.art.pressed(&shared.input), others.join(" and "))
    }

    /// Names that the code asks for and the file doesn't have.
    fn only_in_code(&mut self, ui: &mut Ui, editor: &mut Editor, shown: &Shown) -> Option<Change> {
        let t = theme(ui);
        let mut change = None;
        let missing: Vec<_> = shown.code.uses.missing(|name| shown.map.get(name).is_some()).collect();
        if missing.is_empty() {
            return None;
        }
        ui.add_space(space::M);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::hover());
        ui.painter().rect_filled(rect, CornerRadius::ZERO, t.raised);
        let at = rect.left_center() + Vec2::new(10.0, 0.0);
        let title = ui.painter().text(
            at,
            Align2::LEFT_CENTER,
            "Only in the code",
            theme::medium(size::BODY),
            t.text,
        );
        let at = pos2(title.right() + 8.0, at.y);
        let font = theme::regular(size::SMALL);
        ui.painter()
            .text(at, Align2::LEFT_CENTER, "a guess", font.clone(), t.text_faint);
        response.on_hover_text("Found by reading the text of the code: names that are put together there aren't seen");
        for (name, lines) in missing {
            let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), LINE), Sense::click());
            if response.hovered() {
                ui.painter().rect_filled(rect, CornerRadius::ZERO, t.hover);
            }
            let y = rect.center().y;
            let font_of_icon = theme::regular(size::ICON);
            ui.painter().text(
                pos2(rect.left() + 22.0, y),
                Align2::CENTER_CENTER,
                icons::WARNING,
                font_of_icon,
                t.warn,
            );
            let left = rect.left() + 44.0;
            let middle = left + ((rect.width() - 44.0) * 0.36).clamp(70.0, 150.0);
            let button = Rect::from_min_max(pos2(rect.right() - 62.0, rect.top()), rect.right_bottom());
            fields::field_text(
                ui,
                Rect::from_x_y_ranges(left..=middle - 8.0, rect.y_range()),
                name,
                t.text,
            );
            if let Some(line) = lines.first() {
                let place = Rect::from_x_y_ranges(middle..=button.left() - 4.0, rect.y_range());
                fields::field_text(ui, place, &format!("{}:{}", line.file, line.line), t.accent);
                let text = format!("{}\n\nOpen it", line.text);
                if response.on_hover_text(text).clicked() {
                    rearrange::open_code(editor, line);
                }
            }
            let mut corner = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(button.shrink2(Vec2::new(4.0, 4.0)))
                    .id_salt(name),
            );
            if widgets::small_button(&mut corner, "Add")
                .on_hover_text("Bind it to a key")
                .clicked()
            {
                let axis = lines.iter().any(|line| line.text.contains("action_axis("));
                let axis2 = lines.iter().any(|line| line.text.contains("action_axis2("));
                let kind = if axis2 { 2 } else { usize::from(axis) };
                change = Some(self.add(shown, name, kind, None));
            }
        }
        change
    }

    /// The name and the kind of an action that isn't there yet.
    fn new_action(&mut self, ui: &mut Ui, shown: &Shown) -> Option<Change> {
        let new = self.new.as_mut()?;
        let mut enter = false;
        let mut cancel = false;
        let t = theme(ui);
        ui.add_space(space::M);
        body(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.label(
                    RichText::new("A new action")
                        .font(theme::medium(size::BODY + 2.0))
                        .color(t.text),
                );
            });
            ui.add_space(space::S);
            let help = "What the code calls it: jump, open door";
            super::project::beside(ui, "Name", false, help, |ui| {
                let edit = TextEdit::singleline(&mut new.name)
                    .hint_text("jump")
                    .desired_width(ui.available_width());
                let edit = ui.add(edit);
                if std::mem::take(&mut new.focus) {
                    widgets::go_to(ui, &edit, &new.name);
                }
                enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                cancel = fields::escaped(ui, &edit);
            });
            super::project::beside(ui, "Kind", false, "What the code gets of it", |ui| {
                let now = new.kind.unwrap_or_else(|| likely(&new.name));
                let picked = fields::one_of(ui, &KINDS.map(String::from), Some(now), "", &|i| ABOUT_KINDS[i].into());
                new.kind = picked.or(new.kind);
                ui.label(RichText::new(ABOUT_KINDS[now]).size(size::SMALL).color(t.text_faint));
            });
        });
        let name = new.name.trim().to_string();
        let taken = shown.map.get(&name).is_some();
        body(ui, |ui| {
            if taken {
                note(ui, icons::WARNING, t.warn, "There is one with this name already.");
            }
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                ui.add_enabled_ui(!taken && !name.is_empty(), |ui| {
                    enter |= widgets::main_button(ui, "", "Choose Its Keys").clicked();
                });
                cancel |= ui.button("Cancel").clicked();
            });
        });
        if cancel {
            self.new = None;
        } else if enter && !taken && !name.is_empty() {
            let (kind, group) = (new.kind.unwrap_or_else(|| likely(&name)), new.group.clone());
            return Some(self.add(shown, &name, kind, group.as_deref()));
        }
        None
    }
}

/// A set among the first things to do; whether it was clicked.
fn set_line(ui: &mut Ui, set: &sets::Set) -> bool {
    let t = theme(ui);
    let wide = ui.available_width().min(380.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(wide, 40.0), Sense::click());
    let info = egui::WidgetInfo::labeled(egui::Role::Button, true, set.name);
    response.widget_info(|| info.clone());
    let hot = response.hovered() || response.has_focus();
    let rect = rect.shrink2(Vec2::new(0.0, 2.0));
    let round = CornerRadius::same(space::ROUND);
    let line = Stroke::new(1.0, if hot { t.accent } else { t.line });
    ui.painter().rect(
        rect,
        round,
        if hot { t.hover } else { t.panel },
        line,
        egui::StrokeKind::Inside,
    );
    let y = rect.center().y;
    let icon = theme::regular(size::ICON + 2.0);
    ui.painter().text(
        pos2(rect.left() + 20.0, y),
        Align2::CENTER_CENTER,
        set.icon,
        icon,
        t.text_dim,
    );
    let left = rect.left() + 40.0..=rect.right() - 8.0;
    let upper = Rect::from_x_y_ranges(left.clone(), rect.top() + 1.0..=y + 2.0);
    let lower = Rect::from_x_y_ranges(left, y..=rect.bottom() - 2.0);
    fields::field_text(ui, upper, set.name, t.text);
    let small = theme::regular(size::SMALL);
    ui.painter()
        .with_clip_rect(lower)
        .text(lower.left_center(), Align2::LEFT_CENTER, set.about, small, t.text_faint);
    response.clicked()
}

/// Adds the actions of a set that aren't there.
fn add_set(editor: &mut Editor, shown: &Shown, set: &sets::Set) -> Option<Change> {
    let all = (set.actions)();
    let count = all.len();
    let new: Vec<_> = all
        .into_iter()
        .filter(|(name, _)| shown.map.get(name).is_none())
        .collect();
    if new.is_empty() {
        editor.toast(Weight::Info, format!("All actions of “{}” are there already", set.name));
        return None;
    }
    if new.len() < count {
        let text = format!(
            "Added {} actions. Those that were there already stay as they are",
            new.len()
        );
        editor.toast(Weight::Info, text);
    }
    Some(shown.change(format!("Add “{}”", set.name), |json| {
        for (name, action) in &new {
            file::set(json, name, action);
            file::put_in(json, name, Some(set.group));
        }
    }))
}

impl AssetEditor for Page {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let json = match editor.sheet(&self.name) {
            Ok(sheet) => sheet.broken.clone().map_or_else(|| Ok(sheet.value().clone()), Err),
            Err(why) => Err(why),
        };
        let read = json.and_then(|json| {
            if self.read.0 != json {
                self.read = (json.clone(), file::read(&json));
                if let Ok(map) = &self.read.1 {
                    self.hands.bind(map);
                }
            }
            self.read.1.clone().map(|map| (json, map))
        });
        let (json, map) = match read {
            Ok(read) => read,
            Err(why) => {
                widgets::empty(ui, icons::WARNING, "The controls can't be read", &why, |ui| {
                    if widgets::button(ui, icons::APP_WINDOW, "Open Them as Text").clicked() {
                        crate::files::open_outside(editor, &format!("assets/{}", self.name));
                    }
                });
                return;
            }
        };
        let shown = Shown {
            shared: map.shared_bindings(),
            code: self.look_up(ui, editor),
            json,
            map,
        };
        if self.chosen.as_ref().is_some_and(|name| shown.map.get(name).is_none()) {
            self.choose(None);
        }
        let t = theme(ui);
        ui.painter().rect_filled(ui.max_rect(), CornerRadius::ZERO, t.panel);
        let mut change = self.hear(ui, editor, &shown);
        self.card = Rect::NOTHING;
        change = self.toolbar(ui, editor, &shown).or(change);
        self.warn(ui, editor, &shown);
        let some = !shown.map.is_empty() || shown.json["groups"].as_array().is_some_and(|groups| !groups.is_empty());
        let missing = shown
            .code
            .uses
            .missing(|name| shown.map.get(name).is_some())
            .next()
            .is_some();
        let narrow = ui.available_width() < 620.0;
        if !some && !missing && self.new.is_none() {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                change = self.start(ui, editor, &shown).or(change.take());
            });
        } else if narrow {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                change = self.list(ui, editor, &shown, true).or(change.take());
                ui.add_space(space::XL);
            });
        } else {
            let wide = (ui.available_width() * 0.48).clamp(300.0, 480.0);
            egui::Panel::left(egui::Id::unique("actions"))
                .exact_size(wide)
                .resizable(false)
                .frame(Frame::new().fill(t.panel))
                .show(ui, |ui| {
                    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        change = self.list(ui, editor, &shown, false).or(change.take());
                        ui.add_space(space::XL);
                    });
                });
            ScrollArea::vertical()
                .id_salt(("action", &self.chosen))
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width().min(560.0));
                    if self.new.is_some() {
                        change = self.new_action(ui, &shown).or(change.take());
                    } else if self.chosen.is_some() {
                        ui.add_space(space::M);
                        change = self.detail(ui, editor, &shown).or(change.take());
                    } else {
                        let text = "Hold any key, button or stick: what it does lights up at the left. Choose an \
                                    action to change its keys.";
                        widgets::empty(ui, icons::GAME_CONTROLLER, "Try it here", text, |_| {});
                    }
                    ui.add_space(space::XL);
                });
        }
        let moving = self.trails.is_moving();
        self.hands.go_on(ui, moving);
        if let Some(Change { label, joins, json }) = change
            && let Ok(sheet) = editor.sheet(&self.name)
        {
            sheet.edit(label, joins, json);
            ui.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_of_an_action_says_its_kind() {
        assert_eq!(
            ["jump", "move", "Look around", "zoom", "remove"].map(likely),
            [0, 2, 2, 1, 0]
        );
        assert_eq!(free("Group", |name| name == "Group"), "Group 2");
    }
}
