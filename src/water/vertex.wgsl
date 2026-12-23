
// The water's vertices ride the waves (the water kit's `vertex` hook) at
// `water_time()`.
fn vertex(v: Vertex) -> Vertex {
    var out = v;
    // The waves are fixed to the ground: read at the absolute point
    // (camera-relative rendering draws from `ponko_render_origin()`).
    let rest = v.position.xz + ponko_render_origin().xz;
    let moved = water_displace(rest, water_time());
    out.position = vec3<f32>(v.position.x + (moved.x - rest.x), v.position.y + moved.y, v.position.z + (moved.z - rest.y));
    // The rest point, for the surface's normal and crest foam.
    out.uv1 = rest;
    out.normal = vec3<f32>(0.0, 1.0, 0.0);
    return out;
}

