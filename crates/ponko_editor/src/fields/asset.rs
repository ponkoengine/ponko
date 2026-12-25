//! Names of files in the assets folder: a small picture and the name. A
//! click opens a list to search; files dragged from the Files panel can be
//! dropped on it.

use eframe::egui::{self, Align2, CornerRadius, Rect, Stroke, StrokeKind, Ui, Vec2, pos2};
use serde_json::{Value, json};

use super::pick::{self, List};
use super::{Ask, Env, Field, FieldDef, field_text, optional};
use crate::document::words;
use crate::panels::files::DraggedFile;
use crate::pieces;
use crate::project::{AssetKind, Project, kind_of};
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

inventory::submit! {
    FieldDef {
        priority: 10,
        fits: |field, value| kind(field).is_some() && (value.is_string() || value.is_null()),
        own: false,
        show,
    }
}

/// The kind of file a field names: said by a note in its schema, or else
/// told by what it is called.
fn kind(field: &Field) -> Option<AssetKind> {
    let schema = optional(field.schema).unwrap_or(field.schema);
    let text = |s: &Value| s["type"] == "string" && s["enum"].is_null();
    if !text(schema) {
        return None;
    }
    let note = |schema: &Value| schema["x-ponko-asset"].as_str().map(str::to_string);
    if let Some(note) = note(schema).or_else(|| note(field.schema)) {
        return Some(match note.as_str() {
            "image" | "sprite" => AssetKind::Image,
            "model" => AssetKind::Model,
            "sound" => AssetKind::Sound,
            "level" => AssetKind::Level,
            "font" => AssetKind::Font,
            "shader" => AssetKind::Shader,
            "prefab" => AssetKind::Prefab,
            "material" => AssetKind::Material,
            "look" => AssetKind::Look,
            "light" => AssetKind::Other,
            "menu" => AssetKind::Menu,
            "theme" => AssetKind::Theme,
            "graph" => AssetKind::Graph,
            "timeline" => AssetKind::Timeline,
            "skeleton" => AssetKind::Skeleton,
            "text" => AssetKind::Text,
            "terrain" => AssetKind::Terrain,
            "scatter" => AssetKind::Scatter,
            _ => AssetKind::Other,
        });
    }
    let name = field.name();
    let ends = |endings: &[&str]| endings.iter().any(|e| name.ends_with(e));
    if ends(&["texture", "image", "sprite"]) {
        Some(AssetKind::Image)
    } else if ends(&["mesh", "model"])
        || (name == "file" && (field.path.contains("Mesh") || field.component == "CharacterAnimator"))
    {
        Some(AssetKind::Model)
    } else if ends(&["sound", "music"]) {
        Some(AssetKind::Sound)
    } else if (field.component, name) == ("TileMapFile", "path") {
        Some(AssetKind::Tilemap)
    } else if (field.component, name) == ("TerrainFile", "path") {
        Some(AssetKind::Terrain)
    } else if (field.component, name) == ("ScatterFile", "path") {
        Some(AssetKind::Scatter)
    } else if (field.component, name) == ("Brain", "tree") {
        Some(AssetKind::Other)
    } else {
        None
    }
}

/// Whether it comes with the engine instead of being a file.
fn is_built_in(name: &str) -> bool {
    name.starts_with("shape:") || name.starts_with("look:")
}

/// The names a field of `kind` can take.
fn names(project: Option<&Project>, kind: AssetKind) -> Vec<String> {
    let Some(project) = project else { return Vec::new() };
    if kind == AssetKind::Other {
        let files = project.assets.iter().filter(|a| !a.folder);
        return files.map(|a| a.name.clone()).collect();
    }
    if kind == AssetKind::Prefab {
        let files = project.assets.iter().filter(|a| a.kind.is_prefab());
        return files.map(|a| a.name.clone()).collect();
    }
    project.of_kind(kind)
}

fn is_missing(project: Option<&Project>, name: &str) -> bool {
    !name.is_empty() && !is_built_in(name) && project.is_some_and(|p| p.assets.iter().all(|a| a.name != name))
}

fn show(ui: &mut Ui, field: &mut Field, value: &mut Value) -> bool {
    let Some(kind) = kind(field) else { return false };
    let t = theme(ui);
    ui.spacing_mut().item_spacing.x = 2.0;
    let mixed = field.mixed();
    let now = value.as_str().filter(|_| !mixed).unwrap_or("").to_string();
    let missing = is_missing(field.env.project, &now);
    let find = is_built_in(&now) || now.is_empty();
    let hear = kind == AssetKind::Sound && !find && !missing;
    let buttons = if find { 0.0 } else { 28.0 } + if hear { 28.0 } else { 0.0 };
    let width = ui.available_width() - buttons;
    let (rect, response) = super::field_button(ui, width, false);
    let shown = if mixed {
        super::DIFFER.to_string()
    } else if now.is_empty() {
        "None".to_string()
    } else {
        title(&now)
    };
    let info = egui::WidgetInfo::labeled(egui::Role::ComboBox, ui.is_enabled(), &shown);
    response.widget_info(|| info.clone());
    let project = field.env.project;
    let fits = |file: &DraggedFile| {
        let of = project.map_or_else(|| kind_of(&file.0), |p| p.kind(&file.0));
        let whole = matches!(pieces::split(&file.0).1, None | Some(pieces::Piece::Object(_)));
        whole
            && file.1.contains(&file.0)
            && (kind == AssetKind::Other || of == kind || (kind == AssetKind::Prefab && of.is_prefab()))
    };
    // All fields that could take it, so nobody has to try.
    let dragged = egui::DragAndDrop::payload::<DraggedFile>(ui.ctx());
    if ui.is_enabled() && dragged.is_some_and(|f| fits(&f)) {
        let round = CornerRadius::same(space::ROUND);
        let over = response.contains_pointer();
        ui.painter()
            .rect_filled(rect, round, t.accent.gamma_multiply(if over { 0.3 } else { 0.12 }));
        let line = Stroke::new(if over { 2.0 } else { 1.0 }, t.accent);
        ui.painter().rect_stroke(rect, round, line, StrokeKind::Inside);
    }
    let tile = Rect::from_min_size(rect.min + Vec2::splat(3.0), Vec2::splat(rect.height() - 6.0));
    if !mixed {
        picture(ui, field.env, &now, kind, tile);
    }
    let color = match (now.is_empty(), missing) {
        (true, _) => t.text_faint,
        (_, true) => t.error,
        _ => t.text,
    };
    let left = if mixed { rect.left() + 8.0 } else { tile.right() + 6.0 };
    let inside = Rect::from_min_max(pos2(left, rect.top()), rect.max - Vec2::new(20.0, 0.0));
    field_text(ui, inside, &fitting(ui, &shown, inside.width()), color);
    pick::caret(ui, rect);
    if let Some(file) = response.dnd_release_payload::<DraggedFile>().filter(|f| fits(f)) {
        *value = json!(file.0);
        return true;
    }

    // Nothing, if it can be left out, and every file.
    let own_empty = value.as_str().unwrap_or("").is_empty();
    let may_be_empty = optional(field.schema).is_some() || field.base.is_some_and(|b| b == "") || own_empty;
    let mut list = names(field.env.project, kind);
    if kind == AssetKind::Look {
        list.splice(0..0, ponko::look::LevelLook::ready().map(str::to_string));
    }
    if may_be_empty {
        list.insert(0, String::new());
    }
    let env = &mut *field.env;
    let picked = pick::list(
        ui,
        &response,
        List {
            count: list.len(),
            now: list.iter().position(|name| *name == now && !mixed),
            name: &|i| {
                if list[i].is_empty() {
                    "None".into()
                } else {
                    title(&list[i])
                }
            },
            about: &|i| match list[i].rsplit_once('/') {
                Some((folder, _)) => folder.to_string(),
                None if is_built_in(&list[i]) => "built in".into(),
                None => String::new(),
            },
            icon: Some(&mut |ui, i, at| {
                if !list[i].is_empty() {
                    picture(ui, env, &list[i], kind, at);
                }
            }),
        },
    );
    if !egui::Popup::is_any_open(ui.ctx()) {
        if missing {
            response.on_hover_text(format!(
                "There is no {now} in the assets folder. Click to find another."
            ));
        } else if !now.is_empty() {
            let env = &mut *field.env;
            response.on_hover_ui(|ui| about(ui, env, &now, kind));
        }
    }
    if hear {
        let playing = field.env.heard.as_ref() == Some(&now);
        let (icon, hint) = if playing {
            (icons::STOP, "Stop")
        } else {
            (icons::PLAY, "Play it")
        };
        if widgets::icon_button(ui, icon, playing, hint).clicked() {
            field.env.asks.push(Ask::Hear(now.clone()));
        }
    }
    if !find {
        if missing {
            let hint = "Find the file under its new place";
            if widgets::icon_button(ui, icons::MAGNIFYING_GLASS, false, hint).clicked() {
                return match moved(&names(field.env.project, kind), &now) {
                    Some(there) => {
                        field.env.asks.push(Ask::Say(format!("Found it: {there}")));
                        *value = json!(there);
                        true
                    }
                    None => {
                        let text = format!("No file is called {} any more", title(&now));
                        field.env.asks.push(Ask::Say(text));
                        false
                    }
                };
            }
        } else if widgets::icon_button(ui, icons::MAGNIFYING_GLASS, false, "Show it in Files").clicked() {
            field.env.asks.push(Ask::Show(now.clone()));
        }
    }
    let Some(name) = picked.map(|i| list[i].clone()) else {
        return false;
    };
    *value = if name.is_empty() && (optional(field.schema).is_some() || value.is_null()) {
        Value::Null
    } else {
        json!(name)
    };
    true
}

/// Where a file that isn't at `name` any more probably went: one of the
/// same name in another folder, or with another ending.
fn moved(names: &[String], name: &str) -> Option<String> {
    let file = |name: &str| name.rsplit('/').next().unwrap_or(name).to_lowercase();
    let stem = |name: &str| file(name).rsplit_once('.').map(|(stem, _)| stem.to_string());
    let same = names.iter().find(|n| file(n) == file(name));
    same.or_else(|| names.iter().find(|n| stem(n).is_some() && stem(n) == stem(name)))
        .cloned()
}

/// `text`, with dots in the middle if there is less room: the end of a
/// file's name says as much as its start.
fn fitting(ui: &Ui, text: &str, room: f32) -> String {
    let font = crate::theme::regular(size::BODY);
    let wide = |text: &str| {
        ui.painter()
            .layout_no_wrap(text.to_string(), font.clone(), egui::Color32::WHITE)
            .size()
            .x
    };
    let all = wide(text);
    if all <= room {
        return text.to_string();
    }
    let letters: Vec<char> = text.chars().collect();
    let mut keep = (letters.len() as f32 * room / all) as usize;
    while keep > 6 {
        let end = keep * 3 / 5;
        let start: String = letters[..keep - end].iter().collect();
        let end: String = letters[letters.len() - end..].iter().collect();
        let short = format!("{start}…{end}");
        if wide(&short) <= room {
            return short;
        }
        keep -= 1;
    }
    text.to_string()
}

/// A file's name without its folder.
pub fn title(name: &str) -> String {
    if let Some((_, own)) = name.split_once(':').filter(|_| is_built_in(name)) {
        return words(own);
    }
    name.rsplit('/').next().unwrap_or(name).to_string()
}

/// What hovering shows: the picture larger, its size, where it is.
fn about(ui: &mut Ui, env: &mut Env, name: &str, kind: AssetKind) {
    let t = theme(ui);
    if let Some(project) = env.project
        && let Some(picture) = env.thumbnails.get(ui.ctx(), project, name)
    {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(140.0), egui::Sense::hover());
        if kind == AssetKind::Image {
            super::color::checkers(ui, Rect::from_center_size(rect.center(), picture.fit(rect.size(), 1.5)));
        }
        picture.paint(ui.painter(), rect, t.text);
        let [w, h] = picture.size;
        if kind == AssetKind::Image && !name.starts_with("shape:") {
            ui.label(
                egui::RichText::new(format!("{w} × {h}"))
                    .size(size::SMALL)
                    .color(t.text_dim),
            );
        }
    }
    ui.label(name);
}

fn picture(ui: &Ui, env: &mut Env, name: &str, kind: AssetKind, at: Rect) {
    let t = theme(ui);
    let project = env.project.filter(|_| !name.is_empty());
    if let Some(picture) = project.and_then(|project| env.thumbnails.get(ui.ctx(), project, name)) {
        picture.paint(ui.painter(), at, t.text_dim);
        return;
    }
    let missing = is_missing(env.project, name);
    let icon = match (missing, kind, project) {
        (true, ..) => icons::WARNING,
        (false, AssetKind::Other, Some(project)) => project.kind(name).icon(),
        (false, kind, _) => kind.icon(),
    };
    let color = if missing { t.error } else { t.text_dim };
    ui.painter().text(
        at.center(),
        Align2::CENTER_CENTER,
        icon,
        theme::regular(size::ICON),
        color,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_file_is_found_by_its_name() {
        let names = ["art/crab.png", "art/rock.webp"].map(String::from);
        assert_eq!(moved(&names, "crab.png").as_deref(), Some("art/crab.png"));
        assert_eq!(moved(&names, "old/rock.png").as_deref(), Some("art/rock.webp"));
        assert_eq!(moved(&names, "fish.png"), None);
    }
}
