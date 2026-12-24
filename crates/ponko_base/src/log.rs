//! Errors that have nobody to return to: for whoever reads the log.

/// Writes `message` where the developer sees it: to standard error, in a
/// browser to its console.
pub fn error(message: &str) {
    #[cfg(target_arch = "wasm32")]
    web_sys::console::error_1(&message.into());
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("{message}");
}
