//@@ponko-mesh-prelude@@
@group(3) @binding(0) var<storage, read> items: array<vec4<f32>>;
@group(3) @binding(1) var<storage, read> static_indices: array<u32>;

// The element of `items` the game's shader reads: as of the last frame
// while the motion pass runs `vertex` for it (a buffer that keeps its last
// frame has that copy past its live elements, at `static_indices[0]`).
fn motion_item(i: u32) -> u32 {
    if motion_past_items {
        return i + static_indices[0];
    }
    return i;
}

// Projected decals (Decal3D): boxes whose image is blended into the surfaces
// inside them before lighting, so they are lit like the surface they land on.
// Each frame the engine puts the decals in the lights' froxel grid: a second
// cell table (offset and count per cell) starts `frame.cluster_depth.w` words
// into the cluster texture, and each decal is eight texels of the lights' record
// texture, starting at the row the cell lists give.
@group(0) @binding(8) var decal_array: texture_2d_array<f32>;
@group(0) @binding(9) var decal_sampler: sampler;

// The most decals one cell blends (the engine keeps at most this many per cell).
const MAX_CELL_DECALS: u32 = 64u;

fn decal_srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(c / 12.92, pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4)), c > vec3<f32>(0.04045));
}

// `s` with the decals in its froxel blended in. `geometric` is the unit
// normal of the surface itself (without a normal map), `layers` the decal
// layers its model takes and `dp_x`, `dp_y` the screen derivatives of its
// world position (taken in uniform control flow by the caller).
fn apply_decals(s_in: Surface, geometric: vec3<f32>, layers: u32, dp_x: vec3<f32>, dp_y: vec3<f32>) -> Surface {
    var s = s_in;
    if frame.cluster_depth.z <= 0.0 || layers == 0u { return s; }
    let found = cluster_cell(s.world);
    if found < 0 { return s; }
    let table = u32(frame.cluster_depth.w) + u32(found) * 2u;
    let offset = cluster_word(table);
    let count = min(cluster_word(table + 1u), MAX_CELL_DECALS);
    let texel = 0.5 / vec2<f32>(textureDimensions(decal_array));
    for (var i = 0u; i < count; i++) {
        let id = i32(cluster_word(offset + i));
        let images = textureLoad(punctual_records, vec2<i32>(5, id), 0);
        if (u32(images.w) & layers) == 0u { continue; }
        let r0 = textureLoad(punctual_records, vec2<i32>(0, id), 0);
        let r1 = textureLoad(punctual_records, vec2<i32>(1, id), 0);
        let r2 = textureLoad(punctual_records, vec2<i32>(2, id), 0);
        // Where the surface is in the box: -0.5 to 0.5 on each axis.
        let at = vec3<f32>(dot(r0.xyz, s.world) + r0.w, dot(r1.xyz, s.world) + r1.w, dot(r2.xyz, s.world) + r2.w);
        if any(abs(at) > vec3<f32>(0.5)) { continue; }
        let fades = textureLoad(punctual_records, vec2<i32>(6, id), 0);
        // The box's axes in the world: the rows of the inverse are axes over scales.
        let x_axis = normalize(r0.xyz);
        let y_axis = normalize(r1.xyz);
        let z_axis = normalize(r2.xyz);
        // Surfaces turned away from the projection fade out, so the image doesn't stretch.
        var weight = smoothstep(fades.y, max(fades.x, fades.y + 1e-4), dot(geometric, z_axis));
        // And so does each end of the box's depth.
        if fades.z > 0.0 {
            weight *= smoothstep(0.0, 1.0, (0.5 - abs(at.z)) / (0.5 * fades.z));
        }
        if weight <= 0.0 { continue; }
        let tint = textureLoad(punctual_records, vec2<i32>(3, id), 0);
        let rect = textureLoad(punctual_records, vec2<i32>(4, id), 0);
        let size = rect.zw - rect.xy;
        let uv = rect.xy + size * vec2<f32>(at.x + 0.5, 0.5 - at.y);
        // The image's rectangle shrunk by half a texel, so atlas neighbours don't leak in.
        let low = min(rect.xy, rect.zw) + texel;
        let high = max(rect.xy, rect.zw) - texel;
        let uv_at = clamp(uv, low, max(low, high));
        // Scaled by the mip bias, as the material's own textures are.
        let slope_x = vec2<f32>(dot(r0.xyz, dp_x), -dot(r1.xyz, dp_x)) * size * exp2(texture_mip_bias());
        let slope_y = vec2<f32>(dot(r0.xyz, dp_y), -dot(r1.xyz, dp_y)) * size * exp2(texture_mip_bias());
        var color = vec3<f32>(1.0);
        var alpha = 1.0;
        if images.x >= 0.0 {
            let image = textureSampleGrad(decal_array, decal_sampler, uv_at, i32(images.x), slope_x, slope_y);
            color = decal_srgb_to_linear(image.rgb);
            alpha = image.a;
        }
        let amount = alpha * tint.w * weight;
        if amount <= 0.0 { continue; }
        s.albedo = mix(s.albedo, color * tint.rgb, amount);
        if images.y >= 0.0 {
            var m = ponko_normal_from_map(textureSampleGrad(decal_array, decal_sampler, uv_at, i32(images.y), slope_x, slope_y).xyz);
            m = vec3<f32>(m.xy * images.z, m.z);
            // The map's own tilt, added to the surface's normal.
            let tilted = x_axis * m.x + y_axis * m.y + z_axis * m.z - z_axis;
            s.normal = normalize(mix(s.normal, normalize(s.normal + tilted), amount));
        }
        let surface = textureLoad(punctual_records, vec2<i32>(7, id), 0);
        if surface.x >= 0.0 {
            s.roughness = mix(s.roughness, surface.x, amount);
        }
        if surface.y >= 0.0 {
            s.metallic = mix(s.metallic, surface.y, amount);
        }
    }
    return s;
}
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
// Baked lighting (BakedLighting, see three/bake): indirect light worked out
// ahead of time, from a lightmap for models with a Lightmapped component and
// from a probe volume for the others.
//
// Its header is the material's third texture array (custom_array2) when the
// material sets none there. Layer 0: texel 0 is (-1, pages, 1 when
// directional, intensity) (no array of images holds a negative value);
// texel 1 the probe grid's spacing in w (its lowest probe is
// frame.baked_probes, which moves with the world origin); texel 3 its probes
// along x, y, z and the row its probes start at (x 0: no probes); texel 4
// the pages' size and layers. From
// texel 8, two texels per lightmap entry: (x, y, width, height) of its
// rectangle in texels, then (page, ...). Each probe is three texels:
// irradiance over pi toward normal n is c + cx * n.x + cy * n.y + cz * n.z,
// laid out as (c.rgb, cx.r), (cx.gb, cy.rg), (cy.b, cz.rgb).
//
// The pages are the second texture array (custom_array1) when the material
// sets none there (else its lightmapped models take the probes' light):
// layers 0 to pages - 1 hold the pages' light (irradiance over pi), the
// next ones (when directional) the mean direction the light comes from as
// d * 0.5 + 0.5, its length how much it comes from that way. Half floats,
// BC6H blocks or the shared-exponent format: the sampler decodes them.

// The entry plus one of the model this pixel is of (0: none), and its
// surface's own normal (before normal maps): set by the entry points.
var<private> baked_entry: f32 = 0.0;
var<private> baked_face: vec3<f32> = vec3<f32>(0.0);

// Texel `texel` (in texels, from the top left) of page layer `layer`,
// filtered.
fn baked_page(layer: i32, texel: vec2<f32>) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(custom_array1));
    return textureSampleLevel(custom_array1, sky_sampler, texel / size, layer, 0.0).rgb;
}

// Texel `i` of the header, counted row by row (read at its center: exact).
fn baked_at(i: f32) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(custom_array2));
    let row = floor(i / size.x);
    let texel = vec2<f32>(i - row * size.x, row) + 0.5;
    return textureSampleLevel(custom_array2, sky_sampler, texel / size, 0, 0.0);
}

// Whether the second texture array holds the pages the header describes
// (not one the material set there itself).
fn baked_has_pages() -> bool {
    let pages = baked_at(4.0);
    let made = u32(max(pages.y, 2.0));
    let layers = textureNumLayers(custom_array1);
    // On OpenGL 6, 12, 18... layers would be a cube map: one more is made.
    return pages.y > 0.5 && f32(textureDimensions(custom_array1).x) == pages.x
        && (layers == made || (made % 6u == 0u && layers == made + 1u));
}

// The baked indirect light at a surface at `world` facing `n` with
// lightmap coordinates `uv1`: irradiance over pi (rgb), and how much it
// replaces the ambient light (a). Zero without baked lighting.
fn baked_light(world: vec3<f32>, n: vec3<f32>, uv1: vec2<f32>) -> vec4<f32> {
    let header = baked_at(0.0);
    if header.x >= 0.0 {
        return vec4<f32>(0.0);
    }
    if baked_entry > 0.5 && baked_has_pages() {
        let at = 8.0 + 2.0 * (baked_entry - 1.0);
        let rect = baked_at(at);
        if rect.z > 0.0 {
            let page = baked_at(at + 1.0).x;
            // Filtered within the rectangle, never past its edge texels.
            let texel = clamp(rect.xy + uv1 * rect.zw, rect.xy + 0.5, rect.xy + rect.zw - 0.5);
            var light = baked_page(i32(page), texel);
            if header.z > 0.5 {
                // Normal maps tilt toward or away from where the light came
                // from; the surface's own normal gets the baked value.
                let d = baked_page(i32(header.y + page), texel) * 2.0 - 1.0;
                let face = select(n, baked_face, dot(baked_face, baked_face) > 0.5);
                light *= clamp(max(dot(n, d) + 0.5, 0.0) / max(dot(face, d) + 0.5, 0.05), 0.0, 3.0);
            }
            return vec4<f32>(light * header.w, 1.0);
        }
    }
    let counts = baked_at(3.0);
    if counts.x < 2.0 {
        return vec4<f32>(0.0);
    }
    let origin = frame.baked_probes.xyz;
    let spacing = baked_at(1.0).w;
    // Looked up a little off the surface, so it doesn't take the light of
    // probes behind it.
    let local = (world + n * (0.25 * spacing) - origin) / spacing;
    let base = clamp(floor(local), vec3<f32>(0.0), counts.xyz - 2.0);
    let t = clamp(local - base, vec3<f32>(0.0), vec3<f32>(1.0));
    let first_row = counts.w * f32(textureDimensions(custom_array2).x);
    var sum = vec3<f32>(0.0);
    var total = 0.0;
    for (var i = 0u; i < 8u; i++) {
        let o = vec3<f32>(f32(i & 1u), f32((i >> 1u) & 1u), f32((i >> 2u) & 1u));
        let cell = base + o;
        let corner = mix(1.0 - t, t, o);
        // Probes behind the surface count less.
        let away = origin + cell * spacing - world;
        var w = (dot(away / max(length(away), 1e-4), n) + 1.0) * 0.5;
        w = (w * w + 0.2) * corner.x * corner.y * corner.z;
        let at = first_row + 3.0 * (cell.x + counts.x * (cell.y + counts.y * cell.z));
        let a = baked_at(at);
        let b = baked_at(at + 1.0);
        let c = baked_at(at + 2.0);
        let e = a.xyz + vec3<f32>(a.w, b.x, b.y) * n.x + vec3<f32>(b.z, b.w, c.x) * n.y + c.yzw * n.z;
        sum += max(e, vec3<f32>(0.0)) * w;
        total += w;
    }
    // Past the outermost probes, fade out over one spacing.
    let inside = min(local, counts.xyz - 1.0 - local);
    let edge = clamp(1.0 + min(inside.x, min(inside.y, inside.z)), 0.0, 1.0);
    return vec4<f32>(sum / max(total, 1e-6) * header.w, edge);
}

// ---- the game's shader ----
//@@ponko-game@@
// ---- the engine's entry points ----
fn vertex(v: Vertex) -> Vertex { return v; }
fn surface(s: Surface) -> Surface { return s; }
fn ponko_drawn_position(v: Vertex) -> vec3<f32> { return v.position; }
// The entry points of every material shader (see mesh.wgsl).

struct VertexIn {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    // And in w the direction its texture's u grows in (see tangents.rs).
    @location(1) normal: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) m0: vec4<f32>,
    @location(4) m1: vec4<f32>,
    @location(5) m2: vec4<f32>,
    @location(6) m3: vec4<f32>,
    @location(7) color: vec4<f32>,  // the model's tint
    @location(8) vertex_color: vec4<f32>,
    @location(9) uv1: vec2<f32>,
};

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


struct VertexOut {
    // Invariant: the depth prepass and the main pass must land on exactly the same depth.
    @builtin(position) @invariant clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
    @location(4) uv1: vec2<f32>,
    @location(5) @interpolate(flat) origin: vec3<f32>,
    // Which decal layers the model takes (see apply_decals).
    @location(6) @interpolate(flat) decal_layers: u32,
    // The crossfade dither (see `fade_keeps`), else 0.
    @location(7) @interpolate(flat) fade: f32,
    // The model's baked lightmap entry plus one, 0 without (see baked.wgsl).
    @location(8) @interpolate(flat) lightmap: f32,
    // The model's emissive strength (see `ponko_instance_emissive`).
    @location(9) @interpolate(flat) emissive: f32,
    // With a tile size (see `ponko_tiled`), the third coordinate of where
    // the pixel is in tiles; `uv` holds the other two. Else 0.
    @location(10) tile_z: f32,
    // INSTANCE_CUSTOM_VARYING
    // LAYER_DIRECTION_VARYING
};

// Whether the material's images repeat by size (`MaterialDesc::tile_size`)
// instead of by the mesh's texture coordinates. `layers[0].w`: how many times
// they repeat in a metre, negative when measured from the model.
fn ponko_tiled() -> bool {
    return material.layers[0].w != 0.0;
}

// Where a corner is, in tiles, along the model's own axes at its drawn size:
// from the model's middle, or from the world's, so that boxes side by side
// (turned the same way) go on with each other's image.
fn ponko_tile_position(input: VertexIn) -> vec3<f32> {
    let in = static_instance(input);
    let scale = vec3<f32>(length(in.m0.xyz), length(in.m1.xyz), length(in.m2.xyz));
    let per_metre = material.layers[0].w;
    var p = in.position * scale * abs(per_metre);
    if per_metre > 0.0 {
        // The render origin is far away: only the part of a tile counts.
        let axes = mat3x3<f32>(in.m0.xyz, in.m1.xyz, in.m2.xyz);
        let at = ((in.m3.xyz - frame.render_origin.xyz) * axes) / max(scale, vec3<f32>(1e-12));
        let far = (frame.render_origin.xyz * axes) / max(scale, vec3<f32>(1e-12));
        p += at * per_metre + fract(far * per_metre);
    }
    return p;
}

// The texture coordinates of a tiled pixel: the image laid on from the side
// its triangle faces most (a slope of 45 degrees counts as a floor), upright
// on walls. All of a triangle takes one side, so nothing smears.
fn ponko_tile_uv(p: vec3<f32>) -> vec2<f32> {
    let n = cross(dpdx(p), -dpdy(p));
    let a = abs(n) * vec3<f32>(1.0, 1.02, 0.98);
    if a.y >= a.x && a.y >= a.z {
        return vec2<f32>(p.x, select(-p.z, p.z, n.y >= 0.0));
    }
    if a.x >= a.z {
        return vec2<f32>(select(p.z, -p.z, n.x >= 0.0), -p.y);
    }
    return vec2<f32>(select(-p.x, p.x, n.z >= 0.0), -p.y);
}

// The model's tint (`Model::color`) on a corner's vertex colour: all over,
// or, for a material with a masked tint (`maps.w`), only as far as the
// vertex colour's alpha says (1 tinted, 0 not); that alpha is then a mask,
// not opacity, and the tint's alpha still fades the whole model.
fn tinted(tint: vec4<f32>, vertex_color: vec4<f32>) -> vec4<f32> {
    if material.maps.w == 1u {
        return vec4<f32>(vertex_color.rgb * mix(vec3<f32>(1.0), tint.rgb, vertex_color.a), tint.a);
    }
    return tint * vertex_color;
}

// The vertex in world space, after the shader's `vertex` function.
fn world_vertex(input: VertexIn) -> Vertex {
    let in = static_instance(input);
    // The matrix's last row is (0, 0, 0, 1); the first slot of it carries the
    // model's decal layers instead (see instance_decal_layers).
    // Camera-relative rendering: the translation from the render origin
    // (exact in f32 near the camera), so nothing large is multiplied.
    let at = in.m3.xyz - frame.render_origin.xyz;
    let model = mat4x4<f32>(vec4<f32>(in.m0.xyz, 0.0), vec4<f32>(in.m1.xyz, 0.0), vec4<f32>(in.m2.xyz, 0.0), vec4<f32>(at, 1.0));
    // For a scale-rotate matrix M = R S, the normal matrix R S^-1 is M S^-2.
    let scale = vec3<f32>(length(in.m0.xyz), length(in.m1.xyz), length(in.m2.xyz));
    let normal = mat3x3<f32>(in.m0.xyz, in.m1.xyz, in.m2.xyz) * (in.normal.xyz / max(scale * scale, vec3<f32>(1e-12)));
    var v: Vertex;
    v.instance_index = in.instance_index;
    v.position = (model * vec4<f32>(in.position, 1.0)).xyz;
    v.normal = normal;
    v.uv = material_uv(in.uv);
    v.color = tinted(in.color, in.vertex_color);
    v.uv1 = in.uv1;
    v.origin = at;
    var out = vertex(v);
    out.origin = v.origin;
    return out;
}

// The decal layers the model takes, as the engine put them in the instance.
fn instance_decal_layers(in: VertexIn) -> u32 {
    return u32(static_instance(in).m0.w + 0.5);
}

// The model's lightmap entry plus one (0: none), from the matrix's spare
// third slot of its last row.
fn instance_lightmap(in: VertexIn) -> f32 {
    return static_instance(in).m2.w;
}

// The model's emissive strength (1 unless the game set one), from the
// matrix's spare fourth slot of its last row.
fn ponko_instance_emissive_of(in: VertexIn) -> f32 {
    return static_instance(in).m3.w;
}

// `input` with `instance_index` read in the entry point itself. Direct3D
// 12's instance ID starts at 0 whatever the draw's first instance; naga adds
// the first instance to `instance_index` only where an entry point reads the
// builtin, not in a function the whole input struct is passed to. Every
// entry point taking a `VertexIn` passes it through this first, so the
// functions below see the same index as on Vulkan and Metal (instance cells
// drawn together start each cell's list at its first instance).
fn entry_input(input: VertexIn, instance_index: u32) -> VertexIn {
    var v = input;
    v.instance_index = instance_index;
    return v;
}

// A corner on the nearest whole pixel (`Retro::wobble`), as consoles without
// fractions of a pixel drew it.
fn ponko_pixel_corner(clip: vec4<f32>) -> vec4<f32> {
    if frame.toon.w == 0.0 || clip.w <= 0.05 { return clip; }
    let half = frame.screen.xy * 0.5;
    let at = floor(clip.xy / clip.w * half + 0.5) / half;
    return vec4<f32>(at * clip.w, clip.zw);
}

@vertex
fn vs_main(input: VertexIn) -> VertexOut {
    return ponko_main_vertex(entry_input(input, input.instance_index));
}

// `vs_main` once its entry point has read the input (see `entry_input`).
fn ponko_main_vertex(in: VertexIn) -> VertexOut {
    // INSTANCE_CUSTOM_READ
    let v = world_vertex(in);
    var out: VertexOut;
    out.decal_layers = instance_decal_layers(in);
    out.clip = ponko_pixel_corner(frame.view_proj * vec4<f32>(ponko_drawn_position(v), 1.0));
    out.world = v.position;
    out.normal = v.normal;
    // The multi-UV build interpolates the two input coordinate sets.
    // The shared-transform build interpolates the final vertex UV.
    out.uv = select(v.uv, in.uv, MATERIAL_MULTI_UV);
    out.color = v.color;
    out.uv1 = v.uv1;
    if ponko_tiled() {
        let tile = ponko_tile_position(in);
        out.uv = tile.xy;
        out.tile_z = tile.z;
    }
    out.origin = v.origin;
    out.fade = in.m1.w;
    out.lightmap = instance_lightmap(in);
    out.emissive = ponko_instance_emissive_of(in);
    // LAYER_DIRECTION_OUT
    // INSTANCE_CUSTOM_OUT
    return out;
}

// The shadow map: depth seen from the sun.
@vertex
fn vs_shadow(input: VertexIn) -> VertexOut {
    return ponko_shadow_vertex(entry_input(input, input.instance_index));
}

// `vs_shadow` once its entry point has read the input.
fn ponko_shadow_vertex(in: VertexIn) -> VertexOut {
    // INSTANCE_CUSTOM_READ
    let v = world_vertex(in);
    var out: VertexOut;
    out.decal_layers = 0u;
    out.clip = frame.caster_view_proj * vec4<f32>(v.position, 1.0);
    out.world = v.position;
    out.normal = v.normal;
    // The multi-UV build interpolates the two input coordinate sets.
    // The shared-transform build interpolates the final vertex UV.
    out.uv = select(v.uv, in.uv, MATERIAL_MULTI_UV);
    out.color = v.color;
    out.uv1 = v.uv1;
    if ponko_tiled() {
        let tile = ponko_tile_position(in);
        out.uv = tile.xy;
        out.tile_z = tile.z;
    }
    out.origin = v.origin;
    out.fade = in.m1.w;
    out.lightmap = 0.0;
    // Emission doesn't reach the shadow maps.
    out.emissive = 1.0;
    // INSTANCE_CUSTOM_OUT
    return out;
}

// Whether a pixel of a crossfading instance is drawn: a screen-door dither.
// `fade` is the share of pixels kept; negative for the level fading out,
// which keeps the pixels the level fading in doesn't (so together they
// cover every pixel once). The depth prepass, the main pass and the shadow
// pass all use this on the pixel they draw, so they agree.
fn fade_keeps(fade: f32, pixel: vec2<f32>) -> bool {
    if fade == 0.0 {
        return true;
    }
    // Interleaved gradient noise (Jimenez): an even spread of 0..1 per pixel.
    let p = floor(pixel);
    let t = fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
    if fade > 0.0 {
        return t < fade;
    }
    return t >= 1.0 + fade;
}

// The surface from the material and its textures, then the shader's `surface`.
fn surface_at(corner: VertexOut, front: bool) -> Surface {
    var in = corner;
    if ponko_tiled() {
        let tile = ponko_tile_uv(vec3<f32>(in.uv, in.tile_z));
        in.uv = select(material_uv(tile), tile, MATERIAL_MULTI_UV);
    }
    let base_uv = map_uv(in.uv, in.uv1, UV_BASE);
    let base = textureSampleBias(base_texture, material_sampler, base_uv, texture_mip_bias()) * material.color * in.color;
    var s: Surface;
    s.albedo = base.rgb;
    s.alpha = base.a;
    s.world = in.world;
    s.uv = base_uv;
    s.uv1 = in.uv1;
    s.origin = in.origin;
    s.color = in.color;
    s.view = normalize(frame.camera.xyz - in.world);
    s.screen = in.clip.xy;
    var n = normalize(in.normal);
    if !front {
        n = -n; // the back of a double-sided surface
    }
    let geometric = n;
    if material.maps.x != 0u {
        // Tangent space from screen derivatives (Schüler's cotangent frame):
        // no tangents needed in the mesh. `t` and `b` point where u and v
        // grow. The frame takes screen y up, as OpenGL's derivatives have
        // it: WGSL's `dpdy` runs down the screen, which taken as it is turns
        // `t` and `b` around (a normal map would lean the surface the wrong
        // way on both axes).
        let dp1 = dpdx(in.world);
        let dp2 = -dpdy(in.world);
        let normal_uv = map_uv(in.uv, in.uv1, UV_NORMAL);
        let duv1 = dpdx(normal_uv);
        let duv2 = -dpdy(normal_uv);
        let dp2perp = cross(dp2, n);
        let dp1perp = cross(n, dp1);
        let t = dp2perp * duv1.x + dp1perp * duv2.x;
        let b = dp2perp * duv1.y + dp1perp * duv2.y;
        let inv = inverseSqrt(max(max(dot(t, t), dot(b, b)), 1e-20));
        var m = ponko_normal_from_map(textureSampleBias(normal_texture, material_sampler, normal_uv, texture_mip_bias()).xyz);
        m = vec3<f32>(m.xy * material.params.z, m.z);
        // glTF: the map's +X is along +u; its +Y is up the image, and glTF's
        // v runs down the image, so +Y is along -v: minus the bitangent.
        n = normalize(t * inv * m.x - b * inv * m.y + n * m.z);
    }
    s.normal = n;
    s.roughness = material.params.x;
    s.metallic = material.params.y;
    s.occlusion = 1.0;
    if material.maps.y != 0u {
        let mr_uv = map_uv(in.uv, in.uv1, UV_METALLIC_ROUGHNESS);
        let orm = textureSampleBias(orm_texture, material_sampler, mr_uv, texture_mip_bias());
        s.occlusion = orm.r;
        if !same_map_uv(UV_METALLIC_ROUGHNESS, UV_OCCLUSION) {
            let ao_uv = map_uv(in.uv, in.uv1, UV_OCCLUSION);
            s.occlusion = textureSampleBias(orm_texture, material_sampler, ao_uv, texture_mip_bias()).r;
        }
        s.roughness *= orm.g;
        s.metallic *= orm.b;
    }
    s.emissive = material.emissive.rgb;
    if material.maps.z != 0u {
        s.emissive *= textureSampleBias(emissive_texture, material_sampler, map_uv(in.uv, in.uv1, UV_EMISSIVE), texture_mip_bias()).rgb;
    }
    s.unlit = material.emissive.w != 0.0;
    if MATERIAL_LAYERS {
        // Here, not in `fill_layers`: see `ScreenSteps`.
        let steps = ScreenSteps(dpdx(in.world), dpdy(in.world), dpdx(in.uv), dpdy(in.uv), dpdx(in.uv1), dpdy(in.uv1));
        // LAYER_DIRECTION_IN
        fill_layers(s, in.uv, in.uv1, steps, geometric, in.normal);
    }
    // Per model: lit and dark copies of one mesh and material.
    ponko_instance_emissive_value = in.emissive;
    // INSTANCE_CUSTOM_IN
    s.emissive *= in.emissive;
    // The material's (`MaterialDesc::light_through`), or what `surface` sets.
    ponko_translucency_value = vec3<f32>(0.0);
    if !MATERIAL_LAYERS {
        ponko_translucency_value = s.albedo * material.layers[2].w;
    }
    ponko_specular_occlusion_value = 1.0;
    s = surface(s);
    s = ponko_weathered(s, geometric);
    s.roughness = clamp(s.roughness, 0.03, 1.0);
    s.metallic = clamp(s.metallic, 0.0, 1.0);
    return s;
}

// A number in 0..1 for lattice point `i`, repeating every `n` points.
fn ponko_weather_hash(i: vec2<f32>, n: f32) -> f32 {
    let w = vec2<u32>(i - floor(i / n) * n);
    var h = (w.x * 0x27d4eb2du) ^ (w.y * 0x165667b1u + 0x9e3779b9u);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    return f32((h ^ (h >> 15u)) >> 8u) / 16777216.0;
}

// Smooth value noise in 0..1 over cells `cell` metres wide that repeats
// every 1,024 m (the render origin's grid), so a pattern fixed to the
// world stays put when camera-relative rendering moves its origin.
fn ponko_weather_noise(xz: vec2<f32>, cell: f32) -> f32 {
    let n = round(1024.0 / cell);
    let p = xz / cell;
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let a = ponko_weather_hash(i, n);
    let b = ponko_weather_hash(i + vec2<f32>(1.0, 0.0), n);
    let c = ponko_weather_hash(i + vec2<f32>(0.0, 1.0), n);
    let d = ponko_weather_hash(i + vec2<f32>(1.0, 1.0), n);
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// The rain and snow on a surface whose material has weathering
// (`MaterialDesc::weathering`, `material.uv_transform[1].w`): wet, it
// darkens (less where it is metal) and turns glossy, most on its upward
// faces, where water lies; snow settles on its upward faces, in patches
// while thin, filling in the surface's bumps. `geometric`: the face's
// normal before any normal map. Each amount is scaled by the
// precipitation's map at the surface, and none of it is under a roof
// (`ponko_weather_on`).
fn ponko_weathered(s_in: Surface, geometric: vec3<f32>) -> Surface {
    var s = s_in;
    let k = material.uv_transform[1].w;
    if k <= 0.0 || drawing_shadows() || s.unlit || (frame.weather.y <= 0.0 && frame.weather.z <= 0.0) {
        return s;
    }
    let weather = ponko_weather_on(s.world, geometric) * k;
    let up = smoothstep(0.3, 0.85, geometric.y);
    // Patches first in hollows of the noise, then everywhere.
    let lumps = 0.65 * ponko_weather_noise(s.world.xz, 1.7) + 0.35 * ponko_weather_noise(s.world.xz, 0.37);
    let threshold = lumps * 0.8;
    // It holds on steep faces too, such as the sides of a fir, in patches.
    let holds = smoothstep(0.1, 0.6, geometric.y);
    let snow = smoothstep(threshold, threshold + 0.2, weather.z * holds);
    let wet = weather.y * (1.0 - snow);
    let porous = 1.0 - s.metallic;
    s.albedo *= 1.0 - 0.5 * wet * porous;
    s.roughness = mix(s.roughness, s.roughness * mix(0.45, 0.15, up), wet);
    s.albedo = mix(s.albedo, vec3<f32>(0.86, 0.89, 0.93), snow);
    s.roughness = mix(s.roughness, 0.8, snow);
    s.metallic = mix(s.metallic, 0.0, snow);
    s.normal = normalize(mix(s.normal, geometric, snow));
    return s;
}

// The depth prepass and the shadow map of cut-out materials (Blend::Cutout):
// depth only, minus the pixels their alpha cuts out. Solid materials use no
// fragment shader there.
@fragment
fn fs_depth(in: VertexOut, @builtin(front_facing) front: bool) {
    if surface_at(in, front).alpha < alpha_cutoff() {
        discard;
    }
}

// The same for crossfading instances (see `fade_keeps`).
@fragment
fn fs_depth_fade(in: VertexOut, @builtin(front_facing) front: bool) {
    if !fade_keeps(in.fade, in.clip.xy) {
        discard;
    }
    if surface_at(in, front).alpha < alpha_cutoff() {
        discard;
    }
}

// Alpha to coverage (cut-out materials with multisampling): the alpha
// sharpened to a ramp about a pixel wide around the cutoff, so the edge gets
// partial coverage instead of a hard cut. Called in uniform control flow.
fn coverage(alpha: f32) -> f32 {
    return clamp((alpha - alpha_cutoff()) / max(fwidth(alpha), 0.0001) + 0.5, 0.0, 1.0);
}

// The depth prepass of cut-out materials with multisampling: the alpha goes
// to coverage (the color target isn't written).
@fragment
fn fs_depth_coverage(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, coverage(surface_at(in, front).alpha));
}

@fragment
fn fs_depth_coverage_fade(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let a = coverage(surface_at(in, front).alpha);
    if !fade_keeps(in.fade, in.clip.xy) {
        discard;
    }
    return vec4<f32>(0.0, 0.0, 0.0, a);
}

// Opaque cut-outs with multisampling: the same coverage as their prepass, so
// the depth test keeps exactly the samples it wrote.
@fragment
fn fs_main_coverage(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let dp_x = dpdx(in.world);
    let dp_y = dpdy(in.world);
    let a = coverage(surface_at(in, front).alpha);
    return vec4<f32>(opaque_color(in, front, dp_x, dp_y).rgb, a);
}

@fragment
fn fs_main_coverage_fade(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let dp_x = dpdx(in.world);
    let dp_y = dpdy(in.world);
    let a = coverage(surface_at(in, front).alpha);
    if !fade_keeps(in.fade, in.clip.xy) {
        discard;
    }
    return vec4<f32>(opaque_color(in, front, dp_x, dp_y).rgb, a);
}

// The depth prepass and shadow map of a crossfading instance of a solid
// material: only the dither.
@fragment
fn fs_fade(in: VertexOut) {
    if !fade_keeps(in.fade, in.clip.xy) {
        discard;
    }
}

// ---- Screen-space reflections' normals ----
// With reflections on, the depth prepass also says which way each pixel
// faces, in a color target of its own (location 1 with multisampling,
// beside the cut-outs' coverage target; location 0 without): the normal
// the opaque pass lights it with, normal maps, `surface` and decals
// included, so the trace's rays leave as the opaque pass reflects (see
// ssr.wgsl). Each surface is drawn once: the prepass writes the depth and
// the normal together, and the nearest surface's normal is what is left.
// Red, green and blue: the normal, each axis -1 to 1 in 10 bits with 0
// exact. Multisampling averages a pixel's samples: two surfaces' normals,
// or one and the clear value (all 0), average to shorter than 1, which the
// trace can tell. Alpha, in two bits: 0 where nothing was drawn (and where
// a GPU-path crowd or a solid stencil material is: the trace keeps the
// depth's normal and traces), 1/3 where the surface is too rough to show
// reflections (see `ponko_shows_reflections`: no ray), 2/3 where it is
// glossy.
fn reflection_normal(n: vec3<f32>, shows: bool) -> vec4<f32> {
    return vec4<f32>((n * 511.0 + 512.0) / 1023.0, select(1.0 / 3.0, 2.0 / 3.0, shows));
}

// Whether anybody could see what is on screen in surface `s`: at least 3.5%
// of it, after `environment_light` fades it out by roughness 0.6 and the
// surface reflects its share. Stone or wood of roughness 0.5 seen from
// above reflects 4%, a third of it from the screen: a ray there costs as
// much as a mirror's and shows nothing. Seen at a grazing angle it reflects
// more, a metal does from everywhere, and up to roughness 0.4 everything
// passes.
fn ponko_shows_reflections(s: Surface) -> bool {
    let roughness = clamp(s.roughness, 0.03, 1.0);
    if roughness >= 0.6 { return false; }
    // A clear coat reflects by its own roughness.
    if MATERIAL_LAYERS { return true; }
    let color = mix(vec3<f32>(0.04), s.albedo, clamp(s.metallic, 0.0, 1.0));
    let facing = max(color.r, max(color.g, color.b));
    // Fresnel, with the rough surface's lower rise toward grazing angles.
    let away = 1.0 - clamp(dot(s.normal, s.view), 0.0, 1.0);
    let share = facing + max(1.0 - roughness - facing, 0.0) * pow(away, 5.0);
    return share * (1.0 - smoothstep(0.35, 0.6, roughness)) >= 0.035;
}

// The reflections' normal of surface `s` (`surface_at(in, front)`).
fn reflection_of(s_in: Surface, in: VertexOut, front: bool, dp_x: vec3<f32>, dp_y: vec3<f32>) -> vec4<f32> {
    var geometric = normalize(in.normal);
    if !front {
        geometric = -geometric;
    }
    let s = apply_decals(s_in, geometric, in.decal_layers, dp_x, dp_y);
    return reflection_normal(s.normal, ponko_shows_reflections(s));
}

// What the prepass writes where nothing tells the trace a normal (see
// `NO_NORMAL` in ssr.rs).
const NO_NORMAL: vec4<f32> = vec4<f32>(512.0 / 1023.0, 512.0 / 1023.0, 512.0 / 1023.0, 0.0);

// With multisampling: the cut-outs' coverage (only its alpha, which alpha
// to coverage reads; nothing is written there) and the normal.
struct PrepassNormals {
    @location(0) coverage: vec4<f32>,
    @location(1) normal: vec4<f32>,
};

// Solid surfaces, one sample a pixel.
@fragment
fn fs_normals(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return reflection_of(surface_at(in, front), in, front, dpdx(in.world), dpdy(in.world));
}

@fragment
fn fs_normals_fade(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let n = reflection_of(surface_at(in, front), in, front, dpdx(in.world), dpdy(in.world));
    if !fade_keeps(in.fade, in.clip.xy) {
        discard;
    }
    return n;
}

// Cut-out surfaces, one sample a pixel: as `fs_depth`.
@fragment
fn fs_depth_normals(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let s = surface_at(in, front);
    let n = reflection_of(s, in, front, dpdx(in.world), dpdy(in.world));
    if s.alpha < alpha_cutoff() {
        discard;
    }
    return n;
}

@fragment
fn fs_depth_normals_fade(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let s = surface_at(in, front);
    let n = reflection_of(s, in, front, dpdx(in.world), dpdy(in.world));
    if !fade_keeps(in.fade, in.clip.xy) || s.alpha < alpha_cutoff() {
        discard;
    }
    return n;
}

// Solid surfaces with multisampling.
@fragment
fn fs_normals_ms(in: VertexOut, @builtin(front_facing) front: bool) -> PrepassNormals {
    let n = reflection_of(surface_at(in, front), in, front, dpdx(in.world), dpdy(in.world));
    return PrepassNormals(vec4<f32>(0.0), n);
}

@fragment
fn fs_normals_ms_fade(in: VertexOut, @builtin(front_facing) front: bool) -> PrepassNormals {
    let n = reflection_of(surface_at(in, front), in, front, dpdx(in.world), dpdy(in.world));
    if !fade_keeps(in.fade, in.clip.xy) {
        discard;
    }
    return PrepassNormals(vec4<f32>(0.0), n);
}

// Cut-out surfaces with multisampling: as `fs_depth_coverage`.
@fragment
fn fs_depth_coverage_normals(in: VertexOut, @builtin(front_facing) front: bool) -> PrepassNormals {
    let s = surface_at(in, front);
    let n = reflection_of(s, in, front, dpdx(in.world), dpdy(in.world));
    return PrepassNormals(vec4<f32>(0.0, 0.0, 0.0, coverage(s.alpha)), n);
}

@fragment
fn fs_depth_coverage_normals_fade(in: VertexOut, @builtin(front_facing) front: bool) -> PrepassNormals {
    let s = surface_at(in, front);
    let n = reflection_of(s, in, front, dpdx(in.world), dpdy(in.world));
    let a = coverage(s.alpha);
    if !fade_keeps(in.fade, in.clip.xy) {
        discard;
    }
    return PrepassNormals(vec4<f32>(0.0, 0.0, 0.0, a), n);
}

// GPU-path crowds: no normal (the trace keeps the depth's), over whatever
// they hide: solid ones, cut-out ones as `fs_depth`, and with
// multisampling as `fs_depth_coverage`.
@fragment
fn fs_no_normal() -> @location(0) vec4<f32> {
    return NO_NORMAL;
}

@fragment
fn fs_no_normal_fade(in: VertexOut) -> @location(0) vec4<f32> {
    if !fade_keeps(in.fade, in.clip.xy) {
        discard;
    }
    return NO_NORMAL;
}

@fragment
fn fs_depth_no_normal(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if surface_at(in, front).alpha < alpha_cutoff() {
        discard;
    }
    return NO_NORMAL;
}

@fragment
fn fs_depth_no_normal_fade(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let alpha = surface_at(in, front).alpha;
    if !fade_keeps(in.fade, in.clip.xy) || alpha < alpha_cutoff() {
        discard;
    }
    return NO_NORMAL;
}

@fragment
fn fs_no_normal_ms() -> PrepassNormals {
    return PrepassNormals(vec4<f32>(0.0), NO_NORMAL);
}

@fragment
fn fs_no_normal_ms_fade(in: VertexOut) -> PrepassNormals {
    if !fade_keeps(in.fade, in.clip.xy) {
        discard;
    }
    return PrepassNormals(vec4<f32>(0.0), NO_NORMAL);
}

@fragment
fn fs_depth_coverage_no_normal(in: VertexOut, @builtin(front_facing) front: bool) -> PrepassNormals {
    return PrepassNormals(vec4<f32>(0.0, 0.0, 0.0, coverage(surface_at(in, front).alpha)), NO_NORMAL);
}

@fragment
fn fs_depth_coverage_no_normal_fade(in: VertexOut, @builtin(front_facing) front: bool) -> PrepassNormals {
    let a = coverage(surface_at(in, front).alpha);
    if !fade_keeps(in.fade, in.clip.xy) {
        discard;
    }
    return PrepassNormals(vec4<f32>(0.0, 0.0, 0.0, a), NO_NORMAL);
}

// The opaque pass's contact shadow at this pixel (see opaque_color).
var<private> contact_shadow: f32 = 0.0;

fn shade(s: Surface) -> vec3<f32> {
    if s.unlit { return s.albedo + s.emissive; }
    let n = s.normal;
    let f0 = mix(vec3<f32>(0.04), s.albedo, s.metallic);
    var sun = 0.0;
    let facing_sun = dot(n, frame.sun_dir.xyz) > 0.0;
    let translucent = any(ponko_translucency_value > vec3<f32>(0.0));
    if facing_sun || translucent || (MATERIAL_LAYERS && (transmission.diffuse > 0.0 || transmission.scatter > 0.0)) {
        sun = sunlight(s.world, select(-n, n, facing_sun)) * (1.0 - contact_shadow);
    }
    let toon = ponko_toon();
    if toon.x > 0.0 {
        // What a shadow leaves of the sun (`Lighting::shadow_strength`) stays.
        let shade_left = 1.0 - frame.sun_color.w;
        let lit = (sun - shade_left) / max(1.0 - shade_left, 1e-3);
        sun = select(0.0, mix(shade_left, 1.0, ponko_toon_shadow(lit, toon)), sun > 0.0);
    }
    var direct = direct_light(s, frame.sun_dir.xyz, frame.sun_color.rgb * sun) + punctual_light(s);

    bounced_light = gi_light(s.world, n, s.view);
    // Baked light: a lightmap always, the probes where the real-time
    // probes don't reach.
    let baked = baked_light(s.world, n, s.uv1);
    if baked.a > 0.0 && (baked_entry > 0.5 || bounced_light.a <= 0.0) {
        bounced_light = baked;
    }
    let ambient = environment_light(s, f0);
    if translucent {
        direct += ponko_translucent_light(s, sun);
    }

    // Linear HDR light; the post pass maps it to the screen.
    return direct + ambient + s.emissive + ponko_toon_rim(s, sun, toon);
}

// Opaque: the prepass already cut the cut-outs.
@fragment
fn fs_main(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    // Screen derivatives need uniform control flow: taken before any branch.
    return opaque_color(in, front, dpdx(in.world), dpdy(in.world));
}

// Opaque, for crossfading instances (see `fade_keeps`).
@fragment
fn fs_main_fade(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let dp_x = dpdx(in.world);
    let dp_y = dpdy(in.world);
    if !fade_keeps(in.fade, in.clip.xy) {
        discard;
    }
    return opaque_color(in, front, dp_x, dp_y);
}

// The view model's cut-out held items without multisampling: in no
// prepass, so they cut their own holes and write their own depth.
@fragment
fn fs_main_cutout(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let dp_x = dpdx(in.world);
    let dp_y = dpdy(in.world);
    if surface_at(in, front).alpha < alpha_cutoff() {
        discard;
    }
    return opaque_color(in, front, dp_x, dp_y);
}

@fragment
fn fs_main_cutout_fade(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let dp_x = dpdx(in.world);
    let dp_y = dpdy(in.world);
    // Sampled before the branch: `a || f()` only calls f where a is false,
    // non-uniform control flow, where WebGPU's WGSL forbids textureSample.
    let alpha = surface_at(in, front).alpha;
    if !fade_keeps(in.fade, in.clip.xy) || alpha < alpha_cutoff() {
        discard;
    }
    return opaque_color(in, front, dp_x, dp_y);
}

fn opaque_color(in: VertexOut, front: bool, dp_x: vec3<f32>, dp_y: vec3<f32>) -> vec4<f32> {
    var s = surface_at(in, front);
    var geometric = normalize(in.normal);
    if !front {
        geometric = -geometric;
    }
    s = apply_decals(s, geometric, in.decal_layers, dp_x, dp_y);
    ponko_shaft_pass_share = ponko_light_shaft_read(s.world, true);
    baked_entry = in.lightmap;
    baked_face = geometric;
    s.roughness = clamp(s.roughness, 0.03, 1.0);
    s.metallic = clamp(s.metallic, 0.0, 1.0);
    // The opaque pass uses the otherwise unused scene-color slot for GTAO
    // occlusion (zero in the no-scene stand-in). Transparent passes retain
    // the actual scene color and never sample it as occlusion.
    // Green holds the contact shadow, which blocks only the sun.
    let ao_at = clamp(vec2<i32>(s.screen), vec2<i32>(0), vec2<i32>(textureDimensions(scene_color_texture)) - 1);
    let screen = textureLoad(scene_color_texture, ao_at, 0);
    s.occlusion *= 1.0 - screen.r;
    contact_shadow = screen.g;
    // Blue marks screen-space reflections in a second level, at half size;
    // alpha is their cone's spread (see ssr.wgsl), unless the spread image
    // has a slot of its own.
    if screen.b > 0.5 && s.roughness < 0.6 {
        let filtered = reflection_at(s.screen, s.roughness, reflection_spread(s.screen));
        screen_reflection = vec4<f32>(filtered.rgb / max(filtered.a, 0.00001), filtered.a);
    }
    // A little over 1 says that no outlines are drawn round it (see
    // outline.wgsl); everything else takes it as covered whole.
    let covered = select(1.0, 1.0625, (material.layer_info.z >> 31u) != 0u);
    let color = vec4<f32>(fog(shade(s), s.world), covered);
    // A probe's view of the back of a one-sided surface: dark, and marked,
    // for the probe to know it is inside something (see gi_update.wgsl).
    // Every other pass culls it.
    if !front && (material.layer_info.z & 4u) != 0u && frame.gi[0].x > 0.5 {
        return vec4<f32>(0.0, 0.0, 0.0, ponko_gi_back_face);
    }
    return color;
}

// Transparent: blended over what's behind it (premultiplied alpha).
@fragment
fn fs_transparent(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return transparent_color(in, front);
}

@fragment
fn fs_transparent_fade(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if !fade_keeps(in.fade, in.clip.xy) {
        discard;
    }
    return transparent_color(in, front);
}

// The part of a material with `InFront::Faint` that something hides: the
// same color at the share it asks for.
@fragment
fn ponko_fs_covered(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return ponko_covered_color(in, front);
}

@fragment
fn ponko_fs_covered_fade(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if !fade_keeps(in.fade, in.clip.xy) {
        discard;
    }
    return ponko_covered_color(in, front);
}

fn ponko_covered_color(in: VertexOut, front: bool) -> vec4<f32> {
    let share = f32((material.layer_info.z >> 8u) & 255u) / 255.0;
    return transparent_color(in, front) * share;
}

fn transparent_color(in: VertexOut, front: bool) -> vec4<f32> {
    let s = surface_at(in, front);
    ponko_shaft_pass_share = ponko_light_shaft_read(s.world, false);
    baked_entry = in.lightmap;
    baked_face = select(-1.0, 1.0, front) * normalize(in.normal);
    if frame.fog_color.w > 0.0 && s.roughness < 0.6 {
        screen_reflection = transparent_reflection(s);
    }
    if MATERIAL_LAYERS && !s.unlit && material.layers[5].x > 0.0 {
        let coverage = material.layer_info.w;
        if coverage == 2u && s.alpha < 0.5 {
            discard;
        }
        let alpha = select(1.0, s.alpha, coverage == 1u || coverage == 3u);
        if coverage == 3u {
            return ponko_additive_color(shade(s) + specular_transmission(s), s.world, alpha);
        }
        let lit = fog(shade(s), s.world) + specular_transmission(s);
        return vec4<f32>(lit * alpha, alpha);
    }
    if material.layer_info.w == 3u {
        return ponko_additive_color(shade(s), s.world, s.alpha);
    }
    return vec4<f32>(fog(shade(s), s.world) * s.alpha, s.alpha);
}

// `Blend::Additive`: the light is added to what is behind it. With the
// pass's premultiplied blending (source + destination * (1 - source alpha))
// an alpha of 0 keeps the destination whole. Fog dims the light with
// distance (what fog leaves of it) without adding its own color.
fn ponko_additive_color(lit: vec3<f32>, world: vec3<f32>, alpha: f32) -> vec4<f32> {
    let through_fog = fog(lit, world) - fog(vec3<f32>(0.0), world);
    return vec4<f32>(max(through_fog, vec3<f32>(0.0)) * alpha, 0.0);
}

// ---- Screen-space reflections on transparent surfaces ----
// With `Post::ssr_transparent` (the strength in frame.fog_color.w, how far
// a ray looks in frame.night.w), a glossy transparent surface such as water
// or glass marches its reflected ray across the opaque scene behind it: the
// depth and color the split transparent pass copies (see scene_color). 24
// jittered steps in screen space (in the offscreen test, 32 drew slightly
// smoother edges, 16 ragged ones); where a step went behind something, 4
// halvings find the surface, and it's a hit unless the ray passed farther
// behind it than it is thought to be thick. It shows the opaque scene of this
// frame, sharp (no cone blur: `environment_light` fades reflections out on
// rough surfaces anyway), fading out toward the screen's edges and the end
// of the ray. Other transparent surfaces are not in it.
fn transparent_reflection(s: Surface) -> vec4<f32> {
    let ray = reflect(-s.view, s.normal);
    var reach = frame.night.w;
    let start = frame.view_proj * vec4<f32>(s.world, 1.0);
    var end = frame.view_proj * vec4<f32>(s.world + ray * reach, 1.0);
    // A ray toward the camera stops before it passes the near plane.
    let nearest = start.w * 0.1;
    if end.w < nearest {
        let t = (start.w - nearest) / (start.w - end.w);
        reach *= t;
        end = mix(start, end, t);
    }
    let size = frame.screen.xy;
    let a = vec3<f32>(start.xy / start.w * vec2<f32>(0.5, -0.5) + 0.5, start.z / start.w);
    let b = vec3<f32>(end.xy / end.w * vec2<f32>(0.5, -0.5) + 0.5, end.z / end.w);
    let far = s.world + ray * reach;
    // Positions over w and 1 / w change linearly across the screen.
    let world_a = vec4<f32>(s.world, 1.0) / start.w;
    let world_b = vec4<f32>(far, 1.0) / end.w;
    let jitter = hash2(s.screen);
    var before = 0.0;
    var hit = -1.0;
    var previous = s.world;
    // How far away what the ray was last behind is, with its thickness
    // (0 in front of everything).
    var past = 0.0;
    for (var i = 0u; i < 24u; i++) {
        let k = (f32(i) + jitter) / 24.0;
        let p = mix(a, b, k);
        if any(p.xy < vec2<f32>(0.0)) || any(p.xy > vec2<f32>(1.0)) {
            break;
        }
        let h = mix(world_a, world_b, k);
        let point = h.xyz / h.w;
        let step = distance(point, previous);
        // Reversed depth: the opaque scene is nearer than the ray where its
        // depth is greater.
        if opaque_depth_at(p.xy * size) > p.z {
            let here = scene_distance(p.xy * size);
            // What it went behind first, then, if it passed behind that,
            // what's beyond.
            for (var n = 0; n < 2 && hit < 0.0 && here > past; n++) {
                var low = before;
                var high = k;
                for (var j = 0; j < 4; j++) {
                    let middle = 0.5 * (low + high);
                    let q = mix(a, b, middle);
                    if opaque_depth_at(q.xy * size) > q.z && scene_distance(q.xy * size) > past {
                        high = middle;
                    } else {
                        low = middle;
                    }
                }
                // How far the ray goes where the halvings leave open. Out
                // from behind something, it may have met what's beyond
                // anywhere within the step.
                let under = mix(world_a, world_b, low);
                let over = mix(world_a, world_b, high);
                var open = distance(under.xyz / under.w, over.xyz / over.w);
                if past > 0.0 {
                    open = step;
                    // Two pixels in: the nearer thing's smoothed edge has
                    // some of its color.
                    let inside = high + 2.0 / max(length((b.xy - a.xy) * size), 0.0001);
                    let q = mix(a, b, inside);
                    if opaque_depth_at(q.xy * size) > q.z && scene_distance(q.xy * size) > past {
                        high = inside;
                    }
                }
                let at = mix(a, b, high).xy * size;
                let there = mix(world_a, world_b, high);
                let found = scene_distance(at);
                let thickness = 0.1 + 0.02 * found;
                if distance(there.xyz / there.w, scene_position(at)) < thickness + 2.0 * open {
                    hit = high;
                }
                past = found + thickness;
            }
            if hit >= 0.0 {
                break;
            }
            past = here + 0.1 + 0.02 * here;
        } else {
            past = 0.0;
        }
        before = k;
        previous = point;
    }
    if hit < 0.0 {
        return vec4<f32>(0.0);
    }
    let p = mix(a, b, hit);
    let h = mix(world_a, world_b, hit);
    let travelled = distance(h.xyz / h.w, s.world) / max(reach, 0.0001);
    let edge = max(abs(p.x - 0.5), abs(p.y - 0.5)) * 2.0;
    let fade = (1.0 - smoothstep(0.9, 1.0, edge)) * (1.0 - smoothstep(0.8, 1.0, travelled));
    return vec4<f32>(scene_color(p.xy * size), fade * min(frame.fog_color.w, 1.0));
}

// The opaque scene's depth at a pixel (reversed: 0 is the far plane).
fn opaque_depth_at(screen: vec2<f32>) -> f32 {
    let at = min(vec2<i32>(screen), vec2<i32>(textureDimensions(scene_depth_texture)) - 1);
    return textureLoad(scene_depth_texture, at, 0);
}

// ---- Motion vectors (temporal antialiasing) ----
// Models that moved since last frame are drawn again, over the depth the
// opaque pass left, to say where each pixel was: the same vertices through
// last frame's model matrix, with `vertex` run as of the last frame (its
// `frame.time` and `items` are last frame's, see `motion_past_time`). A
// skinned or morphing model whose pose changed brings its last pose's
// positions in `previous_position`; every other mesh brings its own
// positions again. A buffer-driven mesh (see `Vertex.instance_index`) reads
// the last frame's elements only when its buffer keeps them; otherwise both
// runs see the same element and it moves with its entity.
struct VelocityIn {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) m0: vec4<f32>,
    @location(4) m1: vec4<f32>,
    @location(5) m2: vec4<f32>,
    @location(6) m3: vec4<f32>,
    @location(7) color: vec4<f32>,
    @location(8) vertex_color: vec4<f32>,
    @location(9) uv1: vec2<f32>,
    @location(10) p0: vec4<f32>,
    @location(11) p1: vec4<f32>,
    @location(12) p2: vec4<f32>,
    @location(13) p3: vec4<f32>,
    @location(14) previous_position: vec3<f32>,
};

struct VelocityOut {
    // The same position as `vs_main`, so depth matches exactly.
    @builtin(position) @invariant clip: vec4<f32>,
    // Previous camera, with the previous object transforms (`before`) and
    // as the depth's reprojection sees the current ones (`rigid`).
    @location(0) before: vec4<f32>,
    @location(1) rigid: vec4<f32>,
};

@vertex
fn vs_velocity(in: VelocityIn) -> VelocityOut {
    var a: VertexIn;
    a.instance_index = in.instance_index;
    a.position = in.position;
    a.normal = in.normal;
    a.uv = in.uv;
    a.m0 = in.m0;
    a.m1 = in.m1;
    a.m2 = in.m2;
    a.m3 = in.m3;
    a.color = in.color;
    a.vertex_color = in.vertex_color;
    a.uv1 = in.uv1;
    var b = a;
    b.m0 = in.p0;
    b.m1 = in.p1;
    b.m2 = in.p2;
    b.m3 = in.p3;
    b.position = in.previous_position;
    let now = world_vertex(a);
    let before = world_vertex_before(b);
    var out: VelocityOut;
    // Drawn where `vs_main` draws it; the last frame's point is where it was
    // (what the history shows there), as `ponko_drawn_position` keeps it on screen.
    let drawn = ponko_drawn_position(now);
    out.clip = ponko_pixel_corner(frame.view_proj * vec4<f32>(drawn, 1.0));
    out.rigid = frame.reprojection * vec4<f32>(drawn, 1.0);
    out.before = frame.previous_view_proj * vec4<f32>(before.position, 1.0);
    return out;
}

// `world_vertex` as of the last frame: `vertex` reads its time and buffer.
fn world_vertex_before(in: VertexIn) -> Vertex {
    motion_past_time = true;
    motion_past_items = true;
    let v = world_vertex(in);
    motion_past_time = false;
    motion_past_items = false;
    return v;
}

// Models whose matrix and pose held still, drawn with a shader whose
// `vertex` reads the last frame (wind, waves, a buffer that keeps its last
// frame): from the frame's own instances, `vertex` run as of this frame
// and the last. Models that also moved are drawn by `vs_velocity` after,
// over these.
@vertex
fn vs_velocity_still(input: VertexIn) -> VelocityOut {
    return ponko_still_velocity_vertex(entry_input(input, input.instance_index));
}

// `vs_velocity_still` once its entry point has read the input.
fn ponko_still_velocity_vertex(in: VertexIn) -> VelocityOut {
    // INSTANCE_CUSTOM_READ
    let now = world_vertex(in);
    let before = world_vertex_before(in);
    var out: VelocityOut;
    // Drawn where `vs_main` draws it; the last frame's point is where it was
    // (what the history shows there), as `ponko_drawn_position` keeps it on screen.
    let drawn = ponko_drawn_position(now);
    out.clip = ponko_pixel_corner(frame.view_proj * vec4<f32>(drawn, 1.0));
    out.rigid = frame.reprojection * vec4<f32>(drawn, 1.0);
    out.before = frame.previous_view_proj * vec4<f32>(before.position, 1.0);
    return out;
}

// Object-only correction to backward history lookup in texture coordinates,
// minus the camera-only motion; static pixels keep the clear value zero.
@fragment
fn fs_velocity(in: VelocityOut) -> @location(0) vec2<f32> {
    if in.before.w <= 1e-5 || in.rigid.w <= 1e-5 {
        return vec2<f32>(0.0);
    }
    let a = in.rigid.xy / in.rigid.w;
    let b = in.before.xy / in.before.w;
    return vec2<f32>((b.x - a.x) * 0.5, (a.y - b.y) * 0.5);
}

// The tangent of the cone around the mirror direction that holds most of
// the light a surface of `roughness` reflects: the angle that holds 0.244
// of a Phong lobe of the specular power that matches its GGX lobe (alpha,
// roughness squared). 0.001 for a mirror's 0.03, 0.05 at 0.2, 0.19 at 0.4.
fn reflection_cone(roughness: f32) -> f32 {
    let a = roughness * roughness;
    let power = 2.0 / max(a * a, 0.000001) - 2.0;
    let c = pow(0.244, 1.0 / (power + 1.0));
    return sqrt(max(1.0 - c * c, 0.0)) / c;
}

// The reflection cone's spread at full-size pixel `pixel`: read from the
// half-size spread image (see ssr.wgsl), where the device has a texture
// slot for it. Without one, the engine replaces these lines with a function
// that reads the copy in the screen image's first level.
// ---- reflection spread image: begin ----
@group(2) @binding(3) var reflection_spread_texture: texture_2d<f32>;
fn reflection_spread(pixel: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(reflection_spread_texture));
    return textureLoad(reflection_spread_texture, min(vec2<i32>(pixel) / 2, size - 1), 0).r;
}
// ---- reflection spread image: end ----

// The light shafts' share at `world` (see `fog_in_sun`), from their own
// pass (`LightShaftMode::Half` and `Quarter`, see shafts.wgsl), on a
// `solid` surface or a see-through one, or -1 where this frame has none
// (its 1x1 stand-in is bound) or it says too little: the fog marches it.
// Without a texture slot for the image, the engine replaces these lines
// with a function that always returns -1.
// ---- light shaft image: begin ----
@group(2) @binding(4) var ponko_light_shaft_texture: texture_2d<u32>;
// The two halves in `bits`, low first, decoded by hand: unpack2x16float
// needs a capability GLSL ES 3.0 translation doesn't have.
fn ponko_shaft_halves(bits: u32) -> vec2<f32> {
    var out: vec2<f32>;
    for (var i = 0u; i < 2u; i++) {
        let h = (bits >> (16u * i)) & 0xFFFFu;
        let e = (h >> 10u) & 0x1Fu;
        let m = h & 0x3FFu;
        // The sums and lengths are never negative or infinite: no sign,
        // and subnormals are tiny sums.
        out[i] = select(bitcast<f32>(((e + 112u) << 23u) | (m << 13u)), f32(m) * 5.9604645e-8, e == 0u);
    }
    return out;
}
fn ponko_light_shaft_read(world: vec3<f32>, solid: bool) -> f32 {
    // No shafts or no fog: nothing to read (before touching the image).
    if frame.fog.w <= 0.0 || frame.fog.x <= 0.0 {
        return -1.0;
    }
    let size = vec2<i32>(textureDimensions(ponko_light_shaft_texture));
    if size.x <= 1 {
        return -1.0;
    }
    let ray = world - frame.camera.xyz;
    let span = max(length(ray), 1e-6);
    // The fog's optical depth up to `world`, and up to where the shadows
    // end, as `fog_along` has them.
    let rise = ray.y * frame.fog.z;
    let optical = ponko_height_fog(span, rise);
    let q = min(span, frame.shadow.w);
    let optical_q = ponko_height_fog(q, rise * q / span);
    // The four blocks around this pixel, each weighted by how near it is
    // and how near its ray's end is to `world`. A block whose ray stops
    // short of `world` (a nearer surface fills it) says nothing about it.
    // A block whose ray ends near `world` says the most: a solid surface
    // reads only those, and marches itself where there are none (a thin
    // object in front of a far one, at the edges of what is in front);
    // a see-through layer, in front of the surfaces the rays end at,
    // reads the sum part of the way along them.
    let clip = frame.view_proj * vec4<f32>(world, 1.0);
    let pixel = (clip.xy / clip.w * vec2<f32>(0.5, -0.5) + 0.5) * frame.screen.xy;
    let scale = round(frame.screen.x / f32(size.x));
    let u = pixel / scale - 0.5;
    let base = vec2<i32>(floor(u));
    let f = u - floor(u);
    var lit = 0.0;
    var weight = 0.0;
    var lit_end = 0.0;
    var weight_end = 0.0;
    for (var corner = 0; corner < 4; corner++) {
        let o = vec2<i32>(corner & 1, corner >> 1u);
        let texel = textureLoad(ponko_light_shaft_texture, clamp(base + o, vec2<i32>(0), size - 1), 0);
        let last = ponko_shaft_halves(texel.w);
        let reach = min(last.y, frame.shadow.w);
        if q > reach * 1.01 + 0.01 {
            continue;
        }
        let near = select(1.0 - f, f, o == vec2<i32>(1));
        let w = near.x * near.y / (1.0 + 4.0 * (reach - min(q, reach)) / max(q, 1e-3)) + 1e-6;
        // The sunlit fog along its ray, at seven points (at (k/7)^2 of
        // it, see shafts.wgsl): interpolated at q.
        let ab = ponko_shaft_halves(texel.x);
        let cd = ponko_shaft_halves(texel.y);
        let ef = ponko_shaft_halves(texel.z);
        var at = array<f32, 8>(0.0, ab.x, ab.y, cd.x, cd.y, ef.x, ef.y, last.x);
        // Linear between the two points around q, by distance.
        let share = clamp(q / max(reach, 1e-6), 0.0, 1.0);
        let i = min(u32(sqrt(share) * 7.0), 6u);
        let d0 = f32(i * i) / 49.0;
        let d1 = f32((i + 1u) * (i + 1u)) / 49.0;
        let sum = mix(at[i], at[i + 1u], clamp((share - d0) / (d1 - d0), 0.0, 1.0));
        lit += w * sum;
        weight += w;
        if reach <= q * 1.25 + 0.01 {
            lit_end += w * sum;
            weight_end += w;
        }
    }
    if weight_end > 0.0 {
        lit = lit_end;
        weight = weight_end;
    } else if solid {
        weight = 0.0;
    }
    if weight <= 0.0 {
        return -1.0; // no block says enough about it: march here
    }
    // Past the shadows, the fog is all in sun.
    let beyond = max(exp(-optical_q) - exp(-optical), 0.0);
    return clamp((lit / weight + beyond) / max(1.0 - exp(-optical), 1e-5), 0.0, 1.0);
}
// ---- light shaft image: end ----

// The screen-space reflections at full-size pixel `pixel` of a surface of
// `roughness` whose ray's cone spreads by `spread` (see ssr.wgsl):
// confidence-premultiplied radiance, blurred over the cone's footprint,
// its tangent times the spread, in full-size pixels. A reflection that
// starts close to what it shows stays sharp on a rough surface; one that
// travels far blurs. A pixel of level n is 2^n full-size pixels wide.
fn reflection_at(pixel: vec2<f32>, roughness: f32, spread: f32) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(scene_color_texture));
    let last = min(5.0, floor(log2(max(size.x, size.y))));
    let cone = reflection_cone(roughness);
    var footprint = cone * spread;
    if footprint > 4.0 {
        // The mean over the blur's own width: beside a lamp's reflection,
        // the wall's behind it blurs wider, and the jump from one to the
        // other would outline the lamp.
        var sum = spread;
        for (var i = 0; i < 8; i++) {
            let angle = f32(i) * 2.39996323;
            let reach = 0.5 * footprint * sqrt((f32(i) + 0.5) / 8.0);
            sum += reflection_spread(clamp(pixel + reach * vec2<f32>(cos(angle), sin(angle)), vec2<f32>(0.0), size - 1.0));
        }
        footprint = cone * sum / 9.0;
    }
    let lod = clamp(log2(max(footprint, 1.0)), 1.0, last);
    if lod < 2.0 {
        // Footprints narrower than a pixel of level 2: four taps of the
        // trace's own level, from one point apart to one of its pixels, so
        // the blur grows smoothly instead of mixing in level 2, which
        // spreads a thin bright detail over four full-size pixels at once.
        let o = lod - 1.0;
        return 0.25 * (reflection_level(pixel + o, 1) + reflection_level(pixel - o, 1)
            + reflection_level(pixel + vec2<f32>(o, -o), 1) + reflection_level(pixel + vec2<f32>(-o, o), 1));
    }
    // A level read linearly blurs over a variance of 1/4 of its pixel's
    // width squared, through the cubic filter over 5/12: the two levels,
    // and how much of each, that together blur as much as level `lod` read
    // linearly.
    let wide = 0.6 * exp2(2.0 * lod);
    let low = i32(floor(0.5 * log2(wide)));
    let share = (wide / exp2(2.0 * f32(low)) - 1.0) / 3.0;
    return mix(ponko_reflection_level_cubic(pixel, low), ponko_reflection_level_cubic(pixel, low + 1), share);
}

// A level of the reflections through a cubic B-spline, in four linear
// lookups. A linear one alone shows a small bright thing as a square
// pyramid, up to 64 pixels wide.
fn ponko_reflection_level_cubic(pixel: vec2<f32>, level: i32) -> vec4<f32> {
    let scale = exp2(f32(level));
    let p = pixel / scale - 0.5;
    let f = fract(p);
    let g = 1.0 - f;
    // The weights of the four pixels along each axis, in two pairs.
    let first = g * g * g / 6.0;
    let last = f * f * f / 6.0;
    let second = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    let before = first + second;
    let after = 1.0 - before;
    let a = (floor(p) - 0.5 + second / before) * scale;
    let b = (floor(p) + 1.5 + last / after) * scale;
    return before.y * (before.x * reflection_level(a, level) + after.x * reflection_level(vec2<f32>(b.x, a.y), level))
        + after.y * (before.x * reflection_level(vec2<f32>(a.x, b.y), level) + after.x * reflection_level(b, level));
}

// Reflection mips contain confidence-premultiplied radiance. Material
// shaders have no sampler of their own to spare: this borrows the sky's
// linear one, which wraps around horizontally, so the lookup stays half a
// pixel inside the edges. A level's pixels are 2^level full-size ones wide
// even where the screen isn't a whole number of them (the rest is cut off):
// placing them by the image's size moved the blur by up to half of one.
fn reflection_level(pixel: vec2<f32>, level: i32) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(scene_color_texture, level));
    let at = clamp(pixel / exp2(f32(level)), vec2<f32>(0.5), size - 0.5);
    return textureSampleLevel(scene_color_texture, sky_sampler, at / size, f32(level));
}
