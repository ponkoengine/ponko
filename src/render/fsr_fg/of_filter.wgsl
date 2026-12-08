// Optical flow 6: each vector replaced by the one of its 3x3 neighbourhood
// nearest all the others (ffx_opticalflow_filter_optical_flow_v5.h).

@group(0) @binding(2) var searched: texture_2d<i32>;
@group(0) @binding(3) var filtered: texture_storage_2d<rg32sint, write>;

fn load_searched(p: vec2<i32>) -> vec2<i32> {
    if !is_on_screen(p, vec2<i32>(textureDimensions(searched))) {
        return vec2<i32>(0);
    }
    return textureLoad(searched, p, 0).xy;
}

@compute @workgroup_size(16, 4, 1)
fn cs_filter(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<i32>(id.xy);
    var mv: array<vec2<i32>, 9>;
    var n = 0;
    for (var x = -1; x < 2; x++) {
        for (var y = -1; y < 2; y++) {
            mv[n] = load_searched(p + vec2<i32>(x, y));
            n++;
        }
    }
    var best = 0xffffffffu;
    for (var i = 0; i < 9; i++) {
        var total = 0u;
        for (var j = 0; j < 9; j++) {
            let d = mv[i] - mv[j];
            total = u32(d.x * d.x) + (u32(d.y * d.y) + total);
        }
        best = min((total << 4u) | u32(i), best);
    }
    if is_on_screen(p, vec2<i32>(textureDimensions(filtered))) {
        textureStore(filtered, p, vec4<i32>(mv[best & 0xfu], 0, 0));
    }
}
