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
    let Some((device, queue, gpu)) = picture::gpu() else {
        return Vec::new();
    };
    let mut game = Game::new("Levels", 1, 1).embed(&gpu, size.0 * 8, size.1 * 8).unwrap();
    let ctx = game.ctx();
    ctx.gfx.clear(Color::BLACK);
    ctx.assets.add_source(files);
    setup(ctx);
    game.frame(0.0);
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
