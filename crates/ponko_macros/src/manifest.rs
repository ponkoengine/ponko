//! What the crate being compiled calls the engine's crates, renamed
//! dependencies included: read from its `Cargo.toml`.
//!
//! Only the names of dependencies are needed, so this reads just those and
//! not all of TOML: a parser for it is five crates that every game would
//! build first.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

/// How the crate being compiled names another.
#[derive(Debug, PartialEq)]
pub(crate) enum Found {
    /// It is that crate.
    Itself,
    /// By this name.
    Name(String),
}

/// What the crate being compiled calls `krate`; `None` if it doesn't depend
/// on it.
pub(crate) fn crate_name(krate: &str) -> Option<Found> {
    if std::env::var("CARGO_PKG_NAME").is_ok_and(|name| name == krate) {
        return Some(Found::Itself);
    }
    let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR")?);
    let dependencies = dependencies_of(&dir)?;
    let found = dependencies.iter().find(|d| d.package == krate)?;
    Some(Found::Name(found.name.replace('-', "_")))
}

/// A dependency: the name it goes by, and that of its package.
#[derive(Debug, Clone, PartialEq)]
struct Dependency {
    name: String,
    package: String,
    /// `workspace = true`: the workspace may say that the package is another.
    inherited: bool,
}

/// The dependencies of the crate in `dir`. A crate has hundreds of derives,
/// so they are kept until the file changes (an editor's macro server lives on).
fn dependencies_of(dir: &Path) -> Option<Vec<Dependency>> {
    static LAST: Mutex<Option<(PathBuf, SystemTime, Vec<Dependency>)>> = Mutex::new(None);
    let file = dir.join("Cargo.toml");
    let changed = file.metadata().and_then(|m| m.modified()).ok()?;
    let mut last = LAST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((of, at, dependencies)) = &*last
        && *of == file
        && *at == changed
    {
        return Some(dependencies.clone());
    }
    let mut dependencies = read(&std::fs::read_to_string(&file).ok()?, false);
    if dependencies.iter().any(|d| d.inherited) {
        let shared = (dir.ancestors())
            .filter_map(|dir| std::fs::read_to_string(dir.join("Cargo.toml")).ok())
            .find(|text| text.lines().any(|line| line.trim_start().starts_with("[workspace")))
            .map(|text| read(&text, true));
        inherit(&mut dependencies, &shared.unwrap_or_default());
    }
    *last = Some((file, changed, dependencies.clone()));
    Some(dependencies)
}

/// Takes over which packages the workspace says its dependencies are.
fn inherit(dependencies: &mut [Dependency], shared: &[Dependency]) {
    for dependency in dependencies.iter_mut().filter(|d| d.inherited) {
        if let Some(from) = shared.iter().find(|s| s.name == dependency.name) {
            dependency.package.clone_from(&from.package);
        }
    }
}

/// The dependencies in the text of a `Cargo.toml`, or those it shares with
/// its workspace.
fn read(text: &str, workspace: bool) -> Vec<Dependency> {
    let mut all: Vec<Dependency> = Vec::new();
    // The table the lines are in.
    let mut table: Vec<String> = Vec::new();
    let mut lines = text.lines().map(without_comment);
    while let Some(line) = lines.next() {
        let mut line = line.trim().to_string();
        if let Some(header) = line
            .strip_prefix('[')
            .filter(|_| !line.contains('=') || line.ends_with(']'))
        {
            table = keys(header.trim_matches(['[', ']']));
            continue;
        }
        // A value may go on over several lines.
        while is_open(&line) {
            let Some(next) = lines.next() else { break };
            line.push(' ');
            line.push_str(next.trim());
        }
        let Some((key, value)) = split_at(&line, '=') else {
            continue;
        };
        let mut path = table.clone();
        path.extend(keys(key));
        // `[target.'cfg(..)'.dependencies]` has two more in front.
        let Some(at) = (path.iter()).position(|k| matches!(k.as_str(), "dependencies" | "dev-dependencies")) else {
            continue;
        };
        if (path[0] == "workspace") != workspace {
            continue;
        }
        let Some(name) = path.get(at + 1) else { continue };
        let index = all.iter().position(|d| d.name == *name).unwrap_or_else(|| {
            all.push(Dependency {
                name: name.clone(),
                package: name.clone(),
                inherited: false,
            });
            all.len() - 1
        });
        let mut set = |key: &str, value: &str| match key {
            "package" => all[index].package = value.trim().trim_matches(['"', '\'']).to_string(),
            "workspace" => all[index].inherited = value.trim() == "true",
            _ => {}
        };
        match path.get(at + 2) {
            // `ponko.workspace = true`, or a line of `[dependencies.ponko]`.
            Some(key) => set(key, value),
            None => {
                let inside = value.trim().strip_prefix('{').and_then(|v| v.strip_suffix('}'));
                let mut rest = inside.unwrap_or_default();
                while !rest.is_empty() {
                    let (field, after) = split_at(rest, ',').unwrap_or((rest, ""));
                    if let Some((key, value)) = split_at(field, '=') {
                        set(key.trim(), value);
                    }
                    rest = after;
                }
            }
        }
    }
    all
}

/// The characters of `text` that aren't between quotes, and how many
/// brackets are open before each.
fn unquoted(text: &str) -> impl Iterator<Item = (usize, char, i32)> {
    let (mut quote, mut open) = (None, 0);
    text.char_indices().filter_map(move |(i, c)| {
        match quote {
            Some(q) => {
                quote = Some(q).filter(|&q| q != c);
                return None;
            }
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None => {}
        }
        let before = open;
        match c {
            '{' | '[' => open += 1,
            '}' | ']' => open -= 1,
            _ => {}
        }
        Some((i, c, before))
    })
}

/// Splits `text` at the first `sign` that isn't in quotes or brackets.
fn split_at(text: &str, sign: char) -> Option<(&str, &str)> {
    let (at, ..) = unquoted(text).find(|&(_, c, open)| c == sign && open == 0)?;
    Some((&text[..at], &text[at + sign.len_utf8()..]))
}

/// Whether more brackets open in `text` than close.
fn is_open(text: &str) -> bool {
    unquoted(text).fold(0, |open, (_, c, _)| match c {
        '{' | '[' => open + 1,
        '}' | ']' => open - 1,
        _ => open,
    }) > 0
}

fn without_comment(line: &str) -> &str {
    let comment = unquoted(line).find(|&(_, c, _)| c == '#');
    comment.map_or(line, |(at, ..)| &line[..at])
}

/// The parts of a dotted key.
fn keys(mut dotted: &str) -> Vec<String> {
    let mut keys = Vec::new();
    loop {
        let (key, rest) = split_at(dotted, '.').unwrap_or((dotted, ""));
        keys.push(key.trim().trim_matches(['"', '\'']).to_string());
        if rest.is_empty() {
            return keys;
        }
        dotted = rest;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a crate with this `Cargo.toml` calls the engine.
    fn engine(text: &str) -> Option<String> {
        (read(text, false).into_iter().find(|d| d.package == "ponko")).map(|d| d.name)
    }

    #[test]
    fn a_dependency_is_found_however_it_is_written() {
        let engine = |text: &str| engine(text).unwrap_or_else(|| panic!("nothing in:\n{text}"));
        for text in [
            "[dependencies]\nponko = \"0.2\"",
            "[dependencies]\nglam = { version = \"1\", features = [\"a\", \"b\"] }\nponko = { path = \"../ponko\" }",
            "[dependencies]\n\"ponko\" = \"0.2\" # the engine",
            "[dependencies.ponko]\nversion = \"0.2\"",
            "[dependencies]\nponko.workspace = true",
            "[dependencies]\nponko.version = \"0.2\"",
            "dependencies.ponko = \"0.2\"",
            "[dev-dependencies]\nponko = \"0.2\"",
            "[target.'cfg(not(target_arch = \"wasm32\"))'.dependencies]\nponko = \"0.2\"",
            "[target.x86_64-pc-windows-msvc.dependencies.ponko]\nversion = \"0.2\"",
            "[package]\ndescription = \"a [ and { alone\"\n[dependencies]\nponko = \"0.2\"",
            "[ dependencies ]\n  ponko={git=\"https://example.com/#a\",rev=\"1\"}",
        ] {
            assert_eq!(engine(text), "ponko", "{text}");
        }
        for text in [
            "[dependencies]\nengine = { package = \"ponko\", path = \"..\" }",
            "[dependencies]\nengine = { features = [\"3d\"], package = 'ponko' }",
            "[dependencies]\nengine = {\n    version = \"0.2\", # in several lines\n    package = \"ponko\",\n}",
            "[dependencies.engine]\nversion = \"0.2\"\npackage = \"ponko\"",
            "[dependencies]\nengine.package = \"ponko\"\nengine.version = \"0.2\"",
        ] {
            assert_eq!(engine(text), "engine", "{text}");
        }
    }

    #[test]
    fn what_is_no_dependency_is_not_taken_for_one() {
        for text in [
            "[package]\nname = \"ponko\"",
            "[features]\nponko = [\"dep:other\"]",
            "[dependencies]\n# ponko = \"0.2\"\nother = \"1\"",
            "[dependencies]\nponko = { package = \"another\", version = \"1\" }",
            "[dependencies]\nother = { version = \"1\", features = [\"ponko\"] }",
            "[workspace.dependencies]\nponko = \"0.2\"",
            "[build-dependencies]\nponko = \"0.2\"",
            "",
        ] {
            assert_eq!(engine(text), None, "{text}");
        }
    }

    #[test]
    fn a_workspace_says_which_package_an_inherited_name_is() {
        let root = "[workspace]\nmembers = [\"game\"]\n[workspace.dependencies]\nengine = { package = \"ponko\", path = \"..\" }\nponko = \"0.2\"";
        let mut game = read(
            "[dependencies]\nengine = { workspace = true, features = [\"3d\"] }\nserde = \"1\"",
            false,
        );
        inherit(&mut game, &read(root, true));
        let packages: Vec<_> = game.iter().map(|d| (d.name.as_str(), d.package.as_str())).collect();
        assert_eq!(packages, [("engine", "ponko"), ("serde", "serde")]);
    }
}
