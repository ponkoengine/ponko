//! What an editor does to a shader's code to help the person who writes it:
//! finds all its errors instead of the first, keeps a loop without an end
//! from hanging the graphics card, and draws a value as a colour.
//!
//! All of it works on the game's own code, before the engine's parts are
//! put around it.

use std::ops::Range;

use super::shader_rules::tokens;
use super::{ShaderDiagnostic, ShaderKind};

type Token<'s> = (&'s str, Range<usize>);

/// A function of the game's code, by its tokens.
struct Function<'s> {
    name: &'s str,
    /// The token of its name.
    at: usize,
    /// What it gives back, if anything.
    gives: Option<String>,
    /// The tokens of its braces.
    open: usize,
    close: usize,
}

impl Function<'_> {
    /// A `return` that is always right in it.
    fn leaves(&self) -> String {
        match &self.gives {
            Some(kind) => format!("return {kind}();"),
            None => "return;".into(),
        }
    }
}

/// The token of the brace that closes the one at `open`.
fn closed(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0;
    for (i, (token, _)) in tokens.iter().enumerate().skip(open) {
        match *token {
            "{" => depth += 1,
            "}" => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn functions<'s>(source: &str, tokens: &[Token<'s>]) -> Vec<Function<'s>> {
    let mut out = Vec::new();
    for at in 1..tokens.len() {
        if tokens[at - 1].0 != "fn" {
            continue;
        }
        let Some(open) = (at..tokens.len()).find(|&i| tokens[i].0 == "{") else {
            continue;
        };
        let Some(close) = closed(tokens, open) else { continue };
        let arrow = (at..open).find(|&i| tokens[i].0 == "->");
        let gives = arrow.map(|i| source[tokens[i].1.end..tokens[open].1.start].trim().to_string());
        out.push(Function {
            name: tokens[at].0,
            at,
            gives,
            open,
            close,
        });
    }
    out
}

/// The statement around token `at` in a function: its first token and its
/// last, a `;` or the `{` that begins its block.
fn statement(tokens: &[Token], of: &Function, at: usize) -> (usize, usize) {
    let mut first = at;
    while first > of.open + 1 {
        match tokens[first - 1].0 {
            // The parts of a `for (…; …; …)` are one statement with it.
            ";" if in_brackets(tokens, of, first - 1) => {}
            ";" | "{" | "}" => break,
            _ => {}
        }
        first -= 1;
    }
    let mut last = at;
    while last < of.close {
        match tokens[last].0 {
            ";" if in_brackets(tokens, of, last) => {}
            ";" | "{" => break,
            _ => {}
        }
        last += 1;
    }
    (first, last)
}

/// Whether token `at` is between round brackets.
fn in_brackets(tokens: &[Token], of: &Function, at: usize) -> bool {
    let mut depth = 0;
    for (token, _) in &tokens[of.open..at] {
        match *token {
            "(" => depth += 1,
            ")" => depth -= 1,
            _ => {}
        }
    }
    depth > 0
}

/// `source` with `range` made empty but for its lines, and `with` in its place.
fn blanked(source: &str, range: Range<usize>, with: &str) -> String {
    let lines = source[range.clone()].matches('\n').count();
    format!(
        "{}{with}{}{}",
        &source[..range.start],
        "\n".repeat(lines),
        &source[range.end..]
    )
}

/// Every error in shader `source`, the first of each statement, in the order
/// of its lines. `check` finds the first of a whole shader. What is only
/// wrong because of another error isn't among them.
pub(crate) fn all_errors(
    source: &str,
    mut check: impl FnMut(&str) -> Result<(), Box<ShaderDiagnostic>>,
) -> Vec<ShaderDiagnostic> {
    /// Each costs a compilation.
    const MOST: usize = 24;
    let mut found: Vec<ShaderDiagnostic> = Vec::new();
    let mut now = source.to_string();
    // What was declared where an error was, and so isn't there any more.
    let mut lost: Vec<String> = Vec::new();
    for _ in 0..MOST {
        let Err(error) = check(&now) else { break };
        let follows = lost.iter().any(|name| error.message.contains(&format!("`{name}`")));
        let place = error.line.filter(|_| !error.in_engine_code).zip(error.column);
        let known = |d: &ShaderDiagnostic| d.line == error.line && d.message == error.message;
        if found.iter().any(known) {
            break;
        }
        if !follows {
            found.push(*error);
        }
        let Some((line, column)) = place else { break };
        let Some(next) = without_error(&now, line, column, &mut lost) else {
            break;
        };
        now = next;
    }
    found.sort_by_key(|d| (d.in_engine_code, d.line, d.column));
    found
}

/// Where `line` and `column`, both from 1, are in `source`.
fn offset(source: &str, line: u32, column: u32) -> usize {
    let start: usize = source.split_inclusive('\n').take(line as usize - 1).map(str::len).sum();
    let rest = &source[start..];
    let within = rest
        .char_indices()
        .nth(column as usize - 1)
        .map_or(rest.len(), |(i, _)| i);
    start + within
}

/// The code without what is wrong at a place: the statement there, or the
/// whole of a function where that is not enough.
fn without_error(source: &str, line: u32, column: u32, lost: &mut Vec<String>) -> Option<String> {
    let at = offset(source, line, column);
    let tokens = tokens(source);
    let token = tokens.iter().position(|t| t.1.end > at)?;
    let all = functions(source, &tokens);
    let Some(of) = all.iter().find(|f| f.at <= token && token <= f.close) else {
        // Outside: up to its end.
        let first = (0..token)
            .rev()
            .find(|&i| matches!(tokens[i].0, ";" | "}"))
            .map_or(0, |i| i + 1);
        let last = (token..tokens.len()).find(|&i| tokens[i].0 == ";")?;
        lost.extend(names_in(&tokens[first..last]));
        return Some(blanked(source, tokens[first].1.start..tokens[last].1.end, ""));
    };
    let inside = tokens[of.open].1.end..tokens[of.close].1.start;
    let stub = || Some(blanked(source, inside.clone(), &of.leaves()));
    if token <= of.open || token == of.close {
        // An empty one with an error has it in its head.
        return if source[inside.clone()].trim() == of.leaves() {
            None
        } else {
            stub()
        };
    }
    let (first, last) = statement(&tokens, of, token);
    if tokens[last].0 != ";" || first > last {
        return stub();
    }
    let range = tokens[first].1.start..tokens[last].1.end;
    match tokens[first].0 {
        "return" if source[range.clone()] == of.leaves() => None,
        "return" => Some(blanked(source, range, &of.leaves())),
        "let" | "var" | "const" => {
            lost.extend(names_in(&tokens[first..last]));
            Some(blanked(source, range, ""))
        }
        _ => Some(blanked(source, range, "")),
    }
}

/// What a declaration gives a name to: the word before its `:` or `=`.
fn names_in(tokens: &[Token]) -> Option<String> {
    let end = tokens.iter().position(|t| matches!(t.0, ":" | "=" | ";" | "("))?;
    Some(tokens[end.checked_sub(1)?].0.to_string())
}

/// How often the loops of one pixel or corner may go round together.
const TURNS: u32 = 4000;

/// The hook that colours a pixel, and how it draws one in a plain colour.
fn painter(kind: ShaderKind) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match kind {
        ShaderKind::Material => (
            "surface",
            "(value: Surface) -> Surface",
            "var s = value; s.albedo = vec3<f32>(0.0); s.emissive = c; s.alpha = 1.0; s.unlit = true; return s;",
        ),
        ShaderKind::Sprite => (
            "fragment",
            "(value: SpritePixel) -> vec4<f32>",
            "return vec4<f32>(c, value.color.a);",
        ),
        ShaderKind::Effect => ("effect", "(value: Pixel) -> vec3<f32>", "return c;"),
        ShaderKind::Effect2D => ("effect", "(value: Pixel) -> vec4<f32>", "return vec4<f32>(c, 1.0);"),
        _ => return None,
    })
}

/// `source` where `name` is called `ponko_own_…`, and the engine calls
/// `body` instead, which has its result in `own`.
fn wrapped(source: &str, kind: ShaderKind, body: &str) -> Option<String> {
    let (hook, signature, _) = painter(kind)?;
    let tokens = tokens(source);
    let at = tokens.windows(2).position(|t| t[0].0 == "fn" && t[1].0 == hook)? + 1;
    let at = tokens[at].1.clone();
    Some(format!(
        "{}ponko_own_{hook}{}\nfn {hook}{signature} {{ let own = ponko_own_{hook}(value); {body} return own; }}\n",
        &source[..at.start],
        &source[at.end..]
    ))
}

/// `source` whose loops all end, however they were meant: pixels that take
/// too long are pink. The code as it is if it has none.
pub(crate) fn guarded(source: &str, kind: ShaderKind) -> String {
    let tokens = tokens(source);
    let mut out = String::with_capacity(source.len() + 512);
    let mut copied = 0;
    for of in functions(source, &tokens) {
        for i in of.open..of.close {
            if !matches!(tokens[i].0, "for" | "while" | "loop") {
                continue;
            }
            let Some(body) = (i..of.close).find(|&b| tokens[b].0 == "{") else {
                continue;
            };
            let end = tokens[body].1.end;
            out.push_str(&source[copied..end]);
            out.push_str(&format!(
                " ponko_turns += 1u; if ponko_turns > {TURNS}u {{ {} }}",
                of.leaves()
            ));
            copied = end;
        }
    }
    if copied == 0 {
        return source.to_string();
    }
    out.push_str(&source[copied..]);
    out.push_str("\nvar<private> ponko_turns: u32;\n");
    let paint = painter(kind).map_or("", |p| p.2);
    let body = format!("if ponko_turns > {TURNS}u {{ let c = vec3<f32>(1.0, 0.0, 1.0); {paint} }}");
    wrapped(&out, kind, &body).unwrap_or(out)
}

/// A value of a shader drawn as a colour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownValue {
    /// The shader that draws it.
    pub source: String,
    /// What is shown, such as `value.uv`.
    pub name: String,
    /// How to read the colours.
    pub about: &'static str,
}

/// The ways to make a colour of something, by what it is: the first that
/// compiles is right.
const WAYS: [(&str, &str); 5] = [
    ("vec3<f32>(select(0.0, 1.0, X))", "white where it is true"),
    ("vec3<f32>(X)", "0 is black and 1 is white, or red, green and blue"),
    ("vec3<f32>(X, 0.0)", "its x is red and its y is green"),
    ("(X).xyz", "its first three numbers are red, green and blue"),
    ("vec3<f32>(f32(X) * 0.1)", "0 is black and 10 is white"),
];

/// Shader `source` that draws what the word at byte `at` holds, just after
/// it is worked out. `check` says whether a shader compiles.
///
/// # Errors
/// Says why it can't be shown.
pub(crate) fn shown(
    source: &str,
    kind: ShaderKind,
    at: usize,
    check: impl Fn(&str) -> bool,
) -> Result<ShownValue, String> {
    let (_, _, paint) = painter(kind).ok_or("This kind of shader has no pixels to show it on")?;
    let tokens = tokens(source);
    let word = |t: &Token| t.0.starts_with(|c: char| c.is_alphabetic() || c == '_');
    let token = tokens
        .iter()
        .position(|t| t.1.start <= at && at <= t.1.end && word(t))
        .ok_or("Click the name of a value")?;
    let all = functions(source, &tokens);
    let of = all
        .iter()
        .find(|f| f.open < token && token < f.close)
        .ok_or("Click it where it is used in a function")?;
    if matches!(of.name, "vertex" | "ponko_drawn_position") {
        return Err(
            "This is worked out for the corners of the model. Only what is worked out for a pixel can be shown".into(),
        );
    }
    // `value.uv` from its beginning up to the word.
    let mut from = token;
    while from >= 2 && tokens[from - 1].0 == "." && word(&tokens[from - 2]) {
        from -= 2;
    }
    let name = source[tokens[from].1.start..tokens[token].1.end].to_string();
    let (mut first, last) = statement(&tokens, of, token);
    let declares = matches!(tokens[first].0, "let" | "var" | "const") && token < last && {
        let end = (first..last).find(|&i| tokens[i].0 == "=").unwrap_or(last);
        token < end
    };
    let assigns = from == first
        && matches!(tokens.get(token + 1).map(|t| t.0), Some("=" | "+" | "-" | "*" | "/"))
        && tokens[last].0 == ";";
    let place = if tokens[last].0 == "{" && tokens[first].0 == "for" {
        // It may be only there because of the loop.
        tokens[last].1.end
    } else if declares || assigns {
        tokens[last].1.end
    } else {
        // Not between an `if` and its `else`.
        while tokens[first].0 == "else" && first > of.open + 1 {
            let mut depth = 0;
            let mut open = first - 1;
            loop {
                match tokens[open].0 {
                    "}" => depth += 1,
                    "{" => depth -= 1,
                    _ => {}
                }
                if depth == 0 || open <= of.open {
                    break;
                }
                open -= 1;
            }
            first = statement(&tokens, of, open.saturating_sub(1).max(of.open + 1)).0;
        }
        tokens[first].1.start
    };
    let body = format!("let c = select(vec3<f32>(0.02), ponko_shown.rgb, ponko_shown.a > 0.0); {paint}");
    for (way, about) in WAYS {
        let color = way.replace('X', &name);
        let with = format!(
            "{} ponko_shown = vec4<f32>({color}, 1.0); {}\nvar<private> ponko_shown: vec4<f32>;\n",
            &source[..place],
            &source[place..]
        );
        let Some(source) = wrapped(&with, kind, &body) else {
            return Err("There is nothing in it that colors a pixel".into());
        };
        if check(&source) {
            return Ok(ShownValue { source, name, about });
        }
    }
    Err(format!("{name} can't be shown as a color"))
}
