//! Values that shaders declare: read, set by name, kept over a reload.

use ponko::assets::ParamValue;
use ponko::prelude::*;
use ponko::render::{ShaderValues, SpriteMaterialDesc, ValueKind};

const FLASH: &str = "
/// How much it is lit up.
var<private> amount: f32 = 0.25; // value 0 to 1
/// What it lights up in.
var<private> flash: vec3f = vec3f(1.0, 0.5, 0.0); // value color
var<private> on: bool = true; // value
/// Where it lights up.
var mask: texture_2d<f32>; // value

fn fragment(p: SpritePixel) -> vec4<f32> {
    if !on { return p.color; }
    return vec4<f32>(mix(p.color.rgb, flash, amount * sample(mask, p.uv).r), p.color.a);
}";

fn run(test: impl FnOnce(&mut Ctx)) {
    Game::new("t", 1, 1).run_headless_with(0, test);
}

#[test]
fn a_shader_says_its_values_with_range_default_and_help() {
    let values = ShaderValues::read(FLASH).unwrap();
    let amount = values.value("amount").unwrap();
    assert_eq!(
        (amount.kind, amount.range, amount.line, amount.help.as_str()),
        (ValueKind::Number, Some((0.0, 1.0)), 3, "How much it is lit up.")
    );
    assert_eq!(
        values.value("flash").unwrap().default_value(),
        Color::rgb(1.0, 0.5, 0.0).into()
    );
    assert_eq!(values.images[0].name, "mask");
}

#[test]
fn a_material_that_says_nothing_has_the_defaults() {
    run(|ctx| {
        let shader = ctx.gfx.create_sprite_shader("flash", FLASH);
        let material = ctx.gfx.create_sprite_material(SpriteMaterialDesc::new(shader));
        assert_eq!(ctx.gfx.shader_value(material, "amount"), Some(0.25.into()));
        assert_eq!(ctx.gfx.shader_value(material, "on"), Some(true.into()));
    });
}

#[test]
fn values_are_set_by_name_and_zero_is_a_value() {
    run(|ctx| {
        let shader = ctx.gfx.create_sprite_shader("flash", FLASH);
        let material = ctx.gfx.create_sprite_material(SpriteMaterialDesc::new(shader));
        let gfx = &mut ctx.gfx;
        gfx.set_shader_value(material, "amount", 0.0);
        gfx.set_shader_value(material, "on", false);
        gfx.set_shader_value(material, "flash", Color::rgb(0.2, 0.4, 0.6));
        assert_eq!(gfx.shader_value(material, "amount"), Some(0.0.into()));
        assert_eq!(gfx.shader_value(material, "on"), Some(false.into()));
        let Some(ParamValue::Color(c)) = gfx.shader_value(material, "flash") else {
            panic!("it is a colour");
        };
        assert!((c.r - 0.2).abs() < 1e-4 && (c.g - 0.4).abs() < 1e-4 && (c.b - 0.6).abs() < 1e-4);
        let mask = gfx.create_texture(1, 1, &[255; 4]);
        gfx.set_shader_image(material, "mask", Some(mask));
        assert_eq!(gfx.sprite_material_desc(material).unwrap().textures[0], Some(mask));
        // A name it doesn't have, or a value of another kind, changes nothing.
        let before = gfx.sprite_material_desc(material);
        gfx.set_shader_value(material, "ammount", 0.5);
        gfx.set_shader_value(material, "on", 0.5);
        assert_eq!(gfx.sprite_material_desc(material), before);
    });
}

#[test]
fn a_declaration_that_cant_be_read_is_an_error_at_its_line() {
    run(|ctx| {
        for (line, says) in [
            ("var<private> a: mat4x4f = 1.0; // value", "not mat4x4f"),
            ("var<private> a: f32; // value", "something to start with"),
            ("var<private> a: f32 = 1.0; // value 3 to 1", "range of its slider"),
            ("var<private> a: f32 = b * 2.0; // value", "plain numbers"),
        ] {
            let source = format!("// first\n{line}\nfn fragment(p: SpritePixel) -> vec4<f32> {{ return p.color; }}");
            let error = ctx
                .gfx
                .try_create_sprite_shader("bad", &source)
                .unwrap_err()
                .to_string();
            assert!(error.contains("bad:2:1") && error.contains(says), "{error}");
        }
    });
}

// Without a window nothing compiles the code.
#[cfg(feature = "window")]
#[test]
fn an_error_in_the_code_is_where_the_person_wrote_it() {
    run(|ctx| {
        let source = "var<private> a: f32 = 1.0; // value\nfn fragment(p: SpritePixel) -> vec4<f32> { return b; }";
        let error = ctx.gfx.try_create_sprite_shader("bad", source).unwrap_err().to_string();
        assert!(error.contains("bad:2:51"), "{error}");
        assert!(!error.contains("ponko_values"), "{error}");
    });
}

#[test]
fn seventeen_numbers_have_no_room() {
    let four = |n: usize| format!("var<private> v{n}: vec4f = vec4f(0.0); // value\n");
    let mut source: String = (0..4).map(four).collect();
    assert!(ShaderValues::read(&source).is_ok());
    source.push_str("var<private> last: f32 = 0.0; // value\n");
    assert!(
        ShaderValues::read(&source)
            .unwrap_err()
            .1
            .contains("no room for `last`")
    );
}

#[cfg(feature = "3d")]
#[test]
fn models_and_screen_effects_have_values_too() {
    run(|ctx| {
        let shader = ctx.gfx.create_shader(
            "sea",
            "var<private> foam_width: f32 = 0.3; // value 0 to 1
             fn surface(value: Surface) -> Surface { var s = value; s.roughness = foam_width; return s; }",
        );
        let material = ponko::render::MaterialDesc::default().with_shader(shader);
        let material = ctx.gfx.create_material(material);
        ctx.gfx.set_shader_value(material, "foam_width", 0.7);
        assert_eq!(ctx.gfx.shader_value(material, "foam_width"), Some(0.7.into()));
        let effect = ctx.gfx.create_effect(
            "grey",
            "var<private> grey: f32 = 1.0; // value 0 to 1
             fn effect(p: Pixel) -> vec3<f32> { return mix(p.color, vec3f(p.color.g), grey); }",
        );
        assert_eq!(ctx.gfx.shader_values(effect).values.len(), 1);
    });
}
