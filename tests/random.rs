//! Random programs: they do hundreds of random things to the UI, to a world
//! full of physics and hierarchies, to saves and to rollbacks, and check what
//! must always hold.
//!
//! They run a few seconds with fixed seeds. For longer, or for one seed
//! again:
//!
//! ```sh
//! PONKO_RANDOM_SECS=60 cargo test --test random --features physics,physics3d
//! PONKO_RANDOM_SEED=17 cargo test --test random --features physics,physics3d ui
//! ```
//!
//! What fails is shortened to the fewest steps that still fail, and printed.
//! The editor has its own: `crates/ponko_editor/src/random.rs`.
#![cfg(all(feature = "physics", feature = "physics3d"))]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

/// Numbers that look random and are the same in every run (SplitMix64).
#[derive(Clone)]
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn pick<T: Clone>(&mut self, list: &[T]) -> Option<T> {
        list.get(self.below(list.len())).cloned()
    }

    fn range(&mut self, least: f32, most: f32) -> f32 {
        least + (most - least) * (self.below(1025) as f32 / 1024.0)
    }
}

/// Why it failed, and the names of the steps done.
type Failure = (String, Vec<String>);
/// Does the steps, each made from its number, starting as the seed says, and
/// [`tell`]s what they were.
type Play = fn(u64, &[u64]) -> Result<(), String>;

thread_local! {
    static DONE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Notes a step for the report.
fn tell(step: String) {
    DONE.with_borrow_mut(|done| done.push(step));
}

fn number(name: &str) -> Option<u64> {
    std::env::var(name).ok()?.parse().ok()
}

fn attempt(play: Play, seed: u64, steps: &[u64]) -> Result<(), Failure> {
    DONE.take();
    let result = catch_unwind(AssertUnwindSafe(|| play(seed, steps)));
    let done = DONE.take();
    match result {
        Ok(result) => result.map_err(|why| (why, done)),
        Err(panic) => {
            let text = panic.downcast_ref::<String>().cloned();
            let text = text.or_else(|| panic.downcast_ref::<&str>().map(ToString::to_string));
            Err((format!("panic: {}", text.unwrap_or_default()), done))
        }
    }
}

/// What kind of failure it is, without the numbers in it.
fn kind(why: &str) -> String {
    let what = why
        .strip_prefix("panic: ")
        .unwrap_or(why.split(": ").next().unwrap_or(why));
    let letters = what.chars().filter(|c| c.is_alphabetic() || *c == ' ');
    letters.take(60).collect()
}

/// The fewest of `steps` that still fail in the same way: without some, or
/// with 0, which does nothing, in their place, as the others then stay when
/// they were.
fn shorten(play: Play, seed: u64, why: &str, mut steps: Vec<u64>) -> Vec<u64> {
    let end = Instant::now() + Duration::from_secs(number("PONKO_RANDOM_SHORTEN").unwrap_or(15));
    let fails = |steps: &[u64]| attempt(play, seed, steps).is_err_and(|(now, _)| kind(&now) == kind(why));
    let mut size = steps.len().div_ceil(2).max(1);
    loop {
        let (mut at, before) = (0, steps.clone());
        while at < steps.len() {
            if Instant::now() > end {
                return steps;
            }
            let to = (at + size).min(steps.len());
            let mut fewer = steps.clone();
            fewer.drain(at..to);
            if fails(&fewer) {
                steps = fewer;
                continue;
            }
            let mut blank = steps.clone();
            blank[at..to].fill(0);
            if blank != steps && fails(&blank) {
                steps = blank;
            }
            at += size;
        }
        if size == 1 && steps == before {
            return steps;
        }
        size = size.div_ceil(2);
    }
}

/// Plays `usually` seeds of `length` steps, or as the environment says, and
/// fails with one short example of each way it went wrong.
fn hunt(usually: u64, length: u64, play: Play) {
    let (secs, only) = (number("PONKO_RANDOM_SECS"), number("PONKO_RANDOM_SEED"));
    let length = number("PONKO_RANDOM_STEPS").unwrap_or(length);
    let end = secs.map(|secs| Instant::now() + Duration::from_secs(secs));
    let first = only.unwrap_or(0);
    let mut failures: BTreeMap<String, String> = BTreeMap::new();
    let mut played = 0;
    for seed in first.. {
        let more = match end {
            Some(end) => Instant::now() < end,
            None => seed < first + if only.is_some() { 1 } else { usually },
        };
        if !more || failures.len() > 8 {
            break;
        }
        played += 1;
        let mut dice = Dice(seed ^ 0x5eed);
        let steps: Vec<u64> = (0..length).map(|_| dice.next()).collect();
        let Err((why, _)) = attempt(play, seed, &steps) else {
            continue;
        };
        let kind = kind(&why);
        eprintln!("seed {seed}: {why}");
        if failures.contains_key(&kind) {
            continue;
        }
        let fewest = shorten(play, seed, &why, steps);
        let Err((why, done)) = attempt(play, seed, &fewest) else {
            failures.insert(kind, format!("seed {seed}: not the same every time: {why}"));
            continue;
        };
        let done: Vec<String> = done.into_iter().filter(|step| !step.ends_with("nothing")).collect();
        let text = format!("seed {seed}: {why}\n  {}", done.join("\n  "));
        eprintln!("--- {text}\n");
        failures.insert(kind, text);
    }
    eprintln!("{played} seeds with {length} steps each");
    let texts: Vec<String> = failures.into_values().collect();
    assert!(texts.is_empty(), "{}", texts.join("\n\n"));
}

/// Trees of widgets, clicked, dragged, scrolled and typed into.
mod ui {
    use super::{Dice, hunt, tell};
    use ponko::prelude::*;
    use ponko::ui::{
        Ui, UiAxis, UiColorPickerOptions, UiColumn, UiEvent, UiHeldInput, UiId, UiInput, UiLayout, UiWidget,
        UiWindowOptions,
    };

    const TEXTS: [&str; 12] = [
        "",
        "OK",
        "A longer line of text that has to be cut or wrapped somewhere",
        "Größe",
        "مرحبا بالعالم",
        "नमस्ते दुनिया",
        "日本語のテキスト",
        "👩‍👩‍👧‍👦 🇭🇷 é",
        "two\nlines",
        "a\tb",
        "[b]bold[/b] [i]it",
        "\u{200f}\u{202e}abc\u{0301}\u{0301}",
    ];

    struct Desk {
        ui: Ui,
        view: Vec2,
        nodes: Vec<UiId>,
        /// Those of the nodes that others go into.
        homes: Vec<UiId>,
        /// Screens and HUDs, whose children the others are.
        roots: Vec<UiId>,
        pointer: Vec2,
        held: bool,
    }

    /// Some layout, and what it is.
    fn layout(dice: &mut Dice) -> (UiLayout, String) {
        let sizes = [0.0, 1.0, 24.0, 40.0, 100.0, 317.5, 5000.0];
        let mut size = || dice.pick(&sizes).unwrap_or(40.0);
        let (w, h) = (size(), size());
        let columns = 1 + dice.below(4);
        let (mut layout, mut name) = match dice.below(8) {
            0 => (UiLayout::auto(), "auto".to_string()),
            1 => (UiLayout::fill(), "fill".into()),
            2 => (UiLayout::row(h), format!("row {h}")),
            3 => (UiLayout::column(w), format!("column {w}")),
            4 => (UiLayout::fixed(w, h), format!("fixed {w} {h}")),
            5 => (UiLayout::centered(w, h), format!("centered {w} {h}")),
            6 => (UiLayout::grid(columns, h), format!("grid {columns} {h}")),
            _ => (UiLayout::anchored(0.5, 0.25, w, h), format!("anchored {w} {h}")),
        };
        let mut also = |of: usize, what: &str, change: &dyn Fn(UiLayout, f32) -> UiLayout| {
            let part = dice.range(0.0, 1.0);
            if dice.one_in(of) {
                layout = change(layout.clone(), part);
                name += &format!(", {what} {part}");
            }
        };
        also(3, "grow", &|l, _| l.grow(1.0));
        also(3, "padding 30 x", &|l, part| l.padding(30.0 * part));
        also(3, "gap 30 x", &|l, part| l.gap(30.0 * part));
        also(4, "horizontal", &|l, _| l.horizontal());
        also(6, "width", &|l, part| l.width_fraction(part));
        also(6, "height", &|l, part| l.height_fraction(part));
        also(12, "hidden", &|l, _| l.hidden());
        (layout, name)
    }

    impl Desk {
        fn new(seed: u64) -> Self {
            let mut ui = Ui::default();
            let root = ui.root().layout(UiLayout::fill()).id();
            if seed.is_multiple_of(5) {
                ui.show_hud(root);
            } else {
                ui.push_modeless(root);
            }
            Self {
                ui,
                view: vec2(800.0, 600.0),
                nodes: Vec::new(),
                homes: Vec::new(),
                roots: vec![root],
                pointer: Vec2::ZERO,
                held: false,
            }
        }

        fn add(&mut self, dice: &mut Dice) -> String {
            let all: Vec<UiId> = self.roots.iter().chain(&self.homes).copied().collect();
            let parent = dice.pick(&all).unwrap_or(self.roots[0]);
            let text = dice.pick(&TEXTS).unwrap_or("");
            let (layout, name) = layout(dice);
            let items = |dice: &mut Dice| -> Vec<&str> {
                (0..dice.below(40)).map(|_| dice.pick(&TEXTS).unwrap_or("")).collect()
            };
            let ui = &mut self.ui;
            let kind = dice.below(21);
            let made = match kind {
                0 | 1 => ui.panel(parent),
                2 => ui.label(parent, text),
                3 => ui.label(parent, text).wrap(),
                4 | 5 => ui.button(parent, text),
                6 | 7 => ui.scroll_area(parent),
                8 | 9 => ui.text_input(parent).text(text),
                10 => ui.toggle(parent, text),
                11 => ui.slider(parent),
                12 => {
                    let list = items(dice);
                    ui.dropdown(parent, list)
                }
                13 => {
                    let list = items(dice);
                    ui.list(parent, dice.range(0.0, 40.0)).items(list)
                }
                14 => {
                    let list = items(dice);
                    ui.grid_view(parent, 1 + dice.below(4), 30.0).items(list)
                }
                15 => ui.split(
                    parent,
                    if dice.one_in(2) {
                        UiAxis::Horizontal
                    } else {
                        UiAxis::Vertical
                    },
                ),
                16 => ui.number_field(parent, f64::from(dice.range(-9.0, 9.0))),
                17 => {
                    let tabs = ui.tabs(parent).id();
                    for _ in 0..dice.below(4) {
                        let page = ui.tab(tabs, dice.pick(&TEXTS).unwrap_or("")).id();
                        self.nodes.push(page);
                        self.homes.push(page);
                    }
                    self.nodes.push(tabs);
                    ui.set_layout(tabs, layout);
                    return format!("add tabs to {parent:?}, {name}");
                }
                18 => {
                    let columns = (0..1 + dice.below(4)).map(|i| UiColumn::new(TEXTS[i]).with_flex(i as f32));
                    let table = ui.table(parent, columns).layout(layout.clone()).id();
                    ui.set_table_len(table, dice.below(200));
                    self.nodes.push(table);
                    return format!("add table {table:?} to {parent:?}, {name}");
                }
                19 => ui.color_picker(parent, Color::RED, UiColorPickerOptions::default()),
                _ => {
                    let size = vec2(dice.range(0.0, 500.0), dice.range(0.0, 500.0));
                    let window = ui.window(parent, text, UiWindowOptions::default().with_size(size)).id();
                    self.nodes.push(window);
                    if let Some(content) = ui.window_content(window) {
                        self.nodes.push(content);
                        self.homes.push(content);
                    }
                    return format!("add window {window:?} to {parent:?}");
                }
            };
            let id = made.layout(layout.clone()).id();
            self.nodes.push(id);
            if matches!(kind, 0 | 1 | 4 | 6 | 7) {
                self.homes.push(id);
            }
            if kind == 15
                && let Some((first, second)) = ui.panes(id)
            {
                self.homes.extend([first, second]);
            }
            if dice.one_in(4) {
                ui.set_tooltip(id, text);
            }
            if dice.one_in(6) {
                ui.set_context_menu(id, ["Cut", "", "日本"]);
            }
            if dice.one_in(6) {
                ui.set_draggable(id, true);
            }
            if dice.one_in(6) {
                ui.set_drop_target(id, true);
            }
            format!("add {:?} {id:?} {text:?} to {parent:?}, {name}", ui.widget(id))
        }

        fn frame(&mut self, input: UiInput) {
            self.ui.frame(
                self.view,
                &UiInput {
                    pointer: self.pointer,
                    held: self.held,
                    dt: 1.0 / 60.0,
                    ..input
                },
            );
        }

        fn step(&mut self, seed: u64) -> Result<String, String> {
            if seed == 0 {
                return Ok("nothing".into());
            }
            let dice = &mut Dice(seed);
            self.nodes.retain(|&id| self.ui.rect(id).is_some());
            self.homes.retain(|&id| self.ui.rect(id).is_some());
            self.roots.retain(|&id| self.ui.rect(id).is_some());
            if self.roots.is_empty() {
                let root = self.ui.root().layout(UiLayout::fill()).id();
                self.ui.push_modeless(root);
                self.roots.push(root);
            }
            let some = dice.pick(&self.nodes);
            let mut input = UiInput::default();
            let name = match dice.below(30) {
                0..=9 => self.add(dice),
                10 => {
                    let Some(id) = some else { return Ok("nothing".into()) };
                    self.ui.remove(id);
                    let focus = self.ui.focus();
                    if focus.is_some_and(|id| self.ui.rect(id).is_none()) {
                        return Err(format!("removing {id:?} left the focus on {focus:?}, which is gone"));
                    }
                    format!("remove {id:?}")
                }
                11 => {
                    let views = [
                        vec2(0.0, 0.0),
                        vec2(1.0, 900.0),
                        vec2(320.0, 200.0),
                        vec2(1920.0, 1080.0),
                        vec2(5120.0, 40.0),
                    ];
                    self.view = dice.pick(&views).unwrap_or(Vec2::ONE);
                    format!("window of {}", self.view)
                }
                12..=17 => {
                    // On a node, on its edge, or anywhere.
                    let on = some.and_then(|id| self.ui.rect(id)).filter(|_| !dice.one_in(6));
                    let area = on.unwrap_or(Rect::new(0.0, 0.0, self.view.x, self.view.y));
                    let part = |dice: &mut Dice| dice.pick(&[0.5, 0.5, 0.0, 1.0, 0.98]).unwrap_or(0.5);
                    self.pointer = area.min + area.size() * vec2(part(dice), part(dice));
                    if self.held {
                        if dice.one_in(3) {
                            self.held = false;
                            input.released = true;
                        }
                    } else if !dice.one_in(4) {
                        self.held = true;
                        input.pressed = true;
                    }
                    input.secondary = dice.one_in(8);
                    format!(
                        "pointer to {} pressed {} released {}",
                        self.pointer, input.pressed, input.released
                    )
                }
                18 | 19 => {
                    let far = |dice: &mut Dice| dice.pick(&[0.0, 30.0, -30.0, 1e6, -1e6]).unwrap_or(0.0);
                    input.wheel = vec2(far(dice), far(dice));
                    format!("wheel {}", input.wheel)
                }
                20 | 21 => {
                    input.text = dice.pick(&TEXTS).unwrap_or("").to_string();
                    format!("type {:?}", input.text)
                }
                22..=24 => {
                    let way = |dice: &mut Dice| dice.below(3) as f32 - 1.0;
                    match dice.below(12) {
                        0 => input.next = true,
                        1 => input.previous = true,
                        2 | 3 => input.direction = vec2(way(dice), way(dice)),
                        4 => input.confirm = true,
                        5 => input.cancel = true,
                        6 => input.backspace = true,
                        7 => input.delete = true,
                        8 => input.home = true,
                        9 => input.end = true,
                        10 => input.select_all = true,
                        _ => input.keys_held = UiHeldInput::default().with_direction(vec2(way(dice), way(dice))),
                    }
                    input.shift = dice.one_in(2);
                    input.menu = dice.one_in(8);
                    "a key".into()
                }
                25 => {
                    let Some(id) = some else { return Ok("nothing".into()) };
                    let text = dice.pick(&TEXTS).unwrap_or("");
                    match dice.below(6) {
                        0 => self.ui.set_text(id, text),
                        1 => self.ui.set_layout(id, layout(dice).0),
                        2 => self.ui.set_enabled(id, dice.one_in(2)),
                        3 => self.ui.set_value(id, dice.range(-1.0, 2.0)),
                        4 => self.ui.set_scroll(id, Vec2::splat(dice.range(-50.0, 1e5))),
                        _ => drop(self.ui.set_focus(id)),
                    }
                    format!("change {id:?}")
                }
                26 => {
                    let Some(id) = some else { return Ok("nothing".into()) };
                    let list = self.ui.items(id).is_some() && self.ui.widget(id) == Some(UiWidget::List);
                    if list {
                        self.ui.set_list_len(id, dice.pick(&[0, 1, 7, 100_000]).unwrap_or(0));
                    }
                    if let Some(to) = dice.pick(&self.homes) {
                        self.ui.set_parent(id, to);
                        return Ok(format!("move {id:?} into {to:?}"));
                    }
                    "nothing".into()
                }
                27 => {
                    if self.roots.len() > 1 && dice.one_in(2) {
                        let gone = self.ui.pop_screen();
                        return Ok(format!("pop {gone:?}"));
                    }
                    let root = self.ui.root().layout(UiLayout::centered(300.0, 200.0)).id();
                    match dice.below(3) {
                        0 => self.ui.push_modal(root),
                        1 => self.ui.push_modeless(root),
                        _ => self.ui.show_hud(root),
                    }
                    self.roots.push(root);
                    format!("new screen {root:?}")
                }
                28 => {
                    let scale = dice.pick(&[0.5, 1.0, 1.0, 1.25, 3.0]).unwrap_or(1.0);
                    self.ui.set_scale(scale);
                    format!("scale {scale}")
                }
                _ => {
                    self.ui.toast(dice.pick(&TEXTS).unwrap_or(""));
                    "toast".into()
                }
            };
            self.frame(input);
            self.rules().map_err(|e| format!("{e}, after: {name}"))?;
            let _ = self.ui.events().count();
            Ok(name)
        }

        fn rects(&self) -> Vec<(UiId, Rect)> {
            let all = self.roots.iter().chain(&self.nodes);
            all.filter_map(|&id| Some((id, self.ui.rect(id)?))).collect()
        }

        fn rules(&mut self) -> Result<(), String> {
            for (id, rect) in self.rects() {
                if !rect.min.is_finite() || !rect.max.is_finite() || rect.size().min_element() < -0.01 {
                    return Err(format!("{:?} {id:?} is at {rect:?}", self.ui.widget(id)));
                }
                if let Some(scroll) = self.ui.scroll(id)
                    && !scroll.is_finite()
                {
                    return Err(format!("{id:?} is scrolled to {scroll}"));
                }
            }
            if let Some(focus) = self.ui.focus() {
                if self.ui.rect(focus).is_none() {
                    return Err(format!("the focus is on {focus:?}, which is gone"));
                }
                if !self.ui.is_shown(focus) {
                    return Err(format!("the focus is on {focus:?}, which isn't shown"));
                }
            }
            if let Some(owner) = self.ui.popup_owner()
                && self.ui.rect(owner).is_none()
            {
                return Err(format!("the pop-up of {owner:?} is open, which is gone"));
            }
            let tree = self.ui.accessibility_tree();
            if tree.focus().is_some_and(|id| tree.get(id).is_none()) {
                return Err("a screen reader is told of a focus it doesn't know".into());
            }
            Ok(())
        }

        /// A button that is hit in its middle is clicked there.
        fn click_buttons(&mut self) -> Result<(), String> {
            self.ui.close_popup();
            self.held = false;
            self.frame(UiInput {
                released: true,
                ..UiInput::default()
            });
            for id in self.nodes.clone() {
                if self.ui.widget(id) != Some(UiWidget::Button) || self.ui.is_draggable(id) {
                    continue;
                }
                let Some(at) = self.ui.rect(id).map(|r| r.center()) else {
                    continue;
                };
                self.pointer = at;
                self.frame(UiInput::default());
                if self.ui.hit_test(at) != Some(id) || self.ui.rect(id).map(|r| r.center()) != Some(at) {
                    continue;
                }
                let _ = self.ui.events().count();
                self.held = true;
                self.frame(UiInput {
                    pressed: true,
                    ..UiInput::default()
                });
                self.held = false;
                let mut events: Vec<UiEvent> = self.ui.events().collect();
                self.frame(UiInput {
                    released: true,
                    ..UiInput::default()
                });
                events.extend(self.ui.events());
                if !events.contains(&UiEvent::Clicked(id)) {
                    return Err(format!(
                        "{id:?} was hit in its middle at {at} but not clicked: {events:?}"
                    ));
                }
            }
            Ok(())
        }

        /// Left alone, it comes to rest.
        fn rest(&mut self) -> Result<(), String> {
            self.held = false;
            self.frame(UiInput {
                released: true,
                ..UiInput::default()
            });
            for _ in 0..12 {
                self.ui.frame(
                    self.view,
                    &UiInput {
                        pointer: vec2(-9.0, -9.0),
                        dt: 1.0,
                        ..UiInput::default()
                    },
                );
            }
            let (before, passes) = (self.rects(), self.ui.layout_passes());
            for _ in 0..3 {
                self.ui.frame(
                    self.view,
                    &UiInput {
                        pointer: vec2(-9.0, -9.0),
                        dt: 1.0,
                        ..UiInput::default()
                    },
                );
            }
            for ((id, was), (_, now)) in before.iter().zip(self.rects()) {
                if *was != now {
                    return Err(format!(
                        "{:?} {id:?} moves or grows for ever: {was:?} {now:?}",
                        self.ui.widget(*id)
                    ));
                }
            }
            if self.ui.layout_passes() != passes {
                return Err("it is laid out in every frame, though nothing changes".into());
            }
            Ok(())
        }
    }

    fn play(seed: u64, steps: &[u64]) -> Result<(), String> {
        let mut desk = Desk::new(seed);
        for (i, &step) in steps.iter().enumerate() {
            tell(desk.step(step)?);
            if i % 50 == 49 {
                desk.rest()?;
                desk.click_buttons()?;
            }
        }
        desk.rest()?;
        desk.click_buttons()?;
        for id in desk.nodes.iter().chain(&desk.roots) {
            desk.ui.remove(*id);
        }
        desk.frame(UiInput::default());
        desk.rules().map_err(|e| format!("{e}, after everything was removed"))
    }

    #[test]
    fn random_menus_keep_still_and_can_be_clicked() {
        hunt(60, 150, play);
    }
}

/// A world of bodies, joints, families and prefabs that things happen to.
mod worlds {
    use super::{Dice, hunt, tell};
    use ponko::attach::{Attached, Attached3D};
    use ponko::hierarchy::WorldHierarchy;
    use ponko::prelude::*;
    use ponko::{d2, d3};
    use serde::{Deserialize, Serialize};
    use std::cell::RefCell;
    use std::collections::BTreeSet;
    use std::rc::Rc;

    /// Says which one it is, in every run of the same steps.
    #[derive(Component, Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
    pub struct Mark(pub u64);

    /// The next [`Mark`].
    #[derive(Serialize, Deserialize, Clone, Copy, Default, Debug)]
    pub struct Next(pub u64);

    pub fn setup(ctx: &mut Ctx) {
        ctx.world.reflect::<Mark>();
        ctx.world.reflect_resource::<Next>();
        ctx.world.snapshot_resource::<Next>();
        ctx.world.insert_resource(Next(2));
        let floor = d2::Collider::rect(vec2(2000.0, 40.0));
        ctx.world.spawn((
            Mark(0),
            d2::Transform::at(vec2(0.0, 300.0)),
            d2::RigidBody::fixed(),
            floor,
        ));
        let floor = d3::Collider::cuboid(vec3(60.0, 1.0, 60.0));
        ctx.world.spawn((
            Mark(1),
            d3::Transform::at(vec3(0.0, -0.5, 0.0)),
            d3::RigidBody::fixed(),
            floor,
        ));
    }

    fn shape_2d(dice: &mut Dice) -> d2::Collider {
        let mut size = || dice.pick(&[0.5, 4.0, 10.0, 30.0]).unwrap_or(4.0);
        let (a, b) = (size(), size());
        let collider = match dice.below(4) {
            0 => d2::Collider::circle(a),
            1 => d2::Collider::rect(vec2(a, b)),
            2 => d2::Collider::capsule(a + b, a / 2.0),
            _ => d2::Collider::polygon(&[vec2(-a, -b), vec2(a, -b), vec2(0.0, b)]),
        };
        if dice.one_in(5) { collider.sensor() } else { collider }
    }

    fn shape_3d(dice: &mut Dice) -> d3::Collider {
        let mut size = || dice.pick(&[0.05, 0.5, 1.0, 3.0]).unwrap_or(0.5);
        let (a, b, c) = (size(), size(), size());
        let collider = match dice.below(3) {
            0 => d3::Collider::sphere(a),
            1 => d3::Collider::cuboid(vec3(a, b, c)),
            _ => d3::Collider::capsule(a + b, a / 2.0),
        };
        if dice.one_in(5) { collider.sensor() } else { collider }
    }

    /// Everything marked, in the order of the marks.
    fn marked(world: &mut World) -> Vec<(u64, Entity)> {
        let mut all = Vec::new();
        let mut query = world.query::<(Entity, &Mark)>().include_disabled();
        query.for_each(|(e, m)| all.push((m.0, e)));
        all.sort_unstable();
        all
    }

    /// Everything marked: where it is, how fast, what it hangs off, whether
    /// it is off.
    pub fn picture(world: &mut World) -> Vec<String> {
        let all = marked(world);
        let one = |&(mark, e): &(u64, Entity)| {
            let up = world.parent(e).map(|p| world.get::<Mark>(p).map(|m| m.0));
            let flat = (world.get::<d2::Transform>(e), world.get::<d2::Velocity>(e));
            let solid = (world.get::<d3::Transform>(e), world.get::<d3::Velocity>(e));
            let off = (world.is_hidden(e), world.is_disabled(e));
            format!("{mark} {off:?} under {up:?} {flat:?} {solid:?}")
        };
        all.iter().map(one).collect()
    }

    /// The first line that isn't the same.
    pub fn difference(a: &[String], b: &[String]) -> Option<String> {
        if a.len() != b.len() {
            return Some(format!("{} things and {}", a.len(), b.len()));
        }
        a.iter()
            .zip(b)
            .find(|(a, b)| a != b)
            .map(|(a, b)| format!("{a}\n  and {b}"))
    }

    /// Takes everything there is to do.
    pub const ALL: usize = 30;
    /// Not what is of this run only: the origin and the speed.
    pub const SAVED: usize = 28;
    /// Nor prefabs, whose files a tick would read.
    pub const IN_A_TICK: usize = 26;

    /// One random thing of the first `kinds`, the same for the same `seed`
    /// in the same world.
    pub fn act(ctx: &mut Ctx, seed: u64, kinds: usize) -> String {
        if seed == 0 {
            return "nothing".into();
        }
        let dice = &mut Dice(seed);
        let mut all = marked(&mut ctx.world);
        all.drain(..2.min(all.len()));
        if all.len() > 60 {
            let (mark, e) = all[0];
            ctx.world.despawn_recursive(e);
            return format!("too many: despawn {mark}");
        }
        let some = dice.pick(&all);
        let mark = |ctx: &mut Ctx| {
            let next = ctx.world.resource_mut::<Next>();
            next.0 += 1;
            Mark(next.0 - 1)
        };
        let flat = d2::Transform::at(vec2(dice.range(-300.0, 300.0), dice.range(-300.0, 250.0)));
        let solid = d3::Transform::at(vec3(dice.range(-8.0, 8.0), dice.range(0.0, 8.0), dice.range(-8.0, 8.0)));
        match dice.below(kinds) {
            0..=3 => {
                let body = match dice.below(5) {
                    0 => d2::RigidBody::fixed(),
                    1 => d2::RigidBody::kinematic(),
                    _ => d2::RigidBody::dynamic(),
                };
                let mark = mark(ctx);
                let speed = d2::Velocity {
                    linear: vec2(dice.range(-200.0, 200.0), 0.0),
                    ..Default::default()
                };
                ctx.world.spawn((mark, flat, body, shape_2d(dice), speed));
                format!("{} is a 2D body, {:?}", mark.0, body.kind)
            }
            4..=7 => {
                let body = match dice.below(5) {
                    0 => d3::RigidBody::fixed(),
                    1 => d3::RigidBody::kinematic(),
                    _ => d3::RigidBody::dynamic(),
                };
                let mark = mark(ctx);
                let speed = d3::Velocity {
                    linear: vec3(dice.range(-9.0, 9.0), 0.0, 0.0),
                    ..Default::default()
                };
                ctx.world.spawn((mark, solid, body, shape_3d(dice), speed));
                format!("{} is a 3D body, {:?}", mark.0, body.kind)
            }
            8 | 9 => {
                let mark = mark(ctx);
                if dice.one_in(2) {
                    ctx.world.spawn((mark, flat));
                } else {
                    ctx.world.spawn((mark, solid));
                }
                format!("{} is a place", mark.0)
            }
            10 | 11 => {
                let bodies: Vec<(u64, Entity)> = all
                    .iter()
                    .copied()
                    .filter(|(_, e)| ctx.world.has::<d3::RigidBody>(*e))
                    .collect();
                let (Some(a), Some(b)) = (dice.pick(&bodies), dice.pick(&bodies)) else {
                    return "nothing".into();
                };
                if a == b {
                    return "nothing".into();
                }
                let joint = match dice.below(4) {
                    0 => d3::Joint::fixed(a.1, b.1),
                    1 => d3::Joint::spherical(a.1, b.1),
                    2 => d3::Joint::revolute(a.1, b.1),
                    _ => d3::Joint::prismatic(a.1, b.1),
                };
                let mark = mark(ctx);
                ctx.world.spawn((mark, joint));
                format!("{} joins {} and {}, {:?}", mark.0, a.0, b.0, joint.axes)
            }
            12..=14 => {
                let Some((mark, e)) = some else { return "nothing".into() };
                let how = dice.below(3);
                match how {
                    0 => drop(ctx.world.despawn_recursive(e)),
                    1 => drop(ctx.world.despawn(e)),
                    _ => ctx.commands.despawn(e),
                }
                format!("despawn {mark}{}", [" with all under it", "", " by command"][how])
            }
            15..=17 => {
                let (Some(child), Some(parent)) = (some, dice.pick(&all)) else {
                    return "nothing".into();
                };
                let done = ctx.world.set_parent(child.1, parent.1).is_ok();
                format!("{} under {}: {done}", child.0, parent.0)
            }
            18 => {
                let Some((mark, e)) = some else { return "nothing".into() };
                ctx.world.remove_parent(e);
                format!("{mark} off its parent")
            }
            19 | 20 => {
                let Some((mark, e)) = some else { return "nothing".into() };
                let on = dice.one_in(2);
                let hide = dice.one_in(2);
                if hide {
                    ctx.world.set_hidden(e, on);
                } else {
                    ctx.world.set_disabled(e, on);
                }
                format!("{mark} {} {on}", if hide { "hidden" } else { "disabled" })
            }
            21 => {
                let Some((mark, e)) = some else { return "nothing".into() };
                if ctx.world.has::<d2::Transform>(e) {
                    if ctx.world.remove::<d2::Collider>(e).is_none() {
                        let shape = shape_2d(dice);
                        ctx.world.insert(e, shape);
                    }
                } else if ctx.world.has::<d3::Transform>(e) && ctx.world.remove::<d3::Collider>(e).is_none() {
                    let shape = shape_3d(dice);
                    ctx.world.insert(e, shape);
                }
                format!("{mark} loses or gets a collider")
            }
            22 => {
                let Some((mark, e)) = some else { return "nothing".into() };
                if ctx.world.has::<d2::Transform>(e) {
                    if ctx.world.remove::<d2::RigidBody>(e).is_none() {
                        ctx.world.insert(e, d2::RigidBody::dynamic());
                    }
                } else if ctx.world.has::<d3::Transform>(e) && ctx.world.remove::<d3::RigidBody>(e).is_none() {
                    ctx.world.insert(e, d3::RigidBody::dynamic());
                }
                format!("{mark} loses or gets a body")
            }
            23 | 24 => {
                let Some((mark, e)) = some else { return "nothing".into() };
                if let Some(t) = ctx.world.get_mut::<d2::Transform>(e) {
                    *t = flat;
                }
                if let Some(t) = ctx.world.get_mut::<d3::Transform>(e) {
                    *t = solid;
                }
                format!("{mark} jumps")
            }
            25 => {
                let Some((mark, e)) = some else { return "nothing".into() };
                let size = dice.pick(&[1.0, 0.5, 2.0, -1.0, 0.0]).unwrap_or(1.0);
                if let Some(t) = ctx.world.get_mut::<d2::Transform>(e) {
                    t.scale = vec2(size, 1.0);
                }
                if let Some(t) = ctx.world.get_mut::<d3::Transform>(e) {
                    t.scale = vec3(size, 1.0, 1.0);
                }
                format!("{mark} is {size} wide")
            }
            26 | 27 => {
                let made = ctx.spawn_prefab("prefabs/cart.json", flat.position);
                let Ok(root) = made else {
                    return format!("no prefab: {made:?}");
                };
                let mark = mark(ctx);
                ctx.world.insert(root, mark);
                format!("{} is a cart", mark.0)
            }
            28 => {
                let by = vec3(dice.range(-3000.0, 3000.0).round(), 0.0, 64.0);
                ponko::origin::shift(ctx, by);
                format!("the origin moves by {by}")
            }
            _ => {
                let speed = dice.pick(&[1.0, 0.1, 3.0]).unwrap_or(1.0);
                ctx.time.set_speed(speed);
                format!("speed {speed}")
            }
        }
    }

    /// What holds at the start of every tick.
    fn rules(ctx: &mut Ctx) -> Result<(), String> {
        let world = &mut ctx.world;
        let mut wrong = None;
        let mut say = |text: String| {
            wrong.get_or_insert(text);
        };
        world
            .query::<(Entity, &d2::Transform)>()
            .include_disabled()
            .for_each(|(e, t)| {
                if !t.position.is_finite() || !t.rotation.is_finite() || !t.scale.is_finite() {
                    say(format!("{e:?} is at {t:?}"));
                }
            });
        world
            .query::<(Entity, &d3::Transform)>()
            .include_disabled()
            .for_each(|(e, t)| {
                if !t.position.is_finite() || !t.rotation.is_finite() || !t.scale.is_finite() {
                    say(format!("{e:?} is at {t:?}"));
                }
            });
        let mut links = Vec::new();
        world
            .query::<(Entity, &Attached)>()
            .include_disabled()
            .for_each(|(e, a)| links.push((e, a.to)));
        world
            .query::<(Entity, &Attached3D)>()
            .include_disabled()
            .for_each(|(e, a)| links.push((e, a.to)));
        for (e, to) in links {
            if !world.is_alive(to) {
                say(format!("{e:?} {:?} outlived its parent", world.get::<Mark>(e).copied()));
            } else if !world.children(to).any(|c| c == e) {
                say(format!("{e:?} isn't among the children of its parent {to:?}"));
            }
        }
        // The bodies are those of the entities, no more and no less.
        let mut there = BTreeSet::new();
        let mut out = Vec::new();
        let all = d2::QueryFilter::default().with_sensors();
        ctx.physics
            .overlap_box(Vec2::ZERO, Vec2::splat(1e7), 0.0, all, &mut out);
        there.extend(out.iter().map(|e| (2, *e)));
        let all = d3::QueryFilter::default().with_sensors();
        ctx.physics3d
            .overlap_box(Vec3::ZERO, Vec3::splat(1e6), Quat::IDENTITY, all, &mut out);
        there.extend(out.iter().map(|e| (3, *e)));
        for (kind, e) in &there {
            let has = match kind {
                2 => world.has::<d2::Collider>(*e),
                _ => world.has::<d3::Collider>(*e),
            };
            if !world.is_alive(*e) {
                say(format!("a {kind}D body of {e:?} is there, which is gone"));
            } else if !has || world.is_disabled(*e) {
                say(format!(
                    "a {kind}D body of {e:?} is there, which has no collider or is disabled"
                ));
            }
        }
        let bodies = world.query::<(&d2::Collider, &d2::RigidBody, &d2::Transform)>().count();
        if ctx.physics.body_count() < bodies {
            say(format!("{} 2D bodies for {bodies} entities", ctx.physics.body_count()));
        }
        let bodies = world.query::<(&d3::Collider, &d3::RigidBody, &d3::Transform)>().count();
        if ctx.physics3d.body_count() < bodies {
            say(format!(
                "{} 3D bodies for {bodies} entities",
                ctx.physics3d.body_count()
            ));
        }
        wrong.map_or(Ok(()), Err)
    }

    pub fn game(hz: u32) -> Game {
        Game::new("random", 320, 240)
            .seed(5)
            .fixed_hz(hz)
            .physics(vec2(0.0, 400.0))
            .physics3d(vec3(0.0, -9.81, 0.0))
            .sim_system(ponko::systems::follow_attachments)
    }

    fn play(seed: u64, steps: &[u64]) -> Result<(), String> {
        let hz = [30, 60, 240][(seed % 3) as usize];
        let steps = steps.to_vec();
        let ticks = steps.len() as u64 * 4;
        let out = Rc::new(RefCell::new(Ok(())));
        let log = out.clone();
        game(hz)
            .sim_system(move |ctx: &mut Ctx| {
                let tick = ctx.time.sim_tick();
                let result = &mut *log.borrow_mut();
                // What hung off something despawned goes at the next update.
                if tick % 4 >= 2 && result.is_ok() {
                    *result = rules(ctx).map_err(|e| format!("{e} (tick {tick}, {hz} Hz)"));
                }
                if result.is_err() {
                    ctx.quit();
                } else if tick.is_multiple_of(4)
                    && let Some(&step) = steps.get((tick / 4) as usize)
                {
                    tell(act(ctx, step, ALL));
                } else if tick == ticks {
                    let all = marked(&mut ctx.world);
                    for (_, e) in &all {
                        ctx.world.despawn_recursive(*e);
                    }
                } else if tick == ticks + 2 {
                    let (flat, solid) = (ctx.physics.body_count(), ctx.physics3d.body_count());
                    let joints = ctx.physics3d.joint_count();
                    if (flat, solid, joints) != (0, 0, 0) {
                        *result = Err(format!(
                            "{flat} 2D bodies, {solid} 3D bodies and {joints} joints of nothing"
                        ));
                    }
                    let left = ctx.world.query::<Entity>().include_disabled().count();
                    if left != 0 {
                        *result = Err(format!("{left} entities are left after all were despawned"));
                    }
                }
            })
            .run_headless_with(ticks + 3, setup);
        out.replace(Ok(()))
    }

    #[test]
    fn random_worlds_keep_their_bodies_and_families() {
        hunt(8, 150, play);
    }
}

/// Worlds saved at some moment and loaded later.
mod saves {
    use super::worlds::{SAVED, act, difference, game, picture, setup};
    use super::{hunt, tell};
    use ponko::prelude::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    fn play(seed: u64, steps: &[u64]) -> Result<(), String> {
        let steps = steps.to_vec();
        let dir = std::env::temp_dir().join(format!("ponko-random-saves-{}-{seed}", std::process::id()));
        // Half before the save; the other half after it, and after each of
        // two loads.
        let half = steps.len() as u64 / 2;
        let out = Rc::new(RefCell::new(Ok(())));
        let log = out.clone();
        let (mut saved, mut course) = (Vec::new(), Vec::new());
        let mut tick = 0;
        game(60)
            .data_dir(&dir)
            .sim_system(move |ctx: &mut Ctx| {
                let result = &mut *log.borrow_mut();
                if result.is_err() {
                    return ctx.quit();
                }
                let (part, at) = (tick / (half + 1), tick % (half + 1));
                tick += 1;
                if at < half {
                    let step = steps.get((at + if part == 0 { 0 } else { half }) as usize);
                    let name = act(ctx, step.copied().unwrap_or(0), SAVED);
                    return if part < 2 {
                        tell(name)
                    };
                }
                let now = picture(&mut ctx.world);
                if part == 0 {
                    saved = now;
                    *result = ctx.save_world("slot").map_err(|e| format!("not saved: {e}"));
                    return tell("save".into());
                }
                if part == 2 {
                    course = now;
                } else if let Some(d) = difference(&course, &now).filter(|_| part == 3) {
                    *result = Err(format!("loaded twice, the same was done, and it isn't the same: {d}"));
                    return;
                }
                if let Err(e) = ctx.load_world("slot") {
                    *result = Err(format!("not loaded: {e}"));
                } else if let Some(d) = difference(&saved, &picture(&mut ctx.world)) {
                    *result = Err(format!("not the world that was saved: {d}"));
                }
            })
            .run_headless_with(4 * (half + 1), setup);
        let _ = std::fs::remove_dir_all(dir);
        out.replace(Ok(()))
    }

    #[test]
    fn random_worlds_come_back_from_a_save() {
        hunt(8, 80, play);
    }
}

/// Games with rollback, over a network that delays, loses and doubles.
mod rollback {
    use super::worlds::{IN_A_TICK, act, difference, game, picture, setup};
    use super::{Dice, hunt, tell};
    use ponko::net::GameRollback;
    use ponko::prelude::*;
    use std::collections::BTreeMap;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::sync::{Arc, Mutex};

    /// What the world looked like at the start of each tick.
    type Course = Arc<Mutex<BTreeMap<u64, Vec<String>>>>;

    #[derive(Clone)]
    struct Plan {
        steps: Vec<u64>,
        players: usize,
        delay: u32,
        latency: usize,
        loss: usize,
        seed: u64,
    }

    impl Plan {
        /// What player `p` does at `tick`: often nothing.
        fn input(&self, p: usize, tick: u64) -> u64 {
            let at = tick as usize * self.players + p;
            self.steps.get(at).copied().filter(|s| s % 3 != 0).unwrap_or(0)
        }

        fn ticks(&self) -> u64 {
            (self.steps.len() / self.players) as u64
        }

        /// The game: offline, every input real and `delay` ticks late.
        fn game(&self) -> Game {
            let plan = self.clone();
            game(60).headless_frames(true).sim_system(move |ctx: &mut Ctx| {
                let tick = ctx.time.sim_tick();
                let inputs = ctx.net.rollback_inputs::<u64>().map(<[u64]>::to_vec);
                let online = inputs.is_some();
                let from = tick.checked_sub(u64::from(plan.delay));
                let real = |p| from.map_or(0, |from| plan.input(p, from));
                for step in inputs.unwrap_or_else(|| (0..plan.players).map(real).collect()) {
                    if step != 0 {
                        let name = act(ctx, step, IN_A_TICK);
                        if !online {
                            tell(format!("tick {tick}: {name}"));
                        }
                    }
                }
            })
        }

        fn peer(&self, me: usize, to: Vec<Sender<Vec<u8>>>, from: Vec<Receiver<Vec<u8>>>) -> (Course, bool) {
            let (course, desync) = (Course::default(), Arc::new(Mutex::new(false)));
            let (seen, bad) = (course.clone(), desync.clone());
            let plan = self.clone();
            let mut dice = Dice(self.seed ^ me as u64);
            let mut waiting: Vec<(usize, Vec<u8>)> = Vec::new();
            let mut frame = 0;
            let session = GameRollback::<u64>::new(self.players, me);
            let mut session = session.input_delay(self.delay).max_prediction(8).checksum_every(1);
            session.set_input(self.input(me, 0));
            self.game()
                .system(move |ctx: &mut Ctx| {
                    let tick = ctx.time.sim_tick();
                    let now = picture(&mut ctx.world);
                    let Some(session) = ctx.net.rollback::<u64>() else {
                        return;
                    };
                    if session.confirmed_frame().is_some_and(|c| c + 1 >= tick) {
                        seen.lock().unwrap().insert(tick, now);
                    }
                    session.set_input(plan.input(me, tick));
                    let packet = session.packet().to_vec();
                    to.iter().for_each(|to| drop(to.send(packet.clone())));
                    // One from each in every frame, so that all are in step.
                    for from in &from {
                        let Ok(packet) = from.recv() else { return };
                        for _ in 0..1 + usize::from(dice.one_in(20)) {
                            if !dice.one_in(plan.loss) {
                                let due = frame + plan.latency + dice.below(4);
                                waiting.push((due, packet.clone()));
                            }
                        }
                    }
                    frame += 1;
                    waiting.retain(|(due, packet)| {
                        if *due <= frame {
                            session.receive(packet);
                        }
                        *due > frame
                    });
                    *bad.lock().unwrap() |= session.desync().is_some();
                })
                .run_headless_with(self.ticks() + 40, move |ctx| {
                    setup(ctx);
                    ctx.net.start_rollback(session);
                });
            let desync = *desync.lock().unwrap();
            (course, desync)
        }
    }

    fn play(seed: u64, steps: &[u64]) -> Result<(), String> {
        let mut dice = Dice(seed);
        let plan = Plan {
            steps: steps.to_vec(),
            players: 2 + dice.below(2),
            delay: dice.below(4) as u32,
            latency: 1 + dice.below(5),
            loss: 5 + dice.below(20),
            seed,
        };
        let offline = Course::default();
        let seen = offline.clone();
        plan.game()
            .system(move |ctx: &mut Ctx| {
                let now = picture(&mut ctx.world);
                seen.lock().unwrap().insert(ctx.time.sim_tick(), now);
            })
            .run_headless_with(plan.ticks() + 40, setup);

        let mut to: Vec<Vec<_>> = (0..plan.players).map(|_| Vec::new()).collect();
        let mut from: Vec<Vec<_>> = (0..plan.players).map(|_| Vec::new()).collect();
        for (a, to) in to.iter_mut().enumerate() {
            for b in (0..plan.players).filter(|b| *b != a) {
                let (sender, receiver) = channel();
                to.push(sender);
                from[b].push(receiver);
            }
        }
        let peers = to.into_iter().zip(from).enumerate().map(|(me, (to, from))| {
            let plan = plan.clone();
            std::thread::spawn(move || plan.peer(me, to, from))
        });
        let peers: Vec<_> = peers.collect::<Vec<_>>().into_iter().map(|t| t.join()).collect();
        let offline = offline.lock().unwrap();
        let about = format!(
            "{} players, delay {}, latency {}",
            plan.players, plan.delay, plan.latency
        );
        for (me, peer) in peers.into_iter().enumerate() {
            let (course, desync) = peer.map_err(|_| "a peer panicked".to_string())?;
            for (tick, now) in course.lock().unwrap().iter() {
                if let Some(d) = offline.get(tick).and_then(|then| difference(then, now)) {
                    return Err(format!("not the offline game: {d} (peer {me}, tick {tick}, {about})"));
                }
            }
            if desync {
                return Err(format!(
                    "peers don't agree, though each is like offline (peer {me}, {about})"
                ));
            }
        }
        Ok(())
    }

    #[test]
    fn random_games_with_rollback_are_the_offline_game() {
        hunt(6, 160, play);
    }
}
