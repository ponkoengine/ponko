//! Which files the panel shows: a folder's, or those a search finds, in
//! the order asked for.

use std::cmp::Ordering;

use ponko::assets::{BUILT_IN_MESHES, BUILT_IN_TEXTURES};
use serde::{Deserialize, Serialize};

use super::{BUILT_IN, FAVOURITES, Looks, RECENT};
use crate::project::{Asset, AssetKind, Project, kind_of};

/// What a tile or a row stands for.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// The asset's name; for code the path in the project.
    pub name: String,
    pub title: String,
    pub kind: AssetKind,
    pub folder: bool,
    pub state: State,
    /// Something to say beside the name.
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Fine,
    /// It is there and can't be used, because of this.
    Broken(String),
    /// Something names it, but it isn't there.
    Missing,
    /// `cook.json` leaves it out of the shipped game.
    Skipped,
    /// A file outside the assets folder.
    Code,
}

impl Item {
    pub fn of(asset: &Asset, project: &Project) -> Self {
        let index = &project.index;
        let broken = index.facts(&asset.name).and_then(|f| f.broken.clone());
        Self {
            name: asset.name.clone(),
            title: asset.title().to_string(),
            kind: asset.kind,
            folder: asset.folder,
            state: match broken {
                Some(why) => State::Broken(why),
                None if index.is_skipped(&asset.name) => State::Skipped,
                None => State::Fine,
            },
            note: String::new(),
        }
    }

    fn special(name: &str, title: String, folder: bool) -> Self {
        Self {
            name: name.to_string(),
            title,
            kind: if folder { AssetKind::Other } else { kind_of(name) },
            folder,
            state: State::Fine,
            note: String::new(),
        }
    }

    /// Whether it is a file or folder of the project that can be renamed,
    /// copied and so on.
    pub fn is_real(&self) -> bool {
        !self.name.ends_with(':') && !self.is_built_in() && !matches!(self.state, State::Missing | State::Code)
    }

    pub fn is_built_in(&self) -> bool {
        self.name.starts_with(BUILT_IN)
    }
}

/// The column the list is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Sort {
    #[default]
    Name,
    Kind,
    Size,
    Changed,
}

/// What was typed into the search box, taken apart.
#[derive(Debug, Default, PartialEq)]
pub struct Query {
    /// All of them are in the name, in small letters.
    words: Vec<String>,
    kinds: Vec<AssetKind>,
    /// Only a kind nobody has was asked for.
    no_kind: bool,
    unused: bool,
    missing: bool,
    changed: bool,
    broken: bool,
    /// Files that name this one.
    uses: Option<String>,
}

impl Query {
    pub fn parse(text: &str) -> Self {
        let mut query = Self::default();
        for word in split(text) {
            if let Some(kind) = word.strip_prefix("kind:") {
                let kind = kind.to_lowercase();
                let kind = kind.strip_suffix('s').unwrap_or(&kind);
                let fits = |k: &AssetKind| k.name().to_lowercase().starts_with(kind);
                query.kinds.extend(AssetKind::ALL.into_iter().filter(fits));
                query.no_kind = query.kinds.is_empty();
            } else if let Some(name) = word.strip_prefix("uses:") {
                query.uses = Some(name.to_string());
            } else {
                match word.as_str() {
                    "unused" => query.unused = true,
                    "missing" => query.missing = true,
                    "changed" => query.changed = true,
                    "broken" => query.broken = true,
                    _ => query.words.push(word.to_lowercase()),
                }
            }
        }
        query
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The file whose uses are asked for.
    pub fn used(&self) -> Option<&str> {
        self.uses.as_deref()
    }

    fn fits_name(&self, name: &str) -> bool {
        // Most searches are one word: no list of small letters for each file.
        self.words.iter().all(|word| contains(name, word))
    }

    fn fits(&self, asset: &Asset, project: &Project) -> bool {
        let index = &project.index;
        let plain = !self.unused && !self.changed && !self.broken && self.kinds.is_empty() && !self.no_kind;
        if asset.folder {
            return plain && !self.words.is_empty() && self.fits_name(asset.title());
        }
        self.fits_name(&asset.name)
            && !self.no_kind
            && (self.kinds.is_empty() || self.kinds.contains(&asset.kind))
            && (!self.unused || index.is_unused(&asset.name, asset.kind))
            && (!self.changed || index.is_changed(&asset.name))
            && (!self.broken || index.facts(&asset.name).is_some_and(|f| f.broken.is_some()))
    }
}

/// Words, with `"two words"` as one.
fn split(text: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => words.push(String::new()),
            c => words.last_mut().expect("there is one").push(c),
        }
    }
    words.retain(|w| !w.is_empty());
    words
}

/// Whether `word`, in small letters, is in `name`.
fn contains(name: &str, word: &str) -> bool {
    if word.is_ascii() && name.is_ascii() {
        let (name, word) = (name.as_bytes(), word.as_bytes());
        word.is_empty() || name.windows(word.len()).any(|part| part.eq_ignore_ascii_case(word))
    } else {
        name.to_lowercase().contains(word)
    }
}

/// The search that finds what uses `name`.
pub fn search_uses(name: &str) -> String {
    if name.contains(char::is_whitespace) {
        format!("uses:\"{name}\"")
    } else {
        format!("uses:{name}")
    }
}

/// What to show for `folder` or, if something was typed, for the search.
pub fn items(project: &Project, folder: &str, query: &Query, looks: &Looks) -> Vec<Item> {
    if let Some(used) = &query.uses {
        return uses(project, used);
    }
    if query.missing {
        let missing = project.index.missing.iter().filter(|(name, _)| query.fits_name(name));
        return missing
            .map(|(name, by)| Item {
                state: State::Missing,
                note: match by.as_slice() {
                    [one] => format!("named in {}", one.file.trim_start_matches("assets/")),
                    many => format!("named in {} files", many.len()),
                },
                ..Item::special(name, title(name).to_string(), false)
            })
            .collect();
    }
    if !query.is_empty() {
        let found = project.assets.iter().filter(|a| query.fits(a, project));
        let mut found: Vec<&Asset> = found.collect();
        sort(&mut found, looks);
        // A hit in the name itself before one in its folder.
        found.sort_by_key(|a| !query.fits_name(a.title()));
        return found.into_iter().map(|a| Item::of(a, project)).collect();
    }
    match folder {
        BUILT_IN => {
            let shape = |name: &&str| {
                let title = crate::document::words(name.trim_start_matches(BUILT_IN));
                Item::special(name, title, false)
            };
            return BUILT_IN_TEXTURES.iter().chain(&BUILT_IN_MESHES).map(shape).collect();
        }
        FAVOURITES | RECENT => {
            let names = if folder == RECENT {
                &looks.recent
            } else {
                &looks.favourites
            };
            let there = names.iter().filter_map(|name| project.asset(name));
            return there.map(|a| Item::of(a, project)).collect();
        }
        _ => {}
    }
    let mut inside: Vec<&Asset> = children(&project.assets, folder).collect();
    sort(&mut inside, looks);
    let mut items: Vec<Item> = inside.into_iter().map(|a| Item::of(a, project)).collect();
    if folder.is_empty() && !project.assets.is_empty() {
        items.insert(0, Item::special(BUILT_IN, "Built-in shapes".into(), true));
    }
    items
}

/// The files and folders right in `folder`, of all sorted by name.
pub fn children<'p>(assets: &'p [Asset], folder: &str) -> impl Iterator<Item = &'p Asset> {
    let (from, to) = if folder.is_empty() {
        (0, assets.len())
    } else {
        // All that begin with `folder/` stand together.
        let begin = format!("{folder}/");
        let from = assets.partition_point(|a| a.name.as_str() < begin.as_str());
        let inside = assets[from..].partition_point(|a| a.name.starts_with(&begin));
        (from, from + inside)
    };
    let skip = if folder.is_empty() { 0 } else { folder.len() + 1 };
    assets[from..to].iter().filter(move |a| !a.name[skip..].contains('/'))
}

fn uses(project: &Project, name: &str) -> Vec<Item> {
    let missing = project.index.missing.get(name).map_or(&[][..], Vec::as_slice);
    let uses = project.index.uses(name).iter().chain(missing);
    uses.map(|place| {
        let times = if place.times > 1 {
            format!("{} times, first on line {}", place.times, place.line)
        } else {
            format!("line {}", place.line)
        };
        let asset = place.file.strip_prefix("assets/").and_then(|name| project.asset(name));
        let mut item = match asset {
            Some(asset) => Item::of(asset, project),
            None => Item {
                kind: AssetKind::Code,
                state: State::Code,
                ..Item::special(&place.file, title(&place.file).to_string(), false)
            },
        };
        item.note = times;
        item
    })
    .collect()
}

pub fn title(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

fn sort(list: &mut [&Asset], looks: &Looks) {
    list.sort_by(|a, b| {
        let by = match looks.sort {
            Sort::Name => Ordering::Equal,
            Sort::Kind => a.kind.cmp(&b.kind),
            Sort::Size => b.size.cmp(&a.size),
            Sort::Changed => b.changed.cmp(&a.changed),
        };
        let by = by.then_with(|| natural(a.title(), b.title()));
        let by = if looks.backwards { by.reverse() } else { by };
        b.folder.cmp(&a.folder).then(by)
    });
}

/// As people sort names: small and large letters alike, and 2 before 10.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut left, mut right) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (left.peek().copied(), right.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let number = |from: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut value = 0u64;
                    while let Some(digit) = from.peek().and_then(|c| c.to_digit(10)) {
                        value = value.saturating_mul(10).saturating_add(u64::from(digit));
                        from.next();
                    }
                    value
                };
                match number(&mut left).cmp(&number(&mut right)) {
                    Ordering::Equal => {}
                    other => return other,
                }
            }
            (Some(x), Some(y)) => {
                match x.to_lowercase().cmp(y.to_lowercase()) {
                    Ordering::Equal => {}
                    other => return other,
                }
                left.next();
                right.next();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_is_taken_apart() {
        let query = Query::parse("Crab kind:images unused");
        assert_eq!(query.words, ["crab"]);
        assert_eq!(query.kinds, [AssetKind::Image]);
        assert!(query.unused && !query.missing);
        assert!(Query::parse("  ").is_empty());
        assert!(Query::parse("kind:zebra").no_kind);
        assert_eq!(Query::parse(&search_uses("a b.png")).used(), Some("a b.png"));
        assert!(contains("props/Crab.png", "crab") && !contains("props/crab.png", "crow"));
    }

    #[test]
    fn numbers_in_names_count_as_numbers() {
        let mut names = ["level10", "Level2", "level1", "boss"];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(names, ["boss", "level1", "Level2", "level10"]);
    }

    #[test]
    fn a_folder_has_only_what_is_right_in_it() {
        let names = ["a", "a-b", "a-b/x", "a/b", "a/b/c", "a/d", "e"];
        let list: Vec<Asset> = names
            .iter()
            .map(|name| Asset {
                name: (*name).into(),
                kind: AssetKind::Other,
                folder: false,
                size: 0,
                changed: None,
            })
            .collect();
        let of = |folder: &str| children(&list, folder).map(|a| a.name.as_str()).collect::<Vec<_>>();
        assert_eq!(of("a"), ["a/b", "a/d"]);
        assert_eq!(of(""), ["a", "a-b", "e"]);
    }
}
