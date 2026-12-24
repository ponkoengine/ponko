//! The row "Size" under the scale of what can be seen: how large it is in
//! the world. Another number there changes the scale.

use std::hash::{DefaultHasher, Hash, Hasher};

use eframe::egui::{RichText, Ui};
use serde_json::{Value, json};

use crate::components::depth;
use crate::document::Id;
use crate::editor::Editor;
use crate::fields::{self, Env, Field, Kept};
use crate::level::Level;
use crate::many::{How, Mixed};
use crate::sizes::{self, Began, Size};
use crate::theme::{size, space, theme};
use crate::{entities, transform, widgets};

/// The path of the row: the components have nothing called so.
const PATH: &str = "size";

#[derive(Default)]
pub struct SizeRow {
    /// Of the one whose values are shown.
    of: Option<Size>,
    mixed: Mixed,
    /// Whether a model of them seems to be made in another unit.
    odd: bool,
    began: Began,
}

fn value(size: &Size) -> Value {
    json!({ PATH: rounded(size) })
}

/// The numbers as they are shown: without the noise of turning and scaling.
fn rounded(size: &Size) -> Vec<f64> {
    let sides = size.own.to_array().into_iter().take(size.sides());
    sides.map(|side| (f64::from(side) * 1000.0).round() / 1000.0).collect()
}

/// Whether what is searched for is this row.
pub fn is_found(search: &[String]) -> bool {
    !search.is_empty() && search.iter().all(|word| PATH.contains(word.as_str()))
}

impl SizeRow {
    /// Whether there is one for component `name`.
    pub fn is_of(&self, name: &str) -> bool {
        self.of
            .is_some_and(|size| name == if size.solid { "Transform3D" } else { "Transform2D" })
    }

    pub fn read(&mut self, level: &Level, ids: &[Id], id: Id) {
        let stage = level.stage_now();
        self.of = stage.and_then(|stage| Size::of(stage, id));
        self.mixed = Mixed::default();
        self.odd = false;
        let (Some(stage), Some(own)) = (stage, self.of) else {
            return;
        };
        let first = value(&own);
        for &other in ids {
            let Some(size) = Size::of(stage, other).filter(|size| size.solid == own.solid) else {
                continue;
            };
            if other != id {
                self.mixed.compare(&first, &value(&size));
            }
            // What the engine makes itself is as large as somebody wants.
            let model = transform::whole(&level.doc, other, "Model");
            let file = model.as_ref().and_then(|m| m.get("mesh")?.as_str());
            self.odd |= size.is_odd() && file.is_some_and(|file| file.contains('.'));
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, editor: &mut Editor, level: &mut Level, ids: &[Id], kept: &mut Kept) {
        let Some(own) = self.of else { return };
        let before = rounded(&own);
        let mut help =
            "How large it is in the world, before it is turned. Another number changes the scale.".to_string();
        if own.is_turned() {
            help += &format!(
                "\n\nAs it is turned, it takes up {}.",
                sizes::text(own.around, own.solid)
            );
        }
        let schema = json!({
            "type": "array",
            "description": help,
            "items": { "type": "number", "minimum": 0.001 },
            "minItems": before.len(),
            "maxItems": before.len(),
            "x-ponko-unit": if own.solid { "m" } else { "px" },
        });
        let mut now = json!(before);
        let mut env = Env::new(None, editor.project.as_ref(), &mut editor.thumbnails, kept);
        env.many = ids.len();
        env.mixed.clone_from(&self.mixed);
        env.line_up(ui);
        let mut field = Field::new("", &schema, None, &mut env);
        field.path = PATH.into();
        field.label = Some("Size".into());
        field.made = true;
        let changed = fields::show(ui, &mut field, &mut now);
        let (cancel, how) = (env.cancel, std::mem::take(&mut env.how));
        if cancel {
            level.doc.cancel();
        } else if changed {
            self.write(editor, level, ids, &before, &now, &how);
        }
        if self.odd {
            self.hint(ui, editor, level, ids, &own);
        }
    }

    fn write(
        &mut self,
        editor: &mut Editor,
        level: &mut Level,
        ids: &[Id],
        before: &[f64],
        now: &Value,
        how: &std::collections::BTreeMap<String, How>,
    ) {
        let Some(stage) = level.stage_now() else { return };
        let mut key = DefaultHasher::new();
        (ids, PATH).hash(&mut key);
        let key = key.finish();
        let now = fields::vector::read(now, before.len());
        // Those counted from what each had go on from when the change began.
        let go = how.values().find_map(|how| match how {
            How::Each { go, .. } | How::Together { go, .. } => Some(go.id),
            _ => None,
        });
        let sizes = match go {
            Some(go) => self.began.at(go, stage, ids).clone(),
            None => ids.iter().filter_map(|&id| Some((id, Size::of(stage, id)?))).collect(),
        };
        let mut to = Vec::with_capacity(ids.len());
        for (&id, began) in &sizes {
            let mut sides = [None; 3];
            for (i, side) in sides.iter_mut().enumerate().take(before.len()) {
                *side = match how.get(&format!("{PATH}.{}", i + 1)) {
                    Some(How::Each { op, .. }) => Some(op.of(f64::from(began.own[i]))),
                    _ if now[i] != before[i] || how.contains_key(PATH) => Some(now[i]),
                    _ => None,
                };
            }
            if let Some(How::Together { at, op, .. }) = how.get(PATH) {
                let whole = f64::from(began.own[*at]);
                let by = op.of(whole).max(0.001) / whole;
                if by.is_finite() {
                    sides = began.own.to_array().map(|side| Some(f64::from(side) * by));
                }
            }
            let sides = sides.map(|side| side.map(|side| side.max(0.001) as f32));
            // Measured now: that says how much of it the scale makes.
            if let Some(size) = Size::of(stage, id).filter(|size| size.sides() == before.len()) {
                to.push((id, size, sides));
            }
        }
        // Parents first: what hangs off them grows along, and is set then.
        to.sort_by_key(|(id, ..)| (depth(&level.doc, *id), *id));
        let label = format!("Resize {}", entities::describe(&level.doc, ids));
        sizes::resize(level, &editor.catalog, key, label.clone(), &to);
        if ids.len() > 1 {
            editor.done(label);
        }
    }

    /// Says that a model was likely made in another unit.
    fn hint(&self, ui: &mut Ui, editor: &Editor, level: &mut Level, ids: &[Id], own: &Size) {
        let t = theme(ui);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = space::S;
            ui.add_space(14.0);
            let text = if own.own.max_element() < 1.0 {
                "Tiny: made in another unit?"
            } else {
                "Huge: made in centimetres?"
            };
            ui.label(RichText::new(text).size(size::SMALL).color(t.warn));
            let tall = widgets::small_button(ui, &format!("Make it {} m tall", sizes::TALL));
            if tall
                .on_hover_text("As tall as a person; the scale is the same along every side")
                .clicked()
            {
                sizes::make_tall(level, &editor.catalog, ids);
            }
        });
    }
}
