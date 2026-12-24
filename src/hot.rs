//! Takes new code for the game's systems while it runs (feature `hotpatch`).
//!
//! `ponko run --hot` and the editor build the game, start it, and tell it in
//! [`ENV`] where they listen. The game says where its code is in memory, and
//! gets the patches made for just that: a small library with the new
//! functions, and a table of which old function each stands for. The systems
//! look themselves up in it (`hot` in `game.rs`).
//!
//! One JSON object per line each way. The other side has already made sure
//! that a patch can't break the game (`crates/ponko_cli/src/hot`).

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;

use serde_json::{Value, json};

/// `127.0.0.1:4000/token`: where patches come from.
const ENV: &str = "PONKO_HOT";
/// The same, for the copy that the program that builds the patches starts by
/// itself: it says where it is and ends. The real one is started by whoever
/// asked for it, with the right window, folder and input.
const ENV_BUILT: &str = "PONKO_HOT_BUILT";

/// Connects to whoever sends patches, if anybody does. Only debug builds
/// can be patched, and no other listens.
pub(crate) fn connect() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    if !cfg!(debug_assertions) {
        return;
    }
    ONCE.call_once(|| {
        if let Ok(address) = std::env::var(ENV_BUILT) {
            // Whoever waits for this sees when it doesn't come.
            let _ = say_where(&address);
            std::process::exit(0);
        }
        let Ok(address) = std::env::var(ENV) else { return };
        let stay = move || {
            if let Err(e) = listen(&address) {
                ponko_base::say!(Warn, "changed code can't be taken over while the game runs: {e}");
            }
        };
        if let Err(e) = std::thread::Builder::new().name("ponko-hot".into()).spawn(stay) {
            ponko_base::say!(Warn, "changed code can't be taken over while the game runs: {e}");
        }
    });
}

fn open(address: &str) -> std::io::Result<(TcpStream, &str)> {
    let (at, token) = address.split_once('/').ok_or(std::io::ErrorKind::InvalidInput)?;
    let stream = TcpStream::connect(at)?;
    stream.set_nodelay(true)?;
    Ok((stream, token))
}

fn say_where(address: &str) -> std::io::Result<()> {
    let (mut stream, token) = open(address)?;
    let env = |name: &str| std::env::var(name).ok();
    let built = json!({
        "token": token,
        "program": std::env::current_exe()?,
        "address": env("DIOXUS_DEVSERVER_IP"),
        "port": env("DIOXUS_DEVSERVER_PORT"),
        "package": env("CARGO_MANIFEST_DIR"),
    });
    writeln!(stream, "{built}")
}

/// Applies what comes until the other side is gone.
fn listen(address: &str) -> std::io::Result<()> {
    let (mut stream, token) = open(address)?;
    let hello = json!({
        "token": token,
        "pid": std::process::id(),
        "main": subsecond::aslr_reference(),
    });
    writeln!(stream, "{hello}")?;
    let lines = BufReader::new(stream.try_clone()?).lines();
    for line in lines.map_while(Result::ok) {
        let done = match apply(&line) {
            Ok(functions) => json!({ "patched": functions }),
            Err(why) => json!({ "failed": why }),
        };
        writeln!(stream, "{done}")?;
    }
    Ok(())
}

/// Puts one patch to work; how many functions it has.
fn apply(line: &str) -> Result<usize, String> {
    let mut message: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
    let table: subsecond::JumpTable =
        serde_json::from_value(message["patch"].take()).map_err(|e| format!("the patch can't be read: {e}"))?;
    let functions = table.map.len();
    // SAFETY: the library was built a moment ago by the process that started
    // this one, for this very program at this address (`main` in `listen`),
    // and it only sends patches in which no type and no static has changed,
    // so the new functions agree with the old ones about everything in memory.
    // Systems read the table once per call, so none changes halfway through.
    unsafe { subsecond::apply_patch(table) }.map_err(|e| e.to_string())?;
    Ok(functions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_that_cannot_be_loaded_is_refused_and_nothing_changes() {
        let table = |lib: &str| {
            json!({ "patch": {
                "lib": lib, "map": {}, "aslr_reference": 0, "new_base_address": 0, "ifunc_count": 0,
            }})
        };
        assert!(apply("no JSON").is_err());
        assert!(
            apply(&json!({ "patch": {} }).to_string())
                .unwrap_err()
                .contains("can't be read")
        );
        let missing = apply(&table("/there/is/no/such.library").to_string()).unwrap_err();
        assert!(!missing.contains("can't be read"), "{missing}");
    }
}
