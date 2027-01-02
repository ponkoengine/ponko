// Global illumination (Lighting::gi): light bounced off the world's
// surfaces, from a grid of probes around the camera (see gi.rs).
//
// The probe atlas holds, for each probe slot, an 8x8 tile of light (6x6
// octahedral directions in a one-texel border: rgb is the irradiance over
// pi, a which probe the slot holds and its lift) in its top part, and a 16x16 tile of
// distances (14x14 in a border: r the mean distance to what the probe sees
// that way, g its mean square, b how much of that sees a surface just
// before the next probe, which finds probes buried in walls; see
// gi_update.wgsl) below. Tiles go 64 to a row. The light
// tiles fill the left half of their rows; in the right half, beside each,
// is its settled tile (the same layout: the light extrapolated to where
// its bounces settle, see gi_update.wgsl), which the camera's view reads.
// The probes' own views read the light tiles, so each bounce starts from
// the light as it is.
//
// Two grids share the atlas: a fine one around the camera, and a coarse one
// (probes three times as far apart) that carries the light on past it. The
// coarse grid's slots follow the fine one's.
//
// frame.gi[0]: x above 0 in the probes' own views (1: a fine probe's, 2: a
// coarse one's; 0 elsewhere), y how much of the ambient light is where the
// sky isn't (Lighting::gi.sky_indoors), 2 more to read the light tiles in the
// camera's view too (tests), z set in environment captures (see `fs_sky`), w the fine grid's probe spacing; frame.gi[1]:
// xyz its probes along each axis, w the intensity (0: off); frame.gi[2]:
// xyz its lowest probe (in probe cells, from zero also with camera-relative
// rendering), w the rows of tiles; frame.gi[3]: xyz the coarse grid's lowest
// probe, w its spacing (0: there is none); frame.gi[4]: xyz its probes along
// each axis, w its first slot.
@group(0) @binding(10) var gi_atlas: texture_2d<f32>;

// The octahedral map of unit direction `d`: -1 to 1 in each axis.
fn gi_octahedral(d: vec3<f32>) -> vec2<f32> {
    let p = d.xy / (abs(d.x) + abs(d.y) + abs(d.z));
    if d.z >= 0.0 {
        return p;
    }
    return (1.0 - abs(p.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
}

// Where direction `d` is in a probe's tile of `size` texels (the inside is
// `size - 2`), the tile's corner at `corner`, in atlas uv.
fn gi_tile_uv(corner: vec2<f32>, size: f32, d: vec3<f32>) -> vec2<f32> {
    let texel = corner + 1.0 + (gi_octahedral(d) * 0.5 + 0.5) * (size - 2.0);
    return texel / vec2<f32>(textureDimensions(gi_atlas));
}

// The probes' weights around a point add up to less than this only where
// walls stand between it and all of them.
const ponko_gi_unseen: f32 = 1e-3;

// How much of the spread of the distances a probe sees some way counts as
// the edge of something, past which it may see further.
const ponko_gi_spread: f32 = 0.25;

// One of the grids: its lowest probe (in its cells, from zero), probes along
// each axis, spacing and first slot.
struct ponko_gi_grid {
    lowest: vec3<f32>,
    spacing: f32,
    counts: vec3<f32>,
    first: f32,
};

// Where `world`, facing `n` and seen from `view`, is looked up in `grid`, in
// its probes' spacings from its lowest probe. A little off the surface,
// towards the normal and the viewer, so a surface doesn't shadow itself in
// its probes' distances.
fn ponko_gi_local(grid: ponko_gi_grid, world: vec3<f32>, n: vec3<f32>, view: vec3<f32>) -> vec3<f32> {
    // `world` is measured from the render origin (camera-relative
    // rendering; zero with it off): that is whole probe cells and a rest.
    let shift = round(frame.render_origin.xyz / grid.spacing);
    let rest = frame.render_origin.xyz - shift * grid.spacing;
    return (world + rest) / grid.spacing + n * 0.2 + view * 0.1 - (grid.lowest - shift);
}

// How much `grid` counts at `local` (see `ponko_gi_local`): 1 inside it,
// fading out over one spacing past its outermost probes.
fn ponko_gi_edge(grid: ponko_gi_grid, local: vec3<f32>) -> f32 {
    let inside = min(local, grid.counts - 1.0 - local);
    return clamp(1.0 + min(inside.x, min(inside.y, inside.z)), 0.0, 1.0);
}

// The light the eight probes of `grid` around a surface send it (rgb), and
// how much of them have looked around (a; below 0 where all that did are
// buried in walls, and the light is black).
fn ponko_gi_look_up(grid: ponko_gi_grid, local: vec3<f32>, world: vec3<f32>, n: vec3<f32>, view: vec3<f32>) -> vec4<f32> {
    let spacing = grid.spacing;
    let counts = grid.counts;
    let rows = frame.gi[2].w;
    // Cells are counted from the render origin's below, and turned back into
    // the grid's own (from zero) where they pick slots.
    let shift = round(frame.render_origin.xyz / spacing);
    let rest = frame.render_origin.xyz - shift * spacing;
    let p = world + (n * 0.2 + view * 0.1) * spacing;
    let base = clamp(floor(local), vec3<f32>(0.0), counts - 2.0);
    let t = clamp(local - base, vec3<f32>(0.0), vec3<f32>(1.0));
    // The settled tiles (64 tiles of 8 texels to the right), except in the
    // probes' own views.
    let settled = vec2<f32>(select(512.0, 0.0, frame.gi[0].x > 0.5 || frame.gi[0].y > 1.5), 0.0);
    // In steps, the light from all around is nearly the same on every side
    // (see `environment_light`).
    let steps = ponko_toon().x > 0.0;
    let side = select(n, normalize(n * 0.35 + vec3<f32>(0.0, 0.65, 0.0)), steps);
    var sum = vec3<f32>(0.0);
    var total = 0.0;
    var covered = 0.0;
    for (var i = 0u; i < 8u; i++) {
        let offset = vec3<f32>(f32(i & 1u), f32((i >> 1u) & 1u), f32((i >> 2u) & 1u));
        let near = grid.lowest - shift + base + offset;
        let cell = near + shift;
        let corner = mix(1.0 - t, t, offset);
        let trilinear = corner.x * corner.y * corner.z;
        // The probe's slot and tiles (the grid wraps around in its slots).
        let wrap = floor(cell / counts);
        let s = cell - wrap * counts;
        let slot = grid.first + s.x + counts.x * (s.y + counts.y * s.z);
        let tile = vec2<f32>(slot % 64.0, floor(slot / 64.0));
        let light = textureSampleLevel(gi_atlas, sky_sampler, gi_tile_uv(tile * 8.0 + settled, 8.0, side), 0.0);
        let k = wrap - 4.0 * floor(wrap / 4.0);
        // What is over the code is how much higher the probe stands, in
        // spacings (see GiProbes in gi.rs).
        let lift = abs(light.a) - (1.0 + k.x + 4.0 * k.y + 16.0 * k.z);
        if abs(lift - 0.22) > 0.25 {
            continue; // the slot doesn't hold this probe (yet)
        }
        let probe = (near + vec3<f32>(0.0, lift, 0.0)) * spacing - rest;
        covered += trilinear;
        if light.a < 0.0 {
            continue; // in a wall: it sees both sides (see gi_update.wgsl)
        }
        // Probes behind the surface hardly count: the surface itself is in
        // their way, so they only stand in where there are no others.
        let toward = normalize(probe - world);
        var w = (dot(toward, n) + 1.0) * 0.5;
        w = w * w + 0.02;
        // Only as far as the probe can see the point: Chebyshev's
        // inequality on the distances it saw that way.
        let away = p - probe;
        let r = length(away);
        let depth_uv = gi_tile_uv(vec2<f32>(tile.x * 16.0, rows * 8.0 + tile.y * 16.0), 16.0, away / max(r, 1e-4));
        let moments = textureSampleLevel(gi_atlas, sky_sampler, depth_uv, 0.0).rg;
        if r > moments.x {
            // Part of the spread is only that a surface seen at a slant is
            // nearer on one side of the cone: counted in full, probes above
            // a roof lit the edge of the room under it.
            let variance = abs(moments.x * moments.x - moments.y) * ponko_gi_spread;
            let d = r - moments.x;
            let visible = variance / (variance + d * d);
            w *= max(visible * visible * visible, 0.0);
        }
        w = max(w, 1e-6);
        // Crush tiny weights, so a barely visible probe doesn't tint the point.
        if w < 0.2 {
            w *= w * w / 0.04;
        }
        w *= trilinear;
        sum += light.rgb * w;
        total += w;
    }
    let seen = clamp(covered, 0.0, 1.0);
    // Where next to nothing is left of any of them, none sees the point, and
    // what little there is of their light isn't its light: dark. (Scaled up,
    // it made bright dots along the edge of a closed room's roof.)
    return vec4<f32>(sum / max(total, ponko_gi_unseen), select(-seen, seen, total > 0.0));
}

// The bounced light reaching a surface at `world` facing `n`, seen from
// direction `view`: rgb, and how much it counts (a, 0 to 1) against the
// sky and ground ambient light. Past the fine grid's edges, and where its
// probes haven't looked around yet, the coarse grid's probes take over;
// past theirs it fades out.
//
// Not in the probes' own views: there it always counts in full, a probe
// that hasn't looked around yet as dark and the outermost probes' light
// past the grids' edges. Light gets into the probes only from what they
// see (the sky, the sun, lamps), never from the ambient light: the
// ambient light that came in where the probes faded out was outdoor light
// in closed rooms, and a room whose walls send most light on (white ones
// nearly all) kept it for hundreds of bounces. A room lit through a small
// opening came out about as bright as the open sky would make it. And the
// fine probes' views take no light from the coarse grid, whose probes are
// too far apart to tell a house's rooms from the street.
fn gi_light(world: vec3<f32>, n: vec3<f32>, view: vec3<f32>) -> vec4<f32> {
    let intensity = frame.gi[1].w;
    if intensity <= 0.0 {
        return vec4<f32>(0.0);
    }
    let fine = ponko_gi_grid(frame.gi[2].xyz, frame.gi[0].w, frame.gi[1].xyz, 0.0);
    let local = ponko_gi_local(fine, world, n, view);
    var edge = ponko_gi_edge(fine, local);
    let capture = frame.gi[0].x;
    if capture > 0.5 && capture < 1.5 {
        edge = 1.0;
    }
    var light = vec4<f32>(0.0);
    if edge > 0.0 {
        light = ponko_gi_look_up(fine, local, world, n, view);
        // All its probes here buried, the coarse grid's tell; without one, it's dark.
        let a = select(max(light.a, 0.0), abs(light.a), frame.gi[3].w <= 0.0);
        light.a = select(a, 1.0, capture > 0.5) * edge;
    }
    if light.a < 1.0 && frame.gi[3].w > 0.0 {
        let coarse = ponko_gi_grid(frame.gi[3].xyz, frame.gi[3].w, frame.gi[4].xyz, frame.gi[4].w);
        let far_local = ponko_gi_local(coarse, world, n, view);
        let far_edge = select(ponko_gi_edge(coarse, far_local), 1.0, capture > 0.5);
        if far_edge > 0.0 {
            let far_light = ponko_gi_look_up(coarse, far_local, world, n, view);
            // All its probes here buried, it's a space between walls closer
            // than they are to each other: dark, as the sky isn't in there.
            let a = select(abs(far_light.a), 1.0, capture > 0.5) * far_edge * (1.0 - light.a);
            light = vec4<f32>((light.rgb * light.a + far_light.rgb * a) / max(light.a + a, 1e-6), light.a + a);
        }
    }
    return vec4<f32>(light.rgb * intensity, light.a);
}
