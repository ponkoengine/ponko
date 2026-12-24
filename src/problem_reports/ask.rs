//! What the player sees: the question, and the finished file.

use glam::vec2;

use super::{Moment, Parts, ProblemReport, WORDS};
use crate::ctx::Ctx;
use crate::text::TextAlign;
use crate::texture::Texture;
use crate::ui::{UiId, UiLayout};

/// The dialogs' edge.
const PADDING: f32 = 16.0;
/// The title, the text field, two lines, four switches and the buttons.
const ROWS: f32 = 34.0 + 40.0 + 2.0 * 24.0 + 4.0 * 26.0 + 40.0;

/// "What went wrong?"
pub(super) struct Question {
    root: UiId,
    /// The small picture above the words.
    shown: Option<Texture>,
    words: UiId,
    picture: UiId,
    world: UiId,
    input: UiId,
    log: UiId,
    make: UiId,
    cancel: UiId,
}

pub(super) enum Answer {
    NotYet,
    Never,
    Report(String, Parts),
}

/// A dialog's root, at most `width` by `height`.
fn dialog(ctx: &mut Ctx, width: f32, height: f32, gap: f32) -> UiId {
    let size = vec2(width, height).min(ctx.window_size() - vec2(16.0, 16.0));
    let layout = UiLayout::centered(size.x, size.y).padding(PADDING).gap(gap);
    let background = ctx.ui.theme().panel;
    ctx.ui
        .root()
        .layout(layout)
        .background(background)
        .inside_safe_area()
        .id()
}

impl Question {
    pub(super) fn open(ctx: &mut Ctx, moment: &Moment) -> Self {
        let shown = moment.picture.as_deref().and_then(|png| {
            let image = image::load_from_memory(png).ok()?.into_rgba8();
            Some((
                ctx.gfx.make_texture(image.width(), image.height(), &image),
                image.width() as f32 / image.height() as f32,
            ))
        });
        // What the picture gets: what the rows leave of the window.
        let insets = ctx.window.safe_insets();
        let high = ctx.window_size().y - insets.top - insets.bottom - 16.0;
        let gap = if high < 400.0 { 4.0 } else { 10.0 };
        let rows = 2.0 * PADDING + ROWS + 8.0 * gap;
        let room = (high - rows - gap).clamp(0.0, 220.0);
        let with_picture = shown.is_some() && room > 60.0;
        let root = dialog(ctx, 620.0, if with_picture { rows + gap + room } else { rows }, gap);
        let ui = &mut ctx.ui;
        ui.title(root, "What went wrong?").layout(UiLayout::row(34.0));
        if let Some((texture, wide)) = shown
            && with_picture
        {
            ui.image(root, texture).layout(UiLayout::fixed(room * wide, room));
        }
        let words = ui
            .text_input(root)
            .layout(UiLayout::row(40.0))
            .placeholder("I was ... and then ...")
            .max_length(WORDS)
            .name("ponko.report.words")
            .focused()
            .id();
        ui.label(
            root,
            "This makes a file you can pass on. Nothing is sent by itself. In the file:",
        )
        .layout(UiLayout::row(24.0));
        let mut part = |name: &str, text: &str, there: bool| {
            ui.toggle(root, text)
                .layout(UiLayout::row(26.0))
                .value(if there { 1.0 } else { 0.0 })
                .enabled(there)
                .name(format!("ponko.report.{name}"))
                .id()
        };
        let picture = part("picture", "This picture", moment.picture.is_some());
        let world = part("world", "The game as it is now", moment.world.is_ok());
        let input = part(
            "input",
            "The last keys and buttons, without typed text",
            moment.input.is_some(),
        );
        let log = part("log", "What the game noted down", moment.log.is_some());
        ui.label(root, "And the game's version, your system and your graphics card.")
            .layout(UiLayout::row(24.0));
        let row = ui.panel(root).layout(UiLayout::row(40.0).gap(10.0)).id();
        let cancel = button(ctx, row, "Cancel", "cancel");
        let make = button(ctx, row, "Make the file", "make");
        ctx.ui.push_modal(root);
        Self {
            root,
            shown: shown.map(|(texture, _)| texture),
            words,
            picture,
            world,
            input,
            log,
            make,
            cancel,
        }
    }

    pub(super) fn answer(&self, ctx: &mut Ctx) -> Answer {
        let ui = &mut ctx.ui;
        // Gone: closed with Escape or B, or by the game.
        if ui.clicked(self.cancel) || !ui.is_screen(self.root) {
            return Answer::Never;
        }
        if !ui.clicked(self.make) {
            return Answer::NotYet;
        }
        let on = |id| ui.value(id).is_some_and(|v| v > 0.5);
        let parts = Parts {
            picture: on(self.picture),
            world: on(self.world),
            input: on(self.input),
            log: on(self.log),
        };
        Answer::Report(ui.text(self.words).unwrap_or_default().trim().to_string(), parts)
    }

    pub(super) fn close(&self, ctx: &mut Ctx) {
        ctx.ui.remove(self.root);
        if let Some(texture) = self.shown {
            ctx.gfx.free_made_texture(texture);
        }
    }
}

fn button(ctx: &mut Ctx, row: UiId, text: &str, name: &str) -> UiId {
    let button = ctx.ui.button(row, text).layout(UiLayout::column(0.0).grow(1.0));
    button
        .align(TextAlign::Center)
        .name(format!("ponko.report.{name}"))
        .id()
}

/// "The file is made."
pub(super) struct Finished {
    root: UiId,
    show: Option<UiId>,
    send: Option<UiId>,
    back: UiId,
}

impl Finished {
    pub(super) fn open(ctx: &mut Ctx, report: &ProblemReport, send: Option<&str>) -> Self {
        let root = dialog(ctx, 620.0, 2.0 * PADDING + 34.0 + 28.0 + 40.0 + 2.0 * 10.0, 10.0);
        let (title, about) = if report.path.is_some() {
            ("The file is made", report.name.as_str())
        } else if cfg!(target_arch = "wasm32") {
            ("The file is among your downloads", report.name.as_str())
        } else {
            (
                "The file can't be saved",
                "The game has no folder of its own, or it is full.",
            )
        };
        ctx.ui.title(root, title).layout(UiLayout::row(34.0));
        ctx.ui.label(root, about).layout(UiLayout::row(28.0)).label_fit(9.0);
        let row = ctx.ui.panel(root).layout(UiLayout::row(40.0).gap(10.0)).id();
        let show = (report.path.is_some() && cfg!(any(windows, target_os = "macos", target_os = "linux")))
            .then(|| button(ctx, row, "Show it", "show"));
        let send = send.map(|label| button(ctx, row, label, "send"));
        let back = button(ctx, row, "Back to the game", "back");
        ctx.ui.push_modal(root);
        ctx.ui.set_focus(back);
        Self { root, show, send, back }
    }

    /// Whether the player pressed the game's own button, which works once.
    pub(super) fn send(&self, ctx: &mut Ctx) -> bool {
        let pressed = self.send.is_some_and(|send| ctx.ui.clicked(send));
        if let Some(send) = self.send.filter(|_| pressed) {
            ctx.ui.set_enabled(send, false);
        }
        pressed
    }

    pub(super) fn over(&self, ctx: &mut Ctx, report: &ProblemReport) -> bool {
        if self.show.is_some_and(|show| ctx.ui.clicked(show))
            && let Some(path) = report.path()
        {
            show_in_folder(path);
        }
        ctx.ui.clicked(self.back) || !ctx.ui.is_screen(self.root)
    }

    pub(super) fn close(&self, ctx: &mut Ctx) {
        ctx.ui.remove(self.root);
    }
}

fn show_in_folder(path: &std::path::Path) {
    let mut command = if cfg!(target_os = "macos") {
        let mut open = std::process::Command::new("open");
        open.arg("-R").arg(path);
        open
    } else {
        let mut open = std::process::Command::new(if cfg!(windows) { "explorer" } else { "xdg-open" });
        open.arg(path.parent().unwrap_or(path));
        open
    };
    match command.spawn() {
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(e) => ponko_base::say!(Warn, "can't show {}: {e}", path.display()),
    }
}
