fn static_instance(v: VertexIn) -> VertexIn {
    if v.m0.w != -2.0 { return v; }
    let index = static_indices[1u+v.instance_index];
    // The marker's x: a record's vec4s, 7 where its batch has custom values,
    // 3 more where it keeps the last frame's transform (a path batch).
    let base = 1u+index*u32(v.m0.x);
    var out = v;
    out.m0 = items[base]; out.m1=items[base+1u]; out.m2=items[base+2u]; out.m3=items[base+3u]; out.color=items[base+4u];
    // The motion pass's run as of the last frame takes that transform
    // (the marker's z says where it starts; each axis carries a coordinate
    // of the position in w). The w components keep the instance's data.
    if motion_past_items && v.m0.z > 0.0 {
        let past = base+u32(v.m0.z);
        let x = items[past]; let y = items[past+1u]; let z = items[past+2u];
        out.m0 = vec4<f32>(x.xyz, out.m0.w); out.m1 = vec4<f32>(y.xyz, out.m1.w); out.m2 = vec4<f32>(z.xyz, out.m2.w);
        out.m3 = vec4<f32>(x.w, y.w, z.w, out.m3.w);
    }
    return out;
}
// The instance's custom value: its record's seventh vec4 where its batch
// has them (the marker's y is 1), else what the entry point set (zero, or
// its custom vertex).
fn ponko_static_instance_custom(v: VertexIn) -> vec4<f32> {
    if v.m0.w != -2.0 || v.m0.y != 1.0 { return ponko_instance_custom_value; }
    return items[1u+static_indices[1u+v.instance_index]*u32(v.m0.x)+6u];
}
