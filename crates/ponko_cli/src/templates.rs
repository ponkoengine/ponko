//! The project templates, embedded from `templates/<kind>/`.
//!
//! The same folders are cargo-generate templates, so their text uses its
//! placeholders (`{{project-name}}`, `{{crate_name}}`) and the manifest is
//! `Cargo.toml.liquid`; [`crate::new`] fills them in the same way. A test
//! checks that every file of a template folder is listed here.
//!
//! The starter kits (`templates/kits`) share files with each other and with
//! the 2D and 3D templates; `build.rs` puts them together. Only `ponko new`
//! makes them, so they may have a `{{title}}`, too.

/// Which template.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A 2D game: a window, sprites and shapes, default engine features.
    TwoD,
    /// A 3D game: the `3d` feature, a mesh, a camera and a sun.
    ThreeD,
    /// A simulation without window, GPU or sound (`default-features = false`).
    Headless,
    /// A dedicated game server: headless, `run_server`, a bot client and a
    /// container image recipe.
    Server,
    /// A plugin crate for other people's games: a library with a `Plugin`,
    /// headless tests, the engine without default features.
    Plugin,
    /// A small finished game to change into another.
    Kit(Kit),
}

/// Which starter kit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kit {
    Platformer,
    TopDown,
    Adventure,
    FirstPerson,
}

/// (path in the generated project, content) of every file of a template.
pub type Files = &'static [(&'static str, &'static [u8])];

impl Kit {
    pub const ALL: [Kit; 4] = [Kit::Platformer, Kit::TopDown, Kit::Adventure, Kit::FirstPerson];

    /// As `--kit` takes it.
    pub fn name(self) -> &'static str {
        match self {
            Kit::Platformer => "platformer",
            Kit::TopDown => "top-down",
            Kit::Adventure => "adventure",
            Kit::FirstPerson => "first-person",
        }
    }

    /// The kit of that name.
    pub fn named(name: &str) -> Option<Kit> {
        Kit::ALL.into_iter().find(|kit| kit.name() == name)
    }

    fn files(self) -> Files {
        include!(concat!(env!("OUT_DIR"), "/kits.rs"))
    }
}

/// A template file's text, or `None` for a picture or a sound.
pub fn text(content: &[u8]) -> Option<&str> {
    std::str::from_utf8(content).ok()
}

impl Kind {
    #[cfg(test)]
    pub const ALL: [Kind; 5 + Kit::ALL.len()] = {
        let mut all = [Kind::Plugin; 5 + Kit::ALL.len()];
        all[0] = Kind::TwoD;
        all[1] = Kind::ThreeD;
        all[2] = Kind::Headless;
        all[3] = Kind::Server;
        let mut i = 0;
        while i < Kit::ALL.len() {
            all[5 + i] = Kind::Kit(Kit::ALL[i]);
            i += 1;
        }
        all
    };

    /// The template's folder under `templates/`, a kit's under `templates/kits`.
    #[cfg(test)]
    pub fn folder(self) -> &'static str {
        match self {
            Kind::TwoD => "2d",
            Kind::ThreeD => "3d",
            Kind::Headless => "headless",
            Kind::Server => "server",
            Kind::Plugin => "plugin",
            Kind::Kit(kit) => kit.name(),
        }
    }

    /// Every file, the manifest first.
    pub fn files(self) -> Files {
        match self {
            Kind::TwoD => TWO_D,
            Kind::ThreeD => THREE_D,
            Kind::Headless => HEADLESS,
            Kind::Server => SERVER,
            Kind::Plugin => PLUGIN,
            Kind::Kit(kit) => kit.files(),
        }
    }

    /// Every file that isn't a picture or a sound.
    #[cfg(test)]
    pub fn texts(self) -> impl Iterator<Item = (&'static str, &'static str)> {
        self.files()
            .iter()
            .filter_map(|(name, content)| Some((*name, text(content)?)))
    }

    /// The text of one file.
    #[cfg(test)]
    pub fn text(self, name: &str) -> &'static str {
        let file = self.texts().find(|(n, _)| *n == name);
        file.unwrap_or_else(|| panic!("templates/{} has no {name}", self.folder()))
            .1
    }
}

/// Files every template has, under the same names. The manifest is
/// `Cargo.toml.liquid` in the folder (see the module docs).
macro_rules! template {
    ($dir:literal, $test:literal $(, $extra:literal)*) => {
        &[
            (
                "Cargo.toml",
                include_bytes!(concat!("../templates/", $dir, "/Cargo.toml.liquid")),
            ),
            (
                ".gitignore",
                include_bytes!(concat!("../templates/", $dir, "/.gitignore")),
            ),
            (".mcp.json", include_bytes!(concat!("../templates/", $dir, "/.mcp.json"))),
            (
                ".cargo/config.toml",
                include_bytes!(concat!("../templates/", $dir, "/.cargo/config.toml")),
            ),
            ("AGENTS.md", include_bytes!(concat!("../templates/", $dir, "/AGENTS.md"))),
            ("CLAUDE.md", include_bytes!(concat!("../templates/", $dir, "/CLAUDE.md"))),
            ("README.md", include_bytes!(concat!("../templates/", $dir, "/README.md"))),
            (
                "assets/project.json",
                include_bytes!(concat!("../templates/", $dir, "/assets/project.json")),
            ),
            (
                "assets/settings.json",
                include_bytes!(concat!("../templates/", $dir, "/assets/settings.json")),
            ),
            (
                "src/lib.rs",
                include_bytes!(concat!("../templates/", $dir, "/src/lib.rs")),
            ),
            (
                "src/main.rs",
                include_bytes!(concat!("../templates/", $dir, "/src/main.rs")),
            ),
            ($test, include_bytes!(concat!("../templates/", $dir, "/", $test))),
            $(($extra, include_bytes!(concat!("../templates/", $dir, "/", $extra))),)*
        ]
    };
}

const TWO_D: Files = template!("2d", "tests/game.rs", "assets/levels/main.json", "assets/input.json");
const THREE_D: Files = template!("3d", "tests/game.rs", "assets/levels/main.json", "assets/input.json");
const HEADLESS: Files = template!("headless", "tests/sim.rs");
const SERVER: Files = template!(
    "server",
    "tests/server.rs",
    "examples/client.rs",
    "Dockerfile",
    ".dockerignore"
);

/// A library, not a game: no `main`, assets or MCP config.
const PLUGIN: Files = &[
    ("Cargo.toml", include_bytes!("../templates/plugin/Cargo.toml.liquid")),
    (".gitignore", include_bytes!("../templates/plugin/.gitignore")),
    (
        ".cargo/config.toml",
        include_bytes!("../templates/plugin/.cargo/config.toml"),
    ),
    ("AGENTS.md", include_bytes!("../templates/plugin/AGENTS.md")),
    ("CLAUDE.md", include_bytes!("../templates/plugin/CLAUDE.md")),
    ("README.md", include_bytes!("../templates/plugin/README.md")),
    ("src/lib.rs", include_bytes!("../templates/plugin/src/lib.rs")),
    ("tests/plugin.rs", include_bytes!("../templates/plugin/tests/plugin.rs")),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn files_on_disk(dir: &Path, base: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path: PathBuf = entry.unwrap().path();
            if path.is_dir() {
                files_on_disk(&path, base, out);
            } else {
                let rel = path.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
                out.push(rel);
            }
        }
    }

    #[test]
    fn every_file_of_a_template_folder_is_embedded() {
        for kind in Kind::ALL {
            // `build.rs` lists what is there.
            if matches!(kind, Kind::Kit(_)) {
                continue;
            }
            let base = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("templates")
                .join(kind.folder());
            let mut on_disk = Vec::new();
            files_on_disk(&base, &base, &mut on_disk);
            // Only cargo-generate reads its config; `ponko new` doesn't copy it.
            on_disk.retain(|f| f != "cargo-generate.toml");
            let mut embedded: Vec<String> = kind
                .files()
                .iter()
                .map(|(name, _)| {
                    if *name == "Cargo.toml" {
                        "Cargo.toml.liquid".to_string()
                    } else {
                        name.to_string()
                    }
                })
                .collect();
            on_disk.sort();
            embedded.sort();
            assert_eq!(
                on_disk,
                embedded,
                "templates/{}: list new files in templates.rs",
                kind.folder()
            );
        }
    }

    #[test]
    fn templates_use_only_the_placeholders_ponko_new_fills() {
        for kind in Kind::ALL {
            for (name, text) in kind.texts() {
                let rest = text.replace("{{project-name}}", "").replace("{{crate_name}}", "");
                let rest = if matches!(kind, Kind::Kit(_)) {
                    rest.replace("{{title}}", "")
                } else {
                    rest
                };
                assert!(
                    !rest.contains("{{") && !rest.contains("{%"),
                    "templates/{}/{name} has a Liquid tag `ponko new` would leave as it is",
                    kind.folder()
                );
            }
        }
    }

    /// The `ponko = "..."` requirement a template of this release carries
    /// (`release-check.py bump` writes it): the minor (`0.2`, after 1.0 the
    /// major), or for a release candidate the candidate itself, since Cargo
    /// never picks a pre-release for `"0.2"`.
    fn engine_pin(version: &str) -> String {
        if version.contains('-') {
            return version.to_string();
        }
        let mut parts = version.split('.');
        let (major, minor) = (parts.next().unwrap(), parts.next().unwrap());
        if major == "0" {
            format!("{major}.{minor}")
        } else {
            major.to_string()
        }
    }

    #[test]
    fn engine_pin_is_the_minor_or_the_candidate() {
        assert_eq!(engine_pin("0.1.0"), "0.1");
        assert_eq!(engine_pin("0.2.3"), "0.2");
        assert_eq!(engine_pin("0.2.0-rc.1"), "0.2.0-rc.1");
        assert_eq!(engine_pin("1.4.0"), "1");
    }

    #[test]
    fn templates_depend_on_this_release_of_the_engine() {
        // `ponko_cli` is released with the engine, at the same version.
        let wanted = engine_pin(env!("CARGO_PKG_VERSION"));
        for kind in Kind::ALL {
            let manifest = kind.text("Cargo.toml");
            let line = manifest.lines().find(|l| l.starts_with("ponko = ")).unwrap();
            assert!(
                line.contains(&format!("version = \"{wanted}\"")),
                "templates/{}/Cargo.toml.liquid should depend on ponko {wanted} (the version of this release): {line}",
                kind.folder()
            );
        }
    }

    #[test]
    fn no_template_opens_a_window_in_its_tests() {
        for kind in Kind::ALL {
            for (name, text) in kind.texts() {
                if name.starts_with("tests/") {
                    assert!(text.contains(".run_headless"), "{name} runs headless");
                    assert!(
                        !text.contains(".run()"),
                        "templates/{}/{name} must not open a window",
                        kind.folder()
                    );
                }
            }
        }
    }

    /// The plugin template's dependency contract: no engine default
    /// features, so a plugin never turns on a window, sound or a GPU for
    /// the games that use it.
    #[test]
    fn the_plugin_template_builds_the_engine_without_default_features() {
        let manifest = Kind::Plugin.text("Cargo.toml");
        let line = manifest.lines().find(|l| l.starts_with("ponko = ")).unwrap();
        assert!(line.contains("default-features = false"), "{line}");
        let lib = Kind::Plugin.text("src/lib.rs");
        assert!(lib.contains("impl Plugin for"), "the template is a plugin");
        for (name, text) in Kind::Plugin.texts().filter(|(n, _)| n.ends_with(".rs")) {
            assert!(!text.contains("ponko::__"), "{name} uses only the public API");
        }
    }

    /// What `tests/plugin-crate/Cargo.toml` has after the template's text.
    const PLUGIN_CRATE_WORKSPACE: &str =
        "\n# Only in the engine's copy: its own workspace, outside the engine's.\n[workspace]\n";

    /// `tests/plugin-crate` in the engine is this template, generated as
    /// `plugin-crate` against the checkout (`path = "../.."`); the engine's
    /// `tests/plugin_crate.rs` builds it outside the workspace and runs its
    /// tests. `PONKO_UPDATE_PLUGIN_CRATE=1` rewrites it after a template change.
    #[test]
    fn the_engines_outside_plugin_crate_is_this_template() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/plugin-crate");
        let update = std::env::var_os("PONKO_UPDATE_PLUGIN_CRATE").is_some();
        for (name, text) in Kind::Plugin.texts() {
            let mut wanted = crate::new::fill(text, "plugin-crate", "plugin_crate");
            if name == "Cargo.toml" {
                wanted = crate::new::set_engine(&wanted, &crate::new::Engine::Path("../..".into())).unwrap();
                // A workspace of its own: inside the engine's folder, Cargo
                // would take it for a member (`"."` is one, and every
                // folder below it with it), so `exclude` can't keep it out.
                wanted.push_str(PLUGIN_CRATE_WORKSPACE);
            }
            let path = dir.join(name);
            if update {
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, &wanted).unwrap();
            }
            let found = std::fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n");
            assert!(
                found == wanted,
                "tests/plugin-crate/{name} differs from templates/plugin: run this test with PONKO_UPDATE_PLUGIN_CRATE=1"
            );
        }
    }

    /// The server's dependency contract: the engine without default
    /// features and none turned back on, so no window, GPU, audio or
    /// gamepad library reaches the container. `scripts/feature-deps.sh`
    /// checks the dependency graph this line gives.
    #[test]
    fn the_server_template_builds_the_engine_without_window_gpu_or_audio() {
        let manifest = Kind::Server.text("Cargo.toml");
        let line = manifest.lines().find(|l| l.starts_with("ponko = ")).unwrap();
        assert!(line.contains("default-features = false"), "{line}");
        assert!(!line.contains("features = ["), "no engine features: {line}");
        for (name, text) in Kind::Server.texts() {
            assert!(
                !text.contains(".run()") && !text.contains(".run(|"),
                "{name} opens no window"
            );
        }
    }

    /// The build settings the guide's "Build times and download sizes"
    /// measured: optimized dependencies with line tables only, syn left
    /// unoptimized, and the linker notes in `.cargo/config.toml`, which set
    /// nothing until a line is uncommented (so a project builds the same on
    /// every system out of the box). The lines that count share the built
    /// engine between projects and keep their own code apart.
    #[test]
    fn game_templates_have_the_measured_fast_build_settings() {
        for kind in Kind::ALL.into_iter().filter(|kind| *kind != Kind::Plugin) {
            let manifest = kind.text("Cargo.toml");
            assert!(
                manifest.contains("[profile.dev.package.\"*\"]\nopt-level = 3\n"),
                "templates/{}: dependencies optimized",
                kind.folder()
            );
            assert!(
                manifest.contains("debug = \"line-tables-only\""),
                "templates/{}",
                kind.folder()
            );
            assert!(
                manifest.contains("[profile.dev.package.syn]\nopt-level = 0\n"),
                "templates/{}: syn unoptimized",
                kind.folder()
            );
            let config = kind.text(".cargo/config.toml");
            let set: Vec<&str> = config
                .lines()
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .collect();
            assert_eq!(
                set,
                [
                    "[build]",
                    "build-dir = \"{cargo-cache-home}/ponko-build\"",
                    "[env]",
                    "PONKO_PROJECT = { value = \"\", relative = true, force = true }",
                ],
                "templates/{}/.cargo/config.toml",
                kind.folder()
            );
        }
    }

    /// In the folder that all projects are built in, cargo takes two copies
    /// of a project for one. The templates' config and the line in their
    /// `src/lib.rs` have it build each from its own files.
    #[test]
    fn copies_of_a_project_run_their_own_code() {
        const LINE: &str = "\nconst _: Option<&str> = option_env!(\"PONKO_PROJECT\");\n";
        for kind in Kind::ALL {
            let lib = kind.text("src/lib.rs");
            assert_eq!(lib.matches(LINE).count(), 1, "templates/{}", kind.folder());
        }
        let folder = std::env::temp_dir().join(format!("ponko-copies-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let shared = folder.join("build").to_string_lossy().replace('\\', "/");
        let config = Kind::TwoD.text(".cargo/config.toml");
        let config = config.replace("{cargo-cache-home}/ponko-build", &shared);
        assert!(config.contains(&shared));
        let write = |copy: &str, file: &str, text: &str| {
            let path = folder.join(copy).join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        for copy in ["one", "two"] {
            let manifest = "[package]\nname = \"twin\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n";
            write(copy, "Cargo.toml", manifest);
            write(copy, ".cargo/config.toml", &config);
            write(
                copy,
                "src/lib.rs",
                &format!("{LINE}pub const NAME: &str = \"{copy}\";\n"),
            );
            write(copy, "src/main.rs", "fn main() { print!(\"{}\", twin::NAME) }\n");
        }
        // Both were written before either is built, so only the line tells
        // cargo that there is something to do.
        for copy in ["one", "two", "one"] {
            let ran = std::process::Command::new(env!("CARGO"))
                .args(["run", "--quiet", "--offline"])
                .current_dir(folder.join(copy))
                .env_remove("CARGO_TARGET_DIR")
                .env_remove("CARGO_BUILD_TARGET_DIR")
                .env_remove("CARGO_BUILD_BUILD_DIR")
                // As in a program that `cargo run` started.
                .env("PONKO_PROJECT", "another")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&ran.stdout);
            assert_eq!(said, copy, "{}", String::from_utf8_lossy(&ran.stderr));
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// All of the engine's default features, the inspector as the game's own
    /// feature `dev`, which `ponko package` leaves out.
    #[test]
    fn window_templates_keep_the_inspector_in_their_dev_feature() {
        let engine = include_str!("../../../Cargo.toml");
        let default = engine.lines().find(|l| l.starts_with("default = [")).unwrap();
        for kind in [Kind::TwoD, Kind::ThreeD] {
            let manifest = kind.text("Cargo.toml");
            assert!(manifest.contains("default = [\"dev\"]\ndev = [\"ponko/inspector\"]\n"));
            let line = manifest.lines().find(|l| l.starts_with("ponko = ")).unwrap();
            assert!(
                line.contains("default-features = false") && !line.contains("inspector"),
                "{line}"
            );
            for feature in default.split('"').skip(1).step_by(2).filter(|&f| f != "inspector") {
                // `3d` brings `image-jpeg`.
                let there =
                    line.contains(&format!("\"{feature}\"")) || feature == "image-jpeg" && line.contains("\"3d\"");
                assert!(there, "{feature}: {line}");
            }
        }
    }

    /// The size profiles the packaging and web chapters name.
    #[test]
    fn window_templates_have_the_size_profiles_for_downloads() {
        for kind in [Kind::TwoD, Kind::ThreeD] {
            let manifest = kind.text("Cargo.toml");
            let dist = "[profile.dist]\ninherits = \"release\"\nlto = \"fat\"\ncodegen-units = 1\nstrip = true\n";
            assert!(manifest.contains(dist), "templates/{}: [profile.dist]", kind.folder());
            let web =
                "[profile.dist-web]\ninherits = \"release\"\nlto = \"fat\"\ncodegen-units = 1\nopt-level = \"s\"\n";
            assert!(
                manifest.contains(web),
                "templates/{}: [profile.dist-web]",
                kind.folder()
            );
            // wasm-bindgen reads the target_features section `strip` removes.
            let web_profile = &manifest[manifest.find("[profile.dist-web]").unwrap()..];
            assert!(
                !web_profile.contains("strip"),
                "templates/{}: dist-web must not strip",
                kind.folder()
            );
        }
    }

    #[test]
    fn the_server_image_runs_the_package_as_a_non_root_user() {
        let dockerfile = Kind::Server.text("Dockerfile");
        assert!(
            dockerfile.contains("ponko package --format folder"),
            "built with ponko package"
        );
        assert!(dockerfile.contains("USER nonroot"));
        assert!(dockerfile.contains("STOPSIGNAL SIGTERM"));
        assert!(dockerfile.contains("ENTRYPOINT [\"/app/{{project-name}}\"]"));
    }
}
