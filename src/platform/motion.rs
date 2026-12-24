//! Whether the player told their system that they want less movement, for
//! [`Ui::reduced_motion`](crate::ui::Ui::reduced_motion).

/// What the system says now. Asked when the window opens and when the player
/// comes back to it.
pub(crate) fn less_motion() -> bool {
    #[cfg(target_os = "macos")]
    return macos::less_motion();
    #[cfg(target_os = "windows")]
    return win::less_motion();
    #[cfg(target_os = "ios")]
    return objc2_ui_kit::UIAccessibilityIsReduceMotionEnabled();
    #[cfg(target_os = "android")]
    return super::android::animations_off();
    #[cfg(target_arch = "wasm32")]
    return web_sys::window()
        .and_then(|window| window.match_media("(prefers-reduced-motion: reduce)").ok()?)
        .is_some_and(|query| query.matches());
    #[cfg(not(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "ios",
        target_os = "android",
        target_arch = "wasm32"
    )))]
    return linux::less_motion();
}

#[cfg(target_os = "macos")]
mod macos {
    use objc2_06::runtime::AnyObject;
    use objc2_06::{class, msg_send};

    pub(super) fn less_motion() -> bool {
        // SAFETY: `sharedWorkspace` takes nothing and gives the process's
        // workspace, which is never freed (or nil); the property is a BOOL of
        // it since macOS 10.12.
        unsafe {
            let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
            !workspace.is_null() && msg_send![workspace, accessibilityDisplayShouldReduceMotion]
        }
    }
}

#[cfg(target_os = "windows")]
mod win {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    use windows::core::BOOL;

    pub(super) fn less_motion() -> bool {
        let mut animations = BOOL(1);
        // SAFETY: this question writes one BOOL to the pointer it gets, which
        // is `animations`' for the whole call.
        let asked = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut animations).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        asked.is_ok() && !animations.as_bool()
    }
}

/// Desktops of Linux and the BSDs: GNOME and those with its settings answer
/// through `gsettings`, KDE has it in a file.
#[cfg(not(any(
    target_os = "macos",
    target_os = "windows",
    target_os = "ios",
    target_os = "android",
    target_arch = "wasm32"
)))]
mod linux {
    use std::path::PathBuf;
    use std::sync::Once;
    use std::sync::atomic::{AtomicBool, Ordering};

    static LESS: AtomicBool = AtomicBool::new(false);

    /// The first question waits for its answer, a few milliseconds; the
    /// others have the last one and ask again beside the game.
    pub(super) fn less_motion() -> bool {
        static FIRST: Once = Once::new();
        let ask = || LESS.store(kde() || gnome(), Ordering::Relaxed);
        if FIRST.is_completed() {
            // Without a thread it is asked the next time.
            let _ = std::thread::Builder::new().name("less motion".into()).spawn(ask);
        }
        FIRST.call_once(ask);
        LESS.load(Ordering::Relaxed)
    }

    fn gnome() -> bool {
        let mut ask = std::process::Command::new("gsettings");
        ask.args(["get", "org.gnome.desktop.interface", "enable-animations"]);
        ask.stderr(std::process::Stdio::null());
        ask.output().is_ok_and(|said| said.stdout.starts_with(b"false"))
    }

    fn kde() -> bool {
        let home = || Some(PathBuf::from(std::env::var_os("HOME")?).join(".config"));
        let folder = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(home);
        let file = folder.and_then(|folder| std::fs::read_to_string(folder.join("kdeglobals")).ok());
        file.is_some_and(|text| no_animations(&text))
    }

    /// `AnimationDurationFactor=0` is the end of the slider "Animation speed".
    pub(super) fn no_animations(kdeglobals: &str) -> bool {
        let mut factors = kdeglobals
            .lines()
            .filter_map(|line| line.strip_prefix("AnimationDurationFactor="));
        factors.any(|factor| factor.trim().parse() == Ok(0.0_f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_says_whether_it_reduces_motion() {
        // Either is right: it is how this computer is set. It must not change
        // between two questions.
        assert_eq!(less_motion(), less_motion());
    }

    #[cfg(not(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "ios",
        target_os = "android",
        target_arch = "wasm32"
    )))]
    #[test]
    fn kde_says_it_with_a_factor_of_zero() {
        assert!(linux::no_animations("[KDE]\nAnimationDurationFactor=0\n"));
        assert!(!linux::no_animations("[KDE]\nAnimationDurationFactor=0.5\n"));
        assert!(!linux::no_animations(""));
    }
}
