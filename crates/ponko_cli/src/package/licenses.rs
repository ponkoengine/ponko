//! The standard texts of the licenses Rust libraries declare, for a library
//! whose published source has no license file: most licenses ask for their
//! text to come with the program.

/// A license: its SPDX name and its text.
type License = (&'static str, &'static str);

macro_rules! licenses {
    ($($name:literal),+ $(,)?) => {
        &[$(($name, include_str!(concat!("licenses/", $name, ".txt")))),+]
    };
}

const LICENSES: &[License] = licenses![
    "0BSD",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSL-1.0",
    "CC0-1.0",
    "ISC",
    "LLVM-exception",
    "MIT",
    "MPL-2.0",
    "Unicode-3.0",
    "Unlicense",
    "Zlib",
];

/// The licenses to give for an SPDX expression such as `MIT OR Apache-2.0`:
/// all of those joined with `AND`, the shortest of those joined with `OR`.
/// `None` when one that is needed has no text here.
pub fn for_expression(expression: &str) -> Option<Vec<License>> {
    // `/` is how older manifests write `OR`.
    let spaced = expression.replace('(', " ( ").replace(')', " ) ").replace('/', " OR ");
    let words: Vec<&str> = spaced.split_whitespace().collect();
    let mut found = either(&mut words.as_slice()).filter(|_| !words.is_empty())?;
    found.sort_unstable();
    found.dedup();
    Some(found)
}

/// Takes `word` if it is next.
fn next_is(words: &mut &[&str], word: &str) -> bool {
    let is = words.first() == Some(&word);
    if is {
        *words = &words[1..];
    }
    is
}

fn either(words: &mut &[&str]) -> Option<Vec<License>> {
    let length = |licenses: &Vec<License>| licenses.iter().map(|l| l.1.len()).sum::<usize>();
    let mut known = Vec::from_iter(all(words));
    while next_is(words, "OR") {
        known.extend(all(words));
    }
    known.into_iter().min_by_key(length)
}

fn all(words: &mut &[&str]) -> Option<Vec<License>> {
    let mut known = one(words);
    while next_is(words, "AND") {
        let more = one(words);
        known = known.zip(more).map(|(a, b)| [a, b].concat());
    }
    known
}

fn one(words: &mut &[&str]) -> Option<Vec<License>> {
    if next_is(words, "(") {
        let inside = either(words);
        next_is(words, ")");
        return inside;
    }
    let mut known = text(words);
    if next_is(words, "WITH") {
        let exception = text(words);
        known = known.zip(exception).map(|(a, b)| [a, b].concat());
    }
    known
}

fn text(words: &mut &[&str]) -> Option<Vec<License>> {
    let (name, rest) = words.split_first()?;
    *words = rest;
    LICENSES.iter().find(|l| l.0 == *name).map(|l| vec![*l])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_expression_gives_the_texts_it_needs() {
        let names =
            |expression: &str| for_expression(expression).map(|l| l.iter().map(|l| l.0).collect::<Vec<_>>().join(" "));
        for (expression, texts) in [
            ("MIT", "MIT"),
            ("MIT OR Apache-2.0", "MIT"),
            ("Apache-2.0/MIT", "MIT"),
            ("(MIT OR Apache-2.0) AND Unicode-3.0", "MIT Unicode-3.0"),
            ("Apache-2.0 WITH LLVM-exception", "Apache-2.0 LLVM-exception"),
            ("LGPL-2.1-or-later OR Zlib", "Zlib"),
        ] {
            assert_eq!(names(expression).as_deref(), Some(texts), "{expression}");
        }
        for unknown in ["", "LGPL-2.1-or-later", "MIT AND OFL-1.1", "see LICENSE.md"] {
            assert_eq!(names(unknown), None, "{unknown}");
        }
    }
}
