//! The modules in the engine's `tests/code_mods`, which its tests of code
//! mods run: each is built from the text beside it. The assembler is a
//! dependency of this crate alone, because it takes long to compile and few
//! of the engine's tests need it.

use std::path::{Path, PathBuf};

#[test]
fn each_module_is_what_its_text_says() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/code_mods");
    let files = std::fs::read_dir(folder).expect("the folder is there");
    let mut files: Vec<PathBuf> = files.map(|file| file.expect("readable").path()).collect();
    files.sort();
    let texts = files.iter().filter(|file| file.extension().is_some_and(|e| e == "wat"));
    let (mut modules, mut old) = (0, Vec::new());
    for text in texts {
        modules += 1;
        let built = wat::parse_file(text).unwrap_or_else(|error| panic!("{error}"));
        let module = text.with_extension("wasm");
        if std::fs::read(&module).ok().as_ref() == Some(&built) {
            continue;
        }
        if std::env::var_os("PONKO_UPDATE_MODULES").is_some() {
            std::fs::write(&module, built).expect("writable");
        } else {
            old.push(module);
        }
    }
    assert!(
        old.is_empty(),
        "not what the text beside them says: {old:?}. Write them with \
         PONKO_UPDATE_MODULES=1 cargo test -p ponko_bench --test code_mods"
    );
    assert_eq!(files.len(), modules * 2, "a text for each module, and nothing else");
}
