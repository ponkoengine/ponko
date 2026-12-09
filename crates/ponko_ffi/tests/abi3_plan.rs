//! The C ABI 3 plan (the guide's "The 1.0 C ABI", issue #390) as the header
//! records it: every function ABI 3 removes is marked deprecated in
//! `include/ponko.h` with a note naming its replacement, the marks and the
//! chapter's tables list the same names, and a renamed call does the same
//! thing under both names.
#![allow(deprecated)]

use std::collections::BTreeSet;
use std::path::Path;

use ponko_ffi::*;

fn read(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

/// The header with comments taken out.
fn header() -> String {
    let text = read("include/ponko.h");
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        let end = rest[start..].find("*/").expect("unterminated comment") + start + 2;
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Every function the header declares.
fn declared(h: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for (i, _) in h.match_indices("ponko_") {
        let tail = &h[i..];
        let len = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(tail.len());
        if tail[len..].trim_start().starts_with('(') && !h[..i].ends_with('"') {
            names.insert(tail[..len].to_string());
        }
    }
    names
}

/// `(function, note)` for each `PONKO_DEPRECATED_WITH_NOTE("note")` mark.
fn marked(h: &str) -> Vec<(String, String)> {
    let mark = "PONKO_DEPRECATED_WITH_NOTE(\"";
    let mut out = Vec::new();
    for (i, _) in h.match_indices(mark) {
        let after = &h[i + mark.len()..];
        if after.starts_with("\"") {
            continue; // the macro's own `PONKO_DEPRECATED_WITH_NOTE("")`
        }
        let note_end = after.find('"').expect("unterminated note");
        let note = after[..note_end].to_string();
        let decl = &after[note_end..];
        let paren = decl.find('(').expect("a declaration after the mark");
        let name = decl[..paren]
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .rfind(|w| w.starts_with("ponko_"))
            .unwrap_or_else(|| panic!("no function after the mark {note:?}"))
            .to_string();
        out.push((name, note));
    }
    out
}

/// The `_ex` forms that are the longer form of a short call that stays
/// (rule 4 of the chapter), not the versioned successor of a fixed one.
const SHORT_FORMS_THAT_STAY: [&str; 3] = ["ponko_ctx_draw", "ponko_ctx_draw_text", "ponko_ctx_measure_text"];

#[test]
fn every_deprecated_function_names_a_replacement_that_stays() {
    let h = header();
    let names = declared(&h);
    let marks = marked(&h);
    let deprecated: BTreeSet<_> = marks.iter().map(|(n, _)| n.clone()).collect();
    assert!(
        !marks.is_empty(),
        "no PONKO_DEPRECATED_WITH_NOTE marks in include/ponko.h"
    );
    for (name, note) in &marks {
        let replacement = note
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .find(|w| w.starts_with("ponko_") && w != name)
            .unwrap_or_else(|| panic!("{name}: its note {note:?} names no replacement"));
        assert!(
            names.contains(replacement),
            "{name}: the replacement {replacement} is not in ponko.h"
        );
        assert!(
            !deprecated.contains(replacement),
            "{name}: the replacement {replacement} is deprecated too"
        );
        assert!(
            note.contains("ABI 3"),
            "{name}: the note {note:?} doesn't say ABI 3 removes it"
        );
    }
}

#[test]
fn every_fixed_settings_call_with_a_versioned_successor_is_marked() {
    let h = header();
    let names = declared(&h);
    let deprecated: BTreeSet<_> = marked(&h).into_iter().map(|(n, _)| n).collect();
    let mut missing = Vec::new();
    for ex in names.iter().filter(|n| n.ends_with("_ex")) {
        let fixed = &ex[..ex.len() - 3];
        if names.contains(fixed) && !SHORT_FORMS_THAT_STAY.contains(&fixed) && !deprecated.contains(fixed) {
            missing.push(fixed.to_string());
        }
    }
    assert!(
        missing.is_empty(),
        "ABI 3 removes these, but ponko.h doesn't mark them: {missing:?}"
    );
    for short in SHORT_FORMS_THAT_STAY {
        assert!(
            !deprecated.contains(short),
            "{short} stays in ABI 3 and must not be marked"
        );
    }
}

/// The first cell of every table row in the chapter's "Renamed now" and
/// "Removed in ABI 3" tables.
fn chapter_names() -> BTreeSet<String> {
    let chapter = read("book/src/c-abi-1.0.md");
    let mut out = BTreeSet::new();
    let mut in_table = false;
    for line in chapter.lines() {
        if line.starts_with("| Old name") || line.starts_with("| Removed in ABI 3") {
            in_table = true;
            continue;
        }
        if !line.starts_with('|') {
            in_table = false;
            continue;
        }
        if in_table && !line.starts_with("|---") {
            let cell = line.split('|').nth(1).unwrap_or_default();
            let name = cell
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .find(|w| w.starts_with("ponko_"))
                .unwrap_or_else(|| panic!("a table row without a function name: {line}"));
            out.insert(name.to_string());
        }
    }
    out
}

#[test]
fn the_chapter_lists_exactly_the_marked_functions() {
    let deprecated: BTreeSet<_> = marked(&header()).into_iter().map(|(n, _)| n).collect();
    let listed = chapter_names();
    let unlisted: Vec<_> = deprecated.difference(&listed).collect();
    let unmarked: Vec<_> = listed.difference(&deprecated).collect();
    assert!(
        unlisted.is_empty(),
        "marked in ponko.h but missing from book/src/c-abi-1.0.md: {unlisted:?}"
    );
    assert!(
        unmarked.is_empty(),
        "listed in book/src/c-abi-1.0.md but not marked in ponko.h: {unmarked:?}"
    );
}

fn empty_collider() -> PonkoColliderEx {
    // SAFETY: a plain C struct; all zeroes is a valid value of every field.
    let mut c: PonkoColliderEx = unsafe { std::mem::zeroed() };
    c.struct_size = std::mem::size_of::<PonkoColliderEx>() as u32;
    c.version = PONKO_COLLIDER_EX_VERSION;
    c
}

#[test]
fn a_collider_reads_the_same_under_its_old_and_new_name() {
    // SAFETY: a world made and freed here; every pointer is a live local.
    unsafe {
        let w = ponko_world_new();
        assert!(!w.is_null());
        let mut t2 = 0;
        let mut collider = 0;
        assert_eq!(ponko_transform_component(w, &mut t2), PonkoStatus::PONKO_OK);
        assert_eq!(ponko_collider_component(w, &mut collider), PonkoStatus::PONKO_OK);
        let at = PonkoTransform2D {
            position: PonkoVec2 { x: 1.0, y: 2.0 },
            rotation: 0.0,
            scale: PonkoVec2 { x: 1.0, y: 1.0 },
        };
        let mut circle = ponko_collider_circle(2.5);
        circle.sensor = true;
        let values = [
            PonkoValue {
                component: t2,
                data: (&raw const at).cast(),
                size: size_of_val(&at),
            },
            PonkoValue {
                component: collider,
                data: (&raw const circle).cast(),
                size: size_of_val(&circle),
            },
        ];
        let mut e = 0;
        assert_eq!(ponko_spawn(w, values.as_ptr(), 2, &mut e), PonkoStatus::PONKO_OK);
        let (mut by_new, mut by_old) = (empty_collider(), empty_collider());
        assert_eq!(ponko_collider_ex(w, e, &mut by_new), PonkoStatus::PONKO_OK);
        assert_eq!(ponko_get_collider_ex(w, e, &mut by_old), PonkoStatus::PONKO_OK);
        let bytes = |c: &PonkoColliderEx| {
            std::slice::from_raw_parts((c as *const PonkoColliderEx).cast::<u8>(), size_of::<PonkoColliderEx>())
                .to_vec()
        };
        assert_eq!(bytes(&by_new), bytes(&by_old));
        assert!(by_new.collider.sensor);

        // The same refusal for an entity without a collider.
        let mut bare = 0;
        assert_eq!(ponko_spawn(w, values.as_ptr(), 1, &mut bare), PonkoStatus::PONKO_OK);
        let mut none = empty_collider();
        let missing_new = ponko_collider_ex(w, bare, &mut none);
        let missing_old = ponko_get_collider_ex(w, bare, &mut none);
        assert_ne!(missing_new, PonkoStatus::PONKO_OK);
        assert_eq!(missing_new, missing_old);
        assert_eq!(ponko_world_free(w), PonkoStatus::PONKO_OK);
    }
}

#[test]
fn the_renamed_loader_and_screen_push_refuse_alike_under_both_names() {
    // SAFETY: null contexts are refused before anything is read; `len` is a live local.
    unsafe {
        let mut len = 0usize;
        let load_new = ponko_ctx_load_gltf_scene(
            std::ptr::null_mut(),
            c"missing.glb".as_ptr(),
            std::ptr::null_mut(),
            0,
            &mut len,
        );
        let load_old = ponko_gltf_scene_load(
            std::ptr::null_mut(),
            c"missing.glb".as_ptr(),
            std::ptr::null_mut(),
            0,
            &mut len,
        );
        assert_ne!(load_new, PonkoStatus::PONKO_OK);
        assert_eq!(load_new, load_old);
        let modal = PonkoUiScreenMode::PONKO_UI_SCREEN_MODE_MODAL as u32;
        let push_new = ponko_ctx_ui_push_screen_with_mode(std::ptr::null_mut(), PONKO_UI_SCREEN, 0, modal);
        let push_old = ponko_ctx_ui_push_screen(std::ptr::null_mut(), PONKO_UI_SCREEN, 0, true);
        assert_ne!(push_new, PonkoStatus::PONKO_OK);
        assert_eq!(push_new, push_old);
    }
}
