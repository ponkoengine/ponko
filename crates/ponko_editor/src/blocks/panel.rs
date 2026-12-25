//! The Blocks panel: what to build with, and which model file it is from.

use std::collections::HashMap;
use std::path::PathBuf;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, pos2,
};
use ponko::blocks::{BlockMap, GREY_BLOCKS};
use ponko::prelude::{Vec3, vec3};

use super::{BLOCKS, Target, look, plan};
use crate::document::words;
use crate::editor::Editor;
use crate::panels::files::DraggedFile;
use crate::panels::{Panel, PanelDef, Place, sections};
use crate::pieces::{self, Contents};
use crate::project::AssetKind;
use crate::theme::{self, size, space, theme};
use crate::view::Kind;
use crate::{icons, widgets};

inventory::submit! {
    PanelDef {
        id: BLOCKS,
        title: "Blocks",
        icon: icons::WALL,
        place: Place::Right,
        order: 6,
        open_by_default: false,
        make: || Box::new(BlocksPanel::default()),
    }
}

/// Changes of the size of a cell join while a number is dragged.
const SIZE: u64 = 0x626C_6F63_6B73_0002;
/// The size of a block's button.
const TILE: Vec2 = Vec2::new(84.0, 88.0);

/// What each grey block is good for.
const ABOUT: [(&str, &str); 12] = [
    ("cube", "The whole cell: ground, and thick walls"),
    ("half", "Half as high as the cell"),
    (
        "floor",
        "Lies under the cell: walls stand on it, and it is the ceiling of what is below",
    ),
    ("ramp", "Up one level over one cell"),
    ("low_ramp", "The lower half of a ramp over two cells"),
    ("high_ramp", "The upper half of a ramp over two cells"),
    ("stairs", "Up one level; walked on like a ramp"),
    (
        "wall",
        "Stands at one side of the cell. Two of them in a cell make a corner",
    ),
    ("corner", "Walls at two sides"),
    ("door", "A wall to walk through. Click on a wall to put it there"),
    ("window", "A wall to look through. Click on a wall to put it there"),
    ("pillar", "Stands in the middle of the cell"),
];

#[derive(Default)]
struct BlocksPanel {
    /// The names in the file of the set, and when that was saved.
    names: Option<(PathBuf, Option<std::time::SystemTime>, Vec<String>)>,
    /// The color of each material file, and when that was saved.
    colors: HashMap<PathBuf, (Option<std::time::SystemTime>, Option<Color32>)>,
}

impl Panel for BlocksPanel {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        if editor.level().is_none_or(|level| level.camera.kind != Kind::Solid) {
            let text = "Rooms, walls and ramps are built in 3D levels.";
            widgets::empty(ui, icons::WALL, "No 3D level open", text, |_| {});
            return;
        }
        let whole = ui.available_rect_before_wrap();
        let Some(level) = editor.level() else { return };
        let target = match super::with(|b| b.target(&level.doc, &level.selection)) {
            Ok(target) => target,
            Err(why) => {
                widgets::empty(ui, icons::WARNING, "The blocks can't be read", &why, |_| {});
                return;
            }
        };
        self.take_file(ui, editor, whole, &target);
        widgets::toolbar(ui, |ui| self.top(ui, editor, &target));
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            sections::body(ui, |ui| {
                self.palette(ui, editor, &target);
                ui.add_space(6.0);
                size_of_cells(ui, editor, &target);
                ui.add_space(2.0);
                let text = "Right-click a block in the view to go on with it. R turns, Q and E change the level.";
                sections::hint(ui, text);
            });
        });
    }
}

/// Changes the map that is built.
fn change(editor: &mut Editor, target: &Target, label: &str, merge: bool, with: impl FnOnce(BlockMap) -> BlockMap) {
    let Some(level) = editor.level_mut() else { return };
    let map = with((*target.map).clone());
    let edit = |tx: &mut crate::document::Tx| super::change(tx, target, &map);
    let id = if merge {
        level.doc.edit_merged(label, SIZE, edit)
    } else {
        level.doc.edit(label, edit)
    };
    level.selection.set([id]);
}

/// The same map with cells of another size.
fn sized(map: &BlockMap, size: Vec3) -> BlockMap {
    let mut new = BlockMap::new(size)
        .with_set(map.set_file())
        .with_materials(&map.walls, &map.floor, &map.slopes);
    new.solid = map.solid;
    for (cell, block) in map.cells() {
        new.set(cell, Some(block));
    }
    for (cell, floor) in map.floors() {
        new.set_floor(cell, Some(floor));
    }
    new
}

fn use_set(editor: &mut Editor, target: &Target, file: &str) {
    if target.map.set_file() != file {
        change(editor, target, "Change the Blocks", false, |map| map.with_set(file));
    }
}

impl BlocksPanel {
    /// A model that is dragged here is the set to build with.
    fn take_file(&mut self, ui: &mut Ui, editor: &mut Editor, whole: Rect, target: &Target) {
        let area = ui.interact(whole, ui.scope_id().with("drop"), Sense::hover());
        let Some(project) = &editor.project else { return };
        let fits = |name: &str| project.kind(pieces::file(name)) == AssetKind::Model;
        if area
            .dnd_hover_payload::<DraggedFile>()
            .is_none_or(|file| !fits(&file.0))
        {
            return;
        }
        let line = Stroke::new(2.0, theme(ui).accent);
        ui.painter().rect_stroke(whole, 0.0, line, StrokeKind::Inside);
        if let Some(file) = area.dnd_release_payload::<DraggedFile>() {
            let file = pieces::file(&file.0).to_string();
            use_set(editor, target, &file);
        }
    }

    fn top(&mut self, ui: &mut Ui, editor: &mut Editor, target: &Target) {
        if editor.tool != BLOCKS
            && widgets::button(ui, icons::PENCIL_SIMPLE, "Build")
                .on_hover_text("Tab in the view")
                .clicked()
        {
            editor.tool = BLOCKS;
        }
        let now = target.map.set_file().to_string();
        let title = |name: &str| match name {
            "" => "Grey Blocks".to_string(),
            name => name.rsplit('/').next().unwrap_or(name).to_string(),
        };
        let text = RichText::new(format!("{}  {}", title(&now), icons::CARET_DOWN)).font(theme::medium(size::BODY));
        let button = egui::Button::new(text)
            .fill(Color32::TRANSPARENT)
            .truncate()
            .min_size(Vec2::new(0.0, space::ROW + 2.0));
        let button = ui.add(button);
        let missing = !now.is_empty()
            && editor
                .project
                .as_ref()
                .is_some_and(|p| !p.assets_folder().join(&now).is_file());
        let hint = if missing {
            format!("There is no {now} in the assets folder, so all of it is grey")
        } else {
            "The model file the blocks are from. It can be changed at any time: a block of the same name takes the \
             place of the grey one"
                .into()
        };
        let mut models = editor
            .project
            .as_ref()
            .map_or_else(Vec::new, |project| project.of_kind(AssetKind::Model));
        models.retain(|name| pieces::split(name).1.is_none() && !name.starts_with("shape:"));
        egui::Popup::menu(&button).show(|ui| {
            ui.set_width(260.0);
            ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for name in std::iter::once(String::new()).chain(models) {
                    let icon = if name == now { icons::CHECK } else { "" };
                    if widgets::menu_item(ui, icon, &title(&name), None, true).clicked() {
                        use_set(editor, target, &name);
                    }
                }
            });
        });
        button.on_hover_text(hint);
    }

    /// The names of the objects of `file`.
    fn names(&mut self, editor: &Editor, file: &str) -> &[String] {
        let path = editor.project.as_ref().map(|p| p.assets_folder().join(file));
        let Some(path) = path.filter(|_| !file.is_empty()) else {
            return &[];
        };
        let saved = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if !self.names.as_ref().is_some_and(|(p, s, _)| *p == path && *s == saved) {
            let names = Contents::read(&path).map_or_else(Vec::new, |c| c.objects);
            self.names = Some((path, saved, names));
        }
        self.names.as_ref().map_or(&[], |(.., names)| names)
    }

    /// The color of what stands in `slot` of the map, a material file.
    fn color(&mut self, editor: &Editor, slot: &str) -> Option<Color32> {
        let project = editor.project.as_ref().filter(|_| !slot.is_empty())?;
        let path = project.assets_folder().join(slot);
        let saved = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if self.colors.get(&path).is_none_or(|(s, _)| *s != saved) {
            let color = crate::editors::material::from_afar(&project.assets_folder(), slot);
            self.colors.insert(path.clone(), (saved, color));
        }
        self.colors.get(&path)?.1
    }

    fn palette(&mut self, ui: &mut Ui, editor: &mut Editor, target: &Target) {
        let file = target.map.set_file().to_string();
        let grey = GREY_BLOCKS.map(str::to_string);
        let own = self.names(editor, &file);
        // Those of the file that stand for no grey one come after them.
        let more = own.iter().filter(|name| {
            let same = |grey: &String| grey.eq_ignore_ascii_case(name);
            !grey.iter().any(same)
        });
        // Each with what the file calls it, if it has it.
        let list: Vec<(String, Option<String>)> = grey
            .iter()
            .map(|name| (name.clone(), own.iter().find(|o| o.eq_ignore_ascii_case(name)).cloned()))
            .chain(more.map(|name| (name.clone(), Some(name.clone()))))
            .collect();
        // Those of the walls, the floors and the slopes.
        let map = &target.map;
        let colors = [&map.walls, &map.floor, &map.slopes].map(|file| self.color(editor, file));
        let gap = 5.0;
        let columns = ((ui.available_width() + gap) / (TILE.x + gap)).floor().max(1.0);
        let wide = ((ui.available_width() + gap) / columns - gap).floor();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(gap);
            for (name, of_file) in &list {
                let (rect, response) = ui.allocate_exact_size(Vec2::new(wide, TILE.y), Sense::click());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                self.tile(ui, editor, target, name, of_file.as_deref(), colors, rect, &response);
                let about = ABOUT.iter().find(|(n, _)| n == name).map(|(_, about)| *about);
                if response.clicked() {
                    super::with(|b| b.take(name));
                    editor.tool = BLOCKS;
                }
                if let Some(about) = about {
                    response.on_hover_text(about);
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn tile(
        &self,
        ui: &mut Ui,
        editor: &mut Editor,
        target: &Target,
        name: &str,
        of_file: Option<&str>,
        [walls, floor, slopes]: [Option<Color32>; 3],
        rect: Rect,
        response: &egui::Response,
    ) {
        let t = theme(ui);
        let title = words(&name.replace('_', " "));
        let on = super::with(|b| b.block.name().eq_ignore_ascii_case(name));
        let info = egui::WidgetInfo::selected(egui::Role::Button, true, on, &title);
        response.widget_info(|| info.clone());
        let round = CornerRadius::same(space::ROUND);
        let fill = match (on, response.hovered()) {
            (true, _) => t.selected,
            (_, true) => t.hover,
            _ => t.raised,
        };
        ui.painter().rect_filled(rect, round, fill);
        if on {
            ui.painter()
                .rect_stroke(rect, round, Stroke::new(1.5, t.accent), StrokeKind::Inside);
        }
        let room = Rect::from_min_max(rect.min + Vec2::new(8.0, 7.0), rect.max - Vec2::new(8.0, 23.0));
        let stage = editor.level_mut().and_then(|level| level.at_hand().stage);
        let piece = stage.map(|stage| super::with(|b| b.piece(stage, &target.map, name)));
        let small = piece.filter(|p| of_file.is_none() && p.mesh.indices.len() <= 3 * look::MOST);
        if let Some(piece) = small {
            let mut size = target.map.cell_size();
            if plan::is_floor(name) {
                // It has little height, so it can be seen larger.
                size = vec3(size.x, size.y * 0.5, size.z);
            }
            // Grey, light enough to see its sides in either theme.
            let grey = if t.mode == theme::Mode::Dark {
                t.text_dim
            } else {
                t.text_faint
            };
            let walls = if plan::is_floor(name) { floor } else { walls };
            let tops = if plan::is_slope(name) { slopes } else { walls };
            let color = |normal: Vec3| if normal.y > 0.01 { tops } else { walls }.unwrap_or(grey);
            look::draw(ui.painter(), room, &piece.mesh, size, color);
        } else if let Some(project) = &editor.project {
            let picture = format!("{}#{}", target.map.set_file(), of_file.unwrap_or(name));
            if let Some(picture) = editor.thumbnails.get(ui.ctx(), project, &picture) {
                picture.paint(ui.painter(), room, t.text_dim);
            }
        }
        let text = ui.painter().with_clip_rect(rect.shrink(3.0).intersect(ui.clip_rect()));
        let at = pos2(rect.center().x, rect.bottom() - 13.0);
        let color = if on { t.text } else { t.text_dim };
        text.text(at, Align2::CENTER_CENTER, title, theme::regular(size::SMALL), color);
    }
}

fn size_of_cells(ui: &mut Ui, editor: &mut Editor, target: &Target) {
    let mut size = target.map.cell_size();
    let (mut any, mut done) = (false, false);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let t = theme(ui);
        ui.add_space(8.0);
        ui.label(RichText::new("Cell").color(t.text_dim));
        for (axis, hint) in [(0, "How wide a cell is"), (1, "How high"), (2, "How deep")] {
            let field = egui::DragValue::new(&mut size[axis])
                .range(0.1..=100.0)
                .speed(0.02)
                .max_decimals(2)
                .suffix(" m");
            let response = ui.add_sized(Vec2::new(62.0, space::ROW), field).on_hover_text(hint);
            any |= response.changed();
            done |= response.drag_stopped() || response.lost_focus();
        }
    });
    if any && size != target.map.cell_size() {
        change(editor, target, "Resize the Cells", true, |map| sized(&map, size));
    }
    if done && let Some(level) = editor.level_mut() {
        level.doc.seal();
    }
}
