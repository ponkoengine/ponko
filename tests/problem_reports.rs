//! Problem reports: the player makes a file, and the developer's game goes
//! to the moment in it.

use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

use ponko::d2::Transform;
use ponko::device::Device;
use ponko::prelude::*;
use ponko::problem_reports::{ENV_OPEN, FOLDER, ProblemReport, ProblemReports};
use ponko::ui::UiAccessAction;

/// The crab walks a unit each tick, and holds a file of the player's.
fn crab_quest(dir: &Path) -> Game {
    Game::new("Crab Quest!", 640, 480)
        .data_dir(dir)
        .headless_frames(true)
        .sim_system(|ctx: &mut Ctx| {
            ctx.world.query::<&mut Transform>().for_each(|t| t.position.x += 1.0);
        })
}

#[derive(Component, serde::Serialize, serde::Deserialize, Default)]
struct Note(String);

struct Opened;

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ponko-problem-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn press(ctx: &mut Ctx, name: &str) {
    let node = ctx.ui.find(name).unwrap_or_else(|| panic!("{name} is shown"));
    ctx.ui.push_access_action(UiAccessAction::Activate(node));
}

/// Everything in the dialog has its room, is readable and can be reached.
fn fits(ctx: &Ctx) {
    let dialog = ctx.ui.top_screen().expect("a dialog is open");
    let flaws = ctx.ui.check(dialog, &Device::STEAM_DECK.limits());
    assert!(flaws.is_empty(), "{flaws:?}");
}

/// Plays until the report is made; `wants` switches parts of it.
fn report(dir: &Path, wants: fn(&mut Ctx)) -> ProblemReport {
    let sent: Arc<Mutex<Vec<ProblemReport>>> = Arc::default();
    let to = sent.clone();
    let reports =
        ProblemReports::on_key(Key::F8)
            .game_version("1.4")
            .send_button("Send to Crab Studio", move |_ctx, report| {
                to.lock().unwrap().push(report.clone());
            });
    let mut frame = 0;
    crab_quest(dir)
        .problem_reports(reports)
        .system(move |ctx: &mut Ctx| {
            frame += 1;
            match frame {
                5 => ctx.report_problem(),
                8 => {
                    assert!(ctx.time.is_paused(), "the question stops the game");
                    let words = ctx.ui.find("ponko.report.words").unwrap();
                    ctx.ui.set_text(words, "I fell through the floor");
                    fits(ctx);
                    wants(ctx);
                }
                10 => press(ctx, "ponko.report.make"),
                13 => {
                    fits(ctx);
                    press(ctx, "ponko.report.send");
                }
                16 => press(ctx, "ponko.report.back"),
                19 => assert!(!ctx.time.is_paused(), "the game goes on"),
                _ => {}
            }
        })
        .run_headless_with(20, |ctx| {
            ctx.world.reflect::<Note>();
            let home = std::env::home_dir().unwrap().join("crab.png");
            let note = Note(home.to_str().unwrap().to_string());
            ctx.world.spawn((Transform::default(), note));
        });
    let mut sent = sent.lock().unwrap();
    assert_eq!(sent.len(), 1, "sent once, when the player pressed the button");
    sent.remove(0)
}

/// Which files are named in the zip.
fn has(report: &ProblemReport, name: &str) -> bool {
    report.bytes().windows(name.len()).any(|w| w == name.as_bytes())
}

#[test]
fn a_player_makes_a_file_and_the_game_goes_to_its_moment() {
    let dir = temp_dir("make");
    let report = report(&dir, |_| {});
    assert_eq!(report.words(), "I fell through the floor");
    assert!(report.name().starts_with("crab-quest-report-20"), "{}", report.name());
    assert!(has(&report, "world.json") && has(&report, "input.json"));
    let path = report.path().unwrap();
    assert_eq!(path.parent().unwrap(), dir.join(FOLDER));
    assert_eq!(std::fs::read(path).unwrap(), report.bytes());

    // A new start of the game, as `ponko open-report` does it.
    let opened = Command::new(std::env::current_exe().unwrap())
        .args(["the_game_that_opens_a_report", "--exact", "--ignored", "--nocapture"])
        .env(ENV_OPEN, path)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&opened.stderr);
    assert!(opened.status.success(), "{said}");
    assert!(
        said.contains("version 1.4") && said.contains("I fell through the floor"),
        "{said}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
#[ignore = "started by the test above"]
fn the_game_that_opens_a_report() {
    // What the game does after a load of its own.
    let reports = ProblemReports::from_the_menu().when_opened(|ctx| {
        assert_eq!(ctx.world.query::<&Note>().iter().count(), 1, "the world is there");
        ctx.world.insert_resource(Opened);
    });
    let mut world = crab_quest(&temp_dir("open"))
        .problem_reports(reports)
        .run_headless_with(1, |ctx| {
            ctx.world.reflect::<Note>();
        });
    assert!(world.get_resource::<Opened>().is_some());
    let mut found = Vec::new();
    world
        .query::<(&Transform, &Note)>()
        .for_each(|(t, note)| found.push((t.position.x, note.0.clone())));
    // Five ticks before the report and one here; the name of the player's
    // home folder isn't in it.
    assert_eq!(found, [(6.0, format!("~{}crab.png", std::path::MAIN_SEPARATOR))]);
}

#[test]
fn what_the_player_leaves_out_is_not_in_the_file() {
    let dir = temp_dir("leave");
    let report = report(&dir, |ctx| {
        for part in ["ponko.report.world", "ponko.report.input"] {
            press(ctx, part);
        }
    });
    assert!(has(&report, "report.json"));
    assert!(!has(&report, "world.json") && !has(&report, "input.json"));
    std::fs::remove_dir_all(&dir).unwrap();
}
