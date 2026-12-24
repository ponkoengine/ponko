// Frame interpolation 1, at the render size: the frame counter since the
// last reset or scene change, and the disocclusion mask cleared
// (ffx_frameinterpolation_setup.h).

// [1]: frames since the last reset.
@group(0) @binding(2) var<storage, read_write> counters: array<u32>;
@group(0) @binding(3) var disocclusion: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(4) var<storage, read> scd_output: array<u32>;

@compute @workgroup_size(8, 8, 1)
fn cs_setup(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    if all(p == vec2<i32>(0)) {
        let scene_changed = (scd_output[1] & 0xfu) != 0u;
        if reset() || scene_changed {
            counters[1] = 0u;
        } else {
            counters[1] = counters[1] + 1u;
        }
    }
    if is_on_screen(p, render_size()) {
        textureStore(disocclusion, p, vec4<f32>(0.0));
    }
}
