// The sky kit's sky shader (see `SkyKit`): the physical atmosphere, the
// sun's disk, the moon, the stars and the flat cloud layer, as the `sky`
// function of a sky shader. Composed after the sky helpers
// (sky.wgsl) and the cloud model (sky_kit_common.wgsl); it reads
// `frame.sky_kit` (see `SkyKit::frame_params`).
//
// The sky texture (fog, reflections, ambient light) gets the atmosphere,
// the moon's glow and the flat clouds. The background adds the sharp
// parts: the sun's and moon's disks and the stars; its clouds are the flat
// layer, or come from the cloud passes drawn over it (`frame.sky_kit[5].x`).

// The moon's light reaching the clouds and the ground when it is up.
fn kit_moonlight() -> vec3<f32> {
    let k = frame.sky_kit;
    let up = smoothstep(-0.02, 0.1, k[0].y);
    return ponko_moon_tint * 0.04 * ponko_moon_lit(k[0].w) * k[3].w * up;
}

// The light the clouds are lit by and where it comes from: the sun while it
// is near or above the horizon, the moon at night.
fn kit_key_light(at_height: f32) -> vec4<f32> {
    let k = frame.sky_kit;
    let sun = ponko_sky_sun_dir();
    let night = smoothstep(-0.04, -0.12, sun.y);
    // The sun's light at the clouds, through the air above them.
    let origin = vec3<f32>(0.0, GROUND + max(at_height, 0.0) / 1000.0, 0.0);
    let sunlight = transmittance(origin, sun) * ponko_sky_sun_light() * (1.0 - night);
    let light = sunlight + kit_moonlight() * night;
    // The direction goes in w's sign: positive the sun, negative the moon.
    return vec4<f32>(light, select(1.0, -1.0, night > 0.5));
}

fn kit_key_dir(key: vec4<f32>) -> vec3<f32> {
    return select(frame.sky_kit[0].xyz, ponko_sky_sun_dir(), key.w > 0.0);
}

// Light from the sky around the clouds (the ambient light).
fn kit_cloud_ambient() -> vec3<f32> {
    // As the sky is, not as strong as it lights the ground (`frame.sky.w`).
    return max(frame.sky.rgb / max(frame.sky.w, 1e-3), frame.night.rgb) + kit_moonlight() * 0.5;
}

// The stars, turning around the sky's pole with the time of day, with a
// faint band of the galaxy, in the background only.
fn kit_stars(dir: vec3<f32>) -> vec3<f32> {
    let k = frame.sky_kit;
    let dark = smoothstep(0.02, -0.12, ponko_sky_sun_dir().y) * k[5].z;
    if dark <= 0.0 || dir.y < -0.05 || !drawing_background() {
        return vec3<f32>(0.0);
    }
    // Into the stars' own frame: turned back by the sun's hour angle around
    // the pole (30 degrees up toward +Z, as `Sky::sun_direction_at`).
    let pole = vec3<f32>(0.0, 0.5, 0.8660254);
    let a = -k[3].y;
    let d = dir * cos(a) + cross(pole, dir) * sin(a) + pole * dot(pole, dir) * (1.0 - cos(a));
    var light = vec3<f32>(0.0);
    // Two layers of cells: a few bright stars, many faint ones.
    for (var layer = 0; layer < 2; layer++) {
        let scale = select(160.0, 380.0, layer == 1);
        let p = d * scale;
        let cell = floor(p);
        let h = kit_hash3(cell + f32(layer) * 91.7);
        let threshold = select(0.985, 0.97, layer == 1);
        if h > threshold {
            let jitter = vec3<f32>(kit_hash3(cell + 3.1), kit_hash3(cell + 7.7), kit_hash3(cell + 11.3)) - 0.5;
            let center = cell + 0.5 + jitter * 0.6;
            let size = select(0.32, 0.4, layer == 1);
            let glow = smoothstep(size, 0.0, length(p - center));
            let strength = pow((h - threshold) / (1.0 - threshold), 2.5) * select(5.0, 1.6, layer == 1);
            let tint = mix(vec3<f32>(0.75, 0.82, 1.0), vec3<f32>(1.0, 0.86, 0.7), fract(h * 731.0));
            let twinkle = 0.8 + 0.2 * sin(frame.time.x * (1.5 + h * 30.0) + h * 1000.0);
            light += tint * glow * strength * twinkle;
        }
    }
    // The galaxy: a soft, uneven band across the sky.
    let band = dot(d, normalize(vec3<f32>(0.35, 0.82, -0.45)));
    let clouds = kit_noise2(vec2<f32>(atan2(d.z, d.x), band) * vec2<f32>(6.0, 18.0)) * 0.7 + 0.3;
    light += vec3<f32>(0.6, 0.65, 0.8) * 0.012 * exp(-band * band / 0.02) * clouds;
    return light * dark * smoothstep(-0.05, 0.12, dir.y);
}

// The sun's disk (the background only: the engine leaves it to the kit so
// the clouds can cover it).
fn kit_sun(dir: vec3<f32>) -> vec3<f32> {
    return select(vec3<f32>(0.0), ponko_sun_disk(dir), drawing_background());
}

// How much an overcast layer shades the air under it from the sun, 0
// (broken clouds: none) to most of it (a closed, dense layer).
fn kit_overcast() -> f32 {
    let k = frame.sky_kit;
    return smoothstep(0.6, 1.0, k[1].x) * clamp(k[2].z, 0.0, 1.0) * 0.7;
}

// The light of the air alone in direction `dir`: the atmosphere and the
// night's glow. Under an overcast it is shaded, and grey as the clouds that
// light it: a strip of blue under them would look like a hole.
fn kit_air(dir: vec3<f32>) -> vec3<f32> {
    let grey = kit_overcast();
    let light = ponko_air_and_land(dir, ponko_sky_sun_dir(), ponko_sky_sun_light(), 1.0 - grey * 0.7);
    if dir.y < -0.02 { return light; }
    return mix(light, vec3<f32>(dot(light, vec3<f32>(0.2126, 0.7152, 0.0722))), grey);
}

fn sky(dir: vec3<f32>) -> vec3<f32> {
    let k = frame.sky_kit;
    // The sky texture marches the air (256 x 128 directions); the
    // background reads that march back from its own lookup.
    var light: vec3<f32>;
    if drawing_background() {
        light = ponko_kit_air_lookup(dir);
    } else {
        light = kit_air(dir);
    }
    let moon = ponko_moon(dir, drawing_background());
    light += kit_stars(dir) * (1.0 - moon.a) + moon.rgb + kit_sun(dir);
    // The flat clouds: in the sky texture always, in the background unless
    // the cloud passes draw them there.
    if !(drawing_background() && k[5].x > 0.5) {
        let layer = kit_layer(k);
        let key = kit_key_light(layer.base + layer.thickness * 0.5);
        let clouds = kit_flat_clouds(frame.camera.xyz, dir, layer, kit_key_dir(key), key.rgb, kit_cloud_ambient(), drawing_background());
        light = light * clouds.a + clouds.rgb;
    }
    return light;
}
