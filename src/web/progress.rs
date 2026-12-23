//! How much of the page's asset pack has arrived, for the page to show:
//! `game.js`'s `onPonkoProgress` export.

use std::cell::{Cell, RefCell};

use js_sys::Function;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

/// The bytes that arrived, of how many.
type Arrived = Option<(u64, u64)>;

thread_local! {
    static PROGRESS: Cell<Arrived> = const { Cell::new(None) };
    /// Who wants to know.
    static CALLBACKS: RefCell<Vec<Function>> = const { RefCell::new(Vec::new()) };
}

/// `loaded` of the `total` bytes of the asset pack have arrived.
pub(super) fn arrived(loaded: u64, total: u64) {
    PROGRESS.set(Some((loaded, total)));
    // Copied: a callback may register another one.
    let callbacks = CALLBACKS.with_borrow(Vec::clone);
    for callback in &callbacks {
        call(callback, loaded, total);
    }
}

/// `game.js`'s `onPonkoProgress(callback)`: calls `callback(loaded, total)`
/// each time more bytes of the asset pack arrive, and now if some have.
#[wasm_bindgen(js_name = onPonkoProgress)]
#[doc(hidden)]
pub fn on_ponko_progress(callback: Function) {
    if let Some((loaded, total)) = PROGRESS.get() {
        call(&callback, loaded, total);
    }
    CALLBACKS.with_borrow_mut(|callbacks| callbacks.push(callback));
}

fn call(callback: &Function, loaded: u64, total: u64) {
    let (loaded, total) = (JsValue::from_f64(loaded as f64), JsValue::from_f64(total as f64));
    if let Err(exception) = callback.call2(&JsValue::UNDEFINED, &loaded, &total) {
        web_sys::console::error_1(&exception);
    }
}
