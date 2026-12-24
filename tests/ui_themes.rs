//! Theme files (`"format": "ponko-ui-theme"`) and named styles: one word gives
//! a node its look, from code and from a UI file, and a saved file changes it.

#[path = "common/reload.rs"]
mod reload;

use std::path::PathBuf;

use ponko::prelude::*;
use ponko::ui::{ScreenMode, Ui, UiId, UiInput, UiLayout, UiTheme};

const VIEW: Vec2 = Vec2::new(800.0, 600.0);

struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("ponko-ui-themes-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// Writes a theme with these keys and gives its name.
    fn theme(&self, name: &str, keys: &str) -> String {
        self.write(
            name,
            &format!("{{ \"format\": \"ponko-ui-theme\", \"version\": 1,\n{keys} }}"),
        )
    }

    /// Writes a screen with these children of a panel.
    fn screen(&self, name: &str, top: &str, children: &str) -> String {
        let text = format!(
            "{{ \"format\": \"ponko-ui\", \"version\": 1, {top}
            \"root\": {{ \"kind\": \"panel\", \"children\": [ {children} ] }} }}"
        );
        self.write(name, &text)
    }

    fn write(&self, name: &str, text: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const MAIN: &str = r##""base": "dark",
"colors": { "accent": "#00aaff", "danger": "#c0392b" },
"text_size": 20, "radius": 4,
"styles": {
  "button": { "radius": 9, "text_size": 22, "focused": { "background": "#111122", "border": "#ffffff", "border_width": 3 } },
  "danger": { "based_on": "button", "background": "danger", "disabled": { "color": "#808080" } },
  "loud": { "based_on": "danger", "text_size": 40, "hover": "#ff0000", "pressed": { "background": "#00ff00", "scale": 0.5 } },
  "card": { "padding": 16, "background": "#203040" }
}"##;

#[test]
fn a_style_is_looked_up_in_the_node_the_style_its_bases_the_widget_and_the_theme() {
    let folder = Folder::new("order");
    let mut ui = Ui::default();
    let root = ui.root().id();
    // Whichever comes first, the theme or the node.
    let early = ui.button(root, "Early").style("danger").id();
    let theme = folder.theme("main.theme.json", MAIN);
    ui.load_theme(&theme);
    assert_eq!(ui.file_problems(&theme), [""; 0]);
    let plain = ui.button(root, "Plain").id();
    let danger = ui.button(root, "Delete").style("danger").id();
    let loud = ui.button(root, "Delete all").style("loud").color(Color::YELLOW).id();
    let label = ui.label(root, "Gold").id();
    let paint = |ui: &Ui, id| ui.paint(id).unwrap();

    assert_eq!((ui.theme().accent, ui.theme().text_size), (Color::hex(0x00aaff), 20.0));
    assert_eq!(paint(&ui, label).font_size, 20.0, "the theme");
    assert_eq!(paint(&ui, plain).font_size, 22.0, "the widget's style");
    assert_eq!(paint(&ui, plain).background, ui.theme().control);
    assert_eq!(paint(&ui, danger).background, Color::hex(0xc0392b), "the style");
    assert_eq!(paint(&ui, danger).font_size, 22.0, "what it is based on");
    assert_eq!(paint(&ui, early), paint(&ui, danger));
    assert_eq!(paint(&ui, loud).background, Color::hex(0xc0392b), "two steps up");
    assert_eq!(paint(&ui, loud).font_size, 40.0);
    assert_eq!(paint(&ui, loud).hover, Color::hex(0xff0000));
    assert_eq!(paint(&ui, loud).color, Color::YELLOW, "the node itself");
    // A fill alone brings what goes with it: it lights up in its own colour.
    let hover = paint(&ui, danger).hover;
    assert!(hover != ui.theme().hover && hover.r > hover.b, "{hover:?}");

    ui.set_style(loud, "");
    assert_eq!(ui.style(loud), Some(""));
    assert_eq!(paint(&ui, loud).font_size, 22.0, "as its widget again");
    assert_eq!(paint(&ui, loud).color, Color::YELLOW);
    assert_eq!(ui.theme_color("danger"), Some(Color::hex(0xc0392b)));
}

#[test]
fn a_card_has_room_inside_unless_the_node_says_its_own() {
    let folder = Folder::new("card");
    let mut ui = Ui::default();
    ui.load_theme(&folder.theme("main.theme.json", MAIN));
    let root = ui.root().layout(UiLayout::fill()).id();
    let mut inside = |build: &dyn Fn(ponko::ui::UiBuilder) -> UiId| {
        let card = build(ui.panel(root));
        let label = ui.label(card, "x").id();
        ui.push_modeless(root);
        ui.layout(VIEW);
        let at = ui.rect(label).unwrap().min - ui.rect(card).unwrap().min;
        ui.pop_screen();
        at
    };
    let fixed = UiLayout::fixed(200.0, 100.0);
    assert_eq!(
        inside(&|b| b.style("card").layout(fixed.clone()).id()),
        Vec2::splat(16.0)
    );
    assert_eq!(
        inside(&|b| b.layout(fixed.clone()).style("card").id()),
        Vec2::splat(16.0)
    );
    let own = fixed.clone().padding(5.0);
    assert_eq!(inside(&|b| b.layout(own.clone()).style("card").id()), Vec2::splat(5.0));
    // None at all is its own too.
    let none = fixed.clone().padding(0.0);
    assert_eq!(inside(&|b| b.layout(none.clone()).style("card").id()), Vec2::ZERO);
    assert_eq!(inside(&|b| b.style("card").layout(none.clone()).id()), Vec2::ZERO);
}

#[test]
fn a_ui_file_names_styles_and_colours_and_can_have_a_theme_of_its_own() {
    let folder = Folder::new("files");
    let mut ui = Ui::default();
    ui.load_theme(&folder.theme("main.theme.json", MAIN));
    folder.theme(
        "shop.theme.json",
        r##""base": "light", "styles": { "danger": { "background": "#ff00ff" } }"##,
    );
    let children = r#"{ "kind": "button", "name": "delete", "text": "Delete", "style": "danger" },
        { "kind": "row", "name": "row", "children": [
        { "kind": "label", "name": "warn", "text": "Careful", "color": "danger" } ] }"#;
    let menu = ui.open(&folder.screen("menu.json", "", children), ScreenMode::Modeless);
    let top = r#""theme": "./shop.theme.json","#;
    let shop = ui.open(&folder.screen("shop.json", top, children), ScreenMode::Modeless);
    let mut paint = |screen, name| {
        let id = ui.find_in(screen, name).unwrap();
        ui.paint(id).unwrap()
    };
    assert_eq!(paint(menu, "delete").background, Color::hex(0xc0392b));
    assert_eq!(paint(menu, "warn").color, Color::hex(0xc0392b));
    assert_eq!(paint(menu, "row").background.a, 0.0, "a row draws nothing");
    assert_eq!(paint(shop, "delete").background, Color::hex(0xff00ff));
    assert_eq!(
        paint(shop, "warn").color,
        UiTheme::light().text,
        "a name its theme hasn't"
    );
    assert_eq!(ui.paint(shop).unwrap().background, UiTheme::light().panel);
    // What code adds to a screen looks as the rest of it.
    let more = ui.button(shop, "More").id();
    assert_eq!(ui.paint(more).unwrap().background, UiTheme::light().control);
}

#[test]
fn a_saved_theme_changes_open_screens_and_a_broken_one_does_not() {
    let folder = Folder::new("reload");
    let theme = folder.theme("main.theme.json", MAIN);
    let screen = folder.screen(
        "menu.json",
        "",
        r#"{ "kind": "slider", "name": "volume" }, { "kind": "text_input", "name": "who" }"#,
    );
    let place = folder.0.join("main.theme.json");
    let (blue, red) = (Color::hex(0x00aaff), Color::hex(0xff2200));
    Game::new("themes", 800, 600)
        .hot_reload(true)
        .headless_frames(true)
        .headless_frame_duration(reload::FRAME)
        .setup(move |ctx: &mut Ctx| {
            ctx.ui.load_theme(&theme);
            let menu = ctx.ui.open(&screen, ScreenMode::Modeless);
            let who = ctx.ui.find_in(menu, "who").unwrap();
            ctx.ui.set_text(who, "Ada");
            ctx.ui.set_focus(who);
        })
        .sim_system(move |ctx: &mut Ctx| {
            let menu = ctx.ui.top_screen().unwrap();
            let volume = ctx.ui.find_in(menu, "volume").unwrap();
            let who = ctx.ui.find_in(menu, "who").unwrap();
            let accent = ctx.ui.paint(volume).unwrap().accent;
            let write = |keys: &str| {
                let text = format!("{{ \"format\": \"ponko-ui-theme\", \"version\": 1, {keys} }}");
                reload::rewrite(&place, &text);
            };
            match ctx.time.sim_tick() {
                2 => {
                    assert_eq!(accent, blue);
                    write(r##""colors": { "accent": "#ff2200" }"##);
                }
                4 => {
                    assert_eq!(accent, red);
                    assert_eq!(ctx.ui.focus(), Some(who), "the focus stays");
                    assert_eq!(ctx.ui.text(who), Some("Ada"), "and what was typed");
                    write(r##""colors": { "accent" "##);
                }
                6 => assert_eq!(accent, red, "a broken file changes nothing"),
                _ => {}
            }
        })
        .run_headless(7);
}

#[test]
fn mistakes_are_told_with_the_line_and_the_nearest_word() {
    let folder = Folder::new("mistakes");
    let theme = folder.theme(
        "bad.theme.json",
        r##""colour": {},
"colors": { "danger": "red" },
"styles": {
  "a": { "based_on": "b" },
  "b": { "based_on": "a" },
  "c": { "backgroud": "#ffffff", "hover": { "background": "acent" } },
  "d": { "based_on": "danger", "padding": 8 }
}"##,
    );
    let mut ui = Ui::default();
    ui.load_theme(&theme);
    let problems = ui.file_problems(&theme).join("\n");
    for expected in [
        "line 2: a theme has no key \"colour\"; did you mean \"colors\"?",
        "line 3: colors: \"danger\" is \"red\", but takes \"#rrggbb\" or \"#rrggbbaa\"",
        "line 5: a: \"based_on\" goes in a circle: a > b > a",
        "line 7: c: a style has no key \"backgroud\"; did you mean \"background\"?",
        "line 7: c > hover: \"background\": there is no colour \"acent\"; did you mean \"accent\"?",
        "line 8: d: \"based_on\": there is no style \"danger\"",
    ] {
        assert!(problems.contains(expected), "{expected}\nis not in\n{problems}");
    }
    // The rest counts, and a style that isn't there looks as the widget does.
    let root = ui.root().id();
    let button = ui.button(root, "x").style("a").id();
    let other = ui.button(root, "x").style("nothing").id();
    assert_eq!(ui.paint(button), ui.paint(other));
    ui.push_modeless(root);
    ui.frame(VIEW, &UiInput::default());
}

#[test]
fn rich_text_names_the_colours_of_the_theme() {
    let folder = Folder::new("rich");
    let mut ui = Ui::default();
    let root = ui.root().id();
    let line = ui.label(root, "[color=danger]No![/color]").rich().id();
    ui.push_modeless(root);
    ui.frame(VIEW, &UiInput::default());
    let read = |ui: &Ui| ui.accessibility_tree().get(line).unwrap().name.clone();
    assert!(
        read(&ui).contains("[color=danger]"),
        "no such colour yet: {}",
        read(&ui)
    );
    ui.load_theme(&folder.theme("main.theme.json", MAIN));
    ui.frame(VIEW, &UiInput::default());
    assert_eq!(read(&ui), "No!");
}
