//! Lists the files of the starter kits (`templates/kits`) for
//! `src/templates.rs`, so that a new picture or level needs no line there.
//!
//! A kit is its own folder laid over what it shares with other kits
//! (`common` with the title, the pause menu and the saves, `music`, and
//! `dungeon` with models), laid over the build files and `main.rs` of the
//! plain 2D or 3D template.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};

struct Kit {
    /// Its folder.
    name: &'static str,
    /// The template its build files are from.
    template: &'static str,
    /// The folders it shares with other kits.
    shares: &'static [&'static str],
    /// The features it needs of the engine besides those of that template.
    features: &'static [&'static str],
}

const KITS: &[Kit] = &[
    Kit {
        name: "platformer",
        template: "2d",
        shares: &["common", "music"],
        features: &[],
    },
    Kit {
        name: "top-down",
        template: "2d",
        shares: &["common", "music"],
        features: &[],
    },
    Kit {
        name: "adventure",
        template: "3d",
        shares: &["common", "music", "dungeon"],
        features: &["navmesh"],
    },
    Kit {
        name: "first-person",
        template: "3d",
        shares: &["common", "dungeon"],
        features: &["navmesh"],
    },
];

/// What a kit has from that template, as the files are called there.
const FROM_TEMPLATE: [&str; 6] = [
    ".cargo/config.toml",
    ".gitignore",
    ".mcp.json",
    "CLAUDE.md",
    "Cargo.toml.liquid",
    "src/main.rs",
];

/// Every file below `dir`, by its path from `base`.
fn files(dir: &Path, base: &Path, out: &mut BTreeMap<String, PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("a readable folder").path();
        if path.is_dir() {
            files(&path, base, out);
        } else if !path.ends_with(".DS_Store") {
            let name = path.strip_prefix(base).expect("below it").to_string_lossy();
            out.insert(name.replace('\\', "/"), path);
        }
    }
}

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=templates");
    let var = |name| PathBuf::from(std::env::var_os(name).expect("set by Cargo"));
    let templates = var("CARGO_MANIFEST_DIR").join("templates");
    let mut text = String::from("match self.name() {\n");
    for kit in KITS {
        let mut found = BTreeMap::new();
        for name in FROM_TEMPLATE {
            let made = if name == "Cargo.toml.liquid" {
                "Cargo.toml"
            } else {
                name
            };
            found.insert(made.to_string(), templates.join(kit.template).join(name));
        }
        for folder in kit.shares.iter().chain([&kit.name]) {
            let folder = templates.join("kits").join(folder);
            files(&folder, &folder, &mut found);
        }
        // The manifest is the first, as in the other templates.
        let mut manifest = found.remove_entry("Cargo.toml").expect("in FROM_TEMPLATE");
        if !kit.features.is_empty() {
            let plain = std::fs::read_to_string(&manifest.1).expect("a text");
            let more: String = kit.features.iter().map(|name| format!(", \"{name}\"")).collect();
            let more = plain.replacen("\"] }", &format!("\"{more}] }}"), 1);
            assert_ne!(plain, more, "the engine's features are where they were");
            manifest.1 = var("OUT_DIR").join(format!("{}.toml", kit.name));
            std::fs::write(&manifest.1, more).expect("OUT_DIR can be written");
        }
        writeln!(text, "    {:?} => &[", kit.name).expect("a String");
        for (name, path) in std::iter::once(manifest).chain(found) {
            let path = path.to_string_lossy();
            writeln!(text, "        ({name:?}, include_bytes!({path:?})),").expect("a String");
        }
        text.push_str("    ],\n");
    }
    text.push_str("    kit => unreachable!(\"build.rs lists no kit `{kit}`\"),\n}\n");
    std::fs::write(var("OUT_DIR").join("kits.rs"), text).expect("OUT_DIR can be written");
}
