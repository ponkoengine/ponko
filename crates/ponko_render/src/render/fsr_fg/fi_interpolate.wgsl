// Frame interpolation 7, at the display size: the generated frame, from the
// last and this frame's pictures moved half way along the game's motion
// and along the optical flow, blended by how well each matches, with the
// inpainting weight where neither frame shows the pixel
// (ffx_frameinterpolation.h).

@group(0) @binding(2) var<storage, read> game_x: array<u32>;
@group(0) @binding(3) var<storage, read> game_y: array<u32>;
@group(0) @binding(4) var vector_pyramid: texture_2d<f32>;
@group(0) @binding(5) var<storage, read> flow_x: array<u32>;
@group(0) @binding(6) var<storage, read> flow_y: array<u32>;
@group(0) @binding(7) var disocclusion: texture_2d<f32>;
@group(0) @binding(8) var previous: texture_2d<f32>;
@group(0) @binding(9) var current: texture_2d<f32>;
@group(0) @binding(10) var linear_clamp: sampler;
@group(0) @binding(11) var<storage, read> counters: array<u32>;
// rgb: the generated colour (raw), a: the inpainting weight.
@group(0) @binding(12) var output: texture_storage_2d<rgba16float, write>;

fn load_colour(is_current: bool, p: vec2<i32>) -> vec3<f32> {
    if is_current {
        return to_raw(textureLoad(current, p, 0).rgb);
    }
    return to_raw(textureLoad(previous, p, 0).rgb);
}

fn sample_flow_field(uv: vec2<f32>) -> VectorFieldEntry {
    let size = flow_size();
    let b = bilinear(uv, size);
    var e = new_vector_field_entry();
    var weight_sum = 0.0;
    for (var i = 0; i < 4; i++) {
        let at = b.base + OFFSETS[i];
        if is_on_screen(at, size) {
            let w = b.weights[i];
            let index = buffer_index(at, size);
            let s = unpack_vector_field_entries(vec2<u32>(flow_x[index], flow_y[index]));
            e.motion += s.motion * w;
            e.high += s.high * w;
            e.low += s.low * w;
            weight_sum += w;
        }
    }
    if weight_sum > 0.0 {
        e.motion /= weight_sum;
        e.high /= weight_sum;
        e.low /= weight_sum;
    }
    e.neg_outside = !is_uv_inside(uv - e.motion);
    e.pos_outside = !is_uv_inside(uv + e.motion);
    e.velocity = length(e.motion);
    return e;
}

struct Source {
    raw: vec3<f32>,
    weight_sum: f32,
};

fn sample_bilinear(is_current: bool, uv: vec2<f32>, motion: vec2<f32>) -> Source {
    let size = display_size();
    let b = bilinear(uv + motion, size);
    var colour = vec3<f32>(0.0);
    var weight_sum = 0.0;
    for (var i = 0; i < 4; i++) {
        let at = b.base + OFFSETS[i];
        if is_on_screen(at, size) {
            let w = b.weights[i];
            colour += load_colour(is_current, at) * w;
            weight_sum += w;
        }
    }
    return Source(select(vec3<f32>(0.0), colour / weight_sum, weight_sum != 0.0), weight_sum);
}

@compute @workgroup_size(8, 8, 1)
fn cs_interpolate(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    let display = display_size();
    if !is_on_screen(p, display) {
        return;
    }
    var colour: vec3<f32>;
    var in_painting = 0.0;
    let frames_since_reset = counters[1];
    if frames_since_reset == 0u {
        colour = load_colour(true, p);
    } else {
        let uv = (vec2<f32>(p) + 0.5) / vec2<f32>(display);
        let game = load_inpainted_game_field_mv(uv);
        let flow_mv = sample_flow_field(uv);
        var factor = vec2<f32>(saturate(textureSampleLevel(disocclusion, linear_clamp, uv, 0.0).xy) == vec2<f32>(1.0));
        let prev_game = sample_bilinear(false, uv, game.motion);
        let curr_game = sample_bilinear(true, uv, -game.motion);
        let prev_of = sample_bilinear(false, uv, flow_mv.motion);
        let curr_of = sample_bilinear(true, uv, -flow_mv.motion);
        factor.x *= f32(!game.pos_outside);
        factor.y *= f32(!game.neg_outside);
        in_painting = saturate(max(in_painting, f32(length(factor) <= EPSILON)));
        var t = 0.5;
        t += 0.5 * (1.0 - factor.x);
        t -= 0.5 * (1.0 - factor.y);
        colour = mix(prev_game.raw, curr_game.raw, saturate(t));
        let disoccluded = saturate(1.0 - min(factor.x, factor.y));
        if prev_game.weight_sum == 0.0 {
            colour = curr_game.raw;
        } else if curr_game.weight_sum == 0.0 {
            colour = prev_game.raw;
        }
        if prev_game.weight_sum == 0.0 && curr_game.weight_sum == 0.0 {
            in_painting = 1.0;
        }
        var of_t = 0.5;
        if prev_of.weight_sum > 0.0 && curr_of.weight_sum > 0.0 {
            of_t = 0.5;
        } else if prev_of.weight_sum > 0.0 {
            of_t = 0.0;
        } else {
            of_t = 1.0;
        }
        let of_colour = mix(prev_of.raw, curr_of.raw, of_t);
        let of_sim = normalized_dot3(prev_of.raw, curr_of.raw);
        var game_sim = normalized_dot3(prev_game.raw, curr_game.raw);
        game_sim = mix(max(EPSILON, game_sim), 1.0, saturate(disoccluded));
        var game_bias = saturate(game_sim / max(EPSILON, of_sim));
        game_bias = mix(game_bias, 1.0, f32(frames_since_reset < 10u));
        colour = mix(of_colour, colour, saturate(game_bias));
    }
    textureStore(output, p, vec4<f32>(colour, in_painting));
}
