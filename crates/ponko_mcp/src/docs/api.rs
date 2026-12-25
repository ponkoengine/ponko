//! The public items of the engine's Rust sources and of its C++ header, with
//! their documentation. The sources are formatted by rustfmt, so what is in
//! what shows by its indentation, and no parser is needed.

use std::collections::HashMap;
use std::path::Path;

use super::{Part, Passage};

/// What the lines that are indented once belong to.
struct Inside {
    /// The name of the type; `None` for what isn't the public API.
    name: Option<String>,
    /// `enum`, `struct`, `trait`, `impl`.
    kind: &'static str,
}

/// Reads one source file. `aliases` gets the names under which other modules
/// have an item: `UiPanel3D` is `d3::UiPanel`.
pub fn read_rust(file: &Path, text: &str, passages: &mut Vec<Passage>, aliases: &mut HashMap<String, String>) {
    let module = file.file_stem().unwrap_or_default().to_string_lossy();
    let mut inside: Option<Inside> = None;
    let mut docs: Vec<&str> = Vec::new();
    let mut hidden = false;
    let mut lines = text.lines().enumerate().peekable();
    while let Some((i, line)) = lines.next() {
        let bare = line.trim_start();
        let indent = line.len() - bare.len();
        if line.starts_with('}') {
            inside = None;
        }
        if indent > 4 || bare.is_empty() {
            continue;
        }
        if let Some(doc) = bare.strip_prefix("///") {
            docs.push(doc.strip_prefix(' ').unwrap_or(doc));
            continue;
        }
        if bare.starts_with("#[") {
            hidden |= bare.contains("doc(hidden)");
            continue;
        }
        if bare.starts_with("//") || bare.starts_with([')', ']', '}']) {
            continue;
        }
        // At the first line that is an item, or nothing of the kind.
        let docs = std::mem::take(&mut docs);
        let hidden = std::mem::take(&mut hidden);
        if indent == 0 && (bare.starts_with("mod tests") || bare.starts_with("macro_rules!")) {
            inside = None;
            continue;
        }
        if let Some(used) = bare.strip_prefix("pub use ") {
            let mut whole = used.to_string();
            while !whole.contains(';') {
                let Some((_, next)) = lines.next() else { break };
                whole += next.trim();
            }
            if matches!(&*module, "d2" | "d3") {
                read_aliases(&whole, &module, aliases);
            }
            continue;
        }
        let declared = bare.strip_prefix("pub ");
        if indent == 0 {
            if line.starts_with("impl") {
                inside = Some(Inside {
                    name: implemented(line),
                    kind: "impl",
                });
                continue;
            }
            inside = None;
            let Some(item) = declared.and_then(item) else { continue };
            if matches!(item.0, "struct" | "enum" | "trait" | "union") {
                inside = Some(Inside {
                    name: (!hidden).then(|| item.1.clone()),
                    kind: item.0,
                });
            }
            if hidden || item.0 == "mod" && docs.is_empty() {
                continue;
            }
            let signature = signature(line, &mut lines);
            if signature.ends_with(';') {
                inside = None;
            }
            passages.push(passage(Part::Rust, item.1, None, signature, &docs, file, i));
            continue;
        }
        let Some(Inside {
            name: Some(owner),
            kind,
        }) = &inside
        else {
            continue;
        };
        let name = match (*kind, declared) {
            (_, Some(declared)) => match item(declared) {
                Some((_, name)) => Some(name),
                None if *kind == "struct" => declared.split_once(':').map(|(name, _)| name.to_string()),
                None => None,
            },
            ("trait", None) => item(bare).map(|(_, name)| name),
            ("enum", None) => {
                let name: String = bare.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                name.starts_with(char::is_uppercase).then_some(name)
            }
            _ => None,
        };
        let Some(name) = name.filter(|_| !hidden) else { continue };
        let owner = owner.clone();
        let at = format!("{owner}::{name}");
        let signature = signature(line, &mut lines);
        passages.push(passage(Part::Rust, at, Some(owner), signature, &docs, file, i));
    }
}

/// Reads the C++ header.
pub fn read_cpp(file: &Path, text: &str, passages: &mut Vec<Passage>) {
    // How many braces are open where each line begins.
    let mut open = 0_i32;
    let depths: Vec<i32> = text
        .lines()
        .map(|line| {
            let code = line.split("//").next().unwrap_or_default();
            let before = open;
            open += code.matches('{').count() as i32 - code.matches('}').count() as i32;
            before
        })
        .collect();
    // The namespaces around the line, each with the braces open before it.
    let mut spaces: Vec<(&str, i32)> = Vec::new();
    let mut inside: Option<(String, bool)> = None;
    let mut docs: Vec<&str> = Vec::new();
    let mut lines = text.lines().enumerate().peekable();
    while let Some((i, line)) = lines.next() {
        let bare = line.trim_start();
        let indent = line.len() - bare.len();
        if line.starts_with('}') {
            inside = None;
            continue;
        }
        if indent > 4 || bare.is_empty() {
            continue;
        }
        if let Some(doc) = bare.strip_prefix("///") {
            docs.push(doc.strip_prefix(' ').unwrap_or(doc));
            continue;
        }
        let documented = std::mem::take(&mut docs);
        if indent == 0 {
            spaces.retain(|space| space.1 < depths[i]);
            if let Some(name) = bare.strip_prefix("namespace ") {
                if !name.contains(['=', '}']) {
                    spaces.push((name.trim_end_matches([' ', '{']), depths[i]));
                }
                continue;
            }
            // The template line belongs to what follows it.
            if bare.starts_with("template")
                && !bare.contains('(')
                && !bare.contains(" class ")
                && !bare.contains(" struct ")
            {
                docs = documented;
                continue;
            }
            let words: Vec<&str> = bare.split([' ', ':', ';', '<']).filter(|w| !w.is_empty()).collect();
            if let ["struct" | "class", name, ..] = words[..]
                && !bare.ends_with(';')
            {
                inside = Some((name.to_string(), bare.starts_with("struct")));
            }
        }
        if let Some((_, public)) = &mut inside
            && indent <= 4
        {
            match bare {
                "public:" => *public = true,
                "private:" | "protected:" => *public = false,
                _ => {}
            }
        }
        let space: Vec<&str> = spaces.iter().map(|space| space.0).collect();
        if documented.is_empty() || space.contains(&"detail") || indent > 0 && inside.as_ref().is_none_or(|i| !i.1) {
            continue;
        }
        let signature = signature(line, &mut lines);
        let before = signature
            .split(['(', '=', ';', '{'])
            .next()
            .unwrap_or_default()
            .trim_end();
        let name = match inside.as_ref().filter(|_| indent == 0) {
            Some((name, _)) => name.clone(),
            None => before.rsplit([' ', '*', '&']).next().unwrap_or_default().to_string(),
        };
        if name.is_empty() {
            continue;
        }
        let owner = inside.as_ref().filter(|_| indent > 0).map(|(owner, _)| owner.clone());
        let at = match &owner {
            Some(owner) => format!("{}::{owner}::{name}", space.join("::")),
            None => format!("{}::{name}", space.join("::")),
        };
        let owner = owner.map(|owner| format!("{}::{owner}", space.join("::")));
        passages.push(passage(Part::Cpp, at, owner, signature, &documented, file, i));
    }
}

fn passage(
    part: Part,
    at: String,
    owner: Option<String>,
    signature: String,
    docs: &[&str],
    file: &Path,
    line: usize,
) -> Passage {
    // Lines of examples that rustdoc doesn't show either.
    let mut code = false;
    let shown = docs.iter().filter(|line| {
        code ^= line.trim_start().starts_with("```");
        !(code && (**line == "#" || line.starts_with("# ")))
    });
    Passage {
        part,
        title: at.clone(),
        at,
        signature,
        text: shown.copied().collect::<Vec<_>>().join("\n"),
        file: file.to_path_buf(),
        line: line + 1,
        owner,
    }
}

/// The kind and the name of `const unsafe fn name(...)` and the like.
fn item(declaration: &str) -> Option<(&'static str, String)> {
    const KINDS: [&str; 10] = [
        "fn", "struct", "enum", "trait", "type", "const", "static", "union", "mod", "macro",
    ];
    let mut words = declaration.split_whitespace().peekable();
    while let Some(word) = words.next() {
        if matches!(word, "unsafe" | "async" | "extern" | "\"C\"" | "auto") {
            continue;
        }
        if word == "const" && matches!(words.peek(), Some(&"fn" | &"unsafe")) {
            continue;
        }
        let kind = KINDS.into_iter().find(|kind| *kind == word)?;
        let name = words.next()?;
        let name: String = name.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        return (!name.is_empty()).then_some((kind, name));
    }
    None
}

/// The type of an `impl` block; `None` when it is for a trait.
fn implemented(line: &str) -> Option<String> {
    let mut rest = line.strip_prefix("impl")?;
    if rest.starts_with('<') {
        let mut open = 0;
        let end = rest.char_indices().find(|&(i, c)| {
            open += match c {
                '<' => 1,
                '>' if !rest[..i].ends_with('-') => -1,
                _ => 0,
            };
            open == 0
        })?;
        rest = &rest[end.0 + 1..];
    }
    if rest.contains(" for ") {
        return None;
    }
    let path = rest.trim_start().split(['<', ' ', '{']).next()?;
    let name = path.rsplit("::").next()?;
    (!name.is_empty()).then(|| name.to_string())
}

/// A declaration without its body, on one line.
fn signature<'a>(first: &str, lines: &mut std::iter::Peekable<impl Iterator<Item = (usize, &'a str)>>) -> String {
    let mut whole = String::new();
    let mut open = 0_i32;
    let mut line = first.trim();
    // Generics and arguments on lines of their own are a few lines.
    for _ in 0..24 {
        if !whole.is_empty() && !whole.ends_with(['(', '<']) && !line.starts_with([')', '>']) {
            whole.push(' ');
        }
        for (i, c) in line.char_indices() {
            match c {
                '(' | '[' => open += 1,
                ')' | ']' => open -= 1,
                '{' if open == 0 => {
                    whole += line[..i].trim_end();
                    return whole.trim_end().to_string();
                }
                ';' if open == 0 => {
                    whole += &line[..=i];
                    return whole;
                }
                _ => {}
            }
        }
        whole += line;
        // A field or a variant.
        if open == 0 && line.ends_with(',') && !line.starts_with("where") {
            whole.pop();
            return whole;
        }
        match lines.peek() {
            Some((_, next)) if !next.trim().is_empty() && !next.starts_with('}') => {
                line = next.trim();
                lines.next();
            }
            _ => return whole,
        }
    }
    whole
}

/// The `Name as Other` of a `pub use`, in `module`.
fn read_aliases(used: &str, module: &str, aliases: &mut HashMap<String, String>) {
    for one in used.split([',', '{', '}', ';']) {
        if let Some((from, to)) = one.trim().split_once(" as ")
            && let Some(name) = from.rsplit("::").next()
            && to != "_"
        {
            aliases
                .entry(name.to_string())
                .or_insert_with(|| format!("{module}::{to}"));
        }
    }
}
