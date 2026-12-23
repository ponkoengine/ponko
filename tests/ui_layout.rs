//! Layout words, corners, turned text and text fields: what menus, shops
//! and maps are laid out from, without the layout library's own types.

use ponko::prelude::*;
use ponko::ui::{Ui, UiAlign, UiCorners, UiEvent, UiInput, UiLayout, UiPin, UiSpread};

const VIEW: Vec2 = Vec2::new(800.0, 600.0);

fn rect(ui: &Ui, id: ponko::ui::UiId) -> [f32; 4] {
    let r = ui.rect(id).unwrap();
    [r.min.x, r.min.y, r.max.x, r.max.y].map(|v| (v * 10.0).round() / 10.0)
}

fn at(x: f32, y: f32) -> UiInput {
    UiInput {
        pointer: vec2(x, y),
        ..Default::default()
    }
}

/// A menu: pinned to the middle, as wide as it is told, as high as its rows.
#[test]
fn a_menu_is_pinned_to_the_middle_and_sizes_itself() {
    let mut ui = Ui::default();
    let screen = ui.root().layout(UiLayout::fill()).id();
    let menu = ui
        .panel(screen)
        .layout(
            UiLayout::auto()
                .vertical()
                .padding(20.0)
                .gap(10.0)
                .width(300.0)
                .pin(UiPin::Center),
        )
        .id();
    let play = ui.button(menu, "Play").layout(UiLayout::auto().height(40.0)).id();
    ui.button(menu, "Quit").layout(UiLayout::auto().height(40.0));
    let version = ui
        .label(screen, "1.0")
        .layout(UiLayout::fixed(60.0, 20.0).pin(UiPin::BottomRight).offset(-8.0, -8.0))
        .id();
    ui.push_modeless(screen);
    ui.layout(VIEW);
    assert_eq!(rect(&ui, menu), [250.0, 235.0, 550.0, 365.0]);
    assert_eq!(rect(&ui, play), [270.0, 255.0, 530.0, 295.0]);
    assert_eq!(rect(&ui, version), [732.0, 572.0, 792.0, 592.0]);
    // It stays there in another window.
    ui.layout(vec2(400.0, 300.0));
    assert_eq!(rect(&ui, menu), [50.0, 85.0, 350.0, 215.0]);
    assert_eq!(rect(&ui, version), [332.0, 272.0, 392.0, 292.0]);
}

/// A shop: a header with its title and the coins at the two ends, a grid of
/// cards that share the width, a detail pane beside it.
#[test]
fn a_shop_shares_its_width_between_cards_and_a_pane() {
    let mut ui = Ui::default();
    let shop = ui
        .root()
        .layout(UiLayout::fill().vertical().padding(20.0).gap(10.0))
        .id();
    let header = ui
        .panel(shop)
        .layout(
            UiLayout::auto()
                .horizontal()
                .spread(UiSpread::Between)
                .align(UiAlign::Center),
        )
        .id();
    let title = ui.label(header, "Shop").layout(UiLayout::fixed(100.0, 40.0)).id();
    let coins = ui.label(header, "120").layout(UiLayout::fixed(50.0, 20.0)).id();
    let body = ui
        .panel(shop)
        .layout(UiLayout::columns_of([3.0, 1.0]).gap(20.0).grow(1.0))
        .id();
    let goods = ui.panel(body).layout(UiLayout::columns(3).gaps(10.0, 10.0)).id();
    let cards: Vec<_> = (0..4)
        .map(|_| ui.button(goods, "").layout(UiLayout::auto().height(100.0)).id())
        .collect();
    let detail = ui.panel(body).id();
    ui.push_modeless(shop);
    ui.layout(VIEW);
    assert_eq!(rect(&ui, title), [20.0, 20.0, 120.0, 60.0]);
    assert_eq!(
        rect(&ui, coins),
        [730.0, 30.0, 780.0, 50.0],
        "at the other end, in the middle"
    );
    let (goods, detail) = (rect(&ui, goods), rect(&ui, detail));
    assert_eq!((goods[0], goods[2], detail[0], detail[2]), (20.0, 575.0, 595.0, 780.0));
    let first = rect(&ui, cards[0]);
    assert_eq!(
        first[2] - first[0],
        178.0,
        "a third of 555 without two gaps, in whole pixels"
    );
    let fourth = rect(&ui, cards[3]);
    assert_eq!((fourth[0], fourth[1]), (first[0], first[3] + 10.0), "the next row");
}

/// A map: a picture that keeps its shape, places pinned on it, names along
/// the roads.
#[test]
fn a_map_keeps_its_shape_and_its_places() {
    let mut ui = Ui::default();
    let screen = ui.root().layout(UiLayout::fill()).id();
    let map = ui
        .panel(screen)
        .layout(UiLayout::auto().height(400.0).aspect(1.5).pin(UiPin::Center))
        .id();
    let town = ui
        .button(map, "")
        .layout(UiLayout::fixed(20.0, 20.0).pin(UiPin::TopLeft).offset(150.0, 90.0))
        .id();
    let road = ui
        .label(map, "Old road")
        .layout(UiLayout::fixed(120.0, 20.0).pin(UiPin::Center))
        .rotated(std::f32::consts::FRAC_PI_2)
        .id();
    ui.push_modeless(screen);
    ui.layout(VIEW);
    assert_eq!(rect(&ui, map), [100.0, 100.0, 700.0, 500.0]);
    assert_eq!(rect(&ui, town), [250.0, 190.0, 270.0, 210.0]);
    // Turning a node is only how it is drawn.
    assert_eq!(rect(&ui, road), [340.0, 290.0, 460.0, 310.0]);
    assert_eq!(ui.rotation(road), std::f32::consts::FRAC_PI_2);
    ui.set_rotation(road, f32::NAN);
    assert_eq!(ui.rotation(road), 0.0);
}

#[test]
fn a_node_keeps_the_corners_it_was_given_when_the_theme_changes() {
    let mut ui = Ui::default();
    let root = ui.root().id();
    let plain = ui.button(root, "Plain").id();
    let tab = ui.button(root, "Tab").radius(UiCorners::top(9.0)).id();
    ui.set_theme(ponko::ui::UiTheme::light());
    assert_eq!(ui.paint(plain).unwrap().radius, None, "the theme's");
    assert_eq!(ui.paint(tab).unwrap().radius, Some([9.0, 9.0, 0.0, 0.0].into()));
    let pill = ui.button(root, "Pill").radius(20.0).primary().id();
    let pill = ui.paint(pill).unwrap();
    assert_eq!((pill.radius, pill.background), (Some(20.0.into()), ui.theme().accent));
}

/// A card is a button with a picture, a name and a price in it.
#[test]
fn what_is_in_a_button_belongs_to_the_button() {
    let mut ui = Ui::default();
    let root = ui.root().layout(UiLayout::fill()).id();
    let card = ui
        .button(root, "")
        .layout(UiLayout::fixed(200.0, 100.0).padding(10.0).pin(UiPin::TopLeft))
        .id();
    let row = ui.panel(card).layout(UiLayout::fill()).id();
    let price = ui.label(row, "5 coins").layout(UiLayout::fixed(80.0, 20.0)).id();
    ui.push_modeless(root);
    ui.frame(VIEW, &at(30.0, 20.0));
    assert_eq!(
        ui.hit_test(vec2(30.0, 20.0)),
        Some(price),
        "the label is under the pointer"
    );
    let press = UiInput {
        pressed: true,
        held: true,
        ..at(30.0, 20.0)
    };
    ui.frame(VIEW, &press);
    assert_eq!(ui.focus(), Some(card));
    ui.frame(
        VIEW,
        &UiInput {
            released: true,
            ..at(30.0, 20.0)
        },
    );
    let events: Vec<_> = ui.events().collect();
    assert_eq!(events, [UiEvent::Clicked(card)]);

    // A control in the card is its own.
    let buy = ui
        .button(row, "Buy")
        .layout(UiLayout::fixed(60.0, 30.0).pin(UiPin::BottomRight))
        .id();
    ui.layout(VIEW);
    let c = ui.rect(buy).unwrap().center();
    ui.frame(
        VIEW,
        &UiInput {
            pressed: true,
            held: true,
            ..at(c.x, c.y)
        },
    );
    ui.frame(
        VIEW,
        &UiInput {
            released: true,
            ..at(c.x, c.y)
        },
    );
    assert_eq!(ui.events().last(), Some(UiEvent::Clicked(buy)));
}

#[test]
fn a_full_text_field_takes_no_more() {
    let mut ui = Ui::default();
    let root = ui.root().layout(UiLayout::fill()).id();
    let name = ui.text_input(root).placeholder("Name").max_length(5).id();
    ui.push_modeless(root);
    ui.set_focus(name);
    let typed = |ui: &mut Ui, text: &str| {
        let input = UiInput {
            text: text.into(),
            ..Default::default()
        };
        ui.frame(VIEW, &input);
        ui.text(name).unwrap().to_owned()
    };
    assert_eq!(typed(&mut ui, "Zoé"), "Zoé", "an accented letter is one");
    assert_eq!(typed(&mut ui, "pasted"), "Zoépa", "what fits of a paste");
    typed(&mut ui, "");
    typed(&mut ui, "");
    assert_eq!(typed(&mut ui, "x"), "Zoépa");
    assert_eq!(ui.events().count(), 0, "nothing changed");
    // What is selected makes room.
    ui.frame(
        VIEW,
        &UiInput {
            select_all: true,
            ..Default::default()
        },
    );
    assert_eq!(typed(&mut ui, "Bernard"), "Berna");
    assert_eq!(
        ui.accessible_name(name),
        Some("Name"),
        "a screen reader names the field by it"
    );
    ui.set_text(name, "from the game");
    assert_eq!(ui.text(name), Some("from the game"));
}
