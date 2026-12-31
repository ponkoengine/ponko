//! What programs ask of the editor, without the connection in between:
//! `tests/endpoint.rs` of the engine has that.

use eframe::egui;
use serde_json::{Value, json};

use super::{call, methods, own, run};
use crate::document::{Document, Entity};
use crate::editor::{Editor, Request};
use crate::project::PROJECT;
use crate::settings::{self, Settings};

/// A project with two levels, a prefab and a command of its own.
fn project(name: &str) -> std::path::PathBuf {
    let root = settings::folder().unwrap().join(format!("outside-{name}"));
    let _ = std::fs::remove_dir_all(&root);
    let write = |file: &str, text: &str| settings::write_file(&root.join(file), text).unwrap();
    write("Cargo.toml", "[package]\nname = \"reef\"\n");
    write("assets/levels/main.json", &Document::new_3d().text());
    write("assets/levels/cave.json", &Document::new_3d().text());
    let lamp = Entity::new(json!({
        "EntityName": "Lamp", "Transform3D": {}, "PointLight3D": { "intensity": 3.0 },
    }));
    let bulb = Entity::new(json!({ "EntityName": "Bulb", "Transform3D": {}, "ChildOf": 1 }));
    let bulb = Entity { ..bulb };
    write(
        "assets/lamp.json",
        &Document::new_prefab(vec![(1, lamp), (2, bulb)]).text(),
    );
    write(
        "assets/materials/red.json",
        r#"{ "format": "ponko-material", "version": 1, "color": [1, 0, 0] }"#,
    );
    let commands = json!({ "format": "ponko-project", "version": 1, "physics": { "gravity": [0, -9.8, 0] }, "commands": { "Put Lamps": ["sh", "lamps.sh"] } });
    write(&format!("assets/{PROJECT}"), &commands.to_string());
    root.canonicalize().unwrap()
}

fn editor(name: &str) -> Editor {
    let mut editor = Editor::new(&egui::Context::default(), None, Settings::default());
    editor.builds_ahead = false;
    editor.open_project(&project(name));
    editor.load_level("levels/main.json").unwrap();
    editor
}

#[track_caller]
fn ask(editor: &mut Editor, method: &str, params: Value) -> Value {
    call(editor, method, &params).unwrap_or_else(|error| panic!("{method} {params}: {error}"))
}

#[track_caller]
fn fails(editor: &mut Editor, method: &str, params: Value) -> String {
    call(editor, method, &params).expect_err(method)
}

fn names(editor: &Editor) -> Vec<String> {
    let doc = &editor.level().unwrap().doc;
    doc.ids().iter().map(|&id| doc.label(id)).collect()
}

fn text(editor: &Editor) -> String {
    editor.level().unwrap().doc.text()
}

#[test]
fn all_that_a_running_game_has_for_editing_is_here_too() {
    let here: Vec<&str> = methods().iter().map(|m| m.name).collect();
    for name in [
        "info",
        "methods",
        "capabilities",
        "logs.get",
        "screenshot",
        "world.summary",
        "entities.list",
        "entities.stats",
        "entity.get",
        "entity.spawn",
        "entity.despawn",
        "component.set",
        "component.remove",
        "resources.list",
        "resource.get",
        "resource.set",
        "editor.pick",
        "editor.transform",
        "editor.parent",
        "editor.hierarchy",
        "editor.assets",
        "editor.place",
        "editor.material",
        "editor.delete",
        "editor.duplicate",
        "editor.undo",
        "editor.redo",
        "editor.save",
        "editor.document",
        "editor.camera",
    ] {
        assert!(here.contains(&name), "{name}");
    }
    let mut once = here.clone();
    once.dedup();
    assert_eq!(once, here, "no name is there twice");
}

#[test]
fn a_change_is_one_step_that_a_person_can_undo() {
    let mut editor = editor("a-step");
    let before = text(&editor);
    let lamp = ask(
        &mut editor,
        "editor.place",
        json!({ "path": "lamp.json", "at": [2, 0, 1] }),
    );
    assert_eq!(
        (&lamp["from"], &lamp["can_undo"], &lamp["dirty"]),
        (&json!("editor"), &json!(true), &json!(true))
    );
    let id = lamp["entity"].as_u64().unwrap();
    assert_eq!(editor.level().unwrap().selection.ids(), [id], "it is seen");
    ask(
        &mut editor,
        "component.set",
        json!({ "entity": id, "component": "PointLight3D", "value": { "intensity": 9 } }),
    );
    let light = ask(&mut editor, "entity.get", json!({ "entity": "Lamp" }));
    assert_eq!(light["components"]["PointLight3D"]["intensity"], 9.0, "{light}");
    let label = editor.level().unwrap().doc.undo_label().unwrap().to_string();
    assert!(label.starts_with("Script: Change "), "{label}");
    editor.run("edit.undo");
    editor.run("edit.undo");
    assert_eq!(text(&editor), before);
    assert_eq!(ask(&mut editor, "editor.redo", json!({}))["done"], true);
    assert_eq!(names(&editor).len(), 1);
}

#[test]
fn what_an_undo_takes_away_is_not_selected_any_more() {
    // No view is drawn here, as with the game in front.
    let mut editor = editor("undo-selected");
    ask(
        &mut editor,
        "editor.place",
        json!({ "path": "lamp.json", "at": [2, 0, 1] }),
    );
    assert_eq!(editor.level().unwrap().selection.len(), 1);
    editor.run("edit.undo");
    assert_eq!(editor.level().unwrap().selection.ids(), [0; 0]);
}

#[test]
fn what_cannot_be_done_says_what_would_have_been_right() {
    let mut editor = editor("words");
    ask(&mut editor, "editor.add", json!({ "what": "Cube" }));
    let before = text(&editor);
    let id = editor.level().unwrap().doc.ids()[0];
    for (method, params, says) in [
        ("editor.plase", json!({}), "`editor.place`"),
        ("editor.place", json!({ "file": "lamp.json" }), "takes `path`"),
        ("editor.place", json!({ "path": "lmap.json" }), "`lamp.json`"),
        ("entity.get", json!({ "entity": 999 }), "no entity 999"),
        ("entity.get", json!({ "entity": "Cub" }), "`Cube`"),
        (
            "component.set",
            json!({ "entity": id, "component": "PointLigt3D", "value": {} }),
            "`PointLight3D`",
        ),
        (
            "component.set",
            json!({ "entity": id, "component": "PointLight3D", "value": { "intensty": 1 } }),
            "`intensity`",
        ),
        (
            "component.set",
            json!({ "entity": id, "component": "PointLight3D", "value": { "intensity": "x" } }),
            "can't be",
        ),
        (
            "component.remove",
            json!({ "entity": id, "component": "Sprite" }),
            "has no `Sprite`",
        ),
        ("editor.run", json!({ "command": "edit.duplicat" }), "`edit.duplicate`"),
        (
            "editor.document",
            json!({ "open": "levels/cav.json" }),
            "`levels/cave.json`",
        ),
        ("editor.assets", json!({ "kind": "Modl" }), "`Model`"),
        ("editor.file", json!({ "path": "../Cargo.json" }), "`path`"),
        ("editor.save", json!({ "path": "../../out.json" }), "`path`"),
        ("editor.save", json!({ "path": "levels/cave.json" }), "overwrite"),
    ] {
        let error = fails(&mut editor, method, params.clone());
        assert!(error.contains(says), "{method} {params}: {error}");
        assert_eq!(text(&editor), before, "{method} {params}");
    }
}

#[test]
fn a_list_of_changes_is_one_step_with_its_name() {
    let mut editor = editor("batch");
    let before = text(&editor);
    let answer = ask(
        &mut editor,
        "editor.batch",
        json!({ "name": "put lamps beside doors", "do": [
            { "method": "editor.add", "params": { "what": "Cube", "at": [1, 0, 0] }, "as": "door" },
            { "method": "editor.place", "params": { "path": "lamp.json", "at": [2, 0, 0] }, "as": "lamp" },
            { "method": "editor.parent", "params": { "entity": "$lamp", "parent": "$door" } },
            { "method": "component.set", "params": {
                "entity": "$lamp.entity", "component": "EntityName", "value": "$$5 lamp",
            } },
            { "method": "editor.duplicate", "params": { "entities": ["$lamp"], "offset": [0, 0, 3] }, "as": "copies" },
            { "method": "editor.run", "params": { "command": "edit.duplicate", "entities": ["$copies.entities.0"] } },
        ] }),
    );
    assert_eq!(answer["answers"].as_array().unwrap().len(), 6);
    assert_eq!(answer["undo"], "Script: put lamps beside doors (4)", "{answer}");
    assert_eq!(editor.level().unwrap().doc.steps(), 1);
    assert_eq!(names(&editor)[1], "$5 lamp");
    editor.run("edit.undo");
    assert_eq!(text(&editor), before);
}

#[test]
fn a_list_that_fails_leaves_nothing_behind() {
    let mut editor = editor("failing");
    ask(&mut editor, "editor.add", json!({ "what": "Cube" }));
    ask(&mut editor, "editor.add", json!({ "what": "Sphere" }));
    editor.run("edit.undo");
    let (before, selected) = (text(&editor), editor.level().unwrap().selection.ids().to_vec());
    let lists = [
        (
            json!([{ "method": "editor.add", "params": { "what": "Cube" } }, { "method": "editor.ad" }]),
            "number 2 of 2",
        ),
        (
            json!([{ "method": "editor.add", "params": { "what": "Cube" } }, { "method": "editor.save" }]),
            "by itself",
        ),
        (
            json!([{ "method": "editor.delete", "params": { "entities": ["$lamp"] } }]),
            "nothing before it",
        ),
        (
            json!([{ "method": "editor.add", "params": { "what": "Cube" }, "as": "a" },
                { "method": "editor.delete", "params": { "entities": ["$a.id"] } }]),
            "has no `id`",
        ),
    ];
    for (list, says) in lists {
        let error = fails(&mut editor, "editor.batch", json!({ "do": list }));
        assert!(error.contains(says) && error.contains("Nothing was changed"), "{error}");
        assert_eq!(text(&editor), before);
        assert_eq!(editor.level().unwrap().selection.ids(), selected);
        assert_eq!(
            editor.level().unwrap().doc.redo_label(),
            Some("Script: Add Sphere"),
            "still there"
        );
    }
}

#[test]
fn the_menus_can_be_used() {
    let mut editor = editor("menus");
    let cube = ask(&mut editor, "editor.add", json!({ "what": "Cube" }))["entity"].clone();
    let list = ask(&mut editor, "editor.commands", json!({ "search": "dupl" }));
    assert_eq!(list["commands"][0]["command"], "edit.duplicate");
    assert_eq!(list["commands"][0]["possible"], true);
    ask(&mut editor, "editor.select", json!({ "entities": [] }));
    let error = fails(&mut editor, "editor.run", json!({ "command": "edit.duplicate" }));
    assert!(error.contains("0 entities selected"), "{error}");
    ask(
        &mut editor,
        "editor.run",
        json!({ "command": "edit.duplicate", "entities": [cube] }),
    );
    assert_eq!(names(&editor).len(), 2);
    let label = editor.level().unwrap().doc.undo_label().unwrap();
    assert!(label.starts_with("Script: Duplicate"), "{label}");
    let own = ask(&mut editor, "editor.commands", json!({ "search": "lamps" }));
    assert_eq!(own["commands"][0]["command"], "project:Put Lamps");
}

#[test]
fn large_levels_are_read_page_by_page() {
    let mut editor = editor("large");
    let entity = |i: usize| Entity::new(json!({ "EntityName": format!("Rock {i}"), "Transform3D": {} }));
    editor.level_mut().unwrap().doc.edit("Add", |tx| {
        for i in 0..10_000 {
            tx.spawn(entity(i));
        }
    });
    let mut seen = 0;
    while seen < 10_000 {
        let page = ask(
            &mut editor,
            "entities.list",
            json!({ "limit": 500, "offset": seen, "with": ["Transform3D"] }),
        );
        assert_eq!(page["total"], 10_000);
        let list = page["entities"].as_array().unwrap();
        assert_eq!(list[0]["name"], format!("Rock {seen}"));
        assert!(!list.is_empty());
        seen += list.len();
    }
    let stats = ask(
        &mut editor,
        "entities.stats",
        json!({ "fields": ["Transform3D.position"] }),
    );
    assert_eq!(stats["count"], 10_000);
}

#[test]
fn files_open_save_and_come_back() {
    let mut editor = editor("files");
    ask(&mut editor, "editor.add", json!({ "what": "Cube" }));
    assert_eq!(ask(&mut editor, "editor.save", json!({}))["dirty"], false);
    let made = ask(&mut editor, "editor.document", json!({ "new": "levels/pit.json" }));
    assert_eq!(
        (&made["path"], &made["entities"]),
        (&json!("levels/pit.json"), &json!(0))
    );
    assert!(
        editor
            .take_requests()
            .iter()
            .any(|r| matches!(r, Request::Open(name) if name == "levels/pit.json"))
    );
    ask(
        &mut editor,
        "editor.document",
        json!({ "open": "assets/levels/main.json" }),
    );
    assert_eq!(names(&editor).len(), 1);
    ask(&mut editor, "editor.delete", json!({ "entities": ["Cube"] }));
    ask(&mut editor, "editor.document", json!({ "reload": true }));
    assert_eq!(names(&editor).len(), 1, "as the file has it");
    editor.run("edit.undo");
    assert_eq!(names(&editor).len(), 0, "and that is a step like others");
    ask(
        &mut editor,
        "editor.save",
        json!({ "path": "levels/cave.json", "overwrite": true }),
    );
    assert_eq!(editor.level().unwrap().name, "levels/cave.json");

    let red = ask(&mut editor, "editor.file", json!({ "path": "materials/red.json" }));
    let mut red = red["value"].clone();
    red["color"] = json!([0, 1, 0]);
    ask(
        &mut editor,
        "editor.file",
        json!({ "path": "materials/red.json", "value": red }),
    );
    let file = editor.project.as_ref().unwrap().file("materials/red.json");
    let written: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert_eq!(written["color"], json!([0, 1, 0]));
    let sheet = editor.sheet("materials/red.json").unwrap();
    assert_eq!(sheet.undo_label(), Some("Script: Change the File"));
}

#[test]
fn a_level_is_built_without_a_window() {
    let root = project("headless");
    let list = json!([
        { "method": "editor.place", "params": { "path": "lamp.json", "at": [1, 2, 3] } },
        { "method": "editor.add", "params": { "what": "Cube" } },
    ]);
    let answers = run::of(&root, &list, Some("levels/made.json")).unwrap();
    assert_eq!(answers.as_array().unwrap().len(), 2);
    let made = std::fs::read_to_string(root.join("assets/levels/made.json")).unwrap();
    let doc = Document::parse(&made).unwrap();
    assert_eq!(doc.len(), 2);
    let main = std::fs::read_to_string(root.join("assets/levels/main.json")).unwrap();
    assert!(
        Document::parse(&main).unwrap().is_empty(),
        "only what was said is saved"
    );

    let bad = json!([{ "method": "editor.add", "params": { "what": "Cube" } }, { "method": "editor.dance" }]);
    let error = run::of(&root, &bad, Some("levels/bad.json")).unwrap_err();
    assert!(error.contains("number 2 of 2 (`editor.dance`)"), "{error}");
    assert!(!root.join("assets/levels/bad.json").exists());
}

#[test]
fn what_a_command_of_the_project_prints_is_one_step() {
    let mut editor = editor("own");
    let said = r#"[{ "method": "editor.add", "params": { "what": "Cube" } },
        { "method": "editor.add", "params": { "what": "Cube" } }]"#;
    assert_eq!(own::take(&mut editor, "Put Lamps", said), Ok(2));
    assert_eq!(editor.level().unwrap().doc.undo_label(), Some("Script: Put Lamps (2)"));
    assert_eq!(own::take(&mut editor, "Put Lamps", "\n"), Ok(0));
    let error = own::take(&mut editor, "Put Lamps", "done!").unwrap_err();
    assert!(error.contains("“done!”"), "{error}");
}

#[cfg(unix)]
#[test]
fn a_command_of_the_project_reads_the_level_and_changes_it() {
    let mut editor = editor("program");
    ask(&mut editor, "editor.add", json!({ "what": "Cube" }));
    let root = editor.project.as_ref().unwrap().root.clone();
    let wait = |editor: &mut Editor| {
        while !own::can(editor) {
            std::thread::sleep(std::time::Duration::from_millis(5));
            own::update(editor);
        }
    };
    let script = r#"grep -q '"name":"Cube"' && echo '[{"method":"editor.add","params":{"what":"Sphere"}}]'"#;
    std::fs::write(root.join("lamps.sh"), script).unwrap();
    ask(&mut editor, "editor.run", json!({ "command": "project:Put Lamps" }));
    assert!(fails(&mut editor, "editor.run", json!({ "command": "project:Put Lamps" })).contains("still running"));
    wait(&mut editor);
    assert_eq!(names(&editor), ["Cube", "Sphere"]);

    std::fs::write(root.join("lamps.sh"), "echo 'no lamps left' >&2; exit 3").unwrap();
    own::run(&mut editor, "Put Lamps");
    wait(&mut editor);
    assert_eq!(names(&editor).len(), 2);
    assert_eq!(editor.toasts.last().unwrap().text, "Put Lamps: no lamps left");

    // Without a window it is waited for.
    let list = json!([{ "method": "editor.run", "params": { "command": "project:Put Lamps" } }]);
    let error = run::of(&root, &list, Some("levels/lit.json")).unwrap_err();
    assert!(error.contains("no lamps left"), "{error}");
    std::fs::write(
        root.join("lamps.sh"),
        r#"echo '[{"method":"editor.add","params":{"what":"Sphere"}}]'"#,
    )
    .unwrap();
    run::of(&root, &list, Some("levels/lit.json")).unwrap();
    let lit = std::fs::read_to_string(root.join("assets/levels/lit.json")).unwrap();
    assert_eq!(Document::parse(&lit).unwrap().len(), 1);
}
