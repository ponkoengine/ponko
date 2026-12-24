//! Who the keyboard and the mouse are for: a game that is shown in the
//! window, or the editor. It hears of everything before egui does. A click
//! into a picture gives them to its game, one beside it or Shift+Escape
//! takes them back.

use std::sync::Arc;

use eframe::egui::{self, Context, CursorIcon, Event, Key, KeyboardShortcut, LayerId, Modifiers, Pos2, Rect};
use ponko::actions::InputEvent;
use ponko::prelude::{Vec2, vec2};
use ponko::shown::winit;
use ponko::shown::{Placed, Shown};
use ponko::window::Cursor;
use winit::event::{ElementState, MouseButton, TouchPhase, WindowEvent};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{CursorGrabMode, Window};

/// A game's place in the window, as the last frame drew it.
#[derive(Clone)]
pub struct Seat {
    pub player: usize,
    pub shown: Arc<Shown>,
    pub layer: LayerId,
    /// The part of the picture that is seen, in points.
    pub sight: Rect,
    /// What lies over it and is clicked instead.
    pub over: Rect,
    pub placed: Placed,
    /// Whether it takes what the person does.
    pub alive: bool,
}

/// What a press of a button is for.
#[derive(Debug, PartialEq, Eq)]
enum Press {
    Game,
    Pick,
    Editor,
}

pub struct Router {
    ctx: Context,
    window: Option<Arc<Window>>,
    seats: Vec<Seat>,
    /// The player whose game has the keyboard and the mouse.
    focus: Option<usize>,
    /// The one who gets them once it is there.
    next: Option<usize>,
    /// The one who had them when another window came to the front.
    before: Option<usize>,
    /// Whether somebody clicked into that game since: it may catch the mouse.
    clicked: bool,
    /// The pointer, in pixels of the window.
    at: Option<Vec2>,
    inside: bool,
    modifiers: ModifiersState,
    held: Vec<MouseButton>,
    grab: Option<CursorGrabMode>,
    /// The next click picks something of the game.
    pub picks: bool,
    picked: Vec<(usize, Vec2)>,
    /// The shortcuts that are the editor's whoever has the keys.
    pub ours: Vec<KeyboardShortcut>,
    /// The one that takes them back.
    pub leave: Option<KeyboardShortcut>,
}

impl Router {
    pub fn new(ctx: &Context) -> Self {
        Self {
            ctx: ctx.clone(),
            window: None,
            seats: Vec::new(),
            focus: None,
            next: None,
            before: None,
            clicked: false,
            at: None,
            inside: false,
            modifiers: ModifiersState::empty(),
            held: Vec::new(),
            grab: None,
            picks: false,
            picked: Vec::new(),
            ours: Vec::new(),
            leave: None,
        }
    }

    pub fn focus(&self) -> Option<usize> {
        self.focus
    }

    /// The window whose cursor is caught for a game.
    pub fn in_window(&mut self, window: Option<&Arc<Window>>) {
        if self.window.is_none() {
            self.window = window.cloned();
        }
    }

    /// Whether the game would catch the mouse, once somebody clicks into it.
    pub fn waits_for_click(&self) -> bool {
        !self.clicked && self.seat().is_some_and(|seat| seat.shown.wishes().captured)
    }

    /// What was picked since the last call: whose, and where in points.
    pub fn picked(&mut self) -> Vec<(usize, Vec2)> {
        std::mem::take(&mut self.picked)
    }

    /// Gives the keyboard and the mouse to the game of `player`, or to the
    /// editor.
    pub fn give(&mut self, player: Option<usize>) {
        if self.focus != player {
            self.focus = player;
            self.clicked = false;
            self.held.clear();
            self.inside = false;
        }
        self.next = None;
        self.before = None;
        for seat in &self.seats {
            seat.shown.set_focus(Some(seat.player) == player);
        }
        if player.is_some() {
            // Nothing is typed into a text box meanwhile.
            self.ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        self.catch();
        self.ctx.request_repaint();
    }

    /// Gives them to a game that isn't there yet.
    pub fn give_next(&mut self, player: Option<usize>) {
        self.next = player;
    }

    /// The games as they were just drawn.
    pub fn sit(&mut self, seats: Vec<Seat>) {
        for old in &self.seats {
            if !seats.iter().any(|new| Arc::ptr_eq(&new.shown, &old.shown)) {
                old.shown.set_focus(false);
            }
        }
        self.seats = seats;
        let sits = |player: usize| self.seats.iter().any(|s| s.player == player && s.alive);
        if let Some(player) = self.next.filter(|p| sits(*p)) {
            self.give(Some(player));
        } else if self.focus.is_some_and(|p| !sits(p)) {
            self.give(None);
        }
    }

    fn seat(&self) -> Option<&Seat> {
        self.seats.iter().find(|seat| Some(seat.player) == self.focus)
    }

    /// The game whose picture is at a place of the window, with nothing over
    /// it.
    fn seat_at(&self, at: Vec2) -> Option<&Seat> {
        let at = self.point(at);
        let hit = |seat: &&Seat| seat.alive && seat.sight.contains(at) && !seat.over.contains(at);
        let seat = self.seats.iter().find(hit)?;
        (self.ctx.layer_id_at(at) == Some(seat.layer)).then_some(seat)
    }

    fn point(&self, at: Vec2) -> Pos2 {
        let scale = self.ctx.pixels_per_point().max(0.01);
        Pos2::new(at.x / scale, at.y / scale)
    }

    /// Whether the mouse is the game's alone.
    fn caught(&self) -> bool {
        self.clicked && self.seat().is_some_and(|seat| seat.shown.wishes().captured)
    }

    fn press(&mut self, left: bool, alt: bool) -> Press {
        if self.caught() {
            return Press::Game;
        }
        let seat = self.at.and_then(|at| Some((at, self.seat_at(at)?)));
        let Some((at, seat)) = seat else {
            if self.focus.is_some() {
                self.give(None);
            }
            return Press::Editor;
        };
        let player = seat.player;
        if left && (self.picks || alt) {
            let place = (at - seat.placed.corner) / seat.placed.per_point.max(0.001);
            self.picked.push((player, place));
            self.picks = false;
            // What comes next is in the inspector.
            self.give(None);
            return Press::Pick;
        }
        if self.focus != Some(player) {
            self.give(Some(player));
        }
        self.clicked = true;
        self.ctx.request_repaint();
        Press::Game
    }

    /// Whether the editor's own shortcuts have this key.
    fn is_ours(&self, key: Key, modifiers: Modifiers) -> bool {
        let is = |keys: &KeyboardShortcut| keys.logical_key == key && modifiers.matches_exact(keys.modifiers);
        self.ours.iter().any(is)
    }

    /// Whether the key is the editor's although a game has the keys. One of
    /// them takes them back.
    fn keeps(&mut self, key: Key, modifiers: Modifiers) -> bool {
        let leaves = |keys: KeyboardShortcut| keys.logical_key == key && modifiers.matches_exact(keys.modifiers);
        if self.leave.is_some_and(leaves) {
            self.give(None);
            return true;
        }
        // On a Mac no game has keys with Command, except those for text.
        let text = matches!(key, Key::A | Key::C | Key::V | Key::X | Key::Z);
        self.is_ours(key, modifiers) || (cfg!(target_os = "macos") && modifiers.command && !text)
    }

    /// Takes an event of the window. Whether the editor doesn't get it.
    pub fn window_event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::ModifiersChanged(now) => self.modifiers = now.state(),
            WindowEvent::KeyboardInput { event: key, .. } => {
                let Some(seat) = self.seat().cloned() else { return false };
                if key.state == ElementState::Released {
                    // egui may have heard of its press.
                    seat.shown.window_event(event, &seat.placed);
                    return false;
                }
                let named = match key.physical_key {
                    PhysicalKey::Code(code) => egui_key(code),
                    PhysicalKey::Unidentified(_) => None,
                };
                if named.is_some_and(|key| self.keeps(key, egui_modifiers(self.modifiers))) {
                    return self.focus.is_none();
                }
                seat.shown.window_event(event, &seat.placed);
                return true;
            }
            WindowEvent::Ime(_) => {
                let Some(seat) = self.seat() else { return false };
                return seat.shown.window_event(event, &seat.placed);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.at = Some(vec2(position.x as f32, position.y as f32));
                if self.caught() {
                    return true;
                }
                self.moved(|seat| {
                    seat.shown.window_event(event, &seat.placed);
                });
            }
            WindowEvent::CursorLeft { .. } => {
                self.at = None;
                self.moved(|_| {});
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if *state == ElementState::Released {
                    if let Some(i) = self.held.iter().position(|held| held == button) {
                        self.held.swap_remove(i);
                        if let Some(seat) = self.seat() {
                            seat.shown.window_event(event, &seat.placed);
                        }
                    }
                    return false;
                }
                let caught = self.caught();
                match self.press(*button == MouseButton::Left, self.modifiers.alt_key()) {
                    Press::Editor => {}
                    Press::Pick => return true,
                    Press::Game => {
                        self.held.push(*button);
                        self.point_there();
                        if let Some(seat) = self.seat() {
                            seat.shown.window_event(event, &seat.placed);
                        }
                        return caught;
                    }
                }
            }
            WindowEvent::MouseWheel { .. } | WindowEvent::PinchGesture { .. } | WindowEvent::RotationGesture { .. } => {
                if let Some(seat) = self.seat().filter(|_| self.inside || self.caught()) {
                    return seat.shown.window_event(event, &seat.placed);
                }
            }
            WindowEvent::Touch(touch) => {
                let at = vec2(touch.location.x as f32, touch.location.y as f32);
                if touch.phase == TouchPhase::Started {
                    let player = self.seat_at(at).map(|seat| seat.player);
                    if self.focus != player {
                        self.give(player);
                    }
                }
                if let Some(seat) = self.seat() {
                    seat.shown.window_event(event, &seat.placed);
                }
            }
            WindowEvent::Focused(false) => {
                // Whoever comes back finds it as it was, but with a free mouse.
                let before = self.focus.filter(|_| !self.caught());
                if self.focus.is_some() {
                    self.give(None);
                }
                self.before = before;
            }
            WindowEvent::Focused(true) => {
                if let Some(player) = self.before.filter(|_| self.focus.is_none()) {
                    self.give(Some(player));
                }
            }
            _ => {}
        }
        false
    }

    /// Says where the pointer is now by `tell`, or that it is gone, to the
    /// game that has it.
    fn moved(&mut self, tell: impl FnOnce(&Seat)) {
        let inside = self.at.is_some_and(|at| {
            let there = self.seat_at(at).map(|seat| seat.player);
            there.is_some() && there == self.focus
        });
        if let Some(seat) = self.seat() {
            // A drag goes on outside the picture.
            if inside || !self.held.is_empty() {
                tell(seat);
            } else if self.inside {
                seat.shown.pointer_left();
            }
        }
        self.inside = inside;
    }

    /// Tells the game where the pointer is that just came to it.
    fn point_there(&mut self) {
        if let (Some(at), Some(seat)) = (self.at, self.seat()) {
            let place = (at - seat.placed.corner) / seat.placed.per_point.max(0.001);
            seat.shown.input_event(&InputEvent::MouseMove(place));
            self.inside = true;
        }
    }

    /// Takes a movement of the mouse itself. Whether the editor doesn't get
    /// it.
    pub fn mouse_motion(&mut self, by: Vec2) -> bool {
        let caught = self.caught();
        if let Some(seat) = self.seat().filter(|_| caught || self.inside) {
            seat.shown.mouse_motion(by);
        }
        caught
    }

    /// As [`window_event`](Self::window_event), for input that egui made of
    /// it or that was made up (`shot.rs`).
    pub fn egui_event(&mut self, event: &Event, scale: f32) -> bool {
        let pixels = |at: &Pos2| vec2(at.x, at.y) * scale;
        match event {
            Event::PointerMoved(at) => {
                self.at = Some(pixels(at));
                let at = pixels(at);
                self.moved(|seat| {
                    let place = (at - seat.placed.corner) / seat.placed.per_point.max(0.001);
                    seat.shown.input_event(&InputEvent::MouseMove(place));
                });
            }
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            } => {
                self.at = Some(pixels(pos));
                let button = match button {
                    egui::PointerButton::Secondary => ponko::prelude::MouseButton::Right,
                    egui::PointerButton::Middle => ponko::prelude::MouseButton::Middle,
                    _ => ponko::prelude::MouseButton::Left,
                };
                if *pressed {
                    match self.press(button == ponko::prelude::MouseButton::Left, modifiers.alt) {
                        Press::Editor => return false,
                        Press::Pick => return true,
                        Press::Game => self.point_there(),
                    }
                }
                if let Some(seat) = self.seat() {
                    seat.shown.input_event(&InputEvent::Mouse(button, *pressed));
                }
            }
            Event::Key {
                key,
                pressed,
                modifiers,
                ..
            } => {
                let Some(seat) = self.seat().cloned() else { return false };
                if *pressed && self.keeps(*key, *modifiers) {
                    return self.focus.is_none();
                }
                // Letters are called the same.
                let name = serde_json::Value::from(key.name());
                if let Ok(key) = serde_json::from_value::<ponko::prelude::Key>(name) {
                    seat.shown.input_event(&InputEvent::Key(key, *pressed));
                }
                return true;
            }
            Event::Text(text) => {
                let Some(seat) = self.seat() else { return false };
                seat.shown.text(text);
                return true;
            }
            _ => {}
        }
        false
    }

    /// Catches the mouse for the game that wants it, or lets go of it.
    fn catch(&mut self) {
        let wishes = self.seat().filter(|_| self.clicked).map(|seat| seat.shown.wishes());
        let grab = match &wishes {
            Some(wishes) if wishes.captured => CursorGrabMode::Locked,
            Some(wishes) if wishes.confined => CursorGrabMode::Confined,
            _ => CursorGrabMode::None,
        };
        if self.grab == Some(grab) || (self.grab.is_none() && grab == CursorGrabMode::None) {
            return;
        }
        self.grab = Some(grab);
        let Some(window) = &self.window else { return };
        // Not every system can do both; where it can do neither, the mouse
        // stays free and the game still hears how it moves.
        let done = window.set_cursor_grab(grab);
        if done.is_err() && grab == CursorGrabMode::Locked {
            let _ = window.set_cursor_grab(CursorGrabMode::Confined);
        }
    }

    /// Has the window's cursor and its input method be as the game wants
    /// them, where it has the mouse and the keys.
    pub fn dress(&mut self, ctx: &Context) {
        self.catch();
        let caught = self.caught();
        let under = self.at.and_then(|at| self.seat_at(at));
        if self.picks && under.is_some() {
            ctx.set_cursor_icon(CursorIcon::Crosshair);
        } else if let Some(seat) = self
            .seat()
            .filter(|seat| caught || under.is_some_and(|under| under.player == seat.player))
        {
            let wishes = seat.shown.wishes();
            let hidden = caught || wishes.cursor_hidden;
            ctx.set_cursor_icon(if hidden { CursorIcon::None } else { icon(&wishes.cursor) });
        }
        let Some(seat) = self.seat() else { return };
        if let Some(at) = seat.shown.wishes().text {
            let scale = seat.placed.per_point / ctx.pixels_per_point().max(0.01);
            let corner = self.point(seat.placed.corner);
            let place = |p: Vec2| corner + egui::vec2(p.x, p.y) * scale;
            let rect = Rect::from_min_max(place(at.min), place(at.max));
            ctx.output_mut(|out| {
                out.ime = Some(egui::output::IMEOutput {
                    purpose: egui::IMEPurpose::Normal,
                    rect,
                    cursor_rect: rect,
                    should_interrupt_composition: false,
                });
            });
        }
    }
}

fn egui_modifiers(now: ModifiersState) -> Modifiers {
    let mac = cfg!(target_os = "macos");
    Modifiers {
        alt: now.alt_key(),
        ctrl: now.control_key(),
        shift: now.shift_key(),
        mac_cmd: mac && now.super_key(),
        command: if mac { now.super_key() } else { now.control_key() },
    }
}

/// The key as egui calls it.
fn egui_key(code: KeyCode) -> Option<Key> {
    let name = format!("{code:?}");
    let name = name
        .strip_prefix("Key")
        .or_else(|| name.strip_prefix("Digit"))
        .unwrap_or(&name);
    Key::from_name(name)
}

fn icon(cursor: &Cursor) -> CursorIcon {
    use ponko::window::CursorIcon as Of;
    let Cursor::System(icon) = cursor else {
        // One of the game's own pictures: the plain one stands for it.
        return CursorIcon::Default;
    };
    match icon {
        Of::ContextMenu => CursorIcon::ContextMenu,
        Of::Help => CursorIcon::Help,
        Of::Pointer => CursorIcon::PointingHand,
        Of::Progress => CursorIcon::Progress,
        Of::Wait => CursorIcon::Wait,
        Of::Cell => CursorIcon::Cell,
        Of::Crosshair => CursorIcon::Crosshair,
        Of::Text => CursorIcon::Text,
        Of::VerticalText => CursorIcon::VerticalText,
        Of::Alias => CursorIcon::Alias,
        Of::Copy => CursorIcon::Copy,
        Of::Move => CursorIcon::Move,
        Of::NoDrop => CursorIcon::NoDrop,
        Of::NotAllowed => CursorIcon::NotAllowed,
        Of::Grab => CursorIcon::Grab,
        Of::Grabbing => CursorIcon::Grabbing,
        Of::EResize => CursorIcon::ResizeEast,
        Of::NResize => CursorIcon::ResizeNorth,
        Of::NeResize => CursorIcon::ResizeNorthEast,
        Of::NwResize => CursorIcon::ResizeNorthWest,
        Of::SResize => CursorIcon::ResizeSouth,
        Of::SeResize => CursorIcon::ResizeSouthEast,
        Of::SwResize => CursorIcon::ResizeSouthWest,
        Of::WResize => CursorIcon::ResizeWest,
        Of::EwResize => CursorIcon::ResizeHorizontal,
        Of::NsResize => CursorIcon::ResizeVertical,
        Of::NeswResize => CursorIcon::ResizeNeSw,
        Of::NwseResize => CursorIcon::ResizeNwSe,
        Of::ColResize => CursorIcon::ResizeColumn,
        Of::RowResize => CursorIcon::ResizeRow,
        Of::AllScroll => CursorIcon::AllScroll,
        Of::ZoomIn => CursorIcon::ZoomIn,
        Of::ZoomOut => CursorIcon::ZoomOut,
        _ => CursorIcon::Default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_the_games_except_the_editors_own() {
        let mut router = Router::new(&Context::default());
        router.ours = vec![KeyboardShortcut::new(Modifiers::NONE, Key::F8)];
        router.leave = Some(KeyboardShortcut::new(Modifiers::SHIFT, Key::Escape));
        router.focus = Some(0);
        assert!(!router.keeps(Key::W, Modifiers::NONE));
        assert!(!router.keeps(Key::Escape, Modifiers::NONE), "a game's own menu");
        assert!(!router.keeps(Key::F8, Modifiers::SHIFT));
        assert!(router.keeps(Key::F8, Modifiers::NONE) && router.focus.is_some());
        assert!(router.keeps(Key::Escape, Modifiers::SHIFT));
        assert_eq!(router.focus, None, "that one takes them back");
    }

    #[test]
    fn keys_have_the_same_name_as_in_a_shortcut() {
        assert_eq!(egui_key(KeyCode::F8), Some(Key::F8));
        assert_eq!(egui_key(KeyCode::KeyP), Some(Key::P));
        assert_eq!(egui_key(KeyCode::Digit3), Some(Key::Num3));
        assert_eq!(egui_key(KeyCode::Escape), Some(Key::Escape));
    }
}
