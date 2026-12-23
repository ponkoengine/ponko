//! What C ABI 3 removed (the guide's "The 1.0 C ABI", issues #390 and #1192):
//! the chapter's tables, `include/ponko.h` and the refusals for programs built
//! against ABI 2 (`src/abi2.rs`) name the same functions, and every
//! replacement exists. `examples/cpp/abi2_client.c` runs such a program.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn read(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| w.starts_with("ponko_"))
}

/// Every function the header declares (comments taken out).
fn declared() -> BTreeSet<String> {
    let text = read("include/ponko.h");
    let mut code = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(start) = rest.find("/*") {
        code.push_str(&rest[..start]);
        let end = rest[start..].find("*/").expect("unterminated comment") + start + 2;
        rest = &rest[end..];
    }
    code.push_str(rest);
    code.split('(')
        .filter_map(|before| before.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next())
        .filter(|w| w.starts_with("ponko_"))
        .map(str::to_string)
        .collect()
}

/// The chapter's tables: a removed function and what replaces it.
fn chapter() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut in_table = false;
    for line in read("book/src/c-abi-1.0.md").lines() {
        if line.starts_with("| Removed in ABI 3") {
            in_table = true;
        } else if !line.starts_with('|') {
            in_table = false;
        } else if in_table && !line.starts_with("|---") {
            let mut cells = line.split('|').skip(1);
            let mut name = || words(cells.next().unwrap_or_default()).next().map(str::to_string);
            let (Some(old), Some(new)) = (name(), name()) else {
                panic!("a table row without two function names: {line}");
            };
            assert!(out.insert(old, new).is_none(), "listed twice: {line}");
        }
    }
    out
}

#[test]
fn removed_functions_are_gone_from_the_header_and_their_replacements_are_there() {
    let (header, chapter) = (declared(), chapter());
    assert!(
        chapter.len() >= 57,
        "only {} names in the chapter's tables",
        chapter.len()
    );
    for (old, new) in &chapter {
        assert!(!header.contains(old), "{old} is still in ponko.h");
        assert!(header.contains(new), "{old}: its replacement {new} is not in ponko.h");
    }
}

/// The `_ex` forms that are the longer form of a short call that stays
/// (rule 4 of the chapter).
const SHORT_FORMS_THAT_STAY: [&str; 5] = [
    "ponko_ctx_draw",
    "ponko_ctx_draw_text",
    "ponko_ctx_measure_text",
    "ponko_ctx_navmesh_find_path",
    "ponko_nav_view_find_path",
];

#[test]
fn no_settings_call_has_two_forms() {
    let header = declared();
    let both: Vec<_> = header
        .iter()
        .filter_map(|n| n.strip_suffix("_ex"))
        .filter(|n| header.contains(*n) && !SHORT_FORMS_THAT_STAY.contains(n))
        .collect();
    assert!(both.is_empty(), "a fixed form beside its versioned one: {both:?}");
}

#[test]
fn every_removed_name_is_refused_with_its_replacement() {
    let refused: BTreeMap<String, String> = read("crates/ponko_ffi/src/abi2.rs")
        .lines()
        .filter(|l| l.starts_with("    ponko_") && l.contains("=>"))
        .map(|l| {
            let mut names = words(l).map(str::to_string);
            (names.next().unwrap(), names.next().unwrap())
        })
        .collect();
    assert_eq!(
        refused,
        chapter(),
        "crates/ponko_ffi/src/abi2.rs against the chapter's tables"
    );
}
