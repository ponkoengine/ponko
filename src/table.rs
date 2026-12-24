//! Game data from a spreadsheet: items, enemies, prices or levels of
//! difficulty as the typed rows of a CSV file.
//!
//! See [Tables from a spreadsheet](https://ponko.dev/guide/tables.html) in the guide.
//!
//! **Maturity: experimental**, from the guide chapter `tables.md`. Game: none. Tests:
//! `tests/tables.rs`. Platforms: only where that test runs. Graphics: not involved. Missing: a
//! reference game with a table in it.
//!
//! ```csv
//! id,name,price,damage,#who asked for it
//! sword,Rusty sword,40,3,Ana
//! bow,Short bow,65,2,
//! ```
//!
//! ```
//! use ponko::prelude::*;
//! # use ponko::assets::MemorySource;
//!
//! #[derive(serde::Deserialize)]
//! struct Item {
//!     name: String,
//!     price: u32,
//!     damage: i32,
//! }
//!
//! # Game::new("t", 1, 1).run_headless_with(0, |ctx| {
//! # ctx.assets.add_source(MemorySource::new("t").with("items.csv",
//! #     "id,name,price,damage,#who asked for it\nsword,Rusty sword,40,3,Ana\nbow,Short bow,65,2,\n"));
//! ctx.assets.load_table::<Item>(&mut ctx.world, "items.csv");
//! let items = ctx.world.resource::<Table<Item>>();
//! assert_eq!(items["bow"].price, 65);
//! for (id, item) in items {
//!     println!("{id}: {} costs {} and does {}", item.name, item.price, item.damage);
//! }
//! # });
//! ```
//!
//! The first row names the columns, and the first column names the rows. With
//! [hot reload](crate::game::Game::hot_reload) on, saving the file changes the
//! running game; a table with a mistake in it keeps the old rows and says
//! which row and column it is.
//!
//! A cell becomes what the field is: text, a number, `yes` or `no` (also
//! `true` and `false`, `1` and `0`), the name of an `enum`'s variant, a list
//! with `;` between its parts (`Vec`, and `Vec2` or an array too), or a
//! struct written as JSON. An empty cell is `None`, an empty text or list, or
//! the field's `#[serde(default)]`; for any other field it is a mistake. A
//! column whose name starts with `#`, and a row that does, is for people.

#![deny(missing_docs)]

use std::cell::{Cell as Place, RefCell};
use std::collections::HashMap;
use std::fmt;

use ponko_base::csv::{self, Row};
use serde::de::{self, DeserializeOwned, DeserializeSeed, IntoDeserializer, MapAccess, Visitor};

use crate::error::{Error, ErrorKind};

/// How many mistakes of one table are told at once.
const SHOWN: usize = 8;

/// The rows of a table file, found by the name in their first column and kept
/// in the file's order (see the [module](self)).
///
/// ```
/// use ponko::table::Table;
///
/// #[derive(serde::Deserialize)]
/// struct Level { enemies: u32, speed: f32 }
///
/// let levels = Table::<Level>::from_csv("name;enemies;speed\neasy;4;0,8\nhard;12;1,5\n").unwrap();
/// assert_eq!(levels["hard"].enemies, 12);
/// assert_eq!(levels["easy"].speed, 0.8); // German spreadsheets write a comma
/// assert!(levels.get("nightmare").is_none());
/// ```
#[derive(Debug, Clone)]
pub struct Table<T> {
    ids: Vec<String>,
    rows: Vec<T>,
    places: HashMap<String, usize>,
}

impl<T> Default for Table<T> {
    fn default() -> Self {
        Self {
            ids: Vec::new(),
            rows: Vec::new(),
            places: HashMap::new(),
        }
    }
}

impl<T: DeserializeOwned> Table<T> {
    /// Reads a table's text; [`Assets::load_table`](crate::assets::Assets::load_table)
    /// loads a file and follows its changes.
    ///
    /// ```
    /// use ponko::table::Table;
    /// #[derive(Debug, serde::Deserialize)]
    /// struct Item { price: u32 }
    /// let wrong = Table::<Item>::from_csv("id,price\nsword,4O\n").unwrap_err();
    /// assert_eq!(wrong.message(), "row 2, price: \"4O\" is not a number");
    /// ```
    ///
    /// # Errors
    /// [`ErrorKind::Decode`] with a line for each mistake, up to eight: the row
    /// and the column as the spreadsheet counts them, and what is wrong.
    pub fn from_csv(text: &str) -> Result<Self, Error> {
        read(text)
            .map(|(table, _)| table)
            .map_err(|wrong| Error::new(ErrorKind::Decode, wrong.join("\n")))
    }
}

impl<T> Table<T> {
    /// The row named `id`.
    ///
    /// ```
    /// # use ponko::table::Table;
    /// # let table = Table::<(String, u32)>::from_csv("id,price\nbow,65\n").unwrap();
    /// assert!(table.get("bow").is_some());
    /// assert!(table.get("spoon").is_none());
    /// ```
    ///
    /// `table["bow"]` is the same, and panics when there is no such row.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&T> {
        self.places.get(id).map(|at| &self.rows[*at])
    }

    /// The names and the rows, in the file's order.
    ///
    /// ```
    /// # use ponko::table::Table;
    /// # let table = Table::<(String, u32)>::from_csv("id,price\nbow,65\naxe,30\n").unwrap();
    /// let cheap: Vec<&str> = table.iter().filter(|(_, row)| row.1 < 50).map(|(id, _)| id).collect();
    /// assert_eq!(cheap, ["axe"]);
    /// ```
    pub fn iter(&self) -> Iter<'_, T> {
        Iter(self.ids.iter().zip(&self.rows))
    }

    /// The rows without their names, in the file's order: for levels of
    /// difficulty, `table.rows()[2]` is the third.
    ///
    /// ```
    /// # use ponko::table::Table;
    /// # let table = Table::<(String, u32)>::from_csv("id,price\nbow,65\naxe,30\n").unwrap();
    /// assert_eq!(table.rows()[1].1, 30);
    /// ```
    #[must_use]
    pub fn rows(&self) -> &[T] {
        &self.rows
    }

    /// How many rows there are.
    ///
    /// ```
    /// # use ponko::table::Table;
    /// # let table = Table::<(String, u32)>::from_csv("id,price\nbow,65\n").unwrap();
    /// assert_eq!(table.len(), 1);
    /// ```
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there are none.
    ///
    /// ```
    /// # use ponko::table::Table;
    /// assert!(Table::<u32>::default().is_empty());
    /// ```
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

impl<T> std::ops::Index<&str> for Table<T> {
    type Output = T;

    #[track_caller]
    fn index(&self, id: &str) -> &T {
        self.get(id).unwrap_or_else(|| {
            let known: Vec<&str> = self.ids.iter().map(String::as_str).collect();
            let near = crate::suggest::suggestions(id, &known);
            let near = match near.as_slice() {
                [] => String::new(),
                near => format!(", did you mean \"{}\"?", near.join("\" or \"")),
            };
            panic!("ponko: the table has no row \"{id}\"{near} (Table::get returns None instead)")
        })
    }
}

/// The names and rows of a [`Table`]: see [`Table::iter`].
#[derive(Debug)]
pub struct Iter<'a, T>(std::iter::Zip<std::slice::Iter<'a, String>, std::slice::Iter<'a, T>>);

impl<'a, T> Iterator for Iter<'a, T> {
    type Item = (&'a str, &'a T);

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(id, row)| (id.as_str(), row))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}

impl<T> ExactSizeIterator for Iter<'_, T> {}

impl<'a, T> IntoIterator for &'a Table<T> {
    type Item = (&'a str, &'a T);
    type IntoIter = Iter<'a, T>;

    fn into_iter(self) -> Iter<'a, T> {
        self.iter()
    }
}

/// The table in a file's bytes, and what to say about its columns; else a
/// line for each mistake.
pub(crate) fn from_file<T: DeserializeOwned>(bytes: &[u8]) -> Result<(Table<T>, Vec<String>), Vec<String>> {
    read(&csv::decode(bytes).map_err(|e| vec![e])?)
}

/// The columns' names, and the rows that aren't comments.
type Named<'a> = (Vec<Option<&'a str>>, usize, &'a [Row]);

/// Splits `all` into its head and body, and finds the column of the names.
pub(crate) fn head(all: &[Row]) -> Result<Named<'_>, String> {
    let (head, body) = all
        .split_first()
        .ok_or("it is empty: its first row has to name the columns")?;
    let names = csv::names(head)?;
    let key = names
        .iter()
        .position(Option::is_some)
        .ok_or("row 1: it has to name the columns")?;
    Ok((names, key, body))
}

fn read<T: DeserializeOwned>(text: &str) -> Result<(Table<T>, Vec<String>), Vec<String>> {
    let between = csv::separator(text);
    let all = csv::rows(text, between).map_err(|e| vec![e])?;
    let (names, key, body) = head(&all).map_err(|e| vec![e])?;
    let used = RefCell::new(vec![false; names.len()]);
    used.borrow_mut()[key] = true;
    let mut table = Table::default();
    let mut numbers = Vec::new();
    let mut wrong: Vec<String> = Vec::new();
    let mut more = 0usize;
    let mut say = |number: usize, column: Option<usize>, what: &str| {
        if wrong.len() == SHOWN {
            more += 1;
            return;
        }
        wrong.push(match column.and_then(|at| names[at]) {
            Some(name) => format!("row {number}, {name}: {what}"),
            None => format!("row {number}: {what}"),
        });
    };
    for row in body {
        let id = row.cells.get(key).map_or("", |cell| cell.text.trim());
        if row.cells[0].text.trim_start().starts_with('#') || id.starts_with('#') {
            continue;
        }
        let beyond = row.cells.iter().skip(names.len()).find(|c| !c.text.trim().is_empty());
        if let Some(cell) = beyond {
            let what = format!("\"{}\" is in a column without a name", cell.text.trim());
            say(row.number, None, &what);
            continue;
        }
        if id.is_empty() {
            say(row.number, Some(key), "it is empty, and it names the row");
            continue;
        }
        if let Some(at) = table.places.get(id) {
            let what = format!("\"{id}\" is the name of row {} too", numbers[*at]);
            say(row.number, Some(key), &what);
            continue;
        }
        match one(row, &names, &used, between != ',') {
            Ok(value) => {
                table.places.insert(id.to_string(), table.rows.len());
                table.ids.push(id.to_string());
                table.rows.push(value);
                numbers.push(row.number);
            }
            // The same for every row.
            Err((None, what)) => return Err(vec![format!("row 1: {what}")]),
            Err((column, what)) => say(row.number, column, &what),
        }
    }
    if more > 0 {
        wrong.push(format!("and {more} more"));
    }
    if !wrong.is_empty() {
        return Err(wrong);
    }
    let used = used.into_inner();
    let unused = names.iter().zip(&used).filter(|(_, used)| !**used && !table.is_empty());
    let unused = unused.filter_map(|(name, _)| name.map(str::to_string)).collect();
    Ok((table, unused))
}

/// One row as a `T`; else the column that is wrong, if it is one, and why.
fn one<T: DeserializeOwned>(
    row: &Row,
    names: &[Option<&str>],
    used: &RefCell<Vec<bool>>,
    comma: bool,
) -> Result<T, (Option<usize>, String)> {
    let cell = |at: usize| row.cells.get(at).map_or("", |cell| cell.text.trim());
    // An empty cell is an empty text where the field is one. Where it can't
    // be read, the field is left out, for its default.
    let mut left_out = Vec::new();
    loop {
        let at = Place::new(None);
        let read = T::deserialize(Cells {
            row,
            names,
            used,
            comma,
            left_out: &left_out,
            at: &at,
            next: 0,
        });
        let wrong = match read {
            Ok(value) => return Ok(value),
            Err(wrong) => wrong,
        };
        return Err(match (wrong, at.get()) {
            (Wrong::Missing(name), None) => match names.iter().position(|n| *n == Some(name)) {
                Some(column) => (Some(column), "it is empty".into()),
                None => (None, no_column(name, names)),
            },
            (_, Some(column)) if cell(column).is_empty() && !left_out.contains(&column) => {
                left_out.push(column);
                continue;
            }
            (wrong, column) => (column.or(Some(0)), wrong.to_string()),
        });
    }
}

fn no_column(name: &str, names: &[Option<&str>]) -> String {
    let there: Vec<&str> = names.iter().copied().flatten().collect();
    let near = crate::suggest::suggestions(name, &there);
    let near = near.first().map(|near| format!(", did you mean \"{near}\"?"));
    format!(
        "there is no column \"{name}\"{} It has {}",
        near.as_deref().unwrap_or("."),
        there.join(", ")
    )
}

/// Why a row can't be read.
#[derive(Debug)]
enum Wrong {
    Missing(&'static str),
    Said(String),
}

impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(name) => write!(f, "\"{name}\" is missing"),
            Self::Said(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for Wrong {}

impl de::Error for Wrong {
    fn custom<M: fmt::Display>(message: M) -> Self {
        Self::Said(message.to_string())
    }

    fn missing_field(field: &'static str) -> Self {
        Self::Missing(field)
    }

    fn unknown_variant(variant: &str, expected: &'static [&'static str]) -> Self {
        let near = crate::suggest::suggestions(variant, expected);
        Self::Said(match near.first() {
            Some(near) => format!("\"{variant}\" isn't known, did you mean \"{near}\"?"),
            None => format!("\"{variant}\" is none of {}", expected.join(", ")),
        })
    }
}

/// A row, as a map from the columns' names to its cells.
struct Cells<'a> {
    row: &'a Row,
    names: &'a [Option<&'a str>],
    used: &'a RefCell<Vec<bool>>,
    /// Whether `1,5` can only be a number with decimals.
    comma: bool,
    left_out: &'a [usize],
    /// The column that is being read.
    at: &'a Place<Option<usize>>,
    next: usize,
}

impl<'a> Cells<'a> {
    /// On to the next column that counts.
    fn step(&mut self) -> Option<(usize, &'a str)> {
        loop {
            let at = self.next;
            let name = *self.names.get(at)?;
            self.next += 1;
            if let Some(name) = name.filter(|_| !self.left_out.contains(&at)) {
                return Some((at, name));
            }
        }
    }

    fn cell(&self, at: usize) -> One<'a> {
        One {
            text: self.row.cells.get(at).map_or("", |cell| cell.text.trim()),
            comma: self.comma,
            read: Some((self.used, at)),
        }
    }
}

impl<'de> MapAccess<'de> for Cells<'_> {
    type Error = Wrong;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Wrong> {
        let Some((at, name)) = self.step() else {
            return Ok(None);
        };
        self.at.set(Some(at));
        let key = seed.deserialize(name.into_deserializer());
        key.map(Some)
    }

    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Wrong> {
        let at = self.at.get().unwrap_or(0);
        let value = seed.deserialize(self.cell(at))?;
        self.at.set(None);
        Ok(value)
    }
}

impl<'de> de::SeqAccess<'de> for Cells<'_> {
    type Error = Wrong;

    fn next_element_seed<S: DeserializeSeed<'de>>(&mut self, seed: S) -> Result<Option<S::Value>, Wrong> {
        let Some((at, _)) = self.step() else {
            return Ok(None);
        };
        self.at.set(Some(at));
        let value = seed.deserialize(self.cell(at))?;
        self.at.set(None);
        Ok(Some(value))
    }
}

impl<'de> de::Deserializer<'de> for Cells<'_> {
    type Error = Wrong;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        visitor.visit_map(self)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Wrong> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        visitor.visit_seq(self)
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, _: usize, visitor: V) -> Result<V::Value, Wrong> {
        visitor.visit_seq(self)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: usize,
        visitor: V,
    ) -> Result<V::Value, Wrong> {
        visitor.visit_seq(self)
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option unit
        unit_struct map struct enum identifier ignored_any
    }
}

/// One cell, or a part of a list in one.
struct One<'a> {
    text: &'a str,
    comma: bool,
    /// Where to note that the column is used.
    read: Option<(&'a RefCell<Vec<bool>>, usize)>,
}

fn said<T>(what: String) -> Result<T, Wrong> {
    Err(Wrong::Said(what))
}

impl One<'_> {
    fn used(&self) {
        if let Some((used, at)) = self.read {
            used.borrow_mut()[at] = true;
        }
    }

    fn number(&self) -> Result<f64, Wrong> {
        let text = self.text;
        // What a formula leaves when it fails.
        if text.starts_with('#') {
            return said(format!("the spreadsheet couldn't work it out ({text})"));
        }
        let (plain, percent) = match text.strip_suffix('%') {
            Some(rest) => (rest.trim_end(), true),
            None => (text, false),
        };
        let digits = plain.bytes().all(|b| b.is_ascii_digit() || b"+-.,eE".contains(&b));
        let point = match plain.split_once(',') {
            Some((whole, rest)) if !plain.contains('.') && !rest.contains(',') => {
                let groups = !self.comma && rest.len() == 3 && !matches!(whole, "0" | "-0" | "");
                if digits && groups {
                    return said(format!(
                        "\"{text}\" can be read in two ways: write {whole}{rest} or {whole}.{rest}"
                    ));
                }
                Some(format!("{whole}.{rest}"))
            }
            _ => None,
        };
        let number = point.as_deref().unwrap_or(plain).parse::<f64>().ok();
        match number.filter(|n| digits && n.is_finite()) {
            Some(number) => Ok(if percent { number / 100.0 } else { number }),
            None if self.text.is_empty() => said("it is empty".into()),
            None => said(format!("\"{text}\" is not a number")),
        }
    }

    fn whole<N: TryFrom<i128>>(&self, least: impl fmt::Display, most: impl fmt::Display) -> Result<N, Wrong> {
        let number = match self.text.parse::<i128>() {
            Ok(number) => number,
            Err(_) => match self.number()? {
                number if number.fract() == 0.0 => number as i128,
                _ => return said(format!("\"{}\" is not a whole number", self.text)),
            },
        };
        N::try_from(number).or_else(|_| said(format!("{} doesn't fit: it goes from {least} to {most}", self.text)))
    }

    fn json(&self) -> Result<serde_json::Value, Wrong> {
        serde_json::from_str(self.text).or_else(|e| said(format!("\"{}\" is not JSON: {e}", self.text)))
    }

    fn is_json(&self) -> bool {
        self.text.starts_with(['[', '{'])
    }
}

fn from_json<'de, T>(read: Result<T, serde_json::Error>) -> Result<T, Wrong>
where
    T: Sized + 'de,
{
    read.or_else(|e| said(e.to_string()))
}

macro_rules! whole {
    ($($read:ident $visit:ident $n:ty),*) => {$(
        fn $read<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
            self.used();
            visitor.$visit(self.whole::<$n>(<$n>::MIN, <$n>::MAX)?)
        }
    )*};
}

impl<'de> de::Deserializer<'de> for One<'_> {
    type Error = Wrong;

    /// For a field that takes several things: a number or yes and no where it
    /// looks like one.
    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        self.used();
        if self.is_json() {
            return from_json(self.json()?.deserialize_any(visitor));
        }
        match self.text {
            "true" | "TRUE" => visitor.visit_bool(true),
            "false" | "FALSE" => visitor.visit_bool(false),
            text => match (text.parse::<i64>(), self.number()) {
                (Ok(number), _) => visitor.visit_i64(number),
                (_, Ok(number)) => visitor.visit_f64(number),
                _ => visitor.visit_str(text),
            },
        }
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        self.used();
        match self.text.to_ascii_lowercase().as_str() {
            "true" | "yes" | "1" => visitor.visit_bool(true),
            "false" | "no" | "0" => visitor.visit_bool(false),
            "" => said("it is empty".into()),
            _ => said(format!("\"{}\" is neither yes nor no", self.text)),
        }
    }

    whole! {
        deserialize_i8 visit_i8 i8, deserialize_i16 visit_i16 i16, deserialize_i32 visit_i32 i32,
        deserialize_i64 visit_i64 i64, deserialize_i128 visit_i128 i128, deserialize_u8 visit_u8 u8,
        deserialize_u16 visit_u16 u16, deserialize_u32 visit_u32 u32, deserialize_u64 visit_u64 u64,
        deserialize_u128 visit_u128 u128
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        self.used();
        visitor.visit_f32(self.number()? as f32)
    }

    fn deserialize_f64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        self.used();
        visitor.visit_f64(self.number()?)
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        self.used();
        let mut chars = self.text.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => visitor.visit_char(c),
            (None, _) => said("it is empty".into()),
            _ => said(format!("\"{}\" is more than one letter", self.text)),
        }
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        self.used();
        visitor.visit_str(self.text)
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        self.deserialize_str(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        self.used();
        if self.text.is_empty() {
            visitor.visit_none()
        } else {
            visitor.visit_some(self)
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(self, _: &'static str, visitor: V) -> Result<V::Value, Wrong> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        self.used();
        if self.is_json() {
            return from_json(self.json()?.deserialize_seq(visitor));
        }
        let parts = self.text.split(';').map(str::trim).filter(|part| !part.is_empty());
        visitor.visit_seq(de::value::SeqDeserializer::new(parts.map(|text| One {
            text,
            comma: self.comma,
            read: None,
        })))
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, _: usize, visitor: V) -> Result<V::Value, Wrong> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: usize,
        visitor: V,
    ) -> Result<V::Value, Wrong> {
        self.deserialize_seq(visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        self.used();
        from_json(self.json()?.deserialize_map(visitor))
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Wrong> {
        self.used();
        from_json(self.json()?.deserialize_struct(name, fields, visitor))
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Wrong> {
        self.used();
        if self.is_json() {
            return from_json(self.json()?.deserialize_enum(name, variants, visitor));
        }
        visitor.visit_enum(self.text.into_deserializer())
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Wrong> {
        visitor.visit_unit()
    }

    serde::forward_to_deserialize_any! { bytes byte_buf unit unit_struct identifier }
}

impl<'de> IntoDeserializer<'de, Wrong> for One<'_> {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self {
        self
    }
}
