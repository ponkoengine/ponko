//! The control endpoint of a program that isn't a game (`ponko::endpoint`),
//! over TCP as a tool uses it.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ponko::endpoint::{About, Asked, Endpoint, Page};
use serde_json::{Value, json};

struct Client {
    stream: BufReader<TcpStream>,
    token: String,
}

impl Client {
    fn of(file: &std::path::Path) -> Self {
        let about: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        let stream = TcpStream::connect(("127.0.0.1", about["port"].as_u64().unwrap() as u16)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        Self {
            stream: BufReader::new(stream),
            token: about["token"].as_str().unwrap().into(),
        }
    }

    fn send(&mut self, method: &str, more: Value) {
        let mut request = json!({ "id": 7, "token": self.token, "method": method });
        request
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        writeln!(self.stream.get_mut(), "{request}").unwrap();
    }

    fn reply(&mut self) -> Value {
        let mut line = String::new();
        self.stream.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
}

/// One folder for all tests of this file: the variable is the process's.
fn folder() -> PathBuf {
    static FOLDER: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let folder = FOLDER.get_or_init(|| {
        let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("endpoint_instances");
        // SAFETY: nothing else of this process reads or writes the
        // environment before the first test got past here.
        unsafe { std::env::set_var("PONKO_INSTANCES_DIR", &folder) };
        folder
    });
    folder.clone()
}

fn about(name: &str) -> About {
    About {
        name: name.into(),
        kind: "tool".into(),
        ..About::default()
    }
}

/// Waits for what another thread does a moment later.
fn until(done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < end, "it never came");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn soon(endpoint: &Endpoint) -> Asked {
    endpoint.wait(Duration::from_secs(10)).expect("a request came")
}

#[test]
fn a_program_answers_in_its_own_time_and_says_what_it_is() {
    let folder = folder();
    let woken = Arc::new(AtomicUsize::new(0));
    let wakes = woken.clone();
    let mut endpoint = Endpoint::open(&about("Map maker"), "the map maker", move || {
        wakes.fetch_add(1, Ordering::SeqCst);
    })
    .unwrap();
    let file = endpoint.file().unwrap().to_path_buf();
    assert!(file.starts_with(&folder));
    assert!(endpoint.next().is_none());

    let mut client = Client::of(&file);
    client.send("maps.list", json!({ "params": { "limit": 2 } }));
    let asked = soon(&endpoint);
    assert_eq!((asked.method(), &asked.params()["limit"]), ("maps.list", &json!(2)));
    until(|| woken.load(Ordering::SeqCst) == 1);
    assert_eq!(endpoint.connections(), 1);
    asked.answer(Ok(json!(["reef"])));
    assert_eq!(client.reply(), json!({ "id": 7, "result": ["reef"] }));

    // The program's own, not what this process printed.
    client.send("logs.get", json!({}));
    let asked = soon(&endpoint);
    assert_eq!(asked.method(), "logs.get");
    asked.answer(Err("no logs here".into()));
    assert_eq!(client.reply()["error"], "no logs here");

    let mut now = about("Map maker");
    now.folder = Some("/maps".into());
    endpoint.say(&now);
    let said: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!((&said["cwd"], &said["kind"]), (&json!("/maps"), &json!("tool")));

    drop(client);
    until(|| endpoint.connections() == 0);
    drop(endpoint);
    assert!(!file.exists());
}

#[test]
fn what_nobody_waits_for_any_more_is_not_carried_out() {
    folder();
    let endpoint = Endpoint::open(&about("Busy"), "the map maker", || {}).unwrap();
    let mut client = Client::of(endpoint.file().unwrap());
    client.send("maps.clear", json!({ "wait_secs": 0.05 }));
    let error = client.reply()["error"].as_str().unwrap().to_string();
    assert!(
        error.contains("the map maker has been busy") && !error.contains("read_logs"),
        "{error}"
    );
    assert!(endpoint.next().is_none());

    client.send("maps.list", json!({}));
    drop(soon(&endpoint));
    assert_eq!(client.reply()["error"], "the map maker is shutting down");
}

#[test]
fn a_stranger_is_not_counted_and_reaches_nothing() {
    folder();
    let endpoint = Endpoint::open(&about("Closed"), "the map maker", || {}).unwrap();
    let mut client = Client::of(endpoint.file().unwrap());
    client.token = "guess".into();
    client.send("maps.clear", json!({}));
    assert!(client.reply()["error"].as_str().unwrap().contains("token"));
    assert_eq!(endpoint.connections(), 0);
    assert!(endpoint.next().is_none());
}

#[test]
fn a_long_list_is_answered_page_by_page() {
    let mut page = Page::of(&json!({ "offset": 1, "limit": 1 })).unwrap();
    for name in ["reef", "cave", "sand"] {
        page.next(|| Ok(json!(name))).unwrap();
    }
    let answer = json!({ "total": 3, "offset": 1, "next_offset": 2, "maps": ["cave"] });
    assert_eq!(page.answer("maps"), answer);
}

#[test]
fn files_that_requests_name_stay_in_the_folder() {
    use ponko::endpoint::{file_in, new_file};
    let folder = std::env::temp_dir().join(format!("ponko-endpoint-files-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    assert_eq!(
        file_in(&folder, "levels/a.json", "json").unwrap(),
        folder.join("levels/a.json")
    );
    for bad in ["../a.json", "/etc/a.json", ".a.json", "a.png", ""] {
        assert!(file_in(&folder, bad, "json").is_err(), "{bad:?}");
    }
    let made = new_file(&folder, Some("shots/a.png"), "png").unwrap();
    assert!(made.is_file());
    let again = new_file(&folder, Some("shots/a.png"), "png").unwrap_err();
    assert!(again.contains("already exists"), "{again}");
    let other = new_file(&folder, None, "png").unwrap();
    assert!(other.is_file());
    std::fs::remove_file(other).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
}
