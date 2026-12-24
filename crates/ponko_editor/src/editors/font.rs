//! A font in a tab: a sample in every language of the project, drawn as the
//! game draws it, with the letters it lacks.

use std::collections::BTreeSet;
use std::time::SystemTime;

use eframe::egui::{self, Color32, DragValue, Pos2, Rect, RichText, ScrollArea, Sense, TextEdit, Ui, vec2};
use ponko::prelude::Vec2 as Point;

use super::{AssetEditor, EditorDef};
use crate::editor::Editor;
use crate::languages::{self, Language, letters};
use crate::options::Options;
use crate::preview::color;
use crate::project::AssetKind;
use crate::stage::{Look, Stage, Words};
use crate::theme::{self, size, theme};
use crate::view::Camera;
use crate::{icons, widgets};

inventory::submit! {
    EditorDef {
        opens: |kind| kind == AssetKind::Font,
        make: |name| Box::new(Font::new(name)),
    }
}

/// For a project without languages: which ones the font can write.
const SAMPLES: [(&str, &str, bool); 14] = [
    ("English", "Sphinx of black quartz, judge my vow", false),
    (
        "Français",
        "Voix ambiguë d’un cœur qui, au zéphyr, préfère les jattes de kiwis",
        false,
    ),
    (
        "Deutsch",
        "Falsches Üben von Xylophonmusik quält jeden größeren Zwerg",
        false,
    ),
    (
        "Español",
        "El pingüino Wenceslao hizo kilómetros bajo exhaustiva lluvia, ¿añoraba?",
        false,
    ),
    ("Polski", "Zażółć gęślą jaźń", false),
    ("Čeština", "Příliš žluťoučký kůň úpěl ďábelské ódy", false),
    ("Türkçe", "Pijamalı hasta yağız şoföre çabucak güvendi", false),
    ("Tiếng Việt", "Chữ quốc ngữ đẹp và dễ đọc", false),
    ("Ελληνικά", "Ξεσκεπάζω την ψυχοφθόρα βδελυγμία", false),
    ("Русский", "Съешь же ещё этих мягких французских булок", false),
    ("العربية", "نص حكيم له سر قاطع وذو شأن عظيم", true),
    ("日本語", "いろはにほへと 新しい冒険が始まる", false),
    ("中文", "新的冒险开始了", false),
    ("한국어", "새로운 모험이 시작된다", false),
];
/// The name of a language in letters the editor's own font has.
fn plain(title: &'static str) -> &'static str {
    match title {
        "العربية" => "Arabic",
        "日本語" => "Japanese",
        "中文" => "Chinese",
        "한국어" => "Korean",
        _ => title,
    }
}

/// The room above a sample, for the name of its language.
const HEAD: f32 = 24.0;
const EDGE: f32 = 20.0;

struct Font {
    name: String,
    stamp: Option<(u64, Option<SystemTime>)>,
    revision: Option<u64>,
    font: Option<Result<fontdue::Font, String>>,
    rows: Vec<Row>,
    /// What none of its languages can be written with.
    lacks: Vec<&'static str>,
    of_project: bool,
    stage: Option<Stage>,
    own: String,
    size: f32,
}

/// One language with a sample.
struct Row {
    title: String,
    /// What stands for the title where the editor can't write it.
    code: String,
    text: String,
    rtl: bool,
    missing: Vec<char>,
}

impl Font {
    fn new(name: String) -> Self {
        Self {
            name,
            stamp: None,
            revision: None,
            font: None,
            rows: Vec::new(),
            lacks: Vec::new(),
            of_project: false,
            stage: None,
            own: String::new(),
            size: 30.0,
        }
    }

    /// Reads the font and the languages again if they changed.
    fn look(&mut self, editor: &Editor) {
        let Some(project) = &editor.project else { return };
        let stamp = project.asset(&self.name).map(|a| (a.size, a.changed));
        let other = self.stamp != stamp || self.font.is_none();
        if !other && self.revision == Some(project.revision) {
            return;
        }
        self.revision = Some(project.revision);
        if other {
            self.stamp = stamp;
            self.stage = None;
            let bytes = std::fs::read(project.file(&self.name)).map_err(|e| e.to_string());
            let read = |bytes| fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default());
            self.font = Some(bytes.and_then(|bytes| read(bytes).map_err(str::to_string)));
        }
        let Some(Ok(font)) = &self.font else { return };
        let all = languages::all(project);
        self.of_project = !all.is_empty();
        self.lacks.clear();
        self.rows = all.iter().map(|language| Row::of(language, font)).collect();
        if all.is_empty() {
            for (title, text, rtl) in SAMPLES {
                if missing(font, [text]).is_empty() {
                    self.rows.push(Row {
                        title: title.to_string(),
                        code: String::new(),
                        text: text.to_string(),
                        rtl,
                        missing: Vec::new(),
                    });
                } else {
                    self.lacks.push(plain(title));
                }
            }
        }
        // Symbols, or a font cut down to a few letters.
        if self.rows.iter().all(Row::is_blank) {
            let mut has: Vec<char> = font.chars().keys().copied().collect();
            has.retain(|c| !c.is_whitespace() && !c.is_control());
            has.sort_unstable();
            self.rows.push(Row {
                title: "What it has".into(),
                code: String::new(),
                text: has.iter().take(40).collect(),
                rtl: false,
                missing: Vec::new(),
            });
        }
    }
}

/// The letters of `texts` that `font` hasn't got.
pub fn missing<'t>(font: &fontdue::Font, texts: impl IntoIterator<Item = &'t str>) -> Vec<char> {
    let all: BTreeSet<char> = texts.into_iter().flat_map(letters).collect();
    all.into_iter().filter(|c| !font.has_glyph(*c)).collect()
}

impl Row {
    fn of(language: &Language, font: &fontdue::Font) -> Self {
        // One with something in it, and not a whole page.
        let good = |text: &&String| (12..=64).contains(&text.chars().count()) && !text.contains(['{', '\n']);
        let mut texts = language.texts.iter().filter(good).take(2).cloned().collect::<Vec<_>>();
        if texts.is_empty() {
            let short = language.texts.iter().filter(|t| !t.contains(['{', '\n']));
            texts = short.take(6).cloned().collect();
        }
        Self {
            title: language.title.clone(),
            code: language.code.clone(),
            text: texts.join("  ·  "),
            rtl: language.rtl,
            missing: missing(font, language.texts.iter().map(String::as_str)),
        }
    }
}

impl Row {
    /// Whether nothing of its sample can be written.
    fn is_blank(&self) -> bool {
        let mut sample = letters(&self.text).filter(|c| *c != '·').peekable();
        sample.peek().is_some() && sample.all(|c| self.missing.contains(&c))
    }
}

impl AssetEditor for Font {
    fn ui(&mut self, ui: &mut Ui, editor: &mut Editor) {
        let t = theme(ui);
        self.look(editor);
        let font = match &self.font {
            Some(Ok(font)) => font,
            Some(Err(why)) => {
                widgets::empty(ui, icons::WARNING, "This font can't be read", why, |_| {});
                return;
            }
            None => return,
        };
        let count = font.glyph_count();
        widgets::toolbar(ui, |ui| {
            let edit = TextEdit::singleline(&mut self.own)
                .hint_text(RichText::new("Type to try it").color(t.text_faint))
                .desired_width((ui.available_width() - 190.0).clamp(80.0, 320.0));
            ui.add(edit);
            let size = DragValue::new(&mut self.size).range(8.0..=160.0).speed(0.3);
            ui.add(size.max_decimals(0).suffix(" px"))
                .on_hover_text("How large it is written");
            ui.label(
                RichText::new(format!("{count} characters"))
                    .size(size::SMALL)
                    .color(t.text_dim),
            );
        });
        let own = (!self.own.trim().is_empty()).then(|| Row {
            title: "Your text".into(),
            code: String::new(),
            rtl: false,
            missing: missing(font, [self.own.as_str()]),
            text: self.own.clone(),
        });
        let rows: Vec<&Row> = own.iter().chain(&self.rows).collect();
        let all = ui.available_rect_before_wrap();
        ui.painter().rect_filled(all, 0.0, t.field);
        // The samples are drawn under the names, once it is known where.
        let under = ui.painter().add(egui::Shape::Noop);
        let high = HEAD + self.size * 1.6 + 12.0;
        let last = 60.0;
        let mut words = Vec::new();
        let whole = high * rows.len() as f32 + last;
        let area = ScrollArea::vertical().auto_shrink(false);
        area.show_viewport(ui, |ui, view| {
            let (space, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), whole.max(view.height())), Sense::hover());
            for (i, row) in rows.iter().enumerate() {
                let top = i as f32 * high;
                if top + high < view.top() || top > view.bottom() {
                    continue;
                }
                let at = space.min + vec2(EDGE, top + 10.0);
                let width = space.width() - EDGE * 2.0;
                caption(ui, row, Rect::from_min_size(at, vec2(width, 16.0)));
                let x = if row.rtl { all.width() - EDGE } else { EDGE };
                words.push(Words {
                    text: row.text.replace('\n', " "),
                    at: Point::new(x, at.y - all.top() + 16.0),
                    size: self.size,
                    color: color(t.text),
                    from_right: row.rtl,
                    font: Some(self.name.clone()),
                    width: None,
                });
            }
            let at = space.min + vec2(EDGE, rows.len() as f32 * high + 12.0);
            let text = match (self.of_project, self.lacks.as_slice()) {
                (true, _) => return,
                (false, []) => "The project has no languages yet.".to_string(),
                (false, lacks) => {
                    format!(
                        "The project has no languages yet. The font hasn't got the letters for {}.",
                        lacks.join(", ")
                    )
                }
            };
            let font = theme::regular(size::SMALL);
            let galley = ui
                .painter()
                .layout(text, font, t.text_faint, space.width() - EDGE * 2.0);
            ui.painter().galley(at, galley, t.text_faint);
        });
        if let Err(why) = self.write(ui, editor, all, under, words) {
            let at = all.center();
            ui.painter().text(
                at,
                egui::Align2::CENTER_CENTER,
                why,
                theme::regular(size::BODY),
                t.error,
            );
        }
    }
}

/// The language over its sample, and what is missing for it.
fn caption(ui: &Ui, row: &Row, rect: Rect) {
    let t = theme(ui);
    let font = theme::regular(size::SMALL);
    let can = ui.ctx().fonts_mut(|fonts| fonts.has_glyphs(&font, &row.title));
    let title = match (can, row.code.as_str()) {
        (true, "") => row.title.clone(),
        (true, code) => format!("{}  {code}", row.title),
        (false, code) => code.to_string(),
    };
    let title = ui.painter().layout_no_wrap(title, font.clone(), t.text_dim);
    let x = if row.rtl {
        rect.right() - title.size().x
    } else {
        rect.left()
    };
    let wide = title.size().x;
    ui.painter().galley(Pos2::new(x, rect.top()), title, t.text_dim);
    if row.missing.is_empty() {
        return;
    }
    const MOST: usize = 40;
    // Those the editor itself can write.
    let list = ui.ctx().fonts_mut(|fonts| {
        let can = row.missing.iter().filter(|c| fonts.has_glyph(&font, **c));
        can.take(MOST).map(char::to_string).collect::<Vec<_>>()
    });
    let more = row.missing.len() - list.len();
    let more = match (more, list.is_empty()) {
        (0, _) => String::new(),
        (more, true) => format!("{more} letters"),
        (more, false) => format!("  and {more} more"),
    };
    let text = if row.is_blank() {
        format!("{}  It has none of its letters", icons::WARNING)
    } else {
        format!("{}  lacks  {}{more}", icons::WARNING, list.join(" "))
    };
    let room = (rect.width() - wide - 14.0).max(40.0);
    let mut job = egui::text::LayoutJob::simple_singleline(text, font, t.error);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room);
    let galley = ui.ctx().fonts_mut(|fonts| fonts.layout_job(job));
    let x = if row.rtl {
        x - 14.0 - galley.size().x
    } else {
        x + wide + 14.0
    };
    ui.painter().galley(Pos2::new(x, rect.top()), galley, t.error);
}

impl Font {
    /// Has the engine write the samples over `rect`.
    fn write(
        &mut self,
        ui: &Ui,
        editor: &Editor,
        rect: Rect,
        under: egui::layers::ShapeIdx,
        words: Vec<Words>,
    ) -> Result<(), String> {
        let scale = ui.ctx().pixels_per_point();
        let pixels = [(rect.width() * scale) as u32, (rect.height() * scale) as u32];
        if pixels[0] < 8 || pixels[1] < 8 {
            return Ok(());
        }
        if self.stage.is_none() {
            let gpu = editor.gpu.as_ref().ok_or("There is no graphics card to draw it")?;
            let assets = editor.project.as_ref().map(crate::project::Project::assets_folder);
            self.stage = Some(Stage::new(gpu, assets.as_deref())?);
        }
        let Some(stage) = &mut self.stage else { return Ok(()) };
        stage.write(words)?;
        let t = theme(ui);
        let look = Look {
            night: false,
            lamp: false,
            inset: None,
            background: color(t.field),
            options: Options {
                grid: false,
                ..Options::default()
            },
            line: color(t.line),
            axes: t.axes.map(color),
        };
        let picture = stage.draw(&Camera::default(), pixels, scale, &look, Vec::new());
        if let Some(picture) = picture {
            let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            let shape = egui::Shape::image(picture, rect, whole, Color32::WHITE);
            ui.painter().set(under, shape);
        }
        if stage.is_busy() {
            ui.ctx().request_repaint();
        }
        Ok(())
    }
}
