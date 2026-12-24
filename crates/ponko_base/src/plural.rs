//! Which form of a word goes with a number, by language.

use std::fmt::Write as _;

/// The form of a word that goes with a number, by the Unicode CLDR's plural
/// categories: English has `One` ("1 coin") and `Other` ("2 coins"),
/// Arabic all six, Japanese only `Other`.
///
/// ```
/// use ponko_base::plural::{PluralCategory, plural_category};
/// assert_eq!(plural_category("en", 1.0), PluralCategory::One);
/// assert_eq!(plural_category("ru", 3.0), PluralCategory::Few);
/// assert_eq!(plural_category("ar", 11.0), PluralCategory::Many);
/// ```
///
/// Exhaustive on purpose, so a `match` on it needs no `_` arm: it is a
/// closed set (the six plural categories of the Unicode CLDR).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PluralCategory {
    /// Arabic's and Welsh's 0.
    Zero,
    /// The singular: English 1, French 0 and 1, Russian 21.
    One,
    /// The dual: Arabic, Hebrew and Slovenian 2.
    Two,
    /// Arabic 3–10, Russian and Polish 2–4, Czech 2–4.
    Few,
    /// Arabic 11–99, Russian and Polish 5–20.
    Many,
    /// Everything else; every language has it.
    Other,
}

impl PluralCategory {
    /// All of them, in the order of the Unicode CLDR.
    pub const ALL: [Self; 6] = [Self::Zero, Self::One, Self::Two, Self::Few, Self::Many, Self::Other];

    /// The category's name in a table file: `zero`, `one`, `two`, `few`,
    /// `many` or `other`.
    ///
    /// ```
    /// use ponko_base::plural::PluralCategory;
    /// assert_eq!(PluralCategory::Few.name(), "few");
    /// ```
    ///
    /// Also what [`Display`](std::fmt::Display) writes.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            PluralCategory::Zero => "zero",
            PluralCategory::One => "one",
            PluralCategory::Two => "two",
            PluralCategory::Few => "few",
            PluralCategory::Many => "many",
            PluralCategory::Other => "other",
        }
    }

    /// The category named `name` in a table file.
    ///
    /// ```
    /// use ponko_base::plural::PluralCategory;
    /// assert_eq!(PluralCategory::from_name("many"), Some(PluralCategory::Many));
    /// assert_eq!(PluralCategory::from_name("lots"), None);
    /// ```
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "zero" => PluralCategory::Zero,
            "one" => PluralCategory::One,
            "two" => PluralCategory::Two,
            "few" => PluralCategory::Few,
            "many" => PluralCategory::Many,
            "other" => PluralCategory::Other,
            _ => return None,
        })
    }
}

impl std::fmt::Display for PluralCategory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// The plural rules a language code follows (its part before `-` or `_`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rules {
    /// Only `other`: Chinese, Japanese, Korean, Thai, Vietnamese, Indonesian.
    OtherOnly,
    /// `one` for 1 (English, German, Spanish, Italian, ...). Also the
    /// rules of a language not listed.
    OneIsOne,
    /// `one` for 0 and 1: French, Portuguese (Brazil), Hindi, Persian.
    ZeroAndOne,
    /// Russian, Ukrainian, Belarusian.
    EastSlavic,
    /// Croatian, Serbian, Bosnian.
    SouthSlavic,
    /// Polish.
    Polish,
    /// Czech, Slovak.
    CzechSlovak,
    /// Arabic.
    Arabic,
    /// Hebrew.
    Hebrew,
    /// Romanian, Moldavian.
    Romanian,
    /// Lithuanian.
    Lithuanian,
    /// Latvian.
    Latvian,
    /// Slovenian: 1, 2, 3 and 4, also as the end of 101.
    Slovenian,
    /// Icelandic and Macedonian: `one` for whatever ends in 1 but not in 11.
    EndsInOne,
    /// Welsh: a word for each of 0, 1, 2, 3 and 6.
    Welsh,
    /// Irish: 1, 2, 3 to 6, 7 to 10.
    Irish,
    /// Maltese.
    Maltese,
}

impl Rules {
    fn of(language: &str) -> Rules {
        // Lowercased on the stack: every code below is at most three
        // letters, so a longer base falls through to the default.
        let base = language.split(['-', '_']).next().unwrap_or("");
        let mut lower = [0u8; 3];
        let base = match lower.get_mut(..base.len()) {
            Some(lower) => {
                lower.copy_from_slice(base.as_bytes());
                lower.make_ascii_lowercase();
                std::str::from_utf8(lower).unwrap_or("")
            }
            None => "",
        };
        match base {
            "ja" | "zh" | "ko" | "th" | "vi" | "id" | "ms" | "lo" | "my" | "km" | "yue" => Rules::OtherOnly,
            "fr" | "hi" | "fa" | "bn" | "gu" | "kn" | "am" | "zu" => Rules::ZeroAndOne,
            "pt" if !language.eq_ignore_ascii_case("pt-PT") => Rules::ZeroAndOne,
            "ru" | "uk" | "be" => Rules::EastSlavic,
            "hr" | "sr" | "bs" | "sh" => Rules::SouthSlavic,
            "pl" => Rules::Polish,
            "cs" | "sk" => Rules::CzechSlovak,
            "ar" => Rules::Arabic,
            "he" | "iw" => Rules::Hebrew,
            "ro" | "mo" => Rules::Romanian,
            "lt" => Rules::Lithuanian,
            "lv" => Rules::Latvian,
            "sl" => Rules::Slovenian,
            "is" | "mk" => Rules::EndsInOne,
            "cy" => Rules::Welsh,
            "ga" => Rules::Irish,
            "mt" => Rules::Maltese,
            _ => Rules::OneIsOne,
        }
    }

    fn categories(self) -> &'static [PluralCategory] {
        use PluralCategory::*;
        match self {
            Rules::OtherOnly => &[Other],
            Rules::OneIsOne | Rules::ZeroAndOne | Rules::EndsInOne => &[One, Other],
            Rules::EastSlavic | Rules::Polish | Rules::CzechSlovak | Rules::Lithuanian => &[One, Few, Many, Other],
            Rules::SouthSlavic | Rules::Romanian => &[One, Few, Other],
            Rules::Arabic | Rules::Welsh => &[Zero, One, Two, Few, Many, Other],
            Rules::Irish | Rules::Maltese => &[One, Two, Few, Many, Other],
            Rules::Slovenian => &[One, Two, Few, Other],
            Rules::Hebrew => &[One, Two, Other],
            Rules::Latvian => &[Zero, One, Other],
        }
    }

    fn category(self, count: f64) -> PluralCategory {
        use PluralCategory::*;
        let n = count.abs();
        // CLDR's operands: i is the integer part, `whole` says there are no
        // visible decimals (v = 0).
        let whole = n.fract() == 0.0;
        let i = n.trunc() as u64;
        let (i10, i100) = (i % 10, i % 100);
        match self {
            Rules::OtherOnly => Other,
            Rules::OneIsOne => {
                if i == 1 && whole {
                    One
                } else {
                    Other
                }
            }
            Rules::ZeroAndOne => {
                if i <= 1 {
                    One
                } else {
                    Other
                }
            }
            Rules::EastSlavic | Rules::SouthSlavic | Rules::Polish if !whole => Other,
            Rules::EastSlavic | Rules::SouthSlavic => {
                if i10 == 1 && i100 != 11 {
                    One
                } else if (2..=4).contains(&i10) && !(12..=14).contains(&i100) {
                    Few
                } else if self == Rules::SouthSlavic {
                    Other
                } else {
                    Many
                }
            }
            Rules::Polish => {
                if i == 1 {
                    One
                } else if (2..=4).contains(&i10) && !(12..=14).contains(&i100) {
                    Few
                } else {
                    Many
                }
            }
            Rules::CzechSlovak => {
                if !whole {
                    Many
                } else if i == 1 {
                    One
                } else if (2..=4).contains(&i) {
                    Few
                } else {
                    Other
                }
            }
            Rules::Arabic => {
                if !whole {
                    Other
                } else if i == 0 {
                    Zero
                } else if i == 1 {
                    One
                } else if i == 2 {
                    Two
                } else if (3..=10).contains(&i100) {
                    Few
                } else if (11..=99).contains(&i100) {
                    Many
                } else {
                    Other
                }
            }
            Rules::Hebrew => {
                if (whole && i == 1) || (!whole && i == 0) {
                    One
                } else if whole && i == 2 {
                    Two
                } else {
                    Other
                }
            }
            Rules::Romanian => {
                if whole && i == 1 {
                    One
                } else if !whole || i == 0 || (2..=19).contains(&i100) {
                    Few
                } else {
                    Other
                }
            }
            Rules::Lithuanian => {
                if !whole {
                    Many
                } else if i10 == 1 && !(11..=19).contains(&i100) {
                    One
                } else if (2..=9).contains(&i10) && !(11..=19).contains(&i100) {
                    Few
                } else {
                    Other
                }
            }
            Rules::Latvian => {
                if whole && (i10 == 0 || (11..=19).contains(&i100)) {
                    Zero
                } else if whole && i10 == 1 && i100 != 11 {
                    One
                } else {
                    Other
                }
            }
            Rules::Slovenian => match i100 {
                _ if !whole => Few,
                1 => One,
                2 => Two,
                3 | 4 => Few,
                _ => Other,
            },
            Rules::EndsInOne => {
                // Of 1.5 it is the 5 that counts, of 0.21 the 21.
                let end = if whole { i100 } else { decimals(n) % 100 };
                if end % 10 == 1 && end != 11 { One } else { Other }
            }
            Rules::Welsh => match i {
                _ if !whole => Other,
                0 => Zero,
                1 => One,
                2 => Two,
                3 => Few,
                6 => Many,
                _ => Other,
            },
            Rules::Irish => match i {
                _ if !whole => Other,
                1 => One,
                2 => Two,
                3..=6 => Few,
                7..=10 => Many,
                _ => Other,
            },
            Rules::Maltese => match (i, i100) {
                _ if !whole => Other,
                (1, _) => One,
                (2, _) => Two,
                (0, _) | (_, 3..=10) => Few,
                (_, 11..=19) => Many,
                _ => Other,
            },
        }
    }
}

/// The digits after the point of `n`, as few as show it, as a number.
fn decimals(n: f64) -> u64 {
    // Written on the stack: this runs for every text with a number.
    struct Tail(u64, bool);
    impl std::fmt::Write for Tail {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            for c in s.bytes() {
                match c {
                    b'.' => self.1 = true,
                    b'0'..=b'9' if self.1 => self.0 = (self.0 * 10 + u64::from(c - b'0')) % 1_000_000,
                    _ => {}
                }
            }
            Ok(())
        }
    }
    let mut tail = Tail(0, false);
    let _ = write!(tail, "{n}");
    tail.0
}

/// The plural form `count` takes in `language` (a code such as `"en"`,
/// `"pt-BR"` or `"ar"`), by the Unicode CLDR's cardinal rules.
///
/// Built in: Arabic, Hebrew, Russian, Ukrainian, Belarusian, Polish, Czech,
/// Slovak, Croatian, Serbian, Bosnian, Slovenian, Macedonian, Romanian,
/// Lithuanian, Latvian, Icelandic, Welsh, Irish, Maltese, French,
/// Portuguese, Hindi, Persian, Bengali, the languages with no plural forms
/// (Chinese, Japanese, Korean, Thai, Vietnamese, Indonesian, Malay), and
/// English's rule (1 is `One`) for every other code. A number with a
/// fraction counts as having visible decimals (`1.5`; `1.0` is a whole 1).
///
/// ```
/// use ponko_base::plural::{PluralCategory, plural_category};
/// assert_eq!(plural_category("fr", 0.0), PluralCategory::One);
/// assert_eq!(plural_category("pl", 22.0), PluralCategory::Few);
/// assert_eq!(plural_category("pl", 25.0), PluralCategory::Many);
/// assert_eq!(plural_category("ja", 1.0), PluralCategory::Other);
/// ```
#[must_use]
pub fn plural_category(language: &str, count: f64) -> PluralCategory {
    Rules::of(language).category(count)
}

/// The plural categories `language` uses, `Other` last: what a table for it
/// must give a plural key (see `Strings::missing` in `ponko::locale`).
///
/// ```
/// use ponko_base::plural::{PluralCategory, plural_categories};
/// assert_eq!(plural_categories("en"), &[PluralCategory::One, PluralCategory::Other]);
/// assert_eq!(plural_categories("ar").len(), 6);
/// ```
#[must_use]
pub fn plural_categories(language: &str) -> &'static [PluralCategory] {
    Rules::of(language).categories()
}
