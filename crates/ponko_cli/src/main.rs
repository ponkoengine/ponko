//! `ponko`: the command-line tool for Ponko games.
//!
//! See the [command-line guide](https://ponko.dev/guide/cli.html) for
//! installation, options, and invocations.
//!
//! One subcommand per job, each in its own module: `ponko new` makes a
//! project from a template ([`new`]); `ponko package` builds and packages a
//! game for players, and `ponko notices` writes a library's third-party
//! notices ([`package`]); `ponko pack` packs a folder of assets into one
//! asset pack ([`pack`]); `ponko textures` compresses a folder's images
//! into KTX2 textures ([`textures`], feature `textures`); `ponko cook`
//! turns source assets into runtime-ready ones ([`cook`]); `ponko editor`
//! starts the editor ([`editor`]); `ponko run` starts the game, with `--hot`
//! changes its code while it runs and with `--web` plays it in the browser
//! ([`run`]), `ponko clip` plays it for a video ([`clip`]), and
//! `ponko open-report` starts it where a player reported a problem
//! ([`report`]); `ponko strings`
//! turns a game's texts into one table and back ([`strings`]), `ponko bake`
//! bakes the light of a level ([`bake`]). Arguments are parsed by hand.

#![deny(missing_docs)]

mod bake;
mod blender;
mod clip;
mod cook;
mod editor;
mod image_diff;
mod pack;
mod package;
mod report;
mod run;
mod schema;
mod strings;
#[cfg(feature = "textures")]
mod textures;

use ponko_cli::new;
use std::process::ExitCode;

const USAGE: &str = "\
ponko: the command-line tool for Ponko games

Usage:
  ponko new <path> [--2d | --3d | --headless | --server | --plugin | --kit <name>] [--path <engine> | --git <url>]
  ponko editor [<project>] [--open <file>]
  ponko run [<project>] [--hot] [-- <arguments>]
  ponko run [<project>] --web [--lan] [--threads]
  ponko clip [<project>] [--input <file>] [--out <file>] [--size <w>x<h>] [...]
  ponko open-report <report.zip> [<project>] [-- <arguments>]
  ponko package [--bin <name> | --example <name>] [--web [--threads]] [--format <list>] [...]
  ponko notices --out <file> [-p <package>] [...]
  ponko pack [<folder>] [--out <file>] [--exclude <pattern>]... [--textures] [--cook] [...]
  ponko pack --list <file>
  ponko cook [<folder>] [--out <folder> | --pack <file>] [--platform <name>] [...]
  ponko textures [<folder>] [--out <folder>] [--force] [--check]
  ponko image-diff <a.png> <b.png> [--tolerance <0..255>] [--threshold <percent>] [--heatmap <out.png>]
  ponko schema [--out <file>] [--bin <name> | --example <name>] [...]
  ponko bake <level>... [--bin <name> | --example <name>] [--release] [...]
  ponko strings export | import <file.csv> | check [<folder>]
  ponko blender install [--blender <path> | --zip <file>]
  ponko help [<command>]
  ponko --version

Commands:
  new      Make a new game project from a template
  editor   Make and edit games: projects, levels, assets, play
  run      Start the game; with --hot, change its code while it runs; with
           --web, play it in the browser
  clip     Play the game for a video or a GIF, every frame on time
  open-report
           Start the game at the moment a player's problem report was made
  package  Build the game and package it for players (zip, app, dmg, tar.gz, web)
  notices  Write THIRD-PARTY-NOTICES.txt for a crate
  pack     Pack a folder of assets into one asset pack (what games ship)
  cook     Turn source assets into runtime-ready ones (compressed textures,
           optimized meshes, FLAC sounds, checked shaders), cached
  textures Compress images into GPU textures (KTX2: BC7, BC5, BC4, UASTC)
  image-diff
           Compare two PNG images; optionally write where they differ
  schema   Write the glTF custom properties schema of a game (for editors)
  bake     Work out the light that bounces around in a level, into a file
  strings  All texts of a game in one table for a spreadsheet, and back; what is
           missing, unused or there twice
  blender  Put the add-on into Blender that exports to the game when you save
  help     This text, or a command's options: `ponko help package`

`ponko <command> --help` shows a command's options too.
Guide: https://ponko.dev/guide/cli.html";

/// `ponko textures` in a build without its feature.
#[cfg(not(feature = "textures"))]
const WITHOUT_TEXTURES: &str = "this ponko was built without `ponko textures`: install it with its default \
                                features (`cargo install ponko_cli`)";

fn main() -> ExitCode {
    // `ponko run --hot` has this program stand in for the compiler.
    if let Some(done) = ponko_cli::hot::stands_in() {
        return done;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(out) => {
            if !out.is_empty() {
                println!("{out}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("ponko: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Runs one command line (without the program name); returns what to print.
fn run(args: &[String]) -> Result<String, String> {
    let (command, rest) = match args.split_first() {
        Some((c, rest)) => (c.as_str(), rest),
        None => return Ok(USAGE.to_string()),
    };
    match command {
        "image-diff" => image_diff::run(rest),
        "new" => {
            if rest.iter().any(|a| a == "-h" || a == "--help") {
                return Ok(new::USAGE.to_string());
            }
            let options = new::Options::parse(rest)?;
            let dir = std::env::current_dir().map_err(|e| format!("can't read the current folder: {e}"))?;
            new::generate(&options, &dir)
        }
        "package" | "notices" => {
            let usage = if command == "package" {
                package::USAGE
            } else {
                package::NOTICES_USAGE
            };
            if rest.iter().any(|a| a == "-h" || a == "--help") {
                return Ok(usage.to_string());
            }
            let options = package::Options::parse(rest, usage)?;
            let dir = std::env::current_dir().map_err(|e| format!("can't read the current folder: {e}"))?;
            if command == "package" {
                package::package_command(&options, &dir)
            } else {
                package::notices_command(&options, &dir)
            }
        }
        "editor" => {
            let dir = std::env::current_dir().map_err(|e| format!("can't read the current folder: {e}"))?;
            editor::run(rest, &dir)
        }
        "run" => {
            let dir = std::env::current_dir().map_err(|e| format!("can't read the current folder: {e}"))?;
            run::run(rest, &dir)
        }
        "clip" => {
            let dir = std::env::current_dir().map_err(|e| format!("can't read the current folder: {e}"))?;
            clip::make(rest, &dir)
        }
        "open-report" => {
            let dir = std::env::current_dir().map_err(|e| format!("can't read the current folder: {e}"))?;
            report::open(rest, &dir)
        }
        "pack" => {
            if rest.iter().any(|a| a == "-h" || a == "--help") {
                return Ok(pack::USAGE.to_string());
            }
            let options = pack::Options::parse(rest)?;
            let dir = std::env::current_dir().map_err(|e| format!("can't read the current folder: {e}"))?;
            pack::pack_command(&options, &dir)
        }
        "cook" => {
            if rest.iter().any(|a| a == "-h" || a == "--help") {
                return Ok(cook::USAGE.to_string());
            }
            let options = cook::Options::parse(rest)?;
            let dir = std::env::current_dir().map_err(|e| format!("can't read the current folder: {e}"))?;
            cook::cook_command(&options, &dir)
        }
        "schema" => {
            if rest.iter().any(|a| a == "-h" || a == "--help") {
                return Ok(schema::USAGE.to_string());
            }
            let options = schema::Options::parse(rest)?;
            let dir = std::env::current_dir().map_err(|e| format!("can't read the current folder: {e}"))?;
            schema::schema_command(&options, &dir)
        }
        "bake" => {
            if rest.iter().any(|a| a == "-h" || a == "--help") {
                return Ok(bake::USAGE.to_string());
            }
            let options = bake::Options::parse(rest)?;
            let dir = std::env::current_dir().map_err(|e| format!("can't read the current folder: {e}"))?;
            bake::bake_command(&options, &dir)
        }
        "strings" => {
            if rest.iter().any(|a| a == "-h" || a == "--help") {
                return Ok(strings::USAGE.to_string());
            }
            let dir = std::env::current_dir().map_err(|e| format!("can't read the current folder: {e}"))?;
            strings::run(rest, &dir)
        }
        "blender" => {
            if rest.iter().any(|a| a == "-h" || a == "--help") {
                return Ok(blender::USAGE.to_string());
            }
            let options = blender::Options::parse(rest)?;
            let dir = std::env::current_dir().map_err(|e| format!("can't read the current folder: {e}"))?;
            blender::blender_command(&options, &dir)
        }
        "textures" => {
            #[cfg(feature = "textures")]
            {
                if rest.iter().any(|a| a == "-h" || a == "--help") {
                    return Ok(textures::USAGE.to_string());
                }
                let options = textures::Options::parse(rest)?;
                let dir = std::env::current_dir().map_err(|e| format!("can't read the current folder: {e}"))?;
                textures::textures_command(&options, &dir)
            }
            #[cfg(not(feature = "textures"))]
            Err(WITHOUT_TEXTURES.into())
        }
        "help" | "-h" | "--help" => match rest.first().map(String::as_str) {
            None => Ok(USAGE.to_string()),
            Some("image-diff") => Ok(image_diff::USAGE.to_string()),
            Some("new") => Ok(new::USAGE.to_string()),
            Some("editor") => Ok(editor::USAGE.to_string()),
            Some("run") => Ok(run::USAGE.to_string()),
            Some("clip") => Ok(clip::USAGE.to_string()),
            Some("open-report") => Ok(report::USAGE.to_string()),
            Some("package") => Ok(package::USAGE.to_string()),
            Some("notices") => Ok(package::NOTICES_USAGE.to_string()),
            Some("pack") => Ok(pack::USAGE.to_string()),
            Some("cook") => Ok(cook::USAGE.to_string()),
            Some("schema") => Ok(schema::USAGE.to_string()),
            Some("bake") => Ok(bake::USAGE.to_string()),
            Some("strings") => Ok(strings::USAGE.to_string()),
            Some("blender") => Ok(blender::USAGE.to_string()),
            #[cfg(feature = "textures")]
            Some("textures") => Ok(textures::USAGE.to_string()),
            #[cfg(not(feature = "textures"))]
            Some("textures") => Err(WITHOUT_TEXTURES.into()),
            Some("help") => Ok(USAGE.to_string()),
            Some(other) => Err(format!("no command `{other}`\n\n{USAGE}")),
        },
        "-V" | "--version" => Ok(format!("ponko {}", env!("CARGO_PKG_VERSION"))),
        other => Err(format!("no command `{other}`\n\n{USAGE}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_str(args: &[&str]) -> Result<String, String> {
        run(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn no_arguments_prints_the_usage() {
        assert!(run_str(&[]).unwrap().contains("ponko new <path>"));
    }

    #[test]
    fn version_names_the_crate_version() {
        assert_eq!(
            run_str(&["--version"]).unwrap(),
            format!("ponko {}", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn help_for_new_lists_its_options() {
        for args in [&["help", "new"][..], &["new", "--help"]] {
            let out = run_str(args).unwrap();
            assert!(out.contains("--headless") && out.contains("--git"), "{out}");
        }
    }

    #[test]
    fn help_for_package_lists_its_platforms_and_options() {
        for args in [&["help", "package"][..], &["package", "--help"]] {
            let out = run_str(args).unwrap();
            assert!(
                out.contains("--example") && out.contains("--web") && out.contains("--sign"),
                "{out}"
            );
        }
        assert!(run_str(&["notices", "-h"]).unwrap().contains("--out <file>"));
    }

    #[test]
    fn help_for_cook_lists_its_kinds_and_options() {
        for args in [&["help", "cook"][..], &["cook", "--help"]] {
            let out = run_str(args).unwrap();
            assert!(
                out.contains("--platform") && out.contains("cook.json") && out.contains("FLAC"),
                "{out}"
            );
        }
        assert!(run_str(&[]).unwrap().contains("ponko cook"));
    }

    #[test]
    fn help_for_editor_lists_its_options() {
        for args in [&["help", "editor"][..], &["editor", "--help"]] {
            let out = run_str(args).unwrap();
            assert!(out.contains("--open <file>"), "{out}");
        }
        assert!(run_str(&[]).unwrap().contains("ponko editor"));
    }

    #[test]
    fn an_unknown_command_is_an_error_with_the_usage() {
        let err = run_str(&["unpack"]).unwrap_err();
        assert!(
            err.starts_with("no command `unpack`") && err.contains("Usage:"),
            "{err}"
        );
    }
}
