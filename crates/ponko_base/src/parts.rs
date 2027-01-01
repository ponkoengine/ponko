//! Which crates are the engine's: what tells its types from the game's.

/// The crates a game gets with `ponko`.
pub const CRATES: [&str; 20] = [
    "ponko",
    "ponko_anim",
    "ponko_aseprite",
    "ponko_audio",
    "ponko_base",
    "ponko_ecs",
    "ponko_ffi",
    "ponko_image_diff",
    "ponko_input",
    "ponko_lobby",
    "ponko_macros",
    "ponko_nav",
    "ponko_net",
    "ponko_physics",
    "ponko_reflect",
    "ponko_render",
    "ponko_text",
    "ponko_ui",
    "ponko_unity",
    "ponko_world",
];

/// Whether the engine has the thing with this path (`std::any::type_name`).
pub fn has(path: &str) -> bool {
    path.split("::").next().is_some_and(|name| CRATES.contains(&name))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The programs made with the engine: their types are like a game's.
    const PROGRAMS: [&str; 4] = ["ponko_bench", "ponko_cli", "ponko_editor", "ponko_mcp"];

    #[test]
    fn every_crate_is_known() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        for folder in std::fs::read_dir(crates).expect("the crates") {
            let folder = folder.expect("a folder");
            let name = folder.file_name().into_string().expect("a name");
            if folder.path().join("Cargo.toml").is_file() && !PROGRAMS.contains(&name.as_str()) {
                assert!(CRATES.contains(&name.as_str()), "{name} is missing in CRATES");
            }
        }
    }

    #[test]
    fn a_game_with_a_name_like_ours_is_no_part_of_the_engine() {
        assert!(has("ponko_world::hierarchy::State"));
        assert!(!has("ponko_hunt::Score"));
        assert!(!has("rewind::Mood"));
    }
}
