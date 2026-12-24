//! Small maps drawn as Tiled and LDtk draw them. Pictures are written as
//! rows of letters, one for each 8 x 8 pixels. Skipped where there is no GPU.
#![cfg(all(feature = "embed", feature = "3d"))]

use ponko::assets::MemorySource;
use ponko::prelude::*;

#[path = "common/picture.rs"]
mod picture;

const COLORS: [(char, [u8; 4]); 6] = [
    ('R', [255, 0, 0, 255]),
    ('G', [0, 255, 0, 255]),
    ('B', [0, 0, 255, 255]),
    ('Y', [255, 255, 0, 255]),
    ('W', [255, 255, 255, 255]),
    ('.', [0, 0, 0, 0]),
];

/// An image with 8 x 8 pixels for each letter.
fn image(rows: &[&str]) -> Vec<u8> {
    let color = |c: char| COLORS.iter().find(|(l, _)| *l == c).unwrap().1;
    let picture = image::RgbaImage::from_fn(rows[0].len() as u32 * 8, rows.len() as u32 * 8, |x, y| {
        image::Rgba(color(rows[y as usize / 8].as_bytes()[x as usize / 8].into()))
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// A window of `size` letters after `setup`, whose top-left corner is the
/// world's origin.
fn draw(size: (u32, u32), files: MemorySource, setup: impl FnOnce(&mut Ctx)) -> Vec<String> {
    draw_after(0.0, size, files, setup)
}

/// The same after `seconds`.
fn draw_after(seconds: f32, size: (u32, u32), files: MemorySource, setup: impl FnOnce(&mut Ctx)) -> Vec<String> {
    let Some((device, queue, gpu)) = picture::gpu() else {
        return Vec::new();
    };
    let mut game = Game::new("Levels", 1, 1).embed(&gpu, size.0 * 8, size.1 * 8).unwrap();
    let ctx = game.ctx();
    ctx.gfx.clear(Color::BLACK);
    ctx.assets.add_source(files);
    setup(ctx);
    game.frame(seconds);
    let shot = picture::picture(&game, &device, &queue);
    let letter = |[r, g, b, _]: [u8; 4]| {
        let near = |c: &[u8; 4]| [r, g, b].iter().zip(c).all(|(a, b)| a.abs_diff(*b) < 8);
        COLORS.iter().find(|(_, c)| near(c)).map_or('?', |(l, _)| *l)
    };
    (0..size.1)
        .map(|y| (0..size.0).map(|x| letter(shot.at(x * 8 + 4, y * 8 + 4))).collect())
        .collect()
}

/// Compares letters; no picture at all is a skipped test.
fn assert_picture(shown: &[String], wanted: &[&str]) {
    assert!(shown.is_empty() || shown == wanted, "{shown:#?}");
}

/// A tileset of 16 x 32 pictures; the first one's letters are all told apart
/// from their neighbours.
fn tall() -> Vec<u8> {
    image(&["RG", "BY", "WR", "GB"])
}

/// A Tiled map of 16 x 16 cells with the tall tileset.
fn tiled(size: (u32, u32), tileset: &str, csv: &str) -> String {
    let (w, h) = size;
    format!(
        r#"<map orientation="orthogonal" width="{w}" height="{h}" tilewidth="16" tileheight="16">
        <tileset firstgid="1" name="tall" tilewidth="16" tileheight="32" tilecount="1" columns="1" {tileset}
        <image source="tall.png" width="16" height="32"/></tileset>
        <layer name="Trees" width="{w}" height="{h}"><data encoding="csv">{csv}</data></layer></map>"#
    )
}

#[test]
fn tiled_tiles_bigger_than_the_grid_stand_on_their_cell() {
    let diagonal = 0x2000_0001u32;
    // The last row of cells is below the window; the tree in it reaches in.
    let csv = format!("0,0,0, 0,1,0, {diagonal},0,0, 0,0,1");
    let files = MemorySource::new("maps")
        .with("tall.png", tall())
        .with("map.tmx", tiled((3, 4), ">", &csv));
    let shown = draw((6, 6), files, |ctx| {
        ctx.spawn_level("map.tmx", Vec2::ZERO).unwrap();
    });
    assert_picture(&shown, &["..RG..", "..BY..", "..WR..", "..GB..", "RBWGRG", "GYRBBY"]);
}

#[test]
fn tiled_drawing_offsets_and_render_sizes_count() {
    let offset = r#"><tileoffset x="8" y="-8"/>"#;
    let grid = r#"tilerendersize="grid">"#;
    let files = MemorySource::new("maps")
        .with("tall.png", tall())
        .with("offset.tmx", tiled((1, 3), offset, "0,0,1"))
        .with("grid.tmx", tiled((1, 1), grid, "1"));
    let shown = draw((6, 6), files, |ctx| {
        ctx.spawn_level("offset.tmx", Vec2::ZERO).unwrap();
        ctx.spawn_level("grid.tmx", vec2(32.0, 0.0)).unwrap();
    });
    // Squashed into its cell, a tile's lower half starts at the second letter.
    assert_picture(&shown, &["....BY", ".RG.GB", ".BY...", ".WR...", ".GB...", "......"]);
}

#[test]
fn ldtk_tiles_bigger_than_the_grid_sit_on_the_layers_pivot() {
    let ldtk = |pivot: f32| {
        format!(
            r#"{{"jsonVersion": "1.5.3", "defs": {{
            "layers": [{{"uid": 1, "tilePivotX": 0, "tilePivotY": {pivot}}}],
            "tilesets": [{{"identifier": "T", "uid": 2, "relPath": "quad.png", "tileGridSize": 16, "__cWid": 1, "__cHei": 1}}]}},
            "levels": [{{"identifier": "L", "iid": "l", "layerInstances": [{{"__identifier": "Trees", "__type": "Tiles",
            "__cWid": 2, "__cHei": 2, "__gridSize": 8, "layerDefUid": 1, "__tilesetDefUid": 2,
            "gridTiles": [{{"px": [8, 8], "t": 0, "f": 0}}]}}]}}]}}"#
        )
    };
    let files = MemorySource::new("maps")
        .with("quad.png", image(&["RG", "BY"]))
        .with("top.ldtk", ldtk(0.0))
        .with("bottom.ldtk", ldtk(1.0));
    let shown = draw((6, 3), files, |ctx| {
        ctx.spawn_level("top.ldtk", Vec2::ZERO).unwrap();
        ctx.spawn_level("bottom.ldtk", vec2(24.0, 0.0)).unwrap();
    });
    assert_picture(&shown, &["....RG", ".RG.BY", ".BY..."]);
}

#[test]
fn tiled_objects_hang_from_the_alignment_of_their_tileset() {
    let tileset = |gid: u32, attributes: &str| {
        format!(
            r#"<tileset firstgid="{gid}" name="t{gid}" tilewidth="16" tileheight="32" tilecount="1" columns="1" {attributes}>
            <image source="tall.png" width="16" height="32"/></tileset>"#
        )
    };
    let map = format!(
        r#"<map orientation="orthogonal" width="4" height="4" tilewidth="16" tileheight="16">{}{}{}<objectgroup name="Trees">
        <object id="1" gid="1" x="0" y="0" width="16" height="32"/>
        <object id="2" gid="1" x="64" y="40" width="16" height="32" rotation="90"/>
        <object id="3" gid="2" x="32" y="24" width="16" height="32"/>
        <object id="4" gid="3" x="48" y="32" width="16" height="32"/></objectgroup></map>"#,
        tileset(1, r#"objectalignment="topleft""#),
        tileset(2, r#"objectalignment="center""#),
        tileset(3, ""),
    );
    let files = MemorySource::new("maps").with("tall.png", tall()).with("map.tmx", map);
    let shown = draw((8, 7), files, |ctx| {
        ctx.spawn_level("map.tmx", Vec2::ZERO).unwrap();
    });
    assert_picture(
        &shown,
        &[
            "RG....RG", "BY.RG.BY", "WR.BY.WR", "GB.WR.GB", "...GB...", "....GWBR", "....BRYG",
        ],
    );
}

#[test]
fn a_placed_animated_tile_plays_in_step_with_a_painted_one() {
    let map = r#"<map orientation="orthogonal" width="2" height="1" tilewidth="8" tileheight="8">
        <tileset firstgid="1" name="torch" tilewidth="8" tileheight="8" tilecount="2" columns="2">
        <image source="torch.png" width="16" height="8"/>
        <tile id="0"><animation><frame tileid="0" duration="20"/><frame tileid="1" duration="20"/></animation></tile></tileset>
        <layer name="Painted" width="2" height="1"><data encoding="csv">1,0</data></layer>
        <objectgroup name="Placed"><object id="1" gid="1" x="8" y="8" width="8" height="8"/></objectgroup></map>"#;
    for (seconds, wanted) in [(0.0, "RR"), (0.03, "GG")] {
        let files = MemorySource::new("maps")
            .with("torch.png", image(&["RG"]))
            .with("map.tmx", map);
        let shown = draw_after(seconds, (2, 1), files, |ctx| {
            ctx.spawn_level("map.tmx", Vec2::ZERO).unwrap();
        });
        assert_picture(&shown, &[wanted]);
    }
}

#[test]
fn ldtk_entities_show_their_whole_picture() {
    let modes = ["FitInside", "Cover", "FullSizeCropped", "FullSizeUncropped", "Stretch"];
    let defs: Vec<String> = (modes.iter().enumerate())
        .map(|(uid, mode)| format!(r#"{{"uid": {uid}, "tileRenderMode": "{mode}"}}"#))
        .collect();
    // The mode, the point, the pivot and the size of an entity, and the part
    // of the tileset it shows.
    type Entity = (usize, [u32; 2], [f32; 2], [u32; 2], (u32, [u32; 4]));
    let entities: [Entity; 8] = [
        (0, [4, 16], [0.5, 1.0], [8, 16], (1, [0, 0, 8, 16])),
        (0, [16, 0], [0.0, 0.0], [16, 16], (1, [8, 0, 16, 16])),
        (0, [44, 24], [0.5, 1.0], [8, 24], (1, [0, 0, 8, 16])),
        (1, [56, 16], [0.0, 0.0], [8, 8], (1, [8, 0, 16, 8])),
        (2, [56, 8], [0.0, 1.0], [8, 8], (1, [0, 0, 8, 16])),
        (3, [0, 40], [0.0, 1.0], [8, 8], (1, [0, 0, 8, 16])),
        (4, [16, 32], [0.0, 0.0], [16, 8], (1, [16, 8, 8, 8])),
        // Two tiles of the tileset with gaps, and the gap.
        (0, [32, 16], [0.0, 0.0], [8, 24], (2, [0, 0, 8, 24])),
    ];
    let entities: Vec<String> = (entities.iter())
        .map(|(mode, px, pivot, [w, h], (set, [x, y, tw, th]))| {
            format!(
                r#"{{"__identifier": "E", "iid": "e", "defUid": {mode}, "px": {px:?}, "__pivot": {pivot:?}, "width": {w}, "height": {h},
                "__tile": {{"tilesetUid": {set}, "x": {x}, "y": {y}, "w": {tw}, "h": {th}}}}}"#
            )
        })
        .collect();
    let project = format!(
        r#"{{"jsonVersion": "1.5.3", "defs": {{"entities": [{}], "tilesets": [
        {{"identifier": "T", "uid": 1, "relPath": "tiles.png", "tileGridSize": 8, "__cWid": 4, "__cHei": 3}},
        {{"identifier": "S", "uid": 2, "relPath": "tiles.png", "tileGridSize": 8, "spacing": 8, "__cWid": 2, "__cHei": 2}}]}},
        "levels": [{{"identifier": "L", "iid": "l", "layerInstances": [{{"__identifier": "Entities", "__type": "Entities",
        "__cWid": 8, "__cHei": 5, "__gridSize": 8, "entityInstances": [{}]}}]}}]}}"#,
        defs.join(","),
        entities.join(",")
    );
    let files = MemorySource::new("maps")
        .with("tiles.png", image(&["RGBY", "BYWR", "WRGB"]))
        .with("map.ldtk", project);
    let shown = draw((8, 5), files, |ctx| {
        ctx.spawn_level("map.ldtk", Vec2::ZERO).unwrap();
    });
    assert_picture(&shown, &["R.GB...B", "B.YW.R..", "....RB.G", "R...B...", "B.WWW..."]);
}

#[test]
fn ldtk_entities_repeat_and_cut_their_picture() {
    let project = r#"{"jsonVersion": "1.5.3", "defs": {
        "entities": [{"uid": 1, "tileRenderMode": "Repeat"},
            {"uid": 2, "tileRenderMode": "NineSlice", "nineSliceBorders": [8, 16, 8, 8]}],
        "tilesets": [{"identifier": "T", "uid": 1, "relPath": "tiles.png", "tileGridSize": 8, "__cWid": 4, "__cHei": 3}]},
        "levels": [{"identifier": "L", "iid": "l", "layerInstances": [{"__identifier": "Entities", "__type": "Entities",
        "__cWid": 7, "__cHei": 6, "__gridSize": 8, "entityInstances": [
            {"__identifier": "Fence", "iid": "a", "defUid": 1, "px": [56, 8], "__pivot": [1, 1], "width": 56, "height": 8,
                "__tile": {"tilesetUid": 1, "x": 0, "y": 0, "w": 24, "h": 8}},
            {"__identifier": "Platform", "iid": "b", "defUid": 2, "px": [0, 16], "__pivot": [0, 0], "width": 48, "height": 32,
                "__tile": {"tilesetUid": 1, "x": 0, "y": 0, "w": 32, "h": 24}}]}]}]}"#;
    let files = MemorySource::new("maps")
        .with("tiles.png", image(&["RGBY", "BYWR", "WRGB"]))
        .with("map.ldtk", project);
    let shown = draw((7, 6), files, |ctx| {
        ctx.spawn_level("map.ldtk", Vec2::ZERO).unwrap();
    });
    // The borders keep their size (16 pixels on the right); the rest repeats.
    assert_picture(
        &shown,
        &["RGBRGBR", ".......", "RGGGBY.", "BYYYWR.", "BYYYWR.", "WRRRGB."],
    );
}

#[test]
fn every_2d_camera_draws_the_tiles_it_sees() {
    // A row of 1000 tiles with every 8th one red, and one behind it that
    // moves half as fast, seen from two places far apart.
    let row = |x: u32| if x.is_multiple_of(8) { "1," } else { "0," };
    let tiles: String = (0..1000).map(row).collect();
    let tiles = tiles.trim_end_matches(',');
    let map = format!(
        r#"<map orientation="orthogonal" width="1000" height="1" tilewidth="8" tileheight="8">
        <tileset firstgid="1" name="t" tilewidth="8" tileheight="8" tilecount="1" columns="1">
        <image source="tile.png" width="8" height="8"/></tileset>
        <layer name="Far" width="1000" height="1" parallaxx="0.5" offsety="8"><data encoding="csv">{tiles}</data></layer>
        <layer name="Near" width="1000" height="1"><data encoding="csv">{tiles}</data></layer></map>"#
    );
    let files = MemorySource::new("maps")
        .with("tile.png", image(&["R"]))
        .with("map.tmx", map);
    let shown = draw((16, 2), files, |ctx| {
        ctx.spawn_level("map.tmx", Vec2::ZERO).unwrap();
        ctx.camera.rect = ponko::camera::Viewport::split(2, 0);
        let mut second = ctx.camera;
        second.rect = ponko::camera::Viewport::split(2, 1);
        second.position.x += 4000.0;
        ctx.views2d.push(ponko::d2::View::new(second));
    });
    assert_picture(&shown, &["R...........R...", "..R.....R......."]);
}

#[test]
fn one_camera_submits_only_the_tiles_it_sees() {
    let Some((_, _, gpu)) = picture::gpu() else {
        return;
    };
    let mut game = Game::new("Levels", 1, 1).embed(&gpu, 64, 16).unwrap();
    let ctx = game.ctx();
    let texture = ctx.gfx.create_texture(1, 1, &[255; 4]);
    let mut map = ponko::tilemap::TileMap::new(SpriteSheet::new(texture, 1, 1), 1000, 1);
    map.tile_size = vec2(8.0, 8.0);
    map.tiles.fill(0);
    ctx.world.spawn((ponko::d2::Transform::at(Vec2::ZERO), map));
    game.frame(0.0);
    assert_eq!(game.ctx().perf.render_stats().sprites, 8);
    // A second camera brings the tiles it sees, not a second set of all.
    let mut far = game.ctx().camera;
    far.position.x = 4000.0;
    far.rect = ponko::camera::Viewport::new(0.5, 0.0, 0.5, 1.0);
    game.ctx().views2d.push(ponko::d2::View::new(far));
    game.frame(0.0);
    assert_eq!(game.ctx().perf.render_stats().sprites, 12);
}

/// A map of 8 x 1 letters with a green ground on every cell and one object
/// layer over it with `attributes`, and what is on it.
fn over_ground(attributes: &str, objects: &str) -> String {
    format!(
        r#"<map orientation="orthogonal" width="8" height="1" tilewidth="8" tileheight="8">
        <tileset firstgid="1" name="t" tilewidth="8" tileheight="8" tilecount="2" columns="2">
        <image source="tiles.png" width="16" height="8"/></tileset>
        <objectgroup name="Below"/>
        <layer name="Ground" width="8" height="1"><data encoding="csv">2,2,2,2,2,2,2,2</data></layer>
        <objectgroup name="Things" {attributes}>{objects}</objectgroup></map>"#
    )
}

#[test]
fn placed_tiles_are_drawn_like_their_layer() {
    let tile = r#"<object id="1" gid="1" x="8" y="8" width="8" height="8"/>"#;
    let files = || MemorySource::new("maps").with("tiles.png", image(&["RG"]));
    let hidden = files().with("map.tmx", over_ground(r#"visible="0""#, tile));
    let shown = draw((8, 1), hidden, |ctx| {
        ctx.spawn_level("map.tmx", Vec2::ZERO).unwrap();
        let objects = ctx.world.query::<&ponko::tilemap::LevelObject>().iter().count();
        assert_eq!(objects, 1, "its entity is there");
    });
    assert_picture(&shown, &["GGGGGGGG"]);

    // In each half's middle 16 pixels from the world's origin, or 1016.
    let far = files().with("map.tmx", over_ground(r#"parallaxx="0.5""#, tile));
    let shown = draw((8, 1), far, |ctx| {
        ctx.spawn_level("map.tmx", Vec2::ZERO).unwrap();
        ctx.camera.rect = ponko::camera::Viewport::split(2, 0);
        let mut second = ctx.camera;
        second.rect = ponko::camera::Viewport::split(2, 1);
        second.position.x = 32.0;
        ctx.views2d.push(ponko::d2::View::new(second));
    });
    // Drawn 8 pixels further right for the first camera, 24 for the second.
    assert_picture(&shown, &["GGRGRGGG"]);
}

#[test]
fn prefab_objects_are_above_the_layers_below_theirs() {
    let coin = r#"<object id="1" type="Coin" x="8" y="0" width="8" height="8"/>"#;
    let prefab = r#"{"format": "ponko-prefab", "version": 2, "entities": [
        {"entity": 1, "components": {"Transform2D": {}, "Sprite": {"texture": "coin.png"}}},
        {"entity": 2, "components": {"Transform2D": {}, "Sprite": {"texture": "coin.png", "z": 0.1},
            "Attached": {"to": 1, "offset": [16.0, 0.0], "rotation": 0.0}}}]}"#;
    let files = MemorySource::new("maps")
        .with("tiles.png", image(&["RG"]))
        .with("coin.png", image(&["Y"]))
        .with("coin.json", prefab)
        .with("map.tmx", over_ground("", coin));
    let shown = draw((8, 1), files, |ctx| {
        let options = ponko::tilemap::LevelOptions::default()
            .prefab("Coin", "coin.json")
            .at_z(3.0);
        ctx.spawn_level_with("map.tmx", Vec2::ZERO, options).unwrap();
        // The shine to its place on the coin.
        ctx.world.update_hierarchy();
    });
    assert_picture(&shown, &["GYGYGGGG"]);
}

#[test]
fn tiles_that_ldtk_rules_move_off_the_grid_are_drawn_there() {
    // On the grid; half a cell to the right; past the left and top edges.
    let ldtk = r#"{"jsonVersion": "1.5.3", "defs": {
        "layers": [{"uid": 1, "tilePivotX": 0, "tilePivotY": 0}],
        "tilesets": [{"identifier": "T", "uid": 2, "relPath": "quad.png", "tileGridSize": 16, "__cWid": 1, "__cHei": 1}]},
        "levels": [{"identifier": "L", "iid": "l", "layerInstances": [{"__identifier": "Walls", "__type": "IntGrid",
        "__cWid": 3, "__cHei": 2, "__gridSize": 16, "layerDefUid": 1, "__tilesetDefUid": 2, "autoLayerTiles": [
        {"px": [0, 16], "t": 0, "f": 0}, {"px": [24, 16], "t": 0, "f": 0}, {"px": [-8, -8], "t": 0, "f": 0}]}]}]}"#;
    let files = MemorySource::new("maps")
        .with("quad.png", image(&["RG", "BY"]))
        .with("map.ldtk", ldtk);
    let shown = draw((6, 4), files, |ctx| {
        ctx.spawn_level("map.ldtk", Vec2::ZERO).unwrap();
    });
    assert_picture(&shown, &["Y.....", "......", "RG.RG.", "BY.BY."]);
}

#[test]
fn tiled_render_orders_say_which_big_tile_covers_which() {
    // Tiles twice as wide as the grid, side by side.
    for (order, wanted) in [("right-down", "RRG"), ("left-down", "RGG"), ("", "RRG")] {
        let tileset = r#"<tileset firstgid="1" name="t" tilewidth="16" tileheight="8" tilecount="1" columns="1">
            <image source="wide.png" width="16" height="8"/></tileset>"#;
        let map = format!(
            r#"<map orientation="orthogonal" renderorder="{order}" width="2" height="1" tilewidth="8" tileheight="8">
            {tileset}<layer name="Ground" width="2" height="1"><data encoding="csv">1,1</data></layer></map>"#
        );
        let files = MemorySource::new("maps")
            .with("wide.png", image(&["RG"]))
            .with("map.tmx", map);
        let shown = draw((3, 1), files, |ctx| {
            ctx.spawn_level("map.tmx", Vec2::ZERO).unwrap();
        });
        assert_picture(&shown, &[wanted]);
    }
}

#[test]
fn prefabs_follow_the_camera_as_their_layer_does() {
    let coin = r#"<object id="1" type="Coin" x="8" y="0" width="8" height="8"/>"#;
    let prefab = r#"{"format": "ponko-prefab", "version": 2, "entities": [
        {"entity": 1, "components": {"Transform2D": {}, "Sprite": {"texture": "coin.png", "pivot": [0.0, 0.0]}}}]}"#;
    let files = MemorySource::new("maps")
        .with("tiles.png", image(&["RG"]))
        .with("coin.png", image(&["Y"]))
        .with("coin.json", prefab)
        .with("map.tmx", over_ground(r#"parallaxx="0.5""#, coin));
    let shown = draw((8, 1), files, |ctx| {
        let options = ponko::tilemap::LevelOptions::default().prefab("Coin", "coin.json");
        ctx.spawn_level_with("map.tmx", Vec2::ZERO, options).unwrap();
    });
    // The camera's middle is 32 pixels from the origin: half of that further.
    assert_picture(&shown, &["GGGYGGGG"]);
}

#[test]
fn layers_sorted_by_y_let_one_walk_behind_trees_and_in_front_of_them() {
    let layers = r#"<group name="Standing"><properties><property name="y_sort" type="bool" value="true"/></properties>
        <layer name="Trees""#;
    let map = tiled((3, 2), ">", "0,0,0, 1,0,1")
        .replace(r#"<layer name="Trees""#, layers)
        .replace("</layer>", r#"</layer><objectgroup name="Things"/></group>"#);
    let files = MemorySource::new("maps")
        .with("tall.png", tall())
        .with("coin.png", image(&["Y", "Y"]))
        .with("map.tmx", map);
    let shown = draw((6, 4), files, |ctx| {
        ctx.spawn_level("map.tmx", Vec2::ZERO).unwrap();
        // Both trees stand at 32; one sprite at 24, the other at 40.
        let coin = ctx.gfx.load_texture("coin.png");
        for at in [vec2(4.0, 16.0), vec2(36.0, 32.0)] {
            ctx.world.spawn((d2::Transform::at(at), d2::Sprite::new(coin)));
        }
    });
    assert_picture(&shown, &["RG..RG", "BY..BY", "WR..WR", "GB..YB"]);
}
