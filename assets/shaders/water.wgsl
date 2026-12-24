// A lake: gentle waves move the surface. Looking through it, the bottom is
// bent by the ripples (refraction) and fades into the water's color with
// depth; at grazing angles it reflects the sky (Fresnel).

/// How high the waves are, in metres.
var<private> wave_height: f32 = 0.06; // value 0 to 1
/// How far apart they are, in metres.
var<private> wave_length: f32 = 1.5; // value 0.1 to 20
/// How fast they go.
var<private> speed: f32 = 1.2; // value 0 to 5
/// How murky the water is: 0 is clear to the bottom.
var<private> murk: f32 = 1.2; // value 0 to 5

fn vertex(v: Vertex) -> Vertex {
    var out = v;
    let p = v.position.xz / wave_length;
    let t = frame.time.x * speed;
    out.position.y += (sin(p.x + t) + sin(p.y * 1.3 + t * 0.8)) * wave_height;
    return out;
}

fn surface(s: Surface) -> Surface {
    var out = s;
    // Ripples: the normal follows the waves plus fine noise.
    let p = s.world.xz / wave_length;
    let t = frame.time.x * speed;
    let slope = vec2<f32>(cos(p.x + t), cos(p.y * 1.3 + t * 0.8) * 1.3) * wave_height / wave_length;
    let fine = vec2<f32>(noise2(s.world.xz * 3.0 + t), noise2(s.world.zx * 3.0 - t)) - 0.5;
    out.normal = normalize(vec3<f32>(-slope.x - fine.x * 0.15, 1.0, -slope.y - fine.y * 0.15));

    // How much water the view goes through to reach the bottom.
    let bent = s.screen + out.normal.xz * 25.0;
    let depth = max(scene_distance(bent) - distance(s.world, frame.camera.xyz), 0.0);
    let seen = exp(-depth * murk);
    // At most 1: the cosine can round past it, and `pow` of a negative
    // number isn't a number on some GPUs.
    let fresnel = pow(1.0 - clamp(dot(out.normal, s.view), 0.0, 1.0), 5.0);

    // The bottom shows through as light of its own; the water's color and
    // the sky's reflection are lit as usual.
    out.emissive = scene_color(bent) * seen * (1.0 - fresnel);
    out.albedo = mix(s.albedo * (1.0 - seen), frame.sky.rgb, fresnel);
    out.alpha = 1.0;
    out.roughness = 0.05;
    return out;
}
