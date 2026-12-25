//! `ponko bake`: bakes the light of a level into a file beside it. It runs the
//! game once with `PONKO_BAKE=<level>`: the game runs its setup without a
//! window, loads the level, bakes, writes the file and quits.

use std::path::Path;
use std::process::Command;

pub(crate) const USAGE: &str = "\
ponko bake: work out the light that bounces around in a level

Usage: ponko bake <level>... [--bin <name> | --example <name>] [-p <package>]
                  [--features <list>] [--release] [--manifest-path <Cargo.toml>]

  ponko bake levels/house.json        writes assets/levels/house.lit

Builds the game and runs it once for each level, without a window
(PONKO_BAKE=<level>). The level shows its baked light when its look names the
file: \"LevelLook\": { \"baked\": \"levels/house.lit\" }. With \"baked_on\": \"low\"
only the graphics qualities up to low do, which have no better light.

What moves is left out, and so is everything with \"Unbaked\": null.

Options:
  --bin <name>               Run this binary of the package
  --example <name>           Run this example instead
  -p, --package <name>       The package to run, in a workspace
  --features <list>          Cargo features to build with
  --release                  Build with optimizations: faster for large levels
  --manifest-path <path>     The package's Cargo.toml

Guide: https://ponko.dev/guide/3d-bake.html#bake-a-level";

/// What `ponko bake` was asked for.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Options {
    /// As the game names them: from the assets folder.
    pub levels: Vec<String>,
    /// Cargo's target selection and the like, passed to `cargo run` as they are.
    pub cargo_args: Vec<String>,
}

impl Options {
    pub(crate) fn parse(args: &[String]) -> Result<Self, String> {
        let mut o = Options::default();
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            match arg.as_str() {
                "--bin" | "--example" | "-p" | "--package" | "--features" | "--manifest-path" => {
                    let value = it.next().ok_or_else(|| format!("{arg} needs a value\n\n{USAGE}"))?;
                    o.cargo_args.extend([arg.clone(), value.clone()]);
                }
                "--release" => o.cargo_args.push(arg.clone()),
                other if other.starts_with('-') => return Err(format!("unknown option `{other}`\n\n{USAGE}")),
                level => {
                    let level = level.replace('\\', "/");
                    // As a shell completes it.
                    let level = level.strip_prefix("./").unwrap_or(&level);
                    let level = level.strip_prefix("assets/").unwrap_or(level);
                    o.levels.push(level.to_string());
                }
            }
        }
        if o.levels.is_empty() {
            return Err(format!("which level? `ponko bake levels/main.json`\n\n{USAGE}"));
        }
        Ok(o)
    }
}

/// The `cargo run` that bakes `level`.
fn command(options: &Options, level: &str, cwd: &Path) -> Command {
    let mut cmd = Command::new(crate::schema::cargo());
    cmd.current_dir(cwd)
        .args(["run", "--quiet"])
        .args(&options.cargo_args)
        .env("PONKO_BAKE", level)
        // They would run something else, or open a window.
        .env_remove("PONKO_COMPONENTS")
        .env_remove("PONKO_SMOKE")
        .env_remove("PONKO_CONTROL");
    cmd
}

/// Runs `ponko bake`; returns what to print. The game itself says how each
/// bake went.
pub(crate) fn bake_command(options: &Options, cwd: &Path) -> Result<String, String> {
    for level in &options.levels {
        let status = command(options, level, cwd)
            .status()
            .map_err(|e| format!("can't run cargo: {e}"))?;
        if !status.success() {
            return Err(format!("{level} wasn't baked ({status})"));
        }
    }
    Ok(match options.levels.len() {
        1 => "baked 1 level".to_string(),
        n => format!("baked {n} levels"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, String> {
        Options::parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn levels_are_named_from_the_assets_folder() {
        let o = parse(&["assets/levels/a.json", "levels/b.json", "--release", "--bin", "game"]).unwrap();
        assert_eq!(o.levels, ["levels/a.json", "levels/b.json"]);
        let cmd = command(&o, "levels/a.json", Path::new("/tmp"));
        let args: Vec<_> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["run", "--quiet", "--release", "--bin", "game"]);
        let level = cmd.get_envs().find(|(k, _)| *k == "PONKO_BAKE").and_then(|(_, v)| v);
        assert_eq!(level, Some(std::ffi::OsStr::new("levels/a.json")));
        assert!(parse(&[]).unwrap_err().contains("which level?"));
        assert!(parse(&["--out"]).unwrap_err().contains("unknown option `--out`"));
    }
}
