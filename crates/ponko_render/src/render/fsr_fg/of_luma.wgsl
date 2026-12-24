// Optical flow 1: the frame's luma, 0 to 255, at the display size
// (ffx_opticalflow_prepare_luma.h), and the same as floats, the first level
// the pyramid averages.

@group(0) @binding(2) var current: texture_2d<f32>;
@group(0) @binding(3) var luma: texture_storage_2d<r32uint, write>;
@group(0) @binding(4) var luma_float: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8, 1)
fn cs_luma(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    if !is_on_screen(p, display_size()) {
        return;
    }
    // The original reads the back buffer as stored (sRGB-encoded for an
    // SDR display) and takes Rec. 709 luma of those values.
    let raw = to_raw(textureLoad(current, p, 0).rgb);
    let y = dot(raw, vec3<f32>(0.2126, 0.7152, 0.0722)) * 255.0;
    textureStore(luma, p, vec4<u32>(u32(max(y, 0.0)), 0u, 0u, 0u));
    textureStore(luma_float, p, vec4<f32>(f32(u32(max(y, 0.0))), 0.0, 0.0, 0.0));
}
