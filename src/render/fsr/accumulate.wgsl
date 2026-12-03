// FSR 3.1 upscaler: accumulate (ffx_fsr3upscaler_accumulate.h,
// ffx_fsr3upscaler_upsample.h, ffx_fsr3upscaler_reproject.h and the
// samplers of ffx_fsr3upscaler_sample.h), ported to WGSL; see common.wgsl
// for the licence and what differs. The input is tone mapped (not HDR);
// sharpening runs after, in the RCAS pass.

@group(0) @binding(1) var linear_clamp: sampler;
@group(0) @binding(2) var input_color: texture_2d<f32>;
@group(0) @binding(3) var dilated_motion: texture_2d<f32>;
@group(0) @binding(4) var luma_instability: texture_2d<f32>;
@group(0) @binding(5) var farthest_depth_mip1: texture_2d<f32>;
@group(0) @binding(6) var dilated_reactive: texture_2d<f32>;
@group(0) @binding(7) var previous_history: texture_2d<f32>;
@group(0) @binding(8) var new_locks: texture_storage_2d<r32float, read_write>;
@group(0) @binding(9) var history: texture_storage_2d<rgba16float, write>;

const PI: f32 = 3.141592653589793;

fn lanczos2(x_in: f32) -> f32 {
    let x = min(abs(x_in), 2.0);
    if x < EPSILON {
        return 1.0;
    }
    return (sin(PI * x) / (PI * x)) * (sin(0.5 * PI * x) / (0.5 * PI * x));
}

fn lanczos2_approx_sq(x2_in: f32) -> f32 {
    let x2 = min(x2_in, 4.0);
    let a = (2.0 / 5.0) * x2 - 1.0;
    let b = 0.25 * x2 - 1.0;
    return ((25.0 / 16.0) * a * a - (25.0 / 16.0 - 1.0)) * (b * b);
}

fn lanczos2_row(c0: vec4<f32>, c1: vec4<f32>, c2: vec4<f32>, c3: vec4<f32>, t: f32) -> vec4<f32> {
    let w0 = lanczos2(-1.0 - t);
    let w1 = lanczos2(-0.0 - t);
    let w2 = lanczos2(1.0 - t);
    let w3 = lanczos2(2.0 - t);
    return (w0 * c0 + w1 * c1 + w2 * c2 + w3 * c3) / (w0 + w1 + w2 + w3);
}

fn load_history(p: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    return textureLoad(previous_history, clamp(p, vec2<i32>(0), size - vec2<i32>(1)), 0);
}

// The reference Lanczos-2 history sampler, with deringing.
fn history_sample(uv: vec2<f32>, size: vec2<i32>) -> vec4<f32> {
    var px = uv * vec2<f32>(size) - vec2<f32>(0.5);
    let f = fract(px);
    px = clamp(px, vec2<f32>(0.0), vec2<f32>(size - vec2<i32>(1)));
    let base = vec2<i32>(floor(px));
    var rows: array<vec4<f32>, 4>;
    for (var y = 0; y < 4; y++) {
        let row = base.y + y - 1;
        rows[y] = lanczos2_row(
            load_history(vec2<i32>(base.x - 1, row), size),
            load_history(vec2<i32>(base.x, row), size),
            load_history(vec2<i32>(base.x + 1, row), size),
            load_history(vec2<i32>(base.x + 2, row), size),
            f.x,
        );
    }
    let color = lanczos2_row(rows[0], rows[1], rows[2], rows[3], f.y);
    let s11 = load_history(base, size);
    let s21 = load_history(base + vec2<i32>(1, 0), size);
    let s12 = load_history(base + vec2<i32>(0, 1), size);
    let s22 = load_history(base + vec2<i32>(1, 1), size);
    return clamp(color, min(min(s11, s21), min(s12, s22)), max(max(s11, s21), max(s12, s22)));
}

struct Box {
    center: vec3<f32>,
    vec: vec3<f32>,
    aabb_min: vec3<f32>,
    aabb_max: vec3<f32>,
    center_weight: f32,
};

@compute @workgroup_size(8, 8, 1)
fn cs_accumulate(@builtin(global_invocation_id) id: vec3<u32>) {
    let hr = vec2<i32>(id.xy);
    if !is_on_screen(hr, upscale_size()) {
        return;
    }
    // InitPassData.
    let hr_uv = (vec2<f32>(hr) + 0.5) / c.upscale_size;
    let lr_uv_jittered = hr_uv + c.jitter / c.render_size;
    let lr_uv_hw = clamp_uv(lr_uv_jittered, render_size());
    let motion_at = clamp(vec2<i32>(hr_uv * c.render_size), vec2<i32>(0), render_size() - vec2<i32>(1));
    let motion = textureLoad(dilated_motion, motion_at, 0).xy;
    let velocity_4k = get_4k_velocity(motion);
    let reprojected_uv = hr_uv + motion;
    let existing = is_uv_inside(reprojected_uv);
    let instability_factor = textureSampleLevel(luma_instability, linear_clamp, clamp_uv(hr_uv, render_size()), 0.0).x;
    let half = max(render_size() / 2, vec2<i32>(1));
    let farthest_in_meters = textureSampleLevel(farthest_depth_mip1, linear_clamp, clamp_uv(lr_uv_jittered, half), 0.0).x;
    let new_sample = !existing || first_frame();
    let masks = textureSampleLevel(dilated_reactive, linear_clamp, lr_uv_hw, 0.0);
    let reactive = saturate(masks[REACTIVE]);
    let disocclusion = saturate(masks[DISOCCLUSION]);
    let shading = saturate(masks[SHADING_CHANGE]);
    var accumulation = saturate(masks[ACCUMULATION]);
    accumulation *= f32(round(accumulation * 100.0) > 1.0);

    var upsampled_color = vec3<f32>(0.0);
    var history_color = vec3<f32>(0.0);
    var history_weight = 1.0;
    var upsampled_weight = 0.0;
    var lock = 0.0;

    // ReprojectHistoryColor.
    if existing && !new_sample {
        let h = history_sample(reprojected_uv, vec2<i32>(c.prev_upscale_size));
        history_color = rgb_to_ycocg(h.rgb);
        lock = h.w;
    }

    // UpdateLockStatus.
    lock *= f32(!new_sample);
    let lifetime_decrease_factor = max(saturate(shading), max(reactive, disocclusion));
    lock = max(0.0, lock - lifetime_decrease_factor * LOCK_MAX);
    let lock_contribution = saturate(saturate(lock - LOCK_THRESHOLD) * (LOCK_MAX - LOCK_THRESHOLD));
    let new_lock = textureLoad(new_locks, hr).x * (1.0 - max(shading * 0.0, reactive));
    lock = max(0.0, min(lock + new_lock, LOCK_MAX));
    lock = max(0.0, lock - (0.1 / c.jitter_phases) * (1.0 - lifetime_decrease_factor));
    lock *= f32(is_uv_inside(hr_uv - motion));

    // ComputeBaseAccumulationWeight.
    history_weight = min(accumulation, mix(accumulation, 0.15, saturate(max(0.0, velocity_4k * c.velocity_factor / 0.5))));

    // ComputeUpsampledColorAndWeight.
    let dst_pos = vec2<f32>(hr) + 0.5;
    let src_pos = dst_pos * c.downscale;
    let src_input = vec2<i32>(floor(src_pos));
    let src_unjittered = vec2<f32>(src_input) + 0.5 - c.jitter;
    let base_offset = src_unjittered - src_pos;
    let flip_col = src_unjittered.x > src_pos.x;
    let flip_row = src_unjittered.y > src_pos.y;
    let offset_tl = vec2<i32>(select(-1, -2, flip_col), select(-1, -2, flip_row));
    let initial = accumulation == 0.0;
    let kernel_bias_max = min(1.99, 1.0 + (1.0 / c.downscale.x - 1.0));
    let kernel_bias_min = max(1.0, (1.0 + kernel_bias_max) * 0.3);
    let kernel_bias_weight = min(1.0 - disocclusion * 0.5, min(1.0 - shading, saturate(history_weight * 5.0)));
    let kernel_bias = mix(kernel_bias_min, kernel_bias_max, kernel_bias_weight);
    var box: Box;
    for (var row = 0; row < 3; row++) {
        for (var col = 0; col < 3; col++) {
            let col_row = vec2<i32>(select(col, 3 - col, flip_col), select(row, 3 - row, flip_row));
            let offset = vec2<f32>(offset_tl) + vec2<f32>(col_row);
            let sample_offset = base_offset + offset;
            let sample_pos = src_input + offset_tl + col_row;
            let on_screen = f32(is_on_screen(sample_pos, render_size()));
            let at = clamp_load(sample_pos, vec2<i32>(0), render_size());
            let sample = rgb_to_ycocg(max(vec3<f32>(0.0), textureLoad(input_color, at, 0).rgb));
            if !initial {
                let biased = sample_offset * kernel_bias;
                let w = on_screen * lanczos2_approx_sq(dot(biased, biased));
                upsampled_color += sample * w;
                upsampled_weight += w;
            }
            let box_weight = exp(-2.3 * dot(sample_offset, sample_offset)) * on_screen;
            if row == 0 && col == 0 {
                box.aabb_min = sample;
                box.aabb_max = sample;
                box.center = sample * box_weight;
                box.vec = sample * sample * box_weight;
                box.center_weight = box_weight;
            } else {
                box.aabb_min = min(box.aabb_min, sample);
                box.aabb_max = max(box.aabb_max, sample);
                box.center += sample * box_weight;
                box.vec += sample * sample * box_weight;
                box.center_weight += box_weight;
            }
        }
    }
    box.center_weight = select(1.0, box.center_weight, abs(box.center_weight) > FP32_MIN);
    box.center /= box.center_weight;
    box.vec /= box.center_weight;
    box.vec = sqrt(abs(box.vec - box.center * box.center));
    upsampled_weight *= f32(upsampled_weight > EPSILON);
    if upsampled_weight > EPSILON {
        upsampled_color /= upsampled_weight;
        upsampled_weight *= AVERAGE_LANCZOS_WEIGHT_PER_FRAME;
        upsampled_color = clamp(upsampled_color, box.aabb_min, box.aabb_max);
    }
    if initial {
        upsampled_color = box.center;
        upsampled_weight = 1.0;
        history_weight = 0.0;
    }

    // RectifyHistory.
    let velocity_factor = saturate(velocity_4k / 20.0);
    let distance_factor = saturate(0.75 - farthest_in_meters / 20.0);
    let accumulation_factor = 1.0 - accumulation;
    let reactive_factor = pow(reactive, 0.5);
    let box_scale_t = max(velocity_factor, max(distance_factor, max(accumulation_factor, max(reactive_factor, shading))));
    let box_scale = mix(3.0, 1.0, box_scale_t);
    let scaled_box_vec = box.vec * vec3<f32>(1.7, 1.0, 1.0) * box_scale;
    let clamped_box_vec = max(scaled_box_vec, vec3<f32>(1.193e-7));
    let transformed = (history_color - box.center) / clamped_box_vec;
    if length(transformed) > 1.0 {
        let clamped = normalize(transformed) * scaled_box_vec + box.center;
        let contribution = max(instability_factor, lock_contribution) * accumulation * (1.0 - disocclusion);
        history_color = mix(clamped, history_color, saturate(contribution));
    }

    // Accumulate.
    history_weight *= f32(history_weight > FP16_MIN);
    history_weight = max(EPSILON, history_weight + upsampled_weight);
    let alpha = saturate(upsampled_weight / history_weight);
    history_color = ycocg_to_rgb(mix(history_color, upsampled_color, alpha));
    history_color = max(history_color, vec3<f32>(0.0));
    textureStore(history, hr, vec4<f32>(history_color, lock));
    textureStore(new_locks, hr, vec4<f32>(0.0));
}
