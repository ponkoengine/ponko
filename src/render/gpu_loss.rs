//! A GPU that can't draw any more (its device was lost, its memory ran out,
//! or the window's surface is gone for good), and wgpu's errors in the
//! engine's words. Native only: in a browser the page is told instead
//! (`web::failure`).
//!
//! Losing the GPU stops the game, but not at once: the loss is logged, the
//! game gets a `WindowEvent::GpuLost` and one more frame without drawing (to
//! save), then the run ends with an error and a crash report
//! (`Ctx::notice_gpu_loss`). The renderer can't be made again in place:
//! textures, meshes and buffers live on the GPU only, their pixels and
//! vertices aren't kept after the upload.

use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;
use std::sync::{Mutex, PoisonError};

/// Whether a renderer's GPU is lost, and why: shared with the device's
/// callbacks, and by the renderers on one device.
#[derive(Default)]
pub(crate) struct Loss {
    lost: AtomicBool,
    why: Mutex<Why>,
}

#[derive(Default)]
struct Why {
    message: String,
    /// Out of memory: the cause, whatever is reported after it (or, by the
    /// driver, just before it).
    memory: bool,
}

impl Loss {
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    /// Why, once lost.
    pub fn why(&self) -> Option<String> {
        self.is_lost()
            .then(|| self.why.lock().unwrap_or_else(PoisonError::into_inner).message.clone())
    }

    /// Marks the GPU as lost without a word (the page was told).
    #[cfg(any(target_arch = "wasm32", test))]
    pub fn mark(&self) {
        self.lost.store(true, Ordering::Release);
    }

    /// The GPU is lost because of `message`; the first reason is kept.
    pub fn lose(&self, message: String) {
        self.set(message, false);
    }

    fn set(&self, message: String, memory: bool) {
        let mut why = self.why.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_lost() && (why.memory || !memory) {
            return;
        }
        super::traffic::warn(&format!("ponko: {message}"));
        *why = Why { message, memory };
        self.lost.store(true, Ordering::Release);
    }

    /// Follows `device`: its loss, and the errors nothing else catches.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn watch(self: &Arc<Self>, device: &wgpu::Device) {
        let loss = self.clone();
        device.set_device_lost_callback(move |reason, message| loss.lose(device_lost(reason, &message)));
        let loss = self.clone();
        device.on_uncaptured_error(Arc::new(move |error| loss.uncaptured(&error)));
    }

    /// An error of the GPU no error scope caught.
    ///
    /// # Panics
    /// For anything but a lack of memory: the engine or the game gave the
    /// GPU something it can't take, a bug to fix.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn uncaptured(&self, error: &wgpu::Error) {
        if let wgpu::Error::OutOfMemory { source } = error {
            self.set(out_of_memory(source.as_ref()), true);
        } else if !self.is_lost() {
            // After a loss, what was made of nothing fails too: no news.
            panic!("ponko: {}", refused(error));
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn device_lost(reason: wgpu::DeviceLostReason, message: &str) -> String {
    let reason = match reason {
        wgpu::DeviceLostReason::Destroyed => "destroyed",
        wgpu::DeviceLostReason::Unknown => "lost",
    };
    let message = match message.trim() {
        "" => "the driver gave no reason",
        message => message,
    };
    format!(
        "the GPU device was {reason} ({message}): its driver crashed, was reset or updated, or the GPU was removed; \
         start the game again, and update the graphics driver if it happens again"
    )
}

/// The call and the label of the resource, as wgpu words them:
/// `Device::create_texture, label = 'shadow map'`.
#[cfg(not(target_arch = "wasm32"))]
fn place(source: &(dyn std::error::Error + 'static)) -> String {
    let place = source.to_string();
    place.strip_prefix("In ").map_or(place.clone(), str::to_owned)
}

#[cfg(not(target_arch = "wasm32"))]
fn out_of_memory(source: &(dyn std::error::Error + 'static)) -> String {
    format!(
        "the GPU ran out of memory in {}: use fewer or smaller textures, a lower resolution or render scale, \
         or close other programs that use the GPU",
        place(source)
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn refused(error: &wgpu::Error) -> String {
    let source = std::error::Error::source(error).map_or_else(|| "a GPU call".to_owned(), place);
    format!("the GPU refused {source}: a bug in the engine, or in the game's own shader or GPU data\n{error}")
}

/// `Device::poll` for the engine's own polls. A poll can be the first to
/// meet a lost device (Vulkan says so there), and wgpu then panics instead
/// of returning an error, although the device's callback was told: that one
/// panic stops here, so the loss reaches the game as any other does.
/// `false` when the device was lost or the wait ran out.
pub(crate) fn poll(device: &wgpu::Device, poll: wgpu::PollType) -> bool {
    unless_lost(|| device.poll(poll).is_ok())
}

/// Runs `poll`: `false` if wgpu panics over a failed device in it. Any other
/// panic goes on.
fn unless_lost(poll: impl FnOnce() -> bool) -> bool {
    match crate::crash::without_report(|| std::panic::catch_unwind(std::panic::AssertUnwindSafe(poll))) {
        Ok(done) => done,
        Err(panic) => {
            let message = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied());
            if message.is_some_and(|m| m.starts_with("Error in Device::poll")) {
                false
            } else {
                std::panic::resume_unwind(panic)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::unless_lost;

    #[test]
    fn a_poll_that_meets_a_lost_device_is_not_a_panic() {
        assert!(unless_lost(|| true));
        assert!(!unless_lost(|| false));
        assert!(!unless_lost(|| panic!(
            "Error in Device::poll: {}",
            "Parent device is lost"
        )));
    }

    #[test]
    #[should_panic(expected = "a bug of ours")]
    fn any_other_panic_in_a_poll_goes_on() {
        unless_lost(|| panic!("a bug of ours"));
    }
}
