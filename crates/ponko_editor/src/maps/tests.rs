use super::cells::{FLIP_X, Stamp};
use super::sets::{Cut, Holds};
use super::*;

fn folder(name: &str) -> PathBuf {
    let folder = settings::folder().unwrap().join("maps").join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// A map as Tiled writes one, with things the editor doesn't know.
const TILED: &str = r##"{ "compressionlevel":-1, "height":2, "infinite":false,
 "layers":[
  {"id":4,"name":"Back","type":"group","opacity":0.5,"visible":true,"x":0,"y":0,"offsetx":8,"layers":[
    {"id":2,"name":"Ground","type":"tilelayer","width":3,"height":2,"opacity":1,"visible":true,"x":0,"y":0,
     "data":[1,0,2147483650,0,3,0],"mystery":{"a":[1,2.5]}}]},
  {"id":5,"name":"Things","type":"objectgroup","draworder":"topdown","opacity":1,"visible":true,"x":0,"y":0,
   "objects":[{"id":9,"name":"door","x":3.25,"y":4,"point":true,"type":"Door"}]},
  {"id":3,"name":"Front","type":"tilelayer","width":3,"height":2,"opacity":1,"visible":false,"x":0,"y":0,
   "encoding":"base64","compression":"zlib","data":"eJxjYGBgYARiJiBmBmIAAE4ABw=="}],
 "nextlayerid":6,"nextobjectid":10,"orientation":"orthogonal","renderorder":"right-down","tiledversion":"1.11.0",
 "tileheight":16,"tilewidth":16,"type":"map","version":"1.10","width":3,"editorsettings":{"export":{"format":"json"}},
 "tilesets":[{"firstgid":1,"name":"t","image":"t.png","imagewidth":64,"imageheight":32,"tilewidth":16,
   "tileheight":16,"tilecount":8,"columns":4,"margin":0,"spacing":0}]}"##;

fn open(name: &str) -> PathBuf {
    let file = folder(name).join("map.tmj");
    // The base64 above isn't of six cells: written as numbers here.
    let text = TILED.replace(
        r#""encoding":"base64","compression":"zlib","data":"eJxjYGBgYARiJiBmBmIAAE4ABw==""#,
        r#""data":[0,0,0,4,5,6]"#,
    );
    settings::write_file(&file, &text).unwrap();
    file
}

fn paint(file: &Path, layer: u32, cells: &[(IVec2, u32)]) -> Change {
    let grid = get(file).unwrap().grids[&layer].clone();
    let cells = cells.iter().map(|(cell, gid)| (*cell, grid.get(*cell), *gid)).collect();
    let map = file.to_path_buf();
    Change::Cells { map, layer, cells }
}

#[test]
fn a_map_keeps_what_the_editor_doesnt_know_and_changes_only_what_is_painted() {
    let file = open("kept");
    let files = BTreeSet::from([file.clone()]);
    let change = paint(&file, 2, &[(ivec2(1, 0), 7 | FLIP_X)]);
    apply(&change, true);
    assert_eq!(unsaved(&files).len(), 1);
    save(&files).unwrap();
    assert!(unsaved(&files).is_empty());
    let mut before: Value = serde_json::from_str(TILED).unwrap();
    let mut after: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(
        after["layers"][0]["layers"][0]["data"],
        json!([1, 7 | FLIP_X, 2_147_483_650_u32, 0, 3, 0])
    );
    assert_eq!(after["layers"][2]["data"], json!([0, 0, 0, 4, 5, 6]));
    for map in [&mut before, &mut after] {
        each_layer(&mut map["layers"], &mut |layer| {
            let layer = layer.as_object_mut().unwrap();
            for key in ["data", "encoding", "compression"] {
                layer.remove(key);
            }
        });
    }
    assert_eq!(before, after);
    let map = get(&file).unwrap();
    let layers = map.layers();
    let told: Vec<_> = layers.iter().map(|l| (l.id, l.index, l.opacity, l.visible)).collect();
    assert_eq!(told, [(2, 0, 0.5, true), (5, 1, 1.0, true), (3, 2, 1.0, false)]);
    assert_eq!(layers[0].offset, vec2(8.0, 0.0));
}

#[test]
fn whoever_shows_a_map_hears_what_was_painted_and_undone() {
    let file = open("heard");
    let map = get(&file).unwrap();
    let start = now();
    let change = paint(&file, 3, &[(ivec2(0, 0), 2), (ivec2(0, 0), 3)]);
    apply(&change, true);
    let Since::Painted(cells) = since(&file, start) else {
        panic!("two cells")
    };
    assert_eq!(
        (cells[0].layer, &**cells[0].cells),
        (3, &[(ivec2(0, 0), 2), (ivec2(0, 0), 3)][..])
    );
    let painted = now();
    apply(&change, false);
    assert!(matches!(since(&file, painted), Since::Painted(_)));
    assert_eq!(get(&file).unwrap().grids, map.grids);
    let change = Change::map(&file, |map| drop(map.add_layer("New", Some(3)))).unwrap();
    apply(&change, true);
    assert!(matches!(since(&file, painted), Since::More));
    apply(&change, false);
    assert_eq!(get(&file).unwrap().head, map.head);
    forget(&BTreeSet::from([file.clone()]));
    assert!(read(&file).is_none(), "it is as in the file");
}

#[test]
fn a_new_map_grows_and_a_picture_keeps_room_for_more_tiles() {
    let folder = folder("new");
    let file = folder.join("maps/level.tmj");
    let mut map = Map::new(ivec2(16, 16));
    let first = map.add_set(&file, &folder.join("art/a.tsj"), 40);
    assert_eq!(map.head["tilesets"][0]["source"], "../art/a.tsj");
    assert_eq!(first, 1);
    let second = map.add_set(&file, &folder.join("art/b.tsj"), 40);
    assert!(second > 1000 && second % 1024 == 1);
    assert_eq!(
        map.add_set(&file, &folder.join("art/a.tsj"), 40),
        1,
        "it is there already"
    );
    settings::write_file(&file, &map.text(false)).unwrap();
    let ground = map.layers()[0].id;
    apply(&paint(&file, ground, &[(ivec2(-40, 3), 5), (ivec2(17, 0), 6)]), true);
    let text = String::from_utf8(read(&file).unwrap()).unwrap();
    for text in [text, get(&file).unwrap().text(false)] {
        let again = Map::read(serde_json::from_str(&text).unwrap()).unwrap();
        let tiles: Vec<_> = again.grids[&ground].tiles().collect();
        assert_eq!(tiles, [(ivec2(17, 0), 6), (ivec2(-40, 3), 5)]);
        assert_eq!(again.bounds().unwrap()[0], vec2(-640.0, 0.0));
    }
    let mut edged = get(&file).unwrap();
    edged.set_infinite(false);
    assert_eq!(edged.size(), ivec2(58, 4));
    assert_eq!(edged.grids[&ground].get(ivec2(0, 3)), 5);
}

#[test]
fn layers_go_where_they_are_put() {
    let mut map = Map::new(ivec2(16, 16));
    let ground = map.layers()[0].id;
    let things = map.add_things(Some(ground));
    let front = map.add_layer("Front", Some(things));
    map.move_layer(front, None);
    map.move_layer(ground, Some(things));
    let order: Vec<u32> = map.layers().iter().map(|l| l.id).collect();
    assert_eq!(order, [front, things, ground]);
    let copy = map.copy_layer(front).unwrap();
    map.remove_layer(front);
    assert_eq!(map.layers()[0].id, copy);
    assert_eq!(map.grids.len(), 2);
}

#[test]
fn a_tile_says_how_it_holds_things() {
    let mut set = json!({ "tilewidth": 16, "tileheight": 16 });
    let tile = IVec2::splat(16);
    let mut set_to = |holds, cut| {
        let set_one = |about: &mut Value| sets::set_holds(about, holds, cut, tile);
        let of = Set::new(
            0,
            1,
            Some("a.tsj".into()),
            Path::new("m.tmj"),
            Arc::new(set.clone()),
            None,
        );
        if let Some(Change::Set { after, .. }) = of.change_tiles(&[3, 1], set_one) {
            set = Value::clone(&after);
        }
        let of = Set::new(
            0,
            1,
            Some("a.tsj".into()),
            Path::new("m.tmj"),
            Arc::new(set.clone()),
            None,
        );
        (sets::holds(of.about(3)), of.json.get("tiles").is_some())
    };
    for holds in [Holds::Solid, Holds::OneWay] {
        for (cut, _) in Cut::ALL {
            assert_eq!(set_to(holds, cut), ((holds, cut), true));
        }
    }
    assert_eq!(set_to(Holds::Nothing, Cut::Whole).1, false, "nothing is left of it");
}

#[test]
fn a_missing_picture_is_drawn_as_numbers() {
    let file = open("numbered");
    get(&file).unwrap();
    let png = read(&file.with_file_name("t.png")).unwrap();
    let image = image::load_from_memory(&png).unwrap();
    assert_eq!((image.width(), image.height()), (64, 32));
    assert!(read(&file.with_file_name("other.png")).is_none());
    assert_eq!(Stamp::one(3).get(IVec2::ZERO), 3);
}
