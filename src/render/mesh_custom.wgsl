
// ---- instance custom values (a shader that reads `ponko_instance_custom`) ----
// The vertex entry points of instance batches with custom values on the
// CPU path (WebGL2's only one): `vs_main`, `vs_shadow` and
// `vs_velocity_still` with each instance's custom value from a vertex
// buffer of its own. Every other draw takes the plain entry points.
struct PonkoVertexInCustom {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) m0: vec4<f32>,
    @location(4) m1: vec4<f32>,
    @location(5) m2: vec4<f32>,
    @location(6) m3: vec4<f32>,
    @location(7) color: vec4<f32>,
    @location(8) vertex_color: vec4<f32>,
    @location(9) uv1: vec2<f32>,
    @location(15) custom: vec4<f32>,
};

fn ponko_custom_input(c: PonkoVertexInCustom, instance_index: u32) -> VertexIn {
    var v: VertexIn;
    v.instance_index = instance_index;
    v.position = c.position;
    v.normal = c.normal;
    v.uv = c.uv;
    v.m0 = c.m0;
    v.m1 = c.m1;
    v.m2 = c.m2;
    v.m3 = c.m3;
    v.color = c.color;
    v.vertex_color = c.vertex_color;
    v.uv1 = c.uv1;
    return v;
}

@vertex
fn vs_main_custom(input: PonkoVertexInCustom) -> VertexOut {
    ponko_instance_custom_value = input.custom;
    return ponko_main_vertex(ponko_custom_input(input, input.instance_index));
}

@vertex
fn vs_shadow_custom(input: PonkoVertexInCustom) -> VertexOut {
    ponko_instance_custom_value = input.custom;
    return ponko_shadow_vertex(ponko_custom_input(input, input.instance_index));
}

@vertex
fn vs_velocity_still_custom(input: PonkoVertexInCustom) -> VelocityOut {
    ponko_instance_custom_value = input.custom;
    return ponko_still_velocity_vertex(ponko_custom_input(input, input.instance_index));
}
