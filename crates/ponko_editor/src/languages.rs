//! The project's languages: files of texts as the engine reads them, one for
//! each language.

use serde_json::Value;

use crate::project::Project;

/// A file with the texts of one language.
#[derive(Debug, Clone, PartialEq)]
pub struct Language {
    pub file: String,
    /// `en`, `pt-BR`.
    pub code: String,
    /// What its speakers call it.
    pub title: String,
    pub rtl: bool,
    pub texts: Vec<String>,
}

/// The languages of the project, those with the shortest code first.
pub fn all(project: &Project) -> Vec<Language> {
    let of = |name: &String| {
        let text = std::fs::read(project.file(name)).ok()?;
        read(name, &serde_json::from_slice(&text).ok()?)
    };
    let files = project.assets.iter().map(|asset| &asset.name);
    let files = files.filter(|name| project.index.facts(name).is_some_and(|f| f.language));
    let mut all: Vec<Language> = files.filter_map(of).collect();
    all.sort_by(|a, b| a.code.cmp(&b.code).then(a.file.cmp(&b.file)));
    all
}

fn read(file: &str, whole: &Value) -> Option<Language> {
    let code = whole["language"].as_str()?.to_string();
    let mut texts = Vec::new();
    for text in whole["strings"].as_object()?.values() {
        match text {
            Value::String(text) => texts.push(text.clone()),
            // One for each form of a number.
            Value::Object(forms) => texts.extend(forms.values().filter_map(Value::as_str).map(str::to_string)),
            _ => {}
        }
    }
    let title = whole["name"].as_str().filter(|name| !name.is_empty());
    Some(Language {
        file: file.to_string(),
        title: title.unwrap_or(&code).to_string(),
        rtl: ponko::locale::StringTable::from_json(&whole.to_string()).is_ok_and(|t| t.is_rtl()),
        texts,
        code,
    })
}

/// The letters of a text: without what stands in for numbers and names.
pub fn letters(text: &str) -> impl Iterator<Item = char> + '_ {
    let mut deep = 0u32;
    text.chars().filter(move |c| {
        match c {
            '{' => deep += 1,
            '}' => {
                deep = deep.saturating_sub(1);
                return false;
            }
            _ => {}
        }
        deep == 0 && !c.is_whitespace() && !c.is_control() && !is_unseen(*c)
    })
}

/// Marks that say how a text runs, or how letters join: no font draws them.
fn is_unseen(c: char) -> bool {
    matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ad}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_drawn_counts_as_a_letter() {
        let all: String = letters("Tím {count:1} vyhrál\u{200f} {{a}}!").collect();
        assert_eq!(all, "Tímvyhrál!");
    }
}
