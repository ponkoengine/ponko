//! The Scatter panel: what grows here, and the rules by which each piece
//! finds its place.

use std::collections::{BTreeMap, BTreeSet};

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, pos2,
};
use ponko::terrain::{ScatterItem, ScatterMap, ScatterRules};

use super::{Mode, SCATTER, Sort, Target, store};
use crate::document::words;
use crate::editor::Editor;
use crate::fields::pick::{self, List};
use crate::fields::{Env, Kept};
use crate::ids::Ids;
use crate::land::panel::{Span, number, part, row};
use crate::log::Level as Weight;
use crate::panels::files::DraggedFile;
use crate::panels::{Panel, PanelDef, Place, sections};
use crate::pieces;
use crate::project::{AssetKind, Project};
use crate::theme::{self, size, space, theme};
use crate::view::Kind;
use crate::{icons, widgets};

inventory::submit! {
    PanelDef {
        id: SCATTER,
        title: "Scatter",
        icon: icons::TREE,
        place: Place::Right,
        order: 8,
        open_by_default: false,
        make: || Box::new(ScatterPanel::default()),
    }
}

/// Changes of a rule's numbers join while they are dragged.
const NUMBERS: u64 = 0x7363_6174_0000_0001;
/// A new scatter begins with up to so many pieces that sound like it.
const FIRST: usize = 4;
/// How often a piece comes beside the others, at most.
const OFTEN: f64 = 100.0;

#[derive(Default)]
struct ScatterPanel {
    open: BTreeMap<String, bool>,
    kept: Kept,
    /// Numbers are dragged.
    pulls: bool,
}

/// What a piece is called: its file without folder and ending, as words.
pub fn title(piece: &str) -> String {
    let name = piece.rsplit(['/', '#']).next().unwrap_or(piece);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    words(&stem.replace([' ', '-', ':'], "_"))
}

/// A number to read: 50,000.
pub fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn fits(project: &Project, name: &str) -> bool {
    matches!(project.kind(name), AssetKind::Model | AssetKind::Prefab)
}

/// What can be scattered: prefabs first, which are as large as somebody
/// wanted them and know what is solid.
fn all_pieces(project: &Project) -> Vec<String> {
    let mut names = project.of_kind(AssetKind::Prefab);
    names.extend(project.of_kind(AssetKind::Model));
    // Single trees, not whole things made of them.
    names.sort_by_key(|name| Sort::of(name).is_none());
    names
}

/// The pieces of the project that sound like `sort`.
fn guess(project: &Project, sort: Sort) -> Vec<String> {
    for kind in [AssetKind::Prefab, AssetKind::Model] {
        let mut names = project.of_kind(kind);
        names.retain(|name| !name.starts_with("shape:") && Sort::of(name) == Some(sort));
        // The plainest names: a rock, not a floor with rocks.
        let long = |name: &String| title(name).split(' ').count();
        let least = names.iter().map(long).min().unwrap_or(0);
        names.retain(|name| long(name) <= least + 1);
        if !names.is_empty() {
            names.truncate(FIRST);
            return names;
        }
    }
    Vec::new()
}

fn begin(editor: &mut Editor, sort: Sort, pieces: Vec<String>) {
    let mut rules = sort.rules();
    if sort != Sort::Rocks {
        // Not on the beach and on the rock, if the ground has both.
        let green = |name: &String| name.to_lowercase().contains("grass");
        rules.only_on = surfaces(editor).into_iter().filter(green).collect();
    }
    if let Err(why) = super::begin(editor, sort, rules, &pieces) {
        editor.toast(Weight::Error, why);
    }
}

fn begin_with_guess(editor: &mut Editor, sort: Sort) {
    let pieces = editor.project.as_ref().map(|project| guess(project, sort));
    begin(editor, sort, pieces.unwrap_or_default());
}

fn apply(editor: &mut Editor, target: &Target, label: &str, merge: Option<u64>, change: impl FnOnce(&mut ScatterMap)) {
    let Some(level) = editor.level_mut() else { return };
    if let Err(why) = super::change(&mut level.doc, &target.file, label, merge, change) {
        editor.toast(Weight::Error, why);
    }
}

fn add(editor: &mut Editor, target: &Target, names: Vec<String>) {
    let label = if names.len() == 1 { "Add a Piece" } else { "Add Pieces" };
    apply(editor, target, label, None, |map| {
        for name in names {
            if !map.items.iter().any(|item| item.piece == name) {
                map.items.push(ScatterItem::new(name));
            }
        }
    });
}

/// The surfaces that the level's terrains are made of.
fn surfaces(editor: &mut Editor) -> BTreeSet<String> {
    let parts = editor.level_mut().map(|level| level.at_hand());
    let Some((doc, Some(stage))) = parts.map(|parts| (parts.doc, parts.stage)) else {
        return BTreeSet::new();
    };
    let tiles = crate::land::field::tiles(doc, stage, &Ids::default());
    let names = tiles.iter().flat_map(|tile| {
        let names = crate::land::store::with(&tile.file, |map| {
            let names = map.layers().iter().map(|layer| layer.surface_name().to_string());
            names.collect::<Vec<_>>()
        });
        names.unwrap_or_default()
    });
    names.collect()
}

impl Panel for ScatterPanel {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        if editor.level().is_none_or(|level| level.camera.kind != Kind::Solid) {
            let text = "Forests, rocks and plants stand in 3D levels.";
            widgets::empty(ui, icons::TREE, "No 3D level open", text, |_| {});
            return;
        }
        let whole = ui.available_rect_before_wrap();
        let last = super::with(|wood| wood.last);
        let found = editor.level_mut().and_then(|level| {
            let parts = level.at_hand();
            let (doc, stage) = (parts.doc, parts.stage?);
            let target = super::target(doc, stage, parts.selection.primary(), last)?;
            Some((target, super::targets(doc, stage)))
        });
        self.take_files(ui, editor, whole, found.as_ref().map(|(target, _)| target));
        let Some((target, all)) = found else {
            ScrollArea::vertical().auto_shrink(false).show(ui, start_form(editor));
            return;
        };
        let Ok(map) = store::with(&target.file, ScatterMap::clone) else {
            return;
        };
        widgets::toolbar(ui, |ui| top(ui, editor, &target, &all));
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            self.pieces(ui, editor, &target, &map);
            self.brush(ui, editor);
            self.rules(ui, editor, &target, &map);
            self.by_hand(ui, editor, &target, &map);
        });
        // A drag that ended is a step of its own.
        if self.pulls && !ui.input(|i| i.pointer.any_down()) {
            self.pulls = false;
            if let Some(level) = editor.level_mut() {
                level.doc.seal();
            }
        }
    }
}

/// How a level without any begins.
fn start_form(editor: &mut Editor) -> impl FnOnce(&mut Ui) {
    |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(space::S);
        sections::hint(ui, "Nothing grows here yet. What should it be?");
        ui.add_space(space::S);
        for (sort, name, about) in Sort::ALL {
            let t = theme(ui);
            let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 66.0), Sense::click());
            let info = egui::WidgetInfo::labeled(egui::Role::Button, true, name);
            response.widget_info(|| info.clone());
            let card = rect.shrink2(Vec2::new(14.0, 3.0));
            let fill = if response.hovered() { t.hover } else { t.raised };
            ui.painter().rect_filled(card, CornerRadius::same(space::ROUND), fill);
            let first = editor.project.as_ref().and_then(|p| guess(p, sort).into_iter().next());
            let room = Rect::from_min_size(card.min + Vec2::new(8.0, 10.0), Vec2::splat(40.0));
            thumbnail(ui, editor, first.as_deref(), room);
            let x = room.right() + 10.0;
            let painter = ui.painter();
            let at = pos2(x, card.top() + 16.0);
            painter.text(at, Align2::LEFT_CENTER, name, theme::medium(size::BODY), t.text);
            let small = theme::regular(size::SMALL);
            let galley = painter.layout(about.to_string(), small, t.text_faint, card.right() - x - 6.0);
            painter.galley(pos2(x, card.top() + 24.0), galley, t.text_faint);
            if response.clicked() {
                begin_with_guess(editor, sort);
            }
        }
        ui.add_space(space::S);
        sections::hint(ui, "Or drag models and prefabs here from the files.");
        ui.add_space(space::S);
        sections::hint(
            ui,
            "For a whole meadow that sways, add the component Grass to the terrain.",
        );
    }
}

fn thumbnail(ui: &Ui, editor: &mut Editor, piece: Option<&str>, room: Rect) {
    let t = theme(ui);
    ui.painter().rect_filled(room, CornerRadius::same(3), t.field);
    let picture = piece.and_then(|piece| {
        let project = editor.project.as_ref()?;
        editor.thumbnails.get(ui.ctx(), project, piece)
    });
    if let Some(picture) = picture {
        picture.paint(ui.painter(), room, t.text_dim);
    } else {
        let font = theme::regular(size::ICON);
        ui.painter()
            .text(room.center(), Align2::CENTER_CENTER, icons::TREE, font, t.text_faint);
    }
}

fn top(ui: &mut Ui, editor: &mut Editor, target: &Target, all: &[Target]) {
    if editor.tool != SCATTER
        && widgets::button(ui, icons::PAINT_BRUSH, "Paint")
            .on_hover_text("Tab in the view")
            .clicked()
    {
        editor.tool = SCATTER;
    }
    let names: Vec<String> = editor.level().map_or_else(Vec::new, |level| {
        all.iter().map(|one| level.doc.label(one.id)).collect()
    });
    let now = all.iter().position(|one| one.id == target.id).unwrap_or(0);
    let name = names.get(now).map_or("", String::as_str);
    let text = RichText::new(format!("{name}  {}", icons::CARET_DOWN)).font(theme::medium(size::BODY));
    let button = egui::Button::new(text)
        .fill(Color32::TRANSPARENT)
        .truncate()
        .min_size(Vec2::new(0.0, space::ROW + 2.0));
    let button = ui.add(button);
    egui::Popup::menu(&button).show(|ui| {
        ui.set_width(200.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        for (one, name) in all.iter().zip(&names) {
            let icon = if one.id == target.id { icons::CHECK } else { "" };
            if widgets::menu_item(ui, icon, name, None, true).clicked() {
                super::with(|wood| (wood.last, wood.item) = (Some(one.id), 0));
                if let Some(level) = editor.level_mut() {
                    level.selection.set([one.id]);
                }
            }
        }
        ui.separator();
        for (sort, name, about) in Sort::ALL {
            let item = widgets::menu_item(ui, icons::PLUS, &format!("New {name}"), None, true);
            if item.on_hover_text(about).clicked() {
                begin_with_guess(editor, sort);
            }
        }
    });
    button.on_hover_text(format!("{}: which one is painted", target.name));
}

impl ScatterPanel {
    /// Models and prefabs that are dragged here grow from now on.
    fn take_files(&mut self, ui: &mut Ui, editor: &mut Editor, whole: Rect, target: Option<&Target>) {
        let area = ui.interact(whole, ui.scope_id().with("drop"), Sense::hover());
        let Some(project) = &editor.project else { return };
        let names = |file: &DraggedFile| -> Vec<String> {
            let one = std::iter::once(&file.0).filter(|name| !file.1.contains(name));
            let all = one.chain(&file.1).filter(|name| fits(project, pieces::file(name)));
            all.cloned().collect()
        };
        if area
            .dnd_hover_payload::<DraggedFile>()
            .is_none_or(|file| names(&file).is_empty())
        {
            return;
        }
        let line = Stroke::new(2.0, theme(ui).accent);
        ui.painter().rect_stroke(whole, 0.0, line, StrokeKind::Inside);
        let Some(file) = area.dnd_release_payload::<DraggedFile>() else {
            return;
        };
        let names = names(&file);
        match target {
            Some(target) => add(editor, target, names),
            None => {
                let sort = names.iter().find_map(|name| Sort::of(name)).unwrap_or_default();
                begin(editor, sort, names);
            }
        }
    }

    fn pieces(&mut self, ui: &mut Ui, editor: &mut Editor, target: &Target, map: &ScatterMap) {
        let stage = editor.level_mut().and_then(|level| level.at_hand().stage);
        let count = stage.map_or(0, |stage| stage.scatter_count(target.id));
        let about = format!("{} in the level", thousands(count));
        let head = sections::Part {
            key: "scatter.pieces",
            icon: icons::TREE,
            title: "Pieces",
            about: &about,
            reset: None,
            open: true,
        };
        if !sections::head(ui, &mut self.open, &head).open {
            return;
        }
        let total: f32 = map.items.iter().map(|item| item.weight).sum();
        let chosen = super::with(|wood| {
            wood.item = wood.item.min(map.items.len().saturating_sub(1));
            (wood.mode == Mode::Pieces).then_some(wood.item)
        });
        for (i, item) in map.items.iter().enumerate() {
            ui.push_id(i, |ui| {
                let share = if total > 0.0 { item.weight / total } else { 0.0 };
                match self.item(ui, editor, item, share, chosen == Some(i)) {
                    Some(Act::Choose) => super::with(|wood| (wood.item, wood.mode) = (i, Mode::Pieces)),
                    Some(Act::Weigh(weight)) => {
                        self.pulls = true;
                        apply(editor, target, "Change how often it comes", Some(NUMBERS), |map| {
                            map.items[i].weight = weight;
                        });
                    }
                    Some(Act::Remove) => apply(editor, target, "Remove a Piece", None, |map| {
                        map.remove_item(i);
                    }),
                    None => {}
                }
            });
        }
        if map.items.is_empty() {
            ui.add_space(6.0);
            let text = "Drag trees, rocks or plants here from the files, or pick them with the plus.";
            sections::hint(ui, text);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            ui.add_space(6.0);
            let plus = widgets::icon_button(ui, icons::PLUS, false, "Add a model or a prefab");
            if let Some(name) = choose(ui, editor, &plus) {
                add(editor, target, vec![name]);
            }
            let t = theme(ui);
            ui.label(RichText::new(about).size(size::SMALL).color(t.text_faint));
        });
        ui.add_space(6.0);
    }

    /// A row for one kind of piece.
    fn item(&mut self, ui: &mut Ui, editor: &mut Editor, item: &ScatterItem, share: f32, on: bool) -> Option<Act> {
        let t = theme(ui);
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
        let title = title(&item.piece);
        let info = egui::WidgetInfo::selected(egui::Role::Button, true, on, &title);
        response.widget_info(|| info.clone());
        let fill = match (on, ui.rect_contains_pointer(rect)) {
            (true, _) => t.selected,
            (_, true) => t.hover,
            _ => Color32::TRANSPARENT,
        };
        ui.painter().rect_filled(rect, 0.0, fill);
        let room = Rect::from_min_size(rect.min + Vec2::new(10.0, 4.0), Vec2::splat(32.0));
        thumbnail(ui, editor, Some(&item.piece), room);
        let project = editor.project.as_ref();
        let file = pieces::file(&item.piece);
        let there = file.starts_with("shape:") || project.is_some_and(|p| p.assets_folder().join(file).is_file());
        // The number and the cross at the right.
        let fields = Rect::from_min_max(pos2(rect.right() - 100.0, rect.top()), rect.max - Vec2::new(6.0, 0.0));
        let words = Rect::from_min_max(rect.min, pos2(fields.left() - 4.0, rect.bottom()));
        let painter = ui.painter().with_clip_rect(words.intersect(ui.clip_rect()));
        let at = pos2(room.right() + 10.0, rect.center().y);
        let color = if on { t.accent } else { t.text };
        let above = at - Vec2::new(0.0, 8.0);
        painter.text(above, Align2::LEFT_CENTER, title, theme::regular(size::BODY), color);
        let (about, color) = if there {
            (format!("{:.0} % of them", share * 100.0), t.text_faint)
        } else {
            ("the file is gone".into(), t.warn)
        };
        let below = at + Vec2::new(0.0, 9.0);
        painter.text(below, Align2::LEFT_CENTER, about, theme::regular(size::SMALL), color);
        let mut act = None;
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        let mut right = ui.new_child(egui::UiBuilder::new().max_rect(fields).layout(layout));
        right.spacing_mut().item_spacing.x = 4.0;
        let mut weight = item.weight;
        let mut env = Env::new(None, None, &mut editor.thumbnails, &mut self.kept);
        let span = Span {
            unit: "",
            slides: Some((0.0, 5.0)),
            ends: [0.0, OFTEN],
        };
        if number(&mut right, &mut env, &mut weight, 60.0, span) {
            act = Some(Act::Weigh(weight));
        }
        let gone = widgets::icon_button(&mut right, icons::X, false, "Take it out of the scatter");
        if gone.clicked() {
            act = Some(Act::Remove);
        }
        let hint = format!(
            "{}\nClick to put single ones by hand. The number is how often it comes.",
            item.piece
        );
        if response.on_hover_text(hint).clicked() {
            act = act.or(Some(Act::Choose));
        }
        act
    }

    fn brush(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let about = super::with(|wood| match wood.mode {
            Mode::Paint => "Paint",
            Mode::Pieces => "Single pieces",
        });
        let head = sections::Part {
            key: "scatter.brush",
            icon: icons::PAINT_BRUSH,
            title: "Brush",
            about,
            reset: None,
            open: true,
        };
        if !sections::head(ui, &mut self.open, &head).open {
            return;
        }
        let mut env = Env::new(None, None, &mut editor.thumbnails, &mut self.kept);
        sections::body(ui, |ui| {
            super::with(|wood| {
                let modes = [("Paint", "1"), ("Single Pieces", "2")].map(|(a, b)| (a.to_string(), b.to_string()));
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    let now = Mode::ALL.iter().position(|(mode, ..)| *mode == wood.mode);
                    if let Some(i) = sections::chips(ui, now, &modes) {
                        (wood.mode, editor.tool) = (Mode::ALL[i].0, SCATTER);
                    }
                });
                if wood.mode == Mode::Pieces {
                    let text = "Click to put the chosen piece, drag one to move it: the wheel turns it, with Shift \
                                it grows. Shift-click or Delete takes it away, a right click chooses its kind.";
                    sections::hint(ui, text);
                    return;
                }
                row(ui, "Size", "How far it reaches from its middle", |ui| {
                    let wide = ui.available_width();
                    let span = Span {
                        unit: "m",
                        slides: Some((0.5, 60.0)),
                        ends: [0.5, f64::from(super::tool::FAR)],
                    };
                    number(ui, &mut env, &mut wood.radius, wide, span);
                });
                part(
                    ui,
                    &mut env,
                    "Density",
                    "How close together it grows",
                    &mut wood.density,
                );
                let hint = "How much of it thins out to the side";
                part(ui, &mut env, "Edge", hint, &mut wood.edge);
                sections::hint(ui, "Hold Shift to erase. Paths and roads keep their way free.");
            });
        });
    }

    fn rules(&mut self, ui: &mut Ui, editor: &mut Editor, target: &Target, map: &ScatterMap) {
        let head = sections::Part {
            key: "scatter.rules",
            icon: icons::SLIDERS_HORIZONTAL,
            title: "Rules",
            about: "",
            reset: None,
            open: true,
        };
        if !sections::head(ui, &mut self.open, &head).open {
            return;
        }
        let surfaces = surfaces(editor);
        let mut rules = map.rules.clone();
        let mut seed = map.seed;
        let mut env = Env::new(None, None, &mut editor.thumbnails, &mut self.kept);
        sections::body(ui, |ui| {
            if rule_fields(ui, &mut env, &mut rules, &surfaces) {
                self.pulls = true;
            }
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let hint = "The same rules, but other places. What was put by hand stays";
                let button = widgets::button(ui, icons::DICE_FIVE, "Another Arrangement");
                if button.on_hover_text(hint).clicked() {
                    seed = seed.wrapping_add(1);
                }
            });
        });
        if rules != map.rules {
            apply(editor, target, "Change the Rules", Some(NUMBERS), |map| {
                map.rules = rules
            });
        }
        if seed != map.seed {
            apply(editor, target, "Another Arrangement", None, |map| map.seed = seed);
        }
    }

    /// What was moved, put and taken away one by one.
    fn by_hand(&mut self, ui: &mut Ui, editor: &mut Editor, target: &Target, map: &ScatterMap) {
        let (put, gone) = (map.placed.len(), map.removed.len());
        if put + gone == 0 {
            return;
        }
        let about = format!("{} put, {} taken away", thousands(put), thousands(gone));
        let head = sections::Part {
            key: "scatter.hand",
            icon: icons::HAND,
            title: "By Hand",
            about: &about,
            reset: None,
            open: true,
        };
        if !sections::head(ui, &mut self.open, &head).open {
            return;
        }
        sections::body(ui, |ui| {
            let text = format!("{about}. They stay as they are when the rules change.");
            sections::hint(ui, &text);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                let hint = "Takes back all that was done to single pieces";
                let button = widgets::button(ui, icons::ARROW_COUNTER_CLOCKWISE, "Only the Rules");
                if button.on_hover_text(hint).clicked() {
                    apply(editor, target, "Only the Rules", None, |map| {
                        map.placed.clear();
                        map.removed.clear();
                    });
                }
            });
        });
    }
}

enum Act {
    Choose,
    Weigh(f32),
    Remove,
}

/// The list of what can be scattered under `response`; the one picked.
fn choose(ui: &Ui, editor: &mut Editor, response: &egui::Response) -> Option<String> {
    let names = all_pieces(editor.project.as_ref()?);
    let (project, thumbnails) = (editor.project.as_ref()?, &mut editor.thumbnails);
    let mut picture = |ui: &Ui, i: usize, room: Rect| {
        if let Some(picture) = thumbnails.get(ui.ctx(), project, &names[i]) {
            picture.paint(ui.painter(), room, theme(ui).text_dim);
        }
    };
    let list = List {
        count: names.len(),
        now: None,
        name: &|i| title(&names[i]),
        about: &|i| names[i].rsplit('/').next().unwrap_or(&names[i]).to_string(),
        icon: Some(&mut picture),
    };
    let picked = pick::list(ui, response, list);
    picked.map(|i| names[i].clone())
}

/// All rules; whether one changed.
fn rule_fields(ui: &mut Ui, env: &mut Env, rules: &mut ScatterRules, surfaces: &BTreeSet<String>) -> bool {
    let mut changed = false;
    let mut one = |ui: &mut Ui, name: &str, hint: &str, value: &mut f32, unit, most: f64, ends: [f64; 2]| {
        row(ui, name, hint, |ui| {
            let wide = ui.available_width();
            let slides = Some((ends[0].max(0.0), most));
            changed |= number(ui, env, value, wide, Span { unit, slides, ends });
        });
    };
    let hint = "How many there are on 100 square metres where it is painted fully";
    let most = if rules.per_100_m2 > 50.0 { 1000.0 } else { 50.0 };
    one(ui, "On 100 m²", hint, &mut rules.per_100_m2, "", most, [0.0, 10_000.0]);
    let hint = "How far apart they are at least";
    one(ui, "Apart", hint, &mut rules.min_distance, "m", 10.0, [0.0, 100.0]);
    let hint = "How far they are turned at random";
    one(ui, "Turned", hint, &mut rules.turn, "°", 360.0, [0.0, 360.0]);
    let hint = "How deep they are in the ground";
    one(ui, "Sunk", hint, &mut rules.sink, "m", 2.0, [-10.0, 100.0]);
    let hint = "How far they stay from the middle of a path and the edge of a road";
    one(ui, "Off Paths", hint, &mut rules.beside_paths, "m", 10.0, [-1.0, 100.0]);
    let mut lean = rules.lean_with_ground;
    let hint = "0 % upright, as trees; 100 % as the ground lies, as stones";
    part(ui, env, "Lean", hint, &mut lean);
    changed |= lean != rules.lean_with_ground;
    rules.lean_with_ground = lean;
    let pair = |ui: &mut Ui, env: &mut Env, name: &str, hint: &str, pair: &mut [f32; 2], unit, ends| {
        let before = *pair;
        row(ui, name, hint, |ui| {
            let wide = (ui.available_width() - 26.0) / 2.0;
            let [low, high] = pair;
            for (key, value) in [("low", low), ("high", high)] {
                if key == "high" {
                    ui.label("to");
                }
                let slides = None;
                ui.push_id(key, |ui| number(ui, env, value, wide, Span { unit, slides, ends }));
            }
        });
        // The one that was changed takes the other along.
        if pair[0] > pair[1] {
            let to = if pair[0] == before[0] { pair[1] } else { pair[0] };
            *pair = [to; 2];
        }
        *pair != before
    };
    let hint = "The smallest and the largest, as parts of the model's own size";
    changed |= pair(ui, env, "Size", hint, &mut rules.scale, "×", [0.01, 100.0]);
    let hint = "How steep the ground can be";
    changed |= pair(ui, env, "Slope", hint, &mut rules.slope, "°", [0.0, 90.0]);
    let of_height = "metres from the terrain's zero";
    let far = "Farther away it isn't drawn. Good for grass and pebbles";
    for (name, hint, value, usual, slides, ends) in [
        (
            "Higher than",
            of_height,
            &mut rules.min_height,
            0.0,
            (-50.0, 200.0),
            [-10_000.0, 10_000.0],
        ),
        (
            "Lower than",
            of_height,
            &mut rules.max_height,
            50.0,
            (-50.0, 200.0),
            [-10_000.0, 10_000.0],
        ),
        (
            "Seen up to",
            far,
            &mut rules.distance,
            80.0,
            (10.0, 500.0),
            [1.0, 100_000.0],
        ),
    ] {
        row(ui, name, hint, |ui| {
            let mut on = value.is_some();
            if ui.checkbox(&mut on, "").changed() {
                *value = on.then_some(usual);
                changed = true;
            }
            if let Some(value) = value {
                let wide = ui.available_width();
                let slides = Some(slides);
                changed |= number(
                    ui,
                    env,
                    value,
                    wide,
                    Span {
                        unit: "m",
                        slides,
                        ends,
                    },
                );
            }
        });
    }
    row(
        ui,
        "Shadows",
        "Whether they throw shadows. Grass is faster without",
        |ui| {
            changed |= ui.checkbox(&mut rules.shadows, "").changed();
        },
    );
    // Those that no terrain here has stay in sight, to take them out.
    let all: BTreeSet<&String> = surfaces.iter().chain(&rules.only_on).collect();
    if !all.is_empty() {
        let mut only = rules.only_on.clone();
        row(
            ui,
            "Only on",
            "The layers of the ground it grows on; none chosen: on all",
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                    for &name in &all {
                        let on = only.contains(name);
                        let text = words(&name.replace(['-', ' '], "_"));
                        if ui.selectable_label(on, text).clicked() {
                            if on {
                                only.retain(|other| other != name);
                            } else {
                                only.push(name.clone());
                            }
                            changed = true;
                        }
                    }
                });
            },
        );
        rules.only_on = only;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_have_names_to_read() {
        assert_eq!(title("prefabs/pine_tree-A.json"), "Pine tree A");
        assert_eq!(title("kit.glb#rock_small"), "Rock small");
        assert_eq!(thousands(50_000), "50,000");
        assert_eq!(thousands(999), "999");
        assert_eq!(Sort::of("Tree_Round.json"), Some(Sort::Trees));
        for other in ["street.glb", "fire.json", "rocket.glb", "house.glb"] {
            assert_eq!(Sort::of(other), None, "{other}");
        }
    }
}
