//! The parts a material shader has only while a frame draws them (see
//! `Shaders::set_parts`): the sun shadows' tent filters and the read of the
//! light shafts' own pass. Without them the shader still compiles, its lines
//! stay where they were, and nothing else changes.

use super::pipeline_cache::Features;
use super::shaders::{compose_shader_storage, with_device_parts};

/// A device with every slot (decals, global illumination, storage, the
/// reflections' spread, the light shafts' image, the terrain height map),
/// with or without the two parts.
fn features(tents: bool, shaft_read: bool) -> Features {
    Features {
        decals: true,
        gi: true,
        storage: true,
        spread: true,
        shafts: true,
        height: true,
        tents,
        shaft_read,
    }
}

/// A material that calls `sunlight` in its `surface`, as many do.
const SUNLIT: &str = "fn surface(s: Surface) -> Surface {
    var o = s;
    o.emissive = vec3<f32>(sunlight(s.world, s.normal));
    return o;
}";

fn composed(user: &str, tents: bool, shaft_read: bool) -> String {
    with_device_parts(
        compose_shader_storage(user, true, true, true),
        features(tents, shaft_read),
    )
}

fn validate(name: &str, source: &str) {
    let module =
        naga::front::wgsl::parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string_with_path(source, name)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string_with_path(source, name)));
}

/// The cascade lookup's call of the tent filters (`mesh.wgsl`).
const TENT_CALL: &str = "return ponko_cascade_tent(";
/// The light shafts' image the opaque pass reads (`mesh_main.wgsl`).
const SHAFT_IMAGE: &str = "var ponko_light_shaft_texture";

#[test]
fn the_tents_and_the_shaft_read_are_in_a_material_only_while_drawn() {
    for user in ["", SUNLIT] {
        let full = composed(user, true, true);
        let without = composed(user, false, false);
        assert!(full.contains(TENT_CALL) && full.contains(SHAFT_IMAGE), "with both");
        assert!(!without.contains(TENT_CALL), "no tent filters without them");
        assert!(!without.contains(SHAFT_IMAGE), "no shaft image read without the pass");
        assert!(composed(user, true, false).contains(TENT_CALL));
        assert!(composed(user, false, true).contains(SHAFT_IMAGE));
        // The lines don't move: messages about the game's code point at
        // the same lines either way.
        assert_eq!(full.lines().count(), without.lines().count());
        let marker = "fn surface(";
        if let (Some(a), Some(b)) = (full.find(marker), without.find(marker)) {
            assert_eq!(full[..a].lines().count(), without[..b].lines().count());
        }
        validate("with both parts", &full);
        validate("without either part", &without);
    }
}

#[test]
fn a_device_without_the_shaft_image_never_reads_it() {
    // `shaft_read` asks for the read; only a device with the image's slot
    // has it.
    let source = with_device_parts(
        compose_shader_storage("", true, true, true),
        Features {
            shafts: false,
            ..features(true, true)
        },
    );
    assert!(!source.contains(SHAFT_IMAGE));
    validate("no shaft slot", &source);
}
