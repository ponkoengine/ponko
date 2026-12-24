@fragment
fn fs_effect(in: PonkoFull) -> @location(0) vec4<f32> {
    let color = screen_color(in.uv);
    return effect(Pixel(color, in.uv, in.uv * material.pixels.xy, material.pixels.xy, uv_to_world(in.uv), material.origin.z));
}
