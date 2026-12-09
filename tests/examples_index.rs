//! `examples/README.md` is the index a newcomer reads first: every example
//! is in it, and every example says what it is in its first doc comment.

use std::path::Path;

/// Every example: `examples/<name>.rs` or `examples/<name>/main.rs`, with its
/// main file.
fn examples() -> Vec<(String, std::path::PathBuf)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        if path.extension().is_some_and(|e| e == "rs") {
            found.push((name, path));
        } else if path.join("main.rs").is_file() {
            found.push((name, path.join("main.rs")));
        }
    }
    found.sort();
    found
}

#[test]
fn every_example_is_linked_from_the_examples_index() {
    let index = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/README.md")).unwrap();
    let missing: Vec<_> = examples()
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| !index.contains(&format!("({name}.rs)")) && !index.contains(&format!("({name}/)")))
        .collect();
    assert!(
        missing.is_empty(),
        "add a line to examples/README.md for: {}",
        missing.join(", ")
    );
}

#[test]
fn every_example_starts_with_a_doc_comment_of_what_it_shows() {
    for (name, path) in examples() {
        let source = std::fs::read_to_string(&path).unwrap();
        let first = source.lines().next().unwrap_or_default();
        assert!(
            first.starts_with("//! "),
            "{name}: start {} with a `//!` line",
            path.display()
        );
        // The repository has no CI; "Build only in CI" told readers not to run it.
        assert!(!source.contains("only in CI"), "{name}: say how to run it instead");
    }
}
