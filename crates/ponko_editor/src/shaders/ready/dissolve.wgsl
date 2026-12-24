// Something burns away: turn up `gone` in the game, from 0 to 1.

/// How much of it is gone.
var<private> gone: f32 = 0.4; // value 0 to 1
/// How large the pieces are that go.
var<private> pieces: f32 = 5.0; // value 1 to 20
/// How wide the glowing edge is.
var<private> edge: f32 = 0.08; // value 0 to 0.3
/// What the edge glows in.
var<private> glow: vec3f = vec3f(1.0, 0.45, 0.08); // value color
/// How brightly it glows.
var<private> strength: f32 = 6.0; // value 0 to 20

fn surface(value: Surface) -> Surface {
    var s = value;
    // Every point has its moment to go, by a cloudy pattern in space.
    let from_center = (s.world - s.origin) * pieces;
    let moment = noise2(from_center.xy + from_center.z * 0.7) * 0.65
        + noise2(from_center.yz * 2.1 + from_center.x) * 0.35;
    let left = moment - gone * (1.0 + edge);
    if gone > 0.0 && left < 0.0 {
        discard;
    }
    // What goes next glows.
    let burning = (1.0 - smoothstep(0.0, max(edge, 0.001), left)) * step(0.0001, gone);
    s.emissive += glow * strength * burning;
    s.albedo *= 1.0 - burning;
    return s;
}
