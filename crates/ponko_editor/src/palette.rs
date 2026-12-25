//! The palette: one box to find any command, asset, panel or entity to
//! add by typing a part of its name.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Id, Key, Margin, Modifiers, Order, RichText, ScrollArea, Sense, Stroke,
    TextEdit, Ui, Vec2,
};

use crate::document;
use crate::editor::{Editor, Request};
use crate::new_component::Form;
use crate::project::AssetKind;
use crate::stage::Place;
use crate::theme::{self, size, space};
use crate::view::Kind;
use crate::{about, commands, components, entities, files, icons, keys, overrides, panels, schema};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Of {
    Everything,
    Commands,
    Assets,
    Entities,
    Components,
    Prefabs,
}

pub struct Palette {
    of: Of,
    text: String,
    at: usize,
    /// Whether the chosen row should be scrolled to.
    moved: bool,
    /// The rows, and what they were found for: many files take a while.
    rows: Option<(String, u64, Vec<Row>)>,
    /// Where what is added goes, if not to the middle of the view.
    place: Option<Place>,
    /// Who gets the component or the prefab, if not the selection.
    to: Option<Vec<document::Id>>,
}

impl Palette {
    const fn of(of: Of) -> Self {
        Self {
            of,
            text: String::new(),
            at: 0,
            moved: false,
            rows: None,
            place: None,
            to: None,
        }
    }

    pub const fn everything() -> Self {
        Self::of(Of::Everything)
    }

    pub const fn commands() -> Self {
        Self::of(Of::Commands)
    }

    /// Levels and other files.
    pub const fn assets() -> Self {
        Self::of(Of::Assets)
    }

    /// Entities to add to the level.
    pub const fn entities() -> Self {
        Self::of(Of::Entities)
    }

    /// Components to add to the selected entities.
    pub const fn components() -> Self {
        Self::of(Of::Components)
    }

    /// Prefabs for the instances that are said with [`Self::to`].
    pub const fn prefabs() -> Self {
        Self::of(Of::Prefabs)
    }

    /// Has what is added go to `place`.
    pub fn at(mut self, place: Option<Place>) -> Self {
        self.place = place;
        self
    }

    /// Has it be about `ids`.
    pub fn to(mut self, ids: Vec<document::Id>) -> Self {
        self.to = Some(ids);
        self
    }

    /// Types `text`, for pictures of it.
    pub fn typed(mut self, text: &str) -> Self {
        self.text = text.to_string();
        self
    }
}

#[derive(Clone)]
enum Do {
    Command(&'static str),
    /// One of the project's own, by its name.
    Own(String),
    Open(String),
    /// A file of the game's code, in the program for it.
    Code(String),
    Panel(&'static str),
    Add(&'static str),
    AddComponent(String),
    /// The form for one of the game's own.
    NewComponent(String),
    Swap(String),
}

struct Row {
    icon: &'static str,
    color: Option<Color32>,
    name: String,
    /// What it is, in faint letters.
    about: String,
    keys: String,
    run: Do,
    score: i32,
    /// Its heading, in lists that have them.
    group: &'static str,
}

fn rows(ctx: &egui::Context, editor: &Editor, palette: &Palette) -> Vec<Row> {
    let t = theme::of(ctx);
    let mut rows = Vec::new();
    let of = |list: &[Of]| list.contains(&palette.of);
    let mut add = |icon, color, name: String, about: &str, keys: String, run| {
        // The kind counts too: "open crab" and "add cube" find theirs.
        if let Some(score) = score(&palette.text, &name).or_else(|| score(&palette.text, &format!("{about} {name}"))) {
            let about = about.to_string();
            rows.push(Row {
                icon,
                color,
                name,
                about,
                keys,
                run,
                score,
                group: "",
            });
        }
    };
    if of(&[Of::Everything, Of::Assets])
        && let Some(project) = &editor.project
    {
        for asset in project.assets.iter().filter(|a| !a.folder) {
            let name = asset.name.clone();
            add(
                asset.kind.icon(),
                None,
                name.clone(),
                asset.kind.name(),
                String::new(),
                Do::Open(name),
            );
        }
        for file in &project.index.code {
            let (icon, about) = (AssetKind::Code.icon(), AssetKind::Code.name());
            add(icon, None, file.clone(), about, String::new(), Do::Code(file.clone()));
        }
    }
    if of(&[Of::Prefabs])
        && let Some(project) = &editor.project
    {
        let level = editor.level();
        let of = palette
            .to
            .iter()
            .flatten()
            .filter_map(|&id| level?.doc.entity(id)?.prefab());
        let now: Vec<&str> = of.collect();
        let others = project.assets.iter().filter(|a| a.kind.is_prefab());
        for asset in others.filter(|a| !now.contains(&a.name.as_str())) {
            add(
                icons::PACKAGE,
                Some(t.kind_group),
                overrides::title(&asset.name),
                &asset.name,
                String::new(),
                Do::Swap(asset.name.clone()),
            );
        }
    }
    if of(&[Of::Everything, Of::Entities])
        && let Some(level) = editor.level()
    {
        for preset in entities::presets(level.camera.kind) {
            let color = match level.camera.kind {
                Kind::Flat => t.kind_2d,
                Kind::Solid => t.kind_3d,
            };
            let about = if palette.of == Of::Everything {
                "Add"
            } else {
                preset.group
            };
            add(
                preset.icon,
                Some(color),
                preset.name.into(),
                about,
                String::new(),
                Do::Add(preset.name),
            );
        }
    }
    if of(&[Of::Everything, Of::Commands]) {
        for command in commands::all().filter(|c| c.can(editor) && c.menu.is_some()) {
            let menu = command.menu.map_or("", |(menu, _)| menu.name());
            let keys = keys::text(ctx, command.id);
            add(
                command.icon,
                None,
                command.name.into(),
                menu,
                keys,
                Do::Command(command.id),
            );
        }
        for (name, line) in editor
            .outside
            .own
            .commands
            .iter()
            .filter(|_| crate::outside::own::can(editor))
        {
            let run = Do::Own(name.clone());
            add(
                icons::TERMINAL_WINDOW,
                None,
                name.clone(),
                &line.join(" "),
                String::new(),
                run,
            );
        }
        for panel in panels::all().into_iter().filter(|p| p.place != panels::Place::Middle) {
            add(
                panel.icon,
                None,
                panel.title.into(),
                "Panel",
                String::new(),
                Do::Panel(panel.id),
            );
        }
    }
    if palette.of == Of::Components {
        rows = component_rows(editor, &palette.text, palette.to.as_deref(), t.accent);
    }
    let typed = crate::new_code::type_name(&palette.text);
    if palette.of == Of::Components && editor.project.is_some() && editor.catalog.get(&typed).is_none() {
        rows.push(Row {
            icon: icons::PLUS,
            color: Some(t.accent),
            name: if typed.is_empty() {
                "New component…".into()
            } else {
                format!("New component \"{typed}\"…")
            },
            about: "Writes its code, for you to go on".into(),
            keys: String::new(),
            run: Do::NewComponent(palette.text.clone()),
            // After all that is there already.
            score: i32::MIN,
            group: "Your own",
        });
    }
    // Without a word typed, the lists keep the order they were made in.
    rows.sort_by_key(|row| std::cmp::Reverse(row.score));
    rows
}

/// The components `to`, or the selected entities, don't all have, by group.
fn component_rows(editor: &Editor, typed: &str, to: Option<&[document::Id]>, accent: Color32) -> Vec<Row> {
    let Some(level) = editor.level() else { return Vec::new() };
    let ids = to.unwrap_or(level.selection.ids());
    let has = |id: document::Id, name: &str| components::has(&level.doc, id, name);
    let flat = ids.iter().any(|&id| has(id, "Transform2D"));
    let solid = ids.iter().any(|&id| has(id, "Transform3D"));
    let mut rows = Vec::new();
    for group in about::GROUPS {
        for component in editor.catalog.iter() {
            let name = &component.name;
            let internal = schema::INTERNAL.contains(&name.as_str());
            if internal || about::group(component) != group || ids.iter().all(|&id| has(id, name)) {
                continue;
            }
            // What only does something in the other kind of level can be
            // found by its name, but isn't in the way.
            let fits = (!flat || about::fits(component, Kind::Flat)) && (!solid || about::fits(component, Kind::Solid));
            let title = about::title(name);
            let help = about::help(component);
            let score = match typed.trim() {
                "" => fits.then_some(0),
                _ => score(typed, &title)
                    .map(|score| score + 20)
                    .or_else(|| score(typed, name))
                    .or_else(|| {
                        help.to_lowercase()
                            .contains(&typed.trim().to_lowercase())
                            .then_some(-20)
                    })
                    .map(|score| if fits { score } else { score - 200 }),
            };
            let Some(score) = score else { continue };
            rows.push(Row {
                icon: about::icon(name, component.from_game),
                color: component.from_game.then_some(accent),
                name: title,
                about: if let Some(feature) = editor.missing_feature(name).filter(|_| fits) {
                    format!("Adds the {feature} feature to Cargo.toml. {help}")
                } else if fits {
                    help
                } else {
                    "Not for this kind of entity".into()
                },
                keys: String::new(),
                run: Do::AddComponent(name.clone()),
                score,
                group,
            });
        }
    }
    rows
}

/// How well `typed` fits `name`, `None` if not at all: its letters in
/// order, better at the starts of words and side by side.
fn score(typed: &str, name: &str) -> Option<i32> {
    /// The most that leaving out letters costs.
    const FAR: usize = 6;
    let typed: Vec<char> = typed.chars().filter(|c| !c.is_whitespace()).collect();
    let name: Vec<char> = name.chars().collect();
    let small = |c: char| c.to_ascii_lowercase();
    // Most names don't have the letters at all: out with them quickly.
    let mut letters = name.iter();
    if !typed.iter().all(|t| letters.any(|n| small(*n) == small(*t))) {
        return None;
    }
    let begins =
        |i: usize| i == 0 || !name[i - 1].is_alphanumeric() || (name[i].is_uppercase() && name[i - 1].is_lowercase());
    // The best score with the letter typed last at each place of the name.
    let mut best: Vec<Option<i32>> = Vec::new();
    for (k, &c) in typed.iter().enumerate() {
        let mut far: Option<i32> = None;
        let mut next = vec![None; name.len()];
        for i in 0..name.len() {
            far = far.max(i.checked_sub(FAR + 1).and_then(|j| *best.get(j)?));
            if small(name[i]) != small(c) {
                continue;
            }
            let before = if k == 0 {
                Some(-(i.min(FAR) as i32))
            } else {
                let near = (1..=FAR).filter_map(|gap| {
                    let score = best[i.checked_sub(gap)?]?;
                    Some(if gap == 1 { score + 6 } else { score - gap as i32 + 1 })
                });
                near.max().max(far.map(|score| score - FAR as i32))
            };
            next[i] = before.map(|score| score + if begins(i) { 5 } else { 0 });
        }
        best = next;
    }
    if typed.is_empty() {
        return Some(0);
    }
    Some(best.into_iter().flatten().max()? - name.len() as i32 / 8)
}

pub fn ui(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut palette) = editor.palette.take() else {
        return;
    };
    let t = theme::of(ctx);
    let revision = editor.project.as_ref().map_or(0, |p| p.revision);
    let kept = palette.rows.take();
    let kept = kept.filter(|(text, of, _)| *text == palette.text && *of == revision);
    let rows = kept.map_or_else(|| rows(ctx, editor, &palette), |(.., rows)| rows);
    let found_for = palette.text.clone();
    let mut run = None;
    let mut close = false;
    ctx.input_mut(|input| {
        close = input.consume_key(Modifiers::NONE, Key::Escape);
        if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
            palette.at += 1;
            palette.moved = true;
        }
        if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
            palette.at = palette.at.checked_sub(1).unwrap_or(rows.len().saturating_sub(1));
            palette.moved = true;
        }
        if input.consume_key(Modifiers::NONE, Key::Enter) {
            run = rows.get(palette.at).map(|row| row.run.clone());
            close = true;
        }
    });
    if palette.at >= rows.len() {
        palette.at = 0;
    }
    let window = ctx.content_rect();
    let shade = egui::Area::new(Id::unique("palette shade"))
        .order(Order::Foreground)
        .fixed_pos(window.min)
        .show(ctx, |ui| {
            ui.painter().rect_filled(window, 0.0, Color32::from_black_alpha(70));
            ui.allocate_response(window.size(), Sense::click())
        });
    close |= shade.inner.clicked();
    let width = (window.width() - 40.0).min(600.0);
    let top = window.min + Vec2::new((window.width() - width) / 2.0, (window.height() * 0.12).max(20.0));
    let area = egui::Area::new(Id::unique("palette"))
        .order(Order::Tooltip)
        .fixed_pos(top);
    area.show(ctx, |ui| {
        let frame = Frame::new()
            .fill(t.raised)
            .stroke(Stroke::new(1.0, t.active))
            .corner_radius(CornerRadius::same(space::ROUND_LARGE + 2))
            .shadow(ui.visuals().window_shadow)
            .inner_margin(Margin::same(8));
        frame.show(ui, |ui| {
            ui.set_width(width - 16.0);
            let hint = match palette.of {
                Of::Everything => "Find a command, a file, something to add…",
                Of::Commands => "Find a command…",
                Of::Assets => "Open a level or a file…",
                Of::Entities => "Add an entity…",
                Of::Components => "Add a component…",
                Of::Prefabs => "Use which prefab…",
            };
            let edit = TextEdit::singleline(&mut palette.text)
                .hint_text(RichText::new(hint).color(t.text_faint))
                .font(theme::regular(size::TITLE))
                .frame(Frame::new())
                .margin(Margin::symmetric(8, 8))
                .desired_width(f32::INFINITY);
            let edit = ui.add(edit);
            edit.request_focus();
            if edit.changed() {
                palette.at = 0;
                palette.moved = true;
            }
            ui.separator();
            if rows.is_empty() {
                ui.add_space(space::L);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Nothing is called that").color(t.text_dim));
                });
                ui.add_space(space::L);
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical()
                .max_height((window.height() * 0.6).min(430.0))
                .show(ui, |ui| {
                    let mut group = "";
                    for (i, row) in rows.iter().take(200).enumerate() {
                        if palette.text.trim().is_empty() && row.group != group {
                            group = row.group;
                            heading(ui, group);
                        }
                        let response = show_row(ui, row, i == palette.at);
                        if i == palette.at && palette.moved {
                            response.scroll_to_me(None);
                        }
                        // The mouse chooses only when it moves, not when the
                        // list moves under it.
                        if response.hovered() && ui.input(|i| i.pointer.is_moving()) {
                            palette.at = i;
                        }
                        if response.clicked() {
                            run = Some(row.run.clone());
                            close = true;
                        }
                    }
                });
            palette.moved = false;
        });
    });
    if !close {
        palette.rows = Some((found_for, revision, rows));
    }
    if let Some(run) = run {
        go(editor, run, palette.place, palette.to.as_deref());
    } else if !close {
        editor.palette = Some(palette);
    }
}

fn heading(ui: &mut Ui, text: &str) {
    let t = theme::theme(ui);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::hover());
    let font = theme::medium(size::SMALL);
    let at = egui::pos2(rect.left() + 10.0, rect.bottom() - 4.0);
    ui.painter().text(at, Align2::LEFT_BOTTOM, text, font, t.text_faint);
}

fn show_row(ui: &mut Ui, row: &Row, on: bool) -> egui::Response {
    let t = theme::theme(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::click());
    let info = egui::WidgetInfo::selected(egui::Role::Button, true, on, &row.name);
    response.widget_info(|| info.clone());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    if on {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(space::ROUND), t.active);
    }
    let at = |x: f32| egui::pos2(x, rect.center().y);
    let color = row.color.unwrap_or(if on { t.text } else { t.text_dim });
    let painter = ui.painter();
    painter.text(
        at(rect.left() + 18.0),
        Align2::CENTER_CENTER,
        row.icon,
        theme::regular(16.0),
        color,
    );
    let name = painter.text(
        at(rect.left() + 38.0),
        Align2::LEFT_CENTER,
        &row.name,
        theme::regular(size::BODY),
        t.text,
    );
    let small = theme::regular(size::SMALL);
    let left = name.right() + 10.0;
    let mut about = egui::text::LayoutJob::simple_singleline(row.about.clone(), small.clone(), t.text_faint);
    about.wrap = egui::text::TextWrapping::truncate_at_width((rect.right() - 60.0 - left).max(0.0));
    let about = painter.layout_job(about);
    painter.galley(at(left) - Vec2::new(0.0, about.size().y / 2.0), about, t.text_faint);
    painter.text(
        at(rect.right() - 10.0),
        Align2::RIGHT_CENTER,
        &row.keys,
        small,
        t.text_dim,
    );
    response
}

fn go(editor: &mut Editor, run: Do, place: Option<Place>, to: Option<&[document::Id]>) {
    match run {
        Do::Command(id) => editor.request(Request::Command(id)),
        Do::Own(name) => crate::outside::own::run(editor, &name),
        Do::Open(name) => editor.request(Request::Open(name)),
        Do::Code(file) => files::open_outside(editor, &file),
        Do::Panel(id) => editor.request(Request::Panel(id)),
        Do::Add(name) => {
            let presets = editor.level().map(|level| entities::presets(level.camera.kind));
            if let Some(preset) = presets.into_iter().flatten().find(|p| p.name == name) {
                entities::add_from_menu(editor, preset, place);
            }
        }
        Do::AddComponent(name) => add_component(editor, &name, to),
        Do::NewComponent(name) => {
            let form = Form::new(editor, &name, to.map(<[document::Id]>::to_vec));
            editor.new_component = Some(form);
        }
        Do::Swap(file) => commands::prefab::swap(editor, to.unwrap_or_default(), &file),
    }
}

/// Gives the entities `to` or the selected ones component `name` as a new
/// one is.
pub fn add_component(editor: &mut Editor, name: &str, to: Option<&[document::Id]>) {
    editor.provide_for(name);
    let (Some(level), catalog) = editor.level_and_catalog() else {
        return;
    };
    let ids = to.map_or_else(|| level.selection.ids().to_vec(), <[document::Id]>::to_vec);
    entities::add_component(level, catalog, &ids, name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_letters_find_the_right_row() {
        let best = |typed: &str, names: &[&'static str]| {
            names
                .iter()
                .copied()
                .filter_map(|n| Some((score(typed, n)?, n)))
                .max()
                .map(|(_, n)| n)
        };
        let names = ["Save", "Save All", "Select All", "Show or Hide Grid", "Reset Layout"];
        assert_eq!(best("sa", &names), Some("Save"));
        assert_eq!(best("sall", &names), Some("Save All"));
        assert_eq!(best("grid", &names), Some("Show or Hide Grid"));
        assert_eq!(best("xyz", &names), None);
        assert_eq!(best("rl", &names), Some("Reset Layout"));
    }
}
