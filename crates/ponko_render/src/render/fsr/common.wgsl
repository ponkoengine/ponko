// AMD FidelityFX Super Resolution 3.1 upscaler, ported to WGSL.
//
// A port of the FSR 3.1.6 upscaler's shaders (AMD FSR SDK 2.4.0,
// Kits/FidelityFX/upscalers/fsr3/include/gpu/fsr3upscaler and
// api/internal/gpu/ffx_core*.h), which AMD licenses under the MIT licence:
//
// Copyright (C) Advanced Micro Devices, Inc. All rights reserved.
//
// Permission is hereby granted, free of charge, to any person obtaining a
// copy of this software and associated documentation files (the
// "Software"), to deal in the Software without restriction, including
// without limitation the rights to use, copy, modify, merge, publish,
// distribute, sublicense, and/or sell copies of the Software, and to permit
// persons to whom the Software is furnished to do so, subject to the
// following conditions:
//
// The above copyright notice and this permission notice shall be included
// in all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
// OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
// MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
// NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
// DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
// OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
// USE OR OTHER DEALINGS IN THE SOFTWARE.
//
// What differs from the original, for WGSL and this engine: 32-bit math
// only; the input colour is the engine's tone mapped frame (exposure 1, no
// pre-exposure, no auto exposure, so the luma pyramid's frame information
// is dropped and the single-pass downsampler becomes a small pyramid pass);
// motion vectors are worked out in the first pass from the depth and the
// cameras plus moved models' own motion (render resolution, in UV, pointing
// to the previous frame, +y down); depth is reversed (1 near); the
// reconstructed previous depth is an atomic buffer instead of a texture;
// textures that are sampled with filtering are four-channel half floats
// (the formats WGSL can store to and filter everywhere); history from
// before a reset is never read instead of being cleared.

struct Fsr {
    // Device depth to view depth: view = [1] / (device - [0]); [2], [3]:
    // 1 / the projection's x and y scale.
    device_to_view: vec4<f32>,
    render_size: vec2<f32>,
    upscale_size: vec2<f32>,
    prev_render_size: vec2<f32>,
    prev_upscale_size: vec2<f32>,
    // Jitter in render pixels (+x right, +y down), this frame's and the last.
    jitter: vec2<f32>,
    prev_jitter: vec2<f32>,
    // render size / upscale size
    downscale: vec2<f32>,
    frame_index: f32,
    jitter_phases: f32,
    // RCAS: exp2(-stops), 0 off.
    sharpness: f32,
    view_to_meters: f32,
    delta_time: f32,
    velocity_factor: f32,
    accumulation_per_frame: f32,
    min_disocclusion_accumulation: f32,
    reactive_scale: f32,
    _pad: f32,
};

@group(0) @binding(0) var<uniform> c: Fsr;

const FP16_MIN: f32 = 6.10e-05;
const FP16_MAX: f32 = 65504.0;
const EPSILON: f32 = 6.10e-05;
const TONEMAP_EPSILON: f32 = 6.10e-05;
const FP32_MAX: f32 = 3.402823466e+38;
const FP32_MIN: f32 = 1.175494351e-38;
const RECONSTRUCTED_DEPTH_BILINEAR_WEIGHT_THRESHOLD: f32 = 6.10e-04;
const UPSAMPLE_LANCZOS_WEIGHT_SCALE: f32 = 0.0625;
const AVERAGE_LANCZOS_WEIGHT_PER_FRAME: f32 = 0.74 * 0.0625;
const LOCK_THRESHOLD: f32 = 1.0;
const LOCK_MAX: f32 = 2.0;
const REACTIVE: u32 = 0u;
const DISOCCLUSION: u32 = 1u;
const SHADING_CHANGE: u32 = 2u;
const ACCUMULATION: u32 = 3u;

fn render_size() -> vec2<i32> { return vec2<i32>(c.render_size); }
fn upscale_size() -> vec2<i32> { return vec2<i32>(c.upscale_size); }
fn shading_change_render_size() -> vec2<i32> { return vec2<i32>(c.render_size * 0.5); }
fn first_frame() -> bool { return c.frame_index < 0.5; }

fn reconstructed_depth_mv_px_threshold(nearest_depth_in_meters: f32) -> f32 {
    return mix(0.25, 0.75, saturate(nearest_depth_in_meters / 100.0));
}

fn get_4k_velocity(mv: vec2<f32>) -> f32 {
    return length(mv * vec2<f32>(3840.0, 2160.0));
}

fn min_divided_by_max_or(v0: f32, v1: f32, on_zero: f32) -> f32 {
    let m = max(v0, v1);
    return select(on_zero, min(v0, v1) / m, m != 0.0);
}

fn min_divided_by_max(v0: f32, v1: f32) -> f32 {
    return min_divided_by_max_or(v0, v1, 0.0);
}

fn ycocg_to_rgb(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z);
}

fn rgb_to_ycocg(c: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        0.25 * c.r + 0.5 * c.g + 0.25 * c.b,
        0.5 * c.r - 0.5 * c.b,
        -0.25 * c.r + 0.5 * c.g - 0.25 * c.b,
    );
}

fn rgb_to_luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn is_uv_inside(uv: vec2<f32>) -> bool {
    return uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0;
}

fn clamp_load(p: vec2<i32>, offset: vec2<i32>, size: vec2<i32>) -> vec2<i32> {
    return clamp(p + offset, vec2<i32>(0), size - vec2<i32>(1));
}

// The resources are exactly as large as what they hold, so a UV is only
// kept half a texel inside the image.
fn clamp_uv(uv: vec2<f32>, size: vec2<i32>) -> vec2<f32> {
    let s = vec2<f32>(size);
    return clamp(uv * s, vec2<f32>(0.5), s - vec2<f32>(0.5)) / s;
}

fn is_on_screen(p: vec2<i32>, size: vec2<i32>) -> bool {
    return all(vec2<u32>(p) < vec2<u32>(size));
}

fn compute_hr_pos_from_lr_pos(lr: vec2<i32>) -> vec2<i32> {
    let jittered = vec2<f32>(lr) + 0.5 - c.jitter;
    return vec2<i32>(floor(jittered / c.render_size * c.upscale_size));
}

fn view_space_depth(device_depth: f32) -> f32 {
    return c.device_to_view.y / (device_depth - c.device_to_view.x);
}

fn view_space_depth_in_meters(device_depth: f32) -> f32 {
    return view_space_depth(device_depth) * c.view_to_meters;
}

struct Bilinear {
    base: vec2<i32>,
    weights: vec4<f32>,
};

fn bilinear_offset(i: i32) -> vec2<i32> {
    return vec2<i32>(i & 1, i >> 1u);
}

fn bilinear_sampling(uv: vec2<f32>, size: vec2<i32>) -> Bilinear {
    let px = uv * vec2<f32>(size) - vec2<f32>(0.5);
    let f = fract(px);
    var b: Bilinear;
    b.base = vec2<i32>(floor(px));
    b.weights = vec4<f32>(
        (1.0 - f.x) * (1.0 - f.y),
        f.x * (1.0 - f.y),
        (1.0 - f.x) * f.y,
        f.x * f.y,
    );
    return b;
}
