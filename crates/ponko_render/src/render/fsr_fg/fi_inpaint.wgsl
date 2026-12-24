// Frame interpolation 9, at the display size: pixels neither frame shows
// filled from the inpainting pyramid (ffx_frameinterpolation_inpainting.h),
// then this frame's UI laid over the result (premultiplied, as the UI is
// drawn), into the generated frame's output (linear).

@group(0) @binding(2) var generated: texture_2d<f32>;
@group(0) @binding(3) var pyramid: texture_2d<f32>;
@group(0) @binding(4) var ui: texture_2d<f32>;
@group(0) @binding(5) var output: texture_storage_2d<rgba16float, write>;

fn load_pyramid(mip: i32, p: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    if mip >= i32(textureNumLevels(pyramid)) || !is_on_screen(p, size) {
        return vec4<f32>(0.0);
    }
    return textureLoad(pyramid, p, mip);
}

fn inpainting_level(uv: vec2<f32>, mip: i32, size: vec2<i32>) -> vec4<f32> {
    let b = bilinear(uv, size);
    var colour = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let at = b.base + OFFSETS[i];
        if is_on_screen(at, size) {
            let s = load_pyramid(mip, at, size);
            let w = b.weights[i] * f32(s.w > 0.0);
            colour += vec4<f32>(s.rgb * w, w);
        }
    }
    return colour;
}

fn inpainting(p: vec2<i32>) -> vec3<f32> {
    let uv = (vec2<f32>(p) + 0.5) / vec2<f32>(display_size());
    var colour = vec4<f32>(0.0);
    var size = display_size();
    for (var mip = 0; mip < 10; mip++) {
        size = size / 2;
        let m = inpainting_level(uv, mip, size);
        if m.w > 0.0 {
            let w = pow(1.0 - f32(mip) / 10.0, 3.0) * m.w;
            colour += vec4<f32>(m.rgb / m.w, 1.0) * w;
        }
    }
    return select(vec3<f32>(0.0), colour.rgb / colour.w, colour.w > 0.0);
}

@compute @workgroup_size(8, 8, 1)
fn cs_inpaint(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    if !is_on_screen(p, display_size()) {
        return;
    }
    var c = textureLoad(generated, p, 0);
    if c.w > EPSILON {
        c = vec4<f32>(mix(c.rgb, inpainting(p), c.w), c.w);
    }
    let over = textureLoad(ui, p, 0);
    let picture = raw_to_linear(c.rgb);
    textureStore(output, p, vec4<f32>(over.rgb + picture * (1.0 - over.a), 1.0));
}
