//! glTF light units and HDR environments from C (Rust
//! `SceneSettings::light_gltf`, `ModelLight::place_exposed` and
//! `EnvironmentMap`): place a file's lights with an EV100 exposure, place one
//! light of your own the same way, and light the whole scene with a linear
//! HDR or EXR panorama, six cube faces or the procedural studio.
//!
//! The Rust `EnvironmentMap` is not a handle here: the loaders set the
//! scene's environment (`ctx.scene3d.environment`) directly, so there is
//! nothing to free.
use std::ffi::c_char;

use ponko::render::{EnvironmentMap, ModelCamera, ModelLight, ModelLightKind, ModelProjection};

use crate::ctx::{PonkoCtx, ctx_access, out, text};
use crate::three::{
    PonkoCamera3D, PonkoPointLight3D, PonkoSpotLight3D, PonkoTransform3D, camera_from_c, camera_to_c, transform_from_c,
    transform_to_c,
};
use crate::types::{PonkoColor, to_c};
use crate::{PonkoStatus, boundary, engine_error, invalid};

/// Which kind of light a `PonkoModelLight` is (Rust `ModelLightKind`).
/// ```
/// assert_eq!(ponko_ffi::PonkoModelLightKind::PONKO_MODEL_LIGHT_SUN as u32, 2);
/// ```
#[repr(C)]
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PonkoModelLightKind {
    /// A point light: `point` is used.
    PONKO_MODEL_LIGHT_POINT = 0,
    /// A spot light shining along its -Z: `spot` is used.
    PONKO_MODEL_LIGHT_SPOT = 1,
    /// The directional light that is the scene's sun: `sun_color` and `sun_intensity` are used.
    PONKO_MODEL_LIGHT_SUN = 2,
}

/// The size of the `name` of a `PonkoModelLight` or `PonkoModelCamera`, with
/// its closing NUL: a longer name is cut off.
pub const PONKO_MODEL_NAME_SIZE: usize = 64;

/// A light as a glTF file places it (Rust `ModelLight`), from
/// `ponko_ctx_load_lights`, for `ponko_ctx_spawn_light` and
/// `ponko_ctx_place_light_exposed`. Only the fields of its `kind` are read.
/// Point and spot intensities are the file's candela divided by 683, as
/// Blender converts its watts; the sun's is in lux.
/// ```
/// let l = ponko_ffi::PonkoModelLight::default();
/// assert_eq!(l.kind as u32, 0);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoModelLight {
    /// Which of `point`, `spot` or the sun fields is used.
    pub kind: PonkoModelLightKind,
    /// Where it is relative to the model; it points along its -Z.
    pub transform: PonkoTransform3D,
    /// The point light (`PONKO_MODEL_LIGHT_POINT`).
    pub point: PonkoPointLight3D,
    /// The spot light (`PONKO_MODEL_LIGHT_SPOT`).
    pub spot: PonkoSpotLight3D,
    /// The sun's sRGB color (`PONKO_MODEL_LIGHT_SUN`).
    pub sun_color: PonkoColor,
    /// The sun's illuminance in lux, before exposure.
    pub sun_intensity: f32,
    /// Its name in the file, NUL-terminated, or empty. Not read when placed.
    pub name: [c_char; PONKO_MODEL_NAME_SIZE],
    /// The joint of the file's skeleton its node is, or -1: attach the
    /// light's entity there and it follows the node's animation. Not read
    /// when placed.
    pub joint: i32,
}

/// A camera as a glTF file places it (Rust `ModelCamera`), from
/// `ponko_ctx_load_cameras`; it looks along its -Z.
/// ```
/// assert!(std::mem::size_of::<ponko_ffi::PonkoModelCamera>() > 64);
/// ```
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PonkoModelCamera {
    /// Its name in the file, NUL-terminated, or empty.
    pub name: [c_char; PONKO_MODEL_NAME_SIZE],
    /// Where it is relative to the model.
    pub transform: PonkoTransform3D,
    /// Whether things keep their size at any distance.
    pub orthographic: bool,
    /// Vertical field of view in radians (perspective).
    pub fov_y: f32,
    /// Width over height, or 0 if the file gives none (perspective).
    pub aspect: f32,
    /// Half the view's width, in world units (orthographic).
    pub half_width: f32,
    /// Half the view's height, in world units (orthographic).
    pub half_height: f32,
    /// Nothing closer than this is drawn.
    pub near_plane: f32,
    /// Nothing farther than this is drawn, or 0 for no far plane.
    pub far_plane: f32,
}

impl Default for PonkoModelLight {
    /// A white point light of intensity 1 at the model's origin.
    fn default() -> Self {
        let point = ponko::d3::PointLight::default();
        let spot = ponko::d3::SpotLight::default();
        Self {
            kind: PonkoModelLightKind::PONKO_MODEL_LIGHT_POINT,
            transform: crate::three::ponko_transform3d_at(crate::three::PonkoVec3 { x: 0.0, y: 0.0, z: 0.0 }),
            point: to_c(point),
            spot: to_c(spot),
            sun_color: to_c(ponko::color::Color::WHITE),
            sun_intensity: 1.0,
            name: [0; PONKO_MODEL_NAME_SIZE],
            joint: -1,
        }
    }
}

/// `name`, cut off between two characters where the array ends.
fn name_to_c(name: &str) -> [c_char; PONKO_MODEL_NAME_SIZE] {
    let mut to = [0; PONKO_MODEL_NAME_SIZE];
    let mut end = name.len().min(PONKO_MODEL_NAME_SIZE - 1);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    for (to, &byte) in to.iter_mut().zip(&name.as_bytes()[..end]) {
        *to = byte as c_char;
    }
    to
}

/// `None` for a kind of light this header has no constant for.
fn model_light_to_c(light: &ModelLight) -> Option<PonkoModelLight> {
    let mut to = PonkoModelLight {
        transform: transform_to_c(light.transform),
        name: name_to_c(&light.name),
        joint: light.joint.and_then(|j| i32::try_from(j).ok()).unwrap_or(-1),
        ..Default::default()
    };
    match light.kind {
        ModelLightKind::Point(point) => to.point = to_c(point),
        ModelLightKind::Spot(spot) => {
            to.kind = PonkoModelLightKind::PONKO_MODEL_LIGHT_SPOT;
            to.spot = to_c(spot);
        }
        ModelLightKind::Sun { color, intensity } => {
            to.kind = PonkoModelLightKind::PONKO_MODEL_LIGHT_SUN;
            to.sun_color = to_c(color);
            to.sun_intensity = intensity;
        }
        _ => return None,
    }
    Some(to)
}

fn model_camera_to_c(camera: &ModelCamera) -> PonkoModelCamera {
    let mut to = PonkoModelCamera {
        name: name_to_c(&camera.name),
        transform: transform_to_c(camera.transform),
        orthographic: false,
        fov_y: 0.0,
        aspect: 0.0,
        half_width: 0.0,
        half_height: 0.0,
        near_plane: 0.0,
        far_plane: 0.0,
    };
    match camera.projection {
        ModelProjection::Perspective {
            fov_y,
            aspect,
            near,
            far,
        } => {
            (to.fov_y, to.aspect) = (fov_y, aspect.unwrap_or(0.0));
            (to.near_plane, to.far_plane) = (near, far.unwrap_or(0.0));
        }
        ModelProjection::Orthographic {
            half_width,
            half_height,
            near,
            far,
        } => {
            to.orthographic = true;
            (to.half_width, to.half_height) = (half_width, half_height);
            (to.near_plane, to.far_plane) = (near, far);
        }
    }
    to
}

/// Writes as many of `items` as fit, and how many there are.
///
/// # Safety
/// `to` writable for `capacity` items (or null with capacity 0); `out_count` null or writable.
unsafe fn write_list<T: Copy>(
    items: &[T],
    to: *mut T,
    capacity: usize,
    out_count: *mut usize,
) -> Result<(), crate::Failure> {
    if to.is_null() && capacity > 0 {
        return Err(invalid("the output list is null"));
    }
    // SAFETY: caller contract.
    unsafe {
        out(out_count, items.len())?;
        for (i, &item) in items.iter().take(capacity).enumerate() {
            to.add(i).write(item);
        }
    }
    Ok(())
}

/// The lights the glTF file at `path` places (`KHR_lights_punctual`),
/// relative to the model (Rust `Graphics::load_lights`): none for a file
/// without lights. Writes up to `capacity` of them to `out_lights` and how
/// many there are to `out_count`: call it with capacity 0 for the number.
/// Loads the file if it isn't loaded yet. Place each with
/// `ponko_ctx_spawn_light`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_load_lights(std::ptr::null_mut(), c"a.glb".as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx; `path` NUL-terminated; `out_lights` writable for `capacity`
/// lights (or null with capacity 0); `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_load_lights(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    out_lights: *mut PonkoModelLight,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let path = text(path)?;
        ctx_access(ctx, |c| {
            let lights = c.gfx.try_load_lights(path).map_err(engine_error)?;
            let lights: Vec<_> = lights.iter().filter_map(model_light_to_c).collect();
            write_list(&lights, out_lights, capacity, out_count)
        })
    })
}

/// The cameras the glTF file at `path` places, relative to the model (Rust
/// `Graphics::load_cameras`), listed as `ponko_ctx_load_lights` lists lights.
/// Look through one with `ponko_model_camera_apply`.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_load_cameras(std::ptr::null_mut(), c"a.glb".as_ptr(), std::ptr::null_mut(), 0, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx; `path` NUL-terminated; `out_cameras` writable for `capacity`
/// cameras (or null with capacity 0); `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_load_cameras(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    out_cameras: *mut PonkoModelCamera,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let path = text(path)?;
        ctx_access(ctx, |c| {
            let cameras = c.gfx.try_load_cameras(path).map_err(engine_error)?;
            let cameras: Vec<_> = cameras.iter().map(model_camera_to_c).collect();
            write_list(&cameras, out_cameras, capacity, out_count)
        })
    })
}

/// Spawns a file's point or spot light where it is for a model at `at` (Rust
/// `ModelLight::spawn`). A sun isn't an entity: `out_spawned` gets false, and
/// you set `sun_color` on the scene's lighting yourself.
/// ```
/// let at = ponko_ffi::ponko_transform3d_at(ponko_ffi::PonkoVec3 { x: 0.0, y: 0.0, z: 0.0 });
/// let l = ponko_ffi::ponko_model_light_default();
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_spawn_light(std::ptr::null_mut(), &l, at, std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx; `light` readable; `out_entity` and `out_spawned` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_spawn_light(
    ctx: *mut PonkoCtx,
    light: *const PonkoModelLight,
    at: PonkoTransform3D,
    out_entity: *mut u64,
    out_spawned: *mut bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let light = light.as_ref().ok_or_else(|| invalid("light is null"))?;
        if out_entity.is_null() || out_spawned.is_null() {
            return Err(invalid("output is null"));
        }
        let light = model_light_from_c(light);
        ctx_access(ctx, |c| {
            let spawned = light.spawn(&mut c.world, &transform_from_c(at));
            out(out_spawned, spawned.is_some())?;
            out(out_entity, spawned.map_or(0, |e| e.to_bits()))
        })
    })
}

/// Puts `camera` where a file's camera is for a model at `at`, with its field
/// of view and clip planes (Rust `ModelCamera::apply`). An orthographic one
/// sets only its place and clip planes.
/// ```
/// let at = ponko_ffi::ponko_transform3d_at(ponko_ffi::PonkoVec3 { x: 0.0, y: 0.0, z: 0.0 });
/// assert_eq!(unsafe { ponko_ffi::ponko_model_camera_apply(std::ptr::null(), at, std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// `shot` readable; `camera` readable and writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_model_camera_apply(
    shot: *const PonkoModelCamera,
    at: PonkoTransform3D,
    camera: *mut PonkoCamera3D,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let (Some(shot), Some(camera)) = (shot.as_ref(), camera.as_mut()) else {
            return Err(invalid("the model's camera or the camera is null"));
        };
        let projection = if shot.orthographic {
            ModelProjection::Orthographic {
                half_width: shot.half_width,
                half_height: shot.half_height,
                near: shot.near_plane,
                far: shot.far_plane,
            }
        } else {
            ModelProjection::Perspective {
                fov_y: shot.fov_y,
                aspect: (shot.aspect > 0.0).then_some(shot.aspect),
                near: shot.near_plane,
                far: (shot.far_plane > 0.0).then_some(shot.far_plane),
            }
        };
        let shot = ModelCamera {
            name: String::new(),
            transform: transform_from_c(shot.transform),
            projection,
        };
        let mut to = camera_from_c(ponko::render::SceneSettings::default().camera, camera)?;
        shot.apply(&mut to, &transform_from_c(at));
        *camera = camera_to_c(&to);
        Ok(())
    })
}

/// The default `PonkoModelLight`: a white point light at the model's origin.
/// ```
/// assert_eq!(ponko_ffi::ponko_model_light_default().sun_intensity, 1.0);
/// ```
#[unsafe(no_mangle)]
pub extern "C" fn ponko_model_light_default() -> PonkoModelLight {
    PonkoModelLight::default()
}

fn model_light_from_c(light: &PonkoModelLight) -> ModelLight {
    let transform = transform_from_c(light.transform);
    let kind = match light.kind {
        PonkoModelLightKind::PONKO_MODEL_LIGHT_POINT => ModelLightKind::Point(to_c(light.point)),
        PonkoModelLightKind::PONKO_MODEL_LIGHT_SPOT => ModelLightKind::Spot(to_c(light.spot)),
        PonkoModelLightKind::PONKO_MODEL_LIGHT_SUN => ModelLightKind::Sun {
            color: to_c(light.sun_color),
            intensity: light.sun_intensity,
        },
    };
    ModelLight {
        name: String::new(),
        transform,
        kind,
        joint: None,
    }
}

/// How many point and spot lights the glTF file at `path` places, which is how
/// many entities `ponko_ctx_light_gltf` spawns for it (its directional light
/// is the scene's sun and spawns none). Loads the file if it isn't loaded yet.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_gltf_local_light_count(std::ptr::null_mut(), c"a.glb".as_ptr(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx; `path` NUL-terminated; `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_gltf_local_light_count(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let path = text(path)?;
        ctx_access(ctx, |c| {
            let lights = c.gfx.try_load_lights(path).map_err(engine_error)?;
            let local = lights
                .iter()
                .filter(|l| !matches!(l.kind, ModelLightKind::Sun { .. }))
                .count();
            out(out_count, local)
        })
    })
}

/// Sets up the lighting of a glTF preview from the file at `path` (Rust
/// `SceneSettings::light_gltf`, with the file's lights from
/// `Graphics::try_load_lights`): its punctual lights placed at `at` with
/// exposure `ev100` (lux and candela are multiplied by `1 / (1.2 * 2^ev100)`,
/// a non-finite `ev100` is 0, the rest limited to ±32), the hue-preserving
/// tone curve, and the neutral studio environment if the scene has none. The
/// file's directional light replaces the scene's sun. Call once per loaded
/// scene.
///
/// The spawned point and spot lights' entities go to `out_entities`, so a
/// viewer can despawn them when changing models; `capacity` must hold all of
/// them (`ponko_ctx_gltf_local_light_count`), else nothing changes and the
/// status is `PONKO_INVALID_ARGUMENT`. Pass null with capacity 0 to not get
/// them. The number of entities is written to `out_count`. Errors name the
/// file.
/// ```
/// let at = ponko_ffi::ponko_transform3d_at(ponko_ffi::PonkoVec3 { x: 0.0, y: 0.0, z: 0.0 });
/// let status = unsafe { ponko_ffi::ponko_ctx_light_gltf(std::ptr::null_mut(), c"a.glb".as_ptr(), at, 8.0, std::ptr::null_mut(), 0, std::ptr::null_mut()) };
/// assert_eq!(status as u32, 1);
/// ```
/// # Safety
/// Live ctx; `path` NUL-terminated; `out_entities` writable for `capacity`
/// entities (or null with capacity 0); `out_count` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_light_gltf(
    ctx: *mut PonkoCtx,
    path: *const c_char,
    at: PonkoTransform3D,
    ev100: f32,
    out_entities: *mut u64,
    capacity: usize,
    out_count: *mut usize,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let path = text(path)?;
        if out_count.is_null() {
            return Err(invalid("out_count is null"));
        }
        if out_entities.is_null() && capacity > 0 {
            return Err(invalid("out_entities is null"));
        }
        ctx_access(ctx, |c| {
            let lights = c.gfx.try_load_lights(path).map_err(engine_error)?;
            let local = lights
                .iter()
                .filter(|l| !matches!(l.kind, ModelLightKind::Sun { .. }))
                .count();
            if !out_entities.is_null() && capacity < local {
                return Err(invalid("capacity is below the file's local light count"));
            }
            let spawned = c
                .scene3d
                .light_gltf(&mut c.world, &lights, &transform_from_c(at), ev100);
            if !out_entities.is_null() {
                for (i, entity) in spawned.iter().enumerate() {
                    out_entities.add(i).write(entity.to_bits());
                }
            }
            out(out_count, spawned.len())
        })
    })
}

/// Places one light as a glTF file places it, with a camera exposure (Rust
/// `ModelLight::place_exposed`): lux and candela are multiplied by
/// `1 / (1.2 * 2^ev100)` (a non-finite `ev100` is 0, the rest limited to ±32).
/// A point or spot light spawns an entity (written to `out_entity`, with
/// `out_spawned` true); a point or spot light with `range` equal to
/// the loader's derived reach grows it to where the exposed light fades. The
/// sun sets the scene's sun direction, color and intensity and spawns nothing
/// (`out_spawned` false, `out_entity` 0). Use one `ev100` for all the lights
/// of a scene. `light` is read during the call only.
/// ```
/// let at = ponko_ffi::ponko_transform3d_at(ponko_ffi::PonkoVec3 { x: 0.0, y: 0.0, z: 0.0 });
/// let l = ponko_ffi::ponko_model_light_default();
/// let status = unsafe { ponko_ffi::ponko_ctx_place_light_exposed(std::ptr::null_mut(), &l, at, 8.0, std::ptr::null_mut(), std::ptr::null_mut()) };
/// assert_eq!(status as u32, 1);
/// ```
/// # Safety
/// Live ctx; `light` readable; `out_entity` and `out_spawned` writable (or null).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_place_light_exposed(
    ctx: *mut PonkoCtx,
    light: *const PonkoModelLight,
    at: PonkoTransform3D,
    ev100: f32,
    out_entity: *mut u64,
    out_spawned: *mut bool,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let light = light.as_ref().ok_or_else(|| invalid("light is null"))?;
        let light = model_light_from_c(light);
        if !(light.transform.scale.is_finite() && light.transform.position.is_finite()) {
            return Err(invalid("the light's transform isn't finite"));
        }
        ctx_access(ctx, |c| {
            let placed = light.place_exposed(&mut c.world, &mut c.scene3d.lighting, &transform_from_c(at), ev100);
            if !out_entity.is_null() {
                out_entity.write(placed.map_or(0, |e| e.to_bits()));
            }
            if !out_spawned.is_null() {
                out_spawned.write(placed.is_some());
            }
            Ok(())
        })
    })
}

/// Lights the scene with a linear HDR or EXR panorama (Rust
/// `Graphics::try_load_environment`, set as `ctx.scene3d.environment`): a
/// 2:1 latitude-longitude image with +Y at the top and +X at the center, from
/// the asset sources or `assets/`. The renderer filters it into the same
/// lighting atlas as the sky and local probes the first frame it is drawn.
/// The visible sky and fog stay `PonkoSky`'s. On failure (not found, not an
/// image, non-finite radiance, not 2:1) the old environment stays.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_load_environment(std::ptr::null_mut(), c"a.hdr".as_ptr()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx; `path` NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_load_environment(ctx: *mut PonkoCtx, path: *const c_char) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        let path = text(path)?;
        ctx_access(ctx, |c| {
            c.scene3d.environment = Some(c.gfx.try_load_environment(path).map_err(engine_error)?);
            Ok(())
        })
    })
}

/// Lights the scene with six linear HDR or EXR images, a cubemap (Rust
/// `Graphics::try_load_environment_cube`): `paths` points to six
/// NUL-terminated paths in the order +X, -X, +Y, -Y, +Z, -Z, all equal-size
/// squares. At each face center the directions to the right and up are
/// (-Z, +Y), (+Z, +Y), (+X, -Z), (+X, +Z), (+X, +Y) and (-X, +Y). On failure
/// the old environment stays.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_load_environment_cube(std::ptr::null_mut(), std::ptr::null()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx; `paths` readable for six NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_load_environment_cube(
    ctx: *mut PonkoCtx,
    paths: *const *const c_char,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        if paths.is_null() {
            return Err(invalid("paths is null"));
        }
        let mut faces = [""; 6];
        for (i, face) in faces.iter_mut().enumerate() {
            *face = text(paths.add(i).read())?;
        }
        ctx_access(ctx, |c| {
            c.scene3d.environment = Some(c.gfx.try_load_environment_cube(faces).map_err(engine_error)?);
            Ok(())
        })
    })
}

/// Lights the scene with the neutral procedural studio (Rust
/// `EnvironmentMap::studio`): a broad ceiling light, two softboxes and dim
/// fill, with no image to load.
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_set_studio_environment(std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_set_studio_environment(ctx: *mut PonkoCtx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.scene3d.environment = Some(EnvironmentMap::studio());
            Ok(())
        })
    })
}

/// Goes back to lighting the scene from the sky (Rust: setting
/// `ctx.scene3d.environment` to `None`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_clear_environment(std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_clear_environment(ctx: *mut PonkoCtx) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe {
        ctx_access(ctx, |c| {
            c.scene3d.environment = None;
            Ok(())
        })
    })
}

/// Whether the scene has an environment map set (Rust
/// `ctx.scene3d.environment.is_some()`).
/// ```
/// assert_eq!(unsafe { ponko_ffi::ponko_ctx_has_environment(std::ptr::null_mut(), std::ptr::null_mut()) } as u32, 1);
/// ```
/// # Safety
/// Live ctx; `out_has` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ponko_ctx_has_environment(ctx: *mut PonkoCtx, out_has: *mut bool) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    boundary(|| unsafe { ctx_access(ctx, |c| out(out_has, c.scene3d.environment.is_some())) })
}
