// FSR 3.1 upscaler: robust contrast adaptive sharpening
// (ffx_fsr3upscaler_rcas.h, FsrRcasF of ffx_fsr1.h with FSR_RCAS_DENOISE),
// ported to WGSL as a full-screen pass that writes the frame's output;
// see common.wgsl for the licence and what differs.

@group(0) @binding(1) var history: texture_2d<f32>;

const RCAS_LIMIT: f32 = 0.25 - 1.0 / 16.0;

fn rcas_load(p: vec2<i32>) -> vec3<f32> {
    return textureLoad(history, clamp(p, vec2<i32>(0), upscale_size() - vec2<i32>(1)), 0).rgb;
}

fn min3(a: f32, b: f32, c: f32) -> f32 { return min(a, min(b, c)); }
fn max3(a: f32, b: f32, c: f32) -> f32 { return max(a, max(b, c)); }

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_rcas(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let sp = vec2<i32>(at.xy);
    let e = rcas_load(sp);
    if c.sharpness <= 0.0 {
        return vec4<f32>(e, 1.0);
    }
    //    b
    //  d e f
    //    h
    let b = rcas_load(sp + vec2<i32>(0, -1));
    let d = rcas_load(sp + vec2<i32>(-1, 0));
    let f = rcas_load(sp + vec2<i32>(1, 0));
    let h = rcas_load(sp + vec2<i32>(0, 1));
    // Luma times 2.
    let bl = b.b * 0.5 + (b.r * 0.5 + b.g);
    let dl = d.b * 0.5 + (d.r * 0.5 + d.g);
    let el = e.b * 0.5 + (e.r * 0.5 + e.g);
    let fl = f.b * 0.5 + (f.r * 0.5 + f.g);
    let hl = h.b * 0.5 + (h.r * 0.5 + h.g);
    // Noise detection.
    var nz = 0.25 * bl + 0.25 * dl + 0.25 * fl + 0.25 * hl - el;
    let range = max3(max3(bl, dl, el), fl, hl) - min3(min3(bl, dl, el), fl, hl);
    nz = saturate(abs(nz) / max(range, 1e-8));
    nz = -0.5 * nz + 1.0;
    // Min and max of the ring.
    let mn4 = min(min(b, d), min(f, h));
    let mx4 = max(max(b, d), max(f, h));
    let peak = vec2<f32>(1.0, -4.0);
    let lower_limiter = saturate(el / max(min(min3(bl, dl, fl), hl), 1e-8));
    let hit_min = mn4 / max(4.0 * mx4, vec3<f32>(1e-8)) * lower_limiter;
    let hit_max = (peak.x - mx4) / (4.0 * mn4 + peak.y);
    let lobe_rgb = max(-hit_min, hit_max);
    var lobe = max(-RCAS_LIMIT, min(max3(lobe_rgb.r, lobe_rgb.g, lobe_rgb.b), 0.0)) * c.sharpness;
    lobe *= nz;
    let rcp_l = 1.0 / (4.0 * lobe + 1.0);
    return vec4<f32>((lobe * (b + d + h + f) + e) * rcp_l, 1.0);
}
