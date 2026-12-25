//! On the engine this crate is part of, and on small texts.
use super::*;

fn engine() -> Value {
    json!({ "cwd": Path::new(env!("CARGO_MANIFEST_DIR")).join("../..") })
}

fn ask(library: &Library, query: &str, within: Option<&str>) -> Vec<String> {
    let mut args = engine();
    args["query"] = json!(query);
    args["within"] = json!(within);
    let answer = library.search(&args).unwrap();
    let results = answer["results"].as_array().unwrap();
    results.iter().map(|r| r["at"].as_str().unwrap().to_string()).collect()
}

#[test]
fn questions_find_what_answers_them() {
    let library = Library::default();
    // The question, where to look, and what has to be among the first three.
    for (query, within, wanted) in [
        ("keep_seconds", None, "Rewind::keep_seconds"),
        ("Rewind::back()", None, "Rewind::back"),
        ("d3::UiPanel", None, "UiPanel3D"),
        (
            "camera follows the player",
            None,
            "guide/cookbook/camera#follow-the-player",
        ),
        (
            "shake the screen when hit",
            Some("guide"),
            "guide/cookbook/camera#shake-the-screen",
        ),
        ("coyote time", Some("rust"), "Character2D::coyote_time"),
        ("play a sound at a position", Some("cpp"), "ponko::ctx::play_sound_at"),
        ("how do I save the game in slots", None, "Ctx::save_slot"),
    ] {
        let found = ask(&library, query, within);
        let first = &found[..found.len().min(3)];
        assert!(first.iter().any(|at| at == wanted), "{query}: {found:?}");
    }
    assert!(
        ask(&library, "the of and", None).is_empty(),
        "no word that says anything"
    );
}

#[test]
fn what_was_found_can_be_read() {
    let library = Library::default();
    let read = |at: &str| {
        let mut args = engine();
        args["at"] = json!(at);
        library.read(&args)
    };
    let rewind = read("Rewind").unwrap();
    let item = &rewind["items"][0];
    assert_eq!(item["signature"], "pub struct Rewind");
    let members = item["members"].as_array().unwrap();
    let back = members
        .iter()
        .find(|m| m.as_str().unwrap().starts_with("pub fn back(&mut self, ticks: u32)"));
    assert!(back.is_some(), "{members:?}");
    assert!(item["source"].as_str().unwrap().contains("rewind.rs:"));

    // With the example that the chapter includes, in both languages.
    let section = read("guide/cookbook/camera#follow-the-player").unwrap();
    let text = section["text"].as_str().unwrap();
    assert!(
        text.contains("FollowCamera::default()") && text.contains("ponko::follow_camera2d"),
        "{text}"
    );
    assert_eq!(
        section["url"],
        "https://ponko.dev/guide/cookbook/camera.html#follow-the-player"
    );
    // A link works too.
    assert_eq!(read(section["url"].as_str().unwrap()).unwrap()["at"], section["at"]);

    // A long chapter says what else there is.
    let chapter = read("guide/ui").unwrap();
    assert!(chapter["text"].as_str().unwrap().len() < LONGEST + 10);
    assert!(chapter["more"].as_array().is_some_and(|more| more.len() > 5));
    assert!(read("guide").unwrap()["chapters"].as_array().unwrap().len() > 50);

    // A name that is nearly right.
    let error = read("Rewind::go_back").unwrap_err();
    assert!(error.contains("Rewind::back"), "{error}");
    let error = read("guide/rewind#nothing").unwrap_err();
    assert!(error.contains("guide/rewind#in-a-game"), "{error}");
}

#[test]
fn every_section_of_the_guide_and_every_item_has_an_address_of_its_own() {
    let engine = Engine::at(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), None);
    let docs = Docs::read_from(&engine.files(), 0);
    let mut seen = HashSet::new();
    for passage in docs.passages.iter().filter(|p| p.part == Part::Guide) {
        assert!(seen.insert(&passage.at), "{} is there twice", passage.at);
    }
    // Links between chapters go to sections by the same ids.
    for at in [
        "guide/rewind#in-a-game",
        "guide/ui#ui-on-surfaces-in-the-world",
        "guide/control#long-lists",
    ] {
        assert!(seen.contains(&at.to_string()), "{at}");
    }
    let count = |part: Part| docs.passages.iter().filter(|p| p.part == part).count();
    assert!(count(Part::Rust) > 5_000 && count(Part::Cpp) > 1_000);
}

#[test]
fn items_are_read_with_their_names_and_whole_signatures() {
    let source = "\
/// A thing.
///
/// ```
/// # hidden();
/// shown();
/// ```
#[derive(Clone)]
pub struct Thing<T> {
    /// How many.
    pub many: Vec<(u32, T)>,
    secret: u32,
}

impl<T: Fn(u32) -> bool> Thing<T> {
    /// Makes one.
    #[must_use]
    pub const fn new(
        many: u32,
        of: T,
    ) -> Result<Self, Error>
    where
        T: Clone,
    {
        /// Not an item.
        let x = 1;
    }

    /// For the engine.
    #[doc(hidden)]
    pub fn hidden(&self) {}
}

impl<T> Drop for Thing<T> {
    /// Not looked for.
    fn drop(&mut self) {}
}

/// Which.
pub enum Kind {
    /// The first.
    One,
    /// With more.
    Two { deep: u32 },
}

/// Not public.
struct Private;
";
    let mut passages = Vec::new();
    api::read_rust(Path::new("thing.rs"), source, &mut passages, &mut HashMap::new());
    let found: Vec<(&str, &str)> = passages.iter().map(|p| (p.at.as_str(), p.signature.as_str())).collect();
    assert_eq!(
        found,
        [
            ("Thing", "pub struct Thing<T>"),
            ("Thing::many", "pub many: Vec<(u32, T)>"),
            (
                "Thing::new",
                "pub const fn new(many: u32, of: T,) -> Result<Self, Error> where T: Clone"
            ),
            ("Kind", "pub enum Kind"),
            ("Kind::One", "One"),
            ("Kind::Two", "Two"),
        ]
    );
    assert_eq!(passages[0].text, "A thing.\n\n```\nshown();\n```");
    assert_eq!(passages[0].line, 8);
}

#[test]
fn words_are_compared_without_their_endings() {
    assert_eq!(
        words("How does the UiPanel3D keep_seconds?"),
        ["ui", "panel3d", "keep", "second"]
    );
    for (a, b) in [
        ("rewinding", "rewinds"),
        ("stopped", "stop"),
        ("moving", "moves"),
        ("slots", "slot"),
    ] {
        assert_eq!(words(a), words(b));
    }
}
