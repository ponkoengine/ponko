// Optical flow 2: one level of the luma pyramid
// (ffx_opticalflow_compute_luminance_pyramid.h): each pixel the mean of the
// 2x2 below it, kept as a float for the next level (as the single-pass
// downsampler keeps its intermediates) and stored as whole luma steps.

@group(0) @binding(2) var below: texture_2d<f32>;
@group(0) @binding(3) var luma: texture_storage_2d<r32uint, write>;
@group(0) @binding(4) var luma_float: texture_storage_2d<r32float, write>;

fn load_below(p: vec2<i32>) -> f32 {
    if !is_on_screen(p, vec2<i32>(step.src_size)) {
        return 0.0;
    }
    return textureLoad(below, p, 0).x;
}

@compute @workgroup_size(8, 8, 1)
fn cs_pyramid(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    if !is_on_screen(p, vec2<i32>(step.dst_size)) {
        return;
    }
    let b = p * 2;
    let mean = (load_below(b) + load_below(b + vec2<i32>(1, 0)) + load_below(b + vec2<i32>(0, 1))
        + load_below(b + vec2<i32>(1, 1))) * 0.25;
    textureStore(luma, p, vec4<u32>(u32(mean), 0u, 0u, 0u));
    textureStore(luma_float, p, vec4<f32>(mean, 0.0, 0.0, 0.0));
}
