// A shock wave. params[0]: where it is in the world (x, y), how large (z)
// and how far it pushes the picture (w).
fn effect(p: Pixel) -> vec4<f32> {
    let wave = material.params[0];
    let away = p.world - wave.xy;
    let ring = 1.0 - smoothstep(0.0, 40.0, abs(length(away) - wave.z));
    let push = normalize(away + 0.001) * ring * ring * wave.w;
    return screen_color(world_to_uv(p.world - push)) * (1.0 + ring * ring * wave.w * 0.01);
}
