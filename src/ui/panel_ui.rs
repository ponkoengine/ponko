//! The [`Ui`] of a panel in the world, which stays as it is when the game
//! goes back in time.
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use super::retained::Ui;

/// Where the `Ui` waits while no panel in the world has it.
type Waiting = Arc<Mutex<Option<Box<Ui>>>>;

/// The [`Ui`] of a [`UiPanel3D`](crate::d3::UiPanel): used like one.
///
/// Like the screen's own UI it stays as it is when the game goes back in
/// time ([`Rewind`](crate::rewind::Rewind), rollback), with what was typed
/// and scrolled: the panel that comes back finds it here. Any other copy of
/// a panel begins with an empty one.
///
/// ```
/// use ponko::ui::{PanelUi, Ui, UiLayout, UiWidget};
/// let mut ui = PanelUi::default();
/// let buy = ui.add(UiWidget::Button, UiLayout::auto());
/// ui.set_text(buy, "Buy");
/// let _: &Ui = &ui;
/// ```
pub struct PanelUi {
    /// Taken from `from` when it is first used.
    mine: OnceLock<Mine>,
    from: Waiting,
}

struct Mine {
    /// `None` only while it is dropped.
    ui: Option<Box<Ui>>,
    /// Where it goes when its panel goes.
    to: Waiting,
}

impl PanelUi {
    fn mine(&self) -> &Mine {
        self.mine.get_or_init(|| {
            let waiting = self.from.lock().unwrap_or_else(PoisonError::into_inner).take();
            match waiting {
                Some(ui) => Mine {
                    ui: Some(ui),
                    to: self.from.clone(),
                },
                // Another panel has it, so this one is a copy with its own.
                None => Mine {
                    ui: Some(Box::default()),
                    to: Waiting::default(),
                },
            }
        })
    }
}

impl Default for PanelUi {
    fn default() -> Self {
        Self::from(Ui::default())
    }
}

impl From<Ui> for PanelUi {
    fn from(ui: Ui) -> Self {
        let mine = Mine {
            ui: Some(Box::new(ui)),
            to: Waiting::default(),
        };
        Self {
            mine: OnceLock::from(mine),
            from: Waiting::default(),
        }
    }
}

impl Clone for PanelUi {
    fn clone(&self) -> Self {
        let from = self.mine.get().map_or(&self.from, |mine| &mine.to).clone();
        Self {
            mine: OnceLock::new(),
            from,
        }
    }
}

impl Drop for Mine {
    fn drop(&mut self) {
        // Nobody can ask for it otherwise.
        if Arc::strong_count(&self.to) > 1 {
            *self.to.lock().unwrap_or_else(PoisonError::into_inner) = self.ui.take();
        }
    }
}

impl std::ops::Deref for PanelUi {
    type Target = Ui;

    fn deref(&self) -> &Ui {
        self.mine().ui.as_ref().expect("taken only when it is dropped")
    }
}

impl std::ops::DerefMut for PanelUi {
    fn deref_mut(&mut self) -> &mut Ui {
        self.mine();
        let mine = self.mine.get_mut().expect("made just above");
        mine.ui.as_mut().expect("taken only when it is dropped")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{UiLayout, UiWidget};

    #[test]
    fn a_copy_that_is_used_beside_the_first_has_its_own_ui() {
        let mut first = PanelUi::default();
        let button = first.add(UiWidget::Button, UiLayout::auto());
        let kept = first.clone();
        let second = kept.clone();
        assert!(second.text(button).is_none(), "empty: the first has it");
        // Both are taken back: each finds its own.
        let (first_kept, second_kept) = (first.clone(), second.clone());
        first.set_text(button, "Buy");
        drop((second, first));
        assert!(second_kept.text(button).is_none());
        assert_eq!(first_kept.text(button), Some("Buy"));
    }
}
