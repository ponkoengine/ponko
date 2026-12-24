// Moves GPU-driven batches' records by -d where they are, for a world
// origin shift: each record's translation (its fourth vec4) and bounding
// sphere (its sixth), and each cell's box. What the w components hold
// (emissive strength, radius, a cell's first instance and count as bits)
// and a record's custom value (its seventh, where the header's w is 1)
// stay as they are.
//
// `jobs`: d as three f32 bits, the job count, then three words a job: the
// block's first vec4 in `data` (its header), its instances, its cells. A
// workgroup moves one block (see `pool_block`).
@group(0) @binding(0) var<storage,read_write> data:array<vec4<f32>>;
@group(0) @binding(1) var<storage,read> jobs:array<u32>;
fn moved(v:vec4<f32>, d:vec3<f32>) -> vec4<f32> {return vec4<f32>(v.xyz-d,v.w);}
@compute @workgroup_size(64)
fn main(@builtin(workgroup_id) group:vec3<u32>, @builtin(num_workgroups) groups:vec3<u32>, @builtin(local_invocation_index) lane:u32) {
    let job=group.x+group.y*groups.x;
    if job>=jobs[3] {return;}
    let d=vec3<f32>(bitcast<f32>(jobs[0]),bitcast<f32>(jobs[1]),bitcast<f32>(jobs[2]));
    let at=4u+job*3u;
    let block=jobs[at]; let total=jobs[at+1u]; let cells=jobs[at+2u];
    let stride=6u+u32(data[block].w);
    for(var i=lane;i<total;i+=64u) {
        let r=block+1u+i*stride;
        data[r+3u]=moved(data[r+3u],d);
        data[r+5u]=moved(data[r+5u],d);
    }
    let first=block+1u+total*stride;
    for(var j=lane;j<cells*2u;j+=64u) {data[first+j]=moved(data[first+j],d);}
}
