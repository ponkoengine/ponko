// Water for a flat model: waves, two colors by the depth, foam at the shore.
// The model needs to be cut into many squares for its waves to be round.

/// The color where it is shallow.
var<private> shallow: vec3f = vec3f(0.36, 0.80, 0.78); // value color
/// The color where it is deep.
var<private> deep: vec3f = vec3f(0.05, 0.24, 0.42); // value color
/// How many metres down it is until one sees only the deep color.
var<private> depth: f32 = 3.0; // value 0.2 to 20
/// How high the waves are, in metres.
var<private> wave_height: f32 = 0.06; // value 0 to 1
/// How fast they go.
var<private> speed: f32 = 1.0; // value 0 to 4
/// How wide the foam at the shore is, in metres.
var<private> foam_width: f32 = 0.35; // value 0 to 2

// How high the water is at a place.
fn wave(at: vec2f, time: f32) -> f32 {
    let long = sin(at.x * 0.9 + time) + sin(at.y * 1.3 - time * 0.8);
    let short = sin((at.x + at.y) * 2.6 + time * 1.7);
    return (long * 0.4 + short * 0.2) * wave_height;
}

fn vertex(value: Vertex) -> Vertex {
    var v = value;
    v.position.y += wave(v.position.xz, frame.time.x * speed);
    return v;
}

fn surface(value: Surface) -> Surface {
    var s = value;
    let time = frame.time.x * speed;

    // Small ripples turn the surface a little, so that the light plays on it.
    let at = s.world.xz;
    let step = 0.05;
    let ripple = noise2(at * 3.0 + time * 0.6) + noise2(at * 5.0 - time * 0.4);
    let ripple_x = noise2((at + vec2f(step, 0.0)) * 3.0 + time * 0.6) + noise2((at + vec2f(step, 0.0)) * 5.0 - time * 0.4);
    let ripple_z = noise2((at + vec2f(0.0, step)) * 3.0 + time * 0.6) + noise2((at + vec2f(0.0, step)) * 5.0 - time * 0.4);
    s.normal = normalize(s.normal + vec3f(ripple - ripple_x, 0.0, ripple - ripple_z) * 0.5);

    // How far down the ground is below this point.
    let ground = scene_position(s.screen);
    let down = max(s.world.y - ground.y, 0.0);
    let deeper = 1.0 - exp(-down / depth * 2.0);

    // Foam in lines that come in where it is nearly dry.
    let edge = 1.0 - clamp(down / max(foam_width, 0.001), 0.0, 1.0);
    let lines = noise2(at * 6.0 + time * 0.5) * 0.6 + 0.4;
    let foam = smoothstep(0.45, 0.6, edge * lines + edge * edge * 0.4);

    s.albedo = mix(mix(shallow, deep, deeper), vec3f(1.0), foam);
    s.alpha = clamp(mix(0.55, 0.95, deeper) + foam, 0.0, 1.0);
    s.roughness = mix(0.08, 0.7, foam);
    s.metallic = 0.0;
    return s;
}
