// Optical flow 3: scene change detection, one luma histogram for each of
// 3x3 regions of the frame (ffx_opticalflow_generate_scd_histogram.h).
// Workgroups of 32x8; z picks the region.

@group(0) @binding(2) var luma: texture_2d<u32>;
// 9 histograms of 256 bins, cleared before this pass.
@group(0) @binding(3) var<storage, read_write> histogram: array<atomic<u32>>;

const LBASE: u32 = 10u;
const HISTOGRAMS_PER_DIM: u32 = 3u;

var<workgroup> scd_buffer: array<atomic<u32>, 2560>;

fn load_luma(p: vec2<i32>) -> u32 {
    if !is_on_screen(p, display_size()) {
        return 0u;
    }
    return textureLoad(luma, p, 0).x;
}

@compute @workgroup_size(32, 8, 1)
fn cs_scd_histogram(
    @builtin(global_invocation_id) global: vec3<u32>,
    @builtin(local_invocation_index) local_index: u32,
) {
    let size = vec2<u32>(display_size());
    let div_x = size.x / HISTOGRAMS_PER_DIM;
    let div_y = size.y / HISTOGRAMS_PER_DIM;
    let nx = global.z % HISTOGRAMS_PER_DIM;
    let ny = global.z / HISTOGRAMS_PER_DIM;
    let start_x = div_x * nx;
    let start_y = div_y * ny;
    let stop_x = start_x + div_x;
    let stop_y = start_y + div_y;
    let offset = local_index * LBASE;
    for (var i = 0u; i < LBASE; i++) {
        atomicStore(&scd_buffer[offset + i], 0u);
    }
    workgroupBarrier();
    var coord = vec2<u32>(start_x + 4u * global.x, start_y + global.y);
    if coord.x < stop_x {
        let scrambling = local_index % LBASE;
        for (; coord.y < stop_y; coord.y += 128u) {
            let p = vec2<i32>(coord);
            let colour = vec4<u32>(
                load_luma(p),
                load_luma(p + vec2<i32>(1, 0)),
                load_luma(p + vec2<i32>(2, 0)),
                load_luma(p + vec2<i32>(3, 0)),
            ) * LBASE;
            atomicAdd(&scd_buffer[min(colour.x + scrambling, 2559u)], 1u);
            atomicAdd(&scd_buffer[min(colour.y + scrambling, 2559u)], 1u);
            atomicAdd(&scd_buffer[min(colour.z + scrambling, 2559u)], 1u);
            atomicAdd(&scd_buffer[min(colour.w + scrambling, 2559u)], 1u);
        }
    }
    workgroupBarrier();
    var value = 0u;
    for (var i = 0u; i < LBASE; i++) {
        value += atomicLoad(&scd_buffer[offset + i]);
    }
    let start = 256u * global.z;
    atomicAdd(&histogram[start + local_index], value);
}
