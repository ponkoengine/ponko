//! The languages games are translated into: what their speakers call them,
//! and what the editor does, which hasn't got every letter.

/// Code, own name, English name; those with many players first.
pub const ALL: [(&str, &str, &str); 44] = [
    ("en", "English", "English"),
    ("de", "Deutsch", "German"),
    ("fr", "Français", "French"),
    ("es", "Español", "Spanish"),
    ("es-419", "Español (Latinoamérica)", "Spanish (Latin America)"),
    ("pt-BR", "Português (Brasil)", "Portuguese (Brazil)"),
    ("pt", "Português", "Portuguese"),
    ("it", "Italiano", "Italian"),
    ("zh-Hans", "简体中文", "Chinese (simplified)"),
    ("zh-Hant", "繁體中文", "Chinese (traditional)"),
    ("ja", "日本語", "Japanese"),
    ("ko", "한국어", "Korean"),
    ("ru", "Русский", "Russian"),
    ("uk", "Українська", "Ukrainian"),
    ("pl", "Polski", "Polish"),
    ("tr", "Türkçe", "Turkish"),
    ("ar", "العربية", "Arabic"),
    ("nl", "Nederlands", "Dutch"),
    ("sv", "Svenska", "Swedish"),
    ("da", "Dansk", "Danish"),
    ("nb", "Norsk bokmål", "Norwegian"),
    ("fi", "Suomi", "Finnish"),
    ("cs", "Čeština", "Czech"),
    ("sk", "Slovenčina", "Slovak"),
    ("hu", "Magyar", "Hungarian"),
    ("ro", "Română", "Romanian"),
    ("bg", "Български", "Bulgarian"),
    ("el", "Ελληνικά", "Greek"),
    ("hr", "Hrvatski", "Croatian"),
    ("sr", "Српски", "Serbian"),
    ("sl", "Slovenščina", "Slovenian"),
    ("lt", "Lietuvių", "Lithuanian"),
    ("lv", "Latviešu", "Latvian"),
    ("et", "Eesti", "Estonian"),
    ("he", "עברית", "Hebrew"),
    ("fa", "فارسی", "Persian"),
    ("hi", "हिन्दी", "Hindi"),
    ("th", "ไทย", "Thai"),
    ("vi", "Tiếng Việt", "Vietnamese"),
    ("id", "Bahasa Indonesia", "Indonesian"),
    ("ca", "Català", "Catalan"),
    ("eu", "Euskara", "Basque"),
    ("ga", "Gaeilge", "Irish"),
    ("cy", "Cymraeg", "Welsh"),
];

/// The English name of the language `code`: also of `de-AT`, by its first
/// part.
pub fn english(code: &str) -> Option<&'static str> {
    let of = |code: &str| {
        ALL.iter()
            .find(|(c, ..)| c.eq_ignore_ascii_case(code))
            .map(|(.., name)| *name)
    };
    of(code).or_else(|| of(code.split(['-', '_']).next()?))
}

/// What its speakers call the language `code`.
pub fn own(code: &str) -> Option<&'static str> {
    ALL.iter()
        .find(|(c, ..)| c.eq_ignore_ascii_case(code))
        .map(|(_, name, _)| *name)
}

/// `de`, `pt-BR`, `zh-Hans`.
pub fn is_code(text: &str) -> bool {
    let mut parts = text.split('-');
    let language = parts.next().unwrap_or("");
    (2..=3).contains(&language.len())
        && language.chars().all(|c| c.is_ascii_lowercase())
        && parts.all(|part| (2..=8).contains(&part.len()) && part.chars().all(|c| c.is_ascii_alphanumeric()))
}
