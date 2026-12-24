// The game motion field as the later passes read it, with gaps filled from
// its inpainting pyramid (ffx_frameinterpolation_common.h,
// LoadInpaintedGameFieldMv). The passes that use it bind `game_x`,
// `game_y` and `vector_pyramid`.

fn load_vector_pyramid(mip: i32, p: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    if mip >= i32(textureNumLevels(vector_pyramid)) || !is_on_screen(p, size) {
        return vec4<f32>(0.0);
    }
    return textureLoad(vector_pyramid, p, mip);
}

fn mv_inpainting_level(uv: vec2<f32>, mip: i32, size: vec2<i32>) -> vec4<f32> {
    let b = bilinear(uv, size);
    var sum = 0.0;
    var colour = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let at = b.base + OFFSETS[i];
        if is_on_screen(at, size) {
            let s = load_vector_pyramid(mip, at, size);
            let w = b.weights[i] * f32(s.z > 0.0) * s.z;
            sum += w;
            colour += s * w;
        }
    }
    return colour / select(1.0, sum, sum > 0.0);
}

fn load_game_field(p: vec2<i32>) -> vec2<u32> {
    let size = render_size();
    if !is_on_screen(p, size) {
        return vec2<u32>(0u);
    }
    let i = buffer_index(p, size);
    return vec2<u32>(game_x[i], game_y[i]);
}

fn load_inpainted_game_field_mv(uv: vec2<f32>) -> VectorFieldEntry {
    let px = vec2<i32>(uv * vec2<f32>(render_size()));
    var e = unpack_vector_field_entries(load_game_field(px));
    if !e.valid {
        var size = render_size();
        var v = vec4<f32>(0.0);
        for (var mip = 0; mip < 11 && v.w == 0.0; mip++) {
            size = size / 2;
            v = mv_inpainting_level(uv, mip, size);
        }
        e.motion = v.xy;
        e.high = v.z;
        e.low = v.w;
        e.in_painted = true;
    }
    e.neg_outside = !is_uv_inside(uv - e.motion);
    e.pos_outside = !is_uv_inside(uv + e.motion);
    e.velocity = length(e.motion);
    return e;
}
