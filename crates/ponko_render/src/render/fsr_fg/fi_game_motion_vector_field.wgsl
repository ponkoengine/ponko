// Frame interpolation 3, at the render size: the game's motion scattered
// to where each pixel is in the generated frame (half way along it), each
// entry with a priority (nearer and better matching wins), and secondary
// entries along the path it swept (ffx_frameinterpolation_game_motion_vector_field.h).

@group(0) @binding(2) var dilated_depth: texture_2d<f32>;
@group(0) @binding(3) var dilated_motion: texture_2d<f32>;
@group(0) @binding(4) var previous: texture_2d<f32>;
@group(0) @binding(5) var current: texture_2d<f32>;
@group(0) @binding(6) var linear_clamp: sampler;
@group(0) @binding(7) var<storage, read_write> field_x: array<atomic<u32>>;
@group(0) @binding(8) var<storage, read_write> field_y: array<atomic<u32>>;

fn priority_from_view_depth(view_depth: f32) -> u32 {
    let d = pow(view_depth, 0.33);
    let factor = u32((1.0 - d * (1.0 / (1.0 + d))) * f32(PRIORITY_HIGH_MAX));
    return max(1u, factor);
}

fn update(at: vec2<i32>, packed: vec2<u32>) -> u32 {
    let i = buffer_index(at, render_size());
    let x = atomicMax(&field_x[i], packed.x);
    let y = atomicMax(&field_y[i], packed.y);
    return max(x, y);
}

@compute @workgroup_size(8, 8, 1)
fn cs_game_motion_vector_field(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    let size = render_size();
    if !is_on_screen(p, size) {
        return;
    }
    let uv = (vec2<f32>(p) + 0.5) / vec2<f32>(size);
    let d = textureLoad(dilated_depth, p, 0).x;
    let game_motion = textureLoad(dilated_motion, p, 0).xy;
    let half_motion = game_motion * 0.5;
    let interpolated_uv = uv + half_motion;
    let high_primary = priority_from_view_depth(device_to_view_depth(d));
    let prev_colour = to_raw(textureSampleLevel(previous, linear_clamp, uv + game_motion, 0.0).rgb);
    let curr_colour = to_raw(textureSampleLevel(current, linear_clamp, uv, 0.0).rgb);
    let prev_luma = 0.001 + raw_to_luminance(prev_colour);
    let curr_luma = 0.001 + raw_to_luminance(curr_colour);
    var low = u32(round(min_divided_by_max(prev_luma, curr_luma) * f32(PRIORITY_LOW_MAX)))
        * u32(is_uv_inside(uv + game_motion));
    {
        let packed = pack_vector_field_entries(true, high_primary, low, half_motion);
        let b = bilinear(interpolated_uv, size);
        for (var i = 0; i < 4; i++) {
            let at = b.base + OFFSETS[i];
            if is_on_screen(at, size) {
                update(at, packed);
            }
        }
    }
    if length(half_motion * vec2<f32>(size)) > EPSILON {
        var write = true;
        var primary_hits = 0u;
        let step_scale = length(1.0 / vec2<f32>(size));
        let step_mv = normalize(game_motion);
        let break_dist = min(length(half_motion), length(vec2<f32>(0.5)));
        for (var scale = step_scale; scale <= break_dist && write; scale += step_scale) {
            let secondary_uv = interpolated_uv - step_mv * scale;
            let b = bilinear(secondary_uv, size);
            let high_secondary = max(1u, PRIORITY_HIGH_MAX - high_primary);
            let to_centre = normalize(vec2<f32>(0.5) - secondary_uv);
            low = u32(max(0.0, dot(to_centre, step_mv)) * f32(PRIORITY_LOW_MAX));
            let packed = pack_vector_field_entries(false, high_secondary, low, half_motion);
            let at = b.base;
            write = write && is_on_screen(at, size);
            if write {
                let existing = update(at, packed);
                primary_hits += u32(is_primary(existing));
                write = write && primary_hits <= 3u;
            }
        }
    }
}
