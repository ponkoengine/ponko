//! Small changes to a project's own files: a feature in `Cargo.toml`, a
//! call in the game's builder chain. Everything else in them, comments and
//! layout too, stays as it was, and code that isn't laid out as expected is
//! left alone.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::project::project_file;
use toml_edit::{Array, DocumentMut, InlineTable, Item, Value, value};

/// The features of ponko the manifest asks for, with those they bring.
/// `None` if that can't be read from this file alone: no such dependency,
/// or one the workspace describes.
pub fn engine_features(manifest: &str) -> Option<BTreeSet<String>> {
    let doc: DocumentMut = manifest.parse().ok()?;
    let engine = doc.get("dependencies")?.get("ponko")?;
    if engine.get("workspace").is_some() {
        return None;
    }
    let listed = engine.get("features").and_then(Item::as_array);
    let mut features: BTreeSet<String> = listed
        .into_iter()
        .flatten()
        .filter_map(|f| f.as_str().map(str::to_string))
        .collect();
    for (feature, brings) in [
        ("physics3d", "3d"),
        ("physics-determinism", "physics"),
        ("navmesh", "3d"),
        ("dlss", "3d"),
    ] {
        if features.contains(feature) {
            features.insert(brings.to_string());
        }
    }
    Some(features)
}

/// `manifest` with `feature` of ponko switched on.
///
/// # Errors
/// If it isn't valid, or names no engine.
pub fn with_engine_feature(manifest: &str, feature: &str) -> Result<String, String> {
    let mut doc: DocumentMut = manifest.parse().map_err(|e| format!("Cargo.toml: {e}"))?;
    let engine = doc
        .get_mut("dependencies")
        .and_then(|d| d.get_mut("ponko"))
        .ok_or("Cargo.toml has no `ponko` under [dependencies]")?;
    // `ponko = "0.2"` has no room for features.
    if let Some(version) = engine.as_str().map(str::to_string) {
        let mut table = InlineTable::new();
        table.insert("version", version.into());
        *engine = value(table);
    }
    let table = engine.as_table_like_mut().ok_or("Cargo.toml: `ponko` is not a table")?;
    let list = table.entry("features").or_insert_with(|| value(Array::new()));
    let list = list.as_array_mut().ok_or("Cargo.toml: `features` is not a list")?;
    if !list.iter().any(|f| f.as_str() == Some(feature)) {
        let last = list
            .iter()
            .last()
            .and_then(|f| f.decor().prefix()?.as_str().map(str::to_string));
        let mut new = Value::from(feature);
        // A list with a line for each stays one.
        if let Some(prefix) = last.filter(|p| p.contains('\n')) {
            new.decor_mut().set_prefix(prefix);
            list.push_formatted(new);
        } else {
            list.push(feature);
        }
    }
    Ok(doc.to_string())
}

/// The version of the package; `None` if it isn't said here, but by a
/// workspace.
pub fn version(manifest: &str) -> Option<String> {
    let doc: DocumentMut = manifest.parse().ok()?;
    Some(doc.get("package")?.get("version")?.as_str()?.to_string())
}

/// `manifest` with another version of the package.
///
/// # Errors
/// If it isn't valid, or `version` isn't one.
pub fn with_version(manifest: &str, version: &str) -> Result<String, String> {
    let numbers = version.split(['-', '+']).next().unwrap_or_default();
    let is_number = |part: &str| part.parse::<u64>().is_ok() && (part == "0" || !part.starts_with(['0', '+']));
    let known = |c: char| c.is_ascii_alphanumeric() || "-+.".contains(c);
    let parts: Vec<&str> = numbers.split('.').collect();
    if parts.len() != 3 || !parts.into_iter().all(is_number) || !version.chars().all(known) {
        return Err(format!(
            "“{version}” isn't a version: it is three numbers, such as 1.2.0"
        ));
    }
    let mut doc: DocumentMut = manifest.parse().map_err(|e| format!("Cargo.toml: {e}"))?;
    let line = doc.get_mut("package").and_then(|p| p.get_mut("version"));
    let line = line.and_then(Item::as_value_mut).ok_or("it says no version")?;
    let decor = line.decor().clone();
    *line = Value::from(version);
    *line.decor_mut() = decor;
    Ok(doc.to_string())
}

/// Every Rust file of the project, the crate roots first.
pub fn sources(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut open = vec![root.join("src")];
    while let Some(folder) = open.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => open.push(path),
                Ok(_) if path.extension().is_some_and(|e| e == "rs") => files.push(path),
                _ => {}
            }
        }
    }
    let first = |path: &PathBuf| !(path.ends_with("src/lib.rs") || path.ends_with("src/main.rs"));
    files.sort_by_key(|path| (first(path), path.clone()));
    files
}

/// `source` without its line comments and the text in strings, at the same
/// places: safe to look for code in.
fn bare(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().peekable();
    let (mut text, mut comment) = (false, false);
    while let Some(c) = chars.next() {
        let hide = |c: char| {
            if c == '\n' {
                "\n".to_string()
            } else {
                " ".repeat(c.len_utf8())
            }
        };
        if comment {
            comment = c != '\n';
            out.push_str(&hide(c));
        } else if text {
            if c == '\\' {
                out.push(' ');
                if let Some(next) = chars.next() {
                    out.push_str(&hide(next));
                }
            } else if c == '"' {
                text = false;
                out.push(c);
            } else {
                out.push_str(&hide(c));
            }
        } else {
            text = c == '"';
            comment = c == '/' && chars.peek() == Some(&'/');
            // A quote as a character: '"' or '\"'.
            if c == '\'' && matches!(chars.peek(), Some('"' | '\\')) {
                out.push(c);
                for _ in 0..2 {
                    if let Some(next) = chars.next() {
                        out.push_str(&hide(next));
                    }
                }
                continue;
            }
            out.push_str(&if comment { hide(c) } else { c.to_string() });
        }
    }
    out
}

/// Whether some code of the project calls method `name`.
pub fn calls(root: &Path, name: &str) -> bool {
    has_code(root, &format!(".{name}("))
}

/// Whether the game is made from its project file.
pub fn starts_from_project(root: &Path) -> bool {
    has_code(root, "Game::from_project(")
}

fn has_code(root: &Path, code: &str) -> bool {
    let read = |path: PathBuf| std::fs::read_to_string(path).ok();
    sources(root)
        .into_iter()
        .filter_map(read)
        .any(|s| bare(&s).contains(code))
}

/// Whether the game draws its pictures with sharp pixels: `"pixel_art"` in
/// its project file, `.pixel_art(..)`, or
/// `.default_texture_filter(TextureFilter::Nearest)`.
pub fn sharp_pixels(root: &Path) -> bool {
    if project_file(&root.join("assets")).is_some_and(|(file, _)| file.window.pixel_art.is_some()) {
        return true;
    }
    let read = |path: PathBuf| std::fs::read_to_string(path).ok();
    sources(root).into_iter().filter_map(read).any(|s| says_sharp(&s))
}

fn says_sharp(source: &str) -> bool {
    let bare = bare(source);
    let filter = |call: &str| call.split(')').next().is_some_and(|inside| inside.contains("Nearest"));
    bare.contains(".pixel_art(") || bare.split(".default_texture_filter(").skip(1).any(filter)
}

/// Where the bracket opened at `open` is closed.
fn closing(bare: &str, open: usize) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in bare[open..].char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + i);
                }
            }
            _ => {}
        }
    }
    None
}

/// `source` with `call` (`.physics(..)`) in the builder chain of the game,
/// after the last call of one of `after`, else right after `Game::new(..)`
/// or `Game::from_project(..)`, and the number of its line. `None` without such a chain.
pub fn with_game_call(source: &str, call: &str, after: &[&str]) -> Option<(String, u32)> {
    let bare = bare(source);
    let starts = ["Game::new(", "Game::from_project("];
    let new = starts.iter().filter_map(|start| bare.find(start)).min()?;
    let mut end = closing(&bare, new + bare[new..].find('(')?)?;
    // Along the chain: `.name(..)`, and nothing but space between two.
    let mut at = end + 1;
    loop {
        let rest = &bare[at..];
        let dot = rest.len() - rest.trim_start().len();
        let Some(name) = rest[dot..].strip_prefix('.') else {
            break;
        };
        let long = name
            .find(|c: char| !(c.is_alphanumeric() || c == '_'))
            .unwrap_or(name.len());
        let open = at + dot + 1 + long;
        // `.sim_system::<..>(` and fields end the search, not the chain.
        if !bare[open..].starts_with('(') {
            break;
        }
        let close = closing(&bare, open)?;
        if after.contains(&&name[..long]) {
            end = close;
        }
        at = close + 1;
    }
    let line = source[..new].rfind('\n').map_or(0, |i| i + 1);
    let indent: String = source[line..].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let mut out = source.to_string();
    out.insert_str(end + 1, &format!("\n{indent}    {call}"));
    let row = source[..=end].matches('\n').count() as u32 + 2;
    Some((out, row))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine_line(manifest: &str) -> Option<&str> {
        let mut lines = manifest.lines();
        lines.find(|line| line.starts_with("ponko ="))
    }

    #[test]
    fn sharp_pixels_are_read_from_the_code() {
        assert!(says_sharp("Game::new(T, 1, 1).pixel_art(320, 180)"));
        assert!(says_sharp(".default_texture_filter(TextureFilter::Nearest) // art"));
        assert!(!says_sharp(".default_texture_filter(TextureFilter::Linear).x(Nearest)"));
        assert!(!says_sharp("// Pixel art? Add `.pixel_art(320, 180)`"));
    }

    #[test]
    fn the_version_is_changed_and_nothing_else() {
        let text = "[package]\nname = \"a\"\nversion = \"0.1.0\" # soon\n";
        assert_eq!(version(text).as_deref(), Some("0.1.0"));
        let new = with_version(text, "1.0.0-beta.2").unwrap();
        assert_eq!(new, text.replace("0.1.0", "1.0.0-beta.2"));
        for wrong in ["", "1", "1.2", "1.2.x", "01.2.3", "1.2.3 beta"] {
            assert!(with_version(text, wrong).is_err(), "{wrong}");
        }
        assert_eq!(version("[package]\nversion.workspace = true\n"), None);
    }

    #[test]
    fn a_feature_is_added_and_the_rest_of_the_manifest_stays() {
        let with = |ponko: &str| {
            let text = format!("[dependencies]\n# the engine\n{ponko}\nserde = \"1\" # yes\n");
            let new = with_engine_feature(&text, "physics").unwrap();
            assert!(new.starts_with("[dependencies]\n# the engine\n") && new.ends_with("serde = \"1\" # yes\n"));
            assert!(engine_features(&new).unwrap().contains("physics"));
            engine_line(&new).unwrap().to_string()
        };
        assert_eq!(
            with(r#"ponko = "0.2""#),
            r#"ponko = { version = "0.2", features = ["physics"] }"#
        );
        assert_eq!(
            with(r#"ponko = { path = "../p", features = ["3d"] }"#),
            r#"ponko = { path = "../p", features = ["3d", "physics"] }"#
        );
        let there = r#"ponko = { version = "0.2", features = ["physics"] }"#;
        assert_eq!(with(there), there);
        let table = "[dependencies.ponko]\nversion = \"0.2\"\nfeatures = [\n    \"3d\",\n]\n";
        let new = with_engine_feature(table, "physics3d").unwrap();
        assert!(new.contains("    \"3d\",\n    \"physics3d\",\n]"), "{new}");
        assert!(with_engine_feature("[dependencies]\n", "3d").is_err());
    }

    #[test]
    fn a_call_goes_into_the_chain_of_the_game() {
        let source = "// Game::new(\nfn game() -> Game {\n    Game::new(\"a) \\\" // b\", W as u32, h(2))\n        \
                      // first\n        .sim_system(walk)\n        .setup(|ctx| ctx.quit())\n}\n";
        let (new, line) = with_game_call(source, ".physics(DOWN)", &[]).unwrap();
        assert!(
            new.contains("h(2))\n        .physics(DOWN)\n        // first\n"),
            "{new}"
        );
        assert_eq!((line, new.lines().nth(3)), (4, Some("        .physics(DOWN)")));
        let (new, line) = with_game_call(source, ".sim_system(fly)", &["sim_system"]).unwrap();
        assert!(
            new.contains("(walk)\n        .sim_system(fly)\n        .setup"),
            "{new}"
        );
        assert_eq!(line, 6);
        let (new, _) = with_game_call(
            "Game::from_project(ponko::project!())\n    .run();",
            ".vsync(false)",
            &[],
        )
        .unwrap();
        assert_eq!(
            new,
            "Game::from_project(ponko::project!())\n    .vsync(false)\n    .run();"
        );
        assert!(with_game_call("fn main() { run(\"Game::new(1)\") }", ".x()", &[]).is_none());
    }
}
