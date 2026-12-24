//! The texts of the project in all its languages, side by side: what is in
//! the files, what each translation lacks, and changes to them.
//!
//! The files stay as they are, one per language, and only the lines that
//! change are written. What the game doesn't need stands in a file beside
//! them ([`NOTES`]): words for the translator, and which translations are of
//! an older original.

pub mod check;
pub mod csv;
pub mod names;
mod patch;
pub mod uses;

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::SystemTime;

use ponko::locale::{PluralCategory, StringTable, Strings, plural_categories, plural_category};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub use self::check::{Letters, Problem};
use crate::editor::Editor;
use crate::languages::letters;
use crate::log::Level as Weight;
use crate::project::Project;
use crate::rearrange;
use crate::stage::Stage;

/// Beside the languages: what is said about the texts, for people.
pub const NOTES: &str = "notes.json";
const FORMAT: &str = "ponko-text-notes";

/// All plural forms, as the Unicode CLDR lists them.
pub const FORMS: [PluralCategory; 6] = [
    PluralCategory::Zero,
    PluralCategory::One,
    PluralCategory::Two,
    PluralCategory::Few,
    PluralCategory::Many,
    PluralCategory::Other,
];

/// A text, or one for each plural form.
#[derive(Debug, Clone, PartialEq)]
pub enum Text {
    One(String),
    Forms(BTreeMap<PluralCategory, String>),
}

impl Text {
    pub fn read(value: &Value) -> Option<Self> {
        match value {
            Value::String(text) => Some(Self::One(text.clone())),
            Value::Object(forms) => {
                let form = |(name, text): (&String, &Value)| {
                    Some((PluralCategory::from_name(name)?, text.as_str()?.to_string()))
                };
                Some(Self::Forms(forms.iter().filter_map(form).collect()))
            }
            _ => None,
        }
    }

    pub fn value(&self) -> Value {
        match self {
            Self::One(text) => json!(text),
            Self::Forms(forms) => {
                let forms = forms.iter().map(|(form, text)| (form.name().to_string(), json!(text)));
                Value::Object(forms.collect())
            }
        }
    }

    /// Its text, or those of all forms.
    pub fn all(&self) -> impl Iterator<Item = &str> {
        let (one, forms) = match self {
            Self::One(text) => (Some(text.as_str()), None),
            Self::Forms(forms) => (None, Some(forms)),
        };
        one.into_iter()
            .chain(forms.into_iter().flat_map(|f| f.values().map(String::as_str)))
    }

    /// Whether there is nothing in it to show.
    pub fn is_empty(&self) -> bool {
        self.all().all(str::is_empty)
    }

    /// On one line, as a cell shows it.
    pub fn line(&self) -> Cow<'_, str> {
        let line = match self {
            Self::One(text) => Cow::Borrowed(text.as_str()),
            Self::Forms(forms) => {
                let forms: Vec<&str> = forms.values().map(String::as_str).filter(|t| !t.is_empty()).collect();
                Cow::Owned(forms.join("  /  "))
            }
        };
        if line.contains('\n') {
            Cow::Owned(line.replace('\n', " ⏎ "))
        } else {
            line
        }
    }
}

/// The file of one language.
#[derive(Debug, Clone)]
pub struct Table {
    pub file: String,
    /// `en`, `pt-BR`.
    pub code: String,
    /// What its speakers call it.
    pub title: String,
    pub rtl: bool,
    /// The code whose plural rules count.
    pub plural: String,
    pub font: Option<String>,
    pub texts: BTreeMap<String, Text>,
    /// Why the game can't read it.
    pub wrong: Option<String>,
    /// As the game reads it.
    game: Option<StringTable>,
    /// Every letter of its texts.
    letters: BTreeSet<char>,
    stamp: Stamp,
}

type Stamp = Option<(u64, Option<SystemTime>)>;

impl Table {
    fn read(file: &str, bytes: &[u8], stamp: Stamp) -> Self {
        let text = String::from_utf8_lossy(bytes);
        let whole = serde_json::from_str::<Value>(&text).unwrap_or_default();
        let own = |key: &str| whole[key].as_str().filter(|s| !s.is_empty()).map(str::to_string);
        let title = file.rsplit('/').next().unwrap_or(file);
        let code = own("language").unwrap_or_else(|| title.trim_end_matches(".json").to_string());
        // As the game reads it, so that it says the same of it.
        let game = StringTable::from_json(&text);
        let texts = whole["strings"].as_object();
        let texts = texts
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), Text::read(v)?)));
        let texts: BTreeMap<String, Text> = texts.collect();
        Self {
            file: file.to_string(),
            title: own("name").unwrap_or_else(|| code.clone()),
            rtl: game.as_ref().is_ok_and(StringTable::is_rtl),
            plural: own("plural").unwrap_or_else(|| code.clone()),
            font: own("font"),
            letters: texts.values().flat_map(Text::all).flat_map(letters).collect(),
            texts,
            wrong: game.as_ref().err().map(|e| e.to_string()),
            game: game.ok(),
            code,
            stamp,
        }
    }

    pub fn forms(&self) -> &'static [PluralCategory] {
        plural_categories(&self.plural)
    }

    pub fn text(&self, key: &str) -> Option<&Text> {
        self.texts.get(key).filter(|text| !text.is_empty())
    }
}

/// Numbers that take `form` in the language `plural`: `2, 3, 4 …`.
pub fn examples(plural: &str, form: PluralCategory) -> String {
    let whole = (0..=200u32).map(f64::from);
    let some = whole.chain([1.5, 0.5]).filter(|n| plural_category(plural, *n) == form);
    let some: Vec<f64> = some.take(4).collect();
    let more = if some.len() > 3 { " …" } else { "" };
    let some: Vec<String> = some.iter().take(3).map(ToString::to_string).collect();
    format!("{}{more}", some.join(", "))
}

/// What is said about one key, for translators.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Note {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// An image of the project that shows where it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl Note {
    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.picture.is_none() && self.rest.is_empty()
    }
}

/// The file beside the languages.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Notes {
    notes: BTreeMap<String, Note>,
    /// By language: the original a translation was made of, where that has
    /// changed since.
    outdated: BTreeMap<String, BTreeMap<String, Value>>,
    /// The original as it was last, to notice changes that weren't made
    /// here.
    originals: BTreeMap<String, Value>,
    #[serde(flatten)]
    rest: Map<String, Value>,
}

/// How a text is in one language.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub missing: bool,
    /// The original it was made of, if that is another now.
    pub outdated: Option<Value>,
    pub problems: Vec<Problem>,
}

impl State {
    /// Whether somebody has to do something about it.
    pub fn is_open(&self) -> bool {
        self.missing || self.outdated.is_some() || !self.problems.is_empty()
    }
}

/// A folder with languages, as it is on the disk.
#[derive(Default)]
pub struct Book {
    pub folder: String,
    /// The original first.
    pub tables: Vec<Table>,
    /// Every key that one of them has.
    pub keys: Vec<String>,
    /// For each key, in the order of the tables.
    pub states: Vec<Vec<State>>,
    /// How many texts of each table are there and right.
    pub done: Vec<usize>,
    pub open: usize,
    notes: Notes,
    notes_stamp: Stamp,
    wrong_notes: Option<String>,
    revision: Option<u64>,
    letters: Letters,
    /// Counts up with every change.
    pub version: u64,
}

/// The folders that have languages in them, `lang` first.
pub fn folders(project: &Project) -> Vec<String> {
    let files = project.assets.iter().map(|asset| asset.name.as_str());
    let files = files.filter(|name| project.index.facts(name).is_some_and(|f| f.language));
    let mut all: Vec<String> = files.map(|name| folder_of(name).to_string()).collect();
    all.sort_by_key(|folder| (folder != "lang", folder.clone()));
    all.dedup();
    all
}

pub fn folder_of(name: &str) -> &str {
    name.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The languages the project file lists; the first is the one the game
/// starts in, and whose texts are shown for those that are missing.
pub fn listed(project: &Project) -> Vec<String> {
    let file = crate::project::project_file(&project.assets_folder());
    file.and_then(|(file, _)| file.languages).unwrap_or_default()
}

impl Book {
    /// Looks at the files of `folder` again, if some of the project changed.
    pub fn look(&mut self, project: &Project, folder: &str) {
        if self.folder != folder {
            *self = Self {
                folder: folder.to_string(),
                version: self.version + 1,
                ..Self::default()
            };
        }
        if self.revision == Some(project.revision) {
            return;
        }
        self.revision = Some(project.revision);
        let stamp = |name: &str| project.asset(name).map(|a| (a.size, a.changed));
        let is = |name: &str| folder_of(name) == folder && project.index.facts(name).is_some_and(|f| f.language);
        let files: Vec<&str> = project
            .assets
            .iter()
            .map(|a| a.name.as_str())
            .filter(|n| is(n))
            .collect();
        let mut old: HashMap<String, Table> = self.tables.drain(..).map(|t| (t.file.clone(), t)).collect();
        let mut changed = old.len() != files.len();
        for file in files {
            let now = stamp(file);
            let known = old.remove(file).filter(|t| t.stamp == now);
            let table = known.or_else(|| {
                changed = true;
                Some(Table::read(file, &std::fs::read(project.file(file)).ok()?, now))
            });
            self.tables.extend(table);
        }
        let listed = listed(project);
        let rank = |code: &str| {
            let at = listed.iter().position(|l| l == code);
            (at.unwrap_or(usize::MAX), code != "en", code.to_string())
        };
        let order = |t: &Self| t.tables.iter().map(|t| t.code.clone()).collect::<Vec<_>>();
        let before = order(self);
        self.tables.sort_by_key(|t| rank(&t.code));
        changed |= before != order(self);
        let notes = self.notes_file();
        let now = stamp(&notes);
        if self.notes_stamp != now {
            self.notes_stamp = now;
            changed = true;
            let read = now.map(|_| std::fs::read(project.file(&notes)).map_err(|e| e.to_string()));
            let read = read.map(|bytes| serde_json::from_slice(&bytes?).map_err(|e| e.to_string()));
            (self.notes, self.wrong_notes) = match read {
                None => (Notes::default(), None),
                Some(Ok(notes)) => (notes, None),
                Some(Err(why)) => (Notes::default(), Some(why)),
            };
        }
        // Another font may have come.
        if self.letters.look(project, &self.tables) || changed {
            self.check();
        }
    }

    pub fn notes_file(&self) -> String {
        if self.folder.is_empty() {
            NOTES.into()
        } else {
            format!("{}/{NOTES}", self.folder)
        }
    }

    fn check(&mut self) {
        self.version += 1;
        let mut keys: Vec<&String> = self.tables.iter().flat_map(|t| t.texts.keys()).collect();
        // Not the unstable one: this one is quick with parts in order.
        keys.sort();
        keys.dedup();
        self.keys = keys.into_iter().cloned().collect();
        self.done = vec![0; self.tables.len()];
        self.open = 0;
        self.states = Vec::with_capacity(self.keys.len());
        // The tables are in the order of the keys as well, so nothing has to
        // be looked up.
        let mut texts: Vec<_> = self.tables.iter().map(|t| t.texts.iter().peekable()).collect();
        for key in &self.keys {
            let mut original = None;
            let mut older = None;
            let mut states = Vec::with_capacity(self.tables.len());
            for (at, (table, texts)) in self.tables.iter().zip(&mut texts).enumerate() {
                let own = texts.next_if(|(k, _)| *k == key).map(|(_, text)| text);
                let text = own.filter(|text| !text.is_empty());
                if at == 0 {
                    original = text;
                    let was = self.notes.originals.get(key);
                    older = was.filter(|was| own.map(Text::value).as_ref() != Some(*was));
                }
                let marks = self.notes.outdated.get(&table.code);
                states.push(match text {
                    None => State {
                        missing: true,
                        ..State::default()
                    },
                    Some(text) => State {
                        missing: false,
                        // The older original it is of.
                        outdated: marks
                            .and_then(|keys| keys.get(key))
                            .or(older)
                            .filter(|_| at > 0)
                            .cloned(),
                        problems: check::problems(table, text, original.filter(|_| at > 0), self.letters.lacks(at)),
                    },
                });
            }
            for (done, state) in self.done.iter_mut().zip(&states) {
                *done += usize::from(!state.is_open());
            }
            self.open += usize::from(states.iter().any(State::is_open));
            self.states.push(states);
        }
    }

    fn original(&self, key: &str) -> Option<Value> {
        Some(self.tables.first()?.texts.get(key)?.value())
    }

    pub fn note(&self, key: &str) -> Option<&Note> {
        self.notes.notes.get(key)
    }

    /// Where `key` is among the keys.
    pub fn row(&self, key: &str) -> Option<usize> {
        self.keys.binary_search_by(|k| k.as_str().cmp(key)).ok()
    }

    pub fn state_of(&self, key: &str, at: usize) -> Option<&State> {
        self.states.get(self.row(key)?)?.get(at)
    }

    /// The letters that no font of table `at` has, of all its texts.
    pub fn lacks(&self, at: usize) -> &std::collections::BTreeSet<char> {
        self.letters.lacks(at)
    }
}

/// One text that changes: which table, its key, and the text, if there
/// shall be one.
pub type Set = (usize, String, Option<Text>);

/// Files that are written in one step.
type Files = Vec<(String, Option<Vec<u8>>)>;

/// Changes to the files of a [`Book`] that are written as one step.
struct Change<'b> {
    book: &'b Book,
    project: &'b Project,
    sets: BTreeMap<usize, BTreeMap<String, Option<Value>>>,
    notes: Notes,
}

impl<'b> Change<'b> {
    fn new(book: &'b Book, project: &'b Project) -> Result<Self, String> {
        if let Some(why) = &book.wrong_notes {
            return Err(format!("{} has a mistake: {why}", book.notes_file()));
        }
        let mut change = Self {
            book,
            project,
            sets: BTreeMap::new(),
            notes: book.notes.clone(),
        };
        // What changed outside is written down as what it is before more
        // comes to it.
        let old: Vec<(String, Value)> = std::mem::take(&mut change.notes.originals).into_iter().collect();
        for (key, was) in old {
            if book.original(&key).as_ref().is_some_and(|now| *now != was) {
                change.is_older(&key, &was);
            }
        }
        let original = book.tables.first().into_iter().flat_map(|t| &t.texts);
        change.notes.originals = original.map(|(key, text)| (key.clone(), text.value())).collect();
        Ok(change)
    }

    /// The translations of `key` were made of `was`, which is another now.
    fn is_older(&mut self, key: &str, was: &Value) {
        for table in self.book.tables.iter().skip(1).filter(|t| t.text(key).is_some()) {
            let marks = self.notes.outdated.entry(table.code.clone()).or_default();
            marks.entry(key.to_string()).or_insert_with(|| was.clone());
        }
    }

    fn set(&mut self, (at, key, text): &Set) {
        let value = text.as_ref().map(Text::value);
        let table = &self.book.tables[*at];
        if *at > 0 {
            self.is_right(&table.code, key);
        } else {
            let was = table.text(key).map(Text::value);
            if let (Some(was), Some(now)) = (&was, &value)
                && was != now
            {
                self.is_older(key, was);
                // Back to what they were made of.
                for marks in self.notes.outdated.values_mut() {
                    marks.retain(|k, of| k != key || of != now);
                }
            }
            match &value {
                Some(value) => drop(self.notes.originals.insert(key.clone(), value.clone())),
                None => drop(self.notes.originals.remove(key)),
            }
        }
        self.sets.entry(*at).or_default().insert(key.clone(), value);
    }

    fn is_right(&mut self, code: &str, key: &str) {
        if let Some(marks) = self.notes.outdated.get_mut(code) {
            marks.remove(key);
        }
    }

    /// What is written. The notes are only made once there is something in
    /// them that can't be found in the languages.
    fn files(mut self) -> Result<Files, String> {
        let mut files = Files::new();
        for (at, sets) in &self.sets {
            let file = &self.book.tables[*at].file;
            let text = std::fs::read_to_string(self.project.file(file)).map_err(|e| format!("{file}: {e}"))?;
            let new = patch::patch(&text, "strings", sets).map_err(|e| format!("{file}: {e}"))?;
            if new != text {
                files.push((file.clone(), Some(new.into_bytes())));
            }
        }
        self.notes.outdated.retain(|_, marks| !marks.is_empty());
        self.notes.notes.retain(|_, note| !note.is_empty());
        let file = self.book.notes_file();
        let there = self.project.file(&file).exists();
        let text = notes_text(&self.notes);
        let old = std::fs::read_to_string(self.project.file(&file)).unwrap_or_default();
        if (there || self.book.tables.len() > 1 || !self.notes.notes.is_empty()) && old != text {
            files.push((file, Some(text.into_bytes())));
        }
        Ok(files)
    }
}

/// A line for each entry, sorted: two people who change two texts change two
/// lines.
fn notes_text(notes: &Notes) -> String {
    let mut whole = json!({ "format": FORMAT, "version": 1 });
    if let (Value::Object(whole), Ok(Value::Object(notes))) = (&mut whole, serde_json::to_value(notes)) {
        whole.extend(notes);
    }
    serde_json::to_string_pretty(&whole).unwrap_or_default() + "\n"
}

/// Writes `sets` as one step to undo.
pub fn set(editor: &mut Editor, book: &Book, sets: &[Set], label: impl Into<String>) {
    change(editor, book, label, |change| {
        for set in sets {
            change.set(set);
        }
        Ok(())
    });
}

fn change(
    editor: &mut Editor,
    book: &Book,
    label: impl Into<String>,
    fill: impl FnOnce(&mut Change<'_>) -> Result<(), String>,
) {
    let Some(project) = &editor.project else { return };
    let files = Change::new(book, project).and_then(|mut change| {
        fill(&mut change)?;
        change.files()
    });
    match files {
        Ok(files) if files.is_empty() => {}
        Ok(files) => rearrange::write_files(editor, files, label.into()),
        Err(why) => editor.toast(Weight::Error, format!("Nothing was changed. {why}")),
    }
}

/// The translations are right for the original as it is now.
pub fn still_right(editor: &mut Editor, book: &Book, texts: &[(usize, String)]) {
    change(editor, book, "Translations looked at", |change| {
        for (at, key) in texts {
            let code = change.book.tables[*at].code.clone();
            change.is_right(&code, key);
        }
        Ok(())
    });
}

/// Sets what is said to the translators about `key`.
pub fn set_note(editor: &mut Editor, book: &Book, key: &str, note: Note) {
    change(editor, book, format!("Note about {key}"), |change| {
        change.notes.notes.insert(key.to_string(), note);
        Ok(())
    });
}

/// Takes `keys` out of all languages.
pub fn remove(editor: &mut Editor, book: &Book, keys: &[String]) {
    let label = match keys {
        [key] => format!("Delete {key}"),
        _ => format!("Delete {} texts", keys.len()),
    };
    change(editor, book, label, |change| {
        for key in keys {
            for (at, table) in book.tables.iter().enumerate() {
                if table.texts.contains_key(key) {
                    change.set(&(at, key.clone(), None));
                }
            }
            change.notes.notes.remove(key);
        }
        Ok(())
    });
}

/// Calls `old` something else in all languages, and in the levels, prefabs
/// and menus that name it.
pub fn rename(editor: &mut Editor, book: &Book, old: &str, new: &str) {
    let Some(project) = &editor.project else { return };
    let files = Change::new(book, project).and_then(|mut change| {
        for (at, table) in book.tables.iter().enumerate() {
            if let Some(text) = table.texts.get(old) {
                let sets = change.sets.entry(at).or_default();
                sets.insert(old.to_string(), None);
                sets.insert(new.to_string(), Some(text.value()));
            }
        }
        let notes = &mut change.notes;
        if let Some(note) = notes.notes.remove(old) {
            notes.notes.insert(new.to_string(), note);
        }
        for map in notes.outdated.values_mut().chain([&mut notes.originals]) {
            if let Some(value) = map.remove(old) {
                map.insert(new.to_string(), value);
            }
        }
        change.files()
    });
    match files {
        Ok(files) => {
            let mut follow = uses::follow(editor, &book.folder, old, new);
            follow.extend(files);
            rearrange::write_files(editor, follow, format!("{old} is {new} now"));
        }
        Err(why) => editor.toast(Weight::Error, format!("Nothing was changed. {why}")),
    }
}

/// Whether `text` begins with letters that are read from the right.
pub fn is_from_right(text: &str) -> bool {
    text.chars().find(|c| c.is_alphabetic()).is_some_and(from_right)
}

/// Whether some of its letters are read from the right, which only the
/// engine can write.
pub fn has_from_right(text: &str) -> bool {
    text.chars().any(from_right)
}

/// One line with its words in the order they are seen in, for the editor's
/// own letters: those know how to join, but not that Arabic goes on to the
/// left.
pub fn in_order(line: &str) -> Cow<'_, str> {
    if !is_from_right(line) {
        return line.into();
    }
    let mut words: Vec<&str> = line.split(' ').rev().collect();
    // Words from the left keep their own order among each other.
    let from_left = |word: &&str| !has_from_right(word) && word.chars().any(char::is_alphanumeric);
    for run in words.chunk_by_mut(|a, b| from_left(a) && from_left(b)) {
        if from_left(&run[0]) {
            run.reverse();
        }
    }
    words.join(" ").into()
}

fn from_right(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{fefc}')
}

/// The languages of the open project, and which of them the levels show.
#[derive(Default)]
pub struct Texts {
    pub book: Book,
    pub uses: uses::Search,
    /// The folder somebody chose, if there are several.
    folder: Option<String>,
    /// The code of the language that levels show; the original if none was
    /// chosen, or it is gone.
    language: String,
    /// The text that the panel is to show next: its key, and the language.
    pub go: Option<(String, usize)>,
    /// A key that a field of the inspector is to have instead of its text:
    /// the component, the path in it, and the key.
    pub keys: RefCell<Option<(String, String, String)>>,
}

impl Texts {
    /// Looks at the languages again, if some of the project changed.
    pub fn look(&mut self, project: &Project) {
        if self.book.revision == Some(project.revision) && self.folder.as_deref().is_none_or(|f| f == self.book.folder)
        {
            return;
        }
        let all = folders(project);
        let chosen = self.folder.as_ref().filter(|folder| all.contains(folder));
        let folder = chosen.or(all.first()).cloned().unwrap_or_else(|| "lang".into());
        self.book.look(project, &folder);
    }

    pub fn choose(&mut self, folder: String) {
        self.folder = Some(folder);
    }

    /// The code of the language that levels show.
    pub fn language(&self) -> &str {
        let there = |code: &str| [Strings::PSEUDO, Strings::PSEUDO_RTL].contains(&code) || self.at(code).is_some();
        if there(&self.language) {
            return &self.language;
        }
        self.book.tables.first().map_or("", |t| t.code.as_str())
    }

    fn at(&self, code: &str) -> Option<usize> {
        self.book.tables.iter().position(|t| t.code == code)
    }

    /// Has the levels show the language `code`, and the running game too.
    pub fn show(editor: &mut Editor, code: &str) {
        editor.texts.language = code.to_string();
        if editor.running.is_live() {
            let player = editor.running.player;
            editor
                .runner
                .call(player, "texts.language", json!({ "language": code }));
        }
    }

    /// What `text` says in the language that is shown, if it is a key.
    pub fn said(&self, text: &str) -> Option<Cow<'_, str>> {
        let row = self.book.row(text)?;
        let at = self.at(self.language()).unwrap_or(0);
        let own = |at: usize| self.book.tables[at].text(&self.book.keys[row]);
        own(at).or_else(|| own(0)).map(Text::line)
    }

    /// The key that the text at `path` of `component` became.
    pub fn new_key(&self, component: &str, path: &str) -> Option<String> {
        let is = |(c, p, _): &mut (String, String, String)| c == component && p == path;
        self.keys.borrow_mut().take_if(is).map(|(.., key)| key)
    }

    /// The texts as a game has them while it speaks `code`, and the file of
    /// that language's font.
    pub fn strings(&self, code: &str) -> (Strings, Option<&str>) {
        let mut strings = Strings::default();
        for table in self.book.tables.iter().filter_map(|t| t.game.clone()) {
            strings.insert(table);
        }
        strings.set_language(code);
        let font = self.at(code).and_then(|at| self.book.tables[at].font.as_deref());
        (strings, font)
    }

    /// The text of `key` in language `code`, not of another in its place.
    pub fn text(&self, code: &str, key: &str) -> Option<String> {
        match self.book.tables[self.at(code)?].text(key)? {
            Text::One(text) => Some(text.clone()),
            Text::Forms(_) => None,
        }
    }

    /// Writes the text of `key` in the language that is shown, or in the
    /// original while a test is.
    pub fn write(editor: &mut Editor, key: &str, text: &str) {
        let at = editor.texts.at(editor.texts.language()).unwrap_or(0);
        if editor.texts.book.tables.is_empty() {
            return;
        }
        let book = std::mem::take(&mut editor.texts.book);
        let text = Some(Text::One(text.to_string()));
        set(editor, &book, &[(at, key.to_string(), text)], format!("Write {key}"));
        editor.texts.book = book;
    }

    /// Gives the languages to the drawn world, if it hasn't got them as they
    /// are now.
    pub fn speak(&self, stage: &mut Stage) {
        let now = (self.book.version, self.language().to_string());
        if stage.speaks.as_ref() == Some(&now) || (stage.speaks.is_none() && self.book.tables.is_empty()) {
            return;
        }
        let (strings, font) = self.strings(&now.1);
        stage.speak(strings, font);
        stage.speaks = Some(now);
    }
}

/// The start of a language file.
pub fn new_file(code: &str) -> String {
    let name = names::own(code).unwrap_or(code);
    format!(
        "{{\n  \"language\": {},\n  \"name\": {},\n  \"strings\": {{}}\n}}\n",
        json!(code),
        json!(name)
    )
}

/// The project file with the language `code` in its list, if it has a list
/// or the folder is the one that lists are about.
fn listed_too(project: &Project, folder: &str, code: &str) -> Option<(String, Option<Vec<u8>>)> {
    let name = "project.json";
    let text = std::fs::read_to_string(project.file(name))
        .ok()
        .filter(|_| folder == "lang")?;
    let mut all = listed(project);
    if all.iter().any(|l| l == code) {
        return None;
    }
    if all.is_empty() {
        // Those that are there, the original first.
        let there = folders(project).contains(&folder.to_string());
        let mut book = Book::default();
        if there {
            book.look(project, folder);
        }
        all = book.tables.iter().map(|t| t.code.clone()).collect();
    }
    all.push(code.to_string());
    let text = patch::set(&text, "languages", json!(all)).ok()?;
    Some((name.to_string(), Some(text.into_bytes())))
}

/// Adds the language `code`, without a text yet.
pub fn add_language(editor: &mut Editor, folder: &str, code: &str) {
    let Some(project) = &editor.project else { return };
    let name = if folder.is_empty() {
        format!("{code}.json")
    } else {
        format!("{folder}/{code}.json")
    };
    if project.file(&name).exists() {
        return editor.toast(Weight::Error, format!("{name} is there already"));
    }
    let mut files = vec![(name, Some(new_file(code).into_bytes()))];
    files.extend(listed_too(project, folder, code));
    let title = names::english(code).unwrap_or(code);
    rearrange::write_files(editor, files, format!("{title} is a language now"));
}

/// Makes `text` one that can be translated; its key. A text that is there
/// already is used again.
pub fn translate(editor: &mut Editor, text: &str, wish: &str) -> Option<String> {
    translate_all(editor, &[(text.to_string(), wish.to_string())])?.pop()
}

/// The same for several at once, each with the key it would like: their
/// keys, in order.
pub fn translate_all(editor: &mut Editor, texts: &[(String, String)]) -> Option<Vec<String>> {
    let project = editor.project.as_ref()?;
    editor.texts.look(project);
    let book = &editor.texts.book;
    let mut new: BTreeMap<String, String> = BTreeMap::new();
    let mut keys = Vec::new();
    for (text, wish) in texts {
        let is = |key: &&String| book.tables.first().and_then(|t| t.text(key)) == Some(&Text::One(text.clone()));
        let made = || new.iter().find(|(_, own)| *own == text).map(|(key, _)| key);
        if let Some(key) = book.keys.iter().find(is).or_else(made) {
            keys.push(key.clone());
            continue;
        }
        let free = |key: &String| book.row(key).is_none() && !new.contains_key(key);
        let mut names = std::iter::once(wish.clone()).chain((2..).map(|n| format!("{wish}_{n}")));
        let key = names.find(free)?;
        new.insert(key.clone(), text.clone());
        keys.push(key);
    }
    let label = match new.first_key_value() {
        None => return Some(keys),
        Some((key, _)) if new.len() == 1 => format!("{key} can be translated now"),
        Some(_) => format!("{} texts can be translated now", new.len()),
    };
    if book.tables.is_empty() {
        let sets = new.into_iter().map(|(key, text)| (key, Some(json!(text)))).collect();
        let file = patch::patch(&new_file("en"), "strings", &sets).ok()?;
        let mut files = vec![("lang/en.json".to_string(), Some(file.into_bytes()))];
        files.extend(listed_too(project, "lang", "en"));
        rearrange::write_files(editor, files, label);
    } else {
        let sets: Vec<_> = new
            .into_iter()
            .map(|(key, text)| (0, key, Some(Text::One(text))))
            .collect();
        let book = std::mem::take(&mut editor.texts.book);
        set(editor, &book, &sets, label);
        editor.texts.book = book;
    }
    let project = editor.project.as_ref()?;
    editor.texts.look(project);
    // Not if the file couldn't be written.
    keys.iter()
        .all(|key| editor.texts.book.row(key).is_some())
        .then_some(keys)
}

/// `Shop Sign (2)` as a part of a key: `shop_sign_2`.
pub fn part(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().take(40) {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_end_matches('_').to_string()
}

/// Sets the font of a language, or takes it away.
pub fn set_font(editor: &mut Editor, book: &Book, at: usize, font: Option<&str>) {
    let Some(project) = &editor.project else { return };
    let table = &book.tables[at];
    let new = std::fs::read_to_string(project.file(&table.file)).map_err(|e| e.to_string());
    let new = new.and_then(|text| match font {
        Some(font) => patch::set(&text, "font", json!(font)),
        None => patch::unset(&text, "font"),
    });
    match new {
        Ok(text) => {
            let label = format!("The font of {}", table.title);
            rearrange::write_files(editor, vec![(table.file.clone(), Some(text.into_bytes()))], label);
        }
        Err(why) => editor.toast(Weight::Error, format!("Nothing was changed. {}: {why}", table.file)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_from_the_right_are_turned_and_those_from_the_left_among_them_stay() {
        assert_eq!(in_order("Play now"), "Play now");
        assert_eq!(in_order("اب Coin Dash جد"), "جد Coin Dash اب");
    }
}
