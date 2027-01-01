//! The names the engine puts in scope of a game's WGSL.
//!
//! A game's shader is composed with the engine's code (bindings, types,
//! helpers, entry points) into one module, and WGSL has one namespace for
//! the whole module: a function, variable, struct, constant or alias the
//! engine declares is a name the game's code can't declare too. So a name
//! the engine adds there can make a game's shader that compiled stop
//! compiling ("redefinition of `name`").
//!
//! The engine reserves the `ponko_` prefix (see "Names the engine
//! reserves" in the guide's custom shader chapter and `STABILITY.md`): it
//! adds only names under it, and a game's shader doesn't use it. This test
//! holds the engine to that: for every kind of game shader, in every
//! variant the engine composes, and in the copy `ponko cook` checks with,
//! each module-scope name of the engine's code is either one that was in
//! scope at v0.2.0-rc.1 (`tests/fixtures/shaders/engine-names-0.2.0-rc.1.txt`,
//! never to grow) or under the prefix.

use std::collections::{BTreeMap, BTreeSet};

use super::crowds::compose_crowd;
#[cfg(test)]
use super::material_input_rules::MaterialInputMode;
use super::shaders::{
    compose_compute, compose_compute_fragment, compose_effect, compose_shader_storage, with_light_shafts,
    with_reflection_spread, with_terrain_height,
};

/// What makes a compute pass's code a buffer pass (`update`) while composing.
const UPDATE_STUB: &str = "\nfn update(i: u32) {}\n";

/// The prefix of every name the engine adds to a game shader's scope.
pub(crate) const RESERVED_PREFIX: &str = "ponko_";

/// What stands for the game's code while composing.
const MARK: &str = "/*@@ponko-game@@*/";

/// The names in scope at v0.2.0-rc.1, by kind of game shader.
const RC1: &str = include_str!("../../../../../tests/fixtures/shaders/engine-names-0.2.0-rc.1.txt");

/// The names `main` had in scope of game shaders after rc.1 without the
/// prefix, renamed under it before a release shipped them (#840).
const RENAMED: &str = include_str!("../../../../../tests/fixtures/shaders/names-renamed-before-0.2.1.txt");

/// The kinds of game shader, as the fixture and [`compositions`] name them.
#[doc(hidden)]
pub const KINDS: [&str; 5] = ["material", "sprite", "sky", "effect", "compute"];

/// Names the engine declares only in a material shader whose first line
/// opts in to more inputs (`// ponko: material inputs`, `... + textures`):
/// a shader that opts in was written against them, and none written
/// before the directive existed has it.
const MATERIAL_INPUTS: &[&str] = &[
    "custom_extra",
    "custom_globals",
    "custom_texture2",
    "custom_texture3",
    "custom_array3",
];

/// The names declared at module scope in WGSL `source` (functions,
/// variables, constants, overrides, structs and aliases), outside braces.
pub(crate) fn declared_names(source: &str) -> BTreeSet<String> {
    let tokens = crate::render::shader_diagnostics::contract_tokens(source);
    let mut names = BTreeSet::new();
    let mut depth = 0usize;
    let mut i = 0;
    while i < tokens.len() {
        match tokens[i].0 {
            "{" => depth += 1,
            "}" => depth = depth.saturating_sub(1),
            "fn" | "struct" | "alias" | "const" | "override" | "var" if depth == 0 => {
                let mut j = i + 1;
                // `var<storage, read>`: skip the address space.
                if tokens[i].0 == "var" && tokens.get(j).is_some_and(|t| t.0 == "<") {
                    while j < tokens.len() && tokens[j].0 != ">" {
                        j += 1;
                    }
                    j += 1;
                }
                if let Some(name) = tokens.get(j) {
                    names.insert(name.0.to_string());
                }
                i = j;
            }
            _ => {}
        }
        i += 1;
    }
    names
}

/// The engine's names in a composition of [`MARK`]: everything but the
/// game's code.
fn engine_names(composed: &str) -> BTreeSet<String> {
    let (before, after) = composed.split_once(MARK).expect("the marker is in the composition");
    let mut names = declared_names(before);
    names.extend(declared_names(after));
    names
}

/// Every composition of a game's shader `user`, by kind: each variant the
/// engine compiles on some device (decals, global illumination, instance
/// storage, the reflections' spread image, the terrain height map and the
/// light shafts' pass on or off; crowds; texture compute passes as fragment
/// passes on WebGL2).
pub(crate) fn compositions(user: &str) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let both = [false, true];
    for decals in both {
        for gi in both {
            for storage in both {
                for spread in both {
                    for (height, shafts) in [(false, false), (false, true), (true, false), (true, true)] {
                        let source = compose_shader_storage(user, decals, gi, storage);
                        let source = with_terrain_height(with_reflection_spread(source, spread), height);
                        out.push(("material", with_light_shafts(source, shafts)));
                    }
                }
            }
            out.push(("material", compose_crowd(user, decals, gi)));
        }
    }
    out.push(("sprite", crate::sprite_material::compose_sprite_shader(user)));
    for height in both {
        out.push(("sky", with_terrain_height(super::compose_sky(user), height)));
        out.push(("effect", with_terrain_height(compose_effect(user), height)));
        out.push(("compute", with_terrain_height(compose_compute(user), height)));
        out.push(("compute", with_terrain_height(compose_compute_fragment(user), height)));
        let update = format!("{user}{UPDATE_STUB}");
        out.push(("compute", with_terrain_height(compose_compute(&update), height)));
    }
    out
}

/// The engine's names in scope of each kind of game shader, in every
/// variant together.
fn engine_names_by_kind() -> BTreeMap<&'static str, BTreeSet<String>> {
    let mut by_kind: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (kind, source) in compositions(MARK) {
        by_kind.entry(kind).or_default().extend(engine_names(&source));
    }
    by_kind
}

/// The cook's part files (`crates/ponko_cli/src/cook/shaders/`), by kind:
/// what `ponko cook` puts around a game's shader.
fn cook_names_by_kind() -> BTreeMap<&'static str, BTreeSet<String>> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/ponko_cli/src/cook/shaders");
    let read = |file: &str| std::fs::read_to_string(dir.join(file)).unwrap();
    let prelude = read("mesh_prelude.wgsl");
    let mut by_kind: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (kind, file) in [
        ("material", "material.wgsl"),
        ("sprite", "sprite.wgsl"),
        ("sky", "sky.wgsl"),
        ("effect", "effect.wgsl"),
        ("compute", "compute.wgsl"),
        ("compute", "compute_update.wgsl"),
    ] {
        let part = read(file).replace("//@@ponko-mesh-prelude@@\n", &prelude);
        let composed = part.replace("//@@ponko-game@@\n", MARK);
        by_kind.entry(kind).or_default().extend(engine_names(&composed));
    }
    by_kind
}

/// The fixture: `[kind]` lines, then one name per line.
fn rc1_names() -> BTreeMap<String, BTreeSet<String>> {
    let mut by_kind: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut kind = None;
    for line in RC1.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(k) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            kind = Some(k.to_string());
            by_kind.entry(k.to_string()).or_default();
        } else {
            let kind = kind.clone().expect("a name under a [kind] line");
            by_kind.entry(kind).or_default().insert(line.to_string());
        }
    }
    by_kind
}

/// The names in `now` that are neither in `rc1` nor reserved.
fn unreserved_additions(now: &BTreeSet<String>, rc1: &BTreeSet<String>) -> Vec<String> {
    now.iter()
        .filter(|n| !rc1.contains(*n) && !n.starts_with(RESERVED_PREFIX))
        .cloned()
        .collect()
}

/// The names a game's shader may declare that the engine had, or has, in
/// scope under another spelling: the ones renamed for #840, and the
/// unprefixed spelling of every name the engine added after rc.1 under the
/// prefix (so a future `ponko_x` is checked with a game's own `x`).
#[doc(hidden)]
pub fn names_games_may_declare() -> BTreeSet<String> {
    let rc1: BTreeSet<String> = rc1_names().into_values().flatten().collect();
    let mut names: BTreeSet<String> = RENAMED
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(String::from)
        .collect();
    for (_, now) in engine_names_by_kind() {
        names.extend(
            now.iter()
                .filter(|n| !rc1.contains(*n))
                .filter_map(|n| n.strip_prefix(RESERVED_PREFIX))
                .filter(|n| !rc1.contains(*n) && !n.is_empty())
                .map(String::from),
        );
    }
    names
}

/// A game's shader of `kind` that declares a function of its own under
/// each of `names` and draws with all of them: its hook makes 0.5 of each
/// name's `x` into the green channel (1 in all, with `x = 2 / n`).
#[doc(hidden)]
pub fn game_shader(kind: &str, names: &BTreeSet<String>) -> String {
    let mut code = String::new();
    for name in names {
        code.push_str(&format!("fn {name}(x: f32) -> f32 {{ return x * 0.5; }}\n"));
    }
    let x = 2.0 / names.len() as f32;
    let sum = names
        .iter()
        .map(|n| format!("{n}({x:?})"))
        .collect::<Vec<_>>()
        .join(" + ");
    let sum = if sum.is_empty() { "1.0".to_string() } else { sum };
    let hook = match kind {
        "material" => format!(
            "fn surface(s: Surface) -> Surface {{ var o = s; o.albedo = vec3<f32>(0.0, {sum}, 0.0); o.emissive = o.albedo; return o; }}"
        ),
        "sprite" => format!("fn fragment(p: SpritePixel) -> vec4<f32> {{ return vec4<f32>(0.0, {sum}, 0.0, 1.0); }}"),
        "sky" => format!("fn sky(dir: vec3<f32>) -> vec3<f32> {{ return vec3<f32>(0.0, {sum}, 0.0); }}"),
        "effect" => format!("fn effect(p: Pixel) -> vec3<f32> {{ return vec3<f32>(0.0, {sum}, 0.0); }}"),
        "compute" => format!("fn compute(c: Cell) -> vec4<f32> {{ return vec4<f32>(0.0, {sum}, 0.0, 1.0); }}"),
        // A buffer compute pass (`update`), checked as a compute pass.
        "update" => format!("fn update(i: u32) {{ items[i] = vec4<f32>(0.0, {sum}, 0.0, 1.0); }}"),
        _ => panic!("no game shader kind {kind}"),
    };
    code.push_str(&hook);
    code.push('\n');
    code
}

/// The issue's case, for every name and kind: a game's shader that
/// declares a helper of its own called `terrain_height`, `instance_emissive`,
/// `tent_below`, `drawn_position`... follows the shader rules and compiles
/// in every variant the engine composes. Before the names were reserved,
/// each one failed with "redefinition of" (or, for `drawn_position`, as a
/// hook with the wrong signature).
#[test]
fn game_shaders_may_declare_the_names_the_engine_gave_back() {
    let names = names_games_may_declare();
    for name in [
        "terrain_height",
        "terrain_normal",
        "instance_emissive",
        "tent_below",
        "drawn_position",
    ] {
        assert!(names.contains(name), "{name} is among the names checked");
    }
    let mut failures = Vec::new();
    for kind in KINDS {
        let user = game_shader(kind, &names);
        if let Some((_, message)) = crate::render::shader_rules::check(kind, &user) {
            failures.push(format!("{kind}: the shader rules reject it: {message}"));
        }
        for (k, source) in compositions(&user) {
            // A texture pass's code composed as a buffer pass too (`update`
            // added) is no shader a game has: buffer passes are below.
            if k != kind || (kind == "compute" && source.contains(UPDATE_STUB)) {
                continue;
            }
            if let Err(e) = super::shaders::check_shader(kind, &source) {
                failures.push(format!("{kind}: {e}"));
            }
        }
    }
    let update = game_shader("update", &names);
    for height in [false, true] {
        let source = with_terrain_height(compose_compute(&update), height);
        if let Err(e) = super::shaders::check_shader("update", &source) {
            failures.push(format!("buffer compute pass: {e}"));
        }
    }
    if failures.is_empty() {
        return; // all of them at once, so each of them too
    }
    // Each name on its own (a compiler stops at the first redefinition, so
    // this names every one that clashes), up to its first failing variant.
    for name in &names {
        let one = BTreeSet::from([name.clone()]);
        for kind in KINDS {
            let user = game_shader(kind, &one);
            let clash = crate::render::shader_rules::check(kind, &user)
                .map(|(_, m)| m)
                .or_else(|| {
                    compositions(&user)
                        .into_iter()
                        .filter(|(k, source)| *k == kind && !source.contains(UPDATE_STUB))
                        .find_map(|(_, source)| super::shaders::check_shader(kind, &source).err())
                });
            if let Some(e) = clash {
                let first = e.lines().find(|l| !l.trim().is_empty()).unwrap_or_default().to_string();
                failures.push(format!("{kind} shader with its own `{name}`: {first}"));
            }
        }
    }
    panic!("{}", failures.join("\n\n"));
}

#[test]
fn the_scanner_finds_every_kind_of_module_scope_declaration() {
    let names = declared_names(
        "@group(0) @binding(1) var<storage, read> a: array<u32>;\n\
         var<private> b: f32 = 1.0;\n@group(1) @binding(0) var c: texture_2d<f32>;\n\
         const d = 1.0; override e: f32 = 2.0; alias f = vec3<f32>;\n\
         struct G { x: f32, }\n/* fn hidden() {} */ // fn hidden2() {}\n\
         fn h(p: f32) -> f32 { var local = p; const inner = 2.0; return local * inner; }",
    );
    let expected: BTreeSet<String> = ["a", "b", "c", "d", "e", "f", "G", "h"].map(String::from).into();
    assert_eq!(names, expected);
}

#[test]
fn the_engine_adds_only_reserved_names_to_game_shaders() {
    let rc1 = rc1_names();
    let mut found = Vec::new();
    for (source, by_kind) in [
        ("the engine", engine_names_by_kind()),
        ("ponko cook", cook_names_by_kind()),
    ] {
        for (kind, names) in &by_kind {
            let before = rc1
                .get(*kind)
                .unwrap_or_else(|| panic!("the fixture has a [{kind}] section"));
            for name in unreserved_additions(names, before) {
                found.push(format!("{source}, {kind} shaders: {name}"));
            }
        }
    }
    assert!(
        found.is_empty(),
        "names the engine put in scope of game shaders since v0.2.0-rc.1 without the reserved \
         `{RESERVED_PREFIX}` prefix: a game shader that declares one of them no longer compiles. \
         Rename them to `{RESERVED_PREFIX}...` (see \"Names the engine reserves\" in book/src/3d-shaders.md):\n{}",
        found.join("\n")
    );
}

#[test]
fn material_input_directives_declare_only_their_documented_names() {
    let legacy = engine_names(&super::shaders::compose_shader(MARK));
    for mode in [MaterialInputMode::Uniforms, MaterialInputMode::Textures] {
        let user = format!("{}\n{MARK}", mode.directive());
        let opted = engine_names(&super::shaders::compose_shader(&user));
        let extra: Vec<&String> = opted.difference(&legacy).collect();
        assert!(!extra.is_empty(), "{mode:?} declares its inputs");
        for name in extra {
            assert!(
                MATERIAL_INPUTS.contains(&name.as_str()) || name.starts_with(RESERVED_PREFIX),
                "{mode:?} declares `{name}`, which isn't one of its documented inputs"
            );
        }
    }
}

#[test]
fn the_engine_and_the_cook_put_the_same_names_in_scope() {
    let engine = engine_names_by_kind();
    let cook = cook_names_by_kind();
    for (kind, names) in &cook {
        let missing: Vec<&String> = names.difference(&engine[kind]).collect();
        assert!(
            missing.is_empty(),
            "{kind}: the cook declares {missing:?} the engine doesn't"
        );
    }
    for (kind, names) in &engine {
        let missing: Vec<&String> = names.difference(&cook[kind]).collect();
        // The engine's device variants (no decal slot, WebGL2's fragment
        // compute, crowds) have stand-ins the cook's one variant doesn't.
        for name in missing {
            assert!(
                rc1_names()[*kind].contains(name) || name.starts_with(RESERVED_PREFIX),
                "{kind}: the engine declares `{name}` only in a variant the cook doesn't check, unreserved"
            );
        }
    }
}

/// `PONKO_PRINT_SHADER_NAMES=1 cargo test -p ponko_render --features gpu-tests --lib shader_namespace_test
/// -- --nocapture` prints every name by kind, in the fixture's format.
#[test]
fn print_engine_names_on_request() {
    if std::env::var_os("PONKO_PRINT_SHADER_NAMES").is_none() {
        return;
    }
    for (kind, names) in engine_names_by_kind() {
        println!("[{kind}]");
        for name in names {
            println!("{name}");
        }
    }
}
