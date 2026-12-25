//! Animations and cutscenes. The Animation panel (`panel.rs`) has the tracks
//! of a timeline over its seconds, the file it edits is in `file.rs`, and
//! what the level looks like at a moment of it in `values.rs`: that is laid
//! over the level each frame ([`step`]), which doesn't change. While it
//! records, what somebody changes in the level becomes keys instead.

mod add;
mod commands;
mod curve;
mod curves;
pub mod file;
mod inspect;
mod lanes;
mod panel;
pub mod parts;
mod rows;
pub mod scene;
mod start;
pub mod values;
mod waves;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::SystemTime;

use ponko::timeline::{KeyValue, Property, Timeline};
use serde_json::{Value, json};

pub use commands::{can, run};
pub use inspect::inspect;

use crate::dock::Tab;
use crate::document::{Document, Id};
use crate::editor::Editor;
use crate::editors::track::Part;
use crate::fields::Keyed;
use crate::live;
use crate::posed::Catches;
use crate::schema::Catalog;
use crate::sheet::Sheet;
use file::Picks;
use parts::Who;
use values::{Found, Laying};

/// The steps that changes join while something is dragged.
pub const RECORD: u64 = 0x7265_636f_7264;
pub const DRAG: u64 = 0x6b65_7973;

/// How the timelines are looked at.
pub struct Timelines {
    pub open: Option<Open>,
    /// Times stick to round ones, to the cursor and to other keys.
    pub snaps: bool,
    /// Values as lines, not as keys.
    pub curves: bool,
    pub search: String,
    /// The parts whose tracks are folded away.
    pub shut: BTreeSet<String>,
    /// The field whose mark was clicked in the inspector: its component and
    /// its path.
    pub asked: Option<(String, String)>,
    found: Found,
    files: HashMap<String, Read>,
}

impl Default for Timelines {
    fn default() -> Self {
        Self {
            open: None,
            snaps: true,
            curves: false,
            search: String::new(),
            shut: BTreeSet::new(),
            asked: None,
            found: Found::default(),
            files: HashMap::new(),
        }
    }
}

/// A timeline that another one plays, as it was read.
struct Read {
    stamp: (u64, Option<SystemTime>, u64),
    timeline: Option<Arc<Timeline>>,
}

/// The timeline that is worked on.
pub struct Open {
    /// Its file in the assets.
    pub file: String,
    /// Whom it plays on in the level in front.
    pub root: Option<Who>,
    /// The level that is in.
    level: String,
    /// What was selected there last.
    selected: Option<Id>,
    /// Where the cursor is, in seconds.
    pub time: f32,
    pub playing: bool,
    /// Its sounds were begun with it.
    sounding: bool,
    pub speed: f32,
    pub recording: bool,
    /// What is in the file, everything in the order of its time.
    pub json: Value,
    /// The same for the engine; as it last could be read.
    pub timeline: Arc<Timeline>,
    pub problem: Option<String>,
    version: Option<u64>,
    /// The keys and the cues that are picked.
    pub picks: Picks,
    /// The keyboard is for them.
    pub has_keys: bool,
    /// The part of the time that is shown.
    pub part: Part,
    /// Values that were changed without recording: they stay until the
    /// cursor moves, or become keys.
    pub loose: BTreeMap<(Id, String), KeyValue>,
    laid: Option<Laid>,
}

/// What the level was last posed from.
#[derive(PartialEq)]
struct Laid {
    version: Option<u64>,
    time: u32,
    revision: u64,
    root: Option<Who>,
    recording: bool,
    loose: usize,
    files: u64,
}

impl Open {
    pub fn new(file: &str) -> Self {
        Self {
            file: file.to_string(),
            root: None,
            level: String::new(),
            selected: None,
            time: 0.0,
            playing: false,
            sounding: false,
            speed: 1.0,
            recording: false,
            json: file::new(1.0),
            timeline: Arc::default(),
            problem: None,
            version: None,
            picks: Picks::new(),
            has_keys: false,
            part: Part::default(),
            loose: BTreeMap::new(),
            laid: None,
        }
    }

    /// Goes to `time`. What was changed there and has no key goes.
    pub fn go_to(&mut self, time: f32) {
        let time = file::round(time.min(file::seconds(&self.json).max(0.0)));
        if time.to_bits() != self.time.to_bits() {
            self.time = time;
            self.loose.clear();
        }
    }

    /// Takes over what is in the file now.
    fn read(&mut self, sheet: &Sheet) {
        if self.version == Some(sheet.version) {
            return;
        }
        self.version = Some(sheet.version);
        self.problem.clone_from(&sheet.broken);
        if self.problem.is_some() {
            return;
        }
        let mut json = sheet.value().clone();
        file::sort(&mut json, &Picks::new());
        match Timeline::from_json(&json.to_string()) {
            Ok(timeline) => {
                self.timeline = Arc::new(timeline);
                self.json = json;
                self.picks.retain(|pick| file::get(&self.json, *pick).is_some());
            }
            Err(why) => self.problem = Some(why.to_string()),
        }
    }
}

/// Opens timeline `file` in the panel, or lets go of the one that is open.
pub fn open(editor: &mut Editor, file: &str) {
    if editor.timelines.open.as_ref().is_some_and(|open| open.file == file) {
        return;
    }
    close(editor);
    editor.timelines.open = Some(Open::new(file));
    editor.sheets.front = Some(file.to_string());
    editor.request(crate::editor::Request::Panel(PANEL));
}

/// The id of the panel.
pub const PANEL: &str = "timeline";

/// `tab` was pressed: whom the keyboard and undo are for. Whether that is
/// the timeline.
pub fn pressed(editor: &mut Editor, tab: &Tab) -> bool {
    let Some(open) = &mut editor.timelines.open else {
        return false;
    };
    let Tab::Panel(id) = tab else {
        open.has_keys = false;
        open.picks.clear();
        if matches!(tab, Tab::Level(_)) && open.recording {
            editor.sheets.front = Some(open.file.clone());
            return true;
        }
        return false;
    };
    match id.as_str() {
        PANEL => open.has_keys = true,
        // It shows what is picked in the panel.
        "inspector" if open.recording || !open.picks.is_empty() => {}
        "hierarchy" | "files" => {
            open.has_keys = false;
            open.picks.clear();
            if !open.recording || id != "hierarchy" {
                return false;
            }
        }
        _ => return false,
    }
    editor.sheets.front = Some(open.file.clone());
    true
}

pub fn close(editor: &mut Editor) {
    if let Some(open) = editor.timelines.open.take()
        && editor.sheets.front.as_ref() == Some(&open.file)
    {
        editor.sheets.front = None;
    }
    for level in &mut editor.levels {
        if let Some(stage) = level.parts().2 {
            stage.stop_cues();
        }
    }
    lift(editor);
}

/// Plays the sound of file `name`, or stops it.
fn hear(editor: &mut Editor, name: &str) {
    let done = editor
        .level_mut()
        .and_then(|level| level.parts().2)
        .map(|stage| stage.hear(name));
    if let Some(Err(why)) = done {
        editor.toast(crate::log::Level::Error, format!("Can't play {name}: {why}"));
    }
}

/// Shows the levels as they are, for a change that is about them. The next
/// frame shows the moment again.
pub fn lift(editor: &mut Editor) {
    for level in &mut editor.levels {
        level.doc.unpose();
    }
}

/// Changes the timeline that is open; `change` says which keys are picked
/// then.
pub fn edit(
    editor: &mut Editor,
    label: impl Into<String>,
    joins: Option<u64>,
    change: impl FnOnce(&mut Value, &Picks) -> Picks,
) {
    let Some(mut open) = editor.timelines.open.take() else {
        return;
    };
    if open.problem.is_none() {
        let mut json = open.json.clone();
        open.picks = change(&mut json, &open.picks);
        put(editor, &mut open, label, joins, json);
    }
    editor.timelines.open = Some(open);
}

fn put(editor: &mut Editor, open: &mut Open, label: impl Into<String>, joins: Option<u64>, json: Value) {
    editor.sheets.front = Some(open.file.clone());
    if let Ok(sheet) = editor.sheet(&open.file) {
        sheet.edit(label, joins, json);
        open.read(sheet);
    }
    editor.ctx.request_repaint();
}

/// The entities and parts of `doc` that have `file` among their timelines.
fn players(doc: &Document, file: &str) -> impl Iterator<Item = Who> {
    parts::everybody(doc).filter(move |who| plays(doc, who, file))
}

/// Whether `who` has `file` among its timelines.
pub fn plays(doc: &Document, who: &Who, file: &str) -> bool {
    entries(doc, who).iter().any(|one| one["file"] == file)
}

/// The timelines of `who`: their names, their files and when they play.
pub fn entries(doc: &Document, who: &Who) -> Vec<Value> {
    let all = parts::component(doc, who, "Timelines");
    all.and_then(|all| all.as_array().cloned()).unwrap_or_default()
}

/// Goes on with the timeline that is open; once a frame, before anything is
/// drawn.
pub fn step(editor: &mut Editor) {
    let Some(mut open) = editor.timelines.open.take() else {
        return;
    };
    let ctx = editor.ctx.clone();
    match editor.sheet(&open.file) {
        Ok(sheet) => open.read(sheet),
        Err(_) => {
            // The file is gone, and so is what it showed.
            lift(editor);
            return;
        }
    }
    let front = editor.level().map(|level| level.name.clone());
    for level in editor
        .levels
        .iter_mut()
        .filter(|level| Some(&level.name) != front.as_ref())
    {
        level.doc.unpose();
    }
    if let Some(mut level) = front.and_then(|name| editor.take_level(&name)) {
        bind(&mut open, &level);
        if let Some((component, path)) = editor.timelines.asked.take() {
            toggle(editor, &mut open, &mut level, &component, &path);
        }
        let posed = level.doc.posed_mut();
        let caught = posed.take_caught();
        if std::mem::take(&mut posed.cancelled) {
            open.loose.clear();
            if open.recording
                && let Ok(sheet) = editor.sheet(&open.file)
            {
                sheet.cancel();
                open.read(sheet);
            }
        }
        if !caught.is_empty() {
            open.playing = false;
            if open.recording {
                record(editor, &mut open, &mut level.doc, &caught);
            } else {
                for (id, word) in caught {
                    if let Ok(value) = word.parse()
                        && let Some(now) = values::read(&editor.catalog, &level.doc, &Who::Own(id), &value)
                    {
                        open.loose.insert((id, word), now);
                    }
                }
            }
        }
        let before = open.time;
        let was = std::mem::replace(&mut open.sounding, open.playing);
        if open.playing {
            let by = ctx.input(|i| i.stable_dt).min(0.1) * open.speed;
            play(&mut open, by);
            ctx.request_repaint();
            if editor.opens_programs {
                scene::hear(&open, &mut level, before, !was);
            }
        } else if was
            && open.time < file::seconds(&open.json) - file::SAME
            && let Some(stage) = level.parts().2
        {
            stage.stop_cues();
        }
        if let Some(true) = level.parts().2.map(crate::stage::Stage::plays_cues) {
            ctx.request_repaint();
        }
        lay(editor, &mut open, &mut level.doc);
        editor.put_level(level);
    } else {
        open.root = None;
    }
    editor.timelines.open = Some(open);
}

/// Lets `by` seconds pass.
fn play(open: &mut Open, by: f32) {
    let long = file::seconds(&open.json);
    let to = open.time + by;
    let time = if open.timeline.looping && long > 0.0 {
        to.rem_euclid(long)
    } else {
        open.playing = (0.0..long).contains(&to);
        to.clamp(0.0, long)
    };
    open.loose.clear();
    open.time = time;
}

/// Finds whom the timeline plays on: the selected one if it has it, or who
/// had it before, or anybody.
fn bind(open: &mut Open, level: &crate::level::Level) {
    let doc = &level.doc;
    let selected = level.selection.primary();
    let other = open.level != level.name;
    if other {
        open.level.clone_from(&level.name);
        open.root = None;
        open.loose.clear();
        open.recording = false;
    }
    if selected != open.selected || other {
        open.selected = selected;
        // Who is selected, or what that is a part of.
        let up = std::iter::successors(selected, |id| doc.entity(*id)?.parent()).take(256);
        if let Some(root) = up.map(Who::Own).find(|who| plays(doc, who, &open.file)) {
            open.root = Some(root);
        }
    }
    if !open.root.as_ref().is_some_and(|root| plays(doc, root, &open.file)) {
        open.root = players(doc, &open.file).next();
        open.recording &= open.root.is_some();
    }
}

/// Shows the level as it is at the cursor.
fn lay(editor: &mut Editor, open: &mut Open, doc: &mut Document) {
    let now = |open: &Open, doc: &Document| Laid {
        version: open.version,
        time: open.time.to_bits(),
        revision: doc.revision(),
        root: open.root.clone(),
        recording: open.recording,
        loose: open.loose.len(),
        files: editor.sheets.changes,
    };
    if open.laid.as_ref() == Some(&now(open, doc)) && doc.is_posed() {
        return;
    }
    let Some(root) = open.root.clone().filter(|_| open.problem.is_none()) else {
        doc.unpose();
        return;
    };
    let mut found = std::mem::take(&mut editor.timelines.found);
    let mut files = std::mem::take(&mut editor.timelines.files);
    let mut file = |name: &str| read(editor, &mut files, name);
    let loose: BTreeSet<(Id, String)> = open.loose.keys().cloned().collect();
    let mut laying = Laying::new(&editor.catalog, &mut file, &mut found, &loose);
    doc.pose(|tx| {
        laying.lay(tx, &root, &open.timeline, open.time);
        for ((id, word), now) in &open.loose {
            if let Ok(value) = word.parse() {
                // What can't be laid was never shown so.
                let _ = values::write(tx, laying.catalog, &Who::Own(*id), &value, now);
            }
        }
        Catches {
            all: open.recording,
            values: std::mem::take(&mut laying.catches.values),
        }
    });
    editor.timelines.found = found;
    editor.timelines.files = files;
    let laid = Laid {
        revision: doc.revision(),
        ..now(open, doc)
    };
    open.laid = Some(laid);
}

/// Timeline `name`, read again when its file changed.
fn read(editor: &Editor, files: &mut HashMap<String, Read>, name: &str) -> Option<Arc<Timeline>> {
    let project = editor.project.as_ref()?;
    let asset = project.asset(name)?;
    let stamp = (asset.size, asset.changed, editor.sheets.changes);
    if let Some(read) = files.get(name).filter(|read| read.stamp == stamp) {
        return read.timeline.clone();
    }
    let text = live::read(&project.file(name)).ok()?;
    let timeline = Timeline::from_json(&String::from_utf8_lossy(&text)).ok().map(Arc::new);
    let read = Read {
        stamp,
        timeline: timeline.clone(),
    };
    files.insert(name.to_string(), read);
    timeline
}

/// Makes keys of what somebody changed. Shows the level as it is after it.
fn record(editor: &mut Editor, open: &mut Open, doc: &mut Document, caught: &BTreeSet<(Id, String)>) {
    let Some(root) = open.root.clone() else { return };
    let mut json = open.json.clone();
    let label = keys_of(&editor.catalog, open, doc, &root, &mut json, caught);
    if let Some(label) = label {
        put(editor, open, label, Some(RECORD), json);
    }
}

/// Puts `caught` into `json` as keys at the cursor: what the step is called.
fn keys_of(
    catalog: &Catalog,
    open: &Open,
    doc: &mut Document,
    root: &Who,
    json: &mut Value,
    caught: &BTreeSet<(Id, String)>,
) -> Option<String> {
    /// A value as it was changed.
    struct New {
        id: Id,
        value: Property,
        now: KeyValue,
        /// What a track says it is, if there is one.
        had: Option<KeyValue>,
        there: bool,
    }
    let close = |a: &KeyValue, b: &KeyValue| !crate::fields::differs(&file::written(a), &file::written(b));
    let mut new: Vec<New> = Vec::new();
    // First what is shown, then what the level has.
    let mut fields: Vec<(Id, String, String, Value)> = Vec::new();
    for (id, word) in caught {
        let who = Who::Own(*id);
        let part = parts::path(doc, root, &who);
        let mut there = false;
        for (at, track) in file::tracks(&open.json).iter().enumerate() {
            let Some(value) = file::property(track).filter(|_| part.as_deref() == Some(file::part(track))) else {
                continue;
            };
            if values::word(doc, &who, &value).as_ref() != Some(word) {
                continue;
            }
            there = true;
            if let Some(now) = values::read(catalog, doc, &who, &value) {
                let had = open.timeline.tracks.get(at).and_then(|track| track.value_at(open.time));
                new.push(New {
                    id: *id,
                    value,
                    now,
                    had,
                    there: true,
                });
            }
        }
        if there {
            continue;
        }
        match word.split_once('.') {
            Some((component, field)) => {
                let whole = parts::component(doc, &who, component).map(|own| catalog.filled(component, &own));
                if let Some(now) = whole.and_then(|whole| whole.get(field).cloned()) {
                    fields.push((*id, component.to_string(), field.to_string(), now));
                }
            }
            None => {
                if let Ok(value) = word.parse::<Property>()
                    && let Some(now) = values::read(catalog, doc, &who, &value)
                {
                    new.push(New {
                        id: *id,
                        value,
                        now,
                        had: None,
                        there: false,
                    });
                }
            }
        }
    }
    doc.unpose();
    for (id, component, field, now) in fields {
        let own = parts::component(doc, &Who::Own(id), &component).unwrap_or_default();
        let before = catalog.filled(&component, &own)[&field].clone();
        for path in values::leaves(&before, &now, &field) {
            let at = format!(
                "/{}",
                path.split_once('.').map_or("", |(_, rest)| rest).replace('.', "/")
            );
            let at = if at == "/" { "" } else { &at };
            if let Some(now) = now.pointer(at).cloned() {
                new.push(New {
                    id,
                    value: Property::Field(format!("{component}.{path}")),
                    now: now.into(),
                    had: None,
                    there: false,
                });
            }
        }
    }
    let home = values::Stand::of(doc, root);
    let mut labels = Vec::new();
    for New {
        id,
        value,
        mut now,
        had,
        there,
    } in new
    {
        let who = Who::Own(id);
        let mut before = values::read(catalog, doc, &who, &value);
        if who == *root
            && values::places(&value)
            && let Some(home) = &home
        {
            now = home.from_here(&value, &now);
            before = before.map(|before| home.from_here(&value, &before));
        }
        if had.is_some_and(|had| close(&had, &now)) || (!there && before.as_ref().is_some_and(|b| close(b, &now))) {
            continue;
        }
        let Some(part) = parts::named(doc, root, &who) else {
            continue;
        };
        file::set_key(json, &part, &value, open.time, &now, before.as_ref());
        labels.push(format!("Key {} of {}", parts::title(&value), doc.label(id)));
    }
    match labels.len() {
        0 => None,
        1 => labels.pop(),
        many => Some(format!("Set {many} Keys")),
    }
}

/// Makes keys at the cursor of what was changed without recording, or else
/// of what the selected entities have tracks for, or of their places.
pub fn key_now(editor: &mut Editor) {
    let Some(mut open) = editor.timelines.open.take() else {
        return;
    };
    if let (Some(root), Some(mut level)) = (open.root.clone(), take_front(editor)) {
        let mut json = open.json.clone();
        let mut label = None;
        if open.loose.is_empty() {
            let doc = &mut level.doc;
            for &id in level.selection.ids() {
                let who = Who::Own(id);
                let part = parts::path(doc, &root, &who);
                let tracks = file::tracks(&open.json).iter().enumerate();
                let of_it = tracks.filter(|(_, track)| part.as_deref() == Some(file::part(track)));
                let mut now: Vec<(Property, KeyValue)> = of_it
                    .filter_map(|(at, track)| {
                        Some((
                            file::property(track)?,
                            open.timeline.tracks.get(at)?.value_at(open.time)?,
                        ))
                    })
                    .collect();
                if now.is_empty() {
                    let value = match editor.tool {
                        "rotate" => Property::Rotation,
                        "scale" => Property::Scale,
                        _ => Property::Position,
                    };
                    let of_root = values::Stand::of(doc, &root).filter(|_| who == root);
                    let there = values::read(&editor.catalog, doc, &who, &value);
                    let there =
                        there.map(|there| of_root.map_or_else(|| there.clone(), |home| home.from_here(&value, &there)));
                    now.extend(there.map(|there| (value, there)));
                }
                doc.unpose();
                let Some(part) = parts::named(doc, &root, &who) else {
                    continue;
                };
                for (value, now) in now {
                    file::set_key(&mut json, &part, &value, open.time, &now, Some(&now.clone()));
                    label = Some(format!("Key {}", doc.label(id)));
                }
            }
        } else {
            let caught = open.loose.keys().cloned().collect();
            label = keys_of(&editor.catalog, &open, &mut level.doc, &root, &mut json, &caught);
            open.loose.clear();
        }
        editor.put_level(level);
        if let Some(label) = label {
            put(editor, &mut open, label, None, json);
        }
    }
    editor.timelines.open = Some(open);
}

/// What of `id` the timeline that is open moves: by component and path.
pub fn keyed(editor: &Editor, doc: &Document, id: Id) -> Option<BTreeMap<(String, String), Keyed>> {
    let open = editor.timelines.open.as_ref().filter(|open| open.problem.is_none())?;
    let root = open.root.as_ref()?;
    let who = Who::Own(id);
    let mut all = BTreeMap::new();
    let part = parts::path(doc, root, &who);
    for track in file::tracks(&open.json) {
        let Some(value) = file::property(track).filter(|_| part.as_deref() == Some(file::part(track))) else {
            continue;
        };
        let here = file::on(track)
            .iter()
            .any(|key| (file::at(key) - open.time).abs() < file::SAME);
        if let Some(spot) = field_of(&editor.catalog, doc, &who, &value) {
            all.insert(spot, if here { Keyed::Here } else { Keyed::Elsewhere });
        }
    }
    for (_, word) in open.loose.keys().filter(|(of, _)| *of == id) {
        if let Some(spot) = word
            .parse()
            .ok()
            .and_then(|value| field_of(&editor.catalog, doc, &who, &value))
        {
            all.insert(spot, Keyed::Loose);
        }
    }
    Some(all)
}

/// The component and the path that the inspector has `value` at.
fn field_of(catalog: &Catalog, doc: &Document, who: &Who, value: &Property) -> Option<(String, String)> {
    if values::places(value) {
        let solid = parts::component(doc, who, "Transform3D").is_some();
        let name = if solid { "Transform3D" } else { "Transform2D" };
        return Some((name.into(), value.to_string()));
    }
    let (component, at, _) = values::spot_of(catalog, doc, who, value)?;
    Some((component, at[1..].replace('/', ".")))
}

/// Puts a key on a field of the selected entity at the cursor, or takes it
/// away.
fn toggle(editor: &mut Editor, open: &mut Open, level: &mut crate::level::Level, component: &str, path: &str) {
    let (Some(id), Some(root)) = (level.selection.primary(), open.root.clone()) else {
        return;
    };
    let who = Who::Own(id);
    let doc = &mut level.doc;
    let spot = (component.to_string(), path.to_string());
    let part = parts::path(doc, &root, &who);
    let mut json = open.json.clone();
    let track = file::tracks(&json).iter().position(|track| {
        let value = file::property(track).filter(|_| part.as_deref() == Some(file::part(track)));
        value
            .and_then(|value| field_of(&editor.catalog, doc, &who, &value))
            .as_ref()
            == Some(&spot)
    });
    let value = track.and_then(|at| file::property(&file::tracks(&json)[at]));
    let Some(value) = value.or_else(|| parts::property(component, path)) else {
        return;
    };
    let word = values::word(doc, &who, &value);
    let loose = word.is_some_and(|word| open.loose.remove(&(id, word)).is_some());
    let here = track.and_then(|at| {
        let keys = file::on(&file::tracks(&json)[at]);
        Some((
            at,
            keys.iter()
                .position(|key| (file::at(key) - open.time).abs() < file::SAME)?,
        ))
    });
    if let Some(pick) = here.filter(|_| !loose) {
        file::remove(&mut json, &[pick].into());
        put(
            editor,
            open,
            format!("Remove a Key of {}", parts::title(&value)),
            None,
            json,
        );
        return;
    }
    let Some(mut now) = values::read(&editor.catalog, doc, &who, &value) else {
        return;
    };
    // What a new track starts with is how the level has it.
    doc.unpose();
    let mut before = values::read(&editor.catalog, doc, &who, &value);
    if who == root
        && values::places(&value)
        && let Some(home) = values::Stand::of(doc, &root)
    {
        now = home.from_here(&value, &now);
        before = before.map(|before| home.from_here(&value, &before));
    }
    let Some(part) = parts::named(doc, &root, &who) else {
        return;
    };
    file::set_key(&mut json, &part, &value, open.time, &now, before.as_ref());
    put(editor, open, format!("Key {}", parts::title(&value)), None, json);
}

fn take_front(editor: &mut Editor) -> Option<crate::level::Level> {
    let name = editor.level()?.name.clone();
    editor.take_level(&name)
}

/// One of the timelines of an entity, as its component has it.
fn entry(name: &str, file: &str, when: &str) -> Value {
    let mut one = json!({ "name": name, "file": file });
    if when != "asked" {
        one["when"] = when.into();
    }
    one
}

/// Gives `who` the timeline `file`, under a name of its own.
pub fn give(editor: &mut Editor, who: Id, name: &str, file: &str, when: &str) {
    lift(editor);
    if let Some(level) = editor.level_mut() {
        add_to(&mut level.doc, who, name, file, when);
    }
}

fn add_to(doc: &mut Document, who: Id, name: &str, file: &str, when: &str) {
    let mut all = entries(doc, &Who::Own(who));
    all.push(entry(name, file, when));
    doc.edit(format!("Animate {}", doc.label(who)), |tx| {
        tx.set(who, "Timelines", Value::Array(all));
    });
}

/// Has `who` play the timeline `file` that was dropped on it, if it doesn't
/// already.
pub fn dropped_on(doc: &mut Document, who: Id, file: &str) {
    doc.unpose();
    if !plays(doc, &Who::Own(who), file) {
        add_to(doc, who, stem(file), file, "asked");
    }
}

/// What a file is called without its folder and its ending.
pub fn stem(file: &str) -> &str {
    let name = file.rsplit('/').next().unwrap_or(file);
    name.split('.').next().unwrap_or(name)
}
