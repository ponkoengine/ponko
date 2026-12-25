//! Asset names inside files that name others.

/// Resolves `rel` (a path in file `base`) to an asset name: relative to
/// `base`'s folder, with `.` and `..` worked out. Both may use `\\` (Windows)
/// or `/`; the result uses `/`.
///
/// An asset names only other assets: seen from one, `..` stops at the assets
/// folder, and an absolute `rel` (`/x`, `C:/x`) starts there. For a `base`
/// that is an absolute path itself, an absolute `rel` stays as is.
#[must_use]
pub fn beside(base: &str, rel: &str) -> String {
    let rel = rel.replace('\\', "/");
    let base = base.replace('\\', "/");
    let absolute = |path: &str| path.starts_with('/') || drive(path);
    let outside = absolute(&base);
    let (rel, folder) = match (absolute(&rel), outside) {
        (true, false) if drive(&rel) => (&rel[2..], None),
        (true, _) => (rel.as_str(), None),
        // One with its kind before it: `shape:glow`.
        (false, _) if rel.contains(':') => (rel.as_str(), None),
        (false, _) => (rel.as_str(), base.rfind('/').map(|i| &base[..i])),
    };
    let parts = folder.map_or_else(Vec::new, |folder| clean(folder, Vec::new(), true));
    clean(rel, parts, outside).join("/")
}

/// Whether `path` starts with a Windows drive (`C:`).
fn drive(path: &str) -> bool {
    matches!(path.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic())
}

/// The parts of `path` after `parts`, with `.` and `..` worked out. `free`:
/// it may start at the root, or climb out of where it is.
fn clean<'a>(path: &'a str, mut parts: Vec<&'a str>, free: bool) -> Vec<&'a str> {
    for part in path.split('/') {
        match part {
            "." => {}
            "" if !parts.is_empty() || !free => {}
            ".." => match parts.last() {
                // Never above the root or a drive (`C:`).
                Some(p) if p.is_empty() || p.ends_with(':') => {}
                Some(p) if *p != ".." => {
                    parts.pop();
                }
                _ if free => parts.push(".."),
                _ => {}
            },
            p => parts.push(p),
        }
    }
    parts
}

/// Whether `text` could name a file or a server outside of the game.
#[must_use]
pub fn leaves_the_game(text: &str) -> bool {
    let text = text.trim_start();
    let drive = matches!(text.as_bytes(), [letter, b':', rest @ ..]
        if letter.is_ascii_alphabetic() && !rest.first().is_some_and(u8::is_ascii_whitespace));
    text.starts_with(['/', '\\']) || drive || text.contains("://") || text.split(['/', '\\']).any(|part| part == "..")
}

#[cfg(test)]
mod tests {
    use super::beside;

    #[test]
    fn an_asset_names_only_assets() {
        for (base, rel, name) in [
            ("a/b.tmx", "../t.png", "t.png"),
            ("a/b.tmx", "../../../t.png", "t.png"),
            ("a/b.tmx", "/home/t.png", "home/t.png"),
            ("a/b.tmx", r"D:\t.png", "t.png"),
            ("a/b.tmx", "D:t.png", "t.png"),
            ("b.tmx", r"\\server\t.png", "server/t.png"),
            ("b.tmx", "./t.png", "t.png"),
            ("a/b.json", "shape:glow", "shape:glow"),
            ("../a/b.tmx", "../../t.png", "../t.png"),
        ] {
            assert_eq!(beside(base, rel), name, "{rel} in {base}");
        }
    }

    #[test]
    fn a_file_opened_by_its_path_names_what_it_likes() {
        for (base, rel, name) in [
            ("/x/a/b.tmx", "../t.png", "/x/t.png"),
            ("/b.tmx", "../t.png", "/t.png"),
            ("/x/b.tmx", "/y/t.png", "/y/t.png"),
            (r"C:\a\b.tmx", r"D:\t.png", "D:/t.png"),
            (r"C:\b.tmx", "../../t.png", "C:/t.png"),
        ] {
            assert_eq!(beside(base, rel), name, "{rel} in {base}");
        }
    }
}
