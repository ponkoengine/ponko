//! One object of a glTF file, loaded by name like a file of its own:
//! `kit.glb#Wall` is the object "Wall" of `kit.glb` with all that is under
//! it, standing where it is placed. The files that are sold as kits hold
//! many such objects beside each other.

/// The id they are listed under as an asset source.
pub(super) const SOURCE: &str = "objects of models";

/// The file and the object that `name` names, if it names one.
pub(crate) fn split(name: &str) -> Option<(&str, &str)> {
    let (at, _) = name.match_indices('#').find(|(at, _)| {
        let file = name[..*at].to_ascii_lowercase();
        file.ends_with(".glb") || file.ends_with(".gltf")
    })?;
    (at + 1 < name.len()).then(|| (&name[..at], &name[at + 1..]))
}

/// The file that `name` is in: itself, unless it names an object.
pub(crate) fn file(name: &str) -> &str {
    split(name).map_or(name, |(file, _)| file)
}
