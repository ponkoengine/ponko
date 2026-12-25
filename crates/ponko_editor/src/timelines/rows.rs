//! The rows of the panel: a part, and below it what it does.

use std::collections::BTreeSet;

use ponko::timeline::{KeyValue, Property};
use serde_json::Value;

use super::parts::{self, Who};
use super::{Timelines, file};
use crate::document::Document;
use crate::fields::number::short;
use crate::icons;

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// With the numbers of its tracks.
    Part(Vec<usize>),
    Track(usize),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub kind: Kind,
    /// What the file calls the part.
    pub part: String,
    pub who: Option<Who>,
    pub label: String,
    pub icon: &'static str,
    pub open: bool,
}

/// What the tracks of `list` are called.
pub fn title_of(list: &str) -> &'static str {
    match list {
        "sounds" => "Sounds",
        "clips" => "Clips",
        "shots" => "Camera",
        "events" => "Events",
        "captions" => "Captions",
        "timelines" => "Animations",
        _ => "Keys",
    }
}

pub fn icon_of(list: &str) -> &'static str {
    match list {
        "sounds" => icons::MUSIC_NOTES,
        "clips" => icons::PERSON,
        "shots" => icons::VIDEO_CAMERA,
        "events" => icons::FLAG_BANNER,
        "captions" => icons::CHAT_TEXT,
        "timelines" => icons::FILM_STRIP,
        _ => icons::ACTIVITY,
    }
}

/// What a track is called.
pub fn title(track: &Value) -> String {
    match track["value"].as_str() {
        Some(value) => value
            .parse::<Property>()
            .map_or_else(|_| value.to_string(), |value| parts::title(&value)),
        None => title_of(file::list_of(track)).to_string(),
    }
}

/// The rows of timeline `json` as it plays on `root` in `doc`.
pub fn of(json: &Value, timelines: &Timelines, found: Option<(&Document, &Who)>) -> Vec<Row> {
    let search: Vec<String> = timelines
        .search
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let mut order: Vec<(&str, Vec<usize>)> = Vec::new();
    for (at, track) in file::tracks(json).iter().enumerate() {
        let part = file::part(track);
        match order.iter_mut().find(|(of, _)| *of == part) {
            Some((_, tracks)) => tracks.push(at),
            None => order.push((part, vec![at])),
        }
    }
    let mut rows = Vec::new();
    for (part, mut tracks) in order {
        let who = found.and_then(|(doc, root)| parts::find(doc, root, part));
        let label = match (&who, found) {
            (Some(who), Some((doc, _))) => parts::label(doc, who),
            _ if part.is_empty() => "Itself".to_string(),
            _ => part.trim_start_matches('/').to_string(),
        };
        if !search.is_empty() {
            let whole = format!("{part} {label}").to_lowercase();
            tracks.retain(|at| {
                let track = &file::tracks(json)[*at];
                let words = format!("{whole} {} {}", title(track), track["value"]).to_lowercase();
                search.iter().all(|word| words.contains(word))
            });
            if tracks.is_empty() {
                continue;
            }
        }
        let open = !search.is_empty() || !timelines.shut.contains(part);
        rows.push(Row {
            kind: Kind::Part(tracks.clone()),
            part: part.to_string(),
            who: who.clone(),
            label,
            icon: if part.is_empty() {
                icons::FILM_STRIP
            } else {
                icons::CUBE
            },
            open,
        });
        if open {
            rows.extend(tracks.into_iter().map(|at| {
                let track = &file::tracks(json)[at];
                Row {
                    kind: Kind::Track(at),
                    part: part.to_string(),
                    who: who.clone(),
                    label: title(track),
                    icon: icon_of(file::list_of(track)),
                    open: true,
                }
            }));
        }
    }
    rows
}

impl Row {
    /// The tracks it is about.
    pub fn tracks(&self) -> BTreeSet<usize> {
        match &self.kind {
            Kind::Part(all) => all.iter().copied().collect(),
            Kind::Track(at) => [*at].into(),
        }
    }
}

/// A value in few letters: `1.5  0  2`, `45°`, `yes`.
pub fn say(value: &KeyValue, of: Option<&Property>) -> String {
    let numbers = match value {
        KeyValue::Other(Value::Bool(yes)) => return if *yes { "yes" } else { "no" }.into(),
        KeyValue::Other(Value::String(text)) => return text.clone(),
        KeyValue::Other(_) => return "…".into(),
        KeyValue::Numbers(numbers) => numbers.numbers().to_vec(),
    };
    let round = |v: f32| short((f64::from(v) * 100.0).round() / 100.0);
    if of == Some(&Property::Rotation) {
        return match numbers[..] {
            [x, y, z, w] => {
                let (y, x, z) = glam::Quat::from_xyzw(x, y, z, w)
                    .normalize()
                    .to_euler(glam::EulerRot::YXZ);
                [x, y, z]
                    .map(|a| format!("{}°", a.to_degrees().round() + 0.0))
                    .join(" ")
            }
            _ => numbers
                .iter()
                .map(|a| format!("{}°", a.to_degrees().round() + 0.0))
                .collect::<Vec<_>>()
                .join(" "),
        };
    }
    numbers.iter().map(|v| round(*v)).collect::<Vec<_>>().join("  ")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn tracks_are_listed_by_their_part() {
        let json = json!({ "tracks": [
            { "part": "Hinge", "value": "rotation", "keys": [] },
            { "sounds": [] },
            { "part": "Hinge", "value": "PointLight3D.intensity", "keys": [] },
        ] });
        let mut timelines = Timelines::default();
        let labels = |timelines: &Timelines| {
            of(&json, timelines, None)
                .into_iter()
                .map(|row| row.label)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(&timelines),
            ["Hinge", "Rotation", "Point Light: intensity", "Itself", "Sounds"]
        );
        timelines.shut.insert("Hinge".into());
        assert_eq!(labels(&timelines), ["Hinge", "Itself", "Sounds"]);
        timelines.search = "hinge light".into();
        assert_eq!(labels(&timelines), ["Hinge", "Point Light: intensity"]);
    }

    #[test]
    fn values_are_said_shortly() {
        assert_eq!(say(&json!([1.5, 0, 2.123_456]).into(), None), "1.5  0  2.12");
        assert_eq!(say(&0.5_f32.into(), Some(&Property::Rotation)), "29°");
        assert_eq!(say(&json!(true).into(), None), "yes");
    }
}
