//! Arrow keys move the selection by a step.

use eframe::egui::{Key, Modifiers};
use ponko::prelude::*;

use super::motion::{Motion, Pose};
use super::{View, motion};
use crate::{document::Id, entities};

/// Joins the steps of one hold of the key into one to undo.
const NUDGE: u64 = 0x6e75_6467;

/// Moves the selection by the arrow keys pressed since the last frame: by
/// a pixel in 2D and a step in 3D, where they go the way the camera looks;
/// Page Up and Page Down are up and down there. With Shift ten times.
pub fn nudge(view: &mut View) {
    let ways = [
        (Key::ArrowRight, Vec3::X),
        (Key::ArrowLeft, Vec3::NEG_X),
        (Key::ArrowUp, Vec3::NEG_Z),
        (Key::ArrowDown, Vec3::Z),
        (Key::PageUp, Vec3::Y),
        (Key::PageDown, Vec3::NEG_Y),
    ];
    let mut by = Vec3::ZERO;
    let mut released = false;
    view.ui.input_mut(|input| {
        for (key, way) in ways {
            released |= input.key_released(key);
            // With Shift first: without, it would be taken for the plain key.
            let steps = 10 * input.count_and_consume_key(Modifiers::SHIFT, key)
                + input.count_and_consume_key(Modifiers::NONE, key);
            by += way * steps as f32;
        }
    });
    let solid = view.is_solid();
    if by != Vec3::ZERO {
        let by = if solid {
            turned(by, view.camera.yaw) * view.options.step_3d
        } else {
            vec3(by.x, by.z, 0.0)
        };
        if by != Vec3::ZERO {
            shift(view, by);
        }
    }
    if released {
        view.doc.seal();
    }
}

/// `by` turned to the axes nearest to those of a camera turned by `yaw`.
fn turned(by: Vec3, yaw: f32) -> Vec3 {
    let quarter = std::f32::consts::FRAC_PI_2;
    let turn = Quat::from_rotation_y(motion::round_to(yaw, quarter));
    (turn * by).round()
}

fn shift(view: &mut View, by: Vec3) {
    let tops = entities::topmost(view.doc, view.selection.ids());
    let ids: Vec<Id> = tops.into_iter().filter(|id| !view.locked.contains(id)).collect();
    if ids.is_empty() {
        return;
    }
    let label = format!("Move {}", entities::describe(view.doc, &ids));
    let solid = view.is_solid();
    view.doc.edit_merged(label, NUDGE, |tx| {
        for id in ids {
            if let Some(at) = Pose::of(tx.doc(), id, solid) {
                Motion::Move(by).apply(&at).put(tx, id);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_go_along_the_axis_nearest_to_where_the_camera_looks() {
        assert_eq!(turned(Vec3::NEG_Z, 0.3), Vec3::NEG_Z);
        assert_eq!(turned(Vec3::NEG_Z, 1.4), Vec3::NEG_X);
        assert_eq!(turned(Vec3::X, 3.0), Vec3::NEG_X);
        assert_eq!(turned(Vec3::Y, 2.0), Vec3::Y);
    }
}
