//! The inspector while keys are picked in the Animation panel: when they
//! are, what they say, and how the value goes on from them.

use eframe::egui::{RichText, ScrollArea, Ui};
use serde_json::{Map, Value, json};

use ponko::timeline::{KeyValue, Property};

use super::file::{self, Picks};
use super::{DRAG, Open, curve, edit, parts, rows, values};
use crate::document::Document;
use crate::editor::{Editor, Request};
use crate::fields::{self, Ask, Env, Field};
use crate::json::num;
use crate::log::Level as Weight;
use crate::panels::sections::{self, Part, body, hint};
use crate::schema::Catalog;
use crate::theme::{self, size, theme};
use crate::{icons, widgets};

/// What a cue is where its file says nothing.
fn usual(list: &str) -> Value {
    match list {
        "sounds" => json!({ "volume": 1.0, "within": null }),
        "clips" => json!({ "once": false }),
        "shots" => json!({ "from": null, "blend": 0.0 }),
        "events" => json!({ "only_when_seen": false }),
        "captions" => json!({ "speaker": "", "always": false }),
        _ => json!({}),
    }
}

/// How a value is written, and what its widget has to know.
struct Shape {
    component: String,
    path: String,
    schema: Value,
    /// As the component has it: the key's numbers are put into it.
    there: Value,
}

/// The part of `schema` that field `path` has.
fn inside(schema: &Value, path: &str) -> Option<Value> {
    path.split('.').try_fold(schema.clone(), |at, name| {
        let at = fields::optional(&at).cloned().unwrap_or(at);
        let next = match name.parse::<usize>() {
            Ok(i) => at["prefixItems"].get(i).unwrap_or(&at["items"]),
            Err(_) => &at["properties"][name],
        };
        (!next.is_null()).then(|| next.clone())
    })
}

fn shape(catalog: &Catalog, found: Option<(&Document, &parts::Who)>, value: &Property, now: &KeyValue) -> Shape {
    let numbers = match now {
        KeyValue::Numbers(numbers) => numbers.numbers().len(),
        KeyValue::Other(_) => 0,
    };
    let of = |component: &str, path: &str| catalog.get(component).and_then(|c| inside(c.schema.as_ref()?, path));
    let own = |component: &str, path: &str, there: Value| {
        Some(Shape {
            schema: of(component, path)?,
            component: component.into(),
            path: path.into(),
            there,
        })
    };
    let solid = |flat: usize| if numbers == flat { "Transform2D" } else { "Transform3D" };
    let known = match value {
        Property::Position => own(solid(2), "position", Value::Null),
        Property::Scale => own(solid(2), "scale", Value::Null),
        Property::Rotation if numbers != 3 => own(solid(1), "rotation", Value::Null),
        Property::Color => own("Sprite", "color", json!({ "r": 1.0, "g": 1.0, "b": 1.0, "a": 1.0 })),
        Property::Field(_) => found.and_then(|(doc, who)| {
            let (component, at, there) = values::spot_of(catalog, doc, who, value)?;
            own(&component, &at[1..].replace('/', "."), there)
        }),
        _ => None,
    };
    known.unwrap_or_else(|| {
        let schema = match (value, now) {
            (Property::Alpha, _) => json!({ "type": "number", "minimum": 0.0, "x-ponko-range": [0.0, 1.0] }),
            (_, KeyValue::Other(Value::Bool(_))) => json!({ "type": "boolean" }),
            (_, KeyValue::Other(Value::String(_))) => json!({ "type": "string" }),
            _ if (2..=4).contains(&numbers) => {
                json!({ "type": "array", "items": { "type": "number" }, "minItems": numbers, "maxItems": numbers })
            }
            _ => json!({ "type": "number" }),
        };
        Shape {
            component: String::new(),
            path: "is".into(),
            schema,
            there: Value::Null,
        }
    })
}

/// The names of the clips that `who` can play.
fn clips(editor: &Editor, doc: &Document, who: &parts::Who) -> Vec<String> {
    let Some(project) = &editor.project else {
        return Vec::new();
    };
    let of = |component: &str, field: &str| {
        let own = parts::component(doc, who, component)?;
        own[field].as_str().filter(|file| !file.is_empty()).map(str::to_string)
    };
    let json = |file: &str| {
        let bytes = crate::live::read(&project.file(file)).ok()?;
        serde_json::from_slice::<Value>(&bytes).ok()
    };
    if parts::component(doc, who, "CharacterAnimator").is_some()
        && let Some(model) = of("Model", "mesh")
    {
        let contents = crate::pieces::Contents::read(&project.file(&model)).unwrap_or_default();
        return contents.clips.into_iter().map(|(name, _)| name).collect();
    }
    let file = of("SpriteAnimator", "file").or_else(|| of("Skeleton2D", "file"));
    let Some(json) = file.and_then(|file| json(&file)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = Vec::new();
    for list in [&json["clips"], &json["animations"], &json["meta"]["frameTags"]] {
        if let Some(map) = list.as_object() {
            names.extend(map.keys().cloned());
        }
        let all = list.as_array().into_iter().flatten();
        names.extend(all.filter_map(|one| one["name"].as_str().map(str::to_string)));
    }
    names
}

/// The schema of a cue, with names to choose from where they are known.
fn cue_schema(editor: &Editor, open: &Open, list: &str, track: &Value, cue: &Value) -> Option<Value> {
    let whole = editor.catalog.file(file::FORMAT)?;
    let of = &whole["properties"]["tracks"]["items"]["properties"][list];
    let mut schema = fields::optional(of).unwrap_or(of)["items"].clone();
    let (Some(level), Some(root)) = (editor.level(), &open.root) else {
        return Some(schema);
    };
    let who = parts::find(&level.doc, root, file::part(track));
    let (field, mut names) = match list {
        "clips" => ("clip", who.map_or_else(Vec::new, |who| clips(editor, &level.doc, &who))),
        "timelines" => {
            let all = who.map_or_else(Vec::new, |who| super::entries(&level.doc, &who));
            let names = all.iter().filter_map(|one| one["name"].as_str());
            (
                "play",
                names.filter(|name| !name.is_empty()).map(str::to_string).collect(),
            )
        }
        "shots" => {
            let doc = &level.doc;
            let shots = parts::everybody(doc).filter(|who| {
                ["CameraShot", "Camera3D", "Camera2D"]
                    .iter()
                    .any(|name| parts::component(doc, who, name).is_some())
            });
            ("from", shots.filter_map(|who| parts::path(doc, root, &who)).collect())
        }
        _ => return Some(schema),
    };
    if let Some(now) = cue[field].as_str().filter(|now| !names.iter().any(|name| name == now)) {
        names.push(now.to_string());
    }
    if !names.is_empty() && !(names.len() == 1 && names[0].is_empty()) {
        let about = schema["properties"][field]["description"].clone();
        let choice = json!({ "type": "string", "enum": names });
        schema["properties"][field] = match list {
            "shots" => json!({ "anyOf": [choice, { "type": "null" }], "description": about }),
            _ => json!({ "type": "string", "enum": names, "description": about }),
        };
    }
    Some(schema)
}

/// Shows what is picked; `false` if nothing is.
pub fn inspect(ui: &mut Ui, editor: &mut Editor) -> bool {
    let picked = |open: &Open| !open.picks.is_empty() && open.problem.is_none();
    let Some(open) = editor.timelines.open.take_if(|open| picked(open)) else {
        return false;
    };
    let done = ScrollArea::vertical()
        .auto_shrink(false)
        .id_salt("keys")
        .show(ui, |ui| ui.push_id(&open.picks, |ui| show(ui, editor, &open)).inner);
    editor.timelines.open = Some(open);
    match done.inner {
        Done::Nothing => {}
        Done::Cancel => {
            let file = editor
                .timelines
                .open
                .as_ref()
                .map(|open| open.file.clone())
                .unwrap_or_default();
            if let Ok(sheet) = editor.sheet(&file) {
                sheet.cancel();
            }
        }
        Done::Edit(label, json, picks) => edit(editor, label, Some(DRAG ^ 1), |now, _| {
            *now = json;
            picks
        }),
        Done::Once(label, json, picks) => edit(editor, label, None, |now, _| {
            *now = json;
            picks
        }),
        Done::Command(id) => editor.request(Request::Command(id)),
    }
    true
}

enum Done {
    Nothing,
    Cancel,
    Edit(String, Value, Picks),
    Once(String, Value, Picks),
    Command(&'static str),
}

fn show(ui: &mut Ui, editor: &mut Editor, open: &Open) -> Done {
    let t = theme(ui);
    let many = open.picks.len();
    let first = *open.picks.first().expect("something is picked");
    let track = &file::tracks(&open.json)[first.0];
    let list = file::list_of(track);
    let is_key = track.get("value").is_some();
    let title = match many {
        1 if is_key => rows::title(track),
        1 => one_of(list).to_string(),
        many => format!("{many} keys"),
    };
    let mut done = Done::Nothing;
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(12.0);
        let icon = if many == 1 {
            rows::icon_of(list)
        } else {
            icons::SELECTION_ALL
        };
        ui.label(RichText::new(icon).size(size::ICON).color(t.text_dim));
        ui.label(RichText::new(title).font(theme::medium(size::BODY)).color(t.text));
        if many == 1 {
            let part = file::part(track).trim_start_matches('/');
            let of = if part.is_empty() {
                String::new()
            } else {
                format!("of {part}")
            };
            ui.label(RichText::new(of).size(size::SMALL).color(t.text_dim));
        }
        ui.with_layout(eframe::egui::Layout::right_to_left(eframe::egui::Align::Center), |ui| {
            ui.add_space(8.0);
            if widgets::icon_button(ui, icons::TRASH, false, "Delete").clicked() {
                done = Done::Command("edit.delete");
            }
        });
    });
    ui.add_space(6.0);
    let mut kept = std::mem::take(&mut editor.workspace.fields);
    let part = |key, icon, title| Part {
        key,
        icon,
        title,
        about: "",
        reset: None,
        open: true,
    };
    if many == 1 {
        let what = part(
            "timeline/what",
            rows::icon_of(list),
            if is_key { "Key" } else { "What It Does" },
        );
        if sections::head(ui, &mut kept.open, &what).open {
            let now = if is_key {
                key(ui, editor, open, first, &mut kept)
            } else {
                cue(ui, editor, open, first, &mut kept)
            };
            if !matches!(now, Done::Nothing) {
                done = now;
            }
        }
    } else {
        body(ui, |ui| {
            hint(
                ui,
                "Drag them together, or stretch them by the ends of the line above them.",
            )
        });
    }
    // The curve: of the keys, or of how a camera goes to its place.
    let keys: Picks = open
        .picks
        .iter()
        .copied()
        .filter(|(track, _)| has_value(open, *track))
        .collect();
    let shot = many == 1
        && list == "shots"
        && file::get(&open.json, first).is_some_and(|shot| shot["blend"].as_f64() > Some(0.0));
    if (!keys.is_empty() || shot)
        && sections::head(
            ui,
            &mut kept.open,
            &part("timeline/curve", icons::ACTIVITY, "How It Goes On"),
        )
        .open
    {
        body(ui, |ui| {
            let of = keys.first().copied().unwrap_or(first);
            let now = file::get(&open.json, of).unwrap_or(&Value::Null);
            let (now, names) = if shot {
                let ease = if now["ease"].is_null() {
                    json!("in_out")
                } else {
                    now["ease"].clone()
                };
                (ease, &curve::CURVES[1..7])
            } else {
                (now["curve"].clone(), &curve::CURVES[..])
            };
            let last = !shot && many == 1 && file::on(&file::tracks(&open.json)[of.0]).len() == of.1 + 1;
            if last {
                hint(
                    ui,
                    "This is the last key: it goes on from here once there is another one.",
                );
            }
            if let Some((new, drags)) = curve::ui(ui, &now, names) {
                let mut json = open.json.clone();
                if shot {
                    change(&mut json, first, |cue| {
                        if new == "in_out" {
                            cue.remove("ease");
                        } else {
                            cue.insert("ease".into(), new.clone());
                        }
                    });
                } else {
                    file::set_curve(&mut json, &keys, (new != "smooth").then_some(&new));
                }
                let label = "Change the Curve".to_string();
                done = if drags {
                    Done::Edit(label, json, open.picks.clone())
                } else {
                    Done::Once(label, json, open.picks.clone())
                };
            }
        });
    }
    editor.workspace.fields = kept;
    done
}

fn has_value(open: &Open, track: usize) -> bool {
    file::tracks(&open.json)
        .get(track)
        .is_some_and(|track| track.get("value").is_some())
}

/// One thing of a list, as people call it.
fn one_of(list: &str) -> &'static str {
    match list {
        "sounds" => "Sound",
        "clips" => "Clip",
        "shots" => "Camera",
        "events" => "Event",
        "captions" => "Caption",
        "timelines" => "Animation",
        _ => "Key",
    }
}

/// Changes the fields of one cue.
fn change(json: &mut Value, (track, index): file::Pick, change: impl FnOnce(&mut Map<String, Value>)) {
    let list = file::list_of(&file::tracks(json)[track]);
    if let Some(cue) = json["tracks"][track][list][index].as_object_mut() {
        change(cue);
    }
}

fn env<'e>(editor: &'e mut Editor, kept: &'e mut fields::Kept) -> Env<'e> {
    let mut env = Env::new(None, editor.project.as_ref(), &mut editor.thumbnails, kept);
    env.texts = Some(&editor.texts);
    env
}

/// The time of a cue, as one more field; what it is to be.
fn time(ui: &mut Ui, env: &mut Env, now: f32, long: f32) -> Option<f32> {
    let schema = json!({ "type": "number", "minimum": 0.0, "maximum": long, "x-ponko-unit": "s",
        "description": "When, in seconds." });
    let mut value = num(now);
    let mut field = Field::new("Timeline", &schema, None, env);
    let mut field = field.part("time", &schema);
    fields::show(ui, &mut field, &mut value).then(|| value.as_f64().unwrap_or(0.0) as f32)
}

/// One key of a value.
fn key(ui: &mut Ui, editor: &mut Editor, open: &Open, pick: file::Pick, kept: &mut fields::Kept) -> Done {
    let (track, index) = pick;
    let of = &file::tracks(&open.json)[track];
    let now = open.timeline.tracks.get(track).and_then(|track| match &track.kind {
        ponko::timeline::TrackKind::Value { keys, .. } => keys.get(index).cloned(),
        _ => None,
    });
    let (Some(value), Some(now)) = (file::property(of), now) else {
        return Done::Nothing;
    };
    let Shape {
        component,
        path,
        schema,
        there,
    } = {
        let found = editor.level().zip(open.root.as_ref());
        let who = found.and_then(|(level, root)| parts::find(&level.doc, root, file::part(of)));
        let found = editor.level().map(|level| &level.doc).zip(who.as_ref());
        shape(&editor.catalog, found, &value, &now.is)
    };
    let mut shown = there;
    if shown.is_null() {
        shown = file::written(&now.is);
    } else {
        now.is.put_in(&mut shown);
    }
    let long = file::seconds(&open.json);
    let mut at = None;
    let mut changed = false;
    let mut env = env(editor, kept);
    body(ui, |ui| {
        env.line_up(ui);
        at = time(ui, &mut env, now.at, long);
        let mut field = Field::new(&component, &schema, None, &mut env);
        let mut field = field.part(&path, &schema);
        field.label = Some("Value".into());
        changed = fields::show(ui, &mut field, &mut shown);
    });
    let (cancel, asks) = (env.cancel, std::mem::take(&mut env.asks));
    drop(env);
    answer(editor, asks);
    let mut json = open.json.clone();
    let label = format!("Change a Key of {}", parts::title(&value));
    match at {
        _ if cancel => Done::Cancel,
        Some(at) => {
            let picks = file::shift(&mut json, &open.picks, at - now.at);
            Done::Edit(label, json, picks)
        }
        None if changed => {
            let new = file::written(&KeyValue::from(shown));
            change(&mut json, pick, |key| drop(key.insert("is".into(), new)));
            Done::Edit(label, json, open.picks.clone())
        }
        None => Done::Nothing,
    }
}

/// One sound, caption, event and so on.
fn cue(ui: &mut Ui, editor: &mut Editor, open: &Open, pick: file::Pick, kept: &mut fields::Kept) -> Done {
    let track = &file::tracks(&open.json)[pick.0];
    let list = file::list_of(track);
    let Some(own) = file::get(&open.json, pick) else {
        return Done::Nothing;
    };
    let Some(schema) = cue_schema(editor, open, list, track, own) else {
        return Done::Nothing;
    };
    let usual = usual(list);
    let mut whole = usual.clone();
    if let (Some(whole), Some(own)) = (whole.as_object_mut(), own.as_object()) {
        whole.extend(own.clone());
    }
    let order = schema["x-ponko-order"].as_array().cloned().unwrap_or_else(|| {
        let names = schema["properties"].as_object().into_iter().flat_map(Map::keys);
        names.map(|name| json!(name)).collect()
    });
    let long = file::seconds(&open.json);
    let mut at = None;
    let mut changed = Vec::new();
    let mut env = env(editor, kept);
    body(ui, |ui| {
        env.line_up(ui);
        at = time(ui, &mut env, file::at(own), long);
        for name in order
            .iter()
            .filter_map(Value::as_str)
            .filter(|name| !["at", "ease"].contains(name))
        {
            let of = schema["properties"][name].clone();
            let mut field = Field::new("Timeline", &schema, Some(&usual), &mut env);
            let mut field = field.part(name, &of);
            if fields::show(ui, &mut field, &mut whole[name]) {
                changed.push(name.to_string());
            }
        }
        if list == "events" {
            hint(ui, "The game reads it: `for event in ctx.events::<TimelineEvent>()`.");
        }
        if list == "shots" {
            hint(
                ui,
                "The camera stands where this entity is and looks as it does. With none, it is the game's again.",
            );
        }
    });
    let (cancel, asks) = (env.cancel, std::mem::take(&mut env.asks));
    drop(env);
    answer(editor, asks);
    let mut json = open.json.clone();
    let label = format!("Change a {}", one_of(list));
    if cancel {
        return Done::Cancel;
    }
    if let Some(to) = at {
        let picks = file::shift(&mut json, &open.picks, to - file::at(own));
        return Done::Edit(label, json, picks);
    }
    if changed.is_empty() {
        return Done::Nothing;
    }
    change(&mut json, pick, |cue| {
        for name in changed {
            if usual
                .get(&name)
                .is_some_and(|usual| !fields::differs(usual, &whole[&name]))
            {
                cue.remove(&name);
            } else {
                cue.insert(name.clone(), whole[&name].clone());
            }
        }
    });
    Done::Edit(label, json, open.picks.clone())
}

fn answer(editor: &mut Editor, asks: Vec<Ask>) {
    for ask in asks {
        match ask {
            Ask::Show(name) => {
                editor.show_in_files = Some(name);
                editor.request(Request::Panel("files"));
            }
            Ask::Say(text) => editor.toast(Weight::Info, text),
            Ask::Hear(name) => super::hear(editor, &name),
            Ask::Text(key) => {
                editor.texts.go = Some((key, 0));
                editor.request(Request::Panel("texts"));
            }
            _ => {}
        }
    }
}
