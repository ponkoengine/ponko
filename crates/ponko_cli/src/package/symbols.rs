//! The symbols of a packaged program: what turns the offsets in a player's
//! crash report into functions, files and lines. The program is built with
//! line tables; they are kept in a folder beside the package, and the
//! program that ships is stripped as its profile asks.

use super::layout::{Os, Platform};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

/// How the program is built and stripped so its symbols can be kept.
pub struct Keep {
    /// rustc's own strip tool, where the program itself carries symbols.
    tool: Option<PathBuf>,
    os: Os,
}

impl Keep {
    /// `Err` says why the symbols can't be kept (the program is then built
    /// as its profile says). `sysroot` is the toolchain's folder.
    pub fn new(platform: &Platform, host: &Platform, sysroot: &Path) -> Result<Keep, String> {
        let apple = platform.os == Os::Mac || platform.os.is_ios();
        if apple && host.os != Os::Mac {
            return Err("no symbols are kept for crash reports: only a Mac makes a dSYM".into());
        }
        // Windows (MSVC) has them in a file of their own, and the Android
        // chapter's tools strip the packaged library.
        let separate = platform.triple.ends_with("-windows-msvc") || platform.os == Os::Android;
        let tool = sysroot
            .join("lib/rustlib")
            .join(&host.triple)
            .join("bin")
            .join(format!("rust-objcopy{}", std::env::consts::EXE_SUFFIX));
        if !separate && !tool.is_file() {
            return Err("no symbols are kept for crash reports: this Rust toolchain has no rust-objcopy".into());
        }
        Ok(Keep {
            tool: (!separate).then_some(tool),
            os: platform.os,
        })
    }

    /// The `--config` values for cargo, and what to strip afterwards, from
    /// the program's profile in cargo's unit graph.
    pub fn build(&self, profile: &str, unit_graph: &Value) -> (Vec<String>, Strip) {
        let apple = self.os == Os::Mac || self.os.is_ios();
        let unit = unit_graph["roots"][0]
            .as_u64()
            .map(|root| &unit_graph["units"][root as usize]["profile"]);
        let had_debug = unit.is_some_and(|p| !matches!(&p["debuginfo"], Value::Null) && p["debuginfo"] != 0);
        let mut config = vec![format!("profile.{profile}.strip=\"none\"")];
        if !had_debug {
            config.push(format!("profile.{profile}.debug=\"line-tables-only\""));
        }
        if apple {
            config.push(format!("profile.{profile}.split-debuginfo=\"packed\""));
        }
        let strip = match unit.and_then(|p| p["strip"]["resolved"]["Named"].as_str()) {
            Some("symbols") => Strip::All,
            None if had_debug && !apple => Strip::Nothing,
            // Also a Mac's program with debug info of its own: it holds only
            // the places of the build's object files.
            _ => Strip::Debug,
        };
        (config, strip)
    }

    /// The program to ship, made from `built` in `dir`, and the files that
    /// hold its symbols, of `files` that cargo made.
    pub fn split(
        &self,
        built: PathBuf,
        files: &[PathBuf],
        strip: Strip,
        sysroot: &Path,
        dir: &Path,
    ) -> Result<(PathBuf, Vec<PathBuf>), String> {
        let mut symbols: Vec<PathBuf> = files
            .iter()
            .filter(|f| f.extension().is_some_and(|e| e == "dSYM" || e == "pdb"))
            .cloned()
            .collect();
        // Elsewhere they are in the program; a PDB is read with it.
        if !matches!(self.os, Os::Mac | Os::Ios | Os::IosSimulator) {
            symbols.push(built.clone());
        }
        let (Some(tool), Some(argument)) = (&self.tool, strip.argument()) else {
            return Ok((built, symbols));
        };
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let stripped = dir.join(built.file_name().unwrap_or_default());
        let mut cmd = Command::new(tool);
        cmd.arg(argument).arg(&built).arg(&stripped);
        // It finds the toolchain's LLVM as rustc does.
        let (variable, libraries) = if cfg!(windows) {
            ("PATH", sysroot.join("bin"))
        } else if cfg!(target_os = "macos") {
            ("DYLD_FALLBACK_LIBRARY_PATH", sysroot.join("lib"))
        } else {
            ("LD_LIBRARY_PATH", sysroot.join("lib"))
        };
        let before = std::env::var_os(variable).unwrap_or_default();
        let paths = std::iter::once(libraries).chain(std::env::split_paths(&before));
        if let Ok(paths) = std::env::join_paths(paths) {
            cmd.env(variable, paths);
        }
        super::output(cmd, "rust-objcopy")?;
        Ok((stripped, symbols))
    }
}

/// What the shipped program goes without.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strip {
    Nothing,
    Debug,
    /// The names of functions too.
    All,
}

impl Strip {
    fn argument(self) -> Option<&'static str> {
        match self {
            Strip::Nothing => None,
            Strip::Debug => Some("--strip-debug"),
            Strip::All => Some("--strip-all"),
        }
    }
}

/// Copies the symbols into `dir`, in place of those of an earlier package.
/// Without new ones the earlier ones stay: they may be a released version's.
pub fn store(files: &[PathBuf], dir: &Path) -> Result<(), String> {
    if files.is_empty() {
        return Ok(());
    }
    let _ = std::fs::remove_dir_all(dir);
    for file in files {
        copy(file, &dir.join(file.file_name().unwrap_or_default()))
            .map_err(|e| format!("can't copy {} to {}: {e}", file.display(), dir.display()))?;
    }
    Ok(())
}

/// Copies a file, or a folder (a dSYM is one) with all it holds.
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        std::fs::create_dir_all(to.parent().unwrap_or(to))?;
        return std::fs::copy(from, to).map(drop);
    }
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        copy(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_program_ships_stripped_as_its_profile_asks() {
        let build = |os, debuginfo: Value, strip: Value| {
            let graph = json!({ "roots": [1], "units": [{}, { "profile": {
                "debuginfo": debuginfo, "strip": { "resolved": strip }
            } }] });
            let (config, strip) = Keep { tool: None, os }.build("dist", &graph);
            (config.iter().any(|c| c.contains("line-tables-only")), strip)
        };
        let named = |name: &str| json!({ "Named": name });
        assert_eq!(build(Os::Linux, json!(0), named("symbols")), (true, Strip::All));
        assert_eq!(build(Os::Linux, json!(0), named("debuginfo")), (true, Strip::Debug));
        // The game asked to ship its debug info.
        assert_eq!(build(Os::Linux, json!(2), json!("None")), (false, Strip::Nothing));
        // It didn't: what was added for the symbols goes again.
        assert_eq!(build(Os::Linux, json!(0), json!("None")), (true, Strip::Debug));
        assert_eq!(build(Os::Mac, json!(2), json!("None")), (false, Strip::Debug));
    }
}
