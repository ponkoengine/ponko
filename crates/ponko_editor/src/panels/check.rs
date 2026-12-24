//! The Project Check panel: what is wrong with the project's files, and
//! what can be done about it.

use std::collections::BTreeMap;

use eframe::egui::{Align, Label, Layout, RichText, ScrollArea, Ui};

use super::files::parent;
use super::{Panel, PanelDef, Place, files::bytes};
use crate::editor::{Editor, Request};
use crate::fields::pick;
use crate::files::check_web;
use crate::index::Use;
use crate::project::{AssetKind, Project, kind_of};
use crate::rearrange::{self, title};
use crate::references::Renames;
use crate::theme::{self, size, space, theme};
use crate::{icons, widgets};

inventory::submit! {
    PanelDef {
        id: "check",
        title: "Project Check",
        icon: icons::CHECK_CIRCLE,
        place: Place::Bottom,
        order: 40,
        open_by_default: false,
        make: || Box::new(Check::default()),
    }
}

/// The widest image that every browser can draw.
const WIDEST: u32 = 4096;
/// A file of this size keeps players waiting on the web.
const HEAVY: u64 = 20 << 20;

/// A file that is named and isn't there.
struct Missing {
    name: String,
    places: usize,
    /// The files it could be, the best first.
    matches: Vec<String>,
}

#[derive(Default)]
struct Check {
    made_from: Option<u64>,
    missing: Vec<Missing>,
    /// The name that is written, the file, and where.
    capitals: Vec<(String, String, usize)>,
    broken: Vec<(String, String)>,
    /// Files the web can't have or show, and why.
    web: Vec<(String, String)>,
    unused: Vec<(String, u64)>,
    /// Sections that are closed.
    closed: Vec<&'static str>,
}

/// Files that nothing names, without those that are found by name alone.
fn unused(project: &Project) -> Vec<(String, u64)> {
    let index = &project.index;
    let files = project.assets.iter().filter(|a| !a.folder);
    let mut list: Vec<(String, u64)> = files
        .filter(|a| index.is_unused(&a.name, a.kind) && !matches!(a.kind, AssetKind::Text | AssetKind::Table))
        .map(|a| (a.name.clone(), a.size))
        .collect();
    list.sort_by_key(|(_, size)| std::cmp::Reverse(*size));
    list
}

impl Check {
    fn look(&mut self, editor: &Editor) {
        let Some(project) = editor.project.as_ref().filter(|p| p.index.ready) else {
            return;
        };
        if self.made_from == Some(project.revision) {
            return;
        }
        self.made_from = Some(project.revision);
        let index = &project.index;
        let places = |uses: &[Use]| uses.iter().map(|u| u.times as usize).sum();
        let mut capitals: BTreeMap<(String, String), usize> = BTreeMap::new();
        for (name, file, place) in &index.capitals {
            *capitals.entry((name.clone(), file.clone())).or_default() += place.times as usize;
        }
        let only_capitals = |name: &str| {
            let small = name.to_lowercase();
            index.capitals.iter().any(|(_, file, _)| file.to_lowercase() == small)
        };
        let missing = index.missing.iter().filter(|(name, _)| !only_capitals(name));
        self.missing = missing
            .map(|(name, uses)| Missing {
                name: name.clone(),
                places: places(uses),
                matches: rearrange::matches(editor, name),
            })
            .collect();
        self.capitals = capitals.into_iter().map(|((name, file), n)| (name, file, n)).collect();
        self.broken.clear();
        self.web.clear();
        for asset in &project.assets {
            if let Err(why) = check_web(asset.title()) {
                self.web.push((asset.name.clone(), why));
            }
            let Some(facts) = index.facts(&asset.name).filter(|_| !asset.folder) else {
                continue;
            };
            if let Some(why) = &facts.broken {
                self.broken.push((asset.name.clone(), why.clone()));
            }
            if index.is_skipped(&asset.name) {
                continue;
            }
            if let Some([w, h]) = facts.pixels.filter(|[w, h]| *w.max(h) > WIDEST) {
                let why = format!("{w} × {h} pixels; many browsers draw no more than {WIDEST} × {WIDEST}");
                self.web.push((asset.name.clone(), why));
            } else if asset.size > HEAVY {
                self.web.push((
                    asset.name.clone(),
                    format!("{}: players wait long for it", bytes(asset.size)),
                ));
            }
        }
        self.unused = unused(project);
    }

    /// The head of a section; whether it is open.
    fn head(
        &mut self,
        ui: &mut Ui,
        name: &'static str,
        count: usize,
        icon: &str,
        color: eframe::egui::Color32,
    ) -> bool {
        let t = theme(ui);
        let open = !self.closed.contains(&name);
        ui.add_space(space::S);
        let caret = if open { icons::CARET_DOWN } else { icons::CARET_RIGHT };
        let row = ui.horizontal(|ui| {
            ui.add_space(space::S);
            ui.label(RichText::new(caret).size(size::SMALL).color(t.text_faint));
            ui.label(widgets::icon(icon).color(color));
            ui.label(RichText::new(name).font(theme::medium(size::BODY)));
            ui.label(RichText::new(count.to_string()).color(t.text_dim));
        });
        let row = row.response.interact(eframe::egui::Sense::click());
        if row.clicked() {
            if open {
                self.closed.push(name);
            } else {
                self.closed.retain(|n| *n != name);
            }
        }
        open
    }
}

/// A row: an icon, a name, something about it, and buttons at the right.
fn row(ui: &mut Ui, kind: AssetKind, name: &str, about: &str, buttons: impl FnOnce(&mut Ui)) {
    let t = theme(ui);
    ui.horizontal(|ui| {
        ui.set_min_height(space::ROW);
        ui.add_space(20.0);
        ui.label(widgets::icon(kind.icon()).color(t.text_dim));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(space::M);
            buttons(ui);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(name).truncate()).on_hover_text(name);
                let about = RichText::new(about).size(size::SMALL).color(t.text_dim);
                ui.add(Label::new(about).truncate());
            });
        });
    });
}

fn places(count: usize) -> String {
    if count == 1 {
        "in 1 place".into()
    } else {
        format!("in {count} places")
    }
}

/// What a row asked for.
enum Do {
    UsesOf(String),
    ShowFile(String),
    Replace(Vec<(String, String)>),
    Delete(Vec<String>),
}

impl Panel for Check {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        self.look(editor);
        let t = theme(ui);
        if self.made_from.is_none() {
            widgets::empty(ui, icons::MAGNIFYING_GLASS, "Looking through the files…", "", |_| {});
            return;
        }
        let problems = self.missing.len() + self.capitals.len() + self.broken.len() + self.web.len();
        if problems == 0 && self.unused.is_empty() {
            let text = "Every file that is named is there, can be read, and is used.";
            widgets::empty(ui, icons::CHECK_CIRCLE, "Nothing is wrong", text, |_| {});
            return;
        }
        let mut todo = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            self.show_missing(ui, editor, &mut todo);
            if !self.capitals.is_empty()
                && self.head(ui, "Only capitals differ", self.capitals.len(), icons::WARNING, t.warn)
            {
                for (name, file, count) in &self.capitals {
                    let about = format!(
                        "the file is {file}. It isn't found on Linux and the web · {}",
                        places(*count)
                    );
                    row(ui, kind_of(file), name, &about, |ui| {
                        if widgets::small_button(ui, "Correct it").clicked() {
                            todo = Some(Do::Replace(vec![(
                                crate::index::in_code(name).to_string(),
                                file.clone(),
                            )]));
                        }
                    });
                }
            }
            let color = t.error;
            if !self.broken.is_empty()
                && self.head(ui, "Can't be read", self.broken.len(), icons::WARNING_CIRCLE, color)
            {
                for (name, why) in &self.broken {
                    row(ui, kind_of(name), name, why, |ui| {
                        if widgets::small_button(ui, "Show the file").clicked() {
                            todo = Some(Do::ShowFile(name.clone()));
                        }
                    });
                }
            }
            if !self.web.is_empty() && self.head(ui, "Not good for the web", self.web.len(), icons::GLOBE, t.warn) {
                for (name, why) in &self.web {
                    row(ui, kind_of(name), name, why, |ui| {
                        if widgets::small_button(ui, "Show the file").clicked() {
                            todo = Some(Do::ShowFile(name.clone()));
                        }
                    });
                }
            }
            self.show_unused(ui, &mut todo);
        });
        match todo {
            Some(Do::UsesOf(name)) => {
                editor.files.uses_of = Some(name);
                editor.request(Request::Panel("uses"));
            }
            Some(Do::ShowFile(name)) => {
                editor.show_in_files = Some(name);
                editor.request(Request::Panel("files"));
            }
            Some(Do::Replace(list)) => rearrange::use_instead(editor, Renames(list), Vec::new()),
            Some(Do::Delete(names)) => rearrange::delete(editor, names),
            None => {}
        }
    }
}

impl Check {
    fn show_missing(&mut self, ui: &mut Ui, editor: &Editor, todo: &mut Option<Do>) {
        let t = theme(ui);
        if self.missing.is_empty() || !self.head(ui, "Missing", self.missing.len(), icons::LINK_BREAK, t.error) {
            return;
        }
        let sure = |m: &Missing| m.matches.first().map(|to| (m.name.clone(), to.clone()));
        let all: Vec<_> = self.missing.iter().filter_map(sure).collect();
        if all.len() > 1 {
            ui.horizontal(|ui| {
                ui.add_space(20.0);
                let text = format!("Use what fits for all {}", all.len());
                if widgets::small_button(ui, &text).clicked() {
                    *todo = Some(Do::Replace(all));
                }
            });
        }
        for missing in &self.missing {
            let kind = kind_of(&missing.name);
            let about = format!("named {}", places(missing.places));
            row(ui, kind, &missing.name, &about, |ui| {
                if widgets::small_button(ui, "Find uses").clicked() {
                    *todo = Some(Do::UsesOf(missing.name.clone()));
                }
                let others = editor.project.as_ref().map_or_else(Vec::new, |p| p.of_kind(kind));
                let button = widgets::small_button(ui, "Use another…");
                let list = pick::List {
                    count: others.len(),
                    now: None,
                    name: &|i| title(&others[i]).to_string(),
                    about: &|i| parent(&others[i]).to_string(),
                    icon: None,
                };
                if let Some(i) = pick::list(ui, &button, list) {
                    *todo = Some(Do::Replace(vec![(missing.name.clone(), others[i].clone())]));
                }
                if let Some(best) = missing.matches.first()
                    && widgets::small_button(ui, &format!("Use {best}")).clicked()
                {
                    *todo = Some(Do::Replace(vec![(missing.name.clone(), best.clone())]));
                }
            });
        }
    }

    fn show_unused(&mut self, ui: &mut Ui, todo: &mut Option<Do>) {
        let t = theme(ui);
        if self.unused.is_empty()
            || !self.head(
                ui,
                "Nothing uses them",
                self.unused.len(),
                icons::FILE_DASHED,
                t.text_dim,
            )
        {
            return;
        }
        let whole: u64 = self.unused.iter().map(|(_, size)| size).sum();
        ui.horizontal_wrapped(|ui| {
            ui.add_space(20.0);
            let text = format!(
                "{} together. Code that puts a name together may still load one.",
                bytes(whole)
            );
            ui.label(RichText::new(text).size(size::SMALL).color(t.text_dim));
            if widgets::small_button(ui, "Move all to the trash").clicked() {
                *todo = Some(Do::Delete(self.unused.iter().map(|(name, _)| name.clone()).collect()));
            }
        });
        for (name, size) in self.unused.iter().take(500) {
            row(ui, kind_of(name), name, &bytes(*size), |ui| {
                if widgets::small_button(ui, "Move to trash").clicked() {
                    *todo = Some(Do::Delete(vec![name.clone()]));
                }
                if widgets::small_button(ui, "Show the file").clicked() {
                    *todo = Some(Do::ShowFile(name.clone()));
                }
            });
        }
    }
}
