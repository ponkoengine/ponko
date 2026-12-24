// Places a path batch's instances for this frame (see `three/paths.rs`),
// before the batch is culled: each record's matrix and bounding sphere as
// of now, its transform as of the last frame (for motion vectors), and each
// cell's box around where its instances are now.
//
// `place` must stay the same as `BakedPaths::place` in `three/paths.rs`,
// step by step: the game reads instances back with that one.
//
// `data` is the batch's pool (see `instances.wgsl`): its block is a header,
// a record per instance (six vec4s, a custom value, then the last frame's
// transform as three vec4s: each axis with one coordinate of the position
// in w), and two vec4s per cell (its box, with its first instance and
// count as bits in w). `paths` holds a vec4 per path (its first point and
// points as bits, its length), then two per point (position and distance
// along the path; tangent and turn rate). `motion` holds two vec4s per
// instance, in the order of the records. A workgroup places one cell.

struct Params {
    // The block's header, in vec4s of `data`.
    block: u32,
    count: u32,
    cells: u32,
    // A record's vec4s.
    stride: u32,
    // 1 where a custom value comes before the last frame's transform.
    custom: u32,
    // Workgroups per row of the dispatch (it may be two-dimensional).
    row: u32,
    // The paths' table entries, before the points.
    paths: u32,
    pad: u32,
    // Seconds since the motions' epoch, now and as of the last frame.
    time: f32,
    past: f32,
    // The mesh's bounding sphere.
    radius: f32,
    pad2: f32,
    center: vec4<f32>,
};

@group(0) @binding(0) var<storage, read_write> data: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> paths: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> motion: array<vec4<f32>>;
@group(0) @binding(3) var<uniform> params: Params;

struct Placed {
    x: vec3<f32>,
    y: vec3<f32>,
    z: vec3<f32>,
    w: vec3<f32>,
};

// Where an instance moving by `m0`, `m1` is `time` seconds after the epoch.
fn place(m0: vec4<f32>, m1: vec4<f32>, time: f32) -> Placed {
    let bits = bitcast<u32>(m0.x);
    let path = bits & 0xffffffu;
    let end = bits >> 24u;
    let offset = m0.y;
    let speed = m0.z;
    let phase = m0.w;
    let lane = m1.x;
    let bob_height = m1.y;
    let bob_rate = m1.z;
    let bank = m1.w;
    let info = paths[path];
    let first = bitcast<u32>(info.x);
    let count = bitcast<u32>(info.y);
    let total = info.z;
    let raw = offset + speed * time;
    var way = select(1.0, -1.0, speed < 0.0);
    var s = 0.0;
    if total > 0.0 {
        if end == 0u {
            s = raw - floor(raw / total) * total;
        } else if end == 1u {
            let period = 2.0 * total;
            let u = raw - floor(raw / period) * period;
            if u > total {
                s = period - u;
                way = -way;
            } else {
                s = u;
            }
        } else {
            s = raw;
        }
        s = clamp(s, 0.0, total);
    }
    let base = params.paths + 2u * first;
    var lo = 0u;
    var hi = count - 1u;
    while hi - lo > 1u {
        let mid = (lo + hi) / 2u;
        if paths[base + 2u * mid].w <= s {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let at = base + 2u * lo;
    let pa = paths[at];
    let ta = paths[at + 1u];
    let pb = paths[at + 2u];
    let tb = paths[at + 3u];
    let span = pb.w - pa.w;
    var f = 0.0;
    if span > 0.0 {
        f = clamp((s - pa.w) / span, 0.0, 1.0);
    }
    var position = pa.xyz + (pb.xyz - pa.xyz) * f;
    var tangent = ta.xyz + (tb.xyz - ta.xyz) * f;
    var turn = ta.w + (tb.w - ta.w) * f;
    if length(tangent) < 1e-6 {
        tangent = pb.xyz - pa.xyz;
        if length(tangent) < 1e-6 {
            tangent = vec3<f32>(0.0, 0.0, -1.0);
        }
    }
    let forward = normalize(tangent) * way;
    turn = turn * way;
    var right = cross(forward, vec3<f32>(0.0, 1.0, 0.0));
    if length(right) < 1e-6 {
        right = vec3<f32>(1.0, 0.0, 0.0);
    }
    right = normalize(right);
    var up = cross(right, forward);
    position = position + right * lane;
    if bob_height != 0.0 {
        let cycle = bob_rate * time + phase;
        position = position + up * (bob_height * sin(6.2831855 * (cycle - floor(cycle))));
    }
    if bank != 0.0 {
        let lean = atan(bank * speed * speed * turn / 9.81);
        let sine = sin(lean);
        let cosine = cos(lean);
        let r = right * cosine + up * sine;
        up = up * cosine - right * sine;
        right = r;
    }
    return Placed(right, up, -forward, position);
}

var<workgroup> lows: array<vec3<f32>, 64>;
var<workgroup> highs: array<vec3<f32>, 64>;

@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let cell = group.x + group.y * params.row;
    if cell >= params.cells {
        return;
    }
    let base = params.block + 1u + params.count * params.stride + cell * 2u;
    let cell_lo = data[base];
    let cell_hi = data[base + 1u];
    let start = bitcast<u32>(cell_lo.w);
    let n = bitcast<u32>(cell_hi.w);
    var lo = vec3<f32>(1e30);
    var hi = vec3<f32>(-1e30);
    for (var k = lane; k < n; k += 64u) {
        let i = start + k;
        let m0 = motion[2u * i];
        let m1 = motion[2u * i + 1u];
        let now = place(m0, m1, params.time);
        let before = place(m0, m1, params.past);
        let r = params.block + 1u + i * params.stride;
        // The w components carry the instance's own data: kept.
        data[r] = vec4<f32>(now.x, data[r].w);
        data[r + 1u] = vec4<f32>(now.y, data[r + 1u].w);
        data[r + 2u] = vec4<f32>(now.z, data[r + 2u].w);
        data[r + 3u] = vec4<f32>(now.w, data[r + 3u].w);
        let c = params.center.xyz;
        let center = now.x * c.x + now.y * c.y + now.z * c.z + now.w;
        data[r + 5u] = vec4<f32>(center, params.radius);
        let p = r + 6u + params.custom;
        data[p] = vec4<f32>(before.x, before.w.x);
        data[p + 1u] = vec4<f32>(before.y, before.w.y);
        data[p + 2u] = vec4<f32>(before.z, before.w.z);
        lo = min(lo, center - vec3<f32>(params.radius));
        hi = max(hi, center + vec3<f32>(params.radius));
    }
    lows[lane] = lo;
    highs[lane] = hi;
    workgroupBarrier();
    for (var step = 32u; step > 0u; step = step >> 1u) {
        if lane < step {
            lows[lane] = min(lows[lane], lows[lane + step]);
            highs[lane] = max(highs[lane], highs[lane + step]);
        }
        workgroupBarrier();
    }
    if lane == 0u {
        data[base] = vec4<f32>(lows[0], cell_lo.w);
        data[base + 1u] = vec4<f32>(highs[0], cell_hi.w);
    }
}
