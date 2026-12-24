// Frame interpolation 8: the generated frame's inpainting pyramid, one
// level per dispatch (ffx_frameinterpolation_compute_inpainting_pyramid.h
// over the single-pass downsampler): each texel the mean of the 2x2 below
// it, weighted by how little each needs inpainting.

@group(0) @binding(2) var generated: texture_2d<f32>;
// The level below (a single-level view; a stand-in for level 0).
@group(0) @binding(3) var below: texture_2d<f32>;
@group(0) @binding(4) var level: texture_storage_2d<rgba16float, write>;

fn load_source(p: vec2<i32>) -> vec4<f32> {
    if !is_on_screen(p, display_size()) {
        return vec4<f32>(0.0);
    }
    var c = textureLoad(generated, p, 0);
    c.w = saturate(1.0 - c.w);
    return c;
}

fn load_below(p: vec2<i32>) -> vec4<f32> {
    if !is_on_screen(p, vec2<i32>(step.src_size)) {
        return vec4<f32>(0.0);
    }
    return textureLoad(below, p, 0);
}

fn reduce4(v0: vec4<f32>, v1: vec4<f32>, v2: vec4<f32>, v3: vec4<f32>) -> vec4<f32> {
    let sum = v0.w + v1.w + v2.w + v3.w;
    if sum == 0.0 {
        return vec4<f32>(0.0);
    }
    return (v0 * v0.w + v1 * v1.w + v2 * v2.w + v3 * v3.w) / sum;
}

@compute @workgroup_size(8, 8, 1)
fn cs_inpainting_pyramid(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    if !is_on_screen(p, vec2<i32>(step.dst_size)) {
        return;
    }
    let b = p * 2;
    var r: vec4<f32>;
    if step.level == 0u {
        r = reduce4(load_source(b), load_source(b + vec2<i32>(1, 0)), load_source(b + vec2<i32>(0, 1)), load_source(b + vec2<i32>(1, 1)));
    } else {
        r = reduce4(load_below(b), load_below(b + vec2<i32>(1, 0)), load_below(b + vec2<i32>(0, 1)), load_below(b + vec2<i32>(1, 1)));
    }
    textureStore(level, p, r);
}
