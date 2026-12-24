//! Shaders: small programs that colour what is drawn. The page of one
//! (`page.rs`) has its code (`code.rs`) with what is wrong beside its line
//! (`check.rs`), what it looks like (`preview.rs`), and the values it
//! declares as sliders (`values.rs`). A new one begins with one of those in
//! `ready/`.

mod check;
mod code;
pub mod material;
mod page;
mod preview;
pub use preview::base64;
mod ready;
pub mod values;
mod words;

use ponko::render::{ShaderKind, ShaderValues};
use serde_json::json;

use crate::editor::Editor;
use crate::panels::files::{FileAction, NewFile};
use crate::project::AssetKind;
use crate::{icons, live, materials};

inventory::submit! {
    NewFile {
        name: "Shader",
        kind: Some(AssetKind::Shader),
        icon: icons::SPARKLE,
        order: 23,
        file: "shader",
        ending: ".wgsl",
        opens: true,
        make: |_, _| vec![("", Vec::new())],
    }
}

inventory::submit! {
    FileAction {
        name: "Make a Material",
        icon: icons::PALETTE,
        fits: |kinds| kinds == [AssetKind::Shader],
        run: |editor, names| make_material(editor, &names[0]),
    }
}

/// What shader `name` declares, as its file is now.
pub fn declared(editor: &Editor, name: &str) -> ShaderValues {
    let file = editor.project.as_ref().map(|p| p.file(name));
    let text = file.and_then(|file| String::from_utf8(live::read(&file).ok()?).ok());
    text.and_then(|text| ShaderValues::read(&text).ok()).unwrap_or_default()
}

/// `source` with a space for each comment.
fn without_comments(source: &str) -> String {
    let lines = source.lines().map(|line| line.split("//").next().unwrap_or(""));
    lines.collect::<Vec<_>>().join("\n")
}

/// What the shader is for, by the function it has: `None` if nothing here
/// calls it.
pub fn kind_of(source: &str) -> Option<ShaderKind> {
    let code = without_comments(source);
    if code.contains("@vertex") || code.contains("@fragment") || code.contains("@compute") {
        return None;
    }
    // What stands between the name of a function and its brace.
    let head = |name: &str| {
        code.match_indices("fn ").find_map(|(at, _)| {
            let rest = code[at + 3..].trim_start().strip_prefix(name)?.trim_start();
            let rest = rest.strip_prefix('(')?;
            Some(rest.split('{').next().unwrap_or(rest).to_string())
        })
    };
    if head("surface").is_some() || head("vertex").is_some() {
        Some(ShaderKind::Material)
    } else if head("fragment").is_some() {
        Some(ShaderKind::Sprite)
    } else if head("sky").is_some() {
        Some(ShaderKind::Sky)
    } else if let Some(head) = head("effect") {
        // One over a 2D world gives back the opacity too.
        let gives = head.rsplit("->").next().unwrap_or("");
        Some(if gives.contains("vec4") {
            ShaderKind::Effect2D
        } else {
            ShaderKind::Effect
        })
    } else if head("compute").is_some() || head("update").is_some() {
        Some(ShaderKind::Compute)
    } else {
        None
    }
}

/// Makes a material with shader `name` beside it, and opens it.
pub fn make_material(editor: &mut Editor, name: &str) {
    let source = editor
        .sheet(name)
        .map(|sheet| sheet.value().as_str().unwrap_or("").to_string());
    let source = source.unwrap_or_default();
    match kind_of(&source) {
        Some(ShaderKind::Material | ShaderKind::Sprite) => {}
        Some(ShaderKind::Effect | ShaderKind::Effect2D) => {
            let text =
                "This one works on the whole picture, so no material can have it. Copy the Code to Use It instead";
            editor.toast(crate::log::Level::Info, text);
            return;
        }
        _ => {
            editor.toast(crate::log::Level::Info, "There is no code for a material in it yet");
            return;
        }
    }
    let mut keys = json!({});
    if kind_of(&source) == Some(ShaderKind::Material) && preview::blend(&source) != "opaque" {
        keys["blend"] = preview::blend(&source).into();
    }
    materials::with_shader(editor, name, keys);
}

/// How a game runs shader `name`, in its code.
fn usage(name: &str, kind: Option<ShaderKind>) -> String {
    match kind {
        Some(ShaderKind::Effect) => {
            format!(
                "let effect = ctx.gfx.load_effect(\"{name}\");\nctx.scene3d.passes.effects.push(d3::ScreenEffect::new(effect));"
            )
        }
        Some(ShaderKind::Effect2D) => {
            format!(
                "let effect = ctx.gfx.load_effect2d(\"{name}\");\nctx.gfx.post2d.effects.push(d2::ScreenEffect::new(effect));"
            )
        }
        Some(ShaderKind::Sky) => {
            format!("ctx.scene3d.sky.shader = Some(ctx.gfx.load_sky_shader(\"{name}\"));")
        }
        Some(ShaderKind::Sprite) => {
            format!(
                "let shader = ctx.gfx.load_sprite_shader(\"{name}\");\nlet material = ctx.gfx.create_sprite_material(ponko::render::SpriteMaterialDesc::new(shader));"
            )
        }
        Some(ShaderKind::Compute) => format!("let compute = ctx.gfx.load_compute(\"{name}\");"),
        _ => {
            format!(
                "let shader = ctx.gfx.load_shader(\"{name}\");\nlet material = ctx.gfx.create_material(ponko::render::MaterialDesc {{ shader: Some(shader), ..Default::default() }});"
            )
        }
    }
}

/// Whether it does something again and again.
fn has_loop(source: &str) -> bool {
    let code = without_comments(source);
    let mut words = code.split(|c: char| !c.is_alphanumeric() && c != '_');
    words.any(|word| matches!(word, "loop" | "while" | "for"))
}

/// What some players won't see of it, if there is something.
fn elsewhere(source: &str, kind: Option<ShaderKind>) -> Option<&'static str> {
    let code = without_comments(source);
    if kind == Some(ShaderKind::Compute) {
        Some("Browsers without WebGPU and older phones can't run this kind of shader: it does nothing there.")
    } else if code.contains("textureGather") {
        Some("Browsers without WebGPU don't have textureGather: use sample there.")
    } else if code.contains("var<storage") || code.contains("texture_storage") {
        Some("Browsers without WebGPU can't write or read storage in such a shader.")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shader_says_by_its_function_what_it_is_for() {
        assert_eq!(
            kind_of("fn surface(s: Surface) -> Surface { return s; }"),
            Some(ShaderKind::Material)
        );
        assert_eq!(
            kind_of("fn effect(p: Pixel) -> vec3f { return p.color; }"),
            Some(ShaderKind::Effect)
        );
        assert_eq!(
            kind_of("fn effect(p: Pixel) -> vec4f { return p.color; }"),
            Some(ShaderKind::Effect2D)
        );
        assert_eq!(kind_of("// fn surface(\nfn surfaces() {}"), None);
    }
}
