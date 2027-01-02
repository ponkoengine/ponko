// The 256 x 128 sky occupies the top-left of either its own texture or
// the shared IBL atlas. Filtering must never reach a neighbouring region.
// Longitude is periodic: blend the last and first columns across -X;
// clamping longitude alone would leave a one-texel discontinuity there.
fn sample_sky(image: texture_2d<f32>, linear_sampler: sampler, uv: vec2<f32>) -> vec3<f32> {
    let size = vec2<f32>(256.0, 128.0);
    let dimensions = vec2<f32>(textureDimensions(image));
    let pixel = vec2<f32>(fract(uv.x) * size.x, clamp(uv.y * size.y, 0.5, size.y - 0.5));
    if pixel.x < 0.5 || pixel.x > size.x - 0.5 {
        let first = textureSampleLevel(image, linear_sampler, vec2<f32>(0.5, pixel.y) / dimensions, 0.0).rgb;
        let last = textureSampleLevel(image, linear_sampler, vec2<f32>(size.x - 0.5, pixel.y) / dimensions, 0.0).rgb;
        // Pixel coordinates measure from the region's edge, not its centres.
        return mix(last, first, fract(pixel.x + 0.5));
    }
    return textureSampleLevel(image, linear_sampler, pixel / dimensions, 0.0).rgb;
}

// Instanced 3D meshes: one instance = one Model, lit by a sun (Cook-Torrance
// GGX, metallic-roughness, as glTF) and sky/ground ambient light.
//
// The engine builds each material shader from three parts: this prelude,
// the game's shader (its `vertex` and `surface` functions, when it has
// them) and `mesh_main.wgsl`, which calls them.

const PI: f32 = 3.14159265;

struct ReflectionVolume { center: vec4<f32>, size: vec4<f32>, params: vec4<f32> };

struct Frame {
    view_proj: mat4x4<f32>,
    // World to each shadow cascade's clip space (see `sunlight`).
    sun_view_proj: array<mat4x4<f32>, 4>,
    // In the shadow pass: the cascade being drawn.
    caster_view_proj: mat4x4<f32>,
    camera: vec4<f32>,     // xyz: camera position; w: 0 in shadow maps, else 1
    sun_dir: vec4<f32>,    // xyz: unit vector towards the sun; w: contact-hardening shadow edge width per unit of distance (0: off)
    sun_color: vec4<f32>,  // rgb: linear color times intensity; w: shadow strength (0 to 1)
    sky: vec4<f32>,        // rgb: linear, times ambient intensity (w)
    ground: vec4<f32>,
    shadow: vec4<f32>,     // cascades (0: no shadows), texel size in uv, normal offset in texels, fade distance
    cascade_texel: vec4<f32>, // each cascade's texel size, in world units
    time: vec4<f32>,       // x: seconds since the game started, y: seconds since the last frame; zw: the last drawn frame's xy
    time_seconds: vec2<u32>, // whole elapsed seconds: current and last drawn frame
    time_fraction: vec2<f32>, // fractional elapsed seconds: current and last drawn frame
    inv_view_proj: mat4x4<f32>, // clip space back to the world
    screen: vec4<f32>,     // width and height in pixels, then their inverses
    atmosphere: vec4<f32>, // x: a physical sky (1) or not (0), y: haze, z: cos of the sun's radius, w: stars
    sky_light: vec4<f32>,  // rgb: the sunlight the sky is lit by, w: camera height in km
    fog: vec4<f32>,        // x: density per unit, y: fog height, z: 1 / falloff, w: light shafts
    fog_color: vec4<f32>,  // rgb: linear, without an atmosphere; w: screen-space reflections on transparent surfaces, their strength (0: off)
    night: vec4<f32>,      // rgb: light at night; w: how far those reflections look
    fog_far: vec4<f32>,    // x: distance fog start, y: its end (0: none), z: sun glow, w: sun focus
    cluster_depth: vec4<f32>,
    cluster_view_proj: mat4x4<f32>,
    // World to each point and spot light shadow view's clip space.
    light_view_proj: array<mat4x4<f32>, 24>,
    // Each view's tile in the light shadow atlas, in uv: x, y, side.
    light_rect: array<vec4<f32>, 24>,
    light_shadow: vec4<f32>, // views (0: none), atlas texel size in uv, normal offset in texels, w: sun shadow filter (1 to 4)
    probes: array<ReflectionVolume, 4>,
    // Temporal antialiasing: `view_proj` carries the sub-pixel jitter; these
    // are the camera without it, and last frame's, to tell motion from jitter.
    unjittered_view_proj: mat4x4<f32>,
    previous_view_proj: mat4x4<f32>,
    // The motion pass: where temporal antialiasing's reprojection of this
    // view's depth puts a point of this frame last frame, in clip space.
    // `previous_view_proj` for the world; the view model's held items take
    // the main camera's reprojection of the depth sliver they are drawn in.
    reprojection: mat4x4<f32>,
    jitter: vec4<f32>,     // xy: this frame's jitter in pixels (0 without TAA); z: the mip bias (see texture_mip_bias)
    gi: array<vec4<f32>, 5>, // global illumination's probe grids (see gi.wgsl)
    sky_params: array<vec4<f32>, 4>, // a sky shader's values (`Sky::shader_params`)
    sky_kit: array<vec4<f32>, 8>, // the sky kit's clouds, moon, cloud shadows and sky sun (zero without it)
    fog_tint: array<vec4<f32>, 2>, // the height fog's tint toward the sun and away from it (rgb); [0].w: 1 when either isn't white
    terrain_height: array<vec4<f32>, 2>, // the terrain height map: [0] corner x, corner z, 1 / width, 1 / depth (0 without a map); [1] steps along x, steps along z, the height outside, 0
    render_origin: vec4<f32>, // xyz: camera-relative rendering's render origin (see ponko_render_origin), 0 with it off; w: 0
    weather: vec4<f32>,   // the rain and snow (see ponko_weather): intensity, wetness, snow cover, 0
    // The precipitation map round this view's camera (see ponko_weather_amount):
    // [0] first point x, z, 1 / spacing, 1 with a map; [1] points along x and z.
    weather_map: array<vec4<f32>, 2>,
    weather_amounts: array<vec4<f32>, 64>, // 16 to a row
    // The roofs surfaces are dry under (see ponko_open_sky): [0] corner x, z,
    // 1 / cell (0: none), cells it ends over; [1] columns, rows, added to the
    // heights, first word in the light lists.
    weather_shelter: array<vec4<f32>, 2>,
    baked_probes: vec4<f32>, // xyz: baked lighting's lowest probe (see baked.wgsl); w: 0
    land: vec4<f32>,       // rgb: the land past the end of the level (`Sky::land_color`), linear; w: 0
    toon: vec4<f32>,       // light in steps (see ponko_toon): steps (0: smooth), softness, rim; w: 1 when corners snap to pixels
    outline: array<vec4<f32>, 2>, // see outline.wgsl: [0] rgb, width in pixels; [1] fold in radians, distance, large pixels (1), 0
    // The wind (see ponko_gust): [0] velocity along x and z, gusts, 0; [1] how
    // far its gusts have gone, now and last frame; [2] added to the game's x
    // and z for coordinates that last when the world's origin moves, 0, 0.
    wind: array<vec4<f32>, 3>,
};

struct MaterialData {
    color: vec4<f32>,      // linear RGBA
    emissive: vec4<f32>,   // linear RGB; w: unlit (1)
    params: vec4<f32>,     // roughness, metallic, normal map strength, alpha cutoff
    maps: vec4<u32>,       // has: normal map, ORM map, emissive map; w: masked tint
    custom: array<vec4<f32>, 4>,
    // Layers over the surface (see material_layers.wgsl): which are on,
    // where their maps are, and their values. Read only where they're on.
    layer_info: vec4<u32>,
    layers: array<vec4<f32>, 9>,
    // The texture coordinates' transform (KHR_texture_transform): the
    // first two rows of its matrix, (a, b, offset) each. The first row's
    // w: the share of the surface the fog always leaves (1 - fog limit).
    uv_transform: array<vec4<f32>, 2>,
    // EXTRA_UV_UNIFORM
};

// Texture coordinates moved by the material's texture transform.
fn material_uv(uv: vec2<f32>) -> vec2<f32> {
    let t = material.uv_transform;
    return vec2<f32>(dot(t[0].xyz, vec3<f32>(uv, 1.0)), dot(t[1].xyz, vec3<f32>(uv, 1.0)));
}

// MULTI_UV_IMPLEMENTATION
const MATERIAL_MULTI_UV: bool = false;
fn map_uv(uv: vec2<f32>, uv1: vec2<f32>, kind: u32) -> vec2<f32> {
    return uv;
}
fn same_map_uv(a: u32, b: u32) -> bool {
    return true;
}
// END_MULTI_UV_IMPLEMENTATION

// Map kinds (see TextureMap). Layer map kinds start at 5.
const UV_BASE: u32 = 0u;
const UV_EMISSIVE: u32 = 1u;
const UV_NORMAL: u32 = 2u;
const UV_METALLIC_ROUGHNESS: u32 = 3u;
const UV_OCCLUSION: u32 = 4u;
const UV_LAYER_START: u32 = 5u;

// Where a cut-out material's alpha cuts (Blend::Cutout).
fn alpha_cutoff() -> f32 {
    return material.params.w;
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var shadow_map: texture_depth_2d_array;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
// The sky around the camera (see sky_radiance), made each frame.
@group(0) @binding(3) var sky_texture: texture_2d<f32>;
@group(0) @binding(4) var sky_sampler: sampler;
@group(0) @binding(5) var punctual_records: texture_2d<f32>;
@group(0) @binding(6) var punctual_clusters: texture_2d<u32>;
// Point and spot lights' shadow views, one tile each (see punctual_shadow).
@group(0) @binding(7) var light_shadow_map: texture_depth_2d;
@group(1) @binding(0) var<uniform> material: MaterialData;
@group(1) @binding(1) var material_sampler: sampler;
@group(1) @binding(2) var base_texture: texture_2d<f32>;
@group(1) @binding(3) var normal_texture: texture_2d<f32>;
@group(1) @binding(4) var orm_texture: texture_2d<f32>;
@group(1) @binding(5) var emissive_texture: texture_2d<f32>;
@group(1) @binding(6) var custom_texture0: texture_2d<f32>;
@group(1) @binding(7) var custom_texture1: texture_2d<f32>;
@group(1) @binding(8) var custom_array0: texture_2d_array<f32>;
@group(1) @binding(9) var custom_array1: texture_2d_array<f32>;
@group(1) @binding(10) var custom_array2: texture_2d_array<f32>;
// The opaque scene behind a transparent surface (see scene_color).
// ---- terrain height map: begin ----
// The ground's height, from the map the game made with
// `Graphics::create_terrain_height_map` and wrote with `write_terrain_heights`.
// 32-bit floats can't be filtered everywhere: the four texels around a point
// are loaded and blended here. A texel holds its height minus the height
// outside, so a texel never written reads as outside.
@group(0) @binding(11) var ponko_terrain_height_texture: texture_2d<f32>;

fn ponko_terrain_height_texel(texel: vec2<i32>) -> f32 {
    let last = vec2<i32>(textureDimensions(ponko_terrain_height_texture)) - 1;
    return textureLoad(ponko_terrain_height_texture, clamp(texel, vec2<i32>(0), last), 0).r + frame.terrain_height[1].z;
}

// Whether the map covers the world position (x, z): never without a map.
fn ponko_terrain_height_covers(xz: vec2<f32>) -> bool {
    let at = (xz - frame.terrain_height[0].xy) * frame.terrain_height[0].zw;
    return frame.terrain_height[0].z > 0.0 && all(at >= vec2<f32>(0.0)) && all(at <= vec2<f32>(1.0));
}

// The ground's height at the world position (x, z): the map's texels
// blended bilinearly; the height outside (default 0) beyond the map's
// edge, and without a map.
fn ponko_terrain_height(xz: vec2<f32>) -> f32 {
    if !ponko_terrain_height_covers(xz) {
        return frame.terrain_height[1].z;
    }
    let steps = frame.terrain_height[1].xy;
    let grid = (xz - frame.terrain_height[0].xy) * frame.terrain_height[0].zw * steps;
    let cell = min(floor(grid), steps - 1.0);
    let at = vec2<i32>(cell);
    let t = grid - cell;
    let near = mix(ponko_terrain_height_texel(at), ponko_terrain_height_texel(at + vec2<i32>(1, 0)), t.x);
    let far = mix(ponko_terrain_height_texel(at + vec2<i32>(0, 1)), ponko_terrain_height_texel(at + vec2<i32>(1, 1)), t.x);
    return mix(near, far, t.y);
}

// Which way the ground faces at the world position (x, z), up the slope's
// side: from the heights a texel to each side. Straight up outside the map.
fn ponko_terrain_normal(xz: vec2<f32>) -> vec3<f32> {
    if !ponko_terrain_height_covers(xz) {
        return vec3<f32>(0.0, 1.0, 0.0);
    }
    let texel = 1.0 / max(frame.terrain_height[0].zw * frame.terrain_height[1].xy, vec2<f32>(1e-6));
    let dx = ponko_terrain_height(xz + vec2<f32>(texel.x, 0.0)) - ponko_terrain_height(xz - vec2<f32>(texel.x, 0.0));
    let dz = ponko_terrain_height(xz + vec2<f32>(0.0, texel.y)) - ponko_terrain_height(xz - vec2<f32>(0.0, texel.y));
    return normalize(vec3<f32>(-dx / (2.0 * texel.x), 1.0, -dz / (2.0 * texel.y)));
}
// ---- terrain height map: end ----

@group(2) @binding(0) var scene_color_texture: texture_2d<f32>;
@group(2) @binding(1) var scene_depth_texture: texture_depth_multisampled_2d;

// A vertex in world space, as a shader's `vertex` function gets and returns it.
struct Vertex {
    instance_index: u32, // index into a mesh GPU buffer
    position: vec3<f32>,
    normal: vec3<f32>,
    uv: vec2<f32>,
    color: vec4<f32>, // the model's tint times the vertex color
    uv1: vec2<f32>,   // the mesh's second texture coordinates (zero without)
    origin: vec3<f32>, // read-only: where the model is (its transform's position)
};

// A pixel's surface, as a shader's `surface` function gets and returns it:
// filled in from the material and its textures first.
struct Surface {
    albedo: vec3<f32>,
    alpha: f32,
    normal: vec3<f32>,   // world space, unit length
    roughness: f32,
    metallic: f32,
    occlusion: f32,      // 1: fully lit by ambient light, 0: none
    emissive: vec3<f32>,
    unlit: bool,        // true: albedo + emissive, without direct or ambient lighting
    // Read-only inputs.
    world: vec3<f32>,
    uv: vec2<f32>,
    color: vec4<f32>,    // the model's tint
    view: vec3<f32>,     // unit vector from the surface to the camera
    screen: vec2<f32>,   // the pixel, in pixels from the top left
    uv1: vec2<f32>,      // the mesh's second texture coordinates (zero without)
    origin: vec3<f32>,   // where the model is (its transform's position)
};

// Whether this draw is into a shadow map (seen from the sun), not for a camera.
fn drawing_shadows() -> bool {
    return frame.camera.w == 0.0;
}

// The mip bias to sample material textures with: while the temporal
// upscaler draws the frame smaller than the window, `log2` of the render
// scale (negative), so textures are as sharp as at the window's resolution;
// otherwise 0. For `textureSampleBias(t, material_sampler, uv, texture_mip_bias())`.
fn texture_mip_bias() -> f32 {
    return frame.jitter.z;
}

// The motion pass (temporal antialiasing, temporal AO) runs `vertex` a
// second time, as of the last drawn frame, to see where each corner was:
// these are set only then. The engine has the game's shader read
// `frame.time` and `items[i]` through `motion_frame_time` and `motion_item`,
// which give the last frame's values while they are.
var<private> motion_past_time: bool;
var<private> motion_past_items: bool;

// Whether `vertex` is running as of the last frame, for the motion pass:
// a shader that moves vertices by inputs of its own (a wind strength in
// `material.custom`) can pick the last frame's here.
fn drawing_last_frame() -> bool {
    return motion_past_time;
}

// Where the world positions a material sees are measured from: the render
// origin of camera-relative rendering (`Graphics::set_camera_relative`), a
// point near the camera on a 1,024 m grid, or zero with it off (the
// default) and in target cameras, window views and probe views. `vertex`
// and `surface` see `position` and `world` minus it; add it back for a
// pattern fixed to the world (at the precision of the absolute position).
fn ponko_render_origin() -> vec3<f32> {
    return frame.render_origin.xyz;
}

// What the rain and snow (`SceneSettings::precipitation`) have done, each 0
// to 1: x how hard it falls now, y how wet things are, z how much snow lies;
// w is 0. A material darkens and glosses with y, or whitens its tops with z.
// All zero until precipitation is set.
fn ponko_weather() -> vec4<f32> {
    return frame.weather;
}

// One point of the precipitation map's window round the camera.
fn ponko_weather_point(x: f32, y: f32) -> f32 {
    let size = frame.weather_map[1].xy;
    let k = u32(min(y, size.y - 1.0)) * 16u + u32(min(x, size.x - 1.0));
    return frame.weather_amounts[k / 4u][k % 4u];
}

// How hard rain or snow falls at `xz` (world x and z, as `world` is
// measured), 0 to 1, from the precipitation's map
// (`Precipitation::map`), blended between its points; 1 without a map.
fn ponko_weather_amount(xz: vec2<f32>) -> f32 {
    if frame.weather_map[0].w == 0.0 {
        return 1.0;
    }
    let size = frame.weather_map[1].xy;
    let p = clamp((xz - frame.weather_map[0].xy) * frame.weather_map[0].z, vec2<f32>(0.0), size - 1.0);
    let i = min(floor(p), max(size - 2.0, vec2<f32>(0.0)));
    let f = p - i;
    let top = mix(ponko_weather_point(i.x, i.y), ponko_weather_point(i.x + 1.0, i.y), f.x);
    let bottom = mix(ponko_weather_point(i.x, i.y + 1.0), ponko_weather_point(i.x + 1.0, i.y + 1.0), f.x);
    return mix(top, bottom, f.y);
}

// Whether cell `at` of the grid of roofs is under open sky at height `y`: 1
// or 0; all outside the grid is.
fn ponko_open_cell(at: vec2<f32>, y: f32) -> f32 {
    let grid = frame.weather_shelter[1];
    if any(at < vec2<f32>(0.0)) || any(at >= grid.xy) {
        return 1.0;
    }
    let word = u32(grid.w) + u32(at.y) * u32(grid.x) + u32(at.x);
    return select(0.0, 1.0, bitcast<f32>(cluster_word(word)) + grid.z <= y);
}

// `ponko_open_sky` at `xz`, for what is up to `slack` lower than a roof's
// top and is that roof still.
fn ponko_open_above(xz: vec2<f32>, y: f32, slack: f32) -> f32 {
    let grid = frame.weather_shelter[0];
    let at = (xz - grid.xy) * grid.z - 0.5;
    let i = floor(at);
    let f = at - i;
    let top = y + slack;
    let open = mix(
        mix(ponko_open_cell(i, top), ponko_open_cell(i + vec2<f32>(1.0, 0.0), top), f.x),
        mix(ponko_open_cell(i + vec2<f32>(0.0, 1.0), top), ponko_open_cell(i + 1.0, top), f.x),
        f.y,
    );
    // The engine's grid goes along with the camera: it ends softly.
    let inside = min(at, frame.weather_shelter[1].xy - 1.0 - at);
    let ends = saturate(1.0 - min(inside.x, inside.y) / max(grid.w, 1e-3));
    return mix(open, 1.0, select(0.0, ends, grid.w > 0.0));
}

// How much of the sky a surface at `world` (as `world` is measured) that
// faces `normal` is under: 1 outdoors, 0 under a roof. What the game's own
// `PrecipitationCover` says, else what is solid around the camera.
fn ponko_open_sky(world: vec3<f32>, normal: vec3<f32>) -> f32 {
    let scale = frame.weather_shelter[0].z;
    if scale == 0.0 {
        return 1.0;
    }
    // A wall is as wet as it is in front of it, and a slope as down it. A
    // cell has one height, which a slope isn't.
    let cell = 1.0 / scale;
    let slack = 0.02 + max(0.3, 1.2 * cell) * smoothstep(0.1, 0.4, normal.y);
    return ponko_open_above(world.xz + normal.xz * 1.25 * cell, world.y, slack);
}

// `ponko_weather()` on a surface at `world` that faces `normal`: x, y and z
// times the map's amount there, and none of it under a roof; w the amount.
fn ponko_weather_on(world: vec3<f32>, normal: vec3<f32>) -> vec4<f32> {
    let amount = ponko_weather_amount(world.xz);
    return vec4<f32>(frame.weather.xyz * (amount * ponko_open_sky(world, normal)), amount);
}

// The same where no normal is known: `ponko_weather_on` the ground.
fn ponko_weather_at(world: vec3<f32>) -> vec4<f32> {
    return ponko_weather_on(world, vec3<f32>(0.0, 1.0, 0.0));
}

// This model's own emissive strength: a `ModelEmissive` on its entity, or
// the per-instance emissive of an instance batch or cell; 1 when the game
// set none. The engine has already multiplied `emissive` (the material's
// color and map) by it when `surface` runs; a shader that makes emission of
// its own can multiply by it too, so one material lights some copies of a
// mesh and leaves others dark. 1 outside a material's `surface`.
var<private> ponko_instance_emissive_value: f32 = 1.0;
fn ponko_instance_emissive() -> f32 {
    return ponko_instance_emissive_value;
}

// Thin translucency (leaves, grass blades, paper, cloth): how much light
// the surface lets through from its back to its front, per color (see
// `ponko_set_translucency`). Zero: opaque, the default.
var<private> ponko_translucency_value: vec3<f32> = vec3<f32>(0.0);
// The share of the reflected environment that reaches the eye (see
// `ponko_set_specular_occlusion`). 1: all of it, the default.
var<private> ponko_specular_occlusion_value: f32 = 1.0;

// Called in `surface`: the surface lets `through` of the light that falls on
// its back side reach its front, per color (0 none, up to 1), as a thin
// leaf or blade does: lit by the sun from behind it glows, softly toward
// the viewer when looking into the sun, and its shaded side takes the sky's
// light from behind it. Shadows still apply: a leaf shaded from the sun
// gets none through. It counts for this pixel only, and nothing in an
// unlit surface (`s.unlit`). Typically the albedo times a share:
// `ponko_set_translucency(s.albedo * 0.6)`.
fn ponko_set_translucency(through: vec3<f32>) {
    ponko_translucency_value = clamp(through, vec3<f32>(0.0), vec3<f32>(1.0));
}

// Called in `surface`: how much of the environment's reflection reaches the
// eye, 0 to 1, apart from `occlusion` (which darkens the ambient light and
// the reflection alike): the inside of a tree's crown or a crevice
// reflects little of the sky even where its ambient light is only a
// little dimmer. For this pixel only.
fn ponko_set_specular_occlusion(visible: f32) {
    ponko_specular_occlusion_value = clamp(visible, 0.0, 1.0);
}

// This instance's custom value, in `vertex` and in `surface`: what the game
// gave an instance batch's or cell's instance with `set_instance_custom`,
// or a crowd's character with `CrowdInstance::custom` or
// `set_crowd_custom`. Zero for an instance or character nobody gave one,
// for crowds on devices that draw them on the CPU (WebGL2), and for every
// model that is neither.
var<private> ponko_instance_custom_value: vec4<f32> = vec4<f32>(0.0);
fn ponko_instance_custom() -> vec4<f32> {
    return ponko_instance_custom_value;
}

// `frame.time` as of the frame `vertex` is running for.
fn motion_frame_time() -> vec4<f32> {
    if motion_past_time {
        return frame.time.zwzw;
    }
    return frame.time;
}

// Elapsed seconds within a whole-second period. Reduce the integer part
// before converting it to f32 so small phases stay smooth for days.
fn ponko_elapsed_time_wrapped(period_seconds: u32) -> f32 {
    let i = select(0u, 1u, drawing_last_frame());
    return f32(frame.time_seconds[i] % max(period_seconds, 1u)) + frame.time_fraction[i];
}

// How hard the wind (`Scene3D::wind`) blows at `at` (x and z of a position
// as `vertex` has it), about 0 to 1.5: 0.55 where it blows steadily. Grass and
// trees move by it, so a gust runs through all of them.
fn ponko_gust(at: vec2<f32>) -> f32 {
    let lasting = at + frame.render_origin.xz + frame.wind[2].xy;
    let gone = select(frame.wind[1].xy, frame.wind[1].zw, drawing_last_frame());
    let gust = noise2((lasting - gone) * 0.11);
    let ripple = noise2((lasting - gone * 1.3) * 0.7 + 31.0);
    return mix(0.55, gust * gust * 1.5 + ripple * 0.25, frame.wind[0].z);
}

// Called in `vertex`: the vertex of a tree, a bush or a flower as the wind
// has moved it (`MaterialDesc::sway` does this on its own). `much` is how
// far: 1 as a tree. Vertices at one place stay at one place, whatever their
// normals are.
fn ponko_sway(rest: Vertex, much: f32) -> Vertex {
    var v = rest;
    let speed = length(frame.wind[0].xy);
    if much <= 0.0 || speed <= 0.0 { return v; }
    let along = frame.wind[0].xy / speed;
    let strength = (1.0 - exp(-speed * 0.15)) * much;
    // All of it is in one gust, and no two next to each other are in step.
    let gust = ponko_gust(v.origin.xz);
    let lasting = v.origin.xz + frame.render_origin.xz + frame.wind[2].xy;
    let own = noise2(lasting * 0.9) * 12.0;
    let time = motion_frame_time().x;
    let from_foot = v.position - v.origin;
    let high = max(from_foot.y, 0.0);
    let wide = length(from_foot.xz);
    // The trunk: it leans with the wind and swings back.
    let lean = 0.07 * strength * pow(high, 1.25) * (gust + 0.3 * sin(time * 1.3 + own));
    v.position.x += along.x * lean;
    v.position.z += along.y * lean;
    v.position.y -= lean * lean / max(2.0 * high, 0.01);
    // The branches: up and down, each side of the crown in its own time.
    let limb = 0.06 * strength * min(wide, 4.0) * (0.4 + 0.6 * gust) * smoothstep(0.0, 0.5, high);
    let swing = sin(time * 2.1 + own + dot(from_foot, vec3<f32>(0.9, 0.7, 1.1)));
    v.position += vec3<f32>(along.x * 0.5, 1.0, along.y * 0.5) * (limb * swing);
    // The leaves: a quick shiver across the wind.
    let shiver = 0.02 * strength * (0.3 + gust) * smoothstep(0.05, 0.6, wide) * smoothstep(0.0, 0.5, high);
    let flutter = sin(time * 7.3 + own + dot(from_foot, vec3<f32>(7.1, 5.3, 6.7)));
    v.position += vec3<f32>(-along.y, 0.4, along.x) * (shiver * flutter);
    return v;
}

// The normal (X along +u, Y up the image, Z out of the surface) in a texel
// of a normal map. The two-channel formats (BC5, EAC RG11), which packaged
// normal maps have, store X and Y only and read 0 in blue, which no normal
// map with a Z has: there Z is the rest of the unit length.
fn ponko_normal_from_map(texel: vec3<f32>) -> vec3<f32> {
    let m = texel * 2.0 - 1.0;
    if texel.b == 0.0 {
        return vec3<f32>(m.xy, sqrt(max(1.0 - dot(m.xy, m.xy), 0.0)));
    }
    return m;
}

// The unit direction from `p` towards whoever is looking: the camera, or
// the sun when drawing shadow maps. Billboards face it in their `vertex`
// function, so their shadows are cast by the side the sun sees.
fn toward_viewer(p: vec3<f32>) -> vec3<f32> {
    if drawing_shadows() {
        return frame.sun_dir.xyz;
    }
    return normalize(frame.camera.xyz - p);
}

// The opaque scene's light at a pixel, before tone mapping (in screen
// effects: the frame so far; in scene compute passes: the settled frame).
// Only transparent materials, effects and scene compute passes see the
// scene; elsewhere this is black.
fn scene_color(screen: vec2<f32>) -> vec3<f32> {
    let size = vec2<i32>(textureDimensions(scene_color_texture));
    let at = clamp(vec2<i32>(screen), vec2<i32>(0), size - 1);
    return textureLoad(scene_color_texture, at, 0).rgb;
}

// Where the opaque scene is at a pixel, in the world. Only transparent
// materials, effects and scene compute passes see the scene; elsewhere this
// reads a stand-in depth.
fn scene_position(screen: vec2<f32>) -> vec3<f32> {
    let size = vec2<i32>(textureDimensions(scene_depth_texture));
    let at = clamp(vec2<i32>(screen), vec2<i32>(0), size - 1);
    let depth = textureLoad(scene_depth_texture, at, 0);
    let ndc = vec2<f32>(screen.x * frame.screen.z * 2.0 - 1.0, 1.0 - screen.y * frame.screen.w * 2.0);
    let world = frame.inv_view_proj * vec4<f32>(ndc, depth, 1.0);
    return world.xyz / world.w;
}

// How far the opaque scene is from the camera at a pixel.
fn scene_distance(screen: vec2<f32>) -> f32 {
    return distance(scene_position(screen), frame.camera.xyz);
}

// Where direction `dir` is in the sky texture: around the horizon in u,
// from straight up (v 0) to straight down (v 1), squeezed towards the
// horizon where the sky changes fastest.
fn sky_uv(dir: vec3<f32>) -> vec2<f32> {
    let around = atan2(dir.z, dir.x) / (2.0 * PI) + 0.5;
    let up = asin(clamp(dir.y, -1.0, 1.0)) / (0.5 * PI);
    return vec2<f32>(around, 0.5 - 0.5 * sign(up) * sqrt(abs(up)));
}

// The direction at `uv` of the sky texture (the inverse of sky_uv).
fn sky_dir(uv: vec2<f32>) -> vec3<f32> {
    let around = (uv.x - 0.5) * 2.0 * PI;
    let s = (0.5 - uv.y) * 2.0;
    let up = sign(s) * s * s * 0.5 * PI;
    return vec3<f32>(cos(up) * cos(around), sin(up), cos(up) * sin(around));
}

// The sky's light from direction `dir` (towards the sky), without the sun
// itself: the atmosphere's or the game's sky shader's. Black for a flat sky.
fn sky_radiance(dir: vec3<f32>) -> vec3<f32> {
    return sample_sky(sky_texture, sky_sampler, sky_uv(dir));
}

// Where the sky kit's air alone (its sky without clouds, moon and stars) is
// in the IBL atlas (`sky_texture`): 256 x 128 texels laid out as the sky
// texture, beside the cloud shadow map. `fs_kit_air` (sky_kit_air.wgsl)
// draws it (into the sky texture, copied here) whenever the sky texture is
// drawn. The kit's background reads it instead of marching the atmosphere at
// every pixel, and so does the fog.
const ponko_kit_air_origin: vec2<f32> = vec2<f32>(128.0, 1408.0);
const ponko_kit_air_size: vec2<f32> = vec2<f32>(256.0, 128.0);

// The air's light in direction `dir`, from that lookup (as `sample_sky`,
// across the seam where the directions wrap around).
fn ponko_kit_air_lookup(dir: vec3<f32>) -> vec3<f32> {
    let uv = sky_uv(dir);
    let atlas = vec2<f32>(textureDimensions(sky_texture));
    let pixel = vec2<f32>(fract(uv.x) * ponko_kit_air_size.x, clamp(uv.y * ponko_kit_air_size.y, 0.5, ponko_kit_air_size.y - 0.5));
    if pixel.x < 0.5 || pixel.x > ponko_kit_air_size.x - 0.5 {
        let first = textureSampleLevel(sky_texture, sky_sampler, (ponko_kit_air_origin + vec2<f32>(0.5, pixel.y)) / atlas, 0.0).rgb;
        let last = textureSampleLevel(sky_texture, sky_sampler, (ponko_kit_air_origin + vec2<f32>(ponko_kit_air_size.x - 0.5, pixel.y)) / atlas, 0.0).rgb;
        return mix(last, first, fract(pixel.x + 0.5));
    }
    return textureSampleLevel(sky_texture, sky_sampler, (ponko_kit_air_origin + pixel) / atlas, 0.0).rgb;
}

// The color the fog takes in direction `dir`: the sky's behind it. The sky
// kit's clouds stay out of it: they are farther than anything in the fog,
// and one cloud's shape would show on whatever stands in front of it.
fn ponko_fog_sky(dir: vec3<f32>) -> vec3<f32> {
    let toward = normalize(vec3<f32>(dir.x, max(dir.y, 0.03), dir.z));
    if frame.sky_kit[5].y > 0.0 {
        return ponko_kit_air_lookup(toward);
    }
    return sky_radiance(toward);
}

// How much height fog a ray of length `span` from the camera goes through
// (its optical depth), `rise` being how many falloffs it climbs: the density
// thins out by e every falloff above the fog height, so this is the density
// at the ray's lower end times what is left of it on average along the ray.
// Taken from the lower end, neither factor overflows, however high above the
// fog the camera is. Far below the fog height (40 falloffs, where it is
// solid) the density grows no further.
fn ponko_height_fog(span: f32, rise: f32) -> f32 {
    let height = (frame.camera.y - frame.fog.y) * frame.fog.z;
    let lower = min(height, height + rise);
    let climb = abs(rise);
    let left = select((1.0 - exp(-climb)) / max(climb, 1e-4), 1.0, climb < 1e-4);
    return frame.fog.x * exp(min(-lower, 40.0)) * span * left;
}

// `color` seen through the fog between the camera and `world`: height fog,
// thickest at the fog height and thinning out above it, and distance fog,
// none before its start and all fog past its end. Both take the sky's color
// behind them (or the fog color, without an atmosphere), and glow toward the
// sun. The sky itself takes only the height fog (`distance` false).
fn fog_along(color: vec3<f32>, world: vec3<f32>, distance: bool) -> vec3<f32> {
    let density = frame.fog.x;
    let far = select(0.0, frame.fog_far.y, distance);
    if density <= 0.0 && far <= 0.0 {
        return color;
    }
    let ray = world - frame.camera.xyz;
    let span = length(ray);
    let optical = ponko_height_fog(span, ray.y * frame.fog.z);
    // What the height fog leaves, and the distance fog.
    let seen_height = exp(-optical);
    var seen_distance = 1.0;
    if far > 0.0 {
        let near = min(frame.fog_far.x, far - 1e-3);
        seen_distance = clamp((far - span) / (far - near), 0.0, 1.0);
    }
    let seen = seen_height * seen_distance;
    let dir = ray / max(span, 1e-6);
    var fog_color = frame.fog_color.rgb;
    if frame.atmosphere.x > 0.0 {
        fog_color = ponko_fog_sky(dir);
    }
    let mu = dot(dir, frame.sun_dir.xyz);
    // Light scattered forward out of the sun (Henyey-Greenstein, 1 at focus 0).
    let g = frame.fog_far.w;
    let phase = (1.0 - g * g) / pow(max(1.0 + g * g - 2.0 * g * mu, 1e-4), 1.5);
    // Clouds over the sun (the sky kit's) dim the fog's glow.
    var glow = frame.fog_far.z * cloud_light(frame.camera.xyz);
    // The shafts can only darken this pixel's glow, by at most what the glow
    // adds; where that is below what a display shows (looking away from the
    // sun, or through little fog), skip the march.
    let visible = max(max(frame.sun_color.r, frame.sun_color.g), frame.sun_color.b) * phase * glow * (1.0 - seen);
    if visible > SHAFT_VISIBLE && density > 0.0 && frame.fog.w > 0.0 {
        glow *= mix(1.0, fog_in_sun(world, optical), frame.fog.w);
    }
    let glow_light = frame.sun_color.rgb * phase * glow;
    // The height fog (the ground mist) tinted toward the sun and away from
    // it (`Sky::fog_sun_tint`), blended linearly by the angle's cosine; the
    // distance fog in front of it keeps the plain color and glows by its
    // own share (`Sky::fog_distance_glow`, fog_tint[1].w). With white tints
    // and a full share the two layers are one blend: mix(a, mix(a, c, h), d)
    // is mix(a, c, h * d).
    var tint = vec3<f32>(1.0);
    if frame.fog_tint[0].w > 0.0 {
        tint = mix(frame.fog_tint[1].rgb, frame.fog_tint[0].rgb, 0.5 + 0.5 * mu);
    }
    let misted = mix(fog_color * tint + glow_light, color, seen_height);
    return mix(fog_color + glow_light * frame.fog_tint[1].w, misted, seen_distance);
}

// Steps of the march through the fog for light shafts.
const SHAFT_STEPS: i32 = 16;
// The share `fog_in_sun` returns for the point being shaded, read from the
// light shafts' own pass (`LightShaftMode::Half` and `Quarter`) by the
// material shaders that have its image (`ponko_light_shaft_read` in
// mesh_main.wgsl); negative (everywhere else): marched here.
var<private> ponko_shaft_pass_share: f32 = -1.0;
// The least glow (in linear color) the shafts are marched for: below it,
// darkening it to nothing changes the pixel by less than a display shows.
const SHAFT_VISIBLE: f32 = 0.002;

// Of the sunlight the fog between the camera and `world` scatters toward
// the camera, the share that isn't in shadow (`optical`: the fog's whole
// optical depth along the ray). Marched to the shadow distance, each step
// weighted by how thick the fog is there and how much of it gets through
// to the camera; past the shadows, the fog is all in sun. Shadows cut the
// glow into shafts.
fn fog_in_sun(world: vec3<f32>, optical: f32) -> f32 {
    let count = i32(frame.shadow.x);
    if count == 0 || frame.camera.w == 0.0 {
        return 1.0;
    }
    // Marched once per pixel by the shafts' own pass, where a material
    // shader reads its image (see `ponko_shaft_pass_share`).
    if ponko_shaft_pass_share >= 0.0 {
        return ponko_shaft_pass_share;
    }
    let ray = world - frame.camera.xyz;
    let span = max(length(ray), 1e-6);
    let reach = min(span, frame.shadow.w);
    let dt = reach / f32(SHAFT_STEPS);
    // A different offset each pixel and frame: the noise is fine grained,
    // and with temporal antialiasing it averages away.
    let clip = frame.view_proj * vec4<f32>(world, 1.0);
    let pixel = floor((clip.xy / clip.w * vec2<f32>(0.5, -0.5) + 0.5) * frame.screen.xy);
    let turn = f32(u32(frame.time.x * 60.0) % 64u);
    let jitter = fract(52.9829189 * fract(dot(pixel + 5.588238 * turn, vec2<f32>(0.06711056, 0.00583715))));
    // The sun's cascades are orthographic, so a point's shadow map coordinates
    // move linearly along the ray: project its two ends once per cascade and
    // interpolate, rather than projecting every step into every cascade.
    let end = frame.camera.xyz + ray * (reach / span);
    var start_at: array<vec3<f32>, 4>;
    var along: array<vec3<f32>, 4>;
    for (var c = 0; c < count; c++) {
        let a = (frame.sun_view_proj[c] * vec4<f32>(frame.camera.xyz, 1.0)).xyz;
        start_at[c] = a;
        along[c] = (frame.sun_view_proj[c] * vec4<f32>(end, 1.0)).xyz - a;
    }
    var through = 1.0;
    var lit = 0.0;
    for (var i = 0; i < SHAFT_STEPS; i++) {
        let f = (f32(i) + jitter) / f32(SHAFT_STEPS);
        let p = frame.camera.xyz + (end - frame.camera.xyz) * f;
        let thick = frame.fog.x * exp(min(-(p.y - frame.fog.y) * frame.fog.z, 20.0)) * dt;
        let scattered = through * (1.0 - exp(-thick));
        through *= exp(-thick);
        // The sharpest cascade that holds the point (all sun outside them).
        var sun = 1.0;
        for (var c = 0; c < count; c++) {
            let ndc = start_at[c] + along[c] * f;
            if max(abs(ndc.x), abs(ndc.y)) < 1.0 && ndc.z <= 1.0 {
                sun = textureSampleCompareLevel(shadow_map, shadow_sampler, vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5), c, ndc.z);
                break;
            }
        }
        lit += scattered * sun;
    }
    let all = 1.0 - exp(-optical);
    // Past the shadow distance: all in sun.
    let beyond = max(through - exp(-optical), 0.0);
    return clamp((lit + beyond) / max(all, 1e-5), 0.0, 1.0);
}

// `color` seen through all the fog between the camera and `world`.
// The share of this pixel's surface the fog leaves however thick it is.
// Negative (the default): the material's (`1 - MaterialDesc::fog_limit`).
// A custom shader may set it per pixel, from 0 (all fog) to 1 (none).
var<private> ponko_fog_keep: f32 = -1.0;

fn fog(color: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    let keep = clamp(select(material.uv_transform[0].w, ponko_fog_keep, ponko_fog_keep >= 0.0), 0.0, 1.0);
    return mix(fog_along(color, world, true), color, keep);
}

// A pseudo-random number in 0..1 for a 2D point: any two different points
// give unrelated numbers, however far they are from zero. It mixes the
// coordinates' own bits, so nothing is rounded away as a product with a
// fraction would be.
fn hash2(p: vec2<f32>) -> f32 {
    // -0 is the same point as 0. One number at a time: WebGL2 has no way to
    // choose between vectors of integers.
    let bits = vec2<u32>(select(bitcast<u32>(p.x), 0u, p.x == 0.0), select(bitcast<u32>(p.y), 0u, p.y == 0.0));
    var h = (bits.x ^ (bits.x >> 16u)) * 0x27d4eb2du;
    h = (h ^ (h >> 15u)) + bits.y + 0x9e3779b9u;
    h = (h ^ (h >> 16u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 13u)) * 0x297a2d39u;
    return f32((h ^ (h >> 16u)) >> 8u) / 16777216.0;
}

// Smooth value noise in 0..1.
fn noise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(i);
    let b = hash2(i + vec2<f32>(1.0, 0.0));
    let c = hash2(i + vec2<f32>(0.0, 1.0));
    let d = hash2(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// Five octaves of noise2, in 0..1.
fn fbm2(p: vec2<f32>) -> f32 {
    var sum = 0.0;
    var amplitude = 0.5;
    var q = p;
    for (var i = 0; i < 5; i++) {
        sum += noise2(q) * amplitude;
        q = q * 2.03 + vec2<f32>(17.0, 31.0);
        amplitude *= 0.5;
    }
    return sum / 0.96875;
}

// The alpha of the back of a one-sided surface in a probe's view.
const ponko_gi_back_face: f32 = 5.0;

// ---- Light in steps (`Lighting::toon`, `MaterialDesc::toon`) ----
// This material's steps (0: smooth light), softness and rim: its own from
// its uniform's spare bits, or the world's.
fn ponko_toon() -> vec3<f32> {
    let own = material.layer_info.z >> 16u;
    let steps = own & 15u;
    if steps == 0u { return frame.toon.xyz; }
    if steps == 15u { return vec3<f32>(0.0); }
    return vec3<f32>(f32(steps), f32((own >> 4u) & 15u) / 15.0, f32((own >> 8u) & 127u) / 127.0);
}

// From 0 to 1 within `soft` before 1, for a step's edge.
fn ponko_toon_edge(x: f32, soft: f32) -> f32 {
    return smoothstep(1.0 - clamp(soft, 0.02, 1.0), 1.0, x);
}

// `x`, 0 to 1, in steps that are wider where it is bright.
fn ponko_toon_step(x: f32, toon: vec3<f32>) -> f32 {
    let at = sqrt(clamp(x, 0.0, 1.0)) * toon.x;
    let low = floor(at);
    return min(low + ponko_toon_edge(at - low, toon.y), toon.x - 1.0) / (toon.x - 1.0);
}

// A shadow (0 dark, 1 lit) with an edge as sharp as the steps'.
fn ponko_toon_shadow(lit: f32, toon: vec3<f32>) -> f32 {
    let soft = clamp(toon.y, 0.02, 1.0) * 0.5;
    return smoothstep(0.5 - soft, 0.5 + soft, lit);
}

// A lamp's light, which falls with the distance, in rings.
fn ponko_toon_rings(light: f32, toon: vec3<f32>) -> f32 {
    if light <= 1e-4 { return 0.0; }
    let ring = 4.0 / toon.x;
    let at = log2(light) / ring;
    let low = floor(at);
    return exp2((low + ponko_toon_edge(at - low, toon.y)) * ring);
}

// How much of its surroundings a surface mirrors in steps: nothing rough.
fn ponko_toon_gloss(roughness: f32) -> f32 {
    return 1.0 - smoothstep(0.3, 0.6, roughness);
}

fn ponko_toon_light(s: Surface, l: vec3<f32>, radiance: vec3<f32>, toon: vec3<f32>) -> vec3<f32> {
    let lit = ponko_toon_step(dot(s.normal, l), toon);
    var light = s.albedo * (1.0 - s.metallic) * lit / PI;
    let gloss = ponko_toon_gloss(s.roughness);
    if gloss > 0.0 && lit > 0.0 {
        // The highlight: a round spot, larger on rougher things.
        let h = (l + s.view) / max(length(l + s.view), 1e-6);
        let away = acos(clamp(dot(s.normal, h), -1.0, 1.0));
        let size = 0.05 + 0.45 * s.roughness;
        let spot = 1.0 - smoothstep(size * (1.0 - 0.5 * clamp(toon.y, 0.05, 1.0)), size, away);
        light += mix(vec3<f32>(0.3), s.albedo, s.metallic) * spot * gloss;
    }
    return light * radiance;
}

// The rim that lights a thing from behind, for the light around it. Not on
// what faces up: seen from far, a whole field would be rim.
fn ponko_toon_rim(s: Surface, sun: f32, toon: vec3<f32>) -> vec3<f32> {
    if toon.x <= 0.0 || toon.z <= 0.0 { return vec3<f32>(0.0); }
    let edge = 1.0 - max(dot(s.normal, s.view), 0.0);
    let soft = 0.02 + 0.2 * toon.y;
    let rim = smoothstep(0.68 - soft, 0.68 + soft, edge) * (1.0 - smoothstep(0.7, 0.95, s.normal.y));
    if rim <= 0.0 { return vec3<f32>(0.0); }
    let around = environment_sample(0.0, s.normal, 0.0, true) + frame.sun_color.rgb * sun * 0.3;
    return around * mix(s.albedo, vec3<f32>(1.0), 0.35) * rim * toon.z * s.occlusion;
}

fn direct_light(s: Surface, l: vec3<f32>, radiance: vec3<f32>) -> vec3<f32> {
    let toon = ponko_toon();
    if toon.x > 0.0 {
        return ponko_toon_light(s, l, radiance, toon);
    }
    // Materials with layers (see material_layers.wgsl); a constant, so
    // the plain build has none of their code.
    if MATERIAL_LAYERS {
        return layered_light(s, l, radiance);
    }
    let n = s.normal;
    let v = s.view;
    let h = (l + v) / max(length(l + v), 1e-6);
    let n_l = max(dot(n, l), 0.0);
    let n_v = max(dot(n, v), 1e-4);
    let n_h = max(dot(n, h), 0.0);
    // At most 1: with the light straight behind the viewer, `h` is `v` and
    // the dot product can round past 1, and `pow` of the negative
    // `1 - v_h` below is NaN where the GPU computes it as exp2(5 * log2(x))
    // (AMD's Vulkan driver; Direct3D's compiler turns it into products).
    // A probe of global illumination sees such a point behind every lamp,
    // and its NaN spread to every probe through their light.
    let v_h = clamp(dot(v, h), 0.0, 1.0);

    let a = s.roughness * s.roughness;
    let a2 = a * a;
    let d_denom = n_h * n_h * (a2 - 1.0) + 1.0;
    let d = a2 / (PI * d_denom * d_denom);
    let k = (s.roughness + 1.0) * (s.roughness + 1.0) / 8.0;
    let g = n_v / (n_v * (1.0 - k) + k) * n_l / (n_l * (1.0 - k) + k);
    let f0 = mix(vec3<f32>(0.04), s.albedo, s.metallic);
    let f = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - v_h, 5.0);
    let specular = d * g * f / max(4.0 * n_v * n_l, 1e-4);
    let diffuse = (vec3<f32>(1.0) - f) * (1.0 - s.metallic) * s.albedo / PI;
    return (diffuse + specular) * radiance * n_l;
}

// The froxel (16 x 9 screen cells, 24 slices of depth) holding a world
// position, or -1 when there are no clusters this frame.
fn cluster_cell(world: vec3<f32>) -> i32 {
    let clip = frame.cluster_view_proj * vec4<f32>(world, 1.0);
    if clip.w <= 0.0 || frame.cluster_depth.x <= 0.0 { return -1; }
    let xy = vec2<u32>(clamp(floor((clip.xy / clip.w * 0.5 + 0.5) * vec2<f32>(16.0, 9.0)), vec2<f32>(0.0), vec2<f32>(15.0, 8.0)));
    let z = u32(clamp(floor(log(max(clip.w, frame.cluster_depth.x) / frame.cluster_depth.x) * frame.cluster_depth.y), 0.0, 23.0));
    return i32((z * 9u + xy.y) * 16u + xy.x);
}

// Evaluate only the lights in the world position's froxel, using the same
// GGX BRDF as sunlight. Available to custom material shaders too.
fn punctual_light(s: Surface) -> vec3<f32> {
    let found = cluster_cell(s.world);
    if found < 0 { return vec3<f32>(0.0); }
    let cell = u32(found);
    let offset = cluster_word(cell * 2u);
    let count = cluster_word(cell * 2u + 1u);
    let toon = ponko_toon();
    let thin = any(ponko_translucency_value > vec3<f32>(0.0));
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < count; i++) {
        let id = i32(cluster_word(offset + i));
        let pr = textureLoad(punctual_records, vec2<i32>(0, id), 0);
        let delta = pr.xyz - s.world;
        let d2 = dot(delta, delta);
        if d2 >= pr.w * pr.w { continue; }
        let l = delta / max(sqrt(d2), 1e-6);
        let cone = textureLoad(punctual_records, vec2<i32>(2, id), 0);
        let shadow_info = textureLoad(punctual_records, vec2<i32>(3, id), 0);
        let physical = shadow_info.w != 0.0;
        var attenuation = 1.0;
        if cone.w > -1.0 {
            let inner = shadow_info.x;
            let angle = dot(-l, cone.xyz);
            // A zero-width transition is an explicit hard cone.
            let ramp = clamp((angle - cone.w) / max(inner - cone.w, 1e-6), 0.0, 1.0);
            let falloff = select(smoothstep(cone.w, max(inner, cone.w + 1e-6), angle), ramp * ramp, physical);
            attenuation = select(falloff, select(0.0, 1.0, angle >= cone.w), inner == cone.w);
        }
        let window = max(1.0 - (d2 / (pr.w * pr.w)) * (d2 / (pr.w * pr.w)), 0.0);
        attenuation *= select(window * window / max(d2, 1.0), window / max(d2, 1e-4), physical);
        let color = textureLoad(punctual_records, vec2<i32>(1, id), 0);
        if shadow_info.y >= 0.0 && attenuation > 0.0 {
            let backlight = (thin || (MATERIAL_LAYERS && (transmission.diffuse > 0.0 || transmission.scatter > 0.0)))
                && dot(s.normal, l) < 0.0;
            let bias_normal = select(s.normal, -s.normal, backlight);
            let lit = punctual_shadow(i32(shadow_info.y), shadow_info.z, pr.xyz, s.world, bias_normal, cone.w <= -1.0);
            // Part of the shadow while it passes to or from another light.
            var through = mix(lit, 1.0, color.w);
            if toon.x > 0.0 { through = ponko_toon_shadow(through, toon); }
            attenuation = select(attenuation, ponko_toon_rings(attenuation, toon), toon.x > 0.0) * through;
        }
        sum += direct_light(s, l, color.rgb * attenuation);
        if thin { sum += ponko_translucency_value * color.rgb * (attenuation * ponko_light_through(s, l)); }
    }
    return sum;
}
// How much of a point or spot light at `light` reaches `world` (0 in its
// shadow, 1 lit), from its shadow views starting at `first`: a spot light's
// one, or a point light's six cube faces (+X, -X, +Y, -Y, +Z, -Z). `texel`
// is a texel's world size per unit of distance from the light.
fn punctual_shadow(first: i32, texel: f32, light: vec3<f32>, world: vec3<f32>, n: vec3<f32>, point: bool) -> f32 {
    if f32(first) >= frame.light_shadow.x {
        return 1.0;
    }
    // Looking up a little off the surface keeps it from shadowing itself;
    // texels grow with distance from the light.
    let p = world + n * (frame.light_shadow.z * texel * distance(world, light));
    var view = first;
    if point {
        let v = p - light;
        let a = abs(v);
        if a.x >= a.y && a.x >= a.z {
            view += select(1, 0, v.x > 0.0);
        } else if a.y >= a.z {
            view += select(3, 2, v.y > 0.0);
        } else {
            view += select(5, 4, v.z > 0.0);
        }
    }
    let clip = frame.light_view_proj[view] * vec4<f32>(p, 1.0);
    if clip.w <= 0.0 {
        return 1.0;
    }
    let ndc = clip.xyz / clip.w;
    if abs(ndc.x) > 1.0 || abs(ndc.y) > 1.0 || ndc.z > 1.0 {
        return 1.0;
    }
    // Into the view's atlas tile; filtering stays half a texel inside it,
    // off its neighbors.
    let rect = frame.light_rect[view];
    let uv = rect.xy + vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5) * rect.z;
    let step = frame.light_shadow.y;
    let lo = rect.xy + 0.5 * step;
    let hi = rect.xy + rect.z - 0.5 * step;
    // Beside the point the surface is nearer to the light or farther, and so
    // is what the map has of it. Two ways along its plane, in the light's
    // view, say by how much. A side the light only grazes counts as a little
    // less steep.
    let l = normalize(light - world);
    let side = normalize(n + l * max(0.2 - dot(n, l), 0.0));
    let across = normalize(cross(side, select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(side.y) > 0.7)));
    let a4 = frame.light_view_proj[view] * vec4<f32>(across, 0.0);
    let b4 = frame.light_view_proj[view] * vec4<f32>(cross(side, across), 0.0);
    let a = a4.xyz - ndc * a4.w;
    let b = b4.xyz - ndc * b4.w;
    let det = a.x * b.y - a.y * b.x;
    var slope = vec2<f32>(0.0);
    if abs(det) > 1e-12 {
        slope = vec2<f32>(a.z * b.y - b.z * a.y, a.x * b.z - b.x * a.z) / det * vec2<f32>(2.0, -2.0) / rect.z;
    }
    // The offset above does a part of it; all of the slope would let light
    // through where something touches the surface.
    slope *= 0.6;
    // A square of seven texels, in 16 lookups of two by two. An edge in the
    // map goes in steps of a texel, which stretch to stripes on a side that
    // the light grazes: the wider the square, the less of a step is left.
    let place = uv / step - 0.5;
    let corner = floor(place) - 3.0;
    let f = place - floor(place);
    var lit = 0.0;
    var all = 0.0;
    // Every other lookup first, like the black squares of a chess board. Off
    // the shadow's edge they all say the same, and that is the answer.
    for (var odd = 0; odd < 2; odd++) {
        for (var i = 0; i < 8; i++) {
            let y = i / 2;
            let o = vec2<f32>(f32((i % 2) * 2 + ((y + odd) % 2)), f32(y));
            // The outer texels count for as much of them as is in the square.
            let second = select(vec2<f32>(1.0), f, o == vec2<f32>(3.0));
            let w = select(vec2<f32>(1.0), 1.0 - f, o == vec2<f32>(0.0)) + second;
            let at = clamp((corner + 2.0 * o + second / w + 0.5) * step, lo, hi);
            let depth = min(ndc.z + dot(slope, at - uv), 1.0);
            lit += w.x * w.y * textureSampleCompareLevel(light_shadow_map, shadow_sampler, at, depth);
            all += w.x * w.y;
        }
        if lit <= 0.0 || lit >= all - 0.01 { break; }
    }
    return lit / all;
}

fn cluster_word(i: u32) -> u32 {
    return textureLoad(punctual_clusters, vec2<i32>(i32(i % 1024u), i32(i / 1024u)), 0).x;
}

fn cube_uv(d: vec3<f32>) -> vec3<f32> {
    let a = abs(d); var f = 0.0; var p = vec2<f32>(0.0);
    if a.x >= a.y && a.x >= a.z {
        if d.x > 0.0 { f = 0.0; p = vec2<f32>(-d.z, -d.y) / a.x; }
        else { f = 1.0; p = vec2<f32>(d.z, -d.y) / a.x; }
    } else if a.y >= a.z {
        if d.y > 0.0 { f = 2.0; p = vec2<f32>(d.x, d.z) / a.y; }
        else { f = 3.0; p = vec2<f32>(d.x, -d.z) / a.y; }
    } else {
        if d.z > 0.0 { f = 4.0; p = vec2<f32>(d.x, -d.y) / a.z; }
        else { f = 5.0; p = vec2<f32>(-d.x, -d.y) / a.z; }
    }
    return vec3<f32>(p * 0.5 + 0.5, f);
}

// Where `uv` (from `cube_uv`) is in a slot's maps for a level of roughness.
// But for the first, sharp level, a face's outer texels lie on the cube's
// edges, so neighbouring faces agree there and no seam shows.
fn ponko_environment_pixel(uv: vec3<f32>, level: f32) -> vec2<f32> {
    if level < 0.5 {
        return vec2<f32>(uv.z * 128.0, 0.0) + clamp(uv.xy * 128.0, vec2<f32>(0.5), vec2<f32>(127.5));
    }
    let size = 128.0 / exp2(min(level, 4.0));
    let corner = vec2<f32>(max(level - 4.0, 0.0) * 48.0 + uv.z * size, 256.0 - size * 2.0);
    return corner + 0.5 + uv.xy * (size - 1.0);
}

fn environment_sample(slot: f32, direction: vec3<f32>, roughness: f32, diffuse: bool) -> vec3<f32> {
    let uv = cube_uv(direction);
    let row = vec2<f32>(0.0, 128.0 + slot * 256.0);
    if diffuse {
        let pixel = row + vec2<f32>(800.5 + uv.z * 16.0, 0.5) + uv.xy * 15.0;
        return textureSampleLevel(sky_texture, sky_sampler, pixel / vec2<f32>(1024.0, 1536.0), 0.0).rgb;
    }
    let level = clamp(roughness, 0.0, 1.0) * 7.0;
    let low = floor(level);
    let lo = row + ponko_environment_pixel(uv, low);
    let hi = row + ponko_environment_pixel(uv, min(low + 1.0, 7.0));
    return mix(textureSampleLevel(sky_texture, sky_sampler, lo / vec2<f32>(1024.0, 1536.0), 0.0).rgb,
        textureSampleLevel(sky_texture, sky_sampler, hi / vec2<f32>(1024.0, 1536.0), 0.0).rgb, fract(level));
}
fn probe_weight(p: ReflectionVolume, world: vec3<f32>) -> f32 {
    if p.center.w <= 0.0 { return 0.0; }
    let edge = p.size.xyz - abs(world - p.center.xyz);
    let distance = min(edge.x, min(edge.y, edge.z));
    if distance <= 0.0 { return 0.0; }
    // `params.z` of it gives way to the sky while it passes its slot on.
    return clamp(distance / max(p.size.w, 0.00001), 0.0, 1.0) * (1.0 - p.params.z);
}
fn probe_direction(p: ReflectionVolume, world: vec3<f32>, ray: vec3<f32>) -> vec3<f32> {
    if p.params.y == 0.0 { return ray; }
    let local = world - p.center.xyz;
    let safe_ray = select(vec3<f32>(0.000001), ray, abs(ray) > vec3<f32>(0.000001));
    let times = (select(-p.size.xyz, p.size.xyz, safe_ray > vec3<f32>(0.0)) - local) / safe_ray;
    let t = min(times.x, min(times.y, times.z));
    return local + ray * t;
}
// The opaque pass's screen-space reflection at this pixel (see ssr.wgsl):
// what the reflected ray hit on screen, and how much it counts. Zero
// elsewhere, and where the ray found nothing.
var<private> screen_reflection: vec4<f32> = vec4<f32>(0.0);
// Global illumination's bounced light at this pixel (see gi.wgsl): rgb, and
// how much it replaces the ambient light in a. Zero without it.
var<private> bounced_light: vec4<f32> = vec4<f32>(0.0);

fn environment_light(s: Surface, f0: vec3<f32>) -> vec3<f32> {
    var ray = reflect(-s.view, s.normal);
    if MATERIAL_LAYERS {
        ray = layered_reflection(s, ray);
    }
    // In steps, the light from all around is nearly the same on every side.
    let toon = ponko_toon();
    var around = s.normal;
    if toon.x > 0.0 {
        around = normalize(s.normal * 0.35 + vec3<f32>(0.0, 0.65, 0.0));
    }
    // The two smallest volumes around this pixel: a room inside a bigger one
    // comes first. Each takes its fade's share of what is left; the sky gets the rest.
    var first = 4u; var second = 4u; var size1 = 1.0e30; var size2 = 1.0e30;
    for (var i = 0u; i < 4u; i++) {
        let p = frame.probes[i];
        if probe_weight(p, s.world) > 0.0 {
            let size = p.size.x * p.size.y * p.size.z;
            if size < size1 { second = first; size2 = size1; first = i; size1 = size; }
            else if size < size2 { second = i; size2 = size; }
        }
    }
    var remaining = 1.0;
    var diffuse = vec3<f32>(0.0);
    var specular = vec3<f32>(0.0);
    for (var j = 0u; j < 2u; j++) {
        let index = select(first, second, j == 1u);
        if index < 4u {
            let p = frame.probes[index];
            let share = remaining * probe_weight(p, s.world) * p.params.x;
            remaining *= 1.0 - probe_weight(p, s.world);
            diffuse += environment_sample(p.center.w, around, 0.0, true) * share;
            specular += environment_sample(p.center.w, probe_direction(p, s.world, ray), s.roughness, false) * share;
        }
    }
    diffuse += environment_sample(0.0, around, 0.0, true) * remaining;
    specular += environment_sample(0.0, ray, s.roughness, false) * remaining;
    // Bounced light replaces the ambient light where the probes cover this
    // point. Where it's darker (indoors), reflections of the sky darken too.
    if bounced_light.a > 0.0 {
        let luma = vec3<f32>(0.2126, 0.7152, 0.0722);
        var dimmer = clamp(dot(bounced_light.rgb, luma) / max(dot(diffuse, luma), 1e-4), 0.0, 1.0);
        // What the game leaves of the ambient light where the sky isn't.
        let left = (1.0 - dimmer) * (frame.gi[0].y % 2.0);
        specular *= mix(1.0, dimmer + left, bounced_light.a);
        diffuse = mix(diffuse, bounced_light.rgb + diffuse * left, bounced_light.a);
    }
    // What's on screen replaces the environment where the reflected ray hit
    // it, with filtered reflections on glossy surfaces.
    specular = mix(specular, screen_reflection.rgb, screen_reflection.a * (1.0 - smoothstep(0.35, 0.6, s.roughness)));
    if toon.x > 0.0 {
        specular *= ponko_toon_gloss(s.roughness);
    }
    let nv = max(dot(s.normal, s.view), 0.0);
    let uv = (vec2<f32>(800.0, 0.0) + clamp(vec2<f32>(nv, s.roughness) * 128.0, vec2<f32>(0.5), vec2<f32>(127.5))) / vec2<f32>(1024.0, 1536.0);
    let brdf = textureSampleLevel(sky_texture, sky_sampler, uv, 0.0).rg;
    if MATERIAL_LAYERS {
        return layered_ambient(s, diffuse, specular, brdf);
    }
    return (diffuse * s.albedo * (1.0 - s.metallic) + specular * (f0 * brdf.x + brdf.y) * ponko_specular_occlusion_value) * s.occlusion;
}

// How much of a light from direction `l` a thin surface sends on through: as
// it falls on its back, and more toward an eye that looks into the light.
fn ponko_light_through(s: Surface, l: vec3<f32>) -> f32 {
    let back = max(dot(-s.normal, l), 0.0);
    // Diffuse through a thin layer, and a forward lobe around the light.
    let forward = pow(clamp(dot(s.view, -l), 0.0, 1.0), 8.0);
    return (back + forward * 0.6 * (0.3 + 0.7 * back)) / PI;
}

// The light a translucent surface (`ponko_set_translucency`) lets through
// from behind: the sun at `sun` (its shadows and clouds applied) on its
// back side, part of it scattered forward toward the viewer looking into
// the light, and the sky's light from behind it.
fn ponko_translucent_light(s: Surface, sun: f32) -> vec3<f32> {
    let sun_through = frame.sun_color.rgb * sun * ponko_light_through(s, frame.sun_dir.xyz);
    var sky_through = environment_sample(0.0, -s.normal, 0.0, true) * s.occlusion;
    // Where bounced light says that the sky isn't (indoors), none comes
    // through. The underside of a leaf outdoors gets a third of the sky's.
    if bounced_light.a > 0.0 {
        let luma = vec3<f32>(0.2126, 0.7152, 0.0722);
        let there = clamp(3.0 * dot(bounced_light.rgb, luma) / max(dot(sky_through, luma), 1e-4), 0.0, 1.0);
        sky_through *= mix(1.0, max(there, frame.gi[0].y % 2.0), bounced_light.a);
    }
    return ponko_translucency_value * (sun_through + sky_through);
}

// The environment's light from `ray` for a surface of `roughness` at
// `world`: the reflection volumes around it, then the sky, as
// `environment_light` reflects (without screen-space reflections or
// global illumination). For a second reflection, a clear coat's.
fn environment_reflection(world: vec3<f32>, ray: vec3<f32>, roughness: f32) -> vec3<f32> {
    var remaining = 1.0;
    var specular = vec3<f32>(0.0);
    for (var i = 0u; i < 4u; i++) {
        let p = frame.probes[i];
        let weight = probe_weight(p, world);
        if weight > 0.0 {
            specular += environment_sample(p.center.w, probe_direction(p, world, ray), roughness, false) * remaining * weight * p.params.x;
            remaining *= 1.0 - weight;
        }
    }
    return specular + environment_sample(0.0, ray, roughness, false) * remaining;
}

// The split-sum lookup (scale, bias of f0) for `n_v` and `roughness`.
fn environment_brdf(n_v: f32, roughness: f32) -> vec2<f32> {
    let uv = (vec2<f32>(800.0, 0.0) + clamp(vec2<f32>(n_v, roughness) * 128.0, vec2<f32>(0.5), vec2<f32>(127.5))) / vec2<f32>(1024.0, 1536.0);
    return textureSampleLevel(sky_texture, sky_sampler, uv, 0.0).rg;
}

// The sun's shadow, for material shaders, screen effects and compute passes.
// Where `world` falls in shadow cascade `i`: the shadow map uv, the depth
// to compare, and how near the edge of the cascade's box it is (0 at the
// center, 1 at the edge, more outside).
fn cascade_coords(i: i32, world: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    // Looking up a little off the surface keeps it from shadowing itself.
    let offset = n * frame.shadow.z * frame.cascade_texel[i];
    let clip = frame.sun_view_proj[i] * vec4<f32>(world + offset, 1.0);
    let ndc = clip.xyz / clip.w;
    let edge = max(max(abs(ndc.x), abs(ndc.y)), select(0.0, 2.0, ndc.z > 1.0));
    return vec4<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5, ndc.z, edge);
}

// How much light cascade `i` lets through at `c` (from `cascade_coords`),
// softened by `Lighting::shadow_filter`: one bilinear lookup (2x2 texels),
// four half a texel apart (3x3), nine a texel apart (4x4), or a 5x5 or 7x7
// tent (`ponko_cascade_tent`). Contact-hardening (4) filters as `Softest` here.
fn cascade_light(i: i32, c: vec4<f32>) -> f32 {
    let soft = frame.light_shadow.w;
    if soft < 1.5 {
        return textureSampleCompareLevel(shadow_map, shadow_sampler, c.xy, i, c.z);
    }
    // ---- tent filters: begin ----
    if soft > 4.5 {
        return ponko_cascade_tent(i, c, select(3, 4, soft > 5.5));
    }
    // ---- tent filters: end ----
    if soft < 2.5 {
        var four = 0.0;
        for (var y = -1; y <= 1; y += 2) {
            for (var x = -1; x <= 1; x += 2) {
                let at = c.xy + vec2<f32>(f32(x), f32(y)) * 0.5 * frame.shadow.y;
                four += textureSampleCompareLevel(shadow_map, shadow_sampler, at, i, c.z);
            }
        }
        return four / 4.0;
    }
    var lit = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = c.xy + vec2<f32>(f32(x), f32(y)) * frame.shadow.y;
            lit += textureSampleCompareLevel(shadow_map, shadow_sampler, at, i, c.z);
        }
    }
    return lit / 9.0;
}

// The share of a tent `r` texels in radius (its area 1) left of `x`.
fn ponko_tent_below(x: f32, r: f32) -> f32 {
    let t = clamp(x, -r, r);
    if t < 0.0 {
        return (t + r) * (t + r) / (2.0 * r * r);
    }
    return 1.0 - (r - t) * (r - t) / (2.0 * r * r);
}

// Cascade `i`'s light at `c` through a tent `pairs - 0.5` texels in radius
// (`ShadowFilter::Tent5`: 3 pairs, `Tent7`: 4): each texel's lookup weighted
// by the tent's area over that texel, both ways. Along each axis the tent
// covers `2 * pairs` texels; each pair of neighbors is one bilinear lookup
// between them, placed so the hardware's blend gives their weights' ratio,
// and weighted by their sum: 9 lookups for 5x5, 16 for 7x7.
fn ponko_cascade_tent(i: i32, c: vec4<f32>, pairs: i32) -> f32 {
    let r = f32(pairs) - 0.5;
    // In texels, with the texels' centers on whole numbers.
    let u = c.xy / frame.shadow.y - 0.5;
    let base = floor(u);
    let f = u - base;
    var at_x: array<f32, 4>;
    var at_y: array<f32, 4>;
    var w_x: array<f32, 4>;
    var w_y: array<f32, 4>;
    for (var p = 0; p < pairs; p++) {
        // The pair's first texel, from the one at `base`.
        let k = vec2<f32>(f32(2 * p + 1 - pairs));
        let lo = vec2<f32>(ponko_tent_below(k.x - 0.5 - f.x, r), ponko_tent_below(k.y - 0.5 - f.y, r));
        let mid = vec2<f32>(ponko_tent_below(k.x + 0.5 - f.x, r), ponko_tent_below(k.y + 0.5 - f.y, r));
        let hi = vec2<f32>(ponko_tent_below(k.x + 1.5 - f.x, r), ponko_tent_below(k.y + 1.5 - f.y, r));
        let w = hi - lo;
        let t = (hi - mid) / max(w, vec2<f32>(1e-6));
        let at = (base + k + t + 0.5) * frame.shadow.y;
        at_x[p] = at.x;
        at_y[p] = at.y;
        w_x[p] = w.x;
        w_y[p] = w.y;
    }
    var lit = 0.0;
    for (var y = 0; y < pairs; y++) {
        for (var x = 0; x < pairs; x++) {
            let at = vec2<f32>(at_x[x], at_y[y]);
            lit += w_x[x] * w_y[y] * textureSampleCompareLevel(shadow_map, shadow_sampler, at, i, c.z);
        }
    }
    return lit;
}

// How many texels past the point the sun filter's lookups reach: one for
// the fixed filters up to `Softest`, the tent's half width for the tents.
fn ponko_cascade_reach() -> f32 {
    let soft = frame.light_shadow.w;
    if soft > 5.5 {
        return 4.0;
    }
    if soft > 4.5 {
        return 3.0;
    }
    return 1.0;
}

// ---- contact-hardening sun shadows: begin ----
// (`ShadowFilter::ContactHardening`.) The GL backend can't load a texel of a
// depth texture, so it replaces this part, line for line, with a
// `contact_light` that filters as `Softest` (see `without_contact_shadows`).

// How far out point `k` of 16 lies on a spiral filling the unit disc evenly
// (a Vogel disc). Each point's direction is the last one's turned by the
// golden angle (`ponko_contact_next`): the turn's own sine and cosine are the only
// ones worked out, not 32 a pixel.
fn ponko_contact_out(k: i32) -> f32 {
    return sqrt((f32(k) + 0.5) / 16.0);
}
fn ponko_contact_next(d: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(d.x * -0.73736888 - d.y * 0.67549029, d.x * 0.67549029 + d.y * -0.73736888);
}

// How much light cascade `i` lets through at `c` (from `cascade_coords`),
// with an edge as wide as the sun seen from the caster makes it, in world
// units: first the casters within `contact_search(i)` of the point and
// their mean distance from it (16 reads of the depths), then 16 lookups
// across the edge's width. `n` is the surface's normal: each read is
// compared with the depth the surface's plane has there, so a sloped
// surface doesn't shadow itself. `turn` turns the pattern (per pixel).
fn contact_light(i: i32, c: vec4<f32>, n: vec3<f32>, turn: f32) -> f32 {
    let m = frame.sun_view_proj[i];
    // The cascade's axes in the world, and its scales (orthographic).
    let ax = vec3<f32>(m[0].x, m[1].x, m[2].x);
    let ay = vec3<f32>(m[0].y, m[1].y, m[2].y);
    let az = vec3<f32>(m[0].z, m[1].z, m[2].z);
    let scale = vec3<f32>(length(ax), length(ay), length(az));
    // Shadow map uv per world unit along its x and y (uv's y points down).
    let to_uv = vec2<f32>(0.5 * scale.x, -0.5 * scale.y);
    // The depth (world units along the sunlight) the surface's plane gains
    // per world unit across the map; the depth grows away from the sun.
    let facing = max(dot(n, -az / scale.z), 0.25);
    let slope = vec2<f32>(dot(n, ax / scale.x), dot(n, ay / scale.y)) / facing * scale.z;
    let texel = frame.cascade_texel[i];
    let bias = 0.5 * texel * scale.z;
    let search = contact_search(i);
    let size = vec2<i32>(textureDimensions(shadow_map));
    var blockers = 0.0;
    var gap = 0.0;
    let first = vec2<f32>(cos(turn), sin(turn));
    var way = first;
    for (var k = 0; k < 16; k++) {
        let o = way * ponko_contact_out(k) * search;
        way = ponko_contact_next(way);
        let at = clamp(vec2<i32>((c.xy + o * to_uv) * vec2<f32>(size)), vec2<i32>(0), size - 1);
        let depth = textureLoad(shadow_map, at, i, 0);
        // Nothing is drawn past the map's far end, 1: empty there isn't a caster.
        let surface = min(c.z + dot(slope, o) - bias, 1.0);
        if depth < surface {
            blockers += 1.0;
            gap += surface - depth;
        }
    }
    if blockers == 0.0 {
        return 1.0;
    }
    if blockers == 16.0 {
        // Casters all around, at most the edge's width away: in shadow.
        return 0.0;
    }
    // The casters' mean distance in world units gives the edge's width; no
    // narrower than `Softest`'s edge in this cascade, no wider than searched.
    let distance = gap / blockers / scale.z;
    let radius = clamp(0.5 * frame.sun_dir.w * distance, 1.5 * texel, search);
    var lit = 0.0;
    way = first;
    for (var k = 0; k < 16; k++) {
        let o = way * ponko_contact_out(k) * radius;
        way = ponko_contact_next(way);
        let surface = min(c.z + dot(slope, o) - bias, 1.0);
        lit += textureSampleCompareLevel(shadow_map, shadow_sampler, c.xy + o * to_uv, i, surface);
    }
    return lit / 16.0;
}
// ---- contact-hardening sun shadows: end ----

// How far, in world units, contact-hardening shadows look for casters
// around a point in cascade `i`: half the edge a caster a quarter of the
// shadow distance away casts, and at least `Softest`'s edge there. The same
// in every cascade, so an edge keeps its width where two cascades meet.
fn contact_search(i: i32) -> f32 {
    return max(0.125 * frame.sun_dir.w * frame.shadow.w, 1.5 * frame.cascade_texel[i]);
}

// Whether the sun's shadows are contact-hardening this frame.
fn contact_hardening() -> bool {
    return frame.light_shadow.w > 3.5 && frame.light_shadow.w < 4.5 && frame.sun_dir.w > 0.0;
}

// How the contact-hardening lookups turn at `world`: by a different angle
// at each pixel (interleaved gradient noise), and also each frame with
// temporal antialiasing on (its jitter is 0 without), so the antialiasing
// averages the pattern away; without it the pattern stays still.
fn contact_turn(world: vec3<f32>) -> f32 {
    let clip = frame.view_proj * vec4<f32>(world, 1.0);
    let pixel = floor((clip.xy / clip.w * vec2<f32>(0.5, -0.5) + 0.5) * frame.screen.xy);
    var per_frame = 0.0;
    if any(frame.jitter.xy != vec2<f32>(0.0)) {
        per_frame = fract(sin(dot(frame.jitter.xy, vec2<f32>(12.9898, 78.233))) * 43758.5453);
    }
    let noise = fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
    return (noise + per_frame) * 6.28318531;
}

// How much light cascade `i` lets through at `c`, with this frame's filter.
fn sun_cascade_light(i: i32, c: vec4<f32>, n: vec3<f32>, turn: f32, contact: bool) -> f32 {
    if contact {
        return contact_light(i, c, n, turn);
    }
    return cascade_light(i, c);
}

// How much sun reaches `world` (0 in shadow, 1 lit). The first cascade
// whose box holds the point gives the sharpest shadow; near that box's edge
// it fades into the next cascade, so the step between them doesn't show.
// Only the cascades used are sampled.
fn sunlight(world: vec3<f32>, n: vec3<f32>) -> f32 {
    let count = i32(frame.shadow.x);
    // Towards the shadow distance, shadows fade out.
    let fade = smoothstep(0.85, 1.0, distance(world, frame.camera.xyz) / frame.shadow.w);
    let clouds = cloud_light(world);
    if count == 0 || fade >= 1.0 {
        return clouds;
    }
    let contact = contact_hardening();
    var turn = 0.0;
    if contact {
        turn = contact_turn(world);
    }
    var lit = 1.0;
    for (var i = 0; i < count; i++) {
        let c = cascade_coords(i, world, n);
        // The 3x3 filter reaches one texel further out than the point, the
        // tents up to four; contact-hardening lookups as far as they
        // search, and a texel.
        var inside = 1.0 - 2.0 * ponko_cascade_reach() * frame.shadow.y;
        if contact {
            let m = frame.sun_view_proj[i];
            inside -= contact_search(i) * length(vec3<f32>(m[0].x, m[1].x, m[2].x));
        }
        if c.w < inside {
            lit = sun_cascade_light(i, c, n, turn, contact);
            let blend = smoothstep(0.85, 1.0, c.w / inside);
            if blend > 0.0 && i + 1 < count {
                lit = mix(lit, sun_cascade_light(i + 1, cascade_coords(i + 1, world, n), n, turn, contact), blend);
            }
            break;
        }
    }
    // A shadow takes away `Lighting::shadow_strength` of the sun.
    lit = mix(1.0, lit, frame.sun_color.w);
    return mix(lit, 1.0, fade) * clouds;
}

// Where the sky kit's cloud shadow map is in the IBL atlas (`sky_texture`):
// a 128 x 128 square at the start of the rows below the probes' maps.
const CLOUD_SHADOW_ORIGIN: vec2<f32> = vec2<f32>(0.0, 1408.0);
const CLOUD_SHADOW_SIZE: f32 = 128.0;

// How much sunlight the sky kit's clouds let through to `world`: 1 without
// the kit or its cloud shadows, less under a cloud. The map holds what gets
// through each point of the cloud layer's base along the sun; `world` is
// carried up to that base along the sun to look it up. Outside the map
// (kilometers away) the shadows fade out.
fn cloud_light(world: vec3<f32>) -> f32 {
    let strength = frame.sky_kit[4].w;
    let up = frame.sun_dir.y;
    if strength <= 0.0 || up <= 0.02 || frame.camera.w == 0.0 {
        return 1.0;
    }
    let base = frame.sky_kit[2].x;
    let at = world.xz + frame.sun_dir.xz * (max(base - world.y, 0.0) / up);
    let uv = (at - frame.sky_kit[4].xy) * frame.sky_kit[4].z + 0.5;
    let edge = max(abs(uv.x - 0.5), abs(uv.y - 0.5));
    let texel = clamp(uv * CLOUD_SHADOW_SIZE, vec2<f32>(0.5), vec2<f32>(CLOUD_SHADOW_SIZE - 0.5));
    let through = textureSampleLevel(sky_texture, sky_sampler, (CLOUD_SHADOW_ORIGIN + texel) / vec2<f32>(1024.0, 1536.0), 0.0).r;
    let reach = 1.0 - smoothstep(0.4, 0.5, edge);
    // Toward the horizon the sun's light comes through more air than
    // cloud: the shadows soften away as it sets.
    let low = smoothstep(0.02, 0.15, up);
    return mix(1.0, clamp(through, 0.0, 1.0), strength * reach * low);
}

// ---- Material layers ----
// Layers over the metallic-roughness surface, as glTF's material
// extensions describe them: clear coat, sheen, specular strength and color
// with the index of refraction, anisotropy and iridescence
// (`MaterialLayers`). `MATERIAL_LAYERS` is false in every shader but the
// layered build of the built-in one (see `compose_material`): a constant,
// so the others run none of the code it guards (Safari still checks it:
// see `ScreenSteps`).
const MATERIAL_LAYERS: bool = false;

// Which layers are on (`material.layer_info.x`).
const LAYER_CLEARCOAT: u32 = 1u;
const LAYER_SHEEN: u32 = 2u;
const LAYER_ANISOTROPY: u32 = 8u;
const LAYER_IRIDESCENCE: u32 = 16u;
const LAYER_TRANSMISSION: u32 = 32u;

// The layer maps, in `material.layer_info.y`'s order (two bits each: 0
// none, 1 or 2 the slot it is bound in).
const MAP_CLEARCOAT: u32 = 0u;
const MAP_CLEARCOAT_ROUGHNESS: u32 = 1u;
const MAP_CLEARCOAT_NORMAL: u32 = 2u;
const MAP_SHEEN_COLOR: u32 = 3u;
const MAP_SHEEN_ROUGHNESS: u32 = 4u;
const MAP_SPECULAR: u32 = 5u;
const MAP_SPECULAR_COLOR: u32 = 6u;
const MAP_ANISOTROPY: u32 = 7u;
const MAP_IRIDESCENCE: u32 = 8u;
const MAP_IRIDESCENCE_THICKNESS: u32 = 9u;

// A pixel's layers, from the material and its maps (see `fill_layers`).
struct Layers {
    on: u32,
    clearcoat: f32,
    clearcoat_roughness: f32,
    // Unit, world space: the coat's own normal map, else the mesh's.
    clearcoat_normal: vec3<f32>,
    sheen: vec3<f32>,
    sheen_roughness: f32,
    // A non-metal's reflectance head-on, and how strong its reflection is.
    f0: vec3<f32>,
    specular: f32,
    // 0 to 1, along `bitangent` across `tangent` (unit, world space).
    anisotropy: f32,
    tangent: vec3<f32>,
    bitangent: vec3<f32>,
    iridescence: f32,
    // The thin film's reflectance at this view, as metal or non-metal.
    film: vec3<f32>,
};

var<private> layers: Layers;
// The two layer images at this pixel (white where not bound).
var<private> layer_texel0: vec4<f32> = vec4<f32>(1.0);
var<private> layer_texel1: vec4<f32> = vec4<f32>(1.0);
var<private> layer_uv: vec2<f32>;
var<private> layer_uv1: vec2<f32>;

// How the mesh's position and texture coordinates change from this pixel to
// the next across (`*_x`) and down (`*_y`) the screen. `surface_at` takes
// them and passes them in: nothing in this file uses `dpdx`, `dpdy` or an
// implicit-derivative `textureSample*`. Browsers check those for uniform
// control flow, and Safari's WebGPU also rejects them in functions that no
// fragment shader reaches, such as these in a compute shader or in a
// material without layers.
struct ScreenSteps {
    world_x: vec3<f32>,
    world_y: vec3<f32>,
    uv_x: vec2<f32>,
    uv_y: vec2<f32>,
    uv1_x: vec2<f32>,
    uv1_y: vec2<f32>,
};
var<private> layer_steps: ScreenSteps;
// How a crowd's `static_instance` poses the corner; others leave it alone.
var<private> ponko_corner_pose: mat3x3<f32> = mat3x3<f32>(1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0);
// The way the mesh's u grows here, between its corners' (zero: unknown).
var<private> ponko_layer_along_u: vec3<f32>;

// The screen steps of `map_uv(uv, uv1, kind)`. The map is affine (a 2 x 3
// matrix on the coordinates), so a step goes through its linear part.
fn layer_uv_steps(kind: u32) -> mat2x2<f32> {
    let origin = map_uv(vec2<f32>(0.0), vec2<f32>(0.0), kind);
    let x = map_uv(layer_steps.uv_x, layer_steps.uv1_x, kind) - origin;
    let y = map_uv(layer_steps.uv_y, layer_steps.uv1_y, kind) - origin;
    return mat2x2<f32>(x, y);
}

// `t`'s texel at `uv`, whose screen steps are `steps`, with the mip bias of
// `textureSampleBias(t, material_sampler, uv, texture_mip_bias())`: scaling
// the steps by 2^bias moves the level of detail by the bias.
fn layer_sample0(uv: vec2<f32>, steps: mat2x2<f32>) -> vec4<f32> {
    let scale = exp2(texture_mip_bias());
    return textureSampleGrad(custom_texture0, material_sampler, uv, steps[0] * scale, steps[1] * scale);
}

fn layer_sample1(uv: vec2<f32>, steps: mat2x2<f32>) -> vec4<f32> {
    let scale = exp2(texture_mip_bias());
    return textureSampleGrad(custom_texture1, material_sampler, uv, steps[0] * scale, steps[1] * scale);
}

// Map `kind`'s texel, or `otherwise` without one.
fn layer_map(kind: u32, otherwise: vec4<f32>) -> vec4<f32> {
    let slot = (material.layer_info.y >> (2u * kind)) & 3u;
    if MATERIAL_MULTI_UV {
        let uv = map_uv(layer_uv, layer_uv1, UV_LAYER_START + kind);
        let steps = layer_uv_steps(UV_LAYER_START + kind);
        if slot == 1u {
            return layer_sample0(uv, steps);
        }
        if slot == 2u {
            return layer_sample1(uv, steps);
        }
        return otherwise;
    }
    if slot == 1u {
        return layer_texel0;
    }
    if slot == 2u {
        return layer_texel1;
    }
    return otherwise;
}

fn has_layer_map(kind: u32) -> bool {
    return ((material.layer_info.y >> (2u * kind)) & 3u) != 0u;
}

fn layer_max3(v: vec3<f32>) -> f32 {
    return max(v.x, max(v.y, v.z));
}

// The texture directions at this pixel (Schüler's cotangent frame), for
// texture coordinates with the screen steps `uv_steps`.
fn layer_frame(uv_steps: mat2x2<f32>, geometric: vec3<f32>) -> mat2x3<f32> {
    let dp1 = layer_steps.world_x;
    let dp2 = -layer_steps.world_y;
    let duv1 = uv_steps[0];
    let duv2 = -uv_steps[1];
    let dp2perp = cross(dp2, geometric);
    let dp1perp = cross(geometric, dp1);
    let t = dp2perp * duv1.x + dp1perp * duv2.x;
    let b = dp2perp * duv1.y + dp1perp * duv2.y;
    let inv = inverseSqrt(max(max(dot(t, t), dot(b, b)), 1e-20));
    return mat2x3<f32>(t * inv, b * inv);
}

// The directions the surface runs in where only u grows, and only v (the
// tangents of glTF and MikkTSpace), for texture coordinates with the screen
// steps `uv_steps`: unit vectors along the surface `normal` faces off. Both
// triangles of a round mesh's square share the edges these follow, where
// `layer_frame`'s directions differ between them: a stretched highlight
// shows that as steps. Zero where the coordinates don't change.
fn ponko_layer_tangents(uv_steps: mat2x2<f32>, normal: vec3<f32>) -> mat2x3<f32> {
    let x = uv_steps[0];
    let y = uv_steps[1];
    let turn = select(-1.0, 1.0, x.x * y.y - x.y * y.x >= 0.0);
    let t = (layer_steps.world_x * y.y - layer_steps.world_y * x.y) * turn;
    let b = (layer_steps.world_y * x.x - layer_steps.world_x * y.x) * turn;
    let along = t - normal * dot(normal, t);
    let across = b - normal * dot(normal, b);
    return mat2x3<f32>(
        along * inverseSqrt(max(dot(along, along), 1e-30)),
        across * inverseSqrt(max(dot(across, across), 1e-30)),
    );
}

// The direction a corner's packed normal holds in its fourth part, across
// the normal (see tangents.rs); zero for none.
fn ponko_corner_direction(packed: vec4<f32>) -> vec3<f32> {
    let byte = round(packed.w * 127.0);
    if byte == 0.0 {
        return vec3<f32>(0.0);
    }
    let angle = (byte + select(126.5, 127.5, byte < 0.0)) / 254.0 * 6.2831853 - 3.14159265;
    let n = packed.xyz;
    let side = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (side + n.z);
    let x = vec3<f32>(1.0 + side * n.x * n.x * a, side * n.x * n.y * a, -side * n.x);
    let y = vec3<f32>(n.x * n.y * a, side + n.y * n.y * a, -n.y);
    return x * cos(angle) + y * sin(angle);
}

// The anisotropy's texture directions at this pixel: along u as the mesh's
// corners have it, smooth from triangle to triangle, and square to it along
// v. From the screen steps `uv_steps` alone where the corners don't say: no
// texture coordinates, the second set, or coordinates the material turns.
fn ponko_anisotropy_directions(uv_steps: mat2x2<f32>, normal: vec3<f32>, kind: u32) -> mat2x3<f32> {
    let own = ponko_layer_tangents(uv_steps, normal);
    var u = vec2<f32>(material.uv_transform[0].x, material.uv_transform[1].x);
    var v = vec2<f32>(material.uv_transform[0].y, material.uv_transform[1].y);
    if MATERIAL_MULTI_UV {
        let origin = map_uv(vec2<f32>(0.0), vec2<f32>(0.0), kind);
        u = map_uv(vec2<f32>(1.0, 0.0), vec2<f32>(0.0), kind) - origin;
        v = map_uv(vec2<f32>(0.0, 1.0), vec2<f32>(0.0), kind) - origin;
    }
    let flat_along = ponko_layer_along_u - normal * dot(normal, ponko_layer_along_u);
    let size = dot(flat_along, flat_along);
    if u.x == 0.0 || abs(u.y) + abs(v.x) > 1e-4 * (abs(u.x) + abs(v.y)) || size < 0.01 * dot(ponko_layer_along_u, ponko_layer_along_u) || size == 0.0 {
        return own;
    }
    let along = flat_along * inverseSqrt(size) * sign(u.x);
    let across = cross(normal, along);
    return mat2x3<f32>(along, across * select(-1.0, 1.0, dot(across, own[1]) >= 0.0));
}

// Fills `layers`. `steps` are the screen steps of `uv`, `uv1` and the
// position (see `ScreenSteps`).
fn fill_layers(s: Surface, uv: vec2<f32>, uv1: vec2<f32>, steps: ScreenSteps, geometric: vec3<f32>, transformed_normal: vec3<f32>) {
    let info = material.layer_info;
    layer_steps = steps;
    if MATERIAL_MULTI_UV {
        layer_uv = uv;
        layer_uv1 = uv1;
    } else {
        let uv_steps = mat2x2<f32>(steps.uv_x, steps.uv_y);
        if (info.z & 1u) != 0u {
            layer_texel0 = layer_sample0(uv, uv_steps);
        }
        if (info.z & 2u) != 0u {
            layer_texel1 = layer_sample1(uv, uv_steps);
        }
    }
    var anisotropy_steps = mat2x2<f32>(steps.uv_x, steps.uv_y);
    let anisotropy_kind = select(UV_BASE, UV_LAYER_START + MAP_ANISOTROPY, has_layer_map(MAP_ANISOTROPY));
    if MATERIAL_MULTI_UV {
        anisotropy_steps = layer_uv_steps(anisotropy_kind);
    }
    let basis = layer_frame(anisotropy_steps, geometric);
    let t = basis[0];
    let b = basis[1];
    var l: Layers;
    l.on = info.x;
    let values = material.layers;
    // At most 1 (as every cosine here that ends in a Fresnel term): the dot
    // product of two unit vectors can round past it, and `pow` of the
    // negative `1 - cosine` is NaN on some GPUs (see `direct_light`).
    let n_v = clamp(dot(s.normal, s.view), 1e-4, 1.0);

    // Clear coat: amount in red, roughness in green.
    l.clearcoat = values[0].x * layer_map(MAP_CLEARCOAT, vec4<f32>(1.0)).r;
    l.clearcoat_roughness = clamp(values[0].y * layer_map(MAP_CLEARCOAT_ROUGHNESS, vec4<f32>(1.0)).g, 0.03, 1.0);
    l.clearcoat_normal = geometric;
    if has_layer_map(MAP_CLEARCOAT_NORMAL) {
        var m = ponko_normal_from_map(layer_map(MAP_CLEARCOAT_NORMAL, vec4<f32>(0.5, 0.5, 1.0, 1.0)).xyz);
        m = vec3<f32>(m.xy * values[0].z, m.z);
        // glTF: +Y up the image, along -v (see `surface_at`).
        var coat_basis = basis;
        if MATERIAL_MULTI_UV {
            coat_basis = layer_frame(layer_uv_steps(UV_LAYER_START + MAP_CLEARCOAT_NORMAL), geometric);
        }
        l.clearcoat_normal = normalize(coat_basis[0] * m.x - coat_basis[1] * m.y + geometric * m.z);
    }

    // Sheen: color in red, green and blue (read as sRGB), roughness in alpha.
    l.sheen = values[1].rgb * layer_map(MAP_SHEEN_COLOR, vec4<f32>(1.0)).rgb;
    l.sheen_roughness = clamp(values[1].w * layer_map(MAP_SHEEN_ROUGHNESS, vec4<f32>(1.0)).a, 0.0, 1.0);

    // Specular: color in red, green and blue (sRGB), strength in alpha;
    // the reflectance head-on from the index of refraction.
    let ior = values[3].x;
    let reflectance = (ior - 1.0) / (ior + 1.0);
    l.f0 = min(reflectance * reflectance * values[2].rgb * layer_map(MAP_SPECULAR_COLOR, vec4<f32>(1.0)).rgb, vec3<f32>(1.0));
    l.specular = values[2].w * layer_map(MAP_SPECULAR, vec4<f32>(1.0)).a;

    // Anisotropy: a direction in the texture's directions (red, green:
    // -1 to 1, +Y up the image), turned by the rotation, and a strength
    // (blue). Negative strengths stretch across the direction.
    l.anisotropy = 0.0;
    l.tangent = t;
    l.bitangent = b;
    if (info.x & LAYER_ANISOTROPY) != 0u {
        let texel = layer_map(MAP_ANISOTROPY, vec4<f32>(1.0, 0.5, 1.0, 1.0));
        let d = texel.rg * 2.0 - 1.0;
        let c = values[3].z;
        let sn = values[3].w;
        let turned = vec2<f32>(c * d.x - sn * d.y, sn * d.x + c * d.y);
        var strength = values[3].y * texel.b;
        let directions = ponko_anisotropy_directions(anisotropy_steps, s.normal, anisotropy_kind);
        let along = directions[0] * turned.x - directions[1] * turned.y;
        var tangent = normalize(along - s.normal * dot(s.normal, along) + vec3<f32>(1e-6, 0.0, 0.0));
        var bitangent = cross(s.normal, tangent);
        if strength < 0.0 {
            let swap = tangent;
            tangent = bitangent;
            bitangent = swap;
            strength = -strength;
        }
        l.anisotropy = clamp(strength, 0.0, 1.0);
        l.tangent = tangent;
        l.bitangent = bitangent;
    }

    // Iridescence: amount in red, thickness (between the two) in green.
    l.iridescence = 0.0;
    l.film = vec3<f32>(0.0);
    if (info.x & LAYER_IRIDESCENCE) != 0u {
        l.iridescence = clamp(values[4].x * layer_map(MAP_IRIDESCENCE, vec4<f32>(1.0)).r, 0.0, 1.0);
        let thickness = mix(values[4].z, values[4].w, layer_map(MAP_IRIDESCENCE_THICKNESS, vec4<f32>(1.0)).g);
        let base = mix(l.f0, s.albedo, s.metallic);
        l.film = thin_film(1.0, values[4].y, n_v, thickness, base);
    }
    layers = l;
    // `info`, not `l`: `l` holds per-pixel values (the texture directions),
    // so a browser's uniformity analysis counts a branch on any of it as
    // non-uniform. The material's own flags keep the branch uniform, as
    // the other layers' branches are.
    if (info.x & LAYER_TRANSMISSION) != 0u {
        fill_transmission(transformed_normal);
    }
}

// ---- Direct light ----

// GGX with the height-correlated Smith visibility, stretched to roughness
// `at` along `layers.tangent` and `ab` along `layers.bitangent`: the
// specular term D * V (V holds the 1 / (4 n.l n.v)).
fn anisotropic_ggx(l: vec3<f32>, v: vec3<f32>, n: vec3<f32>, h: vec3<f32>, at: f32, ab: f32) -> f32 {
    let t = layers.tangent;
    let b = layers.bitangent;
    let n_l = max(dot(n, l), 1e-4);
    let n_v = max(dot(n, v), 1e-4);
    let a2 = at * ab;
    let f = vec3<f32>(ab * dot(t, h), at * dot(b, h), a2 * max(dot(n, h), 0.0));
    let w2 = a2 / max(dot(f, f), 1e-12);
    let d = a2 * w2 * w2 / PI;
    let gv = n_l * length(vec3<f32>(at * dot(t, v), ab * dot(b, v), n_v));
    let gl = n_v * length(vec3<f32>(at * dot(t, l), ab * dot(b, l), n_l));
    return d * clamp(0.5 / max(gv + gl, 1e-6), 0.0, 1.0);
}

// The specular term D * G / (4 n.l n.v) of GGX at `roughness`, as
// `direct_light` has it.
fn ggx_specular(n_l: f32, n_v: f32, n_h: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let d_denom = n_h * n_h * (a2 - 1.0) + 1.0;
    let d = a2 / (PI * d_denom * d_denom);
    let k = (roughness + 1.0) * (roughness + 1.0) / 8.0;
    let g = n_v / (n_v * (1.0 - k) + k) * n_l / (n_l * (1.0 - k) + k);
    return d * g / max(4.0 * n_v * n_l, 1e-4);
}

// The sheen's microfiber distribution (Estevez and Kulla's "Charlie").
fn sheen_distribution(roughness: f32, n_h: f32) -> f32 {
    let inv = 1.0 / max(roughness * roughness, 1e-6);
    let sin2 = max(1.0 - n_h * n_h, 0.0);
    return (2.0 + inv) * pow(sin2, inv * 0.5) / (2.0 * PI);
}

fn sheen_lambda_fit(x: f32, a: f32) -> f32 {
    let w = (1.0 - a) * (1.0 - a);
    let p = mix(21.5473, 25.3245, w);
    let q = mix(3.82987, 3.32435, w);
    let r = mix(0.19823, 0.16801, w);
    let s = mix(-1.97760, -1.27393, w);
    let u = mix(-4.32054, -4.85967, w);
    return p / (1.0 + q * pow(x, r)) + s * x + u;
}

fn sheen_lambda(c: f32, a: f32) -> f32 {
    if c < 0.5 {
        return exp(sheen_lambda_fit(c, a));
    }
    return exp(2.0 * sheen_lambda_fit(0.5, a) - sheen_lambda_fit(1.0 - c, a));
}

// The sheen's visibility (Estevez and Kulla), with the 1 / (4 n.l n.v).
fn sheen_visibility(n_l: f32, n_v: f32, roughness: f32) -> f32 {
    let a = max(roughness * roughness, 1e-6);
    return clamp(1.0 / ((1.0 + sheen_lambda(n_v, a) + sheen_lambda(n_l, a)) * (4.0 * n_v * n_l)), 0.0, 1.0);
}

// How much of the light coming from `mu` (its cosine to the normal) a
// white sheen of `roughness` reflects, over every direction: what it takes
// from the layer under it. A fit (RMS error 0.02) of the integral of the
// two functions above, made for this shader, which has no texture slot to
// spare for a table.
fn sheen_albedo(mu: f32, roughness: f32) -> f32 {
    let r = clamp(roughness, 0.05, 1.0);
    let a = 1.4924 + r * (-2.9561 + r * 2.3887);
    let b = 11.3448 + r * (-22.1403 + r * 12.57);
    let c = -0.1429 + r * (1.1099 - r * 1.0403);
    return clamp(a * exp(-b * mu) + c * (1.0 - mu), 0.0, 1.0);
}

// The light a layered surface reflects toward the viewer from a light in
// direction `l` bringing `radiance`: `direct_light` for the layered build.
fn layered_light(s: Surface, l: vec3<f32>, radiance: vec3<f32>) -> vec3<f32> {
    let n = s.normal;
    let v = s.view;
    let h = (l + v) / max(length(l + v), 1e-6);
    // At most 1, as in `direct_light`: `pow` of a negative number is NaN.
    let n_l = clamp(dot(n, l), 0.0, 1.0);
    let n_v = clamp(dot(n, v), 1e-4, 1.0);
    let v_h = clamp(dot(v, h), 0.0, 1.0);
    let schlick = pow(1.0 - v_h, 5.0);
    var color = vec3<f32>(0.0);
    if transmission.diffuse > 0.0 || transmission.scatter > 0.0 {
        let exit_fresnel = pow(1.0 - n_v, 5.0);
        let reflected = layers.specular * layer_max3(layers.f0 + (1.0 - layers.f0) * exit_fresnel);
        color = transmitted_light(s, l, reflected);
    }
    if n_l > 0.0 {
        var specular = 0.0;
        if (layers.on & LAYER_ANISOTROPY) != 0u {
            let a = s.roughness * s.roughness;
            let at = mix(a, 1.0, layers.anisotropy * layers.anisotropy);
            specular = anisotropic_ggx(l, v, n, h, at, clamp(a, 0.001, 1.0));
        } else {
            specular = ggx_specular(n_l, n_v, max(dot(n, h), 0.0), s.roughness);
        }
        var dielectric_f = layers.f0 + (vec3<f32>(1.0) - layers.f0) * schlick;
        var metal_f = s.albedo + (vec3<f32>(1.0) - s.albedo) * schlick;
        if (layers.on & LAYER_IRIDESCENCE) != 0u {
            dielectric_f = mix(dielectric_f, layers.film, layers.iridescence);
            metal_f = mix(metal_f, layers.film, layers.iridescence);
        }
        // A non-metal: diffuse under a reflection as strong as `specular`.
        let diffuse_share = (1.0 - transmission.factor) * (1.0 - transmission.diffuse);
        let dielectric = diffuse_share * s.albedo / PI * (1.0 - layers.specular * layer_max3(dielectric_f))
            + dielectric_f * (layers.specular * specular);
        var base = mix(dielectric, metal_f * specular, s.metallic);
        if (layers.on & LAYER_SHEEN) != 0u {
            let strongest = layer_max3(layers.sheen);
            let r = layers.sheen_roughness;
            let under = min(1.0 - strongest * sheen_albedo(n_v, r), 1.0 - strongest * sheen_albedo(n_l, r));
            base = base * under + layers.sheen * (sheen_distribution(r, max(dot(n, h), 0.0)) * sheen_visibility(n_l, n_v, r));
        }
        color += base * n_l;
    }
    if (layers.on & LAYER_CLEARCOAT) != 0u {
        let c = layers.clearcoat_normal;
        let c_v = clamp(dot(c, v), 1e-4, 1.0);
        let c_l = max(dot(c, l), 0.0);
        // What the coat reflects head-on (4%: an index of refraction of 1.5)
        // it takes from the light reaching the base.
        let coat_f = 0.04 + 0.96 * pow(1.0 - c_v, 5.0);
        color *= 1.0 - layers.clearcoat * coat_f;
        if c_l > 0.0 {
            let f = 0.04 + 0.96 * schlick;
            color += layers.clearcoat * f * ggx_specular(c_l, c_v, max(dot(c, h), 0.0), layers.clearcoat_roughness) * c_l;
        }
    }
    return color * radiance;
}

// ---- Environment light ----

// The direction a layered surface reflects the environment from: for an
// anisotropic one, the normal bent toward the stretch (as the glTF Sample
// Viewer and Filament do), so reflections smear along it.
fn layered_reflection(s: Surface, ray: vec3<f32>) -> vec3<f32> {
    if (layers.on & LAYER_ANISOTROPY) == 0u || layers.anisotropy <= 0.0 {
        return ray;
    }
    let along = layers.bitangent;
    let across = cross(along, s.view);
    let bent = cross(across, along);
    let bend = 1.0 - layers.anisotropy * (1.0 - s.roughness);
    let bend4 = bend * bend * bend * bend;
    let n = normalize(mix(bent, s.normal, bend4));
    return reflect(-s.view, n);
}

// The environment's light on a layered surface: `environment_light`'s end
// for the layered build. `diffuse` and `specular` are the environment's
// light around the normal and from the reflection, `brdf` the split-sum
// lookup at the view.
fn layered_ambient(s: Surface, diffuse: vec3<f32>, specular: vec3<f32>, brdf: vec2<f32>) -> vec3<f32> {
    let n_v = clamp(dot(s.normal, s.view), 1e-4, 1.0);
    var f0 = layers.f0;
    var metal = s.albedo;
    if (layers.on & LAYER_IRIDESCENCE) != 0u {
        f0 = mix(f0, layers.film, layers.iridescence);
        metal = mix(metal, layers.film, layers.iridescence);
    }
    let dielectric_f = f0 * brdf.x + brdf.y;
    let through = (1.0 - transmission.factor) * transmission.diffuse;
    let diffuse_share = (1.0 - transmission.factor) * (1.0 - transmission.diffuse);
    var transmitted = vec3<f32>(0.0);
    if through > 0.0 || transmission.scatter > 0.0 {
        let behind = environment_sample(0.0, -s.normal, 0.0, true);
        let clear = volume_transmittance(transmission.thickness);
        let thin = transmission.thickness <= 0.0;
        let scattered = mix(diffuse, behind, 0.5 + select(0.0, 0.5 * transmission.anisotropy, thin));
        transmitted = through * behind * transmission.diffuse_color * clear
            + transmission.scatter * transmission.scatter_color * scatter_extinction() * scattered;
    }
    let dielectric = (diffuse_share * diffuse * s.albedo + transmitted) *
        (1.0 - layers.specular * layer_max3(dielectric_f)) + specular * dielectric_f * layers.specular;
    var base = mix(dielectric, specular * (metal * brdf.x + brdf.y), s.metallic);
    if (layers.on & LAYER_SHEEN) != 0u {
        // The sheen's lobe is wide: lit by the light around the normal.
        let e = sheen_albedo(n_v, layers.sheen_roughness);
        base = base * (1.0 - layer_max3(layers.sheen) * e) + layers.sheen * diffuse * e;
    }
    base *= s.occlusion;
    if (layers.on & LAYER_CLEARCOAT) != 0u {
        let c = layers.clearcoat_normal;
        let c_v = clamp(dot(c, s.view), 1e-4, 1.0);
        let coat_f = 0.04 + 0.96 * pow(1.0 - c_v, 5.0);
        let lookup = environment_brdf(c_v, layers.clearcoat_roughness);
        let coat = environment_reflection(s.world, reflect(-s.view, c), layers.clearcoat_roughness) * (0.04 * lookup.x + lookup.y);
        base = base * (1.0 - layers.clearcoat * coat_f) + coat * (layers.clearcoat * s.occlusion);
    }
    return base;
}

// ---- Iridescence ----
// A thin film over the surface (Belcour and Barla, "A Practical Extension
// to Microfacet Theory for the Modeling of Varying Iridescence", 2017, as
// the glTF Sample Viewer evaluates it).

fn film_square(x: f32) -> f32 {
    return x * x;
}

fn film_f0(transmitted: f32, incident: f32) -> f32 {
    return film_square((transmitted - incident) / (transmitted + incident));
}

fn film_f0_rgb(transmitted: vec3<f32>, incident: f32) -> vec3<f32> {
    let r = (transmitted - vec3<f32>(incident)) / (transmitted + vec3<f32>(incident));
    return r * r;
}

// The XYZ color matching functions' Fourier transform at optical path
// difference `opd` (nanometers) and phase `shift`, in linear sRGB.
fn film_sensitivity(opd: f32, shift: vec3<f32>) -> vec3<f32> {
    let phase = 2.0 * PI * opd * 1.0e-9;
    let val = vec3<f32>(5.4856e-13, 4.4201e-13, 5.2481e-13);
    let pos = vec3<f32>(1.6810e+06, 1.7953e+06, 2.2084e+06);
    let spread = vec3<f32>(4.3278e+09, 9.3046e+09, 6.6121e+09);
    var xyz = val * sqrt(2.0 * PI * spread) * cos(pos * phase + shift) * exp(-phase * phase * spread);
    xyz.x += 9.7470e-14 * sqrt(2.0 * PI * 4.5282e+09) * cos(2.2399e+06 * phase + shift.x) * exp(-4.5282e+09 * phase * phase);
    xyz /= 1.0685e-7;
    let to_rgb = mat3x3<f32>(
        3.2404542, -0.9692660, 0.0556434,
        -1.5371385, 1.8760108, -0.2040259,
        -0.4985314, 0.0415560, 1.0572252,
    );
    return to_rgb * xyz;
}

// The reflectance of a film of index `film_ior` and `thickness` (nm), over
// a base of reflectance `base_f0`, seen at `cos1` from a medium of index
// `outside`.
fn thin_film(outside: f32, film_ior: f32, cos1: f32, thickness: f32, base_f0: vec3<f32>) -> vec3<f32> {
    // A film thinning to nothing turns into the medium outside.
    let ior = mix(outside, film_ior, smoothstep(0.0, 0.03, thickness));
    let sin2_sq = film_square(outside / ior) * (1.0 - cos1 * cos1);
    let cos2_sq = 1.0 - sin2_sq;
    if cos2_sq < 0.0 {
        // Total internal reflection.
        return vec3<f32>(1.0);
    }
    let cos2 = sqrt(cos2_sq);
    // The first interface.
    let r0 = film_f0(ior, outside);
    let r12 = r0 + (1.0 - r0) * pow(1.0 - cos1, 5.0);
    let t121 = 1.0 - r12;
    let phi12 = select(0.0, PI, ior < outside);
    let phi21 = PI - phi12;
    // The second interface.
    let root = sqrt(clamp(base_f0, vec3<f32>(0.0), vec3<f32>(0.9999)));
    let base_ior = (vec3<f32>(1.0) + root) / (vec3<f32>(1.0) - root);
    let r1 = film_f0_rgb(base_ior, ior);
    let r23 = r1 + (vec3<f32>(1.0) - r1) * pow(1.0 - cos2, 5.0);
    let phi23 = select(vec3<f32>(0.0), vec3<f32>(PI), base_ior < vec3<f32>(ior));
    // The phase shift.
    let opd = 2.0 * ior * thickness * cos2;
    let phi = vec3<f32>(phi21) + phi23;
    // The compound terms.
    let r123 = clamp(r12 * r23, vec3<f32>(1e-5), vec3<f32>(0.9999));
    let root123 = sqrt(r123);
    let rs = t121 * t121 * r23 / (vec3<f32>(1.0) - r123);
    // The reflectance for m = 0 (the DC term), then m = 1 and 2.
    var reflectance = vec3<f32>(r12) + rs;
    var cm = rs - vec3<f32>(t121);
    for (var m = 1; m <= 2; m++) {
        cm *= root123;
        reflectance += cm * 2.0 * film_sensitivity(f32(m) * opd, f32(m) * phi);
    }
    // Colors out of gamut can come out negative.
    return max(reflectance, vec3<f32>(0.0));
}

// Transmission is evaluated by the layered material only. These values are
// filled alongside the other material layers, before any lighting branches.
const MAP_TRANSMISSION: u32 = 10u;
const MAP_THICKNESS: u32 = 11u;
const MAP_DIFFUSE_TRANSMISSION_COLOR: u32 = 12u;
const MAP_DIFFUSE_TRANSMISSION: u32 = 13u;
const MAP_SCATTER_COLOR: u32 = 14u;
const MAP_SCATTER: u32 = 15u;

struct Transmission {
    factor: f32,
    thickness: f32,
    distance: f32,
    attenuation: vec3<f32>,
    dispersion: f32,
    diffuse: f32,
    diffuse_color: vec3<f32>,
    scatter: f32,
    scatter_color: vec3<f32>,
    anisotropy: f32,
};
var<private> transmission: Transmission;

fn fill_transmission(transformed_normal: vec3<f32>) {
    let v = material.layers;
    transmission.factor = v[5].x * layer_map(MAP_TRANSMISSION, vec4<f32>(1.0)).r;
    // Its reciprocal length estimates world units per mesh unit along
    // the normal (exact for uniform model scaling).
    let scale = 1.0 / max(length(transformed_normal), 1e-6);
    transmission.thickness = v[5].y * layer_map(MAP_THICKNESS, vec4<f32>(1.0)).g * scale;
    transmission.distance = v[5].z;
    transmission.dispersion = v[5].w;
    transmission.attenuation = v[6].rgb;
    transmission.diffuse = v[6].a * layer_map(MAP_DIFFUSE_TRANSMISSION, vec4<f32>(1.0)).a;
    transmission.diffuse_color = v[7].rgb * layer_map(MAP_DIFFUSE_TRANSMISSION_COLOR, vec4<f32>(1.0)).rgb;
    transmission.anisotropy = v[7].a;
    transmission.scatter_color = v[8].rgb * layer_map(MAP_SCATTER_COLOR, vec4<f32>(1.0)).rgb;
    transmission.scatter = transmission.factor * v[8].a * layer_map(MAP_SCATTER, vec4<f32>(1.0)).a;
}

// Linear radiance at the entrance of the medium after it traveled a world
// distance. An infinite attenuation distance is encoded as zero.
fn volume_transmittance(travel: f32) -> vec3<f32> {
    if transmission.distance <= 0.0 || travel <= 0.0 {
        return vec3<f32>(1.0);
    }
    return pow(transmission.attenuation, vec3<f32>(travel / transmission.distance));
}

// Some draft scatter materials give a thickness and color but no finite
// attenuation distance. Give their authored scatter lobe a half share of
// transmission in that case, with matching loss from the clear path.
fn scatter_without_density() -> bool {
    return transmission.thickness > 0.0 && transmission.distance <= 0.0
        && layer_max3(transmission.scatter_color) > 0.0;
}

fn scatter_extinction() -> vec3<f32> {
    if transmission.thickness <= 0.0 {
        return vec3<f32>(1.0);
    }
    if scatter_without_density() {
        return vec3<f32>(0.5);
    }
    return 1.0 - volume_transmittance(transmission.thickness);
}

fn refraction_level(uv: vec2<f32>, level: i32) -> vec3<f32> {
    let center = 0.5 / vec2<f32>(textureDimensions(scene_color_texture, level));
    return textureSampleLevel(scene_color_texture, sky_sampler, clamp(uv, center, 1.0 - center), f32(level)).rgb;
}

// Bilinear within each mip, with an explicit blend between mips (the
// environment sampler has nearest mip filtering). WebGL uses level zero.
fn refraction_color(uv: vec2<f32>, roughness: f32) -> vec3<f32> {
    let last = f32(textureNumLevels(scene_color_texture) - 1u);
    let lod = clamp(roughness * roughness * last, 0.0, last);
    let low = i32(lod);
    var color = refraction_level(uv, low);
    if fract(lod) > 0.0 {
        color = mix(color, refraction_level(uv, low + 1), fract(lod));
    }
    return color;
}

// Project the ray's estimated exit from the volume. A wall of zero
// thickness keeps the incident direction and samples at the surface.
fn refracted_radiance(s: Surface, travel: f32, ior: f32) -> vec3<f32> {
    let ray = refract(-s.view, s.normal, 1.0 / ior);
    let projection = frame.view_proj * vec4<f32>(s.world + ray * travel, 1.0);
    let uv = projection.xy / max(projection.w, 1e-6) * vec2<f32>(0.5, -0.5) + 0.5;
    // Approximate the transmission lobe narrowing as IOR approaches 1.
    let roughness = s.roughness * clamp(2.0 * (ior - 1.0), 0.0, 1.0);
    let size = vec2<f32>(textureDimensions(scene_color_texture));
    if all(size == vec2<f32>(1.0)) || projection.w <= 0.0
        || any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return environment_reflection(s.world, ray, roughness);
    }
    if travel > 0.0 && scene_distance(uv * size) + 0.001 < distance(s.world, frame.camera.xyz) {
        // A foreground object is not behind the glass.
        return refraction_color(s.screen / size, roughness);
    }
    return refraction_color(uv, roughness);
}

// Direct backlighting and a broad scatter lobe. Local extinction is
// represented by the authored thickness, rather than a second light march.
fn transmitted_light(s: Surface, l: vec3<f32>, reflected: f32) -> vec3<f32> {
    let back = max(-dot(s.normal, l), 0.0);
    let scatter = transmission.scatter;
    var diffuse = transmission.diffuse * (1.0 - transmission.factor) *
        transmission.diffuse_color * back * volume_transmittance(transmission.thickness);
    if scatter > 0.0 {
        let facing = dot(s.normal, l);
        if transmission.thickness <= 0.0 {
            let through = 0.5 + 0.5 * transmission.anisotropy;
            diffuse += transmission.scatter_color * scatter * mix(max(facing, 0.0), back, through);
        } else {
            // A broad single surface lobe approximates light redistributed
            // by the medium. Keep it finite at the ends of the phase range.
            let g = transmission.anisotropy * 0.75;
            let cosine = clamp(dot(-l, s.view), -1.0, 1.0);
            let phase = (1.0 - g * g) / pow(1.0 + g * g - 2.0 * g * cosine, 1.5);
            let extinguished = scatter_extinction();
            diffuse += extinguished * transmission.scatter_color * scatter * (0.25 + 0.75 * back) * phase * 0.25;
        }
    }
    return diffuse * (1.0 - reflected) * (1.0 - s.metallic) / PI;
}

// This is added to shading, whose diffuse lobe already relinquished the
// transmitted energy. Base color tints the light at the boundary, and
// Beer-Lambert absorption tints it along the ray inside.
fn specular_transmission(s: Surface) -> vec3<f32> {
    let travel = transmission.thickness;
    var scattered = select(transmission.scatter, 0.0, travel > 0.0);
    if scatter_without_density() {
        scattered = transmission.scatter * 0.5;
    }
    let amount = (transmission.factor - scattered) * (1.0 - s.metallic);
    if amount <= 0.0 {
        return vec3<f32>(0.0);
    }
    let ior = material.layers[3].x;
    var rgb = refracted_radiance(s, travel, ior);
    if travel > 0.0 && transmission.dispersion > 0.0 {
        // Two more lookups for the red and blue rays, with green at the
        // material's IOR. A zero dispersion only samples once.
        let spread = (ior - 1.0) * 0.025 * transmission.dispersion;
        let red = refracted_radiance(s, travel, max(1.0, ior - spread));
        let blue = refracted_radiance(s, travel, ior + spread);
        rgb = vec3<f32>(red.r, rgb.g, blue.b);
    }
    let n_v = clamp(dot(s.normal, s.view), 0.0, 1.0);
    let lookup = environment_brdf(n_v, s.roughness);
    var f0 = layers.f0;
    if (layers.on & LAYER_IRIDESCENCE) != 0u {
        f0 = mix(f0, layers.film, layers.iridescence);
    }
    let reflected = clamp((f0 * lookup.x + lookup.y) * layers.specular, vec3<f32>(0.0), vec3<f32>(1.0));
    let coat = 1.0 - layers.clearcoat * (0.04 + 0.96 * pow(1.0 - n_v, 5.0));
    return rgb * s.albedo * volume_transmittance(travel) * (1.0 - reflected) * amount * coat;
}
