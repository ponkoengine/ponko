//! Material files: what a surface looks like, in a file that levels, prefabs
//! and code name.
#![cfg(feature = "3d")]

mod common;

use std::path::PathBuf;

use ponko::assets::MemorySource;
use ponko::d3;
use ponko::prelude::*;
use ponko::reflect::json::{Value, json};
use ponko::render::{Blend, Model, ModelMaterial, ModelMaterials, ModelPart};

const HOUSE: &str = "models/house.glb"; // made of "walls" and "roof"

fn material(keys: &str) -> String {
    format!("{{ \"format\": \"ponko-material\", \"version\": 1, {keys} }}")
}

fn png(color: [u8; 4]) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    let image = image::RgbaImage::from_pixel(4, 4, image::Rgba(color));
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// A game with these files.
fn with_files(files: &[(&str, &str)], check: impl FnOnce(&mut Ctx)) {
    let mut source = MemorySource::new("test").with("materials/stone.png", png([200; 4]));
    for (name, text) in files {
        source = source.with(*name, text.as_bytes());
    }
    Game::new("materials", 1, 1).run_headless_with(0, |ctx| {
        ctx.assets.add_source(source);
        check(ctx);
    });
}

/// Sets component `name` as a level does.
fn set(ctx: &mut Ctx, name: &str, value: &Value) -> Entity {
    ctx.load_scene_assets(&json!({ name: value })).unwrap();
    let e = ctx.world.spawn((d3::Transform::default(),));
    ctx.world.set_json(e, name, value.clone()).unwrap();
    assert_eq!(ctx.world.get_json(e, name).unwrap(), *value, "saved as it was read");
    e
}

#[test]
fn a_file_is_one_material_whoever_names_it() {
    let stone = material(
        r##""base_color": "#ff0000", "base_color_texture": "stone.png", "roughness": 0.25, "tiling": [2, 3], "blend": "cutout""##,
    );
    with_files(&[("materials/stone.json", &stone)], |ctx| {
        let stone = ctx.load_material("materials/stone.json").unwrap();
        assert_eq!(ctx.load_material("materials/stone.json").unwrap(), stone);
        assert!(ctx.material_problems("materials/stone.json").is_empty());
        let desc = ctx.gfx.material_desc(stone.0).unwrap();
        assert_eq!(
            (desc.color, desc.roughness, desc.metallic),
            (Color::rgb(1.0, 0.0, 0.0), 0.25, 0.0)
        );
        assert_eq!(
            (desc.texture_transform.scale, desc.blend),
            (vec2(2.0, 3.0), Blend::Cutout)
        );
        // Named from the material's folder.
        assert_eq!(desc.texture, Some(ctx.gfx.load_texture("materials/stone.png")));

        let floor = set(ctx, "ModelMaterial", &json!({ "file": "materials/stone.json" }));
        assert_eq!(*ctx.world.get::<ModelMaterial>(floor).unwrap(), stone);
    });
}

// ANCHOR: guide
/// A stone cube, and a house with a roof of wet stone.
fn build(ctx: &mut Ctx) -> Result<(), ponko::error::Error> {
    let stone = ctx.load_material("materials/stone.json")?;
    let wet = ctx.load_material("materials/wet_stone.json")?;
    let cube = ctx.gfx.load_mesh("shape:cube");
    let house = ctx.gfx.load_mesh("models/house.glb");
    ctx.world.spawn((d3::Transform::default(), Model::new(cube), stone));
    ctx.world.spawn((
        d3::Transform::at(vec3(4.0, 0.0, 0.0)),
        Model::new(house),
        ModelMaterials::new(&[("roof", wet.0)]),
    ));
    Ok(())
}
// ANCHOR_END: guide

#[test]
fn the_guides_materials_load() {
    Game::new("materials", 1, 1).run_headless_with(0, |ctx| {
        build(ctx).unwrap();
        for file in ["materials/stone.json", "materials/wet_stone.json"] {
            assert!(ctx.material_problems(file).is_empty(), "{file}");
            let material = ctx.load_material(file).unwrap().0;
            let desc = ctx.gfx.material_desc(material).unwrap();
            assert!(desc.texture.is_some() && desc.normal_map.is_some() && desc.orm_map.is_some());
        }
    });
}

#[test]
fn parts_go_by_the_artists_names() {
    with_files(&[("frosted.json", &material(r#""transmission": 0.5"#))], |ctx| {
        let house = ctx.gfx.load_mesh(HOUSE);
        assert_eq!(ctx.gfx.mesh_parts(house), ["walls", "roof"]);
        let parts = json!({ "parts": [
            { "part": 0, "texture": "materials/stone.png" },
            { "part": "roof", "file": "frosted.json" },
        ] });
        let e = set(ctx, "ModelMaterials", &parts);
        ctx.world.insert(e, Model::new(house));
        let frosted = ctx.load_material("frosted.json").unwrap().0;
        let list = ctx.world.get::<ModelMaterials>(e).unwrap().clone();
        assert_eq!(list.get("roof"), Some(frosted));
        assert_eq!((list.get(1), list.get("door")), (None, None));
        let listed: Vec<ModelPart> = list.parts().map(|(part, _)| part).collect();
        assert_eq!(listed, [ModelPart::Number(0), ModelPart::Name("roof".into())]);
        // Whatever the order they are written in.
        let walls = list.get(0).unwrap();
        let other = ModelMaterials::new(&[(ModelPart::from("roof"), frosted), (ModelPart::from(0), walls)]);
        assert_eq!(other, list);
    });
}

#[test]
fn a_missing_image_or_file_is_told_and_the_level_loads() {
    let rusty = material(r#""base_color_texture": "gone.png", "metallic": 1, "metalic": 0, "roughness": 7"#);
    with_files(&[("rusty.json", &rusty)], |ctx| {
        let e = set(ctx, "ModelMaterial", &json!({ "file": "rusty.json" }));
        let desc = ctx
            .gfx
            .material_desc(ctx.world.get::<ModelMaterial>(e).unwrap().0)
            .unwrap();
        assert!(desc.texture.is_some(), "squares, so it is seen");
        assert_eq!((desc.metallic, desc.roughness), (1.0, 1.0), "the rest counts");
        let problems = ctx.material_problems("rusty.json").join("\n");
        for word in ["gone.png", "\"metalic\"", "\"metallic\"", "\"roughness\""] {
            assert!(problems.contains(word), "{word} in {problems}");
        }

        // A level that names a file which isn't there keeps the name.
        set(ctx, "ModelMaterial", &json!({ "file": "no/such.json" }));
        assert!(ctx.material_problems("no/such.json")[0].contains("no/such.json"));
        // Code hears of it.
        assert_eq!(
            ctx.load_material("no/such.json").unwrap_err().kind(),
            ErrorKind::NotFound
        );
        let error = ctx.load_material(HOUSE).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::Decode, "{error}");
    });
}

#[test]
fn a_freed_material_is_loaded_again() {
    with_files(&[("a.json", &material(r#""roughness": 0.5"#))], |ctx| {
        let first = ctx.load_material("a.json").unwrap();
        ctx.gfx.free(first.0);
        let second = ctx.load_material("a.json").unwrap();
        assert_ne!(first, second);
        assert!(ctx.gfx.is_live(second.0));
    });
}

#[test]
fn sprites_have_material_files_too() {
    let glow = material(
        r##""shader": "glow.wgsl", "params": [{ "name": "color", "value": "#ff0000" }, { "name": "speed", "value": 2 }], "shader_textures": ["materials/stone.png"]"##,
    );
    let shader = "fn fragment(p: SpritePixel) -> vec4<f32> { return p.color * material.params[0]; }";
    with_files(&[("glow.json", &glow), ("glow.wgsl", shader)], |ctx| {
        let e = set(ctx, "SpriteMaterial", &json!({ "file": "glow.json" }));
        let made = *ctx.world.get::<ponko::render::SpriteMaterial>(e).unwrap();
        assert_eq!(ctx.load_sprite_material("glow.json").unwrap(), made);
        let desc = ctx.gfx.sprite_material_desc(made).unwrap();
        assert!(ctx.material_problems("glow.json").is_empty());
        assert!(desc.shader.is_some() && desc.textures[0].is_some());
        assert_eq!(desc.params[..2], [vec4(1.0, 0.0, 0.0, 1.0), vec4(2.0, 0.0, 0.0, 0.0)]);
        set(ctx, "SpriteMaterial", &json!({ "file": "no/such.json" }));
    });
}

/// Files on the disk, gone when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("ponko-materials-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> String {
        let file = self.0.join(name);
        std::fs::write(&file, bytes).unwrap();
        file.to_str().unwrap().to_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_change_is_seen_on_everything_that_uses_the_file() {
    let folder = Folder::new("reload");
    let stone = folder.write("stone.json", material(r#""roughness": 0.9, "metallic": 1"#));
    let wet = folder.write(
        "wet.json",
        material(r#""based_on": "stone.json", "roughness": 0.1, "normal_texture": "bumps.png""#),
    );
    let bumps = folder.0.join("bumps.png");
    let (stone_file, wet_name) = (PathBuf::from(stone), wet.clone());
    Game::new("materials", 1, 1)
        .hot_reload(true)
        .headless_frame_duration(common::reload::FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            let wet = ctx.load_material(&wet_name).unwrap().0;
            let desc = ctx.gfx.material_desc(wet).unwrap();
            let problems = ctx.material_problems(&wet_name).to_vec();
            match ctx.time.sim_tick() {
                1 => {
                    assert_eq!((desc.roughness, desc.metallic), (0.1, 1.0));
                    assert!(problems[0].contains("bumps.png"), "{problems:?}");
                    common::reload::rewrite(&stone_file, material(r#""roughness": 0.9, "metallic": 0.5"#));
                }
                // What it is based on.
                2 => {
                    assert_eq!((desc.roughness, desc.metallic), (0.1, 0.5));
                    assert!(ctx.assets.reloaded_files().contains(&wet_name));
                    common::reload::rewrite(&stone_file, "{ half a fi");
                }
                // Half a file is told, and the rest stays.
                3 => {
                    assert_eq!(desc.roughness, 0.1);
                    assert!(problems.iter().any(|p| p.contains("based_on")), "{problems:?}");
                    common::reload::rewrite(&stone_file, material(r#""metallic": 0.2"#));
                    std::fs::write(&bumps, png([128, 128, 255, 255])).unwrap();
                }
                // The image it waited for is there.
                4 => {
                    assert_eq!(desc.metallic, 0.2);
                    assert!(problems.is_empty(), "{problems:?}");
                }
                _ => {}
            }
        })
        .run_headless_with(5, |ctx| {
            ctx.load_material(&wet).unwrap();
        });
}

#[test]
fn a_tool_has_a_material_read_again_where_it_is_used() {
    let folder = Folder::new("again");
    let stone = folder.write("stone.json", material(r#""roughness": 0.9"#));
    let wet = folder.write("wet.json", material(r#""based_on": "stone.json", "metallic": 1"#));
    let sprite = folder.write("glow.json", material(r#""params": [{ "name": "speed", "value": 2 }]"#));
    Game::new("materials", 1, 1)
        .hot_reload(false)
        .run_headless_with(0, |ctx| {
            let made = ctx.load_material(&wet).unwrap().0;
            let glow = ctx.load_sprite_material(&sprite).unwrap();
            folder.write("stone.json", material(r#""roughness": 0.1"#));
            ctx.reload_material(&stone).unwrap();
            let desc = ctx.gfx.material_desc(made).unwrap();
            assert_eq!((desc.roughness, desc.metallic), (0.1, 1.0), "what is based on it too");
            folder.write("stone.json", "{ half a fi");
            assert!(ctx.reload_material(&stone).is_err());
            assert_eq!(ctx.gfx.material_desc(made).unwrap().roughness, 0.1, "as it was");
            folder.write("glow.json", material(r#""params": [{ "name": "speed", "value": 5 }]"#));
            ctx.reload_material(&sprite).unwrap();
            assert_eq!(ctx.gfx.sprite_material_desc(glow).unwrap().params[0].x, 5.0);
        });
}
