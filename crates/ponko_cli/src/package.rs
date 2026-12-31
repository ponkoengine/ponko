//! `ponko package`: a game, built in release, laid out and archived the way
//! players download it, then started once headless to check it runs.
//! `ponko notices`: only the third-party notices, for a library.
//!
//! What goes where is [`layout`] (pure, tested for every platform); the
//! archives and icons are [`archive`]; the notices are [`notices`]; the
//! smoke run is [`smoke`]. This module runs Cargo and ties them together.

mod android;
pub(crate) mod archive;
mod bindgen;
mod dxc;
mod flags;
mod layout;
mod licenses;
mod notices;
mod pe;
pub(crate) mod serve;
mod smoke;
mod symbols;
mod tools;

use layout::{Built, FileCopy, Format, Game, Metadata, Os, PackMeta, Platform, Source};
use serde_json::Value;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub const USAGE: &str = "\
ponko package: build a game and package it the way players download it

Usage:
  ponko package [--bin <name> | --example <name>] [options]

Run it in the game's folder. It builds the game in release, collects its
assets, licenses and THIRD-PARTY-NOTICES.txt, lays them out for the platform,
archives them and starts the packaged game once headless (`PONKO_SMOKE`) to
check it runs. The files under assets/ ship as one asset pack, assets.pack
(as `ponko pack` makes it), which the game reads where its assets/ folder
would be. The pack holds them cooked (as `ponko cook` makes them: textures
compressed when the game reads KTX2, meshes optimized, sounds in FLAC,
shaders checked), under the same names. The name, id and icon come from
the game's project file, assets/project.json (an example's from
assets/<example>/project.json), and what goes in from its \"package\" (assets,
files, pack, orientation, windows_dxc, web_page); see the guide's packaging
chapter.

What it makes, by platform (the host's unless --target or --web):
  Windows  a folder with the .exe and DXC, zipped         (--format zip)
  macOS    an app bundle (Name.app) in a disk image       (--format dmg; zip
           where there is no hdiutil)
  Linux    a folder, as a .tar.gz                         (--format tar.gz)
  Web      a folder to put on any static web host         (--web)
  iOS      an app bundle (Name.app): for a device in an   (--target ios;
           ipa, signed by your --sign program              --format ipa)
           for the simulator, zipped                       (--target ios-sim;
                                                            --format zip)
  Android  an apk, signed with the debug key for testing, (--target android;
           or by your --sign program; an app bundle for    --format apk,
           Google Play (needs bundletool)                  --format aab)

Options:
  --bin <name>, --example <name>  The program (default: the package's binary)
  -p, --package <name>            The package, in a workspace
  --manifest-path <path>          The game's Cargo.toml (default: found from here)
  --target <triple>               Build for another platform (cross-compiling);
                                  `windows` is x86_64-pc-windows-msvc,
                                  `ios` is aarch64-apple-ios (devices),
                                  `ios-sim` aarch64-apple-ios-sim (the
                                  simulator on an Apple silicon Mac),
                                  `android` aarch64-linux-android (needs
                                  the Android SDK and NDK, see the guide)
  --web                           Build for browsers (wasm32-unknown-unknown;
                                  `ponko run --web` tries one here)
  --threads                       With --web: build with worker threads
                                  (nightly with rust-src, or the toolchain
                                  PONKO_WEB_TOOLCHAIN names). Adds
                                  ponko-worker.js and files that send the
                                  cross-origin isolation headers on Netlify,
                                  Cloudflare Pages, Vercel and Apache; the
                                  guide's \"Threads on the web\" has the rest
  --isolation-worker              With --threads: add ponko-isolate.js, a
                                  service worker that sends those headers
                                  on hosts that can't (one reload on the
                                  first visit; see the guide)
  --features <list>, --no-default-features   As for cargo build. The game's
                                  default feature `dev` (its inspector, in the
                                  templates) is left out unless you name it
  --profile <name>                The Cargo profile (default: release)
  --locked                        As for cargo build
  --no-build                      Package the program as already built
  --no-symbols                    Don't keep the program's symbols, which read
                                  crash reports, in <package>-symbols/
                                  (a shorter build)
  --no-pack                       Ship the assets as loose files in assets/
                                  instead of one assets.pack (cooked too)
  --no-cook                       Ship the source files as they are
  --max-entry-size <bytes>, --max-pack-size <bytes>, --max-entries <n>
                                  The caps on what assets.pack may unpack to
                                  (default 1 GiB a file, 16 GiB in all,
                                  1000000 files; sizes take KiB, MiB, GiB).
                                  A pack the engine's defaults would refuse to
                                  read is refused unless you raise them, and
                                  then the game must too (`Game::pack_limits`)
  --format <list>                 folder, zip, tar.gz, dmg, ipa, apk, aab (comma-separated);
                                  `folder` alone: the plain folder, no archive
                                  and no app bundle
  --out <dir>                     Where to put the package (default: target/package)
  --no-smoke                      Don't start the packaged game
  --smoke-ticks <n>               Ticks of the smoke run (default: 120)
  --smoke-timeout <seconds>       How long it may take (default: 120)
  --sign <program>                Run <program> to sign: `<program> sign <path>`
                                  before archiving (the .app, or the program),
                                  `<program> archive <path>` for each archive
                                  (see the guide; without it a macOS app is
                                  sealed ad hoc, which is not a trusted signature,
                                  and an apk or aab is signed with the debug key;
                                  with it they come unsigned to `archive`)";

pub const NOTICES_USAGE: &str = "\
ponko notices: write THIRD-PARTY-NOTICES.txt for a crate

Usage:
  ponko notices --out <file> [-p <package>] [--title <text>] [--manifest-path <path>]
                [--target <triple>] [--features <list>] [--no-default-features] [--locked]

Lists every library the crate's library links on the platform (its normal
dependencies with the given features), with their licenses, the way
`ponko package` writes them for a game. For shipping a library, such as a
C library built from Rust.

Options:
  --out <file>                 Where to write the notices
  -p, --package <name>         The crate, in a workspace
  --title <text>               The heading (default: the crate's name)
  --manifest-path <path>       The crate's Cargo.toml (default: found from here)
  --target <triple>            The platform it links for (default: this one)
  --features <list>, --no-default-features   As for cargo build
  --locked                     As for cargo build";

/// The parsed arguments of `ponko package` (and `ponko notices`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub bin: Option<String>,
    pub example: Option<String>,
    pub package: Option<String>,
    pub manifest_path: Option<PathBuf>,
    pub target: Option<String>,
    pub web: bool,
    /// `--threads`: a web build with worker threads.
    pub threads: bool,
    /// `--isolation-worker`: the service worker that sends the isolation
    /// headers, for a web build with threads.
    pub isolation_worker: bool,
    pub features: Option<String>,
    pub no_default_features: bool,
    pub profile: Option<String>,
    pub locked: bool,
    pub no_build: bool,
    /// `--no-symbols`: build as the profile says and keep none.
    pub no_symbols: bool,
    pub no_pack: bool,
    pub no_cook: bool,
    pub formats: Option<Vec<Format>>,
    pub out: Option<PathBuf>,
    pub no_smoke: bool,
    pub smoke_ticks: Option<u64>,
    pub smoke_timeout: Option<u64>,
    pub sign: Option<PathBuf>,
    /// The caps the game's asset pack must stay within.
    pub limits: crate::pack::Limits,
    /// Settings of the profile for this build alone, as for `cargo --config`
    /// (`ponko run --web`).
    pub config: Vec<String>,
    /// `ponko notices` only.
    pub title: Option<String>,
}

impl Options {
    pub fn parse(args: &[String], usage: &str) -> Result<Options, String> {
        let mut o = Options::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let (flag, inline) = match arg.split_once('=') {
                Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
                _ => (arg.as_str(), None),
            };
            let mut value = || {
                inline
                    .clone()
                    .or_else(|| args.next().cloned())
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| format!("{flag} needs a value\n\n{usage}"))
            };
            let number = |v: String| {
                v.parse::<u64>()
                    .map_err(|_| format!("{flag} takes a number, not `{v}`"))
            };
            // One parser serves both commands; a flag the other one uses
            // would be accepted and do nothing.
            let notices = usage == NOTICES_USAGE;
            if notices && flag.starts_with('-') && !NOTICES_FLAGS.contains(&flag) {
                return Err(format!(
                    "`ponko notices` doesn't take {flag} (a `ponko package` option)\n\n{usage}"
                ));
            }
            if !notices && flag == "--title" {
                return Err("--title is for `ponko notices`; `ponko package` names the notices after the game".into());
            }
            match flag {
                "--bin" => o.bin = Some(value()?),
                "--example" => o.example = Some(value()?),
                "-p" | "--package" => o.package = Some(value()?),
                "--manifest-path" => o.manifest_path = Some(value()?.into()),
                "--target" => o.target = Some(layout::target_alias(&value()?).to_string()),
                "--web" => o.web = true,
                "--threads" => o.threads = true,
                "--isolation-worker" => o.isolation_worker = true,
                "--features" | "-F" => o.features = Some(value()?),
                "--no-default-features" => o.no_default_features = true,
                "--profile" => o.profile = Some(value()?),
                "--release" => o.profile = Some("release".into()),
                "--locked" => o.locked = true,
                "--no-build" => o.no_build = true,
                "--no-symbols" => o.no_symbols = true,
                "--no-pack" => o.no_pack = true,
                "--no-cook" => o.no_cook = true,
                "--format" => o.formats = Some(Format::parse_list(&value()?)?),
                "--out" => o.out = Some(value()?.into()),
                "--no-smoke" => o.no_smoke = true,
                "--smoke-ticks" => o.smoke_ticks = Some(number(value()?)?.max(1)),
                "--smoke-timeout" => o.smoke_timeout = Some(number(value()?)?.max(1)),
                "--sign" => o.sign = Some(value()?.into()),
                "--max-entry-size" | "--max-pack-size" | "--max-entries" => o.limits.set(flag, &value()?)?,
                "--title" => o.title = Some(value()?),
                other => return Err(format!("unknown argument `{other}`\n\n{usage}")),
            }
        }
        if o.bin.is_some() && o.example.is_some() {
            return Err("give --bin or --example, not both".into());
        }
        if o.web && o.target.as_deref().is_some_and(|t| t != WASM) {
            return Err(format!("--web builds for {WASM}; leave out --target"));
        }
        if o.threads && !o.web {
            return Err("--threads is for web builds (desktop builds always have threads): add --web".into());
        }
        if o.isolation_worker && !o.threads {
            return Err("--isolation-worker is for web builds with threads: add --web --threads".into());
        }
        Ok(o)
    }
}

/// The options `ponko notices` uses (the rest are `ponko package`'s).
const NOTICES_FLAGS: [&str; 10] = [
    "--out",
    "-p",
    "--package",
    "--title",
    "--manifest-path",
    "--target",
    "--features",
    "-F",
    "--no-default-features",
    "--locked",
];

const WASM: &str = "wasm32-unknown-unknown";

/// What a web build with threads compiles with (each after `-C`): atomics
/// in every crate, and a shared, imported memory (at most 1 GiB) with the
/// thread-local symbols wasm-bindgen needs, which the linker doesn't add by
/// itself. As in `web/build.sh --threads`.
const WEB_THREAD_CODEGEN: [&str; 8] = [
    "target-feature=+atomics,+bulk-memory,+mutable-globals",
    "link-arg=--shared-memory",
    "link-arg=--max-memory=1073741824",
    "link-arg=--import-memory",
    "link-arg=--export=__wasm_init_tls",
    "link-arg=--export=__tls_size",
    "link-arg=--export=__tls_align",
    "link-arg=--export=__tls_base",
];

/// [`WEB_THREAD_CODEGEN`] as rustc arguments, `-C <option>` each.
fn web_thread_flags() -> Vec<String> {
    WEB_THREAD_CODEGEN
        .iter()
        .flat_map(|o| ["-C".to_string(), o.to_string()])
        .collect()
}

/// What a program for `triple` compiles with so that it starts on any
/// machine: Microsoft's C runtime in it, which Windows doesn't come with.
/// `RUSTFLAGS` and `build.rustflags` come after it, so a project can say
/// `-C target-feature=-crt-static` there.
fn platform_flags(triple: &str) -> Vec<String> {
    if triple.ends_with("-windows-msvc") {
        ["-C", "target-feature=+crt-static"].map(str::to_string).to_vec()
    } else {
        Vec::new()
    }
}

/// The toolchain a web build with threads uses (it rebuilds the standard
/// library with `-Zbuild-std`): `PONKO_WEB_TOOLCHAIN`, else `nightly`.
fn web_threads_toolchain(env: impl Fn(&str) -> Option<String>) -> String {
    env("PONKO_WEB_TOOLCHAIN")
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "nightly".into())
}

fn cargo() -> OsString {
    std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

/// A variable of this process's environment.
fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// The cargo that builds the program: with threads rustup's `cargo`, which
/// picks the toolchain from `RUSTUP_TOOLCHAIN` (`$CARGO` is the current
/// toolchain's own), and that toolchain's rustc instead of `$RUSTC`.
fn build_cargo(options: &Options) -> Command {
    if !options.threads {
        return Command::new(cargo());
    }
    let mut cmd = Command::new("cargo");
    cmd.env_remove("RUSTC")
        .env("RUSTUP_TOOLCHAIN", web_threads_toolchain(env));
    cmd
}

/// The rustc of [`build_cargo`].
fn build_rustc(options: &Options) -> Command {
    if !options.threads {
        return Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()));
    }
    let mut cmd = Command::new("rustc");
    cmd.env("RUSTUP_TOOLCHAIN", web_threads_toolchain(env));
    cmd
}

/// Runs a program and returns its standard output; its errors go to ours.
fn output(mut cmd: Command, what: &str) -> Result<String, String> {
    cmd.stderr(Stdio::inherit());
    let out = cmd.output().map_err(|e| format!("can't run {what}: {e}"))?;
    if !out.status.success() {
        return Err(format!("{what} failed ({})", out.status));
    }
    String::from_utf8(out.stdout).map_err(|_| format!("{what} printed something that is not UTF-8"))
}

fn json(text: &str, what: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|e| format!("{what}: {e}"))
}

pub fn host_triple() -> Result<String, String> {
    let mut cmd = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()));
    cmd.arg("-vV");
    let text = output(cmd, "rustc -vV")?;
    text.lines()
        .find_map(|l| l.strip_prefix("host: "))
        .map(|h| h.trim().to_string())
        .ok_or_else(|| "rustc -vV names no host".into())
}

/// The game's package as `cargo metadata --no-deps` describes it.
struct Project {
    /// The folder the command runs in, whose `.cargo/config.toml` counts.
    cwd: PathBuf,
    manifest: PathBuf,
    package: Value,
    workspace_root: PathBuf,
    target_dir: PathBuf,
}

fn project(options: &Options, cwd: &Path) -> Result<Project, String> {
    let manifest = match &options.manifest_path {
        Some(m) => cwd.join(m),
        None => {
            let mut cmd = Command::new(cargo());
            cmd.current_dir(cwd)
                .args(["locate-project", "--message-format", "plain"]);
            PathBuf::from(output(cmd, "cargo locate-project")?.trim())
        }
    };
    let mut cmd = Command::new(cargo());
    cmd.current_dir(cwd)
        .args(["metadata", "--format-version", "1", "--no-deps", "--manifest-path"])
        .arg(&manifest);
    let meta = json(&output(cmd, "cargo metadata")?, "cargo metadata")?;
    let packages = meta["packages"].as_array().cloned().unwrap_or_default();
    let same = |p: &Value| {
        p["manifest_path"]
            .as_str()
            .is_some_and(|m| Path::new(m).canonicalize().ok() == manifest.canonicalize().ok())
    };
    let package = match &options.package {
        Some(name) => packages
            .iter()
            .find(|p| p["name"] == name.as_str())
            .cloned()
            .ok_or_else(|| format!("no package `{name}` in this workspace"))?,
        None => match packages.iter().find(|p| same(p)) {
            Some(p) => p.clone(),
            None if packages.len() == 1 => packages[0].clone(),
            None => {
                let names: Vec<&str> = packages.iter().filter_map(|p| p["name"].as_str()).collect();
                return Err(format!(
                    "{} is a workspace: pick the game with -p (one of {})",
                    manifest.display(),
                    names.join(", ")
                ));
            }
        },
    };
    let path = |v: &Value, what: &str| {
        v.as_str()
            .map(PathBuf::from)
            .ok_or(format!("cargo metadata has no {what}"))
    };
    Ok(Project {
        cwd: cwd.to_path_buf(),
        manifest: path(&package["manifest_path"], "manifest path")?,
        workspace_root: path(&meta["workspace_root"], "workspace root")?,
        target_dir: path(&meta["target_directory"], "target directory")?,
        package,
    })
}

/// (target name, is an example) of the program to package.
fn program(options: &Options, package: &Value) -> Result<(String, bool), String> {
    let targets = package["targets"].as_array().cloned().unwrap_or_default();
    let of_kind = |kind: &str| -> Vec<String> {
        targets
            .iter()
            .filter(|t| t["kind"].as_array().is_some_and(|k| k.iter().any(|k| k == kind)))
            .filter_map(|t| t["name"].as_str().map(str::to_string))
            .collect()
    };
    let name = package["name"].as_str().unwrap_or_default();
    if let Some(example) = &options.example {
        let examples = of_kind("example");
        return if examples.contains(example) {
            Ok((example.clone(), true))
        } else {
            Err(format!(
                "{name} has no example `{example}` (it has: {})",
                examples.join(", ")
            ))
        };
    }
    let bins = of_kind("bin");
    if let Some(bin) = &options.bin {
        return if bins.contains(bin) {
            Ok((bin.clone(), false))
        } else {
            Err(format!("{name} has no binary `{bin}` (it has: {})", bins.join(", ")))
        };
    }
    match (bins.as_slice(), package["default_run"].as_str()) {
        ([one], _) => Ok((one.clone(), false)),
        (_, Some(default)) => Ok((default.to_string(), false)),
        ([], _) => Err(format!(
            "{name} has no binary to package (src/main.rs); give --example <name> for an example"
        )),
        (many, None) => Err(format!(
            "{name} has several binaries: pick one with --bin ({})",
            many.join(", ")
        )),
    }
}

/// Every file of an asset entry (a folder or a file), hidden files left out.
fn asset_files(dir: &Path, rel: &Path, out: &mut Vec<FileCopy>) -> Result<(), String> {
    let path = dir.join(rel);
    let meta = std::fs::metadata(&path).map_err(|_| {
        format!(
            "the project's package.assets: `{}` does not exist next to Cargo.toml",
            rel.display()
        )
    })?;
    if meta.is_file() {
        out.push(FileCopy {
            from: path,
            to: crate::pack::composed(&rel.to_string_lossy()).into(),
        });
        return Ok(());
    }
    let mut entries: Vec<_> = std::fs::read_dir(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .filter_map(Result::ok)
        .map(|e| e.file_name())
        .filter(|n| !n.to_string_lossy().starts_with('.'))
        .collect();
    entries.sort();
    for name in entries {
        asset_files(dir, &rel.join(name), out)?;
    }
    Ok(())
}

/// The game described by its project file, with every file it names found.
fn game(
    project: &Project,
    target: &str,
    example: bool,
    notes: &mut Vec<String>,
) -> Result<(Game, Option<Vec<u8>>, PackMeta), String> {
    let p = &project.package;
    let dir = project.manifest.parent().unwrap_or(Path::new(".")).to_path_buf();
    let at = layout::project_file(example.then_some(target));
    let meta = match std::fs::read_to_string(dir.join(&at)) {
        Ok(text) => Metadata::from_project(&text, &at)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            notes.push(format!("no {at}: it says the game's title, id and icon"));
            Metadata::default()
        }
        Err(e) => return Err(format!("{at}: {e}")),
    };
    let package_name = p["name"].as_str().unwrap_or(target);
    let name = meta
        .name
        .clone()
        .unwrap_or_else(|| if example { target } else { package_name }.to_string());
    let slug = Some(layout::slug(&name))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| layout::slug(target));
    let id = match meta.id {
        Some(id) if id.contains('.') => id,
        short => {
            let short = short.map_or_else(|| slug.clone(), |id| layout::slug(&id));
            let id = format!("local.{short}");
            notes.push(format!(
                "the app id is `{id}`; before the game is out, set \"id\" in {at} to one you own, such as `com.example.{short}`"
            ));
            id
        }
    };
    let mut assets = Vec::new();
    let asset_list = match meta.assets {
        Some(list) => list,
        None if dir.join("assets").is_dir() => vec!["assets".to_string()],
        None => Vec::new(),
    };
    for a in &asset_list {
        asset_files(&dir, &layout::package_path(a)?, &mut assets)?;
    }
    let files = match meta.files {
        Some(list) => list
            .into_iter()
            .map(|(from, to)| {
                let path = dir.join(&from);
                if path.is_file() {
                    Ok(FileCopy {
                        from: path,
                        to: to.into(),
                    })
                } else {
                    Err(format!("{at} package.files: `{from}` is not a file next to Cargo.toml"))
                }
            })
            .collect::<Result<Vec<_>, String>>()?,
        // The license files beside Cargo.toml.
        None => {
            let mut found: Vec<FileCopy> = std::fs::read_dir(&dir)
                .map_err(|e| format!("{}: {e}", dir.display()))?
                .filter_map(Result::ok)
                .filter(|e| e.path().is_file())
                .filter_map(|e| {
                    let n = e.file_name().to_string_lossy().into_owned();
                    let upper = n.to_ascii_uppercase();
                    ["LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"]
                        .iter()
                        .any(|p| upper.starts_with(p))
                        .then(|| FileCopy {
                            from: e.path(),
                            to: n.into(),
                        })
                })
                .collect();
            found.sort_by(|a, b| a.to.cmp(&b.to));
            found
        }
    };
    let icon = match &meta.icon {
        Some(icon) => {
            let path = dir.join("assets").join(icon);
            let png = std::fs::read(&path).map_err(|e| format!("{at} icon: can't read `assets/{icon}`: {e}"))?;
            archive::check_icon(&png).map_err(|e| format!("{at} icon `{icon}`: {e}"))?;
            Some((path, png))
        }
        None => None,
    };
    let web_page = match &meta.web_page {
        Some(file) => {
            let at = format!("{at} package.web_page `{file}`");
            let page = std::fs::read_to_string(dir.join(file)).map_err(|e| format!("{at}: can't read it: {e}"))?;
            layout::check_web_page(&page).map_err(|e| format!("{at}: {e}"))?;
            Some(page)
        }
        None => None,
    };
    let game = Game {
        name,
        slug,
        id,
        version: p["version"].as_str().unwrap_or("0.0.0").to_string(),
        target: target.to_string(),
        icon: icon.as_ref().map(|i| i.0.clone()),
        assets,
        files,
        orientation: meta.orientation.unwrap_or_default(),
        windows_dxc: meta.windows_dxc.unwrap_or(true),
        web_page,
    };
    Ok((game, icon.map(|i| i.1), meta.pack.unwrap_or_default()))
}

/// The asset pack of the game's files under `assets/`, if it has any, and
/// lines for the report; cooked with `cook`.
fn pack_assets(
    game: &Game,
    dir: &Path,
    meta: &PackMeta,
    cook: Option<crate::cook::Settings>,
    limits: crate::pack::Limits,
) -> Result<Option<(Vec<u8>, String)>, String> {
    let files = files_under_assets(game);
    if files.is_empty() {
        return Ok(None);
    }
    let settings = crate::pack::Settings {
        exclude: &meta.exclude,
        textures: meta.textures,
        compress: true,
        cook,
        limits,
    };
    let (packed, converted, cooked) = crate::pack::pack_files(&files, &dir.join("assets"), &settings)?;
    let mut line = format!(
        "assets: {} files ({}) in {} ({}, {} deflated)",
        packed.files,
        crate::pack::size(packed.unpacked),
        crate::pack::DEFAULT_PACK,
        crate::pack::size(packed.bytes.len() as u64),
        packed.deflated
    );
    if !converted.is_empty() {
        line.push_str(&format!(", {} textures converted to KTX2", converted.len()));
    }
    match cooked {
        Some(summary) => line.push_str(&format!("\nassets {summary}")),
        None => line.push_str(", not cooked"),
    }
    Ok(Some((packed.bytes, line)))
}

/// The game's files under `assets/`: (name inside it, `/`-separated; file).
fn files_under_assets(game: &Game) -> Vec<(String, PathBuf)> {
    game.assets
        .iter()
        .filter_map(|a| {
            let inside = a.to.strip_prefix("assets").ok()?;
            let name = inside
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            Some((name, a.from.clone()))
        })
        .collect()
}

/// Cooks the game's files under `assets/` into `out` (emptied first) and
/// points the game's asset list at the cooked files, for a package of
/// loose files (`--no-pack`, `pack = false`): the same names, the same
/// cooking as in a pack. Returns the line for the report.
fn cook_loose(game: &mut Game, out: &Path, cook: &crate::cook::Settings) -> Result<Option<String>, String> {
    let files = files_under_assets(game);
    if files.is_empty() {
        return Ok(None);
    }
    let read: Vec<(String, Vec<u8>)> = files
        .into_iter()
        .map(|(name, path)| {
            std::fs::read(&path)
                .map(|bytes| (name, bytes))
                .map_err(|e| format!("can't read {}: {e}", path.display()))
        })
        .collect::<Result<_, _>>()?;
    let config = crate::cook::config_of(&read)?;
    let cooked = crate::cook::cook_files(read, &config, cook)?;
    crate::cook::write_folder(out, &cooked.files)?;
    game.assets.retain(|a| !a.to.starts_with("assets"));
    game.assets.extend(cooked.files.iter().map(|(name, _)| FileCopy {
        from: out.join(name),
        to: Path::new("assets").join(name),
    }));
    game.assets.sort_by(|a, b| a.to.cmp(&b.to));
    Ok(Some(format!("assets: loose files, {}", cooked.summary())))
}

/// The feature of a game with what only its developers need (the inspector).
const DEV: &str = "dev";

/// Leaves the game's default feature [`DEV`] out, unless `--features` names
/// it; whether it did.
fn leave_out_dev(options: &mut Options, package: &Value) -> bool {
    let default = package["features"]["default"].as_array();
    let default = default.into_iter().flatten().filter_map(Value::as_str);
    let (dev, others): (Vec<&str>, Vec<&str>) = default.partition(|&f| f == DEV);
    let asked = options.features.clone().unwrap_or_default();
    let mut features: Vec<&str> = asked.split([',', ' ']).filter(|f| !f.is_empty()).collect();
    if dev.is_empty() || options.no_default_features || features.contains(&DEV) {
        return false;
    }
    features.extend(others);
    options.features = (!features.is_empty()).then(|| features.join(","));
    options.no_default_features = true;
    true
}

/// `--features` and `--no-default-features`, for build and tree alike.
fn feature_args(options: &Options) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(f) = &options.features {
        out.extend(["--features".to_string(), f.clone()]);
    }
    if options.no_default_features {
        out.push("--no-default-features".into());
    }
    out
}

/// Puts the icon, name and version into a Windows program; returns what to
/// tell about it. A program they can't go into ships as it was built.
fn windows_program(
    plan: &mut layout::Plan,
    game: &layout::Game,
    icon: Option<&[u8]>,
    engine: Option<&[String]>,
) -> Vec<String> {
    let mut notes = Vec::new();
    let Some(entry) = plan.entries.iter_mut().find(|e| e.path == plan.program) else {
        return notes;
    };
    let layout::Source::Copy(built) = &entry.source else {
        return notes;
    };
    let file = entry.path.file_name().unwrap_or_default().to_string_lossy();
    let about = pe::About {
        name: &game.name,
        version: &game.version,
        file: &file,
        icon,
    };
    let exe = std::fs::read(built).map_err(|e| format!("{}: {e}", built.display()));
    let windowed = engine.is_some_and(|features| features.iter().any(|f| f == "window"));
    if windowed && exe.as_deref().is_ok_and(|exe| pe::opens_a_console(exe) == Ok(true)) {
        notes.push(
            "Windows opens a console window beside the game: put \
             `#![cfg_attr(not(debug_assertions), windows_subsystem = \"windows\")]` at the top of its main.rs"
                .into(),
        );
    }
    if let Ok(needs) = exe.as_deref().map_err(String::clone).and_then(pe::needs_runtime)
        && !needs.is_empty()
    {
        notes.push(format!(
            "{file} starts only where Microsoft's Visual C++ runtime is installed ({}), which Windows doesn't come with; \
             `ponko package` puts it in the program when it builds it",
            needs.join(", ")
        ));
    }
    match exe.and_then(|exe| pe::with_resources(&exe, &about)) {
        Ok(exe) => entry.source = layout::Source::Bytes(exe),
        Err(e) => notes.push(format!("{file} has no icon, name and version in it: {e}")),
    }
    notes
}

/// What `build` made.
struct BuildOutput {
    /// The executable (or the .wasm for the web).
    program: PathBuf,
    /// The features the engine (the `ponko` library) was built with, when
    /// cargo said (not with `--no-build`).
    engine: Option<Vec<String>>,
    /// Dynamic libraries that build scripts placed in their output folder
    /// and linked (Valve's `libsteam_api` for the `steam` feature): the
    /// program needs them beside it.
    libraries: Vec<PathBuf>,
    /// The files that hold the program's symbols.
    symbols: Vec<PathBuf>,
}

/// The rustc arguments that give this machine's folders short names in the
/// program: Cargo's home (every dependency's source is in there), the Rust
/// toolchain, the project, the local crates it uses and the home folder.
fn remap_flags(options: &Options, project: &Project, triple: &str) -> Result<Vec<String>, String> {
    let mut folders = flags::Folders::default();
    let home = flags::home(&env);
    if let Some(home) = &home {
        folders.add(home, "~");
    }
    let cargo_home = env("CARGO_HOME").map(|c| project.cwd.join(c));
    if let Some(dir) = cargo_home.or_else(|| Some(home?.join(".cargo"))) {
        folders.add(&dir, "/cargo");
    }
    folders.add(&sysroot(options, project)?, "/rust");
    folders.add(&project.target_dir, "/target");
    let name = project.package["name"].as_str().unwrap_or("game");
    folders.add(&project.workspace_root, &format!("/{name}"));
    folders.add_local_crates(&full_metadata(options, project, triple)?);
    Ok(folders.remap_args())
}

/// `cargo metadata` with every dependency, for the platform.
fn full_metadata(options: &Options, project: &Project, triple: &str) -> Result<Value, String> {
    let mut cmd = Command::new(cargo());
    cmd.args(["metadata", "--format-version", "1", "--filter-platform", triple])
        .args(feature_args(options))
        .arg("--manifest-path")
        .arg(&project.manifest);
    if options.locked {
        cmd.arg("--locked");
    }
    json(&output(cmd, "cargo metadata")?, "cargo metadata")
}

/// A note when the program still names files in this account's home folder:
/// one built elsewhere (`--no-build`), or with paths of its own in it.
fn private_path_note(program: &Path) -> Option<String> {
    let home = flags::home(&env)?;
    let found = flags::mentions(&std::fs::read(program).ok()?, &home);
    (found > 0).then(|| {
        format!(
            "the program names files in your home folder {found} times, which players can read: paths compiled in \
             by a build script, C code or `env!(\"CARGO_MANIFEST_DIR\")`, or a program built without `ponko package`"
        )
    })
}

/// Builds the program.
fn build(
    options: &Options,
    project: &Project,
    (target, example): (&str, bool),
    triple: &str,
    explicit: bool,
    android: Option<&android::Tools>,
    keep: Option<&symbols::Keep>,
) -> Result<BuildOutput, String> {
    let profile = options.profile.as_deref().unwrap_or("release");
    let package = project.package["name"].as_str().unwrap_or_default();
    let kind = if example { "example" } else { "bin" };
    if options.no_build {
        let mut dir = project.target_dir.clone();
        if explicit {
            dir.push(triple);
        }
        dir.push(match profile {
            "dev" | "test" => "debug",
            "bench" => "release",
            other => other,
        });
        if example {
            dir.push("examples");
        }
        let exe = dir.join(Platform::from_triple(triple)?.exe_name(target));
        return if exe.is_file() {
            Ok(BuildOutput {
                program: exe,
                engine: None,
                libraries: Vec::new(),
                symbols: Vec::new(),
            })
        } else {
            Err(format!(
                "--no-build: {} does not exist; build the {kind} first",
                exe.display()
            ))
        };
    }
    let mut added = remap_flags(options, project, triple)?;
    added.extend(platform_flags(triple));
    if options.threads {
        added.extend(web_thread_flags());
    }
    let added = flags::add(&added, triple, &env, &|key| {
        flags::cargo_config(build_cargo(options), &project.cwd, key)
    });
    let threads = if options.threads { ", with threads" } else { "" };
    println!("ponko: building {kind} `{target}` ({profile}, {triple}{threads})");
    let mut cmd = build_cargo(options);
    cmd.current_dir(&project.cwd);
    if options.threads {
        cmd.arg("-Zbuild-std=panic_abort,std");
    }
    // Android loads the game as a library: `cargo rustc` links the
    // program as one, with the NDK's compilers.
    cmd.arg(if android.is_some() { "rustc" } else { "build" });
    cmd.args(["--message-format", "json-render-diagnostics", "--profile", profile])
        .arg("--manifest-path")
        .arg(&project.manifest)
        .args(["-p", package, &format!("--{kind}"), target])
        .args(feature_args(options));
    added.apply(&mut cmd);
    for value in &options.config {
        cmd.args(["--config", value]);
    }
    if options.locked {
        cmd.arg("--locked");
    }
    if let Some(t) = options.target.as_deref().or(options.web.then_some(WASM)) {
        cmd.args(["--target", t]);
    }
    // Built for the oldest iOS the Info.plist names, unless the game says.
    if Platform::from_triple(triple)?.os.is_ios() && std::env::var_os("IPHONEOS_DEPLOYMENT_TARGET").is_none() {
        cmd.env("IPHONEOS_DEPLOYMENT_TARGET", layout::IOS_MINIMUM);
    }
    let mut strip = symbols::Strip::Nothing;
    if let Some(keep) = keep {
        let (config, what) = keep.build(profile, &unit_graph(&cmd, options)?);
        strip = what;
        for value in config {
            cmd.args(["--config", &value]);
        }
    }
    if let Some(tools) = android {
        for (key, value) in android::build_env(tools, triple)? {
            if std::env::var_os(&key).is_none() {
                cmd.env(key, value);
            }
        }
        let exports = project.target_dir.join("ponko-package").join("android-exports.map");
        std::fs::create_dir_all(exports.parent().unwrap_or(Path::new(".")))
            .and_then(|()| std::fs::write(&exports, android::EXPORTS))
            .map_err(|e| format!("{}: {e}", exports.display()))?;
        cmd.arg("--").args(android::link_args(&exports));
    }
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("can't run cargo build: {e}"))?;
    let mut found = None;
    let mut files = Vec::new();
    let mut engine = None;
    let mut libraries = Vec::new();
    let platform = Platform::from_triple(triple)?;
    let reader = BufReader::new(child.stdout.take().ok_or("cargo build has no output")?);
    for line in reader.lines() {
        let line = line.map_err(|e| e.to_string())?;
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if let Some(features) = engine_features(&msg) {
            engine = Some(features);
        }
        for lib in built_libraries(&msg, &platform) {
            if !libraries.contains(&lib) {
                libraries.push(lib);
            }
        }
        let ours = msg["reason"] == "compiler-artifact"
            && msg["target"]["name"] == target
            && msg["target"]["kind"]
                .as_array()
                .is_some_and(|k| k.iter().any(|k| k == kind));
        if !ours {
            continue;
        }
        let made = msg["filenames"].as_array().into_iter().flatten();
        files = made.filter_map(Value::as_str).map(PathBuf::from).collect();
        if let Some(exe) = msg["executable"].as_str() {
            found = Some(PathBuf::from(exe));
        } else if let Some(wasm) = msg["filenames"]
            .as_array()
            .and_then(|f| f.iter().filter_map(Value::as_str).find(|f| f.ends_with(".wasm")))
        {
            found = Some(PathBuf::from(wasm));
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("cargo build failed ({status})"));
    }
    let found = found.ok_or_else(|| format!("cargo build made no program for `{target}`"))?;
    let (program, symbols) = match keep {
        Some(keep) => {
            let dir = project.target_dir.join("ponko-package").join("stripped").join(triple);
            keep.split(found, &files, strip, &sysroot(options, project)?, &dir)?
        }
        None => (found, Vec::new()),
    };
    Ok(BuildOutput {
        program,
        engine,
        libraries,
        symbols,
    })
}

/// What `build` would compile, with each crate's profile as cargo resolved
/// it. The option is still marked unstable, as `cargo config` is.
fn unit_graph(build: &Command, options: &Options) -> Result<Value, String> {
    let mut cmd = build_cargo(options);
    if let Some(dir) = build.get_current_dir() {
        cmd.current_dir(dir);
    }
    for (key, value) in build.get_envs() {
        match value {
            Some(value) => cmd.env(key, value),
            None => cmd.env_remove(key),
        };
    }
    cmd.args(build.get_args())
        .args(["--unit-graph", "-Zunstable-options"])
        .env("RUSTC_BOOTSTRAP", "1");
    json(&output(cmd, "cargo build --unit-graph")?, "cargo build --unit-graph")
}

/// The folder of the toolchain that builds the program.
fn sysroot(options: &Options, project: &Project) -> Result<PathBuf, String> {
    let mut rustc = build_rustc(options);
    rustc.current_dir(&project.cwd).args(["--print", "sysroot"]);
    Ok(output(rustc, "rustc --print sysroot")?.trim().into())
}

/// The dynamic libraries a build script put in its output folder and linked,
/// from cargo's message about running it: those ship beside the program.
/// Libraries linked from anywhere else (the system's) don't.
fn built_libraries(msg: &Value, platform: &Platform) -> Vec<PathBuf> {
    if msg["reason"] != "build-script-executed" {
        return Vec::new();
    }
    let Some(out) = msg["out_dir"].as_str().map(Path::new) else {
        return Vec::new();
    };
    msg["linked_libs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter_map(|lib| match lib.split_once('=') {
            Some(("dylib", name)) => Some(name),
            Some(_) => None, // static, framework
            None => Some(lib),
        })
        .filter_map(|name| platform.library_name(name.split(':').next().unwrap_or(name)))
        .map(|file| out.join(file))
        .filter(|path| path.is_file())
        .collect()
}

/// The features of the engine library, from a cargo build message about it.
fn engine_features(msg: &Value) -> Option<Vec<String>> {
    let engine = msg["reason"] == "compiler-artifact"
        && msg["target"]["name"] == "ponko"
        && msg["target"]["kind"]
            .as_array()
            .is_some_and(|k| k.iter().any(|k| k == "lib"));
    engine.then(|| {
        msg["features"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|f| f.as_str().map(str::to_string))
            .collect()
    })
}

/// How `ponko package` cooks a game's assets for `platform`, given the
/// engine features it was built with (`None`: not known, so textures stay
/// as they are).
fn cook_settings(platform: &Platform, engine: Option<&[String]>, target_dir: &Path) -> crate::cook::Settings {
    crate::cook::Settings {
        platform: match platform.os {
            Os::Web => crate::cook::Platform::Web,
            Os::Ios | Os::IosSimulator | Os::Android => crate::cook::Platform::Mobile,
            Os::Windows | Os::Mac | Os::Linux => crate::cook::Platform::Desktop,
        },
        reads: crate::cook::Reads::from_features(engine.unwrap_or_default()),
        cache: Some(target_dir.join("cook-cache")),
    }
}

/// The third-party notices for what the program links on `triple`.
fn third_party_notices(
    options: &Options,
    project: &Project,
    triple: &str,
    title: &str,
    edges: &str,
    leave_out_root: bool,
) -> Result<(String, usize, Vec<String>), String> {
    let package = project.package["name"].as_str().unwrap_or_default();
    let mut cmd = Command::new(cargo());
    cmd.args([
        "tree", "-p", package, "-e", edges, "--target", triple, "--prefix", "none", "-f", "{p}",
    ])
    .arg("--manifest-path")
    .arg(&project.manifest)
    .args(feature_args(options));
    if options.locked {
        cmd.arg("--locked");
    }
    let mut linked = notices::tree_crates(&output(cmd, "cargo tree")?);
    if leave_out_root {
        // The game itself is not a third party.
        let version = project.package["version"].as_str().unwrap_or_default();
        linked.retain(|(n, v)| !(n == package && v == version));
    }
    let crates = notices::crates(&full_metadata(options, project, triple)?)?;
    let rust = standard_library(options, project, triple)?;
    notices::render(title, triple, &linked, &crates, &rust, &project.workspace_root)
}

/// The standard library the program links on `triple`.
fn standard_library(options: &Options, project: &Project, triple: &str) -> Result<notices::Rust, String> {
    let rustc = |args: &[&str]| {
        let mut cmd = build_rustc(options);
        cmd.current_dir(&project.cwd).args(args);
        output(cmd, "rustc")
    };
    let version = rustc(&["--version"])?;
    let version = version.split_whitespace().nth(1).unwrap_or_default();
    let folder = rustc(&["--print", "target-libdir", "--target", triple])?;
    // Missing when the library is compiled with the game.
    let files = std::fs::read_dir(folder.trim()).into_iter().flatten().flatten();
    Ok(notices::Rust::new(
        version,
        files.map(|f| f.file_name().to_string_lossy().into_owned()),
    ))
}

/// `ponko notices`: the third-party notices of a library.
pub fn notices_command(options: &Options, cwd: &Path) -> Result<String, String> {
    let out = options
        .out
        .as_ref()
        .ok_or_else(|| format!("give --out <file>\n\n{NOTICES_USAGE}"))?;
    let project = project(options, cwd)?;
    let triple = match &options.target {
        Some(t) => t.clone(),
        None => host_triple()?,
    };
    let package = project.package["name"].as_str().unwrap_or_default().to_string();
    let title = options.title.clone().unwrap_or(package);
    let (text, count, without) = third_party_notices(options, &project, &triple, &title, "normal", false)?;
    let out = cwd.join(out);
    std::fs::write(&out, text).map_err(|e| format!("can't write {}: {e}", out.display()))?;
    let mut msg = format!("wrote {} ({count} libraries)", out.display());
    if !without.is_empty() {
        msg.push_str(&format!(
            "\nnote: add the license texts of these, which are not in it: {}",
            without.join(", ")
        ));
    }
    Ok(msg)
}

fn write_plan(out: &Path, plan: &layout::Plan) -> Result<(), String> {
    for e in &plan.entries {
        let path = out.join(&e.path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
        }
        let done = match &e.source {
            Source::Copy(from) => std::fs::copy(from, &path)
                .map(drop)
                .map_err(|err| format!("can't copy {} to {}: {err}", from.display(), path.display())),
            Source::Text(text) => std::fs::write(&path, text).map_err(|err| format!("{}: {err}", path.display())),
            Source::Bytes(bytes) => std::fs::write(&path, bytes).map_err(|err| format!("{}: {err}", path.display())),
        };
        done?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if e.executable { 0o755 } else { 0o644 };
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode))
                .map_err(|err| format!("{}: {err}", path.display()))?;
        }
    }
    Ok(())
}

/// Runs the signing hook: `<program> <stage> <path>`, with the package's
/// details in `PONKO_PACKAGE_*` variables.
fn sign_hook(
    program: &Path,
    stage: &str,
    path: &Path,
    game: &Game,
    platform: &Platform,
    plan_dir: &Path,
) -> Result<(), String> {
    println!("ponko package: {} {stage} {}", program.display(), path.display());
    let status = Command::new(program)
        .arg(stage)
        .arg(path)
        .env("PONKO_PACKAGE_STAGE", stage)
        .env("PONKO_PACKAGE_PATH", path)
        .env("PONKO_PACKAGE_DIR", plan_dir)
        .env("PONKO_PACKAGE_PLATFORM", platform.label())
        .env("PONKO_PACKAGE_TARGET", &platform.triple)
        .env("PONKO_PACKAGE_NAME", &game.name)
        .env("PONKO_PACKAGE_ID", &game.id)
        .env("PONKO_PACKAGE_VERSION", &game.version)
        .status()
        .map_err(|e| format!("can't run the signing program {}: {e}", program.display()))?;
    if !status.success() {
        return Err(format!("the signing program failed at `{stage}` ({status})"));
    }
    Ok(())
}

/// Seals a macOS app ad hoc: Gatekeeper still asks the player to allow it,
/// but the bundle is consistent (an unsealed bundle reads as "damaged").
fn seal_ad_hoc(app: &Path) -> Result<(), String> {
    for args in [
        &["--force", "--deep", "--sign", "-"][..],
        &["--verify", "--deep", "--strict"],
    ] {
        let status = Command::new("codesign")
            .args(args)
            .arg(app)
            .status()
            .map_err(|e| format!("can't run codesign: {e}"))?;
        if !status.success() {
            return Err(format!("codesign {} failed ({status})", args.join(" ")));
        }
    }
    Ok(())
}

fn have(program: &str) -> bool {
    Command::new(program)
        .arg("-h")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
}

/// A disk image of the package folder, with a link to /Applications to drag the app to.
fn dmg(out: &Path, plan: &layout::Plan, game: &Game, file: &Path) -> Result<(), String> {
    let stage = out.join(format!(".{}-dmg", plan.folder.display()));
    let _ = std::fs::remove_dir_all(&stage);
    copy_tree(&out.join(&plan.folder), &stage)?;
    #[cfg(unix)]
    std::os::unix::fs::symlink("/Applications", stage.join("Applications")).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(file);
    let status = Command::new("hdiutil")
        .args([
            "create",
            "-quiet",
            "-volname",
            &game.name,
            "-fs",
            "HFS+",
            "-format",
            "UDZO",
            "-ov",
            "-srcfolder",
        ])
        .arg(&stage)
        .arg(file)
        .status()
        .map_err(|e| format!("can't run hdiutil: {e}"));
    let _ = std::fs::remove_dir_all(&stage);
    let status = status?;
    if !status.success() {
        return Err(format!("hdiutil create failed ({status})"));
    }
    Ok(())
}

/// An iOS app archive: the app bundle as `Payload/Name.app`, zipped.
fn ipa(out: &Path, plan: &layout::Plan, file: &Path) -> Result<(), String> {
    let app = plan.app.as_ref().ok_or("an ipa holds an app bundle")?;
    let name = app.file_name().ok_or("the app bundle has no name")?;
    let stage = out.join(format!(".{}-ipa", plan.folder.display()));
    let _ = std::fs::remove_dir_all(&stage);
    let result = copy_tree(&out.join(app), &stage.join("Payload").join(name))
        .and_then(|()| archive::zip(&stage, Path::new("Payload"), &BTreeSet::new(), file));
    let _ = std::fs::remove_dir_all(&stage);
    result
}

/// Copies a folder (files keep their permissions).
pub(crate) fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst).map_err(|e| format!("can't copy {}: {e}", src.display()))?;
        }
    }
    Ok(())
}

/// `ponko package`.
pub fn package_command(options: &Options, cwd: &Path) -> Result<String, String> {
    let project = project(options, cwd)?;
    let mut shipped = options.clone();
    let mut notes = Vec::new();
    if leave_out_dev(&mut shipped, &project.package) && !options.no_build {
        notes.push(format!(
            "built without the game's feature `{DEV}`, which players don't need (`--features {DEV}` keeps it)"
        ));
    }
    let options = &shipped;
    let (target, example) = program(options, &project.package)?;
    let host = Platform::from_triple(&host_triple()?)?;
    let env_target = std::env::var("CARGO_BUILD_TARGET").ok().filter(|t| !t.is_empty());
    let (triple, explicit) = match (&options.target, options.web, env_target) {
        (Some(t), _, _) => (t.clone(), true),
        (None, true, _) => (WASM.to_string(), true),
        (None, false, Some(t)) => (t, true),
        (None, false, None) => (host.triple.clone(), false),
    };
    let platform = Platform::from_triple(&triple)?;
    let can_dmg = host.os == Os::Mac && have("hdiutil");
    let formats = options
        .formats
        .clone()
        .unwrap_or_else(|| Format::defaults(platform.os, can_dmg));
    let (app, archives) = layout::check_formats(&platform, &formats)?;
    if archives.contains(&Format::Dmg) && !can_dmg {
        return Err("a dmg needs hdiutil, so a Mac: use --format zip".into());
    }
    let (mut game, icon, pack_meta) = game(&project, &target, example, &mut notes)?;
    // Found before the build, so a missing SDK is said at once.
    let android_tools = match platform.os {
        Os::Android => Some(android::find(&|k| std::env::var(k).ok())?),
        _ => None,
    };
    let bundletool = if archives.contains(&Format::Aab) {
        android::bundletool(&|k| std::env::var(k).ok())?
    } else {
        Vec::new()
    };
    if platform.os == Os::Android && (options.no_pack || !pack_meta.enabled) && !game.assets.is_empty() {
        return Err(
            "an Android game reads its assets from assets.pack inside the apk: leave out --no-pack and `pack = false`"
                .into(),
        );
    }
    let out = cwd.join(
        options
            .out
            .clone()
            .unwrap_or_else(|| project.target_dir.join("package")),
    );

    // An app made on a Mac is sealed there, unless the hook signs it.
    let sealed =
        app && options.sign.is_none() && host.os == Os::Mac && matches!(platform.os, Os::Mac | Os::IosSimulator);
    tools::check(options, &project, &platform, &host, explicit, sealed)?;
    let dxc = dxc::for_package(&platform, game.windows_dxc, &project.target_dir)?;

    // A browser's backtrace has no frames to name.
    let keep = if options.no_build || options.no_symbols || platform.os == Os::Web {
        None
    } else {
        symbols::Keep::new(&platform, &host, &sysroot(options, &project)?)
            .map_err(|why| notes.push(why))
            .ok()
    };

    let BuildOutput {
        program: built,
        engine,
        libraries,
        symbols,
    } = build(
        options,
        &project,
        (&target, example),
        &triple,
        explicit,
        android_tools.as_ref(),
        keep.as_ref(),
    )?;
    // Packed or cooked after the build: the cook asks what the engine was
    // built to read.
    let cook =
        (pack_meta.cook && !options.no_cook).then(|| cook_settings(&platform, engine.as_deref(), &project.target_dir));
    if cook.is_some() && engine.is_none() {
        notes.push("textures are kept as they are: with --no-build the engine's features aren't known".into());
    }
    let mut loose_line = None;
    let pack = if pack_meta.enabled && !options.no_pack {
        let dir = project.manifest.parent().unwrap_or(Path::new("."));
        pack_assets(&game, dir, &pack_meta, cook, options.limits)?
    } else {
        if let Some(cook) = &cook {
            let folder = format!("{}-{}", game.slug, platform.label());
            let cooked = project.target_dir.join("package-cooked").join(folder);
            loose_line = cook_loose(&mut game, &cooked, cook)?;
        }
        None
    };
    // An example also links its package's dev-dependencies; a binary is the game itself.
    let edges = if example { "normal,dev" } else { "normal" };
    let (notices, count, without) = third_party_notices(options, &project, &triple, &game.name, edges, !example)?;
    if !without.is_empty() {
        notes.push(format!(
            "add the license texts of these libraries, which are not in the notices: {}",
            without.join(", ")
        ));
    }

    let folder = layout::folder_name(&game, &platform);
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let _ = std::fs::remove_dir_all(out.join(&folder));
    let web_dir = out.join(format!(".{folder}-wasm-bindgen"));
    let plan = if platform.os == Os::Web {
        let program = bindgen::find(&project.workspace_root)?;
        bindgen::run(&program, &built, &web_dir, false)?;
        layout::plan(
            &game,
            &platform,
            false,
            Built::Web {
                dir: &web_dir,
                threads: options.threads,
                isolation_worker: options.isolation_worker,
            },
            &notices,
            icon.as_deref(),
            pack.as_ref().map(|p| p.0.as_slice()),
        )
    } else {
        let built = match platform.os {
            Os::Android => Built::Android {
                library: &built,
                debuggable: options.sign.is_none(),
            },
            _ => Built::Program(&built),
        };
        layout::plan(
            &game,
            &platform,
            app,
            built,
            &notices,
            icon.as_deref(),
            pack.as_ref().map(|p| p.0.as_slice()),
        )
        .and_then(|plan| layout::with_libraries(plan, &libraries))
    };
    let plan = plan
        .map(|mut plan| {
            if platform.os == Os::Windows {
                notes.extend(windows_program(&mut plan, &game, icon.as_deref(), engine.as_deref()));
            }
            plan
        })
        .and_then(|plan| match dxc {
            Some(dxc) => dxc.add_to_plan(plan),
            None => Ok(plan),
        })
        .and_then(|plan| write_plan(&out, &plan).map(|()| plan));
    let _ = std::fs::remove_dir_all(&web_dir);
    let plan = plan?;
    if let Some(tools) = &android_tools
        && !android::strip(tools, &out.join(&plan.program))?
    {
        notes.push("the library is not stripped: no Android NDK for llvm-strip".into());
    }
    let shipped = match platform.os {
        Os::Web => out.join(&plan.folder).join("game_bg.wasm"),
        _ => out.join(&plan.program),
    };
    notes.extend(private_path_note(&shipped));
    let dir = out.join(&plan.folder);
    let mut report = vec![format!(
        "packaged {} for {} ({count} libraries in the notices)",
        dir.display(),
        platform.triple
    )];
    if !libraries.is_empty() {
        let names: Vec<String> = libraries
            .iter()
            .filter_map(|l| l.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect();
        report.push(format!("beside the program: {}", names.join(", ")));
        if platform.os == Os::Linux {
            notes.push(
                "Linux finds a library beside the program only when the program was linked with `-Wl,-rpath,$ORIGIN` (see the guide's \"Shipping on Steam\")".into(),
            );
        }
    }
    match &pack {
        Some((_, line)) => report.push(line.clone()),
        None if loose_line.is_some() => report.extend(loose_line.clone()),
        None if !game.assets.is_empty() => report.push("assets: loose files, not cooked".into()),
        None => {}
    }

    let symbols_dir = out.join(format!("{folder}-symbols"));
    symbols::store(&symbols, &symbols_dir)?;
    if !symbols.is_empty() {
        report.push(format!(
            "symbols: {} (keep them to read this version's crash reports; players don't need them)",
            symbols_dir.display()
        ));
    }

    // Signing: the hook, else an ad-hoc seal for a macOS app made on a Mac.
    let signed_path = out.join(plan.app.as_ref().unwrap_or(&plan.program));
    match (&options.sign, &plan.app) {
        // An apk is signed whole, at `archive`.
        (Some(program), _) if platform.os != Os::Web && platform.os != Os::Android => {
            sign_hook(program, "sign", &signed_path, &game, &platform, &dir)?;
        }
        (None, _) if platform.os == Os::Android && !archives.is_empty() => notes.push(
            "the package is signed with the debug key and debuggable, for testing: app stores take one signed with \
             your release (upload) key (pass --sign; see the guide's Android chapter)"
                .into(),
        ),
        // A device installs only an app signed with the developer's
        // certificate and provisioning profile: that is the hook's job.
        (None, Some(_)) if platform.os == Os::Ios => notes.push(
            "the app is not signed: a device installs it only once signed with your certificate and provisioning \
             profile (pass --sign; see the guide's iOS chapter)"
                .into(),
        ),
        // The simulator runs an app sealed ad hoc.
        (None, Some(app)) if host.os == Os::Mac && platform.os == Os::IosSimulator => {
            seal_ad_hoc(&out.join(app))?;
        }
        (None, Some(app)) if host.os == Os::Mac => {
            seal_ad_hoc(&out.join(app))?;
            notes.push(
                "the app is sealed ad hoc, not signed: players are asked to allow it (see the guide's signing hook)"
                    .into(),
            );
        }
        (None, Some(_)) => notes.push("the app is not sealed: codesign runs only on a Mac".into()),
        _ => {}
    }

    // The smoke run, where the package can run here.
    let runs_here = platform.os == host.os && platform.arch == host.arch && platform.os != Os::Web;
    if options.no_smoke {
        report.push("smoke run: skipped (--no-smoke)".into());
    } else if platform.os.is_ios() {
        report.push(format!(
            "smoke run: skipped, an iOS app runs on {}; see the guide's iOS chapter",
            if platform.os == Os::Ios {
                "a device"
            } else {
                "the simulator: `xcrun simctl install booted <app>`, then \
                 `SIMCTL_CHILD_PONKO_SMOKE=120 xcrun simctl launch --console booted <id>`"
            }
        ));
    } else if platform.os == Os::Android {
        report.push(format!(
            "smoke run: skipped, an Android app runs on a phone or the emulator: `adb install -r <apk>`, then \
             `adb shell am start -n {}/android.app.NativeActivity -e PONKO_SMOKE 120` (a debug-signed apk) \
             and `adb logcat -s ponko`; see the guide's Android chapter",
            layout::android_package(&game.id)?
        ));
    } else if !runs_here {
        report.push(format!(
            "smoke run: skipped, a {} package does not run on {}",
            platform.label(),
            host.triple
        ));
    } else {
        let ticks = options.smoke_ticks.unwrap_or(120);
        let timeout = Duration::from_secs(options.smoke_timeout.unwrap_or(120));
        println!("ponko package: smoke run, {ticks} ticks headless, from a copy elsewhere");
        report.push(format!("smoke run: {}", smoke::run(&out, &plan, ticks, timeout)?));
    }

    // The archives.
    let executables: BTreeSet<PathBuf> = plan
        .entries
        .iter()
        .filter(|e| e.executable)
        .map(|e| e.path.clone())
        .collect();
    for format in archives {
        let file = out.join(format!("{folder}.{}", format.extension()));
        match format {
            Format::Zip => archive::zip(&out, &plan.folder, &executables, &file)?,
            Format::TarGz => archive::tar_gz(&out, &plan.folder, &executables, &file)?,
            Format::Dmg => dmg(&out, &plan, &game, &file)?,
            Format::Ipa => ipa(&out, &plan, &file)?,
            Format::Apk => {
                let tools = android_tools.as_ref().ok_or("an apk is for Android")?;
                let app = plan.app.as_ref().ok_or("an apk is made of the package's apk folder")?;
                android::apk(tools, &out.join(app), &file, options.sign.is_none())?;
            }
            Format::Aab => {
                let tools = android_tools.as_ref().ok_or("an app bundle is for Android")?;
                let app = plan
                    .app
                    .as_ref()
                    .ok_or("an app bundle is made of the package's apk folder")?;
                android::aab(tools, &bundletool, &out.join(app), &file, options.sign.is_none())?;
            }
            Format::Folder => continue,
        }
        if let Some(program) = &options.sign {
            sign_hook(program, "archive", &file, &game, &platform, &dir)?;
        }
        let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
        report.push(format!("archive: {} ({:.1} MB)", file.display(), size as f64 / 1e6));
    }
    if platform.os == Os::Web && options.threads {
        let headers: Vec<String> = layout::ISOLATION_HEADERS
            .iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect();
        report.push(format!(
            "threads: the workers start only where the page comes with the headers `{}`; \
             _headers, vercel.json and .htaccess in the folder send them on Netlify, Cloudflare Pages, \
             Vercel and Apache; elsewhere set them yourself (see the guide's \"Threads on the web\"). \
             Without them the game runs on one thread{}",
            headers.join("` and `"),
            if options.isolation_worker {
                "; where the host sends none, ponko-isolate.js (a service worker) adds them \
                 after one reload on the first visit"
            } else {
                ""
            }
        ));
    } else if platform.os == Os::Web {
        report.push(format!(
            "put {} on any static web host; `ponko run --web` plays the game here",
            dir.display()
        ));
    }
    report.extend(notes.into_iter().map(|n| format!("note: {n}")));
    Ok(report.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, String> {
        Options::parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>(), USAGE)
    }

    #[test]
    fn each_command_refuses_the_options_only_the_other_uses() {
        let args = |a: &[&str]| a.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let err = Options::parse(&args(&["--out", "n.txt", "--web"]), NOTICES_USAGE).unwrap_err();
        assert!(err.starts_with("`ponko notices` doesn't take --web"), "{err}");
        let err = Options::parse(&args(&["--no-smoke=1"]), NOTICES_USAGE).unwrap_err();
        assert!(err.contains("--no-smoke"), "{err}");
        let o = Options::parse(
            &args(&["--out", "n.txt", "--title", "Lib", "-F", "a", "--locked", "--target=x"]),
            NOTICES_USAGE,
        )
        .unwrap();
        assert_eq!((o.title.as_deref(), o.target.as_deref()), (Some("Lib"), Some("x")));
        assert!(
            parse(&["--title", "Game"])
                .unwrap_err()
                .starts_with("--title is for `ponko notices`")
        );
    }

    #[test]
    fn what_only_developers_need_is_left_out_unless_it_is_named() {
        let left_out = |default: &[&str], given: Option<&str>, no_default: bool| {
            let mut options = Options {
                features: given.map(str::to_string),
                no_default_features: no_default,
                ..Options::default()
            };
            let package = serde_json::json!({ "features": { "default": default, "dev": ["ponko/inspector"] } });
            leave_out_dev(&mut options, &package).then(|| feature_args(&options).join(" "))
        };
        assert_eq!(
            left_out(&["dev"], None, false).as_deref(),
            Some("--no-default-features")
        );
        let with_others = left_out(&["dev", "music", "demo"], Some("steam"), false);
        assert_eq!(
            with_others.as_deref(),
            Some("--features steam,music,demo --no-default-features")
        );
        // As cargo builds it.
        assert_eq!(left_out(&["dev"], Some("steam, dev"), false), None);
        assert_eq!(left_out(&["dev"], None, true), None);
        assert_eq!(left_out(&["music"], None, false), None);
        let mut options = Options::default();
        assert!(!leave_out_dev(&mut options, &serde_json::json!({ "features": {} })));
    }

    #[test]
    fn libraries_a_build_script_made_and_linked_ship_with_the_program() {
        let out = std::env::temp_dir().join(format!("ponko-built-libs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&out);
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("libsteam_api.dylib"), b"lib").unwrap();
        std::fs::write(out.join("libbundled.a"), b"lib").unwrap();
        let mac = Platform::from_triple("aarch64-apple-darwin").unwrap();
        let msg = serde_json::json!({
            "reason": "build-script-executed",
            "linked_libs": ["dylib=steam_api", "static=bundled", "dylib=z", "framework=Metal"],
            "linked_paths": [out.to_str().unwrap(), "/usr/lib"],
            "out_dir": out.to_str().unwrap(),
        });
        assert_eq!(
            built_libraries(&msg, &mac),
            [out.join("libsteam_api.dylib")],
            "only dynamic libraries found in the script's own output folder"
        );
        let other = serde_json::json!({"reason": "compiler-artifact", "out_dir": out.to_str().unwrap()});
        assert!(built_libraries(&other, &mac).is_empty());
        let _ = std::fs::remove_dir_all(out);
    }

    #[test]
    fn loose_assets_are_cooked_under_their_names() {
        let dir = std::env::temp_dir().join(format!("ponko-loose-cook-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("game/assets/sounds")).unwrap();
        let tone = crate::cook::flac::tests::tone(2_000, 1, 16);
        let wav = crate::cook::flac::tests::wav(22_050, 1, 16, &tone);
        std::fs::write(dir.join("game/assets/sounds/jump.wav"), &wav).unwrap();
        std::fs::write(dir.join("game/assets/rules.json"), b"{}").unwrap();
        std::fs::write(
            dir.join("game/assets/cook.json"),
            br#"{"assets": {"rules.json": "skip"}}"#,
        )
        .unwrap();
        std::fs::write(dir.join("game/LICENSE"), b"MIT").unwrap();
        let copy = |rel: &str| FileCopy {
            from: dir.join("game").join(rel),
            to: rel.into(),
        };
        let mut game = Game {
            name: "Loose".into(),
            slug: "loose".into(),
            id: "local.loose".into(),
            version: "0.1.0".into(),
            target: "loose".into(),
            icon: None,
            assets: vec![
                copy("assets/cook.json"),
                copy("assets/rules.json"),
                copy("assets/sounds/jump.wav"),
                copy("LICENSE"),
            ],
            files: Vec::new(),
            orientation: Default::default(),
            windows_dxc: true,
            web_page: None,
        };
        let settings = crate::cook::Settings {
            platform: crate::cook::Platform::Desktop,
            reads: crate::cook::Reads::ALL,
            cache: None,
        };
        let out = dir.join("cooked");
        let line = cook_loose(&mut game, &out, &settings).unwrap().unwrap();
        assert!(line.starts_with("assets: loose files, cooked 1 files"), "{line}");
        let to: Vec<String> = game
            .assets
            .iter()
            .map(|a| a.to.to_string_lossy().replace('\\', "/"))
            .collect();
        assert_eq!(
            to,
            ["LICENSE", "assets/sounds/jump.wav"],
            "skipped and settings files left out"
        );
        let jump = game.assets.iter().find(|a| a.to.ends_with("jump.wav")).unwrap();
        assert!(jump.from.starts_with(&out));
        assert!(std::fs::read(&jump.from).unwrap().starts_with(b"fLaC"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn options_parse_flags_and_values() {
        let o = parse(&[
            "--example",
            "coin_dash",
            "--profile=dev",
            "--format",
            "folder",
            "--out",
            "x",
            "--no-smoke",
            "--no-build",
            "--no-pack",
        ])
        .unwrap();
        assert_eq!(o.example.as_deref(), Some("coin_dash"));
        assert_eq!(o.profile.as_deref(), Some("dev"));
        assert_eq!(o.formats, Some(vec![Format::Folder]));
        assert_eq!(o.out, Some(PathBuf::from("x")));
        assert!(o.no_smoke && o.no_build && o.no_pack);
        assert_eq!(parse(&["--smoke-ticks", "0"]).unwrap().smoke_ticks, Some(1));
    }

    #[test]
    fn ios_and_ios_sim_stand_for_the_device_and_simulator_triples() {
        assert_eq!(
            parse(&["--target", "ios"]).unwrap().target.as_deref(),
            Some("aarch64-apple-ios")
        );
        assert_eq!(
            parse(&["--target=ios-sim"]).unwrap().target.as_deref(),
            Some("aarch64-apple-ios-sim")
        );
        assert_eq!(
            parse(&["--target", "x86_64-apple-ios"]).unwrap().target.as_deref(),
            Some("x86_64-apple-ios")
        );
        let device = Platform::from_triple("aarch64-apple-ios").unwrap();
        let simulator = Platform::from_triple("aarch64-apple-ios-sim").unwrap();
        let path = Path::new("/t");
        assert_eq!(
            cook_settings(&device, None, path).platform,
            crate::cook::Platform::Mobile
        );
        assert_eq!(
            cook_settings(&simulator, None, path).platform,
            crate::cook::Platform::Mobile
        );
    }

    #[test]
    fn bad_options_are_refused_with_a_reason() {
        for (args, needle) in [
            (&["--bin", "a", "--example", "b"][..], "not both"),
            (&["--web", "--target", "x86_64-pc-windows-msvc"], "--web builds for"),
            (&["--threads"], "--threads is for web builds"),
            (
                &["--web", "--isolation-worker"],
                "--isolation-worker is for web builds with threads",
            ),
            (&["--out"], "--out needs a value"),
            (&["--smoke-ticks", "many"], "takes a number"),
            (&["--zip"], "unknown argument `--zip`"),
        ] {
            let err = parse(args).unwrap_err();
            assert!(err.contains(needle), "{args:?}: {err}");
        }
    }

    #[test]
    fn a_windows_program_has_the_c_runtime_in_it() {
        for triple in ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"] {
            assert_eq!(platform_flags(triple), ["-C", "target-feature=+crt-static"]);
        }
        // MinGW's is in Windows, and Linux has its own.
        for triple in [
            "x86_64-pc-windows-gnu",
            "x86_64-unknown-linux-gnu",
            "aarch64-apple-darwin",
        ] {
            assert!(platform_flags(triple).is_empty(), "{triple}");
        }
    }

    #[test]
    fn web_threads_build_with_nightly_unless_the_variable_names_another() {
        assert!(parse(&["--web", "--threads"]).unwrap().threads);
        assert_eq!(web_threads_toolchain(|_| None), "nightly");
        let dated = |k: &str| (k == "PONKO_WEB_TOOLCHAIN").then(|| "nightly-2026-11-01".to_string());
        assert_eq!(web_threads_toolchain(dated), "nightly-2026-11-01");
    }

    #[test]
    fn the_package_builds_threads_with_the_flags_of_the_build_script() {
        // web/build.sh --threads and `ponko package --web --threads` must agree.
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/build.sh");
        if let Ok(text) = std::fs::read_to_string(script) {
            for option in WEB_THREAD_CODEGEN {
                let flag = format!("-C {option}");
                assert!(text.contains(&flag), "web/build.sh lacks `{flag}`");
            }
            assert!(text.contains("-Zbuild-std=panic_abort,std"));
        }
    }
}
