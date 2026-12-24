//! Puts files into the system's trash, from where they can be taken back.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Moves `files` to the trash, all it can.
///
/// # Errors
/// Says what went wrong with the last one that stayed.
pub fn put(files: &[PathBuf]) -> Result<(), String> {
    let mut failed = None;
    for file in files.iter().filter(|f| f.symlink_metadata().is_ok()) {
        if let Err(why) = put_one(file) {
            let name = file.file_name().unwrap_or(file.as_os_str());
            failed = Some(format!("{}: {why}", name.display()));
        }
    }
    failed.map_or(Ok(()), Err)
}

/// Files go to a trash in the editor's own folder: while pictures are made,
/// and in tests, nothing is left in the person's.
pub static ASIDE: AtomicBool = AtomicBool::new(cfg!(test));

/// Moves `file` to the trash.
///
/// # Errors
/// Says why it stayed.
pub fn put_one(file: &Path) -> Result<(), String> {
    if ASIDE.load(Ordering::Relaxed) {
        let folder = crate::settings::folder().ok_or("there is no folder for it")?;
        return put_into(file, &folder.join("Trash"), &now());
    }
    put_in_system(file)
}

#[cfg(target_os = "macos")]
fn put_in_system(file: &Path) -> Result<(), String> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let path = file.to_str().ok_or("its name can't be read")?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|e| e.localizedDescription().to_string())
}

/// Windows has it in .NET. The path goes through the environment, where
/// nothing in it can be taken for a command.
#[cfg(windows)]
fn put_in_system(file: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    const SCRIPT: &str = "$ErrorActionPreference = 'Stop'; \
        Add-Type -AssemblyName Microsoft.VisualBasic; \
        $p = $env:PONKO_TRASH; $f = [Microsoft.VisualBasic.FileIO.FileSystem]; \
        if (Test-Path -LiteralPath $p -PathType Container) \
        { $f::DeleteDirectory($p, 'OnlyErrorDialogs', 'SendToRecycleBin') } \
        else { $f::DeleteFile($p, 'OnlyErrorDialogs', 'SendToRecycleBin') }";
    // `canonicalize` writes them so, and .NET doesn't take it.
    let path = file.to_string_lossy();
    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
    let done = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("PONKO_TRASH", path)
        .creation_flags(NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if done.status.success() && !file.exists() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&done.stderr);
    Err(why.lines().next().unwrap_or("it is still there").to_string())
}

/// The trash of the desktops on Linux: a folder for the files and one that
/// says where they were.
#[cfg(not(any(target_os = "macos", windows)))]
fn put_in_system(file: &Path) -> Result<(), String> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let data = var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local/share")));
    put_into(file, &data.ok_or("there is no home folder")?.join("Trash"), &now())
}

fn now() -> String {
    // The day is all that desktops show; UTC is near enough.
    let seconds = crate::settings::now();
    let (hour, minute, second) = (seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    let [year, month, day] = date(seconds / 86400);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
}

/// The year, month and day so many days after the first of January 1970.
fn date(days: u64) -> [u64; 3] {
    // Years that begin in March end with the leap day.
    let days = days + 719_468;
    let era = days / 146_097;
    let of_era = days % 146_097;
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let part = (5 * of_year + 2) / 153;
    let day = of_year - (153 * part + 2) / 5 + 1;
    let month = if part < 10 { part + 3 } else { part - 9 };
    [era * 400 + year + u64::from(month <= 2), month, day]
}

/// Moves `file` into `trash` as the freedesktop.org specification says.
fn put_into(file: &Path, trash: &Path, now: &str) -> Result<(), String> {
    use std::io::Write;
    let text = |e: std::io::Error| e.to_string();
    let (files, info) = (trash.join("files"), trash.join("info"));
    std::fs::create_dir_all(&files).map_err(text)?;
    std::fs::create_dir_all(&info).map_err(text)?;
    let name = file.file_name().ok_or("it has no name")?.to_string_lossy().into_owned();
    let quoted: String = file
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .map(|&b| match b {
            b'/' | b'.' | b'-' | b'_' | b'~' => char::from(b).to_string(),
            b if b.is_ascii_alphanumeric() => char::from(b).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect();
    for n in 1u32.. {
        let name = if n == 1 { name.clone() } else { format!("{name}.{n}") };
        let note = info.join(format!("{name}.trashinfo"));
        // Whoever makes the note has the name.
        let mut made = match std::fs::File::create_new(&note) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            made => made.map_err(text)?,
        };
        let done = write!(made, "[Trash Info]\nPath={quoted}\nDeletionDate={now}\n")
            .and_then(|()| std::fs::rename(file, files.join(&name)));
        return match done {
            Ok(()) => Ok(()),
            Err(why) => {
                let _ = std::fs::remove_file(&note);
                // Another disk has a trash of its own.
                let other = std::process::Command::new("gio").arg("trash").arg(file).status();
                if other.is_ok_and(|s| s.success()) {
                    Ok(())
                } else {
                    Err(why.to_string())
                }
            }
        };
    }
    Err("the trash is full".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_in_the_trash_says_where_it_was_and_two_of_a_name_both_stay() {
        assert_eq!(
            [date(0), date(11_016), date(20_810)],
            [[1970, 1, 1], [2000, 2, 29], [2026, 12, 23]]
        );
        let root = crate::settings::folder().unwrap().join("trash");
        let _ = std::fs::remove_dir_all(&root);
        let (file, trash) = (root.join("a crab.png"), root.join("Trash"));
        for text in ["one", "two"] {
            crate::settings::write_file(&file, text).unwrap();
            put_into(&file, &trash, "2026-12-23T10:00:00").unwrap();
            assert!(!file.exists());
        }
        let read = |name: &str| std::fs::read_to_string(trash.join(name)).unwrap();
        assert_eq!([read("files/a crab.png"), read("files/a crab.png.2")], ["one", "two"]);
        let note = read("info/a crab.png.2.trashinfo");
        assert!(
            note.contains("/a%20crab.png\nDeletionDate=2026-12-23T10:00:00\n"),
            "{note}"
        );
    }
}
