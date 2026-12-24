//! Temporal history: what the renderer keeps from one frame for the next.
//!
//! Most of a frame's state is rewritten by every `prepare`. The exceptions
//! are the images and cameras the temporal effects reuse: TAA's history,
//! temporal AO's, the reflections' last image, and the camera that motion
//! vectors and camera cuts are measured from. [`History`] owns the cameras
//! and TAA's frame counters, and makes the one decision per frame that all
//! of them follow ([`HistoryReset`]): whether the last frame is still a
//! past of this one. The images themselves live in the targets
//! (`targets.rs`); the effects forget theirs when told to
//! (`Renderer3D::forget_history`).

use glam::{Mat4, Vec3};

/// The cameras and counters carried from frame to frame.
#[derive(Default)]
#[doc(hidden)]
pub struct History {
    /// A successful reload (or a late rollback) changed the scene's shading.
    pub(super) content_changed: bool,
    /// Frames drawn with temporal antialiasing in a row (the jitter's position).
    pub(super) taa_frame: u32,
    /// Which history image the next frame reads, and the one this frame does.
    pub(super) taa_read: usize,
    pub(super) taa_frame_read: usize,
    /// The last frame's unjittered camera, when its image is in the
    /// history: camera motion is measured from it.
    #[doc(hidden)]
    pub previous: Option<Mat4>,
    /// The same camera measured from that frame's render origin (camera-
    /// relative rendering; the origin zero with it off), and the origin.
    pub(super) previous_relative: Option<(Mat4, Vec3)>,
    /// The unjittered camera of the last frame drawn: camera cuts are
    /// measured from it.
    #[doc(hidden)]
    pub camera: Option<Mat4>,
    /// The unjittered camera of the last frame prepared with motion blur
    /// on: the blur follows the camera's motion since then.
    pub(super) blur_camera: Option<Mat4>,
    /// The time (`frame.time.xy`) of the last frame drawn: a material's
    /// `vertex` runs as of it for the motion pass (`frame.time.zw`).
    #[doc(hidden)]
    pub time: Option<(f64, f32)>,
    /// Why this frame dropped the temporal history, if it did.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub reset: HistoryReset,
}

impl History {
    /// The world origin moved by `delta`: the cameras kept from earlier
    /// frames are restated in the moved world, so the next frame is no
    /// camera cut and motion is measured as before.
    #[doc(hidden)]
    pub fn shift_origin(&mut self, delta: Vec3) {
        let back = Mat4::from_translation(delta);
        for camera in [&mut self.previous, &mut self.camera, &mut self.blur_camera]
            .into_iter()
            .flatten()
        {
            *camera *= back;
        }
        // Its render origin, restated: the camera moved by -delta with it.
        if let Some((_, origin)) = &mut self.previous_relative {
            *origin -= delta;
        }
    }

    /// This frame's decision: why the history is dropped, if it is.
    /// `requested`: the game asked; `targets`: the targets are made again;
    /// `now`: this frame's unjittered camera, checked for a cut.
    #[doc(hidden)]
    pub fn decide(&mut self, requested: bool, targets: bool, now: Mat4) -> HistoryReset {
        let reset = HistoryReset {
            content: std::mem::take(&mut self.content_changed),
            requested,
            targets,
            camera_cut: self.camera.is_some_and(|before| camera_cut(before, now)),
        };
        #[cfg(any(test, feature = "test-support"))]
        {
            self.reset = reset;
        }
        reset
    }

    /// Motion blur's last camera, for a frame drawn with camera `now`:
    /// `None` on the first frame with blur, after a reset the game asked
    /// for (`requested`) and at a camera cut, which draw without blur.
    /// Remembers `now` for the next frame while `on`, else forgets it.
    pub(super) fn blur_from(&mut self, on: bool, requested: bool, now: Mat4) -> Option<Mat4> {
        let before = std::mem::replace(&mut self.blur_camera, on.then_some(now));
        before.filter(|&before| on && !requested && !camera_cut(before, now))
    }

    /// A frame was resolved by temporal antialiasing with camera `now`: the
    /// next one continues the jitter sequence and reads the image this one
    /// wrote.
    #[doc(hidden)]
    pub fn resolved(&mut self, now: Mat4) {
        self.previous = Some(now);
        self.taa_frame = self.taa_frame.wrapping_add(1);
        self.taa_frame_read = self.taa_read;
        self.taa_read ^= 1;
    }
}

/// Why a frame drops the temporal history: everything an effect kept from
/// earlier frames (TAA's history, temporal AO's, SSR's last image, the
/// camera and models motion vectors are measured from). Decided once per
/// frame in `Renderer3D::prepare`, before any effect prepares, so they all
/// agree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[doc(hidden)]
pub struct HistoryReset {
    /// Shader reload or rollback: the old image has different shading.
    pub content: bool,
    /// The game asked (`Graphics::reset_temporal_history`): a teleport or a new
    /// scene the camera can't tell apart from motion.
    pub requested: bool,
    /// The targets are made again (a resize, a render scale change or an
    /// effect/sample count switched, or presentation interrupted/recreated)
    /// and no history of the window's size outlives them (the temporal
    /// upscaler's does a change of scale):
    /// old history images have incompatible dimensions/samples or describe a
    /// scene from before presentation stopped. Render-scale controllers write
    /// `Post::render_scale`; prepare_view computes the size before this check.
    pub targets: bool,
    /// The camera jumped far or turned sharply (see `camera_cut`): the
    /// last frame shows somewhere else.
    pub camera_cut: bool,
}

impl HistoryReset {
    /// Whether the frame starts over.
    pub fn any(self) -> bool {
        self.requested || self.targets || self.camera_cut || self.content
    }
}

/// Whether the camera `now` is a cut from the one `before`: it turned a
/// lot or jumped far in one frame, so what was drawn then is no history.
fn camera_cut(before: Mat4, now: Mat4) -> bool {
    // Where the view starts and which way it looks (reverse-Z: the near
    // plane is at depth 1, the far plane at 0). The second point is half
    // way in depth, not on the far plane: without one (an infinite far
    // plane) depth 0 is infinitely far, and its direction would be NaN, a
    // cut every frame.
    let eye = |m: Mat4| {
        let inverse = m.inverse();
        let near = inverse.project_point3(Vec3::Z);
        let ahead = inverse.project_point3(Vec3::new(0.0, 0.0, 0.5));
        (near, (ahead - near).normalize_or_zero())
    };
    let (a, b) = (eye(before), eye(now));
    !(a.0.distance(b.0) < TAA_CUT_DISTANCE && a.1.dot(b.1) > TAA_CUT_ANGLE.cos())
}

/// A camera cut: this far apart (world units), or turned this much (radians).
const TAA_CUT_DISTANCE: f32 = 50.0;

const TAA_CUT_ANGLE: f32 = std::f32::consts::FRAC_PI_4;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_still_camera_without_a_far_plane_is_no_cut() {
        for far in [1000.0, f32::INFINITY] {
            let projection = crate::three::reverse_z_perspective(1.0, 1.5, 0.01, far);
            // At (0, 2, 6), looking along -z; then turned around.
            let view = Mat4::from_translation(Vec3::new(0.0, -2.0, -6.0));
            let camera = projection * view;
            assert!(!camera_cut(camera, camera), "far {far}: the same camera is no cut");
            // Negative control: turned around, it is one.
            let back = Mat4::from_rotation_y(std::f32::consts::PI) * view;
            assert!(
                camera_cut(camera, projection * back),
                "far {far}: turned around is a cut"
            );
        }
    }
}
