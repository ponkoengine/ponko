//! What the engine and the game have to say, for the screen and for tools.
mod common;

use std::sync::{Arc, Mutex};

use ponko::messages::{Level, Message, all};
use ponko::prelude::*;

/// The messages about something named `part`, which no other test has.
fn about(part: &str) -> Vec<Message> {
    let is_it = |m: &Message| m.text.contains(part) || m.source.as_ref().is_some_and(|s| s.contains(part));
    all().into_iter().filter(is_it).collect()
}

const SHADER: &str = "fn surface(in: Surface) -> Surface {\n    var s = in;\n    return s;\n}\n";

const LEVEL: &str = r#"<map orientation="orthogonal" width="1" height="1" tilewidth="8" tileheight="8">
<objectgroup id="1" name="Crabs"><object id="1" x="4" y="4"><point/></object></objectgroup></map>"#;

#[derive(serde::Deserialize)]
struct Tuning {
    #[allow(dead_code)]
    speed: f32,
}

/// Breaks a file of each kind while the game runs, and repairs it.
#[test]
fn a_mistake_in_a_file_is_an_error_until_the_file_loads_again() {
    let dir = std::env::temp_dir().join(format!("ponko-messages-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut wave =
        b"RIFF\x2c\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x08\0\0\0".to_vec();
    wave.extend([0; 8]);
    let files = [
        ("tuning.json", b"{\"speed\": 2.0}".to_vec(), b"{\"speed\": 2.0".to_vec()),
        (
            "water.wgsl",
            SHADER.into(),
            SHADER.replace("var s = in", "var s = inn").into(),
        ),
        ("drip.wav", wave, b"RIFF".to_vec()),
        ("yard.tmx", LEVEL.into(), b"<map".to_vec()),
    ];
    let files = files.map(|(name, good, bad)| (dir.join(name), good, bad));
    for (file, good, _) in &files {
        std::fs::write(file, good).unwrap();
    }
    let names: Vec<String> = files
        .iter()
        .map(|(file, ..)| file.to_str().unwrap().to_string())
        .collect();
    let seen: Arc<Mutex<Vec<Vec<Vec<Message>>>>> = Arc::default();
    let (log, asked) = (seen.clone(), names.clone());
    Game::new("messages", 1, 1)
        .hot_reload(true)
        .headless_frame_duration(common::reload::FRAME)
        .sim_system(move |ctx: &mut Ctx| {
            log.lock().unwrap().push(asked.iter().map(|name| about(name)).collect());
            for (file, good, bad) in &files {
                match ctx.time.sim_tick() {
                    1 => common::reload::rewrite(file, bad),
                    3 => common::reload::rewrite(file, good),
                    _ => {}
                }
            }
        })
        .run_headless_with(6, move |ctx| {
            ctx.assets.load_resource::<Tuning>(&mut ctx.world, &names[0]);
            #[cfg(feature = "3d")]
            {
                let shader = ctx.gfx.load_shader(&names[1]);
                ctx.gfx
                    .create_material(ponko::render::MaterialDesc::default().with_shader(shader));
            }
            ctx.audio.load_sound(&names[2]);
            ctx.spawn_level(&names[3], Vec2::ZERO).unwrap();
        });
    let seen = seen.lock().unwrap();
    for (i, name) in ["tuning.json", "water.wgsl", "drip.wav", "yard.tmx"]
        .into_iter()
        .enumerate()
    {
        if name == "water.wgsl" && !cfg!(feature = "3d") {
            continue; // Materials, and so their shaders, are 3D.
        }
        if name == "drip.wav" && !cfg!(feature = "audio") {
            continue; // Nothing reads what it holds.
        }
        let levels = |tick: usize| seen[tick][i].iter().map(|m| m.level).collect::<Vec<_>>();
        assert_eq!(levels(0), [], "{name} is all right at first");
        assert_eq!(levels(2), [Level::Error], "{name}: {:?}", seen[2][i]);
        assert_eq!(levels(3), [Level::Error], "{name} is still wrong");
        assert_eq!(levels(4), [Level::Done], "{name}: {:?}", seen[4][i]);
    }
    if cfg!(feature = "3d") {
        let shader = seen[2][1][0].place().unwrap();
        assert!(shader.ends_with("water.wgsl:2"), "{shader}");
    }
    let data = seen[2][0][0].place().unwrap();
    assert!(data.ends_with("tuning.json:1"), "{data}");
}

#[test]
fn a_game_says_things_of_its_own_and_the_same_thing_counts_up() {
    for _ in 0..3 {
        ponko::warn!("no spawn point in {}", "levels/nowhere.json");
    }
    ponko::error!("levels/nowhere.json:7: no floor");
    let said = about("levels/nowhere.json");
    let said: Vec<_> = said.iter().map(|m| (m.level, m.count, m.place())).collect();
    let place = Some("levels/nowhere.json:7".to_string());
    assert_eq!(said, [(Level::Warn, 3, None), (Level::Error, 1, place)]);
}

/// What is said about `part`, in one line each.
fn said(part: &str) -> Vec<String> {
    about(part).into_iter().map(|m| m.text).collect()
}

#[test]
fn an_action_nobody_bound_is_said_once_with_the_right_name() {
    Game::new("messages", 1, 1)
        .sim_system(|ctx: &mut Ctx| {
            if ctx.time.sim_tick() == 10 {
                ctx.input.set_action("dash later", Action::button(Key::X));
            }
            assert!(!ctx.input.action_pressed("grapple jupm"));
            assert!(!ctx.input.action_down("dash later"));
            assert!(ctx.input.try_action_id("only some games").is_err());
        })
        .run_headless_with(90, |ctx| {
            let mut map = ActionMap::default();
            map.button("grapple jump", Key::Space);
            ctx.input.set_actions(map);
        });
    assert_eq!(
        said("grapple jupm"),
        [
            "the game asks for the action \"grapple jupm\", but no action is called that (did you mean \"grapple jump\"?)"
        ]
    );
    assert!(said("dash later").is_empty(), "it was bound in time");
    assert!(said("only some games").is_empty(), "it was only looked for");
}

#[test]
fn an_action_no_button_has_is_said_once_with_the_right_name() {
    use ponko::ui::{Ui, UiInput, UiLayout};
    let mut ui = Ui::default();
    let shop = ui.root().layout(UiLayout::fill()).id();
    ui.button(shop, "Buy").action("buy the sword");
    ui.push_modeless(shop);
    for _ in 0..90 {
        ui.frame(vec2(320.0, 240.0), &UiInput::default());
        assert!(!ui.action(shop, "buy the sowrd"));
        assert!(!ui.action(shop, "buy the sword"));
        // Not every game has one to go on with.
        assert!(!ui.action(shop, "continue the last run"));
    }
    let text = said("buy the sowrd");
    assert_eq!(text.len(), 1, "{text:?}");
    assert!(text[0].ends_with("(did you mean \"buy the sword\"?)"), "{text:?}");
    assert!(said("continue the last run").is_empty());
}

#[test]
fn a_clip_a_2d_skeleton_lacks_is_said_once_with_the_right_name() {
    use ponko::skeleton2d::{Clip, Skeleton, SkeletonData};
    let mut data = SkeletonData::new();
    data.add_clip(Clip::new("run to the left", 1.0));
    let mut crab = Skeleton::new(Arc::new(data));
    for _ in 0..3 {
        assert!(!crab.play("rnu to the left"));
    }
    assert!(crab.play("run to the left"));
    let text = said("rnu to the left");
    assert_eq!(text.len(), 1, "{text:?}");
    assert!(text[0].ends_with("(did you mean \"run to the left\"?)"), "{text:?}");
}
