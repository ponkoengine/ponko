//! The shaders a WebGL2 device builds, translated to GLSL ES 3.0 the way
//! wgpu's GL backend translates them in the browser (naga's GLSL writer).
//! No GPU needed: a shader WebGL2 can't run fails here as it fails at
//! pipeline creation there. Reading the scene depth with `textureLoad` used
//! to (naga can't write a texel load of a depth texture as GLSL), which
//! stopped every scene-reading material and every screen effect on WebGL2.

use super::*;
use naga::back::glsl;

/// What a WebGL2 device builds: no decals, global illumination or instance
/// storage, one sample per pixel, the scene depth read as a float texture.
#[doc(hidden)]
pub fn webgl2_material(user: &str) -> String {
    for_samples(&compose_shader_storage(user, false, false, false), 1, true).into_owned()
}

/// The same shader on a backend that keeps the depth binding.
fn depth_binding_material(user: &str) -> String {
    for_samples(&compose_shader_storage(user, false, false, false), 1, false).into_owned()
}

/// A transparent material that reads the scene behind it (a lake).
const SCENE_READER: &str = "
fn surface(s: Surface) -> Surface {
    var out = s;
    let behind = max(scene_distance(s.screen) - distance(s.world, frame.camera.xyz), 0.0);
    out.emissive = scene_color(s.screen) * exp(-behind) + scene_position(s.screen) * 0.0;
    return out;
}";

const MATERIAL_INPUTS: &str = "
    // ponko: material inputs
    fn vertex(v: Vertex) -> Vertex {
        var out = v;
        out.position += custom_globals[15].xyz;
        return out;
    }
    fn surface(s: Surface) -> Surface {
        var out = s;
        out.albedo *= custom_extra[11].rgb * custom_globals[0].rgb;
        return out;
    }
";

/// A game's shader that loads the scene depth itself, as the book allows.
const DIRECT_LOAD: &str = "
fn surface(s: Surface) -> Surface {
    var out = s;
    // textureLoad(scene_depth_texture, unbalanced in a comment (
    let size = vec2<i32>(textureDimensions(scene_depth_texture));
    let d = textureLoad( scene_depth_texture , clamp(vec2<i32>(s.screen), vec2<i32>(0), size - 1), 0 );
    out.alpha = select(1.0, 0.5, d >= 1.0);
    return out;
}";

/// A material reading each instance's custom value in both stages (the
/// guide's palette, and a lift in `vertex`).
const INSTANCE_CUSTOM: &str = concat!(
    include_str!("../../../../../tests/fixtures/shaders/instance-palette.wgsl"),
    "
fn vertex(v: Vertex) -> Vertex {
    var out = v;
    out.position.y += ponko_instance_custom().w;
    return out;
}"
);

#[test]
fn a_material_reading_instance_custom_values_has_custom_vertex_entry_points() {
    let source = webgl2_material(INSTANCE_CUSTOM);
    for entry in ["vs_main_custom", "vs_shadow_custom", "vs_velocity_still_custom"] {
        assert!(source.contains(&format!("fn {entry}(")), "{entry}");
    }
    let entries = translate("instance custom values", &source, WEBGL2).expect("translates");
    assert!(
        entries.iter().any(|glsl| glsl.contains("location = 15")),
        "the value is an attribute"
    );
    // The negative control: a shader that doesn't read it gets none of it.
    let plain = webgl2_material("");
    assert!(!plain.contains("vs_main_custom") && !plain.contains("@location(15)"));
}

/// The `compute` example's wave simulation (neighbours, the material's
/// values, the cell's position).
const RIPPLES: &str = "
fn compute(c: Cell) -> vec4<f32> {
    let around = cell_at(c.pixel + vec2<i32>(1, 0)).x + cell_at(c.pixel - vec2<i32>(1, 0)).x
        + cell_at(c.pixel + vec2<i32>(0, 1)).x + cell_at(c.pixel - vec2<i32>(0, 1)).x;
    var height = (around * 0.5 - c.value.y) * 0.985;
    let drop = material.custom[0];
    let r = distance(c.uv, drop.xy) * f32(c.size.x);
    if drop.z > 0.0 && r < 3.0 {
        height -= drop.z * (1.0 - r / 3.0);
    }
    return vec4<f32>(height, c.value.x, 0.0, 0.0);
}";

/// The `scene_compute` example's light meter: a scene compute pass reading
/// the lit frame and its depth.
const SCENE_METER: &str = "
fn compute(c: Cell) -> vec4<f32> {
    let now = dot(scene_color(frame.screen.xy * 0.5), vec3<f32>(0.2126, 0.7152, 0.0722));
    let far = scene_distance(frame.screen.xy * 0.5) + scene_position(frame.screen.xy * 0.5).y * 0.0;
    return vec4<f32>(mix(c.value.r, now, 0.05), far, 0.0, 1.0);
}";

/// A screen effect that reads every depth-derived field of `Pixel`.
const DEPTH_EFFECT: &str = "
fn effect(p: Pixel) -> vec3<f32> {
    let fade = select(1.0 - exp(-p.distance * 0.05), 1.0, p.sky);
    return mix(p.color, p.world * 0.0, fade);
}";

/// `source` as GLSL `version` for each of its vertex and fragment entry
/// points, as wgpu's GL backend writes it, or the first error.
#[doc(hidden)]
pub fn translate(name: &str, source: &str, version: glsl::Version) -> Result<Vec<String>, String> {
    let module = naga::front::wgsl::parse_str(source).map_err(|e| e.emit_to_string_with_path(source, name))?;
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .map_err(|e| e.emit_to_string_with_path(source, name))?;
    if version == WEBGL2 {
        integer_vector_select(&module, &info).map_err(|function| {
            format!("{name}, {function}: `select` between vectors of integers with a vector condition: choose each component")
        })?;
    }
    let options = glsl::Options {
        version,
        writer_flags: glsl::WriterFlags::ADJUST_COORDINATE_SPACE | glsl::WriterFlags::FORCE_POINT_SIZE,
        binding_map: Default::default(),
        zero_initialize_workgroup_memory: true,
    };
    // Unchecked image loads, as wgpu asks for on OpenGL ES.
    let policies = naga::proc::BoundsCheckPolicies::default();
    let mut written = Vec::new();
    for entry in &module.entry_points {
        if !matches!(entry.stage, naga::ShaderStage::Vertex | naga::ShaderStage::Fragment) {
            continue;
        }
        let pipeline = glsl::PipelineOptions {
            shader_stage: entry.stage,
            entry_point: entry.name.clone(),
            multiview: None,
        };
        let mut out = String::new();
        glsl::Writer::new(&mut out, &module, &info, &options, &pipeline, policies)
            .and_then(|mut writer| writer.write())
            .map_err(|e| format!("{name}, {}: {e}", entry.name))?;
        written.push(out);
    }
    assert!(!written.is_empty(), "{name} has no vertex or fragment entry points");
    Ok(written)
}

/// The function that chooses between vectors of integers or booleans component
/// by component, if any. naga writes that as `mix`, which GLSL ES 3.0 has for
/// floats only: the browser refuses the shader, and the game stops.
fn integer_vector_select(module: &naga::Module, info: &naga::valid::ModuleInfo) -> Result<(), String> {
    let vector_of = |function: &naga::valid::FunctionInfo, value: naga::Handle<naga::Expression>| match function[value]
        .ty
        .inner_with(&module.types)
    {
        naga::TypeInner::Vector { scalar, .. } => Some(scalar.kind),
        _ => None,
    };
    let functions = module.functions.iter().map(|(handle, f)| (f, &info[handle]));
    let entries = module.entry_points.iter().enumerate();
    for (function, types) in functions.chain(entries.map(|(n, e)| (&e.function, info.get_entry_point(n)))) {
        for (_, expression) in function.expressions.iter() {
            if let naga::Expression::Select { condition, accept, .. } = *expression
                && vector_of(types, condition).is_some()
                && vector_of(types, accept) != Some(naga::ScalarKind::Float)
            {
                return Err(function.name.clone().unwrap_or_default());
            }
        }
    }
    Ok(())
}

#[doc(hidden)]
pub const WEBGL2: glsl::Version = glsl::Version::Embedded {
    version: 300,
    is_webgl: true,
};

/// Every shader a WebGL2 device builds that reads the scene depth, or that
/// the depth and texture array fixes added.
fn webgl2_shaders() -> Vec<(&'static str, String)> {
    vec![
        ("built-in material", webgl2_material("")),
        ("custom material uniforms", webgl2_material(MATERIAL_INPUTS)),
        ("layered transmission", webgl2_material(crate::three::LAYERED_SHADER)),
        ("scene-reading material", webgl2_material(SCENE_READER)),
        ("material loading the depth", webgl2_material(DIRECT_LOAD)),
        // Its `_custom` vertex entry points take the value as a vertex
        // attribute (location 15) and pass it on as a flat varying.
        ("instance custom values", webgl2_material(INSTANCE_CUSTOM)),
        (
            "effect stand-in",
            for_samples(&compose_effect(crate::three::EFFECT_STAND_IN), 1, true).into_owned(),
        ),
        (
            "depth-reading effect",
            for_samples(&compose_effect(DEPTH_EFFECT), 1, true).into_owned(),
        ),
        (
            "sky",
            for_samples(&format!("{MESH_PRELUDE}\n{SKY}"), 1, true).into_owned(),
        ),
        (
            "sky shader",
            for_samples(
                &compose_sky("fn sky(dir: vec3<f32>) -> vec3<f32> { return frame.sky_params[0].rgb * (0.5 + 0.5 * dir.y) + stars(dir); }"),
                1,
                true,
            )
            .into_owned(),
        ),
        (
            "sky kit",
            for_samples(
                &(compose_sky(&crate::render::clouds::sky_source()) + crate::render::clouds::AIR_MAIN),
                1,
                true,
            )
            .into_owned(),
        ),
        ("sky kit cloud shadows", crate::render::clouds::shadow_source()),
        // WebGL2 draws the flat layer and never builds these; checked all
        // the same, so a GL device that does build them can.
        (
            "sky kit volumetric clouds",
            for_samples(&compose_sky(&crate::render::clouds::clouds_source()), 1, true).into_owned(),
        ),
        ("depth copy", depth_copy::shader(1)),
        ("array mipmaps", crate::render::mips::ARRAY_SHADER.to_string()),
        ("mipmaps", crate::render::mips::SHADER.to_string()),
        // The post chain, auto exposure's meter and adaptation included.
        ("post", include_str!("../post.wgsl").to_string()),
        // Texture compute passes run as fragment passes, and the copy back.
        (
            "compute pass as fragments",
            for_samples(&compose_compute_fragment(RIPPLES), 1, true).into_owned(),
        ),
        (
            "scene compute pass as fragments",
            for_samples(&compose_compute_fragment(SCENE_METER), 1, true).into_owned(),
        ),
        ("compute copy back", include_str!("../compute_copy.wgsl").to_string()),
    ]
}

#[test]
fn webgl2_shaders_translate_to_glsl_es_300() {
    for (name, source) in webgl2_shaders() {
        if let Err(e) = translate(name, &source, WEBGL2) {
            panic!("{name} can't run on WebGL2:\n{e}");
        }
    }
}

/// The negative control: the noise once chose between two `vec2<u32>`, which
/// stopped every scene with water on WebGL2.
#[test]
fn a_choice_between_integer_vectors_is_refused() {
    let shader = "@fragment fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let bits = select(bitcast<vec2<u32>>(p.xy), vec2<u32>(0u), p.xy == vec2<f32>(0.0));
    return vec4<f32>(vec2<f32>(bits), 0.0, 1.0);
}";
    let e = translate("noise", shader, WEBGL2).expect_err("WebGL2 has no such mix");
    assert!(e.contains("vectors of integers"), "{e}");
}

/// The negative control: with the depth binding, as before, the shaders
/// that read the scene depth don't translate, for the reason WebGL2 gave.
#[test]
fn depth_binding_shaders_fail_to_translate_to_glsl() {
    for (name, source) in [
        ("scene-reading material", depth_binding_material(SCENE_READER)),
        ("material loading the depth", depth_binding_material(DIRECT_LOAD)),
        (
            "depth-reading effect",
            for_samples(&compose_effect(DEPTH_EFFECT), 1, false).into_owned(),
        ),
    ] {
        // The refraction mip count taken out as on GL, so the depth reads
        // are what fails to translate.
        let source = source.replace("textureNumLevels(scene_color_texture)", "1u");
        let e = translate(name, &source, WEBGL2).expect_err(name);
        assert!(e.contains("textureLoad` from depth textures"), "{name}: {e}");
    }
}

/// Native OpenGL with multisampling keeps loading each sample (desktop GLSL
/// has multisampled textures and sample indices; WebGL2 never multisamples).
#[test]
fn multisampled_float_depth_translates_to_desktop_glsl() {
    let desktop = glsl::Version::Desktop(430);
    for (name, source) in [
        (
            "scene-reading material",
            for_samples(&compose_shader_storage(SCENE_READER, false, false, false), 4, true).into_owned(),
        ),
        (
            "depth-reading effect",
            for_samples(&compose_effect(DEPTH_EFFECT), 4, true).into_owned(),
        ),
        ("depth copy", depth_copy::shader(4)),
    ] {
        if let Err(e) = translate(name, &source, desktop) {
            panic!("{name} can't run on multisampled OpenGL:\n{e}");
        }
    }
}

/// The float-depth shaders still pass the engine's own WGSL checks, with
/// every capability (what a native device validates them with).
#[test]
fn float_depth_shaders_stay_valid_wgsl() {
    for samples in [1, 4] {
        for (name, user) in [
            ("built-in", ""),
            ("scene reader", SCENE_READER),
            ("direct load", DIRECT_LOAD),
        ] {
            check_shader(name, &for_samples(&compose_shader(user), samples, true)).unwrap();
        }
        check_shader("effect", &for_samples(&compose_effect(DEPTH_EFFECT), samples, true)).unwrap();
        check_shader("depth copy", &depth_copy::shader(samples)).unwrap();
    }
}

#[test]
fn scene_depth_loads_become_samples_with_one_sample() {
    let source = "var scene_depth_texture: texture_depth_multisampled_2d;\n\
        let a = textureLoad(scene_depth_texture, f(vec2<i32>(1, 2), x[0]), 0);\n\
        // textureLoad(scene_depth_texture, at, 0) stays as it is in a comment\n\
        let b = textureLoad(other, at, 0) + mytextureLoad(scene_depth_texture, at, 0);\n";
    let out = depth_as_float(source, 1);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "var scene_depth_texture: texture_2d<f32>;");
    assert_eq!(
        lines[1],
        "let a = scene_depth_texel(vec2<i32>(f(vec2<i32>(1, 2), x[0]))).x;"
    );
    assert_eq!(
        lines[2],
        "// textureLoad(scene_depth_texture, at, 0) stays as it is in a comment"
    );
    // Other textures, and names that only end in textureLoad, are left alone.
    assert_eq!(
        lines[3],
        "let b = textureLoad(other, at, 0) + mytextureLoad(scene_depth_texture, at, 0);"
    );
    assert!(out.ends_with(SAMPLED_DEPTH), "the sampler and the helper come last");
    assert!(
        out.contains("@group(2) @binding(2) var scene_depth_sampler: sampler;"),
        "{out}"
    );
}

#[test]
fn scene_depth_loads_take_the_red_channel_multisampled() {
    let source = "var scene_depth_texture: texture_depth_multisampled_2d;\n\
        let a = textureLoad(scene_depth_texture, at, i) >= 1.0;\n";
    assert_eq!(
        depth_as_float(source, 4),
        "var scene_depth_texture: texture_multisampled_2d<f32>;\n\
         let a = textureLoad(scene_depth_texture, at, i).x >= 1.0;\n"
    );
}

/// Error messages about a game's shader point at its lines on GL too.
#[test]
fn rewriting_the_depth_reads_keeps_every_line_in_place() {
    let source = compose_shader(DIRECT_LOAD);
    let out = depth_as_float(&source, 1);
    let before: Vec<&str> = source.lines().collect();
    let after: Vec<&str> = out.lines().collect();
    assert!(after.len() > before.len(), "the sampler is added after the end");
    for (n, (a, b)) in before.iter().zip(&after).enumerate() {
        if !a.contains("scene_depth_texture") {
            assert_eq!(a, b, "line {} moved or changed", n + 1);
        }
    }
}

#[test]
fn backends_other_than_gl_keep_the_depth_binding() {
    assert_eq!(scene_depth_sample_type(false), wgpu::TextureSampleType::Depth);
    assert_eq!(
        scene_depth_sample_type(true),
        wgpu::TextureSampleType::Float { filterable: false }
    );
    let source = compose_shader(SCENE_READER);
    assert_eq!(
        for_samples(&source, 4, false),
        source.as_str(),
        "multisampled, unchanged"
    );
    assert!(samples_scene_depth(true, 1));
    assert!(!samples_scene_depth(true, 4), "multisampled: loaded per sample");
    assert!(!samples_scene_depth(false, 1));
}

/// The texture units a translated stage samples with: one per texture and
/// sampler pair it reads (`uniform ... sampler...` lines).
fn texture_units(glsl: &str) -> usize {
    glsl.lines()
        .filter(|l| l.trim_start().starts_with("uniform") && l.contains("sampler"))
        .count()
}

#[test]
fn baked_lighting_fits_in_webgl2s_sixteen_texture_units() {
    // The built-in material reads the baked lighting; one that reads its
    // own third texture array reads that instead (the negative control:
    // the same material without the bake's lookups).
    let own = "fn surface(s: Surface) -> Surface {
    var o = s;
    o.albedo *= textureSample(custom_array2, material_sampler, s.uv, 0).rgb;
    return o;
}";
    let baked = translate("built-in material", &webgl2_material(""), WEBGL2).unwrap();
    let plain = translate("own third array", &webgl2_material(own), WEBGL2).unwrap();
    let units = |stages: &[String]| stages.iter().map(|s| texture_units(s)).max().unwrap_or(0);
    let (with, without) = (units(&baked), units(&plain));
    eprintln!("texture units on WebGL2: {with} with baked lighting, {without} with the material's own array");
    assert!(
        baked
            .iter()
            .any(|s| s.contains("custom_array2") || s.contains("_group_1_binding_10"))
    );
    assert!(with <= 16, "WebGL2 has 16 texture units in a fragment shader: {with}");
}

/// A material that reads the terrain height map in both stages.
const GROUND_READER: &str = "
fn vertex(v: Vertex) -> Vertex {
    var o = v;
    o.position.y = ponko_terrain_height(v.position.xz) + ponko_terrain_normal(v.position.xz).y * 0.0;
    return o;
}
fn surface(s: Surface) -> Surface {
    var o = s;
    o.albedo = vec3<f32>(select(0.0, 1.0, ponko_terrain_height_covers(s.world.xz)), ponko_terrain_height(s.world.xz) * 0.01, 0.0);
    return o;
}";

#[test]
fn the_terrain_height_helpers_translate_to_glsl_es_300() {
    // The helpers read the map with `texelFetch`: no sampler, so a 32-bit
    // float texture needs no filtering extension.
    let on = webgl2_material(GROUND_READER);
    let stages = translate("ground reader", &on, WEBGL2).unwrap();
    let reads = |s: &&String| s.contains("_group_0_binding_11") && s.contains("texelFetch");
    // Some vertex stage and some fragment stage read it (the depth prepass of a
    // solid surface has no fragment shader that reads the ground).
    let (vertex, fragment): (Vec<&String>, Vec<&String>) = stages.iter().partition(|s| s.contains("gl_Position"));
    assert!(vertex.iter().any(reads), "the vertex stage reads the map");
    assert!(fragment.iter().any(reads), "the fragment stage reads the map");
    // Without a slot for it (WebGL2's 16 have none) the helpers read nothing
    // and the binding is gone, and the shader is still valid.
    let off = for_samples(
        &with_terrain_height(compose_shader_storage(GROUND_READER, false, false, false), false),
        1,
        true,
    )
    .into_owned();
    assert!(!off.contains("ponko_terrain_height_texture"));
    for stage in translate("ground reader without the map", &off, WEBGL2).unwrap() {
        assert!(
            !stage.contains("_group_0_binding_11"),
            "nothing is read without the map"
        );
    }
}

/// What WebGL2 composes a material with: no decals, global illumination,
/// storage, reflection spread or light shafts, and no frame slot for the
/// terrain height map.
fn webgl2_device_material(user: &str) -> String {
    let features = crate::render::gpu3d::pipeline_cache::Features {
        decals: false,
        gi: false,
        storage: false,
        spread: false,
        shafts: false,
        height: false,
        tents: true,
        shaft_read: true,
    };
    for_samples(
        &with_device_parts(compose_shader_storage(user, false, false, false), features),
        1,
        true,
    )
    .into_owned()
}

#[test]
fn on_webgl2_a_material_reads_the_terrain_height_map_in_its_first_arrays_slot_within_sixteen_units() {
    // The map in both stages, with every other material image a game can
    // read beside it on WebGL2 (both textures, the second and third arrays'
    // slots are the baked lighting's) and the scene depth.
    let busy = "
fn vertex(v: Vertex) -> Vertex {
    var o = v;
    o.position.y = ponko_terrain_height(v.position.xz) + textureSampleLevel(custom_texture0, material_sampler, v.uv, 0.0).r;
    return o;
}
fn surface(s: Surface) -> Surface {
    var o = s;
    o.albedo = textureSample(custom_texture0, material_sampler, s.uv).rgb + textureSample(custom_texture1, material_sampler, s.uv).rgb
        + vec3<f32>(scene_distance(s.screen) + ponko_terrain_height(s.world.xz));
    return o;
}";
    for (name, user) in [("ground reader", GROUND_READER), ("busy ground reader", busy)] {
        let source = webgl2_device_material(user);
        assert!(
            source.contains("@group(1) @binding(8) var ponko_terrain_height_texture"),
            "{name}"
        );
        assert!(!source.contains("var custom_array0"), "{name}: the slot is the map's");
        let stages = translate(name, &source, WEBGL2).unwrap();
        let reads = |s: &&String| s.contains("_group_1_binding_8") && s.contains("texelFetch");
        let (vertex, fragment): (Vec<&String>, Vec<&String>) = stages.iter().partition(|s| s.contains("gl_Position"));
        assert!(vertex.iter().any(reads), "{name}: the vertex stage reads the map");
        assert!(fragment.iter().any(reads), "{name}: the fragment stage reads the map");
        let units = stages.iter().map(|s| texture_units(s)).max().unwrap_or(0);
        eprintln!("{name}: {units} texture units on WebGL2 with the map in a material slot");
        assert!(units <= 16, "{name}: WebGL2 has 16 texture units a stage: {units}");
    }
    // The control: a material that reads its first array keeps it, and the
    // helpers read nothing.
    let own = "fn surface(s: Surface) -> Surface {
    var o = s;
    o.albedo = textureSample(custom_array0, material_sampler, s.uv, 0).rgb * ponko_terrain_height(s.world.xz);
    return o;
}";
    let source = webgl2_device_material(own);
    assert!(source.contains("var custom_array0"));
    assert!(!source.contains("ponko_terrain_height_texture"));
    translate("own first array", &source, WEBGL2).unwrap();
    // And the built-in shader, which reads no map, is as it was.
    assert_eq!(
        webgl2_device_material(""),
        for_samples(
            &with_light_shafts(
                with_terrain_height(
                    with_reflection_spread(compose_shader_storage("", false, false, false), false),
                    false
                ),
                false
            ),
            1,
            true
        )
    );
}
