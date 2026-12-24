// Frame interpolation 2, at the render size: this frame's depth moved half
// way back along its motion, the depth estimated for the generated frame
// (ffx_frameinterpolation_reconstruct_previous_depth.h).

@group(0) @binding(2) var dilated_depth: texture_2d<f32>;
@group(0) @binding(3) var dilated_motion: texture_2d<f32>;
// Reversed depth as float bits: the nearest wins. Cleared to 0.
@group(0) @binding(4) var<storage, read_write> interpolated_depth: array<atomic<u32>>;

@compute @workgroup_size(8, 8, 1)
fn cs_reconstruct_previous_depth(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    let size = render_size();
    if !is_on_screen(p, size) {
        return;
    }
    let motion = textureLoad(dilated_motion, p, 0).xy * 0.5;
    let d = textureLoad(dilated_depth, p, 0).x;
    let uv = (vec2<f32>(p) + 0.5) / vec2<f32>(size);
    let b = bilinear(uv + motion, size);
    for (var i = 0; i < 4; i++) {
        if b.weights[i] > EPSILON {
            let at = b.base + OFFSETS[i];
            if is_on_screen(at, size) {
                atomicMax(&interpolated_depth[buffer_index(at, size)], bitcast<u32>(d));
            }
        }
    }
}
