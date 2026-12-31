//! Days and seasons of a 2D game: the clock (`DayClock`), light by the hour
//! (`LevelLook::hours_2d`), and tilesets with the picture of a season
//! (`Ctx::set_tileset_picture`).
// A default and then the fields that differ: what reads best here.
#![allow(clippy::field_reassign_with_default)]

use ponko::assets::MemorySource;
use ponko::look::HourOfLight;
use ponko::prelude::*;
use ponko::tilemap::{LevelObject, LevelOptions, TileMap, TilesetPictures};

const FIELD: &str = r#"<map version="1.10" orientation="orthogonal" width="2" height="2" tilewidth="16" tileheight="16">
 <tileset firstgid="1" name="ground" tilewidth="16" tileheight="16" tilecount="8" columns="4"><image source="spring.png" width="64" height="32"/></tileset>
 <tileset firstgid="9" name="houses" tilewidth="16" tileheight="16" tilecount="8" columns="4"><image source="houses.png" width="64" height="32"/></tileset>
 <layer id="1" name="Ground" width="2" height="2"><data encoding="csv">1,2,3,9</data></layer>
 <objectgroup id="2" name="Objects">
  <object id="1" name="bush" gid="4" x="0" y="16" width="16" height="16"/>
  <object id="2" name="shed" gid="10" x="16" y="16" width="16" height="16"/>
 </objectgroup>
</map>"#;

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    let picture = image::RgbaImage::from_pixel(width, height, image::Rgba([255; 4]));
    picture.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

fn game() -> Game {
    let files = MemorySource::new("farm")
        .with("field.tmx", FIELD)
        .with("spring.png", png(64, 32))
        .with("houses.png", png(64, 32))
        .with("winter.png", png(64, 32))
        .with("small.png", png(32, 32));
    Game::new("farm", 64, 64).setup(move |ctx| ctx.assets.add_source(files.clone()))
}

/// The images of the maps, then of the named object.
fn shown(ctx: &mut Ctx) -> Vec<String> {
    let mut textures: Vec<Texture> = ctx.world.query::<&TileMap>().iter().map(|m| m.sheet.texture).collect();
    let mut objects: Vec<(String, Texture)> = Vec::new();
    for (o, s) in ctx.world.query::<(&LevelObject, &d2::Sprite)>().iter() {
        objects.push((o.name.clone(), s.texture));
    }
    objects.sort_by(|a, b| a.0.cmp(&b.0));
    textures.extend(objects.into_iter().map(|(_, t)| t));
    let names = ["spring.png", "houses.png", "winter.png"].map(|n| (n, ctx.gfx.load_texture(n)));
    let mut out: Vec<String> = Vec::new();
    for t in textures {
        let name = names.iter().find(|(_, of)| *of == t).map_or("?", |(n, _)| n);
        out.push(name.trim_end_matches(".png").to_string());
    }
    out
}

const SPRING: [&str; 4] = ["spring", "houses", "spring", "houses"];
const WINTER: [&str; 4] = ["winter", "houses", "winter", "houses"];

#[test]
fn a_tileset_shows_the_picture_of_the_season_in_every_level() {
    game().run_headless_with(2, |ctx| {
        ctx.spawn_level("field.tmx", Vec2::ZERO).unwrap();
        assert_eq!(shown(ctx), SPRING);
        ctx.set_tileset_picture("ground", Some("winter.png")).unwrap();
        assert_eq!(shown(ctx), WINTER, "the level that is there");
        // One that comes later, too.
        ctx.spawn_level("field.tmx", vec2(100.0, 0.0)).unwrap();
        assert!(!shown(ctx).contains(&"spring".to_string()));
        ctx.set_tileset_picture("ground", None).unwrap();
        assert!(!shown(ctx).contains(&"winter".to_string()));
        // One that doesn't fit is refused, and nothing changes.
        let error = ctx.set_tileset_picture("ground", Some("small.png")).unwrap_err();
        assert!(error.to_string().contains("ground"), "{error}");
        assert!(ctx.set_tileset_picture("ground", Some("nothing.png")).is_err());
        assert!(!shown(ctx).contains(&"?".to_string()));
        assert!(ctx.world.resource::<TilesetPictures>().pictures.is_empty());
    });
}

#[test]
fn a_save_keeps_the_picture_and_the_clock() {
    let folder = std::env::temp_dir().join(format!("ponko-days-{}", std::process::id()));
    game().data_dir(&folder).run_headless_with(2, |ctx| {
        ctx.enter_level("field.tmx", Vec2::ZERO, LevelOptions::default())
            .unwrap();
        ctx.set_tileset_picture("ground", Some("winter.png")).unwrap();
        ctx.world.insert_resource(DayClock {
            day: 90,
            hour: 21.0,
            ..Default::default()
        });
        ctx.save_world("winter").unwrap();
        ctx.set_tileset_picture("ground", None).unwrap();
        ctx.world.insert_resource(DayClock::default());
        assert_eq!(shown(ctx), SPRING);
        ctx.load_world("winter").unwrap();
        assert_eq!(shown(ctx), WINTER);
    });
    // The game was quit: nothing is known but the save.
    game().data_dir(&folder).run_headless_with(0, |ctx| {
        ctx.load_world("winter").unwrap();
        assert_eq!(shown(ctx), WINTER);
        let clock = *ctx.world.resource::<DayClock>();
        assert_eq!((clock.day, clock.season()), (90, 3));
        // What the level remembers isn't the winter.
        let root = ctx.entered_level("field.tmx").unwrap();
        ctx.leave_level(root);
        ctx.set_tileset_picture("ground", None).unwrap();
        ctx.enter_level("field.tmx", Vec2::ZERO, LevelOptions::default())
            .unwrap();
        assert_eq!(shown(ctx), SPRING);
    });
    let _ = std::fs::remove_dir_all(folder);
}

/// The clock after `ticks` that began as `clock`.
fn after(ticks: u64, clock: DayClock, setup: fn(&mut Ctx)) -> DayClock {
    let last = std::sync::Arc::new(std::sync::Mutex::new(clock));
    let seen = last.clone();
    Game::new("t", 1, 1)
        .setup(move |ctx| {
            ctx.world.insert_resource(clock);
            setup(ctx);
        })
        .sim_system(move |ctx: &mut Ctx| *seen.lock().unwrap() = *ctx.world.resource::<DayClock>())
        .run_headless(ticks + 1);
    *last.lock().unwrap()
}

#[test]
fn the_clock_goes_with_the_ticks() {
    let start = DayClock {
        hour: 23.0,
        minutes_per_second: 60.0,
        ..Default::default()
    };
    let clock = after(120, start, |_| {});
    assert_eq!(clock.day, 1);
    assert!((clock.hour - 1.0).abs() < 1e-6, "two hours in two seconds: {clock:?}");
    assert_eq!(after(60, start, |ctx| ctx.hold_timers(true)), start);
}

#[test]
fn it_is_dark_from_dusk_to_dawn() {
    let at = |hour| {
        DayClock {
            hour,
            ..Default::default()
        }
        .dark()
    };
    for hour in [20.5, 22.0, 0.0, 3.0, 5.5] {
        assert_eq!(at(hour), 1.0, "{hour}");
    }
    for hour in [6.5, 9.0, 13.0, 19.5] {
        assert_eq!(at(hour), 0.0, "{hour}");
    }
    assert!(at(5.8) > at(6.2) && at(19.8) < at(20.2));
}

#[test]
fn the_light_of_a_level_follows_the_clock() {
    let night = Color::rgb(0.2, 0.2, 0.4);
    Game::new("t", 1, 1).run_headless_with(1, |ctx| {
        let mut look = LevelLook::default();
        look.hours_2d = vec![HourOfLight::new(8.0, Color::WHITE), HourOfLight::new(20.0, night)];
        ctx.show_look(look.clone(), 0.0);
        let near = |ctx: &Ctx, to: Color| {
            let light = ctx.gfx.ambient_light2d().unwrap();
            let far = (light.r - to.r).abs() + (light.g - to.g).abs() + (light.b - to.b).abs();
            assert!(far < 0.01, "{light:?}, not {to:?}");
        };
        // Without a clock it is noon.
        near(ctx, Color::WHITE.lerp(night, 4.0 / 12.0));
        ctx.world.insert_resource(DayClock {
            hour: 20.0,
            minutes_per_second: 0.0,
            ..Default::default()
        });
        ctx.show_look(look.clone(), 0.0);
        near(ctx, night);
        // Over midnight.
        look.light_2d = Some(Color::rgb(0.5, 0.5, 0.5));
        ctx.world.resource_mut::<DayClock>().hour = 2.0;
        ctx.show_look(look, 0.0);
        near(ctx, Color::rgb(0.3, 0.3, 0.35));
    });
}

#[test]
fn the_light_changes_while_the_game_runs_until_code_sets_it() {
    let (send, get) = std::sync::mpsc::channel();
    Game::new("t", 1, 1)
        .setup(|ctx| {
            ctx.world.insert_resource(DayClock {
                hour: 8.0,
                minutes_per_second: 60.0,
                ..Default::default()
            });
            let mut look = LevelLook::default();
            look.hours_2d = vec![
                HourOfLight::new(8.0, Color::WHITE),
                HourOfLight::new(20.0, Color::BLACK),
            ];
            ctx.show_look(look, 0.0);
        })
        .sim_system(move |ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 90 {
                ctx.gfx.set_ambient_light2d(Some(Color::rgb(1.0, 0.0, 0.0)));
            }
            let _ = send.send(ctx.gfx.ambient_light2d().unwrap());
        })
        .run_headless(120);
    let seen: Vec<Color> = get.try_iter().collect();
    assert!(seen[80].r < seen[10].r && seen[80].r > 0.8, "{:?}", seen[80]);
    assert_eq!(seen.last().unwrap().g, 0.0, "code's own light stays");
}
