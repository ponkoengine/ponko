// The C++ halves of the cookbook (book/src/cookbook), next to the Rust recipes
// in tests/cookbook_*.rs. Everything here compiles in CI; main() runs each
// recipe headless for a few ticks and checks that it did its job.
#include "ponko.hpp"
#include <array>
#include <chrono>
#include <cmath>
#include <filesystem>
#include <cstdio>
#include <algorithm>
#include <cstdlib>
#include <map>
#include <optional>
#include <set>
#include <string>
#include <thread>
#include <utility>
#include <vector>

using namespace ponko;

static int failures = 0;

static void check(bool ok, const char* what) {
    if (!ok) {
        std::fprintf(stderr, "cookbook: %s\n", what);
        ++failures;
    }
}

static bool near(float a, float b, float within) { return std::fabs(a - b) <= within; }

// A storage folder of the test's own, in the system's temp folder: empty when made, removed when the
// test ends, even if it ends by throwing. Nothing is ever written into the repository.
class temp_folder {
    std::filesystem::path path_;
public:
    explicit temp_folder(const char* name) {
        const auto unique = std::chrono::steady_clock::now().time_since_epoch().count();
        path_ = std::filesystem::temp_directory_path() / ("ponko-cookbook-" + std::to_string(unique) + "-" + name);
        std::error_code ignored;
        std::filesystem::remove_all(path_, ignored);
    }
    ~temp_folder() { std::error_code ignored; std::filesystem::remove_all(path_, ignored); }
    temp_folder(const temp_folder&) = delete;
    temp_folder& operator=(const temp_folder&) = delete;
    std::string str() const { return path_.string(); }
};

// ---- Moving things --------------------------------------------------------------
// ANCHOR: wasd
struct Player {};
// The `move` action, resolved once when it is bound: systems read it by id,
// without looking its name up every tick.
struct Move { ponko::action_id id; };

static void bind_move(ponko::ctx& ctx) {
    ponko::action_map bindings;
    bindings.move2d("move"); // WASD, arrow keys, left stick and d-pad
    ctx.set_actions(bindings);
    ctx.set_resource(Move{ctx.action_id("move")});
}

// Diagonals must not be faster: a stick or two keys, at most length 1.
static void walk(ponko::ctx& ctx) {
    const ponko::vec2 stick = ponko::clamp_length(ctx.action_axis2(ctx.resource<Move>().id), 1);
    ctx.world().each([&](ponko::transform2d& t, const Player&) { t.position += stick * 200.0f * ctx.dt(); });
}
// ANCHOR_END: wasd

static void wasd_moves_the_player() {
    auto world = ponko::game("wasd", 640, 480)
        .sim_system(walk, "walk")
        .sim_system([](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 0) ctx.feed_input(ponko::input_event::key(PONKO_KEY_D, true));
            if (ctx.sim_tick() == 30) ctx.feed_input(ponko::input_event::key(PONKO_KEY_D, false));
        }, "keys")
        .run_headless(40, [](ponko::ctx& ctx) {
            bind_move(ctx);
            ctx.world().spawn(ponko::transform_at({100, 100}), Player{});
        });
    ponko::vec2 at{};
    world.each([&](const ponko::transform2d& t, const Player&) { at = t.position; });
    check(at.x > 190 && at.x < 215 && at.y == 100, "wasd: the player walks right while D is held, and stops");
}

// ANCHOR: gamepad
static void bind_move_with_a_stick(ponko::ctx& ctx) {
    ponko::action_map bindings;
    // Small wobbles around the centre of the stick read as zero.
    bindings.axis2("move", {ponko::action_binding::keys2(PONKO_KEY_A, PONKO_KEY_D, PONKO_KEY_W, PONKO_KEY_S),
                            ponko::stick::left});
    ctx.set_actions(bindings);
    ctx.set_resource(Move{ctx.action_id("move")});
}
// ANCHOR_END: gamepad

static void a_stick_and_keys_move_the_same_action() {
    ponko::game("gamepad", 640, 480).run_headless(0, [](ponko::ctx& ctx) {
        bind_move_with_a_stick(ctx);
        ctx.feed_input(ponko::input_event::key(PONKO_KEY_W, true));
        check(ctx.action_axis2("move").y == -1, "gamepad: W is up, and y points down");
    });
}

// ANCHOR: stay_on_screen
static void stay_on_screen(ponko::ctx& ctx) {
    const ponko::vec2 window = ctx.window_size();
    ctx.world().each([&](ponko::transform2d& t, const Player&) {
        t.position.x = std::fmin(std::fmax(t.position.x, 16.0f), window.x - 16.0f);
        t.position.y = std::fmin(std::fmax(t.position.y, 16.0f), window.y - 16.0f);
    });
}
// ANCHOR_END: stay_on_screen

static void the_player_cannot_leave_the_window() {
    auto world = ponko::game("bounds", 640, 480)
        .sim_system([](ponko::ctx& ctx) {
            ctx.world().each([](ponko::transform2d& t, const Player&) { t.position += ponko::vec2{50, -50}; });
        }, "run away")
        .sim_system(stay_on_screen, "stay")
        .run_headless(30, [](ponko::ctx& ctx) { ctx.world().spawn(ponko::transform_at({320, 240}), Player{}); });
    ponko::vec2 at{};
    world.each([&](const ponko::transform2d& t, const Player&) { at = t.position; });
    check(at.x == 624 && at.y == 16, "stay_on_screen: stopped in the corner");
}

// ANCHOR: click_to_move
struct Goal { ponko::vec2 at; bool active; };

static void click_to_move(ponko::ctx& ctx) {
    const bool clicked = ctx.mouse_pressed(PONKO_MOUSE_LEFT);
    const ponko::vec2 under_mouse = ctx.mouse_world();
    ctx.world().each([&](ponko::transform2d& t, Goal& goal, const Player&) {
        if (clicked) goal = {under_mouse, true};
        if (!goal.active) return;
        const ponko::vec2 to_goal = goal.at - t.position;
        const float step = 150.0f * ctx.dt();
        if (ponko::length(to_goal) <= step) { t.position = goal.at; goal.active = false; }
        else t.position += ponko::normalize_or(to_goal, {0, 0}) * step;
    });
}
// ANCHOR_END: click_to_move

static void the_player_walks_to_the_clicked_point() {
    auto world = ponko::game("click", 800, 600)
        .sim_system([](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 2) ctx.feed_input(ponko::input_event::mouse(PONKO_MOUSE_LEFT, true));
            if (ctx.sim_tick() == 3) ctx.feed_input(ponko::input_event::mouse(PONKO_MOUSE_LEFT, false));
        }, "mouse")
        .sim_system(click_to_move, "click to move")
        .run_headless(100, [](ponko::ctx& ctx) {
            ctx.feed_input(ponko::input_event::mouse_move({300, 200})); // the camera is at the origin: pixels are world units
            ctx.world().spawn(ponko::transform_at({100, 100}), Goal{{0, 0}, false}, Player{});
        });
    ponko::vec2 at{};
    world.each([&](const ponko::transform2d& t, const Player&) { at = t.position; });
    check(ponko::distance(at, ponko::vec2{300, 200}) < 1.0f, "click_to_move: arrived at the point under the pointer");
}

// ANCHOR: face_mouse
static void face_the_mouse(ponko::ctx& ctx) {
    const ponko::vec2 mouse = ctx.mouse_world();
    ctx.world().each([&](ponko::transform2d& t, const Player&) {
        const ponko::vec2 to_mouse = mouse - t.position;
        t.rotation = std::atan2(to_mouse.y, to_mouse.x); // 0 points right; y points down
    });
}
// ANCHOR_END: face_mouse

static void the_player_turns_toward_the_pointer() {
    auto world = ponko::game("face", 800, 600)
        .sim_system(face_the_mouse, "face")
        .run_headless(2, [](ponko::ctx& ctx) { ctx.world().spawn(ponko::transform_at({100, 0}), Player{}); });
    float angle = 9;
    world.each([&](const ponko::transform2d& t, const Player&) { angle = t.rotation; });
    check(near(std::fabs(angle), 3.14159265f, 1e-4f), "face_mouse: the pointer is to the left of the player");
}

// ---- Fighting and collecting ------------------------------------------------------
// ANCHOR: shoot
struct Gun { float cooldown; float ready_at; };
struct Bullet { ponko::vec2 velocity; };

static void shoot(ponko::ctx& ctx) {
    const double now = ctx.sim_time();
    const bool firing = ctx.key_down(PONKO_KEY_SPACE);
    ctx.world().each([&](const ponko::transform2d& t, Gun& gun) {
        if (!firing || now < gun.ready_at) return;
        gun.ready_at = static_cast<float>(now) + gun.cooldown;
        ctx.spawn_later(ponko::transform_at(t.position), Bullet{{400, 0}},
                        ponko::lifetime_seconds(1)); // then it is gone, by itself
    });
}
// ANCHOR_END: shoot

// ANCHOR: bullet_life
static void fly_bullets(ponko::ctx& ctx) {
    ctx.world().each([&](ponko::transform2d& t, const Bullet& bullet) { t.position += bullet.velocity * ctx.dt(); });
}
// ANCHOR_END: bullet_life

static void a_held_trigger_fires_at_the_guns_rate_and_bullets_expire() {
    std::size_t most = 0;
    auto world = ponko::game("shoot", 640, 480)
        .sim_system(shoot, "shoot")
        .sim_system(fly_bullets, "bullets")
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 0) ctx.feed_input(ponko::input_event::key(PONKO_KEY_SPACE, true));
            if (ctx.sim_tick() == 29) ctx.feed_input(ponko::input_event::key(PONKO_KEY_SPACE, false));
            most = std::max(most, ctx.world().size());
        }, "trigger")
        .run_headless(120, [](ponko::ctx& ctx) { ctx.world().spawn(ponko::transform_at({0, 0}), Gun{0.25f, 0}); });
    check(most >= 3 && most <= 6, "shoot: a few bullets in the air while firing");
    check(world.size() == 1, "shoot: only the gun is left once the bullets have expired");
}

// ANCHOR: pickup
struct Coin {};
struct Coins { int count; };

static void pick_up_coins(ponko::ctx& ctx) {
    ponko::vec2 player_at{};
    ctx.world().each([&](const ponko::transform2d& t, const Player&) { player_at = t.position; });
    int picked = 0;
    ctx.world().each([&](ponko::entity e, const ponko::transform2d& t, const Coin&) {
        if (ponko::distance(t.position, player_at) < 24) { ctx.despawn_later(e); ++picked; }
    });
    if (picked > 0) ctx.edit<Coins>([&](Coins& c) { c.count += picked; });
}
// ANCHOR_END: pickup

static void touching_a_coin_picks_it_up_once() {
    auto world = ponko::game("pickup", 640, 480)
        .sim_system(pick_up_coins, "pickup")
        .run_headless(5, [](ponko::ctx& ctx) {
            ctx.set_resource(Coins{0});
            ctx.world().spawn(ponko::transform_at({100, 100}), Player{});
            ctx.world().spawn(ponko::transform_at({110, 100}), Coin{});
            ctx.world().spawn(ponko::transform_at({90, 110}), Coin{});
            ctx.world().spawn(ponko::transform_at({400, 100}), Coin{});
        });
    check(world.resource<Coins>().count == 2, "pickup: two coins were close enough");
    std::size_t left = 0;
    world.each([&](const Coin&) { ++left; });
    check(left == 1, "pickup: the far coin is still there");
}

// ANCHOR: damage
struct Health { int hp; int max; };
struct Damage { ponko::entity target; int amount; };
struct Died { ponko::entity who; ponko::vec2 at; }; // where, since the entity is gone when the others hear of it

// Anything that hurts sends a Damage event; one system keeps the books.
static void apply_damage(ponko::ctx& ctx) {
    for (const Damage& hit : ctx.read<Damage>()) {
        // Nothing happens if the target is already gone.
        ctx.try_edit<Health>(hit.target, [&](Health& h) { h.hp = std::max(0, h.hp - hit.amount); });
    }
}

static void deaths(ponko::ctx& ctx) {
    ctx.world().each([&](ponko::entity e, const Health& health, const ponko::transform2d& t) {
        if (health.hp > 0) return;
        ctx.send(Died{e, t.position}); // for sounds, score, loot...
        ctx.despawn_later(e);
    });
}
// ANCHOR_END: damage

static void damage_adds_up_and_the_last_hit_removes_the_victim() {
    ponko::entity victim = 0;
    auto world = ponko::game("damage", 640, 480)
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() < 3) ctx.send(Damage{victim, 4});
        }, "hits")
        .sim_system(apply_damage, "damage")
        .sim_system(deaths, "deaths")
        .run_headless(6, [&](ponko::ctx& ctx) { victim = ctx.world().spawn(Health{10, 10}, ponko::transform_at({0, 0})); });
    check(world.size() == 0, "damage: 4 + 4 + 4 is more than 10 hit points");
}

// ANCHOR: damage_numbers
constexpr float NUMBER_SECS = 0.8f; // how long a number is seen
constexpr float NUMBER_RISE = 40;   // how far it floats up in that time

// A number over everything that is hit: it floats up, fades and is gone.
static void damage_numbers(ponko::ctx& ctx) {
    using ponko::tween;
    for (const Damage& hit : ctx.read<Damage>()) {
        const auto at = ctx.world().try_get<ponko::transform2d>(hit.target);
        if (!at) continue; // the target is already gone
        ponko::text2d text(std::to_string(hit.amount));
        text.size = 28;
        text.color = ponko::rgb(1, 0.88f, 0.4f);
        text.outline = ponko::rgb(0, 0, 0);
        text.outline_width = 2;
        text.z = 100; // in front of the sprites
        const ponko::entity number = ctx.world().spawn(ponko::transform_at(at->position));
        ctx.set_text2d(number, text);

        auto rise = tween::move_by(ponko::vec2{0, -NUMBER_RISE}).seconds(NUMBER_SECS);
        auto fade = tween::alpha(0).seconds(NUMBER_SECS).ease("in"); // late, so that it can be read
        ctx.world().tween(number, rise.with(fade).then_despawn());
    }
}
// ANCHOR_END: damage_numbers

static void every_hit_shows_its_number_which_rises_and_goes() {
    ponko::entity target = 0;
    std::size_t most = 0;
    float highest = 200;
    auto world = ponko::game("damage numbers", 640, 480)
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 0) for (int amount : {4, 7}) ctx.send(Damage{target, amount});
        }, "hits")
        .sim_system(damage_numbers, "numbers")
        .sim_system([&](ponko::ctx& ctx) {
            std::vector<std::pair<ponko::entity, float>> placed;
            ctx.world().each([&](ponko::entity e, const ponko::transform2d& t) { placed.emplace_back(e, t.position.y); });
            std::size_t now = 0;
            for (const auto& [e, y] : placed) {
                if (!ctx.text2d(e)) continue;
                ++now;
                highest = std::min(highest, y);
            }
            most = std::max(most, now);
        }, "watch")
        .run_headless(60, [&](ponko::ctx& ctx) { target = ctx.world().spawn(Health{20, 20}, ponko::transform_at({320, 200})); });
    check(most == 2, "damage numbers: one for each hit");
    check(highest < 170 && highest >= 159, "damage numbers: they float up");
    check(world.size() == 1, "damage numbers: only the target is left");
}

// ANCHOR: chase
struct Enemy { float speed; };

// Walks every enemy straight at the player, and stops at arm's length.
static void chase_the_player(ponko::ctx& ctx) {
    ponko::vec2 player_at{};
    ctx.world().each([&](const ponko::transform2d& t, const Player&) { player_at = t.position; });
    ctx.world().each([&](ponko::transform2d& t, const Enemy& enemy) {
        const ponko::vec2 to_player = player_at - t.position;
        if (ponko::length(to_player) > 20)
            t.position += ponko::normalize_or(to_player, {0, 0}) * enemy.speed * ctx.dt();
    });
}
// ANCHOR_END: chase

static void an_enemy_closes_in_and_stops_at_arms_length() {
    auto world = ponko::game("chase", 640, 480)
        .sim_system(chase_the_player, "chase")
        .run_headless(200, [](ponko::ctx& ctx) {
            ctx.world().spawn(ponko::transform_at({400, 100}), Player{});
            ctx.world().spawn(ponko::transform_at({100, 100}), Enemy{120});
        });
    float distance = 0;
    world.each([&](const ponko::transform2d& t, const Enemy&) { distance = ponko::distance(ponko::vec2{400, 100}, t.position); });
    check(distance > 15 && distance <= 20.1f, "chase: stopped near 20 pixels away");
}

// ANCHOR: loot
// Each death may leave a coin behind: 30 per cent of the time. The luck comes from the game's seed.
static void drop_loot(ponko::ctx& ctx) {
    ponko::rng luck = ctx.random().stream(0);
    for (const Died& d : ctx.read<Died>())
        if (luck.chance(0.3f)) ctx.spawn_later(ponko::transform_at(d.at), Coin{});
}
// ANCHOR_END: loot

static void about_three_in_ten_deaths_leave_a_coin_where_they_were_in_either_order() {
    for (const bool loot_first : {false, true}) {
        ponko::game game("loot", 640, 480);
        if (loot_first) game.sim_system(drop_loot, "loot").sim_system(deaths, "deaths");
        else game.sim_system(deaths, "deaths").sim_system(drop_loot, "loot");
        auto world = game.run_headless(5, [](ponko::ctx& ctx) {
            // Contact damage takes hit points below zero.
            for (int i = 0; i < 400; ++i) ctx.world().spawn(ponko::transform_at({float(i), 50}), Health{-(i % 3), 5});
        });
        std::size_t coins = 0;
        world.each([&](const Coin&, const ponko::transform2d& t) { coins += t.position.y == 50; });
        check(coins > 80 && coins < 160 && world.size() == coins, "loot: about 120 coins of 400, and nobody undead");
    }
}

// ANCHOR: effect
// What the effect looks like: made once, played as often as you like.
static const ponko::particle_settings2d& puff() {
    static const auto settings = ponko::particle_settings2d().rate(0).burst(20).circle(4).lifetime(0.2f, 0.5f);
    return settings;
}

// A puff of smoke where something died.
static void puff_at_deaths(ponko::ctx& ctx) {
    for (const Died& d : ctx.read<Died>()) ctx.play_effect(puff(), d.at); // gone by itself when it is over
}
// ANCHOR_END: effect

static void a_puff_plays_where_something_died_and_leaves_nothing_behind() {
    auto run = [](std::uint32_t ticks) {
        return ponko::game("effect", 640, 480)
            .sim_system([](ponko::ctx& ctx) {
                if (ctx.sim_tick() != 1) return;
                ctx.world().each([&](ponko::entity e, const ponko::transform2d& t) { ctx.send(Died{e, t.position}); });
            }, "deaths")
            .sim_system(puff_at_deaths, "puffs")
            .run_headless(ticks, [](ponko::ctx& ctx) { ctx.world().spawn(ponko::transform_at({30, 40})); })
            .size();
    };
    check(run(10) == 2, "effect: the puff is in the world while it plays");
    check(run(60) == 1, "effect: and gone when it is over");
}

// ANCHOR: interact
struct Door { bool open; };
struct Chest { std::uint32_t coins; };
struct Villager { const char* says; };
struct Purse { std::uint32_t coins; };
struct Speech { const char* text; }; // drawn by your UI

static void furnish(ponko::ctx& ctx, ponko::entity hero) {
    auto world = ctx.world();
    ctx.set_uses(hero, "interact"); // the action's name
    ctx.set_usable(world.spawn(ponko::transform_at({200, 100}), ponko::rect_collider({40, 10}),
                               ponko::fixed_body(), Door{false}), "Open");
    ctx.set_usable(world.spawn(ponko::transform_at({300, 100}), Chest{20}),
                   "Open", 0, 0.5f); // hold the button for half a second
    ctx.set_usable(world.spawn(ponko::transform_at({400, 100}), Villager{"Lovely day!"}), "Talk", 70);
}

static void use_things(ponko::ctx& ctx) {
    auto world = ctx.world();
    for (const auto& [by, thing] : ctx.used()) {
        if (const auto door = world.try_get<Door>(thing)) {
            world.set(thing, Door{!door->open});
            ctx.set_usable(thing, door->open ? "Open" : "Close");
            if (door->open) world.set(thing, ponko::rect_collider({40, 10}));
            else world.remove<ponko::collider>(thing); // walk through
        } else if (const auto chest = world.try_get<Chest>(thing)) {
            world.edit<Purse>([&](Purse& p) { p.coins += chest->coins; });
            ctx.remove_usable(thing); // empty: nothing to do here any more
        } else if (const auto villager = world.try_get<Villager>(thing)) {
            world.set_resource(Speech{villager->says});
        }
    }
}
// ANCHOR_END: interact

static void a_door_a_chest_and_a_villager_are_used_one_after_the_other() {
    struct Hero { ponko::entity e; };
    auto world = ponko::game("interact", 640, 480)
        .physics({0, 0})
        .sim_system(use_things, "use_things")
        .sim_system([](ponko::ctx& ctx) {
            const std::uint64_t tick = ctx.sim_tick();
            const float x = 200.0f + 100.0f * static_cast<float>(std::min<std::uint64_t>(tick / 60, 2));
            ctx.world().set(ctx.resource<Hero>().e, ponko::transform_at({x, 130}));
            const bool down = tick % 60 >= 10 && tick % 60 < 50;
            if (tick >= 120) ctx.uses_press(ctx.resource<Hero>().e, down); // as for a bot, without a key
            else if (tick % 60 == 10 || tick % 60 == 50) ctx.feed_input(ponko::input_event::key(PONKO_KEY_E, down));
        }, "hero")
        .run_headless(180, [](ponko::ctx& ctx) {
            ponko::action_map bindings;
            bindings.button("interact", {PONKO_KEY_E});
            ctx.set_actions(bindings);
            ctx.set_resource(Purse{0});
            ctx.set_resource(Speech{""});
            const auto hero = ctx.world().spawn(ponko::transform_at({200, 130}));
            ctx.set_resource(Hero{hero});
            furnish(ctx, hero);
        });
    check(world.resource<Purse>().coins == 20, "interact: the chest gave its coins once");
    check(std::string(world.resource<Speech>().text) == "Lovely day!", "interact: the villager spoke");
    bool open = false;
    world.each([&](const Door& d) { open = d.open; });
    check(open, "interact: the door is open");
}

// ANCHOR: toast
struct KeyFound { ponko::texture picture; };
struct NoMoney { int price; };
struct Wood { int pieces; };

static void say(ponko::ctx& ctx) {
    for (const auto& found : ctx.read<KeyFound>())
        ctx.toast("Key found", ponko::toast_options().with_icon(found.picture).with_seconds(4));
    for (const auto& no : ctx.read<NoMoney>())
        ctx.toast("That costs " + std::to_string(no.price) + " coins",
                  ponko::toast_options().with_kind(PONKO_TOAST_WARNING));
    // A number that goes up quickly: the newest takes the place of the last.
    for (const auto& wood : ctx.read<Wood>())
        ctx.toast("Wood: " + std::to_string(wood.pieces), ponko::toast_options().replacing("wood"));
}
// ANCHOR_END: toast

static void messages_are_said_and_replaced() {
    std::size_t said = 0;
    ponko::game("toast", 640, 480)
        .sim_system([](ponko::ctx& ctx) {
            if (ctx.sim_tick() != 1) return;
            ctx.send(KeyFound{});
            ctx.send(NoMoney{40});
            ctx.send(Wood{4});
            ctx.send(Wood{5});
        }, "events")
        .sim_system(say, "say")
        .sim_system([&](ponko::ctx& ctx) { said = ctx.toast_count(); }, "count")
        .run_headless(3);
    check(said == 3, "toast: three messages, the wood counted once");

    ponko::game("toast_key", 640, 480)
        .sim_system([&](ponko::ctx& ctx) {
            ctx.toast_key("shop.no_money");
            ctx.toast_key("shop.costs", {ponko::arg("price", 40)});
            ctx.toast_key("shop.costs", {ponko::arg("price", 60)});
            said = ctx.toast_count();
        }, "say")
        .run_headless(5);
    check(said == 3, "toast: a key counts with the same values, not with others");
}

// ---- Time ---------------------------------------------------------------------------
// ANCHOR: fuse
struct Fuse { float explodes_at; };
struct Boom { ponko::vec2 at; };

static void burn_fuses(ponko::ctx& ctx) {
    const double now = ctx.sim_time();
    ctx.world().each([&](ponko::entity e, const ponko::transform2d& t, const Fuse& fuse) {
        if (now < fuse.explodes_at) return;
        ctx.send(Boom{t.position});
        ctx.despawn_later(e);
    });
}
// ANCHOR_END: fuse

static void a_fuse_goes_off_once_after_its_time() {
    int booms = 0;
    ponko::game("fuse", 640, 480)
        .sim_system(burn_fuses, "fuses")
        .sim_system([&](ponko::ctx& ctx) { booms += static_cast<int>(ctx.read<Boom>().size()); }, "count")
        .run_headless(100, [](ponko::ctx& ctx) {
            ctx.world().spawn(ponko::transform_at({5, 5}), Fuse{0.5f}); // half a second, 25 ticks
        });
    check(booms == 1, "fuse: one explosion");
}

// ANCHOR: repeat
static void spawn_a_coin(ponko::ctx& ctx) {
    ctx.spawn_later(ponko::transform_at({0, 0}), Coin{});
}

static void add_the_spawner(ponko::game& game) {
    // The last number is a period in ticks: this one runs every 50 ticks, once a second.
    game.sim_system(spawn_a_coin, "coins", 50);
}
// ANCHOR_END: repeat

static void a_system_with_a_period_runs_at_that_rate() {
    ponko::game game("repeat", 640, 480);
    add_the_spawner(game);
    auto world = game.run_headless(200);
    std::size_t coins = 0;
    world.each([&](const Coin&) { ++coins; });
    check(coins == 4, "repeat: four runs in 200 ticks");
}

// ANCHOR: slow_motion
static void slow_motion_while_held(ponko::ctx& ctx) {
    // A quarter speed runs a quarter as many ticks a second; each tick is as
    // long as ever, so the simulation gives the same results, only later.
    ctx.set_sim_speed(ctx.key_down(PONKO_KEY_TAB) ? 0.25f : 1.0f);
}
// ANCHOR_END: slow_motion

static void holding_tab_drops_the_speed_to_a_quarter_and_letting_go_restores_it() {
    std::vector<float> speeds;
    ponko::input_scenario keys;
    keys.at(2, ponko::input_event::key(PONKO_KEY_TAB, true)).at(4, ponko::input_event::key(PONKO_KEY_TAB, false));
    ponko::game("slow", 640, 480)
        .sim_system(slow_motion_while_held, "slow motion")
        .sim_system([&](ponko::ctx& ctx) { speeds.push_back(ctx.sim_speed()); }, "watch")
        .input_scenario(keys)
        .run_headless(6);
    check(speeds == std::vector<float>({1, 1, 0.25f, 0.25f, 1, 1}), "slow_motion: a quarter while Tab is held");
}

// ---- Cameras -------------------------------------------------------------------------
// ANCHOR: follow
static ponko::follow_camera2d make_follow_camera() {
    ponko::follow_camera2d follow; // keep it: it holds the camera's state
    follow.dead_zone = {32, 48};              // the player can move this much without scrolling
    follow.look_ahead = {48, 0};              // show more of where they are heading
    follow.set_bounds({{0, 0}, {4000, 720}}); // never show past the level
    return follow;
}

// A frame system, after the player moved.
static void follow_the_player(ponko::ctx& ctx, ponko::follow_camera2d& follow) {
    ponko::vec2 hero{};
    ctx.world().each([&](const ponko::transform2d& t, const Player&) { hero = t.position; });
    follow.update(ctx, hero, ctx.dt());
}
// ANCHOR_END: follow

static void the_camera_stops_at_the_level_edge() {
    ponko::game("follow", 800, 600).run_headless(1, [](ponko::ctx& ctx) {
        ponko::follow_camera2d follow = make_follow_camera();
        ctx.world().spawn(ponko::transform_at({10, 360}), Player{});
        for (int i = 0; i < 120; ++i) follow_the_player(ctx, follow);
        check(near(ctx.camera().position.x, 0, 1.0f), "follow: the level starts at 0, so the camera's left edge stops there");
    });
}

// ANCHOR: shake
struct Hit {};

static void shake_on_hits(ponko::ctx& ctx) {
    // Up to 1; it adds up, and wears off by itself.
    for (std::size_t i = 0; i < ctx.read<Hit>().size(); i++) ctx.shake_camera(0.5f);
}
// ANCHOR_END: shake

static void a_hit_moves_the_camera() {
    float worst = 0;
    ponko::game("shake", 800, 600)
        .sim_system([](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 3) ctx.send(Hit{});
        }, "hit")
        .system(shake_on_hits, "shake")
        .late_system([&](ponko::ctx& ctx) {
            worst = std::fmax(worst, std::fabs(ctx.camera().position.x) + std::fabs(ctx.camera().position.y));
        }, "look")
        .headless_frames(true)
        .run_headless(20);
    check(worst > 0.1f, "shake: the camera moved");
}

// ANCHOR: pixel_perfect
static void keep_pixels_square(ponko::ctx& ctx, const ponko::pixel_perfect& pixels) {
    pixels.apply(ctx); // after anything else that moves the camera: a whole zoom, whole pixels
}
// ANCHOR_END: pixel_perfect

static void pixel_art_zooms_by_whole_numbers() {
    ponko::game("pixels", 1280, 720).run_headless(1, [](ponko::ctx& ctx) {
        ponko::pixel_perfect pixels(320, 180); // art drawn for 320 x 180
        keep_pixels_square(ctx, pixels);
        check(ctx.camera().zoom == 4.0f, "pixel_perfect: exactly 4 window pixels per art pixel");
    });
}

// ANCHOR: zoom
// Zooms in (wheel up) or out around the pixel under the cursor, so that
// pixel stays under the cursor.
static void zoom_at_cursor(ponko::ctx& ctx, float wheel) {
    if (wheel != 0) ctx.camera_zoom_at(ctx.mouse_pos(), std::pow(1.1f, wheel)); // 10% per notch
}

static void zoom_with_the_wheel(ponko::ctx& ctx) { zoom_at_cursor(ctx, ctx.mouse_wheel().y); }
// ANCHOR_END: zoom

static void zooming_keeps_the_world_point_under_the_cursor_where_it_was() {
    ponko::game("zoom", 800, 600).run_headless(0, [](ponko::ctx& ctx) {
        ctx.set_camera({{120, 80}, 1});
        ctx.feed_input(ponko::input_event::mouse_move({600, 150})); // the test plays the mouse
        const ponko::vec2 before = ctx.screen_to_world(ctx.mouse_pos());
        zoom_at_cursor(ctx, 3);
        const ponko::vec2 after = ctx.screen_to_world(ctx.mouse_pos());
        check(near(ctx.camera().zoom, std::pow(1.1f, 3.0f), 1e-4f), "zoom: three notches in");
        check(ponko::distance(after, before) < 1e-3f, "zoom: the same world point under the cursor");
        zoom_at_cursor(ctx, 0);
        check(near(ctx.camera().zoom, std::pow(1.1f, 3.0f), 1e-4f), "zoom: no wheel, no zoom");
    });
}

static void two_notches_of_the_wheel_zoom_in_around_the_pointer() {
    std::vector<std::pair<float, float>> seen; // (zoom, world x under the pointer)
    ponko::input_scenario pointer;
    pointer.at(0, ponko::input_event::mouse_move({200, 450})).at(2, ponko::input_event::wheel({0, 2}));
    ponko::game("zoom", 800, 600)
        .sim_system(zoom_with_the_wheel, "zoom")
        .sim_system([&](ponko::ctx& ctx) { seen.emplace_back(ctx.camera().zoom, ctx.screen_to_world(ctx.mouse_pos()).x); }, "watch")
        .input_scenario(pointer)
        .run_headless(4);
    check(seen.size() == 4 && seen[1] == std::make_pair(1.0f, 200.0f), "zoom: no wheel yet");
    check(seen.size() == 4 && near(seen[2].first, 1.21f, 1e-4f), "zoom: two notches of 10%");
    check(seen.size() == 4 && near(seen[3].second, 200, 1e-3f) && seen[3].first == seen[2].first,
          "zoom: the same world point under the pointer, and the wheel turned in one frame only");
}

// ---- Bodies and collisions -------------------------------------------------------------
// ANCHOR: contact_damage
struct Hazard { int damage; };

static void hazards_hurt(ponko::ctx& ctx) {
    auto world = ctx.world();
    for (const auto& [hazard, victim] : ctx.touches<Hazard, Health>()) {
        const int damage = world.get<Hazard>(hazard).damage;
        world.edit<Health>(victim, [&](Health& h) { h.hp -= damage; });
        world.despawn(hazard); // a spent hazard hits nobody else
    }
}
// ANCHOR_END: contact_damage

static void a_hazard_that_touches_the_player_costs_one_hit() {
    auto world = ponko::game("hazard", 640, 480)
        .physics({0, 0})
        .sim_system(hazards_hurt, "hurt")
        .run_headless(60, [](ponko::ctx& ctx) {
            auto w = ctx.world();
            w.spawn(Player{}, Health{3, 3}, ponko::transform_at({200, 100}), ponko::dynamic_body(), ponko::circle_collider(10));
            ponko::velocity flying{};
            flying.linear = {300, 0};
            w.spawn(Hazard{2}, ponko::transform_at({100, 100}), ponko::dynamic_body(), ponko::circle_collider(5), flying);
        });
    int hp = 0;
    std::size_t hazards = 0;
    world.each([&](const Health& h, const Player&) { hp = h.hp; });
    world.each([&](const Hazard&) { ++hazards; });
    check(hp == 1 && hazards == 0, "contact_damage: 3 - 2 hit points, and the hazard is gone");
}

// ANCHOR: knockback
// Pushes `victim` away from `from`, as if hit hard enough to fly at `speed` pixels a second.
static void knock_back(ponko::ctx& ctx, ponko::entity victim, ponko::vec2 from, float speed) {
    const auto t = ctx.world().try_get<ponko::transform2d>(victim);
    if (!t) return;
    const ponko::vec2 away = ponko::normalize_or(t->position - from, {1, 0});
    if (auto mass = ctx.mass(victim)) ctx.apply_impulse(victim, away * *mass * speed); // impulse = mass x speed
}
// ANCHOR_END: knockback

static void knockback_sends_the_body_away_from_the_blow() {
    ponko::entity body = 0;
    auto world = ponko::game("knockback", 640, 480)
        .physics({0, 0})
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 1) knock_back(ctx, body, {50, 100}, 300);
        }, "blow")
        .run_headless(32, [&](ponko::ctx& ctx) {
            body = ctx.world().spawn(ponko::transform_at({100, 100}), ponko::dynamic_body(), ponko::rect_collider({20, 20}));
        });
    const auto at = world.get<ponko::transform2d>(body).position;
    check(near(at.x, 250, 6) && near(at.y, 100, 0.01f), "knockback: flew right at about 300 pixels a second");
}

// ANCHOR: line_of_sight
static bool can_see(ponko::ctx& ctx, ponko::entity looker, ponko::entity target) {
    const auto from = ctx.world().try_get<ponko::transform2d>(looker);
    const auto to = ctx.world().try_get<ponko::transform2d>(target);
    if (!from || !to) return false;
    const ponko::vec2 way = to->position - from->position;
    // The nearest thing along the line, not counting the looker itself.
    auto hit = ctx.cast_ray(from->position, way, ponko::length(way), ponko::filter2d().exclude(looker));
    return hit && ponko::bits(hit->entity) == target; // a wall in between would be hit first
}
// ANCHOR_END: line_of_sight

static void a_wall_blocks_the_view() {
    for (bool with_wall : {true, false}) {
        bool sees = false;
        ponko::entity guard = 0, thief = 0;
        ponko::game("sight", 640, 480)
            .physics({0, 0})
            .sim_system([&](ponko::ctx& ctx) {
                if (ctx.sim_tick() == 2) sees = can_see(ctx, guard, thief);
            }, "look")
            .run_headless(4, [&](ponko::ctx& ctx) {
                auto w = ctx.world();
                guard = w.spawn(ponko::transform_at({50, 100}), ponko::fixed_body(), ponko::circle_collider(8));
                thief = w.spawn(ponko::transform_at({350, 100}), ponko::fixed_body(), ponko::circle_collider(8));
                if (with_wall) w.spawn(ponko::transform_at({200, 100}), ponko::fixed_body(), ponko::rect_collider({10, 80}));
            });
        check(sees == !with_wall, "line_of_sight: a wall blocks the view, no wall does not");
    }
}

// ---- Levels and objects ------------------------------------------------------------------
// ANCHOR: load_level
struct Hero {};

// Says what the objects of a Tiled map become, by their class: the "Spawn"
// object is where the hero starts, each "Coin" object is a coin.
static void level_objects(ponko::game& game) {
    game.level_class("Spawn", [](ponko::ctx& ctx, ponko::entity e, const ponko::class_object&) {
            ctx.world().set(e, Hero{});
        })
        .level_class("Coin", [](ponko::ctx& ctx, ponko::entity e, const ponko::class_object&) {
            ctx.world().set(e, Coin{});
        });
}

static ponko::entity load_level(ponko::ctx& ctx) {
    // Tiles, colliders and objects. Keep the entity:
    // ponko::despawn_level(ctx, level) removes it all again.
    return ponko::spawn_level(ctx, "tutorial_2d/cove.tmx", {0, 0});
}
// ANCHOR_END: load_level

static void the_level_places_the_hero_and_the_coins() {
    ponko::game game("level", 800, 600);
    level_objects(game);
    // Twice, as a restart does: the first one takes its hero and coins along.
    auto world = game.run_headless(1, [](ponko::ctx& ctx) {
        ponko::despawn_level(ctx, load_level(ctx));
        load_level(ctx);
    });
    std::size_t heroes = 0, coins = 0;
    ponko::vec2 hero_at{};
    world.each([&](const Hero&, const ponko::transform2d& t) { ++heroes; hero_at = t.position; });
    world.each([&](const Coin&) { ++coins; });
    check(heroes == 1 && hero_at.x == 40 && hero_at.y == 180, "load_level: the hero is at the Spawn object");
    check(coins == 12, "load_level: one coin for each Coin object");
}

// ANCHOR: rooms
struct Doorway { char to[32]; }; // the room it leads to: its property "to"
struct Crate { bool open; };
struct Room { ponko::entity root; };  // where the hero is: part of saves

// Leaves the room as it is, and comes into the other as it was left.
static void go_to(ponko::ctx& ctx, const std::string& path) {
    if (auto here = ctx.world().try_resource<Room>()) ponko::leave_level(ctx, here->root);
    ponko::level_options options;
    options.forgets = {"Bat"}; // the bats are back each time
    ctx.set_resource(Room{ponko::enter_level(ctx, path.c_str(), {0, 0}, options)});
}

// E at a door goes through it. The hero comes out of the door that leads back.
static void use_doors(ponko::ctx& ctx) {
    if (!ctx.key_pressed(PONKO_KEY_E)) return;
    const std::string from = ponko::level_name(ctx, ctx.resource<Room>().root);
    ponko::vec2 hero{};
    ctx.world().each([&](const Hero&, const ponko::transform2d& t) { hero = t.position; });
    std::string to;
    ctx.world().each([&](const Doorway& door, const ponko::transform2d& t) {
        if (ponko::distance(t.position, hero) < 24) to = door.to;
    });
    if (to.empty()) return;
    go_to(ctx, to);
    ctx.world().each([&](const Doorway& door, const ponko::transform2d& t) { if (door.to == from) hero = t.position; });
    ctx.world().each([&](const Hero&, ponko::transform2d& t) { t.position = hero; });
}

static void rooms(ponko::game& game) {
    level_objects(game); // the coins of the recipe above
    game.level_class("Door", [](ponko::ctx& ctx, ponko::entity e, const ponko::class_object& object) {
            Doorway door{};
            object.text("to").copy(door.to, sizeof door.to - 1);
            ctx.world().set(e, door);
        })
        .level_class("Chest", [](ponko::ctx& ctx, ponko::entity e, const ponko::class_object&) {
            ctx.world().set(e, Crate{false});
        })
        .sim_system(use_doors, "use_doors");
}

static void first_room(ponko::ctx& ctx) {
    ctx.world().reflect<Hero>({}); // what is reflected is remembered and saved
    ctx.world().reflect<Crate>({ponko::field("open", &Crate::open)});
    ctx.world().reflect<Coin>({}); // so a coin dropped in a room is one when the hero is back
    ctx.world().reflect_resource<Room>({ponko::entity_field("root", &Room::root)});
    ctx.world().spawn(Hero{}, ponko::transform_at({48, 96}));
    go_to(ctx, "rooms/hall.tmx");
}
// ANCHOR_END: rooms

static void rooms_are_as_they_were_left_also_in_a_save() {
    const temp_folder dir("rooms");
    ponko::game game("rooms", 640, 480);
    const auto chest_is_open = [](ponko::ctx& ctx) {
        int chests = 0, open = 0;
        ctx.world().each([&](const Crate& c) { ++chests; open += c.open; });
        check(chests == 1, "rooms: one chest, of one room");
        return open == 1;
    };
    const auto in = [](ponko::ctx& ctx, const char* path) {
        const Room room = ctx.resource<Room>();
        return ponko::level_name(ctx, room.root) == path && ponko::entered_level(ctx, path) == room.root;
    };
    const auto to_the_door = [](ponko::ctx& ctx) {
        ponko::vec2 at{};
        ctx.world().each([&](const Doorway&, const ponko::transform2d& t) { at = t.position; });
        ctx.world().each([&](const Hero&, ponko::transform2d& t) { t.position = at; });
    };
    game.data_dir(dir.str().c_str())
        .sim_system([&, now = 0](ponko::ctx& ctx) mutable {
            auto w = ctx.world();
            for (int tick : {5, 15}) {
                if (now == tick) ctx.feed_input(ponko::input_event::key(PONKO_KEY_E, true));
                if (now == tick + 1) ctx.feed_input(ponko::input_event::key(PONKO_KEY_E, false));
            }
            if (now == 2) {
                check(in(ctx, "rooms/hall.tmx") && w.count<Coin>() == 2, "rooms: the hall first");
                ponko::entity coin = 0;
                w.each([&](ponko::entity e, const Coin&) { coin = e; });
                w.despawn(coin);
                w.each([](Crate& c) { c.open = true; });
                // Dropped loot stays in the room it was dropped in.
                w.set_level(w.spawn(Coin{}, ponko::transform_at({64, 64})), w.resource<Room>().root);
                w.set_level(w.spawn(Coin{}, ponko::transform_at({80, 64})), w.resource<Room>().root);
                to_the_door(ctx);
            }
            if (now == 10) {
                check(in(ctx, "rooms/crypt.tmx") && !chest_is_open(ctx) && w.count<Coin>() == 0, "rooms: the crypt");
                check(ponko::remembers_level(ctx, "rooms/hall.tmx"), "rooms: the hall is remembered");
                ctx.save_world("quick");
                w.each([](Crate& c) { c.open = true; });
            }
            if (now == 12) {
                ctx.load_world("quick");
                check(in(ctx, "rooms/crypt.tmx") && !chest_is_open(ctx), "rooms: a load opens the room of the save");
            }
            if (now == 20) {
                check(in(ctx, "rooms/hall.tmx") && chest_is_open(ctx) && w.count<Coin>() == 3, "rooms: the hall as it was left");
                ponko::forget_level(ctx, "rooms/crypt.tmx");
                ponko::forget_levels(ctx);
                check(!ponko::remembers_level(ctx, "rooms/crypt.tmx") && w.count<Coin>() == 0, "rooms: forgotten");
                const ponko::entity hall = ponko::enter_level(ctx, "rooms/hall.tmx", {0, 0});
                const ponko::entity twin = ponko::enter_level_as(ctx, "twin", "rooms/hall.tmx", {400, 0});
                check(hall != twin && w.count<Coin>() == 4 && ponko::leave_level(ctx, twin) && !ponko::leave_level(ctx, twin), "rooms: twice at once");
            }
            now++;
        }, "script");
    rooms(game); // after the script: it sees a key in the tick it is pressed
    game.run_headless(25, first_room);
}

// ANCHOR: loading_screen
enum class Stage : std::uint32_t { loading, playing };

static void loading_bar(ponko::ctx& ctx) {
    const std::uint32_t group = ctx.find_asset_group("level");
    if (group == 0) return;
    const float done = ctx.asset_group_progress(group).fraction;
    ctx.draw_rect(ponko::rect_at({100, 280}, {600, 40}), ponko::rgb(0.5f, 0.5f, 0.5f));
    ctx.draw_rect(ponko::rect_at({100, 280}, {600 * done, 40}), ponko::rgb(1, 1, 1));
    if (auto error = ctx.asset_group_error(group)) ctx.draw_text(error->what(), {100, 340}, 20, ponko::rgb(1, 0, 0));
}

static void behind_a_loading_screen(ponko::game& game) {
    game.state(Stage::loading)
        // The level file and all it names: prefabs, pictures, models, sounds.
        .loading_state(Stage::loading, "level",
            [](ponko::ctx&, ponko::asset_group& group) { group.scene("levels/cave.json"); }, Stage::playing)
        .add_in_state(ponko::phase::frame, Stage::loading, loading_bar)
        // Everything is there: no file is read here.
        .on_enter(Stage::playing, [](ponko::ctx& ctx) { ctx.load_scene("levels/cave.json"); });
}
// ANCHOR_END: loading_screen

static void the_level_opens_once_all_of_it_is_loaded() {
    ponko::game game("loading", 800, 600);
    behind_a_loading_screen(game);
    // Headless ticks take no time; this gives the workers some to read.
    game.sim_system([](ponko::ctx& ctx) {
        std::this_thread::sleep_for(std::chrono::milliseconds(2));
        if (ctx.asset_group_state(ctx.find_asset_group("level")) != ponko::group_state::ready) return;
        // Beside it, the same level again, and away with it.
        const auto n = ctx.world().count<ponko::attached>();
        const ponko::entity twin = ponko::spawn_scene(ctx, "levels/cave.json", {1000, 0});
        check(ctx.world().count<ponko::attached>() == n + 1, "loading_screen: a level beside it");
        check(ponko::despawn_level(ctx, twin) && ctx.world().count<ponko::attached>() == n, "loading_screen: gone again");
    });
    auto world = game.run_headless(500);
    check(world.count<ponko::attached>() == 1, "loading_screen: the crabs of the level");
}

// ANCHOR: attach
struct Sword {};

static ponko::entity give_a_sword(ponko::ctx& ctx, ponko::entity hero) {
    // The sword hangs 14 pixels to the hero's right, and follows wherever the hero goes.
    return ctx.world().spawn(Sword{}, ponko::transform_at({0, 0}), ponko::attach_to(hero, {14, 0}));
}
// ANCHOR_END: attach

static void the_sword_follows_the_hero() {
    ponko::entity sword = 0;
    ponko::game game("sword", 800, 600);
    game.sim_system([](ponko::ctx& ctx) {
        if (ctx.sim_tick() < 30) ctx.world().each([](ponko::transform2d& t, const Hero&) { t.position.x += 1; });
    }, "walk");
    auto world = game.run_headless(30, [&](ponko::ctx& ctx) {
        const auto hero = ctx.world().spawn(Hero{}, ponko::transform_at({100, 100}));
        sword = give_a_sword(ctx, hero);
    });
    const auto at = world.get<ponko::transform2d>(sword).position;
    check(at.x == 144 && at.y == 100, "attach: 14 pixels to the right of the hero");
}

// ---- Sound and saves ------------------------------------------------------------------------
// ANCHOR: save_game
struct Lives { int count; };

static void register_saved_components(ponko::ctx& ctx) {
    ctx.world().reflect<Lives>({ponko::field("count", &Lives::count)}); // only reflected components go in a save
}

// F5 saves, F9 loads. A slot is a name: "quick", "slot 1", "autosave"...
static void quick_save_and_load(ponko::ctx& ctx) {
    if (ctx.key_pressed(PONKO_KEY_F5)) ctx.save_world("quick");
    if (ctx.key_pressed(PONKO_KEY_F9)) ctx.load_world("quick");
}
// ANCHOR_END: save_game

static void f5_saves_and_f9_restores() {
    const temp_folder dir("saves");
    auto world = ponko::game("saves", 640, 480)
        .data_dir(dir.str().c_str())
        // Counts its own ticks: F9 also puts sim_tick back to the save's.
        .sim_system([now = std::uint64_t{0}](ponko::ctx& ctx) mutable {
            const auto tap = [&](ponko::key k, std::uint64_t tick) {
                if (now == tick) ctx.feed_input(ponko::input_event::key(k, true));
                if (now == tick + 1) ctx.feed_input(ponko::input_event::key(k, false));
            };
            tap(PONKO_KEY_F5, 3);
            tap(PONKO_KEY_F9, 8);
            if (now == 5) ctx.world().each([](Lives& l) { l.count = 1; }); // hurt after saving
            now++;
        }, "script")
        .sim_system(quick_save_and_load, "quick")
        .run_headless(12, [](ponko::ctx& ctx) {
            register_saved_components(ctx);
            ctx.world().spawn(Lives{7});
        });
    int lives = 0;
    world.each([&](const Lives& l) { lives = l.count; });
    check(lives == 7, "save_game: F9 brought the saved world back");
}

// ANCHOR: settings
// What the player chose: a plain file of their own. An absent file is a first run.
static float load_volume(ponko::ctx& ctx) {
    auto text = ctx.storage_read_text("volume.txt");
    return text ? std::stof(*text) : 0.8f;
}

// The write is safe: a crash can't leave half a file.
static void finish_round(ponko::ctx& ctx, float volume) {
    ctx.storage_write("volume.txt", std::to_string(volume));
}
// ANCHOR_END: settings

static void a_setting_is_kept_between_runs() {
    const temp_folder dir("settings");
    ponko::game("settings", 1, 1).data_dir(dir.str().c_str()).run_headless(0, [](ponko::ctx& ctx) {
        check(load_volume(ctx) == 0.8f, "settings: the default on a first run");
        finish_round(ctx, 0.25f);
    });
    ponko::game("settings", 1, 1).data_dir(dir.str().c_str()).run_headless(0, [](ponko::ctx& ctx) {
        check(near(load_volume(ctx), 0.25f, 1e-6f), "settings: the choice is still there on the next run");
    });
}

// ANCHOR: save_on_quit
// The menu's "Save and quit": saves first, and quits only after that worked.
static void save_and_quit(ponko::ctx& ctx) {
    if (!ctx.key_pressed(PONKO_KEY_Q)) return;
    try {
        ctx.save_world("autosave");
        ctx.quit();
    } catch (const ponko::error& e) {
        std::fprintf(stderr, "could not save, staying in the game: %s\n", e.what());
    }
}
// ANCHOR_END: save_on_quit

static void quitting_saves_first_and_stops_the_game() {
    std::vector<std::pair<std::uint64_t, bool>> seen; // (tick, quit asked)
    const temp_folder dir("quit");
    ponko::game("quit", 640, 480)
        .data_dir(dir.str().c_str())
        .sim_system([](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 4) ctx.feed_input(ponko::input_event::key(PONKO_KEY_Q, true));
        }, "press Q")
        .sim_system(save_and_quit, "quit")
        .sim_system([&](ponko::ctx& ctx) { seen.emplace_back(ctx.sim_tick(), ctx.quit_requested()); }, "watch")
        .run_headless(50, [](ponko::ctx& ctx) {
            register_saved_components(ctx);
            ctx.world().spawn(Lives{3});
        });
    check(!seen.empty() && seen.back() == std::make_pair(std::uint64_t{4}, true),
          "save_on_quit: Q on tick 4 asked to quit, and no tick ran after it");
    check(std::filesystem::is_regular_file(std::filesystem::path(dir.str()) / "saves" / "autosave.json"),
          "save_on_quit: the save was written first");
}

// ---- More moving, fighting and timing ---------------------------------------------------
// ANCHOR: jump
struct Body { float vy; bool on_ground; };

static const float gravity = 1200.0f; // pixels per second squared; y points down
static const float floor_y = 400.0f;

static void jump_and_fall(ponko::ctx& ctx) {
    const float dt = ctx.dt();
    const bool jump = ctx.key_pressed(PONKO_KEY_SPACE);
    ctx.world().each([&](Body& body, ponko::transform2d& t) {
        if (jump && body.on_ground) body.vy = -500.0f; // up
        body.vy += gravity * dt;
        t.position.y += body.vy * dt;
        body.on_ground = t.position.y >= floor_y;
        if (body.on_ground) { t.position.y = floor_y; body.vy = 0; }
    });
}
// ANCHOR_END: jump

static void a_jump_leaves_the_floor_once_and_lands() {
    float highest = floor_y;
    auto world = ponko::game("jump", 640, 480)
        .sim_system([](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 5) ctx.feed_input(ponko::input_event::key(PONKO_KEY_SPACE, true));
            if (ctx.sim_tick() == 6) ctx.feed_input(ponko::input_event::key(PONKO_KEY_SPACE, false));
        }, "keys")
        .sim_system(jump_and_fall, "jump")
        .sim_system([&](ponko::ctx& ctx) {
            ctx.world().each([&](const Body&, const ponko::transform2d& t) { highest = std::fmin(highest, t.position.y); });
        }, "watch")
        .run_headless(100, [](ponko::ctx& ctx) { ctx.world().spawn(Body{0, true}, ponko::transform_at({100, floor_y})); });
    float y = 0;
    world.each([&](const Body&, const ponko::transform2d& t) { y = t.position.y; });
    check(highest < floor_y - 50 && y == floor_y, "jump: went up by more than 50 pixels and landed again");
}

// ANCHOR: dash
struct Dash { double ready_at; }; // simulation time, in seconds

static void dash(ponko::ctx& ctx) {
    if (!ctx.key_pressed(PONKO_KEY_LEFT_SHIFT)) return;
    const double now = ctx.sim_time();
    const ponko::vec2 aim = ponko::normalize_or(ctx.action_axis2(ctx.resource<Move>().id), {0, 0});
    ctx.world().each([&](Dash& d, ponko::transform2d& t) {
        if (now < d.ready_at) return;
        t.position += aim * 120.0f;
        d.ready_at = now + 1.5; // a cooldown of a second and a half
    });
}
// ANCHOR_END: dash

static void a_dash_is_ready_again_after_its_cooldown() {
    auto world = ponko::game("dash", 640, 480)
        .sim_system([](ponko::ctx& ctx) {
            const std::uint64_t t = ctx.sim_tick();
            // Shift tapped at ticks 2, 10 (inside the cooldown) and 100 (after it).
            for (std::uint64_t at : {2, 10, 100}) {
                if (t == at) ctx.feed_input(ponko::input_event::key(PONKO_KEY_LEFT_SHIFT, true));
                if (t == at + 1) ctx.feed_input(ponko::input_event::key(PONKO_KEY_LEFT_SHIFT, false));
            }
            if (t == 0) ctx.feed_input(ponko::input_event::key(PONKO_KEY_D, true));
        }, "keys")
        .sim_system(dash, "dash")
        .run_headless(110, [](ponko::ctx& ctx) {
            bind_move(ctx);
            ctx.world().spawn(ponko::transform_at({0, 0}), Dash{0});
        });
    float x = 0;
    world.each([&](const Dash&, const ponko::transform2d& t) { x = t.position.x; });
    check(x == 240.0f, "dash: two dashes of 120 pixels; the one inside the cooldown did nothing");
}

// ANCHOR: rebind
struct Rebinding { bool open; }; // true while the "press a key for jump" prompt is open

static void rebind_jump(ponko::ctx& ctx) {
    if (!ctx.resource<Rebinding>().open) return;
    for (const ponko::pressed_input& pressed : ctx.pressed_this_frame()) { // the first thing pressed
        if (pressed.is_gamepad_axis()) continue; // an axis binds with action::axis
        auto bindings = ctx.actions();
        bindings.set("jump", ponko::action::button({pressed.binding()}).for_pad(ponko::any_gamepad));
        ctx.set_actions(bindings);
        ctx.set_resource(Rebinding{false});
        return;
    }
}
// ANCHOR_END: rebind

static void the_next_key_pressed_becomes_the_jump_key() {
    ponko::game("rebind", 640, 480).run_headless(0, [](ponko::ctx& ctx) {
        ponko::action_map bindings;
        bindings.set("jump", ponko::action::button({ponko::action_binding::key(PONKO_KEY_SPACE)}));
        ctx.set_actions(bindings);
        ctx.set_resource(Rebinding{true});
        ctx.feed_input(ponko::input_event::key(PONKO_KEY_J, true));
        rebind_jump(ctx);
        check(!ctx.resource<Rebinding>().open, "rebind: the prompt closed");
        ctx.feed_input(ponko::input_event::key(PONKO_KEY_J, false));
        ctx.feed_input(ponko::input_event::key(PONKO_KEY_SPACE, true));
        check(!ctx.action_pressed("jump"), "rebind: Space no longer jumps");
        ctx.feed_input(ponko::input_event::key(PONKO_KEY_SPACE, false));
        ctx.feed_input(ponko::input_event::key(PONKO_KEY_J, true));
        check(ctx.action_pressed("jump"), "rebind: J does");
    });
}

// ANCHOR: waves
struct Wave { std::uint32_t number; };

// When the field is clear, the next wave comes: one more enemy each time.
static void spawn_waves(ponko::ctx& ctx) {
    std::size_t enemies = 0;
    ctx.world().each([&](const Enemy&) { ++enemies; });
    if (enemies > 0) return;
    const std::uint32_t number = ctx.resource<Wave>().number + 1;
    ctx.set_resource(Wave{number});
    const ponko::vec2 centre = ctx.window_size() / 2.0f;
    ponko::rng random(number); // the same waves in every run
    for (std::uint32_t i = 0; i < number + 2; ++i)
        ctx.spawn_later(ponko::transform_at(centre + random.unit_vec2() * 300.0f), Enemy{60});
}
// ANCHOR_END: waves

static void each_wave_has_one_more_enemy_than_the_last() {
    std::vector<std::size_t> sizes;
    ponko::game("waves", 640, 480)
        .sim_system(spawn_waves, "waves")
        .sim_system([&](ponko::ctx& ctx) {
            std::size_t n = 0;
            ctx.world().each([&](const Enemy&) { ++n; });
            if (!sizes.empty() && n == 0) return;
            if (sizes.size() < ctx.resource<Wave>().number) sizes.push_back(n);
            // Defeat everyone on tick 5 and 10.
            if (ctx.sim_tick() == 5 || ctx.sim_tick() == 10) {
                std::vector<ponko::entity> all;
                ctx.world().each([&](ponko::entity e, const Enemy&) { all.push_back(e); });
                for (ponko::entity e : all) ctx.despawn_later(e);
            }
        }, "defeat")
        .run_headless(14, [](ponko::ctx& ctx) { ctx.set_resource(Wave{0}); });
    check(sizes.size() == 3 && sizes[0] == 3 && sizes[1] == 4 && sizes[2] == 5, "waves: 3, then 4, then 5 enemies");
}

// ANCHOR: patrol
// What a guard is doing: the state is a field, and the AI is one switch on it.
struct Guard { bool chasing; ponko::vec2 a, b; bool going_to_b; };

static void guard_ai(ponko::ctx& ctx) {
    ponko::vec2 player{};
    ctx.world().each([&](const ponko::transform2d& t, const Player&) { player = t.position; });
    const float step = 60.0f * ctx.dt();
    ctx.world().each([&](Guard& g, ponko::transform2d& t) {
        const bool near_player = ponko::distance(player, t.position) < 100;
        if (!g.chasing && near_player) g.chasing = true;
        else if (g.chasing && !near_player) g = {false, t.position, t.position + ponko::vec2{150, 0}, true};
        if (g.chasing) { t.position += ponko::normalize_or(player - t.position, {0, 0}) * step * 1.5f; return; }
        const ponko::vec2 goal = g.going_to_b ? g.b : g.a;
        if (ponko::distance(goal, t.position) <= step) g.going_to_b = !g.going_to_b; // turn round at the end
        t.position += ponko::normalize_or(goal - t.position, {0, 0}) * step;
    });
}
// ANCHOR_END: patrol

static void a_guard_patrols_until_the_player_comes_near() {
    bool chased = false;
    float far_end = 0;
    ponko::game("patrol", 800, 600)
        .sim_system(guard_ai, "guard")
        .sim_system([&](ponko::ctx& ctx) {
            ctx.world().each([&](const Guard& g, const ponko::transform2d& t) {
                if (ctx.sim_tick() < 150) far_end = std::fmax(far_end, t.position.x);
                if (g.chasing) chased = true;
            });
            if (ctx.sim_tick() == 160) ctx.world().each([](ponko::transform2d& t, const Player&) { t.position = {200, 0}; });
        }, "watch")
        .run_headless(180, [](ponko::ctx& ctx) {
            ctx.world().spawn(ponko::transform_at({1000, 1000}), Player{});
            ctx.world().spawn(ponko::transform_at({100, 0}), Guard{false, {100, 0}, {250, 0}, true});
        });
    check(far_end > 240 && far_end < 251, "patrol: walked to the far end of its route");
    check(chased, "patrol: gave chase when the player came near");
}

// ANCHOR: tween
// Slides a crate to `place`, slowing down as it arrives, and settles it.
static void slide(ponko::ctx& ctx, ponko::entity it, ponko::vec2 place) {
    using ponko::tween;
    auto there = tween::move_to(place).seconds(1.0f).ease("cubic_out");
    auto settle = tween::scale(1.0f).from(ponko::vec2{1.2f, 0.8f}).seconds(0.3f).ease("back_out");
    ctx.world().tween(it, there.then(settle));
}
// ANCHOR_END: tween

static void a_slide_arrives_exactly() {
    auto world = ponko::game("slide", 640, 480)
        .run_headless(100, [](ponko::ctx& ctx) {
            slide(ctx, ctx.world().spawn(ponko::transform_at({0, 0})), {300, 100});
        });
    ponko::vec2 at{};
    world.each([&](const ponko::transform2d& t) { at = t.position; });
    check(at.x == 300 && at.y == 100, "tween: ended on the target");
}

// ANCHOR: day_night
static const double day_seconds = 120.0;

// How much light there is: 0 (midnight) to 1 (noon).
static float sunlight(double clock) {
    const double time_of_day = std::fmod(clock, day_seconds) / day_seconds; // 0 is midnight, 0.5 is noon
    return static_cast<float>(0.5 - 0.5 * std::cos(time_of_day * 6.283185307179586));
}

// The colour to tint the world with: deep blue at night, white at noon.
static ponko::color tint_at(double clock) {
    const float light = sunlight(clock);
    const auto mix = [&](float night, float day) { return night + (day - night) * light; };
    return ponko::rgb(mix(0.1f, 1.0f), mix(0.1f, 1.0f), mix(0.3f, 1.0f));
}
// ANCHOR_END: day_night

static void midnight_is_dark_and_noon_is_bright() {
    check(sunlight(0) < 0.001f && sunlight(60) > 0.999f && near(sunlight(120), 0, 0.001f), "day_night: dark, bright, dark");
    check(tint_at(60).r > 0.99f && tint_at(0).b < 0.31f, "day_night: white at noon, blue at midnight");
}

// ---- A few more bodies, shapes and sounds -----------------------------------------------------
// ANCHOR: click_body
struct Unit {};
struct Selected {};

// Click a unit to select it, the one on top if several overlap; it has a Unit and is clickable
// (ctx.set_clickable). A click on empty ground selects none.
static void click_to_select(ponko::ctx& ctx) {
    const std::vector<ponko::entity> clicked = ctx.clicked<Unit>();
    const bool ground = ctx.mouse_pressed(PONKO_MOUSE_LEFT) && !ctx.hovered() && !ctx.ui_retained().wants_pointer();
    if (clicked.empty() && !ground) return;
    std::vector<ponko::entity> old;
    ctx.world().each([&](ponko::entity e, const Selected&) { old.push_back(e); });
    for (ponko::entity e : old) ctx.remove_later<Selected>(e);
    for (ponko::entity e : clicked) ctx.set_later(e, Selected{});
}
// ANCHOR_END: click_body

static void clicking_a_body_selects_it() {
    auto world = ponko::game("select", 640, 480)
        .physics({0, 0})
        .headless_frames(true)
        .sim_system([](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 3) ctx.feed_input(ponko::input_event::mouse(PONKO_MOUSE_LEFT, true));
            if (ctx.sim_tick() == 4) ctx.feed_input(ponko::input_event::mouse(PONKO_MOUSE_LEFT, false));
        }, "mouse")
        .sim_system(click_to_select, "select")
        .run_headless(8, [](ponko::ctx& ctx) {
            ctx.feed_input(ponko::input_event::mouse_move({105, 95})); // the camera is at the origin: pixels are world units
            for (float x : {100.0f, 300.0f}) {
                const ponko::entity e = ctx.world().spawn(ponko::transform_at({x, 100}), ponko::fixed_body(),
                                                          ponko::circle_collider(20), Unit{});
                ctx.set_clickable(e, {40, 40, 0}); // nothing is drawn here
            }
        });
    std::size_t selected = 0;
    ponko::vec2 at{};
    world.each([&](const Selected&, const ponko::transform2d& t) { ++selected; at = t.position; });
    check(selected == 1 && at.x == 100, "click_body: the body under the pointer is selected");
}

// ANCHOR: unknown_land
// 100 by 60 cells of 16 pixels that nobody has seen yet. Once seen, a place
// stays as it is.
static void unknown_land(ponko::ctx& ctx) {
    ctx.fog_start(100, 60, 16);
    auto stays = ponko_fog_look_default();
    stays.remembered = stays.saturation = 1;
    ctx.fog_show({0}, stays);
}

static void draw_the_map_in(ponko::ctx& ctx, ponko::entity hero) {
    ctx.fog_reveal(0, ctx.world().get<ponko::transform2d>(hero).position, 120);
}
// ANCHOR_END: unknown_land

static void the_map_fills_in_where_the_hero_has_been() {
    ponko::game("map", 800, 600).run_headless(0, [](ponko::ctx& ctx) {
        unknown_land(ctx);
        draw_the_map_in(ctx, ctx.world().spawn(ponko::transform_at({200, 300})));
        check(ctx.fog_at(0, {220, 300}).explored, "map: seen around the hero");
        check(!ctx.fog_at(0, {800, 300}).explored, "map: dark farther away");
    });
}

// ANCHOR: debug_draw
struct Watcher { bool sees; ponko::vec2 target; };

// Shapes last until this system runs again. They only show in debug builds
// of the engine, so there is nothing to remove for the release.
static void show_what_the_ai_thinks(ponko::ctx& ctx) {
    auto debug = ctx.debug();
    ctx.world().each([&](const ponko::transform2d& t, const Watcher& w) {
        debug.circle(t.position, 120.0f, ponko::colors::yellow); // how far it can see
        if (w.sees) debug.arrow(t.position, w.target, ponko::colors::red);
        else debug.text(t.position, "idle", ponko::colors::white);
    });
}
// ANCHOR_END: debug_draw

static void the_ai_draws_its_reach_its_target_and_its_mood() {
    ponko::game("debug", 800, 600).run_headless(0, [](ponko::ctx& ctx) {
        ctx.debug().set_enabled(true);
        ctx.world().spawn(ponko::transform_at({100, 100}), Watcher{true, {200, 100}});
        ctx.world().spawn(ponko::transform_at({400, 100}), Watcher{false, {0, 0}});
        show_what_the_ai_thinks(ctx);
        const auto drawn = ctx.debug().stats();
        check(drawn.labels == 1 && drawn.lines_2d > 64, "debug_draw: two circles, an arrow and one label");
    });
}

// ANCHOR: sound_on_event
struct Picked {}; // an event, sent when the player picks something up

struct CoinSound { ponko::sound sound; double quiet_until; }; // simulation time

// One sound per pickup, but never more than one every 50 ms: ten coins in
// the same tick would only be louder, not better.
static void coin_sound(ponko::ctx& ctx) {
    const double now = ctx.sim_time();
    if (ctx.read<Picked>().empty()) return;
    auto coin = ctx.resource<CoinSound>();
    if (now < coin.quiet_until) return;
    coin.quiet_until = now + 0.05;
    ctx.set_resource(coin);
    ctx.play_sound(coin.sound);
}
// ANCHOR_END: sound_on_event

static void ten_pickups_in_a_tick_make_one_sound() {
    std::vector<std::uint64_t> played;
    ponko::game("coin sound", 640, 480)
        .sim_system([](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 1 || ctx.sim_tick() == 2 || ctx.sim_tick() == 20)
                for (int i = 0; i < 10; ++i) ctx.send(Picked{});
        }, "pickups")
        .sim_system(coin_sound, "sound")
        .sim_system([&](ponko::ctx& ctx) { for (std::size_t i = 0; i < ctx.sounds_started().size(); ++i) played.push_back(ctx.sim_tick()); }, "listen")
        .run_headless(30, [](ponko::ctx& ctx) {
            const std::vector<float> silence(1000, 0.0f);
            ctx.set_resource(CoinSound{ctx.create_sound(22050, silence.data(), silence.size()), 0});
        });
    check(played == std::vector<std::uint64_t>({1, 20}), "sound_on_event: tick 2 was inside the 50 ms, tick 20 was not");
}

// ---- The rest of the cookbook: dragging, bars, menus, the map, platformers, 3D, prefabs, footsteps -----
// ANCHOR: drag
struct Slot {};

// A card the player can pick up, on top of the others while it is held.
static ponko::entity deal(ponko::ctx& ctx, ponko::texture picture, ponko::vec2 at) {
    const ponko::entity card = ctx.world().spawn(ponko::transform_at(at), ponko::sprite_of(picture));
    ctx.set_clickable(card);
    ctx.set_draggable(card, 10);
    return card;
}

// Dropped on a slot it goes there, anywhere else back to where it was.
static void drop_cards(ponko::ctx& ctx) {
    for (const PonkoDrop& d : ctx.dropped()) {
        if (!ctx.world().alive(d.entity)) continue;  // Removed as it was let go.
        if (d.onto && ctx.world().has<Slot>(d.onto))
            ctx.world().set(d.entity, ctx.world().get<ponko::transform2d>(d.onto));
        else
            ctx.put_back(d, 0.15f);
    }
}
// ANCHOR_END: drag

static void drag_a_card(bool remove_it) {
    ponko::entity card = 0;
    auto world = ponko::game("drag", 640, 480)
        .headless_frames(true)
        .sim_system([](ponko::ctx& ctx) {
            const std::uint64_t t = ctx.sim_tick();
            if (t == 1) ctx.feed_input(ponko::input_event::mouse_move({110, 90}));
            if (t == 3) ctx.feed_input(ponko::input_event::mouse(PONKO_MOUSE_LEFT, true));
            if (t == 5) ctx.feed_input(ponko::input_event::mouse_move({310, 290}));
            if (t == 8) ctx.feed_input(ponko::input_event::mouse(PONKO_MOUSE_LEFT, false));
        }, "pointer")
        .sim_system([&](ponko::ctx& ctx) {
            if (remove_it && !ctx.dropped().empty()) ctx.world().despawn(card);
        }, "remove")
        .sim_system(drop_cards, "drop_cards")
        .run_headless(14, [&](ponko::ctx& ctx) {
            const std::vector<std::uint8_t> white(40 * 40 * 4, 255);
            const ponko::texture picture = ctx.create_texture(40, 40, white.data(), white.size());
            card = deal(ctx, picture, {100, 100});
            const ponko::entity slot = ctx.world().spawn(ponko::transform_at({300, 300}), ponko::sprite_of(picture), Slot{});
            ctx.set_clickable(slot);
        });
    check(world.alive(card) != remove_it, "drag: the card was removed as it was let go");
    if (remove_it) return;
    const ponko::vec2 at = world.get<ponko::transform2d>(card).position;
    check(at.x == 300 && at.y == 300, "drag: the card went to the slot it was dropped on");
}

static void a_dragged_card_goes_to_its_slot() {
    drag_a_card(false);
    drag_a_card(true);
}

// ANCHOR: health_bar
struct Bar { ponko::rect back, front; };

// The empty bar and the full part of it, above a unit at `at`.
static Bar bar_rects(ponko::vec2 at, const Health& health) {
    const float width = 40;
    const ponko::vec2 corner = at + ponko::vec2{-width / 2, -30};
    const float full = width * static_cast<float>(health.hp) / static_cast<float>(health.max);
    return {{corner, corner + ponko::vec2{width, 5}}, {corner, corner + ponko::vec2{full, 5}}};
}

// A frame system: bars are drawn in world units, so they follow the unit and the camera.
static void draw_health_bars(ponko::ctx& ctx) {
    ctx.world().each([&](const ponko::transform2d& t, const Health& health) {
        const Bar bar = bar_rects(t.position, health);
        ctx.draw_rect(bar.back, ponko::rgb(0.25f, 0.13f, 0.13f));
        ctx.draw_rect(bar.front, ponko::rgb(0.25f, 0.75f, 0.25f));
    });
}
// ANCHOR_END: health_bar

static void the_bar_is_as_full_as_the_health() {
    const Bar half = bar_rects({100, 100}, Health{5, 10});
    check(half.back.max.x - half.back.min.x == 40 && half.front.max.x - half.front.min.x == 20, "health_bar: half the health, half the bar");
    check(half.back.min.y == 70, "health_bar: above the unit");
    auto run = ponko::game("bars", 640, 480)
        .system(draw_health_bars, "bars")
        .headless_frames(true)
        .run_headless_scenario(ponko::input_scenario().duration(3), [](ponko::ctx& ctx) {
            ctx.world().spawn(ponko::transform_at({100, 100}), Health{5, 10});
        });
    check(run.report.passed(), "health_bar: the frame system ran");
}

// ---- Menus and screens
// ANCHOR: pause
enum class screen : std::uint32_t { playing, paused };

static void add_pause_menu(ponko::game& game) {
    // Up while paused. Resume, like Escape, closes it, and that leaves the state.
    game.state_screen(screen::paused, ponko::ui::screen_mode::modal, [](ponko::ctx& ctx) {
        namespace u = ponko::ui;
        auto ui = ctx.ui_retained();
        const auto menu = ui.add_panel(u::none, u::centered(300, 160));
        ui.add_title(menu, "Paused");
        const auto resume = ui.add_button(menu, "Resume");
        ui.set_initial_focus(resume);
        ui.set_closes_screen(resume);
        return menu;
    });
    game.system([](ponko::ctx& ctx) {
        if (ctx.key_pressed(PONKO_KEY_ESCAPE) && ctx.state<screen>() == screen::playing) ctx.push_state(screen::paused);
    }, "pause");
    // The world stands still under it: physics, timers, animations, sounds.
    game.pause_in(screen::paused);
}
// ANCHOR_END: pause

static void escape_pauses_the_world_and_resume_or_escape_brings_it_back() {
    using ponko::input_event;
    const auto tap = [](ponko::input_scenario& sc, std::uint64_t tick, ponko::key k) -> ponko::input_scenario& {
        return sc.at(tick, input_event::key(k, true)).at(tick + 1, input_event::key(k, false));
    };
    std::vector<std::uint64_t> steps, menu_up;
    ponko::input_scenario scenario;
    tap(scenario, 10, PONKO_KEY_ESCAPE);
    tap(scenario, 20, PONKO_KEY_ENTER); // Resume has the focus
    tap(scenario, 30, PONKO_KEY_ESCAPE);
    tap(scenario, 40, PONKO_KEY_ESCAPE);
    scenario.duration(50);
    ponko::game game("pause", 800, 600);
    game.state(screen::playing)
        .add_in_state(ponko::phase::after_physics, screen::playing, [&](ponko::ctx& ctx) { steps.push_back(ctx.sim_tick()); }, "steps");
    add_pause_menu(game);
    game.system([&](ponko::ctx& ctx) { if (ctx.ui_retained().top_screen()) menu_up.push_back(ctx.sim_tick()); }, "menu up");
    auto run = game.headless_frames(true).run_headless_scenario(scenario, [](ponko::ctx&) {});
    check(run.report.passed(), "pause: the scenario ran");
    const auto count = [](const std::vector<std::uint64_t>& ticks, std::uint64_t from, std::uint64_t to) {
        int n = 0;
        for (std::uint64_t t : ticks) n += (t >= from && t < to);
        return n;
    };
    check(count(steps, 0, 10) == 10, "pause: playing");
    check(count(steps, 13, 20) == 0 && count(menu_up, 13, 20) > 0, "pause: paused, nothing ran, the menu is up");
    check(count(steps, 24, 30) == 6 && count(menu_up, 24, 30) == 0, "pause: Resume closed the menu and resumed");
    check(count(steps, 33, 40) == 0, "pause: paused again");
    check(count(steps, 44, 50) == 6 && count(menu_up, 44, 50) == 0, "pause: resumed with Escape");
}

// ANCHOR: title
enum class page : std::uint32_t { title, in_game };

static void build_title(ponko::ctx& ctx) {
    namespace u = ponko::ui;
    auto ui = ctx.ui_retained();
    const auto menu = ui.add_panel(u::none, u::centered(300, 200).gap(12));
    ui.add_title(menu, "Treasure Dash", u::row(48));
    const auto play = ui.add_button(menu, "Play", u::row(44));
    ui.set_name(play, "title.play");
    ui.set_initial_focus(play);
    ui.set_name(ui.add_button(menu, "Quit", u::row(44)), "title.quit");
    ui.push_modeless(menu);
}

// A frame system: what the buttons do. Clicks are events, read once.
static void title_buttons(ponko::ctx& ctx) {
    namespace u = ponko::ui;
    auto ui = ctx.ui_retained();
    for (const auto& e : ui.events()) {
        if (e.kind != u::event_kind::clicked) continue;
        // Names are looked up when something was clicked, not every frame.
        const auto play = ui.find("title.play"), quit = ui.find("title.quit");
        if (play && e.node == *play) {
            ui.pop_screen(); // close the title
            ctx.set_state(page::in_game);
        } else if (quit && e.node == *quit) {
            ctx.quit();
        }
    }
}
// ANCHOR_END: title

static void the_play_button_starts_the_game_and_the_quit_button_ends_the_run() {
    using ponko::scenario_check;
    page last = page::title;
    ponko::input_scenario play;
    play.expect(0, scenario_check::ui("title.play").shown(true).focused(true))
        .click(3, "title.play")
        .expect(4, scenario_check::ui("title.play").shown(false))
        .duration(8);
    auto run = ponko::game("title", 800, 600)
        .state(page::title)
        .system(title_buttons, "title buttons")
        .sim_system([&](ponko::ctx& ctx) { last = ctx.state<page>(); }, "watch")
        .headless_frames(true)
        .run_headless_scenario(play, build_title);
    check(run.report.passed() && last == page::in_game, "title: Play closed the title and changed the state");

    std::vector<std::pair<std::uint64_t, bool>> seen; // (tick, quit asked)
    ponko::input_scenario quit;
    quit.click(3, "title.quit").duration(50);
    auto run_quit = ponko::game("title", 800, 600)
        .state(page::title)
        .system(title_buttons, "title buttons")
        .system([&](ponko::ctx& ctx) { seen.emplace_back(ctx.sim_tick(), ctx.quit_requested()); }, "watch")
        .headless_frames(true)
        .run_headless_scenario(quit, build_title);
    check(!seen.empty() && seen.back() == std::make_pair(std::uint64_t{4}, true), "title: the click on tick 3 asked to quit");
    check(run_quit.report.ticks_run == 4, "title: and no tick ran after it");
}

// ANCHOR: game_over
enum class game_mode : std::uint32_t { playing, game_over };

struct Chances { std::uint32_t count; };

static void lose_a_life(ponko::ctx& ctx) {
    ctx.edit<Chances>([](Chances& c) { if (c.count > 0) c.count -= 1; });
    if (ctx.resource<Chances>().count == 0) ctx.set_state(game_mode::game_over); // applies at the end of the tick
}

// On the game over screen, Enter plays again.
static void play_again(ponko::ctx& ctx) {
    // Setting the state it is already in isn't a no-op: it leaves and enters
    // `playing`, so the on-enter work below runs again.
    if (ctx.key_pressed(PONKO_KEY_ENTER)) ctx.set_state(game_mode::playing);
}

static void add_rounds(ponko::game& game) {
    game.state(game_mode::playing)
        .on_enter(game_mode::playing, [](ponko::ctx& ctx) { ctx.set_resource(Chances{3}); })
        .add_in_state(ponko::phase::after_physics, game_mode::game_over, play_again, "play again");
}
// ANCHOR_END: game_over

static void losing_every_life_ends_the_round_and_enter_starts_a_new_one() {
    struct Seen { std::uint64_t tick; game_mode mode; std::uint32_t chances; };
    std::vector<Seen> seen;
    ponko::game game("rounds", 800, 600);
    add_rounds(game);
    ponko::input_scenario scenario;
    scenario.at(12, ponko::input_event::key(PONKO_KEY_ENTER, true)).at(13, ponko::input_event::key(PONKO_KEY_ENTER, false));
    game.sim_system([](ponko::ctx& ctx) { // the test loses a life on ticks 4, 5 and 6
            if (ctx.sim_tick() >= 4 && ctx.sim_tick() <= 6 && ctx.state<game_mode>() == game_mode::playing) lose_a_life(ctx);
        }, "hits")
        .sim_system([&](ponko::ctx& ctx) {
            seen.push_back({ctx.sim_tick(), ctx.state<game_mode>(), ctx.resource<Chances>().count});
        }, "record")
        .input_scenario(scenario)
        .run_headless(20);
    check(seen.size() == 20, "game_over: ran 20 ticks");
    check(seen[2].mode == game_mode::playing && seen[2].chances == 3, "game_over: three chances at the start");
    check(seen[8].mode == game_mode::game_over && seen[8].chances == 0, "game_over: out of chances");
    check(seen[19].mode == game_mode::playing && seen[19].chances == 3, "game_over: playing again with fresh chances");
}

// ANCHOR: hud
// The score label, kept when the HUD is built: the frame system uses it
// without looking its name up.
struct ScoreLabel { ponko::ui::id label; };

static void build_hud(ponko::ctx& ctx) {
    namespace u = ponko::ui;
    auto ui = ctx.ui_retained();
    const auto corner = ui.add_panel(u::none, u::fill().padding(16)); // see-through as a HUD: the game shows around the label
    const auto label = ui.add_label(corner, "Score: 0");
    ui.set_name(label, "hud.score");
    ui.show_hud(corner); // always shown, never takes clicks
    ctx.set_resource(ScoreLabel{label});
}

struct Score { std::uint32_t points; };

static void update_hud(ponko::ctx& ctx) {
    auto ui = ctx.ui_retained();
    const std::string text = "Score: " + std::to_string(ctx.resource<Score>().points);
    const auto label = ctx.resource<ScoreLabel>().label;
    if (ui.text(label) != text) ui.set_text(label, text.c_str());
}
// ANCHOR_END: hud

static void the_hud_label_follows_the_score() {
    using ponko::scenario_check;
    ponko::input_scenario scenario;
    scenario.expect(2, scenario_check::ui("hud.score").text("Score: 0"))
        .expect(8, scenario_check::ui("hud.score").text("Score: 30"))
        .duration(10);
    auto run = ponko::game("hud", 800, 600)
        .sim_system([](ponko::ctx& ctx) { if (ctx.sim_tick() == 5) ctx.set_resource(Score{30}); }, "points")
        .system(update_hud, "hud")
        .headless_frames(true)
        .run_headless_scenario(scenario, [](ponko::ctx& ctx) {
            ctx.set_resource(Score{0});
            build_hud(ctx);
        });
    check(run.report.passed(), "hud: the label showed the score");
}

// ANCHOR: volume_slider
struct MusicBus { ponko::audio_bus bus; };
struct VolumeSlider { ponko::ui::id slider; };

static void build_volume_slider(ponko::ctx& ctx) {
    namespace u = ponko::ui;
    auto ui = ctx.ui_retained();
    const auto panel = ui.add_panel(u::none, u::anchored(0, 0, 0.3f, 0.1f).padding(8));
    const auto slider = ui.add_slider(panel, 0.8f, u::row(24));
    ui.set_name(slider, "options.volume");
    ui.push_modeless(panel);
    ctx.set_resource(VolumeSlider{slider});
    // A named bus: everything played on it shares one volume.
    ctx.set_resource(MusicBus{ctx.audio_bus("music")});
}

// A frame system: the slider's value (0 to 1) is the bus's volume.
static void apply_volume(ponko::ctx& ctx) {
    auto ui = ctx.ui_retained();
    const auto slider = ctx.resource<VolumeSlider>().slider;
    ctx.set_audio_bus_volume(ctx.resource<MusicBus>().bus, ui.value(slider));
}
// ANCHOR_END: volume_slider

static void the_slider_sets_the_music_bus_volume() {
    std::vector<float> heard;
    auto run = ponko::game("volume", 800, 600)
        .system([](ponko::ctx& ctx) { // the test moves the slider on frame 4 (a player would drag it)
            if (ctx.frame() == 4) { auto ui = ctx.ui_retained(); ui.set_value(*ui.find("options.volume"), 0.25f); }
        }, "player")
        .system(apply_volume, "volume")
        .system([&](ponko::ctx& ctx) { heard.push_back(ctx.audio_bus_volume(ctx.resource<MusicBus>().bus)); }, "listen")
        .headless_frames(true)
        .run_headless_scenario(ponko::input_scenario().duration(8), build_volume_slider);
    check(run.report.passed() && heard.size() >= 8, "volume_slider: ran");
    check(heard.size() >= 8 && heard[2] == 0.8f && heard[7] == 0.25f, "volume_slider: the slider's value is the bus's volume");
}

// ANCHOR: slide_in
struct SlideIn { float seconds; }; // since the panel was asked to appear
struct SidePanel { ponko::ui::id panel; };

static void build_side_panel(ponko::ctx& ctx) {
    namespace u = ponko::ui;
    auto ui = ctx.ui_retained();
    const auto panel = ui.add_panel(u::none, u::fixed(240, 160).top(40).left(-240));
    ui.set_name(ui.add_label(panel, "Inventory"), "side.title");
    ui.set_name(panel, "side.panel");
    ui.show_hud(panel);
    ctx.set_resource(SidePanel{panel});
}

// A frame system: 0.4 seconds to slide in from off the left edge, easing out.
static void slide_in_panel(ponko::ctx& ctx) {
    namespace u = ponko::ui;
    ctx.edit<SlideIn>([&](SlideIn& s) { s.seconds += ctx.dt(); });
    const float t = std::fmin(ctx.resource<SlideIn>().seconds / 0.4f, 1.0f);
    const float x = -240.0f * std::pow(1.0f - t, 3.0f); // from -240 to 0, slowing down
    auto ui = ctx.ui_retained();
    ui.set_layout(ctx.resource<SidePanel>().panel, u::fixed(240, 160).top(40).left(x));
}
// ANCHOR_END: slide_in

static void the_panel_slides_in_from_the_left_and_stops_at_the_edge() {
    std::vector<float> left;
    auto run = ponko::game("slide", 800, 600)
        .system(slide_in_panel, "slide")
        .system([&](ponko::ctx& ctx) {
            auto ui = ctx.ui_retained();
            ui.layout_for(ctx.window_size()); // the layout the next frame will start from
            left.push_back(ui.rect(*ui.find("side.panel")).min.x);
        }, "measure")
        .headless_frames(true)
        .run_headless_scenario(ponko::input_scenario().duration(60), [](ponko::ctx& ctx) {
            ctx.set_resource(SlideIn{0});
            build_side_panel(ctx);
        });
    check(run.report.passed() && left.size() >= 60, "slide_in: ran");
    bool never_back = true;
    for (std::size_t i = 1; i < left.size(); ++i) never_back &= left[i] >= left[i - 1];
    check(!left.empty() && left.front() < -200.0f && never_back && left.back() == 0.0f, "slide_in: from off screen to the edge, only ever to the right");
}

// ---- Cameras and maps
// ANCHOR: minimap
static const ponko::vec2 map_size{160, 90};     // pixels on screen
static const ponko::vec2 world_size{3200, 1800};

// Where a world position lands on the minimap, in window pixels. The map sits
// in the bottom right corner, 10 pixels from the edges.
static ponko::vec2 on_minimap(ponko::vec2 window, ponko::vec2 world_pos) {
    const ponko::vec2 corner = window - map_size - ponko::vec2{10, 10};
    return corner + ponko::vec2{world_pos.x / world_size.x * map_size.x, world_pos.y / world_size.y * map_size.y};
}

struct Marker { ponko::color color; };
struct Dot { ponko::texture texture; };

// A frame system. `screen` puts a sprite in window pixels, ignoring the camera.
static void draw_minimap(ponko::ctx& ctx) {
    const ponko::texture dot = ctx.resource<Dot>().texture; // a 1 x 1 white texture, made once in setup
    const ponko::vec2 window = ctx.window_size();
    auto screen = ponko::draw_defaults();
    screen.screen = true;
    screen.pivot = {0, 0}; // the pivot is the point of the sprite at the draw position: the top left, not the middle
    auto background = screen;
    background.scale = map_size;
    background.color = ponko::rgba(0, 0, 0, 0.5f);
    ctx.draw(dot, window - map_size - ponko::vec2{10, 10}, background);
    ctx.world().each([&](const ponko::transform2d& t, const Marker& m) {
        auto spot = screen;
        spot.scale = {3, 3};
        spot.color = m.color;
        ctx.draw(dot, on_minimap(window, t.position) - ponko::vec2{1.5f, 1.5f}, spot);
    });
}
// ANCHOR_END: minimap

static void units_land_on_the_minimap_in_proportion_and_the_map_draws_in_a_frame() {
    const ponko::vec2 window{1280, 720};
    const auto top_left = on_minimap(window, {0, 0}), bottom_right = on_minimap(window, world_size), middle = on_minimap(window, world_size / 2.0f);
    check(top_left.x == 1110 && top_left.y == 620, "minimap: the map's top left corner");
    check(bottom_right.x == 1270 && bottom_right.y == 710, "minimap: 10 pixels from the corner");
    check(middle.x == 1190 && middle.y == 665, "minimap: the middle of the world, the middle of the map");
    auto run = ponko::game("minimap", 1280, 720)
        .system(draw_minimap, "minimap")
        .headless_frames(true)
        .run_headless_scenario(ponko::input_scenario().duration(3), [](ponko::ctx& ctx) {
            const std::uint8_t white[4] = {255, 255, 255, 255};
            ctx.set_resource(Dot{ctx.create_texture(1, 1, white, 4)});
            ctx.world().spawn(ponko::transform_at({100, 100}), Marker{ponko::colors::red});
            ctx.world().spawn(ponko::transform_at({3000, 900}), Marker{ponko::colors::green});
        });
    check(run.report.passed(), "minimap: the frame system drew the map");
}

// ---- 2D physics
// ANCHOR: platformer
// The player has a collider and a character2d. Runs before the physics step,
// which moves it.
static void platformer_controls(ponko::ctx& ctx) {
    const float run = ctx.action_axis2(ctx.resource<Move>().id).x; // `move`, resolved once
    const bool pressed = ctx.key_pressed(PONKO_KEY_SPACE), held = ctx.key_down(PONKO_KEY_SPACE);
    std::vector<ponko::entity> heroes;
    ctx.world().each([&](ponko::entity me, const Player&) { heroes.push_back(me); });
    for (const auto me : heroes) {
        ctx.edit<ponko::character2d>(me, [&](ponko::character2d& hero) {
            hero.velocity.x = run * 200.0f;            // the step adds gravity to y
            if (pressed) ponko::jump(hero, 450.0f);    // now, or when it lands in a moment
            if (!held && hero.velocity.y < 0) hero.velocity.y *= 0.8f; // let go early: a short hop
        });
    }
}
// ANCHOR_END: platformer

static void the_platformer_player_runs_jumps_from_the_ground_only_and_lands() {
    std::vector<float> heights;
    ponko::input_scenario keys; // fed before the simulation systems of its tick, so before the physics step
    keys.at(10, ponko::input_event::key(PONKO_KEY_D, true)).at(40, ponko::input_event::key(PONKO_KEY_D, false))
        .at(60, ponko::input_event::key(PONKO_KEY_SPACE, true)).at(90, ponko::input_event::key(PONKO_KEY_SPACE, false));
    auto world = ponko::game("platformer", 640, 480)
        .physics({0, 900})
        .input_scenario(keys)
        .add(ponko::phase::before_physics, platformer_controls, "platformer")
        .sim_system([&](ponko::ctx& ctx) {
            ctx.world().each([&](const Player&, const ponko::transform2d& t) { heights.push_back(t.position.y); });
        }, "watch")
        .run_headless(150, [](ponko::ctx& ctx) {
            bind_move(ctx);
            auto w = ctx.world();
            w.spawn(ponko::transform_at({300, 300}), ponko::fixed_body(), ponko::rect_collider({2000, 20})); // the floor, top at y = 290
            w.spawn(Player{}, ponko::transform_at({100, 270}), ponko::rect_collider({16, 20}), ponko::default_character2d());
        });
    float x = 0;
    world.each([&](const Player&, const ponko::transform2d& t) { x = t.position.x; });
    check(near(x, 200, 1), "platformer: 30 ticks at 200 pixels a second");
    check(heights.size() == 150, "platformer: recorded every tick");
    if (heights.size() == 150) {
        float highest = heights[50];
        for (float h : heights) highest = std::fmin(highest, h);
        check(heights[50] - highest > 50, "platformer: the jump went more than 50 pixels up");
        check(near(heights[149], heights[50], 1.0f), "platformer: and it landed again");
    }
}

// ---- 3D
// ANCHOR: click_3d
struct Chosen {};

// What is under a point of the window: a ray from the camera through it,
// into the 3D physics world.
static std::optional<ponko::entity> pick_at(ponko::ctx& ctx, ponko::vec2 pointer) {
    const auto [origin, direction] = ctx.screen_ray(pointer);
    const auto hit = ctx.cast_ray3d(origin, direction, 100);
    if (!hit) return std::nullopt;
    return ponko::bits(hit->entity);
}

static void click_to_pick(ponko::ctx& ctx) {
    if (!ctx.mouse_pressed(PONKO_MOUSE_LEFT) || ctx.ui_retained().wants_pointer()) return;
    if (const auto clicked = pick_at(ctx, ctx.mouse_pos())) ctx.set_later(*clicked, Chosen{});
}
// ANCHOR_END: click_3d

static ponko::entity crate_at(ponko::ctx& ctx, ponko::vec3 at) {
    return ctx.world().spawn(ponko::transform3d_at(at), ponko::fixed_body3d(), ponko::box_collider({2, 2, 2}));
}

static void a_ray_through_the_pointer_finds_the_cube_under_it_and_nothing_in_the_sky() {
    ponko::entity left = 0, right = 0;
    std::optional<ponko::entity> found_left, found_right, found_sky;
    ponko::game("pick", 800, 600)
        .physics3d({0, 0, 0})
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() != 2) return;
            found_left = pick_at(ctx, *ctx.world_to_screen3d({-3, 0, 0}));
            found_right = pick_at(ctx, *ctx.world_to_screen3d({3, 0, 0}));
            found_sky = pick_at(ctx, {5, 5});
        }, "pick")
        .run_headless(4, [&](ponko::ctx& ctx) {
            auto camera = ctx.camera3d();
            camera.position = {0, 2, 10};
            ctx.set_camera3d(camera);
            ctx.camera3d_look_at({0, 0, 0});
            left = crate_at(ctx, {-3, 0, 0});
            right = crate_at(ctx, {3, 0, 0});
        });
    check(found_left == left && found_right == right && !found_sky, "click_3d: the ray finds each cube and nothing in the sky");
}

static void clicking_marks_what_the_pointer_is_over() {
    ponko::entity right = 0;
    auto world = ponko::game("click", 800, 600)
        .physics3d({0, 0, 0})
        .sim_system([](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 3) ctx.feed_input(ponko::input_event::mouse(PONKO_MOUSE_LEFT, true));
            if (ctx.sim_tick() == 4) ctx.feed_input(ponko::input_event::mouse(PONKO_MOUSE_LEFT, false));
        }, "mouse")
        .sim_system(click_to_pick, "click")
        .run_headless(8, [&](ponko::ctx& ctx) {
            auto camera = ctx.camera3d();
            camera.position = {0, 0, 10};
            ctx.set_camera3d(camera);
            ctx.camera3d_look_at({0, 0, 0});
            crate_at(ctx, {-3, 0, 0});
            right = crate_at(ctx, {3, 0, 0});
            ctx.feed_input(ponko::input_event::mouse_move(*ctx.world_to_screen3d({3, 0, 0}))); // the pointer over the right one
        });
    std::vector<ponko::entity> chosen;
    world.each([&](ponko::entity e, const Chosen&) { chosen.push_back(e); });
    check(chosen == std::vector<ponko::entity>{right}, "click_3d: clicking marked the cube under the pointer, not the other");
}

// ANCHOR: ground_layer
// Puddles in the dips of a 128 m tile: a flat sheet over it whose vertices
// stand on the terrain height map, drawn only where the ground is below 1 m
// and fading out over the next 0.3 m. assets/shaders/ground_layer.wgsl does
// the work; the engine keeps the map's texture, you write the ground into it
// (and again where it changes: see the guide's terrain chapter).
static ponko::entity lay_puddles(ponko::ctx& ctx, const ponko::heightfield& ground, ponko::vec2 corner) {
    ctx.create_terrain_height_map(ponko::terrain_height_map_of(corner, {128, 128}, 257, 257)); // throws where the GPU can't (WebGL2)
    ctx.write_terrain_heights(ground, corner);

    auto look = ponko::material_of(ponko::rgba(0.15f, 0.3f, 0.45f, 0.8f));
    look.roughness = 0.05f;
    look.blend = uint32_t(ponko::blend::transparent);
    look.has_shader = true;
    look.shader = ctx.load_shader("shaders/ground_layer.wgsl");
    look.custom[0] = 0.03f; // float 3 cm above the ground
    look.custom[1] = 1.0f;  // water line at 1 m
    look.custom[2] = 0.3f;  // fade over 0.3 m
    auto water = ctx.create_material(look);
    // A flat grid a metre apart. The shader lifts it, so say where it reaches
    // or it is culled by the flat sheet's bounds.
    auto sheet = ctx.create_mesh(ponko::mesh_data::heightfield(std::vector<float>(129 * 129, 0.0f), 128, 1), water);
    ctx.set_mesh_gpu_bounds(sheet, {64, 0, 64}, 150);
    return ctx.world().spawn(ponko::transform3d_at({corner.x, 0, corner.y}), ponko::model_of(sheet));
}
// ANCHOR_END: ground_layer

static void the_puddle_sheet_is_made_over_the_ground_and_asks_for_the_map() {
    int models = 0;
    auto world = ponko::game("puddles", 64, 64).run_headless(1, [&](ponko::ctx& ctx) {
        std::vector<float> dips(65 * 65, 2.0f);
        dips[32 * 65 + 32] = 0.0f;
        ponko::heightfield ground(dips, 128);
        lay_puddles(ctx, ground, {-64, -64});
    });
    world.each([&](const ponko::model&) { ++models; });
    check(models == 1, "ground_layer: one puddle sheet");
}

// ANCHOR: walk_3d
// A frame system, with the `move` action bound as in the first recipe: walk
// relative to the camera, which follows from behind and comes in front of walls.
static void walk_and_follow(ponko::ctx& ctx, ponko::third_person_camera& rig) {
    const float dt = ctx.dt();
    const ponko::vec2 stick = ctx.action_axis2(ctx.resource<Move>().id); // y is down: W is -1
    ctx.world().each([&](ponko::entity me, const Hero&, ponko::transform3d& t) {
        const ponko::vec3 wish = rig.walk_direction(stick);
        t.position += wish * 5.0f * dt;
        ponko::turn_towards(t, wish, 10 * dt); // the model's front, the shorter way round
        auto not_me = ponko::query_filter_ex_defaults();
        ponko_excluded_add(&not_me.exclude, me, true); // the camera looks through the hero and what they hold
        rig.update_physics(ctx, t.position, not_me, dt);
    });
}
// ANCHOR_END: walk_3d

static void the_hero_walks_where_the_camera_looks_and_the_camera_stays_behind() {
    ponko::third_person_camera rig;
    ponko::vec3 camera_at{};
    ponko::input_scenario scenario;
    scenario.at(0, ponko::input_event::key(PONKO_KEY_W, true))
        .at(60, ponko::input_event::key(PONKO_KEY_W, false))
        .duration(120);
    auto run = ponko::game("walk3d", 800, 600)
        .physics3d({0, 0, 0})
        .system([&](ponko::ctx& ctx) { walk_and_follow(ctx, rig); }, "walk")
        .system([&](ponko::ctx& ctx) { camera_at = ctx.camera3d().position; }, "camera")
        .headless_frames(true)
        .run_headless_scenario(scenario, [](ponko::ctx& ctx) {
            bind_move(ctx);
            ctx.world().spawn(Hero{}, ponko::transform3d_at({0, 0, 0}));
        });
    check(run.report.passed(), "walk_3d: the scenario ran");
    ponko::vec3 at{};
    run.world.each([&](const Hero&, const ponko::transform3d& t) { at = t.position; });
    // About a second at 5 units a second along the camera's flat forward: -Z by default.
    check(at.z > -7.0f && at.z < -4.5f && std::fabs(at.x) < 0.01f, "walk_3d: walked forward");
    check(camera_at.z > at.z + 2 && camera_at.y > 0.5f, "walk_3d: the camera is behind and above the hero");
}

// ANCHOR: character
struct Sentry { float speed; };

static ponko::entity spawn_guard(ponko::ctx& ctx, ponko::vec3 at) {
    const ponko::entity guard = ctx.world().spawn(ponko::transform3d_at(at), Sentry{0});
    ctx.load_character(guard, "shard_grove/warden.glb"); // model, skeleton, clips
    return guard;
}

// Every tick, without checking what plays already.
static void animate_guards(ponko::ctx& ctx) {
    const bool hit = ctx.key_pressed(PONKO_KEY_H), waves = ctx.key_pressed(PONKO_KEY_E);
    std::vector<std::pair<ponko::entity, Sentry>> guards; // ctx waits until the query is over
    ctx.world().each([&](ponko::entity e, const Sentry& guard) { guards.push_back({e, guard}); });
    for (const auto& [e, guard] : guards) {
        ctx.character_play(e, guard.speed > 0.4f ? "walk" : "idle");
        ctx.character_match_speed(e, "walk", guard.speed, 1.1f); // made for 1.1 m/s: the feet don't slide
        if (hit) ctx.character_play_once(e, "hurt");             // then back to what plays underneath
        if (waves) ctx.character_play_once(e, "pulse", "Chest"); // the legs go on walking
    }
}
// ANCHOR_END: character

static void a_guard_stands_walks_waves_and_takes_a_hit() {
    ponko::entity guard = 0;
    std::vector<std::array<bool, 4>> seen;
    ponko::input_scenario scenario;
    scenario.at(50, ponko::input_event::key(PONKO_KEY_E, true))
        .at(52, ponko::input_event::key(PONKO_KEY_E, false))
        .duration(200);
    auto run = ponko::game("guard", 64, 64)
        .sim_system([&](ponko::ctx& ctx) {
            ctx.world().set(guard, Sentry{ctx.sim_tick() >= 30 ? 1.6f : 0.0f});
            animate_guards(ctx);
        }, "guards")
        .sim_system([&](ponko::ctx& ctx) {
            seen.push_back({ctx.character_is_playing(guard, "idle"), ctx.character_is_playing(guard, "walk"),
                            ctx.character_is_playing(guard, "pulse"), ctx.character_finished(guard, "pulse")});
        }, "look")
        .headless_frames(true)
        .run_headless_scenario(scenario, [&](ponko::ctx& ctx) { guard = spawn_guard(ctx, {0, 0, 0}); });
    check(run.report.passed() && seen.size() > 180, "character: the scenario ran");
    if (seen.size() <= 180) return;
    check(seen[20] == std::array<bool, 4>{true, false, false, false}, "character: it stands");
    check(seen[60] == std::array<bool, 4>{false, true, true, false}, "character: it walks and waves");
    check(seen[180] == std::array<bool, 4>{false, true, false, false}, "character: the wave is over");
    check(std::count_if(seen.begin(), seen.end(), [](const auto& s) { return s[3]; }) == 1, "character: it finished once");
}

// ANCHOR: head_shot
// What an enemy can still take.
struct Toughness { float left; };

// Once for each enemy: `body` has the character's model attached, or is it.
static void can_be_shot(ponko::ctx& ctx, ponko::entity body) {
    ctx.set_hit_zones(body, ponko::hit_zones::humanoid()); // head, torso, arms, legs
    ctx.world().set(body, Toughness{100});
}

// A shot from the eyes of `shooter`: one in the head is enough.
static void shoot(ponko::ctx& ctx, ponko::entity shooter, ponko::vec3 eye, ponko::vec3 ahead) {
    const auto filter = ponko::filter3d::shots().exclude_tree(shooter);
    const auto hit = ctx.cast_ray3d(eye, ahead, 100, filter);
    if (!hit) return;
    const std::string zone = ctx.hit_zone(*hit);
    const float damage = zone == "head" ? 100.0f : zone == "torso" ? 34.0f : 20.0f;
    const ponko::entity target = ponko::bits(hit->entity);
    if (ctx.world().has<Toughness>(target))
        ctx.edit<Toughness>(target, [&](Toughness& enemy) { enemy.left -= damage; });
}
// ANCHOR_END: head_shot

static void one_shot_in_the_head_is_enough() {
    ponko::entity guard = 0;
    float left = -1, before = -1;
    ponko::game("head shot", 64, 64)
        .physics3d({0, 0, 0})
        .sim_system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() != 5) return;
            const ponko::entity me = ctx.world().spawn(ponko::transform3d_at({0, 1, 9}));
            const auto toughness = [&] { return ctx.world().get<Toughness>(guard).left; };
            // From the ground up until something else than the legs is hit, then the top.
            for (float y = 0.9f; y < 1.3f && toughness() == 100; y += 0.05f) shoot(ctx, me, {0, y, 9}, {0, 0, -1});
            before = toughness();
            for (float y = 3.0f; y > 1.3f && toughness() == before; y -= 0.05f) shoot(ctx, me, {0, y, 9}, {0, 0, -1});
            left = toughness();
        })
        .run_headless(8, [&](ponko::ctx& ctx) {
            guard = spawn_guard(ctx, {0, 0, 0});
            can_be_shot(ctx, guard);
        });
    check(before < 100 && before > 0, "head shot: the body takes more than one");
    check(left == before - 100, "head shot: the head doesn't");
}

// ---- Prefabs and footsteps
// ANCHOR: prefab
// What the prefab file `prefabs/crab.json` says about a crab.
struct Walker { float speed; float heading; };

// Three crabs from one file, each turned its own way.
static void spawn_crabs(ponko::ctx& ctx) {
    // Components in files must be reflected first, under the name the file uses.
    ctx.world().reflect<Walker>("Walker", {ponko::field("speed", &Walker::speed), ponko::field("heading", &Walker::heading)});
    ponko::rng random = ctx.random().stream(1);
    for (int i = 0; i < 3; ++i) {
        const ponko::entity crab = ctx.spawn_prefab("prefabs/crab.json", {100.0f + 80.0f * static_cast<float>(i), 200});
        ctx.edit<Walker>(crab, [&](Walker& w) { w.heading = random.angle(); }); // this copy only
    }
}
// ANCHOR_END: prefab

static void three_crabs_from_one_prefab_file_share_a_speed_and_differ_in_heading() {
    auto world = ponko::game("prefab", 800, 600).run_headless(0, spawn_crabs);
    std::vector<float> speeds, headings, xs;
    world.each([&](const Walker& w, const ponko::transform2d& t) { speeds.push_back(w.speed); headings.push_back(w.heading); xs.push_back(t.position.x); });
    check(speeds.size() == 3, "prefab: three crabs");
    if (speeds.size() != 3) return;
    check(speeds[0] == 50 && speeds[1] == 50 && speeds[2] == 50, "prefab: the file's speed");
    check(headings[0] != headings[1] && headings[1] != headings[2] && headings[0] != headings[2], "prefab: each its own heading");
    std::sort(xs.begin(), xs.end());
    check(xs[0] == 100 && xs[1] == 180 && xs[2] == 260, "prefab: spaced out as asked");
}

// ANCHOR: footsteps
struct StepSound { ponko::sound sound; };
struct Stride {
    ponko::vec2 last; // where the last tick left it
    float walked;     // distance since the last step
};

static void footsteps(ponko::ctx& ctx) {
    const ponko::sound step = ctx.resource<StepSound>().sound;
    ponko::rng random = ctx.random().stream(ctx.sim_tick());
    ctx.world().each([&](Stride& stride, const ponko::transform2d& t) {
        stride.walked += ponko::distance(t.position, stride.last);
        stride.last = t.position;
        if (stride.walked < 40) return;
        stride.walked -= 40;
        auto params = ponko::sound_defaults();
        params.volume = 0.6f;
        params.speed = random.around(1.0f, 0.1f); // a little different each time, so it doesn't sound like a machine
        ctx.play_sound(step, params);
    });
}

static void load_step_sound(ponko::ctx& ctx) {
    // A short thump made in code; a game would `ctx.load_sound("step.ogg")` instead.
    std::vector<float> thump(2000);
    for (std::size_t i = 0; i < thump.size(); ++i)
        thump[i] = std::sin(static_cast<float>(i) * 0.05f) * (1.0f - static_cast<float>(i) / 2000.0f);
    ctx.set_resource(StepSound{ctx.create_sound(22050, thump.data(), thump.size())});
}
// ANCHOR_END: footsteps

static void walking_two_hundred_pixels_takes_five_steps() {
    std::vector<std::pair<std::uint64_t, ponko::sound_started>> played; // headless runs hear nothing, but list it
    auto world = ponko::game("steps", 640, 480)
        .sim_system([](ponko::ctx& ctx) { // walks 4 pixels a tick for 50 ticks
            if (ctx.sim_tick() < 50) ctx.world().each([](ponko::transform2d& t, const Stride&) { t.position.x += 4; });
        }, "walk")
        .sim_system(footsteps, "footsteps")
        .sim_system([&](ponko::ctx& ctx) { for (const auto& s : ctx.sounds_started()) played.emplace_back(ctx.sim_tick(), s); }, "listen")
        .run_headless(60, [](ponko::ctx& ctx) {
            load_step_sound(ctx);
            ctx.world().spawn(ponko::transform_at({0, 0}), Stride{{0, 0}, 0});
        });
    std::vector<std::uint64_t> ticks;
    bool as_asked = true, varied = false;
    const ponko::sound step = world.resource<StepSound>().sound;
    for (const auto& [tick, s] : played) {
        ticks.push_back(tick);
        as_asked &= s.sound.id == step.id && s.volume == 0.6f && s.speed >= 0.9f && s.speed < 1.1f && !s.looping;
        varied |= s.speed != played.front().second.speed;
    }
    check(ticks == std::vector<std::uint64_t>({9, 19, 29, 39, 49}), "footsteps: 200 pixels, a step every 40");
    check(as_asked && varied, "footsteps: at 0.6 volume, each a little different");
}

// ANCHOR: developer_console
static ponko::game& add_console(ponko::game& game) {
    return game.console_variable("show_paths", "Show path debug lines", false)
        .console_command("echo", "Print a count", {{"count", PONKO_CONSOLE_INTEGER}},
            [](ponko::ctx&, const std::vector<ponko::console_value>& args) {
                return "Count: " + std::to_string(std::get<std::int64_t>(args.at(0)));
            });
}
// ANCHOR_END: developer_console

static void the_cookbook_console_runs_a_native_command() {
    const auto press = [](ponko::ctx& ctx, ponko::key key) {
        ctx.feed_input(ponko::input_event::key(key, true));
        ctx.feed_input(ponko::input_event::key(key, false));
    };
    ponko::game game("c++ console", 640, 480);
    add_console(game)
        .headless_frames(true)
        .developer_console(true)
        .console_key(PONKO_KEY_F8)
        .system([&](ponko::ctx& ctx) {
            if (ctx.sim_tick() == 1) {
                const auto paths = ctx.console_value("show_paths");
                check(paths && !std::get<bool>(*paths), "console: variable starts false");
                check(!ctx.console_value("missing"), "console: missing variable");
                ctx.ui_retained().insert_text("echo 42");
                press(ctx, PONKO_KEY_ENTER);
            } else if (ctx.sim_tick() == 2) {
                auto ui = ctx.ui_retained();
                const auto output = ui.find("ponko.console.output");
                check(output && ui.text(*output).find("Count: 42") != std::string::npos, "console: typed command returns output");
            }
        })
        .run_headless(2, [&](ponko::ctx& ctx) { press(ctx, PONKO_KEY_F8); });
}

// ---- Bigger systems: a bag, a quest log and flags ------------------------------
namespace village {
struct Hero {};

// ANCHOR: bag
struct Item { const char *name, *picture; std::uint32_t stack; }; // stack: how many go into one slot

// What there is in the game, by its name in the code. The JSON library of your game can read it from a file.
static const std::map<std::string, Item> items{
    {"key", {"Rusty key", "village/key.png", 1}},
    {"jelly", {"Slime jelly", "village/jelly.png", 5}},
    {"coin", {"Coin", "coin_dash/coin.png", 50}},
};

// Each slot of the bag is an entity, and so part of a save. It has the item by its name: a save outlives a
// changed list. An empty one has a count of 0.
struct Slot { std::uint32_t place; char item[24]; std::uint32_t count; };

static std::vector<Slot*> bag(ponko::ctx& ctx) {
    std::vector<Slot*> slots;
    ctx.world().each([&](Slot& s) { slots.push_back(&s); });
    std::sort(slots.begin(), slots.end(), [](const Slot* a, const Slot* b) { return a->place < b->place; });
    return slots;
}

static std::uint32_t count_of(ponko::ctx& ctx, const std::string& id) {
    std::uint32_t count = 0;
    for (const Slot* s : bag(ctx)) count += id == s->item ? s->count : 0;
    return count;
}

// Puts as many as fit into one slot. Returns how many didn't.
static std::uint32_t put(Slot& s, const std::string& id, std::uint32_t count) {
    if (s.count && id != s.item) return count;
    const auto item = items.find(id);
    const std::uint32_t most = item == items.end() ? UINT32_MAX : item->second.stack;
    const std::uint32_t some = std::min(count, most - std::min(most, s.count));
    std::snprintf(s.item, sizeof s.item, "%s", id.c_str());
    s.count += some;
    return count - some;
}

// Fills up begun stacks, then empty slots. Returns what didn't fit.
static std::uint32_t add(ponko::ctx& ctx, const std::string& id, std::uint32_t count) {
    for (const bool begun : {true, false})
        for (Slot* s : bag(ctx))
            if ((s->count > 0) == begun) count = put(*s, id, count);
    return count;
}

// Takes `count` out, or nothing if there are fewer.
static bool take(ponko::ctx& ctx, const std::string& id, std::uint32_t count) {
    if (count_of(ctx, id) < count) return false;
    for (Slot* s : bag(ctx)) {
        const std::uint32_t some = id == s->item ? std::min(count, s->count) : 0;
        s->count -= some;
        count -= some;
    }
    return true;
}

// Joins the same item as far as there is room, and swaps others.
static void move_or_swap(Slot& from, Slot& to) {
    if (&from == &to) return;
    if (to.count && std::string(from.item) != to.item) {
        std::swap(from.item, to.item);
        std::swap(from.count, to.count);
    } else {
        from.count = put(to, std::string(from.item), from.count);
    }
}

// Half of a stack goes into an empty slot, if there is one.
static void split(ponko::ctx& ctx, Slot& from) {
    for (Slot* s : bag(ctx))
        if (!s->count) { from.count -= from.count / 2 - put(*s, from.item, from.count / 2); return; }
}
// ANCHOR_END: bag

// ANCHOR: bag_screen
// B opens the bag. A system of the frame, so that it also runs in a pause.
static void bag_screen(ponko::ctx& ctx) {
    auto ui = ctx.ui_retained();
    const auto screen = ui.file_screen("village/bag.json");
    if (!screen || !ui.is_shown(*screen)) {
        if (ctx.key_pressed(PONKO_KEY_B)) ui.open("village/bag.json");
        return;
    }
    const auto slots = bag(ctx);
    if (const auto drop = ui.dropped_row(*screen, "slots", "slots")) move_or_swap(*slots[drop->first], *slots[drop->second]);
    if (const auto slot = ui.action_row(*screen, "slots/split")) split(ctx, *slots[*slot]);
    ui.fill(*screen, "slots", slots, [](const Slot* s, ponko::ui::list_row& row) {
        const auto item = items.find(s->item);
        const bool known = s->count && item != items.end();
        row.set("full", s->count > 0).set("many", s->count > 1).set("count", s->count);
        row.set("name", known ? item->second.name : "?"); // the game has it no more
        row.set("picture", known ? item->second.picture : "");
    });
}
// ANCHOR_END: bag_screen

// ANCHOR: loot
// Something that lies on the floor. What doesn't fit into the bag stays where it is.
struct Loot { char item[24]; std::uint32_t count; };

static void pick_up(ponko::ctx& ctx) {
    std::optional<ponko::vec2> hero;
    ctx.world().each([&](const Hero&, const ponko::transform2d& t) { hero = t.position; });
    std::vector<std::pair<ponko::entity, Loot*>> near; // one loop over the world at a time: add() has its own
    ctx.world().each([&](ponko::entity e, Loot& loot, const ponko::transform2d& t) {
        if (hero && ponko::distance(t.position, *hero) < 20) near.push_back({e, &loot});
    });
    for (const auto& [e, loot] : near) {
        loot->count = add(ctx, loot->item, loot->count);
        if (loot->count == 0) ctx.despawn_later(e);
    }
}
// ANCHOR_END: loot

// ANCHOR: flags
// What the whole game remembers: an entity for each flag that is set. These are all of them, in one place.
struct Flag { char name[24]; };
static const char *const met_smith = "met_smith", *const gate_open = "gate_open";
static const std::set<std::string> flags{met_smith, gate_open};

static bool has(ponko::ctx& ctx, const std::string& name) {
    bool found = false;
    ctx.world().each([&](const Flag& f) { found |= name == f.name; });
    return found;
}

static void set(ponko::ctx& ctx, const std::string& name) {
    if (has(ctx, name)) return;
    Flag flag{};
    std::snprintf(flag.name, sizeof flag.name, "%s", name.c_str());
    ctx.world().spawn(flag);
}

struct Smith {};
struct Gate {};
struct Speech { const char* text; }; // drawn by your UI

static void use_things(ponko::ctx& ctx) {
    for (const auto& [by, thing] : ctx.used()) {
        const bool met = has(ctx, met_smith);
        if (ctx.world().has<Smith>(thing)) {
            ctx.set_resource(Speech{met ? "Still here?" : "The gate? Slimes sit on it."});
            set(ctx, met_smith);
        } else if (ctx.world().has<Gate>(thing) && met && take(ctx, "key", 1)) {
            set(ctx, gate_open);
            ctx.world().despawn(thing);
        }
    }
}
// ANCHOR_END: flags

// ANCHOR: quests
enum class goal { kill, have, flag };
struct Step { const char* text; goal kind; const char* what; std::uint32_t count = 1; };
struct Quest { const char *id, *title; std::vector<Step> steps; };

static const std::vector<Quest> quests{{"gate", "The shut gate", {
    {"Look for the key", goal::have, "key"},
    {"Talk to the smith", goal::flag, met_smith},
    {"Chase away the slimes", goal::kill, "slime", 2},
    {"Open the gate", goal::flag, gate_open},
}}};

struct Died { const char* kind; };                                              // sent once for each that dies
struct Progress { char quest[24]; std::uint32_t step, kills; };                 // an entity for each quest

// Setup: a flag that nothing sets would be waited for in vain.
static bool check_flags(const std::vector<Quest>& book) {
    for (const Quest& quest : book)
        for (const Step& step : quest.steps)
            if (step.kind == goal::flag && !flags.count(step.what)) {
                std::fprintf(stderr, "\"%s\" waits for the flag %s, which nothing sets\n", step.text, step.what);
                return false;
            }
    return true;
}

static const Quest* quest_of(const Progress& at) {
    for (const Quest& quest : quests)
        if (std::string(quest.id) == at.quest) return &quest;
    return nullptr; // the game has it no more
}

static void follow_quests(ponko::ctx& ctx) {
    const auto died = ctx.read<Died>();
    std::vector<Progress*> log;
    ctx.world().each([&](Progress& at) { log.push_back(&at); });
    for (Progress* at : log) {
        const Quest* quest = quest_of(*at);
        bool counted = false; // once, and not for the next step again
        // A loop: what the player did long ago counts at once.
        while (quest && at->step < quest->steps.size()) {
            const Step& step = quest->steps[at->step];
            if (step.kind == goal::kill && !std::exchange(counted, true))
                for (const Died& d : died) at->kills += std::string(d.kind) == step.what;
            const bool done = step.kind == goal::kill ? at->kills >= step.count
                            : step.kind == goal::have ? count_of(ctx, step.what) >= step.count
                                                      : has(ctx, step.what);
            if (!done) break;
            ++at->step;
            at->kills = 0;
        }
    }
}

// The quest that isn't done, in a corner of the screen.
static void quest_line(ponko::ctx& ctx) {
    auto ui = ctx.ui_retained();
    const auto open = ui.file_screen("village/quest.json");
    const auto hud = open ? *open : ui.open_hud("village/quest.json");
    std::string title, line;
    ctx.world().each([&](const Progress& at) {
        const Quest* quest = quest_of(at);
        if (!quest || at.step >= quest->steps.size() || !line.empty()) return;
        const Step& step = quest->steps[at.step];
        title = quest->title;
        line = step.text;
        if (step.kind == goal::kill) line += " (" + std::to_string(at.kills) + " / " + std::to_string(step.count) + ")";
    });
    ui.set(hud, "quest", title);
    ui.set(hud, "step", line);
}
// ANCHOR_END: quests

// ANCHOR: village
static void village(ponko::game& game) {
    game.sim_system(pick_up, "pick_up")
        .sim_system(use_things, "use_things")
        .sim_system(follow_quests, "follow_quests") // after what it looks at
        .system(bag_screen, "bag_screen")
        .system(quest_line, "quest_line");
}

static void start(ponko::ctx& ctx) {
    auto world = ctx.world();
    check_flags(quests);
    // What is described here goes into the save.
    world.reflect<Slot>({ponko::field("place", &Slot::place), ponko::field("item", &Slot::item), ponko::field("count", &Slot::count)});
    world.reflect<Loot>({ponko::field("item", &Loot::item), ponko::field("count", &Loot::count)});
    world.reflect<Flag>({ponko::field("name", &Flag::name)});
    world.reflect<Progress>({ponko::field("quest", &Progress::quest), ponko::field("step", &Progress::step), ponko::field("kills", &Progress::kills)});
    world.reflect<Hero>({});
    world.reflect<Smith>({});
    world.reflect<Gate>({});
    world.set_resource(Speech{""});
    for (std::uint32_t place = 0; place < 12; ++place) world.spawn(Slot{place, "", 0});
    for (const Quest& quest : quests) {
        Progress at{};
        std::snprintf(at.quest, sizeof at.quest, "%s", quest.id);
        world.spawn(at);
    }
}
// ANCHOR_END: village

static std::string slots_of(ponko::ctx& ctx) {
    std::string text;
    for (const Slot* s : bag(ctx)) text += s->count ? s->item + std::to_string(s->count) + " " : std::string("- ");
    return text;
}

static void a_bag_joins_swaps_and_splits() {
    ponko::game("bag", 640, 480).run_headless(0, [](ponko::ctx& ctx) {
        for (std::uint32_t place = 0; place < 3; ++place) ctx.world().spawn(Slot{place, "", 0});
        auto slots = bag(ctx);
        put(*slots[1], "jelly", 3);
        check(add(ctx, "jelly", 4) == 0 && slots_of(ctx) == "jelly2 jelly5 - ", "bag: begun stacks first");
        check(add(ctx, "key", 2) == 1, "bag: says what didn't fit");
        check(add(ctx, "jelly", 9) == 6 && slots_of(ctx) == "jelly5 jelly5 key1 ", "bag: full");
        check(!take(ctx, "jelly", 11) && take(ctx, "jelly", 6), "bag: all or nothing");
        check(slots_of(ctx) == "- jelly4 key1 ", "bag: taken");
        split(ctx, *slots[1]);
        check(slots_of(ctx) == "jelly2 jelly2 key1 ", "bag: split");
        split(ctx, *slots[1]);
        move_or_swap(*slots[0], *slots[1]);
        split(ctx, *slots[2]);
        check(slots_of(ctx) == "- jelly4 key1 ", "bag: joined, and one can't be split");
        move_or_swap(*slots[1], *slots[2]);
        put(*slots[0], "lamp", 7);
        move_or_swap(*slots[0], *slots[0]);
        move_or_swap(*slots[0], *slots[1]);
        check(slots_of(ctx) == "key1 lamp7 jelly4 ", "bag: swapped, also what the game has no more");
    });
    std::vector<Quest> book = quests;
    book[0].steps[1].what = "met_smiht";
    check(check_flags(quests) && !check_flags(book), "flags: a slip is said");
}

static void a_key_a_step_and_a_flag_come_back_from_a_save() {
    const temp_folder dir("village");
    std::vector<std::string> seen;
    ponko::game game("village", 800, 600);
    game.data_dir(dir.str().c_str()).headless_frames(true);
    const auto walk = [](ponko::ctx& ctx, float x) {
        ctx.world().each([&](const Hero&, ponko::transform2d& t) { t.position.x = x; });
    };
    village(game);
    game.sim_system([&, now = 0](ponko::ctx& ctx) mutable {
        if (now % 20 == 10 || now % 20 == 15) ctx.feed_input(ponko::input_event::key(PONKO_KEY_E, now % 20 == 10));
        if (now++ % 20 != 19) return;
        std::uint32_t step = 9, kills = 9;
        ctx.world().each([&](const Progress& at) { step = at.step; kills = at.kills; });
        seen.push_back(std::to_string(step) + "." + std::to_string(kills) + " " + ctx.resource<Speech>().text);
        switch (seen.size()) {
            case 1: walk(ctx, 600); break;       // the gate stays shut
            case 2: ctx.send(Died{"slime"}); break; // before its step: it doesn't count
            case 3: walk(ctx, 200); break;
            case 4: walk(ctx, 400); break;
            case 5: ctx.send(Died{"slime"}); break;
            case 6: ctx.save_world("middle"); break;
            case 7: ctx.send(Died{"slime"}); ctx.send(Died{"slime"}); break; // two in one tick
            case 8: walk(ctx, 600); break;
            case 9: ctx.load_world("middle"); break;
            case 10: ctx.send(Died{"slime"}); break;
            case 11: walk(ctx, 600); break;
        }
    }, "story");
    auto world = game.run_headless(260, [](ponko::ctx& ctx) {
        start(ctx);
        ponko::action_map bindings;
        bindings.button("interact", {PONKO_KEY_E});
        ctx.set_actions(bindings);
        ctx.set_uses(ctx.world().spawn(Hero{}, ponko::transform_at({0, 0})), "interact");
        ctx.world().spawn(Loot{"key", 1}, ponko::transform_at({200, 0}));
        ctx.set_usable(ctx.world().spawn(Smith{}, ponko::transform_at({400, 0})), "Talk");
        ctx.set_usable(ctx.world().spawn(Gate{}, ponko::transform_at({600, 0})), "Open");
    });
    const std::string first = " The gate? Slimes sit on it.", later = " Still here?";
    const std::vector<std::string> expected{"0.0 ", "0.0 ", "0.0 ", "1.0 ", "2.0" + first, "2.1" + later, "2.1" + later,
                                            "3.0" + later, "4.0" + later, "2.1" + later, "3.0" + later, "4.0" + later};
    seen.resize(std::max(seen.size(), expected.size()));
    for (std::size_t i = 0; i < expected.size(); ++i)
        if (seen[i] != expected[i]) std::fprintf(stderr, "visit %zu: \"%s\", expected \"%s\"\n", i, seen[i].c_str(), expected[i].c_str());
    check(std::equal(expected.begin(), expected.end(), seen.begin()), "village: the story, and again from the save");
    int gates = 0, keys = 0;
    world.each([&](const Gate&) { ++gates; });
    world.each([&](const Slot& s) { keys += s.count && std::string(s.item) == "key"; });
    check(gates == 0 && keys == 0, "village: the gate is open and the key is used up");
}
} // namespace village

int main() {
    wasd_moves_the_player();
    a_stick_and_keys_move_the_same_action();
    the_player_cannot_leave_the_window();
    the_player_walks_to_the_clicked_point();
    the_player_turns_toward_the_pointer();
    a_held_trigger_fires_at_the_guns_rate_and_bullets_expire();
    touching_a_coin_picks_it_up_once();
    damage_adds_up_and_the_last_hit_removes_the_victim();
    every_hit_shows_its_number_which_rises_and_goes();
    an_enemy_closes_in_and_stops_at_arms_length();
    about_three_in_ten_deaths_leave_a_coin_where_they_were_in_either_order();
    a_puff_plays_where_something_died_and_leaves_nothing_behind();
    messages_are_said_and_replaced();
    a_door_a_chest_and_a_villager_are_used_one_after_the_other();
    a_jump_leaves_the_floor_once_and_lands();
    a_dash_is_ready_again_after_its_cooldown();
    the_next_key_pressed_becomes_the_jump_key();
    each_wave_has_one_more_enemy_than_the_last();
    a_guard_patrols_until_the_player_comes_near();
    a_slide_arrives_exactly();
    midnight_is_dark_and_noon_is_bright();
    clicking_a_body_selects_it();
    the_map_fills_in_where_the_hero_has_been();
    the_ai_draws_its_reach_its_target_and_its_mood();
    ten_pickups_in_a_tick_make_one_sound();
    a_fuse_goes_off_once_after_its_time();
    a_system_with_a_period_runs_at_that_rate();
    holding_tab_drops_the_speed_to_a_quarter_and_letting_go_restores_it();
    the_camera_stops_at_the_level_edge();
    a_hit_moves_the_camera();
    pixel_art_zooms_by_whole_numbers();
    zooming_keeps_the_world_point_under_the_cursor_where_it_was();
    two_notches_of_the_wheel_zoom_in_around_the_pointer();
    a_hazard_that_touches_the_player_costs_one_hit();
    knockback_sends_the_body_away_from_the_blow();
    a_wall_blocks_the_view();
    the_level_places_the_hero_and_the_coins();
    rooms_are_as_they_were_left_also_in_a_save();
    the_level_opens_once_all_of_it_is_loaded();
    the_sword_follows_the_hero();
    f5_saves_and_f9_restores();
    a_setting_is_kept_between_runs();
    quitting_saves_first_and_stops_the_game();
    a_dragged_card_goes_to_its_slot();
    the_bar_is_as_full_as_the_health();
    escape_pauses_the_world_and_resume_or_escape_brings_it_back();
    the_play_button_starts_the_game_and_the_quit_button_ends_the_run();
    losing_every_life_ends_the_round_and_enter_starts_a_new_one();
    the_hud_label_follows_the_score();
    the_slider_sets_the_music_bus_volume();
    the_panel_slides_in_from_the_left_and_stops_at_the_edge();
    units_land_on_the_minimap_in_proportion_and_the_map_draws_in_a_frame();
    the_platformer_player_runs_jumps_from_the_ground_only_and_lands();
    a_ray_through_the_pointer_finds_the_cube_under_it_and_nothing_in_the_sky();
    clicking_marks_what_the_pointer_is_over();
    the_hero_walks_where_the_camera_looks_and_the_camera_stays_behind();
    a_guard_stands_walks_waves_and_takes_a_hit();
    one_shot_in_the_head_is_enough();
    the_puddle_sheet_is_made_over_the_ground_and_asks_for_the_map();
    three_crabs_from_one_prefab_file_share_a_speed_and_differ_in_heading();
    walking_two_hundred_pixels_takes_five_steps();
    the_cookbook_console_runs_a_native_command();
    village::a_bag_joins_swaps_and_splits();
    village::a_key_a_step_and_a_flag_come_back_from_a_save();
    if (failures != 0) return 1;
    std::puts("cookbook: all recipes ran");
    return 0;
}
