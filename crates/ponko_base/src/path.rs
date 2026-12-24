//! Asset names inside files that name others.

/// Resolves `rel` (a path in file `base`) to an asset name: relative to
/// `base`'s folder, with `.` and `..` worked out. Both may use `\\` (Windows)
/// or `/`; the result uses `/`. An absolute `rel` (`/x`, `C:/x`) stays as is.
#[must_use]
pub fn beside(base: &str, rel: &str) -> String {
    let rel = rel.replace('\\', "/");
    let base = base.replace('\\', "/");
    let joined = if rel.starts_with('/') || rel.contains(':') {
        rel
    } else {
        match base.rfind('/') {
            Some(i) => format!("{}/{rel}", &base[..i]),
            None => rel,
        }
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "." => {}
            "" if !parts.is_empty() => {}
            ".." => match parts.last() {
                // Never above the root or a drive (`C:`).
                Some(p) if p.is_empty() || p.ends_with(':') => {}
                Some(p) if *p != ".." => {
                    parts.pop();
                }
                _ => parts.push(".."),
            },
            p => parts.push(p),
        }
    }
    parts.join("/")
}
