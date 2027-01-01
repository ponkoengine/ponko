//! Shader cooking: WGSL files checked the way the engine compiles them.
//!
//! A game's shader file is a part: the engine puts its own code (bindings,
//! types, helpers) before it and its entry points after it, and the result
//! is what the GPU compiles. [`validate`] does the same with naga, the WGSL
//! compiler the engine uses, and reports an error at the line of the game's
//! file. The engine's parts are in `shaders/` next to this file: the engine's
//! test `cook_shader_parts_match_the_engine` writes them from the engine's
//! own composition, and fails when they are out of date.
//!
//! Before compiling, [`validate`] checks the engine's rules for the kind
//! (a hook's signature, no entry points or bindings of its own) from the
//! engine's own rule table: `shaders/rules.rs` is the engine's
//! `crates/ponko_render/src/render/shader_rules.rs`, kept so by the engine's test
//! `the_cooks_shader_rules_are_the_engines`. So a shader that cooks also
//! loads.
//!
//! The kind comes from the hook the file defines (`vertex`/`surface`: a
//! material, `fragment`: a sprite shader, `sky`, `effect`, `compute` or
//! `update`), or from `cook.json`; a file with its own `@vertex`,
//! `@fragment` or `@compute` entry points is checked on its own.

#![deny(missing_docs)]

use super::ShaderKind;

#[path = "shaders/material_inputs.rs"]
mod material_inputs;
/// The engine's wording of validation errors, by the names in the source
/// (a copy of `crates/ponko_render/src/render/shader_diagnostics/names.rs`).
#[path = "shaders/names.rs"]
#[allow(dead_code, reason = "the cook prints one line per error: no caret labels")]
mod names;
#[path = "shaders/rules.rs"]
mod rules;
/// The values a shader declares (a copy of `crates/ponko_render/src/render/shader_values.rs`).
#[path = "shaders/values.rs"]
#[allow(dead_code, reason = "the cook only checks them")]
mod values;
// What `values` calls the rules' tokens by, as in the engine.
use rules as shader_rules;
// `names` reaches naga through its parent, as in the engine.
use ::naga;

/// Where the engine's mesh prelude goes in a part file.
const PRELUDE: &str = "//@@ponko-mesh-prelude@@\n";
/// Where the game's code goes in a part file.
const GAME: &str = "//@@ponko-game@@\n";

const MESH_PRELUDE: &str = include_str!("shaders/mesh_prelude.wgsl");
const MATERIAL: &str = include_str!("shaders/material.wgsl");
const SPRITE: &str = include_str!("shaders/sprite.wgsl");
const SKY: &str = include_str!("shaders/sky.wgsl");
const EFFECT: &str = include_str!("shaders/effect.wgsl");
/// The engine's `post2d_prelude.wgsl` and `post2d_effect.wgsl`.
const EFFECT2D: &str = include_str!("shaders/effect2d.wgsl");
const COMPUTE: &str = include_str!("shaders/compute.wgsl");
const COMPUTE_UPDATE: &str = include_str!("shaders/compute_update.wgsl");

/// The pass-through hooks the engine adds to a material without them.
const DEFAULT_VERTEX: &str = "fn vertex(v: Vertex) -> Vertex { return v; }\n";
const DEFAULT_SURFACE: &str = "fn surface(s: Surface) -> Surface { return s; }\n";
const DEFAULT_DRAWN_POSITION: &str = "fn ponko_drawn_position(v: Vertex) -> vec3<f32> { return v.position; }\n";

/// The code before and after the game's in a part file.
fn split(part: &str) -> (String, &str) {
    let (before, after) = part.split_once(GAME).expect("a part file has the game's marker");
    (before.replace(PRELUDE, MESH_PRELUDE), after)
}

/// `source` without its comments (block comments nest, as in WGSL), with
/// each comment replaced by a space.
fn without_comments(source: &str) -> String {
    let s = source.as_bytes();
    let mut out = String::with_capacity(source.len());
    let mut i = 0;
    while i < s.len() {
        if s[i..].starts_with(b"//") {
            while i < s.len() && s[i] != b'\n' {
                i += 1;
            }
            out.push(' ');
        } else if s[i..].starts_with(b"/*") {
            let mut depth = 0;
            while i < s.len() {
                if s[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if s[i..].starts_with(b"*/") {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            out.push(' ');
        } else {
            let end = source[i..].find(['/']).map_or(s.len(), |n| i + n.max(1));
            out.push_str(&source[i..end]);
            i = end;
        }
    }
    out
}

/// Whether `code` (comments removed) defines function `name`.
fn defines(code: &str, name: &str) -> bool {
    let words: Vec<&str> = code
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '('))
        .filter(|w| !w.is_empty())
        .collect();
    words
        .windows(2)
        .any(|w| w[0] == "fn" && (w[1] == name || w[1].strip_prefix(name).is_some_and(|r| r.starts_with('('))))
}

/// The kind of a shader file, from the hooks it defines; `None` when it
/// defines none.
pub fn kind_of(source: &str) -> Option<ShaderKind> {
    let code = without_comments(source);
    if ["@vertex", "@fragment", "@compute"].iter().any(|e| code.contains(e)) {
        return Some(ShaderKind::Module);
    }
    if defines(&code, "vertex") || defines(&code, "surface") {
        Some(ShaderKind::Material)
    } else if defines(&code, "fragment") {
        Some(ShaderKind::Sprite)
    } else if defines(&code, "sky") {
        Some(ShaderKind::Sky)
    } else if defines(&code, "effect") {
        // One of a 2D game gives back the opacity too.
        let head = code.split("fn effect").nth(1).and_then(|rest| rest.split('{').next());
        let gives = head.and_then(|head| head.rsplit("->").next());
        Some(if gives.is_some_and(|gives| gives.contains("vec4")) {
            ShaderKind::Effect2d
        } else {
            ShaderKind::Effect
        })
    } else if defines(&code, "compute") || defines(&code, "update") {
        Some(ShaderKind::Compute)
    } else {
        None
    }
}

/// The whole module the engine compiles for a game's `user` code of
/// `kind`, and the byte offset where the game's code starts in it.
pub fn compose(kind: ShaderKind, user: &str) -> (String, usize) {
    let code = without_comments(user);
    let part = match kind {
        ShaderKind::Material => MATERIAL,
        ShaderKind::Sprite => SPRITE,
        ShaderKind::Sky => SKY,
        ShaderKind::Effect => EFFECT,
        ShaderKind::Effect2d => EFFECT2D,
        ShaderKind::Compute if defines(&code, "update") => COMPUTE_UPDATE,
        ShaderKind::Compute => COMPUTE,
        ShaderKind::Module | ShaderKind::Keep => return (user.to_string(), 0),
    };
    let (mut before, after) = split(part);
    let mut after = after.to_string();
    if kind == ShaderKind::Material {
        let inputs = material_inputs::MaterialInputMode::of(user);
        let marker = material_inputs::MATERIAL_USER_MARKER;
        if let Some(prelude) = before.strip_suffix(marker) {
            before.truncate(prelude.len());
            before.push_str(inputs.uniforms());
            before.push_str(inputs.textures());
            before.push_str(marker);
        }
        if defines(&code, "vertex") {
            after = after.replacen(DEFAULT_VERTEX, "", 1);
        }
        if defines(&code, "surface") {
            after = after.replacen(DEFAULT_SURFACE, "", 1);
        }
        if defines(&code, "ponko_drawn_position") {
            after = after.replacen(DEFAULT_DRAWN_POSITION, "", 1);
        }
    }
    let names = values::image_names(user);
    let [before, user, after] = [before, user.to_string(), after].map(|part| values::renamed(part, &names));
    let start = before.len();
    (format!("{before}{user}\n{after}"), start)
}

/// Where byte `at` of the composed module is, as `name:line:column` of the
/// game's file, or `None` in the engine's code.
fn at_line(name: &str, user: &str, start: usize, at: usize) -> Option<String> {
    let offset = at.checked_sub(start).filter(|&o| o <= user.len())?;
    let before = &user[..offset];
    let line = before.matches('\n').count() + 1;
    let column = offset - before.rfind('\n').map_or(0, |n| n + 1) + 1;
    Some(format!("{name}:{line}:{column}"))
}

/// Checks a shader file as the engine compiles it; returns its kind.
pub fn validate(name: &str, source: &str, kind: Option<ShaderKind>) -> Result<ShaderKind, String> {
    let kind = match kind.or_else(|| kind_of(source)) {
        Some(kind) => kind,
        None => {
            return Err(format!(
                "{name}: defines no shader hook (vertex, surface, fragment, sky, effect, compute or update) \
                 and no entry point; say its kind in cook.json (\"shader\": \"material\", ...) or \"keep\""
            ));
        }
    };
    if let Some((range, message)) = rules::check(kind.name(), source) {
        let place = at_line(name, source, 0, range.start).unwrap_or_else(|| name.to_string());
        return Err(format!("{place}: {message}"));
    }
    if let Some((range, message)) = rules::missing_parentheses(source) {
        let place = at_line(name, source, 0, range.start).unwrap_or_else(|| name.to_string());
        return Err(format!("{place}: {message}"));
    }
    let place = match kind {
        ShaderKind::Material => Some(&values::MESH),
        ShaderKind::Sprite => Some(&values::SPRITE),
        ShaderKind::Effect => Some(&values::EFFECT),
        ShaderKind::Effect2d => Some(&values::EFFECT2D),
        _ => None,
    };
    let expanded = place.map(|place| values::expanded(source, place)).transpose();
    let source = &*expanded
        .map_err(|(range, message)| {
            let place = at_line(name, source, 0, range.start).unwrap_or_else(|| name.to_string());
            format!("{place}: {message}")
        })?
        .unwrap_or(source.into());
    let (composed, start) = compose(kind, source);
    let place = |at: Option<usize>| match at.and_then(|at| at_line(name, source, start, at)) {
        Some(place) => place,
        None => format!("{name} (as a {} shader, in the engine's code around it)", kind.name()),
    };
    let module = match naga::front::wgsl::parse_str(&composed) {
        Ok(module) => module,
        Err(e) => {
            let at = e.labels().next().and_then(|(span, _)| span.to_range()).map(|r| r.start);
            return Err(format!("{}: {}", place(at), e.message()));
        }
    };
    // Sprite shaders run on every GPU the engine supports, WebGL2
    // included, as the engine checks them.
    let capabilities = if kind == ShaderKind::Sprite {
        naga::valid::Capabilities::empty()
    } else {
        naga::valid::Capabilities::all()
    };
    if let Err(e) = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), capabilities).validate(&module) {
        // Types, functions and expressions by their names in the source,
        // not naga's IR handles.
        let message = names::Names::new(&module, &composed, e.as_inner()).message(e.as_inner());
        let at = e
            .spans()
            .filter_map(|(span, _)| span.to_range())
            .min_by_key(|r| r.len())
            .map(|r| r.start);
        return Err(format!("{}: {message}", place(at)));
    }
    Ok(kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_shader(name: &str) -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/shaders")
            .join(name);
        std::fs::read_to_string(path).unwrap()
    }

    /// The engine's test of the same name (`crates/ponko_render/src/render/shader_diagnostics.rs`)
    /// reads the same files: both accept `accept-*` and reject `reject-*`.
    #[test]
    fn engine_and_cook_judge_material_input_shaders_alike() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/shaders/material-inputs");
        let mut checked = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "wgsl") {
                continue;
            }
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let verdict = validate(&name, &std::fs::read_to_string(&path).unwrap(), None);
            assert_eq!(
                verdict.is_ok(),
                name.starts_with("accept-"),
                "{name}: the cook says {verdict:?}"
            );
            checked += 1;
        }
        assert!(checked >= 8, "the corpus is in {}", dir.display());
    }

    #[test]
    fn a_screen_effect_of_a_2d_game_is_checked_as_one() {
        let source = repo_shader("shock.wgsl");
        assert_eq!(validate("shock.wgsl", &source, None), Ok(ShaderKind::Effect2d));
    }

    /// The part file is the engine's two, with the game's code between.
    #[test]
    fn the_2d_effect_is_the_engines() {
        let read = |name: &str| {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../ponko_render/src/render")
                .join(name);
            std::fs::read_to_string(path).unwrap()
        };
        let engine = [read("post2d_prelude.wgsl"), GAME.into(), read("post2d_effect.wgsl")].concat();
        assert!(
            engine == EFFECT2D,
            "copy post2d_prelude.wgsl and post2d_effect.wgsl to effect2d.wgsl"
        );
    }

    #[test]
    fn cook_validates_extended_material_inputs() {
        let source = "
            // ponko: material inputs + textures
            fn surface(s: Surface) -> Surface {
                var out = s;
                out.albedo = (custom_extra[11] + custom_globals[15]
                    + textureLoad(custom_texture2, vec2i(0), 0)
                    + textureLoad(custom_texture3, vec2i(0), 0)
                    + textureLoad(custom_array3, vec2i(0), 0, 0)).rgb;
                return out;
            }
        ";
        assert_eq!(validate("extended.wgsl", source, None), Ok(ShaderKind::Material));
        let without_opt_in = source.replace("// ponko: material inputs + textures", "");
        assert!(validate("extended.wgsl", &without_opt_in, None).is_err());
    }

    #[test]
    fn the_engines_example_shaders_validate_as_their_kind() {
        for (file, kind) in [
            ("water.wgsl", ShaderKind::Material),
            ("wind.wgsl", ShaderKind::Material),
            ("sprite_outline.wgsl", ShaderKind::Sprite),
            ("sprite_dissolve.wgsl", ShaderKind::Sprite),
            ("stylized_sky.wgsl", ShaderKind::Sky),
        ] {
            assert_eq!(validate(file, &repo_shader(file), None), Ok(kind), "{file}");
        }
    }

    #[test]
    fn declared_values_cook_and_wrong_ones_say_their_line() {
        let source = "// fine\nvar<private> width: f32 = 0.3; // value 0 to 1\nvar foam: texture_2d<f32>; // value\n\
                      fn surface(value: Surface) -> Surface { var s = value; s.albedo *= sample(foam, s.uv).rgb * width; return s; }";
        assert_eq!(validate("v.wgsl", source, None), Ok(ShaderKind::Material));
        let err = validate("v.wgsl", &source.replace("0 to 1", "1 to 0"), None).unwrap_err();
        assert!(err.starts_with("v.wgsl:2:1: "), "{err}");
    }

    #[test]
    fn every_kind_validates_a_minimal_hook() {
        for (source, kind) in [
            ("fn surface(s: Surface) -> Surface { return s; }", ShaderKind::Material),
            (
                "fn fragment(p: SpritePixel) -> vec4<f32> { return p.color; }",
                ShaderKind::Sprite,
            ),
            ("fn sky(dir: vec3<f32>) -> vec3<f32> { return dir; }", ShaderKind::Sky),
            (
                "fn effect(p: Pixel) -> vec3<f32> { return p.color.rgb; }",
                ShaderKind::Effect,
            ),
            ("@compute @workgroup_size(1) fn main() {}", ShaderKind::Module),
        ] {
            assert_eq!(validate("s.wgsl", source, None), Ok(kind), "{source}");
        }
    }

    #[test]
    fn an_error_points_at_the_line_of_the_games_file() {
        let source = "// a material\nfn surface(s: Surface) -> Surface {\n    return s.missing;\n}\n";
        let err = validate("bad.wgsl", source, None).unwrap_err();
        assert!(err.starts_with("bad.wgsl:3:"), "{err}");
        let err = validate("typo.wgsl", "fn surface(s: Surface) -> Surface { return s }", None).unwrap_err();
        assert!(err.starts_with("typo.wgsl:1:"), "{err}");
    }

    #[test]
    fn a_type_error_names_the_types_as_the_engine_does() {
        let source = "fn fragment(p: SpritePixel) -> vec4<f32> {\n    let glow = material.params[0].x;\n    return mix(p.color.rgb, vec3<f32>(1.0), glow);\n}\n";
        let err = validate("glow.wgsl", source, None).unwrap_err();
        assert_eq!(
            err,
            "glow.wgsl:3:12: `fragment` returns `vec3<f32>` but is declared to return `vec4<f32>`"
        );
    }

    #[test]
    fn a_file_without_a_hook_needs_its_kind() {
        let err = validate("lib.wgsl", "const k = 1.0;", None).unwrap_err();
        assert!(err.contains("cook.json"), "{err}");
        assert_eq!(
            validate(
                "lib.wgsl",
                "fn helper() -> f32 { return 1.0; }",
                Some(ShaderKind::Material)
            ),
            Ok(ShaderKind::Material)
        );
    }

    #[test]
    fn the_engines_rules_fail_the_cook_where_the_engine_would_fail_the_load() {
        // Each compiles as WGSL, and the engine refuses it at load.
        for (source, kind, says) in [
            (
                "@group(2) @binding(9) var t: texture_2d<f32>;\nfn surface(s: Surface) -> Surface { return s; }",
                ShaderKind::Material,
                "may not declare bindings",
            ),
            (
                "fn surface(s: Surface, extra: f32) -> Surface { return s; }",
                ShaderKind::Material,
                "wrong signature",
            ),
            (
                "@group(0) @binding(9) var t: texture_2d<f32>;\nfn fragment(p: SpritePixel) -> vec4<f32> { return p.color; }",
                ShaderKind::Sprite,
                "may not declare bindings",
            ),
            (
                "fn sky(d: vec3<f32>) -> vec4<f32> { return vec4<f32>(d, 1.0); }",
                ShaderKind::Sky,
                "wrong signature",
            ),
            (
                "fn helper() -> f32 { return 1.0; }",
                ShaderKind::Sky,
                "needs a `sky` hook",
            ),
        ] {
            let err = validate("s.wgsl", source, Some(kind)).unwrap_err();
            assert!(err.starts_with("s.wgsl:") && err.contains(says), "{err}");
        }
        // The place is the line of the game's file.
        let err = validate(
            "b.wgsl",
            "// fine\n@group(2) @binding(9) var t: texture_2d<f32>;\nfn surface(s: Surface) -> Surface { return s; }",
            None,
        )
        .unwrap_err();
        assert!(err.starts_with("b.wgsl:2:1:"), "{err}");
    }

    /// The engine's part files hold the pass-through hooks [`compose`]
    /// takes out when a game defines its own.
    #[test]
    fn the_material_part_has_each_default_hook_compose_replaces() {
        for hook in [DEFAULT_VERTEX, DEFAULT_SURFACE, DEFAULT_DRAWN_POSITION] {
            assert_eq!(MATERIAL.matches(hook).count(), 1, "{hook}");
        }
    }

    #[test]
    fn a_material_with_its_own_drawn_position_hook_cooks() {
        let source = "fn ponko_drawn_position(v: Vertex) -> vec3<f32> { return v.position * 0.5; }\n\
                      fn surface(s: Surface) -> Surface { return s; }\n";
        assert_eq!(validate("far.wgsl", source, None), Ok(ShaderKind::Material));
    }

    /// The engine's `game_shaders_may_declare_the_names_the_engine_gave_back`,
    /// as the cook checks it: a shader of every kind that declares a helper
    /// of its own under each name the engine had in scope after rc.1 without
    /// its `ponko_` prefix (`terrain_height`, `instance_emissive`,
    /// `tent_below`, `drawn_position`...) cooks.
    #[test]
    fn the_cook_accepts_game_names_the_engine_gave_back() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/shaders/names-renamed-before-0.2.1.txt");
        let names: Vec<String> = std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(String::from)
            .collect();
        assert!(names.iter().any(|n| n == "terrain_height") && names.len() >= 14);
        let helpers: String = names
            .iter()
            .map(|n| format!("fn {n}(x: f32) -> f32 {{ return x * 0.5; }}\n"))
            .collect();
        let sum = names
            .iter()
            .map(|n| format!("{n}(0.1)"))
            .collect::<Vec<_>>()
            .join(" + ");
        for (hook, kind) in [
            (
                format!("fn surface(s: Surface) -> Surface {{ var o = s; o.albedo = vec3<f32>({sum}); return o; }}"),
                ShaderKind::Material,
            ),
            (
                format!("fn fragment(p: SpritePixel) -> vec4<f32> {{ return vec4<f32>({sum}); }}"),
                ShaderKind::Sprite,
            ),
            (
                format!("fn sky(dir: vec3<f32>) -> vec3<f32> {{ return vec3<f32>({sum}); }}"),
                ShaderKind::Sky,
            ),
            (
                format!("fn effect(p: Pixel) -> vec3<f32> {{ return vec3<f32>({sum}); }}"),
                ShaderKind::Effect,
            ),
            (
                format!("fn compute(c: Cell) -> vec4<f32> {{ return vec4<f32>({sum}); }}"),
                ShaderKind::Compute,
            ),
            (
                format!("fn update(i: u32) {{ items[i] = vec4<f32>({sum}); }}"),
                ShaderKind::Compute,
            ),
        ] {
            let source = format!("{helpers}{hook}\n");
            assert_eq!(validate("own.wgsl", &source, None), Ok(kind), "{hook}");
        }
    }

    #[test]
    fn hooks_in_comments_dont_count() {
        assert_eq!(
            kind_of("// fn vertex(v: Vertex)\nfn sky(d: vec3<f32>) -> vec3<f32> { return d; }"),
            Some(ShaderKind::Sky)
        );
        assert_eq!(kind_of("/* fn fragment( /* nested */ */ const a = 1;"), None);
    }

    /// The message of a shader the validator refuses, without its place.
    fn refusal(source: &str) -> String {
        let err = validate("bad.wgsl", source, None).unwrap_err();
        let (place, message) = err.split_once(": ").unwrap();
        assert!(place.starts_with("bad.wgsl:"), "{err}");
        message.to_string()
    }

    const SURFACE: &str = "fn surface(s: Surface) -> Surface { return s; }";

    #[test]
    fn a_wrong_return_value_names_the_returned_and_the_declared_type() {
        let message = refusal(&format!("fn helper() -> f32 {{ return vec2<f32>(1.0); }}\n{SURFACE}"));
        assert_eq!(message, "`helper` returns `vec2<f32>` but is declared to return `f32`");
    }

    #[test]
    fn a_bare_return_names_the_type_the_function_declares() {
        let message = refusal(&format!("fn helper() -> f32 {{ return; }}\n{SURFACE}"));
        assert_eq!(
            message,
            "`helper` is declared to return `f32` but returns without a value"
        );
    }

    #[test]
    fn returning_a_value_without_a_return_type_says_what_to_add() {
        let message = refusal(&format!("fn helper() {{ let x: f32 = 1.0; return x; }}\n{SURFACE}"));
        assert_eq!(
            message,
            "`helper` returns `f32` but declares no return type: add `-> f32` or return nothing"
        );
    }

    #[test]
    fn a_call_with_too_few_arguments_says_how_many_the_function_takes() {
        let source = "fn helper(a: f32, b: f32) -> f32 { return a; }\n\
                      fn surface(s: Surface) -> Surface { let x = helper(1.0); return s; }";
        assert_eq!(refusal(source), "`helper` takes 2 arguments, but the call gives 1");
        let one = "fn helper(a: f32) -> f32 { return a; }\n\
                   fn surface(s: Surface) -> Surface { let x = helper(); return s; }";
        assert_eq!(refusal(one), "`helper` takes 1 argument, but the call gives 0");
    }

    #[test]
    fn an_argument_of_the_wrong_type_names_the_parameter_and_both_types() {
        let source = "fn helper(a: f32) -> f32 { return a; }\n\
                      fn surface(s: Surface) -> Surface { let x = helper(vec2<f32>(1.0)); return s; }";
        assert_eq!(
            refusal(source),
            "argument 1 of `helper` (`vec2<f32>(1.0)`) is `vec2<f32>`, but its parameter `a` is `f32`"
        );
    }

    #[test]
    fn assigning_the_wrong_type_names_the_variable_and_both_types() {
        let source = "fn surface(s: Surface) -> Surface { var x: f32 = 1.0; x = vec2<f32>(1.0); return s; }";
        assert_eq!(refusal(source), "can't assign `vec2<f32>` to `x`, which is `f32`");
    }

    #[test]
    fn writing_to_a_read_only_buffer_names_the_place_written() {
        let source = "@group(0) @binding(0) var<storage, read> b: array<f32>;\n\
                      @compute @workgroup_size(1) fn main() { b[0] = 1.0; }";
        assert_eq!(refusal(source), "`b[0]` can't be written to: it is read-only");
    }

    #[test]
    fn an_if_condition_that_isnt_bool_names_its_type() {
        let source = "fn surface(s: Surface) -> Surface { if 1.0 { } return s; }";
        assert_eq!(refusal(source), "an `if` condition must be `bool`, but `1.0` is `f32`");
    }

    #[test]
    fn adding_vectors_of_different_sizes_suggests_a_swizzle() {
        let source = "fn surface(s: Surface) -> Surface { let v = vec3<f32>(1.0) + vec2<f32>(1.0); return s; }";
        let message = refusal(source);
        assert!(
            message.starts_with("`+` can't combine `vec3<f32>` (`vec3<f32>(1.0)`) and `vec2<f32>` (`vec2<f32>(1.0)`)"),
            "{message}"
        );
        assert!(message.contains("swizzle (`.xy`, `.rgb`)"), "{message}");
    }

    #[test]
    fn a_matrix_times_a_vector_of_the_wrong_size_names_both_operands() {
        let source =
            "fn surface(s: Surface) -> Surface { let m = mat2x2<f32>(1.0, 0.0, 0.0, 1.0) * vec3<f32>(1.0); return s; }";
        let message = refusal(source);
        assert!(message.starts_with("`*` can't combine `mat2x2<f32>`"), "{message}");
        assert!(message.contains("and `vec3<f32>` (`vec3<f32>(1.0)`)"), "{message}");
        // Only vectors of different sizes get the swizzle advice.
        assert!(!message.contains("swizzle"), "{message}");
    }

    #[test]
    fn negating_a_bool_names_the_operand() {
        let source = "fn surface(s: Surface) -> Surface { let a: bool = true; let b = -a; return s; }";
        assert_eq!(refusal(source), "`-` can't take `bool` (`a`)");
    }

    #[test]
    fn a_constant_of_the_wrong_type_is_named_by_the_constant() {
        let message = refusal(&format!("const c: f32 = 1u;\n{SURFACE}"));
        assert_eq!(message, "the type of `c` is expected to be `f32`, but got `u32`");
    }

    #[test]
    fn a_refusal_never_shows_naga_handles() {
        let sources = [
            format!("fn helper() -> f32 {{ return vec2<f32>(1.0); }}\n{SURFACE}"),
            "fn helper(a: f32) -> f32 { return a; }\nfn surface(s: Surface) -> Surface { let x = helper(vec2<f32>(1.0)); return s; }".to_string(),
            "fn surface(s: Surface) -> Surface { var x: f32 = 1.0; x = vec2<f32>(1.0); return s; }".to_string(),
            "fn surface(s: Surface) -> Surface { let m = mat2x2<f32>(1.0, 0.0, 0.0, 1.0) * vec3<f32>(1.0); return s; }".to_string(),
        ];
        for source in sources {
            let message = refusal(&source);
            assert!(!message.contains("Handle") && !message.contains('['), "{message}");
        }
    }
}
