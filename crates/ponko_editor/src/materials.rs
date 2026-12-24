//! New material files: out of images, out of a model, based on another.

use ponko::assets::MaterialFile;
use serde_json::{Value, json};

use crate::commands::{Command, Menu};
use crate::document::Id;
use crate::editor::{Editor, Request};
use crate::log::Level as Weight;
use crate::panels::files::FileAction;
use crate::project::{AssetKind, Project};
use crate::rearrange::title;
use crate::{from_model, icons, index, json as text, settings, texture_set};

inventory::submit! {
    FileAction {
        name: "Make a Material",
        icon: icons::PALETTE,
        fits: |kinds| kinds.iter().all(|kind| *kind == AssetKind::Image),
        run: from_images,
    }
}

inventory::submit! {
    FileAction {
        name: "Make Materials of It",
        icon: icons::PALETTE,
        fits: |kinds| kinds == [AssetKind::Model],
        run: |editor, names| of_model(editor, &names[0]),
    }
}

inventory::submit! {
    FileAction {
        name: "New Material Based on It",
        icon: icons::PALETTE,
        fits: |kinds| kinds == [AssetKind::Material],
        run: |editor, names| variant(editor, &names[0]),
    }
}

inventory::submit! {
    Command::new("entity.own_materials", "Make Its Own Materials", icons::PALETTE, own_materials)
        .menu(Menu::Entity, 60)
        .when(|editor| model_of_selected(editor).is_some())
}

fn folder(name: &str) -> &str {
    name.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// A name for a new material in `folder`: `crab-material.json` where
/// `crab.json` is something else.
fn free(project: &Project, folder: &str, stem: &str) -> String {
    let plain = project.free_name(folder, stem, ".json");
    if title(&plain) == format!("{stem}.json") {
        plain
    } else {
        project.free_name(folder, &format!("{stem}-material"), ".json")
    }
}

/// Writes new files, and shows and opens the first of them.
fn make(editor: &mut Editor, files: &[(String, Vec<u8>)]) -> bool {
    let Some(project) = &mut editor.project else {
        return false;
    };
    for (name, bytes) in files {
        if let Err(error) = settings::write_bytes(&project.file(name), bytes) {
            editor.toast(Weight::Error, format!("{name} can't be written: {error}"));
            return false;
        }
    }
    project.rescan();
    let names: Vec<String> = files.iter().map(|(name, _)| name.clone()).collect();
    editor.assets_changed(&names, &[]);
    true
}

fn open(editor: &mut Editor, name: &str) {
    editor.show_in_files = Some(name.to_string());
    editor.request(Request::Open(name.to_string()));
}

/// Makes a material of each set of images among `names`, each image where
/// its name says. One image brings the others of its set along.
fn from_images(editor: &mut Editor, names: &[String]) {
    let Some(project) = &editor.project else { return };
    let mut images = names.to_vec();
    if let [one] = names {
        images = texture_set::set_of(one, &project.of_kind(AssetKind::Image));
    }
    let mut files = Vec::new();
    let mut left = Vec::new();
    for (set, images) in texture_set::sets(&images) {
        let name = free(project, folder(&images[0]), &set.replace('_', "-"));
        let (keys, more) = texture_set::keys(&name, &images);
        if keys.is_empty() {
            left.extend(more);
            continue;
        }
        left.extend(more);
        let mut material = json!({ "format": "ponko-material", "version": 1 });
        if let Some(map) = material.as_object_mut() {
            map.extend(keys);
        }
        files.push((name, text::write(&material).into_bytes()));
    }
    let Some((first, _)) = files.first().cloned() else {
        editor.toast(Weight::Warn, "A material has no place for these images");
        return;
    };
    if !make(editor, &files) {
        return;
    }
    let left: Vec<&str> = left.iter().map(|name| title(name)).collect();
    let mut said = match files.len() {
        1 => format!("Made {first}"),
        many => format!("Made {many} materials"),
    };
    if !left.is_empty() {
        said += &format!(". It has no place for {}", left.join(", "));
    }
    editor.toast(Weight::Info, said);
    open(editor, &first);
}

/// Makes a material that is as `of` until something in it is changed.
pub fn variant(editor: &mut Editor, of: &str) {
    let Some(project) = &editor.project else { return };
    let stem = title(of).trim_end_matches(".json");
    let name = project.free_name(folder(of), &format!("{stem}-variant"), ".json");
    let material = MaterialFile::based_on(&index::path_beside(&name, of)).to_json();
    if make(editor, &[(name.clone(), text::write(&material).into_bytes())]) {
        open(editor, &name);
    }
}

/// Makes a material that has shader `shader`, and `keys`.
pub fn with_shader(editor: &mut Editor, shader: &str, keys: Value) {
    let Some(project) = &editor.project else { return };
    let stem = title(shader).trim_end_matches(".wgsl");
    let name = free(project, folder(shader), stem);
    let mut material = json!({ "format": "ponko-material", "version": 1 });
    material["shader"] = index::path_beside(&name, shader).into();
    if let (Some(map), Value::Object(keys)) = (material.as_object_mut(), keys) {
        map.extend(keys);
    }
    if make(editor, &[(name.clone(), text::write(&material).into_bytes())]) {
        editor.toast(Weight::Info, format!("Made {name}. Drag it onto something in a level"));
        open(editor, &name);
    }
}

/// More new files than this get a folder of their own.
const LOOSE: usize = 3;

/// `title` in the folder of file `name`.
fn beside(name: &str, title: &str) -> String {
    match folder(name) {
        "" => title.to_string(),
        folder => format!("{folder}/{title}"),
    }
}

/// The materials of model `name` as files that say the same.
fn read(editor: &Editor, name: &str) -> Result<Vec<from_model::Made>, String> {
    let project = editor.project.as_ref().ok_or("No project is open")?;
    let read = |of: &str| std::fs::read(project.file(of)).ok();
    let made_in = |folder: &str| {
        let free = |stem: &str, ending: &str| {
            if ending == ".json" {
                free(project, folder, stem)
            } else {
                project.free_name(folder, stem, ending)
            }
        };
        from_model::materials(name, &read, &free)
    };
    let mut made = made_in(folder(name))?;
    if made.iter().map(|m| 1 + m.images.len()).sum::<usize>() > LOOSE {
        let stem = title(name).rsplit_once('.').map_or(title(name), |(stem, _)| stem);
        made = made_in(&beside(name, &format!("{stem}-materials")))?;
    }
    if made.is_empty() {
        return Err("it has no materials".into());
    }
    Ok(made)
}

fn files(made: &[from_model::Made]) -> Vec<(String, Vec<u8>)> {
    let json = made.iter().map(|m| (m.file.clone(), text::write(&m.json).into_bytes()));
    json.chain(made.iter().flat_map(|m| m.images.clone())).collect()
}

fn of_model(editor: &mut Editor, name: &str) {
    match read(editor, name) {
        Ok(made) => {
            if make(editor, &files(&made)) {
                let said = match made.as_slice() {
                    [one] => format!("Made {}", one.file),
                    many => format!("Made {} materials of {}", many.len(), title(name)),
                };
                editor.toast(Weight::Info, said);
                open(editor, &made[0].file);
            }
        }
        Err(why) => editor.toast(Weight::Warn, format!("No materials of {}: {why}", title(name))),
    }
}

/// The entity that is selected alone, and the file of its model.
fn model_of_selected(editor: &Editor) -> Option<(Id, String)> {
    let level = editor.level()?;
    let [id] = *level.selection.ids() else { return None };
    let model = level.doc.component(id, "Model")?;
    let mesh = model["mesh"].as_str()?;
    let is_file = editor.project.as_ref()?.asset(mesh).is_some();
    is_file.then(|| (id, mesh.to_string()))
}

/// Makes files with the materials that the model of the selected entity has,
/// and gives them to that entity: they can be changed, and the artist's
/// file stays as it is.
fn own_materials(editor: &mut Editor) {
    let Some((id, model)) = model_of_selected(editor) else {
        return;
    };
    let made = match read(editor, &model) {
        Ok(made) => made,
        Err(why) => {
            editor.toast(Weight::Warn, format!("No materials of {}: {why}", title(&model)));
            return;
        }
    };
    let single = made.len() == 1;
    let (named, nameless): (Vec<_>, Vec<_>) = made.into_iter().partition(|m| single || !m.part.is_empty());
    if named.is_empty() || !make(editor, &files(&named)) {
        if named.is_empty() {
            let text = "The materials of this model have no names, so its parts can't be told apart";
            editor.toast(Weight::Warn, text);
        }
        return;
    }
    let Some(level) = editor.level_mut() else { return };
    let before = level.doc.component(id, "ModelMaterials").cloned();
    level.doc.edit("Make Its Own Materials", |tx| {
        if single {
            tx.set(id, "ModelMaterial", json!({ "file": named[0].file }));
            return;
        }
        // What was put on a part before stays.
        let mut parts = before.unwrap_or_else(|| json!({ "parts": [] }));
        if let Some(parts) = parts["parts"].as_array_mut() {
            for made in &named {
                if parts.iter().all(|p: &Value| p["part"] != made.part.as_str()) {
                    parts.push(json!({ "part": made.part, "file": made.file }));
                }
            }
        }
        tx.set(id, "ModelMaterials", parts);
    });
    let mut said = match named.len() {
        1 => format!("Made {}", named[0].file),
        many => format!("Made {many} materials beside {}", title(&model)),
    };
    if !nameless.is_empty() {
        said += &format!("; {} without a name stay as they are", nameless.len());
    }
    editor.toast(Weight::Info, said);
    editor.show_in_files = Some(named[0].file.clone());
}
