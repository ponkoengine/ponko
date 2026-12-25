//! Localization: string tables, arguments, plural rules and switching the
//! language while the game runs.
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
//!
//! See [Localization](https://ponko.dev/guide/localization.html) in the guide.
//!
//! Maturity: [tested](https://ponko.dev/guide/maturity.html#modules).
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

#![deny(missing_docs)]

pub(crate) use ponko_text::locale::engine_words;
pub use ponko_text::locale::{
    Arg, Missing, MissingKind, PluralCategory, StringTable, Strings, arguments, plural_categories, plural_category,
};
