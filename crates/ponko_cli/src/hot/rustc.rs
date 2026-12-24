//! This program in the place of `rustc`, for `dx`.
//!
//! `dx` makes a patch by compiling the package of the program that runs once
//! more, but only the program itself: of a package with a `src/lib.rs` and a
//! `src/main.rs`, as every Ponko project is, the library stays as it was, and
//! with it every system. So `dx` finds this first on its `PATH`. It hands
//! everything on to the real compiler, and before a patch it also compiles
//! the library, whose code then goes into the same patch.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use serde_json::{Value, json};

/// The folder with this program under the name `rustc`, and what it keeps.
const ENV: &str = "PONKO_HOT_RUSTC";
/// The name of the library of the game's package, if it has one.
const ENV_LIBRARY: &str = "PONKO_HOT_LIBRARY";
/// Something else for every start of `dx`.
const ENV_ROUND: &str = "PONKO_HOT_ROUND";
/// The file in the folder that is there once the game runs: from then on, what is
/// compiled is a patch.
const PATCHES: &str = "patches";

/// A folder to put first on `PATH`.
#[derive(Debug, Clone)]
pub struct StandIn(PathBuf);

impl StandIn {
    /// Has the running program stand in for `rustc`, in `folder`.
    pub fn new(folder: PathBuf) -> std::io::Result<Self> {
        std::fs::create_dir_all(&folder)?;
        let program = std::env::current_exe()?;
        let name = folder.join(format!("rustc{}", std::env::consts::EXE_SUFFIX));
        let _ = std::fs::remove_file(&name);
        #[cfg(unix)]
        std::os::unix::fs::symlink(program, name)?;
        #[cfg(not(unix))]
        if std::fs::hard_link(&program, &name).is_err() {
            std::fs::copy(program, name)?;
        }
        let made = Self(folder);
        made.patches(false);
        Ok(made)
    }

    /// Whether what is compiled now is a patch.
    pub fn patches(&self, on: bool) {
        let file = self.0.join(PATCHES);
        // Without it the patch lacks the systems, and the game says so.
        let _ = if on {
            std::fs::write(file, "")
        } else {
            std::fs::remove_file(file)
        };
    }

    /// Has `command` find it, with `path` after it. `library` is that of the
    /// game's package.
    pub fn put_into(&self, command: &mut Command, path: Option<&OsString>, library: Option<&str>) {
        let old = path.cloned().or_else(|| std::env::var_os("PATH")).unwrap_or_default();
        let all = std::iter::once(self.0.clone()).chain(std::env::split_paths(&old));
        if let Ok(all) = std::env::join_paths(all) {
            command
                .env("PATH", all)
                .env(ENV, &self.0)
                .env(ENV_ROUND, super::token());
        }
        if let Some(library) = library {
            command.env(ENV_LIBRARY, library);
        }
    }
}

/// Does the compiler's work if this process was started as `rustc`. Every
/// program that uses [`Hot`](super::Hot) asks this before anything else, and
/// ends with the answer.
#[must_use]
pub fn stands_in() -> Option<ExitCode> {
    let folder = PathBuf::from(std::env::var_os(ENV)?);
    let mut args = std::env::args_os();
    let name = PathBuf::from(args.next()?);
    if name.file_stem()? != "rustc" {
        return None;
    }
    let args: Vec<OsString> = args.collect();
    Some(match compile(&folder, args) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("ponko: the compiler can't be started: {e}");
            ExitCode::FAILURE
        }
    })
}

fn compile(folder: &Path, mut args: Vec<OsString>) -> std::io::Result<u8> {
    let given = Given::read(&args);
    match given.kind.as_str() {
        "lib" | "rlib" => given.keep(&args)?,
        "bin" if folder.join(PATCHES).exists() => {
            if let Some(library) = given.own_library() {
                let call = std::fs::read(library.with_extension(KEPT)).unwrap_or_default();
                let Ok(call) = serde_json::from_slice(&call) else {
                    let what = format!("nothing says how {} was compiled: delete it", library.display());
                    return Err(std::io::Error::new(std::io::ErrorKind::NotFound, what));
                };
                let code = again(folder, &call)?;
                if code != 0 {
                    return Ok(code);
                }
                for object in objects(&std::fs::read(&library)?, &library)? {
                    let mut arg = OsString::from("link-arg=");
                    arg.push(object);
                    args.extend(["-C".into(), arg]);
                }
            }
        }
        _ => {}
    }
    let mut real = real(folder)?;
    real.args(args);
    if std::env::var_os("CARGO_PRIMARY_PACKAGE").is_some() {
        let code = said(&mut real, false)?;
        if code == 0 && given.kind == "bin" {
            given.link_next_time()?;
        }
        return Ok(code);
    }
    #[cfg(unix)]
    return Err(std::os::unix::process::CommandExt::exec(&mut real));
    #[cfg(not(unix))]
    Ok(code(real.status()?))
}

/// Runs the compiler for code of the project. Of a mistake `dx` would show
/// only the first words, so it gets them as the compiler shows them to
/// people, with the place in the code. `hidden`: what it makes isn't what
/// `dx` waits for.
fn said(real: &mut Command, hidden: bool) -> std::io::Result<u8> {
    let mut child = real.stderr(Stdio::piped()).spawn()?;
    let lines = child.stderr.take().map(|pipe| BufReader::new(pipe).split(b'\n'));
    for line in lines.into_iter().flatten().map_while(Result::ok) {
        let line = String::from_utf8_lossy(&line);
        let mut message: Value = serde_json::from_str(&line).unwrap_or_default();
        if message["level"] == "error" && message["rendered"].is_string() {
            // That it stops now says nothing.
            if !message["message"]
                .as_str()
                .is_some_and(|text| text.starts_with("aborting due to"))
            {
                message["message"] = message["rendered"].clone();
                eprintln!("{message}");
            }
        } else if !(hidden && message["$message_type"] == "artifact") {
            eprintln!("{line}");
        }
    }
    Ok(code(child.wait()?))
}

/// What matters of a call of `rustc`.
#[derive(Debug, Default)]
struct Given {
    kind: String,
    name: String,
    /// `-C extra-filename`: `-7f81be6bf897fea6`.
    extra: String,
    folder: PathBuf,
    /// The names and files of `--extern`.
    libraries: Vec<(String, PathBuf)>,
}

/// The ending of the file beside a library that says how it was compiled.
const KEPT: &str = "ponko.json";

impl Given {
    fn read(args: &[OsString]) -> Self {
        let mut given = Self::default();
        let mut args = args.iter().map(|a| a.to_string_lossy());
        while let Some(arg) = args.next() {
            match arg.as_ref() {
                "--crate-type" => given.kind = args.next().unwrap_or_default().into(),
                "--crate-name" => given.name = args.next().unwrap_or_default().into(),
                "--extern" => {
                    let what = args.next().unwrap_or_default();
                    let named = what.split_once('=');
                    given
                        .libraries
                        .extend(named.map(|(name, file)| (name.to_string(), file.into())));
                }
                "--out-dir" => given.folder = args.next().unwrap_or_default().as_ref().into(),
                "-C" => {
                    if let Some(extra) = args.next().unwrap_or_default().strip_prefix("extra-filename=") {
                        given.extra = extra.into();
                    }
                }
                _ => {}
            }
        }
        given
    }

    /// Keeps the call for the patches.
    fn keep(&self, args: &[OsString]) -> std::io::Result<()> {
        let text = |s: OsString| s.to_string_lossy().into_owned();
        let call = json!({
            "args": args.iter().cloned().map(text).collect::<Vec<_>>(),
            "folder": std::env::current_dir()?,
            "name": self.name,
        });
        let file = format!("lib{}{}.{KEPT}", self.name, self.extra);
        std::fs::write(self.folder.join(file), call.to_string())
    }

    /// `dx` has to see the program linked, but cargo links nothing again when
    /// no code changed since the last time. So cargo is told that the
    /// program depends on what is different for every start.
    fn link_next_time(&self) -> std::io::Result<()> {
        let round = std::env::var(ENV_ROUND).unwrap_or_default();
        let file = self.folder.join(format!("{}{}.d", self.name, self.extra));
        let mut file = std::fs::File::options().append(true).open(file)?;
        writeln!(file, "# env-dep:{ENV_ROUND}={round}")
    }

    /// The library of the program's own package.
    fn own_library(&self) -> Option<PathBuf> {
        let own = std::env::var(ENV_LIBRARY).ok()?;
        let (_, file) = self.libraries.iter().find(|(name, _)| *name == own)?;
        Some(file.with_extension("rlib"))
    }
}

/// Compiles the library as it was compiled before.
fn again(folder: &Path, call: &Value) -> std::io::Result<u8> {
    let mut real = real(folder)?;
    real.args(call["args"].as_array().into_iter().flatten().filter_map(Value::as_str))
        .current_dir(call["folder"].as_str().unwrap_or("."))
        .env("CARGO_CRATE_NAME", call["name"].as_str().unwrap_or_default())
        .env_remove("CARGO_BIN_NAME");
    said(&mut real, true)
}

fn code(status: std::process::ExitStatus) -> u8 {
    status.code().map_or(1, |code| u8::try_from(code).unwrap_or(1))
}

/// The compiler that `PATH` has after this one.
fn real(folder: &Path) -> std::io::Result<Command> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let name = format!("rustc{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&path)
        .filter(|place| place != folder)
        .map(|place| place.join(&name))
        .find(|file| file.is_file())
        .map(Command::new)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "there is no rustc on the PATH"))
}

/// Writes the object files in `library`, an archive, beside it. `dx` links
/// those whose names end like the compiler's own, and deletes them.
fn objects(bytes: &[u8], library: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for (i, object) in members(bytes).into_iter().flatten().enumerate() {
        let file = library.with_extension(format!("{i}.rcgu.o"));
        std::fs::write(&file, object)?;
        files.push(file);
    }
    if files.is_empty() {
        let what = format!("{} has no code that can be read", library.display());
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, what));
    }
    Ok(files)
}

/// The object files of an archive: those of its members whose names end in
/// `.o`. `None` if it isn't one, or cut off.
fn members(bytes: &[u8]) -> Option<Vec<&[u8]>> {
    const HEAD: usize = 60;
    let mut rest = bytes.strip_prefix(b"!<arch>\n")?;
    let mut long_names: &[u8] = &[];
    let mut found = Vec::new();
    while rest.len() >= HEAD {
        let (head, after) = rest.split_at(HEAD);
        let text = |range: std::ops::Range<usize>| std::str::from_utf8(&head[range]).ok().map(str::trim_end);
        let size: usize = text(48..58)?.parse().ok()?;
        let mut data = after.get(..size)?;
        let name = text(0..16)?;
        let name = if let Some(length) = name.strip_prefix("#1/") {
            // macOS: before the data.
            let (name, object) = data.split_at_checked(length.parse().ok()?)?;
            data = object;
            name
        } else if name == "//" {
            long_names = data;
            name.as_bytes()
        } else if let Some(at) = name.strip_prefix('/').and_then(|at| at.parse::<usize>().ok()) {
            // Linux and Windows: in a list of their own, each with an end.
            long_names.get(at..)?.split(|&b| matches!(b, b'/' | b'\n' | 0)).next()?
        } else {
            name.trim_end_matches('/').as_bytes()
        };
        let end = name.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
        if name[..end].ends_with(b".o") {
            found.push(data);
        }
        rest = after.get(size + size % 2..).unwrap_or_default();
    }
    rest.is_empty().then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str, data: &[u8]) -> Vec<u8> {
        let mut out = format!("{name:<16}{:<32}{:<10}`\n", "0", data.len()).into_bytes();
        out.extend(data);
        if data.len() % 2 == 1 {
            out.push(b'\n');
        }
        out
    }

    #[test]
    fn the_code_in_a_library_is_found_as_every_system_writes_it() {
        let mac = [
            &b"!<arch>\n"[..],
            &member("#1/8", b"a.o\0\0\0\0\0code"),
            &member("lib.rmeta", b"odd"),
        ]
        .concat();
        assert_eq!(members(&mac).unwrap(), [b"code"]);
        let names = member("//", b"lib.rmeta/\na-long-name.rcgu.o/\n");
        let gnu = [
            &b"!<arch>\n"[..],
            &names,
            &member("/0", b"no"),
            &member("/11", b"one"),
            &member("b.o/", b"two"),
        ];
        assert_eq!(members(&gnu.concat()).unwrap(), [b"one", b"two"]);
        assert!(members(b"MZ").is_none());
        // Cut off inside a member, and inside the head of the next.
        assert!(members(&mac[..75]).is_none());
        assert!(members(&mac[..90]).is_none());
    }

    #[test]
    fn a_call_of_the_compiler_is_read() {
        let args = "--crate-name crabs src/main.rs --crate-type bin -C opt-level=1 -C extra-filename=-7f \
                    --extern crabs=/t/libcrabs-8a.rlib --extern std";
        let given = Given::read(&args.split_whitespace().map(OsString::from).collect::<Vec<_>>());
        assert_eq!(
            (given.kind.as_str(), given.name.as_str(), given.extra.as_str()),
            ("bin", "crabs", "-7f")
        );
        assert_eq!(
            given.libraries,
            [("crabs".to_string(), PathBuf::from("/t/libcrabs-8a.rlib"))]
        );
    }
}
