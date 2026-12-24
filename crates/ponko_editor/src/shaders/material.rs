//! The values of a shader on the page of a material that has it: by their
//! names, and those that the shader doesn't have any more.

use std::hash::{DefaultHasher, Hash, Hasher};

use eframe::egui::{Popup, Ui};
use ponko::render::ShaderValues;
use serde_json::{Value, json};

use super::values;
use crate::document::words;
use crate::fields::{self, Env, Field, differs};
use crate::panels::sections::note;
use crate::theme::theme;
use crate::{icons, widgets};

/// A change: what it is called, what it joins, and the key it is of.
pub struct Changed {
    pub label: String,
    pub joins: Option<u64>,
    pub key: &'static str,
    pub value: Value,
}

fn entry(params: &[Value], name: &str) -> Option<usize> {
    params.iter().position(|p| p["name"] == name)
}

/// `params` where `name` is `value`; not there if that is as usual.
fn with(params: &[Value], name: &str, usual: &Value, value: &Value) -> Vec<Value> {
    let mut out = params.to_vec();
    let at = entry(&out, name);
    match (at, differs(usual, value)) {
        (Some(at), true) => out[at]["value"] = value.clone(),
        (None, true) => out.push(json!({ "name": name, "value": value })),
        (Some(at), false) => drop(out.remove(at)),
        (None, false) => {}
    }
    out
}

/// Shows them: `params` and `images` are what the material has.
pub fn rows(ui: &mut Ui, env: &mut Env, declared: &ShaderValues, params: &Value, images: &Value) -> Option<Changed> {
    let mut changed = None;
    let params = params.as_array().map_or(&[][..], Vec::as_slice);
    let key = |name: &str| {
        let mut key = DefaultHasher::new();
        ("shader value", name).hash(&mut key);
        Some(key.finish())
    };
    env.line_up(ui);
    for value in &declared.values {
        let (schema, usual) = (values::schema(value), values::usual(value));
        let at = entry(params, &value.name);
        let mut now = at.map_or_else(|| usual.clone(), |i| params[i]["value"].clone());
        let mut field = Field::new("shader", &schema, Some(&usual), env);
        field.path.clone_from(&value.name);
        if fields::show(ui, &mut field, &mut now) {
            changed = Some(Changed {
                label: format!("Change {}", words(&value.name)),
                joins: key(&value.name),
                key: "params",
                value: with(params, &value.name, &usual, &now).into(),
            });
        }
    }
    for (i, image) in declared.images.iter().enumerate() {
        let schema = json!({ "type": "string", "x-ponko-asset": "image", "description": image.help });
        let mut now = images[i].as_str().unwrap_or("").into();
        let mut field = Field::new("shader", &schema, None, env);
        field.path.clone_from(&image.name);
        if fields::show(ui, &mut field, &mut now) {
            let mut all: Vec<Value> = images.as_array().cloned().unwrap_or_default();
            all.resize(all.len().max(i + 1), "".into());
            all[i] = if now.is_null() { "".into() } else { now };
            while all.last().is_some_and(|last| last == "") {
                all.pop();
            }
            changed = Some(Changed {
                label: format!("Change {}", words(&image.name)),
                joins: None,
                key: "shader_textures",
                value: all.into(),
            });
        }
    }
    unused(ui, declared, params).or(changed)
}

/// Those that the shader has no name for any more: it was renamed or taken
/// away.
fn unused(ui: &mut Ui, declared: &ShaderValues, params: &[Value]) -> Option<Changed> {
    let mut changed = None;
    let lost = params.iter().enumerate();
    let lost = lost.filter(|(_, p)| p["name"].as_str().is_some_and(|name| declared.value(name).is_none()));
    for (i, param) in lost {
        let name = param["name"].as_str().unwrap_or("");
        let text = format!("{} isn't in the shader any more, so it does nothing.", words(name));
        note(ui, icons::WARNING, theme(ui).warn, &text);
        let same = |of: &Value| match (of, &param["value"]) {
            (Value::Array(a), Value::Array(b)) => a.len() == b.len(),
            (a, b) => std::mem::discriminant(a) == std::mem::discriminant(b),
        };
        let free: Vec<&str> = declared
            .values
            .iter()
            .filter(|v| entry(params, &v.name).is_none() && same(&values::usual(v)))
            .map(|v| v.name.as_str())
            .collect();
        ui.horizontal(|ui| {
            ui.add_space(26.0);
            if !free.is_empty() {
                let button = widgets::small_button(ui, &format!("Take It Over for  {}", icons::CARET_DOWN));
                let button = button.on_hover_text("It was renamed: another value gets what this one was");
                Popup::menu(&button).show(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for to in free {
                        if widgets::menu_item(ui, icons::ARROW_RIGHT, &words(to), None, true).clicked() {
                            let mut new = params.to_vec();
                            new[i]["name"] = to.into();
                            changed = Some(Changed {
                                label: format!("Take {} Over for {}", words(name), words(to)),
                                joins: None,
                                key: "params",
                                value: new.into(),
                            });
                            ui.close();
                        }
                    }
                });
            }
            if widgets::small_button(ui, "Remove").clicked() {
                let mut new = params.to_vec();
                new.remove(i);
                changed = Some(Changed {
                    label: format!("Remove {}", words(name)),
                    joins: None,
                    key: "params",
                    value: new.into(),
                });
            }
        });
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_as_usual_is_not_in_the_file() {
        let half = json!(0.5);
        let set = with(&[], "foam", &half, &json!(0.8));
        assert_eq!(set, [json!({ "name": "foam", "value": 0.8 })]);
        assert!(with(&set, "foam", &half, &half).is_empty());
    }
}
