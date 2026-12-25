//! `ponko clip`: plays the game for a video or GIF of it, without a window.
//! The engine makes the clip (`ponko::clips`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::run;

pub(crate) const USAGE: &str = "\
ponko clip: make a video or a GIF of the game

Usage: ponko clip [<project>] [--input <file>] [--out <file>] [options]

Plays the game without a window and writes each frame, so that the clip never
stutters, however slow the machine is. The sound of the game goes with it.
To show yourself playing, record what you press first:

  ponko run --record-input play.json
  ponko clip --input play.json --size 1920x1080 --out trailer.mp4

Both runs start without saved games and settings, so that they go the same
way; your own stay as they are.

Arguments:
  <project>           The game's folder; without it the one you are in

Options:
  --input <file>      Input to play, from `ponko run --record-input`
  --out <file>        The clip (default: clip.mp4). By its ending: `.gif`, a
                      video (`.mp4`, `.webm`, `.mov`, `.mkv`; needs ffmpeg),
                      or a folder of PNG pictures with sound.wav
  --seconds <number>  How long (default: as long as the input, or 10)
  --size <w>x<h>      How big, like 1920x1080 (default: the game's window)
  --fps <number>      Frames per second (default: 60; a GIF 20, at most 50)
  --without-ui        Leave the game's interface out
  --release, --bin <name>, --example <name>, -p <name>, --features <list>
                      As for `ponko run`

Guide: https://ponko.dev/guide/clips.html";

/// What the game is told, and what is left for `ponko run`.
struct Asked {
    out: PathBuf,
    envs: Vec<(&'static str, OsString)>,
    rest: Vec<String>,
}

fn parse(args: &[String], cwd: &Path) -> Result<Asked, String> {
    let mut asked = Asked {
        out: cwd.join("clip.mp4"),
        envs: Vec::new(),
        rest: Vec::new(),
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || {
            let value = args.next().cloned();
            value.ok_or_else(|| format!("{arg} needs a value\n\n{USAGE}"))
        };
        match arg.as_str() {
            "--" => {
                asked.rest.push(arg.clone());
                asked.rest.extend(args.cloned());
                break;
            }
            "--out" | "-o" => asked.out = cwd.join(value()?),
            "--input" => {
                let file = cwd.join(value()?);
                if !file.is_file() {
                    return Err(format!(
                        "there is no file {}: `ponko run --record-input <file>` makes one",
                        file.display()
                    ));
                }
                asked.envs.push(("PONKO_CLIP_INPUT", file.into()));
            }
            "--seconds" => asked.envs.push(("PONKO_CLIP_SECONDS", value()?.into())),
            "--size" => asked.envs.push(("PONKO_CLIP_SIZE", value()?.into())),
            "--fps" => asked.envs.push(("PONKO_CLIP_FPS", value()?.into())),
            "--without-ui" => asked.envs.push(("PONKO_CLIP_UI", "0".into())),
            "--hot" | "--web" => return Err(format!("a clip is made by a plain run: leave {arg} out")),
            _ => asked.rest.push(arg.clone()),
        }
    }
    asked.envs.push(("PONKO_CLIP", asked.out.clone().into()));
    Ok(asked)
}

pub(crate) fn make(args: &[String], cwd: &Path) -> Result<String, String> {
    if args
        .iter()
        .take_while(|a| *a != "--")
        .any(|a| a == "-h" || a == "--help")
    {
        return Ok(USAGE.to_string());
    }
    let mut asked = parse(args, cwd)?;
    let data = FreshData::new();
    asked.envs.push(data.env());
    let before = changed(&asked.out);
    run::start_game(&asked.rest, cwd, &asked.envs)?;
    if changed(&asked.out) == before {
        return Err(
            "no clip was made. If the game didn't say why: it has to call `Game::run`, with the engine's `clips` \
             feature, which is on by default"
                .into(),
        );
    }
    Ok(String::new())
}

/// When the clip was written: the file, or the pictures there are without
/// ffmpeg.
fn changed(out: &Path) -> Vec<Option<std::time::SystemTime>> {
    [out.to_path_buf(), out.with_extension("")]
        .iter()
        .map(|path| path.metadata().ok()?.modified().ok())
        .collect()
}

/// An empty folder for the game's saves and settings, gone after the run.
pub(crate) struct FreshData(PathBuf);

impl FreshData {
    pub(crate) fn new() -> Self {
        Self(std::env::temp_dir().join(format!("ponko-clip-{}", std::process::id())))
    }

    pub(crate) fn env(&self) -> (&'static str, OsString) {
        ("PONKO_DATA_DIR", self.0.clone().into())
    }
}

impl Drop for FreshData {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Result<Asked, String> {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        parse(&args, Path::new("/games"))
    }

    #[test]
    fn the_game_hears_what_was_asked_and_run_gets_the_rest() {
        let asked = parsed(&[
            "town",
            "--seconds",
            "3",
            "--without-ui",
            "--release",
            "--",
            "--out",
            "x",
        ])
        .unwrap();
        assert_eq!(asked.out, Path::new("/games/clip.mp4"));
        assert_eq!(asked.rest, ["town", "--release", "--", "--out", "x"]);
        let env = |name| asked.envs.iter().find(|e| e.0 == name).map(|e| e.1.to_str().unwrap());
        assert_eq!(env("PONKO_CLIP_SECONDS"), Some("3"));
        assert_eq!(env("PONKO_CLIP_UI"), Some("0"));
        assert_eq!(env("PONKO_CLIP_SIZE"), None);
        assert!(env("PONKO_CLIP").is_some());
    }

    #[test]
    fn mistakes_are_told() {
        assert!(
            parsed(&["--input", "no.json"])
                .err()
                .unwrap()
                .contains("--record-input")
        );
        assert!(parsed(&["--size"]).err().unwrap().contains("needs a value"));
        assert!(parsed(&["--hot"]).err().unwrap().contains("--hot"));
    }
}
