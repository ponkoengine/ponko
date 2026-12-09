// Frame interpolation 0, at the render size: the nearest depth of each
// pixel's 3x3 and the motion there, and this depth reprojected to where it
// was last frame (ffx_frameinterpolation_reconstruct_dilated_velocity_and_previous_depth.h).
// The motion is worked out here from the depth and the cameras, plus the
// moved models' own (the inputs the original takes as motion vectors).

@group(0) @binding(2) var depth: DEPTH;
@group(0) @binding(3) var velocity: texture_2d<f32>;
@group(0) @binding(4) var dilated_depth: texture_storage_2d<r32float, write>;
@group(0) @binding(5) var dilated_motion: texture_storage_2d<rg32float, write>;
// Reversed depth as float bits: the largest (nearest) wins. Cleared to 0.
@group(0) @binding(6) var<storage, read_write> reconstructed_previous_depth: array<atomic<u32>>;

fn load_depth(p: vec2<i32>) -> f32 {
    if !is_on_screen(p, render_size()) {
        return 0.0;
    }
    return textureLoad(depth, p, 0);
}

// Where the pixel at `p` (with device depth `d`) was last frame, as
// `earlier - now` in UV, +y down.
fn motion_at(p: vec2<i32>, d: f32) -> vec2<f32> {
    let size = vec2<f32>(render_size());
    let uv = (vec2<f32>(p) + 0.5) / size;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let world = c.inv_view_proj * vec4<f32>(ndc, d, 1.0);
    let now = c.view_proj * world;
    let before = c.previous_view_proj * world;
    var motion = vec2<f32>(0.0);
    if now.w > 1e-6 && before.w > 1e-6 {
        let a = now.xy / now.w;
        let b = before.xy / before.w;
        motion = vec2<f32>((b.x - a.x) * 0.5, (a.y - b.y) * 0.5);
    }
    return motion + textureLoad(velocity, p, 0).xy;
}

fn reconstruct_previous_depth(p: vec2<i32>, d: f32, motion_in: vec2<f32>) {
    let size = render_size();
    let motion = motion_in * f32(length(motion_in * vec2<f32>(display_size())) > 0.1);
    let uv = (vec2<f32>(p) + 0.5) / vec2<f32>(size);
    let b = bilinear(uv + motion, size);
    for (var i = 0; i < 4; i++) {
        if b.weights[i] > EPSILON {
            let at = b.base + OFFSETS[i];
            if is_on_screen(at, size) {
                atomicMax(&reconstructed_previous_depth[buffer_index(at, size)], bitcast<u32>(d));
            }
        }
    }
}

const NEIGHBOURS: array<vec2<i32>, 9> = array<vec2<i32>, 9>(
    vec2<i32>(0, 0), vec2<i32>(1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1), vec2<i32>(-1, 0),
    vec2<i32>(-1, 1), vec2<i32>(1, 1), vec2<i32>(-1, -1), vec2<i32>(1, -1),
);

@compute @workgroup_size(8, 8, 1)
fn cs_reconstruct_and_dilate(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    let size = render_size();
    if !is_on_screen(p, size) {
        return;
    }
    var nearest = load_depth(p);
    var nearest_at = p;
    for (var i = 1; i < 9; i++) {
        let q = p + NEIGHBOURS[i];
        if is_on_screen(q, size) {
            let d = load_depth(q);
            if d > nearest {
                nearest = d;
                nearest_at = q;
            }
        }
    }
    let motion = motion_at(nearest_at, nearest);
    textureStore(dilated_depth, p, vec4<f32>(nearest, 0.0, 0.0, 0.0));
    textureStore(dilated_motion, p, vec4<f32>(motion, 0.0, 0.0));
    reconstruct_previous_depth(p, nearest, motion);
}
