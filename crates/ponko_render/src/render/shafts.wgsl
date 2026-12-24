// The light shafts' own pass (`LightShaftMode::Half` and `Quarter`), after
// the mesh prelude: one ray per block of SHAFT_SCALE x SHAFT_SCALE pixels,
// marched through the sun's shadow map from the camera to the farthest
// surface in the block (the shadows' reach at most). It keeps how much of
// the sunlight the fog scatters toward the camera is in sun, summed from
// the camera to seven points along the ray, and how far the ray goes: a
// surface anywhere along it (a solid one, or a see-through layer in front
// of it) reads the sum at its own distance (`ponko_light_shaft_read` in
// mesh_main.wgsl). Steps and points are closer together near the camera,
// where the see-through layers are (at (k/7)^2 of the ray for point k).
//
// Out: four u32, eight halves: the sums at points 1 to 7, then the ray's
// length (world units, at most 60000; the sky's is that).

@group(1) @binding(0) var shaft_depth: texture_depth_multisampled_2d;

const SHAFT_SCALE: i32 = 2;
// Steps of the march, four per point kept.
const SHAFT_PASS_STEPS: i32 = 28;
const SHAFT_POINTS: i32 = 7;
const SHAFT_SKY: f32 = 60000.0;

struct ShaftVertex {
    @builtin(position) at: vec4<f32>,
};

@vertex
fn vs_shafts(@builtin(vertex_index) i: u32) -> ShaftVertex {
    var out: ShaftVertex;
    out.at = vec4<f32>(vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0, 0.0, 1.0);
    return out;
}

@fragment
fn fs_shafts(in: ShaftVertex) -> @location(0) vec4<u32> {
    let block = vec2<i32>(in.at.xy);
    let size = vec2<i32>(textureDimensions(shaft_depth));
    // The farthest surface in the block (reverse-Z: the least depth), and
    // the pixel it is in: its ray passes nothing nearer, where the ray
    // through the block's center may run through a thin object in front.
    var z = 2.0;
    var far = block * SHAFT_SCALE;
    for (var y = 0; y < SHAFT_SCALE; y++) {
        for (var x = 0; x < SHAFT_SCALE; x++) {
            let p = min(block * SHAFT_SCALE + vec2<i32>(x, y), size - 1);
            let d = textureLoad(shaft_depth, p, 0);
            if d < z {
                z = d;
                far = p;
            }
        }
    }
    let uv = (vec2<f32>(far) + 0.5) / vec2<f32>(size);
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let near_h = frame.inv_view_proj * vec4<f32>(ndc, 1.0, 1.0);
    let dir = normalize(near_h.xyz / near_h.w - frame.camera.xyz);
    var span = SHAFT_SKY;
    if z > 0.000001 {
        let h = frame.inv_view_proj * vec4<f32>(ndc, z, 1.0);
        span = min(length(h.xyz / h.w - frame.camera.xyz), SHAFT_SKY);
    }
    let reach = min(span, frame.shadow.w);
    let count = i32(frame.shadow.x);
    // A different offset each block, and each frame while the frame is
    // jittered (temporal antialiasing, the temporal upscalers average it
    // away); without that, the same each frame, so a still picture holds.
    let jittered = frame.jitter.x != 0.0 || frame.jitter.y != 0.0;
    let turn = select(0.0, f32(u32(frame.time.x * 60.0) % 64u), jittered);
    let noise = fract(52.9829189 * fract(dot(vec2<f32>(block) + 5.588238 * turn, vec2<f32>(0.06711056, 0.00583715))));
    // The cascades are orthographic: shadow map coordinates move linearly
    // along the ray (see `fog_in_sun`).
    let end = frame.camera.xyz + dir * reach;
    var start_at: array<vec3<f32>, 4>;
    var along: array<vec3<f32>, 4>;
    for (var c = 0; c < count; c++) {
        let a = (frame.sun_view_proj[c] * vec4<f32>(frame.camera.xyz, 1.0)).xyz;
        start_at[c] = a;
        along[c] = (frame.sun_view_proj[c] * vec4<f32>(end, 1.0)).xyz - a;
    }
    var through = 1.0;
    var lit = 0.0;
    var kept: array<f32, 7>;
    for (var i = 0; i < SHAFT_PASS_STEPS; i++) {
        // Step i stands for the ray from (i/n)^2 to ((i+1)/n)^2 of it.
        let n = f32(SHAFT_PASS_STEPS);
        let f = (f32(i) + noise) * (f32(i) + noise) / (n * n);
        let dt = reach * f32(2 * i + 1) / (n * n);
        let p = frame.camera.xyz + (end - frame.camera.xyz) * f;
        let thick = frame.fog.x * exp(min(-(p.y - frame.fog.y) * frame.fog.z, 20.0)) * dt;
        let scattered = through * (1.0 - exp(-thick));
        through *= exp(-thick);
        var sun = 1.0;
        for (var c = 0; c < count; c++) {
            let at = start_at[c] + along[c] * f;
            if max(abs(at.x), abs(at.y)) < 1.0 && at.z <= 1.0 {
                sun = textureSampleCompareLevel(shadow_map, shadow_sampler, vec2<f32>(at.x * 0.5 + 0.5, 0.5 - at.y * 0.5), c, at.z);
                break;
            }
        }
        lit += scattered * sun;
        if (i + 1) % (SHAFT_PASS_STEPS / SHAFT_POINTS) == 0 {
            kept[(i + 1) / (SHAFT_PASS_STEPS / SHAFT_POINTS) - 1] = lit;
        }
    }
    return vec4<u32>(
        pack2x16float(vec2<f32>(kept[0], kept[1])),
        pack2x16float(vec2<f32>(kept[2], kept[3])),
        pack2x16float(vec2<f32>(kept[4], kept[5])),
        pack2x16float(vec2<f32>(kept[6], span)),
    );
}
