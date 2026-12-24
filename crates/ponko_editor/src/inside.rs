//! Editing a prefab where one of its instances stands: its own document,
//! with the level it was entered from drawn faintly around it. Both stay
//! open, and both are saved with the level's tab.

use ponko::prelude::*;
use ponko::{d2, d3};
use serde_json::json;

use crate::document::{Entity, Id};
use crate::editor::Editor;
use crate::level::Level;
use crate::live;
use crate::log::Level as Weight;
use crate::prefabs::Made;
use crate::stage::Around;
use crate::transform;
use crate::view::Camera;

/// Where a prefab is edited.
pub struct Within {
    /// The level or the prefab it was entered from.
    pub outer: String,
    /// The instance there.
    pub link: Id,
    around: Around,
}

impl Within {
    pub const fn around(&self) -> &Around {
        &self.around
    }
}

/// The size of `scale`, the same in all directions.
fn even(scale: &[f32]) -> f32 {
    let sum: f32 = scale.iter().map(|s| s.abs()).sum();
    (sum / scale.len() as f32).max(1e-4)
}

/// What takes the world to where it is seen from `at`.
fn from_2d(at: &d2::Transform) -> d2::Transform {
    let one = |s: f32| if s.abs() < 1e-4 { 1.0 } else { 1.0 / s };
    let scale = vec2(one(at.scale.x), one(at.scale.y));
    // Seen from something mirrored, the world turns the other way.
    let turn = if at.scale.x * at.scale.y < 0.0 { 1.0 } else { -1.0 };
    let rotation = at.rotation * turn;
    d2::Transform {
        position: -Vec2::from_angle(rotation).rotate(at.position * scale),
        rotation,
        scale,
    }
}

fn from_3d(at: &d3::Transform) -> d3::Transform {
    let scale = Vec3::splat(1.0 / even(&at.scale.to_array()));
    let rotation = at.rotation.inverse();
    d3::Transform {
        position: -(rotation * (at.position * scale)),
        rotation,
        scale,
    }
}

/// `camera` as it looks at the same things once they went through `flat`
/// and `solid`.
fn moved(camera: &Camera, flat: &d2::Transform, solid: &d3::Transform) -> Camera {
    let mut camera = *camera;
    camera.center = flat.to_world(&d2::Transform::at(camera.center)).position;
    camera.zoom /= even(&flat.scale.to_array());
    let ahead = solid.rotation * camera.forward();
    let eye = solid.to_world(&d3::Transform::at(camera.position));
    camera.position = eye.position;
    camera.pitch = ahead.y.clamp(-1.0, 1.0).asin().clamp(-1.55, 1.55);
    camera.yaw = (-ahead.x).atan2(-ahead.z);
    camera.distance *= even(&solid.scale.to_array());
    camera
}

/// The level `outer` without its instance `link`, as something to be drawn
/// around that. `flat` and `solid` are where its origin is.
fn around(outer: &Level, link: Id, flat: d2::Transform, solid: d3::Transform) -> Around {
    // Ids no entity has.
    const ORIGIN: Id = Id::MAX;
    const FURTHER: Id = Id::MAX - 1;
    let doc = &outer.doc;
    let origin = Entity::new(json!({ "Transform2D": {}, "Transform3D": {} }));
    // Its place stays, for what hangs off it.
    let mut place = Entity::new(json!({}));
    for name in ["Transform2D", "Transform3D"] {
        if let Some(at) = transform::whole(doc, link, name) {
            place.components.insert(name.into(), at.into_owned());
        }
    }
    for name in crate::document::LINKS {
        if let Some(tie) = doc.component(link, name) {
            place.components.insert(name.into(), tie.clone());
        }
    }
    let further = outer.within.as_ref().map(|within| {
        let around = &within.around;
        let mut entity = Entity::new(json!({
            "Transform2D": transform::write_2d(&around.flat),
            "Transform3D": transform::write_3d(&around.solid),
        }));
        let name = around.files.first().map_or("", |(name, _)| name);
        entity.extra.insert("prefab".into(), name.into());
        entity
    });
    let others = doc.ids().iter().filter(|id| !outer.hidden.contains(id));
    let others = others.filter_map(|&id| match id == link {
        true => Some((id, &place)),
        false => Some((id, &**doc.entity(id)?)),
    });
    let list = std::iter::once((ORIGIN, &origin))
        .chain(others)
        .chain(further.iter().map(|entity| (FURTHER, entity)));
    let mut files = vec![(format!(":around/{}", outer.name), Made::of(list))];
    files.extend(outer.within.iter().flat_map(|w| w.around.files.iter().cloned()));
    let look = outer.within.as_ref().and_then(|within| within.around.look.clone());
    let look = doc.resources().get(crate::mood::LOOK).cloned().or(look);
    Around {
        files,
        flat,
        solid,
        look,
    }
}

/// Goes into the prefab of instance `link` of the level in front, to edit it
/// there. `part` is what to select in it, by its name there.
pub fn enter(editor: &mut Editor, link: Id, part: Option<&str>) {
    let Some(outer) = editor.level() else { return };
    let Some(file) = outer.doc.entity(link).and_then(|e| e.prefab()).map(str::to_string) else {
        return;
    };
    let outer = outer.name.clone();
    if file == outer {
        return;
    }
    if let Err(error) = editor.read_level(&file) {
        editor.toast(Weight::Error, format!("Can't open {file}: {error}"));
        return;
    }
    let_go(editor, &file);
    let (Some(mut outer), Some(mut inner)) = (editor.take_level(&outer), editor.take_level(&file)) else {
        return;
    };
    let spot = outer.stage_now().and_then(|stage| stage.spot(link)).cloned();
    let given = |name: &str| outer.doc.given(link).and_then(|given| given.get(name));
    let own_2d = given("Transform2D").map(transform::read_2d).unwrap_or_default();
    let own_3d = given("Transform3D").map(transform::read_3d).unwrap_or_default();
    let flat = spot.as_ref().and_then(|s| s.flat);
    let solid = spot.as_ref().and_then(|s| s.solid);
    let flat = flat.map_or_else(d2::Transform::default, |at| own_2d.to_world(&from_2d(&at)));
    let solid = solid.map_or_else(d3::Transform::default, |at| own_3d.to_world(&from_3d(&at)));
    inner.camera = moved(&outer.camera, &flat, &solid);
    inner.framing = None;
    inner.within = Some(Within {
        outer: outer.name.clone(),
        link,
        around: around(&outer, link, flat, solid),
    });
    inner.surround();
    inner.home = Some(outer.name.clone());
    outer.inner = Some(inner.name.clone());
    let part = part.and_then(|name| name.split('/').next()?.parse().ok());
    let chosen = part.filter(|&id| inner.doc.entity(id).is_some()).or(inner.doc.root());
    inner.selection.set(chosen);
    editor.put_level(outer);
    editor.put_level(inner);
    editor.set_active(&file);
}

/// Goes back from the prefab in front to what it was entered from.
pub fn back(editor: &mut Editor) {
    let Some(name) = editor.level().filter(|l| l.within.is_some()).map(|l| l.name.clone()) else {
        return;
    };
    let Some(mut inner) = editor.take_level(&name) else {
        return;
    };
    if let Some(within) = inner.within.take()
        && let Some(outer) = editor.level_named_mut(&within.outer)
    {
        // The view stays where it is.
        let Around { flat, solid, .. } = &within.around;
        outer.camera = Camera {
            speed: inner.camera.speed,
            ..moved(&inner.camera, &from_2d(flat), &from_3d(solid))
        };
        outer.inner = None;
        outer.selection.set([within.link]);
        editor.set_active(&within.outer);
    }
    inner.surround();
    editor.put_level(inner);
}

/// Goes back until level `name` itself is what its tab shows.
pub fn back_to(editor: &mut Editor, name: &str) {
    for _ in 0..16 {
        if editor.level().is_none_or(|l| l.name == name || l.within.is_none()) {
            break;
        }
        back(editor);
    }
}

/// Has prefab `name` be nowhere: it is shown in a tab of its own next, or
/// entered from somewhere else.
pub fn let_go(editor: &mut Editor, name: &str) {
    for level in &mut editor.levels {
        if level.inner.as_deref() == Some(name) {
            level.inner = None;
        }
    }
    if let Some(level) = editor.level_named_mut(name) {
        if level.within.take().is_some() || level.home.is_some() {
            level.framing = Some(crate::level::Framing::Start);
        }
        level.home = None;
        level.surround();
    }
}

impl Level {
    /// Has the stage draw what is around it now, or nothing.
    fn surround(&mut self) {
        self.around = Some(self.within.as_ref().map(|within| within.around.clone()));
    }
}

impl Editor {
    /// What the tab of level `name` shows: that, or the prefab that is
    /// edited in it.
    pub fn innermost(&self, name: &str) -> String {
        let mut name = name;
        for _ in 0..16 {
            match self.level_named(name).and_then(|l| l.inner.as_deref()) {
                Some(inner) => name = inner,
                None => break,
            }
        }
        name.to_string()
    }

    /// The level whose tab `name` belongs to: itself, or the one it was
    /// entered from.
    pub fn tab_of(&self, name: &str) -> String {
        let mut name = name;
        for _ in 0..16 {
            match self.level_named(name).and_then(|l| l.home.as_deref()) {
                Some(home) => name = home,
                None => break,
            }
        }
        name.to_string()
    }

    /// The level to play: the prefab in front isn't one, but what it is
    /// edited in may be.
    pub fn level_to_play(&self) -> Option<&Level> {
        let tab = self.tab_of(&self.level()?.name);
        self.level_named(&tab).filter(|l| !l.doc.is_prefab())
    }

    /// All that the tab of level `name` holds: that, and the prefabs edited
    /// in it.
    pub fn in_tab(&self, name: &str) -> Vec<String> {
        let all = self.levels.iter().map(|l| l.name.as_str());
        all.filter(|other| self.tab_of(other) == name)
            .map(str::to_string)
            .collect()
    }

    /// Has all instances show the prefabs that are being changed as they are
    /// now.
    pub fn share_prefabs(&mut self) {
        let mut changed = Vec::new();
        // Each look at a prefab with hundreds of instances takes a while:
        // while it is dragged they follow a little later.
        let dragging = self.ctx.input(|i| i.pointer.primary_down());
        for level in self.levels.iter_mut().filter(|l| l.doc.is_prefab()) {
            if level.shared == level.doc.revision() {
                continue;
            }
            let rest = level.sharing.saturating_mul(6);
            if dragging && level.shared_at.is_some_and(|at| at.elapsed() < rest) {
                self.ctx.request_repaint_after(rest);
                continue;
            }
            level.shared = level.doc.revision();
            let text = level.doc.is_dirty().then(|| level.doc.text());
            if live::set(&level.path, text) {
                changed.push(level.name.clone());
            }
        }
        for name in changed {
            let begun = std::time::Instant::now();
            self.prefab_changed(&name);
            let took = begun.elapsed();
            if let Some(level) = self.level_named_mut(&name) {
                (level.shared_at, level.sharing) = (Some(begun), took);
            }
        }
    }

    /// Has the views show prefab `name` anew.
    pub fn prefab_changed(&mut self, name: &str) {
        for level in &mut self.levels {
            level.file_changed(name);
        }
        self.ctx.request_repaint();
    }

    /// Writes the files that steps of the open levels made, undone or done
    /// again want written.
    pub fn write_files(&mut self) {
        let changes: Vec<_> = self.levels.iter_mut().flat_map(|l| l.doc.take_files()).collect();
        let Some(project) = self.project.as_mut().filter(|_| !changes.is_empty()) else {
            return;
        };
        let (mut written, mut gone, mut kept) = (Vec::new(), Vec::new(), Vec::new());
        for change in changes {
            let path = project.file(&change.name);
            let now = std::fs::read_to_string(&path).ok();
            if now.as_deref() != change.before.as_deref() {
                kept.push(format!("{} was changed since then, so it stays as it is.", change.name));
                continue;
            }
            let done = match &change.after {
                Some(text) => crate::settings::write_file(&path, text),
                None => std::fs::remove_file(&path),
            };
            match done {
                Ok(()) if change.after.is_some() => written.push(change.name),
                Ok(()) => gone.push(change.name),
                Err(error) => kept.push(format!("{}: {error}", change.name)),
            }
        }
        project.rescan();
        self.assets_changed(&written, &gone);
        for text in kept {
            self.toast(Weight::Warn, text);
        }
        self.ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_looks_at_the_same_from_within_and_comes_back() {
        let at = d2::Transform {
            position: vec2(120.0, 40.0),
            rotation: 0.0,
            scale: vec2(2.0, 2.0),
        };
        let mut camera = Camera {
            center: vec2(130.0, 60.0),
            zoom: 3.0,
            ..Camera::default()
        };
        camera.kind = crate::view::Kind::Solid;
        let there = d3::Transform {
            position: vec3(4.0, 1.0, -2.0),
            rotation: Quat::from_rotation_y(0.7),
            scale: Vec3::splat(0.5),
        };
        let (flat, solid) = (from_2d(&at), from_3d(&there));
        let inside = moved(&camera, &flat, &solid);
        assert!((inside.center - vec2(5.0, 10.0)).length() < 1e-3 && (inside.zoom - 6.0).abs() < 1e-3);
        // A point in front of the camera is there from within as well.
        let seen = solid.to_world(&d3::Transform::at(camera.pivot())).position;
        assert!((seen - inside.pivot()).length() < 1e-3);
        let back = moved(&inside, &from_2d(&flat), &from_3d(&solid));
        assert!((back.center - camera.center).length() < 1e-3);
        assert!((back.position - camera.position).length() < 1e-3 && (back.yaw - camera.yaw).abs() < 1e-3);
    }

    #[test]
    fn the_world_seen_from_something_turned_and_mirrored_puts_that_at_the_origin() {
        let at = d2::Transform {
            position: vec2(30.0, -8.0),
            rotation: 0.6,
            scale: vec2(-2.0, 2.0),
        };
        let seen = from_2d(&at).to_world(&at);
        assert!(seen.position.length() < 1e-4);
        let point = |own: Vec2| at.to_world(&d2::Transform::at(own)).position;
        let back = from_2d(&at).to_world(&d2::Transform::at(point(vec2(5.0, 3.0))));
        assert!((back.position - vec2(5.0, 3.0)).length() < 1e-3);
    }
}
