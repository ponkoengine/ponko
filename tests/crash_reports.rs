//! Crash reports (`ponko::crash`): a panic or a fatal error writes a report
//! into the game's data folder, the game's hook gets it, and nothing in it
//! names the player.
//!
//! The panic hook is one per process: the tests take turns.

use std::io::{Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ponko::crash::{self, CrashKind, CrashReport, CrashReports};
use ponko::prelude::*;
use ponko::storage::Storage;

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn take_turn() -> std::sync::MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A fresh, empty folder for one test.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ponko-crash-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Runs a game whose first tick panics with `message`; the panic stops here.
fn crash_with(game: Game, message: String) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        game.sim_system(move |_ctx: &mut Ctx| panic!("{message}"))
            .run_headless(1);
    }));
    assert!(result.is_err(), "the game panicked");
}

fn reports_in(dir: &Path) -> Vec<String> {
    crash::saved_reports(&Storage::in_folder(dir))
}

fn read(dir: &Path, name: &str) -> String {
    String::from_utf8(Storage::in_folder(dir).read(name).unwrap()).unwrap()
}

#[test]
fn a_panic_writes_a_report_into_the_games_data_folder() {
    let _turn = take_turn();
    let dir = temp_dir("panic");
    let game = Game::new("Space Crab", 1, 1)
        .data_dir(&dir)
        .crash_reports(CrashReports::on().game_version("1.2.3"));
    crash_with(game, "the crab fell off the map".into());

    let names = reports_in(&dir);
    assert_eq!(names.len(), 1, "{names:?}");
    assert!(names[0].starts_with("crash-reports/") && names[0].ends_with(".txt"));
    let text = read(&dir, &names[0]);
    for line in [
        "Space Crab crash report",
        "kind: panic",
        "message: the crab fell off the map",
        "game version: 1.2.3",
        &format!("engine version: {}", env!("CARGO_PKG_VERSION")),
        &format!("os: {}", std::env::consts::OS),
        "gpu: not opened",
        "settings:",
        "backtrace:",
    ] {
        assert!(text.contains(line), "the report has {line:?}:\n{text}");
    }
    assert!(
        text.lines().any(|line| {
            line.starts_with("location: tests/crash_reports.rs:")
                || line.starts_with(r"location: tests\crash_reports.rs:")
        }),
        "the report locates the panic in this test:\n{text}"
    );
    let backtrace = text.split("backtrace:\n").nth(1).unwrap();
    // Every frame says where it is in the program, to name it later.
    let frames = backtrace
        .lines()
        .filter(|l| l.trim_start().starts_with(|c: char| c.is_ascii_digit()))
        .count();
    assert!(frames > 3, "a backtrace with frames:\n{text}");
    assert_eq!(backtrace.matches(" +0x").count(), frames, "{text}");
    assert!(backtrace.contains("in <game>"), "{text}");
    assert!(!backtrace.contains("panic_backtrace"), "starts at the panic:\n{text}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_report_names_no_user_and_paths_are_relative_to_the_games_folders() {
    let _turn = take_turn();
    let dir = temp_dir("private");
    let game = Game::new("t", 1, 1).data_dir(&dir).crash_reports(true);
    let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap();
    let exe_dir = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let message = format!(
        "could not read {} nor {} nor {}",
        dir.join("saves").join("slot1.json").display(),
        exe_dir.join("assets.pack").display(),
        Path::new(&home).join("Desktop").join("mod.png").display(),
    );
    crash_with(game, message);

    let text = read(&dir, &reports_in(&dir)[0]);
    let sep = std::path::MAIN_SEPARATOR;
    assert!(
        text.contains(&format!(
            "could not read <data>{sep}saves{sep}slot1.json nor <game>{sep}assets.pack nor ~{sep}Desktop{sep}mod.png"
        )),
        "{text}"
    );
    assert!(
        !text.contains(&home),
        "the home folder stays out of the report:\n{text}"
    );
    let user = Path::new(&home).file_name().unwrap().to_string_lossy().into_owned();
    if user.len() > 3 {
        assert!(
            !text.contains(&user),
            "the user's name stays out of the report:\n{text}"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_games_hook_gets_the_report_after_it_was_saved() {
    let _turn = take_turn();
    let dir = temp_dir("hook");
    let seen: Arc<Mutex<Vec<CrashReport>>> = Arc::default();
    let into = seen.clone();
    let game = Game::new("t", 1, 1)
        .data_dir(&dir)
        .crash_reports(CrashReports::on().on_crash(move |report| {
            // The file is there when the hook runs.
            assert!(report.path().is_some_and(Path::is_file));
            into.lock().unwrap().push(report.clone());
        }));
    crash_with(game, "boom".into());

    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let report = &seen[0];
    assert_eq!(report.kind(), CrashKind::Panic);
    assert_eq!(report.message(), "boom");
    assert_eq!(report.file(), Some(reports_in(&dir)[0].as_str()));
    assert_eq!(report.path(), Some(dir.join(report.file().unwrap()).as_path()));
    assert_eq!(read(&dir, report.file().unwrap()), report.text());
    let json = serde_json::to_value(report).unwrap();
    assert_eq!(json["message"], "boom");
    assert_eq!(json["kind"], "Panic");
    assert!(json.get("path").is_none(), "the absolute path stays out of the JSON");
    let _ = std::fs::remove_dir_all(dir);
}

/// What the local server got: the request line and the body.
fn serve_one_post(listener: std::net::TcpListener) -> std::thread::JoinHandle<(String, String)> {
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = stream.read(&mut buf).unwrap();
            request.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&request);
            if let Some(end) = text.find("\r\n\r\n") {
                let length: usize = text[..end]
                    .lines()
                    .find_map(|l| l.strip_prefix("Content-Length: "))
                    .unwrap()
                    .parse()
                    .unwrap();
                if request.len() >= end + 4 + length || n == 0 {
                    stream.write_all(b"HTTP/1.1 204 No Content\r\n\r\n").unwrap();
                    let text = String::from_utf8(request).unwrap();
                    let (head, body) = text.split_once("\r\n\r\n").unwrap();
                    return (head.lines().next().unwrap().to_string(), body.to_string());
                }
            }
        }
    })
}

#[test]
fn the_hook_can_send_the_report_to_a_server_the_game_names() {
    let _turn = take_turn();
    let dir = temp_dir("send");
    // The game's own server: here a local one, in this process.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = listener.local_addr().unwrap();
    let server = serve_one_post(listener);
    let send = move |report: &CrashReport| {
        let body = report.text();
        let mut stream = std::net::TcpStream::connect(endpoint).unwrap();
        let head = format!("POST /crash HTTP/1.1\r\nHost: {endpoint}\r\nContent-Type: text/plain\r\n");
        write!(stream, "{head}Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
    };
    let game = Game::new("t", 1, 1)
        .data_dir(&dir)
        .crash_reports(CrashReports::on().on_crash(send));
    crash_with(game, "sent".into());

    let (request, body) = server.join().unwrap();
    assert_eq!(request, "POST /crash HTTP/1.1");
    assert_eq!(body, read(&dir, &reports_in(&dir)[0]));
    assert!(body.contains("message: sent"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn headless_runs_write_no_reports_unless_asked() {
    let _turn = take_turn();
    let dir = temp_dir("default");
    crash_with(Game::new("t", 1, 1).data_dir(&dir), "not reported".into());
    assert!(reports_in(&dir).is_empty());
    crash_with(
        Game::new("t", 1, 1).data_dir(&dir).crash_reports(false),
        "not reported".into(),
    );
    assert!(reports_in(&dir).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn reports_end_with_the_run() {
    let _turn = take_turn();
    let dir = temp_dir("ended");
    Game::new("t", 1, 1).data_dir(&dir).crash_reports(true).run_headless(1);
    let later = catch_unwind(|| panic!("after the game"));
    assert!(later.is_err());
    assert!(crash::report("after the game").is_none());
    assert!(reports_in(&dir).is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_panic_that_follows_another_gets_no_report() {
    let _turn = take_turn();
    let dir = temp_dir("first");
    let game = Game::new("t", 1, 1)
        .data_dir(&dir)
        .crash_reports(true)
        .sim_system(|_ctx: &mut Ctx| {
            // A panic the game catches still gets a report...
            let _ = catch_unwind(|| panic!("the first"));
        });
    // ...and the ones that come before the game goes on don't.
    crash_with(game, "the second".into());
    let names = reports_in(&dir);
    assert_eq!(names.len(), 1);
    assert!(read(&dir, &names[0]).contains("message: the first"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_caught_panic_does_not_hide_a_later_crash() {
    let _turn = take_turn();
    let dir = temp_dir("caught");
    let result = catch_unwind(AssertUnwindSafe(|| {
        Game::new("t", 1, 1)
            .data_dir(&dir)
            .crash_reports(true)
            .sim_system(|ctx: &mut Ctx| {
                // A mod that panics each tick gets one report...
                let _ = catch_unwind(|| panic!("a mod"));
                // ...and what ends the game later still gets its own.
                assert!(ctx.time.sim_tick() < 20, "the real crash");
            })
            .run_headless(30);
    }));
    assert!(result.is_err());
    // The last tick's caught panic is a repeat; the game never carried on
    // after it, so it must not hide the crash either.
    let texts: Vec<String> = reports_in(&dir).iter().map(|name| read(&dir, name)).collect();
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("message: a mod")));
    assert!(texts.iter().any(|t| t.contains("message: the real crash")));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_job_that_panics_gets_one_report() {
    let _turn = take_turn();
    let dir = temp_dir("job");
    let result = catch_unwind(AssertUnwindSafe(|| {
        Game::new("t", 1, 1)
            .data_dir(&dir)
            .crash_reports(true)
            .sim_system(|_ctx: &mut Ctx| {
                ponko::streaming::Job::<()>::spawn(|| panic!("in the job")).wait();
            })
            .run_headless(1);
    }));
    assert!(result.is_err());
    let names = reports_in(&dir);
    assert_eq!(names.len(), 1);
    assert!(read(&dir, &names[0]).contains("message: in the job"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_the_newest_reports_are_kept() {
    let _turn = take_turn();
    let dir = temp_dir("kept");
    let mut storage = Storage::in_folder(&dir);
    for day in 1..=crash::KEPT + 3 {
        storage
            .write(&format!("crash-reports/2001-01-{day:02}_00-00-00.txt"), b"old")
            .unwrap();
    }
    storage.write("saves/slot1.json", b"{}").unwrap();
    crash_with(Game::new("t", 1, 1).data_dir(&dir).crash_reports(true), "new".into());
    let names = reports_in(&dir);
    assert_eq!(names.len(), crash::KEPT);
    assert!(
        read(&dir, &names[0]).contains("message: new"),
        "the new one is the newest"
    );
    assert_eq!(
        names.last().unwrap(),
        &format!("crash-reports/2001-01-{:02}_00-00-00.txt", 5),
        "the oldest went"
    );
    assert!(storage.exists("saves/slot1.json"), "other files stay");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_game_without_storage_still_gets_its_hook() {
    let _turn = take_turn();
    let seen: Arc<Mutex<Option<CrashReport>>> = Arc::default();
    let into = seen.clone();
    let game = Game::new("t", 1, 1).crash_reports(CrashReports::on().on_crash(move |report| {
        *into.lock().unwrap() = Some(report.clone());
    }));
    crash_with(game, "nowhere to save".into());
    let report = seen.lock().unwrap().take().expect("the hook ran");
    assert_eq!(report.file(), None);
    assert_eq!(report.path(), None);
    assert_eq!(report.message(), "nowhere to save");
}

#[test]
fn a_fatal_error_writes_a_report() {
    let _turn = take_turn();
    let dir = temp_dir("error");
    let failed = Game::new("t", 1, 1)
        .data_dir(&dir)
        .crash_reports(true)
        .try_setup(|_ctx| {
            Err::<(), _>(ponko::error::Error::new(
                ponko::error::ErrorKind::NotFound,
                "level1.json is missing",
            ))
        })
        .try_run_headless(1);
    assert!(failed.is_err());
    let names = reports_in(&dir);
    assert_eq!(names.len(), 1);
    let text = read(&dir, &names[0]);
    assert!(text.contains("kind: error"), "{text}");
    assert!(text.contains("level1.json is missing"), "{text}");
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(any(unix, windows))]
#[test]
fn the_last_lines_the_game_printed_are_in_the_report() {
    let _turn = take_turn();
    let dir = temp_dir("log");
    let game = Game::new("t", 1, 1).data_dir(&dir).crash_reports(true);
    let result = catch_unwind(AssertUnwindSafe(|| {
        game.run_headless_with(1, |_ctx: &mut Ctx| -> () {
            // Straight to the process's standard error (the test harness
            // keeps what `eprintln!` prints for itself).
            let mut err = std::io::stderr();
            for i in 0..crash::LOG_LINES + 5 {
                writeln!(err, "loading level part {i}").unwrap();
            }
            panic!("after the log");
        });
    }));
    assert!(result.is_err());
    let text = read(&dir, &reports_in(&dir)[0]);
    let log = text
        .split("log lines:\n")
        .nth(1)
        .unwrap_or_else(|| panic!("a log:\n{text}"));
    assert!(
        log.contains(&format!("loading level part {}", crash::LOG_LINES + 4)),
        "{text}"
    );
    assert!(!log.contains("loading level part 4\n"), "only the last lines:\n{text}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Runs `game`, whose setup panics after `before_panic`; hands back the report its hook got
/// (the engine's own default hook has run by then) and how long the whole run took.
fn report_from_a_run(dir: &Path, before_panic: impl FnOnce() + 'static) -> (CrashReport, std::time::Duration) {
    let seen: Arc<Mutex<Vec<CrashReport>>> = Arc::default();
    let into = seen.clone();
    let game = Game::new("t", 1, 1)
        .data_dir(dir)
        .crash_reports(CrashReports::on().on_crash(move |report| into.lock().unwrap().push(report.clone())));
    let started = std::time::Instant::now();
    let result = catch_unwind(AssertUnwindSafe(|| {
        game.run_headless_with(1, move |_ctx: &mut Ctx| -> () {
            before_panic();
            panic!("for the report");
        });
    }));
    let wall = started.elapsed();
    assert!(result.is_err(), "the game panicked");
    let mut seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    (seen.remove(0), wall)
}

#[test]
fn uptime_is_the_time_the_run_took_and_the_saved_text_says_the_same() {
    let _turn = take_turn();
    let dir = temp_dir("uptime");
    let (report, wall) = report_from_a_run(&dir, || std::thread::sleep(std::time::Duration::from_millis(60)));
    let uptime = report.uptime_secs();
    assert!(uptime >= 0.06, "the run slept 60 ms before it crashed: {uptime}");
    assert!(
        uptime <= wall.as_secs_f64(),
        "never more than the wall-clock time around the run: {uptime} against {wall:?}"
    );
    // The text file, and the report's own text, print it to one decimal.
    let saved = read(&dir, report.file().unwrap());
    let line = saved
        .lines()
        .find_map(|l| l.strip_prefix("uptime: "))
        .unwrap_or_else(|| panic!("an uptime line:\n{saved}"));
    assert_eq!(line, format!("{uptime:.1} s"));
    assert_eq!(saved, report.text());
    let _ = std::fs::remove_dir_all(dir);
}

/// The numbers of the `loading level part N` lines in a log, in the order they appear.
fn level_parts(log: &[String]) -> Vec<usize> {
    numbered(log, "loading level part ")
}

/// The numbers after `prefix` in the lines of `log` that have it, in order.
fn numbered(log: &[String], prefix: &str) -> Vec<usize> {
    log.iter()
        .filter_map(|line| line.rsplit(prefix).next().filter(|_| line.contains(prefix)))
        .map(|n| n.trim().parse().unwrap_or_else(|_| panic!("a number in {n:?}")))
        .collect()
}

#[cfg(any(unix, windows))]
#[test]
fn the_log_keeps_only_the_newest_lines_oldest_first() {
    let _turn = take_turn();
    let dir = temp_dir("log-accessor");
    let extra = 7;
    let (report, _) = report_from_a_run(&dir, move || {
        // Straight to the process's standard error, as the test above does.
        let mut err = std::io::stderr();
        for i in 0..crash::LOG_LINES + extra {
            writeln!(err, "loading level part {i}").unwrap();
        }
    });
    let Some(log) = report.log() else {
        eprintln!("skipped: this system did not let the game keep its log");
        return;
    };
    assert!(log.len() <= crash::LOG_LINES, "at most LOG_LINES lines: {}", log.len());
    let parts = level_parts(log);
    let newest = crash::LOG_LINES + extra - 1;
    assert_eq!(parts.last(), Some(&newest), "the newest line we printed is kept");
    assert!(
        parts.windows(2).all(|w| w[1] == w[0] + 1),
        "oldest first, with no gaps: {parts:?}"
    );
    assert!(
        parts[0] >= extra,
        "the oldest lines were dropped, the first kept is part {}",
        parts[0]
    );
    assert!(
        !log.iter().any(|l| l.ends_with("loading level part 0")),
        "the very first line is gone"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(any(unix, windows))]
#[test]
fn a_few_lines_are_all_kept_and_the_last_one_printed_is_among_the_last() {
    let _turn = take_turn();
    let dir = temp_dir("log-short");
    // Its own words: the log is the whole process's, so the lines the test
    // before printed (`loading level part 105`, ...) can be among the last
    // five too when the test harness's own lines between them come late.
    let (report, _) = report_from_a_run(&dir, || {
        let mut err = std::io::stderr();
        for i in 0..3 {
            writeln!(err, "loading short level part {i}").unwrap();
        }
    });
    let Some(log) = report.log() else {
        eprintln!("skipped: this system did not let the game keep its log");
        return;
    };
    let tail = &log[log.len().saturating_sub(5)..];
    assert_eq!(
        numbered(tail, "loading short level part "),
        [0, 1, 2],
        "all three, in order, near the end: {tail:?}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
