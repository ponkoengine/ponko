// FSR 3.1 upscaler: prepare reactivity
// (ffx_fsr3upscaler_prepare_reactivity.h), ported to WGSL; see
// common.wgsl for the licence and what differs. There is no transparency
// and composition mask; the reactive mask is the renderer's.

@group(0) @binding(1) var linear_clamp: sampler;
@group(0) @binding(2) var dilated_motion: texture_2d<f32>;
@group(0) @binding(3) var dilated_depth: texture_2d<f32>;
@group(0) @binding(4) var<storage, read> reconstructed_depth: array<u32>;
@group(0) @binding(5) var reactive_mask: texture_2d<f32>;
@group(0) @binding(6) var shading_change: texture_2d<f32>;
@group(0) @binding(7) var previous_accumulation: texture_2d<f32>;
@group(0) @binding(8) var current_luma: texture_2d<f32>;
@group(0) @binding(9) var dilated_reactive: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(10) var accumulation: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(11) var new_locks: texture_storage_2d<r32float, write>;

fn reconstructed_prev_depth(p: vec2<i32>) -> f32 {
    return bitcast<f32>(reconstructed_depth[u32(p.y) * u32(c.render_size.x) + u32(p.x)]);
}

fn disocclusion(uv: vec2<f32>, motion_in: vec2<f32>, current_depth_view: f32) -> f32 {
    let nearest_in_meters = min(current_depth_view * c.view_to_meters, FP16_MAX);
    let threshold = reconstructed_depth_mv_px_threshold(nearest_in_meters);
    let motion = motion_in * f32(get_4k_velocity(motion_in) > threshold);
    let b = bilinear_sampling(uv + motion, render_size());
    var amount = 0.0;
    var weight_sum = 0.0;
    var potential = true;
    for (var i = 0; i < 4 && potential; i++) {
        let at = clamp_load(b.base, bilinear_offset(i), render_size());
        if is_on_screen(at, render_size()) {
            let w = b.weights[i];
            if w > RECONSTRUCTED_DEPTH_BILINEAR_WEIGHT_THRESHOLD {
                let prev_view = view_space_depth(reconstructed_prev_depth(at));
                let difference = current_depth_view - prev_view;
                potential = potential && difference > FP32_MIN;
                if potential {
                    let half_viewport = length(c.render_size * 0.5);
                    let depth_threshold = max(current_depth_view, prev_view);
                    let separation = 1.37e-05 * half_viewport * depth_threshold;
                    amount += saturate(separation / difference) * w;
                    weight_sum += w;
                }
            }
        }
    }
    return select(0.0, saturate(1.0 - amount / weight_sum), potential && weight_sum > 0.0);
}

fn motion_divergence(uv: vec2<f32>, motion: vec2<f32>, current_depth: f32) -> f32 {
    let at = clamp(vec2<i32>((uv + motion) * c.render_size), vec2<i32>(0), render_size() - vec2<i32>(1));
    let reprojected_depth = textureLoad(dilated_depth, at, 0).x;
    let reprojected_motion = textureLoad(dilated_motion, at, 0).xy;
    let reprojected_velocity = get_4k_velocity(reprojected_motion);
    let velocity = get_4k_velocity(motion);
    let nucleus_in_meters = view_space_depth_in_meters(reprojected_depth);
    let current_in_meters = view_space_depth_in_meters(current_depth);
    let distance_factor = min_divided_by_max(nucleus_in_meters, current_in_meters);
    let velocity_factor = saturate(velocity / 10.0);
    let ratio = select(0.0, reprojected_velocity / velocity, velocity > 0.0);
    return (1.0 - saturate(ratio)) * distance_factor * velocity_factor;
}

fn dilate_reactive(p: vec2<i32>) -> f32 {
    var dilated = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = clamp_load(p, vec2<i32>(x, y), render_size());
            dilated = max(dilated, textureLoad(reactive_mask, at, 0).x * c.reactive_scale);
        }
    }
    return dilated;
}

const THIN_OFFSETS: array<vec2<i32>, 9> = array<vec2<i32>, 9>(
    vec2<i32>(0, 0), vec2<i32>(-1, -1), vec2<i32>(0, -1), vec2<i32>(1, -1), vec2<i32>(-1, 0),
    vec2<i32>(1, 0), vec2<i32>(-1, 1), vec2<i32>(0, 1), vec2<i32>(1, 1),
);

fn thin_feature_confidence(p: vec2<i32>) -> f32 {
    var samples: array<f32, 9>;
    var luma_min = FP32_MAX;
    var luma_max = FP32_MIN;
    for (var i = 0; i < 9; i++) {
        samples[i] = textureLoad(current_luma, clamp_load(p, THIN_OFFSETS[i], render_size()), 0).x;
        luma_min = min(luma_min, samples[i]);
        luma_max = max(luma_max, samples[i]);
    }
    var dissimilar_min = FP32_MAX;
    var dissimilar_max = 0.0;
    var pattern = 1u;
    for (var i = 1; i < 9; i++) {
        let difference = abs(samples[i] - samples[0]) / (luma_max - luma_min);
        if difference < 0.9 {
            pattern |= 1u << u32(i);
        } else {
            dissimilar_min = min(dissimilar_min, samples[i]);
            dissimilar_max = max(dissimilar_max, samples[i]);
        }
    }
    let ridge = samples[0] > dissimilar_max || samples[0] < dissimilar_min;
    if !ridge {
        return 0.0;
    }
    let rejection = array<u32, 4>(
        (1u << 1u) | (1u << 2u) | (1u << 4u) | 1u,
        (1u << 2u) | (1u << 3u) | (1u << 5u) | 1u,
        (1u << 4u) | (1u << 6u) | (1u << 7u) | 1u,
        (1u << 5u) | (1u << 7u) | (1u << 8u) | 1u,
    );
    for (var i = 0; i < 4; i++) {
        if (pattern & rejection[i]) == rejection[i] {
            return 0.0;
        }
    }
    return 1.0 - luma_min / luma_max;
}

fn update_accumulation(p: vec2<i32>, uv: vec2<f32>, motion: vec2<f32>, disocclusion: f32, shading: f32) -> f32 {
    let reprojected = uv + motion;
    var amount = 0.0;
    if !first_frame() && is_uv_inside(reprojected) {
        let at = clamp_uv(reprojected, vec2<i32>(c.prev_render_size));
        amount = saturate(textureSampleLevel(previous_accumulation, linear_clamp, at, 0.0).x);
    }
    amount = mix(amount, 0.0, shading);
    amount = mix(amount, min(c.min_disocclusion_accumulation, amount), disocclusion);
    amount *= f32(round(amount * 100.0) > 1.0);
    textureStore(accumulation, p, vec4<f32>(saturate(amount + c.accumulation_per_frame), 0.0, 0.0, 0.0));
    return amount;
}

@compute @workgroup_size(8, 8, 1)
fn cs_prepare_reactivity(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    if !is_on_screen(p, render_size()) {
        return;
    }
    let uv = (vec2<f32>(p) + 0.5) / c.render_size;
    let motion = textureLoad(dilated_motion, p, 0).xy;
    let depth = textureLoad(dilated_depth, p, 0).x;
    let disocclusion = disocclusion(uv, motion, view_space_depth(depth));
    let shading_uv = clamp_uv(uv - c.jitter / c.render_size, shading_change_render_size());
    let shading_sample = saturate(textureSampleLevel(shading_change, linear_clamp, shading_uv, 0.0).x);
    let shading = max(dilate_reactive(p), shading_sample);
    let reactive = motion_divergence(uv, motion, depth);
    let accumulated = update_accumulation(p, uv, motion, disocclusion, shading);
    textureStore(dilated_reactive, p, vec4<f32>(reactive, disocclusion, shading, accumulated));
    let lock = thin_feature_confidence(p);
    if lock > 0.01 {
        let hr = compute_hr_pos_from_lr_pos(p);
        if is_on_screen(hr, upscale_size()) {
            textureStore(new_locks, hr, vec4<f32>(lock, 0.0, 0.0, 0.0));
        }
    }
}
