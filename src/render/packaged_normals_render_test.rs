//! A normal map stored in two channels, as packaged games and `ponko
//! textures` have it (BC5; EAC RG11 on phones), draws like its PNG in
//! everything that reads one: models, clear coats, terrain, decals, and
//! sprites and tiles under 2D lights. The negative control is a flat map,
//! which must look different. Skips without a GPU with the formats.
use super::render_test_support::{Image, gpu_with, keep_image};
use crate::prelude::*;
use crate::render::{FrameStatus, MaterialDesc, MeshData, Model, Renderer};
use crate::terrain::TextureKind;

const PNG: &str = "bumps.png";
const BC5: &str = "bumps.ktx2";
#[cfg(feature = "basis-universal")]
const UASTC: &str = "bumps_uastc.ktx2";
const SIZE: (u32, u32) = (128, 128);

/// What draws the normal map.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reader {
    Model,
    ClearCoat,
    Terrain,
    Decal,
    Sprite,
    Tiles,
}

const READERS: [Reader; 6] = [
    Reader::Model,
    Reader::ClearCoat,
    Reader::Terrain,
    Reader::Decal,
    Reader::Sprite,
    Reader::Tiles,
];

/// A game context on a GPU with the texture formats `formats` only.
fn context(formats: wgpu::Features) -> Option<Box<Ctx>> {
    let gpu = gpu_with(|adapter| {
        if !adapter.features().contains(formats) {
            return Err(format!("needs {formats:?}"));
        }
        Ok(wgpu::DeviceDescriptor {
            required_features: formats,
            required_limits: wgpu::Limits {
                max_sampled_textures_per_shader_stage: adapter
                    .limits()
                    .max_sampled_textures_per_shader_stage
                    .clamp(16, 24),
                ..wgpu::Limits::default()
            },
            ..Default::default()
        })
    })?;
    let mut ctx = Box::new(Ctx::new(1.0 / 60.0, vec2(SIZE.0 as f32, SIZE.1 as f32)));
    ctx.audio.headless = true;
    let files = crate::assets::MemorySource::new("fixtures")
        .with(PNG, include_bytes!("../../tests/fixtures/textures/bumps.png"))
        .with(BC5, include_bytes!("../../tests/fixtures/textures/bumps.ktx2"));
    #[cfg(feature = "basis-universal")]
    let files = files.with(UASTC, include_bytes!("../../tests/fixtures/textures/bumps_uastc.ktx2"));
    ctx.assets.add_source(files);
    ctx.gfx.renderer = Some(Renderer::offscreen(gpu, SIZE));
    let scene = &mut ctx.scene3d;
    scene.sky.atmosphere = false;
    scene.post.bloom = 0.0;
    scene.lighting.shadows = false;
    scene.lighting.sun_direction = vec3(-1.0, -0.7, 0.3);
    scene.lighting.sun_intensity = 2.0;
    scene.lighting.ambient_intensity = 0.2;
    scene.camera.position = vec3(0.0, 3.0, 0.01);
    scene.camera.look_at(Vec3::ZERO);
    Some(ctx)
}

/// The normal map at `path` (`None`: a flat one) drawn by `reader`, or
/// `None` where the GPU has no room for that.
fn draw(ctx: &mut Ctx, reader: Reader, path: Option<&str>) -> Option<Image> {
    ctx.world.clear();
    let grey = MaterialDesc::color(Color::rgb(0.6, 0.6, 0.6)).with_roughness(0.9);
    let flat = [128u8, 128, 255, 255].repeat(64 * 64);
    let texture = |ctx: &mut Ctx| match path {
        Some(path) => ctx.gfx.load_texture(path),
        None => ctx.gfx.create_texture(64, 64, &flat),
    };
    let array = |ctx: &mut Ctx| match path {
        Some(path) => ctx.gfx.load_texture_array(&[path, path], TextureKind::Data),
        None => ctx.gfx.create_texture_array(64, 64, &[&flat, &flat], TextureKind::Data),
    };
    let mut tiles = false;
    let mut material = None;
    match reader {
        Reader::Model => material = Some(grey.with_normal_map(Some(texture(ctx)))),
        Reader::ClearCoat => {
            let layers = crate::three::MaterialLayers::default()
                .with_clearcoat(1.0, 0.4)
                .with_clearcoat_normal_map(Some(texture(ctx)));
            material = Some(grey.with_layers(layers));
        }
        Reader::Terrain => {
            let white = vec![200u8; 4 * 4 * 4];
            let ground = ctx
                .gfx
                .create_texture_array(4, 4, &[&white, &white], TextureKind::Color);
            let weights = [255u8, 0, 0, 0].repeat(4 * 4);
            let weights = ctx.gfx.create_texture_array(4, 4, &[&weights], TextureKind::Data);
            let normals = array(ctx);
            let desc = crate::terrain::TerrainMaterialDesc::new(ground, weights, vec2(-2.0, -2.0), vec2(4.0, 4.0))
                .with_normals(Some(normals))
                .with_layer_size([2.0; 8]);
            let terrain = ctx.gfx.create_terrain_material(&desc);
            let mesh = ctx.gfx.create_mesh(&MeshData::plane(4.0), terrain);
            ctx.world.spawn((crate::d3::Transform::default(), Model::new(mesh)));
        }
        Reader::Decal => {
            if !ctx.gfx.supports_decals() {
                return None;
            }
            let normals = array(ctx);
            ctx.gfx.set_decal_textures(Some(normals));
            ctx.world.spawn((
                crate::d3::Transform::at(vec3(0.0, 0.2, 0.0))
                    .rotated(Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2)),
                crate::d3::Decal {
                    size: vec3(2.0, 2.0, 1.0),
                    image: crate::d3::Decal::NO_IMAGE,
                    normal_image: 1,
                    color: Color::rgb(0.6, 0.6, 0.6),
                    ..Default::default()
                },
            ));
            material = Some(grey);
        }
        Reader::Sprite | Reader::Tiles => {
            let sprite = ctx.gfx.create_texture(64, 64, &[255; 64 * 64 * 4]);
            let normals = texture(ctx);
            ctx.gfx.set_normal_map(sprite, Some(normals));
            ctx.world.spawn((
                crate::d2::Transform::at(vec2(10.0, 20.0)),
                crate::light2d::PointLight2D {
                    radius: 200.0,
                    height: 30.0,
                    ..Default::default()
                },
            ));
            if reader == Reader::Sprite {
                ctx.world
                    .spawn((crate::d2::Transform::at(vec2(64.0, 64.0)), Sprite::new(sprite)));
            } else {
                tiles = true;
                let mut map = crate::tilemap::TileMap::new(crate::sheet::SpriteSheet::new(sprite, 32, 32), 2, 2);
                for (i, (x, y)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
                    map.set(x, y, Some(i as u16));
                }
                ctx.world.spawn((crate::d2::Transform::at(vec2(32.0, 32.0)), map));
            }
        }
    }
    if let Some(material) = material {
        let material = ctx.gfx.create_material(material);
        let mesh = ctx.gfx.create_mesh(&MeshData::plane(2.0), material);
        ctx.world.spawn((crate::d3::Transform::default(), Model::new(mesh)));
    }
    let path = std::env::temp_dir().join(format!(
        "ponko-packaged-normals-{}-{:?}.png",
        std::process::id(),
        std::thread::current().id()
    ));
    ctx.gfx.save_screenshot(&path);
    ctx.begin_frame(crate::time::FrameTiming {
        dt: 1.0 / 60.0,
        seconds: 1.0 / 60.0,
        fixed_steps: 1,
        alpha: 0.0,
        game: 1.0 / 60.0,
    });
    if tiles {
        crate::systems::draw_tilemaps(ctx);
    } else {
        crate::ecs::draw_sprites(ctx);
    }
    assert_eq!(ctx.render_frame(), FrameStatus::Offscreen);
    let png = ::image::open(&path).expect("the screenshot was saved").to_rgba8();
    let _ = std::fs::remove_file(&path);
    let image = Image {
        width: png.width(),
        height: png.height(),
        rgba: png.into_raw(),
    };
    keep_image(&image);
    Some(image)
}

/// The mean difference of two images, of 255.
fn apart(a: &Image, b: &Image) -> f32 {
    let sum: u32 = a.rgba.iter().zip(&b.rgba).map(|(a, b)| u32::from(a.abs_diff(*b))).sum();
    sum as f32 / a.rgba.len() as f32
}

/// `file` looks as its PNG does to every reader, on a GPU with `formats`.
fn draws_like_the_png(formats: wgpu::Features, file: &str) {
    let Some(mut ctx) = context(formats) else { return };
    for reader in READERS {
        let Some(png) = draw(&mut ctx, reader, Some(PNG)) else {
            continue;
        };
        let packaged = draw(&mut ctx, reader, Some(file)).unwrap();
        let flat = draw(&mut ctx, reader, None).unwrap();
        let (same, other) = (apart(&png, &packaged), apart(&png, &flat));
        eprintln!("{reader:?}: {file} {same} from the PNG, a flat map {other}");
        assert!(other > 1.0, "{reader:?}: the map shows: {other}");
        assert!(
            same < 0.2 * other,
            "{reader:?}: {same} from the PNG, a flat map {other}"
        );
    }
}

#[test]
fn bc5_normal_maps_draw_like_their_png_in_every_reader() {
    draws_like_the_png(wgpu::Features::TEXTURE_COMPRESSION_BC, BC5);
}

/// A BC5 file on a GPU without BC formats is decoded on the CPU.
#[test]
fn bc5_normal_maps_draw_like_their_png_without_bc_formats() {
    draws_like_the_png(wgpu::Features::empty(), BC5);
}

#[cfg(feature = "basis-universal")]
#[test]
fn uastc_normal_maps_draw_like_their_png_on_every_gpu() {
    let (bc, etc2, astc) = (
        wgpu::Features::TEXTURE_COMPRESSION_BC,
        wgpu::Features::TEXTURE_COMPRESSION_ETC2,
        wgpu::Features::TEXTURE_COMPRESSION_ASTC,
    );
    for formats in [bc, etc2, etc2 | astc, astc, wgpu::Features::empty()] {
        draws_like_the_png(formats, UASTC);
    }
}
