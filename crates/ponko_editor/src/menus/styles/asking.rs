//! What is asked before a style is made, renamed or taken away: its name,
//! and what becomes of all that has it.

use eframe::egui::{self, Button, Key, RichText, TextEdit, Ui, vec2};
use serde_json::Value;

use super::look::{self, title};
use super::{count, said_elsewhere, uses};
use crate::editor::Editor;
use crate::fields::pick;
use crate::menus::tree;
use crate::panels::sections::note;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

/// A question about a style, or about a colour with a name.
pub enum Asking {
    /// What a new style is called. It is made of a node of a menu, or it is
    /// a change of another.
    New {
        /// The theme it comes into; without one, a file is made for it.
        theme: Option<String>,
        file: String,
        name: String,
        node: Option<(String, tree::Path)>,
        base: Option<String>,
        began: bool,
    },
    Rename {
        theme: String,
        from: String,
        name: String,
        said: Vec<String>,
        /// It is a colour.
        color: bool,
        began: bool,
    },
    Delete {
        theme: String,
        name: String,
        /// What has it gets this one.
        instead: Option<String>,
        said: Vec<String>,
        color: bool,
    },
}

impl Asking {
    /// For a new style; `node` is the menu and the node that it is made of.
    pub fn new(theme: Option<String>, node: Option<(String, tree::Path)>, name: &str, base: Option<String>) -> Self {
        Self::New {
            theme,
            file: "ui/main.theme.json".into(),
            name: name.into(),
            node,
            base,
            began: false,
        }
    }

    pub fn rename(editor: &Editor, theme: &str, from: &str, color: bool) -> Self {
        Self::Rename {
            theme: theme.into(),
            from: from.into(),
            name: from.into(),
            said: editor
                .project
                .as_ref()
                .map_or_else(Vec::new, |p| said_elsewhere(p, from)),
            color,
            began: false,
        }
    }

    pub fn delete(editor: &mut Editor, theme: &str, name: &str, color: bool) -> Self {
        let json = super::json(editor, theme);
        let base = json["styles"][name]["based_on"].as_str();
        Self::Delete {
            theme: theme.into(),
            name: name.into(),
            instead: base.filter(|base| !look::is_widget(base)).map(str::to_string),
            said: editor
                .project
                .as_ref()
                .map_or_else(Vec::new, |p| said_elsewhere(p, name)),
            color,
        }
    }
}

/// Whether the window stays, or what was answered.
enum Answer {
    Stay,
    Close,
    Yes,
}

/// Shows the question there is, over the window.
pub fn ask(ctx: &egui::Context, editor: &mut Editor) {
    let Some(mut asking) = editor.menus.styles.asking.take() else {
        return;
    };
    let mut answer = Answer::Stay;
    let closes = widgets::modal(ctx, "a style", 420.0, |ui| {
        ui.spacing_mut().item_spacing.y = space::M;
        answer = match &mut asking {
            Asking::New { .. } => new(ui, editor, &mut asking),
            Asking::Rename { .. } => rename(ui, editor, &mut asking),
            Asking::Delete { .. } => delete(ui, editor, &mut asking),
        };
    });
    match answer {
        Answer::Yes => carry_out(editor, asking),
        Answer::Stay if !closes => editor.menus.styles.asking = Some(asking),
        _ => {}
    }
}

fn carry_out(editor: &mut Editor, asking: Asking) {
    match asking {
        Asking::New {
            theme,
            file,
            name,
            node,
            base,
            ..
        } => {
            let name = tree::name_of_text(&name);
            let theme = theme.unwrap_or(file);
            let there = editor.project.as_ref().is_some_and(|p| p.file(&theme).exists());
            if !there && !super::make_theme(editor, &theme) {
                return;
            }
            match node {
                Some((menu, path)) => super::put_into(editor, &menu, &path, &name),
                None => {
                    let label = format!("Add the Style {}", title(&name));
                    super::change(editor, &theme, &label, None, |json| {
                        look::set(json, &name, "", "based_on", base.map(Value::from));
                    });
                    super::state(editor, &theme).pick(Some(name));
                }
            }
        }
        Asking::Rename {
            theme,
            from,
            name,
            color,
            ..
        } => {
            let to = tree::name_of_text(&name);
            if to == from {
            } else if color {
                super::rename_color(editor, &theme, &from, Some(&to));
            } else {
                super::rename(editor, &theme, &from, &to);
            }
        }
        Asking::Delete {
            theme,
            name,
            instead,
            color,
            ..
        } => {
            if color {
                super::rename_color(editor, &theme, &name, None);
            } else {
                super::delete(editor, &theme, &name, instead.as_deref());
            }
        }
    }
}

fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::semibold(size::TITLE)));
}

fn dim(ui: &mut Ui, text: &str) {
    let color = theme(ui).text_dim;
    ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
}

/// A line to type in, which has the keys at first; whether Return was
/// pressed.
fn line(ui: &mut Ui, text: &mut String, began: &mut bool, hint: &str) -> bool {
    let edit = TextEdit::singleline(text)
        .hint_text(hint)
        .font(theme::regular(size::BODY))
        .margin(egui::Margin::symmetric(8, 5))
        .desired_width(ui.available_width());
    let edit = ui.add(edit);
    if !std::mem::replace(began, true) {
        widgets::go_to(ui, &edit, text);
    }
    edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

fn buttons(ui: &mut Ui, yes: &str, can: bool, by_key: bool) -> Answer {
    let mut answer = if by_key && can { Answer::Yes } else { Answer::Stay };
    ui.add_space(space::S);
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled_ui(can, |ui| widgets::main_button(ui, "", yes))
                .inner
                .clicked()
            {
                answer = Answer::Yes;
            }
            if ui
                .add(Button::new("Cancel").min_size(vec2(0.0, space::ROW + 4.0)))
                .clicked()
            {
                answer = Answer::Close;
            }
        });
    });
    answer
}

/// Why a style or a colour can't be called `name`.
fn trouble(json: &Value, name: &str, color: bool) -> Option<String> {
    let name = tree::name_of_text(name);
    if name.is_empty() {
        return Some(String::new());
    }
    if color {
        let taken = json["colors"].get(&name).is_some() || crate::menus::preview::WORDS.contains(&name.as_str());
        return taken.then(|| format!("There is a colour \u{201c}{name}\u{201d} already."));
    }
    let taken = json["styles"].get(&name).is_some() || look::ALWAYS.contains(&name.as_str());
    if taken {
        return Some(format!("There is a style \u{201c}{name}\u{201d} already."));
    }
    look::is_widget(&name).then(|| {
        format!(
            "\u{201c}{name}\u{201d} would be the look of every {}.",
            look::title(&name).to_lowercase()
        )
    })
}

fn said_by(ui: &mut Ui, said: &[String], name: &str, what: &str) {
    if said.is_empty() {
        return;
    }
    let files = match said {
        [one] => one.clone(),
        [one, rest @ ..] => format!("{one} and {} more", rest.len()),
        [] => String::new(),
    };
    let text = format!("\u{201c}{name}\u{201d} is also said in {files}. {what}");
    note(ui, icons::WARNING, theme(ui).warn, &text);
}

fn new(ui: &mut Ui, editor: &mut Editor, asking: &mut Asking) -> Answer {
    let Asking::New {
        theme: of,
        file,
        name,
        node,
        began,
        ..
    } = asking
    else {
        return Answer::Close;
    };
    heading(ui, "New Style");
    if node.is_some() {
        dim(
            ui,
            "It gets the look of this thing, and everything else can have it with one word.",
        );
    }
    let json = of.as_ref().map(|of| super::json(editor, of)).unwrap_or_default();
    let mut entered = line(ui, name, began, "danger, card, tab\u{2026}");
    let mut wrong = trouble(&json, name, false);
    if of.is_none() {
        dim(
            ui,
            "Styles are in a theme file, and there is none yet. It is made here:",
        );
        let mut there = true;
        entered |= line(ui, file, &mut there, "ui/main.theme.json");
        let inside = !file.starts_with('/') && !file.contains("..") && !file.contains('\\');
        if !file.ends_with(".json") || !inside {
            wrong = Some("It has to end with .json and be in the assets folder.".into());
        }
    }
    if let Some(why) = wrong.as_ref().filter(|why| !why.is_empty()) {
        note(ui, icons::WARNING, theme(ui).warn, why);
    }
    buttons(ui, "Make It", wrong.is_none(), entered)
}

fn rename(ui: &mut Ui, editor: &mut Editor, asking: &mut Asking) -> Answer {
    let Asking::Rename {
        theme: of,
        from,
        name,
        said,
        color,
        began,
    } = asking
    else {
        return Answer::Close;
    };
    heading(ui, if *color { "Rename a Colour" } else { "Rename a Style" });
    let entered = line(ui, name, began, "");
    let json = super::json(editor, of);
    let same = tree::name_of_text(name) == *from;
    let wrong = trouble(&json, name, *color).filter(|_| !same);
    if let Some(why) = wrong.as_ref().filter(|why| !why.is_empty()) {
        note(ui, icons::WARNING, theme(ui).warn, why);
    }
    if !*color {
        let places = uses(editor).of(of, from).to_vec();
        if !places.is_empty() {
            dim(ui, &format!("{} have it and get the new name.", count(&places)));
        }
    }
    said_by(ui, said, from, "Change it there yourself.");
    buttons(ui, "Rename", wrong.is_none(), entered)
}

fn delete(ui: &mut Ui, editor: &mut Editor, asking: &mut Asking) -> Answer {
    let Asking::Delete {
        theme: of,
        name,
        instead,
        said,
        color,
    } = asking
    else {
        return Answer::Close;
    };
    if *color {
        heading(ui, &format!("Delete the Colour \u{201c}{}\u{201d}", title(name)));
        dim(ui, "What has it keeps the colour, written as its code.");
        said_by(ui, said, name, "It isn't changed there.");
        return buttons(ui, "Delete", true, false);
    }
    heading(ui, &format!("Delete the Style \u{201c}{}\u{201d}", title(name)));
    let places = uses(editor).of(of, name).to_vec();
    let widget = look::is_widget(name);
    if widget {
        let text = format!("Every {} looks as the theme has it again.", title(name).to_lowercase());
        dim(ui, &text);
    } else if places.is_empty() {
        dim(ui, "No menu has it.");
    } else {
        let menus: Vec<&str> = places.iter().map(|(menu, _)| menu.as_str()).take(5).collect();
        let more = places.len().saturating_sub(menus.len());
        let more = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        dim(ui, &format!("{} have it: {}{more}.", count(&places), menus.join(", ")));
        let json = super::json(editor, of);
        let mut all: Vec<Option<String>> = vec![None];
        let rows = look::tree(&json).into_iter().map(|(row, _)| row);
        all.extend(rows.filter(|row| !look::is_widget(row) && row != name).map(Some));
        let say = |one: &Option<String>| one.as_deref().map_or_else(|| "No style".to_string(), title);
        ui.horizontal(|ui| {
            ui.label("They get");
            let text = format!("{}  {}", say(instead), icons::CARET_DOWN);
            let button = Button::new(text)
                .fill(theme(ui).field)
                .min_size(vec2(180.0, space::ROW));
            let button = ui.add(button);
            let picked = pick::list(
                ui,
                &button,
                pick::List {
                    count: all.len(),
                    now: all.iter().position(|one| one == instead),
                    name: &|i| say(&all[i]),
                    about: &|_| String::new(),
                    icon: None,
                },
            );
            if let Some(i) = picked {
                instead.clone_from(&all[i]);
            }
        });
    }
    if !widget {
        said_by(ui, said, name, "Change it there yourself.");
    }
    buttons(ui, "Delete", true, false)
}
