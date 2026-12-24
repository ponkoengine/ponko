// Optical flow 7: the vectors of one level brought to the next finer one
// (ffx_opticalflow_scale_optical_flow_advanced_v5.h): of the four nearest
// vectors (doubled), each pixel takes the one whose 4x4 luma matches best.
// Workgroups of 4x4x4: z is the candidate.

// This level's luma (this frame's and last frame's), at this level.
@group(0) @binding(2) var first_image: texture_2d<u32>;
@group(0) @binding(3) var second_image: texture_2d<u32>;
@group(0) @binding(4) var flow: texture_2d<i32>;
@group(0) @binding(5) var next_level: texture_storage_2d<rg32sint, write>;
@group(0) @binding(6) var<storage, read> scd_output: array<u32>;

var<workgroup> nearest_vectors: array<array<array<vec2<i32>, 4>, 4>, 4>;
var<workgroup> local_region: array<array<array<u32, 4>, 4>, 4>;
var<workgroup> sads: array<array<array<u32, 4>, 4>, 4>;
var<workgroup> changed: u32;

fn luma_size() -> vec2<i32> {
    return max(display_size() >> vec2<u32>(step.level), vec2<i32>(1));
}

fn packed_luma(width: i32, x: i32, l0: u32, l1: u32, l2: u32, l3: u32) -> u32 {
    var packed = l0 | (l1 << 8u) | (l2 << 16u) | (l3 << 24u);
    if x < 0 {
        let filler = packed & 0xffu;
        if x <= -1 {
            packed = (packed << 8u) | filler;
        }
        if x <= -2 {
            packed = (packed << 8u) | filler;
        }
        if x <= -3 {
            packed = (packed << 8u) | filler;
        }
    } else if x > width - 4 {
        let filler = packed & 0xff000000u;
        if x >= width - 3 {
            packed = (packed >> 8u) | filler;
        }
        if x >= width - 2 {
            packed = (packed >> 8u) | filler;
        }
        if x >= width - 1 {
            packed = (packed >> 8u) | filler;
        }
    }
    return packed;
}

fn load_luma(image: texture_2d<u32>, p: vec2<i32>) -> u32 {
    if !is_on_screen(p, luma_size()) {
        return 0u;
    }
    return textureLoad(image, p, 0).x;
}

fn packed(image: texture_2d<u32>, p: vec2<i32>) -> u32 {
    let size = luma_size();
    let a = vec2<i32>(clamp(p.x, 0, size.x - 4), clamp(p.y, 0, size.y - 1));
    return packed_luma(
        size.x,
        p.x,
        load_luma(image, a),
        load_luma(image, a + vec2<i32>(1, 0)),
        load_luma(image, a + vec2<i32>(2, 0)),
        load_luma(image, a + vec2<i32>(3, 0)),
    );
}

fn sad(a: u32, b: u32) -> u32 {
    let shifts = vec4<u32>(0u, 8u, 16u, 24u);
    let d = abs(vec4<i32>((vec4<u32>(a) >> shifts) & vec4<u32>(0xffu)) - vec4<i32>((vec4<u32>(b) >> shifts) & vec4<u32>(0xffu)));
    return u32(d.x + d.y + d.z + d.w);
}

fn load_flow(p: vec2<i32>) -> vec2<i32> {
    if !is_on_screen(p, vec2<i32>(textureDimensions(flow))) {
        return vec2<i32>(0);
    }
    return textureLoad(flow, p, 0).xy;
}

@compute @workgroup_size(4, 4, 4)
fn cs_scale(
    @builtin(global_invocation_id) global: vec3<u32>,
    @builtin(local_invocation_id) local: vec3<u32>,
    @builtin(local_invocation_index) local_index: u32,
) {
    let g = vec2<i32>(global.xy);
    let out_dims = vec2<i32>(textureDimensions(next_level));
    if local_index == 0u {
        let history = scd_output[1];
        changed = select(0u, 1u, c.misc.w <= 5.0 || (history & 0xfu) != 0u);
    }
    if workgroupUniformLoad(&changed) != 0u {
        if is_on_screen(g, out_dims) {
            textureStore(next_level, g, vec4<i32>(0));
        }
        return;
    }
    let x_offset = i32(local.z % 2u) - 1 + g.x % 2;
    let y_offset = i32(local.z / 2u) - 1 + g.y % 2;
    let src = vec2<i32>(g.x / 2 + x_offset, g.y / 2 + y_offset);
    let nearest = load_flow(src);
    nearest_vectors[local.z][local.y][local.x] = nearest * 2;
    let max_y = 4u;
    for (var n = local.z; n < max_y; n += 4u) {
        let luma_pos = vec2<i32>(g.x * 4, g.y * 4 + i32(n));
        local_region[n][local.y][local.x] = packed(first_image, luma_pos);
    }
    workgroupBarrier();
    var total = 0u;
    for (var n = 0u; n < max_y; n++) {
        let luma_pos = vec2<i32>(g.x * 4, g.y * 4 + i32(n)) + nearest;
        total += sad(local_region[n][local.y][local.x], packed(second_image, luma_pos));
    }
    sads[local.z][local.y][local.x] = total;
    workgroupBarrier();
    if local.z == 0u {
        var best_sad = 0xffffffffu;
        var best = 0u;
        for (var n = 0u; n < 4u; n++) {
            if sads[n][local.y][local.x] < best_sad {
                best_sad = sads[n][local.y][local.x];
                best = n;
            }
        }
        if is_on_screen(g, out_dims) {
            textureStore(next_level, g, vec4<i32>(nearest_vectors[best][local.y][local.x], 0, 0));
        }
    }
}
