//! Screens that belong to one player of a shared screen:
//! [`Ui::set_screen_player`].

use super::{Ui, UiId};

/// Whose screen it is.
impl Ui {
    /// Opens the screen `root` for one player (from 0) of a shared screen:
    /// while it is on top, only [their device](crate::input::Input::assign_player)
    /// moves the focus and presses its buttons, so nobody else closes their
    /// inventory. With the left half of a keyboard that is W, A, S, D and
    /// the space bar. `None` makes it everybody's again, and so does a player
    /// without a device. Say it before or after pushing the screen.
    /// ```
    /// # use ponko::prelude::*;
    /// # fn f(ctx: &mut Ctx, inventory: ponko::ui::UiId) {
    /// ctx.ui.set_screen_player(inventory, 1);
    /// ctx.ui.push_modal(inventory);
    /// # }
    /// ```
    pub fn set_screen_player(&mut self, root: UiId, player: impl Into<Option<usize>>) {
        let mut players = std::mem::take(&mut self.screen_players);
        players.retain(|&(screen, _)| screen != root && self.node(screen).is_some());
        players.extend(player.into().map(|player| (root, player)));
        self.screen_players = players;
        // The actions in its texts are that player's.
        self.rich_assets.revision += 1;
    }

    /// The player the screen `root` is for ([`set_screen_player`](Self::set_screen_player)).
    /// ```
    /// use ponko::prelude::*;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.add(ponko::ui::UiWidget::Panel, ponko::ui::UiLayout::auto());
    /// ui.set_screen_player(root, 1);
    /// assert_eq!(ui.screen_player(root), Some(1));
    /// ```
    pub fn screen_player(&self, root: UiId) -> Option<usize> {
        let mut screens = self.screen_players.iter();
        screens.find(|&&(screen, _)| screen == root).map(|&(_, player)| player)
    }
}
