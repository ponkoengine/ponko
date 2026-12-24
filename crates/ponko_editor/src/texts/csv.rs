//! All languages as one table for translators, and back: a line for each
//! text, a column for each language, and a line for each plural form
//! (`hud.coins#one`). It is what spreadsheets write and read.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use ponko::locale::PluralCategory;

use super::{Book, FORMS, Set, Text};

/// The column with the notes; a name that begins with `#` is no language.
const NOTE: &str = "#note";

/// The table with the languages `of`, by their places in `book`.
pub fn write(book: &Book, of: &[usize]) -> String {
    // The mark says that it is UTF-8, which some spreadsheets don't guess.
    let mut out = String::from("\u{feff}key");
    let notes = book
        .keys
        .iter()
        .any(|key| book.note(key).is_some_and(|n| !n.text.is_empty()));
    if notes {
        out.push(',');
        out.push_str(NOTE);
    }
    for &at in of {
        let _ = write!(out, ",{}", cell(&book.tables[at].code));
    }
    out.push_str("\r\n");
    for key in &book.keys {
        let texts: Vec<Option<&Text>> = of.iter().map(|&at| book.tables[at].text(key)).collect();
        let forms = forms_of(book, of, &texts);
        let lines: Vec<Option<PluralCategory>> = if forms.is_empty() {
            vec![None]
        } else {
            forms.into_iter().map(Some).collect()
        };
        for form in lines {
            out.push_str(&match form {
                Some(form) => cell(&format!("{key}#{}", form.name())),
                None => cell(key),
            });
            if notes {
                let note = book.note(key).map_or("", |n| n.text.as_str());
                let _ = write!(out, ",{}", cell(note));
            }
            for text in &texts {
                let text = match (text, form) {
                    (Some(Text::One(text)), None | Some(PluralCategory::Other)) => text.as_str(),
                    (Some(Text::Forms(forms)), Some(form)) => forms.get(&form).map_or("", String::as_str),
                    _ => "",
                };
                let _ = write!(out, ",{}", cell(text));
            }
            out.push_str("\r\n");
        }
    }
    out
}

/// The forms a text has or needs in one of the languages; none for a text
/// that is the same for every number.
fn forms_of(book: &Book, of: &[usize], texts: &[Option<&Text>]) -> Vec<PluralCategory> {
    let mut all = BTreeSet::new();
    if texts.iter().any(|text| matches!(text, Some(Text::Forms(_)))) {
        for (&at, text) in of.iter().zip(texts) {
            all.extend(book.tables[at].forms().iter().copied());
            if let Some(Text::Forms(forms)) = text {
                all.extend(forms.keys().copied());
            }
        }
    }
    all.into_iter().collect()
}

fn cell(text: &str) -> String {
    let plain = !text.contains([',', ';', '\t', '"', '\n', '\r']) && text.trim() == text;
    if plain {
        text.to_string()
    } else {
        format!("\"{}\"", text.replace('"', "\"\""))
    }
}

/// A line of a table: its number in the file, and its cells.
pub type Line = (usize, Vec<String>);

/// The lines of a table as spreadsheets write it: with commas, semicolons or
/// tabs.
///
/// # Errors
/// As [`lines`].
pub fn read(text: &str) -> Result<Vec<Line>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let head = text.lines().next().unwrap_or("");
    let between = [',', ';', '\t']
        .into_iter()
        .max_by_key(|c| (head.matches(*c).count(), *c == ','));
    lines(text, between.unwrap_or(','))
}

/// The lines of a table with `between` its cells, which may be in quotes and
/// have line breaks in them.
///
/// # Errors
/// Says where a quote has no end.
pub fn lines(text: &str, between: char) -> Result<Vec<Line>, String> {
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut now = String::new();
    let (mut line, mut start) = (1, 1);
    let mut quoted: Option<usize> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        line += usize::from(c == '\n');
        if quoted.is_some() {
            match c {
                '"' if chars.next_if_eq(&'"').is_some() => now.push('"'),
                '"' => quoted = None,
                // As the engine's texts have them.
                '\r' if chars.peek() == Some(&'\n') => {}
                c => now.push(c),
            }
            continue;
        }
        match c {
            '"' if now.is_empty() => quoted = Some(line),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut now));
                rows.push((start, std::mem::take(&mut row)));
                start = line;
            }
            c if c == between => row.push(std::mem::take(&mut now)),
            c => now.push(c),
        }
    }
    if let Some(line) = quoted {
        return Err(format!("The quote in line {line} has no end"));
    }
    if !now.is_empty() || !row.is_empty() {
        row.push(now);
        rows.push((start, row));
    }
    rows.retain(|(_, row)| row.iter().any(|cell| !cell.trim().is_empty()));
    Ok(rows)
}

/// What a table would change.
#[derive(Debug, Default)]
pub struct Incoming {
    pub sets: Vec<Set>,
    /// Columns that are no language of the project.
    pub strange: Vec<String>,
    /// Lines that can't be used, and why.
    pub wrong: Vec<String>,
}

/// A text as its cells have it: without a form, and by form.
type Cells = (Option<String>, BTreeMap<PluralCategory, String>);

/// Compares a table with the texts as they are. An empty cell changes
/// nothing: it is a text that isn't translated yet.
///
/// # Errors
/// Says why it can't be read as a table of texts.
pub fn compare(book: &Book, text: &str) -> Result<Incoming, String> {
    let mut rows = read(text)?.into_iter();
    let (_, head) = rows.next().ok_or("It is empty")?;
    let mut incoming = Incoming::default();
    let mut columns: Vec<Option<usize>> = Vec::new();
    for name in head.iter().skip(1) {
        let name = name.trim();
        let is = |t: &super::Table| t.code.eq_ignore_ascii_case(name) || t.title == name;
        let at = book.tables.iter().position(is);
        if at.is_none() && !name.is_empty() && !name.starts_with('#') {
            incoming.strange.push(name.to_string());
        }
        columns.push(at);
    }
    if columns.iter().all(Option::is_none) {
        let codes: Vec<&str> = book.tables.iter().map(|t| t.code.as_str()).collect();
        return Err(format!(
            "Its first line has to name the languages: key,{}",
            codes.join(",")
        ));
    }
    let mut texts: BTreeMap<(String, usize), Cells> = BTreeMap::new();
    for (line, row) in rows {
        let whole = row[0].trim();
        if whole.is_empty() {
            incoming.wrong.push(format!("Line {line} has no key"));
            continue;
        }
        let (key, form) = match whole.rsplit_once('#') {
            Some((key, form)) if FORMS.iter().any(|f| f.name() == form) => (key, PluralCategory::from_name(form)),
            _ => (whole, None),
        };
        for (cell, column) in row.iter().skip(1).zip(&columns) {
            let Some(at) = column.filter(|_| !cell.is_empty()) else {
                continue;
            };
            let text = texts.entry((key.to_string(), at)).or_default();
            match form {
                Some(form) => drop(text.1.insert(form, cell.clone())),
                None => text.0 = Some(cell.clone()),
            }
        }
    }
    for ((key, at), (one, forms)) in texts {
        let table = &book.tables[at];
        let old = table.texts.get(&key);
        let new = match (one, old) {
            (Some(one), _) if forms.is_empty() => Text::One(one),
            // The line for `other` of a text that is the same for all.
            (_, Some(Text::One(_)) | None) if forms.len() == 1 && forms.contains_key(&PluralCategory::Other) => {
                let only_other = table.forms().len() == 1 || old.is_some();
                match forms {
                    forms if only_other => Text::One(forms.into_values().collect()),
                    forms => Text::Forms(forms),
                }
            }
            (_, Some(Text::Forms(before))) => {
                let mut all = before.clone();
                all.extend(forms);
                Text::Forms(all)
            }
            (_, _) => Text::Forms(forms),
        };
        if old != Some(&new) {
            incoming.sets.push((at, key, Some(new)));
        }
    }
    Ok(incoming)
}

#[cfg(test)]
mod tests {
    use super::super::Table;
    use super::*;

    fn book(tables: &[&str]) -> Book {
        let mut book = Book::default();
        for text in tables {
            book.tables.push(Table::read("lang/x.json", text.as_bytes(), None));
        }
        book.check();
        book
    }

    #[test]
    fn a_table_goes_out_and_comes_back_the_same() {
        let book = book(&[
            r#"{ "language": "en", "strings": { "a": "Say \"hi\", you", "b": " two\nlines", "c.c": {
                "one": "{count} coin", "other": "{count} coins" }, "d": "" } }"#,
            r#"{ "language": "ja", "strings": { "a": "x;y", "c.c": "{count} 枚" } }"#,
            r#"{ "language": "pl", "strings": { "c.c": { "one": "a", "few": "b", "many": "c", "other": "d" } } }"#,
        ]);
        let text = write(&book, &[0, 1, 2]);
        assert!(
            text.contains("c.c#few,,,b\r\n") && text.contains("c.c#other,{count} coins,{count} 枚,d"),
            "{text}"
        );
        assert_eq!(compare(&book, &text).unwrap().sets, []);
        // As a spreadsheet with other habits writes it.
        let other = "\"key\";en;JA;nl;#mine\nc.c#other;;{count} 個;x;y\r\nnew;New;\"\";;\n";
        let incoming = compare(&book, other).unwrap();
        assert_eq!(incoming.strange, ["nl"]);
        assert_eq!(
            incoming.sets,
            [
                (1, "c.c".into(), Some(Text::One("{count} 個".into()))),
                (0, "new".into(), Some(Text::One("New".into()))),
            ]
        );
    }

    #[test]
    fn a_table_that_is_none_says_so() {
        let book = book(&[r#"{ "language": "en", "strings": {} }"#]);
        assert!(compare(&book, "a,b\n1,2").unwrap_err().contains("key,en"));
        assert_eq!(read("a\n\"b\nc").unwrap_err(), "The quote in line 2 has no end");
    }
}
