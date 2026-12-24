// A shock wave that pushes the picture outward as it grows.

/// Where it is in the world.
var<private> center: vec2f = vec2f(0.0, 0.0); // value
/// How far it has come.
var<private> radius: f32 = 120.0; // value 0 to 600
/// How far it pushes the picture; 0 is off.
var<private> push: f32 = 0.0; // value 0 to 60

fn effect(p: Pixel) -> vec4<f32> {
    let away = p.world - center;
    let ring = 1.0 - smoothstep(0.0, 40.0, abs(length(away) - radius));
    let moved = normalize(away + 0.001) * ring * ring * push;
    return screen_color(world_to_uv(p.world - moved)) * (1.0 + ring * ring * push * 0.01);
}
