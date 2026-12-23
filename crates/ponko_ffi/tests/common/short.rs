//! Short forms of the versioned calls, for tests of the fields they embed: a
//! header, the current values, then only the embedded struct read or
//! replaced. Tests take it with `#[path = "common/short.rs"] mod short;`.
#![allow(dead_code)]
use ponko_ffi::*;

/// `T`, a versioned descriptor, zeroed with its header set to `version`.
pub fn header<T>(version: u32) -> T {
    assert!(size_of::<T>() >= 8);
    // SAFETY: descriptors are plain data that starts with two `u32`s.
    unsafe {
        let mut value = std::mem::zeroed::<T>();
        (&raw mut value)
            .cast::<[u32; 2]>()
            .write([size_of::<T>() as u32, version]);
        value
    }
}

macro_rules! embedded {
    ($($(#[$doc:meta])* $get:ident $set:ident $plain:ident in $ex:ident.$field:ident, $version:ident, $get_ex:ident $set_ex:ident;)*) => { $(
        $(#[$doc])*
        /// # Safety
        /// As the versioned call.
        pub unsafe fn $get(ctx: *mut PonkoCtx, out: *mut $plain) -> PonkoStatus {
            let mut x: $ex = header($version);
            // SAFETY: forwarded caller contract.
            unsafe {
                let status = $get_ex(ctx, &mut x);
                if status == PonkoStatus::PONKO_OK {
                    *out = x.$field;
                }
                status
            }
        }
        $(#[$doc])*
        /// # Safety
        /// As the versioned call.
        pub unsafe fn $set(ctx: *mut PonkoCtx, value: *const $plain) -> PonkoStatus {
            let mut x: $ex = header($version);
            // SAFETY: forwarded caller contract.
            unsafe {
                let status = $get_ex(ctx, &mut x);
                if status != PonkoStatus::PONKO_OK {
                    return status;
                }
                x.$field = *value;
                $set_ex(ctx, &x)
            }
        }
    )* };
}
embedded! {
    /// The camera inside `PonkoCamera3DEx`.
    get_camera3d set_camera3d PonkoCamera3D in PonkoCamera3DEx.camera, PONKO_CAMERA3D_EX_VERSION, ponko_ctx_camera3d_ex ponko_ctx_set_camera3d_ex;
    /// The lighting inside `PonkoLightingEx`.
    get_lighting set_lighting PonkoLighting in PonkoLightingEx.lighting, PONKO_LIGHTING_EX_VERSION, ponko_ctx_lighting_ex ponko_ctx_set_lighting_ex;
    /// The settings inside `PonkoPostEx`.
    get_post set_post PonkoPost in PonkoPostEx.post, PONKO_POST_EX_VERSION, ponko_ctx_post_ex ponko_ctx_set_post_ex;
}

/// `desc` in its versioned form.
pub fn material_ex(desc: PonkoMaterialDesc) -> PonkoMaterialDescEx {
    let mut x: PonkoMaterialDescEx = header(PONKO_MATERIAL_DESC_EX_VERSION);
    // SAFETY: a local with its header set.
    assert_eq!(
        unsafe { ponko_material_desc_ex_defaults(&mut x) },
        PonkoStatus::PONKO_OK
    );
    x.desc = desc;
    x
}

/// A query filter with its defaults: every solid collider, no sensors.
pub fn query_filter() -> PonkoQueryFilterEx {
    let mut x: PonkoQueryFilterEx = header(PONKO_QUERY_FILTER_EX_VERSION);
    // SAFETY: a local with its header set.
    assert_eq!(unsafe { ponko_query_filter_ex_defaults(&mut x) }, PonkoStatus::PONKO_OK);
    x
}

/// Reads a UI's theme without its tokens.
/// # Safety
/// As `ponko_ctx_ui_theme_ex`; `out` writable.
pub unsafe fn get_ui_theme(ctx: *mut PonkoCtx, target: u64, out: *mut PonkoUiTheme) -> PonkoStatus {
    let mut x: PonkoUiThemeEx = header(PONKO_UI_THEME_EX_VERSION);
    // SAFETY: forwarded caller contract.
    unsafe {
        let status = ponko_ctx_ui_theme_ex(ctx, target, &mut x);
        if status == PonkoStatus::PONKO_OK {
            *out = x.theme;
        }
        status
    }
}

/// Changes a UI's theme, keeping its tokens.
/// # Safety
/// As `ponko_ctx_ui_set_theme_ex`; `theme` null or readable.
pub unsafe fn set_ui_theme(ctx: *mut PonkoCtx, target: u64, theme: *const PonkoUiTheme) -> PonkoStatus {
    let mut x: PonkoUiThemeEx = header(PONKO_UI_THEME_EX_VERSION);
    // SAFETY: forwarded caller contract.
    unsafe {
        let status = ponko_ctx_ui_theme_ex(ctx, target, &mut x);
        if status != PonkoStatus::PONKO_OK {
            return status;
        }
        if theme.is_null() {
            return ponko_ctx_ui_set_theme_ex(ctx, target, std::ptr::null());
        }
        x.theme = *theme;
        ponko_ctx_ui_set_theme_ex(ctx, target, &x)
    }
}

/// One UI frame of `input`, without the widget set's.
/// # Safety
/// As `ponko_ctx_ui_frame_ex`.
pub unsafe fn ui_frame(ctx: *mut PonkoCtx, target: u64, viewport: PonkoVec2, input: &PonkoUiInput) -> PonkoStatus {
    let mut x: PonkoUiInputEx = header(PONKO_UI_INPUT_EX_VERSION);
    // SAFETY: forwarded caller contract; `x` is a local with its header set.
    unsafe {
        assert_eq!(ponko_ui_input_ex_default(&mut x), PonkoStatus::PONKO_OK);
        x.input = *input;
        ponko_ctx_ui_frame_ex(ctx, target, viewport, &x)
    }
}

/// An empty UI event to read into.
pub fn ui_event() -> PonkoUiEventEx {
    header(PONKO_UI_EVENT_EX_VERSION)
}

/// `ponko_ctx_create_material_ex` from the base description.
/// # Safety
/// As the versioned call; `desc` readable.
pub unsafe fn create_material(
    ctx: *mut PonkoCtx,
    desc: *const PonkoMaterialDesc,
    out: *mut PonkoMaterial,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { ponko_ctx_create_material_ex(ctx, &material_ex(*desc), out) }
}

/// `ponko_ctx_update_material_ex` from the base description.
/// # Safety
/// As the versioned call; `desc` readable.
pub unsafe fn update_material(
    ctx: *mut PonkoCtx,
    material: PonkoMaterial,
    desc: *const PonkoMaterialDesc,
) -> PonkoStatus {
    // SAFETY: forwarded caller contract.
    unsafe { ponko_ctx_update_material_ex(ctx, material, &material_ex(*desc)) }
}

/// `ponko_ctx_set_target_cameras_ex` with one camera.
/// # Safety
/// As the versioned call.
pub unsafe fn set_target_camera(ctx: *mut PonkoCtx, camera: &PonkoTargetCamera) -> PonkoStatus {
    let mut x: PonkoTargetCameraEx = header(PONKO_TARGET_CAMERA_EX_VERSION);
    // SAFETY: forwarded caller contract; `x` is a local with its header set.
    unsafe {
        assert_eq!(ponko_target_camera_ex_from(camera, &mut x), PonkoStatus::PONKO_OK);
        ponko_ctx_set_target_cameras_ex(ctx, [&raw const x].as_ptr(), 1)
    }
}

/// `ponko_ctx_set_particle_emitter3d_ex` from the base settings.
/// # Safety
/// As the versioned call.
pub unsafe fn set_emitter3d(ctx: *mut PonkoCtx, entity: u64, settings: &PonkoParticleSettings3D) -> PonkoStatus {
    let mut x: PonkoParticleSettings3DEx = header(PONKO_PARTICLE_SETTINGS3D_EX_VERSION);
    // SAFETY: forwarded caller contract; `x` is a local with its header set.
    unsafe {
        assert_eq!(ponko_particle_settings3d_ex_defaults(&mut x), PonkoStatus::PONKO_OK);
        x.settings = *settings;
        ponko_ctx_set_particle_emitter3d_ex(ctx, entity, &x)
    }
}

/// `ponko_ctx_bake_navmesh_ex` with the base settings.
/// # Safety
/// As the versioned call.
pub unsafe fn bake_navmesh(
    ctx: *mut PonkoCtx,
    sources: *const PonkoNavSources,
    settings: &PonkoNavBakeSettings,
) -> PonkoStatus {
    let mut x: PonkoNavBakeSettingsEx = header(PONKO_NAV_BAKE_SETTINGS_EX_VERSION);
    x.settings = *settings;
    // SAFETY: forwarded caller contract; `x` is a local with its header set.
    unsafe { ponko_ctx_bake_navmesh_ex(ctx, sources, &x) }
}

/// The versioned form of a 2D filter and its groups.
pub fn filter2d(filter: PonkoQueryFilter2D, groups: PonkoCollisionGroups) -> PonkoQueryFilterEx {
    let mut x = query_filter();
    (x.exclude, x.exclude_entity) = (filter.exclude, filter.exclude_entity);
    (x.groups, x.sensors) = (groups, filter.sensors);
    x
}

/// The versioned form of a debug style.
pub fn style2d(style: PonkoDebugStyle) -> PonkoDebugStyleEx {
    let mut x: PonkoDebugStyleEx = header(PONKO_DEBUG_STYLE_EX_VERSION);
    // SAFETY: a local with its header set.
    assert_eq!(unsafe { ponko_debug_style_ex_defaults(&mut x) }, PonkoStatus::PONKO_OK);
    (x.seconds, x.width, x.size, x.on_top) = (style.seconds, style.width, style.size, style.on_top);
    x.space = style.screen as u32;
    x
}

/// `ponko_ctx_ui_push_screen_with_mode`: modal or modeless.
/// # Safety
/// As the call.
pub unsafe fn push_screen(ctx: *mut PonkoCtx, target: u64, root: u64, modal: bool) -> PonkoStatus {
    let mode = if modal {
        PonkoUiScreenMode::PONKO_UI_SCREEN_MODE_MODAL
    } else {
        PonkoUiScreenMode::PONKO_UI_SCREEN_MODE_MODELESS
    };
    // SAFETY: forwarded caller contract.
    unsafe { ponko_ctx_ui_push_screen_with_mode(ctx, target, root, mode as u32) }
}

/// The base counts of `ponko_ctx_live_counts_ex`.
/// # Safety
/// As the call.
pub unsafe fn live_counts(ctx: *mut PonkoCtx, out: &mut PonkoLiveCounts) -> PonkoStatus {
    let mut x: PonkoLiveCountsEx = header(PONKO_LIVE_COUNTS_EX_VERSION);
    // SAFETY: forwarded caller contract; `x` is a local with its header set.
    let status = unsafe { ponko_ctx_live_counts_ex(ctx, &mut x) };
    *out = x.counts;
    status
}

/// `ponko_ctx_set_touch_controls_ex` without styles or places.
/// # Safety
/// `controls` holds `count` values, their strings NUL-terminated.
pub unsafe fn set_touch_controls(
    ctx: *mut PonkoCtx,
    controls: *const PonkoTouchControl,
    count: usize,
    show: u32,
    over_screens: bool,
) -> PonkoStatus {
    let mut x: PonkoTouchControlsDesc = header(PONKO_TOUCH_CONTROLS_DESC_VERSION);
    // SAFETY: forwarded caller contract; `x` is a local with its header set.
    unsafe {
        assert_eq!(ponko_touch_controls_desc_defaults(&mut x), PonkoStatus::PONKO_OK);
        (x.controls, x.count, x.show, x.over_screens) = (controls, count, show, over_screens);
        ponko_ctx_set_touch_controls_ex(ctx, &x)
    }
}

/// The default draw options.
pub fn draw_params() -> PonkoDrawParams {
    let mut x: PonkoDrawParams = header(PONKO_DRAW_PARAMS_VERSION);
    // SAFETY: a local with its header set.
    assert_eq!(unsafe { ponko_draw_params_defaults(&mut x) }, PonkoStatus::PONKO_OK);
    x
}

/// The default text options.
pub fn text_params() -> PonkoTextParams {
    let mut x: PonkoTextParams = header(PONKO_TEXT_PARAMS_VERSION);
    // SAFETY: a local with its header set.
    assert_eq!(unsafe { ponko_text_params_defaults(&mut x) }, PonkoStatus::PONKO_OK);
    x
}
