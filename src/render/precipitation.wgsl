// Rain and snow round the camera (`SceneSettings::precipitation`), after
// the mesh prelude (the frame at group 0: the sun, its shadows, the sky's
// light and the fog). One instanced draw of quads; the vertex shader places
// each particle in a field of particles fixed to the world, repeating every
// `volume.w` metres, and draws the copy in the box round the camera. Every
// position here is relative to the camera (`precip.view_proj` sees from
// it), and the CPU has wrapped everything to the box, so the numbers stay
// small wherever the camera is.

// One layer: a field of particles repeating every `volume.w` metres, drawn
// in the box of that side round `center` (the drops round the camera, or
// the distant layer a high camera sees below it).
struct PrecipLayer {
    // xyz: the box centre's place in the field's repeating box; w: the box's side.
    volume: vec4<f32>,
    // xyz: the box's centre less the camera; w: particles to draw (fraction: the last fades).
    center: vec4<f32>,
    // Each speed class's travel, wrapped to the box (xyz), and its speed (w).
    offsets: array<vec4<f32>, 4>,
    // x: width, y: length, z: sway, w: opacity.
    shape: vec4<f32>,
    // x, y: particles nearer the camera than x don't show, coming in by y;
    // z: 1 for snow (round flakes), 0 for rain (streaks); w: 1 to thin out
    // towards the box's sides only (the ground and the top end the distant
    // layer above and below).
    fade: vec4<f32>,
}

struct Precip {
    // Clip space from the camera's own position (no translation).
    view_proj: mat4x4<f32>,
    // xyz: the field's velocity at speed 1 (m/s); w: the first instance of the distant layer.
    velocity: vec4<f32>,
    // Linear colour and opacity.
    color: vec4<f32>,
    // x: the ceiling's height above the camera; y: the sway's clock (s);
    // z: a pixel's size at a distance of 1 (m); w: 1 with a cover grid.
    params: vec4<f32>,
    // The cover grid: x, z of its corner less the camera's; 1 / cell; its base less the camera's height.
    cover: vec4<f32>,
    // xyz: the camera's right; w: the grid's columns.
    right: vec4<f32>,
    // xyz: the camera's up; w: the grid's rows.
    up: vec4<f32>,
    // The drops round the camera, then the distant layer.
    layers: array<PrecipLayer, 2>,
}
@group(1) @binding(0) var<uniform> precip: Precip;
// The cover grid's heights (a 1 x 1 stand-in without one).
@group(1) @binding(1) var precip_cover: texture_2d<f32>;

struct PrecipOut {
    @builtin(position) position: vec4<f32>,
    // Across and along the particle, -1 to 1.
    @location(0) uv: vec2<f32>,
    // Lit and fogged colour, premultiplied by nothing; a: opacity.
    @location(1) color: vec4<f32>,
}

fn precip_pcg(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

// Three numbers in 0..1 for particle `i` (as `precipitation.rs`'s `hash3`).
fn precip_hash3(i: u32) -> vec3<f32> {
    let scale = 1.0 / 16777216.0;
    return vec3<f32>(
        f32(precip_pcg(i ^ 0x9e3779b9u) >> 8u),
        f32(precip_pcg(i ^ 0x85ebca6bu) >> 8u),
        f32(precip_pcg(i ^ 0xc2b2ae35u) >> 8u),
    ) * scale;
}

// How much of the sun reaches `world` (the frame's coordinates): the
// sharpest shadow cascade that holds it, one lookup, and the sky kit's
// cloud shadows.
fn precip_sun(world: vec3<f32>) -> f32 {
    var sun = 1.0;
    let count = i32(frame.shadow.x);
    if count > 0 && frame.camera.w != 0.0 {
        for (var c = 0; c < count; c++) {
            let ndc = (frame.sun_view_proj[c] * vec4<f32>(world, 1.0)).xyz;
            if max(abs(ndc.x), abs(ndc.y)) < 1.0 && ndc.z <= 1.0 {
                sun = textureSampleCompareLevel(shadow_map, shadow_sampler, vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5), c, ndc.z);
                break;
            }
        }
        sun = mix(1.0, sun, frame.sun_color.w);
    }
    return sun * cloud_light(world);
}

// Whether the cover grid holds something above `rel` (relative to the camera).
fn precip_covered(rel: vec3<f32>) -> bool {
    if precip.params.w <= 0.0 {
        return false;
    }
    let cell = floor((rel.xz - precip.cover.xy) * precip.cover.z);
    let size = vec2<f32>(precip.right.w, precip.up.w);
    if any(cell < vec2<f32>(0.0)) || any(cell >= size) {
        return false;
    }
    let height = textureLoad(precip_cover, vec2<i32>(cell), 0).r + precip.cover.w;
    return rel.y < height;
}

@vertex fn vs_precipitation(@builtin(vertex_index) vertex: u32, @builtin(instance_index) instance: u32) -> PrecipOut {
    var out: PrecipOut;
    // Off screen: nothing drawn (a particle that doesn't show).
    out.position = vec4<f32>(0.0, 0.0, -2.0, 1.0);
    out.uv = vec2<f32>(0.0);
    out.color = vec4<f32>(0.0);
    // The near layer's instances first, then the distant layer's, whose
    // particles are others (another hash), not the near ones scaled up.
    let split = u32(precip.velocity.w);
    let distant = instance >= split;
    let layer = precip.layers[select(0u, 1u, distant)];
    let i = select(instance, instance - split, distant);
    let side = layer.volume.w;
    let half = side * 0.5;
    let speed_class = i % 4u;
    let h = precip_hash3(select(i, i ^ 0x2545f491u, distant));
    // The particle's place in the field, then its copy in the box.
    let p = h * side + layer.offsets[speed_class].xyz;
    let t = (p - layer.volume.xyz) / side + 0.5;
    let in_box = fract(t) * side - half;
    var rel = in_box + layer.center.xyz;
    let snow = layer.fade.z > 0.5;
    let k = layer.offsets[speed_class].w;
    let g = precip_hash3(i + 0x68e31da4u);
    if layer.shape.z > 0.0 {
        // Sway: whole numbers of turns in the clock's 64 s period.
        let turn = 6.2831853 / 64.0;
        let a = (24.0 + floor(g.x * 24.0)) * turn * precip.params.y + g.y * 6.2831853;
        let b = (18.0 + floor(g.z * 24.0)) * turn * precip.params.y + g.x * 6.2831853;
        rel += vec3<f32>(sin(a), 0.0, cos(b)) * layer.shape.z;
    }
    let dist = length(rel);
    // How much of it shows: the last particle fades in with the intensity,
    // and particles thin out towards the box's edge and near the eye.
    var alpha = clamp(layer.center.w - f32(i), 0.0, 1.0);
    let from_middle = select(length(in_box), length(in_box.xz), layer.fade.w > 0.5);
    alpha *= 1.0 - smoothstep(0.7, 1.0, from_middle / half);
    alpha *= smoothstep(layer.fade.x, layer.fade.y, dist);
    if alpha <= 0.0 || rel.y > precip.params.x || precip_covered(rel) {
        return out;
    }
    let world = frame.camera.xyz + rel;
    // Where the map has less, fewer fall: each particle fades out at its
    // own amount, so the rain thins smoothly across a front.
    let amount = ponko_weather_amount(world.xz);
    alpha *= clamp((amount * 1.125 - g.y) * 8.0, 0.0, 1.0);
    if alpha <= 0.0 {
        return out;
    }
    // At least a pixel wide, fainter for it, so distant ones don't shimmer.
    let pixel = max(dist, 0.05) * precip.params.z;
    let width = max(layer.shape.x, pixel);
    alpha *= layer.shape.x / width;
    let corners = array<vec2<f32>, 6>(vec2(-1.0, -1.0), vec2(1.0, -1.0), vec2(-1.0, 1.0), vec2(-1.0, 1.0), vec2(1.0, -1.0), vec2(1.0, 1.0));
    let c = corners[vertex];
    let to_eye = -rel / max(dist, 1e-4);
    var across = precip.right.xyz;
    var along = precip.up.xyz;
    var length_half = width * 0.5;
    if !snow {
        // A streak along its motion, turned to face the eye about it.
        let velocity = precip.velocity.xyz * k;
        let axis = velocity / max(length(velocity), 1e-4);
        let s = cross(axis, to_eye);
        if dot(s, s) > 1e-6 {
            across = normalize(s);
            along = axis;
            length_half = max(layer.shape.y, width) * 0.5;
            // Seen end on, a streak is short: as long as it looks.
            length_half = max(length_half * length(s), width * 0.5);
        }
    }
    let corner = rel + across * (c.x * width * 0.5) + along * (c.y * length_half);
    out.position = precip.view_proj * vec4<f32>(corner, 1.0);
    out.uv = c;
    // Lit by the sky all round and the sun, then fogged, at its centre.
    let sky = 0.5 * (environment_sample(0.0, vec3<f32>(0.0, 1.0, 0.0), 0.0, true) + environment_sample(0.0, to_eye, 0.0, true));
    let sun = frame.sun_color.rgb * precip_sun(world);
    // Snow scatters the sun every way; a raindrop mostly forward, glinting
    // with the sun behind it.
    let toward_sun = max(dot(-to_eye, frame.sun_dir.xyz), 0.0);
    let scatter = select(0.08 + 0.9 * pow(toward_sun, 8.0), 0.35 + 0.25 * toward_sun, snow) / PI;
    let lit = precip.color.rgb * (sky + sun * scatter);
    // The flag rides on the sign of the opacity: snow's shape in the
    // fragment shader is round.
    let opacity = precip.color.a * layer.shape.w * alpha;
    out.color = vec4<f32>(fog_along(lit, world, true), select(opacity, -opacity, snow));
    return out;
}

@fragment fn fs_precipitation(in: PrecipOut) -> @location(0) vec4<f32> {
    var shape: f32;
    if in.color.a < 0.0 {
        // A soft round flake.
        shape = 1.0 - smoothstep(0.35, 1.0, length(in.uv));
    } else {
        // A streak: soft across, tapering at both ends.
        shape = (1.0 - in.uv.x * in.uv.x) * (1.0 - smoothstep(0.5, 1.0, abs(in.uv.y)));
    }
    let a = abs(in.color.a) * shape;
    return vec4<f32>(in.color.rgb * a, a);
}
