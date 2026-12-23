//! `ponko blender`: the Blender add-on, held by this program so that the two
//! always fit, put into Blender with Blender's own command line or written
//! as a zip. The add-on itself is `blender/ponko_properties`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const USAGE: &str = "\
ponko blender: put the Ponko add-on into Blender

Usage: ponko blender install [--blender <path>]
       ponko blender install --zip <file>

The add-on exports a scene into the game's assets whenever its .blend is
saved, offers the `ponko:` properties the game reads, and shows what is wrong
with them. Installing again updates it. Needs Blender 3.6 or newer.

Options:
  --blender <path>   This Blender (the program, its folder or its .app)
                     instead of the newest one found
  --zip <file>       Only write the add-on as a zip, to install by hand
                     (Edit > Preferences > Add-ons > Install from Disk)

Guide: https://ponko.dev/guide/blender.html";

/// The add-on's folder, which is also its Python module.
const MODULE: &str = "ponko_properties";

/// The add-on's files.
const FILES: [(&str, &str); 4] = [
    ("__init__.py", include_str!("../blender/ponko_properties/__init__.py")),
    ("export.py", include_str!("../blender/ponko_properties/export.py")),
    ("project.py", include_str!("../blender/ponko_properties/project.py")),
    ("schema.py", include_str!("../blender/ponko_properties/schema.py")),
];

/// Run inside Blender, with the zip as the last argument. The line it prints
/// last is [`installed`]'s.
const INSTALL: &str = r#"
import bpy, os, sys
if bpy.app.version < (3, 6, 0):
    sys.exit(f"this is Blender {bpy.app.version_string}, and the add-on needs 3.6 or newer")
bpy.ops.preferences.addon_install(filepath=sys.argv[-1], overwrite=True)
if "FINISHED" not in bpy.ops.preferences.addon_enable(module="ponko_properties"):
    sys.exit("Blender could not turn the add-on on")
bpy.ops.wm.save_userpref()
import ponko_properties
print(f"ponko-installed\t{bpy.app.version_string}\t{os.path.dirname(ponko_properties.__file__)}")
"#;

/// What `ponko blender install` was asked for.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Options {
    pub blender: Option<PathBuf>,
    pub zip: Option<PathBuf>,
}

impl Options {
    pub(crate) fn parse(args: &[String]) -> Result<Self, String> {
        let mut o = Options::default();
        let mut it = args.iter();
        match it.next().map(String::as_str) {
            Some("install") => {}
            Some(other) => return Err(format!("no command `ponko blender {other}`\n\n{USAGE}")),
            None => return Err(USAGE.to_string()),
        }
        while let Some(arg) = it.next() {
            let mut value = || {
                it.next()
                    .map(PathBuf::from)
                    .ok_or_else(|| format!("{arg} needs a value\n\n{USAGE}"))
            };
            match arg.as_str() {
                "--blender" => o.blender = Some(value()?),
                "--zip" => o.zip = Some(value()?),
                other => return Err(format!("unknown option `{other}`\n\n{USAGE}")),
            }
        }
        if o.blender.is_some() && o.zip.is_some() {
            return Err("--zip only writes the file; it takes no --blender".into());
        }
        Ok(o)
    }
}

/// Runs `ponko blender`; returns what to print.
pub(crate) fn blender_command(options: &Options, cwd: &Path) -> Result<String, String> {
    if let Some(zip) = &options.zip {
        let zip = cwd.join(zip);
        write_zip(&zip)?;
        return Ok(format!(
            "wrote {}\nIn Blender: Edit > Preferences > Add-ons > Install from Disk (Blender 3.6 and 4.1: Install)",
            zip.display()
        ));
    }
    let (blender, others) = match &options.blender {
        Some(path) => (program(&cwd.join(path))?, Vec::new()),
        None => {
            let places = places();
            let mut found = found(&places);
            if found.is_empty() {
                return Err(not_found(&places));
            }
            (found.remove(0), found)
        }
    };
    let temp = Temp::new()?;
    let zip = temp.0.join("ponko-blender.zip");
    write_zip(&zip)?;
    let out = Command::new(&blender)
        .args([
            "--background",
            "--python-exit-code",
            "1",
            "--python-expr",
            INSTALL,
            "--",
        ])
        .arg(&zip)
        .output()
        .map_err(|e| format!("can't start {}: {e}", blender.display()))?;
    let printed = String::from_utf8_lossy(&out.stdout);
    let Some((version, folder)) = installed(&printed) else {
        let errors = String::from_utf8_lossy(&out.stderr);
        let said = errors.trim();
        let said = if said.is_empty() { printed.trim() } else { said };
        return Err(format!("{} did not install the add-on:\n{said}", blender.display()));
    };
    let mut text = format!(
        "installed the Ponko add-on in Blender {version}: {folder}\n\
         Open a .blend inside a game's folder and save it: the \"Ponko\" tab of the sidebar (N) shows what it exported.\n\
         A Blender that is open now has to be started again."
    );
    for other in others {
        text += &format!(
            "\nAnother Blender is at {0}: `ponko blender install --blender \"{0}\"`",
            other.display()
        );
    }
    Ok(text)
}

/// The version and folder from what [`INSTALL`] printed, if it got that far.
fn installed(printed: &str) -> Option<(&str, &str)> {
    printed
        .lines()
        .find_map(|l| l.strip_prefix("ponko-installed\t")?.split_once('\t'))
}

/// The add-on as a zip Blender installs: its folder at the top.
fn write_zip(out: &Path) -> Result<(), String> {
    let temp = Temp::new()?;
    let folder = temp.0.join(MODULE);
    let write = || {
        std::fs::create_dir_all(&folder)?;
        for (name, text) in FILES {
            std::fs::write(folder.join(name), text)?;
        }
        Ok(())
    };
    write().map_err(|e: std::io::Error| format!("can't write to {}: {e}", folder.display()))?;
    crate::package::archive::zip(&temp.0, Path::new(MODULE), &BTreeSet::new(), out)
}

/// A folder of our own in the system's temporary folder, gone when dropped.
struct Temp(PathBuf);

impl Temp {
    fn new() -> Result<Self, String> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("ponko-blender-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&path).map_err(|e| format!("can't make {}: {e}", path.display()))?;
        Ok(Temp(path))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The program `path` means: itself, or the one in an `.app` or a folder.
fn program(path: &Path) -> Result<PathBuf, String> {
    let inside = [
        path.to_path_buf(),
        path.join("Contents/MacOS/Blender"),
        path.join("blender"),
        path.join("blender.exe"),
    ];
    inside
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| format!("no Blender at {}", path.display()))
}

/// Where Blender is looked for: folders, and the start of the names in them
/// that hold a Blender (its own folder, its `.app` or the program).
fn places() -> Vec<(PathBuf, &'static str)> {
    let home = std::env::home_dir().unwrap_or_default();
    let mut out: Vec<(PathBuf, &str)> = Vec::new();
    if cfg!(target_os = "macos") {
        out.push(("/Applications".into(), "Blender"));
        out.push((home.join("Applications"), "Blender"));
        out.push((
            home.join("Library/Application Support/Steam/steamapps/common/Blender"),
            "Blender",
        ));
    } else if cfg!(windows) {
        for (variable, below) in [
            ("ProgramFiles", "Blender Foundation"),
            ("ProgramFiles(x86)", "Steam/steamapps/common"),
        ] {
            if let Some(folder) = std::env::var_os(variable) {
                out.push((PathBuf::from(folder).join(below), "Blender"));
            }
        }
    } else {
        for folder in ["/usr/bin", "/usr/local/bin", "/snap/bin", "/opt"] {
            out.push((folder.into(), "blender"));
        }
        out.push((home.clone(), "blender"));
        out.push((home.join(".local/share/Steam/steamapps/common"), "Blender"));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for folder in std::env::split_paths(&path) {
            if !out.iter().any(|(p, _)| *p == folder) {
                out.push((folder, "blender"));
            }
        }
    }
    out
}

/// Every Blender in `places`, the newest first as far as the names of the
/// folders say it (`Blender 4.5`, `blender-4.5.3-linux-x64`).
fn found(places: &[(PathBuf, &str)]) -> Vec<PathBuf> {
    let mut out: Vec<(Vec<u32>, PathBuf)> = Vec::new();
    for (folder, start) in places {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let rest = match name.strip_prefix(start) {
                Some(rest) => rest.trim_end_matches(".app").trim_end_matches(".exe"),
                None => continue,
            };
            // Not `blender-thumbnailer` and the like.
            if !rest.is_empty() && !rest.starts_with([' ', '-', '_']) || rest.contains("thumbnailer") {
                continue;
            }
            let Ok(blender) = program(&entry.path()) else { continue };
            let real = blender.canonicalize().unwrap_or_else(|_| blender.clone());
            if !out.iter().any(|(_, p)| p.canonicalize().is_ok_and(|p| p == real)) {
                out.push((version(rest), blender));
            }
        }
    }
    // One without a version in its name is the one people start.
    out.sort_by(|(a, _), (b, _)| b.is_empty().cmp(&a.is_empty()).then(b.cmp(a)));
    out.into_iter().map(|(_, p)| p).collect()
}

/// The numbers a name starts with: ` 4.5` and `-4.5.3-linux-x64`.
fn version(name: &str) -> Vec<u32> {
    name.trim_start_matches([' ', '-', '_'])
        .split('.')
        .map_while(|part| part.split('-').next()?.parse().ok())
        .collect()
}

fn not_found(places: &[(PathBuf, &str)]) -> String {
    let mut text = String::from("no Blender found. Looked in:");
    for (folder, _) in places {
        text += &format!("\n  {}", folder.display());
    }
    text + "\nSay where it is with `ponko blender install --blender <path>`, or write the add-on \
            as a file with `ponko blender install --zip <file>`"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Options, String> {
        Options::parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn options_name_a_blender_or_a_zip() {
        assert_eq!(parse(&["install"]).unwrap(), Options::default());
        let o = parse(&["install", "--blender", "/b"]).unwrap();
        assert_eq!(o.blender, Some(PathBuf::from("/b")));
        assert!(
            parse(&["install", "--zip"])
                .unwrap_err()
                .contains("--zip needs a value")
        );
        assert!(parse(&["install", "--zip", "a", "--blender", "b"]).is_err());
        assert!(
            parse(&["remove"])
                .unwrap_err()
                .contains("no command `ponko blender remove`")
        );
        assert!(parse(&[]).unwrap_err().contains("ponko blender install"));
    }

    #[test]
    fn every_file_of_the_add_on_is_in_the_program() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("blender").join(MODULE);
        let mut there: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n != "__pycache__")
            .collect();
        there.sort();
        assert_eq!(there, FILES.map(|(name, _)| name));
    }

    #[test]
    fn the_newest_blender_comes_first_and_helpers_are_left_out() {
        let temp = Temp::new().unwrap();
        for name in [
            "Blender 3.6",
            "Blender 4.10",
            "Blender 4.5",
            "Blender Launcher",
            "Blenderkit",
        ] {
            std::fs::create_dir_all(temp.0.join(name)).unwrap();
        }
        for name in ["Blender 3.6", "Blender 4.10", "Blender 4.5"] {
            std::fs::write(temp.0.join(name).join("blender.exe"), "").unwrap();
        }
        let names: Vec<String> = found(&[(temp.0.clone(), "Blender")])
            .iter()
            .map(|p| p.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["Blender 4.10", "Blender 4.5", "Blender 3.6"]);
        assert_eq!(version("-4.5.3-linux-x64"), [4, 5, 3]);
        assert!(not_found(&[(temp.0.clone(), "Blender")]).contains("--blender <path>"));
    }

    #[test]
    fn the_zip_holds_the_add_ons_folder() {
        let temp = Temp::new().unwrap();
        let zip = temp.0.join("a.zip");
        write_zip(&zip).unwrap();
        let files = crate::package::archive::unzip(&std::fs::read(&zip).unwrap()).unwrap();
        assert!(files.iter().any(|f| f.name == "ponko_properties/__init__.py"));
    }

    #[test]
    fn what_blender_printed_says_where_it_went() {
        let printed = "Blender 5.0.1\nponko-installed\t5.0.1\t/x/ponko_properties\n";
        assert_eq!(installed(printed), Some(("5.0.1", "/x/ponko_properties")));
        assert_eq!(installed("Traceback"), None);
    }
}
