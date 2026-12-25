//! The file of a timeline and every change of it. Its tracks are kept in the
//! order somebody gave them, what is on them in the order of its time.

use std::collections::BTreeSet;

use ponko::timeline::{KeyValue, Property};
use serde_json::{Map, Value, json};

use crate::json::num;

/// What the file says its format is.
pub const FORMAT: &str = "ponko-timeline";

/// The lists a track can have, one of them each.
pub const LISTS: [&str; 7] = ["keys", "sounds", "clips", "shots", "events", "captions", "timelines"];

/// Times that differ by less are the same.
pub const SAME: f32 = 5e-4;

/// Something on a track: the number of the track, and its number on it.
pub type Pick = (usize, usize);
pub type Picks = BTreeSet<Pick>;

/// A timeline with nothing in it.
pub fn new(seconds: f32) -> Value {
    json!({ "format": FORMAT, "seconds": num(seconds), "tracks": [] })
}

/// A time as it is written: no finer than a ten-thousandth.
pub fn round(time: f32) -> f32 {
    ((time * 1e4).round() / 1e4).max(0.0)
}

pub fn tracks(file: &Value) -> &[Value] {
    file["tracks"].as_array().map_or(&[], Vec::as_slice)
}

fn tracks_mut(file: &mut Value) -> &mut Vec<Value> {
    if !file["tracks"].is_array() {
        file["tracks"] = json!([]);
    }
    file["tracks"].as_array_mut().expect("set just above")
}

pub fn seconds(file: &Value) -> f32 {
    file["seconds"].as_f64().unwrap_or(0.0) as f32
}

/// Which list `track` has.
pub fn list_of(track: &Value) -> &'static str {
    LISTS.into_iter().find(|list| track[*list].is_array()).unwrap_or("keys")
}

/// What is on `track`.
pub fn on(track: &Value) -> &[Value] {
    track[list_of(track)].as_array().map_or(&[], Vec::as_slice)
}

fn on_mut(track: &mut Value) -> &mut Vec<Value> {
    let list = list_of(track);
    if !track[list].is_array() {
        track[list] = json!([]);
    }
    track[list].as_array_mut().expect("set just above")
}

pub fn at(cue: &Value) -> f32 {
    cue["at"].as_f64().unwrap_or(0.0) as f32
}

pub fn get(file: &Value, (track, index): Pick) -> Option<&Value> {
    on(tracks(file).get(track)?).get(index)
}

pub fn part(track: &Value) -> &str {
    track["part"].as_str().unwrap_or("")
}

/// The value that a track with keys changes.
pub fn property(track: &Value) -> Option<Property> {
    track["value"].as_str()?.parse().ok()
}

/// Puts everything in the order of its time; where `picks` are then.
pub fn sort(file: &mut Value, picks: &Picks) -> Picks {
    let mut out = Picks::new();
    for (t, track) in tracks_mut(file).iter_mut().enumerate() {
        let list = on_mut(track);
        let mut all: Vec<(usize, Value)> = std::mem::take(list).into_iter().enumerate().collect();
        all.sort_by(|a, b| at(&a.1).total_cmp(&at(&b.1)));
        for (now, (was, cue)) in all.into_iter().enumerate() {
            if picks.contains(&(t, was)) {
                out.insert((t, now));
            }
            list.push(cue);
        }
    }
    out
}

/// Has the timeline be as long as what is on it.
fn fit(file: &mut Value) {
    let last = tracks(file).iter().flat_map(on).map(at).fold(0.0, f32::max);
    if last > seconds(file) {
        file["seconds"] = num(last);
    }
}

/// The track of `value` for `part`.
pub fn track_of(file: &Value, part: &str, value: &Property) -> Option<usize> {
    let is = |track: &Value| self::part(track) == part && property(track).as_ref() == Some(value);
    tracks(file).iter().position(is)
}

/// `value` as a file has it, with short numbers.
pub fn written(value: &KeyValue) -> Value {
    fn tidy(value: &mut Value) {
        match value {
            Value::Number(n) if n.is_f64() => *value = num(n.as_f64().unwrap_or(0.0) as f32),
            Value::Array(list) => list.iter_mut().for_each(tidy),
            Value::Object(map) => map.values_mut().for_each(tidy),
            _ => {}
        }
    }
    let mut out = serde_json::to_value(value).unwrap_or_default();
    tidy(&mut out);
    out
}

/// Has `value` of `part` be `is` at `time`. A new track begins with
/// `before`, what it was until then.
pub fn set_key(
    file: &mut Value,
    part: &str,
    value: &Property,
    time: f32,
    is: &KeyValue,
    before: Option<&KeyValue>,
) -> Pick {
    let time = round(time);
    let track = track_of(file, part, value).unwrap_or_else(|| {
        let mut track = Map::new();
        if !part.is_empty() {
            track.insert("part".into(), part.into());
        }
        track.insert("value".into(), value.to_string().into());
        track.insert("keys".into(), json!([]));
        if let Some(before) = before.filter(|_| time > SAME) {
            track["keys"] = json!([{ "at": 0.0, "is": written(before) }]);
        }
        // Beside the others of this part.
        let all = tracks_mut(file);
        let beside = all.iter().rposition(|track| self::part(track) == part);
        let at = beside.map_or(all.len(), |at| at + 1);
        all.insert(at, Value::Object(track));
        at
    });
    let list = on_mut(&mut tracks_mut(file)[track]);
    let index = if let Some(there) = list.iter().position(|key| (at(key) - time).abs() < SAME) {
        list[there]["is"] = written(is);
        there
    } else {
        let index = list.partition_point(|key| at(key) < time);
        // A new one in between goes on as the one before it does.
        let mut key = json!({ "at": num(time), "is": written(is) });
        let before = index.checked_sub(1).and_then(|i| list[i].get("curve")).cloned();
        if let Some(curve) = before.filter(|_| index < list.len()) {
            key["curve"] = curve;
        }
        list.insert(index, key);
        index
    };
    fit(file);
    (track, index)
}

/// Puts `cue` on `track` at `time`.
pub fn add_cue(file: &mut Value, track: usize, time: f32, mut cue: Value) -> Option<Pick> {
    let time = round(time);
    cue["at"] = num(time);
    let list = on_mut(tracks_mut(file).get_mut(track)?);
    let index = list.partition_point(|there| at(there) <= time);
    list.insert(index, cue);
    fit(file);
    Some((track, index))
}

/// Adds a track of `list` for `part`, after the others of it; its number.
pub fn add_track(file: &mut Value, part: &str, list: &str) -> usize {
    let mut track = Map::new();
    if !part.is_empty() {
        track.insert("part".into(), part.into());
    }
    track.insert(list.into(), json!([]));
    let all = tracks_mut(file);
    let beside = all.iter().rposition(|track| self::part(track) == part);
    let at = beside.map_or(all.len(), |at| at + 1);
    all.insert(at, Value::Object(track));
    at
}

/// Takes away `picks`, and the tracks of values that have no key after it.
pub fn remove(file: &mut Value, picks: &Picks) {
    let all = tracks_mut(file);
    for &(track, index) in picks.iter().rev() {
        if let Some(track) = all.get_mut(track)
            && index < on(track).len()
        {
            on_mut(track).remove(index);
        }
    }
    let mut number = 0;
    all.retain(|track| {
        let touched = picks.iter().any(|(t, _)| *t == number);
        number += 1;
        !(touched && track.get("value").is_some() && on(track).is_empty())
    });
}

/// Takes away whole tracks.
pub fn remove_tracks(file: &mut Value, gone: &BTreeSet<usize>) {
    let mut number = 0;
    tracks_mut(file).retain(|_| {
        number += 1;
        !gone.contains(&(number - 1))
    });
}

/// Gives `picks` other times, by what each has; where they are then. A key
/// that comes to where another is takes its place.
fn retime(file: &mut Value, picks: &Picks, to: impl Fn(f32) -> f32) -> Picks {
    let all = tracks_mut(file);
    for &(track, index) in picks {
        if let Some(cue) = all.get_mut(track).and_then(|track| on_mut(track).get_mut(index)) {
            let time = round(to(at(cue)));
            cue["at"] = num(time);
        }
    }
    let mut kept = Picks::new();
    for (t, track) in all.iter_mut().enumerate() {
        let is_value = track.get("value").is_some();
        let list = on_mut(track);
        let times: Vec<f32> = list
            .iter()
            .enumerate()
            .filter(|(i, _)| picks.contains(&(t, *i)))
            .map(|(_, cue)| at(cue))
            .collect();
        if times.is_empty() {
            continue;
        }
        let mut index = 0;
        let mut left = 0;
        list.retain(|cue| {
            let picked = picks.contains(&(t, index));
            index += 1;
            let covered = is_value && !picked && times.iter().any(|time| (at(cue) - time).abs() < SAME);
            if picked {
                kept.insert((t, left));
            }
            left += usize::from(!covered);
            !covered
        });
    }
    let kept = sort(file, &kept);
    fit(file);
    kept
}

/// Moves `picks` by `by` seconds, none to before the start.
pub fn shift(file: &mut Value, picks: &Picks, by: f32) -> Picks {
    let first = picks.iter().filter_map(|pick| get(file, *pick)).map(at);
    let by = by.max(-first.fold(f32::INFINITY, f32::min));
    retime(file, picks, |time| time + by)
}

/// Has `picks` be `by` times as far from `about`.
pub fn stretch(file: &mut Value, picks: &Picks, about: f32, by: f32) -> Picks {
    retime(file, picks, |time| about + (time - about) * by)
}

/// The first and the last time of `picks`.
pub fn span(file: &Value, picks: &Picks) -> Option<[f32; 2]> {
    let times = picks.iter().filter_map(|pick| get(file, *pick)).map(at);
    let span = times.fold([f32::INFINITY, f32::NEG_INFINITY], |[a, b], t| [a.min(t), b.max(t)]);
    (span[0] <= span[1]).then_some(span)
}

/// `picks` as tracks of their own that begin at 0.
pub fn copied(file: &Value, picks: &Picks) -> Value {
    let from = span(file, picks).map_or(0.0, |span| span[0]);
    let mut out = Vec::new();
    for (t, track) in tracks(file).iter().enumerate() {
        let of_track: Vec<Value> = on(track)
            .iter()
            .enumerate()
            .filter(|(i, _)| picks.contains(&(t, *i)))
            .map(|(_, cue)| {
                let mut cue = cue.clone();
                cue["at"] = num(round(at(&cue) - from));
                cue
            })
            .collect();
        if !of_track.is_empty() {
            let (list, mut track) = (list_of(track), track.clone());
            track[list] = Value::Array(of_track);
            out.push(track);
        }
    }
    Value::Array(out)
}

/// Puts what was copied at `time`, on the tracks it is from, or on new ones.
/// With `part`, all of it is for that one. Where it is then.
pub fn paste(file: &mut Value, copied: &Value, time: f32, part: Option<&str>) -> Picks {
    let mut picks = Picks::new();
    for track in copied.as_array().into_iter().flatten() {
        let part = part.unwrap_or_else(|| self::part(track));
        let list = list_of(track);
        let same = |there: &Value| {
            self::part(there) == part && list_of(there) == list && there.get("value") == track.get("value")
        };
        let all = tracks_mut(file);
        let to = all.iter().position(same).unwrap_or_else(|| {
            let mut new = track.clone();
            new[list] = json!([]);
            match new.as_object_mut() {
                Some(new) if part.is_empty() => drop(new.remove("part")),
                Some(new) => drop(new.insert("part".into(), part.into())),
                None => {}
            }
            all.push(new);
            all.len() - 1
        });
        let is_value = track.get("value").is_some();
        for cue in on(track) {
            let time = round(time + at(cue));
            let mut cue = cue.clone();
            cue["at"] = num(time);
            let there = on_mut(&mut all[to]);
            if is_value && let Some(same) = there.iter().position(|key| (at(key) - time).abs() < SAME) {
                there[same] = cue;
                picks.insert((to, same));
                continue;
            }
            let index = there.partition_point(|other| at(other) <= time);
            there.insert(index, cue);
            // Those behind it moved on by one.
            picks = picks
                .into_iter()
                .map(|(t, i)| (t, i + usize::from(t == to && i >= index)))
                .collect();
            picks.insert((to, index));
        }
    }
    fit(file);
    picks
}

/// Has the tracks of `from` be about `to`. With what is below it: `Door/Knob`
/// goes along with `Door`.
pub fn retarget(file: &mut Value, from: &str, to: &str) {
    for track in tracks_mut(file) {
        let part = part(track);
        let below = part.strip_prefix(from).and_then(|rest| rest.strip_prefix('/'));
        let new = match below {
            _ if part == from => to.to_string(),
            Some(rest) if !from.is_empty() && to.is_empty() => rest.to_string(),
            Some(rest) if !from.is_empty() => format!("{to}/{rest}"),
            _ => continue,
        };
        let Some(track) = track.as_object_mut() else { continue };
        if new.is_empty() {
            track.remove("part");
        } else {
            track.insert("part".into(), new.into());
        }
    }
}

pub fn is_muted(track: &Value) -> bool {
    track["muted"] == true
}

pub fn mute(file: &mut Value, which: &BTreeSet<usize>, muted: bool) {
    for (_, track) in tracks_mut(file)
        .iter_mut()
        .enumerate()
        .filter(|(t, _)| which.contains(t))
    {
        let Some(track) = track.as_object_mut() else { continue };
        if muted {
            track.insert("muted".into(), true.into());
        } else {
            track.remove("muted");
        }
    }
}

/// Has every key of `picks` go on by `curve`; `None` is smoothly.
pub fn set_curve(file: &mut Value, picks: &Picks, curve: Option<&Value>) {
    let all = tracks_mut(file);
    for &(track, index) in picks {
        let Some(track) = all.get_mut(track).filter(|track| track.get("value").is_some()) else {
            continue;
        };
        let Some(key) = on_mut(track).get_mut(index).and_then(Value::as_object_mut) else {
            continue;
        };
        match curve {
            Some(curve) => drop(key.insert("curve".into(), curve.clone())),
            None => drop(key.remove("curve")),
        }
    }
}

/// Makes the timeline `long` seconds; what is after that goes.
pub fn set_length(file: &mut Value, long: f32) {
    let long = round(long);
    file["seconds"] = num(long);
    for track in tracks_mut(file) {
        on_mut(track).retain(|cue| at(cue) <= long + SAME);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> Value {
        json!({ "format": FORMAT, "seconds": 2.0, "tracks": [
            { "part": "Hinge", "value": "rotation", "keys": [{ "at": 0.0, "is": 0.0 }, { "at": 1.0, "is": 1.5, "curve": "hold" }, { "at": 2.0, "is": 0.0 }] },
            { "sounds": [{ "at": 0.5, "file": "creak.ogg" }] },
        ] })
    }

    fn times(file: &Value, track: usize) -> Vec<f32> {
        on(&tracks(file)[track]).iter().map(at).collect()
    }

    fn picks(list: &[Pick]) -> Picks {
        list.iter().copied().collect()
    }

    #[test]
    fn a_first_key_keeps_what_was_there_before() {
        let mut file = file();
        let pick = set_key(
            &mut file,
            "Hinge",
            &Property::Alpha,
            0.7,
            &0.25.into(),
            Some(&1.0.into()),
        );
        // Beside the other of the hinge.
        assert_eq!(pick, (1, 1));
        assert_eq!(
            file["tracks"][1],
            json!({ "part": "Hinge", "value": "alpha", "keys": [{ "at": 0.0, "is": 1.0 }, { "at": 0.7, "is": 0.25 }] })
        );
        // At the same time it is the same key.
        assert_eq!(
            set_key(&mut file, "Hinge", &Property::Alpha, 0.7002, &0.5.into(), None),
            (1, 1)
        );
        assert_eq!(file["tracks"][1]["keys"][1]["is"], 0.5);
        // One in between goes on as the one before did, and one behind the
        // end makes it longer.
        set_key(&mut file, "Hinge", &Property::Rotation, 1.5, &1.0.into(), None);
        assert_eq!(
            file["tracks"][0]["keys"][2],
            json!({ "at": 1.5, "is": 1.0, "curve": "hold" })
        );
        set_key(&mut file, "Hinge", &Property::Alpha, 3.0, &1.0.into(), None);
        assert_eq!(seconds(&file), 3.0);
        ponko::timeline::Timeline::from_json(&file.to_string()).unwrap();
    }

    #[test]
    fn keys_move_together_and_past_each_other() {
        let base = file();
        let mut now = base.clone();
        let at = shift(&mut now, &picks(&[(0, 0), (1, 0)]), 1.25);
        assert_eq!((times(&now, 0), times(&now, 1)), (vec![1.0, 1.25, 2.0], vec![1.75]));
        assert_eq!(at, picks(&[(0, 1), (1, 0)]));
        // None goes before the start, and one that lands on another wins.
        let mut now = base.clone();
        shift(&mut now, &picks(&[(0, 1), (1, 0)]), -9.0);
        assert_eq!((times(&now, 0), times(&now, 1)), (vec![0.0, 0.5, 2.0], vec![0.0]));
        let mut now = base.clone();
        assert_eq!(shift(&mut now, &picks(&[(0, 1)]), 1.0), picks(&[(0, 1)]));
        assert_eq!(
            now["tracks"][0]["keys"],
            json!([{ "at": 0.0, "is": 0.0 }, { "at": 2.0, "is": 1.5, "curve": "hold" }])
        );
        let mut now = base;
        stretch(&mut now, &picks(&[(0, 0), (0, 1), (0, 2)]), 0.0, 1.5);
        assert_eq!((times(&now, 0), seconds(&now)), (vec![0.0, 1.5, 3.0], 3.0));
    }

    #[test]
    fn what_is_copied_can_go_to_another_time_or_part() {
        let mut file = file();
        let some = copied(&file, &picks(&[(0, 1), (0, 2), (1, 0)]));
        let at = paste(&mut file, &some, 2.0, None);
        assert_eq!(
            (times(&file, 0), times(&file, 1)),
            (vec![0.0, 1.0, 2.0, 2.5, 3.5], vec![0.5, 2.0])
        );
        assert_eq!(at, picks(&[(0, 3), (0, 4), (1, 1)]));
        paste(&mut file, &some, 0.0, Some("Other"));
        assert_eq!((part(&tracks(&file)[2]), times(&file, 2)), ("Other", vec![0.5, 1.5]));
    }

    #[test]
    fn a_track_of_values_goes_with_its_last_key() {
        let mut file = file();
        remove(&mut file, &picks(&[(0, 0), (0, 1), (0, 2), (1, 0)]));
        assert_eq!(file["tracks"], json!([{ "sounds": [] }]));
    }

    #[test]
    fn a_part_that_is_called_otherwise_takes_what_is_below_it_along() {
        let mut file = json!({ "tracks": [{ "part": "Door/Knob", "events": [] }, { "part": "Door", "events": [] }, { "part": "Doorway", "events": [] }] });
        retarget(&mut file, "Door", "Gate");
        let parts: Vec<&str> = tracks(&file).iter().map(part).collect();
        assert_eq!(parts, ["Gate/Knob", "Gate", "Doorway"]);
        retarget(&mut file, "Gate", "");
        let parts: Vec<&str> = tracks(&file).iter().map(part).collect();
        assert_eq!(parts, ["Knob", "", "Doorway"]);
    }
}
