// The air around a planet (`PlanetAtmosphere`), drawn on a sphere at its top.
// Each pixel follows its ray through the air to what is behind it, adds the
// sunlight the air scatters on the way and dims what is behind. The
// material's values:
// custom[0]: the air's colour (linear), its brightness
// custom[1]: the ground's radius, how much air is overhead (`thickness`), the
// radius of the air's top

const AIR_STEPS: i32 = 12;
// The air thins out by e this many times from the ground to its top.
const AIR_FALLOFFS: f32 = 6.0;

// From within the air (or so close over it that the near plane would cut it
// open) the sphere is drawn around the camera instead, so that it covers the
// screen: its far side would be behind the planet. `uv1.x` is 1 then. It
// passes just outside the near plane's corners, before any ground.
fn vertex(v: Vertex) -> Vertex {
    var out = v;
    let from_center = v.position - v.origin;
    let corner = frame.inv_view_proj * vec4<f32>(1.0, 1.0, 1.0, 1.0);
    let reach = 1.02 * distance(corner.xyz / corner.w, frame.camera.xyz);
    out.uv1 = vec2<f32>(0.0);
    if distance(frame.camera.xyz, v.origin) < length(from_center) + reach {
        out.uv1.x = 1.0;
        out.position = frame.camera.xyz + normalize(from_center) * reach;
    }
    return out;
}

// The sunlight that reaches air where `up` is up, `density` as thick as at
// the ground: none in the planet's shadow, and red where it comes through
// much air, low over the horizon.
fn air_sunlight(up: vec3<f32>, density: f32, overhead: vec3<f32>) -> vec3<f32> {
    let height = dot(up, frame.sun_dir.xyz);
    let through = min(1.0 / max(height + 0.12, 0.03), 30.0);
    return exp(-overhead * density * through) * smoothstep(-0.1, 0.08, height);
}

fn surface(s: Surface) -> Surface {
    var out = s;
    out.unlit = true;
    out.albedo = vec3<f32>(0.0);
    out.emissive = vec3<f32>(0.0);
    out.alpha = 0.0;

    let from_center = frame.camera.xyz - s.origin;
    let away = length(from_center);
    let dir = -s.view;
    let ground = material.custom[1].x;
    let top = material.custom[1].z;
    // Seen from outside, the far side of the sphere is drawn too: once is enough.
    if s.uv1.x < 0.5 && dot(s.world - s.origin, s.view) <= 0.0 {
        return out;
    }
    // Where the ray is nearest the planet's centre, and where it is in the air.
    let nearest = -dot(from_center, dir);
    let passes = max(away * away - nearest * nearest, 0.0);
    let half = sqrt(max(top * top - passes, 0.0));
    let enter = max(nearest - half, 0.0);
    var leave = nearest + half;
    if passes < ground * ground && nearest > 0.0 {
        let hit = nearest - sqrt(ground * ground - passes);
        if hit > 0.0 { leave = min(leave, hit); }
    }
    leave = min(leave, scene_distance(s.screen));
    if leave <= enter {
        return out;
    }

    let depth = (top - ground) / AIR_FALLOFFS;
    // How much light air overhead takes, a colour each: what it scatters.
    let overhead = material.custom[0].rgb * material.custom[1].y;
    let step = (leave - enter) / f32(AIR_STEPS);
    var optical = 0.0;
    var light = vec3<f32>(0.0);
    for (var i = 0; i < AIR_STEPS; i++) {
        let at = from_center + dir * (enter + step * (f32(i) + 0.5));
        let radius = length(at);
        let density = exp(-max(radius - ground, 0.0) / depth);
        let air = density * step / depth;
        let seen = exp(-overhead * (optical + air * 0.5));
        light += seen * overhead * air * air_sunlight(at / radius, density, overhead);
        optical += air;
    }
    let mu = dot(dir, frame.sun_dir.xyz);
    light *= frame.sun_color.rgb * material.custom[0].w * 0.75 * (1.0 + mu * mu);
    out.alpha = 1.0 - dot(exp(-overhead * optical), vec3<f32>(1.0 / 3.0));
    out.emissive = light / max(out.alpha, 1e-5);
    return out;
}
