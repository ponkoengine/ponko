//! The engine's one error type, [`Error`], and what kind of failure it is,
//! [`ErrorKind`].
//!
//! See [Errors](https://ponko.dev/guide/errors.html) in the guide.
//!
//! **Maturity: tested**, from the guide chapter `errors.md`. Game: none. Tests: `tests/errors.rs`,
//! `tests/error_messages.rs`, `tests/error_messages_files.rs`, `tests/startup_errors.rs`,
//! `tests/loader_convention.rs`, `tests/panic_locations.rs`. Platforms: Linux, macOS and Windows,
//! headless (the workspace tests in the list of checks). Graphics: not involved. Missing: a
//! reference game that uses it.
#![deny(missing_docs)]

use std::fmt;

/// What went wrong, for matching on. More kinds can arrive in a minor
/// release, so a `match` needs a `_` arm.
///
/// ```
/// # use ponko::prelude::*;
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let err = ctx.gfx.try_load_texture("no/such/file.png").unwrap_err();
///     assert_eq!(err.kind(), ErrorKind::NotFound);
/// });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    /// No such file in `assets/`, or no such named thing (an animation,
    /// a component, a resource).
    NotFound,
    /// The file exists but couldn't be read.
    Io,
    /// The bytes aren't what they should be: not an image, a font, a sound
    /// or a model this engine can read.
    Decode,
    /// A shader didn't compile; the message has the compiler's log.
    Shader,
    /// The GPU or the build lacks something this needs.
    Unsupported,
    /// A handle that this game didn't make, or that was freed.
    BadHandle,
    /// JSON that doesn't parse or doesn't fit the type.
    Json,
    /// More than the engine allows (too many of something, too big), or a
    /// queue that is full now: read what waits, or try again next frame.
    Limit,
    /// An argument outside what the call accepts, such as a roughness of 2
    /// or mesh data whose parts don't fit together.
    Invalid,
    /// The GPU stopped while the game ran: its driver crashed or was reset,
    /// it was removed, or it ran out of memory. The run ends with this
    /// after the game was told
    /// ([`WindowEvent::GpuLost`](crate::window::WindowEvent::GpuLost)).
    GpuLost,
    /// A connection failed or isn't there: the port is taken, the address is
    /// unknown or refuses, or the peer isn't connected.
    Network,
}

/// A failure from a `try_` call: its [`kind`](Self::kind) to match on, the
/// asset [`path`](Self::path) when there is one, and a message for people.
///
/// `Display` starts with `ponko:`, so a log line and the panic of the
/// matching non-`try_` call read the same.
///
/// `?` turns the errors a game meets into this one: [`std::io::Error`],
/// `serde_json::Error`, a `String` or `&str`
/// ([`Invalid`](ErrorKind::Invalid)), and the engine's own error types that
/// carry more, such as
/// [`AnimationGraphError`](crate::anim::AnimationGraphError):
///
/// ```
/// # use ponko::prelude::*;
/// fn tuning(path: &std::path::Path) -> Result<f32, Error> {
///     let text = std::fs::read_to_string(path)?;
///     let speed: f32 = serde_json::from_str(&text)?;
///     if speed <= 0.0 {
///         return Err("speed must be positive".into());
///     }
///     Ok(speed)
/// }
/// assert_eq!(tuning("no/such/file".as_ref()).unwrap_err().kind(), ErrorKind::NotFound);
/// ```
///
/// It implements [`std::error::Error`], so `?` also turns it into a
/// `Box<dyn Error>`:
///
/// ```
/// # use ponko::prelude::*;
/// fn load_optional(ctx: &mut Ctx) -> Result<Texture, Box<dyn std::error::Error>> {
///     let texture = ctx.gfx.try_load_texture("maybe.png")?;
///     Ok(texture)
/// }
/// Game::new("t", 1, 1).run_headless_with(0, |ctx| {
///     let err = load_optional(ctx).unwrap_err();
///     assert!(err.to_string().starts_with("ponko:"));
/// });
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    kind: ErrorKind,
    path: Option<String>,
    message: String,
}

impl Error {
    /// An error of `kind` with a message for people. Useful for plugins
    /// and helpers that want to fail like the engine does.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let err = Error::new(ErrorKind::Invalid, "speed must be positive");
    /// assert_eq!(err.to_string(), "ponko: speed must be positive");
    /// ```
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            path: None,
            message: message.into(),
        }
    }

    /// The same error, naming the asset it's about.
    ///
    /// ```
    /// # use ponko::prelude::*;
    /// let err = Error::new(ErrorKind::Decode, "\"a.png\" is not a valid image").with_path("a.png");
    /// assert_eq!(err.path(), Some("a.png"));
    /// ```
    #[must_use]
    pub fn with_path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// What kind of failure this is.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let err = Error::new(ErrorKind::NotFound, "no such file");
    /// assert_eq!(err.kind(), ErrorKind::NotFound);
    /// ```
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// The asset path (as passed to the call) when the error is about one.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let err = Error::new(ErrorKind::NotFound, "no such file");
    /// assert_eq!(err.path(), None);
    /// assert_eq!(err.with_path("a.png").path(), Some("a.png"));
    /// ```
    #[must_use]
    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    /// The message for people, without the `ponko:` prefix.
    ///
    /// ```
    /// use ponko::prelude::*;
    /// let err = Error::new(ErrorKind::Invalid, "speed must be positive");
    /// assert_eq!(err.message(), "speed must be positive"); // no `ponko:` prefix
    /// assert_eq!(err.to_string(), "ponko: speed must be positive");
    /// ```
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The file `path` isn't in `assets/`; `message` is what
    /// `assets::resolve` said.
    pub(crate) fn not_found(path: &str, message: String) -> Self {
        Self::new(ErrorKind::NotFound, message).with_path(path)
    }

    /// No `what` is called `name`: a [`NotFound`](ErrorKind::NotFound) whose
    /// message lists the names there are (sorted, at most 32), so a typo
    /// shows at the call that resolves the name. The `try_` resolvers that
    /// turn a name into an id once (`Audio::find_bus`, `Ui::try_find`, ...)
    /// return it.
    pub(crate) fn unknown_name<'a>(what: &str, name: &str, known: impl IntoIterator<Item = &'a str>) -> Self {
        const SHOWN: usize = 32;
        let mut known: Vec<&str> = known.into_iter().collect();
        known.sort_unstable();
        known.dedup();
        let mut message = format!("unknown {what} {name:?}");
        if known.is_empty() {
            let plural = if what.ends_with('s') { "es" } else { "s" };
            message.push_str(&format!(" (there are no {what}{plural})"));
        } else {
            let more = known.len().saturating_sub(SHOWN);
            message.push_str(" (known: ");
            message.push_str(&known[..known.len().min(SHOWN)].join(", "));
            if more > 0 {
                message.push_str(&format!(", and {more} more"));
            }
            message.push(')');
        }
        Self::new(ErrorKind::NotFound, message)
    }

    /// The bytes of `path` didn't decode.
    pub(crate) fn decode(path: &str, message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Decode, message).with_path(path)
    }

    /// An error of a socket: what the system has no kind for is
    /// [`Network`](ErrorKind::Network) and not a file's `Io`.
    pub(crate) fn socket(e: std::io::Error) -> Self {
        let mut error = Self::from(e);
        if matches!(error.kind, ErrorKind::Io | ErrorKind::NotFound) {
            error.kind = ErrorKind::Network;
        }
        error
    }

    /// The same error with `context: ` in front of its message.
    #[must_use]
    pub(crate) fn context(mut self, context: impl fmt::Display) -> Self {
        self.message = format!("{context}: {}", self.message);
        self
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ponko: {}", self.message)
    }
}

impl std::error::Error for Error {}

/// The message, without the `ponko:` prefix.
impl From<Error> for String {
    fn from(e: Error) -> Self {
        e.message
    }
}

impl From<crate::reflect::ReflectError> for Error {
    fn from(e: crate::reflect::ReflectError) -> Self {
        use crate::reflect::ReflectError as R;
        let kind = match &e {
            R::NameClash { .. } => ErrorKind::Invalid,
            R::UnknownComponent(_) | R::MissingComponent { .. } | R::UnknownResource(_) | R::MissingResource(_) => {
                ErrorKind::NotFound
            }
            R::NoSuchEntity(_) => ErrorKind::BadHandle,
            R::BadValue { .. } | R::NotSaveable { .. } | R::MadeInCode { .. } | R::Migration { .. } => ErrorKind::Json,
            R::NewerSave { .. } => ErrorKind::Unsupported,
        };
        Self::new(kind, e.to_string())
    }
}

/// The kind follows the standard library's: a missing file is
/// [`NotFound`](ErrorKind::NotFound), a refused connection
/// [`Network`](ErrorKind::Network), anything without a kind of its own
/// [`Io`](ErrorKind::Io).
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        use std::io::ErrorKind as I;
        let kind = match e.kind() {
            I::NotFound => ErrorKind::NotFound,
            I::InvalidInput => ErrorKind::Invalid,
            I::InvalidData | I::UnexpectedEof => ErrorKind::Decode,
            I::Unsupported => ErrorKind::Unsupported,
            I::WouldBlock | I::QuotaExceeded | I::FileTooLarge | I::StorageFull => ErrorKind::Limit,
            I::AddrInUse
            | I::AddrNotAvailable
            | I::BrokenPipe
            | I::ConnectionAborted
            | I::ConnectionRefused
            | I::ConnectionReset
            | I::HostUnreachable
            | I::NetworkDown
            | I::NetworkUnreachable
            | I::NotConnected
            | I::TimedOut => ErrorKind::Network,
            _ => ErrorKind::Io,
        };
        Self::new(kind, e.to_string())
    }
}

/// An [`Invalid`](ErrorKind::Invalid) with this message, for a game's own
/// checks.
impl From<String> for Error {
    fn from(message: String) -> Self {
        Self::new(ErrorKind::Invalid, message)
    }
}

/// An [`Invalid`](ErrorKind::Invalid) with this message, for a game's own
/// checks.
impl From<&str> for Error {
    fn from(message: &str) -> Self {
        Self::new(ErrorKind::Invalid, message)
    }
}

impl From<crate::scenario::ScenarioError> for Error {
    fn from(e: crate::scenario::ScenarioError) -> Self {
        Self::new(ErrorKind::Json, e.to_string())
    }
}

impl From<crate::schedule::OrderError> for Error {
    fn from(e: crate::schedule::OrderError) -> Self {
        Self::new(ErrorKind::Invalid, e.to_string())
    }
}

/// Only an unknown state is [`NotFound`](ErrorKind::NotFound).
impl From<crate::anim::AnimationGraphError> for Error {
    fn from(e: crate::anim::AnimationGraphError) -> Self {
        use crate::anim::AnimationGraphError as A;
        let kind = match e {
            A::UnknownState(_) => ErrorKind::NotFound,
            _ => ErrorKind::Invalid,
        };
        Self::new(kind, e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::new(ErrorKind::Json, e.to_string())
    }
}

#[cfg(feature = "navmesh")]
impl From<crate::nav::NavBakeError> for Error {
    fn from(e: crate::nav::NavBakeError) -> Self {
        Self::new(ErrorKind::Invalid, e.to_string())
    }
}

/// A scene's or prefab's JSON that doesn't parse: serde_json's words (which
/// end "at line 3 column 5"), then that line of `text` with a caret under
/// the column, and for a syntax slip what JSON allows. The caller adds the
/// file's name with [`Error::context`].
pub(crate) fn json_syntax(text: &str, e: &serde_json::Error) -> Error {
    use serde_json::error::Category;
    let mut message = e.to_string();
    let hint = match e.classify() {
        Category::Syntax => {
            "Hint: scenes and prefabs are JSON: names in double quotes, a comma between entries and none after \
             the last, no comments"
        }
        Category::Eof => "Hint: the file ends before every `{` and `[` in it is closed",
        Category::Io | Category::Data => return Error::new(ErrorKind::Json, message),
    };
    if let Some(source) = e.line().checked_sub(1).and_then(|n| text.lines().nth(n)) {
        let number = e.line().to_string();
        // Tabs stay tabs, so the caret lines up however they are shown.
        let indent: String = source
            .chars()
            .take(e.column().saturating_sub(1))
            .map(|c| if c == '\t' { '\t' } else { ' ' })
            .collect();
        let gutter = " ".repeat(number.len());
        message.push_str(&format!("\n {number} | {source}\n {gutter} | {indent}^"));
    }
    message.push('\n');
    message.push_str(hint);
    Error::new(ErrorKind::Json, message)
}

/// `unwrap` for the panicking twin of a `try_*` call: panics with the
/// error's own message. With `#[track_caller]` on the calling function too,
/// the panic names the game's line (`src/main.rs:4:28`), not the engine's,
/// so a missing file doesn't read as a crash inside the engine.
pub(crate) trait OrPanic<T> {
    /// The value, or a panic with the error's message at the caller.
    fn or_panic(self) -> T;
}

impl<T, E: fmt::Display> OrPanic<T> for Result<T, E> {
    #[track_caller]
    #[inline]
    fn or_panic(self) -> T {
        match self {
            Ok(value) => value,
            Err(e) => panic!("{e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_has_the_engine_prefix_once() {
        let e = Error::new(ErrorKind::Io, "disk on fire");
        assert_eq!(e.to_string(), "ponko: disk on fire");
        assert_eq!(String::from(e), "disk on fire");
    }

    #[test]
    fn reflect_errors_map_to_kinds() {
        let e: Error = crate::reflect::ReflectError::UnknownComponent("Nope".into()).into();
        assert_eq!(e.kind(), ErrorKind::NotFound);
        let e: Error = crate::reflect::ReflectError::BadValue {
            component: "A".into(),
            message: "x".into(),
        }
        .into();
        assert_eq!(e.kind(), ErrorKind::Json);
    }

    #[test]
    fn io_errors_map_to_kinds_and_a_sockets_unknown_one_is_network() {
        use std::io::{Error as Io, ErrorKind as I};
        let kind = |k| Error::from(Io::from(k)).kind();
        assert_eq!(kind(I::NotFound), ErrorKind::NotFound);
        assert_eq!(kind(I::PermissionDenied), ErrorKind::Io);
        assert_eq!(kind(I::ConnectionRefused), ErrorKind::Network);
        assert_eq!(kind(I::WouldBlock), ErrorKind::Limit);
        assert_eq!(Error::socket(Io::other("x")).kind(), ErrorKind::Network);
        assert_eq!(Error::socket(I::InvalidInput.into()).kind(), ErrorKind::Invalid);
    }

    #[test]
    fn text_becomes_an_invalid_error() {
        let e: Error = "no level".into();
        assert_eq!((e.kind(), e.message()), (ErrorKind::Invalid, "no level"));
        assert_eq!(Error::from(String::from("no level")), e);
    }

    #[test]
    fn unknown_names_list_the_known_ones_sorted_and_capped() {
        let e = Error::unknown_name("bus", "musci", ["sfx", "music", "sfx"]);
        assert_eq!(e.kind(), ErrorKind::NotFound);
        assert_eq!(e.message(), r#"unknown bus "musci" (known: music, sfx)"#);
        let e = Error::unknown_name("bus", "x", []);
        assert_eq!(e.message(), r#"unknown bus "x" (there are no buses)"#);
        let many: Vec<String> = (0..40).map(|i| format!("n{i:02}")).collect();
        let e = Error::unknown_name("node", "x", many.iter().map(String::as_str));
        assert!(e.message().ends_with("n31, and 8 more)"), "{}", e.message());
    }
}
