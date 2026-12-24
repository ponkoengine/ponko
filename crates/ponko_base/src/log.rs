//! Errors that have nobody to return to: for whoever reads the log.

/// Writes `message` where the developer sees it: to standard error, in a
/// browser to its console, and among the [`messages`](crate::messages).
pub fn error(message: &str) {
    crate::messages::say_plain(crate::messages::Level::Error, None, message);
}
