//! The quoted texts in a file and where they stand, for finding the names
//! of files in JSON, XML, Rust and shaders, and for changing them without
//! touching anything else.

use std::ops::Range;

/// How a file writes its quoted texts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    /// JSON, also TOML.
    Json,
    /// XML: no backslashes.
    Xml,
    /// Rust and WGSL, with comments and raw texts.
    Code,
    /// The atlas of a skeleton: no quotes, a name has a line of its own.
    Lines,
    /// A table: each cell may be a name.
    Cells,
}

impl Lang {
    /// The one of the file called `name`, if its texts can name files.
    pub fn of(name: &str) -> Option<Self> {
        let ending = name.rsplit('.').next()?.to_ascii_lowercase();
        Some(match ending.as_str() {
            "json" | "gltf" | "tmj" | "tsj" | "ldtk" | "toml" => Self::Json,
            "tmx" | "tsx" | "xml" => Self::Xml,
            "rs" | "wgsl" => Self::Code,
            "atlas" => Self::Lines,
            "csv" | "tsv" => Self::Cells,
            _ => return None,
        })
    }

    /// `text` as it stands between quotes.
    pub fn quoted(self, text: &str) -> String {
        match self {
            Self::Xml => text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;"),
            Self::Lines => text.to_string(),
            Self::Cells => ponko::csv::cell(text).into_owned(),
            Self::Json | Self::Code => text.replace('\\', "\\\\").replace('"', "\\\""),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Literal {
    pub text: String,
    /// The bytes between the quotes; of a cell with them.
    pub at: Range<usize>,
    /// Counted from 1.
    pub line: u32,
}

/// No name of a file is longer.
const LONGEST: usize = 400;

/// The cells of a table that are short enough to be names.
fn cells(bytes: &[u8]) -> Vec<Literal> {
    use ponko::csv;
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Vec::new();
    };
    let rows = csv::rows(text, csv::separator(text)).unwrap_or_default();
    let (mut line, mut before) = (1, 0);
    let mut all = Vec::new();
    for cell in rows.into_iter().flat_map(|row| row.cells) {
        line += count_lines(&bytes[before..cell.at.start]);
        before = cell.at.start;
        if !cell.text.is_empty() && cell.text.len() <= LONGEST {
            all.push(Literal {
                text: cell.text,
                at: cell.at,
                line,
            });
        }
    }
    all
}

/// The quoted texts of a file that are short enough to be names.
pub fn literals(bytes: &[u8], lang: Lang) -> Vec<Literal> {
    if lang == Lang::Lines {
        return lines(bytes);
    }
    if lang == Lang::Cells {
        return cells(bytes);
    }
    let mut found = Vec::new();
    let mut line = 1;
    let mut i = 0;
    let at = |i: usize| bytes.get(i).copied().unwrap_or(0);
    while i < bytes.len() {
        match bytes[i] {
            b'\n' => line += 1,
            b'/' if lang == Lang::Code && at(i + 1) == b'/' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'/' if lang == Lang::Code && at(i + 1) == b'*' => {
                let mut depth = 1;
                i += 2;
                while i < bytes.len() && depth > 0 {
                    match (bytes[i], at(i + 1)) {
                        (b'/', b'*') => (depth, i) = (depth + 1, i + 1),
                        (b'*', b'/') => (depth, i) = (depth - 1, i + 1),
                        (b'\n', _) => line += 1,
                        _ => {}
                    }
                    i += 1;
                }
                continue;
            }
            // A character, not a lifetime: '"' must not begin a text.
            b'\'' if lang == Lang::Code => {
                if at(i + 1) == b'\\' {
                    i += 3;
                } else if at(i + 2) == b'\'' {
                    i += 2;
                }
            }
            b'r' if lang == Lang::Code && (i == 0 || !is_word(bytes[i - 1])) && matches!(at(i + 1), b'"' | b'#') => {
                let hashes = bytes[i + 1..].iter().take_while(|b| **b == b'#').count();
                let start = i + 2 + hashes;
                if at(start - 1) == b'"' {
                    let mut end = start;
                    let closes = |end: usize| at(end) == b'"' && (1..=hashes).all(|k| at(end + k) == b'#');
                    while end < bytes.len() && !closes(end) {
                        end += 1;
                    }
                    push(&mut found, bytes, start..end, line, Lang::Xml);
                    line += count_lines(&bytes[start..end]);
                    i = end + hashes + 1;
                    continue;
                }
            }
            quote @ (b'"' | b'\'') if quote == b'"' || lang == Lang::Xml => {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len() && bytes[end] != quote {
                    end += if bytes[end] == b'\\' && lang != Lang::Xml { 2 } else { 1 };
                }
                let end = end.min(bytes.len());
                push(&mut found, bytes, start..end, line, lang);
                line += count_lines(&bytes[start..end]);
                i = end;
            }
            _ => {}
        }
        i += 1;
    }
    found
}

/// The lines that aren't `key: value`.
fn lines(bytes: &[u8]) -> Vec<Literal> {
    let mut found = Vec::new();
    let mut start = 0;
    for (n, line) in bytes.split(|b| *b == b'\n').enumerate() {
        let text = line.trim_ascii();
        if !text.is_empty() && !text.contains(&b':') {
            let at = start + (line.len() - line.trim_ascii_start().len());
            push(&mut found, bytes, at..at + text.len(), n as u32 + 1, Lang::Lines);
        }
        start += line.len() + 1;
    }
    found
}

const fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn count_lines(bytes: &[u8]) -> u32 {
    bytes.iter().filter(|b| **b == b'\n').count() as u32
}

fn push(found: &mut Vec<Literal>, bytes: &[u8], at: Range<usize>, line: u32, lang: Lang) {
    if at.len() > LONGEST {
        return;
    }
    let Ok(raw) = std::str::from_utf8(&bytes[at.clone()]) else {
        return;
    };
    let text = match lang {
        Lang::Xml if raw.contains('&') => raw
            .replace("&lt;", "<")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&"),
        Lang::Json | Lang::Code if raw.contains('\\') => {
            // What JSON can't read (Rust's `\0`) is no file's name.
            let Ok(text) = serde_json::from_str(&format!("\"{raw}\"")) else {
                return;
            };
            text
        }
        _ => raw.to_string(),
    };
    found.push(Literal { text, at, line });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str, lang: Lang) -> Vec<(String, u32)> {
        let list = literals(text.as_bytes(), lang);
        for one in &list {
            assert!(one.at.end <= text.len());
        }
        list.into_iter().map(|l| (l.text, l.line)).collect()
    }

    #[test]
    fn texts_are_found_where_they_are_and_not_in_comments() {
        let code = "// \"no.png\"\nlet a = 'x'; let q = '\"'; load(\"crab.png\"); /* \"no\" /* */ */\n\
                    fn f<'a>(s: &'a str) { load(r#\"a\"b.png\"#, \"\\\"c\\\".png\") }";
        let names: Vec<_> = found(code, Lang::Code);
        let expected = [("crab.png", 2), ("a\"b.png", 3), ("\"c\".png", 3)];
        assert_eq!(names, expected.map(|(n, l)| (n.to_string(), l)));
        let json = "{ \"texture\":\n \"sch\\u00f6n.png\" }";
        assert_eq!(found(json, Lang::Json)[1], ("schön.png".to_string(), 2));
        let atlas = "\nhero.png\r\nsize: 64, 64\narm\n";
        let first = &literals(atlas.as_bytes(), Lang::Lines)[0];
        assert_eq!((&atlas[first.at.clone()], first.line), ("hero.png", 2));
        let xml = "<image source=\"a&amp;b.png\" width='3'/>";
        assert_eq!(found(xml, Lang::Xml)[0].0, "a&b.png");
        let one = &literals(xml.as_bytes(), Lang::Xml)[0];
        assert_eq!(&xml[one.at.clone()], Lang::Xml.quoted(&one.text));
    }
}
