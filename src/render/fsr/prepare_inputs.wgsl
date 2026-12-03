// FSR 3.1 upscaler: prepare inputs (ffx_fsr3upscaler_prepare_inputs.h),
// ported to WGSL; see common.wgsl for the licence and what differs. The
// input motion is worked out here: the camera's from the depth, plus the
// moved models' own.

struct Motion {
    // Jittered clip space back to the world (the depth was drawn jittered).
    inv_view_proj: mat4x4<f32>,
    // The camera now and last frame, without jitter.
    view_proj: mat4x4<f32>,
    previous_view_proj: mat4x4<f32>,
};

@group(0) @binding(1) var<uniform> m: Motion;
@group(0) @binding(2) var input_depth: texture_depth_multisampled_2d;
@group(0) @binding(3) var input_velocity: texture_2d<f32>;
@group(0) @binding(4) var input_color: texture_2d<f32>;
@group(0) @binding(5) var dilated_depth: texture_storage_2d<r32float, write>;
@group(0) @binding(6) var dilated_motion: texture_storage_2d<rgba16float, write>;
@group(0) @binding(7) var<storage, read_write> reconstructed_depth: array<atomic<u32>>;
@group(0) @binding(8) var farthest_depth: texture_storage_2d<r32float, write>;
@group(0) @binding(9) var current_luma: texture_storage_2d<rgba16float, write>;

fn load_depth(p: vec2<i32>) -> f32 {
    return textureLoad(input_depth, clamp_load(p, vec2<i32>(0), render_size()), 0);
}

// Where the pixel was last frame, as `earlier - now` in UV (+y down).
fn input_motion(p: vec2<i32>) -> vec2<f32> {
    let d = load_depth(p);
    let uv = (vec2<f32>(p) + 0.5) / c.render_size;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let world = m.inv_view_proj * vec4<f32>(ndc, d, 1.0);
    let now = m.view_proj * world;
    let before = m.previous_view_proj * world;
    var motion = vec2<f32>(0.0);
    if now.w > 1e-6 && before.w > 1e-6 {
        let a = now.xy / now.w;
        let b = before.xy / before.w;
        motion = vec2<f32>((b.x - a.x) * 0.5, (a.y - b.y) * 0.5);
    }
    return motion + textureLoad(input_velocity, p, 0).xy;
}

fn store_reconstructed_depth(p: vec2<i32>, depth: f32) {
    let index = u32(p.y) * u32(c.render_size.x) + u32(p.x);
    // Reversed depth: the nearest is the largest (and positive floats
    // order as their bits do).
    atomicMax(&reconstructed_depth[index], bitcast<u32>(depth));
}

fn reconstruct_prev_depth(p: vec2<i32>, depth: f32, motion_in: vec2<f32>) {
    let nearest_in_meters = min(view_space_depth_in_meters(depth), FP16_MAX);
    let threshold = reconstructed_depth_mv_px_threshold(nearest_in_meters);
    let motion = motion_in * f32(get_4k_velocity(motion_in) > threshold);
    let uv = (vec2<f32>(p) + 0.5) / c.render_size;
    let b = bilinear_sampling(uv + motion, render_size());
    for (var i = 0; i < 4; i++) {
        if b.weights[i] > RECONSTRUCTED_DEPTH_BILINEAR_WEIGHT_THRESHOLD {
            let at = b.base + bilinear_offset(i);
            if is_on_screen(at, render_size()) {
                store_reconstructed_depth(at, depth);
            }
        }
    }
}

const OFFSETS: array<vec2<i32>, 9> = array<vec2<i32>, 9>(
    vec2<i32>(0, 0), vec2<i32>(1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1), vec2<i32>(-1, 0),
    vec2<i32>(-1, 1), vec2<i32>(1, 1), vec2<i32>(-1, -1), vec2<i32>(1, -1),
);

@compute @workgroup_size(8, 8, 1)
fn cs_prepare_inputs(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    if !is_on_screen(p, render_size()) {
        return;
    }
    // Depth extents of the 3x3 neighbourhood (reversed: nearest is largest).
    var nearest = load_depth(p);
    var farthest = nearest;
    var nearest_at = p;
    for (var i = 1; i < 9; i++) {
        let at = p + OFFSETS[i];
        if is_on_screen(at, render_size()) {
            let d = load_depth(at);
            if d > nearest {
                farthest = min(farthest, d);
                nearest_at = at;
                nearest = d;
            }
        }
    }
    // Render-resolution motion vectors: the nearest neighbour's.
    let motion = input_motion(nearest_at);
    reconstruct_prev_depth(p, nearest, motion);
    textureStore(dilated_motion, p, vec4<f32>(motion, 0.0, 0.0));
    textureStore(dilated_depth, p, vec4<f32>(nearest, 0.0, 0.0, 0.0));
    let farthest_in_meters = min(view_space_depth_in_meters(farthest), FP16_MAX);
    textureStore(farthest_depth, p, vec4<f32>(farthest_in_meters, 0.0, 0.0, 0.0));
    let rgb = max(vec3<f32>(0.0), textureLoad(input_color, p, 0).rgb);
    textureStore(current_luma, p, vec4<f32>(rgb_to_luma(rgb), 0.0, 0.0, 0.0));
}
