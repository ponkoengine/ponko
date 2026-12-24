//! The form for new ground in the Terrain panel, and choosing pictures of
//! heights.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, CornerRadius, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2};

use super::form::{Form, Heights, Press};
use super::new::{self, MOST, Plan};
use super::panel::{Span, number, row};
use crate::editor::Editor;
use crate::fields::{Env, Kept};
use crate::log::Level as Weight;
use crate::panels::sections;
use crate::theme::{space, theme};
use crate::{icons, widgets};

/// What a picture was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum For {
    /// New ground.
    New,
    /// A stamp.
    Stamp,
    /// The ground that is there.
    Ground,
}

/// A window of the system that asks for a file.
pub struct Asking {
    what: For,
    file: Receiver<PathBuf>,
}

impl Asking {
    pub fn new(ctx: &egui::Context, what: For) -> Option<Self> {
        let (send, file) = channel();
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("A picture of heights")
            .add_filter("Heights", &["png", "raw", "r16", "r8", "jpg", "jpeg", "webp"]);
        // Asked for here, on the main thread, as macOS wants it.
        let answer = dialog.pick_file();
        let ctx = ctx.clone();
        let wait = move || {
            if let Some(file) = pollster::block_on(answer) {
                let _ = send.send(file.path().to_path_buf());
                ctx.request_repaint();
            }
        };
        let thread = std::thread::Builder::new().name("dialog".into()).spawn(wait);
        thread.is_ok().then_some(Self { what, file })
    }

    pub fn answer(&self) -> Option<(For, PathBuf)> {
        self.file.try_recv().ok().map(|file| (self.what, file))
    }
}

/// What is typed into the form for new ground.
#[derive(Default)]
pub struct Fresh {
    pub plan: Plan,
    /// How it looks from above, and what of.
    look: Option<(Plan, TextureHandle)>,
}

/// How far apart the heights can be, with words for it.
const DETAILS: [(f32, &str); 4] = [(0.5, "Fine"), (1.0, "Usual"), (2.0, "Coarse"), (4.0, "Far land")];

/// How wide the picture of new ground is.
const LOOK: usize = 150;

impl Fresh {
    /// Has the picture in `file` be the new ground.
    ///
    /// # Errors
    /// Says why it can't be read.
    pub fn take(&mut self, file: &Path) -> Result<(), String> {
        self.plan.picture = Some((file.to_path_buf(), Heights::read(file)?));
        self.plan.form = Form::Picture;
        Ok(())
    }

    /// The form; whether it asks for a picture.
    pub fn ui(&mut self, ui: &mut Ui, editor: &mut Editor, kept: &mut Kept) -> bool {
        let mut asks = false;
        sections::body(ui, |ui| {
            let forms = Form::ALL.map(|(form, name)| {
                let help = match form {
                    Form::Flat => "To shape by hand",
                    Form::Hills => "Hills and valleys all over",
                    Form::Island => "Land with a beach, the sea around it at zero",
                    Form::Picture => "Heights from another program: a PNG with 16 bits, or a RAW file",
                };
                (name.to_string(), help.to_string())
            });
            let now = Form::ALL.iter().position(|(form, _)| *form == self.plan.form);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                if let Some(i) = sections::chips(ui, now, &forms) {
                    self.plan.form = Form::ALL[i].0;
                    asks = self.plan.form == Form::Picture && self.plan.picture.is_none();
                }
            });
            ui.add_space(space::XS);
            self.looks(ui);
            ui.add_space(space::XS);
            let plan = &mut self.plan;
            if plan.form == Form::Picture {
                row(ui, "Picture", "A square one; of others the middle is taken", |ui| {
                    let name = plan.picture.as_ref().and_then(|(file, _)| file.file_name());
                    let name = name.map_or("Choose…".into(), |name| name.to_string_lossy().into_owned());
                    let wide = ui.available_width();
                    let button = egui::Button::new(name).truncate();
                    asks |= ui.add_sized([wide, space::ROW], button).clicked();
                });
            }
            let mut env = Env::new(None, None, &mut editor.thumbnails, kept);
            row(ui, "Size", "How long each side is", |ui| {
                let span = Span {
                    unit: "m",
                    slides: Some((32.0, 2048.0)),
                    ends: [4.0, 32_768.0],
                };
                let wide = ui.available_width();
                number(ui, &mut env, &mut plan.size, wide, span);
            });
            row(
                ui,
                "Heights",
                "How deep and how high it can go. That can change later",
                |ui| {
                    let wide = (ui.available_width() - 26.0) / 2.0;
                    let (mut low, mut high) = (plan.low, plan.high);
                    let mut field = |ui: &mut Ui, value: &mut f32| {
                        let span = Span {
                            unit: "m",
                            slides: None,
                            ends: [-10_000.0, 10_000.0],
                        };
                        number(ui, &mut env, value, wide, span);
                    };
                    ui.push_id("low", |ui| field(ui, &mut low));
                    ui.label("to");
                    ui.push_id("high", |ui| field(ui, &mut high));
                    if high - low >= 0.5 {
                        (plan.low, plan.high) = (low, high);
                    }
                },
            );
            if plan.form != Form::Picture {
                row(ui, "Detail", "How far apart the heights are", |ui| {
                    let now = DETAILS.iter().find(|(every, _)| *every == plan.every);
                    let text = now.map_or_else(String::new, |(every, name)| format!("{name}: every {every} m"));
                    let wide = ui.available_width();
                    egui::ComboBox::from_id_salt("detail")
                        .width(wide)
                        .selected_text(text)
                        .show_ui(ui, |ui| {
                            for (every, name) in DETAILS {
                                let text = format!("{name}: every {every} m");
                                ui.selectable_value(&mut plan.every, every, text);
                            }
                        });
                });
            }
            row(
                ui,
                "Layers",
                "Pictures of them come into the project's folder terrain",
                |ui| {
                    ui.checkbox(&mut plan.layers, "Grass, rock and sand");
                },
            );
            let points = plan.points();
            let mut text = format!("{points} × {points} heights.");
            if points > 4097 {
                text += " So much ground takes a while to make, and hundreds of megabytes.";
            }
            if points == MOST && plan.form != Form::Picture {
                text =
                    format!("{points} × {points} heights: the most there can be. Choose fewer for so large a ground.");
            }
            sections::hint(ui, &text);
            ui.add_space(space::S);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                if widgets::main_button(ui, icons::PLUS, "New Terrain").clicked()
                    && let Err(why) = new::put(editor, &self.plan)
                {
                    editor.toast(Weight::Error, why);
                }
            });
        });
        asks
    }

    /// The ground from above, and another one at a click.
    fn looks(&mut self, ui: &mut Ui) {
        let plan = &self.plan;
        let known = self.look.as_ref().is_some_and(|(of, _)| of == plan);
        if !known {
            let look = plan.look(LOOK);
            let texture = ui.ctx().load_texture("new ground", look, TextureOptions::LINEAR);
            self.look = Some((plan.clone(), texture));
        }
        let Some((_, texture)) = &self.look else { return };
        let more = matches!(plan.form, Form::Hills | Form::Island);
        let t = theme(ui);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let size = Vec2::new(ui.available_width() - 4.0, LOOK as f32);
            let (rect, response) = ui.allocate_exact_size(size, Sense::click());
            let cut = 0.5 * (1.0 - rect.height() / rect.width()).max(0.0);
            let whole = Rect::from_min_max(egui::pos2(0.0, cut), egui::pos2(1.0, 1.0 - cut));
            let round = CornerRadius::same(space::ROUND);
            egui::Image::new((texture.id(), rect.size()))
                .uv(whole)
                .corner_radius(round)
                .paint_at(ui, rect);
            if more {
                let button = Rect::from_min_size(rect.right_top() + Vec2::new(-30.0, 4.0), Vec2::splat(26.0));
                ui.painter().rect_filled(button, round, t.panel.gamma_multiply(0.85));
                let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(button.shrink(1.0)));
                let dice = widgets::icon_button(&mut inside, icons::SHUFFLE, false, "Another one");
                if dice.clicked() || response.on_hover_text("Click for another one").clicked() {
                    self.plan.seed = self.plan.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223) % 100_000;
                }
            }
        });
    }
}

/// What a stamp presses in; whether a picture is asked for.
pub fn stamps(ui: &mut Ui, land: &mut super::Land) -> bool {
    let list = Press::ALL.map(|(press, name)| {
        let help = if press == Press::Picture {
            "Heights from a file"
        } else {
            ""
        };
        (name.to_string(), help.to_string())
    });
    let now = Press::ALL.iter().position(|(press, _)| *press == land.press);
    let mut asks = false;
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        if let Some(i) = sections::chips(ui, now, &list) {
            land.press = Press::ALL[i].0;
            asks = land.press == Press::Picture && land.picture.is_none();
        }
    });
    if land.press == Press::Picture {
        row(ui, "Picture", "Black is nothing, white is the whole height", |ui| {
            let name = land.picture.as_ref().map_or("Choose…", |(name, _)| name);
            let wide = ui.available_width();
            let button = egui::Button::new(name).truncate();
            asks |= ui.add_sized([wide, space::ROW], button).clicked();
        });
    }
    asks
}

/// Has the picture in `file` be the stamp.
///
/// # Errors
/// Says why it can't be read.
pub fn take_stamp(file: &Path) -> Result<(), String> {
    let picture = Arc::new(Heights::read(file)?);
    let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    super::with(|land| land.picture = Some((name, picture)));
    Ok(())
}
