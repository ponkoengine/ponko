//! `ponko strings`: a game's texts as one table for a spreadsheet, and back
//! into a file for each language, with what is missing, unused or there twice.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use ponko_base::csv;
use ponko_base::plural::{PluralCategory, plural_categories};
use serde_json::Value;

use ponko_cli::json_patch::{self, Way};

pub(crate) const USAGE: &str = "\
ponko strings: all texts of a game in one table, and back

Usage:
  ponko strings export [<folder>] [--out <file.csv>]
  ponko strings import <file.csv> [<folder>]
  ponko strings check [<folder>]

<folder> holds the languages (default: assets/lang).

  export   Write a CSV with a row for each text and a column for each
           language (default: texts.csv), for a spreadsheet or translators.
           As assets/lang/texts.csv the game loads it as it is
  import   Write the texts of such a table into the languages' JSON files.
           An empty cell changes nothing; a new column makes a new file
  check    Only list what is missing in a language, what no file of the
           project asks for, and which texts are there twice. The other two
           list it too

Guide: https://ponko.dev/guide/localization.html#one-table-for-all-languages";

/// What the engine reads of a language beside its texts.
const FACTS: [&str; 7] = ["name", "direction", "plural", "decimal", "group", "digits", "font"];

/// How many of a kind are listed.
const SHOWN: usize = 20;

/// The texts of one language, in the order of its file.
#[derive(Default)]
struct Language {
    code: String,
    /// `name`, `font` and the like.
    facts: Vec<(String, String)>,
    /// By key, plural forms as `key#one`.
    texts: BTreeMap<String, String>,
}

/// All languages; the first is the original.
#[derive(Default)]
struct Book {
    keys: Vec<String>,
    languages: Vec<Language>,
    /// The columns of a table that only people read, `#where`: by key.
    notes: Vec<(String, BTreeMap<String, String>)>,
}

pub(crate) fn run(args: &[String], cwd: &Path) -> Result<String, String> {
    let mut out = None;
    let mut rest = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--out" | "-o" => out = Some(args.next().ok_or("--out needs a file")?.clone()),
            other if other.starts_with('-') => return Err(format!("unknown option `{other}`\n\n{USAGE}")),
            other => rest.push(other),
        }
    }
    let folder = |at: usize| cwd.join(rest.get(at).copied().unwrap_or("assets/lang"));
    let most = if rest.first() == Some(&"import") { 3 } else { 2 };
    if rest.len() > most || (out.is_some() && rest.first() != Some(&"export")) {
        return Err(USAGE.to_string());
    }
    match rest.first() {
        Some(&"export") => {
            let folder = folder(1);
            let book = Book::of(&folder)?;
            let out = cwd.join(out.as_deref().unwrap_or("texts.csv"));
            std::fs::write(&out, book.table()).map_err(|e| format!("can't write {}: {e}", out.display()))?;
            let (texts, codes) = (book.count(), book.codes().join(", "));
            let report = book.report(&folder);
            Ok(format!("{}: {texts} texts in {codes}\n{report}", out.display()))
        }
        Some(&"import") => {
            let file = cwd.join(rest.get(1).ok_or(USAGE)?);
            let folder = folder(2);
            let written = Book::read(&file)?.into_files(&folder)?;
            let report = Book::of(&folder)?.report(&folder);
            Ok(format!("{written}\n{report}"))
        }
        Some(&"check") => {
            let folder = folder(1);
            Ok(Book::of(&folder)?.report(&folder))
        }
        _ => Err(USAGE.to_string()),
    }
}

/// A language's file, if `text` is one.
fn language(text: &str) -> Option<(Language, Vec<String>)> {
    let whole: Value = serde_json::from_str(text).ok()?;
    whole["strings"].as_object()?;
    let mut of = Language {
        code: whole["language"].as_str()?.to_string(),
        ..Language::default()
    };
    let mut keys = Vec::new();
    json_patch::walk(text, &mut |way, _, word| {
        let key = match way {
            [Way::Key(fact)] if FACTS.contains(&fact.as_str()) => {
                of.facts.push((fact.clone(), word.to_string()));
                return;
            }
            [Way::Key(strings), Way::Key(key)] if strings == "strings" => key.clone(),
            [Way::Key(strings), Way::Key(key), Way::Key(form)] if strings == "strings" => format!("{key}#{form}"),
            _ => return,
        };
        keys.push(key.clone());
        of.texts.insert(key, word.to_string());
    });
    Some((of, keys))
}

impl Book {
    /// The languages in `folder`: a JSON file for each, or one table.
    fn of(folder: &Path) -> Result<Self, String> {
        let list = std::fs::read_dir(folder).map_err(|e| format!("can't read {}: {e}", folder.display()))?;
        let mut files: Vec<PathBuf> = list.flatten().map(|file| file.path()).collect();
        files.sort();
        let mut book = Self::default();
        let mut keys = Vec::new();
        for file in files.iter().filter(|f| f.extension().is_some_and(|e| e == "json")) {
            let text = std::fs::read_to_string(file).map_err(|e| format!("can't read {}: {e}", file.display()))?;
            if let Some((language, own)) = language(&text) {
                keys.push(own);
                book.languages.push(language);
            }
        }
        if book.languages.is_empty() {
            let table = files.iter().find(|f| f.extension().is_some_and(|e| e == "csv"));
            return match table {
                Some(table) => Self::read(table),
                None => Err(format!("{} has no languages: files such as en.json", folder.display())),
            };
        }
        // The project says which is the original.
        let project = folder.parent().map(|assets| assets.join("project.json"));
        let project = project.and_then(|file| std::fs::read(file).ok());
        let project: Value = project
            .and_then(|p| serde_json::from_slice(&p).ok())
            .unwrap_or_default();
        let listed: Vec<&str> = project["languages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let rank = |code: &str| {
            (
                listed.iter().position(|l| *l == code).unwrap_or(usize::MAX),
                code != "en",
            )
        };
        let mut all: Vec<(Language, Vec<String>)> = book.languages.into_iter().zip(keys).collect();
        all.sort_by_key(|(language, _)| rank(&language.code));
        // Each new key goes behind the one it stands behind in its file.
        let mut order: Vec<String> = Vec::new();
        let mut known = HashSet::new();
        for (_, own) in &all {
            let mut at = 0;
            for key in own {
                if known.insert(key.clone()) {
                    order.insert(at, key.clone());
                    at += 1;
                } else {
                    at = order.iter().position(|k| k == key).map_or(order.len(), |i| i + 1);
                }
            }
        }
        Ok(Self {
            keys: order,
            languages: all.into_iter().map(|(language, _)| language).collect(),
            notes: Vec::new(),
        })
    }

    /// The table in `file`.
    fn read(file: &Path) -> Result<Self, String> {
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let bytes = std::fs::read(file).map_err(|e| format!("can't read {}: {e}", file.display()))?;
        Self::from_table(&bytes).map_err(|e| format!("{name}: {e}"))
    }

    fn from_table(bytes: &[u8]) -> Result<Self, String> {
        let text = csv::decode(bytes)?;
        let rows = csv::rows(&text, csv::separator(&text))?;
        let (head, body) = rows.split_first().ok_or("it is empty")?;
        let names = csv::names(head)?;
        let keys = names.iter().position(Option::is_some).ok_or("row 1 has no names")?;
        let columns = names.iter().enumerate().filter(|(at, _)| *at != keys);
        let columns: Vec<(usize, &str)> = columns.filter_map(|(at, name)| Some((at, (*name)?))).collect();
        if columns.is_empty() {
            return Err("row 1: it has to name a language after the keys, such as key,en,de".into());
        }
        let mut book = Self {
            keys: Vec::new(),
            languages: columns
                .iter()
                .map(|(_, code)| Language {
                    code: (*code).to_string(),
                    ..Language::default()
                })
                .collect(),
            notes: Vec::new(),
        };
        let titles = head.cells.iter().enumerate();
        let notes = titles.filter(|(at, cell)| names[*at].is_none() && cell.text.trim().starts_with('#'));
        let notes: Vec<(usize, &str)> = notes.map(|(at, cell)| (at, cell.text.trim())).collect();
        book.notes
            .extend(notes.iter().map(|(_, title)| ((*title).to_string(), BTreeMap::new())));
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for row in body {
            let key = row.cells.get(keys).map_or("", |cell| cell.text.trim());
            if key.starts_with('#') || row.cells[0].text.trim_start().starts_with('#') {
                continue;
            }
            if key.is_empty() {
                return Err(format!("row {}: it has no key", row.number));
            }
            if let Some(before) = seen.insert(key.to_string(), row.number) {
                return Err(format!("row {}: \"{key}\" is in row {before} too", row.number));
            }
            if !key.starts_with('@') {
                book.keys.push(key.to_string());
            }
            for ((_, of), (at, _)) in book.notes.iter_mut().zip(&notes) {
                if let Some(note) = row.cells.get(*at).filter(|c| !c.text.is_empty()) {
                    of.insert(key.to_string(), note.text.clone());
                }
            }
            for (language, (at, _)) in book.languages.iter_mut().zip(&columns) {
                let Some(text) = row.cells.get(*at).map(|c| &c.text).filter(|t| !t.is_empty()) else {
                    continue;
                };
                match key.strip_prefix('@') {
                    Some(fact) => language.facts.push((fact.to_string(), text.clone())),
                    None => drop(language.texts.insert(key.to_string(), text.clone())),
                }
            }
        }
        Ok(book)
    }

    fn codes(&self) -> Vec<&str> {
        self.languages.iter().map(|l| l.code.as_str()).collect()
    }

    /// How many texts there are, one with plural forms once.
    fn count(&self) -> usize {
        let whole = |key: &String| key.split('#').next().unwrap_or(key).to_string();
        self.keys.iter().map(whole).collect::<HashSet<_>>().len()
    }

    /// The table with everything, as spreadsheets read it.
    fn table(&self) -> String {
        // The mark says that it is UTF-8, which Excel doesn't guess.
        let mut out = String::from("\u{feff}key");
        for code in self.codes() {
            let _ = write!(out, ",{}", csv::cell(code));
        }
        for (title, _) in &self.notes {
            let _ = write!(out, ",{}", csv::cell(title));
        }
        let mut facts: Vec<&str> = Vec::new();
        for (fact, _) in self.languages.iter().flat_map(|l| &l.facts) {
            if !facts.contains(&fact.as_str()) {
                facts.push(fact);
            }
        }
        for fact in facts {
            let _ = write!(out, "\r\n@{fact}");
            for language in &self.languages {
                let own = language.facts.iter().find(|(name, _)| name == fact);
                let _ = write!(out, ",{}", csv::cell(own.map_or("", |(_, text)| text)));
            }
            self.write_notes(&mut out, &format!("@{fact}"));
        }
        // A text that has forms in one language has them in all.
        let formed: HashSet<&str> = self
            .keys
            .iter()
            .filter_map(|key| Some(key.split_once('#')?.0))
            .collect();
        for key in &self.keys {
            if formed.contains(key.as_str()) {
                continue;
            }
            let _ = write!(out, "\r\n{}", csv::cell(key));
            let other = key.strip_suffix("#other");
            for language in &self.languages {
                let text = language.texts.get(key).or_else(|| language.texts.get(other?));
                let _ = write!(out, ",{}", csv::cell(text.map_or("", String::as_str)));
            }
            self.write_notes(&mut out, key);
        }
        out + "\r\n"
    }

    fn write_notes(&self, out: &mut String, key: &str) {
        for (_, notes) in &self.notes {
            let note = notes.get(key).map_or("", String::as_str);
            let _ = write!(out, ",{}", csv::cell(note));
        }
    }

    /// Writes the texts into the languages' files; says into which.
    fn into_files(self, folder: &Path) -> Result<String, String> {
        // By the code in it, which may not be the file's name.
        let mut there: BTreeMap<String, PathBuf> = BTreeMap::new();
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let text = std::fs::read_to_string(file.path()).unwrap_or_default();
            if let Some((language, _)) = language(&text) {
                there.insert(language.code, file.path());
            }
        }
        let mut new = Vec::new();
        for language in &self.languages {
            let code = &language.code;
            // It becomes the name of a file.
            if !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                return Err(format!("\"{code}\" is no language code, such as en or pt-BR"));
            }
            let file = there
                .get(code)
                .cloned()
                .unwrap_or_else(|| folder.join(format!("{code}.json")));
            let old = match there.contains_key(code) {
                true => std::fs::read_to_string(&file).map_err(|e| format!("can't read {}: {e}", file.display()))?,
                false if file.exists() => {
                    return Err(format!("{} is there and isn't the language {code}", file.display()));
                }
                false => format!("{{\n  \"language\": \"{code}\",\n  \"strings\": {{}}\n}}\n"),
            };
            let whole: Value = serde_json::from_str(&old).map_err(|e| format!("{}: {e}", file.display()))?;
            let mut text = old.clone();
            for (fact, value) in &language.facts {
                text = json_patch::set(&text, fact, Value::from(value.as_str()))?;
            }
            let mut sets: BTreeMap<String, Option<Value>> = BTreeMap::new();
            for (key, words) in &language.texts {
                let words = Value::from(words.as_str());
                match key.split_once('#') {
                    None => drop(sets.insert(key.clone(), Some(words))),
                    Some((key, form)) => {
                        if PluralCategory::from_name(form).is_none() {
                            return Err(format!("\"{form}\" of \"{key}#{form}\" is not a plural form"));
                        }
                        let was = &whole["strings"][key];
                        // One text for every number may stay one.
                        let one = form == "other"
                            && was.is_string()
                            && !language
                                .texts
                                .keys()
                                .any(|k| k.split_once('#').is_some_and(|(k, f)| k == key && f != "other"));
                        if one {
                            sets.insert(key.to_string(), Some(words));
                            continue;
                        }
                        let forms = sets
                            .entry(key.to_string())
                            .or_insert_with(|| Some(Value::Object(was.as_object().cloned().unwrap_or_default())));
                        if let Some(Value::Object(forms)) = forms {
                            forms.insert(form.to_string(), words);
                        }
                    }
                }
            }
            text = json_patch::patch(&text, "strings", &sets).map_err(|e| format!("{}: {e}", file.display()))?;
            if text != old || !there.contains_key(code) {
                new.push((file, text));
            }
        }
        if new.is_empty() {
            return Ok("The languages have all of it already".into());
        }
        std::fs::create_dir_all(folder).map_err(|e| format!("can't make {}: {e}", folder.display()))?;
        for (file, text) in &new {
            std::fs::write(file, text).map_err(|e| format!("can't write {}: {e}", file.display()))?;
        }
        let names: Vec<String> = new.iter().map(|(file, _)| file.display().to_string()).collect();
        Ok(format!("Wrote {}", names.join(", ")))
    }

    fn report(&self, folder: &Path) -> String {
        let whole = |key: &'_ str| key.split_once('#').map_or(key.to_string(), |(key, _)| key.to_string());
        let mut out = String::new();
        let mut list = |title: String, all: Vec<String>| {
            if !all.is_empty() {
                let more = all.len().saturating_sub(SHOWN);
                let _ = write!(
                    out,
                    "{title}: {}\n  {}",
                    all.len(),
                    all[..all.len() - more].join("\n  ")
                );
                if more > 0 {
                    let _ = write!(out, "\n  and {more} more");
                }
                out.push('\n');
            }
        };
        let mut seen = HashSet::new();
        let keys: Vec<String> = self
            .keys
            .iter()
            .map(|k| whole(k))
            .filter(|k| seen.insert(k.clone()))
            .collect();
        let formed: BTreeSet<String> = self.keys.iter().filter(|k| k.contains('#')).map(|k| whole(k)).collect();
        for language in &self.languages {
            let rules = language.facts.iter().find(|(fact, _)| fact == "plural");
            let forms = plural_categories(rules.map_or(&language.code, |(_, code)| code));
            let has = |key: &str| language.texts.get(key).is_some_and(|text| !text.is_empty());
            let mut missing = Vec::new();
            for key in &keys {
                let one = has(key);
                if !formed.contains(key) {
                    if !one {
                        missing.push(key.clone());
                    }
                    continue;
                }
                let lacks = forms
                    .iter()
                    .filter(|form| !(has(&format!("{key}#{form}")) || (one && **form == PluralCategory::Other)));
                missing.extend(lacks.map(|form| format!("{key}#{form}")));
            }
            list(format!("Missing in {}", language.code), missing);
        }
        let words = words_of(folder);
        if !words.is_empty() {
            // A key that is put together is known by how it begins: "item." + name
            let begins: Vec<&str> = words.iter().filter_map(|word| beginning(word)).collect();
            let used = |key: &str| words.contains(key) || begins.iter().any(|start| key.starts_with(start));
            let unused = keys.iter().filter(|key| !used(key)).cloned().collect();
            list("No file of the project asks for".into(), unused);
        }
        if let Some(original) = self.languages.first() {
            let mut same: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            for key in self.keys.iter().filter(|key| !key.contains('#')) {
                if let Some(text) = original.texts.get(key).filter(|text| !text.is_empty()) {
                    same.entry(text).or_default().push(key);
                }
            }
            let same = same.into_iter().filter(|(_, keys)| keys.len() > 1);
            let same = same.map(|(text, keys)| format!("\"{}\": {}", text.replace('\n', " "), keys.join(", ")));
            list(format!("The same text twice in {}", original.code), same.collect());
        }
        if out.is_empty() {
            return "Every text is there in every language, and used".into();
        }
        out.trim_end().to_string()
    }
}

/// What a word of the code says of a key that is put together: `item.` in
/// `"item."` and in `format!("item.{name}")`.
fn beginning(word: &str) -> Option<&str> {
    let start = word.split_once('{').map_or(word, |(start, _)| start);
    let ends = start.ends_with(['.', '_', '-', '/', ':']) && start.len() > 1;
    (ends && !start.contains(char::is_whitespace)).then_some(start)
}

/// Every text in quotes of the project around `folder`, without the languages.
fn words_of(folder: &Path) -> HashSet<String> {
    let folder = folder.canonicalize().unwrap_or_else(|_| folder.to_path_buf());
    let is_root = |f: &&Path| {
        ["Cargo.toml", "CMakeLists.txt"]
            .iter()
            .any(|name| f.join(name).is_file())
    };
    let mut words = HashSet::new();
    let Some(root) = folder.ancestors().find(is_root) else {
        return words;
    };
    let mut left = vec![root.to_path_buf()];
    while let Some(now) = left.pop() {
        for entry in std::fs::read_dir(&now).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                if path != folder && name != "target" && !name.starts_with('.') {
                    left.push(path);
                }
                continue;
            }
            let ending = name.rsplit('.').next().unwrap_or("");
            if !["rs", "json", "cpp", "hpp", "cc", "c", "h"].contains(&ending) {
                continue;
            }
            let text = std::fs::read(&path).unwrap_or_default();
            // A quote with a backslash belongs to the word; keys have none.
            let text = String::from_utf8_lossy(&text).replace("\\\"", "'");
            for line in text.lines() {
                // Both ways, as a lone quote ('"') turns inside and outside around.
                words.extend(line.split('"').skip(1).map(str::to_string));
            }
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_go_out_as_one_table_and_come_back() {
        let root = std::env::temp_dir().join(format!("ponko-strings-{}", std::process::id()));
        let folder = root.join("assets/lang");
        std::fs::create_dir_all(&folder).unwrap();
        let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
        write("Cargo.toml", "");
        write(
            "main.rs",
            r#"get("menu.play"); format!("item.{name}"); get("hud.coins")"#,
        );
        let en = "{\n  \"language\": \"en\",\n  \"name\": \"English\",\n  \"strings\": {\n    \"menu.play\": \"Play\",\n    \"hud.coins\": { \"one\": \"a coin\", \"other\": \"{count} coins\" },\n    \"item.bow\": \"Bow, short\",\n    \"old\": \"Play\"\n  }\n}\n";
        write("assets/lang/en.json", en);
        write(
            "assets/lang/pl.json",
            r#"{ "language": "pl", "strings": { "menu.play": "Graj", "hud.coins": { "one": "moneta", "other": "monet" } } }"#,
        );
        let ask = |args: &[&str]| run(&args.iter().map(ToString::to_string).collect::<Vec<_>>(), &root);
        let said = ask(&["export"]).unwrap();
        assert!(
            said.contains("Missing in pl: 4\n  hud.coins#few\n  hud.coins#many\n  item.bow\n  old"),
            "{said}"
        );
        assert!(said.contains("No file of the project asks for: 1\n  old"), "{said}");
        assert!(said.contains("twice in en: 1\n  \"Play\": menu.play, old"), "{said}");
        let table = std::fs::read_to_string(root.join("texts.csv")).unwrap();
        assert_eq!(
            table.trim_start_matches('\u{feff}').replace("\r\n", "\n"),
            "key,en,pl\n@name,English,\nmenu.play,Play,Graj\nhud.coins#one,a coin,moneta\n\
             hud.coins#other,{count} coins,monet\nitem.bow,\"Bow, short\",\nold,Play,\n"
        );
        // What a table says for translators stays in it.
        let noted = "key,en,#where\r\na#one,A,the bag\r\na#other,As,\r\n";
        let book = Book::from_table(noted.as_bytes()).unwrap();
        assert_eq!((book.count(), book.table().trim_start_matches('\u{feff}')), (1, noted));
        // What nobody changed stays as it is, to the byte.
        assert!(ask(&["import", "texts.csv"]).unwrap().contains("all of it already"));
        write("texts.csv", "key;pl;hr\nhud.coins#few;monety;\nitem.bow;Łuk;Luk\n");
        ask(&["import", "texts.csv"]).unwrap();
        assert_eq!(std::fs::read_to_string(folder.join("en.json")).unwrap(), en);
        let of = |code: &str| {
            let text = std::fs::read_to_string(folder.join(format!("{code}.json"))).unwrap();
            serde_json::from_str::<Value>(&text).unwrap()["strings"].clone()
        };
        assert_eq!(of("pl")["hud.coins"]["few"], "monety");
        assert_eq!(
            (&of("pl")["menu.play"], &of("hr")["item.bow"]),
            (&"Graj".into(), &"Luk".into())
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
