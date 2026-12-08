// AMD FidelityFX frame generation (FSR 3.1.6 frame interpolation and
// optical flow), ported to WGSL.
//
// A port of the frame generation shaders of AMD's FSR SDK 2.4.0
// (Kits/FidelityFX/framegeneration/fsr3/include/gpu/opticalflow,
// .../frameinterpolation and .../spd), which AMD licenses under the MIT
// licence:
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
// What differs from the original, for WGSL and this engine: 32-bit math;
// wave operations become workgroup reductions in shared memory; the
// single-pass downsamplers become one dispatch per level; texture atomics
// (the motion vector fields, the reconstructed depths, the counters and the
// scene change histograms) are atomic storage buffers; every load outside a
// texture reads zero and every store outside one is dropped, as Direct3D's
// do; the scene change histogram is cleared before it is built and the
// previous histogram is double-buffered, instead of both being rewritten
// while other workgroups may still read them; the optical flow's per-level
// vectors live in their own images instead of ping-ponging two sets; the
// motion vectors are worked out from the depth and the cameras plus moved
// models' own motion (render resolution, in UV, pointing to the previous
// frame, +y down), and the depth is reversed (1 near); the interpolation
// sources are the engine's 3D pictures without the UI (the UI is laid over
// the generated frame at the end, so it never smears), read decoded and
// re-encoded to sRGB where the window's format is sRGB, so the interpolation
// blends the same encoded values the original does; no distortion field,
// no letterbox and no debug views.

struct Fg {
    // Jittered clip space back to the world (the depth was drawn jittered),
    // and the camera now and last frame, without jitter.
    inv_view_proj: mat4x4<f32>,
    view_proj: mat4x4<f32>,
    previous_view_proj: mat4x4<f32>,
    // Device depth to view depth: view = [1] / (device - [0]); [2], [3]:
    // tan of half the field of view across and up.
    device_to_view: vec4<f32>,
    // render width, height; display width, height
    sizes: vec4<f32>,
    // x: the scene images are sRGB (1) or linear (0); y: reset (1);
    // z: tan of half the horizontal field of view; w: optical flow frames
    // since the last reset
    misc: vec4<f32>,
    // optical flow grid width, height (display / 8)
    flow: vec4<f32>,
};

// One dispatch's level or mip and the sizes it reads and writes.
struct Step {
    level: u32,
    level_count: u32,
    _pad: vec2<u32>,
    src_size: vec2<u32>,
    dst_size: vec2<u32>,
};

@group(0) @binding(0) var<uniform> c: Fg;
@group(0) @binding(1) var<uniform> step: Step;

const EPSILON: f32 = 1e-03;

fn render_size() -> vec2<i32> {
    return vec2<i32>(c.sizes.xy);
}

fn display_size() -> vec2<i32> {
    return vec2<i32>(c.sizes.zw);
}

fn flow_size() -> vec2<i32> {
    return vec2<i32>(c.flow.xy);
}

fn reset() -> bool {
    return c.misc.y > 0.5;
}

fn is_on_screen(pos: vec2<i32>, size: vec2<i32>) -> bool {
    return all(vec2<u32>(pos) < vec2<u32>(size));
}

fn is_uv_inside(uv: vec2<f32>) -> bool {
    return uv.x > 0.0 && uv.x < 1.0 && uv.y > 0.0 && uv.y < 1.0;
}

fn min_divided_by_max(v0: f32, v1: f32) -> f32 {
    let m = max(v0, v1);
    return select(0.0, min(v0, v1) / m, m != 0.0);
}

fn normalized_dot3(v0: vec3<f32>, v1: vec3<f32>) -> f32 {
    let m = max(length(v0), length(v1));
    return select(1.0, dot(v0 / m, v1 / m), m > 0.0);
}

fn rgb_to_luma(v: vec3<f32>) -> f32 {
    return dot(v, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn srgb_encode(v: vec3<f32>) -> vec3<f32> {
    let x = clamp(v, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(1.055 * pow(x, vec3<f32>(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3<f32>(0.0031308));
}

fn srgb_decode(v: vec3<f32>) -> vec3<f32> {
    let x = clamp(v, vec3<f32>(0.0), vec3<f32>(1.0));
    return select(pow((x + 0.055) / 1.055, vec3<f32>(2.4)), x / 12.92, x <= vec3<f32>(0.04045));
}

// A colour as read from a scene image (decoded by the hardware) to the
// "raw" back buffer values the original works with.
fn to_raw(linear: vec3<f32>) -> vec3<f32> {
    return select(linear, srgb_encode(linear), c.misc.x > 0.5);
}

fn raw_to_linear(raw: vec3<f32>) -> vec3<f32> {
    return select(raw, srgb_decode(raw), c.misc.x > 0.5);
}

fn raw_to_luminance(raw: vec3<f32>) -> f32 {
    return rgb_to_luma(raw_to_linear(raw));
}

struct Bilinear {
    base: vec2<i32>,
    weights: vec4<f32>,
};

const OFFSETS: array<vec2<i32>, 4> = array<vec2<i32>, 4>(vec2<i32>(0, 0), vec2<i32>(1, 0), vec2<i32>(0, 1), vec2<i32>(1, 1));

fn bilinear(uv: vec2<f32>, size: vec2<i32>) -> Bilinear {
    let px = uv * vec2<f32>(size) - 0.5;
    let f = fract(px);
    var b: Bilinear;
    b.base = vec2<i32>(floor(px));
    b.weights = vec4<f32>((1.0 - f.x) * (1.0 - f.y), f.x * (1.0 - f.y), (1.0 - f.x) * f.y, f.x * f.y);
    return b;
}

fn device_to_view_depth(d: f32) -> f32 {
    return c.device_to_view.y / (d - c.device_to_view.x);
}

fn compute_ndc(px: vec2<f32>, size: vec2<i32>) -> vec2<f32> {
    return px / vec2<f32>(size) * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
}

fn view_space_position(pos: vec2<i32>, size: vec2<i32>, d: f32) -> vec3<f32> {
    let z = device_to_view_depth(d);
    let ndc = compute_ndc(vec2<f32>(pos), size);
    return vec3<f32>(c.device_to_view.z * ndc.x * z, c.device_to_view.w * ndc.y * z, z);
}

// The motion vector field: two 32-bit entries per pixel (x and y), each a
// priority in the high bits over a half float.
const PRIMARY_BIT: u32 = 0x80000000u;
const PRIORITY_LOW_MAX: u32 = 31u;
const PRIORITY_HIGH_MAX: u32 = 1023u;
const PRIORITY_LOW_OFFSET: u32 = 16u;
const PRIORITY_HIGH_OFFSET: u32 = 21u;

struct VectorFieldEntry {
    motion: vec2<f32>,
    high: f32,
    low: f32,
    valid: bool,
    primary: bool,
    secondary: bool,
    in_painted: bool,
    velocity: f32,
    neg_outside: bool,
    pos_outside: bool,
};

fn new_vector_field_entry() -> VectorFieldEntry {
    return VectorFieldEntry(vec2<f32>(0.0), 0.0, 0.0, false, false, false, false, 0.0, false, false);
}

fn f32_to_f16(x: f32) -> u32 {
    return pack2x16float(vec2<f32>(x, 0.0)) & 0xffffu;
}

fn f16_to_f32(x: u32) -> f32 {
    return unpack2x16float(x & 0xffffu).x;
}

fn is_primary(packed: u32) -> bool {
    return (packed & PRIMARY_BIT) != 0u;
}

fn pack_vector_field_entries(primary: bool, high: u32, low: u32, mv: vec2<f32>) -> vec2<u32> {
    let priority = select(0u, PRIMARY_BIT, primary)
        | ((high & PRIORITY_HIGH_MAX) << PRIORITY_HIGH_OFFSET)
        | ((low & PRIORITY_LOW_MAX) << PRIORITY_LOW_OFFSET);
    return vec2<u32>(priority | f32_to_f16(mv.x), priority | f32_to_f16(mv.y));
}

fn unpack_vector_field_entries(packed: vec2<u32>) -> VectorFieldEntry {
    var e = new_vector_field_entry();
    e.high = f32((packed.x >> PRIORITY_HIGH_OFFSET) & PRIORITY_HIGH_MAX) / f32(PRIORITY_HIGH_MAX);
    e.low = f32((packed.x >> PRIORITY_LOW_OFFSET) & PRIORITY_LOW_MAX) / f32(PRIORITY_LOW_MAX);
    e.primary = is_primary(packed.x);
    e.valid = e.high > 0.0;
    e.secondary = e.valid && !e.primary;
    if e.secondary {
        e.high = 1.0 - e.high;
    }
    e.motion = vec2<f32>(f16_to_f32(packed.x), f16_to_f32(packed.y));
    return e;
}

fn buffer_index(pos: vec2<i32>, size: vec2<i32>) -> u32 {
    return u32(pos.y) * u32(size.x) + u32(pos.x);
}
