//@@ponko-mesh-prelude@@

// The sky: a physical atmosphere (Rayleigh and Mie scattering, ozone),
// single scattering, as in sky.rs. Each frame `fs_lut` works it out into
// the sky texture (every direction around the camera); `fs_sky` draws it
// behind everything, with the sun and the stars. Built after mesh.wgsl's
// prelude, for `frame` and the sky texture.

// In kilometers.
const GROUND: f32 = 6360.0;
const TOP: f32 = 6460.0;
const RAYLEIGH: vec3<f32> = vec3<f32>(5.802e-3, 13.558e-3, 33.1e-3);
const RAYLEIGH_HEIGHT: f32 = 8.0;
const MIE_SCATTER: f32 = 3.996e-3;
const MIE_EXTINCTION: f32 = 4.44e-3;
const MIE_HEIGHT: f32 = 1.2;
const OZONE: vec3<f32> = vec3<f32>(0.650e-3, 1.881e-3, 0.085e-3);
// Light scattered more than once, which the model leaves out (SKY_GAIN in sky.rs).
const SKY_GAIN: f32 = 4.0;

struct FullScreen {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// One triangle over the whole screen, at the far plane.
@vertex
fn vs_far(@builtin(vertex_index) i: u32) -> FullScreen {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: FullScreen;
    // Depth 0: the far plane of the reverse-Z scene depth.
    out.clip = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}

fn extinction(h: f32) -> vec3<f32> {
    let haze = frame.atmosphere.y;
    let rayleigh = RAYLEIGH * exp(-h / RAYLEIGH_HEIGHT);
    let mie = MIE_EXTINCTION * haze * exp(-h / MIE_HEIGHT);
    let ozone = OZONE * max(1.0 - abs(h - 25.0) / 15.0, 0.0);
    return rayleigh + vec3<f32>(mie) + ozone;
}

fn exit_distance(origin: vec3<f32>, dir: vec3<f32>, radius: f32) -> f32 {
    let b = dot(origin, dir);
    let c = dot(origin, origin) - radius * radius;
    return -b + sqrt(max(b * b - c, 0.0));
}

fn hits_ground(origin: vec3<f32>, dir: vec3<f32>) -> bool {
    let b = dot(origin, dir);
    let c = dot(origin, origin) - GROUND * GROUND;
    return b < 0.0 && b * b - c >= 0.0;
}

// The share of sunlight reaching `origin` from `sun`.
fn transmittance(origin: vec3<f32>, sun: vec3<f32>) -> vec3<f32> {
    if hits_ground(origin, sun) {
        return vec3<f32>(0.0);
    }
    let steps = 8;
    let step = exit_distance(origin, sun, TOP) / f32(steps);
    var depth = vec3<f32>(0.0);
    for (var i = 0; i < steps; i++) {
        let p = origin + sun * (step * (f32(i) + 0.5));
        depth += extinction(length(p) - GROUND) * step;
    }
    return exp(-depth);
}

// The share of light that got through the air `scattered` last looked through.
var<private> ponko_air_left: vec3<f32>;

// Sky light from `dir` for a sun of brightness 1 towards `sun`: the air
// alone, up to the ground where `dir` hits it.
fn scattered(dir: vec3<f32>, sun: vec3<f32>) -> vec3<f32> {
    let haze = frame.atmosphere.y;
    let origin = vec3<f32>(0.0, GROUND + max(frame.sky_light.w, 0.002), 0.0);
    var span = exit_distance(origin, dir, TOP);
    if hits_ground(origin, dir) {
        let b = dot(origin, dir);
        span = -b - sqrt(max(b * b - dot(origin, origin) + GROUND * GROUND, 0.0));
    }
    let steps = 24;
    let step = span / f32(steps);
    let mu = dot(dir, sun);
    let rayleigh_phase = 3.0 / (16.0 * PI) * (1.0 + mu * mu);
    let g = 0.8;
    let mie_phase = 3.0 / (8.0 * PI) * ((1.0 - g * g) * (1.0 + mu * mu))
        / ((2.0 + g * g) * pow(1.0 + g * g - 2.0 * g * mu, 1.5));
    var depth = vec3<f32>(0.0);
    var light = vec3<f32>(0.0);
    for (var i = 0; i < steps; i++) {
        let p = origin + dir * (step * (f32(i) + 0.5));
        let h = length(p) - GROUND;
        let ext = extinction(h);
        depth += ext * step * 0.5;
        let scatter = RAYLEIGH * exp(-h / RAYLEIGH_HEIGHT) * rayleigh_phase
            + vec3<f32>(MIE_SCATTER * haze * exp(-h / MIE_HEIGHT) * mie_phase);
        light += scatter * exp(-depth) * transmittance(p, sun) * step;
        depth += ext * step * 0.5;
    }
    ponko_air_left = exp(-depth);
    return light;
}

// What is seen in direction `dir` for a sun of light `sunlight` towards
// `sun`, a share `clear` of it through the clouds: the air with the night's
// glow, and below the horizon the land (`Sky::land_color`), lit as a floor of
// that color in the scene is. The land comes out of the haze of the horizon
// by the angle below it, not by its distance: so there is no edge at any
// height of the camera, and one texture of directions holds it for the
// background, fog and reflections. `SkyTable` in sky.rs does the same.
fn ponko_air_and_land(dir: vec3<f32>, sun: vec3<f32>, sunlight: vec3<f32>, clear: f32) -> vec3<f32> {
    let height = max(frame.sky_light.w, 0.002);
    let round = GROUND / (GROUND + height);
    let horizon = -sqrt(max(1.0 - round * round, 0.0));
    let night = frame.night.rgb * 0.5;
    let light = sunlight * SKY_GAIN * clear;
    let below = horizon - dir.y;
    if below <= 0.0 {
        return scattered(dir, sun) * light + night;
    }
    // The haze over the horizon, the same way round.
    let y = horizon + 0.002;
    let around = dir.xz * sqrt(1.0 - y * y) / max(length(dir.xz), 1e-4);
    let haze = scattered(vec3<f32>(around.x, y, around.y), sun) * light + night;
    let air = scattered(dir, sun) * light;
    let lit = frame.land.rgb * (frame.sun_color.rgb * max(frame.sun_dir.y, 0.0) * clear / PI + frame.sky.rgb);
    // Clear within some degrees (`LAND_CLEARS` in sky.rs). From kilometers
    // up, the real air does it.
    let hazy = exp(-below * 9.0 - height * 0.5);
    return mix(air + lit * ponko_air_left, haze, hazy);
}

// The sky texture: every direction's light.
@fragment
fn fs_lut(in: FullScreen) -> @location(0) vec4<f32> {
    let dir = sky_dir(in.uv);
    return vec4<f32>(ponko_air_and_land(dir, frame.sun_dir.xyz, frame.sky_light.rgb, 1.0), 1.0);
}

// Stars: a few bright points on a grid of directions, fading in as the sun
// goes down.
fn stars(dir: vec3<f32>) -> vec3<f32> {
    let dark = smoothstep(0.05, -0.15, frame.sun_dir.y) * frame.atmosphere.w;
    if dark <= 0.0 || dir.y < 0.0 {
        return vec3<f32>(0.0);
    }
    let p = dir * 300.0;
    let cell = floor(p);
    let h = hash2(cell.xy + cell.z * 17.31);
    if h < 0.996 {
        return vec3<f32>(0.0);
    }
    let center = cell + 0.5 + (vec3<f32>(hash2(cell.yz), hash2(cell.zx), hash2(cell.xy + 3.1)) - 0.5) * 0.6;
    let glow = smoothstep(0.35, 0.0, length(p - center));
    let twinkle = 0.75 + 0.25 * sin(frame.time.x * (2.0 + h * 40.0) + h * 1000.0);
    let tint = mix(vec3<f32>(0.8, 0.85, 1.0), vec3<f32>(1.0, 0.9, 0.75), fract(h * 731.0));
    return tint * glow * twinkle * (h - 0.996) * 1500.0 * dark * smoothstep(0.0, 0.15, dir.y);
}

// Set while a sky shader's `sky` runs for the background, not for the sky
// texture that fog, reflections and the ambient light read.
var<private> sky_background: bool;

// Whether a sky shader's `sky` is drawing the background: details only the
// background needs (sharp stars, the moon's face) can be left out of the
// coarse sky texture.
fn drawing_background() -> bool {
    return sky_background;
}

// The direction from the camera through the far plane at `uv` (depth 0,
// reverse-Z). Kept homogeneous: with an infinite far plane the far point is
// at infinity (w = 0) and `far.xyz` is the direction itself.
fn far_dir(uv: vec2<f32>) -> vec3<f32> {
    let far = frame.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return normalize(far.xyz - frame.camera.xyz * far.w);
}

// The sky behind everything: where nothing was drawn.
@fragment
fn fs_sky(in: FullScreen) -> @location(0) vec4<f32> {
    let dir = far_dir(in.uv);
    return background(dir, sky_radiance(dir));
}

// The background in direction `dir`, where the sky gives `sky_light`: with the
// stars, the sun's disk and the height fog. A reflection probe's views leave
// the disk out, as the sky's own light does: what the sun adds to a surface,
// its highlight included, the sun's light gives it already.
fn background(dir: vec3<f32>, sky_light: vec3<f32>) -> vec4<f32> {
    var light = sky_light;
    let in_probe = frame.gi[0].z > 0.5;
    // The sky kit draws its own sun and stars, behind its clouds.
    if frame.sky_kit[5].y == 0.0 {
        light += stars(dir);
        // The sun's disk, with a soft edge; bright enough for bloom to catch.
        let sun = dot(dir, frame.sun_dir.xyz);
        let edge = 1.0 - frame.atmosphere.z;
        let disk = smoothstep(frame.atmosphere.z - edge * 0.2, frame.atmosphere.z + edge * 0.2, sun);
        light += frame.sun_color.rgb * disk * 40.0 * smoothstep(-0.012, 0.0, dir.y) * select(1.0, 0.0, in_probe);
    }
    // Height fog reaches the sky too, all the way to the horizon. Distance
    // fog doesn't: the sky has no distance. Below the horizon the land has
    // one: that of a plain at the height the fog lies at.
    let land = dir.y < 0.0;
    var reach = 20000.0;
    if land {
        reach = min(max(frame.camera.y - frame.fog.y, 1.5) / -dir.y, reach);
    }
    // Alpha 0 in a reflection probe's views: there the light it gives is not
    // quite what it looks like (see `soft_sky` in environment.wgsl).
    let alpha = select(1.0, 0.0, in_probe);
    return vec4<f32>(fog_along(light, frame.camera.xyz + dir * reach, land), alpha);
}

// ---- the game's sky shader ----
//@@ponko-game@@
// ---- the engine's entry points ----
// The entry points of a game's sky shader (see `SkyShader`): composed after
// mesh.wgsl's prelude, sky.wgsl and the game's `sky` function.

// The sky texture: every direction's light, from the game's sky.
@fragment
fn fs_lut_shader(in: FullScreen) -> @location(0) vec4<f32> {
    return vec4<f32>(max(sky(sky_dir(in.uv)), vec3<f32>(0.0)), 1.0);
}

// The background: the game's sky at every pixel, sharper than the texture.
@fragment
fn fs_sky_shader(in: FullScreen) -> @location(0) vec4<f32> {
    let dir = far_dir(in.uv);
    sky_background = true;
    return background(dir, max(sky(dir), vec3<f32>(0.0)));
}
