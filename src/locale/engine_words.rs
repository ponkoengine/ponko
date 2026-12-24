//! The engine's own words (the options page, the names of keys and buttons)
//! in the languages it comes with: string tables in `assets/ponko/lang/`,
//! for a game whose own tables don't have them.

use std::borrow::Cow;
use std::sync::OnceLock;

use super::{StringTable, Strings};

/// The languages, each with its table: the same keys in all of them.
const FILES: [(&str, &str); 12] = [
    ("de", include_str!("../../assets/ponko/lang/de.json")),
    ("es", include_str!("../../assets/ponko/lang/es.json")),
    ("fr", include_str!("../../assets/ponko/lang/fr.json")),
    ("it", include_str!("../../assets/ponko/lang/it.json")),
    ("ja", include_str!("../../assets/ponko/lang/ja.json")),
    ("ko", include_str!("../../assets/ponko/lang/ko.json")),
    ("pl", include_str!("../../assets/ponko/lang/pl.json")),
    ("pt", include_str!("../../assets/ponko/lang/pt.json")),
    ("ru", include_str!("../../assets/ponko/lang/ru.json")),
    ("tr", include_str!("../../assets/ponko/lang/tr.json")),
    ("uk", include_str!("../../assets/ponko/lang/uk.json")),
    ("zh", include_str!("../../assets/ponko/lang/zh.json")),
];

/// The engine's table for `language`: `"pt"` also for `"pt-BR"`. Traditional
/// Chinese has none, as `"zh"` is written in the simplified way.
fn table(language: &str) -> Option<&'static StringTable> {
    static READ: [OnceLock<Option<StringTable>>; FILES.len()] = [const { OnceLock::new() }; FILES.len()];
    let mut parts = language.split(['-', '_']);
    let plain = parts.next()?;
    let traditional = |part: &str| ["tw", "hk", "mo", "hant"].contains(&part.to_ascii_lowercase().as_str());
    if plain.eq_ignore_ascii_case("zh") && parts.any(traditional) {
        return None;
    }
    let at = FILES.iter().position(|(name, _)| plain.eq_ignore_ascii_case(name))?;
    let read = || match StringTable::from_json(FILES[at].1) {
        Ok(table) => Some(table),
        Err(e) => {
            ponko_base::say!(Error, "the engine's own words in {plain:?}: {e}");
            None
        }
    };
    READ[at].get_or_init(read).as_ref()
}

/// The engine's word for `key`: the game's in its current language, the
/// engine's in that language, the game's in its first one. `None`: the
/// caller's own English.
pub(crate) fn find<'a>(strings: Option<&'a Strings>, key: &'a str) -> Option<Cow<'a, str>> {
    let strings = strings?;
    if !strings.speaks(key)
        && let Some(table) = table(strings.language())
        && let Some(text) = table.text(key)
    {
        return Some(Cow::Borrowed(text));
    }
    strings.contains(key).then(|| strings.get(key))
}

/// In a debug build, says once for each language the engine has no words in
/// what the game's table for it lacks.
#[cfg(debug_assertions)]
pub(crate) fn say_missing(strings: Option<&Strings>) {
    static SAID: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let Some(strings) = strings else { return };
    let language = strings.language();
    if language.is_empty() || strings.pseudo.is_some() || language.starts_with("en") || table(language).is_some() {
        return;
    }
    let mut said = SAID.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if said.iter().any(|s| s == language) {
        return;
    }
    said.push(language.to_string());
    let all = table(FILES[0].0).into_iter().flat_map(StringTable::iter_keys);
    let missing: Vec<&str> = all.filter(|key| !strings.speaks(key)).collect();
    if !missing.is_empty() {
        ponko_base::say!(
            Warn,
            "the engine's own words, as on the options page, are partly in English: it has none in \
             {language:?}, and the game's table for that language lacks {}",
            missing.join(", ")
        );
    }
}
