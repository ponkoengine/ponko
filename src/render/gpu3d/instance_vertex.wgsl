fn static_instance(v: VertexIn) -> VertexIn {
    if v.m0.w != -2.0 { return v; }
    let index = static_indices[1u+v.instance_index];
    // The marker's x: a record's vec4s, 7 where its batch has custom values.
    let base = 1u+index*u32(v.m0.x);
    var out = v;
    out.m0 = items[base]; out.m1=items[base+1u]; out.m2=items[base+2u]; out.m3=items[base+3u]; out.color=items[base+4u];
    return out;
}
// The instance's custom value: its record's seventh vec4 where its batch
// has them, else what the entry point set (zero, or its custom vertex).
fn ponko_static_instance_custom(v: VertexIn) -> vec4<f32> {
    if v.m0.w != -2.0 || v.m0.x != 7.0 { return ponko_instance_custom_value; }
    return items[1u+static_indices[1u+v.instance_index]*7u+6u];
}
