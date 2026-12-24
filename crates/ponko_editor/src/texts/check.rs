//! What is wrong with a translation, which a player would see first.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::time::SystemTime;

use eframe::egui::FontDefinitions;
use ponko::locale::{PluralCategory, arguments};

use super::{Table, Text};
use crate::languages::letters;
use crate::project::{AssetKind, Project};

#[derive(Debug, Clone, PartialEq)]
pub enum Problem {
    /// The original shows `{name}`, this or one of its forms doesn't.
    Lost(String),
    /// It asks for `{name}`, which the original has no word of.
    Unknown(String),
    /// A bracket that is never closed.
    Open,
    /// The language has this form, the text doesn't.
    NoForm(PluralCategory),
    /// The text has this form, the language never asks for it.
    NeedlessForm(PluralCategory),
    /// No font of the language has these.
    Letters(String),
}

impl Problem {
    pub fn words(&self) -> String {
        match self {
            Self::Lost(name) => format!("{{{name}}} of the original is missing"),
            Self::Unknown(name) => format!("The original has no {{{name}}}"),
            Self::Open => "A { is never closed. Write {{ for a bracket that is shown".into(),
            Self::NoForm(form) => format!("The text for \"{}\" is missing", form.name()),
            Self::NeedlessForm(form) => format!("This language never uses the form \"{}\"", form.name()),
            Self::Letters(letters) => {
                let all: Vec<String> = letters.chars().take(20).map(|c| c.to_string()).collect();
                format!("The font hasn't got {}", all.join(" "))
            }
        }
    }
}

/// What is wrong with `text` of `table`, a translation of `original`.
pub fn problems(table: &Table, text: &Text, original: Option<&Text>, lacks: &BTreeSet<char>) -> Vec<Problem> {
    let mut all = Vec::new();
    // The number picks the form, so a text may leave it out ("a coin").
    let counts = |text: &Text| matches!(text, Text::Forms(_));
    let asks = |text: &Text| text.all().any(|t| t.contains('{'));
    if let Some(original) = original.filter(|original| asks(original) || asks(text)) {
        let names = |text: &Text| {
            text.all()
                .flat_map(arguments)
                .map(str::to_string)
                .collect::<BTreeSet<_>>()
        };
        let (own, wanted) = (names(text), names(original));
        // Each form has to say all that every form of the original says.
        let of = |text: &str| arguments(text).into_iter().map(str::to_string).collect::<BTreeSet<_>>();
        let common = original.all().map(of).reduce(|a, b| &a & &b).unwrap_or_default();
        let short = |name: &&String| {
            text.all()
                .filter(|t| !t.is_empty())
                .any(|text| !of(text).contains(*name))
        };
        let lost: BTreeSet<&String> = wanted.difference(&own).chain(common.iter().filter(short)).collect();
        for name in lost {
            if !(name == "count" && counts(text)) {
                all.push(Problem::Lost(name.clone()));
            }
        }
        for name in own.difference(&wanted) {
            if !(name == "count" && (counts(text) || counts(original))) {
                all.push(Problem::Unknown(name.clone()));
            }
        }
    }
    if text.all().any(is_open) {
        all.push(Problem::Open);
    }
    let forms = table.forms();
    match text {
        Text::Forms(own) => {
            let there = |form| own.get(form).is_some_and(|text| !text.is_empty());
            all.extend(forms.iter().filter(|f| !there(f)).map(|f| Problem::NoForm(*f)));
            all.extend(
                own.keys()
                    .filter(|f| !forms.contains(f))
                    .map(|f| Problem::NeedlessForm(*f)),
            );
        }
        Text::One(_) if original.is_some_and(counts) && forms.len() > 1 => {
            let needed = forms.iter().filter(|f| **f != PluralCategory::Other);
            all.extend(needed.map(|f| Problem::NoForm(*f)));
        }
        Text::One(_) => {}
    }
    if !lacks.is_empty() {
        let own: BTreeSet<char> = text.all().flat_map(letters).filter(|c| lacks.contains(c)).collect();
        if !own.is_empty() {
            all.push(Problem::Letters(own.into_iter().collect()));
        }
    }
    all
}

/// Whether a `{` of `text` has no end.
fn is_open(text: &str) -> bool {
    let mut rest = text;
    while let Some(at) = rest.find('{') {
        let after = &rest[at + 1..];
        if let Some(shown) = after.strip_prefix('{') {
            rest = shown;
            continue;
        }
        match after.find('}') {
            Some(close) => rest = &after[close + 1..],
            None => return true,
        }
    }
    false
}

type Stamp = Option<(u64, Option<SystemTime>)>;

/// Which letters the languages lack.
#[derive(Default)]
pub struct Letters {
    /// By file; the engine's own font under no name.
    fonts: BTreeMap<String, (Stamp, HashSet<char>)>,
    lacks: Vec<BTreeSet<char>>,
    none: BTreeSet<char>,
}

impl Letters {
    /// Reads the fonts that changed; whether some letters came or went.
    pub fn look(&mut self, project: &Project, tables: &[Table]) -> bool {
        let of = |bytes: &[u8]| {
            let font = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default());
            font.map(|f| f.chars().keys().copied().collect::<HashSet<char>>())
                .unwrap_or_default()
        };
        if !self.fonts.contains_key("") {
            let fonts = FontDefinitions::default();
            // The one the engine falls back to is among egui's.
            let own = fonts
                .font_data
                .get("Ubuntu-Light")
                .map(|font| of(font.font.as_ref().as_ref()));
            self.fonts.insert(String::new(), (None, own.unwrap_or_default()));
        }
        // A game that loads fonts itself may show any text in them.
        let in_code = |name: &&str| project.index.uses(name).iter().any(|u| u.file.ends_with(".rs"));
        let fonts = project
            .assets
            .iter()
            .filter(|a| a.kind == AssetKind::Font)
            .map(|a| a.name.as_str());
        let loaded: Vec<&str> = fonts.filter(in_code).collect();
        let mut lacks = Vec::with_capacity(tables.len());
        for table in tables {
            let names: Vec<&str> = match &table.font {
                Some(font) => vec![font.as_str(), ""],
                None => loaded.iter().copied().chain([""]).collect(),
            };
            for &name in names.iter().filter(|name| !name.is_empty()) {
                let stamp = project.asset(name).map(|a| (a.size, a.changed));
                if self.fonts.get(name).is_none_or(|(of, _)| *of != stamp) {
                    let has = std::fs::read(project.file(name))
                        .map(|bytes| of(&bytes))
                        .unwrap_or_default();
                    self.fonts.insert(name.to_string(), (stamp, has));
                }
            }
            let has = |c: &char| {
                names
                    .iter()
                    .any(|name| self.fonts.get(*name).is_some_and(|(_, has)| has.contains(c)))
            };
            lacks.push(table.letters.iter().copied().filter(|c| !has(c)).collect());
        }
        let changed = self.lacks != lacks;
        self.lacks = lacks;
        changed
    }

    pub fn lacks(&self, at: usize) -> &BTreeSet<char> {
        self.lacks.get(at).unwrap_or(&self.none)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(code: &str, original: &str, text: &str) -> Vec<Problem> {
        let read = |code: &str, text: &str| {
            let whole = format!(r#"{{ "language": "{code}", "strings": {{ "a": {text} }} }}"#);
            Table::read("a.json", whole.as_bytes(), None)
        };
        let (from, to) = (read("en", original), read(code, text));
        problems(&to, &to.texts["a"], from.texts.get("a"), &BTreeSet::from(['ß']))
    }

    #[test]
    fn a_wrong_bracket_and_a_form_that_is_missing_are_found() {
        use Problem::*;
        assert_eq!(
            found("de", r#""{n} to {who}""#, r#""{n} an {wer}: {{x}""#),
            [Lost("who".into()), Unknown("wer".into()),]
        );
        assert_eq!(
            found("de", r#""{n}""#, r#""Spaß {n""#),
            [Lost("n".into()), Open, Letters("ß".into())]
        );
        let coins = r#"{ "one": "a coin", "other": "{count} coins" }"#;
        assert_eq!(
            found("de", coins, r#"{ "one": "eine Münze", "other": "{count} Münzen" }"#),
            []
        );
        let timed = r#"{ "one": "{count} in {s}", "other": "{count} in {s}" }"#;
        assert_eq!(
            found("de", timed, r#"{ "one": "{count} in {s}", "other": "{count} in" }"#),
            [Lost("s".into())]
        );
        assert_eq!(found("ja", coins, r#""{count} 枚""#), []);
        assert_eq!(
            found(
                "pl",
                coins,
                r#"{ "one": "a", "two": "x", "few": "{count} b", "many": "c", "other": "d" }"#
            ),
            [NeedlessForm(PluralCategory::Two)]
        );
        assert_eq!(found("de", coins, r#""{count} Münzen""#), [NoForm(PluralCategory::One)]);
    }
}
