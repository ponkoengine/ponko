//! Localization: string tables, arguments, plural rules and switching the
//! language while the game runs.
//!
//! See [Localization](https://ponko.dev/guide/localization.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `localization.md`. Game: Coin Dash, packaged and
//! played by the list of checks (recorded on macOS). Tests: `tests/locale.rs`,
//! `tests/coin_dash_languages.rs`. Platforms: Linux, macOS and Windows, headless (the workspace
//! tests in the list of checks). Graphics: not involved. Missing: a run on Linux and Windows
//! recorded under `check-results/` for this release (#500, #528); the level is tested until it
//! lands (#474).
//!
//! **What lives here.** [`Strings`], a resource holding one [`StringTable`]
//! per language: keyed lookup ([`Strings::get`]), arguments and plural forms
//! ([`Strings::format`]), the current language and a font per language, a
//! report of the keys a language lacks ([`Strings::missing`]) and two
//! pseudo-locales for testing layouts ([`Strings::PSEUDO`],
//! [`Strings::PSEUDO_RTL`]).
//!
//! **When to call it.** Load the tables in setup with
//! [`Assets::load_strings`](crate::assets::Assets::load_strings): with hot
//! reload on, an edited table is applied again while the game runs. Change
//! the language from any system with [`Strings::set_language`]. Retained UI
//! nodes that hold a key ([`Ui::set_text_key`](crate::ui::Ui::set_text_key),
//! [`UiBuilder::text_key`](crate::ui::UiBuilder::text_key)) show the new
//! language's text and font from the next frame on; text drawn with
//! `draw_text` reads [`Strings::get`] when it is drawn, so it follows by itself.
//!
//! **What it needs.** Nothing: tables are plain data, so tests check them
//! headless.
//!
//! A table is a JSON file:
//!
//! ```json
//! {
//!   "language": "en",
//!   "name": "English",
//!   "strings": {
//!     "menu.play": "Play",
//!     "hud.time": "Time {seconds:1} s",
//!     "hud.coins": { "one": "{count} coin", "other": "{count} coins" }
//!   }
//! }
//! ```
//!
//! - `language` (required) is the language's code (`"en"`, `"pt-BR"`,
//!   `"ar"`); `name` is what a language menu shows (default: the code).
//! - `strings` maps keys to text. A value that is an object holds plural
//!   forms by [`PluralCategory`] name (`zero`, `one`, `two`, `few`, `many`,
//!   `other`); the `count` argument picks one with the language's rules.
//! - `{name}` in a text is replaced by the argument `name`; `{name:2}` shows a
//!   number with two decimals (at most 20: a placeholder that asks for more
//!   gets 20); `{{` and `}}` are literal braces.
//! - Optional: `direction` (`"rtl"` or `"ltr"`, default from the language
//!   code), `plural` (the code whose plural rules apply, default the
//!   language's own), `decimal` and `group` (the decimal and thousands
//!   separators, default `"."` and none), `digits` (ten characters for 0 to
//!   9, for example `"٠١٢٣٤٥٦٧٨٩"`) and `font` (a font file in `assets/`,
//!   loaded by the engine and used for this language's UI text; characters
//!   it lacks come from the built-in font).
//!
//! Or all languages stand in one CSV file, as a spreadsheet writes it, with a
//! column for each:
//!
//! ```csv
//! key,en,de,hr,#where it is
//! @name,English,Deutsch,Hrvatski,
//! menu.play,Play,Spielen,Igraj,the first button
//! hud.coins#one,{count} coin,{count} Münze,{count} novčić,
//! hud.coins#few,,,{count} novčića,
//! hud.coins#other,{count} coins,{count} Münzen,{count} novčića,
//! ```
//!
//! - A plural form is a row of its own, `key#one`; an empty cell is a text
//!   that isn't translated yet.
//! - Rows that begin with `@` say what the JSON file has beside its texts:
//!   `@name`, `@direction`, `@plural`, `@decimal`, `@group`, `@digits`, `@font`.
//! - Columns and rows that begin with `#` are for people.
//!
//! ```
//! use ponko::locale::{Arg, StringTable, Strings};
//!
//! let mut strings = Strings::default();
//! strings.insert(StringTable::from_json(r#"{"language": "en", "strings": {
//!     "coins": {"one": "{count} coin", "other": "{count} coins"}}}"#).unwrap());
//! strings.insert(StringTable::from_json(r#"{"language": "fr", "strings": {
//!     "coins": {"one": "{count} pièce", "other": "{count} pièces"}}}"#).unwrap());
//! assert_eq!(strings.format("coins", &[("count", Arg::from(1))]), "1 coin");
//! strings.set_language("fr");
//! assert_eq!(strings.format("coins", &[("count", Arg::from(0))]), "0 pièce");
//! ```

#![deny(missing_docs)]

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::error::{Error, ErrorKind};
use crate::text::Font;
pub use ponko_base::plural::{PluralCategory, plural_categories, plural_category};

pub(crate) mod engine_words;

/// An argument of [`Strings::format`]: text, a whole number or a number with
/// decimals. Numbers are written with the language's separators and digits.
///
/// ```
/// use ponko::locale::Arg;
/// assert_eq!(Arg::from(3), Arg::Int(3));
/// assert_eq!(Arg::from("Ada"), Arg::Text("Ada".into()));
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Arg {
    /// Inserted as it is.
    Text(String),
    /// A whole number.
    Int(i64),
    /// A number: as many decimals as the placeholder asks for (`{time:1}`),
    /// or as few as show it exactly.
    Number(f64),
}

impl Arg {
    /// The number this argument holds, if any: the `count` argument picks
    /// the plural form with it.
    fn number(&self) -> Option<f64> {
        match self {
            Arg::Text(_) => None,
            Arg::Int(n) => Some(*n as f64),
            Arg::Number(n) => Some(*n),
        }
    }
}

impl From<&str> for Arg {
    fn from(text: &str) -> Self {
        Arg::Text(text.to_string())
    }
}
impl From<String> for Arg {
    fn from(text: String) -> Self {
        Arg::Text(text)
    }
}
impl From<&String> for Arg {
    fn from(text: &String) -> Self {
        Arg::Text(text.clone())
    }
}
macro_rules! int_arg {
    ($($t:ty),*) => {$(
        impl From<$t> for Arg {
            fn from(n: $t) -> Self {
                Arg::Int(n as i64)
            }
        }
    )*};
}
int_arg!(i8, i16, i32, i64, u8, u16, u32, u64, usize, isize);
impl From<f32> for Arg {
    fn from(n: f32) -> Self {
        Arg::Number(f64::from(n))
    }
}
impl From<f64> for Arg {
    fn from(n: f64) -> Self {
        Arg::Number(n)
    }
}

/// One key's text: plain, or one text per plural form.
#[derive(Debug, Clone, PartialEq)]
enum Entry {
    Text(String),
    Plural(Vec<(PluralCategory, String)>),
}

impl Entry {
    /// The text for `form`, else `other`, else the first.
    fn form(&self, form: PluralCategory) -> &str {
        match self {
            Entry::Text(t) => t,
            Entry::Plural(forms) => forms
                .iter()
                .find(|(c, _)| *c == form)
                .or_else(|| forms.iter().find(|(c, _)| *c == PluralCategory::Other))
                .or(forms.first())
                .map_or("", |(_, t)| t),
        }
    }

    fn texts(&self) -> impl Iterator<Item = &str> {
        let (one, many) = match self {
            Entry::Text(t) => (Some(t.as_str()), &[][..]),
            Entry::Plural(forms) => (None, forms.as_slice()),
        };
        one.into_iter().chain(many.iter().map(|(_, t)| t.as_str()))
    }
}

/// One language's strings, read from a table file (see the [module](self)
/// for the format).
///
/// ```
/// use ponko::locale::StringTable;
/// let table = StringTable::from_json(r#"{"language": "ar", "name": "العربية",
///     "strings": {"menu.play": "العب"}}"#).unwrap();
/// assert_eq!(table.language(), "ar");
/// assert!(table.is_rtl());
/// assert!(table.contains("menu.play"));
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct StringTable {
    language: String,
    name: String,
    rtl: bool,
    plural: String,
    decimal: String,
    group: String,
    digits: Option<[char; 10]>,
    font: Option<String>,
    strings: BTreeMap<String, Entry>,
}

/// Languages written right to left, by code.
const RTL: &[&str] = &["ar", "he", "iw", "fa", "ur", "ps", "sd", "ug", "yi", "dv", "ckb"];

/// What a file says of a language beside its texts.
const FACTS: [&str; 7] = ["name", "direction", "plural", "decimal", "group", "digits", "font"];

/// The most decimals a placeholder (`{time:2}`) shows; one asking for more
/// gets this many. A table is data, and Rust panics formatting more than
/// `u16::MAX`.
const MAX_PLACEHOLDER_DECIMALS: usize = 20;

impl StringTable {
    /// The text for `key`, with its placeholders.
    fn text(&self, key: &str) -> Option<&str> {
        self.strings.get(key).map(|entry| entry.form(PluralCategory::Other))
    }

    /// An empty table for `language`.
    ///
    /// ```
    /// use ponko::locale::StringTable;
    /// let mut table = StringTable::new("de");
    /// table.set("menu.play", "Spielen");
    /// assert_eq!(table.len(), 1);
    /// ```
    #[must_use]
    pub fn new(language: &str) -> Self {
        let base = language.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
        StringTable {
            language: language.to_string(),
            name: language.to_string(),
            rtl: RTL.contains(&base.as_str()),
            plural: language.to_string(),
            decimal: ".".to_string(),
            group: String::new(),
            digits: None,
            font: None,
            strings: BTreeMap::new(),
        }
    }

    /// Reads a table file's text.
    ///
    /// ```
    /// use ponko::locale::StringTable;
    /// let table = StringTable::from_json(r#"{"language": "de", "strings": {"play": "Spielen"}}"#).unwrap();
    /// assert_eq!(table.language(), "de");
    /// assert!(table.contains("play"));
    /// // A file without a language is an error.
    /// assert!(StringTable::from_json(r#"{"strings": {}}"#).is_err());
    /// ```
    ///
    /// # Errors
    /// [`ErrorKind::Decode`] if it isn't JSON, has no `language`, or a value
    /// is neither text nor an object of plural forms named by
    /// [`PluralCategory`] (the message names the key).
    pub fn from_json(text: &str) -> Result<Self, Error> {
        use serde_json::Value;
        let bad = |message: String| Error::new(ErrorKind::Decode, message);
        let value: Value = serde_json::from_str(text)?;
        let Value::Object(top) = value else {
            return Err(bad("a string table is a JSON object".into()));
        };
        let text_field = |name: &str| -> Result<Option<String>, Error> {
            match top.get(name) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.clone())),
                Some(_) => Err(bad(format!("\"{name}\" must be text"))),
            }
        };
        let language = text_field("language")?
            .filter(|l| !l.is_empty())
            .ok_or_else(|| bad("a string table needs \"language\", its language code".into()))?;
        let mut table = StringTable::new(&language);
        for name in FACTS {
            if let Some(text) = text_field(name)? {
                table.set_fact(name, text).map_err(bad)?;
            }
        }
        match top.get("strings") {
            None | Some(Value::Null) => {}
            Some(Value::Object(strings)) => {
                for (key, value) in strings {
                    let entry = match value {
                        Value::String(s) => Entry::Text(s.clone()),
                        Value::Object(forms) => {
                            let mut list = Vec::with_capacity(forms.len());
                            for (form, text) in forms {
                                let category = PluralCategory::from_name(form).ok_or_else(|| {
                                    bad(format!(
                                        "\"{key}\": \"{form}\" is not a plural form (zero, one, two, few, many, other)"
                                    ))
                                })?;
                                let Value::String(text) = text else {
                                    return Err(bad(format!("\"{key}\".\"{form}\" must be text")));
                                };
                                list.push((category, text.clone()));
                            }
                            list.sort_by_key(|(c, _)| *c);
                            Entry::Plural(list)
                        }
                        _ => return Err(bad(format!("\"{key}\" must be text or an object of plural forms"))),
                    };
                    table.strings.insert(key.clone(), entry);
                }
            }
            Some(_) => return Err(bad("\"strings\" must be an object of keys".into())),
        }
        Ok(table)
    }

    /// Takes over what a file says of the language itself.
    fn set_fact(&mut self, name: &str, text: String) -> Result<(), String> {
        match name {
            "name" => self.name = text,
            "direction" => {
                self.rtl = match text.as_str() {
                    "rtl" => true,
                    "ltr" => false,
                    other => return Err(format!("\"direction\" is \"rtl\" or \"ltr\", not \"{other}\"")),
                }
            }
            "plural" => self.plural = text,
            "decimal" => self.decimal = text,
            "group" => self.group = text,
            "digits" => {
                let digits: Vec<char> = text.chars().collect();
                let digits = digits.try_into();
                self.digits = Some(digits.map_err(|_| "\"digits\" holds ten characters, for 0 to 9")?);
            }
            "font" => self.font = Some(text),
            other => return Err(format!("\"{other}\" is none of {}", FACTS.join(", "))),
        }
        Ok(())
    }

    /// Reads a CSV file with a column for each language (see the
    /// [module](self) for the format), in the order of the columns.
    ///
    /// ```
    /// use ponko::locale::StringTable;
    /// let all = StringTable::all_from_csv("key,en,de\nplay,Play,Spielen\ncoins#one,a coin,\n").unwrap();
    /// assert_eq!(all[1].language(), "de");
    /// assert!(all[1].contains("play"));
    /// assert!(!all[1].contains("coins")); // not translated yet
    /// ```
    ///
    /// # Errors
    /// [`ErrorKind::Decode`] with the row and the column: a quote without an
    /// end, a key that is there twice, or a form that isn't a
    /// [`PluralCategory`].
    pub fn all_from_csv(text: &str) -> Result<Vec<Self>, Error> {
        Self::read_csv(text).map_err(|why| Error::new(ErrorKind::Decode, why))
    }

    fn read_csv(text: &str) -> Result<Vec<Self>, String> {
        use ponko_base::csv;
        let all = csv::rows(text, csv::separator(text))?;
        let (names, keys, body) = crate::table::head(&all)?;
        let mut tables: Vec<Self> = Vec::new();
        let mut columns = Vec::new();
        for (at, name) in names.iter().enumerate() {
            if let Some(name) = name.filter(|_| at != keys) {
                columns.push((at, name));
                tables.push(Self::new(name));
            }
        }
        if tables.is_empty() {
            return Err("row 1: it has to name a language after the keys, such as key,en,de".into());
        }
        let mut seen = std::collections::HashMap::new();
        for row in body {
            let key = row.cells.get(keys).map_or("", |cell| cell.text.trim());
            if key.starts_with('#') || row.cells[0].text.trim_start().starts_with('#') {
                continue;
            }
            let number = row.number;
            if key.is_empty() {
                return Err(format!("row {number}: it has no key"));
            }
            if let Some(before) = seen.insert(key, number) {
                return Err(format!("row {number}: \"{key}\" is in row {before} too"));
            }
            let (whole, form) = match key.split_once('#') {
                Some((whole, form)) => {
                    let form = PluralCategory::from_name(form).ok_or_else(|| {
                        format!(
                            "row {number}: \"{form}\" of \"{key}\" is not a plural form \
                             (zero, one, two, few, many, other)"
                        )
                    })?;
                    (whole, Some(form))
                }
                None => (key, None),
            };
            // With and without forms at once, one would hide the other.
            let mixed = match form {
                Some(_) => seen.get(whole),
                None => tables.iter().find_map(|t| match t.strings.get(whole) {
                    Some(Entry::Plural(_)) => Some(&number),
                    _ => None,
                }),
            };
            if mixed.is_some() {
                return Err(format!(
                    "row {number}: \"{whole}\" is there with plural forms and without: name that one {whole}#other"
                ));
            }
            for (table, (at, name)) in tables.iter_mut().zip(&columns) {
                let Some(text) = row.cells.get(*at).map(|c| &c.text).filter(|t| !t.is_empty()) else {
                    continue;
                };
                match (key.strip_prefix('@'), form) {
                    (Some(fact), _) => {
                        let done = table.set_fact(fact, text.clone());
                        done.map_err(|why| format!("row {number}, {name}: {why}"))?;
                    }
                    (None, Some(form)) => table.set_plural(whole, form, text),
                    (None, None) => table.set(whole, text),
                }
            }
        }
        Ok(tables)
    }

    /// The language's code, as the file gives it.
    ///
    /// ```
    /// use ponko::locale::StringTable;
    /// let table = StringTable::new("fr");
    /// assert_eq!(table.language(), "fr");
    /// ```
    #[must_use]
    pub fn language(&self) -> &str {
        &self.language
    }

    /// The language's name for a menu (the file's `name`, or the code).
    ///
    /// ```
    /// use ponko::locale::StringTable;
    /// let table = StringTable::from_json(r#"{"language": "ar", "name": "العربية", "direction": "rtl", "font": "fonts/arabic.ttf",
    ///     "strings": {"play": "العب", "quit": "خروج"}}"#).unwrap();
    /// assert_eq!(table.name(), "العربية");
    /// assert_eq!(StringTable::new("fr").name(), "fr"); // the code, without a name
    /// ```
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether the language is written right to left.
    ///
    /// ```
    /// use ponko::locale::StringTable;
    /// let table = StringTable::from_json(r#"{"language": "ar", "name": "العربية", "direction": "rtl", "font": "fonts/arabic.ttf",
    ///     "strings": {"play": "العب", "quit": "خروج"}}"#).unwrap();
    /// assert!(table.is_rtl());
    /// assert!(!StringTable::new("en").is_rtl());
    /// ```
    #[must_use]
    pub fn is_rtl(&self) -> bool {
        self.rtl
    }

    /// The font file the table names (`font`), if any.
    ///
    /// ```
    /// use ponko::locale::StringTable;
    /// let table = StringTable::from_json(r#"{"language": "ar", "name": "العربية", "direction": "rtl", "font": "fonts/arabic.ttf",
    ///     "strings": {"play": "العب", "quit": "خروج"}}"#).unwrap();
    /// assert_eq!(table.font_path(), Some("fonts/arabic.ttf"));
    /// assert_eq!(StringTable::new("en").font_path(), None);
    /// ```
    #[must_use]
    pub fn font_path(&self) -> Option<&str> {
        self.font.as_deref()
    }

    /// Whether the table has text for `key`.
    ///
    /// ```
    /// use ponko::locale::StringTable;
    /// let table = StringTable::from_json(r#"{"language": "ar", "name": "العربية", "direction": "rtl", "font": "fonts/arabic.ttf",
    ///     "strings": {"play": "العب", "quit": "خروج"}}"#).unwrap();
    /// assert!(table.contains("play") && !table.contains("options"));
    /// ```
    #[must_use]
    pub fn contains(&self, key: &str) -> bool {
        self.strings.contains_key(key)
    }

    /// How many keys the table has.
    ///
    /// ```
    /// use ponko::locale::StringTable;
    /// let table = StringTable::from_json(r#"{"language": "ar", "name": "العربية", "direction": "rtl", "font": "fonts/arabic.ttf",
    ///     "strings": {"play": "العب", "quit": "خروج"}}"#).unwrap();
    /// assert_eq!(table.len(), 2);
    /// ```
    #[must_use]
    pub fn len(&self) -> usize {
        self.strings.len()
    }

    /// Whether the table has no keys.
    ///
    /// ```
    /// use ponko::locale::StringTable;
    /// let mut table = StringTable::new("en");
    /// assert!(table.is_empty());
    /// table.set("play", "Play");
    /// assert!(!table.is_empty());
    /// ```
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }

    /// Collects the table's sorted keys, allocating a vector; see [`Self::iter_keys`].
    ///
    /// ```
    /// use ponko::locale::StringTable;
    /// let mut table = StringTable::new("en");
    /// table.set("quit", "Quit");
    /// table.set("play", "Play");
    /// assert_eq!(table.keys(), ["play", "quit"]);
    /// ```
    #[must_use]
    pub fn keys(&self) -> Vec<&str> {
        self.iter_keys().collect()
    }

    /// The table's keys in sorted order, without allocating: for walking a
    /// table every frame (a debug overlay, a missing-key check).
    ///
    /// ```
    /// use ponko::locale::StringTable;
    /// let mut table = StringTable::new("en");
    /// table.set("quit", "Quit");
    /// table.set("play", "Play");
    /// assert_eq!(table.iter_keys().len(), 2);
    /// assert!(table.iter_keys().eq(["play", "quit"]));
    /// ```
    pub fn iter_keys(&self) -> impl ExactSizeIterator<Item = &str> + '_ {
        self.strings.keys().map(String::as_str)
    }

    /// Sets `key`'s text (one text for every plural form).
    ///
    /// ```
    /// use ponko::locale::StringTable;
    /// let mut table = StringTable::new("en");
    /// table.set("play", "Play");
    /// table.set("play", "Play now"); // replaces it
    /// assert_eq!(table.len(), 1);
    /// ```
    pub fn set(&mut self, key: &str, text: &str) {
        self.strings.insert(key.to_string(), Entry::Text(text.to_string()));
    }

    /// Sets `key`'s text for one plural `form`; a plain text the key had
    /// becomes its `other` form.
    ///
    /// ```
    /// use ponko::locale::{Arg, PluralCategory, StringTable, Strings};
    /// let mut table = StringTable::new("en");
    /// table.set_plural("lives", PluralCategory::One, "{count} life");
    /// table.set_plural("lives", PluralCategory::Other, "{count} lives");
    /// let mut strings = Strings::default();
    /// strings.insert(table);
    /// assert_eq!(strings.format("lives", &[("count", Arg::from(3))]), "3 lives");
    /// ```
    pub fn set_plural(&mut self, key: &str, form: PluralCategory, text: &str) {
        let entry = self
            .strings
            .entry(key.to_string())
            .or_insert_with(|| Entry::Plural(Vec::new()));
        if let Entry::Text(old) = entry {
            *entry = Entry::Plural(vec![(PluralCategory::Other, std::mem::take(old))]);
        }
        let Entry::Plural(forms) = entry else { unreachable!() };
        forms.retain(|(c, _)| *c != form);
        forms.push((form, text.to_string()));
        forms.sort_by_key(|(c, _)| *c);
    }

    /// Writes `value` with the table's separators and digits: `decimals`
    /// digits after the point, or `None` for as few as show it exactly.
    fn write_number(&self, out: &mut String, value: f64, decimals: Option<usize>) {
        self.numerals().write_number(out, value, decimals);
    }

    fn numerals(&self) -> Numerals<'_> {
        Numerals {
            decimal: &self.decimal,
            group: &self.group,
            digits: self.digits,
        }
    }
}

/// How numbers are written: the separators and digits of a table or of a
/// [`NumberStyle`].
#[derive(Clone, Copy)]
struct Numerals<'a> {
    decimal: &'a str,
    group: &'a str,
    digits: Option<[char; 10]>,
}

impl Numerals<'_> {
    /// As [`StringTable::write_number`].
    fn write_number(self, out: &mut String, value: f64, decimals: Option<usize>) {
        match decimals {
            Some(d) => self.localize_digits(out, format_args!("{value:.d$}")),
            None => self.localize_digits(out, format_args!("{value}")),
        }
    }

    /// Copies `plain` (`-1234.5` as Rust writes it) to `out` with the
    /// table's group and decimal separators and digits. It is formatted
    /// twice, once to measure its whole part and once to write it, so no
    /// text is kept in between: filling a number allocates nothing beyond
    /// `out`'s growth.
    fn localize_digits(self, out: &mut String, plain: std::fmt::Arguments<'_>) {
        let mut shape = NumberShape::default();
        let _ = shape.write_fmt(plain);
        let _ = Localized {
            numerals: self,
            out,
            shape,
            at: 0,
            started: false,
            fraction: false,
        }
        .write_fmt(plain);
    }
}

/// A number's whole part as Rust writes it, measured without keeping its
/// text: how many characters, and whether all of them are digits (not
/// `inf` or `NaN`), which is when it gets group separators.
#[derive(Clone, Copy)]
struct NumberShape {
    whole: usize,
    digits: bool,
    started: bool,
    fraction: bool,
}

impl Default for NumberShape {
    fn default() -> Self {
        Self {
            whole: 0,
            digits: true,
            started: false,
            fraction: false,
        }
    }
}

impl std::fmt::Write for NumberShape {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        for c in s.chars() {
            if !std::mem::replace(&mut self.started, true) && c == '-' {
                continue;
            }
            if self.fraction {
                break;
            }
            if c == '.' {
                self.fraction = true;
                continue;
            }
            self.whole += c.len_utf8();
            self.digits &= c.is_ascii_digit();
        }
        Ok(())
    }
}

/// Writes a number into `out` as `numerals` say, as it is formatted.
struct Localized<'a> {
    numerals: Numerals<'a>,
    out: &'a mut String,
    shape: NumberShape,
    /// Characters of the whole part written so far.
    at: usize,
    started: bool,
    fraction: bool,
}

impl std::fmt::Write for Localized<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let table = self.numerals;
        let digit = |c: char| match (table.digits, c.to_digit(10)) {
            (Some(d), Some(n)) => d[n as usize],
            _ => c,
        };
        for c in s.chars() {
            if !std::mem::replace(&mut self.started, true) && c == '-' {
                self.out.push('-');
                continue;
            }
            if self.fraction {
                self.out.push(digit(c));
                continue;
            }
            if c == '.' {
                self.out.push_str(table.decimal);
                self.fraction = true;
                continue;
            }
            let n = self.shape.whole;
            if self.at > 0 && !table.group.is_empty() && (n - self.at).is_multiple_of(3) && self.shape.digits {
                self.out.push_str(table.group);
            }
            self.out.push(digit(c));
            self.at += c.len_utf8();
        }
        Ok(())
    }
}

/// Copies `plain` (`-1234.5` as Rust writes it) to `out` with `decimal`
/// and `group` separators and `digits`.
fn localize_digits(out: &mut String, plain: &str, (decimal, group, digits): (&str, &str, Option<[char; 10]>)) {
    let (sign, rest) = match plain.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", plain),
    };
    let (int, frac) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    out.push_str(sign);
    let digit = |c: char| match (digits, c.to_digit(10)) {
        (Some(d), Some(n)) => d[n as usize],
        _ => c,
    };
    let n = int.len();
    for (at, c) in int.chars().enumerate() {
        if at > 0 && !group.is_empty() && (n - at) % 3 == 0 && int.bytes().all(|b| b.is_ascii_digit()) {
            out.push_str(group);
        }
        out.push(digit(c));
    }
    if let Some(frac) = frac {
        out.push_str(decimal);
        out.extend(frac.chars().map(digit));
    }
}

/// How the current language writes numbers and which way it runs, kept by
/// a retained UI ([`crate::ui::Ui::localize`]) for the numbers its widgets
/// write themselves (a chart's axes).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NumberStyle {
    decimal: String,
    group: String,
    digits: Option<[char; 10]>,
    /// The language is written right to left.
    pub(crate) rtl: bool,
}

impl Default for NumberStyle {
    /// English with no group separator: as [`Strings::number`] writes with
    /// no table.
    fn default() -> Self {
        Self {
            decimal: ".".to_string(),
            group: String::new(),
            digits: None,
            rtl: false,
        }
    }
}

impl NumberStyle {
    /// Writes `value` with `decimals` digits after the point to `out`, as
    /// the language writes it; `plain` is scratch space. Allocates only
    /// while the two strings grow.
    pub(crate) fn write(&self, out: &mut String, plain: &mut String, value: f64, decimals: usize) {
        plain.clear();
        let _ = write!(plain, "{value:.decimals$}");
        // `-0.0` written as `-0`: no sign for zero.
        if plain.starts_with('-') && plain[1..].bytes().all(|b| b == b'0' || b == b'.') {
            plain.remove(0);
        }
        localize_digits(out, plain, (&self.decimal, &self.group, self.digits));
    }

    /// Writes `template`, a text that is in no table, to `out` with its
    /// placeholders filled from `args`, as [`Strings::format`] fills one.
    pub(crate) fn fill<'a>(&self, template: &str, args: impl Fn(&str) -> Option<&'a Arg>, out: &mut String) {
        let numerals = Numerals {
            decimal: &self.decimal,
            group: &self.group,
            digits: self.digits,
        };
        out.clear();
        fill(template, args, numerals, out);
    }
}

/// A gap [`Strings::missing`] found in a language's table.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Missing {
    /// The language whose table has the gap.
    pub language: String,
    /// The key.
    pub key: String,
    /// What is missing.
    pub what: MissingKind,
}

/// What a [`Missing`] lacks.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum MissingKind {
    /// The key: the reference language has it, this language doesn't (the
    /// reference language's text is shown instead).
    Key,
    /// A plural form the language's rules use (`other` is shown instead).
    PluralForm(PluralCategory),
    /// An argument the reference language's text uses and this text doesn't,
    /// such as a `{count}` a translation dropped.
    Argument(String),
    /// Nothing is missing, there is too much: a plural form that the
    /// language's rules never pick, so nobody sees its text.
    UnusedForm(PluralCategory),
}

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.what {
            MissingKind::Key => write!(f, "{}: \"{}\" is missing", self.language, self.key),
            MissingKind::PluralForm(c) => write!(
                f,
                "{}: \"{}\" has no \"{}\" plural form",
                self.language,
                self.key,
                c.name()
            ),
            MissingKind::Argument(a) => write!(f, "{}: \"{}\" doesn't use {{{a}}}", self.language, self.key),
            MissingKind::UnusedForm(c) => write!(
                f,
                "{}: \"{}\" has a \"{}\" plural form, which this language never uses",
                self.language,
                self.key,
                c.name()
            ),
        }
    }
}

/// Unique revisions across every [`Strings`], so a UI that followed one
/// set of tables notices another.
static REVISION: AtomicU64 = AtomicU64::new(1);

fn next_revision() -> u64 {
    REVISION.fetch_add(1, Ordering::Relaxed)
}

/// The game's string tables and its current language: a resource,
/// `ctx.world.resource::<Strings>()` (see the [module](self)).
///
/// The first table inserted is the **reference** language: its keys are
/// the ones every other language should have ([`missing`](Self::missing)),
/// and its text is shown for a key the current language lacks. A key no
/// table has is shown as the key itself, so it is easy to spot.
///
/// ```
/// use ponko::locale::{StringTable, Strings};
/// let mut strings = Strings::default();
/// strings.insert(StringTable::from_json(r#"{"language": "en", "strings": {"play": "Play", "quit": "Quit"}}"#).unwrap());
/// strings.insert(StringTable::from_json(r#"{"language": "de", "strings": {"play": "Spielen"}}"#).unwrap());
/// assert!(strings.set_language("de"));
/// assert_eq!(strings.get("play"), "Spielen");
/// assert_eq!(strings.get("quit"), "Quit"); // from the reference language
/// assert_eq!(strings.get("nope"), "nope");
/// assert_eq!(strings.missing("de").len(), 1);
/// ```
#[derive(Debug, Clone)]
pub struct Strings {
    tables: Vec<StringTable>,
    /// Index of the current language's table, or `None` for no table.
    current: Option<usize>,
    /// The pseudo-locale shown instead of it.
    pseudo: Option<Pseudo>,
    /// Fonts by language, set with `set_font` or loaded from a table's `font`.
    fonts: Vec<(String, Font)>,
    /// Table font files the engine tried to load already (`font` paths).
    pub(crate) fonts_tried: Vec<(String, String)>,
    revision: u64,
}

/// What a pseudo-locale does to the reference language's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pseudo {
    Longer,
    Mirrored,
}

impl Default for Strings {
    fn default() -> Self {
        Strings {
            tables: Vec::new(),
            current: None,
            pseudo: None,
            fonts: Vec::new(),
            fonts_tried: Vec::new(),
            revision: next_revision(),
        }
    }
}

impl Strings {
    /// The pseudo-locale's code: the reference language with its letters
    /// accented and every text a third longer, in brackets
    /// (`"Play"` becomes `"[Ƥļàý··]"`). Switch to it to see, without a
    /// translation, which text isn't localized (it stays plain) and where
    /// longer translations will overflow or be cut (the closing bracket is
    /// missing).
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// strings.insert(StringTable::from_json(r#"{"language": "en", "strings": {"play": "Play {n}"}}"#).unwrap());
    /// strings.set_language(Strings::PSEUDO);
    /// let text = strings.get("play");
    /// assert!(text.starts_with('[') && text.ends_with(']'), "{text}");
    /// assert!(text.contains("{n}"), "placeholders stay: {text}");
    /// assert!(text.chars().count() > "[Play {n}]".len());
    /// ```
    pub const PSEUDO: &'static str = "en-XA";

    /// The other pseudo-locale's code: the reference language written from
    /// right to left, letter by letter, with [`is_rtl`](Self::is_rtl) set.
    /// Switch to it to see without a translation whether menus and texts
    /// turn around for Arabic or Hebrew. It needs the `text-shaping`
    /// feature, as those languages do.
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// strings.insert(StringTable::from_json(r#"{"language": "en", "strings": {"play": "Play {n}"}}"#).unwrap());
    /// strings.set_language(Strings::PSEUDO_RTL);
    /// assert!(strings.is_rtl());
    /// assert!(strings.get("play").contains("{n}"));
    /// ```
    pub const PSEUDO_RTL: &'static str = "ar-XB";

    /// Adds a language's table, or replaces the table of the same language
    /// (a reloaded file). The first table is the reference language and
    /// becomes the current one.
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// let mut en = StringTable::new("en");
    /// en.set("play", "Play");
    /// let mut de = StringTable::new("de");
    /// de.set("play", "Spielen");
    /// strings.insert(en);
    /// strings.insert(de);
    /// assert_eq!(strings.languages(), ["en", "de"]);
    /// // Inserting a language again replaces its table.
    /// strings.insert(StringTable::new("de"));
    /// assert_eq!(strings.languages().len(), 2);
    /// ```
    pub fn insert(&mut self, table: StringTable) {
        match self.tables.iter().position(|t| t.language == table.language) {
            Some(at) => {
                // A different font file is loaded again.
                if self.tables[at].font != table.font {
                    self.fonts_tried.retain(|(l, _)| *l != table.language);
                }
                self.tables[at] = table;
            }
            None => {
                self.tables.push(table);
                if self.tables.len() == 1 && self.pseudo.is_none() {
                    self.current = Some(0);
                }
            }
        }
        self.revision = next_revision();
    }

    /// The languages with a table, reference first: their codes, for a
    /// language menu ([`table`](Self::table) has their names). The
    /// pseudo-locale isn't listed. Allocates; see [`Self::iter_languages`].
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// let mut en = StringTable::new("en");
    /// en.set("play", "Play");
    /// let mut de = StringTable::new("de");
    /// de.set("play", "Spielen");
    /// strings.insert(en);
    /// strings.insert(de);
    /// assert_eq!(strings.languages(), ["en", "de"]);
    /// ```
    #[must_use]
    pub fn languages(&self) -> Vec<&str> {
        self.iter_languages().collect()
    }

    /// Language codes, reference first, without allocating; the pseudo-locale
    /// isn't listed. [`languages`](Self::languages) collects them.
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// strings.insert(StringTable::new("en"));
    /// strings.insert(StringTable::new("de"));
    /// assert!(strings.iter_languages().eq(["en", "de"]));
    /// ```
    pub fn iter_languages(&self) -> impl ExactSizeIterator<Item = &str> + '_ {
        self.tables.iter().map(|t| t.language.as_str())
    }

    /// The table of `language`.
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// let mut en = StringTable::new("en");
    /// en.set("play", "Play");
    /// let mut de = StringTable::new("de");
    /// de.set("play", "Spielen");
    /// strings.insert(en);
    /// strings.insert(de);
    /// assert_eq!(strings.table("de").unwrap().language(), "de");
    /// assert!(strings.table("fr").is_none());
    /// ```
    #[must_use]
    pub fn table(&self, language: &str) -> Option<&StringTable> {
        self.tables.iter().find(|t| t.language == language)
    }

    /// The reference language's code (the first table's), or `""` with no
    /// tables.
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// let mut en = StringTable::new("en");
    /// en.set("play", "Play");
    /// let mut de = StringTable::new("de");
    /// de.set("play", "Spielen");
    /// strings.insert(en);
    /// strings.insert(de);
    /// assert_eq!(strings.reference(), "en"); // the first table
    /// assert_eq!(Strings::default().reference(), "");
    /// ```
    #[must_use]
    pub fn reference(&self) -> &str {
        self.tables.first().map_or("", |t| t.language.as_str())
    }

    /// The current language's code: [`PSEUDO`](Self::PSEUDO) for the
    /// pseudo-locale, `""` with no tables.
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// let mut en = StringTable::new("en");
    /// en.set("play", "Play");
    /// let mut de = StringTable::new("de");
    /// de.set("play", "Spielen");
    /// strings.insert(en);
    /// strings.insert(de);
    /// assert_eq!(strings.language(), "en");
    /// ```
    #[must_use]
    pub fn language(&self) -> &str {
        match self.pseudo {
            Some(Pseudo::Longer) => return Self::PSEUDO,
            Some(Pseudo::Mirrored) => return Self::PSEUDO_RTL,
            None => {}
        }
        self.current.map_or("", |i| self.tables[i].language.as_str())
    }

    /// Switches to `language`: a code with a table,
    /// [`PSEUDO`](Self::PSEUDO) or [`PSEUDO_RTL`](Self::PSEUDO_RTL). Returns whether it could; an unknown code
    /// keeps the current language. UI nodes that hold a key follow on the
    /// next frame.
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// let mut en = StringTable::new("en");
    /// en.set("play", "Play");
    /// let mut de = StringTable::new("de");
    /// de.set("play", "Spielen");
    /// strings.insert(en);
    /// strings.insert(de);
    /// assert!(strings.set_language("de"));
    /// assert_eq!(strings.language(), "de");
    /// assert!(!strings.set_language("fr")); // no table: stays German
    /// assert_eq!(strings.language(), "de");
    /// ```
    pub fn set_language(&mut self, language: &str) -> bool {
        let pseudo = match language {
            Self::PSEUDO => Some(Pseudo::Longer),
            Self::PSEUDO_RTL => Some(Pseudo::Mirrored),
            _ => None,
        };
        if pseudo.is_some() {
            if self.pseudo != pseudo {
                self.pseudo = pseudo;
                self.revision = next_revision();
            }
            return true;
        }
        let Some(at) = self.tables.iter().position(|t| t.language == language) else {
            return false;
        };
        if self.pseudo.is_some() || self.current != Some(at) {
            self.pseudo = None;
            self.current = Some(at);
            self.revision = next_revision();
        }
        true
    }

    /// Changes whenever the text could have: a table inserted or reloaded,
    /// the language or a font changed. Code that caches localized text
    /// redoes it when this differs from the value it saw.
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// let mut en = StringTable::new("en");
    /// en.set("play", "Play");
    /// let mut de = StringTable::new("de");
    /// de.set("play", "Spielen");
    /// strings.insert(en);
    /// strings.insert(de);
    /// let before = strings.revision();
    /// strings.set_language("de");
    /// assert_ne!(strings.revision(), before);
    /// ```
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether the current language is written right to left.
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// let mut en = StringTable::new("en");
    /// en.set("play", "Play");
    /// let mut de = StringTable::new("de");
    /// de.set("play", "Spielen");
    /// strings.insert(en);
    /// strings.insert(de);
    /// assert!(!strings.is_rtl());
    /// ```
    #[must_use]
    pub fn is_rtl(&self) -> bool {
        match self.pseudo {
            Some(pseudo) => pseudo == Pseudo::Mirrored,
            None => self.current.is_some_and(|i| self.tables[i].rtl),
        }
    }

    /// Sets the font `language`'s UI text is drawn with (over a table's
    /// `font` file).
    pub fn set_font(&mut self, language: &str, font: Font) {
        self.fonts.retain(|(l, _)| l != language);
        self.fonts.push((language.to_string(), font));
        self.revision = next_revision();
    }

    /// The current language's font, if it has one (the pseudo-locales use
    /// the reference language's). Draw text with it:
    /// `TextParams::default().with_font(strings.font().unwrap_or(Font::DEFAULT))`.
    #[must_use]
    pub fn font(&self) -> Option<Font> {
        let language = if self.pseudo.is_some() {
            self.reference()
        } else {
            self.language()
        };
        self.fonts.iter().find(|(l, _)| l == language).map(|(_, f)| *f)
    }

    /// Table fonts to load: (language, file) pairs not tried yet.
    pub(crate) fn fonts_to_load(&self) -> Vec<(String, String)> {
        self.tables
            .iter()
            .filter_map(|t| Some((t.language.clone(), t.font.clone()?)))
            .filter(|(l, _)| !self.fonts_tried.iter().any(|(tried, _)| tried == l))
            .collect()
    }

    /// Whether the current language's own table has `key`.
    fn speaks(&self, key: &str) -> bool {
        self.current.is_some_and(|i| self.tables[i].contains(key))
    }

    /// The table to read `key` from, and whether the pseudo-locale applies.
    fn lookup(&self, key: &str) -> Option<(&StringTable, &Entry)> {
        if self.pseudo.is_none()
            && let Some(i) = self.current
            && let Some(entry) = self.tables[i].strings.get(key)
        {
            return Some((&self.tables[i], entry));
        }
        let reference = self.tables.first()?;
        reference.strings.get(key).map(|e| (reference, e))
    }

    /// The table whose separators and digits apply now.
    fn number_table(&self) -> Option<&StringTable> {
        if self.pseudo.is_some() {
            return self.tables.first();
        }
        self.current.map(|i| &self.tables[i])
    }

    /// `key`'s text in the current language, with no arguments (a plural
    /// key gives its `other` form, with its placeholders). Borrowed unless
    /// it is the pseudo-locale.
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// strings.insert(StringTable::from_json(r#"{"language": "en", "strings": {"title": "Coin Dash"}}"#).unwrap());
    /// assert_eq!(strings.get("title"), "Coin Dash");
    /// ```
    #[must_use]
    pub fn get<'a>(&'a self, key: &'a str) -> Cow<'a, str> {
        let Some((_, entry)) = self.lookup(key) else {
            return Cow::Borrowed(key);
        };
        let text = entry.form(PluralCategory::Other);
        match self.pseudo {
            Some(pseudo) => Cow::Owned(pseudo.of(text)),
            None => Cow::Borrowed(text),
        }
    }

    /// Whether the current language or the reference language has `key`.
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// let mut en = StringTable::new("en");
    /// en.set("play", "Play");
    /// let mut de = StringTable::new("de");
    /// de.set("play", "Spielen");
    /// strings.insert(en);
    /// strings.insert(de);
    /// assert!(strings.contains("play") && !strings.contains("options"));
    /// ```
    #[must_use]
    pub fn contains(&self, key: &str) -> bool {
        self.lookup(key).is_some()
    }

    /// `key`'s text with `args` put in its placeholders. For a plural key,
    /// the argument `count` picks the form by the rules of the language the
    /// text is in (the reference language's for one the current lacks).
    /// A placeholder with no argument stays as it is (`{name}`).
    ///
    /// ```
    /// use ponko::locale::{Arg, StringTable, Strings};
    /// let mut strings = Strings::default();
    /// strings.insert(StringTable::from_json(r#"{"language": "de", "decimal": ",", "group": ".",
    ///     "strings": {"best": "Bestzeit {time:1} s, {points} Punkte"}}"#).unwrap());
    /// let text = strings.format("best", &[("time", Arg::from(12.25)), ("points", Arg::from(12500))]);
    /// assert_eq!(text, "Bestzeit 12,2 s, 12.500 Punkte");
    /// ```
    #[must_use]
    pub fn format(&self, key: &str, args: &[(&str, Arg)]) -> String {
        let mut out = String::new();
        self.format_into(key, args, &mut out);
        out
    }

    /// [`format`](Self::format) into `out` (cleared first), so text
    /// redrawn every frame reuses one string.
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// let mut en = StringTable::new("en");
    /// en.set("play", "Play");
    /// let mut de = StringTable::new("de");
    /// de.set("play", "Spielen");
    /// strings.insert(en);
    /// strings.insert(de);
    /// let mut line = String::new();
    /// strings.format_into("play", &[], &mut line);
    /// assert_eq!(line, "Play");
    /// strings.set_language("de");
    /// strings.format_into("play", &[], &mut line); // cleared first
    /// assert_eq!(line, "Spielen");
    /// ```
    pub fn format_into(&self, key: &str, args: &[(&str, Arg)], out: &mut String) {
        out.clear();
        let Some((table, entry)) = self.lookup(key) else {
            out.push_str(key);
            return;
        };
        let numbers = self.number_table().unwrap_or(table);
        let form = match args
            .iter()
            .find(|(name, _)| *name == "count")
            .and_then(|(_, a)| a.number())
        {
            Some(count) => plural_category(&table.plural, count),
            None => PluralCategory::Other,
        };
        let template = entry.form(form);
        let find = |name: &str| args.iter().find(|(n, _)| *n == name).map(|(_, arg)| arg);
        match self.pseudo {
            Some(pseudo) => fill(&pseudo.of(template), find, numbers.numerals(), out),
            None => fill(template, find, numbers.numerals(), out),
        }
    }

    /// Whether `key`'s text in the current language has a place for `arg`.
    pub(crate) fn uses(&self, key: &str, arg: &str) -> bool {
        let Some((_, entry)) = self.lookup(key) else {
            return false;
        };
        let mut names = Vec::new();
        match entry {
            Entry::Text(text) => placeholders(text, &mut names),
            Entry::Plural(forms) => {
                // The count picks the form, shown or not.
                names.push("count");
                forms.iter().for_each(|(_, text)| placeholders(text, &mut names));
            }
        }
        names.contains(&arg)
    }

    /// Writes `value` as the current language writes numbers: its decimal
    /// and group separators and digits, `decimals` digits after the point
    /// (`None`: as few as show it exactly).
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// strings.insert(StringTable::from_json(r#"{"language": "fr", "decimal": ",", "group": " "}"#).unwrap());
    /// assert_eq!(strings.number(1234567.891, Some(2)), "1 234 567,89");
    /// ```
    #[must_use]
    pub fn number(&self, value: f64, decimals: Option<usize>) -> String {
        let mut out = String::new();
        match self.number_table() {
            Some(t) => t.write_number(&mut out, value, decimals),
            None => StringTable::new("en").write_number(&mut out, value, decimals),
        }
        out
    }

    /// How the current language writes numbers, and its direction.
    pub(crate) fn number_style(&self) -> NumberStyle {
        match self.number_table() {
            Some(t) => NumberStyle {
                decimal: t.decimal.clone(),
                group: t.group.clone(),
                digits: t.digits,
                rtl: self.is_rtl(),
            },
            None => NumberStyle::default(),
        }
    }

    /// What `language`'s table lacks compared with the reference language:
    /// keys, plural forms its rules use, and arguments the reference text
    /// uses; and plural forms that its rules never pick. The reference language itself is checked for plural forms.
    /// Sorted by key; empty for an unknown language.
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// let mut en = StringTable::new("en");
    /// en.set("play", "Play");
    /// let mut de = StringTable::new("de");
    /// de.set("play", "Spielen");
    /// strings.insert(en);
    /// strings.insert(de);
    /// let mut en = StringTable::new("en");
    /// en.set("quit", "Quit");
    /// strings.insert(en);
    /// // German has no "quit" yet.
    /// let gaps = strings.missing("de");
    /// assert_eq!(gaps.len(), 1);
    /// assert_eq!(gaps[0].key, "quit");
    /// ```
    #[must_use]
    pub fn missing(&self, language: &str) -> Vec<Missing> {
        let (Some(reference), Some(table)) = (self.tables.first(), self.table(language)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let gap = |key: &str, what| Missing {
            language: language.to_string(),
            key: key.to_string(),
            what,
        };
        let mut keys: Vec<&String> = reference.strings.keys().chain(table.strings.keys()).collect();
        keys.sort_unstable();
        keys.dedup();
        for key in keys {
            let Some(entry) = table.strings.get(key) else {
                out.push(gap(key, MissingKind::Key));
                continue;
            };
            if let Entry::Plural(forms) = entry {
                for &category in plural_categories(&table.plural) {
                    if !forms.iter().any(|(c, _)| *c == category) {
                        out.push(gap(key, MissingKind::PluralForm(category)));
                    }
                }
                for (category, _) in forms {
                    if !plural_categories(&table.plural).contains(category) {
                        out.push(gap(key, MissingKind::UnusedForm(*category)));
                    }
                }
            }
            if let Some(original) = reference.strings.get(key) {
                let mut used = Vec::new();
                for text in entry.texts() {
                    placeholders(text, &mut used);
                }
                let mut wanted = Vec::new();
                for text in original.texts() {
                    placeholders(text, &mut wanted);
                }
                wanted.sort_unstable();
                wanted.dedup();
                for name in wanted {
                    // A form for exactly one thing may leave the count out ("a coin").
                    if !(used.contains(&name) || name == "count" && matches!(entry, Entry::Plural(_))) {
                        out.push(gap(key, MissingKind::Argument(name.to_string())));
                    }
                }
            }
        }
        out
    }

    /// Every language's [`missing`](Self::missing) gaps, one per line, or
    /// `""` when every table is complete: for a test that keeps
    /// translations complete.
    ///
    /// ```
    /// use ponko::locale::{StringTable, Strings};
    /// let mut strings = Strings::default();
    /// strings.insert(StringTable::from_json(r#"{"language": "en", "strings": {"a": "A", "b": "B"}}"#).unwrap());
    /// strings.insert(StringTable::from_json(r#"{"language": "es", "strings": {"a": "A"}}"#).unwrap());
    /// assert_eq!(strings.missing_report(), "es: \"b\" is missing\n");
    /// ```
    #[must_use]
    pub fn missing_report(&self) -> String {
        let mut out = String::new();
        for table in &self.tables {
            for gap in self.missing(&table.language) {
                let _ = writeln!(out, "{gap}");
            }
        }
        out
    }
}

/// The names of the arguments that `text` has places for: for tools that
/// compare a translation with its original.
///
/// ```
/// use ponko::locale::arguments;
/// assert_eq!(arguments("{name} has {coins:1} {{coins}}"), ["name", "coins"]);
/// ```
#[must_use]
pub fn arguments(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    placeholders(text, &mut out);
    out
}

/// Collects the placeholder names in `text` (`{name}` and `{name:2}`).
pub(crate) fn placeholders<'a>(text: &'a str, out: &mut Vec<&'a str>) {
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        if let Some(stripped) = after.strip_prefix('{') {
            rest = stripped;
            continue;
        }
        let Some(close) = after.find('}') else { break };
        let inner = &after[..close];
        out.push(inner.split(':').next().unwrap_or(inner));
        rest = &after[close + 1..];
    }
}

/// Writes `template` to `out` with its placeholders filled from `args`.
fn fill<'a>(template: &str, args: impl Fn(&str) -> Option<&'a Arg>, numbers: Numerals<'_>, out: &mut String) {
    let mut rest = template;
    while let Some(at) = rest.find(['{', '}']) {
        out.push_str(&rest[..at]);
        let brace = rest.as_bytes()[at];
        let after = &rest[at + 1..];
        if after.as_bytes().first() == Some(&brace) {
            out.push(brace as char);
            rest = &after[1..];
            continue;
        }
        if brace == b'}' {
            out.push('}');
            rest = after;
            continue;
        }
        let Some(close) = after.find('}') else {
            out.push_str(&rest[at..]);
            return;
        };
        let inner = &after[..close];
        let (name, decimals) = match inner.split_once(':') {
            // The table is data (a mod's or a download's language file): a
            // count past what Rust formats (u16::MAX) would panic, so it is
            // capped at more decimals than an f64 has.
            Some((name, d)) => (
                name,
                d.trim().parse::<usize>().ok().map(|d| d.min(MAX_PLACEHOLDER_DECIMALS)),
            ),
            None => (inner, None),
        };
        match args(name) {
            Some(Arg::Text(t)) => out.push_str(t),
            Some(Arg::Int(n)) => match decimals {
                Some(_) => numbers.write_number(out, *n as f64, decimals),
                None => numbers.localize_digits(out, format_args!("{n}")),
            },
            Some(Arg::Number(n)) => numbers.write_number(out, *n, decimals),
            None => {
                out.push('{');
                out.push_str(inner);
                out.push('}');
            }
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
}

impl Pseudo {
    /// `text` as the pseudo-locale shows it, its placeholders kept.
    fn of(self, text: &str) -> String {
        let mut out = String::with_capacity(text.len() * 2);
        match self {
            Pseudo::Longer => longer(text, &mut out),
            Pseudo::Mirrored => mirrored(text, &mut out),
        }
        out
    }
}

/// `text` from right to left: each word between marks that have it drawn
/// backwards, and none around what is put in for a placeholder.
fn mirrored(text: &str, out: &mut String) {
    const MARK: char = '\u{200f}';
    const BACKWARDS: char = '\u{202e}';
    const END: char = '\u{202c}';
    let mut open = false;
    let mut depth = 0usize;
    for c in text.chars() {
        depth += usize::from(c == '{');
        let word = depth == 0 && !c.is_whitespace();
        if word != open {
            open = word;
            out.extend(if word { [MARK, BACKWARDS] } else { [END, MARK] });
        }
        out.push(c);
        if c == '}' {
            depth = depth.saturating_sub(1);
        }
    }
    if open {
        out.extend([END, MARK]);
    }
}

/// `text` with its letters accented, about a third longer, in brackets;
/// placeholders and `\n` kept.
fn longer(text: &str, out: &mut String) {
    // Letters that the built-in font has.
    const FROM: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    const TO: [char; 52] = [
        'à', 'ƀ', 'ç', 'ð', 'é', 'ƒ', 'ĝ', 'ĥ', 'î', 'ĵ', 'ķ', 'ļ', 'ɱ', 'ñ', 'ö', 'þ', 'ǫ', 'ŕ', 'š', 'ţ', 'û', 'v',
        'ŵ', 'x', 'ý', 'ž', 'Å', 'Ɓ', 'Ç', 'Ð', 'É', 'Ƒ', 'Ĝ', 'Ĥ', 'Î', 'Ĵ', 'Ķ', 'Ļ', 'M', 'Ñ', 'Ö', 'Ƥ', 'Ǫ', 'Ŕ',
        'Š', 'Ţ', 'Û', 'V', 'Ŵ', 'X', 'Ý', 'Ž',
    ];
    out.push('[');
    let mut letters = 0usize;
    let mut depth = 0usize;
    for c in text.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0
            && let Some(i) = FROM.find(c)
        {
            out.push(TO[i]);
            letters += 1;
        } else {
            out.push(c);
        }
    }
    // A third longer: translations into German or Finnish often are.
    for _ in 0..letters.div_ceil(3).max(1) {
        out.push('·');
    }
    out.push(']');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plural_category_display_is_its_name() {
        for v in [
            PluralCategory::Zero,
            PluralCategory::One,
            PluralCategory::Two,
            PluralCategory::Few,
            PluralCategory::Many,
            PluralCategory::Other,
        ] {
            assert_eq!(v.to_string(), v.name());
        }
    }

    #[test]
    fn placeholders_escapes_and_unknown_arguments() {
        let t = StringTable::new("en");
        let mut out = String::new();
        let b = Arg::from("B");
        fill(
            "{{a}} {b} {c} }}",
            |name| (name == "b").then_some(&b),
            t.numerals(),
            &mut out,
        );
        assert_eq!(out, "{a} B {c} }");
        let mut names = Vec::new();
        placeholders("{{x}} {a} {b:2}", &mut names);
        assert_eq!(names, ["a", "b"]);
    }

    #[test]
    fn digits_and_groups() {
        let mut t = StringTable::new("ar");
        t.digits = Some(['٠', '١', '٢', '٣', '٤', '٥', '٦', '٧', '٨', '٩']);
        t.decimal = "٫".into();
        t.group = "٬".into();
        let mut out = String::new();
        t.write_number(&mut out, -12345.5, Some(1));
        assert_eq!(out, "-١٢٬٣٤٥٫٥");
    }
}
