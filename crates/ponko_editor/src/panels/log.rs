//! The Log panel: what is wrong with the code, what the game says, and
//! what cargo says.

use eframe::egui::text::LayoutJob;
use eframe::egui::{
    self, Align, Color32, Frame, Label, Layout, Margin, RichText, ScrollArea, Sense, TextFormat, Ui, Vec2,
};

use super::{Panel, PanelDef, Place};
use crate::cargo::Missing;
use crate::editor::Editor;
use crate::log::{Level, Line, Page, Source, plain};
use crate::problems::{self, Fix, Problem};
use crate::theme::{self, Theme, size, space, theme};
use crate::{icons, widgets};

inventory::submit! {
    PanelDef {
        id: "log",
        title: "Log",
        icon: icons::TERMINAL_WINDOW,
        place: Place::Bottom,
        order: 20,
        open_by_default: true,
        make: || Box::new(LogPanel::default()),
    }
}

#[derive(Default)]
struct LogPanel {
    search: String,
    /// Only warnings and errors, or only errors.
    least: Option<Level>,
    /// The rows shown, for a revision of the log and these filters.
    rows: Vec<usize>,
    shown: Option<(u64, Page, String, Option<Level>)>,
}

/// What a click in the panel asks for.
enum Do {
    Open(problems::Place),
    Apply(Fix),
    Copy(String),
    Run(&'static str),
}

impl Panel for LogPanel {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        self.bar(ui, editor);
        let mut wish = None;
        match editor.log.page {
            Page::Problems => problems_page(ui, editor, &mut wish),
            Page::Game => self.game_page(ui, editor, &mut wish),
            Page::Build => self.build_page(ui, editor),
        }
        match wish {
            Some(Do::Open(place)) => editor.open_code(&place),
            Some(Do::Apply(fix)) => editor.apply_fix(&fix),
            Some(Do::Copy(text)) => ui.ctx().copy_text(text),
            Some(Do::Run(command)) => editor.request(crate::editor::Request::Command(command)),
            None => {}
        }
    }
}

impl LogPanel {
    fn bar(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let t = theme(ui);
        widgets::toolbar(ui, |ui| {
            let log = &editor.log;
            let errors = log.count_problems(Level::Error) + usize::from(log.crash.is_some() || log.missing.is_some());
            let warnings = log.count_problems(Level::Warn);
            let mut page = log.page;
            for (which, name) in [
                (Page::Problems, "Problems"),
                (Page::Game, "Game"),
                (Page::Build, "Build"),
            ] {
                let mut job = LayoutJob::default();
                let on = page == which;
                let part = |job: &mut LayoutJob, text: &str, color| {
                    job.append(text, 0.0, TextFormat::simple(theme::medium(size::BODY), color));
                };
                part(&mut job, name, if on { t.text } else { t.text_dim });
                if which == Page::Problems && errors > 0 {
                    part(&mut job, &format!("  {errors}"), t.error);
                } else if which == Page::Problems && warnings > 0 {
                    part(&mut job, &format!("  {warnings}"), t.warn);
                }
                let button = egui::Button::selectable(on, job).min_size(Vec2::new(0.0, space::ROW));
                if ui.add(button).clicked() {
                    page = which;
                }
            }
            editor.log.page = page;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if page == Page::Game && widgets::icon_button(ui, icons::BROOM, false, "Clear").clicked() {
                    editor.log.clear();
                }
                if widgets::icon_button(ui, icons::COPY, false, "Copy everything shown").clicked() {
                    ui.ctx().copy_text(self.text(editor));
                }
                if page == Page::Problems {
                    editor.code_editor_menu(ui);
                    if editor.runner.has_old()
                        && widgets::button(ui, icons::CLOCK_COUNTER_CLOCKWISE, "Play the last version")
                            .on_hover_text("The last one that could be built, without your newest changes to the code")
                            .clicked()
                    {
                        editor.request(crate::editor::Request::Command("play.old"));
                    }
                    return;
                }
                let width = ui.available_width().clamp(60.0, 180.0);
                widgets::search(ui, &mut self.search, "Find", width);
                if page == Page::Game {
                    let on = self.least.is_some();
                    let hint = "Only warnings and errors";
                    if widgets::icon_button(ui, icons::WARNING, on, hint).clicked() {
                        self.least = (!on).then_some(Level::Warn);
                    }
                }
            });
        });
    }

    /// Everything on the page, for the clipboard.
    fn text(&mut self, editor: &Editor) -> String {
        let log = &editor.log;
        if log.page == Page::Problems {
            let crash = log.crash.iter().filter_map(|c| c.panic.as_ref());
            let all: Vec<String> = crash.chain(&log.problems).map(|p| plain(&p.text)).collect();
            return all.join("\n\n");
        }
        self.filter(editor);
        let rows = self.rows.iter();
        let lines: Vec<String> = match log.page {
            Page::Build => rows.filter_map(|&i| Some(plain(log.build().get(i)?))).collect(),
            _ => rows.filter_map(|&i| Some(log.lines().get(i)?.text.clone())).collect(),
        };
        lines.join("\n")
    }

    fn filter(&mut self, editor: &Editor) {
        let log = &editor.log;
        let now = (log.revision(), log.page, self.search.to_lowercase(), self.least);
        if self.shown.as_ref() == Some(&now) {
            return;
        }
        let found = |text: &str| now.2.is_empty() || text.to_lowercase().contains(&now.2);
        self.rows = match log.page {
            Page::Build => {
                let lines = log.build().iter().enumerate();
                lines.filter(|(_, l)| found(&plain(l))).map(|(i, _)| i).collect()
            }
            _ => {
                let fits = |l: &Line| now.3.is_none_or(|least| l.level >= least) && found(&l.text);
                let lines = log.lines().iter().enumerate();
                lines.filter(|(_, l)| fits(l)).map(|(i, _)| i).collect()
            }
        };
        self.shown = Some(now);
    }

    fn game_page(&mut self, ui: &mut Ui, editor: &Editor, wish: &mut Option<Do>) {
        self.filter(editor);
        let log = &editor.log;
        if self.rows.is_empty() {
            let (title, text) = if log.lines().is_empty() {
                (
                    "Nothing to read yet",
                    "What the game prints is shown here, also after it has ended.",
                )
            } else {
                ("Nothing like that", "No line fits the search.")
            };
            widgets::empty(ui, icons::TERMINAL_WINDOW, title, text, |_| {});
            return;
        }
        let several = log.lines().iter().any(|l| matches!(l.source, Source::Game(p) if p > 0));
        let t = theme(ui);
        rows(ui, self.rows.len(), |ui, i| {
            let Some(line) = self.rows.get(i).and_then(|&i| log.lines().get(i)) else {
                return;
            };
            let color = match (line.level, line.source) {
                (Level::Error, _) => t.error,
                (Level::Warn, _) => t.warn,
                (Level::Info, Source::Editor) => t.text_dim,
                (Level::Info, Source::Game(_)) => t.text,
            };
            let mut job = LayoutJob::default();
            let mut part = |text: &str, color| {
                job.append(text, 0.0, TextFormat::simple(theme::mono(size::SMALL + 0.5), color));
            };
            part(&format!("{:>8}  ", time(line.time)), t.text_faint);
            if let (true, Source::Game(player)) = (several, line.source) {
                part(&format!("{} ", player + 1), t.accent);
            }
            let text = line.text.replace('\t', "    ");
            match &line.place {
                Some((_, range)) if text == line.text => {
                    part(&text[..range.start], color);
                    part(&text[range.clone()], t.accent);
                    part(&text[range.end..], color);
                }
                _ => part(&text, color),
            }
            if line.count > 1 {
                part(&format!("  × {}", line.count), t.accent);
            }
            let sense = if line.place.is_some() {
                Sense::click()
            } else {
                Sense::hover()
            };
            if row(ui, job, sense, t)
                && let Some((place, _)) = &line.place
            {
                *wish = Some(Do::Open(place.clone()));
            }
        });
    }

    fn build_page(&mut self, ui: &mut Ui, editor: &Editor) {
        self.filter(editor);
        let log = &editor.log;
        if self.rows.is_empty() {
            let text = "What cargo and the compiler print is shown here.";
            widgets::empty(ui, icons::HAMMER, "Nothing to read yet", text, |_| {});
            return;
        }
        let t = theme(ui);
        rows(ui, self.rows.len(), |ui, i| {
            if let Some(line) = self.rows.get(i).and_then(|&i| log.build().get(i)) {
                row(ui, coloured(line, t.text_dim, t), Sense::hover(), t);
            }
        });
    }
}

const ROW: f32 = 19.0;

fn rows(ui: &mut Ui, count: usize, mut add: impl FnMut(&mut Ui, usize)) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let area = ScrollArea::both().auto_shrink(false).stick_to_bottom(true);
    area.show_rows(ui, ROW, count, |ui, range| {
        for i in range {
            add(ui, i);
        }
    });
}

/// One line of text; whether it was clicked.
fn row(ui: &mut Ui, job: LayoutJob, sense: Sense, t: Theme) -> bool {
    let galley = ui.painter().layout_job(job);
    let width = (galley.size().x + 40.0).max(ui.available_width());
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ROW), sense);
    if sense.senses_click() && response.hovered() {
        ui.painter().rect_filled(rect, 0.0, t.hover);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let y = rect.center().y - galley.size().y / 2.0;
    ui.painter().galley(egui::pos2(rect.left() + 12.0, y), galley, t.text);
    sense.senses_click() && response.on_hover_text("Open in your code editor").clicked()
}

/// `1:02.3` since the game started.
fn time(seconds: f32) -> String {
    let minutes = (seconds / 60.0).floor();
    format!("{minutes:.0}:{:04.1}", (seconds - minutes * 60.0).min(59.9))
}

fn problems_page(ui: &mut Ui, editor: &Editor, wish: &mut Option<Do>) {
    let log = &editor.log;
    if let Some(missing) = log.missing {
        return missing_page(ui, missing, wish);
    }
    if log.crash.is_none() && log.problems.is_empty() {
        let text = "Errors in the game's code and crashes are listed here, with the way to the line.";
        widgets::empty(ui, icons::CHECK_CIRCLE, "No problems", text, |_| {});
        return;
    }
    let root = editor.project.as_ref().map(|p| p.root.clone()).unwrap_or_default();
    let place = |problem: &Problem| problem.place.as_ref().map(|p| (p.name(&root), p.clone()));
    let t = theme(ui);
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = space::S;
        ui.add_space(space::S);
        if let Some(crash) = &log.crash {
            let who = if crash.player > 0 {
                format!("Player {}: ", crash.player + 1)
            } else {
                String::new()
            };
            card(ui, t.error, |ui| {
                let title = format!("{who}{}", crash.text);
                head(
                    ui,
                    Level::Error,
                    &title,
                    crash.panic.as_ref().and_then(place),
                    wish,
                    |_, _| {},
                );
                if let Some(panic) = &crash.panic {
                    message(ui, panic, wish);
                }
                ui.add_space(space::S);
                ui.horizontal(|ui| {
                    if widgets::button(ui, icons::PLAY, "Play again").clicked() {
                        *wish = Some(Do::Run("play.start"));
                    }
                    ui.label(
                        RichText::new("The level is as you left it.")
                            .size(size::SMALL)
                            .color(t.text_faint),
                    );
                });
            });
        }
        for (i, problem) in log.problems.iter().enumerate() {
            let color = if problem.level == Level::Error { t.error } else { t.warn };
            card(ui, color, |ui| {
                // The first is mostly the cause; a click opens the others.
                let id = ui.scope_id().with(("problem", i));
                let mut open = ui.data(|d| d.get_temp(id)).unwrap_or(i < 3);
                head(ui, problem.level, &problem.title, place(problem), wish, |ui, wish| {
                    let (icon, hint) = if open {
                        (icons::CARET_DOWN, "Less")
                    } else {
                        (icons::CARET_RIGHT, "More")
                    };
                    if widgets::icon_button(ui, icon, false, hint).clicked() {
                        open = !open;
                        ui.data_mut(|d| d.insert_temp(id, open));
                    }
                    if widgets::icon_button(ui, icons::COPY, false, "Copy").clicked() {
                        *wish = Some(Do::Copy(plain(&problem.text)));
                    }
                });
                if open {
                    message(ui, problem, wish);
                }
            });
        }
    });
}

/// One problem with the colour of its weight at the left.
fn card(ui: &mut Ui, color: Color32, add: impl FnOnce(&mut Ui)) {
    let t = theme(ui);
    let frame = Frame::new().fill(t.raised).corner_radius(space::ROUND);
    let shown = frame
        .inner_margin(Margin::symmetric(12, 8))
        .outer_margin(Margin::symmetric(8, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    let rect = shown.response.rect;
    let bar = egui::Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height()));
    ui.painter().rect_filled(bar, space::ROUND, color);
}

/// What it is and where; `tools` stand at the right.
fn head(
    ui: &mut Ui,
    level: Level,
    title: &str,
    place: Option<(String, problems::Place)>,
    wish: &mut Option<Do>,
    tools: impl FnOnce(&mut Ui, &mut Option<Do>),
) {
    let t = theme(ui);
    let (icon, color) = match level {
        Level::Error => (icons::X_CIRCLE, t.error),
        _ => (icons::WARNING, t.warn),
    };
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            // Room for the tools, however long the title is.
            ui.set_width((ui.available_width() - 64.0).max(80.0));
            ui.horizontal_wrapped(|ui| {
                ui.label(widgets::icon(icon).color(color));
                ui.label(RichText::new(title).font(theme::medium(size::BODY)).color(t.text));
                if let Some((name, place)) = place {
                    let link = RichText::new(name).font(theme::mono(size::SMALL + 0.5)).color(t.accent);
                    if ui.link(link).on_hover_text("Open in your code editor").clicked() {
                        *wish = Some(Do::Open(place));
                    }
                }
            });
        });
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            tools(ui, wish);
        });
    });
}

/// What `text` says beyond the title and the place, which stand above it.
fn beyond<'a>(text: &'a str, title: &str) -> &'a str {
    let mut rest = text;
    for known in [title, "--> "] {
        let (line, more) = rest.split_once('\n').unwrap_or((rest, ""));
        if plain(line).contains(known) {
            rest = more;
        }
    }
    rest
}

/// The message as the compiler or the game wrote it, and what it offers.
fn message(ui: &mut Ui, problem: &Problem, wish: &mut Option<Do>) {
    let t = theme(ui);
    for fix in &problem.fixes {
        ui.horizontal(|ui| {
            if widgets::button(ui, icons::LIGHTBULB, "Apply").clicked() {
                *wish = Some(Do::Apply(fix.clone()));
            }
            ui.label(RichText::new(&fix.label).size(size::SMALL).color(t.text_dim));
        });
    }
    let text = beyond(&problem.text, &problem.title);
    if !text.is_empty() {
        ScrollArea::horizontal().id_salt(&problem.text).show(ui, |ui| {
            ui.add(Label::new(coloured(text, t.text_dim, t)).extend());
        });
    }
}

/// What to install, with the command for this system.
fn missing_page(ui: &mut Ui, missing: Missing, wish: &mut Option<Do>) {
    let (title, text, command) = match missing {
        Missing::Rust if cfg!(windows) => (
            "Games are built with Rust, which isn't installed yet",
            "Install it with this command, or from rustup.rs. It asks for the Visual Studio C++ build tools too.",
            "winget install Rustlang.Rustup",
        ),
        Missing::Rust => (
            "Games are built with Rust, which isn't installed yet",
            "Run this in a terminal. It takes a few minutes and needs no administrator.",
            "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh",
        ),
        Missing::Linker if cfg!(windows) => (
            "Rust needs the C++ build tools to make programs",
            "Install them with this command, then restart the editor.",
            "winget install Microsoft.VisualStudio.2022.BuildTools --override \"--add Microsoft.VisualStudio.Workload.VCTools\"",
        ),
        Missing::Linker if cfg!(target_os = "macos") => (
            "Rust needs Apple's command line tools to make programs",
            "Run this in a terminal and say yes in the window that opens.",
            "xcode-select --install",
        ),
        Missing::Linker => (
            "Rust needs a C compiler to make programs",
            "On Debian and Ubuntu run this in a terminal. Elsewhere install gcc or clang.",
            "sudo apt install build-essential libasound2-dev libudev-dev pkg-config",
        ),
    };
    let t = theme(ui);
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.add_space(space::S);
        card(ui, t.accent, |ui| {
            ui.label(RichText::new(title).font(theme::medium(size::BODY)).color(t.text));
            ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
            ui.add_space(space::S);
            ui.horizontal_wrapped(|ui| {
                let command = RichText::new(command).font(theme::mono(size::SMALL + 0.5));
                ui.add(Label::new(command.color(t.text)).selectable(true).wrap());
            });
            ui.add_space(space::S);
            ui.horizontal(|ui| {
                if widgets::button(ui, icons::COPY, "Copy the command").clicked() {
                    *wish = Some(Do::Copy(command.to_string()));
                }
                if widgets::button(ui, icons::ARROW_CLOCKWISE, "It is installed, go on").clicked() {
                    *wish = Some(Do::Run("play.build"));
                }
            });
        });
    });
}

/// Text with the colours a terminal would show.
fn coloured(text: &str, usual: Color32, t: Theme) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut color = usual;
    let mut rest = text;
    let mut add = |text: &str, color| {
        if !text.is_empty() {
            let text = text.replace('\t', "    ").replace('\r', "");
            job.append(&text, 0.0, TextFormat::simple(theme::mono(size::SMALL + 0.5), color));
        }
    };
    while let Some((before, code)) = rest.split_once("\u{1b}[") {
        add(before, color);
        let Some(end) = code.find(|c: char| c.is_ascii_alphabetic()) else {
            rest = "";
            break;
        };
        if code[end..].starts_with('m') {
            let numbers: Vec<u8> = code[..end].split(';').filter_map(|n| n.parse().ok()).collect();
            // `38;5;9` is colour 9 of the long list: the bright red.
            color = match numbers.as_slice() {
                [38, 5, 9] | [31 | 91] => t.error,
                [38, 5, 10] | [32 | 92] => t.ok,
                [38, 5, 11] | [33 | 93] => t.warn,
                [38, 5, 12 | 14] | [34 | 36 | 94 | 96] => t.kind_2d,
                [1] => {
                    if color == usual {
                        t.text
                    } else {
                        color
                    }
                }
                _ => usual,
            };
        }
        rest = &code[end + 1..];
    }
    add(rest, color);
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_doesnt_repeat_its_title_and_place() {
        let text = "\u{1b}[91merror[E0308]\u{1b}[0m: mismatched types\n  --> src/lib.rs:9:2\n   |\n 9 | x";
        assert_eq!(beyond(text, "mismatched types"), "   |\n 9 | x");
        assert_eq!(beyond("could not find it", "could not find it"), "");
        assert_eq!(beyond("a\nb", "c"), "a\nb");
    }
}
