//! Files as people like to read them in a diff: what fits on a line stays on
//! a line, and numbers keep the digits they were written with.

use serde_json::Value;

/// `value` as text, ending in a newline: as the engine writes its files too.
pub use ponko::reflect::file_text as write;

/// A number as JSON with the digits an `f32` really has: 0.3, not
/// 0.30000001192092896.
pub fn num(value: f32) -> Value {
    // With up to six digits there is only one shortest: thousands that are
    // moved needn't be written out for it.
    let one = match value.abs() {
        size if size < 1e3 => 1e3,
        size if size < 1e4 => 1e2,
        size if size < 1e5 => 1e1,
        _ => 1.0,
    };
    let round = (f64::from(value) * one).round() / one;
    let short = if round as f32 == value && round.abs() < 1e6 {
        round
    } else {
        value.to_string().parse::<f64>().unwrap_or(0.0)
    };
    serde_json::Number::from_f64(short).map_or(Value::from(0.0), Value::Number)
}

/// A list of numbers, as vectors are saved.
pub fn nums(values: &[f32]) -> Value {
    Value::Array(values.iter().copied().map(num).collect())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    /// The files a new game begins with are as the editor writes them, so
    /// that its first save changes what was changed. `PONKO_UPDATE_KITS=1`
    /// writes them all again.
    #[test]
    fn the_files_of_the_kits_come_back_as_they_are() {
        fn visit(folder: &Path, files: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    visit(&path, files);
                } else if path.extension().is_some_and(|e| e == "json") {
                    files.push(path);
                }
            }
        }
        let mut files = Vec::new();
        visit(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../ponko_cli/templates"),
            &mut files,
        );
        let update = std::env::var_os("PONKO_UPDATE_KITS").is_some();
        let (mut levels, mut menus, mut wrong) = (0, 0, Vec::new());
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let value: Value = serde_json::from_str(&text).unwrap();
            let format = value["format"].as_str().unwrap_or_default();
            let saved = match format {
                "ponko-world" | "ponko-prefab" => {
                    levels += 1;
                    crate::document::Document::parse(&text).unwrap().text()
                }
                _ if format.starts_with("ponko-ui") => {
                    menus += 1;
                    write(&value)
                }
                _ => continue,
            };
            if saved == text {
                continue;
            }
            if update {
                std::fs::write(&file, saved).unwrap();
            } else {
                wrong.push(file);
            }
        }
        assert!(levels > 50 && menus > 5, "{levels} levels and prefabs, {menus} menus");
        assert!(wrong.is_empty(), "PONKO_UPDATE_KITS=1 writes these again: {wrong:#?}");
    }

    #[test]
    fn numbers_keep_the_digits_they_have() {
        assert_eq!(num(0.3).to_string(), "0.3");
        assert_eq!(nums(&[1.0, -2.25]).to_string(), "[1.0,-2.25]");
        for i in -4000..4000 {
            for by in [0.001_f32, 0.0137, 0.25, 7.3, 33.33, 1000.1] {
                let v = i as f32 * by;
                assert_eq!(num(v), Value::from(v.to_string().parse::<f64>().unwrap()), "{v}");
            }
        }
    }
}
