//! What is in a model, below its settings in the inspector: its objects,
//! materials, clips and joints, each to be dragged into a level.

use std::sync::Arc;

use eframe::egui::{CollapsingHeader, CursorIcon, Id, RichText, Ui};

use super::sprite_clips::line;
use super::track::clock;
use crate::asset_settings::{self, In};
use crate::editor::Editor;
use crate::panels::files::{DraggedFile, ghost};
use crate::pieces::{Contents, Piece};
use crate::theme::{size, space};
use crate::{icons, widgets};

/// A list longer than this starts closed.
const LONG: usize = 12;

pub fn ui(ui: &mut Ui, editor: &Editor, name: &str) {
    let Some(project) = &editor.project else { return };
    // Read again only when the project changed.
    let id = Id::unique("contents of a model").with((project.revision, name));
    let known = ui.data(|d| d.get_temp::<Arc<Contents>>(id));
    let all = known.unwrap_or_else(|| {
        let mut read = Contents::read(&project.file(name)).unwrap_or_default();
        cut(&mut read, editor, name);
        let read = Arc::new(read);
        ui.data_mut(|d| {
            d.remove_by_type::<Arc<Contents>>();
            d.insert_temp(id, read.clone());
        });
        read
    });
    let groups: [(&str, &str, &str, usize); 4] = [
        (
            "Objects",
            icons::CUBE,
            "Drag one into the view: it stands there alone",
            all.objects.len(),
        ),
        (
            "Materials",
            icons::PALETTE,
            "Drag one onto a model in the view: it is painted with it",
            all.materials.len(),
        ),
        (
            "Clips",
            icons::FILM_STRIP,
            "Drag one onto this model in the view: it plays it",
            all.clips.len(),
        ),
        (
            "Joints",
            icons::BONE,
            "Drag one onto this model in the view: an entity follows it, for what is held or worn",
            all.joints.len(),
        ),
    ];
    for (title, icon, hint, count) in groups {
        // One object is the model itself.
        if count == 0 || (title == "Objects" && count == 1) {
            continue;
        }
        ui.add_space(space::S);
        let head = RichText::new(format!("{title}  {count}")).size(size::BODY);
        let group = CollapsingHeader::new(head).id_salt(title).default_open(count <= LONG);
        let group = group.show_unindented(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for i in 0..count {
                let (piece, about, deep) = match title {
                    "Objects" => (Piece::Object(&all.objects[i]), String::new(), 0),
                    "Materials" => (Piece::Material(&all.materials[i]), String::new(), 0),
                    "Clips" => {
                        let (clip, seconds) = &all.clips[i];
                        (Piece::Clip(clip), format!("{} s", clock(*seconds, 0.01)), 0)
                    }
                    _ => (Piece::Joint(&all.joints[i].0), String::new(), all.joints[i].1),
                };
                row(ui, name, piece, icon, &about, deep, hint);
            }
        });
        group.header_response.on_hover_text(hint);
    }
}

/// The clips are those the game knows: with what is cut out of them.
fn cut(all: &mut Contents, editor: &Editor, name: &str) {
    let project = editor.project.as_ref();
    let said = project.and_then(|p| asset_settings::said(p, &editor.asset_settings, In::Use, name).ok());
    if let Some(said) = said {
        let clips = super::model::clips(all, &said.all);
        all.clips = clips;
    }
}

fn row(ui: &mut Ui, name: &str, piece: Piece, icon: &str, about: &str, deep: usize, hint: &str) {
    let (Piece::Object(title) | Piece::Material(title) | Piece::Clip(title) | Piece::Joint(title)) = piece;
    let shown = format!("{}{icon}  {title}", "    ".repeat(deep.min(8)));
    let row = line(ui, &shown, about, false, false);
    if row.dragged() {
        ghost(ui, icon, title, 1);
        let whole = piece.name(name);
        row.dnd_set_drag_payload(DraggedFile(whole.clone(), vec![whole], Vec::new()));
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        return;
    }
    let row = row.on_hover_cursor(CursorIcon::Grab).on_hover_text(hint);
    if let Piece::Object(_) | Piece::Joint(_) = piece {
        row.context_menu(|ui| {
            if widgets::menu_item(ui, icons::COPY, "Copy Name", None, true).clicked() {
                let text = match piece {
                    Piece::Object(_) => piece.name(name),
                    _ => title.to_string(),
                };
                ui.ctx().copy_text(text);
                ui.close();
            }
        });
    }
}
