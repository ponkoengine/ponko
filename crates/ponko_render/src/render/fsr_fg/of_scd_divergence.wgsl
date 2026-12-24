// Optical flow 4: scene change detection, the divergence of each region's
// histogram from last frame's, over three shifts of the bins
// (ffx_opticalflow_compute_scd_divergence.h). 9x3 workgroups of 256; the
// last workgroup to finish decides whether the scene changed.

@group(0) @binding(2) var<storage, read_write> histogram: array<atomic<u32>>;
// Last frame's filtered histograms (read), and this frame's (written).
@group(0) @binding(3) var<storage, read> previous_histogram: array<f32>;
@group(0) @binding(4) var<storage, read_write> next_histogram: array<f32>;
// [3]: one sum per shift.
@group(0) @binding(5) var<storage, read_write> scd_temp: array<atomic<u32>>;
// [3]: the change (float bits), the history bits, finished workgroups.
@group(0) @binding(6) var<storage, read_write> scd_output: array<atomic<u32>>;

const FACTOR: f32 = 1000000.0;
const WHERE_TO_STOP: u32 = 26u;
const HISTOGRAM_COUNT: f32 = 9.0;
const KERNEL: array<f32, 6> = array<f32, 6>(0.0088122291, 0.027143577, 0.065114059, 0.12164907, 0.17699835, 0.20056541);

var<workgroup> source_histogram: array<f32, 256>;
var<workgroup> filtered_histogram: array<f32, 256>;
var<workgroup> temp_buffer: array<f32, 256>;
var<workgroup> temp_buffer2: array<vec2<f32>, 256>;

fn source(i: i32) -> f32 {
    return source_histogram[clamp(i, 0, 255)];
}

@compute @workgroup_size(256, 1, 1)
fn cs_scd_divergence(
    @builtin(global_invocation_id) global: vec3<u32>,
    @builtin(local_invocation_index) local_index: u32,
) {
    let li = i32(local_index);
    source_histogram[local_index] = f32(atomicLoad(&histogram[global.x]));
    workgroupBarrier();
    let at = li - 5;
    var val = 0.0;
    val += KERNEL[0] * source(at + 0);
    val += KERNEL[1] * source(at + 1);
    val += KERNEL[2] * source(at + 2);
    val += KERNEL[3] * source(at + 3);
    val += KERNEL[4] * source(at + 4);
    val += KERNEL[5] * source(at + 5);
    val += KERNEL[4] * source(at + 6);
    val += KERNEL[3] * source(at + 7);
    val += KERNEL[2] * source(at + 8);
    val += KERNEL[1] * source(at + 9);
    val += KERNEL[0] * source(at + 10);
    val += 1.0;
    if global.y == 0u {
        if local_index == 0u {
            filtered_histogram[255] = 1.0;
        } else {
            filtered_histogram[local_index - 1u] = val;
        }
    } else if global.y == 1u {
        filtered_histogram[local_index] = val;
    } else {
        if local_index == 255u {
            filtered_histogram[0] = 1.0;
        } else {
            filtered_histogram[local_index + 1u] = val;
        }
    }
    workgroupBarrier();
    temp_buffer[local_index] = filtered_histogram[local_index];
    workgroupBarrier();
    for (var s = 128u; s > 0u; s = s >> 1u) {
        if local_index < s {
            temp_buffer[local_index] += temp_buffer[local_index + s];
        }
        workgroupBarrier();
    }
    filtered_histogram[local_index] /= temp_buffer[0];
    let current = filtered_histogram[local_index];
    // Zero after a reset (cleared): kept finite, it still reads as a change.
    let previous = max(previous_histogram[global.x], 1e-30);
    temp_buffer2[local_index] = vec2<f32>(current * log(current / previous), previous * log(previous / current));
    workgroupBarrier();
    for (var s = 128u; s > 1u; s = s >> 1u) {
        if local_index < s {
            temp_buffer2[local_index] += temp_buffer2[local_index + s];
        }
        workgroupBarrier();
    }
    if local_index == 0u {
        let sum = temp_buffer2[0] + temp_buffer2[1];
        let res = 1.0 - exp(-(abs(sum.x) + abs(sum.y)));
        let res_uint = u32((res / HISTOGRAM_COUNT) * FACTOR);
        atomicAdd(&scd_temp[global.y], res_uint);
        let finished = atomicAdd(&scd_output[2], 1u);
        if finished == WHERE_TO_STOP {
            let r0 = atomicLoad(&scd_temp[0]);
            let r1 = atomicLoad(&scd_temp[1]);
            let r2 = atomicLoad(&scd_temp[2]);
            let change = f32(min(r0, min(r1, r2))) / FACTOR;
            var history = atomicLoad(&scd_output[1]) << 1u;
            if change > 0.45 {
                history |= 1u;
            }
            atomicStore(&scd_output[0], bitcast<u32>(change));
            atomicStore(&scd_output[1], history);
            atomicStore(&scd_output[2], 0u);
            atomicStore(&scd_temp[0], 0u);
            atomicStore(&scd_temp[1], 0u);
            atomicStore(&scd_temp[2], 0u);
        }
    }
    if global.y == 1u {
        next_histogram[global.x] = current;
    }
}
