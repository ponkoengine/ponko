// Frame interpolation 5, on the optical flow's grid (one vector per 8x8
// display pixels): the optical flow smoothed over its 3x3 and scattered to
// where each block is in the generated frame, with a priority for faster
// and better matching motion (ffx_frameinterpolation_optical_flow_vector_field.h).

@group(0) @binding(2) var flow: texture_2d<i32>;
@group(0) @binding(3) var previous: texture_2d<f32>;
@group(0) @binding(4) var current: texture_2d<f32>;
@group(0) @binding(5) var linear_clamp: sampler;
@group(0) @binding(6) var<storage, read_write> field_x: array<atomic<u32>>;
@group(0) @binding(7) var<storage, read_write> field_y: array<atomic<u32>>;

// The flow at `p`, in UV.
fn load_flow(p: vec2<i32>) -> vec2<f32> {
    if !is_on_screen(p, vec2<i32>(textureDimensions(flow))) {
        return vec2<f32>(0.0);
    }
    return vec2<f32>(textureLoad(flow, p, 0).xy) / vec2<f32>(display_size());
}

fn scatter(id: vec2<i32>, flow_uv: vec2<f32>) {
    let size = flow_size();
    let uv = (vec2<f32>(id) + 0.5) / vec2<f32>(size);
    let half_motion = flow_uv * 0.5;
    let prev_colour = to_raw(textureSampleLevel(previous, linear_clamp, uv + flow_uv, 0.0).rgb);
    let curr_colour = to_raw(textureSampleLevel(current, linear_clamp, uv, 0.0).rgb);
    let prev_luma = 0.001 + raw_to_luminance(prev_colour);
    let curr_luma = 0.001 + raw_to_luminance(curr_colour);
    let rect = vec2<f32>(display_size());
    let velocity = length(flow_uv * rect);
    let high = u32(velocity > 1.0) * u32(saturate(velocity / length(rect * 0.05)) * f32(PRIORITY_HIGH_MAX));
    if high > 0u {
        let low = u32(round(min_divided_by_max(prev_luma, curr_luma) * f32(PRIORITY_LOW_MAX)))
            * u32(is_uv_inside(uv + flow_uv));
        let packed = pack_vector_field_entries(true, high, low, half_motion);
        let b = bilinear(uv + half_motion, size);
        for (var i = 0; i < 4; i++) {
            let at = b.base + OFFSETS[i];
            if is_on_screen(at, size) {
                let index = buffer_index(at, size);
                atomicMax(&field_x[index], packed.x);
                atomicMax(&field_y[index], packed.y);
            }
        }
    }
}

@compute @workgroup_size(8, 8, 1)
fn cs_optical_flow_vector_field(@builtin(global_invocation_id) gid: vec3<u32>) {
    let p = vec2<i32>(gid.xy);
    if !is_on_screen(p, flow_size()) {
        return;
    }
    let rect = vec2<f32>(display_size());
    var average = vec2<f32>(0.0);
    var sw = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let v = load_flow(p + vec2<i32>(x, y));
            let len = length(v * rect);
            let w = max(0.0, 512.0 - len) * f32(len > 1.0);
            average += v * w;
            sw += w;
        }
    }
    // (With no weight, every weight below is 0 too.)
    average /= max(sw, 1e-30);
    var vector = vec2<f32>(0.0);
    sw = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let v = load_flow(p + vec2<i32>(x, y));
            let len = length(v * rect);
            let len_factor = max(0.0, 512.0 - len) * f32(len > 1.0);
            let w = max(0.0, pow(max(dot(average, v), 0.0), 1.25)) * len_factor;
            vector += v * w;
            sw += w;
        }
    }
    if sw > EPSILON {
        vector /= sw;
    }
    scatter(p, vector);
}
