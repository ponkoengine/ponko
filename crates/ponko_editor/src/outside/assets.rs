//! The files of the project: listing them, opening and saving levels,
//! undoing, changing what a page of the editor would, what the Log says, and
//! a picture of the window.

use std::path::Path;
use std::sync::Arc;

use eframe::egui::{self, ColorImage};
use ponko::endpoint::{Asked, Page, file_in, new_file};
use serde_json::{Value, json};

use super::{Does, Method, NO_LEVEL, history, near, params};
use crate::editor::{Editor, Request};
use crate::level::Level;
use crate::log::{Level as Weight, Source};
use crate::project::{AssetKind, Project};

const NO_PROJECT: &str = "no project is open; `editor.document` with `project` opens one";

fn project(editor: &Editor) -> Result<&Project, String> {
    editor.project.as_ref().ok_or_else(|| NO_PROJECT.into())
}

/// A file of the assets by its name there; `assets/` before it is fine.
fn name_of(path: &str) -> &str {
    path.strip_prefix("assets/").unwrap_or(path)
}

inventory::submit! {
    Method::new(
        "editor.assets",
        Does::Reads,
        &["kind", "search", "limit", "offset"],
        "The files of the project by their kind, such as `Model` or `Prefab`, shapes that are built in among them",
        |editor, params| {
            let mut page = Page::of(params)?;
            let project = project(editor)?;
            let search = params::text(params, "search")?.unwrap_or_default().to_lowercase();
            let kinds = match params::text(params, "kind")? {
                None => AssetKind::ALL.to_vec(),
                Some(kind) => {
                    let found = AssetKind::ALL.into_iter().find(|k| k.name().eq_ignore_ascii_case(kind));
                    vec![found.ok_or_else(|| {
                        let names = AssetKind::ALL.map(AssetKind::name);
                        format!("there is no kind `{kind}`{} (there are {})", near(kind, &names), names.join(", "))
                    })?]
                }
            };
            for kind in kinds {
                for name in project.of_kind(kind).into_iter().filter(|name| name.to_lowercase().contains(&search)) {
                    page.next(|| Ok(json!({ "name": name, "kind": kind.name() })))?;
                }
            }
            Ok(page.answer("assets"))
        },
    )
}

// Levels -------------------------------------------------------------------

/// The level in front and its file.
fn state(editor: &Editor) -> Value {
    let project = editor
        .project
        .as_ref()
        .map(|p| json!({ "name": p.name, "folder": p.root }));
    let mut said = json!({ "project": project, "path": null });
    if let Some(level) = editor.level() {
        said["path"] = json!(level.name);
        said["kind"] = json!(if level.doc.is_prefab() { "prefab" } else { "scene" });
        said["entities"] = json!(level.doc.len());
        said["changed_on_disk"] = json!(level.outside.is_some());
    }
    let others = editor
        .levels()
        .map(|l| json!({ "path": l.name, "dirty": l.doc.is_dirty() }));
    said["open"] = others.collect();
    if let Some(said) = said.as_object_mut() {
        said.extend(history(editor));
    }
    said
}

/// Opens file `name` as a click in the Files panel does.
fn open(editor: &mut Editor, name: &str) -> Result<(), String> {
    let project = project(editor)?;
    if project.asset(name).is_none() {
        let all: Vec<&str> = project.assets.iter().map(|a| a.name.as_str()).collect();
        return Err(format!("there is no file `{name}` in the assets{}", near(name, &all)));
    }
    if project.kind(name).has_entities() {
        editor.load_level(name).map_err(|error| format!("{name}: {error}"))?;
    }
    editor.request(Request::Open(name.to_string()));
    Ok(())
}

/// Makes a file of a level and opens it.
fn make(editor: &mut Editor, name: &str, text: &str) -> Result<(), String> {
    let project = editor.project.as_mut().ok_or(NO_PROJECT)?;
    let file = file_in(&project.assets_folder(), name, "json")?;
    if file.exists() {
        return Err(format!("there is a file `{name}` already"));
    }
    crate::settings::write_file(&file, text).map_err(|error| format!("{name} can't be written: {error}"))?;
    project.rescan();
    open(editor, name)
}

inventory::submit! {
    Method::new(
        "editor.document",
        Does::Acts,
        &["project", "new", "open", "reload"],
        "The level in front, its file and what is unsaved; `open` opens a file of the project beside those that are \
         open, `new` makes an empty level (its path, or true), `reload: true` takes the file again as a step to undo, \
         and `project` opens the project in a folder",
        |editor, params| {
            let given = ["project", "new", "open"].iter().filter(|name| params::said(params, name).is_some()).count();
            if given + usize::from(params::yes(params, "reload")?) > 1 {
                return Err("give at most one of `project`, `new`, `open` and `reload`".into());
            }
            if let Some(folder) = params::text(params, "project")? {
                return open_project(editor, folder);
            }
            if let Some(name) = params::text(params, "open")? {
                open(editor, name_of(name))?;
            } else if params["reload"] == true {
                let level = editor.level_mut().ok_or(NO_LEVEL)?;
                level.reload()?;
            } else if let Some(new) = params::said(params, "new").filter(|new| **new != json!(false)) {
                let name = match new.as_str() {
                    Some(name) => name_of(name).to_string(),
                    None if *new == json!(true) => project(editor)?.free_name("levels", "level", ".json"),
                    None => return Err("`new` must be true or a path".into()),
                };
                let text = editor.blank_level().text();
                make(editor, &name, &text)?;
            }
            Ok(state(editor))
        },
    )
}

/// The dock opens it with the next frame; what is unsaved is asked about as
/// if a person had asked for it.
fn open_project(editor: &mut Editor, folder: &str) -> Result<Value, String> {
    let folder = Path::new(folder);
    if !folder.is_absolute() {
        return Err("`project` must be the whole path of its folder".into());
    }
    if !folder.join("Cargo.toml").is_file() {
        return Err(format!("{} is no project: it has no Cargo.toml", folder.display()));
    }
    let unsaved: Vec<&str> = editor
        .levels()
        .filter(|l| l.doc.is_dirty())
        .map(|l| l.name.as_str())
        .collect();
    if !unsaved.is_empty() {
        return Err(format!(
            "there are unsaved changes in {}: save them first",
            unsaved.join(", ")
        ));
    }
    editor.request(Request::OpenProject(folder.to_path_buf()));
    Ok(json!({ "opening": folder }))
}

inventory::submit! {
    Method::new(
        "editor.save",
        Does::Acts,
        &["path", "overwrite"],
        "Saves the level in front; with `path` a copy of it under that name, which is in front then",
        |editor, params| {
            let path = params::text(params, "path")?.map(name_of);
            let level = editor.level().ok_or(NO_LEVEL)?;
            let Some(path) = path.filter(|path| *path != level.name) else {
                if let Some(news) = conflict(level).filter(|_| params["overwrite"] != true) {
                    return Err(news);
                }
                let since = std::time::Instant::now();
                if !editor.save_front() {
                    return Err(editor.toasts.iter().rfind(|t| t.since >= since).map_or_else(
                        || "it can't be saved".into(),
                        |toast| toast.text.clone(),
                    ));
                }
                return Ok(state(editor));
            };
            let text = level.doc.text();
            save_as(editor, path, &text, params::yes(params, "overwrite")?)?;
            Ok(state(editor))
        },
    )
}

/// Why saving `level` would lose something.
fn conflict(level: &Level) -> Option<String> {
    level.outside.as_ref().map(|_| {
        format!(
            "another program changed {} meanwhile: `editor.document` with `reload` takes its version, and `overwrite: \
             true` saves this one over it",
            level.name
        )
    })
}

fn save_as(editor: &mut Editor, path: &str, text: &str, overwrite: bool) -> Result<(), String> {
    let project = editor.project.as_mut().ok_or(NO_PROJECT)?;
    let file = file_in(&project.assets_folder(), path, "json")?;
    if !file.exists() {
        return make(editor, path, text);
    }
    if !overwrite {
        return Err(format!(
            "there is a file `{path}` already; `overwrite: true` replaces it"
        ));
    }
    let doc = crate::document::Document::parse(text)?;
    editor.load_level(path).map_err(|error| format!("{path}: {error}"))?;
    let level = editor.level_named_mut(path).ok_or(NO_LEVEL)?;
    level.doc.replace("Save Another Level Here", doc);
    if !editor.save(path) {
        return Err(format!("{path} can't be written"));
    }
    editor.request(Request::Open(path.to_string()));
    Ok(())
}

/// Undoes or redoes the last step of the level in front, whoever made it.
fn step(editor: &mut Editor, redo: bool) -> Result<Value, String> {
    editor.seal();
    let level = editor.level_mut().ok_or(NO_LEVEL)?;
    let label = if redo {
        level.doc.redo_label()
    } else {
        level.doc.undo_label()
    };
    let label = label.map(String::from);
    let touched = if redo { level.doc.redo() } else { level.doc.undo() };
    let done = touched.is_some();
    level.select_touched(touched);
    let mut said = json!({ "done": done, "step": label });
    if let Some(said) = said.as_object_mut() {
        said.extend(history(editor));
    }
    Ok(said)
}

inventory::submit! {
    Method::new("editor.undo", Does::Acts, &[], "Takes back the last step of the level in front", |editor, _| {
        step(editor, false)
    })
}

inventory::submit! {
    Method::new("editor.redo", Does::Acts, &[], "Does the last step that was undone again", |editor, _| {
        step(editor, true)
    })
}

// Other files --------------------------------------------------------------

inventory::submit! {
    Method::new(
        "editor.file",
        Does::Acts,
        &["path", "value"],
        "What a file of the project says that isn't a level: a material, a menu, `project.json`, a shader; `value` \
         writes it anew, as a step its page can undo",
        |editor, params| {
            let name = name_of(params::needed_text(params, "path")?).to_string();
            let project = project(editor)?;
            let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
            if !["json", "wgsl", "csv", "tsv"].contains(&ending) {
                return Err(format!("`{name}` is neither JSON nor a shader or a table"));
            }
            let file = file_in(&project.assets_folder(), &name, ending)?;
            if file.exists() && project.kind(&name).has_entities() {
                return Err(format!("`{name}` has entities: `editor.document` with `open` opens it"));
            }
            let Some(value) = params::said(params, "value") else {
                let sheet = editor.sheet(&name).map_err(|error| format!("{name}: {error}"))?;
                return Ok(json!({ "path": name, "value": sheet.value() }));
            };
            if (ending == "json") == value.is_string() {
                let what = if ending == "json" { "JSON, not a text" } else { "a text" };
                return Err(format!("the `value` of a .{ending} file is {what}"));
            }
            if !file.exists() {
                crate::settings::write_file(&file, if ending == "json" { "{}\n" } else { "\n" })
                    .map_err(|error| format!("{name} can't be written: {error}"))?;
                if let Some(project) = &mut editor.project {
                    project.rescan();
                }
            }
            let sheet = editor.sheet(&name).map_err(|error| format!("{name}: {error}"))?;
            if let Some(broken) = &sheet.broken {
                return Err(format!("{name} can't be read, so it stays as it is: {broken}"));
            }
            sheet.edit("Script: Change the File", None, value.clone());
            editor.go_on_with_sheets();
            Ok(json!({ "path": name, "written": true }))
        },
    )
}

// What there is to see and read --------------------------------------------

inventory::submit! {
    Method::new(
        "logs.get",
        Does::Reads,
        &["lines"],
        "The last lines of the Log, of the game that is played here too, and what is wrong with the code",
        |editor, params| {
            let many = match params::said(params, "lines") {
                None => 100,
                Some(many) => many.as_u64().ok_or("`lines` must be a whole number")? as usize,
            };
            let level = |level: Weight| match level {
                Weight::Info => "info",
                Weight::Warn => "warn",
                Weight::Error => "error",
            };
            let lines = editor.log.lines();
            let last = lines.iter().skip(lines.len().saturating_sub(many));
            // Texts, as a running game has them.
            let last = last.map(|line| {
                let of = if line.source == Source::Editor { "editor" } else { "game" };
                format!("{of} {}: {}", level(line.level), line.text)
            });
            let problems = editor.log.problems.iter().take(many);
            let problems = problems.map(|p| format!("{}: {}", level(p.level), p.text));
            Ok(json!({
                "lines": last.collect::<Vec<_>>(),
                "problems": problems.collect::<Vec<_>>(),
                "crash": editor.log.crash.as_ref().map(|crash| &crash.text),
            }))
        },
    )
}

/// The one method that is answered later: once the window was drawn.
pub const SCREENSHOT: &str = "screenshot";

inventory::submit! {
    Method::new(
        SCREENSHOT,
        Does::Reads,
        &["path", "max_size"],
        "A picture of the editor's window as a PNG: a new file in the project's folder, or a temporary one",
        |_, _| Err("there is no window to take a picture of".into()),
    )
}

/// Answers `asked` with a picture of the window.
pub fn ask_for_picture(editor: &Editor, asked: Asked) {
    let params = asked.params().clone();
    let most = params["max_size"].as_u64().unwrap_or(0) as u32;
    let folder = editor
        .project
        .as_ref()
        .map_or_else(std::env::temp_dir, |p| p.root.clone());
    let file = params::text(&params, "path").and_then(|path| new_file(&folder, path, "png"));
    let file = match file {
        Ok(file) if editor.gpu.is_some() => file,
        Ok(file) => {
            let _ = std::fs::remove_file(file);
            asked.answer(Err("there is no window to take a picture of".into()));
            return;
        }
        Err(error) => {
            asked.answer(Err(error));
            return;
        }
    };
    let hidden = editor
        .ctx
        .input(|i| i.viewport().minimized == Some(true) || i.viewport().occluded == Some(true));
    if hidden {
        let _ = std::fs::remove_file(file);
        asked.answer(Err(
            "the editor's window can't be seen, so there is no picture of it".into()
        ));
        return;
    }
    let work = move |picture: Arc<ColorImage>| {
        crate::runner::spawn("picture", move || {
            let done = write(&picture, &file, most);
            if done.is_err() {
                let _ = std::fs::remove_file(&file);
            }
            asked.answer(done);
        });
    };
    editor.ctx.send_viewport_cmd_to(
        egui::ViewportId::ROOT,
        egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(work)),
    );
}

fn write(picture: &ColorImage, file: &Path, most: u32) -> Result<Value, String> {
    let [width, height] = picture.size.map(|side| side as u32);
    let bytes = picture.pixels.iter().flat_map(|pixel| pixel.to_array()).collect();
    let mut image = image::RgbaImage::from_raw(width, height, bytes).ok_or("the picture is damaged")?;
    if most > 0 && width.max(height) > most {
        let part = f64::from(most) / f64::from(width.max(height));
        let side = |side: u32| ((f64::from(side) * part).round() as u32).max(1);
        image = image::imageops::resize(&image, side(width), side(height), image::imageops::FilterType::Triangle);
    }
    image.save(file).map_err(|error| error.to_string())?;
    Ok(json!({ "path": file, "width": image.width(), "height": image.height(), "from": "editor" }))
}
