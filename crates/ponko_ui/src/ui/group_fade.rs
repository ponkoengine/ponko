//! Which nodes fade as one image with all that is in them.

use super::retained::{Ui, UiId};

impl Ui {
    /// Make node `id` and everything inside it fade as one image: while
    /// its opacity (its own, from [`animate`](Self::animate) or a screen
    /// transition, or an ancestor's) is between 0 and 1, the group is drawn
    /// opaque into an offscreen layer that is then shown at that opacity.
    /// Overlapping children no longer show through each other, and a
    /// panel's fill no longer shows through its buttons. Off by default:
    /// each piece is faded on its own, which costs nothing extra.
    ///
    /// The layer is a texture the size of what the group draws (its
    /// children's overflow, shadows and outlines included, cut to the
    /// window), drawn only while the group is partly transparent, and
    /// kept for the next frames. Groups inside a fading group get their
    /// own layer. World-space panels (`UiPanel3D`) fade groups the same way.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{UiLayout, UiTween};
    /// let mut ui = ponko::ui::Ui::default();
    /// let menu = ui.root().layout(UiLayout::fill()).id();
    /// ui.set_fade_as_group(menu, true);
    /// ui.animate(menu, UiTween::opacity(0.0).seconds(0.3));
    /// assert!(ui.fades_as_group(menu));
    /// ```
    pub fn set_fade_as_group(&mut self, id: UiId, on: bool) {
        if self.node(id).is_none() {
            return;
        }
        let at = self.fade_groups.iter().position(|&g| g == id);
        match (on, at) {
            (true, None) => self.fade_groups.push(id),
            (false, Some(at)) => {
                self.fade_groups.swap_remove(at);
            }
            _ => {}
        }
    }

    /// Whether node `id` fades as one image
    /// ([`set_fade_as_group`](Self::set_fade_as_group)); `false` for an id
    /// not in the tree.
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// assert!(!ui.fades_as_group(root));
    /// ```
    pub fn fades_as_group(&self, id: UiId) -> bool {
        self.node(id).is_some() && self.fade_groups.contains(&id)
    }
}
