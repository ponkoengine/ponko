//! What a C game tells the editor and other tools of its components: the
//! notes on their fields, what a new one is, and the file with all of it.
mod common;

use std::ffi::CString;
use std::ptr::null;

use common::{last_error, new_game, run_game};
use ponko_ffi::PonkoFieldType::*;
use ponko_ffi::PonkoStatus::*;
use ponko_ffi::*;
use serde_json::{Value, json};

#[repr(C)]
struct Walker {
    speed: f32,
    seen_by: u32,
}

/// Describes `Walker` as a C game does, then runs `more`, and returns the
/// schema file.
fn schema(more: impl FnOnce(*mut PonkoWorld)) -> Value {
    let path = std::env::temp_dir().join(format!("ponko-ffi-schema-{:?}.json", std::thread::current().id()));
    let file = CString::new(path.to_str().unwrap()).unwrap();
    let world = run_game(new_game(), 0, |ctx| unsafe {
        let world = ponko_ctx_world(ctx);
        let mut id = 0;
        ponko_component_register(
            world,
            c"Walker".as_ptr(),
            size_of::<Walker>(),
            align_of::<Walker>(),
            &mut id,
        );
        let field = |name: &'static std::ffi::CStr, kind: PonkoFieldType, offset| PonkoField {
            name: name.as_ptr(),
            kind: kind as u32,
            offset,
        };
        let fields = [
            field(c"speed", PONKO_FIELD_F32, std::mem::offset_of!(Walker, speed)),
            field(c"seen_by", PONKO_FIELD_U32, std::mem::offset_of!(Walker, seen_by)),
        ];
        assert_eq!(
            ponko_component_reflect(world, id, fields.as_ptr(), fields.len()),
            PONKO_OK
        );
        let new = Walker { speed: 4.0, seen_by: 1 };
        assert_eq!(
            ponko_component_set_default(world, id, (&raw const new).cast()),
            PONKO_OK
        );
        more(world);
        assert_eq!(ponko_ctx_write_schema(ctx, file.as_ptr()), PONKO_OK);
    });
    unsafe { ponko_world_free(world) };
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let schema: Value = serde_json::from_str(&text).unwrap();
    let all = schema["components"].as_array().unwrap();
    all.iter().find(|c| c["name"] == "Walker").unwrap().clone()
}

#[test]
fn a_c_component_has_its_notes_and_default_in_the_schema_file() {
    let walker = schema(|world| unsafe {
        let speed = PonkoFieldNotes {
            help: c"Steps per second.".as_ptr(),
            unit: c"m/s".as_ptr(),
            max: 10.0,
            ..Default::default()
        };
        let layers = PonkoFieldNotes {
            layers: true,
            ..Default::default()
        };
        let whole = PonkoFieldNotes {
            help: c"How the walker moves.".as_ptr(),
            ..Default::default()
        };
        let name = c"Walker".as_ptr();
        assert_eq!(
            ponko_world_describe_field(world, name, c"speed".as_ptr(), &speed),
            PONKO_OK
        );
        assert_eq!(
            ponko_world_describe_field(world, name, c"seen_by".as_ptr(), &layers),
            PONKO_OK
        );
        assert_eq!(ponko_world_describe_field(world, name, null(), &whole), PONKO_OK);
    });
    assert_eq!(walker["default"], json!({ "speed": 4.0, "seen_by": 1 }));
    let schema = &walker["schema"];
    assert_eq!(schema["description"], "How the walker moves.");
    assert_eq!(
        schema["properties"]["speed"],
        json!({ "type": "number", "description": "Steps per second.",
                "x-ponko-range": [0.0, 10.0], "x-ponko-unit": "m/s" })
    );
    assert_eq!(schema["properties"]["seen_by"]["x-ponko-layers"], true);
}

#[test]
fn notes_on_nothing_are_an_error_that_names_it() {
    schema(|world| unsafe {
        let notes = PonkoFieldNotes::default();
        let name = c"Walker".as_ptr();
        assert_ne!(
            ponko_world_describe_field(world, name, c"sped".as_ptr(), &notes),
            PONKO_OK
        );
        assert!(last_error().contains("sped"), "{}", last_error());
        assert_ne!(
            ponko_world_describe_field(world, name, c"speed".as_ptr(), null()),
            PONKO_OK
        );
        assert_ne!(ponko_component_set_default(world, 0, null()), PONKO_OK);
    });
}
