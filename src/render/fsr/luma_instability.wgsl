// FSR 3.1 upscaler: luma instability (ffx_fsr3upscaler_luma_instability.h),
// ported to WGSL; see common.wgsl for the licence and what differs.

@group(0) @binding(1) var linear_clamp: sampler;
@group(0) @binding(2) var dilated_motion: texture_2d<f32>;
@group(0) @binding(3) var dilated_reactive: texture_2d<f32>;
@group(0) @binding(4) var current_luma: texture_2d<f32>;
@group(0) @binding(5) var previous_luma_history: texture_2d<f32>;
@group(0) @binding(6) var luma_history: texture_storage_2d<rgba16float, write>;
@group(0) @binding(7) var luma_instability: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8, 1)
fn cs_luma_instability(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    if !is_on_screen(p, render_size()) {
        return;
    }
    var history = vec4<f32>(0.0);
    var instability = 0.0;
    let motion = textureLoad(dilated_motion, p, 0).xy;
    let uv = (vec2<f32>(p) + 0.5) / c.render_size;
    let uv_now = uv + c.jitter / c.render_size;
    let uv_before = uv + c.prev_jitter / c.prev_render_size;
    let reprojected = uv_before + motion;
    if !first_frame() && is_uv_inside(reprojected) {
        let masks = textureSampleLevel(dilated_reactive, linear_clamp, clamp_uv(uv_now, render_size()), 0.0);
        let reactive = saturate(masks[REACTIVE]);
        let disocclusion = saturate(masks[DISOCCLUSION]);
        let shading = saturate(masks[SHADING_CHANGE]);
        let accumulation = saturate(masks[ACCUMULATION]);
        if accumulation > 0.9 {
            let luma = textureSampleLevel(current_luma, linear_clamp, clamp_uv(uv_now, render_size()), 0.0).x;
            let prev_uv = clamp_uv(reprojected, vec2<i32>(c.prev_render_size));
            history = textureSampleLevel(previous_luma_history, linear_clamp, prev_uv, 0.0);
            // History slots: n-1, n-2, n-3, n-4.
            let diff0 = luma - history[0];
            let similarity0 = min_divided_by_max_or(luma, history[0], 1.0);
            var max_similarity = similarity0;
            var unstable = 0.0;
            if similarity0 < 1.0 {
                for (var i = 1; i <= 3; i++) {
                    let diff1 = luma - history[i];
                    let similarity1 = min_divided_by_max(luma, history[i]);
                    if sign(diff0) == sign(diff1) {
                        max_similarity = max(max_similarity, similarity1);
                    }
                }
                unstable = f32(max_similarity > similarity0);
            }
            history = vec4<f32>(luma, history.x, history.y, history.z);
            instability = unstable * f32(history.w != 0.0);
            let velocity_weight = 1.0 - saturate(get_4k_velocity(motion) / 20.0);
            instability *= velocity_weight * (1.0 - disocclusion) * (1.0 - reactive) * (1.0 - shading);
        }
    }
    textureStore(luma_history, p, history);
    textureStore(luma_instability, p, vec4<f32>(instability, 0.0, 0.0, 0.0));
}
