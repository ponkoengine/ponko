// Moves a crowd's records by -d where they are, for a world origin shift
// (see `crowds/shift.rs`): each character's translation (its record's
// fourth vec4) and nothing else. The w component (its emissive strength)
// and the animation words (the sixth vec4: clips, times, blend, speed)
// stay as they are, so the characters' clocks carry on.
struct Shift {
    d: vec3<f32>,
    count: u32,
};
@group(0) @binding(0) var<storage, read> shift: Shift;
@group(0) @binding(1) var<storage, read_write> records: array<vec4<f32>>;
@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let i = (group.x + group.y * groups.x) * 64u + lane;
    if i >= shift.count {
        return;
    }
    let at = i * 6u + 3u;
    let t = records[at];
    records[at] = vec4<f32>(t.xyz - shift.d, t.w);
}
