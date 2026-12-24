// A flag in the wind: it hangs on its left side and waves to the right.
// The model needs to be cut into many squares to bend.

/// How far it swings, in metres.
var<private> swing: f32 = 0.18; // value 0 to 1
/// How strong the wind is.
var<private> wind: f32 = 1.4; // value 0 to 5
/// How many waves are on it at once.
var<private> waves: f32 = 1.5; // value 0.5 to 6
/// The color of its stripes.
var<private> stripes: vec3f = vec3f(0.86, 0.20, 0.22); // value color

fn at_the_pole(uv: vec2f) -> f32 {
    // Nothing moves at the pole, the free end most.
    return smoothstep(0.0, 1.0, uv.x);
}

fn vertex(value: Vertex) -> Vertex {
    var v = value;
    let along = v.uv.x * waves * 6.283 - frame.time.x * wind * 3.0;
    let free = at_the_pole(v.uv);
    v.position += v.normal * sin(along + v.uv.y * 1.2) * swing * free;
    v.position.y -= free * free * swing * 0.4;
    return v;
}

fn surface(value: Surface) -> Surface {
    var s = value;
    // Light falls on the slopes of the waves.
    let along = s.uv.x * waves * 6.283 - frame.time.x * wind * 3.0;
    let slope = cos(along + s.uv.y * 1.2) * at_the_pole(s.uv) * min(swing * 4.0, 1.0);
    let stripe = step(0.5, fract(s.uv.y * 3.0));
    s.albedo = mix(vec3f(0.95), stripes, stripe) * (0.85 + slope * 0.25);
    s.roughness = 0.9;
    return s;
}
