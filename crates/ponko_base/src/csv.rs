//! Tables as spreadsheets write them: commas, semicolons or tabs between the
//! cells, quotes around what has one of them or a line break in it.

use std::borrow::Cow;
use std::ops::Range;

/// A cell: its text, and where it stands in the file, quotes included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    /// What a spreadsheet shows.
    pub text: String,
    /// Its bytes in the file.
    pub at: Range<usize>,
}

/// A row that has something in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Its number in a spreadsheet, from 1. Not the line in the file: a cell
    /// may have line breaks.
    pub number: usize,
    /// From the first column on; empty ones at the end may be left out.
    pub cells: Vec<Cell>,
}

/// The bytes of a table as text: UTF-8, or the UTF-16 that Excel's "Unicode
/// Text" is.
///
/// # Errors
/// What to do about another encoding, and the line where it shows.
pub fn decode(bytes: &[u8]) -> Result<Cow<'_, str>, String> {
    let wide = |big: bool| {
        let units = bytes[2..].as_chunks().0.iter().map(|two| {
            if big {
                u16::from_be_bytes(*two)
            } else {
                u16::from_le_bytes(*two)
            }
        });
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect::<String>()
    };
    match bytes {
        [0xff, 0xfe, ..] => return Ok(Cow::Owned(wide(false))),
        [0xfe, 0xff, ..] => return Ok(Cow::Owned(wide(true))),
        _ => {}
    }
    std::str::from_utf8(bytes).map(Cow::Borrowed).map_err(|e| {
        let line = bytes[..e.valid_up_to()].iter().filter(|b| **b == b'\n').count() + 1;
        format!("line {line}: a letter that isn't UTF-8. Save the table as \"CSV UTF-8\"")
    })
}

/// What stands between the cells of `text`: a comma, a semicolon or a tab,
/// whichever its first row has most of.
#[must_use]
pub fn separator(text: &str) -> char {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // Excel's own way to say it, in a line of its own.
    if let Some(said) = text
        .strip_prefix("sep=")
        .and_then(|rest| rest.chars().next())
        .filter(|c| [',', ';', '\t'].contains(c))
    {
        return said;
    }
    let mut counts = [(',', 0usize), (';', 0), ('\t', 0)];
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            '\n' if !quoted => break,
            c if !quoted => {
                for (between, count) in &mut counts {
                    *count += usize::from(*between == c);
                }
            }
            _ => {}
        }
    }
    let [comma, others @ ..] = counts;
    others.into_iter().fold(comma, |a, b| if b.1 > a.1 { b } else { a }).0
}

/// The rows of a table with `between` its cells. Empty ones are left out,
/// and count in the numbers of the others.
///
/// # Errors
/// Says in which row a quote has no end.
pub fn rows(text: &str, between: char) -> Result<Vec<Row>, String> {
    let mut start = if text.starts_with('\u{feff}') { 3 } else { 0 };
    if text[start..].starts_with("sep=") {
        start = text[start..].find('\n').map_or(text.len(), |end| start + end + 1);
    }
    let mut rows = Vec::new();
    let mut row = Row {
        number: 1,
        cells: Vec::new(),
    };
    let mut now = String::new();
    let mut quoted = false;
    let first = start;
    let mut chars = text[first..].char_indices().map(|(at, c)| (at + first, c)).peekable();
    let mut end = |row: &mut Row| {
        let next = Row {
            number: row.number + 1,
            cells: Vec::new(),
        };
        let done = std::mem::replace(row, next);
        if done.cells.iter().any(|cell| !cell.text.trim().is_empty()) {
            rows.push(done);
        }
    };
    while let Some((at, c)) = chars.next() {
        if quoted {
            match c {
                '"' if chars.next_if(|(_, c)| *c == '"').is_some() => now.push('"'),
                '"' => quoted = false,
                '\r' if chars.peek().is_some_and(|(_, c)| *c == '\n') => {}
                c => now.push(c),
            }
            continue;
        }
        match c {
            '"' if now.is_empty() => quoted = true,
            '\r' if chars.peek().is_none_or(|(_, c)| *c == '\n') => {}
            c if c == between || c == '\n' || c == '\r' => {
                let mut last = at;
                if c == '\n' && last > start && text.as_bytes()[last - 1] == b'\r' {
                    last -= 1;
                }
                row.cells.push(Cell {
                    text: std::mem::take(&mut now),
                    at: start..last,
                });
                start = at + c.len_utf8();
                if c != between {
                    end(&mut row);
                }
            }
            c => now.push(c),
        }
    }
    if quoted {
        return Err(format!("row {}: a quote has no end", row.number));
    }
    if start < text.len() || !row.cells.is_empty() {
        row.cells.push(Cell {
            text: now,
            at: start..text.trim_end_matches('\r').len().max(start),
        });
        end(&mut row);
    }
    Ok(rows)
}

/// `text` as a cell of a file, in quotes where it needs them.
#[must_use]
pub fn cell(text: &str) -> Cow<'_, str> {
    if text.contains([',', ';', '\t', '"', '\n', '\r']) || text.trim() != text {
        Cow::Owned(format!("\"{}\"", text.replace('"', "\"\"")))
    } else {
        Cow::Borrowed(text)
    }
}

/// The names in the first row of a table whose rows have names: `None` for a
/// column that is only for people (its name starts with `#`) or has no name.
///
/// # Errors
/// Two columns with one name.
pub fn names(head: &Row) -> Result<Vec<Option<&str>>, String> {
    let mut names: Vec<Option<&str>> = Vec::with_capacity(head.cells.len());
    for cell in &head.cells {
        let name = Some(cell.text.trim()).filter(|name| !name.is_empty() && !name.starts_with('#'));
        if name.is_some() && names.contains(&name) {
            return Err(format!(
                "row {}: two columns are named \"{}\"",
                head.number,
                cell.text.trim()
            ));
        }
        names.push(name);
    }
    Ok(names)
}

/// The columns' names, and the rows that aren't comments.
pub type Named<'a> = (Vec<Option<&'a str>>, usize, &'a [Row]);

/// Splits `all` into its head and body, and finds the column of the names.
///
/// # Errors
/// What is missing, in words.
pub fn head(all: &[Row]) -> Result<Named<'_>, String> {
    let (head, body) = all
        .split_first()
        .ok_or("it is empty: its first row has to name the columns")?;
    let names = names(head)?;
    let key = names
        .iter()
        .position(Option::is_some)
        .ok_or("row 1: it has to name the columns")?;
    Ok((names, key, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(text: &str) -> Vec<(usize, Vec<String>)> {
        let rows = rows(text, separator(text)).unwrap();
        for cell in rows.iter().flat_map(|row| &row.cells) {
            let own = &text[cell.at.clone()];
            assert_eq!(
                cell.text.contains('"') || own.starts_with('"'),
                own.contains('"'),
                "{own}"
            );
        }
        let texts = |row: Row| row.cells.into_iter().map(|cell| cell.text).collect();
        rows.into_iter().map(|row| (row.number, texts(row))).collect()
    }

    #[test]
    fn it_reads_what_spreadsheets_write() {
        let own = |cells: &[&str]| cells.iter().map(ToString::to_string).collect::<Vec<_>>();
        // Excel in Germany: a mark in front, semicolons, \r\n.
        assert_eq!(
            texts("\u{feff}id;name\r\nbow;\"Short; \"\"old\"\"\r\nbow\"\r\n;\r\n\r\naxe;a, b"),
            [
                (1, own(&["id", "name"])),
                (2, own(&["bow", "Short; \"old\"\nbow"])),
                (5, own(&["axe", "a, b"])),
            ]
        );
        assert_eq!(
            texts("sep=\t\na\tb,c,d\n1\t"),
            [(1, own(&["a", "b,c,d"])), (2, own(&["1", ""]))]
        );
        assert_eq!(texts("\"a;b;c\",d\n"), [(1, own(&["a;b;c", "d"]))]);
        assert_eq!(rows("a\n\"b\nc", ',').unwrap_err(), "row 2: a quote has no end");
        assert_eq!(cell("a \"b\""), "\"a \"\"b\"\"\"");
    }

    #[test]
    fn other_encodings_are_read_or_explained() {
        let wide: Vec<u8> = "\u{feff}a\tž".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode(&wide).unwrap(), "a\tž");
        assert!(
            decode(b"id\nM\xfcnze")
                .unwrap_err()
                .starts_with("line 2: a letter that isn't UTF-8")
        );
    }
}
