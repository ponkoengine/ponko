//! Tables from spreadsheets: the rows of a CSV file to look at and to type
//! in. Only what changes is written, so the spreadsheet program that made the
//! file finds the rest as it left it.

mod grid;
mod page;

use ponko::csv::{self, Row};

use crate::icons;
use crate::panels::files::NewFile;
use crate::project::AssetKind;

inventory::submit! {
    NewFile {
        name: "Table",
        kind: Some(AssetKind::Table),
        icon: icons::TABLE,
        order: 28,
        file: "items",
        ending: ".csv",
        opens: true,
        make: |_, _| vec![("", b"id,name,price\nfirst,First,10\n".to_vec())],
    }
}

/// A table as its file has it. Its first row names the columns.
#[derive(Debug, Default)]
pub struct Table {
    pub text: String,
    pub rows: Vec<Row>,
    between: char,
    /// How many columns the longest row has.
    pub columns: usize,
    /// The column that names the rows.
    pub key: usize,
}

/// One cell and what it is to say: its place in [`Table::rows`].
pub type Set = (usize, usize, String);

impl Table {
    /// # Errors
    /// Says in which row it can't be read.
    pub fn read(text: &str) -> Result<Self, String> {
        let between = csv::separator(text);
        let rows = csv::rows(text, between)?;
        let key = rows.first().and_then(|head| {
            let is = |cell: &csv::Cell| !cell.text.trim().is_empty() && !cell.text.trim().starts_with('#');
            head.cells.iter().position(is)
        });
        Ok(Self {
            text: text.to_string(),
            between,
            columns: rows.iter().map(|row| row.cells.len()).max().unwrap_or(0),
            key: key.unwrap_or(0),
            rows,
        })
    }

    pub fn cell(&self, row: usize, column: usize) -> &str {
        let cell = self.rows.get(row).and_then(|row| row.cells.get(column));
        cell.map_or("", |cell| cell.text.as_str())
    }

    pub fn title(&self, column: usize) -> &str {
        self.cell(0, column).trim()
    }

    /// Whether only people read the column.
    pub fn is_note(&self, column: usize) -> bool {
        let title = self.title(column);
        title.is_empty() || title.starts_with('#')
    }

    /// Whether only people read the row.
    pub fn is_note_row(&self, row: usize) -> bool {
        row > 0
            && (self.cell(row, 0).trim_start().starts_with('#')
                || self.cell(row, self.key).trim_start().starts_with('#'))
    }

    fn line_end(&self) -> &'static str {
        if self.text.contains("\r\n") { "\r\n" } else { "\n" }
    }

    /// The text with some cells changed.
    pub fn with(&self, sets: &[Set]) -> String {
        let mut sets: Vec<&Set> = sets.iter().filter(|(row, ..)| *row < self.rows.len()).collect();
        // From the end, so that the places before stay right; the last one
        // counts where a cell is there twice.
        sets.sort_by_key(|(row, column, _)| (*row, *column));
        let mut out = self.text.clone();
        let mut after: Option<(usize, usize)> = None;
        let mut beyond = String::new();
        for (row, column, new) in sets.into_iter().rev() {
            if after == Some((*row, *column)) {
                continue;
            }
            after = Some((*row, *column));
            let cells = &self.rows[*row].cells;
            if let Some(cell) = cells.get(*column) {
                let quoted = self.text[cell.at.clone()].starts_with('"');
                let new = match csv::cell(new) {
                    new if quoted && !new.starts_with('"') => format!("\"{new}\"").into(),
                    new => new,
                };
                out.replace_range(cell.at.clone(), &new);
                continue;
            }
            // The row ends before the column: it gets the empty ones between.
            let last = cells.last().map_or(0, |cell| cell.at.end);
            let missing = *column + 1 - cells.len();
            beyond.clear();
            beyond.extend(std::iter::repeat_n(self.between, missing));
            beyond.push_str(&csv::cell(new));
            // One more to the right is there already.
            let there = out[last..]
                .chars()
                .take_while(|c| *c == self.between)
                .count()
                .min(missing);
            out.replace_range(last..last + there * self.between.len_utf8(), &beyond);
        }
        out
    }

    /// The text with a row behind row `after`, named `id`.
    pub fn with_row(&self, after: usize, id: &str) -> String {
        let columns = self.rows.first().map_or(1, |head| head.cells.len());
        let mut row = String::new();
        for column in 0..columns {
            if column > 0 {
                row.push(self.between);
            }
            if column == self.key {
                row.push_str(&csv::cell(id));
            }
        }
        let mut out = self.text.clone();
        let end = self.end_of(after);
        if out[..end].ends_with('\n') {
            out.insert_str(end, &format!("{row}{}", self.line_end()));
        } else {
            out.insert_str(end, &format!("{}{row}{}", self.line_end(), self.line_end()));
        }
        out
    }

    /// The text with a column more, named `title`.
    pub fn with_column(&self, title: &str) -> String {
        self.with(&[(
            0,
            self.rows.first().map_or(0, |head| head.cells.len()),
            title.to_string(),
        )])
    }

    /// The text without the rows from `first` to `last`.
    pub fn without(&self, first: usize, last: usize) -> String {
        let mut out = self.text.clone();
        for row in (first..=last.min(self.rows.len().saturating_sub(1))).rev() {
            let start = self.rows[row].cells.first().map_or(0, |cell| cell.at.start);
            out.replace_range(start..self.end_of(row), "");
        }
        out
    }

    /// Where row `row` ends, with its line break.
    fn end_of(&self, row: usize) -> usize {
        let end = self
            .rows
            .get(row)
            .and_then(|row| row.cells.last())
            .map_or(0, |cell| cell.at.end);
        self.text[end..].find('\n').map_or(self.text.len(), |at| end + at + 1)
    }

    /// What keeps the game from finding the row by its name.
    pub fn problem(&self, row: usize) -> Option<String> {
        if row == 0 || self.is_note_row(row) {
            return None;
        }
        let id = self.cell(row, self.key).trim();
        if id.is_empty() {
            return Some(format!(
                "The column {} names the row, so it can't be empty",
                self.title(self.key)
            ));
        }
        let same =
            |other: &usize| *other != row && !self.is_note_row(*other) && self.cell(*other, self.key).trim() == id;
        let other = (1..self.rows.len()).find(same)?;
        Some(format!("Row {} is named {id} too", self.rows[other].number))
    }

    /// The names that are there twice, for the whole table at once.
    pub fn problems(&self) -> std::collections::HashSet<usize> {
        let mut first = std::collections::HashMap::new();
        let mut wrong = std::collections::HashSet::new();
        for row in (1..self.rows.len()).filter(|row| !self.is_note_row(*row)) {
            let id = self.cell(row, self.key).trim();
            if id.is_empty() {
                wrong.insert(row);
            } else if let Some(before) = first.insert(id, row) {
                wrong.extend([before, row]);
            }
        }
        wrong
    }

    /// A name for a new row that no other has: `sword-2`.
    pub fn new_id(&self, like: &str) -> String {
        let like = if like.trim().is_empty() { "new" } else { like.trim() };
        let stem = like
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .trim_end_matches('-');
        let there = |id: &str| (1..self.rows.len()).any(|row| self.cell(row, self.key).trim() == id);
        (2..)
            .map(|n| format!("{stem}-{n}"))
            .find(|id| !there(id))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_changes_is_written() {
        let text = "\u{feff}id;name;\"price\"\r\nbow;\"Short; bow\";65\r\n\r\naxe;Axe\r\n";
        let table = Table::read(text).unwrap();
        assert_eq!(
            (table.cell(1, 1), table.columns, table.rows[2].number),
            ("Short; bow", 3, 4)
        );
        let set = |row, column, new: &str| (row, column, new.to_string());
        assert_eq!(
            table.with(&[set(1, 1, "Bow"), set(2, 2, "30"), set(1, 0, "a;b")]),
            text.replace("bow;\"Short; bow\"", "\"a;b\";\"Bow\"")
                .replace("axe;Axe", "axe;Axe;30")
        );
        assert_eq!(
            table.with(&[set(2, 3, "x"), set(2, 2, "30")]),
            text.replace("axe;Axe", "axe;Axe;30;x")
        );
        assert_eq!(table.with_row(1, "sling"), text.replace("65\r\n", "65\r\nsling;;\r\n"));
        assert_eq!(table.without(1, 1), text.replace("bow;\"Short; bow\";65\r\n", ""));
        assert_eq!(Table::read("id\na").unwrap().with_row(1, "b"), "id\na\nb\n");
        let twice = Table::read("id,a\nb,1\nb,2\n#,3\n,4\n").unwrap();
        assert_eq!(twice.problems(), [1, 2, 4].into());
        assert!(twice.problem(1).unwrap().contains("Row 3") && twice.problem(3).is_none());
        assert_eq!(twice.new_id("b"), "b-2");
    }
}
