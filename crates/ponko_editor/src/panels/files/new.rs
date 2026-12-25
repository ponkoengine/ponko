//! What the panel's New menu makes. Other files can add their own kinds of
//! files with an `inventory::submit! { NewFile { .. } }`.

use std::collections::BTreeMap;

use eframe::egui::{self, Ui};

use super::Files;
use crate::editor::{Editor, Request};
use crate::log::Level as Weight;
use crate::project::{AssetKind, Project};
use crate::theme::space;
use crate::{files, icons, widgets};

/// A kind of file that can be made from nothing.
pub struct NewFile {
    pub name: &'static str,
    /// What it is once it is there, to put it where the others are.
    pub kind: Option<AssetKind>,
    pub icon: &'static str,
    pub order: i32,
    /// Its name until another is typed, and its ending.
    pub file: &'static str,
    pub ending: &'static str,
    /// Whether it is opened at once.
    pub opens: bool,
    /// What is in it, given its name without folders and ending: the file
    /// itself (with an empty name) and others beside it, by what comes
    /// after its stem. A folder has nothing.
    pub make: fn(&str, &Editor) -> Parts,
}

/// The files of a new one: what comes after its stem, and what is in it.
pub type Parts = Vec<(&'static str, Vec<u8>)>;

inventory::collect!(NewFile);

inventory::submit! {
    NewFile {
        name: "Folder",
        kind: None,
        icon: icons::FOLDER_PLUS,
        order: 0,
        file: "folder",
        ending: "",
        opens: false,
        make: |_, _| Vec::new(),
    }
}

inventory::submit! {
    NewFile {
        name: "Level",
        kind: Some(AssetKind::Level),
        icon: icons::MAP_TRIFOLD,
        order: 20,
        file: "level",
        ending: ".json",
        opens: true,
        make: |_, editor| vec![("", editor.blank_level().text().into_bytes())],
    }
}

inventory::submit! {
    NewFile {
        name: "Prefab",
        kind: Some(AssetKind::Prefab),
        icon: icons::PACKAGE,
        order: 21,
        file: "prefab",
        ending: ".json",
        opens: false,
        make: |name, editor| {
            let solid = editor.project.as_ref().is_some_and(|p| p.solid);
            let place = if solid { "Transform3D" } else { "Transform2D" };
            let name = crate::document::words(&name.replace('-', "_"));
            let prefab = serde_json::json!({
                "format": "ponko-prefab",
                "version": 2,
                "entities": [{ "entity": 0, "components": { "EntityName": name, place: {} } }],
            });
            vec![("", crate::json::write(&prefab).into_bytes())]
        },
    }
}

inventory::submit! {
    NewFile {
        name: "Effect",
        kind: Some(AssetKind::Effect),
        icon: icons::FIRE,
        order: 23,
        file: "effect",
        ending: ".json",
        opens: true,
        make: |name, editor| {
            let solid = editor.project.as_ref().is_some_and(|p| p.solid);
            let name = crate::document::words(&name.replace('-', "_"));
            vec![("", crate::effects::gallery::blank(&name, solid).text().into_bytes())]
        },
    }
}

inventory::submit! {
    NewFile {
        name: "Animation Graph",
        kind: Some(AssetKind::Graph),
        icon: icons::GRAPH,
        order: 24,
        file: "moves",
        ending: ".json",
        opens: true,
        make: |_, _| {
            let graph = serde_json::json!({ "format": crate::graphs::FORMAT, "states": [] });
            vec![("", crate::json::write(&graph).into_bytes())]
        },
    }
}

inventory::submit! {
    NewFile {
        name: "Animation",
        kind: Some(AssetKind::Timeline),
        icon: icons::FILM_STRIP,
        order: 24,
        file: "animation",
        ending: ".json",
        opens: true,
        make: |_, _| vec![("", crate::json::write(&crate::timelines::file::new(1.0)).into_bytes())],
    }
}

inventory::submit! {
    NewFile {
        name: "Menu",
        kind: Some(AssetKind::Menu),
        icon: icons::LAYOUT,
        order: 25,
        file: "menu",
        ending: ".json",
        opens: true,
        make: |_, _| vec![("", crate::menus::blank())],
    }
}

inventory::submit! {
    NewFile {
        name: "Menu Theme",
        kind: Some(AssetKind::Theme),
        icon: icons::PAINT_BRUSH,
        order: 25,
        file: "theme",
        ending: ".json",
        opens: true,
        make: |_, _| vec![("", crate::json::write(&crate::menus::styles::look::blank()).into_bytes())],
    }
}

inventory::submit! {
    NewFile {
        name: "Material",
        kind: Some(AssetKind::Material),
        icon: icons::PALETTE,
        order: 22,
        file: "material",
        ending: ".json",
        opens: true,
        make: |_, _| {
            let mut material = ponko::assets::MaterialFile::default();
            material.base_color = Some(ponko::prelude::Color::rgb(0.8, 0.8, 0.8));
            material.roughness = Some(0.6);
            material.metallic = Some(0.0);
            vec![("", crate::json::write(&material.to_json()).into_bytes())]
        },
    }
}

inventory::submit! {
    NewFile {
        name: "Terrain",
        kind: Some(AssetKind::Terrain),
        icon: icons::MOUNTAINS,
        order: 40,
        file: "terrain",
        ending: ".json",
        opens: false,
        make: |name, _| {
            let terrain = serde_json::json!({
                "format": "ponko-terrain",
                "version": 1,
                "heights": format!("{name}-heights.png"),
                "size": 128.0,
                "low": 0.0,
                "high": 32.0,
            });
            // Flat, a quarter up: it can be dug into, too.
            let heights = image::ImageBuffer::from_pixel(129, 129, image::Luma([u16::MAX / 4]));
            let mut png = std::io::Cursor::new(Vec::new());
            let _ = image::DynamicImage::ImageLuma16(heights).write_to(&mut png, image::ImageFormat::Png);
            vec![("-heights.png", png.into_inner()), ("", crate::json::write(&terrain).into_bytes())]
        },
    }
}

inventory::submit! {
    NewFile {
        name: "Tilemap",
        kind: Some(AssetKind::Tilemap),
        icon: icons::GRID_NINE,
        order: 41,
        file: "map",
        ending: ".tmj",
        opens: false,
        make: |_, _| {
            let map = crate::maps::Map::new(glam::IVec2::splat(16));
            vec![("", map.text(false).into_bytes())]
        },
    }
}

fn all() -> Vec<&'static NewFile> {
    let mut list: Vec<_> = inventory::iter::<NewFile>.into_iter().collect();
    list.sort_by_key(|n| (n.order, n.name));
    list
}

/// Where a new file of `kind` goes while `shown` is open, if not there: into
/// the folder that has most of its kind. It stays in one that is empty, or
/// has one already.
fn home(project: &Project, kind: AssetKind, shown: &str) -> Option<String> {
    let parent = |name: &str| {
        name.rsplit_once('/')
            .map_or(String::new(), |(folder, _)| folder.to_string())
    };
    let mut here = project
        .assets
        .iter()
        .filter(|a| !a.folder && parent(&a.name) == shown)
        .peekable();
    if (here.peek().is_none() && !shown.is_empty()) || here.any(|a| a.kind == kind) {
        return None;
    }
    let mut folders: BTreeMap<String, usize> = BTreeMap::new();
    for name in project.of_kind(kind) {
        *folders.entry(parent(&name)).or_default() += 1;
    }
    let most = folders
        .iter()
        .max_by_key(|(name, count)| (**count, std::cmp::Reverse(name.len())))?;
    Some(most.0.clone())
}

impl Files {
    pub(super) fn new_menu(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let button = widgets::icon_button(ui, icons::PLUS, false, "New file or folder");
        egui::Popup::menu(&button).show(|ui| self.new_items(ui, editor));
    }

    /// The lines of the menu.
    pub(super) fn new_items(&mut self, ui: &mut Ui, editor: &Editor) {
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut last = None;
        for new in all() {
            if last.is_some_and(|last| new.order - last >= 10) {
                ui.add_space(space::XS);
                ui.separator();
            }
            last = Some(new.order);
            let name = format!("New {}", new.name);
            if widgets::menu_item(ui, new.icon, &name, None, editor.project.is_some()).clicked() {
                self.start_new(editor, new);
                ui.close();
            }
        }
    }

    /// Asks for the name of a new file, right in the panel.
    pub(super) fn start_new(&mut self, editor: &Editor, new: &'static NewFile) {
        let Some(project) = &editor.project else { return };
        self.search.clear();
        if self.folder.ends_with(':') {
            self.folder.clear();
        }
        if let Some(home) = new.kind.and_then(|kind| home(project, kind, self.real_folder())) {
            self.folder = home;
        }
        let name = project.free_name(self.real_folder(), new.file, new.ending);
        let title = name.rsplit('/').next().unwrap_or(&name).to_string();
        self.renaming = None;
        self.picked.clear();
        self.making = Some((new, title));
    }

    /// Makes the file once its name is typed.
    pub(super) fn make(&mut self, editor: &mut Editor, new: &NewFile, name: &str) {
        let name = name.trim();
        let title = match (new.ending, name.strip_suffix(new.ending)) {
            ("", _) => name.to_string(),
            (_, Some(stem)) if !stem.is_empty() => name.to_string(),
            _ => format!("{name}{}", new.ending),
        };
        let stem = title.strip_suffix(new.ending).unwrap_or(&title).to_string();
        let contents = (new.make)(&stem, editor);
        let folder = self.real_folder().to_string();
        let Some(project) = &mut editor.project else { return };
        let within = |title: &str| {
            if folder.is_empty() {
                title.to_string()
            } else {
                format!("{folder}/{title}")
            }
        };
        let full = |after: &str| {
            if after.is_empty() {
                title.clone()
            } else {
                format!("{stem}{after}")
            }
        };
        let made = files::check_title(&title).and_then(|()| {
            let titles = std::iter::once(title.clone()).chain(contents.iter().map(|(after, _)| full(after)));
            for title in titles {
                if project.file(&within(&title)).exists() {
                    return Err(format!("There is a {title} already."));
                }
            }
            if contents.is_empty() {
                return std::fs::create_dir_all(project.file(&within(&title))).map_err(|e| e.to_string());
            }
            contents.iter().try_for_each(|(after, bytes)| {
                let file = project.file(&within(&full(after)));
                crate::settings::write_bytes(&file, bytes).map_err(|e| e.to_string())
            })
        });
        project.rescan();
        match made {
            Ok(()) => {
                let name = within(&title);
                self.look(editor);
                self.pick(&name);
                self.show = true;
                if new.opens {
                    editor.request(Request::Open(name));
                }
            }
            Err(error) => {
                editor.toast(Weight::Error, error);
            }
        }
    }
}
