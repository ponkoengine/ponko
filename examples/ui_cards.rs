//! A hand of cards: it fans out, the card under the pointer or with the focus
//! of a controller lifts, and one that is dragged onto the table lies there,
//! turns over and flies to the pile while the others close the gap.
//!
//!   `cargo run --example ui_cards`
//!
//! The table is a menu file, `assets/cards/table.json`; the cards are cut out
//! of one picture. With the keys or a controller: left and right choose a
//! card, Enter or the bottom button picks it up and puts it down on the
//! table.

use ponko::prelude::*;
use ponko::ui::{ScreenMode, UiDevice, UiEvent, UiImage, UiPin, UiTween, fan};

const NAMES: [&str; 8] = ["", "Turnip", "Moon", "Tide", "Ember", "Toadstool", "Clownfish", "Comet"];
const BACK: u32 = 0;
const SIZE: Vec2 = vec2(120.0, 168.0);

struct Cards {
    sheet: SpriteSheet,
    screen: UiId,
    deck: UiId,
    hand: UiId,
    table: UiId,
    pile: UiId,
    /// The cards in the hand from left to right.
    held: Vec<UiId>,
    lifted: Option<UiId>,
    /// The cards on the table, and how long they still lie there.
    lying: Vec<(UiId, f32)>,
    /// The pictures of the cards that are still to be dealt.
    to_deal: Vec<u32>,
    wait: f32,
}

fn setup(ctx: &mut Ctx) {
    let sheet = SpriteSheet::new(ctx.gfx.load_texture("cards/cards.png"), 240, 336);
    let ui = &mut ctx.ui;
    let screen = ui.open("cards/table.json", ScreenMode::Modeless);
    let node = |name: &str| ui.find(name).expect("the menu file has it");
    ctx.world.insert_resource(Cards {
        sheet,
        screen,
        deck: node("deck"),
        hand: node("hand"),
        table: node("table"),
        pile: node("pile"),
        held: Vec::new(),
        lifted: None,
        lying: Vec::new(),
        to_deal: (1..8).rev().collect(),
        wait: 0.4,
    });
}

// ANCHOR: deal
impl Cards {
    /// A new card flies from the deck to the hand and turns over.
    fn deal(&mut self, ui: &mut Ui, picture: u32) {
        let card = ui
            .image(self.deck, self.sheet.image(BACK))
            .radius(9.0)
            .draggable()
            .accessible_name(NAMES[picture as usize])
            .id();
        let front = self.sheet.image(picture);
        ui.fly_to(card, self.hand, 0.4);
        ui.flip(card, 0.4, move |ui, card| {
            show(ui, card, front, NAMES[picture as usize])
        });
        self.held.push(card);
        self.arrange(ui);
    }

    /// Fans the hand out. The cards glide to their new places by themselves:
    /// the hand has `glides`.
    fn arrange(&self, ui: &mut Ui) {
        for (&card, (at, turn)) in self.held.iter().zip(fan(self.held.len(), 0.075, 1150.0)) {
            let place = UiLayout::fixed(SIZE.x, SIZE.y).pin(UiPin::Top).offset(at.x, at.y);
            ui.set_layout(card, place);
            ui.set_rotation(card, turn);
        }
    }
}

/// The front of a card: its picture, and its name on it.
fn show(ui: &mut Ui, card: UiId, front: UiImage, name: &str) {
    ui.set_image(card, front);
    ui.label(card, name)
        .size(16.0)
        .color(Color::hex(0x2b2438))
        .align(ponko::text::TextAlign::Center)
        .layout(UiLayout::auto().pin(UiPin::Bottom).offset(0.0, -9.0));
}
// ANCHOR_END: deal

// ANCHOR: lift
impl Cards {
    /// Lifts the card under the pointer, or the one that has the focus, over
    /// the others.
    fn lift(&mut self, ui: &mut Ui) {
        let in_hand = |card: &UiId| self.held.contains(card);
        let under = ui.hovered().filter(|_| ui.device() == UiDevice::Pointer);
        let chosen = ui.dragging().or(under.filter(in_hand)).or(ui.focus());
        let chosen = chosen.filter(in_hand);
        if chosen == self.lifted {
            return;
        }
        if let Some(card) = self.lifted.filter(|card| self.held.contains(card)) {
            ui.animate(card, UiTween::offset(Vec2::ZERO).seconds(0.15));
            ui.animate(card, UiTween::scale(1.0).seconds(0.15));
        }
        // The last child is drawn over the others.
        for &card in self.held.iter().chain(&chosen) {
            ui.set_parent(card, self.hand);
        }
        if let Some(card) = chosen {
            let up = Vec2::from_angle(ui.rotation(card)).rotate(vec2(0.0, -26.0));
            ui.animate(card, UiTween::offset(up).seconds(0.15));
            ui.animate(card, UiTween::scale(1.12).seconds(0.15));
        }
        self.lifted = chosen;
    }
}
// ANCHOR_END: lift

// ANCHOR: play
impl Cards {
    /// The card goes from the hand to the table.
    fn play(&mut self, ui: &mut Ui, card: UiId) {
        let Some(at) = self.held.iter().position(|held| *held == card) else {
            return;
        };
        self.held.remove(at);
        ui.set_draggable(card, false);
        ui.fly_to(card, self.table, 0.25);
        ui.set_layout(card, UiLayout::fixed(SIZE.x, SIZE.y));
        ui.set_rotation(card, 0.0);
        ui.animate(card, UiTween::offset(Vec2::ZERO).seconds(0.2));
        ui.animate(card, UiTween::scale(1.0).seconds(0.2));
        self.lying.push((card, 1.3));
        self.arrange(ui);
        // A press left the focus on the card. With the keys it was on the
        // table: on to the next card.
        let by_keys = ui.focus() != Some(card);
        ui.clear_focus();
        if let Some(&next) = self.held.get(at).or(self.held.last()).filter(|_| by_keys) {
            ui.set_focus(next);
        }
    }

    /// From the table to the pile, face down.
    fn clear(&mut self, ui: &mut Ui, card: UiId, tilt: f32) {
        let back = self.sheet.image(BACK);
        ui.flip(card, 0.4, move |ui, card| {
            ui.set_image(card, back);
            for name in ui.children(card).to_vec() {
                ui.remove(name);
            }
        });
        ui.fly_to(card, self.pile, 0.5);
        ui.set_layout(card, UiLayout::fixed(SIZE.x, SIZE.y).pin(UiPin::Center));
        ui.set_rotation(card, tilt);
    }
}
// ANCHOR_END: play

fn cards(ctx: &mut Ctx) {
    let dt = ctx.time.dt();
    // The table is made for a window of 1000 by 600: a phone shows it smaller.
    let window = ctx.window_size();
    ctx.ui.set_scale((window.x / 1000.0).min(window.y / 600.0));
    let (ui, cards) = (&mut ctx.ui, ctx.world.resource_mut::<Cards>());
    let events: Vec<UiEvent> = ui.events().collect();
    for event in events {
        match event {
            UiEvent::Dropped(card, target) if target == cards.table => cards.play(ui, card),
            _ => {}
        }
    }
    cards.wait -= dt;
    if cards.wait <= 0.0
        && let Some(picture) = cards.to_deal.pop()
    {
        cards.deal(ui, picture);
        cards.wait = 0.13;
    }
    for (_, left) in &mut cards.lying {
        *left -= dt;
    }
    while let Some(at) = cards.lying.iter().position(|(_, left)| *left <= 0.0) {
        let (card, _) = cards.lying.remove(at);
        // Never quite straight on the one below.
        let tilt = [0.06, -0.09, 0.02, 0.11, -0.04][ui.children(cards.pile).len() % 5];
        cards.clear(ui, card, tilt);
    }
    cards.lift(ui);

    let over = cards.held.is_empty() && cards.to_deal.is_empty() && cards.lying.is_empty();
    if ui.action(cards.screen, "deal") {
        for card in ui.children(cards.pile).to_vec() {
            ui.remove(card);
        }
        cards.to_deal = (1..8).rev().collect();
    }
    ui.set(cards.screen, "over", over);
    let say = match (cards.lifted, over) {
        (_, true) => "That was the last one".to_string(),
        (Some(card), _) => {
            let name = ui.accessible_name(card).unwrap_or_default();
            match ui.dragging().is_some() {
                true => format!("Put {name} on the table"),
                false => format!("Play {name}?"),
            }
        }
        _ if ui.device() == UiDevice::Controller => "Choose a card".to_string(),
        _ => "Drag a card onto the table".to_string(),
    };
    ui.set(cards.screen, "say", say);
}

fn main() {
    Game::new("Cards", 1000, 600).system(cards).setup(setup).run();
}
