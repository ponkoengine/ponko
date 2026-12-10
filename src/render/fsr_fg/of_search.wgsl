// Optical flow 5: block matching at one pyramid level
// (ffx_opticalflow_compute_optical_flow_v5.h): each 8x8 block of this
// frame's luma is searched for in last frame's, 8 pixels around the vector
// the level above predicted. Workgroups of 64 threads, each covering 2x2
// blocks of 8x8 pixels.

// This frame's luma and last frame's, at this level.
@group(0) @binding(2) var first_image: texture_2d<u32>;
@group(0) @binding(3) var second_image: texture_2d<u32>;
// The prediction from the level above (unused at the top level).
@group(0) @binding(4) var prediction: texture_2d<i32>;
@group(0) @binding(5) var flow_out: texture_storage_2d<rg32sint, write>;
@group(0) @binding(6) var<storage, read> scd_output: array<u32>;

const COMPARE_SIZE: i32 = 8;
const THREAD_COUNT: i32 = 64;
const SEARCH_RADIUS_X: i32 = 8;
const SEARCH_RADIUS_Y: i32 = 8;
const BLOCK_COUNT: i32 = 2;
const SEARCH_BUFFER_SIZE_X: i32 = 6;
const SEARCH_BUFFER_SIZE_Y: i32 = 24;

var<workgroup> pixels: array<array<u32, 2>, 8>;
var<workgroup> search_buffer: array<u32, 144>;
var<workgroup> sad_map: array<array<array<u32, 5>, 16>, 4>;
var<workgroup> reduce: array<u32, 64>;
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

fn first_packed(p: vec2<i32>) -> u32 {
    let size = luma_size();
    let a = vec2<i32>(clamp(p.x, 0, size.x - 4), clamp(p.y, 0, size.y - 1));
    return packed_luma(
        size.x,
        p.x,
        load_luma(first_image, a),
        load_luma(first_image, a + vec2<i32>(1, 0)),
        load_luma(first_image, a + vec2<i32>(2, 0)),
        load_luma(first_image, a + vec2<i32>(3, 0)),
    );
}

fn second_packed(p: vec2<i32>) -> u32 {
    let size = luma_size();
    let a = vec2<i32>(clamp(p.x, 0, size.x - 4), clamp(p.y, 0, size.y - 1));
    return packed_luma(
        size.x,
        p.x,
        load_luma(second_image, a),
        load_luma(second_image, a + vec2<i32>(1, 0)),
        load_luma(second_image, a + vec2<i32>(2, 0)),
        load_luma(second_image, a + vec2<i32>(3, 0)),
    );
}

fn sad(a: u32, b: u32) -> u32 {
    let shifts = vec4<u32>(0u, 8u, 16u, 24u);
    let d = abs(vec4<i32>((vec4<u32>(a) >> shifts) & vec4<u32>(0xffu)) - vec4<i32>((vec4<u32>(b) >> shifts) & vec4<u32>(0xffu)));
    return u32(d.x + d.y + d.z + d.w);
}

fn qsad(a0_in: u32, a1_in: u32, b: u32) -> vec4<u32> {
    var a0 = a0_in;
    var a1 = a1_in;
    var s: vec4<u32>;
    s.x = sad(a0, b);
    a0 = (a0 >> 8u) | ((a1 & 0xffu) << 24u);
    a1 = a1 >> 8u;
    s.y = sad(a0, b);
    a0 = (a0 >> 8u) | ((a1 & 0xffu) << 24u);
    a1 = a1 >> 8u;
    s.z = sad(a0, b);
    a0 = (a0 >> 8u) | ((a1 & 0xffu) << 24u);
    s.w = sad(a0, b);
    return s;
}

// The sum (or, with `min_op`, the minimum) of each thread's `v` over the
// workgroup (the original's wave operations).
fn workgroup_sum(local_index: u32, v: u32) -> u32 {
    reduce[local_index] = v;
    workgroupBarrier();
    for (var s = 32u; s > 0u; s = s >> 1u) {
        if local_index < s {
            reduce[local_index] += reduce[local_index + s];
        }
        workgroupBarrier();
    }
    let r = reduce[0];
    workgroupBarrier();
    return r;
}

fn workgroup_min(local_index: u32, v: u32) -> u32 {
    reduce[local_index] = v;
    workgroupBarrier();
    for (var s = 32u; s > 0u; s = s >> 1u) {
        if local_index < s {
            reduce[local_index] = min(reduce[local_index], reduce[local_index + s]);
        }
        workgroupBarrier();
    }
    let r = reduce[0];
    workgroupBarrier();
    return r;
}

fn load_search_buffer(local_index: i32, shifted: vec2<i32>) {
    let base = shifted - vec2<i32>(SEARCH_RADIUS_X, SEARCH_RADIUS_Y);
    for (var id = local_index; id < SEARCH_BUFFER_SIZE_X * SEARCH_BUFFER_SIZE_Y; id += THREAD_COUNT) {
        let idx = id % SEARCH_BUFFER_SIZE_X;
        let idy = id / SEARCH_BUFFER_SIZE_X;
        search_buffer[id] = second_packed(base + vec2<i32>(idx * 4, idy));
    }
    workgroupBarrier();
}

fn calculate_qsads(search: vec2<i32>) -> vec4<u32> {
    var s = vec4<u32>(0u);
    for (var dy = 0; dy < COMPARE_SIZE; dy++) {
        let row = (search.y + dy) * SEARCH_BUFFER_SIZE_X;
        let a0 = search_buffer[row + search.x];
        let a1 = search_buffer[row + search.x + 1];
        let a2 = search_buffer[row + search.x + 2];
        s += qsad(a0, a1, pixels[dy][0]);
        s += qsad(a1, a2, pixels[dy][1]);
    }
    return s;
}

// With the top-left bias fix: ties go to the vector nearest the centre.
fn encode_search_coord(coord: vec2<i32>) -> u32 {
    let a = vec2<u32>(abs(coord - 8));
    return (a.y << 12u) | (a.x << 8u) | (u32(coord.y) << 4u) | u32(coord.x);
}

fn decode_search_coord(bits: u32) -> vec2<i32> {
    return vec2<i32>(i32(bits & 0xfu) - SEARCH_RADIUS_X, i32((bits >> 4u) & 0xfu) - SEARCH_RADIUS_Y);
}

@compute @workgroup_size(64, 1, 1)
fn cs_search(@builtin(workgroup_id) group_id: vec3<u32>, @builtin(local_invocation_index) local_index: u32) {
    let li = i32(local_index);
    let search = vec2<i32>(li & 3, (li >> 2u) & 15);
    let lane_block = ((li >> 1u) & 1) | (((li >> 5u) & 1) << 1u);
    let group = vec2<i32>(group_id.xy);
    let px = (group << vec2<u32>(4u)) + search * vec2<i32>(4, 1);
    let flow_dims = vec2<i32>(textureDimensions(flow_out));
    // Scene change (or the first frames after a reset): no flow.
    if local_index == 0u {
        let history = scd_output[1];
        changed = select(0u, 1u, c.misc.w <= 5.0 || (history & 0xfu) != 0u);
    }
    if workgroupUniformLoad(&changed) != 0u {
        let of_pos = px >> vec2<u32>(3u);
        if (search.y & 7) == 0 && (search.x & 1) == 0 && is_on_screen(of_pos, flow_dims) {
            textureStore(flow_out, of_pos, vec4<i32>(0));
        }
        return;
    }
    let use_prediction = step.level != step.level_count - 1u;
    let packed_4blocks = first_packed(px);
    let prev_packed_4blocks = second_packed(px);
    let sad_4blocks = sad(packed_4blocks, prev_packed_4blocks);
    let of_group = group << vec2<u32>(1u);
    let pixel_group = group << vec2<u32>(4u);
    let prediction_dims = vec2<i32>(textureDimensions(prediction));
    for (var by = 0; by < BLOCK_COUNT; by++) {
        for (var bx = 0; bx < BLOCK_COUNT; bx++) {
            let block = vec2<i32>(bx, by);
            var current = vec2<i32>(0);
            let at = of_group + block;
            if use_prediction && is_on_screen(at, prediction_dims) {
                current = textureLoad(prediction, at, 0).xy;
            }
            if lane_block == by * 2 + bx {
                pixels[search.y & 7][search.x & 1] = packed_4blocks;
            }
            load_search_buffer(li, pixel_group + block * 8 + current);
            let q = calculate_qsads(search);
            sad_map[0][search.y][search.x] = (q.x << 16u) | encode_search_coord(vec2<i32>(search.x * 4 + 0, search.y));
            sad_map[1][search.y][search.x] = (q.y << 16u) | encode_search_coord(vec2<i32>(search.x * 4 + 1, search.y));
            sad_map[2][search.y][search.x] = (q.z << 16u) | encode_search_coord(vec2<i32>(search.x * 4 + 2, search.y));
            sad_map[3][search.y][search.x] = (q.w << 16u) | encode_search_coord(vec2<i32>(search.x * 4 + 3, search.y));
            workgroupBarrier();
            let min01 = min(sad_map[0][search.y][search.x], sad_map[1][search.y][search.x]);
            let min23 = min(sad_map[2][search.y][search.x], sad_map[3][search.y][search.x]);
            let min_sad = workgroup_min(local_index, min(min01, min23));
            var new_vector = current + decode_search_coord(min_sad);
            // Local search fallback: at the finest level, a block that
            // matches as well where it is doesn't move.
            let block_sad = workgroup_sum(local_index, select(0u, sad_4blocks, lane_block == bx + by * 2));
            if step.level == 0u && block_sad <= (min_sad >> 16u) {
                new_vector = vec2<i32>(0);
            }
            if is_on_screen(at, flow_dims) {
                textureStore(flow_out, at, vec4<i32>(new_vector, 0, 0));
            }
        }
    }
}
