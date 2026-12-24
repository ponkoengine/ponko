// Frame interpolation 4: the game motion field's inpainting pyramid, one
// level per dispatch (ffx_frameinterpolation_compute_game_vector_field_inpainting_pyramid.h
// over the single-pass downsampler): each texel the mean of the valid
// entries (priority above 0) of the 2x2 below it, as (motion, high, low).

@group(0) @binding(2) var<storage, read> field_x: array<u32>;
@group(0) @binding(3) var<storage, read> field_y: array<u32>;
// The level below (a single-level view; a stand-in for level 0).
@group(0) @binding(4) var below: texture_2d<f32>;
@group(0) @binding(5) var level: texture_storage_2d<rgba16float, write>;

fn load_field(p: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(step.src_size);
    if !is_on_screen(p, size) {
        return vec4<f32>(0.0);
    }
    let i = buffer_index(p, size);
    let e = unpack_vector_field_entries(vec2<u32>(field_x[i], field_y[i]));
    return vec4<f32>(e.motion, e.high, e.low);
}

fn load_below(p: vec2<i32>) -> vec4<f32> {
    if !is_on_screen(p, vec2<i32>(step.src_size)) {
        return vec4<f32>(0.0);
    }
    return textureLoad(below, p, 0);
}

fn reduce4(v0: vec4<f32>, v1: vec4<f32>, v2: vec4<f32>, v3: vec4<f32>) -> vec4<f32> {
    let w = vec4<f32>(vec4<bool>(v0.z > 0.0, v1.z > 0.0, v2.z > 0.0, v3.z > 0.0));
    let sum = w.x + w.y + w.z + w.w;
    let v = v0 * w.x + v1 * w.y + v2 * w.z + v3 * w.w;
    return v / select(1.0, sum, sum > EPSILON);
}

@compute @workgroup_size(8, 8, 1)
fn cs_vector_pyramid(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    if !is_on_screen(p, vec2<i32>(step.dst_size)) {
        return;
    }
    let b = p * 2;
    var r: vec4<f32>;
    if step.level == 0u {
        r = reduce4(load_field(b), load_field(b + vec2<i32>(1, 0)), load_field(b + vec2<i32>(0, 1)), load_field(b + vec2<i32>(1, 1)));
    } else {
        r = reduce4(load_below(b), load_below(b + vec2<i32>(1, 0)), load_below(b + vec2<i32>(0, 1)), load_below(b + vec2<i32>(1, 1)));
    }
    textureStore(level, p, r);
}
