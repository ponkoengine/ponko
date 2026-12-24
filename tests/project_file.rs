//! Games that start from their project file (`Game::from_project`).
mod common;

use ponko::assets::MemorySource;
use ponko::prelude::*;
use ponko::project::{Project, ProjectFile};
use serde_json::{Value, json};

/// A project with these settings that is only in the program.
fn project(settings: &str) -> Project {
    let text = format!("{{ \"format\": \"ponko-project\", \"version\": 1,\n{settings} }}");
    Project::built_in(text.leak(), "assets/only/in/the/program.json", "crab-cove", "1.2.3")
}

/// The files a game adds in its setup.
fn files(game: Game, files: &[(&str, &str)]) -> Game {
    let mut source = MemorySource::new("test");
    for (name, text) in files {
        source = source.with(*name, text.as_bytes());
    }
    game.setup(|ctx| ctx.assets.add_source(source))
}

#[derive(Component, Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
struct Shell(u32);

fn beach(shells: u32) -> String {
    json!({ "format": "ponko-world", "version": 1, "resources": {},
        "entities": [{ "entity": 0, "components": { "Shell": shells } }] })
    .to_string()
}

fn shells(ctx: &mut Ctx) -> Vec<u32> {
    ctx.world.query::<&Shell>().iter().map(|s| s.0).collect()
}

#[test]
fn the_file_makes_the_window_and_the_ticks() {
    let game = Game::from_project(project(
        r#""title": "Crab Cove", "window": { "size": [640, 360], "pixel_art": [320, 180] }, "physics": { "ticks": 30 }"#,
    ));
    game.run_headless_with(0, |ctx| {
        assert_eq!(ctx.window_size(), vec2(640.0, 360.0));
        assert_eq!(ctx.time.fixed_dt(), 1.0 / 30.0);
        assert_eq!(ctx.camera.zoom, 2.0, "640 x 360 shows 320 x 180 pixels");
        let project = ctx.project().unwrap();
        assert_eq!(project.file.title.as_deref(), Some("Crab Cove"));
        assert!(
            project.problems.is_empty() && project.set_in_code.is_empty(),
            "{project:?}"
        );
    });
    Game::new("No project", 1, 1).run_headless_with(0, |ctx| assert!(ctx.project().is_none()));
}

#[test]
fn an_empty_project_is_a_game_too() {
    let text = r#"{ "format": "ponko-project", "version": 1 }"#;
    let project = Project::built_in(text, "assets/only/in/the/program.json", "crab-cove", "1.2.3");
    Game::from_project(project).run_headless_with(1, |ctx| {
        assert_eq!(ctx.window_size(), vec2(1280.0, 720.0));
        assert_eq!(
            ctx.load_start_level().unwrap_err().kind(),
            ErrorKind::NotFound,
            "it names no level"
        );
    });
}

#[test]
fn code_has_the_last_word_and_is_told_apart() {
    Game::from_project(project(r#""title": "Crab Cove", "window": { "size": [640, 360] }"#))
        .title("A demo")
        .window_size(320, 200)
        .fullscreen(false)
        .run_headless_with(0, |ctx| {
            assert_eq!(ctx.window_size(), vec2(320.0, 200.0));
            let set: Vec<(&str, &Value)> = (ctx.project().unwrap().set_in_code.iter())
                .map(|(key, value)| (key.as_str(), value))
                .collect();
            assert_eq!(set, [("title", &json!("A demo")), ("window.size", &json!([320, 200]))]);
        });
}

#[test]
fn the_first_level_is_loaded_after_the_setups() {
    let start = || Game::from_project(project(r#""start": "levels/beach.json""#));
    let (beach, cave) = (beach(1), beach(2));
    let levels = [
        ("levels/beach.json", beach.as_str()),
        ("levels/cave.json", cave.as_str()),
    ];

    files(start(), &levels).run_headless_with(0, |ctx| assert_eq!(shells(ctx), [1]));

    // A setup that needs what is in it.
    files(start(), &levels)
        .try_setup(|ctx| {
            ctx.load_start_level()?;
            ctx.world.query::<&mut Shell>().for_each(|s| s.0 += 10);
            Ok(())
        })
        .run_headless_with(0, |ctx| {
            assert_eq!(shells(ctx), [11], "it isn't loaded twice");
            ctx.load_start_level().unwrap();
            assert_eq!(shells(ctx), [1], "and can begin again");
        });

    // A setup that starts somewhere else.
    files(start(), &levels)
        .try_setup(|ctx| ctx.load_scene("levels/cave.json"))
        .run_headless_with(0, |ctx| assert_eq!(shells(ctx), [2]));

    let lost = files(start(), &levels)
        .setup(|ctx| {
            ctx.world.spawn((Shell(5),));
        })
        .try_run_headless(1)
        .err()
        .unwrap();
    assert!(
        lost.to_string().contains("load_start_level"),
        "not taken away in silence: {lost}"
    );

    let missing = start().try_run_headless(1).err().unwrap();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
    assert!(missing.to_string().contains("levels/beach.json"), "{missing}");
}

#[test]
fn a_mistake_is_told_with_its_line_and_the_rest_counts() {
    let game = Game::from_project(project(
        "\"title\": \"Crab Cove\",\n\"window\": { \"size\": [0, 360] },\n\"id\": \"crab cove\",\n\"input\": \"no/keys.json\",\n\"languages\": [\"xx\"]",
    ));
    game.run_headless_with(1, |ctx| {
        assert_eq!(ctx.window_size(), vec2(1280.0, 720.0));
        let project = ctx.project().unwrap();
        assert_eq!(project.file.title.as_deref(), Some("Crab Cove"));
        let says = |a: &str, b: &str| {
            let found = project.problems.iter().any(|p| p.contains(a) && p.contains(b));
            assert!(found, "{a} {b}: {:?}", project.problems);
        };
        says("line 3: \"window.size\"", "at least 1 x 1");
        says("line 4: \"id\"", "letters");
        says("\"input\"", "no/keys.json");
        says("\"languages\"", "lang/xx.json");
        assert_eq!(project.problems.len(), 4, "{:?}", project.problems);
    });
}

#[cfg(all(feature = "physics", feature = "physics3d"))]
#[test]
fn gravity_with_two_numbers_is_2d_and_with_three_3d() {
    let flat = project(
        r#""physics": { "gravity": [0, 980], "layers": ["player", "coin", "wall"], "apart": [["player", "coin"]] }"#,
    );
    Game::from_project(flat).run_headless_with(0, |ctx| {
        assert_eq!(ctx.physics.gravity(), vec2(0.0, 980.0));
        assert_eq!(ctx.time.fixed_dt(), 1.0 / 60.0);
        let layers = ctx.world.resource::<ponko::collision::CollisionLayers>();
        assert!(!layers.touch("coin", "player") && layers.touch("player", "wall"));
    });
    let solid = r#""physics": { "gravity": [0, -9.81, 0], "apart": [["a", "b"]] }"#;
    Game::from_project(project(solid)).run_headless_with(0, |ctx| {
        assert_eq!(ctx.physics3d.gravity(), vec3(0.0, -9.81, 0.0));
        assert_eq!(ctx.time.fixed_dt(), 1.0 / 50.0);
        let problems = &ctx.project().unwrap().problems;
        assert!(problems[0].starts_with("line 2: \"physics.apart\""), "{problems:?}");
    });
    Game::from_project(project(solid))
        .physics3d(vec3(0.0, -3.0, 0.0))
        .run_headless_with(0, |ctx| {
            let set = &ctx.project().unwrap().set_in_code;
            assert_eq!(set[..], [("physics.gravity".to_string(), json!([0.0, -3.0, 0.0]))]);
        });
}

#[cfg(feature = "physics")]
#[test]
fn the_file_on_the_disk_counts_and_its_changes_do_while_it_runs() {
    let text = |settings: &str| format!("{{ \"format\": \"ponko-project\", \"version\": 1,\n{settings} }}");
    let file = std::env::temp_dir().join(format!("ponko-project-test-{}.json", std::process::id()));
    std::fs::write(
        &file,
        text(r#""title": "On the disk", "physics": { "gravity": [0, 100] }"#),
    )
    .unwrap();
    let name = file.to_str().unwrap();
    assert!(Project::read(name).is_ok());

    let old = r#"{ "format": "ponko-project", "version": 1, "title": "In the program" }"#;
    let edited = file.clone();
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = seen.clone();
    Game::from_project(Project::built_in(old, name, "crab-cove", "1.2.3"))
        .hot_reload(true)
        .headless_frame_duration(common::reload::FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            let title = ctx.project().unwrap().file.title.clone().unwrap();
            let layers = ctx.world.resource::<ponko::collision::CollisionLayers>();
            log.borrow_mut()
                .push((title, ctx.physics.gravity().y, layers.names().any(|n| n == "crab")));
            if ctx.time.sim_tick() == 2 {
                common::reload::rewrite(
                    &edited,
                    &text(r#""title": "Changed", "physics": { "gravity": [0, -50], "layers": ["crab"] }"#),
                );
            }
        })
        .run_headless(5);
    let _ = std::fs::remove_file(&file);
    let seen = seen.borrow();
    assert_eq!(seen[0], ("On the disk".to_string(), 100.0, false));
    assert_eq!(seen[4], ("Changed".to_string(), -50.0, true));
}

#[test]
fn a_change_of_the_keys_counts_at_once_and_leaves_what_the_code_and_the_player_bound() {
    use ponko::actions::{Action, ActionMap};
    use ponko::input::Key;

    let file = std::env::temp_dir().join(format!("ponko-actions-test-{}.json", std::process::id()));
    let map = |jump: Key, more: &str| {
        let mut map = ActionMap::default();
        map.button("jump", jump);
        map.button("duck", Key::C);
        map.button(more, Key::M);
        map.to_json().unwrap()
    };
    std::fs::write(&file, map(Key::Space, "map")).unwrap();
    let name = file.to_str().unwrap().to_string();
    let edited = file.clone();
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = seen.clone();
    Game::new("Keys", 1, 1)
        .hot_reload(true)
        .headless_frames(true)
        .headless_frame_duration(common::reload::FRAME)
        .setup(move |ctx: &mut Ctx| {
            ctx.load_actions(&name).unwrap();
            ctx.input.set_action("cheat", Action::button(Key::P));
        })
        .system(move |ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 2 {
                ctx.settings.rebind("duck", Key::V).unwrap();
                ctx.input.set_action("boost", Action::button(Key::B));
                common::reload::rewrite(&edited, &map(Key::J, "zoom"));
            }
            log.borrow_mut().push(ctx.input.actions().clone());
        })
        .run_headless(6);
    let _ = std::fs::remove_file(&file);
    let seen = seen.borrow();
    let last = seen.last().unwrap();
    assert_eq!(seen[0].get("jump"), Some(&Action::button(Key::Space)));
    assert_eq!(last.get("jump"), Some(&Action::button(Key::J)));
    assert_eq!(last.get("duck"), Some(&Action::button(Key::V)), "the player's");
    assert_eq!(last.get("cheat"), Some(&Action::button(Key::P)), "the code's");
    assert_eq!(last.get("boost"), Some(&Action::button(Key::B)), "and a later one");
    assert!(last.get("map").is_none() && last.get("zoom").is_some());
}

/// How hard the game is.
#[derive(ponko::reflect::Describe, Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Rules {
    /// How often a crab may be hit.
    #[field(range = 1..=9)]
    lives: u32,
    waves: Waves,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Waves {
    height: f32,
    count: u32,
}

impl Default for Rules {
    fn default() -> Self {
        let waves = Waves { height: 2.0, count: 3 };
        Self { lives: 3, waves }
    }
}

#[test]
fn a_game_has_settings_of_its_own_in_the_file() {
    let said = "\"game\": {\n\"lives\": 5,\n\"waves\": { \"count\": 8 },\n\"crabs\": 4,\n\"lifes\": \"many\" }";
    Game::from_project(project(said))
        .project_settings::<Rules>()
        .setup(|ctx| ctx.world.resource_mut::<Rules>().waves.height = 9.0)
        .run_headless_with(0, |ctx| {
            let rules = ctx.world.resource::<Rules>();
            assert_eq!((rules.lives, rules.waves.count), (5, 8));
            let project = ctx.project().unwrap();
            assert_eq!(project.problems.len(), 2, "{:?}", project.problems);
            assert!(project.problems.iter().all(|p| p.contains("no such setting")));
            let set = json!({ "game.waves": { "height": 9.0, "count": 8 } });
            let schema = ctx.schema();
            assert_eq!(schema["set_in_code"], set);
            assert_eq!(schema["game_settings"]["name"], "Rules");
            let lives = &schema["game_settings"]["schema"]["properties"]["lives"];
            assert_eq!(lives["description"], "How often a crab may be hit.");
            assert_eq!(schema["game_settings"]["default"]["lives"], 3);
        });
    let wrong = r#""game": { "lives": "many", "waves": { "height": 1, "count": 1 } }"#;
    Game::from_project(project(wrong))
        .project_settings::<Rules>()
        .run_headless_with(0, |ctx| {
            let rules = ctx.world.resource::<Rules>();
            assert_eq!((rules.lives, rules.waves.count), (3, 1), "one mistake leaves the rest");
            assert!(ctx.project().unwrap().problems[0].contains("game.lives"));
        });
    Game::new("No project", 1, 1)
        .project_settings::<Rules>()
        .run_headless_with(0, |ctx| assert_eq!(*ctx.world.resource::<Rules>(), Rules::default()));
}

#[test]
fn a_larger_window_shows_more_or_shows_it_larger() {
    let seen = |settings: &'static str| {
        let mut sizes = Vec::new();
        Game::from_project(project(settings)).run_headless_with(0, |ctx| {
            sizes.push(ctx.camera.visible_rect());
        });
        sizes.remove(0)
    };
    let whole = Rect::new(0.0, 0.0, 400.0, 300.0);
    assert_eq!(seen(r#""title": "a", "window": { "size": [400, 300] }"#), whole);
    assert_eq!(
        seen(r#""title": "a", "window": { "size": [400, 300], "fit": "scale", "resizable": false }"#),
        whole
    );
}

#[test]
fn the_window_and_the_games_settings_change_while_it_runs() {
    let text = |settings: &str| format!("{{ \"format\": \"ponko-project\", \"version\": 1,\n{settings} }}");
    let file = std::env::temp_dir().join(format!("ponko-project-live-{}.json", std::process::id()));
    std::fs::write(
        &file,
        text(r#""window": { "size": [400, 300], "fit": "scale" }, "game": { "lives": 5 }"#),
    )
    .unwrap();
    let name = file.to_str().unwrap();
    let edited = file.clone();
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = seen.clone();
    Game::from_project(Project::read(name).unwrap())
        .project_settings::<Rules>()
        .hot_reload(true)
        .headless_frame_duration(common::reload::FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            let resizable = ctx.window.settings().resizable;
            let shown = ctx.camera.visible_rect().size();
            let lives = ctx.world.resource::<Rules>().lives;
            log.borrow_mut().push((ctx.window_size(), shown, resizable, lives));
            if ctx.time.sim_tick() == 2 {
                let changed =
                    r#""window": { "size": [800, 600], "fit": "scale", "resizable": false }, "game": { "lives": 7 }"#;
                common::reload::rewrite(&edited, &text(changed));
            }
        })
        .run_headless(5);
    let _ = std::fs::remove_file(&file);
    let seen = seen.borrow();
    assert_eq!(seen[0], (vec2(400.0, 300.0), vec2(400.0, 300.0), true, 5));
    assert_eq!(seen[4], (vec2(800.0, 600.0), vec2(800.0, 600.0), false, 7));
}

#[test]
fn every_example_and_template_project_is_without_mistakes() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = 0;
    for folder in ["assets", "crates/ponko_cli/templates"] {
        for entry in std::fs::read_dir(root.join(folder)).unwrap() {
            let folder = entry.unwrap().path();
            for file in ["project.json", "assets/project.json"] {
                let Ok(text) = std::fs::read_to_string(folder.join(file)) else {
                    continue;
                };
                // What `ponko new` puts into a template.
                let text = text.replace("{{project-name}}", "crab-cove");
                let (project, problems) = ProjectFile::parse(&text).unwrap();
                assert_eq!(problems, Vec::<String>::new(), "{}", folder.display());
                assert_eq!(project.to_text(), text, "{}", folder.display());
                found += 1;
            }
        }
    }
    assert!(found >= 9, "{found}");
}
