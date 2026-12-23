//! The web build's [`Storage`](super::Storage): files in the page's
//! IndexedDB database, read into memory before setup and written through.
//!
//! The database is `ponko:<app id>` with one object store, `files`, whose
//! keys are the file names and whose values are the bytes (`Uint8Array`).
//! A write puts the file and its backup in one readwrite transaction, and a
//! save slot all its files, so the browser keeps all of them or none. When it
//! rejects one (the quota), memory goes back to what the browser still has.

use std::cell::{Cell, RefCell};
use std::sync::Mutex;

use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use super::memory::{Change, MemoryFiles};
use crate::error::{Error, ErrorKind};

const STORE: &str = "files";

/// The files, as last read or written. A game runs on the page's one thread;
/// the lock only makes the static shareable.
static FILES: Mutex<Option<MemoryFiles>> = Mutex::new(None);
/// Writes the browser rejected after the call returned, by name.
static REJECTED: Mutex<Vec<(String, Error)>> = Mutex::new(Vec::new());
/// The database name of the game's app id, set when the game is built.
static NAME: Mutex<Option<String>> = Mutex::new(None);

thread_local! {
    /// The open database, once `preload` opened it.
    static DB: RefCell<Option<web_sys::IdbDatabase>> = const { RefCell::new(None) };
    /// How many [`batch`]es are running, one inside the other.
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

fn files<R>(f: impl FnOnce(&mut MemoryFiles) -> R) -> R {
    let mut files = FILES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f(files.get_or_insert_with(MemoryFiles::default))
}

/// Records the app id whose database [`preload`] opens.
pub(crate) fn open(app_id: &str) {
    *NAME.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(format!("ponko:{app_id}"));
}

pub(crate) fn is_persistent() -> bool {
    DB.with(|db| db.borrow().is_some())
}

pub(crate) fn is_saving() -> bool {
    files(|f| f.is_saving())
}

/// The writes the browser rejected since the last call: the name each was
/// made under, with the reason.
pub(crate) fn rejected() -> Vec<(String, Error)> {
    std::mem::take(&mut *REJECTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
}

pub(crate) fn read(name: &str) -> Option<Vec<u8>> {
    files(|f| f.get(name))
}

pub(crate) fn names() -> Vec<String> {
    files(|f| f.names())
}

pub(crate) fn write(name: &str, bytes: &[u8]) -> Result<(), Error> {
    batch(name, || {
        files(|f| f.write(name, bytes));
        Ok(())
    })
}

pub(crate) fn delete(name: &str) -> Result<(), Error> {
    batch(name, || {
        files(|f| f.delete(name));
        Ok(())
    })
}

/// Runs `f` and stores every write and delete it makes in one transaction,
/// so the browser keeps all of them or none; `name` is the file a failure is
/// reported under. After an error from `f` none of them is made. Batches
/// inside others belong to the outermost.
pub(crate) fn batch<R>(name: &str, f: impl FnOnce() -> Result<R, Error>) -> Result<R, Error> {
    let depth = DEPTH.get();
    DEPTH.set(depth + 1);
    let result = f();
    DEPTH.set(depth);
    if depth > 0 {
        return result;
    }
    let result = result.inspect_err(|_| files(MemoryFiles::roll_back))?;
    let Some((id, changes)) = files(MemoryFiles::commit) else {
        return Ok(result);
    };
    match DB.with(|db| db.borrow().as_ref().map(|db| store(db, name, id, changes))) {
        // Without a database (it didn't open) they stay in memory only.
        None => files(|f| f.stored(id)),
        Some(Ok(())) => {}
        Some(Err(e)) => {
            files(|f| f.rejected(id));
            return Err(failed(name, &e));
        }
    }
    Ok(result)
}

/// Starts the transaction that stores `changes`, which settles `id` when it
/// ends.
fn store(db: &web_sys::IdbDatabase, name: &str, id: u64, changes: Vec<Change>) -> Result<(), JsValue> {
    let tx = db.transaction_with_str_and_mode(STORE, web_sys::IdbTransactionMode::Readwrite)?;
    let objects = tx.object_store(STORE)?;
    let put_all = || {
        for change in changes {
            match change {
                Change::Put(key, bytes) => {
                    let value = js_sys::Uint8Array::from(bytes.as_slice());
                    objects.put_with_key(&value, &JsValue::from_str(&key))?;
                }
                Change::Remove(key) => {
                    objects.delete(&JsValue::from_str(&key))?;
                }
            }
        }
        Ok(())
    };
    if let Err(e) = put_all() {
        // The changes before it must not be stored without the rest.
        let _ = tx.abort();
        return Err(e);
    }
    // A transaction that fails later (the quota) is aborted whole: the
    // stored files stay the old ones, here too.
    let (name, rejected) = (name.to_string(), tx.clone());
    let aborted = wasm_bindgen::closure::Closure::once_into_js(move |_: web_sys::Event| {
        let reason = match rejected.error() {
            Some(e) if e.message().is_empty() => e.name(),
            Some(e) => format!("{}: {}", e.name(), e.message()),
            None => "the browser aborted the write".to_string(),
        };
        let error = failed(&name, &JsValue::from_str(&reason));
        log_error(&error.to_string());
        files(|f| f.rejected(id));
        super::keep_latest(
            &mut REJECTED.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
            &name,
            error,
        );
    });
    let complete = wasm_bindgen::closure::Closure::once_into_js(move |_: web_sys::Event| files(|f| f.stored(id)));
    tx.set_onabort(Some(aborted.unchecked_ref()));
    tx.set_oncomplete(Some(complete.unchecked_ref()));
    // Nothing more goes into it: the browser needn't wait to find that
    // out, which it doesn't do any more for a page that is being closed.
    // (web-sys marks the call deprecated; browsers and MDN don't.)
    #[allow(deprecated)]
    let _ = tx.commit();
    Ok(())
}

fn failed(name: &str, why: &JsValue) -> Error {
    Error::new(
        ErrorKind::Io,
        format!("browser storage could not keep {name:?}: {}", describe(why)),
    )
    .with_path(name)
}

/// Opens the game's database and reads every file into memory. Runs before
/// setup on the web; does nothing for a game without an app id.
pub(crate) async fn preload() {
    let Some(name) = NAME.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() else {
        return;
    };
    match load(&name).await {
        Ok(db) => DB.with(|cell| *cell.borrow_mut() = Some(db)),
        Err(e) => log_error(&format!(
            "ponko: browser storage {name:?} is unavailable, files last only until the page closes: {}",
            describe(&e)
        )),
    }
}

async fn load(name: &str) -> Result<web_sys::IdbDatabase, JsValue> {
    let factory = web_sys::window()
        .ok_or("no window")?
        .indexed_db()?
        .ok_or("no IndexedDB")?;
    let open = factory.open_with_u32(name, 1)?;
    let request = open.clone();
    let upgrade = wasm_bindgen::closure::Closure::once_into_js(move |_: web_sys::Event| {
        if let Ok(db) = request.result() {
            let db: web_sys::IdbDatabase = db.unchecked_into();
            if let Err(e) = db.create_object_store(STORE) {
                log_error(&format!("ponko: could not create browser storage: {}", describe(&e)));
            }
        }
    });
    open.set_onupgradeneeded(Some(upgrade.unchecked_ref()));
    done(&open).await?;
    let db: web_sys::IdbDatabase = open.result()?.unchecked_into();

    let tx = db.transaction_with_str(STORE)?;
    let objects = tx.object_store(STORE)?;
    // Both lists come in key order, so they pair up.
    let keys = objects.get_all_keys()?;
    let values = objects.get_all()?;
    done(&keys).await?;
    done(&values).await?;
    let keys: js_sys::Array = keys.result()?.unchecked_into();
    let values: js_sys::Array = values.result()?.unchecked_into();
    files(|f| {
        for (key, value) in keys.iter().zip(values.iter()) {
            if let (Some(key), Ok(bytes)) = (key.as_string(), value.dyn_into::<js_sys::Uint8Array>()) {
                f.insert(key, bytes.to_vec());
            }
        }
    });
    Ok(db)
}

/// Waits for `request` to succeed or fail.
async fn done(request: &web_sys::IdbRequest) -> Result<(), JsValue> {
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        request.set_onsuccess(Some(&resolve));
        request.set_onerror(Some(&reject));
    });
    JsFuture::from(promise).await?;
    Ok(())
}

fn describe(e: &JsValue) -> String {
    e.as_string()
        .or_else(|| e.dyn_ref::<js_sys::Error>().map(|e| String::from(e.message())))
        .unwrap_or_else(|| format!("{e:?}"))
}

fn log_error(message: &str) {
    web_sys::console::error_1(&JsValue::from_str(message));
}
