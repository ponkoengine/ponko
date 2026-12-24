//! Which letters the on-screen keyboard has in which language, and what
//! holding a key offers.

/// The letters of a keyboard, row by row.
pub(super) struct Rows {
    pub letters: [&'static str; 3],
    /// The alphabet isn't the Latin one: a key switches to Latin letters
    /// (an address, a code) and back.
    pub other_alphabet: bool,
}

const fn latin(letters: [&'static str; 3]) -> Rows {
    Rows {
        letters,
        other_alphabet: false,
    }
}

const fn other(letters: [&'static str; 3]) -> Rows {
    Rows {
        letters,
        other_alphabet: true,
    }
}

pub(super) const LATIN: Rows = latin(["qwertyuiop", "asdfghjkl", "zxcvbnm"]);
const GERMAN: Rows = latin(["qwertzuiopü", "asdfghjklöä", "yxcvbnmß"]);
const SWISS: Rows = latin(["qwertzuiopü", "asdfghjklöä", "yxcvbnm"]);
const FRENCH: Rows = latin(["azertyuiop", "qsdfghjklm", "wxcvbnéèç"]);
const SPANISH: Rows = latin(["qwertyuiop", "asdfghjklñ", "zxcvbnm"]);
const PORTUGUESE: Rows = latin(["qwertyuiop", "asdfghjklç", "zxcvbnm"]);
const SWEDISH: Rows = latin(["qwertyuiopå", "asdfghjklöä", "zxcvbnm"]);
const NORWEGIAN: Rows = latin(["qwertyuiopå", "asdfghjkløæ", "zxcvbnm"]);
const DANISH: Rows = latin(["qwertyuiopå", "asdfghjklæø", "zxcvbnm"]);
const CZECH: Rows = latin(["qwertzuiop", "asdfghjkl", "yxcvbnm"]);
const CROATIAN: Rows = latin(["qwertzuiopšđ", "asdfghjklčć", "yxcvbnmž"]);
const HUNGARIAN: Rows = latin(["qwertzuiopőú", "asdfghjkléá", "yxcvbnmöü"]);
const TURKISH: Rows = latin(["qwertyuıopğü", "asdfghjklşi", "zxcvbnmöç"]);
const RUSSIAN: Rows = other(["йцукенгшщзхъ", "фывапролджэ", "ячсмитьбюё"]);
const UKRAINIAN: Rows = other(["йцукенгшщзхї", "фівапролджє", "ячсмитьбюґ"]);
const BELARUSIAN: Rows = other(["йцукенгшўзх'", "фывапролджэ", "ячсмітьбюё"]);
const BULGARIAN: Rows = other(["явертъуиопшщ", "асдфгхйклю", "зьцжбнмч"]);
const SERBIAN: Rows = other(["љњертзуиопшђ", "асдфгхјклчћ", "ѕџцвбнмж"]);
const GREEK: Rows = other(["ςερτυθιοπ", "ασδφγηξκλ", "ζχψωβνμ"]);
const HEBREW: Rows = other(["קראטוןםפ", "שדגכעיחלךף", "זסבהנמצתץ"]);
const ARABIC: Rows = other(["ضصثقفغعهخحجد", "شسيبلاتنمكط", "ئءؤرىةوزظذ"]);

/// The keyboard of a language, by its code (`de`, `de-CH`). A language that
/// is written with an input method (Japanese, Chinese, Korean) or that isn't
/// known gets the English one.
pub(super) fn rows(language: &str) -> &'static Rows {
    let code = language.to_ascii_lowercase().replace('_', "-");
    let mut parts = code.split('-');
    let base = parts.next().unwrap_or_default();
    let part = |p: &str| code.split('-').skip(1).any(|part| part == p);
    match base {
        "de" if part("ch") => &SWISS,
        "de" => &GERMAN,
        "fr" => &FRENCH,
        "es" | "gl" => &SPANISH,
        "pt" | "ca" => &PORTUGUESE,
        "sv" | "fi" => &SWEDISH,
        "nb" | "nn" | "no" => &NORWEGIAN,
        "da" => &DANISH,
        "cs" | "sk" => &CZECH,
        "hr" | "bs" | "sl" => &CROATIAN,
        "sr" if part("latn") => &CROATIAN,
        "hu" => &HUNGARIAN,
        "tr" | "az" => &TURKISH,
        "ru" => &RUSSIAN,
        "uk" => &UKRAINIAN,
        "be" => &BELARUSIAN,
        "bg" => &BULGARIAN,
        "sr" | "mk" => &SERBIAN,
        "el" => &GREEK,
        "he" => &HEBREW,
        "ar" => &ARABIC,
        _ => &LATIN,
    }
}

/// The page of digits' neighbours: under the digits, instead of letters.
pub(super) const SIGNS: [&str; 3] = ["@#&%+-=/*\\", "\"'()[]{}<>", "€£$_,.;:!?"];

/// The pad of a number field.
pub(super) const DIGITS: [&str; 4] = ["789", "456", "123", "-0."];

/// What holding `letter` (a small one) offers, the most frequent first.
pub(super) fn accents(letter: char) -> &'static str {
    match letter {
        'a' => "áàâäãåæāăą",
        'c' => "çćč",
        'd' => "ďđð",
        'e' => "éèêëēęěė",
        'g' => "ğģ",
        'i' => "íìîïīįı",
        'k' => "ķ",
        'l' => "łľĺļ",
        'n' => "ñńňņ",
        'o' => "óòôöõøœōő",
        'r' => "řŕ",
        's' => "ßśšşș",
        't' => "ťțţþ",
        'u' => "úùûüūůűų",
        'w' => "ŵ",
        'y' => "ýÿŷ",
        'z' => "žźż",
        'е' => "ёѐ",
        'и' => "ѝ",
        'г' => "ґѓ",
        'к' => "ќ",
        'α' => "ά",
        'ε' => "έ",
        'η' => "ή",
        'ι' => "ίϊΐ",
        'ο' => "ό",
        'υ' => "ύϋΰ",
        'ω' => "ώ",
        'ا' => "أإآ",
        '?' => "¿",
        '!' => "¡",
        '-' => "–—",
        '"' => "„“”«»",
        '\'' => "‚‘’",
        '$' => "¥₺₽",
        _ => "",
    }
}

/// `letter` with the shift key: one letter, so `ß` stays (`SS` is two).
/// Turkish and Azeri have a dotted capital I.
pub(super) fn capital(letter: char, language: &str) -> char {
    if letter == 'i' && (language.starts_with("tr") || language.starts_with("az")) {
        return 'İ';
    }
    let mut upper = letter.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(one), None) => one,
        _ => letter,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_its_own_letters() {
        assert_eq!(rows("de").letters[0], "qwertzuiopü");
        assert_eq!(rows("de-CH").letters[2], "yxcvbnm", "no ß in Switzerland");
        assert_eq!(rows("fr_CA").letters[0], "azertyuiop");
        assert!(rows("uk").other_alphabet && rows("uk").letters[1].contains('і'));
        assert_eq!(rows("ja").letters, LATIN.letters);
        assert_eq!(rows("sr-Latn").letters, CROATIAN.letters);
        for of in ["en", "de", "fr", "ru", "bg", "sr", "ar", "he", "tr", "hu"] {
            let mut all: Vec<char> = rows(of).letters.concat().chars().collect();
            let count = all.len();
            all.sort_unstable();
            all.dedup();
            assert_eq!(all.len(), count, "{of}: a letter is there twice");
        }
    }

    #[test]
    fn a_capital_is_one_letter() {
        assert_eq!(capital('ä', "de"), 'Ä');
        assert_eq!(capital('ß', "de"), 'ß');
        assert_eq!(
            (capital('i', "tr"), capital('ı', "tr"), capital('i', "en")),
            ('İ', 'I', 'I')
        );
    }
}
