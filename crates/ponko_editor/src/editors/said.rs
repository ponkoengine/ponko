//! The settings of files, in rows: beside an asset's tab, and in the
//! inspector for whatever is selected in the Files panel. Each change is
//! written at once and can be undone.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::RangeInclusive;
use std::sync::Arc;

use eframe::egui::{
    self, Align, Align2, CollapsingHeader, CornerRadius, Frame, Id, Layout, Margin, Rect, RichText, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};
use serde_json::{Map, Value, json};

use crate::asset_settings::{self as said, In, Said, Typing};
use crate::editor::Editor;
use crate::fields::{pick, text};
use crate::panels::files::{bytes, parent};
use crate::project::{AssetKind, Project};
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

/// The largest side every phone of the last years can show.
const LARGEST: u32 = 4096;
/// The width of the names of the settings.
const LABEL: f32 = 104.0;

/// What of an asset is its own, and no rule for a folder.
const OF_ONE: [&[&str]; 5] = [&["sheet", "clips"], &["clips"], &["loop"], &["trim"], &["events"]];

/// What several files have there.
#[derive(Debug, Clone, PartialEq)]
pub enum One {
    Unset,
    All(Value),
    Differ,
}

/// The settings of the files that are shown.
pub struct Rows<'a> {
    pub editor: &'a mut Editor,
    pub names: &'a [String],
    used: Arc<Vec<Said>>,
    packed: Arc<Vec<Said>>,
}

type Read = Result<(Arc<Vec<Said>>, Arc<Vec<Said>>), String>;

impl<'a> Rows<'a> {
    /// Reads what is said of `names`.
    ///
    /// # Errors
    /// Says what is wrong with a file of settings.
    pub fn new(ui: &Ui, editor: &'a mut Editor, names: &'a [String]) -> Result<Self, String> {
        let Some(project) = &editor.project else {
            return Err("No project is open".into());
        };
        // Of some thousand files, only after a change.
        let mut hash = DefaultHasher::new();
        (project.revision, names).hash(&mut hash);
        let id = egui::Id::unique("settings of files").with(hash.finish());
        let known = ui.data(|d| d.get_temp::<Read>(id));
        let read = known.unwrap_or_else(|| {
            let all = |of: In| {
                let each = names.iter().map(|n| said::said(project, &editor.asset_settings, of, n));
                each.collect::<Result<Vec<_>, _>>().map(Arc::new)
            };
            let read = all(In::Use).and_then(|used| Ok((used, all(In::Pack)?)));
            ui.data_mut(|d| {
                d.remove_by_type::<Read>();
                d.insert_temp(id, read.clone());
            });
            read
        });
        let (used, packed) = read?;
        Ok(Self {
            editor,
            names,
            used,
            packed,
        })
    }

    fn of(&self, of: In) -> &[Said] {
        match of {
            In::Use => &self.used,
            In::Pack => &self.packed,
        }
    }

    /// What all of them have there, what is being typed included.
    pub fn one(&self, of: In, path: &[&str]) -> One {
        if let Some(typing) = &*self.editor.asset_settings.typing.borrow()
            && typing.of == of
            && typing.path == path
            && typing.names == self.names
        {
            return One::All(typing.value.clone());
        }
        let mut each = self.of(of).iter().map(|s| said::at(&s.all, path));
        let first = each.next().flatten();
        if each.any(|other| other != first) {
            return One::Differ;
        }
        first.map_or(One::Unset, |v| One::All(v.clone()))
    }

    /// Whether one of them has an entry of its own that says it.
    fn is_own(&self, of: In, path: &[&str]) -> bool {
        self.of(of).iter().any(|s| said::at(&s.own, path).is_some())
    }

    pub fn set(&mut self, of: In, path: &[&str], value: Option<Value>, label: &str) {
        *self.editor.asset_settings.typing.borrow_mut() = None;
        let label = self.step(label);
        said::change(self.editor, of, self.names, label, &|_| vec![(path, value.clone())]);
    }

    /// "Size of crab.png".
    fn step(&self, label: &str) -> String {
        match self.names {
            [one] => format!("{label} of {}", one.rsplit('/').next().unwrap_or(one)),
            many => format!("{label} of {} files", many.len()),
        }
    }

    /// A value that is written once the typing or dragging ends.
    pub fn typed(&mut self, ui: &Ui, response: &egui::Response, of: In, path: &[&str], value: Value, label: &str) {
        let ours = |t: &Typing| t.of == of && t.path == path && t.names == self.names;
        if response.changed() {
            let typing = Typing {
                of,
                names: self.names.to_vec(),
                path: path.iter().map(|p| (*p).to_string()).collect(),
                value,
                label: self.step(label),
                frame: 0,
            };
            // One that was typed elsewhere before is done.
            let other = self
                .editor
                .asset_settings
                .typing
                .borrow()
                .as_ref()
                .is_some_and(|t| !ours(t));
            if other {
                said::settle(self.editor, true);
            }
            *self.editor.asset_settings.typing.borrow_mut() = Some(typing);
        }
        let mut ended = false;
        if let Some(typing) = self
            .editor
            .asset_settings
            .typing
            .borrow_mut()
            .as_mut()
            .filter(|t| ours(t))
        {
            typing.frame = ui.ctx().cumulative_frame_nr();
            ended = !response.dragged() && !response.has_focus();
        }
        if ended {
            said::settle(self.editor, true);
        }
    }

    /// One line: its name, what `add` draws, and a button that takes away
    /// what the files say themselves.
    pub fn row<R>(
        &mut self,
        ui: &mut Ui,
        name: &str,
        hint: &str,
        paths: &[(In, &[&str])],
        add: impl FnOnce(&mut Self, &mut Ui) -> R,
    ) -> R {
        let t = theme(ui);
        let set = paths.iter().any(|(of, path)| self.one(*of, path) != One::Unset);
        let own = paths.iter().any(|(of, path)| self.is_own(*of, path));
        ui.horizontal(|ui| {
            ui.set_min_height(space::ROW + 2.0);
            let (rect, label) = ui.allocate_exact_size(Vec2::new(LABEL, space::ROW), Sense::hover());
            crate::fields::field_text(ui, rect, name, if set { t.text } else { t.text_dim });
            if !hint.is_empty() {
                label.on_hover_text(hint);
            }
            let room = (ui.available_width() - 24.0).max(0.0);
            let done = ui
                .allocate_ui_with_layout(
                    Vec2::new(room, space::ROW),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_width(room);
                        ui.set_max_width(room);
                        ui.spacing_mut().item_spacing.x = space::S;
                        add(self, ui)
                    },
                )
                .inner;
            if own {
                let (rect, back) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                let color = if back.hovered() { t.text } else { t.text_faint };
                let font = theme::regular(size::SMALL);
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    icons::ARROW_COUNTER_CLOCKWISE,
                    font,
                    color,
                );
                let info = egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Reset {name}"));
                back.widget_info(|| info.clone());
                if back.on_hover_text("As it is without this setting").clicked() {
                    for (of, path) in paths {
                        if self.is_own(*of, path) {
                            self.set(*of, path, None, &format!("Reset {}", name.to_lowercase()));
                        }
                    }
                }
            }
            done
        })
        .inner
    }

    /// A box with a number; `usual` is what it is when nothing is said.
    pub fn number(&mut self, ui: &mut Ui, width: f32, number: &Num, of: In, path: &[&str], label: &str) {
        let now = self.one(of, path);
        let (mut value, differ) = match &now {
            One::All(value) => (value.as_f64().unwrap_or(number.usual), false),
            One::Unset => (number.usual, false),
            One::Differ => (number.usual, true),
        };
        value *= number.times;
        let unit = number.unit;
        let digits = number.digits;
        let field = widgets::drag(&mut value)
            .speed(number.speed)
            .range(number.range.clone())
            .clamp_existing_to_range(false)
            .max_decimals(digits)
            .custom_formatter(move |x, _| {
                if differ {
                    "—".to_string()
                } else {
                    format!("{}{unit}", crate::fields::number::short((x * 1e4).round() / 1e4))
                }
            });
        let response = ui.add_sized(Vec2::new(width, space::ROW), field);
        let info = egui::WidgetInfo::labeled(egui::Role::SpinButton, true, label);
        response.widget_info(|| info.clone());
        let written = value / number.times;
        let written = if digits == 0 && number.times == 1.0 {
            json!(written.round() as i64)
        } else {
            crate::json::num(written as f32)
        };
        self.typed(ui, &response, of, path, written, label);
    }

    pub fn tick(&mut self, ui: &mut Ui, usual: bool, of: In, path: &[&str], label: &str) -> bool {
        let now = self.one(of, path);
        let mut on = match &now {
            One::All(value) => value.as_bool().unwrap_or(usual),
            _ => usual,
        };
        if text::tick(ui, &mut on, now == One::Differ) {
            self.set(of, path, Some(json!(on)), label);
        }
        on
    }

    /// A list to pick one of `options` from: the value and its name.
    pub fn choice(&mut self, ui: &mut Ui, options: &[(Value, &str)], usual: &str, of: In, path: &[&str], label: &str) {
        let now = self.one(of, path);
        let at = match &now {
            One::All(value) => options.iter().position(|(v, _)| v == value),
            _ => None,
        };
        let text = match (&now, at) {
            (One::Differ, _) => "—",
            (_, Some(at)) => options[at].1,
            (One::All(_), None) => "Something else",
            (One::Unset, None) => usual,
        };
        let head = pick::head(ui, ui.available_width(), text, now == One::Unset);
        let list = pick::List {
            count: options.len(),
            now: at,
            name: &|i| options[i].1.to_string(),
            about: &|_| String::new(),
            icon: None,
        };
        if let Some(picked) = pick::list(ui, &head, list) {
            self.set(of, path, Some(options[picked].0.clone()), label);
        }
    }

    /// Two or three words side by side, one of them lit.
    pub fn words(&mut self, ui: &mut Ui, options: &[(Value, &str)], usual: usize, of: In, path: &[&str], label: &str) {
        let now = self.one(of, path);
        let at = match &now {
            One::All(value) => options.iter().position(|(v, _)| v == value),
            One::Unset => Some(usual),
            One::Differ => None,
        };
        let names: Vec<&str> = options.iter().map(|(_, name)| *name).collect();
        if let Some(picked) = segments(ui, &names, at) {
            self.set(of, path, Some(options[picked].0.clone()), label);
        }
    }
}

/// How a number is shown and typed.
#[derive(Clone)]
pub struct Num {
    pub usual: f64,
    pub range: RangeInclusive<f64>,
    pub speed: f64,
    pub digits: usize,
    pub unit: &'static str,
    /// How much more is shown than written: 100 for percents.
    pub times: f64,
}

impl Num {
    pub fn new(usual: f64, range: RangeInclusive<f64>, speed: f64, digits: usize, unit: &'static str) -> Self {
        Self {
            usual,
            range,
            speed,
            digits,
            unit,
            times: 1.0,
        }
    }

    pub fn percent(usual: f64, most: f64) -> Self {
        Self {
            times: 100.0,
            ..Self::new(usual, 0.0..=most, 1.0, 0, " %")
        }
    }
}

/// Words side by side of which one is on; the one that was clicked.
pub fn segments(ui: &mut Ui, names: &[&str], now: Option<usize>) -> Option<usize> {
    let t = theme(ui);
    let width = ui.available_width() / names.len().max(1) as f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), space::ROW), Sense::hover());
    let round = CornerRadius::same(space::ROUND);
    ui.painter().rect_filled(rect, round, t.field);
    let mut picked = None;
    for (i, name) in names.iter().enumerate() {
        let at = Rect::from_min_size(
            rect.min + Vec2::new(width * i as f32, 0.0),
            Vec2::new(width, rect.height()),
        );
        let response = ui.interact(at, ui.scope_id().with(("segment", *name)), Sense::click());
        let on = now == Some(i);
        let info = egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, *name);
        response.widget_info(|| info.clone());
        if on || response.hovered() || response.has_focus() {
            ui.painter()
                .rect_filled(at.shrink(2.0), round, if on { t.active } else { t.hover });
        }
        let color = if on { t.text } else { t.text_dim };
        ui.painter().text(
            at.center(),
            Align2::CENTER_CENTER,
            name,
            theme::regular(size::BODY),
            color,
        );
        if response.clicked() && !on {
            picked = Some(i);
        }
    }
    ui.painter()
        .rect_stroke(rect, round, Stroke::new(1.0, t.line), StrokeKind::Inside);
    picked
}

/// Whether a clip stops at its end, as two words or, with little room, a
/// button; what was picked.
pub fn once(ui: &mut Ui, now: bool) -> Option<bool> {
    if ui.available_width() < 190.0 {
        let hint = if now {
            "It stops at its end. Click to have it loop"
        } else {
            "It loops. Click to have it stop at its end"
        };
        return widgets::icon_button(ui, icons::REPEAT, !now, hint)
            .clicked()
            .then_some(!now);
    }
    let size = Vec2::new(108.0, space::ROW);
    let picked = ui.allocate_ui(size, |ui| segments(ui, &["Loops", "Once"], Some(usize::from(now))));
    picked.inner.map(|picked| picked == 1)
}

/// The title of a group of rows.
pub fn heading(ui: &mut Ui, text: &str) {
    let t = theme(ui);
    ui.add_space(space::M);
    ui.label(RichText::new(text).font(theme::medium(size::BODY)).color(t.text));
}

/// A line of small letters.
pub fn small(ui: &mut Ui, text: impl Into<String>) {
    let t = theme(ui);
    ui.label(RichText::new(text).size(size::SMALL).color(t.text_faint));
}

/// A line that says what is wrong, and maybe a button that puts it right.
pub fn warning(ui: &mut Ui, text: &str, button: Option<&str>) -> bool {
    let t = theme(ui);
    let frame = Frame::new()
        .fill(t.field)
        .stroke(Stroke::new(1.0, t.warn.gamma_multiply(0.5)))
        .corner_radius(CornerRadius::same(space::ROUND))
        .inner_margin(Margin::symmetric(8, 6));
    frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(format!("{}  {text}", icons::WARNING))
                    .size(size::SMALL)
                    .color(t.warn),
            );
            button.is_some_and(|button| widgets::small_button(ui, button).clicked())
        })
        .inner
}

/// The kinds of files that have settings.
fn kind(project: &Project, name: &str) -> Option<AssetKind> {
    let kind = project.kind(name);
    if is_aseprite(name) {
        return Some(AssetKind::Image);
    }
    matches!(kind, AssetKind::Image | AssetKind::Sound | AssetKind::Model).then_some(kind)
}

pub fn is_aseprite(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.ends_with(".aseprite") || name.ends_with(".ase")
}

/// Whether there is something to set for one of `names`.
pub fn has_settings(project: &Project, names: &[String]) -> bool {
    names.iter().any(|name| kind(project, name).is_some())
}

/// All settings of `names`: a group for each kind of file.
pub fn panel(ui: &mut Ui, editor: &mut Editor, names: &[String]) {
    let Some(project) = &editor.project else { return };
    let mut groups: Vec<(AssetKind, Vec<String>)> = Vec::new();
    for name in names {
        let Some(kind) = kind(project, name) else { continue };
        match groups.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, list)) => list.push(name.clone()),
            None => groups.push((kind, vec![name.clone()])),
        }
    }
    let many = groups.len() > 1;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        Frame::new().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
            head(ui, editor, names);
            for (kind, names) in &groups {
                if many {
                    heading(ui, &count(*kind, names.len()));
                }
                ui.push_id(kind.name(), |ui| of_kind(ui, editor, *kind, names));
            }
            if let ([(AssetKind::Model, _)], [one]) = (groups.as_slice(), names) {
                super::contents::ui(ui, editor, one);
            }
        });
    });
}

/// "12 images".
fn count(kind: AssetKind, count: usize) -> String {
    let name = kind.name().to_lowercase();
    if count == 1 {
        format!("1 {name}")
    } else {
        format!("{count} {name}s")
    }
}

/// What is selected: a small picture, the name, the size.
fn head(ui: &mut Ui, editor: &mut Editor, names: &[String]) {
    let t = theme(ui);
    let Some(project) = &editor.project else { return };
    let total: u64 = names.iter().filter_map(|n| project.asset(n)).map(|a| a.size).sum();
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(space::ROUND), t.field);
        let picture = names
            .first()
            .filter(|n| crate::thumbnails::has_picture(project.kind(n)));
        let ctx = ui.ctx().clone();
        match picture.and_then(|name| editor.thumbnails.get(&ctx, project, name)) {
            Some(picture) => picture.paint(ui.painter(), rect.shrink(4.0), t.text_dim),
            None => {
                let icon = names.first().map_or(icons::FILES, |n| project.kind(n).icon());
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    icon,
                    theme::regular(20.0),
                    t.text_dim,
                );
            }
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(4.0);
            let title = match names {
                [one] => one.rsplit('/').next().unwrap_or(one).to_string(),
                many => format!("{} files", many.len()),
            };
            ui.add(egui::Label::new(RichText::new(title).font(theme::medium(size::BODY))).truncate());
            let mut about = bytes(total);
            if let [one] = names {
                if let Some([w, h]) = project.index.facts(one).and_then(|f| f.pixels) {
                    about = format!("{w} × {h}  ·  {about}");
                }
                if !parent(one).is_empty() {
                    about = format!("{about}  ·  {}", parent(one));
                }
            }
            ui.add(egui::Label::new(RichText::new(about).size(size::SMALL).color(t.text_dim)).truncate());
        });
    });
    ui.add_space(space::S);
}

/// The settings of files of one kind.
pub fn of_kind(ui: &mut Ui, editor: &mut Editor, kind: AssetKind, names: &[String]) {
    let mut rows = match Rows::new(ui, editor, names) {
        Ok(rows) => rows,
        Err(why) => {
            warning(
                ui,
                &format!("{why}. Its settings can't be changed until that is put right."),
                None,
            );
            return;
        }
    };
    match kind {
        AssetKind::Image => image(ui, &mut rows),
        AssetKind::Sound => sound(ui, &mut rows),
        _ => model(ui, &mut rows),
    }
    packing(ui, &mut rows, kind);
    ui.add_space(space::M);
    let folder = names.first().map_or("", |n| parent(n));
    let place = if folder.is_empty() { "all assets" } else { folder };
    let says = rows.used.iter().any(|s| !s.own.is_empty());
    let whole = Vec2::new(ui.available_width(), space::ROW + 2.0);
    let label = format!("{}  Use for this folder", icons::FOLDER);
    let hint = format!(
        "Makes these the settings of every {} in {place}, also of those that come later. A file with settings of \
         its own keeps them.",
        kind.name().to_lowercase()
    );
    let button = ui
        .add_enabled_ui(says, |ui| ui.add_sized(whole, egui::Button::new(label)))
        .inner;
    if button.on_hover_text(hint).clicked() {
        said::settle(editor, true);
        said::use_for_folder(editor, names, &OF_ONE);
    }
}

/// Whether the images of the project are sharp where nothing is said of them.
fn are_sharp(ui: &Ui, editor: &Editor) -> bool {
    let Some(project) = &editor.project else { return false };
    let id = Id::unique("images are sharp");
    // Found in the project's code: not in every frame.
    let known = ui.data(|d| d.get_temp::<(u64, bool)>(id));
    if let Some((_, sharp)) = known.filter(|(revision, _)| *revision == project.revision) {
        return sharp;
    }
    let sharp = crate::manifest::sharp_pixels(&project.root);
    ui.data_mut(|d| d.insert_temp(id, (project.revision, sharp)));
    sharp
}

fn image(ui: &mut Ui, rows: &mut Rows) {
    use In::Use;
    let pixels = |rows: &Rows| {
        let project = rows.editor.project.as_ref()?;
        let sizes = rows.names.iter().filter_map(|n| project.index.facts(n)?.pixels);
        sizes.max_by_key(|[w, h]| w.max(h).to_owned())
    };
    let largest = pixels(rows);
    let limit = match rows.one(Use, &["limit"]) {
        One::All(limit) => limit.as_u64().unwrap_or(u64::MAX),
        _ => u64::MAX,
    };
    if let Some([w, h]) = largest.filter(|[w, h]| (*w.max(h)).min(u32::try_from(limit).unwrap_or(u32::MAX)) > LARGEST) {
        let text = format!("{w} × {h} is more than many phones can show, and some browsers.");
        if warning(ui, &text, Some("Make it 4096 at most")) {
            rows.set(Use, &["limit"], Some(json!(LARGEST)), "Largest side");
        }
        ui.add_space(space::S);
    }
    let path: &[&str] = &["filter"];
    rows.row(
        ui,
        "Enlarged",
        "How it looks larger than it is: smooth for paintings, sharp for pixel art",
        &[(Use, path)],
        |rows, ui| {
            let options = [(json!("linear"), "Smooth"), (json!("nearest"), "Sharp")];
            let usual = usize::from(are_sharp(ui, rows.editor));
            rows.words(ui, &options, usual, Use, path, "Look");
        },
    );
    let path: &[&str] = &["scale"];
    rows.row(
        ui,
        "Size",
        "How large one of its pixels is in a level",
        &[(Use, path)],
        |rows, ui| {
            let number = Num::new(1.0, 0.001..=1000.0, 0.01, 4, " ×");
            rows.number(ui, 74.0, &number, Use, path, "Size");
            if let (One::All(_) | One::Unset, [_], Some([w, h])) = (rows.one(Use, path), rows.names, largest) {
                let scale = match rows.one(Use, path) {
                    One::All(v) => v.as_f64().unwrap_or(1.0),
                    _ => 1.0,
                };
                let frame = frame_of(rows).unwrap_or([w, h]);
                let side = |s: u32| crate::fields::number::short((f64::from(s) * scale * 100.0).round() / 100.0);
                small(ui, format!("{} × {} units", side(frame[0]), side(frame[1])));
            }
        },
    );
    let path: &[&str] = &["pivot"];
    rows.row(
        ui,
        "Hangs from",
        "The point of it that is where its entity is: the feet of a figure, the handle of a sword",
        &[(Use, path)],
        |rows, ui| pivot(ui, rows, path),
    );
    let path: &[&str] = &["corners"];
    rows.row(
        ui,
        "Fixed corners",
        "How many pixels at its edges keep their size when a panel or button stretches it",
        &[(Use, path)],
        |rows, ui| {
            rows.number(
                ui,
                74.0,
                &Num::new(0.0, 0.0..=4096.0, 0.2, 1, " px"),
                Use,
                path,
                "Fixed corners",
            )
        },
    );
    let path: &[&str] = &["repeat"];
    rows.row(
        ui,
        "Repeats",
        "Goes on from its start where it ends: for the materials of sprites that move over it",
        &[(Use, path)],
        |rows, ui| rows.tick(ui, false, Use, path, "Repeating"),
    );
    let path: &[&str] = &["limit"];
    rows.row(
        ui,
        "Largest side",
        "A larger image is made smaller as it is loaded, and shown as large as before",
        &[(Use, path)],
        |rows, ui| {
            let options = [4096, 2048, 1024, 512, 256, 128].map(|n| (json!(n), n));
            let names = options.each_ref().map(|(_, n)| format!("{n} px"));
            let options: Vec<(Value, &str)> = options
                .iter()
                .zip(&names)
                .map(|((v, _), name)| (v.clone(), name.as_str()))
                .collect();
            rows.choice(ui, &options, "As it is", Use, path, "Largest side");
        },
    );
}

/// The size of a frame, for a sheet.
pub fn frame_of(rows: &Rows) -> Option<[u32; 2]> {
    let One::All(frame) = rows.one(In::Use, &["sheet", "frame"]) else {
        return None;
    };
    let side = |i: usize| frame[i].as_u64().and_then(|s| u32::try_from(s).ok());
    Some([side(0)?, side(1)?])
}

/// Nine points to pick from, and the numbers.
fn pivot(ui: &mut Ui, rows: &mut Rows, path: &[&str]) {
    let t = theme(ui);
    let now = match rows.one(In::Use, path) {
        One::All(v) => Some([v[0].as_f64().unwrap_or(0.5), v[1].as_f64().unwrap_or(0.5)]),
        One::Unset => Some([0.5, 0.5]),
        One::Differ => None,
    };
    let side = 34.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    ui.painter().rect(
        rect,
        CornerRadius::same(3),
        t.field,
        Stroke::new(1.0, t.line),
        StrokeKind::Inside,
    );
    let inner = rect.shrink(7.0);
    for i in 0..9 {
        let at = [f64::from(i % 3) / 2.0, f64::from(i / 3) / 2.0];
        let place = inner.min + Vec2::new(at[0] as f32, at[1] as f32) * inner.size();
        let near = Rect::from_center_size(place, Vec2::splat(side / 3.0 - 0.5));
        let hot = response.hover_pos().is_some_and(|p| near.contains(p));
        let on = now.is_some_and(|now| (now[0] - at[0]).abs() < 1e-3 && (now[1] - at[1]).abs() < 1e-3);
        let (radius, color) = match (on, hot) {
            (true, _) => (3.5, t.accent),
            (_, true) => (3.0, t.text),
            _ => (1.8, t.text_faint),
        };
        ui.painter().circle_filled(place, radius, color);
        if hot && response.clicked() {
            rows.set(In::Use, path, Some(json!(at)), "Pivot");
        }
    }
    let mut shown = now.unwrap_or([0.5, 0.5]);
    for i in 0..2 {
        let name = ["Pivot across", "Pivot down"][i];
        let field = widgets::drag(&mut shown[i])
            .speed(0.005)
            .range(-4.0..=5.0)
            .max_decimals(3);
        let width = ((ui.available_width() - space::S * (1 - i) as f32) / (2 - i) as f32).clamp(30.0, 60.0);
        let response = ui.add_sized(Vec2::new(width, space::ROW), field).on_hover_text(name);
        let value = crate::json::nums(&shown.map(|x| x as f32));
        if response.changed()
            || response.has_focus()
            || response.dragged()
            || response.lost_focus()
            || response.drag_stopped()
        {
            rows.typed(ui, &response, In::Use, path, value, "Pivot");
        }
    }
}

fn sound(ui: &mut Ui, rows: &mut Rows) {
    use In::Use;
    let path: &[&str] = &["volume"];
    rows.row(
        ui,
        "Volume",
        "Times the volume it is played at",
        &[(Use, path)],
        |rows, ui| {
            rows.number(ui, 74.0, &Num::percent(1.0, 400.0), Use, path, "Volume");
        },
    );
    let path: &[&str] = &["vary"];
    rows.row(
        ui,
        "Varies by",
        "A little slower or faster each time, so that steps and hits don't sound all the same",
        &[(Use, path)],
        |rows, ui| {
            rows.number(ui, 74.0, &Num::percent(0.0, 90.0), Use, path, "Variation");
            if rows.one(Use, path) == One::Unset && widgets::small_button(ui, "A little").clicked() {
                rows.set(Use, path, Some(json!(0.08)), "Variation");
            }
        },
    );
    let path: &[&str] = &["stream"];
    rows.row(
        ui,
        "Loaded",
        "All at once for short sounds; while it plays for music, which takes little memory then",
        &[(Use, path)],
        |rows, ui| {
            let options = [(json!(false), "At once"), (json!(true), "Streamed")];
            rows.words(ui, &options, 0, Use, path, "Loading");
        },
    );
}

fn model(ui: &mut Ui, rows: &mut Rows) {
    use In::Use;
    let path: &[&str] = &["scale"];
    rows.row(
        ui,
        "Size",
        "How large one of its units is in a level: 0.01 for a file that counts in centimeters",
        &[(Use, path)],
        |rows, ui| {
            rows.number(ui, 74.0, &Num::new(1.0, 1e-5..=1e5, 0.01, 5, " ×"), Use, path, "Size");
            for (text, scale) in [("cm", 0.01), ("inch", 0.0254)] {
                if widgets::small_button(ui, text)
                    .on_hover_text("Its units are of this size")
                    .clicked()
                {
                    rows.set(Use, path, Some(json!(scale)), "Size");
                }
            }
        },
    );
    let path: &[&str] = &["up"];
    rows.row(
        ui,
        "Up is its",
        "For a file that lies on its back",
        &[(Use, path)],
        |rows, ui| {
            let options = [
                ("y", "Y"),
                ("z", "Z"),
                ("x", "X"),
                ("-y", "−Y"),
                ("-z", "−Z"),
                ("-x", "−X"),
            ];
            let options = options.map(|(value, name)| (json!(value), name));
            rows.choice(ui, &options, "Y", Use, path, "Up axis");
        },
    );
    let path: &[&str] = &["collider"];
    rows.row(
        ui,
        "Solid as",
        "What bodies touch of it: every entity that shows it and has no collider of its own gets this one",
        &[(Use, path)],
        |rows, ui| {
            let options = [
                (json!("box"), "A box around it"),
                (json!("capsule"), "A capsule around it"),
                (json!("cylinder"), "A cylinder around it"),
                (json!("trunk"), "Its trunk, for a tree"),
                (json!("hull"), "A hull around it"),
                (json!("mesh"), "Itself, for what stands still"),
            ];
            rows.choice(ui, &options, "Nothing", Use, path, "Collider");
        },
    );
    let path: &[&str] = &["sway"];
    rows.row(
        ui,
        "Moves in wind",
        "For trees, bushes and flowers: how far the level's wind bends it. 100 % is a tree",
        &[(Use, path)],
        |rows, ui| {
            rows.number(ui, 74.0, &Num::percent(0.0, 400.0), Use, path, "Wind");
            if rows.one(Use, path) == One::Unset && widgets::small_button(ui, "Like a tree").clicked() {
                rows.set(Use, path, Some(json!(1.0)), "Wind");
            }
        },
    );
    let path: &[&str] = &["light_through"];
    rows.row(
        ui,
        "Light in leaves",
        "How much of the light behind its leaves comes through: 50 % for what moves in the wind, if nothing is said",
        &[(Use, path)],
        |rows, ui| {
            rows.number(ui, 74.0, &Num::percent(0.0, 100.0), Use, path, "Light through leaves");
        },
    );
}

/// How the files are packed for the finished game, and how large they are
/// then.
fn packing(ui: &mut Ui, rows: &mut Rows, kind: AssetKind) {
    ui.add_space(space::S);
    let title = RichText::new("In the packaged game").size(size::BODY);
    CollapsingHeader::new(title).show_unindented(ui, |ui| {
        use In::Pack;
        let word: &[&str] = &["rule"];
        let kept = matches!(rows.one(Pack, word), One::All(v) if v == "keep" || v == "skip");
        rows.row(ui, "Goes in", "", &[(Pack, word)], |rows, ui| {
            let options = [(json!("keep"), "As it is"), (json!("skip"), "Not at all")];
            rows.choice(ui, &options, "Made smaller", Pack, word, "Packing");
        });
        if !kept {
            match kind {
                AssetKind::Image => {
                    let path: &[&str] = &["texture"];
                    rows.row(
                        ui,
                        "Compressed as",
                        "What its numbers mean decides how it may lose detail",
                        &[(Pack, path)],
                        |rows, ui| {
                            let options = [
                                (json!("color"), "A picture"),
                                (json!("linear"), "Data"),
                                (json!("normal"), "A normal map"),
                                (json!("mask"), "A mask"),
                                (json!("keep"), "Not at all"),
                            ];
                            rows.choice(ui, &options, "What uses it", Pack, path, "Compression");
                        },
                    );
                    let path: &[&str] = &["mipmaps"];
                    let hint = "Smaller copies for far away: a third more memory, and no flicker";
                    rows.row(ui, "Small copies", hint, &[(Pack, path)], |rows, ui| {
                        rows.tick(ui, true, Pack, path, "Small copies");
                    });
                }
                AssetKind::Sound => {
                    let path: &[&str] = &["audio"];
                    let hint = "A .wav gets half as large without a loss; the others are small already";
                    rows.row(ui, "Compressed", hint, &[(Pack, path)], |rows, ui| {
                        let options = [(json!("flac"), "Without loss"), (json!("keep"), "Not at all")];
                        rows.words(ui, &options, 0, Pack, path, "Compression");
                    });
                }
                _ => {
                    for (path, name, hint) in [
                        (
                            "optimize",
                            "Fast order",
                            "Its triangles in the order a graphics card likes",
                        ),
                        (
                            "quantize",
                            "Smaller corners",
                            "Half as large, exact to a tenth of a millimeter",
                        ),
                    ] {
                        rows.row(ui, name, hint, &[(Pack, &[path])], |rows, ui| {
                            rows.tick(ui, true, Pack, &[path], name);
                        });
                    }
                    let path: &[&str] = &["lods"];
                    let hint = "Copies with half the triangles each, for far away: `load_mesh_levels` loads them";
                    rows.row(ui, "Simpler copies", hint, &[(Pack, path)], |rows, ui| {
                        rows.number(
                            ui,
                            74.0,
                            &Num::new(0.0, 0.0..=8.0, 0.05, 0, ""),
                            Pack,
                            path,
                            "Simpler copies",
                        );
                    });
                }
            }
        }
        sizes(ui, rows, kind);
    });
}

/// How large files are: on the disk and in memory, before and after.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Sizes {
    disk: [u64; 2],
    memory: [u64; 2],
}

/// How large `name` is, about: nothing is packed to find that out.
fn size_of(project: &Project, name: &str, used: &Map<String, Value>, packed: &Map<String, Value>) -> Sizes {
    let size = project.asset(name).map_or(0, |a| a.size);
    let mut sizes = Sizes {
        disk: [size; 2],
        memory: [0; 2],
    };
    let word = packed.get("rule").and_then(Value::as_str);
    let ending = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    if let Some([w, h]) = project.index.facts(name).and_then(|f| f.pixels) {
        let whole = u64::from(w) * u64::from(h);
        let limit = used.get("limit").and_then(Value::as_u64).unwrap_or(u64::MAX);
        let mut side = u64::from(w.max(h));
        let mut shown = whole;
        while side > limit && shown > 1 {
            side /= 2;
            shown /= 4;
        }
        sizes.memory = [whole * 4, shown * 4];
        let texture = packed.get("texture").and_then(Value::as_str).unwrap_or("color");
        let fits = w % 4 == 0 && h % 4 == 0 && ["png", "jpg", "jpeg"].contains(&ending.as_str());
        if fits && word.is_none() && texture != "keep" {
            // Blocks of 16 pixels in 16 bytes, or 8 for a mask.
            let part = |pixels: u64| if texture == "mask" { pixels / 2 } else { pixels };
            let copies = packed.get("mipmaps").and_then(Value::as_bool).unwrap_or(true);
            let all = |pixels: u64| if copies { part(pixels) * 4 / 3 } else { part(pixels) };
            sizes.memory[1] = all(shown);
            sizes.disk[1] = all(whole) * 7 / 10;
        }
    } else if ending == "wav" && word.is_none() && packed.get("audio").is_none_or(|a| a != "keep") {
        sizes.disk[1] = size * 55 / 100;
    }
    if word == Some("skip") {
        sizes.disk[1] = 0;
        sizes.memory[1] = 0;
    }
    // What `ponko cook` made of it last says it exactly.
    let cooked = project.root.join("target/cooked/desktop").join(name);
    let newer = |made: &std::fs::Metadata| made.modified().ok() >= project.asset(name).and_then(|a| a.changed);
    if let Some(made) = cooked.metadata().ok().filter(newer) {
        sizes.disk[1] = made.len();
    }
    sizes
}

fn sizes(ui: &mut Ui, rows: &Rows, kind: AssetKind) {
    let t = theme(ui);
    let Some(project) = &rows.editor.project else { return };
    let mut all = Sizes::default();
    for (name, (used, packed)) in rows
        .names
        .iter()
        .zip(rows.used.iter().zip(rows.packed.iter()))
        .take(5000)
    {
        let one = size_of(project, name, &used.all, &packed.all);
        for i in 0..2 {
            all.disk[i] += one.disk[i];
            all.memory[i] += one.memory[i];
        }
    }
    ui.add_space(space::S);
    let mut lines = vec![("On the disk", all.disk)];
    if kind == AssetKind::Image {
        lines.push(("In memory", all.memory));
    }
    for (name, [before, after]) in lines {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(LABEL, space::ROW - 4.0), Sense::hover());
            crate::fields::field_text(ui, rect, name, t.text_dim);
            ui.label(RichText::new(bytes(before)).color(t.text_dim));
            ui.label(RichText::new(icons::ARROW_RIGHT).size(size::SMALL).color(t.text_faint));
            if kind == AssetKind::Model && before == after {
                ui.label(RichText::new("known once packed").color(t.text_faint));
            } else {
                let less = if after < before { t.ok } else { t.text };
                let about = if before == after { "" } else { "about " };
                ui.label(RichText::new(format!("{about}{}", bytes(after))).color(less));
            }
        });
    }
}
