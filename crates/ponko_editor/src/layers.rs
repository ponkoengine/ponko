//! The named layers of a 2D game: each is a range of `z` around a number of
//! its own. They are in the project file, for all levels and everybody who
//! works on the game; the game itself needs only the `z`.

use std::collections::BTreeMap;
use std::path::Path;

use ponko::project::ProjectFile;

use crate::project::project_file;
use crate::settings;

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub name: String,
    /// What the first thing in it gets. A thing is in the layer whose
    /// number is nearest to its own.
    pub z: f32,
}

#[derive(Default)]
pub struct Layers {
    /// From the back to the front.
    pub list: Vec<Layer>,
    /// The name of the one new things go into.
    pub chosen: Option<String>,
    /// Goes up with every change.
    pub version: usize,
}

/// What a project starts with. Things at 0, as all are that nobody
/// ordered, are in the third.
const FIRST: [(&str, f32); 4] = [
    ("Background", -200.0),
    ("Ground", -100.0),
    ("Things", 0.0),
    ("Front", 100.0),
];
const STEP: f32 = 100.0;
const FILE: &str = "project.json";

impl Layers {
    /// Reads them from the project in `root`.
    pub fn read(&mut self, root: &Path) {
        let found = project_file(&root.join("assets")).and_then(|(file, _)| file.z_layers);
        let mut list: Vec<Layer> = found.into_iter().flatten().map(|(name, z)| Layer { name, z }).collect();
        list.sort_by(|a, b| a.z.total_cmp(&b.z));
        if list != self.list {
            self.list = list;
            self.version += 1;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// The layer new things go into.
    pub fn chosen(&self) -> Option<usize> {
        self.list
            .iter()
            .position(|layer| Some(&layer.name) == self.chosen.as_ref())
    }

    /// The numbers in layer `i`: from the first up to the second.
    pub fn range(&self, i: usize) -> (f32, f32) {
        let middle = |i: usize| Some(f32::midpoint(self.list.get(i)?.z, self.list.get(i + 1)?.z));
        let from = i.checked_sub(1).and_then(middle);
        (from.unwrap_or(f32::NEG_INFINITY), middle(i).unwrap_or(f32::INFINITY))
    }

    /// The layer something at `z` is in.
    pub fn at(&self, z: f32) -> Option<usize> {
        (0..self.list.len()).rev().find(|&i| z >= self.range(i).0)
    }

    /// Background, Ground, Things and Front.
    pub fn begin(&mut self, root: &Path) -> Result<(), String> {
        let list = FIRST.map(|(name, z)| Layer { name: name.into(), z });
        self.write(root, list.into())?;
        self.chosen = Some("Things".into());
        Ok(())
    }

    /// Adds one in front of layer `after`, or behind all, and returns its
    /// name.
    pub fn add(&mut self, root: &Path, after: Option<usize>) -> Result<String, String> {
        let z = match after {
            None => self.list.first().map_or(0.0, |first| first.z - STEP),
            Some(i) => match self.list.get(i + 1) {
                Some(next) => f32::midpoint(self.list[i].z, next.z).round(),
                None => self.list[i].z + STEP,
            },
        };
        if self.list.iter().any(|layer| layer.z == z) {
            return Err("There is no room for another layer between these two".into());
        }
        let is_free = |name: &String| self.list.iter().all(|layer| layer.name != *name);
        let numbered = (2..).map(|n| format!("Layer {n}"));
        let name = std::iter::once("Layer".to_string()).chain(numbered).find(is_free);
        let name = name.unwrap_or_default();
        let mut list = self.list.clone();
        list.push(Layer { name: name.clone(), z });
        self.write(root, list)?;
        self.chosen = Some(name.clone());
        Ok(name)
    }

    pub fn rename(&mut self, root: &Path, i: usize, to: &str) -> Result<(), String> {
        let to = to.trim();
        if to.is_empty() || self.list[i].name == to {
            return Ok(());
        }
        if self.list.iter().any(|layer| layer.name == to) {
            return Err(format!("There is a layer {to} already"));
        }
        let was = self.chosen() == Some(i);
        let mut list = self.list.clone();
        list[i].name = to.to_string();
        self.write(root, list)?;
        if was {
            self.chosen = Some(to.to_string());
        }
        Ok(())
    }

    /// Takes the name away. What was in it keeps its place.
    pub fn remove(&mut self, root: &Path, i: usize) -> Result<(), String> {
        let mut list = self.list.clone();
        list.remove(i);
        self.write(root, list)
    }

    fn write(&mut self, root: &Path, list: Vec<Layer>) -> Result<(), String> {
        let assets = root.join("assets");
        let path = assets.join(FILE);
        let mut file = match project_file(&assets) {
            Some((file, true)) => file,
            None if !path.exists() => ProjectFile::default(),
            // Written again, what couldn't be read would be gone.
            _ => return Err(format!("There is a mistake in assets/{FILE}: correct that first")),
        };
        let map: BTreeMap<String, f32> = list.into_iter().map(|layer| (layer.name, layer.z)).collect();
        file.z_layers = (!map.is_empty()).then_some(map);
        settings::write_file(&path, &file.to_text()).map_err(|e| format!("assets/{FILE}: {e}"))?;
        self.read(root);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_are_kept_with_the_project_beside_all_else_in_its_file() {
        let root = std::env::temp_dir().join(format!("ponko-layers-{}", std::process::id()));
        std::fs::create_dir_all(root.join("assets")).unwrap();
        let path = root.join("assets").join(FILE);
        std::fs::write(&path, r#"{ "format": "ponko-project", "version": 1, "title": "Cove" }"#).unwrap();
        let mut layers = Layers::default();
        layers.begin(&root).unwrap();
        assert_eq!(layers.at(0.0).map(|i| &*layers.list[i].name), Some("Things"));
        assert_eq!(layers.range(2), (-50.0, 50.0));
        assert_eq!((layers.at(-1000.0), layers.at(1000.0)), (Some(0), Some(3)));
        let name = layers.add(&root, Some(2)).unwrap();
        layers.rename(&root, 3, "Player").unwrap();
        assert_eq!((name.as_str(), layers.chosen.as_deref()), ("Layer", Some("Player")));
        assert!(layers.rename(&root, 3, "Front").is_err());
        layers.remove(&root, 0).unwrap();
        let mut again = Layers::default();
        again.read(&root);
        let names: Vec<(&str, f32)> = again.list.iter().map(|l| (&*l.name, l.z)).collect();
        assert_eq!(
            names,
            [("Ground", -100.0), ("Things", 0.0), ("Player", 50.0), ("Front", 100.0)]
        );
        assert!(std::fs::read_to_string(&path).unwrap().contains("\"title\": \"Cove\""));
        std::fs::write(&path, "{ \"format\": ").unwrap();
        assert!(layers.add(&root, None).is_err(), "a file with a mistake stays as it is");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
