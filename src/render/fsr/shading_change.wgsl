// FSR 3.1 upscaler: shading change (ffx_fsr3upscaler_shading_change.h),
// ported to WGSL; see common.wgsl for the licence and what differs.

@group(0) @binding(1) var linear_clamp: sampler;
@group(0) @binding(2) var shading_pyramid: texture_2d<f32>;
@group(0) @binding(3) var shading_change: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8, 1)
fn cs_shading_change(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    let size = shading_change_render_size();
    if !is_on_screen(p, size) {
        return;
    }
    let uv = (vec2<f32>(p) + 0.5) / vec2<f32>(size);
    let uv_jittered = uv + c.jitter / c.render_size;
    let mip_uv = clamp_uv(uv_jittered, size);
    var change = 0.0;
    for (var level = 0; level < 3; level++) {
        let s = textureSampleLevel(shading_pyramid, linear_clamp, mip_uv, f32(level)).xy;
        let sample = abs(s.x * s.y);
        if sample > 0.0 {
            change = max(change, sample);
        }
    }
    textureStore(shading_change, p, vec4<f32>(saturate(change), 0.0, 0.0, 0.0));
}
