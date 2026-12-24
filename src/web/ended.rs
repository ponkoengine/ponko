//! A game that ended by itself (`ctx.quit()`): a page can't close, so it is
//! told, through `game.js`'s `onPonkoQuit` export, and offers another round.

use std::cell::RefCell;

use js_sys::Function;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

thread_local! {
    /// Whether the game ended, and the callbacks waiting for it.
    static ENDED: RefCell<(bool, Vec<Function>)> = const { RefCell::new((false, Vec::new())) };
}

/// The game quit: ends its sound and tells the page, once.
pub(crate) fn game_ended() {
    crate::audio::silence_page();
    let callbacks = ENDED.with(|ended| {
        let mut ended = ended.borrow_mut();
        ended.0 = true;
        std::mem::take(&mut ended.1)
    });
    callbacks.iter().for_each(call);
}

/// `game.js`'s `onPonkoQuit(callback)`: runs once, when the game has ended
/// by itself. A callback registered after that runs immediately.
#[wasm_bindgen(js_name = onPonkoQuit)]
#[doc(hidden)]
pub fn on_ponko_quit(callback: Function) {
    let ended = ENDED.with(|ended| {
        let mut ended = ended.borrow_mut();
        if !ended.0 {
            ended.1.push(callback.clone());
        }
        ended.0
    });
    if ended {
        call(&callback);
    }
}

fn call(callback: &Function) {
    if let Err(exception) = callback.call0(&JsValue::UNDEFINED) {
        web_sys::console::error_1(&exception);
    }
}
