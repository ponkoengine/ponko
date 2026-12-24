//! A shop whose menus are files in `assets/menus`: the list draws each item
//! with `shop_card.json`, and buying one asks first. Change a file while it
//! runs and save it.
use ponko::prelude::*;
use ponko::ui::ScreenMode;

struct Item {
    title: &'static str,
    price: u32,
}

struct Shop {
    coins: u32,
    goods: Vec<Item>,
    screen: UiId,
    /// The question that is open, and about which item.
    asked: Option<(UiId, usize)>,
}

fn open(ctx: &mut Ctx) {
    let titles = [
        "Rope", "Lantern", "Map", "Boots", "Kettle", "Compass", "Blanket", "Tent",
    ];
    let goods = (1..).map(|n| n * 7).zip(titles.into_iter().cycle());
    let goods = goods.map(|(price, title)| Item { title, price }).take(40).collect();
    let screen = ctx.ui.open("menus/shop.json", ScreenMode::Modeless);
    ctx.world.insert_resource(Shop {
        coins: 120,
        goods,
        screen,
        asked: None,
    });
}

// ANCHOR: shop
fn shop(ctx: &mut Ctx) {
    let (ui, shop) = (&mut ctx.ui, ctx.world.resource_mut::<Shop>());
    ui.set(shop.screen, "coins", shop.coins);
    ui.fill(shop.screen, "goods", &shop.goods, |item, row| {
        row.set("title", item.title).set("price", item.price);
        row.set("can_buy", item.price <= shop.coins);
    });
    if let Some(i) = ui.action_row(shop.screen, "goods/buy") {
        let ask = ui.open("menus/shop_ask.json", ScreenMode::Modal);
        ui.set(ask, "title", shop.goods[i].title);
        ui.set(ask, "price", shop.goods[i].price);
        shop.asked = Some((ask, i));
    }
    if let Some((ask, i)) = shop.asked
        && ui.action(ask, "yes")
    {
        shop.asked = None;
        shop.coins -= shop.goods.remove(i).price;
    }
    // Escape closes the shop too; there is nothing else here, so it opens again.
    if ui.top_screen().is_none() {
        ui.push_modeless(shop.screen);
    }
}
// ANCHOR_END: shop

fn main() {
    Game::new("Shop", 900, 700).system(shop).setup(open).run();
}
