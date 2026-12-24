//! The texts of the game in all its languages, in one table: what is
//! missing or wrong, where each is used, and what translators should know.

mod asking;
mod detail;
mod grid;
mod typed;
mod written;

use eframe::egui::{self, Rect, RichText, Ui, UiBuilder, pos2};

use self::asking::Asking;
use self::detail::Detail;
pub use self::grid::plain;
use self::grid::{Act, Grid, Shown};
pub use self::typed::text_box;
use super::{Panel, PanelDef, Place};
use crate::editor::{Editor, Request};
use crate::log::Level as Weight;
use crate::project::AssetKind;
use crate::rearrange;
use crate::texts::{self, Book, Set, Text, Texts, uses};
use crate::theme::{size, theme};
use crate::{icons, overlay, widgets};

inventory::submit! {
    PanelDef {
        id: "texts",
        title: "Translations",
        icon: icons::TRANSLATE,
        place: Place::Middle,
        order: 1,
        open_by_default: false,
        make: || Box::new(TextsPanel::default()),
    }
}

/// Which texts are shown.
#[derive(Debug, Default, Clone, PartialEq)]
enum Only {
    #[default]
    All,
    /// Those somebody has to do something about, in one language or in any.
    Open(Option<String>),
    Unused,
}

#[derive(Default)]
struct TextsPanel {
    grid: Grid,
    detail: Detail,
    asking: Asking,
    search: String,
    only: Only,
    rows: Rows,
    /// Go to this key and type its first text, once it is there.
    begin: Option<String>,
    fonts: (Option<u64>, Vec<String>),
}

/// The texts that are shown, which are looked for only when something changed.
#[derive(Default)]
struct Rows {
    list: Vec<usize>,
    keys: Vec<String>,
    version: u64,
    search: String,
    only: Only,
    unused: usize,
}

impl Rows {
    fn look(&mut self, book: &Book, uses: &uses::Search, search: &str, only: &Only) {
        let unused = book
            .keys
            .iter()
            .filter(|key| uses.done && !uses.found.is_used(key))
            .count();
        let asked = self.search != search || self.only != *only;
        let found = *only == Only::Unused && self.unused != unused;
        self.unused = unused;
        if !asked && !found && self.version == book.version {
            return;
        }
        let words: Vec<String> = search.to_lowercase().split_whitespace().map(str::to_string).collect();
        // What was repaired just now stays where it is until something else is
        // asked for: it would go away under the hands of whoever types.
        let before: std::collections::HashSet<&str> = match only {
            _ if asked => Default::default(),
            Only::All if words.is_empty() => Default::default(),
            _ => self.keys.iter().map(String::as_str).collect(),
        };
        let language = match only {
            Only::Open(Some(code)) => book.tables.iter().position(|t| t.code == *code),
            _ => None,
        };
        let fits = |row: &usize| {
            let key = book.keys[*row].as_str();
            let kind = match only {
                Only::All => true,
                Only::Open(_) => match language {
                    Some(at) => book.states[*row][at].is_open(),
                    None => book.states[*row].iter().any(texts::State::is_open),
                },
                Only::Unused => !uses.found.is_used(key),
            };
            (kind && has(book, key, &words)) || before.contains(key)
        };
        self.list = (0..book.keys.len()).filter(fits).collect();
        self.keys = self.list.iter().map(|row| book.keys[*row].clone()).collect();
        self.version = book.version;
        self.search = search.to_string();
        self.only = only.clone();
    }
}

/// Whether all `words` are in the key or in the texts of one language.
fn has(book: &Book, key: &str, words: &[String]) -> bool {
    if words.is_empty() {
        return true;
    }
    let all = |text: &str| {
        let low = text.to_lowercase();
        words.iter().all(|word| low.contains(word))
    };
    all(key)
        || book
            .tables
            .iter()
            .any(|t| t.text(key).is_some_and(|text| text.all().any(all)))
}

impl Panel for TextsPanel {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let Some(project) = &editor.project else { return };
        editor.texts.look(project);
        if self.fonts.0 != Some(project.revision) {
            self.fonts = (Some(project.revision), project.of_kind(AssetKind::Font));
        }
        // Out of the editor while the table is drawn with both.
        let book = std::mem::take(&mut editor.texts.book);
        let mut uses = std::mem::take(&mut editor.texts.uses);
        uses.look(editor, &book);
        editor.texts.uses = uses;
        if book.tables.is_empty() {
            self.empty(ui, editor, &book);
        } else {
            self.table(ui, editor, &book);
        }
        self.asking.ui(ui.ctx(), editor, &book);
        editor.texts.book = book;
    }
}

impl TextsPanel {
    fn empty(&mut self, ui: &mut Ui, editor: &mut Editor, book: &Book) {
        let text = "Put what the player reads into a table: a line for each text, a column for each language.";
        let mut start = false;
        widgets::empty(ui, icons::TRANSLATE, "No texts yet", text, |ui| {
            start = widgets::main_button(ui, icons::PLUS, "Start with English").clicked();
            ui.add_space(4.0);
            if widgets::button(ui, icons::GLOBE, "Another Language…").clicked() {
                self.asking.language();
            }
        });
        if start {
            texts::add_language(editor, &book.folder, "en");
        }
    }

    fn table(&mut self, ui: &mut Ui, editor: &mut Editor, book: &Book) {
        if let Some(key) = self.begin.take_if(|key| book.row(key).is_some()) {
            self.grid.begin(book, &key);
        }
        if let Some((key, language)) = editor.texts.go.take_if(|(key, _)| book.row(key).is_some()) {
            // It is there, whatever was searched for.
            self.search.clear();
            self.only = Only::All;
            self.grid.go(&key, language + 1);
        }
        self.grid.fit(book);
        self.rows.look(book, &editor.texts.uses, &self.search, &self.only);
        self.tools(ui, editor, book);
        let whole = ui.available_rect_before_wrap();
        let mut acts = Vec::new();
        let below = if whole.height() < 230.0 {
            0.0
        } else {
            detail::height(whole.width()).min((whole.height() * 0.45).max(100.0))
        };
        let split = whole.bottom() - below;
        let top = Rect::from_min_max(whole.min, pos2(whole.right(), split));
        let mut child = ui.new_child(UiBuilder::new().max_rect(top).id_salt("table"));
        if self.rows.list.is_empty() && (self.only != Only::All || !self.search.is_empty()) {
            self.nothing(&mut child, book);
        } else {
            let shown = Shown {
                book,
                rows: &self.rows.list,
                editor,
                fonts: &self.fonts.1,
            };
            self.grid.ui(&mut child, &shown, &mut acts);
        }
        if below > 0.0 {
            let rect = Rect::from_min_max(pos2(whole.left(), split), whole.max);
            let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("detail"));
            let place = self.grid.place().map(|(key, at)| (key.to_string(), at));
            self.detail
                .ui(&mut child, editor, book, place, &self.fonts.1, &mut acts);
        }
        ui.advance_cursor_after_rect(whole);
        if self.grid.has_keys {
            editor.has_keys(ui.ctx());
            let (command, shift) = (egui::Modifiers::COMMAND, egui::Modifiers::SHIFT);
            for (keys, step) in [(command | shift, "files.redo"), (command, "files.undo")] {
                if ui.input_mut(|i| i.consume_key(keys, egui::Key::Z)) {
                    editor.run(step);
                }
            }
        }
        for act in acts {
            self.act(editor, book, act);
        }
    }

    /// What is shown when nothing is found.
    fn nothing(&mut self, ui: &mut Ui, book: &Book) {
        if !self.search.is_empty() {
            let text = "No key and no text has these words in it.";
            return widgets::empty(ui, icons::MAGNIFYING_GLASS, "Nothing found", text, |_| {});
        }
        let (title, text) = match &self.only {
            Only::Open(Some(code)) => {
                let table = book.tables.iter().find(|t| t.code == *code);
                let title = table.map_or_else(|| code.clone(), |t| plain(&t.title, &t.code));
                (
                    format!("{title} is complete"),
                    "Every text is there and says what the original says.",
                )
            }
            Only::Open(None) => (
                "All texts are translated".to_string(),
                "Nothing is missing, wrong or out of date.",
            ),
            _ => (
                "Every text is used".to_string(),
                "A level, a menu or the code names each key.",
            ),
        };
        let mut all = false;
        widgets::empty(ui, icons::CHECK_CIRCLE, &title, text, |ui| {
            all = widgets::small_button(ui, "Show All Texts").clicked();
        });
        if all {
            self.only = Only::All;
        }
    }

    fn tools(&mut self, ui: &mut Ui, editor: &mut Editor, book: &Book) {
        let folders = editor.project.as_ref().map(texts::folders).unwrap_or_default();
        widgets::toolbar(ui, |ui| {
            let room = ui.available_width();
            let width = (room - 420.0).clamp(90.0, 260.0);
            widgets::search(ui, &mut self.search, "Search keys and texts", width);
            let mut only = self.only.clone();
            let mut one = |ui: &mut Ui, to: Only, text: String, hint: &str| {
                let on = std::mem::discriminant(&self.only) == std::mem::discriminant(&to);
                if overlay::word_button(ui, &text, on).on_hover_text(hint).clicked() {
                    only = if on { Only::All } else { to };
                }
            };
            let narrow = room < 620.0;
            if !narrow {
                one(ui, Only::All, "All".into(), "All texts");
            }
            if let Only::Open(Some(code)) = &self.only {
                let at = book.tables.iter().position(|t| t.code == *code);
                let open = at.map_or(0, |at| book.keys.len() - book.done[at]);
                let title = texts::names::english(code).unwrap_or(code);
                one(
                    ui,
                    self.only.clone(),
                    format!("To do in {title}  {open}"),
                    "Show all texts again",
                );
            } else {
                let hint = "Texts that are missing in a language, wrong, or older than the original";
                one(ui, Only::Open(None), format!("To do  {}", book.open), hint);
            }
            if self.rows.unused > 0 || self.only == Only::Unused {
                let hint = "No level, no menu and no code names these";
                one(ui, Only::Unused, format!("Unused  {}", self.rows.unused), hint);
            }
            self.only = only;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.asking.table_button(ui, book, editor.opens_programs);
                let add = if narrow {
                    widgets::icon_button(ui, icons::PLUS, false, "Add a language")
                } else {
                    widgets::button(ui, icons::PLUS, "Language")
                };
                if add.clicked() {
                    self.asking.language();
                }
                if folders.len() > 1 {
                    overlay::menu_button(ui, &format!("{}/", book.folder), |ui| {
                        for folder in &folders {
                            let icon = if *folder == book.folder { icons::CHECK } else { "" };
                            if widgets::menu_item(ui, icon, &format!("{folder}/"), None, true).clicked() {
                                editor.texts.choose(folder.clone());
                            }
                        }
                    });
                }
            });
        });
        for table in &book.tables {
            let project = editor.project.as_ref();
            let there = |font: &String| project.is_some_and(|p| p.asset(font).is_some());
            let text = match (&table.wrong, &table.font) {
                (Some(why), _) => format!("The game can't read {}: {why}", table.file),
                (None, Some(font)) if !there(font) => {
                    let title = plain(&table.title, &table.code);
                    format!("The font of {title}, {font}, isn't in the project")
                }
                _ => continue,
            };
            let color = theme(ui).error;
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    let text = format!("{}  {text}", icons::WARNING);
                    ui.label(RichText::new(text).size(size::SMALL).color(color));
                });
        }
    }

    fn act(&mut self, editor: &mut Editor, book: &Book, act: Act) {
        match act {
            Act::Set(sets, label) => texts::set(editor, book, &sets, label),
            Act::Rename(old, new) => {
                let code = editor.texts.uses.found.places(&old).filter_map(|place| match place {
                    uses::Place::Code(line) => Some(line.clone()),
                    uses::Place::Asset { .. } => None,
                });
                let code: Vec<_> = code.collect();
                self.grid.go(&new, 0);
                if code.is_empty() {
                    texts::rename(editor, book, &old, &new);
                } else {
                    self.asking.rename(old, new, code);
                }
            }
            Act::Remove(keys) => {
                let used = keys.iter().filter(|key| editor.texts.uses.found.is_used(key)).count();
                let what = match keys.as_slice() {
                    [key] => key.clone(),
                    keys => format!("{} texts", keys.len()),
                };
                let still = match (used, keys.len()) {
                    (0, _) => String::new(),
                    (_, 1) => ". It is still used".into(),
                    (used, _) => format!(". {used} of them are still used"),
                };
                texts::remove(editor, book, &keys);
                editor.toast_with(
                    Weight::Info,
                    format!("Deleted {what}{still}"),
                    Some(("Undo", "files.undo")),
                );
            }
            Act::New(key) => {
                let set = [(0, key.clone(), Some(Text::One(String::new())))];
                texts::set(editor, book, &set, format!("New text {key}"));
                self.search.clear();
                self.only = Only::All;
                self.begin = Some(key);
            }
            Act::Open(at) => self.only = Only::Open(Some(book.tables[at].code.clone())),
            Act::View(at) => {
                let table = &book.tables[at];
                let title = texts::names::english(&table.code).unwrap_or(&table.title);
                editor.toast(Weight::Info, format!("Levels and the running game are in {title} now"));
                // The book is out of its place while the table is drawn.
                Texts::show(editor, &table.code);
            }
            Act::Font(at, font) => texts::set_font(editor, book, at, font.as_deref()),
            Act::File(at) => {
                editor.show_in_files = Some(book.tables[at].file.clone());
                editor.request(Request::Panel("files"));
            }
            Act::Right(list) => texts::still_right(editor, book, &list),
            Act::Plural(keys, on) => plural(editor, book, &keys, on),
            Act::Go(place) => go(editor, &place),
            Act::Note(key, note) => texts::set_note(editor, book, &key, note),
            Act::Say(text) => editor.toast(Weight::Info, text),
            Act::Table(text) => self.asking.read(editor, book, "what was pasted", &text),
        }
    }
}

/// Gives the originals of `keys` a text for each number, or takes them away.
/// The translations keep what they have, and show what they lack.
fn plural(editor: &mut Editor, book: &Book, keys: &[String], on: bool) {
    let mut sets: Vec<Set> = Vec::new();
    for key in keys {
        for (at, table) in book.tables.iter().enumerate() {
            let new = match table.texts.get(key) {
                Some(Text::One(text)) if on && at == 0 => {
                    Text::Forms(table.forms().iter().map(|form| (*form, text.clone())).collect())
                }
                Some(Text::Forms(forms)) if !on => {
                    let other = forms
                        .get(&ponko::locale::PluralCategory::Other)
                        .or(forms.values().next());
                    Text::One(other.cloned().unwrap_or_default())
                }
                _ => continue,
            };
            sets.push((at, key.clone(), Some(new)));
        }
    }
    let label = if on {
        "A text for each number"
    } else {
        "The same text for every number"
    };
    texts::set(editor, book, &sets, label);
}

/// Shows where a text is used.
fn go(editor: &mut Editor, place: &uses::Place) {
    match place {
        uses::Place::Code(line) => rearrange::open_code(editor, line),
        uses::Place::Asset { name, entity, .. } => {
            let id = entity.as_ref().and_then(|(id, _)| *id);
            editor.request(Request::Show(name.clone(), id));
        }
    }
}
