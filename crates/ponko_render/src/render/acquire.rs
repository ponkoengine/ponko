//! Taking the window's next image, and when its swap chain is configured
//! again: apart from the GPU, so the order of the calls is tested without a
//! window. Every path that presents goes through [`Acquirer::next`]: the
//! ordinary one and frame generation's late ones.

/// What the swap chain answered.
pub(super) enum Answer<I> {
    Good(I),
    /// An image that can still be shown, from a swap chain that no longer
    /// fits the window (Vulkan, while a window is resized or changes
    /// monitors).
    Suboptimal(I),
    /// The window changed: configure the surface again.
    Outdated,
    /// The surface is gone: make a new one on the window.
    Lost,
    /// The window is hidden.
    Occluded,
    /// Nothing this time (a timeout, or an error reported elsewhere).
    Nothing,
}

/// The window's swap chain, as [`Acquirer`] uses it.
pub(super) trait SwapChain {
    type Image;
    fn acquire(&mut self) -> Answer<Self::Image>;
    /// Must not be called while an image is held (acquired, and neither
    /// presented nor dropped): wgpu refuses that.
    fn configure(&mut self);
    /// Makes the surface again on the same window, not configured yet.
    fn recreate(&mut self) -> Result<(), String>;
}

/// What to do with this frame.
#[derive(Debug, PartialEq, Eq)]
#[doc(hidden)]
pub enum Next<I> {
    /// Draw into the image and present it.
    Image(I),
    Occluded,
    /// No image: try again next frame.
    Skipped,
    /// The surface was lost and can't be made again: there is nothing left
    /// to draw to. Why.
    Gone(String),
}

/// An answer, and whether the swap chain changed (or is about to), so that
/// the targets and history made for the last one are stale.
#[derive(Debug, PartialEq, Eq)]
#[doc(hidden)]
pub struct Taken<I> {
    pub next: Next<I>,
    pub changed: bool,
}

/// Whether the swap chain has to be configured before the next image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Fit {
    #[default]
    Good,
    /// The last image was suboptimal: configure once it has been presented.
    Stale,
    /// Configured for that, and nothing better has come yet.
    Tried,
}

#[derive(Debug, Default)]
pub(super) struct Acquirer {
    fit: Fit,
}

impl Acquirer {
    /// The surface was configured from outside (a new size, vsync, HDR).
    pub fn configured(&mut self) {
        self.fit = Fit::Good;
    }

    /// The window's next image. The last one has been presented or dropped.
    pub fn next<C: SwapChain>(&mut self, chain: &mut C) -> Taken<C::Image> {
        // Not when the suboptimal image came: it was still held then.
        if self.fit == Fit::Stale {
            chain.configure();
            self.fit = Fit::Tried;
        }
        let (next, changed) = match chain.acquire() {
            Answer::Good(image) => {
                self.fit = Fit::Good;
                (Next::Image(image), false)
            }
            // Configuring didn't help: some drivers call every image
            // suboptimal. Doing it again each frame would only stall.
            Answer::Suboptimal(image) if self.fit == Fit::Tried => (Next::Image(image), false),
            Answer::Suboptimal(image) => {
                self.fit = Fit::Stale;
                (Next::Image(image), true)
            }
            Answer::Outdated => {
                chain.configure();
                self.fit = Fit::Good;
                (Next::Skipped, true)
            }
            Answer::Lost => {
                self.fit = Fit::Good;
                match chain.recreate() {
                    Ok(()) => {
                        chain.configure();
                        (Next::Skipped, true)
                    }
                    Err(why) => (Next::Gone(why), true),
                }
            }
            Answer::Occluded => (Next::Occluded, false),
            Answer::Nothing => (Next::Skipped, false),
        };
        Taken { next, changed }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    type Log = Rc<RefCell<Vec<&'static str>>>;

    /// An image of the fake swap chain: presented, or dropped unshown.
    struct Image {
        log: Log,
        presented: bool,
    }

    impl Image {
        fn present(mut self) {
            self.presented = true;
            self.log.borrow_mut().push("present");
        }
    }

    impl Drop for Image {
        fn drop(&mut self) {
            if !self.presented {
                self.log.borrow_mut().push("drop");
            }
        }
    }

    /// Gives the scripted answers in turn, then good images, and refuses
    /// what wgpu refuses: a configuration while an image is held, and an
    /// image from a surface that isn't configured.
    struct Fake {
        script: std::vec::IntoIter<Answer<()>>,
        log: Log,
        configured: bool,
        recreates: bool,
    }

    impl Fake {
        fn new(script: Vec<Answer<()>>) -> Self {
            Self {
                script: script.into_iter(),
                log: Log::default(),
                configured: true,
                recreates: true,
            }
        }

        fn take_log(&self) -> Vec<&'static str> {
            std::mem::take(&mut self.log.borrow_mut())
        }
    }

    impl SwapChain for Fake {
        type Image = Image;

        fn acquire(&mut self) -> Answer<Image> {
            assert!(self.configured, "acquired from a surface that isn't configured");
            self.log.borrow_mut().push("acquire");
            let image = || Image {
                log: self.log.clone(),
                presented: false,
            };
            match self.script.next().unwrap_or(Answer::Good(())) {
                Answer::Good(()) => Answer::Good(image()),
                Answer::Suboptimal(()) => Answer::Suboptimal(image()),
                Answer::Outdated => Answer::Outdated,
                Answer::Lost => Answer::Lost,
                Answer::Occluded => Answer::Occluded,
                Answer::Nothing => Answer::Nothing,
            }
        }

        fn configure(&mut self) {
            assert_eq!(Rc::strong_count(&self.log), 1, "configured while an image is held");
            self.configured = true;
            self.log.borrow_mut().push("configure");
        }

        fn recreate(&mut self) -> Result<(), String> {
            self.log.borrow_mut().push("recreate");
            self.configured = false;
            self.recreates.then_some(()).ok_or_else(|| "no display".to_owned())
        }
    }

    /// One frame as the renderer draws it. Whether an image was presented,
    /// and whether the swap chain changed.
    fn frame(acquirer: &mut Acquirer, chain: &mut Fake) -> (bool, bool) {
        let taken = acquirer.next(chain);
        let shown = match taken.next {
            Next::Image(image) => {
                image.present();
                true
            }
            _ => false,
        };
        (shown, taken.changed)
    }

    #[test]
    fn a_suboptimal_image_is_presented_before_the_surface_is_configured() {
        let mut chain = Fake::new(vec![Answer::Suboptimal(())]);
        let mut acquirer = Acquirer::default();
        assert_eq!(frame(&mut acquirer, &mut chain), (true, true));
        assert_eq!(frame(&mut acquirer, &mut chain), (true, false));
        assert_eq!(
            chain.take_log(),
            ["acquire", "present", "configure", "acquire", "present"]
        );
        frame(&mut acquirer, &mut chain);
        assert_eq!(chain.take_log(), ["acquire", "present"], "configured once");
    }

    #[test]
    fn a_suboptimal_image_that_is_dropped_unshown_is_let_go_before_the_surface_is_configured() {
        let mut chain = Fake::new(vec![Answer::Suboptimal(())]);
        let mut acquirer = Acquirer::default();
        drop(acquirer.next(&mut chain));
        frame(&mut acquirer, &mut chain);
        assert_eq!(chain.take_log(), ["acquire", "drop", "configure", "acquire", "present"]);
    }

    #[test]
    fn a_driver_that_calls_every_image_suboptimal_is_not_configured_every_frame() {
        let mut chain = Fake::new((0..6).map(|_| Answer::Suboptimal(())).collect());
        let mut acquirer = Acquirer::default();
        let frames: Vec<_> = (0..5).map(|_| frame(&mut acquirer, &mut chain)).collect();
        assert!(frames.iter().all(|(shown, _)| *shown), "every image is shown");
        assert_eq!(
            frames.iter().filter(|(_, changed)| *changed).count(),
            1,
            "history is kept from then on"
        );
        let configured = |log: Vec<&str>| log.iter().filter(|c| **c == "configure").count();
        assert_eq!(configured(chain.take_log()), 1);
        // A new size configured the surface: one more try is worth it.
        acquirer.configured();
        frame(&mut acquirer, &mut chain);
        frame(&mut acquirer, &mut chain);
        assert_eq!(configured(chain.take_log()), 1);
    }

    #[test]
    fn a_surface_configured_from_outside_is_not_configured_again_for_an_older_image() {
        let mut chain = Fake::new(vec![Answer::Suboptimal(())]);
        let mut acquirer = Acquirer::default();
        frame(&mut acquirer, &mut chain);
        acquirer.configured();
        frame(&mut acquirer, &mut chain);
        assert_eq!(chain.take_log(), ["acquire", "present", "acquire", "present"]);
    }

    #[test]
    fn an_outdated_surface_is_configured_and_shows_the_next_frame() {
        let mut chain = Fake::new(vec![Answer::Outdated]);
        let mut acquirer = Acquirer::default();
        assert_eq!(frame(&mut acquirer, &mut chain), (false, true));
        assert_eq!(frame(&mut acquirer, &mut chain), (true, false));
        assert_eq!(chain.take_log(), ["acquire", "configure", "acquire", "present"]);
    }

    #[test]
    fn a_lost_surface_is_made_again_then_configured_and_shows_the_next_frame() {
        let mut chain = Fake::new(vec![Answer::Lost]);
        let mut acquirer = Acquirer::default();
        assert_eq!(frame(&mut acquirer, &mut chain), (false, true));
        assert_eq!(frame(&mut acquirer, &mut chain), (true, false));
        assert_eq!(
            chain.take_log(),
            ["acquire", "recreate", "configure", "acquire", "present"]
        );
    }

    #[test]
    fn a_surface_that_cannot_be_made_again_says_why_and_is_not_configured() {
        let mut chain = Fake::new(vec![Answer::Lost]);
        chain.recreates = false;
        let taken = Acquirer::default().next(&mut chain);
        assert!(matches!(taken.next, Next::Gone(why) if why == "no display"));
        assert_eq!(chain.take_log(), ["acquire", "recreate"]);
    }

    /// Frame generation's late images once came past the handling of an
    /// outdated or lost surface, and could stop showing anything.
    #[test]
    fn every_path_that_presents_takes_its_image_here() {
        let source = include_str!("gpu.rs");
        // From there on only that file's own tests take images.
        let (renderer, _) = source
            .split_once("fn dxgi_statistics")
            .expect("the end of the renderer");
        assert_eq!(
            renderer.matches(".get_current_texture()").count(),
            1,
            "in WindowSwapChain"
        );
        assert_eq!(
            renderer.matches("self.next_image()").count(),
            3,
            "ordinary, late, drawn"
        );
    }

    #[test]
    fn a_hidden_window_or_a_timeout_changes_nothing() {
        let mut chain = Fake::new(vec![Answer::Occluded, Answer::Nothing]);
        let mut acquirer = Acquirer::default();
        assert!(matches!(
            acquirer.next(&mut chain),
            Taken {
                next: Next::Occluded,
                changed: false
            }
        ));
        assert_eq!(frame(&mut acquirer, &mut chain), (false, false));
        assert_eq!(chain.take_log(), ["acquire", "acquire"]);
    }
}
