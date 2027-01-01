//! The events of a [`Ui`], read as `ctx.events` are: every system has its
//! own place in them, so a menu and a HUD both see a click, and old ones
//! expire by the same rule.

use std::collections::VecDeque;

use super::{Ui, UiEvent, UiId, UiWidget};

/// The most events a UI keeps: a paused simulation, for which they wait,
/// doesn't pile them up.
const MOST: usize = 1024;

struct Kept {
    /// `None` once its node was removed or the engine used it itself.
    event: Option<UiEvent>,
    frame: u64,
    tick: u64,
    /// The items of the list rows its node is in, once looked for: rows show
    /// others later.
    rows: Option<Vec<usize>>,
    /// The list rows a dropped item came from and went to.
    drop: Option<RowDrop>,
}

/// From which row of which list to which, of a [`UiEvent::Dropped`].
type RowDrop = [(UiId, usize); 2];

/// How far one reader has read.
#[derive(Clone, Copy)]
struct Reader {
    /// A system's id; 0 outside systems.
    id: u32,
    /// The next event [`Ui::events`] gives it.
    next: u64,
    /// The run the two below belong to.
    run: u64,
    /// [`Ui::clicked`] and [`Ui::action`] look at the events from here
    /// (what came since the reader's last run) ..
    from: u64,
    /// .. up to here.
    to: u64,
}

/// The queue of a [`Ui`].
#[derive(Default)]
#[doc(hidden)]
pub struct UiEvents {
    items: VecDeque<Kept>,
    /// The number of the oldest kept event.
    base: u64,
    /// The number of the first event of this frame's pass: the widgets'
    /// parts turn only what they sent just now into events of their own.
    fresh: u64,
    readers: Vec<Reader>,
    /// Frames this UI has seen.
    frame: u64,
    /// The simulation's tick and how many ticks an event is kept, from the
    /// engine. Without one, only frames count.
    pub clock: Option<(u64, u64)>,
}

impl UiEvents {
    fn end(&self) -> u64 {
        self.base + self.items.len() as u64
    }

    pub fn push(&mut self, event: UiEvent) {
        if self.items.len() == MOST {
            self.items.pop_front();
            self.base += 1;
        }
        self.items.push_back(Kept {
            event: Some(event),
            frame: self.frame,
            tick: self.clock.map_or(0, |c| c.0),
            rows: None,
            drop: None,
        });
    }

    /// An item was dropped on `target`, from one list row to another if it
    /// was in one.
    pub fn push_drop(&mut self, item: UiId, target: UiId, rows: Option<RowDrop>) {
        self.push(UiEvent::Dropped(item, target));
        if let Some(kept) = self.items.back_mut() {
            kept.drop = rows;
        }
    }

    /// The rows of the first drop from list `from` to list `to` since the
    /// reader's last run.
    pub fn row_drop(&mut self, from: UiId, to: UiId) -> Option<(usize, usize)> {
        let r = *self.reader();
        let place = |at: u64| (at.max(self.base) - self.base) as usize;
        let (first, end) = (place(r.from), place(r.to).max(place(r.from)));
        self.items.range(first..end).find_map(|kept| {
            let [a, b] = kept.event.and(kept.drop)?;
            (a.0 == from && b.0 == to).then_some((a.1, b.1))
        })
    }

    /// A new frame, or a second pass of the same one: drops what expired.
    pub fn begin(&mut self, again: bool) {
        self.fresh = self.end();
        if again {
            return;
        }
        self.frame += 1;
        // As `ctx.events`: gone when both a whole frame and the ticks that
        // the slowest system needs have passed.
        while let Some(old) = self.items.front()
            && old.frame + 1 < self.frame
            && self.clock.is_none_or(|(tick, keep)| old.tick + keep < tick)
        {
            self.items.pop_front();
            self.base += 1;
        }
    }

    /// Goes over what this pass sent: `f` gives what to keep.
    pub fn rewrite(&mut self, mut f: impl FnMut(UiEvent) -> Option<UiEvent>) {
        let from = self.fresh.saturating_sub(self.base) as usize;
        for kept in self.items.iter_mut().skip(from) {
            kept.event = kept.event.and_then(&mut f);
        }
    }

    /// How many events this pass sent so far, and one of them.
    pub fn sent_now(&self) -> usize {
        (self.end() - self.fresh.max(self.base)) as usize
    }
    pub fn now(&self, index: usize) -> Option<UiEvent> {
        let from = (self.fresh.max(self.base) - self.base) as usize;
        self.items.get(from + index)?.event
    }
    pub fn replace(&mut self, index: usize, event: UiEvent) {
        let from = (self.fresh.max(self.base) - self.base) as usize;
        if let Some(kept) = self.items.get_mut(from + index) {
            kept.event = Some(event);
        }
    }

    /// Takes out the oldest event `f` wants: nobody else reads it.
    pub fn take(&mut self, f: impl Fn(UiEvent) -> bool) -> Option<UiEvent> {
        self.items.iter_mut().find(|k| k.event.is_some_and(&f))?.event.take()
    }

    /// Whether an event that is still kept is about a node `f` picks.
    pub fn any_about(&self, f: impl Fn(UiId) -> bool) -> bool {
        self.items.iter().any(|k| k.event.is_some_and(|e| f(e.node())))
    }

    /// Takes back the events of a node that is gone.
    pub fn forget(&mut self, id: UiId) {
        for kept in &mut self.items {
            if kept.event.is_some_and(|e| e.is_about(id)) {
                kept.event = None;
            }
        }
    }

    /// The place of whoever asks: a system, or the code outside them.
    fn reader(&mut self) -> &mut Reader {
        let (id, run) = match ponko_base::running::now() {
            (0, _) => (0, self.frame),
            system => system,
        };
        let (base, end) = (self.base, self.end());
        let i = match self.readers.iter().position(|r| r.id == id) {
            Some(i) => i,
            None => {
                self.readers.push(Reader {
                    id,
                    next: base,
                    run,
                    from: base,
                    to: end,
                });
                self.readers.len() - 1
            }
        };
        let r = &mut self.readers[i];
        if r.run != run {
            r.run = run;
            r.from = r.to;
        }
        r.to = end;
        r
    }

    fn next(&mut self) -> Option<UiEvent> {
        let (base, end) = (self.base, self.end());
        let mut at = self.reader().next.max(base);
        let mut found = None;
        while at < end && found.is_none() {
            found = self.items[(at - base) as usize].event;
            at += 1;
        }
        self.reader().next = at;
        found
    }

    /// Whether `matches` one of the events since the reader's last run.
    fn since_last_run(&mut self, matches: impl FnMut(UiEvent) -> bool) -> bool {
        self.find_since_last_run(matches).is_some()
    }

    /// The rows of the first such event, if there is one.
    fn find_since_last_run(&mut self, mut matches: impl FnMut(UiEvent) -> bool) -> Option<&[usize]> {
        let r = *self.reader();
        let from = r.from.max(self.base) - self.base;
        let to = r.to.max(self.base) - self.base;
        self.items
            .range(from as usize..(to as usize).max(from as usize))
            .find(|k| k.event.is_some_and(&mut matches))
            .map(|k| k.rows.as_deref().unwrap_or_default())
    }

    /// Notes for each new event in which rows it was.
    pub fn note_rows(&mut self, rows_of: impl Fn(UiId) -> Vec<usize>) {
        for kept in self.items.iter_mut().rev() {
            if kept.rows.is_some() {
                break;
            }
            kept.rows = Some(kept.event.map_or_else(Vec::new, |e| rows_of(e.node())));
        }
    }
}

impl UiEvent {
    /// The nodes it names.
    fn is_about(self, id: UiId) -> bool {
        match self {
            UiEvent::Dropped(item, target) => item == id || target == id,
            other => other.node() == id,
        }
    }
    /// The node it happened to; of a drop, the item.
    /// ```
    /// use ponko::ui::{Ui, UiEvent};
    /// let mut ui = Ui::default();
    /// let root = ui.root().id();
    /// assert_eq!(UiEvent::Clicked(root).node(), root);
    /// ```
    #[must_use]
    pub fn node(self) -> UiId {
        match self {
            UiEvent::Clicked(n)
            | UiEvent::Changed(n)
            | UiEvent::Submitted(n)
            | UiEvent::ScreenPopped(n)
            | UiEvent::LinkClicked(n, _)
            | UiEvent::Chosen(n, _)
            | UiEvent::RowsShown(n)
            | UiEvent::AnimationDone(n)
            | UiEvent::Turned(n)
            | UiEvent::Closed(n)
            | UiEvent::ColorChanged(n)
            | UiEvent::ColorCommitted(n)
            | UiEvent::Dropped(n, _)
            | UiEvent::Sorted { table: n, .. } => n,
        }
    }
}

impl Ui {
    /// The events this system hasn't read yet, oldest first. Each system
    /// has its own place, as with `ctx.events.read`: a menu and a HUD that
    /// both read see the same click. An event is kept for two frames, and
    /// as long as the slowest simulation system needs to see it; those of a
    /// node that is removed go with it. Events left unread (stopping the
    /// loop early) are there at the next call. To change the tree while
    /// reading, take them one at a time with
    /// [`next_event`](Self::next_event).
    ///
    /// For a screen that reacts to clicks only, [`clicked`](Self::clicked)
    /// and [`action`](Self::action) are shorter.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::UiEvent;
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().layout(ponko::ui::UiLayout::fill()).id();
    /// let ok = ui.button(root, "OK").layout(ponko::ui::UiLayout::fixed(100.0, 40.0)).id();
    /// ui.push_modeless(root);
    /// let at = |pressed, held, released| ponko::ui::UiInput {
    ///     pointer: vec2(50.0, 20.0),
    ///     pressed,
    ///     held,
    ///     released,
    ///     ..Default::default()
    /// };
    /// ui.frame(vec2(800.0, 600.0), &at(true, true, false));
    /// ui.frame(vec2(800.0, 600.0), &at(false, false, true));
    /// let clicked = ui.events().filter_map(UiEvent::clicked).last();
    /// assert_eq!(clicked, Some(ok));
    /// assert_eq!(ui.events().count(), 0);
    /// ```
    pub fn events(&mut self) -> impl Iterator<Item = UiEvent> + '_ {
        std::iter::from_fn(move || self.events.next())
    }

    /// The oldest event this system hasn't read, or `None` when it has read
    /// them all: what [`events`](Self::events) gives one at a time, for a
    /// loop whose body changes the tree
    /// (`while let Some(e) = ui.next_event() { ... }`).
    /// ```
    /// use ponko::prelude::*;
    /// assert_eq!(ponko::ui::Ui::default().next_event(), None);
    /// ```
    pub fn next_event(&mut self) -> Option<UiEvent> {
        self.events.next()
    }

    /// Whether button `id` was pressed since this system last ran: by
    /// mouse, finger, key or gamepad. Every system sees it, and asking
    /// doesn't take it from [`events`](Self::events).
    /// ```
    /// use ponko::prelude::*;
    /// # fn menu(ctx: &mut Ctx, play: ponko::ui::UiId, quit: ponko::ui::UiId) {
    /// if ctx.ui.clicked(play) {
    ///     // start the game
    /// }
    /// if ctx.ui.clicked(quit) {
    ///     ctx.quit();
    /// }
    /// # }
    /// ```
    pub fn clicked(&mut self, id: UiId) -> bool {
        self.events.since_last_run(|e| e == UiEvent::Clicked(id))
    }

    /// Whether the player used something with the action `name` in `screen`
    /// since this system last ran: pressed a button, switched a toggle,
    /// moved a slider, chose an option, or pressed Enter in a text field.
    /// The action is a word of yours, given with
    /// [`UiBuilder::action`](super::UiBuilder::action) or in a UI file, so
    /// a menu needs no ids: any button with it will do. `screen` is the
    /// screen's root, or any node around the button.
    ///
    /// Every system sees it, and asking doesn't take it from
    /// [`events`](Self::events).
    ///
    /// A debug build warns once of a name that nothing in the screen has,
    /// if something there is called nearly the same.
    /// ```
    /// use ponko::prelude::*;
    /// use ponko::ui::{Ui, UiInput, UiLayout};
    /// let mut ui = Ui::default();
    /// let shop = ui.root().layout(UiLayout::fill()).id();
    /// ui.button(shop, "Buy").action("buy").focused();
    /// ui.push_modeless(shop);
    /// ui.frame(vec2(320.0, 240.0), &UiInput { confirm: true, ..Default::default() });
    /// assert!(ui.action(shop, "buy"));
    /// assert!(!ui.action(shop, "sell"));
    /// ```
    pub fn action(&mut self, screen: UiId, name: &str) -> bool {
        self.used_action(screen, name, |_| ()).is_some()
    }

    /// Whether the action was used; `rows` gets the list rows it was in, the
    /// outer list's first.
    pub(super) fn used_action<R>(&mut self, screen: UiId, name: &str, rows: impl FnOnce(&[usize]) -> R) -> Option<R> {
        // The queue is lent out so that the nodes can be looked at.
        let mut events = std::mem::take(&mut self.events);
        let found = events.find_since_last_run(|e| {
            let id = e.node();
            self.node(id).is_some_and(|n| {
                n.action.as_deref() == Some(name)
                    && match e {
                        UiEvent::Clicked(_) | UiEvent::Submitted(_) => true,
                        UiEvent::Changed(_) => n.widget != UiWidget::TextInput,
                        UiEvent::ColorCommitted(_) => true,
                        _ => false,
                    }
            }) && self.is_inside(id, screen)
        });
        let found = found.map(rows);
        self.events = events;
        if cfg!(debug_assertions) && found.is_none() {
            self.asked_actions.ask(name, screen);
        }
        found
    }

    /// Warns of the actions the game asks for that nothing in their screen
    /// has. A button can be missing on purpose ("Continue" without a saved
    /// game), so only a name that is nearly right counts as a mistake.
    pub(super) fn check_asked_actions(&mut self) {
        let mut asked = std::mem::take(&mut self.asked_actions);
        asked.end_frame(|name, &screen| {
            let (mut known, mut todo) = (Vec::new(), vec![screen]);
            while let Some(id) = todo.pop() {
                known.extend(self.action_of(id));
                todo.extend(self.children(id));
            }
            // What is this short is near everything.
            if known.contains(&name) || name.chars().count() < 3 {
                return;
            }
            let near = crate::suggest::did_you_mean(name, &known);
            if !near.is_empty() {
                ponko_base::say!(
                    Warn,
                    "the game asks a screen for the action {name:?}, but nothing in it has that{near}"
                );
            }
        });
        self.asked_actions = asked;
    }

    /// Notes in which list rows the new events happened, before the rows
    /// show other items.
    pub(super) fn note_event_rows(&mut self) {
        let mut events = std::mem::take(&mut self.events);
        events.note_rows(|id| self.rows_around(id));
        self.events = events;
    }

    /// Gives a node an action, the word [`action`](Self::action) asks for;
    /// an empty one takes it away.
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// let quit = ui.button(root, "Quit").id();
    /// ui.set_action(quit, "quit");
    /// assert_eq!(ui.action_of(quit), Some("quit"));
    /// ```
    pub fn set_action(&mut self, id: UiId, name: &str) {
        if let Some(n) = self.node_mut(id)
            && n.action.as_deref().unwrap_or_default() != name
        {
            n.action = (!name.is_empty()).then(|| name.into());
        }
    }

    /// The action [`set_action`](Self::set_action) gave a node.
    /// ```
    /// let mut ui = ponko::ui::Ui::default();
    /// let root = ui.root().id();
    /// assert_eq!(ui.action_of(root), None);
    /// ```
    #[must_use]
    pub fn action_of(&self, id: UiId) -> Option<&str> {
        self.node(id)?.action.as_deref()
    }
}
