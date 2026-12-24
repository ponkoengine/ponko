//! Walls of Tiled and LDtk levels that block light, drawn. Skipped where there
//! is no GPU.
#![cfg(all(feature = "embed", feature = "3d"))]

use ponko::assets::MemorySource;
use ponko::prelude::*;
use ponko::tilemap::LevelOptions;

#[path = "common/picture.rs"]
mod picture;

/// Two tiles of 8 x 8 white pixels: the ground and the wall.
fn tiles() -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    let white = image::RgbaImage::from_pixel(16, 8, image::Rgba([255; 4]));
    white.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// 8 x 3 cells in Tiled: ground, and a wall in column 3 with `tile` said about
/// its tile and `layer` about its layer.
fn tiled(tile: &str, layer: &str) -> String {
    let (ground, wall) = (["1"; 24].join(","), ["0,0,0,2,0,0,0,0"; 3].join(","));
    format!(
        r#"<map orientation="orthogonal" width="8" height="3" tilewidth="8" tileheight="8">
        <tileset firstgid="1" name="t" tilewidth="8" tileheight="8" tilecount="2" columns="2">
        <image source="t.png" width="16" height="8"/><tile id="1" {tile}</tile></tileset>
        <layer name="Ground" width="8" height="3"><data encoding="csv">{ground}</data></layer>
        <layer name="Walls" width="8" height="3">{layer}<data encoding="csv">{wall}</data></layer></map>"#
    )
}

/// The same in LDtk, its wall an IntGrid value called "wall"; with `drawn`
/// there is a tile on it.
fn ldtk(drawn: bool) -> String {
    let grid = ["0,0,0,1,0,0,0,0"; 3].join(",");
    let tile = |x: u32, y: u32, t: u32| format!(r#"{{"px": [{}, {}], "t": {t}, "f": 0}}"#, x * 8, y * 8);
    let ground: Vec<String> = (0..24).map(|i| tile(i % 8, i / 8, 0)).collect();
    let wall: Vec<String> = (0..if drawn { 3 } else { 0 }).map(|y| tile(3, y, 1)).collect();
    let layer = |name: &str, uid: u32, grid: &str, tiles: &[String]| {
        format!(
            r#"{{"__identifier": "{name}", "__type": "IntGrid", "__cWid": 8, "__cHei": 3, "__gridSize": 8,
            "layerDefUid": {uid}, "__tilesetDefUid": 9, "intGridCsv": [{grid}], "autoLayerTiles": [{}]}}"#,
            tiles.join(",")
        )
    };
    format!(
        r#"{{"jsonVersion": "1.5.3", "defs": {{
        "layers": [{{"uid": 1, "tilePivotX": 0, "tilePivotY": 0, "intGridValues": [{{"value": 1, "identifier": "wall"}}]}},
        {{"uid": 2, "tilePivotX": 0, "tilePivotY": 0}}],
        "tilesets": [{{"identifier": "T", "uid": 9, "relPath": "t.png", "tileGridSize": 8, "__cWid": 2, "__cHei": 1}}]}},
        "levels": [{{"identifier": "L", "iid": "l", "layerInstances": [{}, {}]}}]}}"#,
        layer("Walls", 1, &grid, &wall),
        layer("Ground", 2, "", &ground),
    )
}

/// How bright it is left and right of the wall, with a lamp on the left:
/// first as the level is, then with a hole dug into the wall.
fn light(file: &str, map: String, options: LevelOptions) -> Option<[[u8; 2]; 2]> {
    let (device, queue, gpu) = picture::gpu()?;
    let mut game = Game::new("Shadows", 1, 1).embed(&gpu, 64, 24).unwrap();
    let ctx = game.ctx();
    let files = MemorySource::new("maps").with("t.png", tiles()).with(file, map);
    ctx.assets.add_source(files);
    ctx.gfx.set_ambient_light2d(Some(Color::BLACK));
    let level = ctx.spawn_level_with(file, Vec2::ZERO, options).unwrap();
    let lamp = d2::PointLight {
        shadows: true,
        falloff: 0.2,
        ..d2::PointLight::default()
    };
    ctx.world.spawn((d2::Transform::at(vec2(12.0, 12.0)), lamp));
    let mut sides = |game: &mut ponko::embed::Embedded| {
        game.frame(0.0);
        let shot = picture::picture(game, &device, &queue);
        [shot.at(16, 12)[0], shot.at(48, 12)[0]]
    };
    let before = sides(&mut game);
    let ctx = game.ctx();
    let walls = ctx.level_layer(level, "Walls").unwrap();
    assert!(ctx.set_level_tile(level, walls, IVec2::new(3, 1), None));
    Some([before, sides(&mut game)])
}

#[track_caller]
fn blocks_until_dug(light: Option<[[u8; 2]; 2]>) {
    let Some([[left, right], [_, dug]]) = light else { return };
    assert!(left > 100 && right < 10, "the wall blocks it: {left} {right}");
    assert!(dug > 60, "and lets it through when it breaks: {dug}");
}

#[test]
fn a_tiled_wall_blocks_light_by_class_property_or_layer_until_it_breaks() {
    let yes = r#"<properties><property name="shadows" type="bool" value="true"/></properties>"#;
    let none = LevelOptions::default;
    blocks_until_dug(light("m.tmx", tiled(r#"class="Wall">"#, ""), none().shadows("wall")));
    blocks_until_dug(light("m.tmx", tiled(&format!(">{yes}"), ""), none()));
    blocks_until_dug(light("m.tmx", tiled(">", yes), none()));
    blocks_until_dug(light("m.tmx", tiled(">", ""), none().shadows("Walls")));
    // Nothing said: nothing blocks it.
    if let Some([[_, right], _]) = light("m.tmx", tiled(">", ""), none()) {
        assert!(right > 60, "{right}");
    }
}

#[test]
fn an_ldtk_int_grid_value_blocks_light() {
    let options = || LevelOptions::default().shadows("wall");
    blocks_until_dug(light("m.ldtk", ldtk(true), options()));
    // No tile shows there: it blocks light all the same.
    if let Some([[_, right], _]) = light("m.ldtk", ldtk(false), options()) {
        assert!(right < 10, "{right}");
    }
}

#[test]
fn objects_that_block_light_do_so_with_their_shape() {
    let walls = r#"<objectgroup name="Shade"><object id="1" x="24" y="0" width="8" height="24"/></objectgroup></map>"#;
    let map = tiled(">", "").replace("</map>", walls);
    if let Some([[left, right], _]) = light("m.tmx", map, LevelOptions::default().shadows("shade")) {
        assert!(left > 100 && right < 10, "{left} {right}");
    }
}
