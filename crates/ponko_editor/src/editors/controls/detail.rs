//! One action: its name, its kind, what is held for it now, and everything
//! that is pressed for it.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Frame, Layout, Margin, Popup, Rect, RichText, Sense, Stroke,
    StrokeKind, TextEdit, Ui, Vec2, pos2,
};
use ponko::actions::{Action, Axis2Binding, AxisBinding, ButtonBinding};
use ponko::prelude::{Vec2 as Pair, vec2};

use super::choices::{self, Device};
use super::listen::{Listen, Wants};
use super::names::Bit;
use super::{ABOUT_KINDS, Change, KINDS, Page, Shown, empty_of, file, free, kind_of, live};
use crate::editor::Editor;
use crate::editors::project::beside;
use crate::fields::number::{self, Number};
use crate::fields::pick::{self, List};
use crate::fields::{self, Env};
use crate::log::Level as Weight;
use crate::panels::sections::{body, hint, note};
use crate::theme::{self, size, space, theme};
use crate::{icons, rearrange, widgets};

/// Lines of code that are shown before the rest is only counted.
const LINES: usize = 6;

/// A number of a binding that can be set.
struct Dial {
    label: &'static str,
    help: &'static str,
    number: Number,
    now: f64,
}

/// What is chosen in the menu of a binding.
enum Pick {
    Listen(Wants),
    Set(Action),
}

fn dial(label: &'static str, help: &'static str, unit: &str, (least, most): (f64, f64), now: f32) -> Dial {
    let number = Number {
        unit: unit.into(),
        ..Number::between(least, most)
    };
    let now = f64::from(now);
    Dial {
        label,
        help,
        number,
        now,
    }
}

const DEAD: &str = "How far a stick is pushed before it counts: worn ones never rest quite in the middle";
const FAR: &str = "How much each bit of the movement counts";

/// The number of binding `at`, if it has one.
fn dial_of(action: &Action, at: usize) -> Option<Dial> {
    let dead = |now| dial("dead zone", DEAD, "", (0.0, 0.9), now);
    // Without limits: how much is right depends on what it is for.
    let times = |now: f32| Dial {
        number: Number {
            unit: "×".into(),
            ..Number::default()
        },
        ..dial("sensitivity", FAR, "", (0.0, 0.0), now)
    };
    match action {
        Action::Button(list) => match list.get(at)? {
            ButtonBinding::Hold { seconds, .. } => {
                let help = "How long it is held before it counts";
                Some(dial("for", help, " s", (0.05, 5.0), *seconds))
            }
            _ => None,
        },
        Action::Axis(list) => match list.get(at)? {
            AxisBinding::Gamepad { deadzone, .. } => Some(dead(*deadzone)),
            AxisBinding::Wheel { scale } | AxisBinding::Gesture { scale, .. } => Some(times(*scale)),
            _ => None,
        },
        Action::Axis2(list) => match list.get(at)? {
            Axis2Binding::Gamepad { deadzone, .. } => Some(dead(*deadzone)),
            Axis2Binding::Drag { scale } => Some(times(*scale)),
            // Counted for a thousand steps of the mouse: 0.002 says little.
            Axis2Binding::Mouse { scale } => Some(times(scale.x.abs().max(scale.y.abs()) * 1000.0)),
            _ => None,
        },
        _ => None,
    }
}

/// `action` with another number for binding `at`.
fn turned(action: &Action, at: usize, to: f32) -> Action {
    let mut action = action.clone();
    match &mut action {
        Action::Button(list) => {
            if let Some(ButtonBinding::Hold { seconds, .. }) = list.get_mut(at) {
                *seconds = to;
            }
        }
        Action::Axis(list) => match list.get_mut(at) {
            Some(AxisBinding::Gamepad { deadzone, .. }) => *deadzone = to,
            Some(AxisBinding::Wheel { scale } | AxisBinding::Gesture { scale, .. }) => *scale = to,
            _ => {}
        },
        Action::Axis2(list) => match list.get_mut(at) {
            Some(Axis2Binding::Gamepad { deadzone, .. }) => *deadzone = to,
            Some(Axis2Binding::Drag { scale }) => *scale = to,
            Some(Axis2Binding::Mouse { scale }) => {
                let sign = |x: f32| if x < 0.0 { -1.0 } else { 1.0 };
                let to = to / 1000.0;
                *scale = vec2(to * sign(scale.x), to * sign(scale.y));
            }
            _ => {}
        },
        _ => {}
    }
    action
}

fn count(action: &Action) -> usize {
    action.buttons().len() + action.axes().len() + action.axes2().len()
}

fn without(action: &Action, at: usize) -> Action {
    let mut action = action.clone();
    match &mut action {
        Action::Button(list) => drop(list.remove(at)),
        Action::Axis(list) => drop(list.remove(at)),
        Action::Axis2(list) => drop(list.remove(at)),
        _ => {}
    }
    action
}

/// The ways of pressing a button that its menu offers: icon, name, help, on
/// or not, and the binding it makes.
fn ways(binding: &ButtonBinding) -> [(&'static str, &'static str, &'static str, bool, ButtonBinding); 3] {
    let inner = || Box::new(binding.pressed().clone());
    let hold = ButtonBinding::Hold {
        button: inner(),
        seconds: 0.5,
    };
    let (is_hold, is_twice) = (
        matches!(binding, ButtonBinding::Hold { .. }),
        matches!(binding, ButtonBinding::DoubleTap(_)),
    );
    [
        (
            icons::CURSOR_CLICK,
            "Pressed",
            "It counts at once",
            matches!(
                binding.pressed(),
                pressed if pressed == binding
            ),
            *inner(),
        ),
        (
            icons::CLOCK,
            "Held for a While",
            "So that a short press can do something else",
            is_hold,
            if is_hold { binding.clone() } else { hold },
        ),
        (
            icons::REPEAT,
            "Pressed Twice",
            "Quickly one after the other: to dash, for example",
            is_twice,
            ButtonBinding::DoubleTap(inner()),
        ),
    ]
}

/// An axis that goes the other way round, and what that is called.
fn other_ways(action: &Action, at: usize) -> Vec<(&'static str, Action)> {
    let with = |change: &dyn Fn(&mut Action)| {
        let mut action = action.clone();
        change(&mut action);
        action
    };
    let round = "The Other Way Round";
    match action {
        Action::Axis(list) => match list.get(at) {
            Some(AxisBinding::Keys { .. } | AxisBinding::Buttons { .. }) => {
                vec![(
                    round,
                    with(&|action| {
                        if let Action::Axis(list) = action {
                            match &mut list[at] {
                                AxisBinding::Keys { negative, positive } => std::mem::swap(negative, positive),
                                AxisBinding::Buttons { negative, positive, .. } => std::mem::swap(negative, positive),
                                _ => {}
                            }
                        }
                    }),
                )]
            }
            Some(AxisBinding::Wheel { scale } | AxisBinding::Gesture { scale, .. }) => {
                vec![(round, turned(action, at, -scale))]
            }
            _ => Vec::new(),
        },
        Action::Axis2(list) => match list.get(at) {
            Some(Axis2Binding::Mouse { scale }) => {
                let flip = |by: Pair| {
                    with(&|action| {
                        if let Action::Axis2(list) = action {
                            list[at] = Axis2Binding::Mouse { scale: *scale * by };
                        }
                    })
                };
                vec![
                    ("Up and Down the Other Way", flip(vec2(1.0, -1.0))),
                    ("Left and Right the Other Way", flip(vec2(-1.0, 1.0))),
                ]
            }
            Some(Axis2Binding::Drag { scale }) => vec![(round, turned(action, at, -scale))],
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// The word behind a binding that goes the other way.
fn is_round(action: &Action, at: usize) -> Option<&'static str> {
    match action {
        Action::Axis(list) => match list.get(at)? {
            AxisBinding::Wheel { scale } | AxisBinding::Gesture { scale, .. } => (*scale < 0.0).then_some("other way"),
            _ => None,
        },
        Action::Axis2(list) => match list.get(at)? {
            Axis2Binding::Mouse { scale } => match (scale.x < 0.0, scale.y < 0.0) {
                (false, false) => None,
                (false, true) => Some("up is down"),
                (true, false) => Some("left is right"),
                (true, true) => Some("other way"),
            },
            Axis2Binding::Drag { scale } => (*scale < 0.0).then_some("other way"),
            _ => None,
        },
        _ => None,
    }
}

impl Page {
    pub(super) fn detail(&mut self, ui: &mut Ui, editor: &mut Editor, shown: &Shown) -> Option<Change> {
        let name = self.chosen.clone()?;
        let action = shown.map.get(&name)?.clone();
        let mut change = None;
        ui.push_id(("action", &name), |ui| {
            body(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                change = self.about(ui, shown, &name, &action);
            });
            body(ui, |ui| {
                let live = self.trails.0.get(&name).copied();
                let input = self.hands.input();
                let live = live.map_or_else(|| live::now(input, &name, &action), |at| live::Live { down: false, at });
                Frame::new()
                    .inner_margin(Margin {
                        left: 8,
                        ..Margin::ZERO
                    })
                    .show(ui, |ui| {
                        live::display(ui, input, &action, live);
                    });
            });
            body(ui, |ui| {
                change = self.bindings(ui, editor, shown, &name, &action).or(change.take());
            });
            body(ui, |ui| self.in_code(ui, editor, shown, &name, &action));
        });
        change
    }

    fn about(&mut self, ui: &mut Ui, shown: &Shown, name: &str, action: &Action) -> Option<Change> {
        let t = theme(ui);
        let mut change = None;
        beside(ui, "Name", false, "What the code calls it", |ui| {
            let mut text = self.typed.clone().unwrap_or_else(|| name.to_string());
            let row = Vec2::new(ui.available_width(), space::ROW);
            ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, icons::TRASH, false, "Delete this action").clicked() {
                    let label = format!("Delete Action “{name}”");
                    change = Some(shown.change(label, |json| file::remove(json, name)));
                }
                let edit = ui.add(TextEdit::singleline(&mut text).desired_width(ui.available_width()));
                let new = text.trim().to_string();
                let taken = new != name && shown.map.get(&new).is_some();
                if fields::escaped(ui, &edit) {
                    self.typed = None;
                } else if edit.lost_focus() {
                    self.typed = None;
                    if !new.is_empty() && new != name && !taken {
                        let label = format!("Rename “{name}” to “{new}”");
                        change = Some(shown.change(label, |json| file::rename(json, name, &new)));
                        self.renamed = Some((name.to_string(), new.clone()));
                        self.chosen = Some(new);
                    }
                } else if edit.has_focus() {
                    self.typed = Some(text);
                }
            });
            let taken = self.typed.as_ref().map(|text| text.trim());
            if taken.is_some_and(|new| new != name && shown.map.get(new).is_some()) {
                let text = RichText::new("There is one with this name already.");
                ui.label(text.size(size::SMALL).color(t.warn));
            }
        });
        let help = |i: usize| ABOUT_KINDS[i].to_string();
        beside(ui, "Kind", false, "What the code gets of it", |ui| {
            let now = kind_of(action);
            if let Some(kind) = fields::one_of(ui, &KINDS.map(String::from), Some(now), "", &help) {
                let empty = empty_of(kind);
                self.listen = Some(Listen::first(name, &empty));
                self.picture = false;
                let label = format!("Change Kind of “{name}”");
                change = Some(shown.change(label, |json| file::set(json, name, &empty)));
            }
        });
        let help = "A key can do one thing in each group. A menu and walking are never at the same time";
        beside(ui, "Group", false, help, |ui| {
            let groups: Vec<String> = shown.map.groups().iter().map(|group| group.name.clone()).collect();
            let now = shown.map.group_of(name);
            let head = pick::head(ui, ui.available_width(), now.unwrap_or("None"), now.is_none());
            let list = List {
                count: groups.len() + 2,
                now: now.map_or(Some(0), |now| groups.iter().position(|name| name == now).map(|i| i + 1)),
                name: &|i| match i.checked_sub(1) {
                    None => "None".into(),
                    Some(i) => groups.get(i).cloned().unwrap_or_else(|| "A new group…".into()),
                },
                about: &|_| String::new(),
                icon: None,
            };
            if let Some(i) = pick::list(ui, &head, list) {
                let new = free("New group", |name| groups.iter().any(|other| other == name));
                let group = i.checked_sub(1).map(|i| groups.get(i).unwrap_or(&new).as_str());
                let label = format!("Move “{name}”");
                change = Some(shown.change(label, |json| file::put_in(json, name, group)));
                if group == Some(new.as_str()) {
                    self.name_group(&new);
                }
            }
        });
        change
    }

    fn bindings(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        shown: &Shown,
        name: &str,
        action: &Action,
    ) -> Option<Change> {
        let t = theme(ui);
        let mut change = None;
        let all = self.art.of(action);
        for (at, bits) in all.iter().enumerate() {
            ui.push_id(at, |ui| {
                change = self
                    .binding(ui, editor, shown, (name, action), at, bits)
                    .or(change.take());
            });
        }
        for shared in shown.clashes(name) {
            let text = format!(
                "{}, in the same group. Where they are never wanted at the same time, put them into two.",
                self.clash(shared, name)
            );
            note(ui, icons::WARNING, t.warn, &text);
        }
        self.press_card(ui, name, action);
        // Without pressing anything.
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(4.0);
            ui.add_space(8.0);
            ui.label(RichText::new("Or choose:").size(size::SMALL).color(t.text_faint));
            for device in Device::ALL {
                let list = choices::of(device, action, &self.art);
                let text = RichText::new(format!("{}  {}", device.icon(), device.name())).size(size::SMALL);
                let is_picture = list.is_empty();
                let button = egui::Button::new(text)
                    .min_size(Vec2::new(0.0, space::ROW - 2.0))
                    .selected(is_picture && self.picture);
                let button = ui.add(button);
                if is_picture {
                    if button.clicked() {
                        self.picture = !self.picture;
                    }
                    continue;
                }
                let lines = List {
                    count: list.len(),
                    now: None,
                    name: &|i| list[i].name.clone(),
                    about: &|i| list[i].about.to_string(),
                    icon: None,
                };
                if let Some(i) = pick::list(ui, &button, lines) {
                    self.listen = None;
                    match choices::with(action, &list[i].action) {
                        Some(new) => change = Some(shown.set(name, &new)),
                        None => editor.toast(Weight::Info, format!("{} does it already", list[i].name)),
                    }
                }
            }
        });
        if self.picture && kind_of(action) == 0 {
            ui.vertical_centered(|ui| {
                let picked = super::pad::picture(ui, &mut self.art, self.hands.input());
                if let Some(button) = picked {
                    let new = Action::Button(vec![button.into()]);
                    match choices::with(action, &new) {
                        Some(new) => change = Some(shown.set(name, &new)),
                        None => editor.toast(Weight::Info, "That button does it already"),
                    }
                }
            });
        }
        change
    }

    /// One line: what is pressed, a number if it has one, and its menu.
    fn binding(
        &mut self,
        ui: &mut Ui,
        editor: &mut Editor,
        shown: &Shown,
        (name, action): (&str, &Action),
        at: usize,
        bits: &[Bit],
    ) -> Option<Change> {
        let t = theme(ui);
        let mut change = None;
        let wide = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(wide, LINE), Sense::hover());
        let rect = Rect::from_min_max(pos2(rect.left() + 8.0, rect.top()), rect.max);
        let round = CornerRadius::same(space::ROUND);
        ui.painter()
            .rect(rect, round, t.field, Stroke::new(1.0, t.line), StrokeKind::Inside);
        let mut inside = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(3.0, 0.0)))
                .layout(Layout::right_to_left(Align::Center)),
        );
        let ui = &mut inside;
        ui.spacing_mut().item_spacing.x = 4.0;
        if widgets::icon_button(ui, icons::X, false, "Remove it").clicked() {
            change = Some(shown.set(name, &without(action, at)));
        }
        let dots = widgets::icon_button(ui, icons::DOTS_THREE, false, "How it is pressed");
        let mut picked = None;
        Popup::menu(&dots).show(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            picked = menu(ui, action, at);
            if picked.is_some() {
                ui.close();
            }
        });
        match picked {
            Some(Pick::Listen(wants)) => self.listen = Some(Listen::new(name, wants)),
            Some(Pick::Set(new)) => change = Some(shown.set(name, &new)),
            None => {}
        }
        if let Some(Dial {
            label,
            help,
            number,
            mut now,
        }) = dial_of(action, at)
        {
            let mut kept = std::mem::take(&mut editor.workspace.fields);
            let mut env = Env::new(None, editor.project.as_ref(), &mut editor.thumbnails, &mut kept);
            let changed = number::edit(ui, at, 66.0, &number, &mut env, &mut now);
            let cancel = env.cancel;
            editor.workspace.fields = kept;
            let text = RichText::new(label).size(size::SMALL).color(t.text_faint);
            ui.add(egui::Label::new(text).selectable(false)).on_hover_text(help);
            if cancel {
                if let Ok(sheet) = editor.sheet(&self.name) {
                    sheet.cancel();
                }
            } else if changed {
                let mut new = shown.set(name, &turned(action, at, now as f32));
                new.joins = Some(egui::Id::unique(("controls", name, at)).value());
                change = Some(new);
            }
        }
        if let Some(text) = is_round(action, at) {
            ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
        }
        let right = ui.available_rect_before_wrap().right() - 4.0;
        let painter = ui.painter().clone();
        let from = pos2(rect.left() + 8.0, rect.center().y);
        self.art.draw(&painter, &t, from, right, bits, 20.0);
        change
    }

    /// The box that says what to press next, as high while it waits for a
    /// click: nothing jumps under the pointer.
    fn press_card(&mut self, ui: &mut Ui, name: &str, action: &Action) {
        let t = theme(ui);
        let wide = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(Vec2::new(wide, 58.0), Sense::hover());
        let rect = Rect::from_min_max(pos2(rect.left() + 8.0, rect.top()), rect.max);
        let response = ui.interact(rect, ui.scope_id().with("press"), Sense::click());
        let listen = self.listen.as_ref().filter(|listen| listen.action == name);
        let (title, help, warn) = match listen {
            Some(listen) => {
                let (title, help) = listen.asks();
                match &listen.refused {
                    Some(why) => (title, why.clone(), true),
                    None => (title, help.to_string(), false),
                }
            }
            None if count(action) == 0 => (
                "Click here, then press its key".to_string(),
                "On the keyboard, the mouse or a controller".to_string(),
                false,
            ),
            None => (
                "Add another key or button".to_string(),
                "Click here, then press it".to_string(),
                false,
            ),
        };
        let info = egui::WidgetInfo::labeled(egui::Role::Button, true, &title);
        response.widget_info(|| info.clone());
        let on = listen.is_some();
        let hot = on || response.hovered() || response.has_focus();
        let (fill, line) = if on {
            (t.selected, Stroke::new(1.5, t.accent))
        } else {
            let line = Stroke::new(1.0, if hot { t.accent } else { t.active });
            (if hot { t.hover } else { Color32::TRANSPARENT }, line)
        };
        let round = CornerRadius::same(space::ROUND_LARGE);
        ui.painter().rect(rect, round, fill, line, StrokeKind::Inside);
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let upper = pos2(rect.center().x, rect.center().y - 9.0);
        let lower = pos2(rect.center().x, rect.center().y + 10.0);
        let font = theme::medium(size::BODY);
        painter.text(
            upper,
            Align2::CENTER_CENTER,
            title,
            font,
            if on { t.accent } else { t.text },
        );
        let color = if warn { t.warn } else { t.text_dim };
        painter.text(lower, Align2::CENTER_CENTER, help, theme::regular(size::SMALL), color);
        if on {
            self.card = rect;
            // The four ways that were pressed so far.
            let got = self
                .listen
                .as_ref()
                .map(|listen| listen.got.clone())
                .unwrap_or_default();
            let mut x = rect.left() + 10.0;
            for binding in &got {
                let bits = self.art.of_button(binding);
                x = self
                    .art
                    .draw(&painter, &t, pos2(x, rect.center().y), rect.right(), &bits, 20.0)
                    .0
                    + 4.0;
            }
            // Clicks in it are heard, not clicked.
            return;
        }
        if response.clicked() {
            ui.memory_mut(|m| m.stop_text_input());
            response.surrender_focus();
            self.listen = Some(Listen::first(name, action));
            ui.request_repaint();
        }
    }

    /// Where the code asks for it, and how it would.
    fn in_code(&mut self, ui: &mut Ui, editor: &mut Editor, shown: &Shown, name: &str, action: &Action) {
        let t = theme(ui);
        if let Some((old, new)) = self.renamed.clone().filter(|(_, new)| new == name) {
            let lines = shown.code.uses.lines(&old);
            if lines.is_empty() {
                self.renamed = None;
            } else {
                note(
                    ui,
                    icons::WARNING,
                    t.warn,
                    &format!("These lines of the code may still mean “{old}”, which is “{new}” now:"),
                );
                code_lines(ui, editor, lines);
            }
        }
        let lines = shown.code.uses.lines(name);
        let call = match kind_of(action) {
            1 => format!("ctx.input.action_axis({name:?})"),
            2 => format!("ctx.input.action_axis2({name:?})"),
            _ => format!("ctx.input.action_pressed({name:?})"),
        };
        if !lines.is_empty() {
            hint(ui, "Lines of the code with this name:");
            code_lines(ui, editor, lines);
            return;
        }
        hint(ui, "No line of the code names it yet. This asks for it:");
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let wide = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(Vec2::new(wide, LINE), Sense::hover());
            ui.painter()
                .rect_filled(rect, CornerRadius::same(space::ROUND), t.field);
            let text = Rect::from_min_max(rect.min + Vec2::new(10.0, 0.0), rect.max - Vec2::new(32.0, 0.0));
            let font = theme::mono(size::SMALL + 0.5);
            ui.painter().with_clip_rect(text.intersect(ui.clip_rect())).text(
                text.left_center(),
                Align2::LEFT_CENTER,
                &call,
                font,
                t.text_dim,
            );
            let at = Rect::from_center_size(rect.right_center() - Vec2::new(16.0, 0.0), Vec2::splat(26.0));
            let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(at));
            if widgets::icon_button(&mut corner, icons::COPY_SIMPLE, false, "Copy it").clicked() {
                corner.ctx().copy_text(call.clone());
                editor.toast(Weight::Info, "Copied");
            }
        });
    }
}

const LINE: f32 = super::LINE;

fn code_lines(ui: &mut Ui, editor: &mut Editor, lines: &[crate::moving::Line]) {
    Frame::new().inner_margin(Margin::symmetric(14, 0)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        rearrange::list_code(ui, editor, &lines[..lines.len().min(LINES)]);
        if lines.len() > LINES {
            let text = format!("and {} more", lines.len() - LINES);
            ui.label(RichText::new(text).size(size::SMALL).color(theme(ui).text_faint));
        }
    });
}

fn menu(ui: &mut Ui, action: &Action, at: usize) -> Option<Pick> {
    let mut picked = None;
    if let Some(binding) = action.buttons().get(at) {
        let mut set = |binding: ButtonBinding| {
            let mut list = action.buttons().to_vec();
            list[at] = binding;
            picked = Some(Pick::Set(Action::Button(list)));
        };
        // A gesture and a step of the wheel are over at once.
        let lasts = !matches!(binding.pressed(), ButtonBinding::Gesture(_) | ButtonBinding::Wheel(_));
        if lasts {
            for (icon, name, help, on, new) in ways(binding) {
                let icon = if on { icons::CHECK } else { icon };
                if widgets::menu_item(ui, icon, name, None, true)
                    .on_hover_text(help)
                    .clicked()
                    && !on
                {
                    set(new);
                }
            }
        }
        let together = matches!(binding, ButtonBinding::Together { .. });
        let icon = if together { icons::CHECK } else { icons::PLUS };
        let help = "Such as Ctrl and S: the first is held while the second is pressed";
        if widgets::menu_item(ui, icon, "Together with Another…", None, true)
            .on_hover_text(help)
            .clicked()
        {
            picked = Some(Pick::Listen(Wants::With(at)));
        }
        ui.separator();
        if widgets::menu_item(ui, icons::KEYBOARD, "Another in Its Place…", None, true).clicked() {
            picked = Some(Pick::Listen(Wants::Instead(at)));
        }
    }
    for (name, new) in other_ways(action, at) {
        if widgets::menu_item(ui, icons::ARROWS_CLOCKWISE, name, None, true).clicked() {
            picked = Some(Pick::Set(new));
        }
    }
    if widgets::menu_item(ui, icons::X, "Remove", None, true).clicked() {
        picked = Some(Pick::Set(without(action, at)));
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    use ponko::input::{GamepadStick, Key};

    #[test]
    fn a_binding_keeps_its_way_when_its_number_changes() {
        let look = Action::Axis2(vec![
            GamepadStick::Right.into(),
            Axis2Binding::Mouse {
                scale: vec2(0.002, 0.002),
            },
        ]);
        assert_eq!(dial_of(&look, 0).unwrap().label, "dead zone");
        assert!((dial_of(&look, 1).unwrap().now - 2.0).abs() < 1e-6);
        let [(_, down), _] = &other_ways(&look, 1)[..] else {
            panic!("up and down, left and right")
        };
        assert_eq!(is_round(down, 1), Some("up is down"));
        let faster = turned(down, 1, 4.0);
        assert_eq!(is_round(&faster, 1), Some("up is down"));
        assert!((dial_of(&faster, 1).unwrap().now - 4.0).abs() < 1e-6);
        assert_eq!(count(&without(&look, 0)), 1);
    }

    #[test]
    fn a_way_of_pressing_can_be_taken_back() {
        let key = ButtonBinding::Key(Key::E);
        let [plain, hold, twice] = ways(&key);
        assert!(plain.3 && !hold.3 && !twice.3);
        assert_eq!(ways(&hold.4)[0].4, key);
        assert!(ways(&twice.4)[2].3 && !ways(&twice.4)[0].3);
    }
}
