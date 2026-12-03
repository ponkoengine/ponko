// FSR 3.1 upscaler: the luma pyramid and shading change pyramid passes
// (ffx_fsr3upscaler_luma_pyramid.h, ffx_fsr3upscaler_shading_change_pyramid.h),
// ported to WGSL; see common.wgsl for the licence and what differs. With a
// fixed exposure only three levels are read: the farthest depth at half
// size, and the shading change's signed luma difference at half, quarter
// and eighth size. One workgroup reduces an 8x8 block of the first level
// to the third in shared memory, instead of the single-pass downsampler.

@group(0) @binding(1) var dilated_motion: texture_2d<f32>;
@group(0) @binding(2) var current_luma: texture_2d<f32>;
@group(0) @binding(3) var previous_luma: texture_2d<f32>;
@group(0) @binding(4) var farthest_depth: texture_2d<f32>;
@group(0) @binding(5) var farthest_depth_mip1: texture_storage_2d<rgba16float, write>;
@group(0) @binding(6) var shading_mip0: texture_storage_2d<rgba16float, write>;
@group(0) @binding(7) var shading_mip1: texture_storage_2d<rgba16float, write>;
@group(0) @binding(8) var shading_mip2: texture_storage_2d<rgba16float, write>;

const SET_OFFSETS: array<vec2<i32>, 5> = array<vec2<i32>, 5>(
    vec2<i32>(0, 0), vec2<i32>(-1, 0), vec2<i32>(1, 0), vec2<i32>(0, -1), vec2<i32>(0, 1),
);

// A sorting network for five samples.
fn sort5(s: ptr<function, array<f32, 5>>) {
    let pairs = array<vec2<i32>, 9>(
        vec2<i32>(0, 3), vec2<i32>(1, 4), vec2<i32>(0, 2), vec2<i32>(1, 3), vec2<i32>(0, 1),
        vec2<i32>(2, 4), vec2<i32>(1, 2), vec2<i32>(3, 4), vec2<i32>(2, 3),
    );
    for (var k = 0; k < 9; k++) {
        let i = pairs[k].x;
        let j = pairs[k].y;
        let lo = min((*s)[i], (*s)[j]);
        (*s)[j] = max((*s)[i], (*s)[j]);
        (*s)[i] = lo;
    }
}

fn minimum_difference(set0_in: array<f32, 5>, set1_in: array<f32, 5>) -> f32 {
    var set0 = set0_in;
    var set1 = set1_in;
    var min_diff = FP16_MAX - 1.0;
    var a = 0;
    var b = 0;
    sort5(&set0);
    sort5(&set1);
    let largest = min(set0[4], set1[4]);
    if largest > FP32_MIN {
        for (var i = 0; i < 5 && min_diff < FP16_MAX; i++) {
            var diff = set0[a] - set1[b];
            if abs(diff) > FP16_MIN {
                diff = sign(diff) * (1.0 - min_divided_by_max(set0[a], set1[b]));
                min_diff = select(min_diff, diff, abs(diff) < abs(min_diff));
                a += i32(set0[a] < set1[b]);
                b += i32(set0[min(a, 4)] >= set1[b]);
                a = min(a, 4);
                b = min(b, 4);
            } else {
                min_diff = FP16_MAX;
            }
        }
    }
    return min_diff * f32(min_diff < FP16_MAX - 1.0);
}

fn luma_difference(p: vec2<i32>) -> f32 {
    let motion = textureLoad(dilated_motion, p, 0).xy;
    let uv = (vec2<f32>(p) + 0.5) / c.render_size;
    // This frame's samples.
    let base = vec2<i32>(floor((uv + c.jitter / c.render_size) * c.render_size));
    var current: array<f32, 5>;
    for (var i = 0; i < 5; i++) {
        let at = clamp_load(base, SET_OFFSETS[i], render_size());
        current[i] = max(textureLoad(current_luma, at, 0).x, EPSILON);
    }
    // Last frame's, where the pixel was.
    let reprojected = uv + c.prev_jitter / c.prev_render_size + motion;
    if first_frame() || !is_uv_inside(reprojected) {
        return 0.0;
    }
    let prev_size = vec2<i32>(c.prev_render_size);
    let prev_base = vec2<i32>(floor(reprojected * c.prev_render_size));
    var previous: array<f32, 5>;
    for (var i = 0; i < 5; i++) {
        let at = clamp_load(prev_base, SET_OFFSETS[i], prev_size);
        previous[i] = max(textureLoad(previous_luma, at, 0).x, EPSILON);
    }
    return minimum_difference(current, previous);
}

var<workgroup> shared_level: array<array<vec2<f32>, 8>, 8>;

@compute @workgroup_size(8, 8, 1)
fn cs_pyramid(
    @builtin(global_invocation_id) id: vec3<u32>,
    @builtin(local_invocation_id) local: vec3<u32>,
) {
    let half = shading_change_render_size();
    let q = vec2<i32>(id.xy);
    // Level 0 (half size): the mean of a 2x2 block of the source.
    var value = vec2<f32>(0.0);
    var depth = 0.0;
    for (var i = 0; i < 4; i++) {
        let at = clamp_load(q * 2, bilinear_offset(i), render_size());
        let diff = luma_difference(at);
        value += vec2<f32>(diff, select(0.0, sign(diff), diff != 0.0));
        depth += textureLoad(farthest_depth, at, 0).x;
    }
    value *= 0.25;
    if is_on_screen(q, half) {
        textureStore(shading_mip0, q, vec4<f32>(value, 1.0, 0.0));
        textureStore(farthest_depth_mip1, q, vec4<f32>(depth * 0.25, 0.0, 0.0, 0.0));
    }
    let l = vec2<i32>(local.xy);
    shared_level[l.y][l.x] = value;
    workgroupBarrier();
    // Level 1 (quarter size).
    var mip1 = vec2<f32>(0.0);
    if all(l < vec2<i32>(4)) {
        mip1 = (shared_level[l.y * 2][l.x * 2] + shared_level[l.y * 2][l.x * 2 + 1]
            + shared_level[l.y * 2 + 1][l.x * 2] + shared_level[l.y * 2 + 1][l.x * 2 + 1]) * 0.25;
        let at = vec2<i32>(id.xy / 8u) * 4 + l;
        if is_on_screen(at, max(half / 2, vec2<i32>(1))) {
            textureStore(shading_mip1, at, vec4<f32>(mip1, 0.0, 0.0));
        }
    }
    workgroupBarrier();
    if all(l < vec2<i32>(4)) {
        shared_level[l.y][l.x] = mip1;
    }
    workgroupBarrier();
    // Level 2 (eighth size).
    if all(l < vec2<i32>(2)) {
        let mip2 = (shared_level[l.y * 2][l.x * 2] + shared_level[l.y * 2][l.x * 2 + 1]
            + shared_level[l.y * 2 + 1][l.x * 2] + shared_level[l.y * 2 + 1][l.x * 2 + 1]) * 0.25;
        let at = vec2<i32>(id.xy / 8u) * 2 + l;
        if is_on_screen(at, max(half / 4, vec2<i32>(1))) {
            textureStore(shading_mip2, at, vec4<f32>(mip2, 0.0, 0.0));
        }
    }
}
